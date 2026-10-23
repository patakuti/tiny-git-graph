//! Loading commit history via a single `git log` invocation.

use super::parse::{parse_log, Commit};
use super::{Git, GitError};
use std::path::Path;

pub struct Page {
    pub commits: Vec<Commit>,
    /// True if the page was full, i.e. more commits may follow.
    pub has_more: bool,
}

/// Loads `page_size` commits of all refs, skipping the first `offset`.
pub fn load_page(git: &dyn Git, repo: &Path, offset: usize, page_size: usize) -> Result<Page, GitError> {
    let skip = format!("--skip={offset}");
    let count = format!("-n{page_size}");
    let out = git.run(
        repo,
        &[
            "-c", "log.showSignature=false",
            "log", "--all", "--date-order", "--decorate=full", "--no-color",
            "--date=format-local:%Y-%m-%d %H:%M",
            "--format=%H%x1f%P%x1f%D%x1f%an%x1f%ad%x1f%s%x1e",
            &skip, &count,
        ],
    )?;
    let commits = parse_log(&String::from_utf8_lossy(&out));
    let has_more = commits.len() == page_size;
    Ok(Page { commits, has_more })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::testutil::*;
    use crate::git::CliGit;

    #[test]
    fn pages_and_merge_parents() {
        let d = init_repo();
        let p = d.path();
        commit(p, "base");
        git(p, &["switch", "-q", "-c", "feat"]);
        commit(p, "日本語の件名");
        git(p, &["switch", "-q", "main"]);
        commit(p, "main work");
        git(p, &["merge", "-q", "--no-ff", "-m", "merge feat", "feat"]);

        let all = load_page(&CliGit, p, 0, 100).unwrap();
        assert_eq!(all.commits.len(), 4);
        assert!(!all.has_more);
        assert_eq!(all.commits[0].subject, "merge feat");
        assert_eq!(all.commits[0].parents.len(), 2);
        assert!(all.commits[0].is_head());
        assert!(all.commits.iter().any(|c| c.subject == "日本語の件名"));

        let first = load_page(&CliGit, p, 0, 2).unwrap();
        let rest = load_page(&CliGit, p, 2, 2).unwrap();
        assert!(first.has_more);
        let joined: Vec<_> = first.commits.iter().chain(&rest.commits).map(|c| &c.id).collect();
        let expect: Vec<_> = all.commits.iter().map(|c| &c.id).collect();
        assert_eq!(joined, expect);
    }

    #[test]
    fn empty_repo_is_an_error_or_empty() {
        let d = init_repo();
        // `git log --all` on a repo with no commits succeeds with empty output.
        let page = load_page(&CliGit, d.path(), 0, 10).unwrap();
        assert!(page.commits.is_empty());
    }
}
