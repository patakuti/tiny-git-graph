//! Pure parsing of `git log` output.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefLabel {
    Head,
    LocalBranch(String),
    RemoteBranch(String),
    Tag(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    pub id: String,
    pub parents: Vec<String>,
    pub refs: Vec<RefLabel>,
    pub author: String,
    /// "YYYY-MM-DD HH:MM" in local time, formatted by git.
    pub date: String,
    pub subject: String,
}

impl Commit {
    pub fn is_head(&self) -> bool {
        self.refs.contains(&RefLabel::Head)
    }
}

pub const FIELD_SEP: char = '\x1f';
pub const RECORD_SEP: char = '\x1e';

/// Parses the `%D` decoration list produced with `--decorate=full`.
pub fn parse_refs(decorations: &str) -> Vec<RefLabel> {
    let mut out = Vec::new();
    for item in decorations.split(", ").map(str::trim).filter(|s| !s.is_empty()) {
        if let Some(target) = item.strip_prefix("HEAD -> ") {
            out.push(RefLabel::Head);
            if let Some(b) = target.strip_prefix("refs/heads/") {
                out.push(RefLabel::LocalBranch(b.to_string()));
            }
        } else if item == "HEAD" {
            out.push(RefLabel::Head);
        } else if let Some(t) = item.strip_prefix("tag: refs/tags/") {
            out.push(RefLabel::Tag(t.to_string()));
        } else if let Some(b) = item.strip_prefix("refs/heads/") {
            out.push(RefLabel::LocalBranch(b.to_string()));
        } else if let Some(b) = item.strip_prefix("refs/remotes/") {
            // `origin/HEAD` is noise.
            if !b.ends_with("/HEAD") {
                out.push(RefLabel::RemoteBranch(b.to_string()));
            }
        }
    }
    out
}

/// Parses output of the format `%H %P %D %an %ad %s` joined by FIELD_SEP, records ended by RECORD_SEP.
pub fn parse_log(text: &str) -> Vec<Commit> {
    text.split(RECORD_SEP)
        .filter_map(|rec| {
            let rec = rec.trim_start_matches('\n');
            if rec.is_empty() {
                return None;
            }
            let f: Vec<&str> = rec.split(FIELD_SEP).collect();
            if f.len() < 6 {
                return None;
            }
            Some(Commit {
                id: f[0].to_string(),
                parents: f[1].split_whitespace().map(String::from).collect(),
                refs: parse_refs(f[2]),
                author: f[3].to_string(),
                date: f[4].to_string(),
                subject: f[5].to_string(),
            })
        })
        .collect()
}

/// Most diff lines kept for one file; the rest is cut and flagged.
pub const MAX_DIFF_LINES: usize = 5000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Copied,
    TypeChanged,
    Other(char),
}

impl FileStatus {
    pub fn letter(self) -> char {
        match self {
            FileStatus::Added => 'A',
            FileStatus::Modified => 'M',
            FileStatus::Deleted => 'D',
            FileStatus::Renamed => 'R',
            FileStatus::Copied => 'C',
            FileStatus::TypeChanged => 'T',
            FileStatus::Other(c) => c,
        }
    }

    fn from_letter(c: char) -> Self {
        match c {
            'A' => FileStatus::Added,
            'M' => FileStatus::Modified,
            'D' => FileStatus::Deleted,
            'R' => FileStatus::Renamed,
            'C' => FileStatus::Copied,
            'T' => FileStatus::TypeChanged,
            c => FileStatus::Other(c),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    pub status: FileStatus,
    /// New path (the old path for a deletion).
    pub path: String,
    /// Source of a rename or copy.
    pub old_path: Option<String>,
    /// Added / deleted line counts; `None` for a binary file.
    pub added: Option<u32>,
    pub deleted: Option<u32>,
}

impl FileChange {
    /// "old -> new" for renames and copies, the path otherwise.
    pub fn label(&self) -> String {
        match &self.old_path {
            Some(old) => format!("{old} -> {}", self.path),
            None => self.path.clone(),
        }
    }
}

/// Parses `git diff-tree -r -M -z --raw --numstat`: all raw records first, then all numstat records, in
/// the same order.
///   raw:     `:<mode> <mode> <oid> <oid> <status>\0<path>\0`  (R / C: `<old>\0<new>\0`)
///   numstat: `<added>\t<deleted>\t<path>\0`                  (R / C: `...\t\0<old>\0<new>\0`, binary: `-`)
pub fn parse_diff_tree(out: &[u8]) -> Vec<FileChange> {
    let text = String::from_utf8_lossy(out);
    let tok: Vec<&str> = text.split('\0').collect();
    let mut raws: Vec<(FileStatus, String, Option<String>)> = Vec::new();
    let mut stats: Vec<(Option<u32>, Option<u32>)> = Vec::new();
    let mut i = 0;
    while i < tok.len() {
        let t = tok[i];
        i += 1;
        if let Some(meta) = t.strip_prefix(':') {
            let letter = meta.split(' ').last().and_then(|s| s.chars().next()).unwrap_or('?');
            let status = FileStatus::from_letter(letter);
            if matches!(status, FileStatus::Renamed | FileStatus::Copied) {
                let old = tok.get(i).copied().unwrap_or("").to_string();
                let new = tok.get(i + 1).copied().unwrap_or("").to_string();
                i += 2;
                raws.push((status, new, Some(old)));
            } else {
                let path = tok.get(i).copied().unwrap_or("").to_string();
                i += 1;
                raws.push((status, path, None));
            }
        } else if t.matches('\t').count() >= 2 {
            let mut f = t.splitn(3, '\t');
            let added = f.next().and_then(|s| s.parse().ok());
            let deleted = f.next().and_then(|s| s.parse().ok());
            if f.next() == Some("") {
                i += 2; // rename / copy: the paths follow as separate records
            }
            stats.push((added, deleted));
        }
    }
    raws.into_iter()
        .enumerate()
        .map(|(n, (status, path, old_path))| {
            let (added, deleted) = stats.get(n).copied().unwrap_or((None, None));
            FileChange { status, path, old_path, added, deleted }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffKind {
    Hunk,
    Add,
    Del,
    Context,
    Meta,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileDiff {
    pub lines: Vec<DiffLine>,
    pub binary: bool,
    pub truncated: bool,
}

/// Header lines worth showing when a file has no hunk (mode change, pure rename, empty file).
const META_PREFIXES: &[&str] = &[
    "old mode", "new mode", "new file mode", "deleted file mode", "rename from", "rename to", "similarity index",
];

fn display_line(s: &str) -> String {
    s.trim_end_matches('\r').replace('\t', "    ")
}

/// Parses the patch of one file (`git diff-tree -p`). The `diff --git` ... `+++` header is dropped; the lines
/// from the first `@@` on are classified by their first character.
pub fn parse_diff_body(text: &str, max_lines: usize) -> FileDiff {
    let mut d = FileDiff::default();
    // Header lines seen before the first hunk; kept only when the file has no hunk at all.
    let mut pre_meta = Vec::new();
    let mut in_hunks = false;
    for line in text.lines() {
        if !in_hunks {
            if line.starts_with("@@") {
                in_hunks = true;
            } else {
                if line.starts_with("Binary files ") || line == "GIT binary patch" {
                    d.binary = true;
                } else if META_PREFIXES.iter().any(|p| line.starts_with(p)) {
                    pre_meta.push(DiffLine { kind: DiffKind::Meta, text: line.to_string() });
                }
                continue;
            }
        }
        if d.lines.len() >= max_lines {
            d.truncated = true;
            break;
        }
        let kind = match line.chars().next() {
            Some('@') => DiffKind::Hunk,
            Some('+') => DiffKind::Add,
            Some('-') => DiffKind::Del,
            Some('\\') => DiffKind::Meta,
            _ => DiffKind::Context,
        };
        d.lines.push(DiffLine { kind, text: display_line(line) });
    }
    if d.binary {
        d.lines.clear(); // only "Binary" is shown; the header lines would be noise
    } else if d.lines.is_empty() {
        d.lines = pre_meta;
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refs_head_branch_remote_tag() {
        let r = parse_refs(
            "HEAD -> refs/heads/main, tag: refs/tags/v1, refs/remotes/origin/main, refs/remotes/origin/HEAD, refs/heads/feat/x",
        );
        assert_eq!(
            r,
            vec![
                RefLabel::Head,
                RefLabel::LocalBranch("main".into()),
                RefLabel::Tag("v1".into()),
                RefLabel::RemoteBranch("origin/main".into()),
                RefLabel::LocalBranch("feat/x".into()),
            ]
        );
    }

    #[test]
    fn refs_detached_head_and_empty() {
        assert_eq!(parse_refs("HEAD"), vec![RefLabel::Head]);
        assert!(parse_refs("").is_empty());
    }

    #[test]
    fn log_records_with_merge_and_japanese() {
        let text = "aaa\x1fbbb ccc\x1fHEAD -> refs/heads/main\x1f山田\x1f2026-10-23 10:00\x1fマージ\x1e\n\
                    bbb\x1f\x1f\x1f\x1fx\x1f2026-10-22 09:00\x1froot\x1e\n";
        let c = parse_log(text);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].parents, vec!["bbb", "ccc"]);
        assert_eq!(c[0].subject, "マージ");
        assert_eq!(c[0].author, "山田");
        assert!(c[0].is_head());
        assert!(c[1].parents.is_empty());
        assert!(!c[1].is_head());
    }

    fn change(status: FileStatus, path: &str, old: Option<&str>, a: Option<u32>, d: Option<u32>) -> FileChange {
        FileChange { status, path: path.into(), old_path: old.map(String::from), added: a, deleted: d }
    }

    #[test]
    fn diff_tree_plain_added_deleted_and_binary() {
        let out = ":100644 100644 aaa bbb M\0src/a.rs\0:000000 100644 000 ccc A\0new file.txt\0\
:100644 000000 ddd 000 D\0gone.md\0:100644 100644 eee fff M\0img.png\0\
3\t1\tsrc/a.rs\05\t0\tnew file.txt\00\t7\tgone.md\0-\t-\timg.png\0"
            .as_bytes();
        assert_eq!(
            parse_diff_tree(out),
            vec![
                change(FileStatus::Modified, "src/a.rs", None, Some(3), Some(1)),
                change(FileStatus::Added, "new file.txt", None, Some(5), Some(0)),
                change(FileStatus::Deleted, "gone.md", None, Some(0), Some(7)),
                change(FileStatus::Modified, "img.png", None, None, None),
            ]
        );
    }

    #[test]
    fn diff_tree_rename_keeps_later_records_aligned_and_japanese_paths() {
        // Measured with git: the numstat record of a rename has an empty path and is followed by old and new.
        let out = ":100644 100644 aaa bbb R082\0a.txt\0日本 語.txt\0:100644 100644 ccc ddd M\0b.bin\0\
1\t0\t\0a.txt\0日本 語.txt\0-\t-\tb.bin\0"
            .as_bytes();
        assert_eq!(
            parse_diff_tree(out),
            vec![
                change(FileStatus::Renamed, "日本 語.txt", Some("a.txt"), Some(1), Some(0)),
                change(FileStatus::Modified, "b.bin", None, None, None),
            ]
        );
        assert_eq!(parse_diff_tree(out)[0].label(), "a.txt -> 日本 語.txt");
    }

    #[test]
    fn diff_tree_empty_output_and_unknown_status() {
        assert!(parse_diff_tree(b"").is_empty());
        let out = ":100644 100644 a b X\0p\01\t1\tp\0".as_bytes();
        assert_eq!(parse_diff_tree(out)[0].status, FileStatus::Other('X'));
        assert_eq!(FileStatus::Other('X').letter(), 'X');
    }

    #[test]
    fn diff_body_drops_header_and_classifies_lines() {
        let text = "diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -1,3 +1,3 @@ fn f()\n ctx\n-old\n+new\n\\ No newline at end of file\n";
        let d = parse_diff_body(text, 100);
        let kinds: Vec<_> = d.lines.iter().map(|l| l.kind).collect();
        assert_eq!(kinds, vec![DiffKind::Hunk, DiffKind::Context, DiffKind::Del, DiffKind::Add, DiffKind::Meta]);
        assert_eq!(d.lines[2].text, "-old");
        assert!(!d.binary && !d.truncated);
    }

    #[test]
    fn diff_body_binary_and_mode_only_and_rename_only() {
        let bin = parse_diff_body("diff --git a/b b/b\nindex 1..2 100644\nBinary files a/b and b/b differ\n", 100);
        assert!(bin.binary && bin.lines.is_empty());
        let new_bin = parse_diff_body("diff --git a/b b/b\nnew file mode 100644\nindex 0..2\nBinary files /dev/null and b/b differ\n", 100);
        assert!(new_bin.binary && new_bin.lines.is_empty());
        let added = parse_diff_body("diff --git a/x b/x\nnew file mode 100644\nindex 0..1\n--- /dev/null\n+++ b/x\n@@ -0,0 +1 @@\n+x\n", 100);
        assert_eq!(added.lines.len(), 2, "with a hunk the header lines are not shown: {:?}", added.lines);
        let mode = parse_diff_body("diff --git a/x b/x\nold mode 100644\nnew mode 100755\n", 100);
        assert_eq!(mode.lines.len(), 2);
        assert!(mode.lines.iter().all(|l| l.kind == DiffKind::Meta));
        let ren = parse_diff_body("diff --git a/a b/b\nsimilarity index 100%\nrename from a\nrename to b\n", 100);
        assert_eq!(ren.lines.len(), 3);
        assert!(parse_diff_body("", 100).lines.is_empty());
    }

    #[test]
    fn diff_body_expands_tabs_strips_cr_and_truncates() {
        let d = parse_diff_body("@@ -1 +1 @@\n+\tindented\r\n", 100);
        assert_eq!(d.lines[1].text, "+    indented");
        let long: String = std::iter::once("@@ -1 +1 @@\n".to_string()).chain((0..10).map(|i| format!("+l{i}\n"))).collect();
        let t = parse_diff_body(&long, 4);
        assert_eq!(t.lines.len(), 4);
        assert!(t.truncated);
        assert!(!parse_diff_body(&long, 11).truncated);
    }
}
