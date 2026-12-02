//! Remote operations. Authentication is whatever git itself is configured to use.

use super::{CancelToken, Git, GitError};
use std::path::Path;

pub fn fetch(git: &dyn Git, repo: &Path, cancel: Option<&CancelToken>) -> Result<String, GitError> {
    git.run_with(repo, &["fetch", "--all", "--prune"], cancel)?;
    Ok("Fetched all remotes".to_string())
}

#[derive(Debug, PartialEq, Eq)]
pub enum PullOutcome {
    FastForwarded,
    UpToDate,
    /// Nothing was run: the current branch has no upstream, or HEAD is detached.
    NoUpstream,
}

/// Fast-forward only: when history has diverged git refuses and changes nothing.
/// Does not set an upstream; a branch without one is left alone.
pub fn pull(git: &dyn Git, repo: &Path, cancel: Option<&CancelToken>) -> Result<PullOutcome, GitError> {
    match git.run_with(repo, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"], cancel) {
        Ok(_) => {}
        Err(GitError::Failed { .. }) => return Ok(PullOutcome::NoUpstream),
        Err(e) => return Err(e),
    }
    let out = git.run_with(repo, &["pull", "--ff-only"], cancel)?;
    Ok(if String::from_utf8_lossy(&out).contains("Already up to date") {
        PullOutcome::UpToDate
    } else {
        PullOutcome::FastForwarded
    })
}

#[derive(Debug, PartialEq, Eq)]
pub enum PushOutcome {
    /// Summary for the status bar.
    Pushed(String),
    /// Nothing to send, so git was not asked to push.
    UpToDate,
    /// The branch has no upstream. Nothing was run; the caller must ask before `push -u`.
    NeedsUpstream { branch: String, remote: String },
    /// Nothing was run; the text says why.
    Unavailable(String),
}

/// Pushes the current branch. Never forces: a rejected push is reported as git's own error.
/// Without an upstream nothing is pushed until `confirmed`; then `git push -u <remote> <branch>`.
pub fn push(git: &dyn Git, repo: &Path, confirmed: bool, cancel: Option<&CancelToken>) -> Result<PushOutcome, GitError> {
    let branch = match git.run_with(repo, &["symbolic-ref", "--short", "-q", "HEAD"], cancel) {
        Ok(out) => String::from_utf8_lossy(&out).trim().to_string(),
        Err(GitError::Failed { .. }) => return Ok(PushOutcome::Unavailable("Push unavailable: HEAD is detached".to_string())),
        Err(e) => return Err(e),
    };
    match git.run_with(repo, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"], cancel) {
        Ok(_) => {
            let ahead = git.run_with(repo, &["rev-list", "--count", "@{upstream}..HEAD"], cancel)?;
            if String::from_utf8_lossy(&ahead).trim() == "0" {
                return Ok(PushOutcome::UpToDate);
            }
            git.run_with(repo, &["push"], cancel)?;
            return Ok(PushOutcome::Pushed(format!("Pushed {branch}")));
        }
        Err(GitError::Failed { .. }) => {}
        Err(e) => return Err(e),
    }
    let remotes = git.run_with(repo, &["remote"], cancel)?;
    let remotes: Vec<String> = String::from_utf8_lossy(&remotes).lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let remote = if remotes.iter().any(|r| r == "origin") {
        "origin".to_string()
    } else if let [only] = remotes.as_slice() {
        only.clone()
    } else {
        let why = if remotes.is_empty() { "the repository has no remote" } else { "there are several remotes and none is origin" };
        return Ok(PushOutcome::Unavailable(format!("Push unavailable: {why}")));
    };
    if !confirmed {
        return Ok(PushOutcome::NeedsUpstream { branch, remote });
    }
    git.run_with(repo, &["push", "-u", &remote, &branch], cancel)?;
    Ok(PushOutcome::Pushed(format!("Pushed {branch} to {remote} (upstream set)")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testutil::*;
    use crate::git::CliGit;
    use std::path::PathBuf;

    /// remote.git, `work` (the repo under test) and `peer` (another clone used to advance the remote).
    pub(crate) struct Remote {
        pub _dir: tempfile::TempDir,
        pub work: PathBuf,
        pub peer: PathBuf,
    }

    pub(crate) fn remote() -> Remote {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().canonicalize().unwrap();
        git(&p, &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        git(&p, &["clone", "-q", "remote.git", "work"]);
        let work = p.join("work");
        commit(&work, "base");
        git(&work, &["push", "-q", "origin", "main"]);
        git(&p, &["clone", "-q", "remote.git", "peer"]);
        Remote { work, peer: p.join("peer"), _dir: d }
    }

    fn head(repo: &Path) -> String {
        git(repo, &["rev-parse", "HEAD"]).trim().to_string()
    }

    #[test]
    fn fetch_updates_remote_tracking_refs_only() {
        let r = remote();
        commit(&r.peer, "from peer");
        git(&r.peer, &["push", "-q", "origin", "main"]);
        let before = head(&r.work);
        fetch(&CliGit, &r.work, None).unwrap();
        assert_eq!(head(&r.work), before, "fetch must not move the checked out branch");
        assert_ne!(git(&r.work, &["rev-parse", "origin/main"]).trim(), before);
    }

    #[test]
    fn fetch_prunes_deleted_remote_branches() {
        let r = remote();
        git(&r.peer, &["push", "-q", "origin", "main:refs/heads/topic"]);
        fetch(&CliGit, &r.work, None).unwrap();
        assert!(git(&r.work, &["branch", "-r"]).contains("origin/topic"));
        git(&r.peer, &["push", "-q", "origin", ":topic"]);
        fetch(&CliGit, &r.work, None).unwrap();
        assert!(!git(&r.work, &["branch", "-r"]).contains("origin/topic"));
    }

    #[test]
    fn pull_fast_forwards_and_reports_up_to_date() {
        let r = remote();
        assert_eq!(pull(&CliGit, &r.work, None).unwrap(), PullOutcome::UpToDate);
        commit(&r.peer, "from peer");
        git(&r.peer, &["push", "-q", "origin", "main"]);
        assert_eq!(pull(&CliGit, &r.work, None).unwrap(), PullOutcome::FastForwarded);
        assert_eq!(head(&r.work), head(&r.peer));
    }

    #[test]
    fn pull_refuses_diverged_history_and_changes_nothing() {
        let r = remote();
        commit(&r.peer, "remote side");
        git(&r.peer, &["push", "-q", "origin", "main"]);
        commit(&r.work, "local side");
        let before = head(&r.work);
        match pull(&CliGit, &r.work, None) {
            Err(GitError::Failed { stderr, .. }) => assert!(stderr.contains("fast-forward"), "{stderr}"),
            other => panic!("expected failure, got {other:?}"),
        }
        assert_eq!(head(&r.work), before);
        assert!(!r.work.join(".git/MERGE_HEAD").exists(), "no merge may be started");
        assert!(git(&r.work, &["status", "--porcelain"]).trim().is_empty());
    }

    #[test]
    fn pull_is_not_attempted_on_detached_head() {
        let r = remote();
        git(&r.work, &["checkout", "-q", "--detach"]);
        assert_eq!(pull(&CliGit, &r.work, None).unwrap(), PullOutcome::NoUpstream);
    }

    #[test]
    fn pull_is_not_attempted_without_upstream_and_sets_none() {
        let r = remote();
        commit(&r.peer, "from peer");
        git(&r.peer, &["push", "-q", "origin", "main"]);
        git(&r.work, &["switch", "-q", "-c", "unpushed"]);
        let before = head(&r.work);
        assert_eq!(pull(&CliGit, &r.work, None).unwrap(), PullOutcome::NoUpstream);
        assert_eq!(head(&r.work), before);
        assert!(CliGit.run(&r.work, &["rev-parse", "--abbrev-ref", "unpushed@{upstream}"]).is_err(), "no upstream may be configured");
    }

    fn remote_head(r: &Remote, branch: &str) -> String {
        git(&r.peer, &["ls-remote", "origin", &format!("refs/heads/{branch}")]).split_whitespace().next().unwrap_or("").to_string()
    }

    #[test]
    fn push_sends_new_commits_to_the_upstream() {
        let r = remote();
        assert_eq!(push(&CliGit, &r.work, false, None).unwrap(), PushOutcome::UpToDate);
        commit(&r.work, "local");
        assert_eq!(push(&CliGit, &r.work, false, None).unwrap(), PushOutcome::Pushed("Pushed main".into()));
        assert_eq!(remote_head(&r, "main"), head(&r.work));
        assert_eq!(push(&CliGit, &r.work, false, None).unwrap(), PushOutcome::UpToDate);
    }

    #[test]
    fn push_without_upstream_asks_first_and_then_sets_it() {
        let r = remote();
        git(&r.work, &["switch", "-q", "-c", "topic"]);
        commit(&r.work, "on topic");
        assert_eq!(
            push(&CliGit, &r.work, false, None).unwrap(),
            PushOutcome::NeedsUpstream { branch: "topic".into(), remote: "origin".into() }
        );
        assert_eq!(remote_head(&r, "topic"), "", "nothing may be pushed before the confirmation");
        assert!(matches!(push(&CliGit, &r.work, true, None).unwrap(), PushOutcome::Pushed(m) if m.contains("upstream set")));
        assert_eq!(remote_head(&r, "topic"), head(&r.work));
        assert_eq!(git(&r.work, &["rev-parse", "--abbrev-ref", "topic@{upstream}"]).trim(), "origin/topic");
    }

    #[test]
    fn push_rejected_by_the_remote_is_an_error_and_never_forced() {
        let r = remote();
        commit(&r.peer, "remote side");
        git(&r.peer, &["push", "-q", "origin", "main"]);
        let theirs = remote_head(&r, "main");
        commit(&r.work, "local side");
        assert!(matches!(push(&CliGit, &r.work, false, None), Err(GitError::Failed { .. })));
        assert_eq!(remote_head(&r, "main"), theirs);
    }

    #[test]
    fn push_is_not_attempted_on_detached_head() {
        let r = remote();
        git(&r.work, &["checkout", "-q", "--detach"]);
        assert!(matches!(push(&CliGit, &r.work, true, None).unwrap(), PushOutcome::Unavailable(m) if m.contains("detached")));
    }

    #[test]
    fn push_picks_the_only_remote_and_refuses_when_it_cannot_choose() {
        let r = remote();
        git(&r.work, &["switch", "-q", "-c", "topic"]);
        git(&r.work, &["remote", "rename", "origin", "up"]);
        assert_eq!(
            push(&CliGit, &r.work, false, None).unwrap(),
            PushOutcome::NeedsUpstream { branch: "topic".into(), remote: "up".into() }
        );
        let url = git(&r.work, &["remote", "get-url", "up"]);
        git(&r.work, &["remote", "add", "second", url.trim()]);
        assert!(matches!(push(&CliGit, &r.work, true, None).unwrap(), PushOutcome::Unavailable(m) if m.contains("several")));
        git(&r.work, &["remote", "remove", "up"]);
        git(&r.work, &["remote", "remove", "second"]);
        assert!(matches!(push(&CliGit, &r.work, true, None).unwrap(), PushOutcome::Unavailable(m) if m.contains("no remote")));
    }
}
