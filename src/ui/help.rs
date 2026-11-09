//! Key reference overlay (`?`).

use eframe::egui::{self, Align2, Order, RichText};

pub const KEYS: &[(&str, &str)] = &[
    ("Ctrl+P", "Switch repository"),
    ("Ctrl+B", "Switch branch"),
    ("f", "Fetch all remotes (--prune)"),
    ("p", "Pull the current branch (fast-forward only)"),
    ("r / Ctrl+R", "Reload the graph"),
    ("j / k, Down / Up", "Move the selection"),
    ("Space / b, PageDown / PageUp", "Move by a page (Shift+Space: back)"),
    ("g / G, Home / End", "First / last loaded commit"),
    ("y", "Copy the selected commit hash"),
    ("d", "Show / hide the diff of the selected commit"),
    ("With the diff open: Tab", "Move the focus between the graph and the diff"),
    ("Diff focused: j / k, g / G", "Choose the file / first or last file"),
    ("Diff focused: Space / b", "Scroll the patch by a page (PageDown / PageUp too)"),
    ("?", "Show / hide this list"),
    ("Esc", "Dismiss an error, or close the diff or a panel"),
    ("In a picker: j / k", "Move the cursor (cursor starts in the list)"),
    ("In a picker: g / G, Space / b", "First / last row, a page down / up (list only)"),
    ("In a picker: / or Tab", "Go to the search box (Tab again: back to the list)"),
    ("In a picker: Enter / Esc", "Choose / close"),
    ("In the repository picker: Ctrl+R", "Rescan repositories"),
];

pub fn show(ctx: &egui::Context) {
    egui::Area::new(egui::Id::unique("help"))
        .anchor(Align2::CENTER_TOP, [0.0, 48.0])
        .order(Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(RichText::new("Keys").strong());
                ui.separator();
                egui::Grid::new("help_keys").num_columns(2).spacing([16.0, 4.0]).show(ui, |ui| {
                    for (key, what) in KEYS {
                        ui.monospace(*key);
                        ui.label(*what);
                        ui.end_row();
                    }
                });
                ui.separator();
                ui.weak("Esc or ? to close");
            });
        });
}
