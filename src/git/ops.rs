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
}
