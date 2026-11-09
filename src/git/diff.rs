//! A commit's changed files and the diff of one file, against the first parent (the empty tree for a root
//! commit). Output formats were measured with git; see the design document (4.6).
//! `git show` is used rather than `git diff-tree` because `diff-tree` ignores `--first-parent` and prints the
//! diffs against every parent of a merge (measured).

use super::parse::{parse_diff_body, parse_diff_tree, FileChange, FileDiff, MAX_DIFF_LINES};
use super::{Git, GitError};
use std::path::Path;

pub struct CommitFiles {
    pub files: Vec<FileChange>,
    /// The commit message without its subject line, trimmed (may be empty).
    pub body: String,
}

/// Lists the files changed by `id`, and reads the message body.
pub fn commit_files(git: &dyn Git, repo: &Path, id: &str) -> Result<CommitFiles, GitError> {
    let out = git.run(
        repo,
        &[
            "-c", "core.quotepath=off",
            "show", "--format=", "-M", "-z", "--raw", "--numstat", "--no-color", "--first-parent", "-m", id,
        ],
    )?;
    let files = parse_diff_tree(&out);
    let msg = git.run(repo, &["-c", "i18n.logOutputEncoding=UTF-8", "show", "-s", "--format=%B", id])?;
    Ok(CommitFiles { files, body: message_body(&String::from_utf8_lossy(&msg)) })
}

/// Everything after the subject (the first paragraph is kept whole by git for a one-line subject).
fn message_body(message: &str) -> String {
    let mut lines = message.lines();
    lines.next(); // subject
    lines.collect::<Vec<_>>().join("\n").trim().to_string()
}

/// The patch of one file of `id`. A renamed or copied file passes its old path too; with only the new path
/// the source is out of range and git reports the file as added.
pub fn file_diff(git: &dyn Git, repo: &Path, id: &str, file: &FileChange) -> Result<FileDiff, GitError> {
    let mut args = vec![
        "-c", "core.quotepath=off",
        "show", "--format=", "-p", "-M", "--no-color", "--first-parent", "-m", id, "--", file.path.as_str(),
    ];
    if let Some(old) = &file.old_path {
        args.push(old.as_str());
    }
    let out = git.run(repo, &args)?;
    Ok(parse_diff_body(&String::from_utf8_lossy(&out), MAX_DIFF_LINES))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::parse::{DiffKind, FileStatus};
    use crate::git::testutil::*;
    use crate::git::CliGit;
    use std::fs;

    fn write(p: &Path, name: &str, text: &str) {
        fs::write(p.join(name), text).unwrap();
    }

    fn head(p: &Path) -> String {
        git(p, &["rev-parse", "HEAD"]).trim().to_string()
    }

    fn add_commit(p: &Path, msg: &str) {
        git(p, &["add", "-A"]);
        git(p, &["commit", "-q", "-m", msg]);
    }

    #[test]
    fn root_commit_lists_all_files_as_added() {
        let d = init_repo();
        let p = d.path();
        write(p, "a.txt", "one\ntwo\n");
        write(p, "日本 語.txt", "x\n");
        add_commit(p, "first\n\nbody line 1\nbody line 2");
        let id = head(p);
        let c = commit_files(&CliGit, p, &id).unwrap();
        assert_eq!(c.files.len(), 2);
        assert!(c.files.iter().all(|f| f.status == FileStatus::Added));
        assert!(c.files.iter().any(|f| f.path == "日本 語.txt" && f.added == Some(1)));
        assert_eq!(c.body, "body line 1\nbody line 2");
        let diff = file_diff(&CliGit, p, &id, &c.files[0]).unwrap();
        assert!(diff.lines.iter().any(|l| l.kind == DiffKind::Add));
    }

    #[test]
    fn modify_delete_and_diff_lines() {
        let d = init_repo();
        let p = d.path();
        write(p, "a.txt", "one\ntwo\nthree\n");
        write(p, "b.txt", "bye\n");
        add_commit(p, "base");
        write(p, "a.txt", "one\n2\nthree\n");
        fs::remove_file(p.join("b.txt")).unwrap();
        add_commit(p, "change");
        let id = head(p);
        let c = commit_files(&CliGit, p, &id).unwrap();
        assert_eq!(c.body, "");
        let a = c.files.iter().find(|f| f.path == "a.txt").unwrap();
        assert_eq!((a.status, a.added, a.deleted), (FileStatus::Modified, Some(1), Some(1)));
        let b = c.files.iter().find(|f| f.path == "b.txt").unwrap();
        assert_eq!(b.status, FileStatus::Deleted);
        let diff = file_diff(&CliGit, p, &id, a).unwrap();
        let texts: Vec<_> = diff.lines.iter().map(|l| (l.kind, l.text.as_str())).collect();
        assert!(texts.contains(&(DiffKind::Del, "-two")), "{texts:?}");
        assert!(texts.contains(&(DiffKind::Add, "+2")), "{texts:?}");
        assert_eq!(texts[0].0, DiffKind::Hunk);
    }

    #[test]
    fn merge_commit_is_diffed_against_the_first_parent() {
        let d = init_repo();
        let p = d.path();
        write(p, "base.txt", "base\n");
        add_commit(p, "base");
        git(p, &["switch", "-q", "-c", "feat"]);
        write(p, "feat.txt", "feat\n");
        add_commit(p, "feat work");
        git(p, &["switch", "-q", "main"]);
        write(p, "main.txt", "main\n");
        add_commit(p, "main work");
        git(p, &["merge", "-q", "--no-ff", "-m", "merge feat", "feat"]);
        let c = commit_files(&CliGit, p, &head(p)).unwrap();
        let names: Vec<_> = c.files.iter().map(|f| f.path.as_str()).collect();
        // Against the first parent (main) only the files that came from feat show up.
        assert_eq!(names, vec!["feat.txt"], "{names:?}");
    }

    #[test]
    fn rename_is_not_reported_as_an_addition() {
        let d = init_repo();
        let p = d.path();
        write(p, "a.txt", "1\n2\n3\n4\n5\n6\n");
        add_commit(p, "base");
        git(p, &["mv", "a.txt", "日本 語.txt"]);
        write(p, "日本 語.txt", "1\n2\n3\n4\n5\n6\n7\n");
        add_commit(p, "rename");
        let id = head(p);
        let c = commit_files(&CliGit, p, &id).unwrap();
        assert_eq!(c.files.len(), 1);
        let f = &c.files[0];
        assert_eq!((f.status, f.old_path.as_deref(), f.path.as_str()), (FileStatus::Renamed, Some("a.txt"), "日本 語.txt"));
        let diff = file_diff(&CliGit, p, &id, f).unwrap();
        let adds: Vec<_> = diff.lines.iter().filter(|l| l.kind == DiffKind::Add).collect();
        assert_eq!(adds.len(), 1, "only the new line is an addition: {:?}", diff.lines);
    }

    #[test]
    fn binary_files_have_no_counts_or_body() {
        let d = init_repo();
        let p = d.path();
        fs::write(p.join("b.bin"), [0u8, 1, 2, 3, 0, 255]).unwrap();
        add_commit(p, "bin");
        let id = head(p);
        let c = commit_files(&CliGit, p, &id).unwrap();
        assert_eq!((c.files[0].added, c.files[0].deleted), (None, None));
        let diff = file_diff(&CliGit, p, &id, &c.files[0]).unwrap();
        assert!(diff.binary && diff.lines.is_empty());
    }

    #[test]
    fn a_huge_patch_is_cut_at_the_line_limit() {
        let d = init_repo();
        let p = d.path();
        let text: String = (0..(MAX_DIFF_LINES + 500)).map(|i| format!("line {i}\n")).collect();
        write(p, "big.txt", &text);
        add_commit(p, "big");
        let id = head(p);
        let c = commit_files(&CliGit, p, &id).unwrap();
        assert_eq!(c.files[0].added, Some((MAX_DIFF_LINES + 500) as u32));
        let diff = file_diff(&CliGit, p, &id, &c.files[0]).unwrap();
        assert!(diff.truncated);
        assert_eq!(diff.lines.len(), MAX_DIFF_LINES);
    }

    #[test]
    fn empty_commit_has_no_files_and_bad_id_is_an_error() {
        let d = init_repo();
        let p = d.path();
        commit(p, "empty");
        let c = commit_files(&CliGit, p, &head(p)).unwrap();
        assert!(c.files.is_empty());
        assert!(commit_files(&CliGit, p, "0123456789abcdef0123456789abcdef01234567").is_err());
    }
}
