//! Fuzzy-search panel shared by the repository and branch switchers.

use crate::fuzzy;
use eframe::egui::{self, Align2, Key, Modifiers, Order, RichText, TextEdit};

/// Rendering more rows than this per frame is pointless; the list is narrowed by typing anyway.
const MAX_ROWS: usize = 200;

pub struct PickerItem {
    pub text: String,
    /// Short tag shown before the text, e.g. `local` / `remote`.
    pub badge: Option<&'static str>,
    /// Marks the current repository / branch.
    pub marked: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PickerEvent {
    None,
    /// Index into the items given to the picker.
    Chosen(usize),
    Cancel,
    Rescan,
}

pub struct Picker {
    title: String,
    items: Vec<PickerItem>,
    query: String,
    /// Indices into `items`, best first.
    filtered: Vec<usize>,
    /// Position within `filtered`.
    selected: usize,
    /// Shown instead of the list while it is empty, e.g. "Loading...".
    note: Option<String>,
    rescan_enabled: bool,
    scroll_to_selected: bool,
}

impl Picker {
    pub fn new(title: impl Into<String>, items: Vec<PickerItem>, rescan_enabled: bool) -> Self {
        let mut p = Self {
            title: title.into(),
            items: Vec::new(),
            query: String::new(),
            filtered: Vec::new(),
            selected: 0,
            note: None,
            rescan_enabled,
            scroll_to_selected: false,
        };
        p.set_items(items);
        p
    }

    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    pub fn set_items(&mut self, items: Vec<PickerItem>) {
        self.items = items;
        self.refilter();
    }

    fn refilter(&mut self) {
        let texts: Vec<&str> = self.items.iter().map(|i| i.text.as_str()).collect();
        self.filtered = fuzzy::filter(&texts, &self.query);
        self.selected = 0;
        self.scroll_to_selected = true;
    }

    fn move_selection(&mut self, delta: isize) {
        let last = self.filtered.len().min(MAX_ROWS).saturating_sub(1);
        self.selected = self.selected.saturating_add_signed(delta).min(last);
        self.scroll_to_selected = true;
    }

    fn chosen(&self) -> Option<usize> {
        self.filtered.get(self.selected).copied()
    }

    pub fn show(&mut self, ctx: &egui::Context) -> PickerEvent {
        // Consume the navigation keys first so the text field does not also act on them.
        let (down, up, enter, esc, rescan) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Escape),
                i.consume_key(Modifiers::CTRL, Key::R),
            )
        });
        if down {
            self.move_selection(1);
        }
        if up {
            self.move_selection(-1);
        }
        if esc {
            return PickerEvent::Cancel;
        }
        if rescan && self.rescan_enabled {
            return PickerEvent::Rescan;
        }
        if enter {
            if let Some(i) = self.chosen() {
                return PickerEvent::Chosen(i);
            }
        }

        let mut event = PickerEvent::None;
        egui::Area::new(egui::Id::unique("picker"))
            .anchor(Align2::CENTER_TOP, [0.0, 48.0])
            .order(Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width((ctx.content_rect().width() - 48.0).clamp(280.0, 640.0));
                    ui.label(RichText::new(&self.title).strong());
                    let edit = ui.add(
                        TextEdit::singleline(&mut self.query).hint_text("Type to filter").desired_width(f32::INFINITY),
                    );
                    edit.request_focus();
                    if edit.changed() {
                        self.refilter();
                    }
                    ui.separator();
                    if let (true, Some(note)) = (self.filtered.is_empty(), &self.note) {
                        ui.weak(note);
                    } else if self.filtered.is_empty() {
                        ui.weak("No match");
                    }
                    egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
                        for (pos, &idx) in self.filtered.iter().take(MAX_ROWS).enumerate() {
                            let item = &self.items[idx];
                            let resp = ui
                                .horizontal(|ui| {
                                    if let Some(b) = item.badge {
                                        ui.monospace(format!("{b:<6}"));
                                    }
                                    let mark = if item.marked { "* " } else { "" };
                                    ui.selectable_label(pos == self.selected, format!("{mark}{}", item.text))
                                })
                                .inner;
                            if resp.clicked() {
                                event = PickerEvent::Chosen(idx);
                            }
                            if pos == self.selected && self.scroll_to_selected {
                                resp.scroll_to_me(None);
                            }
                        }
                    });
                    self.scroll_to_selected = false;
                    if self.rescan_enabled {
                        ui.weak("Enter: open   Esc: close   Ctrl+R: rescan");
                    } else {
                        ui.weak("Enter: select   Esc: close");
                    }
                });
            });
        event
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(names: &[&str]) -> Vec<PickerItem> {
        names.iter().map(|n| PickerItem { text: n.to_string(), badge: None, marked: false }).collect()
    }

    #[test]
    fn filtering_resets_selection_and_maps_to_item_index() {
        let mut p = Picker::new("t", items(&["alpha", "beta", "gamma"]), false);
        p.move_selection(2);
        assert_eq!(p.chosen(), Some(2));
        p.query = "bet".into();
        p.refilter();
        assert_eq!(p.selected, 0);
        assert_eq!(p.chosen(), Some(1));
    }

    #[test]
    fn selection_is_clamped() {
        let mut p = Picker::new("t", items(&["a", "b"]), false);
        p.move_selection(10);
        assert_eq!(p.selected, 1);
        p.move_selection(-10);
        assert_eq!(p.selected, 0);
    }

    #[test]
    fn nothing_chosen_when_nothing_matches() {
        let mut p = Picker::new("t", items(&["a"]), false);
        p.query = "zzz".into();
        p.refilter();
        assert_eq!(p.chosen(), None);
    }
}
