//! Branch listing and checkout.

use super::{Git, GitError};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BranchKind {
    Local,
    Remote,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    pub kind: BranchKind,
    /// `main` for local branches, `origin/main` for remote ones.
    pub name: String,
    pub is_head: bool,
    /// Contains the commit given to `list_branches` (always false when none was given).
    pub contains: bool,
    /// For a local branch: its upstream as `origin/main` (None if it has none).
    pub upstream: Option<String>,
}

/// Parses `%(refname)%1f%(HEAD)%1f%(upstream:short)` lines, skipping `<remote>/HEAD`.
pub fn parse_branches(text: &str) -> Vec<Branch> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split('\x1f');
            let refname = fields.next()?;
            let is_head = fields.next()?.trim() == "*";
            let upstream = fields.next().map(str::trim).filter(|u| !u.is_empty()).map(String::from);
            if let Some(n) = refname.strip_prefix("refs/heads/") {
                Some(Branch { kind: BranchKind::Local, name: n.to_string(), is_head, contains: false, upstream })
            } else {
                let n = refname.strip_prefix("refs/remotes/")?;
                (!n.ends_with("/HEAD")).then(|| Branch { kind: BranchKind::Remote, name: n.to_string(), is_head: false, contains: false, upstream: None })
            }
        })
        .collect()
}

/// Lists local and remote branches. With `contains`, each branch is flagged if the commit is reachable
/// from it (like `git branch -a --contains`). If that second query fails, nothing is flagged.
/// A remote branch that is the upstream of a local one is left out (picking either switches to the local
/// branch); the local branch is flagged if either of the two contains the commit.
pub fn list_branches(git: &dyn Git, repo: &Path, contains: Option<&str>) -> Result<Vec<Branch>, GitError> {
    let out = git.run(repo, &["for-each-ref", "--format=%(refname)%1f%(HEAD)%1f%(upstream:short)", "refs/heads", "refs/remotes"])?;
    let mut branches = parse_branches(&String::from_utf8_lossy(&out));
    if let Some(commit) = contains {
        let found = git.run(repo, &["for-each-ref", "--contains", commit, "--format=%(refname)", "refs/heads", "refs/remotes"]);
        if let Ok(found) = found {
            let found = String::from_utf8_lossy(&found);
            let names: std::collections::HashSet<&str> = found
                .lines()
                .filter_map(|l| l.strip_prefix("refs/heads/").or_else(|| l.strip_prefix("refs/remotes/")))
                .collect();
            for b in &mut branches {
                b.contains = names.contains(b.name.as_str());
            }
        }
    }
    let tracked: std::collections::HashSet<String> = branches.iter().filter_map(|b| b.upstream.clone()).collect();
    let remote_contains: std::collections::HashSet<String> = branches
        .iter()
        .filter(|b| b.kind == BranchKind::Remote && b.contains && tracked.contains(&b.name))
        .map(|b| b.name.clone())
        .collect();
    for b in &mut branches {
        if b.upstream.as_ref().is_some_and(|u| remote_contains.contains(u)) {
            b.contains = true;
        }
    }
    branches.retain(|b| !(b.kind == BranchKind::Remote && tracked.contains(&b.name)));
    Ok(branches)
}

/// Local branch name for a remote branch `origin/feat/x` -> `feat/x` (up to the first `/`).
pub fn local_name_of_remote(remote_branch: &str) -> &str {
    remote_branch.split_once('/').map_or(remote_branch, |(_, rest)| rest)
}

/// Switches to `branch`. For a remote branch with no local counterpart in `locals`, creates a
/// tracking branch. Uncommitted changes that block the switch make git fail; its message is returned as-is.
pub fn checkout(git: &dyn Git, repo: &Path, branch: &Branch, locals: &[String]) -> Result<String, GitError> {
    let target = match branch.kind {
        BranchKind::Local => {
            git.run(repo, &["switch", &branch.name])?;
            branch.name.clone()
        }
        BranchKind::Remote => {
            let local = local_name_of_remote(&branch.name);
            if locals.iter().any(|l| l == local) {
                git.run(repo, &["switch", local])?;
            } else {
                git.run(repo, &["switch", "--track", &branch.name])?;
            }
            local.to_string()
        }
    };
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testutil::*;
    use crate::git::CliGit;

    #[test]
    fn parse_skips_remote_head_and_marks_current() {
        let text = "refs/heads/main\x1f*\x1forigin/main\nrefs/heads/feat/x\x1f \x1f\nrefs/remotes/origin/HEAD\x1f \x1f\nrefs/remotes/origin/main\x1f \x1f\n";
        let b = parse_branches(text);
        assert_eq!(b.len(), 3);
        assert!(b[0].is_head && b[0].kind == BranchKind::Local);
        assert_eq!(b[0].upstream.as_deref(), Some("origin/main"));
        assert_eq!(b[1].upstream, None);
        assert_eq!(b[1].name, "feat/x");
        assert_eq!(b[2], Branch { kind: BranchKind::Remote, name: "origin/main".into(), is_head: false, contains: false, upstream: None });
    }

    #[test]
    fn contains_flags_exactly_the_branches_that_have_the_commit() {
        // main: base -> m1;  side (local) and origin/feat/x branch off base;  only side has s1.
        let (_d, _r, work) = setup();
        let base = git(&work, &["rev-parse", "HEAD"]).trim().to_string();
        commit(&work, "m1");
        git(&work, &["switch", "-q", "-c", "side", &base]);
        commit(&work, "s1");
        let s1 = git(&work, &["rev-parse", "HEAD"]).trim().to_string();
        git(&work, &["switch", "-q", "main"]);

        let flagged = |commit: Option<&str>| -> Vec<String> {
            let mut v: Vec<String> = list_branches(&CliGit, &work, commit)
                .unwrap()
                .into_iter()
                .filter(|b| b.contains)
                .map(|b| b.name)
                .collect();
            v.sort();
            v
        };
        assert!(flagged(None).is_empty());
        assert_eq!(flagged(Some(&s1)), vec!["side"]);
        // base is an ancestor of every branch here, local and remote alike
        // (origin/main is left out: it is main's upstream)
        assert_eq!(flagged(Some(&base)), vec!["main", "origin/feat/x", "side"]);
        // an invalid commit is not an error: nothing gets flagged
        assert!(flagged(Some("not-a-commit")).is_empty());
    }

    #[test]
    fn upstream_remote_is_hidden_and_its_containment_goes_to_the_local_branch() {
        // main tracks origin/main. A peer pushes p1 to origin/main; after fetch only origin/main has p1.
        let (d, _r, work) = setup();
        let remote = d.path().join("remote.git");
        git(d.path(), &["clone", "-q", remote.to_str().unwrap(), "peer"]);
        let peer = d.path().join("peer");
        commit(&peer, "p1");
        git(&peer, &["push", "-q", "origin", "main"]);
        let p1 = git(&peer, &["rev-parse", "HEAD"]).trim().to_string();
        git(&work, &["fetch", "-q", "--all"]);

        let b = list_branches(&CliGit, &work, Some(&p1)).unwrap();
        let names: Vec<_> = b.iter().map(|b| b.name.as_str()).collect();
        assert!(!names.contains(&"origin/main"), "{names:?}");
        assert!(names.contains(&"origin/feat/x"), "remote-only branches stay: {names:?}");
        let main = b.iter().find(|b| b.name == "main").unwrap();
        assert!(main.contains, "origin/main has p1, so main is flagged");
        assert!(!b.iter().find(|b| b.name == "origin/feat/x").unwrap().contains);
    }

    #[test]
    fn remote_with_same_name_but_not_the_upstream_is_kept() {
        let (_d, _r, work) = setup();
        git(&work, &["branch", "-q", "feat/x", "main"]); // local feat/x, no upstream
        let b = list_branches(&CliGit, &work, None).unwrap();
        assert!(b.iter().any(|b| b.name == "origin/feat/x"));
        assert!(b.iter().any(|b| b.name == "feat/x"));
    }

    #[test]
    fn remote_to_local_name() {
        assert_eq!(local_name_of_remote("origin/feat/x"), "feat/x");
        assert_eq!(local_name_of_remote("origin/main"), "main");
    }

    /// bare remote + clone, with a branch that exists only on the remote
    fn setup() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let remote = d.path().join("remote.git");
        let work = d.path().join("work");
        git(d.path(), &["init", "-q", "--bare", "-b", "main", "remote.git"]);
        git(d.path(), &["clone", "-q", "remote.git", "work"]);
        commit(&work, "base");
        git(&work, &["push", "-q", "origin", "main"]);
        git(&work, &["switch", "-q", "-c", "feat/x"]);
        commit(&work, "on feat");
        git(&work, &["push", "-q", "origin", "feat/x"]);
        git(&work, &["switch", "-q", "main"]);
        git(&work, &["branch", "-q", "-D", "feat/x"]);
        git(&work, &["fetch", "-q", "--all"]);
        (d, remote, work)
    }

    #[test]
    fn lists_local_and_remote_branches() {
        let (_d, _r, work) = setup();
        let b = list_branches(&CliGit, &work, None).unwrap();
        let names: Vec<_> = b.iter().map(|b| (b.kind, b.name.as_str(), b.is_head)).collect();
        assert!(names.contains(&(BranchKind::Local, "main", true)));
        assert!(names.contains(&(BranchKind::Remote, "origin/feat/x", false)));
        assert!(!names.iter().any(|(_, n, _)| n.ends_with("/HEAD")));
    }

    #[test]
    fn checkout_remote_creates_tracking_branch_then_reuses_it() {
        let (_d, _r, work) = setup();
        let remote_branch = Branch { kind: BranchKind::Remote, name: "origin/feat/x".into(), is_head: false, contains: false, upstream: None };
        let name = checkout(&CliGit, &work, &remote_branch, &["main".to_string()]).unwrap();
        assert_eq!(name, "feat/x");
        assert_eq!(git(&work, &["rev-parse", "--abbrev-ref", "HEAD"]).trim(), "feat/x");
        assert_eq!(git(&work, &["rev-parse", "--abbrev-ref", "feat/x@{upstream}"]).trim(), "origin/feat/x");

        git(&work, &["switch", "-q", "main"]);
        // Now a local branch exists: it is switched to rather than re-created.
        checkout(&CliGit, &work, &remote_branch, &["main".to_string(), "feat/x".to_string()]).unwrap();
        assert_eq!(git(&work, &["rev-parse", "--abbrev-ref", "HEAD"]).trim(), "feat/x");
    }

    #[test]
    fn checkout_fails_with_git_message_when_changes_conflict() {
        let d = init_repo();
        let p = d.path();
        std::fs::write(p.join("f.txt"), "one\n").unwrap();
        git(p, &["add", "f.txt"]);
        commit(p, "base");
        git(p, &["switch", "-q", "-c", "other"]);
        std::fs::write(p.join("f.txt"), "two\n").unwrap();
        git(p, &["commit", "-q", "-am", "change"]);
        git(p, &["switch", "-q", "main"]);
        std::fs::write(p.join("f.txt"), "local edit\n").unwrap();

        let other = Branch { kind: BranchKind::Local, name: "other".into(), is_head: false, contains: false, upstream: None };
        match checkout(&CliGit, p, &other, &[]) {
            Err(GitError::Failed { stderr, .. }) => assert!(stderr.contains("f.txt"), "{stderr}"),
            r => panic!("expected failure, got {r:?}"),
        }
        assert_eq!(git(p, &["rev-parse", "--abbrev-ref", "HEAD"]).trim(), "main");
    }
}
