// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod fonts;
mod git;
mod graph;
mod job;
mod ui;

use std::path::{Path, PathBuf};

/// Returns the repository root for `path`: the nearest ancestor containing `.git`.
fn find_repo_root(path: &Path) -> Option<PathBuf> {
    let path = path.canonicalize().ok()?;
    path.ancestors().find(|p| p.join(".git").exists()).map(Path::to_path_buf)
}

fn main() -> eframe::Result {
    let started = std::time::Instant::now();
    let repo = std::env::args_os().nth(1).and_then(|a| find_repo_root(Path::new(&a)));
    eframe::run_native(
        "tgg",
        eframe::NativeOptions::default(),
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, repo, started)))),
    )
}
