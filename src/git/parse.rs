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
}
