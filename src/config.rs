//! User configuration (`config.toml`) and the locations of tgg's files.

use directories::{BaseDirs, ProjectDirs};
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Folders scanned for repositories. A leading `~` is expanded.
    pub roots: Vec<String>,
    /// Repositories registered directly.
    pub repos: Vec<String>,
    /// How many directory levels below each root are scanned.
    pub scan_depth: usize,
    /// Commits loaded per `git log` call.
    pub page_size: usize,
    /// Base text size in points.
    pub font_size: f32,
    pub theme: Theme,
    /// A font file to use for Japanese text; empty means "look in the usual system places".
    pub font_path: String,
    /// Lanes beyond this are drawn squeezed into the last lane.
    pub max_graph_lanes: usize,
}

impl Config {
    /// Pulls out-of-range values back into a usable range instead of rejecting the whole file.
    fn clamped(mut self) -> Self {
        self.page_size = self.page_size.clamp(50, 5000);
        self.font_size = if self.font_size.is_finite() { self.font_size.clamp(8.0, 40.0) } else { 14.0 };
        self.max_graph_lanes = self.max_graph_lanes.clamp(1, 64);
        self
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            repos: Vec::new(),
            scan_depth: 3,
            page_size: 500,
            font_size: 14.0,
            theme: Theme::Dark,
            font_path: String::new(),
            max_graph_lanes: 16,
        }
    }
}

/// Loads the config. A missing file gives the defaults; a broken one gives the defaults
/// plus a message to show the user.
pub fn load(path: &Path) -> (Config, Option<String>) {
    match std::fs::read_to_string(path) {
        Ok(text) => match toml::from_str(&text) {
            Ok(c) => (Config::clamped(c), None),
            Err(e) => (Config::default(), Some(format!("{}: {}", path.display(), e.message()))),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (Config::default(), None),
        Err(e) => (Config::default(), Some(format!("{}: {e}", path.display()))),
    }
}

pub fn expand_tilde_with(s: &str, home: Option<&Path>) -> PathBuf {
    match (s.strip_prefix('~'), home) {
        (Some(""), Some(h)) => h.to_path_buf(),
        (Some(rest), Some(h)) if rest.starts_with('/') || rest.starts_with('\\') => {
            h.join(rest.trim_start_matches(['/', '\\']))
        }
        _ => PathBuf::from(s),
    }
}

pub fn home_dir() -> Option<PathBuf> {
    BaseDirs::new().map(|b| b.home_dir().to_path_buf())
}

pub fn expand_tilde(s: &str) -> PathBuf {
    expand_tilde_with(s, home_dir().as_deref())
}

/// File locations. All three are files, not directories.
#[derive(Debug, Clone)]
pub struct Dirs {
    pub config: PathBuf,
    pub state: PathBuf,
    pub cache: PathBuf,
}

impl Dirs {
    /// Everything under one folder (used for `TGG_HOME`, handy for trying tgg without touching real settings).
    pub fn under(root: &Path) -> Self {
        Self { config: root.join("config.toml"), state: root.join("state.toml"), cache: root.join("repos.toml") }
    }

    /// OS standard locations, or `TGG_HOME` if set.
    pub fn detect() -> Option<Self> {
        if let Some(root) = std::env::var_os("TGG_HOME") {
            return Some(Self::under(Path::new(&root)));
        }
        let d = ProjectDirs::from("", "", "tgg")?;
        Some(Self {
            config: d.config_dir().join("config.toml"),
            state: d.data_local_dir().join("state.toml"),
            cache: d.cache_dir().join("repos.toml"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_settings_are_read_and_out_of_range_values_clamped() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(
            &p,
            "theme = \"light\"\nfont_size = 200.0\npage_size = 1\nmax_graph_lanes = 0\nfont_path = \"/x/y.ttf\"\n",
        )
        .unwrap();
        let (c, err) = load(&p);
        assert!(err.is_none());
        assert_eq!(c.theme, Theme::Light);
        assert_eq!((c.font_size, c.page_size, c.max_graph_lanes), (40.0, 50, 1));
        assert_eq!(c.font_path, "/x/y.ttf");
    }

    #[test]
    fn unknown_theme_is_reported_not_ignored() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(&p, "theme = \"blue\"\n").unwrap();
        let (c, err) = load(&p);
        assert_eq!(c, Config::default());
        assert!(err.is_some());
    }

    #[test]
    fn missing_file_gives_defaults() {
        let d = tempfile::tempdir().unwrap();
        let (c, err) = load(&d.path().join("nope.toml"));
        assert_eq!(c, Config::default());
        assert!(c.roots.is_empty(), "no folder is searched unless the user names it");
        assert!(err.is_none());
    }

    #[test]
    fn partial_file_fills_in_defaults() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(&p, "roots = [\"~/src\", \"D:/work\"]\nscan_depth = 2\n").unwrap();
        let (c, err) = load(&p);
        assert!(err.is_none());
        assert_eq!(c.roots, vec!["~/src", "D:/work"]);
        assert_eq!(c.scan_depth, 2);
        assert!(c.repos.is_empty());
    }

    #[test]
    fn broken_file_reports_error_and_defaults() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("config.toml");
        std::fs::write(&p, "roots = [").unwrap();
        let (c, err) = load(&p);
        assert_eq!(c, Config::default());
        assert!(err.is_some());
    }

    #[test]
    fn tilde_expansion() {
        let home = Path::new("/home/u");
        assert_eq!(expand_tilde_with("~", Some(home)), PathBuf::from("/home/u"));
        assert_eq!(expand_tilde_with("~/src", Some(home)), PathBuf::from("/home/u/src"));
        assert_eq!(expand_tilde_with("~other/src", Some(home)), PathBuf::from("~other/src"));
        assert_eq!(expand_tilde_with("/abs", Some(home)), PathBuf::from("/abs"));
        assert_eq!(expand_tilde_with("~/src", None), PathBuf::from("~/src"));
    }
}
