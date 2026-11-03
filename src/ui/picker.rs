//! Fuzzy-search panel shared by the repository and branch switchers.
//!
//! The cursor is either in the list (`j` / `k` move, `/` or `Tab` go to the search box) or in the
//! search box (typing filters, `Tab` goes back to the list). It starts in the list.

use crate::fuzzy;
use eframe::egui::{self, Align2, EventFilter, Key, Modifiers, Order, RichText, TextEdit};

/// Rendering more rows than this per frame is pointless; the list is narrowed by typing anyway.
const MAX_ROWS: usize = 200;
/// Rows moved by `Space` / `b` (the list shows roughly this many).
const PAGE_ROWS: isize = 10;

pub struct PickerItem {
    pub text: String,
    /// Short tag shown before the text, e.g. `local` / `remote`.
    pub badge: Option<&'static str>,
    /// Marks the current repository / branch.
    pub marked: bool,
    /// Listed first (ahead of equally good matches) and shown with a bullet.
    pub priority: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PickerEvent {
    None,
    /// Index into the items given to the picker.
    Chosen(usize),
    Cancel,
    Rescan,
}

/// Where the cursor is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerFocus {
    List,
    Search,
}

/// The keys the picker reacts to in one frame, already read from egui.
#[derive(Debug, Default, Clone, Copy)]
pub struct Keys {
    pub down: bool,
    pub up: bool,
    pub enter: bool,
    pub esc: bool,
    pub rescan: bool,
    pub j: bool,
    pub k: bool,
    pub slash: bool,
    pub tab: bool,
    /// `g`: first row, `G`: last row, `Space` / `b` (and `Shift+Space`): a page down / up. List only.
    pub first: bool,
    pub last: bool,
    pub page_down: bool,
    pub page_up: bool,
}

pub struct Picker {
    title: String,
    items: Vec<PickerItem>,
    query: String,
    /// Indices into `items`, best first.
    filtered: Vec<usize>,
    /// Position within `filtered`.
    selected: usize,
    focus: PickerFocus,
    /// Shown instead of the list while it is empty, e.g. "Loading...".
    note: Option<String>,
    /// Explains the bullet on priority items.
    legend: Option<String>,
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
            focus: PickerFocus::List,
            note: None,
            legend: None,
            rescan_enabled,
            scroll_to_selected: false,
        };
        p.set_items(items);
        p
    }

    pub fn set_note(&mut self, note: Option<String>) {
        self.note = note;
    }

    pub fn set_legend(&mut self, legend: Option<String>) {
        self.legend = legend;
    }

    pub fn set_items(&mut self, items: Vec<PickerItem>) {
        self.items = items;
        self.refilter();
    }

    fn refilter(&mut self) {
        let texts: Vec<&str> = self.items.iter().map(|i| i.text.as_str()).collect();
        let mut scored = fuzzy::filter_scored(&texts, &self.query);
        // Best score first; among equal scores, priority items first; then the original order.
        scored.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then(self.items[b.0].priority.cmp(&self.items[a.0].priority))
                .then(a.0.cmp(&b.0))
        });
        self.filtered = scored.into_iter().map(|(i, _)| i).collect();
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

    /// Applies one frame of keys to the picker state. Pure, so it can be tested without egui.
    pub fn handle(&mut self, k: Keys) -> PickerEvent {
        if k.esc {
            return PickerEvent::Cancel;
        }
        if k.rescan && self.rescan_enabled {
            return PickerEvent::Rescan;
        }
        let in_list = self.focus == PickerFocus::List;
        if k.tab {
            self.focus = if in_list { PickerFocus::Search } else { PickerFocus::List };
        } else if in_list && k.slash {
            self.focus = PickerFocus::Search;
        }
        if k.down || (in_list && k.j) {
            self.move_selection(1);
        }
        if k.up || (in_list && k.k) {
            self.move_selection(-1);
        }
        if in_list {
            if k.first {
                self.move_selection(isize::MIN / 2);
            }
            if k.last {
                self.move_selection(isize::MAX / 2);
            }
            if k.page_down {
                self.move_selection(PAGE_ROWS);
            }
            if k.page_up {
                self.move_selection(-PAGE_ROWS);
            }
        }
        if k.enter {
            if let Some(i) = self.chosen() {
                return PickerEvent::Chosen(i);
            }
        }
        PickerEvent::None
    }

    /// Reads and consumes this frame's keys. `j`, `k` and `/` are only taken while the cursor is in
    /// the list; in the search box they are ordinary text.
    fn read_keys(&self, ctx: &egui::Context) -> Keys {
        let in_list = self.focus == PickerFocus::List;
        ctx.input_mut(|i| {
            let mut keys = Keys {
                down: i.consume_key(Modifiers::NONE, Key::ArrowDown),
                up: i.consume_key(Modifiers::NONE, Key::ArrowUp),
                enter: i.consume_key(Modifiers::NONE, Key::Enter),
                esc: i.consume_key(Modifiers::NONE, Key::Escape),
                rescan: i.consume_key(Modifiers::CTRL, Key::R),
                tab: i.consume_key(Modifiers::NONE, Key::Tab),
                ..Keys::default()
            };
            if in_list {
                keys.j = i.consume_key(Modifiers::NONE, Key::J);
                keys.k = i.consume_key(Modifiers::NONE, Key::K);
                // `consume_key` ignores an extra Shift, so the shifted keys are taken first.
                keys.last = i.consume_key(Modifiers::SHIFT, Key::G);
                keys.page_up = i.consume_key(Modifiers::SHIFT, Key::Space);
                let plain = !i.modifiers.shift;
                keys.first = plain && i.consume_key(Modifiers::NONE, Key::G);
                keys.page_down = plain && i.consume_key(Modifiers::NONE, Key::Space);
                keys.page_up |= plain && i.consume_key(Modifiers::NONE, Key::B);
                keys.slash = i.consume_key(Modifiers::NONE, Key::Slash);
                if keys.slash {
                    // The same keypress also arrives as text; it must not end up in the search box.
                    i.events.retain(|e| !matches!(e, egui::Event::Text(t) if t == "/"));
                }
            }
            keys
        })
    }

    pub fn show(&mut self, ctx: &egui::Context) -> PickerEvent {
        let keys = self.read_keys(ctx);
        let event = self.handle(keys);
        if event != PickerEvent::None {
            return event;
        }

        let mut event = PickerEvent::None;
        let search_id = egui::Id::unique("picker_query");
        let any_priority = self.items.iter().any(|i| i.priority);
        egui::Area::new(egui::Id::unique("picker"))
            .anchor(Align2::CENTER_TOP, [0.0, 48.0])
            .order(Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_width((ctx.content_rect().width() - 48.0).clamp(280.0, 640.0));
                    ui.label(RichText::new(&self.title).strong());
                    let edit = ui.add(
                        TextEdit::singleline(&mut self.query)
                            .id(search_id)
                            .hint_text("Type to filter  ( / to search )")
                            .desired_width(f32::INFINITY),
                    );
                    match self.focus {
                        PickerFocus::Search => {
                            // Keep Tab for the picker instead of letting egui move the focus.
                            ctx.memory_mut(|m| {
                                m.set_focus_lock_filter(search_id, EventFilter { tab: true, ..Default::default() })
                            });
                            edit.request_focus();
                        }
                        PickerFocus::List => {
                            if edit.has_focus() {
                                edit.surrender_focus();
                            }
                        }
                    }
                    if edit.changed() {
                        self.refilter();
                    }
                    if let Some(legend) = &self.legend {
                        ui.weak(legend);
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
                                    if any_priority {
                                        ui.monospace(if item.priority { "\u{2022}" } else { " " });
                                    }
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
                    let hint = match (self.focus, self.rescan_enabled) {
                        (PickerFocus::List, true) => "[list] j/k: move   /: search   Enter: open   Esc: close   Ctrl+R: rescan",
                        (PickerFocus::List, false) => "[list] j/k: move   /: search   Enter: select   Esc: close",
                        (PickerFocus::Search, true) => "[search] type to filter   Tab: list   Enter: open   Esc: close   Ctrl+R: rescan",
                        (PickerFocus::Search, false) => "[search] type to filter   Tab: list   Enter: select   Esc: close",
                    };
                    ui.weak(hint);
                });
            });
        if self.focus == PickerFocus::List {
            // Tab may have moved egui's focus to a row; the cursor is in the list, so nothing else holds focus.
            ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        event
    }

    #[cfg(test)]
    pub fn visible_texts(&self) -> Vec<&str> {
        self.filtered.iter().map(|&i| self.items[i].text.as_str()).collect()
    }

    #[cfg(test)]
    pub fn focus(&self) -> PickerFocus {
        self.focus
    }

    #[cfg(test)]
    pub fn query(&self) -> &str {
        &self.query
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn items(names: &[&str]) -> Vec<PickerItem> {
        names.iter().map(|n| PickerItem { text: n.to_string(), badge: None, marked: false, priority: false }).collect()
    }

    fn key(f: impl FnOnce(&mut Keys)) -> Keys {
        let mut k = Keys::default();
        f(&mut k);
        k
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
    fn first_last_and_page_keys_move_in_the_list_only() {
        let names: Vec<String> = (0..30).map(|i| format!("item{i:02}")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let mut p = Picker::new("t", items(&names), false);
        p.handle(key(|k| k.last = true));
        assert_eq!(p.selected, 29);
        p.handle(key(|k| k.page_up = true));
        assert_eq!(p.selected, 19);
        p.handle(key(|k| k.first = true));
        assert_eq!(p.selected, 0);
        p.handle(key(|k| k.page_down = true));
        assert_eq!(p.selected, 10);

        p.handle(key(|k| k.slash = true));
        assert_eq!(p.focus(), PickerFocus::Search);
        p.handle(key(|k| k.last = true));
        p.handle(key(|k| k.page_down = true));
        assert_eq!(p.selected, 10, "ignored while the cursor is in the search box");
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

    #[test]
    fn starts_in_the_list_and_j_k_move_there() {
        let mut p = Picker::new("t", items(&["a", "b", "c"]), false);
        assert_eq!(p.focus(), PickerFocus::List);
        p.handle(key(|k| k.j = true));
        p.handle(key(|k| k.j = true));
        assert_eq!(p.chosen(), Some(2));
        p.handle(key(|k| k.k = true));
        assert_eq!(p.chosen(), Some(1));
        assert_eq!(p.handle(key(|k| k.enter = true)), PickerEvent::Chosen(1));
    }

    #[test]
    fn slash_and_tab_move_between_list_and_search() {
        let mut p = Picker::new("t", items(&["a", "b"]), false);
        p.handle(key(|k| k.slash = true));
        assert_eq!(p.focus(), PickerFocus::Search);
        // In the search box `/` and j/k are text, not commands.
        p.handle(key(|k| {
            k.slash = true;
            k.j = true;
        }));
        assert_eq!(p.focus(), PickerFocus::Search);
        assert_eq!(p.chosen(), Some(0));
        p.handle(key(|k| k.tab = true));
        assert_eq!(p.focus(), PickerFocus::List);
        p.handle(key(|k| k.tab = true));
        assert_eq!(p.focus(), PickerFocus::Search);
    }

    #[test]
    fn arrows_enter_and_esc_work_in_both_states() {
        for start_in_search in [false, true] {
            let mut p = Picker::new("t", items(&["a", "b"]), false);
            if start_in_search {
                p.handle(key(|k| k.tab = true));
            }
            p.handle(key(|k| k.down = true));
            assert_eq!(p.chosen(), Some(1));
            p.handle(key(|k| k.up = true));
            assert_eq!(p.chosen(), Some(0));
            assert_eq!(p.handle(key(|k| k.enter = true)), PickerEvent::Chosen(0));
            assert_eq!(p.handle(key(|k| k.esc = true)), PickerEvent::Cancel);
        }
    }

    #[test]
    fn rescan_only_when_enabled() {
        let mut p = Picker::new("t", items(&["a"]), true);
        assert_eq!(p.handle(key(|k| k.rescan = true)), PickerEvent::Rescan);
        let mut p = Picker::new("t", items(&["a"]), false);
        assert_eq!(p.handle(key(|k| k.rescan = true)), PickerEvent::None);
    }

    fn with_priority(names: &[(&str, bool)]) -> Vec<PickerItem> {
        names
            .iter()
            .map(|(n, pr)| PickerItem { text: n.to_string(), badge: None, marked: false, priority: *pr })
            .collect()
    }

    #[test]
    fn priority_items_come_first_for_an_empty_query_keeping_their_order() {
        let p = Picker::new("t", with_priority(&[("a", false), ("b", true), ("c", false), ("d", true)]), false);
        assert_eq!(p.visible_texts(), vec!["b", "d", "a", "c"]);
    }

    #[test]
    fn with_a_query_a_better_match_beats_priority() {
        // "bar" matches the query exactly; the scattered match has priority but scores lower.
        let mut p = Picker::new("t", with_priority(&[("bar", false), ("xxbxxaxxr", true)]), false);
        p.query = "bar".into();
        p.refilter();
        assert_eq!(p.visible_texts(), vec!["bar", "xxbxxaxxr"]);
    }

    #[test]
    fn with_a_query_priority_breaks_ties() {
        let mut p = Picker::new("t", with_priority(&[("foo1", false), ("foo2", true)]), false);
        p.query = "foo".into();
        p.refilter();
        assert_eq!(p.visible_texts(), vec!["foo2", "foo1"]);
    }
}
