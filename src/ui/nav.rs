//! Navigation keys shared by the graph and the diff area. Reading them is separate from applying them so
//! the focused pane decides what they move.

use eframe::egui::{self, Key};

/// The part of the window the movement keys (and `/`) act on. `Files` and `Patch` exist only while the diff
/// area is open.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Focus {
    Graph,
    Files,
    Patch,
}

impl Focus {
    pub const ALL: [Focus; 3] = [Focus::Graph, Focus::Files, Focus::Patch];

    pub fn index(self) -> usize {
        self as usize
    }

    /// Next area in the order graph -> files -> patch, or the previous one.
    pub fn cycle(self, forward: bool) -> Focus {
        let i = (self.index() + if forward { 1 } else { Focus::ALL.len() - 1 }) % Focus::ALL.len();
        Focus::ALL[i]
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_cycles_through_the_three_areas_in_both_directions() {
        assert_eq!(Focus::Graph.cycle(true), Focus::Files);
        assert_eq!(Focus::Files.cycle(true), Focus::Patch);
        assert_eq!(Focus::Patch.cycle(true), Focus::Graph);
        assert_eq!(Focus::Graph.cycle(false), Focus::Patch);
        assert_eq!(Focus::Patch.cycle(false), Focus::Files);
        assert_eq!(Focus::Files.cycle(false), Focus::Graph);
    }
}
