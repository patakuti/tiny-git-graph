//! `/` search in the graph, the file list and the patch. A search never filters: it moves to a match and
//! highlights the matching rows, so the graph keeps its lines. State and matching are plain data; the
//! bar at the bottom of the window is drawn by `show_bar`.

use eframe::egui::{self, EventFilter, RichText, TextEdit};

/// A search word. Case is ignored unless the word contains an upper-case letter (smart-case).
pub struct Query {
    raw: String,
    lower: String,
    case_sensitive: bool,
}

impl Query {
    pub fn new(text: &str) -> Self {
        Self { raw: text.to_string(), lower: text.to_lowercase(), case_sensitive: text.chars().any(char::is_uppercase) }
    }

    pub fn is_match(&self, haystack: &str) -> bool {
        if self.raw.is_empty() {
            false
        } else if self.case_sensitive {
            haystack.contains(&self.raw)
        } else {
            haystack.to_lowercase().contains(&self.lower)
        }
    }
}

#[derive(Default)]
pub struct SearchState {
    pub query: String,
    /// The search bar has the keyboard (typing edits the query).
    pub editing: bool,
    /// Position (row index) when `/` was pressed; `Esc` goes back there and the first match is looked up from it.
    origin: usize,
    /// Rows that match, ascending.
    matches: Vec<usize>,
    /// The query and data stamp `matches` were computed for.
    computed: Option<(String, u64)>,
}

impl SearchState {
    /// Starts a new search at `origin`.
    pub fn start(&mut self, origin: usize) {
        *self = Self { editing: true, origin, ..Self::default() };
    }

    pub fn origin(&self) -> usize {
        self.origin
    }

    /// True while there is something to show: the bar is open or a query is kept for `n` / `N`.
    pub fn visible(&self) -> bool {
        self.editing || !self.query.is_empty()
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Keeps the query and its matches, and gives the keyboard back.
    pub fn commit(&mut self) {
        self.editing = false;
    }

    pub fn matches(&self) -> &[usize] {
        &self.matches
    }

    /// Recomputes the matches if the query or the data (`stamp`) changed since the last call. Returns true
    /// if the query itself changed, i.e. the caller should move to the first match.
    pub fn refresh(&mut self, stamp: u64, compute: impl FnOnce(&Query) -> Vec<usize>) -> bool {
        if self.computed.as_ref().is_some_and(|(q, s)| *q == self.query && *s == stamp) {
            return false;
        }
        let query_changed = self.computed.as_ref().is_none_or(|(q, _)| *q != self.query);
        self.matches = if self.query.is_empty() { Vec::new() } else { compute(&Query::new(&self.query)) };
        self.computed = Some((self.query.clone(), stamp));
        query_changed
    }

    /// The first match at or after `pos`, wrapping to the first one.
    pub fn first_from(&self, pos: usize) -> Option<usize> {
        self.matches.iter().copied().find(|&m| m >= pos).or_else(|| self.matches.first().copied())
    }

    /// The next match after `pos` (forward) or the previous one before it, wrapping around.
    pub fn step(&self, pos: usize, forward: bool) -> Option<usize> {
        if forward {
            self.matches.iter().copied().find(|&m| m > pos).or_else(|| self.matches.first().copied())
        } else {
            self.matches.iter().rev().copied().find(|&m| m < pos).or_else(|| self.matches.last().copied())
        }
    }

    /// "3/12" if `pos` is on a match, "12 matches" otherwise, "No match" if there is none.
    pub fn summary(&self, pos: usize) -> String {
        match (self.matches.binary_search(&pos), self.matches.len()) {
            (_, 0) => "No match".to_string(),
            (Ok(i), n) => format!("{}/{n}", i + 1),
            (Err(_), 1) => "1 match".to_string(),
            (Err(_), n) => format!("{n} matches"),
        }
    }
}

/// The one-line bar above the status bar. `label` names the searched area, `pos` is the current row,
/// `note` is extra text (e.g. how many commits are searched).
pub fn show_bar(ui: &mut egui::Ui, label: &str, state: &mut SearchState, pos: usize, note: Option<&str>) {
    let id = egui::Id::NULL.with("search_query");
    ui.horizontal(|ui| {
        ui.label(RichText::new(format!("[{label}]")).strong());
        ui.label("/");
        if state.editing {
            let edit = ui.add(TextEdit::singleline(&mut state.query).id(id).desired_width(220.0));
            // Keep Tab for the app instead of letting egui move the focus.
            ui.ctx().memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { tab: true, ..Default::default() }));
            edit.request_focus();
            if state.query.is_empty() {
                ui.weak("type to search   Enter: keep   Esc: cancel");
            }
        } else {
            ui.monospace(&state.query);
            ui.weak("n / N: next / previous   Esc: clear");
        }
        if !state.query.is_empty() {
            ui.label(state.summary(pos));
        }
        if let Some(note) = note {
            ui.weak(note);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(query: &str, matches: &[usize]) -> SearchState {
        SearchState { query: query.into(), matches: matches.to_vec(), ..Default::default() }
    }

    #[test]
    fn lower_case_queries_ignore_case_and_upper_case_ones_do_not() {
        assert!(Query::new("fix").is_match("Fix the BUG"));
        assert!(Query::new("Fix").is_match("Fix the bug"));
        assert!(!Query::new("Fix").is_match("fix the bug"));
        assert!(Query::new("日本").is_match("日本語"));
        assert!(!Query::new("").is_match("anything"), "an empty query matches nothing");
    }

    #[test]
    fn first_from_looks_forward_and_wraps() {
        let s = state("x", &[2, 5, 9]);
        assert_eq!(s.first_from(0), Some(2));
        assert_eq!(s.first_from(5), Some(5), "a match at the origin counts");
        assert_eq!(s.first_from(6), Some(9));
        assert_eq!(s.first_from(10), Some(2), "wraps to the first match");
        assert_eq!(state("x", &[]).first_from(3), None);
    }

    #[test]
    fn step_moves_to_the_next_or_previous_match_and_wraps() {
        let s = state("x", &[2, 5, 9]);
        assert_eq!(s.step(2, true), Some(5));
        assert_eq!(s.step(9, true), Some(2), "forward from the last wraps to the first");
        assert_eq!(s.step(5, false), Some(2));
        assert_eq!(s.step(2, false), Some(9), "backward from the first wraps to the last");
        assert_eq!(s.step(4, true), Some(5), "from a row that is not a match");
        assert_eq!(s.step(4, false), Some(2));
        assert_eq!(state("x", &[7]).step(7, true), Some(7), "the only match");
    }

    #[test]
    fn refresh_recomputes_only_when_the_query_or_the_data_changed() {
        let mut s = SearchState::default();
        s.start(3);
        s.query = "a".into();
        let mut calls = 0;
        assert!(s.refresh(1, |_| { calls += 1; vec![1] }), "a new query asks the caller to move");
        assert!(!s.refresh(1, |_| { calls += 1; vec![1] }));
        assert_eq!(calls, 1);
        assert!(!s.refresh(2, |_| { calls += 1; vec![1, 4] }), "new data: matches change, the cursor stays");
        assert_eq!((calls, s.matches()), (2, &[1, 4][..]));
        s.query = "ab".into();
        assert!(s.refresh(2, |_| vec![4]));
        s.query.clear();
        s.refresh(2, |_| unreachable!("an empty query is not searched"));
        assert!(s.matches().is_empty());
    }

    #[test]
    fn summary_shows_the_position_when_on_a_match() {
        let s = state("x", &[2, 5, 9]);
        assert_eq!(s.summary(5), "2/3");
        assert_eq!(s.summary(4), "3 matches");
        assert_eq!(state("x", &[]).summary(0), "No match");
        assert_eq!(state("x", &[3]).summary(0), "1 match");
    }

    #[test]
    fn start_clears_the_previous_search_and_clear_resets_everything() {
        let mut s = state("old", &[1]);
        s.start(7);
        assert!(s.editing && s.query.is_empty() && s.matches().is_empty());
        assert_eq!(s.origin(), 7);
        assert!(s.visible());
        s.query = "q".into();
        s.commit();
        assert!(!s.editing && s.visible(), "a committed query stays visible");
        s.clear();
        assert!(!s.visible());
    }
}
