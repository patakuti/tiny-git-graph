//! Finding repositories under the configured roots, caching the result and ordering it by recent use.

use crate::state::{write_toml, Recent};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

const SKIPPED_DIRS: &[&str] = &["node_modules", "target"];

fn is_repo(dir: &Path) -> bool {
    dir.join(".git").exists()
}

/// The nearest ancestor of `path` (or itself) that contains `.git`.
pub fn find_root(path: &Path) -> Option<PathBuf> {
    let path = path.canonicalize().ok()?;
    path.ancestors().find(|p| is_repo(p)).map(|p| strip_verbatim(p))
}

/// On Windows `canonicalize` returns `\\?\C:\...`; drop the prefix so paths read normally and
/// match the ones typed in the config. UNC (`\\?\UNC\...`) and other forms are left alone.
pub fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    match s.strip_prefix(r"\\?\") {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => p.to_path_buf(),
    }
}

/// Collects repositories below `dir`, going at most `depth` levels down. A repository is a leaf:
/// its subfolders are not searched. Hidden folders and symlinks are not entered.
fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if is_repo(dir) {
        out.push(dir.to_path_buf());
        return;
    }
    if depth == 0 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') || SKIPPED_DIRS.contains(&name.as_ref()) {
            continue;
        }
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            walk(&e.path(), depth - 1, out);
        }
    }
}

/// Scans `roots` and merges in directly registered `extra` repositories that still exist.
pub fn discover(roots: &[PathBuf], extra: &[PathBuf], depth: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for r in roots {
        walk(r, depth, &mut found);
    }
    found.extend(extra.iter().filter(|p| is_repo(p)).cloned());
    found.sort();
    found.dedup();
    found
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Cache {
    pub repos: Vec<String>,
}

impl Cache {
    /// None if there is no usable cache (so the caller knows to scan).
    pub fn load(path: &Path) -> Option<Vec<PathBuf>> {
        let text = std::fs::read_to_string(path).ok()?;
        let c: Cache = toml::from_str(&text).ok()?;
        Some(c.repos.into_iter().map(PathBuf::from).collect())
    }

    pub fn save(path: &Path, repos: &[PathBuf]) -> io::Result<()> {
        let c = Cache { repos: repos.iter().map(|p| p.to_string_lossy().into_owned()).collect() };
        write_toml(path, &c)
    }
}

/// Recently used repositories first (newest first), the rest by path. Recently used repositories
/// that are missing from `repos` (e.g. opened via a command-line argument) are included if they still exist.
pub fn order(repos: &[PathBuf], recent: &[Recent]) -> Vec<PathBuf> {
    let used: HashMap<&str, u64> = recent.iter().map(|r| (r.path.as_str(), r.used)).collect();
    let mut all: Vec<PathBuf> = repos.to_vec();
    all.extend(recent.iter().map(|r| PathBuf::from(&r.path)).filter(|p| is_repo(p)));
    all.sort();
    all.dedup();
    all.sort_by_key(|p| std::cmp::Reverse(used.get(p.to_string_lossy().as_ref()).copied()));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn mkrepo(p: &Path) {
        fs::create_dir_all(p.join(".git")).unwrap();
    }

    #[test]
    fn scan_respects_depth_and_leaf_repos() {
        let d = tempfile::tempdir().unwrap();
        let r = d.path();
        mkrepo(&r.join("a"));
        mkrepo(&r.join("g/b"));
        mkrepo(&r.join("g/h/c"));
        mkrepo(&r.join("g/h/i/too-deep"));
        mkrepo(&r.join("a/nested")); // inside a repo: not searched
        mkrepo(&r.join(".hidden/x"));
        mkrepo(&r.join("node_modules/y"));
        let found = discover(&[r.to_path_buf()], &[], 3);
        let rel: Vec<_> = found.iter().map(|p| p.strip_prefix(r).unwrap().to_path_buf()).collect();
        assert_eq!(rel, vec![PathBuf::from("a"), Path::new("g").join("b"), Path::new("g").join("h").join("c")]);
    }

    #[test]
    fn root_itself_and_extra_repos() {
        let d = tempfile::tempdir().unwrap();
        mkrepo(d.path());
        let other = tempfile::tempdir().unwrap();
        mkrepo(other.path());
        let missing = d.path().join("gone");
        let found = discover(&[d.path().to_path_buf()], &[other.path().to_path_buf(), missing], 3);
        assert_eq!(found.len(), 2);
    }

    #[test]
    fn git_file_counts_as_repo() {
        let d = tempfile::tempdir().unwrap();
        let wt = d.path().join("worktree");
        fs::create_dir_all(&wt).unwrap();
        fs::write(wt.join(".git"), "gitdir: /elsewhere").unwrap();
        assert_eq!(discover(&[d.path().to_path_buf()], &[], 2), vec![wt]);
    }

    #[test]
    fn verbatim_prefix_is_removed_only_from_drive_paths() {
        assert_eq!(strip_verbatim(Path::new(r"\\?\C:\work\repo")), PathBuf::from(r"C:\work\repo"));
        assert_eq!(strip_verbatim(Path::new(r"\\?\UNC\srv\share")), PathBuf::from(r"\\?\UNC\srv\share"));
        assert_eq!(strip_verbatim(Path::new("/home/a")), PathBuf::from("/home/a"));
    }

    #[test]
    fn find_root_walks_up() {
        let d = tempfile::tempdir().unwrap();
        let repo = d.path().join("r");
        mkrepo(&repo);
        fs::create_dir_all(repo.join("src/deep")).unwrap();
        assert_eq!(find_root(&repo.join("src/deep")).unwrap(), strip_verbatim(&repo.canonicalize().unwrap()));
        assert!(find_root(&d.path().join("nonexistent")).is_none());
    }

    #[test]
    fn cache_round_trip_and_missing() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c/repos.toml");
        assert!(Cache::load(&p).is_none());
        let repos = vec![PathBuf::from("/a"), PathBuf::from("/b")];
        Cache::save(&p, &repos).unwrap();
        assert_eq!(Cache::load(&p).unwrap(), repos);
    }

    #[test]
    fn order_puts_recent_first() {
        let repos = vec![PathBuf::from("/a"), PathBuf::from("/b"), PathBuf::from("/c")];
        let recent = vec![
            Recent { path: "/c".into(), used: 20 },
            Recent { path: "/b".into(), used: 10 },
        ];
        assert_eq!(order(&repos, &recent), vec![PathBuf::from("/c"), PathBuf::from("/b"), PathBuf::from("/a")]);
    }

    #[test]
    fn order_includes_existing_recent_repos_missing_from_the_list() {
        let d = tempfile::tempdir().unwrap();
        let outside = d.path().join("outside");
        mkrepo(&outside);
        let gone = d.path().join("gone");
        let recent = vec![
            Recent { path: gone.to_string_lossy().into_owned(), used: 9 },
            Recent { path: outside.to_string_lossy().into_owned(), used: 5 },
        ];
        assert_eq!(order(&[PathBuf::from("/a")], &recent), vec![outside, PathBuf::from("/a")]);
    }
}
