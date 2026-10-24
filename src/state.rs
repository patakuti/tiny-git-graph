//! Persistent state (`state.toml`): the last opened repository and recently used ones.

use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

const MAX_RECENT: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    pub path: String,
    /// UNIX seconds of the last use.
    pub used: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub last_repo: Option<String>,
    /// Most recently used first.
    pub recent: Vec<Recent>,
}

impl State {
    /// A missing or unreadable file is treated as empty state.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        write_toml(path, self)
    }

    pub fn touch(&mut self, repo: &Path, now: u64) {
        let p = repo.to_string_lossy().into_owned();
        self.recent.retain(|r| r.path != p);
        self.recent.insert(0, Recent { path: p.clone(), used: now });
        self.recent.truncate(MAX_RECENT);
        self.last_repo = Some(p);
    }
}

/// Writes through a temporary file so a crash never leaves a half-written file.
pub fn write_toml<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let text = toml::to_string_pretty(value).map_err(io::Error::other)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_touch_order() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("sub/state.toml");
        let mut s = State::default();
        s.touch(Path::new("/a"), 1);
        s.touch(Path::new("/b"), 2);
        s.touch(Path::new("/a"), 3);
        assert_eq!(s.last_repo.as_deref(), Some("/a"));
        assert_eq!(s.recent.iter().map(|r| r.path.as_str()).collect::<Vec<_>>(), vec!["/a", "/b"]);
        s.save(&p).unwrap();
        assert_eq!(State::load(&p), s);
    }

    #[test]
    fn recent_is_capped() {
        let mut s = State::default();
        for i in 0..80 {
            s.touch(Path::new(&format!("/r{i}")), i);
        }
        assert_eq!(s.recent.len(), MAX_RECENT);
        assert_eq!(s.recent[0].path, "/r79");
    }

    #[test]
    fn missing_or_broken_file_is_empty() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(State::load(&d.path().join("none.toml")), State::default());
        let p = d.path().join("bad.toml");
        std::fs::write(&p, "recent = 5").unwrap();
        assert_eq!(State::load(&p), State::default());
    }
}
