//! Thin layer over the `git` command. All authentication is left to git itself.

pub mod diff;
pub mod log;
pub mod ops;
pub mod parse;
pub mod refs;

use std::io;
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug)]
pub enum GitError {
    /// `git` is not on PATH.
    NotFound,
    Spawn(io::Error),
    Failed { code: Option<i32>, stderr: String },
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::NotFound => write!(f, "git was not found. Add git to PATH."),
            GitError::Spawn(e) => write!(f, "failed to run git: {e}"),
            GitError::Failed { code, stderr } if stderr.trim().is_empty() => match code {
                Some(c) => write!(f, "git exited with code {c}"),
                None => write!(f, "git was terminated by a signal"),
            },
            GitError::Failed { stderr, .. } => write!(f, "{}", stderr.trim_end()),
        }
    }
}

impl GitError {
    /// True if the failure looks like missing credentials. Patterns are real messages observed on Ubuntu
    /// (https: "terminal prompts disabled", ssh: "Permission denied (publickey)"); the rest are standard
    /// git / ssh wording not yet observed here.
    pub fn is_auth(&self) -> bool {
        const PATTERNS: &[&str] = &[
            "terminal prompts disabled",
            "could not read username",
            "could not read password",
            "authentication failed",
            "permission denied (publickey",
            "host key verification failed",
        ];
        match self {
            GitError::Failed { stderr, .. } => {
                let s = stderr.to_lowercase();
                PATTERNS.iter().any(|p| s.contains(p))
            }
            _ => false,
        }
    }

    /// The message for the user, with a next step when credentials are the problem.
    pub fn user_message(&self) -> String {
        if self.is_auth() {
            format!("{self}\nAuthenticate once in a terminal (e.g. run `git fetch` there), then try again.")
        } else {
            self.to_string()
        }
    }
}

pub trait Git: Send + Sync {
    /// Runs git in `repo` and returns stdout on exit code 0.
    fn run(&self, repo: &Path, args: &[&str]) -> Result<Vec<u8>, GitError>;
}

pub struct CliGit;

impl Git for CliGit {
    fn run(&self, repo: &Path, args: &[&str]) -> Result<Vec<u8>, GitError> {
        let mut cmd = Command::new("git");
        cmd.args(args)
            .current_dir(repo)
            .env("GIT_TERMINAL_PROMPT", "0")
            // Keep git's messages in English so `is_auth` can recognise them. Effect under a
            // Japanese locale is unverified (none was installed where this was written).
            .env("LC_MESSAGES", "C")
            .env_remove("LANGUAGE")
            .stdin(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let out = cmd.output().map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                GitError::NotFound
            } else {
                GitError::Spawn(e)
            }
        })?;
        if out.status.success() {
            Ok(out.stdout)
        } else {
            Err(GitError::Failed {
                code: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
            })
        }
    }
}

#[cfg(test)]
pub mod testutil {
    use super::*;
    use tempfile::TempDir;

    /// Runs git in `dir` with a fixed identity; panics on failure.
    pub fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "user.name=Test", "-c", "user.email=t@example.com"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    pub fn commit(dir: &Path, msg: &str) {
        git(dir, &["commit", "--allow-empty", "-q", "-m", msg]);
    }

    pub fn init_repo() -> TempDir {
        let d = tempfile::tempdir().unwrap();
        git(d.path(), &["init", "-q", "-b", "main"]);
        d
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::*;
    use super::*;

    #[test]
    fn run_returns_stdout() {
        let d = init_repo();
        let out = CliGit.run(d.path(), &["rev-parse", "--is-inside-work-tree"]).unwrap();
        assert_eq!(String::from_utf8_lossy(&out).trim(), "true");
    }

    #[test]
    fn failure_without_stderr_still_has_a_message() {
        let e = GitError::Failed { code: Some(1), stderr: "\n".into() };
        assert_eq!(e.to_string(), "git exited with code 1");
        let e = GitError::Failed { code: Some(128), stderr: "fatal: nope\n".into() };
        assert_eq!(e.to_string(), "fatal: nope");
    }

    #[test]
    fn auth_failures_are_recognised_from_real_messages() {
        let failed = |s: &str| GitError::Failed { code: Some(128), stderr: s.into() };
        assert!(failed("fatal: could not read Username for 'https://github.com': terminal prompts disabled").is_auth());
        assert!(failed("git@github.com: Permission denied (publickey).\nfatal: Could not read from remote repository.").is_auth());
        assert!(!failed("fatal: unable to access 'https://x.invalid/x.git/': Could not resolve host: x.invalid").is_auth());
        assert!(!failed("fatal: Not possible to fast-forward, aborting.").is_auth());
        assert!(!GitError::NotFound.is_auth());
        let msg = failed("terminal prompts disabled").user_message();
        assert!(msg.contains("Authenticate once in a terminal"), "{msg}");
        assert!(!failed("fatal: nope").user_message().contains("Authenticate"));
    }

    #[test]
    fn run_reports_failure_with_stderr() {
        let d = tempfile::tempdir().unwrap();
        match CliGit.run(d.path(), &["log"]) {
            Err(GitError::Failed { code, stderr }) => {
                assert_ne!(code, Some(0));
                assert!(!stderr.is_empty());
            }
            other => panic!("unexpected: {other:?}"),
        }
    }
}
