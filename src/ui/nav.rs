//! Navigation keys shared by the graph and the diff area. Reading them is separate from applying them so
//! the focused pane decides what they move.

use eframe::egui::{self, Key};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct NavKeys {
    /// Rows to move: `j` / `k` / arrows.
    pub lines: isize,
    /// Pages to move: `Space` / `b` / `PageDown` / `PageUp` (`Shift+Space` goes back).
    pub pages: isize,
    /// `g` / `Home`
    pub first: bool,
    /// `G` / `End`
    pub last: bool,
    /// `y`
    pub copy: bool,
}

impl NavKeys {
    pub fn read(ctx: &egui::Context) -> Self {
        let mut n = NavKeys::default();
        ctx.input(|i| {
            // Shortcuts with modifiers (Ctrl+P, ...) belong to the app, not to list navigation.
            // Only Shift is allowed, for `G` and `Shift+Space`.
            if i.modifiers.matches_exact(egui::Modifiers::SHIFT) {
                n.last = i.key_pressed(Key::G);
                if i.key_pressed(Key::Space) {
                    n.pages -= 1;
                }
                return;
            }
            if !i.modifiers.is_none() {
                return;
            }
            if i.key_pressed(Key::Space) || i.key_pressed(Key::PageDown) {
                n.pages += 1;
            }
            if i.key_pressed(Key::B) || i.key_pressed(Key::PageUp) {
                n.pages -= 1;
            }
            if i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::J) {
                n.lines += 1;
            }
            if i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::K) {
                n.lines -= 1;
            }
            n.first = i.key_pressed(Key::G) || i.key_pressed(Key::Home);
            n.last = i.key_pressed(Key::End);
            n.copy = i.key_pressed(Key::Y);
        });
        n
    }
}
