//! Branch and working tree state from a single `git status`. Read-only.

use super::{Git, GitError};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upstream {
    None,
    /// An upstream is configured but its remote-tracking branch no longer exists.
    Gone(String),
    Tracking { name: String, ahead: usize, behind: usize },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkStatus {
    /// None: HEAD is detached.
    pub branch: Option<String>,
    pub upstream: Upstream,
    /// Tracked files with staged or unstaged changes (renames included).
    pub changed: usize,
    pub untracked: usize,
    pub conflicted: usize,
}

impl WorkStatus {
    pub fn is_clean(&self) -> bool {
        self.changed + self.untracked + self.conflicted == 0
    }
}

/// `--no-optional-locks`: do not write the index, so a git command the user runs elsewhere is not disturbed.
pub fn load_status(git: &dyn Git, repo: &Path) -> Result<WorkStatus, GitError> {
    let out = git.run(repo, &["--no-optional-locks", "status", "--porcelain=v2", "--branch"])?;
    Ok(parse_status(&String::from_utf8_lossy(&out)))
}

/// Parses `git status --porcelain=v2 --branch`.
pub fn parse_status(text: &str) -> WorkStatus {
    let mut s = WorkStatus { branch: None, upstream: Upstream::None, changed: 0, untracked: 0, conflicted: 0 };
    let mut upstream_name: Option<String> = None;
    let mut ab: Option<(usize, usize)> = None;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("# branch.head ") {
            s.branch = (rest != "(detached)").then(|| rest.to_string());
        } else if let Some(rest) = line.strip_prefix("# branch.upstream ") {
            upstream_name = Some(rest.to_string());
        } else if let Some(rest) = line.strip_prefix("# branch.ab ") {
            let mut it = rest.split_whitespace();
            let ahead = it.next().and_then(|v| v.strip_prefix('+')).and_then(|v| v.parse().ok());
            let behind = it.next().and_then(|v| v.strip_prefix('-')).and_then(|v| v.parse().ok());
            ab = ahead.zip(behind);
        } else if line.starts_with("1 ") || line.starts_with("2 ") {
            s.changed += 1;
        } else if line.starts_with("u ") {
            s.conflicted += 1;
        } else if line.starts_with("? ") {
            s.untracked += 1;
        }
    }
    // The ahead / behind line is missing when the upstream branch is gone.
    s.upstream = match (upstream_name, ab) {
        (Some(name), Some((ahead, behind))) => Upstream::Tracking { name, ahead, behind },
        (Some(name), None) => Upstream::Gone(name),
        (None, _) => Upstream::None,
    };
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testutil::*;
    use crate::git::CliGit;
    use std::path::PathBuf;

    struct Setup {
        _dir: tempfile::TempDir,
        work: PathBuf,
    }

    /// `work` on main with one pushed commit, tracking origin/main.
    fn setup() -> Setup {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().canonicalize().unwrap();
        git(&p, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        git(&p, &["clone", "-q", "remote.git", "work"]);
        let work = p.join("work");
        commit(&work, "base");
        git(&work, &["push", "-q", "origin", "main"]);
        Setup { _dir: d, work }
    }

    fn status(s: &Setup) -> WorkStatus {
        load_status(&CliGit, &s.work).unwrap()
    }

    #[test]
    fn clean_branch_in_sync_with_its_upstream() {
        let s = setup();
        let st = status(&s);
        assert_eq!(st.branch.as_deref(), Some("main"));
        assert_eq!(st.upstream, Upstream::Tracking { name: "origin/main".into(), ahead: 0, behind: 0 });
        assert!(st.is_clean());
    }

    #[test]
    fn counts_changed_untracked_and_renamed_files() {
        let s = setup();
        std::fs::write(s.work.join("a.txt"), "a").unwrap();
        std::fs::write(s.work.join("b.txt"), "b").unwrap();
        git(&s.work, &["add", "."]);
        git(&s.work, &["commit", "-q", "-m", "files"]);
        std::fs::write(s.work.join("a.txt"), "changed").unwrap(); // unstaged
        git(&s.work, &["mv", "b.txt", "c.txt"]); // staged rename
        std::fs::write(s.work.join("new1"), "").unwrap();
        std::fs::write(s.work.join("new2"), "").unwrap();
        let st = status(&s);
        assert_eq!((st.changed, st.untracked, st.conflicted), (2, 2, 0));
        assert!(!st.is_clean());
    }

    #[test]
    fn ahead_and_behind_are_counted_against_the_upstream() {
        let s = setup();
        let peer = s.work.parent().unwrap().join("peer");
        git(s.work.parent().unwrap(), &["clone", "-q", "remote.git", "peer"]);
        commit(&peer, "p1");
        commit(&peer, "p2");
        git(&peer, &["push", "-q", "origin", "main"]);
        commit(&s.work, "mine");
        git(&s.work, &["fetch", "-q"]);
        assert_eq!(status(&s).upstream, Upstream::Tracking { name: "origin/main".into(), ahead: 1, behind: 2 });
    }

    #[test]
    fn branch_without_upstream_and_with_a_deleted_one() {
        let s = setup();
        git(&s.work, &["switch", "-q", "-c", "topic"]);
        assert_eq!(status(&s).upstream, Upstream::None);
        git(&s.work, &["push", "-q", "-u", "origin", "topic"]);
        git(&s.work, &["push", "-q", "origin", ":topic"]);
        git(&s.work, &["fetch", "-q", "--prune"]);
        let st = status(&s);
        assert_eq!(st.branch.as_deref(), Some("topic"));
        assert_eq!(st.upstream, Upstream::Gone("origin/topic".into()));
    }

    #[test]
    fn detached_head_has_no_branch() {
        let s = setup();
        git(&s.work, &["checkout", "-q", "--detach"]);
        let st = status(&s);
        assert_eq!(st.branch, None);
        assert_eq!(st.upstream, Upstream::None);
    }

    #[test]
    fn merge_conflicts_are_counted() {
        let s = setup();
        std::fs::write(s.work.join("f"), "base\n").unwrap();
        git(&s.work, &["add", "f"]);
        git(&s.work, &["commit", "-q", "-m", "f"]);
        git(&s.work, &["switch", "-q", "-c", "other"]);
        std::fs::write(s.work.join("f"), "other\n").unwrap();
        git(&s.work, &["commit", "-q", "-am", "other"]);
        git(&s.work, &["switch", "-q", "main"]);
        std::fs::write(s.work.join("f"), "main\n").unwrap();
        git(&s.work, &["commit", "-q", "-am", "main"]);
        // The merge stops at the conflict (non-zero exit). It needs an identity to get that far.
        let _ = command(&s.work, &["merge", "other"]).output().unwrap();
        assert_eq!(status(&s).conflicted, 1);
    }
}
