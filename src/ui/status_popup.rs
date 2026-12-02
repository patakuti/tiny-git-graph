//! The `s` overlay: branch and working tree state.

use eframe::egui::{self, Align2, Order, RichText};

pub enum Content<'a> {
    Loading,
    Failed(&'a str),
    /// (label, text) rows; `dirty` colors the working tree row as a warning.
    Rows { rows: &'a [(&'static str, String)], dirty: bool },
}

pub fn show(ctx: &egui::Context, content: Content) {
    egui::Area::new(egui::Id::unique("status_popup"))
        .anchor(Align2::CENTER_TOP, [0.0, 48.0])
        .order(Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(RichText::new("Status").strong());
                ui.separator();
                match content {
                    Content::Loading => {
                        ui.label("Loading...");
                    }
                    Content::Failed(why) => {
                        ui.colored_label(ui.visuals().error_fg_color, format!("Could not read the status: {why}"));
                    }
                    Content::Rows { rows, dirty } => {
                        egui::Grid::new("status_rows").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                            for (label, text) in rows {
                                ui.label(*label);
                                if dirty && *label == "Working tree" {
                                    ui.colored_label(ui.visuals().warn_fg_color, text);
                                } else {
                                    ui.label(text);
                                }
                                ui.end_row();
                            }
                        });
                    }
                }
                ui.separator();
                ui.weak("Esc or s to close");
            });
        });
}
