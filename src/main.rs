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

fn main() -> eframe::Result {
    let started = std::time::Instant::now();
    let repo = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    eframe::run_native(
        "tgg",
        eframe::NativeOptions::default(),
        Box::new(move |cc| {
            let mut app = app::App::new(cc.egui_ctx.clone(), config::Dirs::detect(), repo, started);
            app.apply_appearance(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}
