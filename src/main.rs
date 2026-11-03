// Hide the console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod config;
mod fonts;
mod git;
mod fuzzy;
mod graph;
mod job;
mod repos;
mod state;
mod ui;

/// The Windows release build has no console, so failures before or outside the window (no usable OpenGL,
/// a panic) would vanish silently. Append them to `error.log` next to `state.toml` (temp dir as a fallback).
fn log_failure(what: &str) {
    use std::io::Write;
    let dir = config::Dirs::detect()
        .and_then(|d| d.state.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&dir);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("error.log")) {
        let _ = writeln!(f, "[{}] {what}", std::env::consts::OS);
    }
    eprintln!("{what}");
}

fn main() -> eframe::Result {
    std::panic::set_hook(Box::new(|info| log_failure(&format!("panic: {info}"))));
    let started = std::time::Instant::now();
    let repo = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let result = eframe::run_native(
        "tgg",
        eframe::NativeOptions::default(),
        Box::new(move |cc| {
            let mut app = app::App::new(cc.egui_ctx.clone(), config::Dirs::detect(), repo, started);
            app.apply_appearance(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    );
    if let Err(e) = &result {
        log_failure(&format!("failed to start: {e}"));
    }
    result
}
