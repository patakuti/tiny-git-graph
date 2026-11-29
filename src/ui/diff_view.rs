//! The diff area under the graph: commit info, the changed files, and the patch of the selected file.
//! It only holds data and draws; `App` decides when to load what, which area has the focus and what a search
//! matches.

use super::nav::{Focus, NavKeys};
use super::search::Query;
use super::theme;
use crate::git::diff::CommitFiles;
use crate::git::parse::{Commit, DiffKind, FileChange, FileDiff};
use eframe::egui::{self, Align2, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextStyle, Vec2};
use std::hash::{Hash, Hasher};

/// Rows of the file list shown before it scrolls.
const FILE_ROWS: f32 = 8.0;
/// Lines of the commit message body shown under the subject.
const BODY_LINES: usize = 3;

#[derive(Default)]
pub struct DiffView {
    /// Commit this view is for ("" before the first request).
    commit: String,
    files: Option<CommitFiles>,
    selected: usize,
    /// The patch and the path it belongs to.
    diff: Option<(String, FileDiff)>,
    /// Cursor line of the patch (an index into its lines, the "... truncated" row included).
    cursor: usize,
    /// Why the files or the patch could not be loaded; cleared when the commit or the file changes.
    error: Option<String>,
    file_pending: Option<f32>,
    file_scroll_y: f32,
    file_viewport_h: f32,
    file_pitch: f32,
    body_pending: Option<f32>,
    body_scroll_y: f32,
    body_viewport_h: f32,
    body_pitch: f32,
}

fn stamp_of(parts: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

impl DiffView {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn commit(&self) -> &str {
        &self.commit
    }

    /// Switches to another commit and forgets everything about the previous one.
    pub fn reset(&mut self, commit: &str) {
        *self = Self { commit: commit.to_string(), ..Self::default() };
    }

    pub fn needs_files(&self) -> bool {
        !self.commit.is_empty() && self.files.is_none() && self.error.is_none()
    }

    pub fn set_files(&mut self, id: &str, files: CommitFiles) -> bool {
        if id != self.commit {
            return false;
        }
        self.files = Some(files);
        self.selected = 0;
        true
    }

    pub fn selected_file(&self) -> Option<&FileChange> {
        self.files.as_ref().and_then(|f| f.files.get(self.selected))
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }

    /// The file whose patch should be loaded now, if it is not loaded yet.
    pub fn needs_diff(&self) -> Option<&FileChange> {
        if self.error.is_some() {
            return None;
        }
        let file = self.selected_file()?;
        match &self.diff {
            Some((path, _)) if *path == file.path => None,
            _ => Some(file),
        }
    }

    pub fn set_diff(&mut self, id: &str, path: &str, diff: FileDiff) {
        if id == self.commit && self.selected_file().is_some_and(|f| f.path == path) {
            self.diff = Some((path.to_string(), diff));
            self.cursor = 0;
            self.body_pending = Some(0.0);
        }
    }

    pub fn set_error(&mut self, message: String) {
        self.error = Some(message);
    }

    pub fn file_count(&self) -> usize {
        self.files.as_ref().map_or(0, |f| f.files.len())
    }

    pub fn select_file(&mut self, index: usize) {
        let index = index.min(self.file_count().saturating_sub(1));
        if index != self.selected {
            self.selected = index;
            self.error = None;
        }
        self.scroll_file_into_view();
    }

    fn scroll_file_into_view(&mut self) {
        if self.file_pitch <= 0.0 {
            return;
        }
        let top = self.selected as f32 * self.file_pitch;
        let bottom = top + self.file_pitch;
        if top < self.file_scroll_y {
            self.file_pending = Some(top);
        } else if bottom > self.file_scroll_y + self.file_viewport_h {
            self.file_pending = Some(bottom - self.file_viewport_h);
        }
    }

    /// The patch of the selected file, if it has arrived.
    fn patch(&self) -> Option<&FileDiff> {
        match (&self.diff, self.selected_file()) {
            (Some((path, diff)), Some(f)) if *path == f.path => Some(diff),
            _ => None,
        }
    }

    /// Rows of the patch area: the lines, plus one for the "... truncated" note.
    pub fn patch_len(&self) -> usize {
        self.patch().map_or(0, |d| d.lines.len() + usize::from(d.truncated))
    }

    pub fn patch_cursor(&self) -> usize {
        self.cursor
    }

    pub fn set_patch_cursor(&mut self, index: usize) {
        self.cursor = index.min(self.patch_len().saturating_sub(1));
        self.scroll_cursor_into_view();
    }

    fn scroll_cursor_into_view(&mut self) {
        if self.body_pitch <= 0.0 {
            return;
        }
        let top = self.cursor as f32 * self.body_pitch;
        let bottom = top + self.body_pitch;
        if top < self.body_scroll_y {
            self.body_pending = Some(top);
        } else if bottom > self.body_scroll_y + self.body_viewport_h {
            self.body_pending = Some(bottom - self.body_viewport_h);
        }
    }

    /// File list keys: `j` / `k` choose the file, pages move by the visible rows, `g` / `G` jump.
    pub fn navigate_files(&mut self, nav: &NavKeys) {
        let total = self.file_count();
        if total == 0 {
            return;
        }
        if nav.first {
            self.select_file(0);
        } else if nav.last {
            self.select_file(total - 1);
        } else {
            let page = (FILE_ROWS as isize - 1).max(1);
            let delta = nav.lines + nav.pages * page;
            if delta != 0 {
                self.select_file(self.selected.saturating_add_signed(delta));
            }
        }
    }

    /// Patch keys: `j` / `k` move the cursor line, pages move by the visible lines, `g` / `G` jump.
    pub fn navigate_patch(&mut self, nav: &NavKeys) {
        let total = self.patch_len();
        if total == 0 {
            return;
        }
        if nav.first {
            self.set_patch_cursor(0);
        } else if nav.last {
            self.set_patch_cursor(total - 1);
        } else {
            let page = if self.body_pitch > 0.0 { ((self.body_viewport_h / self.body_pitch) as isize - 1).max(1) } else { 10 };
            let delta = nav.lines + nav.pages * page;
            if delta != 0 {
                self.set_patch_cursor(self.cursor.saturating_add_signed(delta));
            }
        }
    }

    /// Indexes of the files whose path (or old path) matches.
    pub fn file_matches(&self, q: &Query) -> Vec<usize> {
        let Some(f) = &self.files else { return Vec::new() };
        (0..f.files.len())
            .filter(|&i| q.is_match(&f.files[i].path) || f.files[i].old_path.as_deref().is_some_and(|o| q.is_match(o)))
            .collect()
    }

    /// Indexes of the patch lines that match.
    pub fn patch_matches(&self, q: &Query) -> Vec<usize> {
        let Some(d) = self.patch() else { return Vec::new() };
        (0..d.lines.len()).filter(|&i| q.is_match(&d.lines[i].text)).collect()
    }

    /// Identifies the data a file search was computed from (it changes with the commit and the file list).
    pub fn files_stamp(&self) -> u64 {
        stamp_of((&self.commit, self.file_count()))
    }

    /// Identifies the data a patch search was computed from.
    pub fn patch_stamp(&self) -> u64 {
        stamp_of((&self.commit, self.selected_file().map(|f| f.path.as_str()), self.patch_len()))
    }

    /// Draws the area. `commit` is the selected commit (for the header); `focus` says which area has the
    /// keyboard focus; `file_hits` / `patch_hits` are the (ascending) rows that match an active search.
    pub fn show(&mut self, ui: &mut egui::Ui, commit: Option<&Commit>, focus: Focus, file_hits: &[usize], patch_hits: &[usize]) {
        // A panel is as tall as what is drawn in it, so fill the height it was given; otherwise the border
        // would jump whenever the content gets shorter (another commit, fewer files).
        ui.set_min_height(ui.available_height());
        let dark = ui.visuals().dark_mode;
        let accent = ui.visuals().selection.stroke.color;
        let (left, right, top) = (ui.max_rect().left(), ui.max_rect().right(), ui.max_rect().top());
        ui.painter().hline(left..=right, top, Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color));

        if let Some(c) = commit {
            ui.horizontal(|ui| {
                ui.monospace(&c.id[..c.id.len().min(8)]);
                ui.label(&c.author);
                ui.weak(&c.date);
                ui.add(egui::Label::new(RichText::new(&c.subject).strong()).truncate());
            });
        }
        if let Some(files) = &self.files {
            if !files.body.is_empty() {
                // Blank lines between paragraphs only waste room here.
                let mut lines = files.body.lines().filter(|l| !l.trim().is_empty());
                let shown: Vec<&str> = lines.by_ref().take(BODY_LINES).collect();
                let more = lines.next().is_some();
                let mut text = shown.join("\n");
                if more {
                    text.push_str("\n...");
                }
                ui.weak(text);
            }
        }
        ui.add_space(2.0);

        if let Some(err) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, err);
            return;
        }
        let Some(files) = &self.files else {
            ui.weak("Loading...");
            return;
        };
        if files.files.is_empty() {
            ui.weak("No changes");
            return;
        }

        // File list and patch rows are exactly their row height apart. This must be set on the outer `ui`:
        // `show_rows` takes the spacing from it to size the content and to pick the rows to draw, so setting it
        // only inside the closure left a gap under the file list and blank rows at the bottom of the patch.
        ui.spacing_mut().item_spacing.y = 0.0;

        // File list.
        let font: FontId = TextStyle::Monospace.resolve(ui.style());
        let row_h = ui.text_style_height(&TextStyle::Monospace) + 4.0;
        self.file_pitch = row_h;
        let files_focused = focus == Focus::Files;
        let mut area = egui::ScrollArea::vertical().id_salt("diff_files").max_height(row_h * FILE_ROWS).auto_shrink([false, true]);
        if let Some(y) = self.file_pending.take() {
            area = area.vertical_scroll_offset(y);
        }
        let mut clicked = None;
        let selected = self.selected;
        let out = area.show_rows(ui, row_h, files.files.len(), |ui, range| {
            let width = ui.available_width();
            for i in range {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click());
                if resp.clicked() {
                    clicked = Some(i);
                }
                if ui.is_rect_visible(rect) {
                    let hit = file_hits.binary_search(&i).is_ok();
                    paint_file_row(ui, rect, &files.files[i], i == selected, files_focused, hit, &font, dark);
                }
            }
        });
        self.file_scroll_y = out.state.clamped_offset().y;
        self.file_viewport_h = out.inner_rect.height();
        if files_focused {
            // `inner_rect` is as tall as the `max_height` even when there are fewer rows (measured), so the
            // outline is cut to the rows that are really there.
            let height = out.inner_rect.height().min(row_h * files.files.len() as f32);
            let list = Rect::from_min_size(out.inner_rect.min, Vec2::new(out.inner_rect.width(), height));
            ui.painter().rect_stroke(list.expand(1.0), 0.0, Stroke::new(2.0, accent), StrokeKind::Inside);
        }
        if let Some(i) = clicked {
            // A clicked row is already visible, so no scrolling. (Assigns the fields directly: `files` is
            // still borrowed from `self.files`.)
            if i != self.selected {
                self.selected = i;
                self.error = None;
            }
        }

        ui.separator();

        // Patch of the selected file.
        // (Not `self.patch()`: that would borrow all of `self`, and the scroll state is updated below.)
        let patch = match (&self.diff, files.files.get(self.selected)) {
            (Some((path, d)), Some(f)) if *path == f.path => Some(d),
            _ => None,
        };
        let Some(diff) = patch else {
            ui.weak("Loading...");
            return;
        };
        if diff.binary {
            ui.weak("Binary file");
            return;
        }
        if diff.lines.is_empty() {
            ui.weak("No textual changes");
            return;
        }
        let colors = theme::diff_colors(dark);
        let line_h = ui.text_style_height(&TextStyle::Monospace) + 2.0;
        self.body_pitch = line_h;
        let patch_focused = focus == Focus::Patch;
        let mut area = egui::ScrollArea::vertical().id_salt("diff_body").auto_shrink(false);
        if let Some(y) = self.body_pending.take() {
            area = area.vertical_scroll_offset(y);
        }
        let truncated = diff.truncated;
        let total = diff.lines.len() + usize::from(truncated);
        let cursor = self.cursor;
        let mut clicked_line = None;
        let out = area.show_rows(ui, line_h, total, |ui, range| {
            let width = ui.available_width();
            for i in range {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, line_h), Sense::click());
                if resp.clicked() {
                    clicked_line = Some(i);
                }
                let painter = ui.painter_at(rect);
                if patch_hits.binary_search(&i).is_ok() {
                    painter.rect_filled(rect, 0.0, theme::search_tint(dark));
                }
                let Some(line) = diff.lines.get(i) else {
                    painter.text(rect.left_center() + Vec2::new(4.0, 0.0), Align2::LEFT_CENTER, "... truncated", font.clone(), colors.meta);
                    continue;
                };
                let color = match line.kind {
                    DiffKind::Add => {
                        painter.rect_filled(rect, 0.0, colors.add.1);
                        colors.add.0
                    }
                    DiffKind::Del => {
                        painter.rect_filled(rect, 0.0, colors.del.1);
                        colors.del.0
                    }
                    DiffKind::Hunk => colors.hunk,
                    DiffKind::Meta => colors.meta,
                    DiffKind::Context => ui.visuals().text_color(),
                };
                if i == cursor {
                    let bg = ui.visuals().selection.bg_fill;
                    painter.rect_filled(rect, 0.0, if patch_focused { bg } else { bg.gamma_multiply(0.35) });
                }
                painter.text(rect.left_center() + Vec2::new(4.0, 0.0), Align2::LEFT_CENTER, &line.text, font.clone(), color);
            }
        });
        self.body_scroll_y = out.state.clamped_offset().y;
        self.body_viewport_h = out.inner_rect.height();
        if patch_focused {
            ui.painter().rect_stroke(out.inner_rect.expand(1.0), 0.0, Stroke::new(2.0, accent), StrokeKind::Inside);
        }
        if let Some(i) = clicked_line {
            self.cursor = i;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_file_row(ui: &egui::Ui, rect: Rect, f: &FileChange, selected: bool, focused: bool, hit: bool, font: &FontId, dark: bool) {
    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    if hit {
        painter.rect_filled(rect, 0.0, theme::search_tint(dark));
    }
    if selected {
        let bg = if focused { visuals.selection.bg_fill } else { visuals.selection.bg_fill.gamma_multiply(0.35) };
        painter.rect_filled(rect, 0.0, bg);
    }
    let y = rect.center().y;
    let letter = f.status.letter();
    painter.text(Pos2::new(rect.left() + 6.0, y), Align2::LEFT_CENTER, letter, font.clone(), theme::status_color(letter, dark));

    // Right-aligned counts; the path gets the width that is left.
    let counts = match (f.added, f.deleted) {
        (Some(a), Some(d)) => (format!("+{a}"), format!("-{d}")),
        _ => ("bin".to_string(), String::new()),
    };
    let colors = theme::diff_colors(dark);
    let mut x = rect.right() - 8.0;
    if !counts.1.is_empty() {
        let r = painter.text(Pos2::new(x, y), Align2::RIGHT_CENTER, &counts.1, font.clone(), colors.del.0);
        x = r.left() - 8.0;
    }
    let r = painter.text(Pos2::new(x, y), Align2::RIGHT_CENTER, &counts.0, font.clone(), if counts.1.is_empty() { colors.meta } else { colors.add.0 });
    let path_right = r.left() - 12.0;
    let clip = Rect::from_min_max(Pos2::new(rect.left() + 24.0, rect.top()), Pos2::new(path_right.max(rect.left() + 24.0), rect.bottom()));
    painter.with_clip_rect(clip).text(Pos2::new(rect.left() + 24.0, y), Align2::LEFT_CENTER, f.label(), font.clone(), visuals.text_color());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::parse::{DiffLine, FileStatus};

    fn file(path: &str) -> FileChange {
        FileChange { status: FileStatus::Modified, path: path.into(), old_path: None, added: Some(1), deleted: Some(0) }
    }

    fn files(names: &[&str]) -> CommitFiles {
        CommitFiles { files: names.iter().map(|n| file(n)).collect(), body: String::new() }
    }

    fn diff() -> FileDiff {
        diff_of(&["@@ -1 +1 @@", "+x"])
    }

    fn diff_of(lines: &[&str]) -> FileDiff {
        FileDiff {
            lines: lines.iter().map(|t| DiffLine { kind: DiffKind::Context, text: t.to_string() }).collect(),
            binary: false,
            truncated: false,
        }
    }

    fn lines(n: isize) -> NavKeys {
        NavKeys { lines: n, ..Default::default() }
    }

    #[test]
    fn requests_files_then_the_first_patch_and_ignores_stale_results() {
        let mut v = DiffView::new();
        assert!(!v.needs_files(), "nothing to load before a commit is chosen");
        v.reset("aaa");
        assert!(v.needs_files());
        assert!(!v.set_files("bbb", files(&["a"])), "a result for another commit is dropped");
        assert!(v.needs_files());
        assert!(v.set_files("aaa", files(&["a", "b"])));
        assert!(!v.needs_files());
        assert_eq!(v.needs_diff().map(|f| f.path.as_str()), Some("a"));
        v.set_diff("aaa", "b", diff());
        assert_eq!(v.needs_diff().map(|f| f.path.as_str()), Some("a"), "a patch for another file is dropped");
        v.set_diff("aaa", "a", diff());
        assert!(v.needs_diff().is_none());
    }

    #[test]
    fn changing_the_file_asks_for_its_patch_and_changing_the_commit_forgets_all() {
        let mut v = DiffView::new();
        v.reset("aaa");
        v.set_files("aaa", files(&["a", "b", "c"]));
        v.set_diff("aaa", "a", diff());
        v.navigate_files(&lines(1));
        assert_eq!(v.selected_file().unwrap().path, "b");
        assert_eq!(v.needs_diff().unwrap().path, "b");
        v.navigate_files(&NavKeys { last: true, ..Default::default() });
        assert_eq!(v.selected_file().unwrap().path, "c");
        v.navigate_files(&lines(5));
        assert_eq!(v.selected_file().unwrap().path, "c", "stops at the end");
        v.navigate_files(&NavKeys { first: true, ..Default::default() });
        assert_eq!(v.selected_file().unwrap().path, "a");
        v.reset("bbb");
        assert!(v.needs_files() && v.selected_file().is_none());
    }

    #[test]
    fn an_error_stops_loading_until_the_file_or_commit_changes() {
        let mut v = DiffView::new();
        v.reset("aaa");
        v.set_files("aaa", files(&["a", "b"]));
        v.set_error("boom".into());
        assert!(v.needs_diff().is_none(), "no retry loop after a failure");
        v.navigate_files(&lines(1));
        assert_eq!(v.needs_diff().unwrap().path, "b", "another file is tried");
        v.set_error("boom".into());
        v.reset("bbb");
        assert!(v.needs_files());
    }

    #[test]
    fn the_patch_cursor_moves_by_lines_and_jumps_and_restarts_with_each_file() {
        let mut v = DiffView::new();
        v.reset("aaa");
        v.set_files("aaa", files(&["a", "b"]));
        v.set_diff("aaa", "a", diff_of(&["l0", "l1", "l2", "l3"]));
        assert_eq!((v.patch_len(), v.patch_cursor()), (4, 0));
        v.navigate_patch(&lines(1));
        v.navigate_patch(&lines(1));
        assert_eq!(v.patch_cursor(), 2);
        v.navigate_patch(&lines(-9));
        assert_eq!(v.patch_cursor(), 0, "stops at the first line");
        v.navigate_patch(&NavKeys { last: true, ..Default::default() });
        assert_eq!(v.patch_cursor(), 3);
        v.navigate_patch(&lines(9));
        assert_eq!(v.patch_cursor(), 3, "stops at the last line");
        v.navigate_files(&lines(1));
        v.set_diff("aaa", "b", diff_of(&["x", "y"]));
        assert_eq!(v.patch_cursor(), 0, "a new file starts at the top");
    }

    #[test]
    fn file_and_patch_searches_find_rows_and_change_stamp_with_the_data() {
        let mut v = DiffView::new();
        v.reset("aaa");
        let mut cf = files(&["src/app.rs", "README.md", "src/ui/app_view.rs"]);
        cf.files[1].old_path = Some("docs/Old.md".into());
        v.set_files("aaa", cf);
        let q = Query::new("app");
        assert_eq!(v.file_matches(&q), vec![0, 2]);
        assert_eq!(v.file_matches(&Query::new("old")), vec![1], "the old path of a rename counts, case-insensitively");
        assert_eq!(v.file_matches(&Query::new("Old")), vec![1]);
        assert_eq!(v.file_matches(&Query::new("OLD")), Vec::<usize>::new(), "an upper-case query is case-sensitive");
        v.set_diff("aaa", "src/app.rs", diff_of(&["fn main()", "let App = 1;", "app()"]));
        assert_eq!(v.patch_matches(&Query::new("app")), vec![1, 2]);
        assert_eq!(v.patch_matches(&Query::new("App")), vec![1]);
        let (fs, ps) = (v.files_stamp(), v.patch_stamp());
        v.reset("bbb");
        assert_ne!(v.files_stamp(), fs);
        assert_ne!(v.patch_stamp(), ps);
    }

    /// Draws the view in a 800x600 window and returns the visible texts with their vertical centres.
    fn painted(ctx: &egui::Context, v: &mut DiffView) -> Vec<(String, f32)> {
        fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<(String, f32)>) {
            match shape {
                egui::Shape::Text(t) => {
                    let y = t.pos.y + t.galley.size().y / 2.0;
                    if clip.y_range().contains(y) {
                        out.push((t.galley.text().to_string(), y));
                    }
                }
                egui::Shape::Vec(all) => all.iter().for_each(|s| walk(s, clip, out)),
                _ => {}
            }
        }
        let mut texts = Vec::new();
        // The first frame only measures; scrolling asked for by a key shows up in the next.
        for _ in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| v.show(ui, None, Focus::Patch, &[], &[]));
            out.textures_delta.clear();
            texts.clear();
            out.shapes.iter().for_each(|c| walk(&c.shape, c.clip_rect, &mut texts));
        }
        texts
    }

    fn long_view(file_count: usize) -> DiffView {
        let mut v = DiffView::new();
        v.reset("aaa");
        let names: Vec<String> = (0..file_count).map(|i| format!("f{i}")).collect();
        v.set_files("aaa", files(&names.iter().map(String::as_str).collect::<Vec<_>>()));
        let lines: Vec<String> = (0..300).map(|i| format!("l{i}.")).collect();
        v.set_diff("aaa", "f0", diff_of(&lines.iter().map(String::as_str).collect::<Vec<_>>()));
        v
    }

    fn line_y(texts: &[(String, f32)], line: usize) -> Option<f32> {
        texts.iter().find(|(t, _)| *t == format!("l{line}.")).map(|(_, y)| *y)
    }

    #[test]
    fn the_patch_is_painted_down_to_the_bottom_and_the_cursor_stays_visible() {
        let ctx = egui::Context::default();
        let mut v = long_view(3);
        let texts = painted(&ctx, &mut v);
        let lowest = texts.iter().filter(|(t, _)| t.starts_with('l')).map(|(_, y)| *y).fold(0.0, f32::max);
        assert!(lowest > 600.0 - 2.0 * v.body_pitch, "blank rows at the bottom: last line at {lowest}");
        for cursor in [10, 25, 40, 150, 299] {
            v.set_patch_cursor(cursor);
            let texts = painted(&ctx, &mut v);
            assert!(line_y(&texts, cursor).is_some_and(|y| y < 600.0), "the cursor line {cursor} is not visible");
        }
        let texts = painted(&ctx, &mut v);
        assert!(line_y(&texts, 299).unwrap() > 600.0 - 2.0 * v.body_pitch, "no blank space after the last line");
    }

    #[test]
    fn no_empty_row_between_the_file_list_and_the_patch() {
        for count in [1, 4, 8, 20] {
            let ctx = egui::Context::default();
            let mut v = long_view(count);
            let texts = painted(&ctx, &mut v);
            let shown = count.min(FILE_ROWS as usize);
            let last_file = texts.iter().find(|(t, _)| *t == format!("f{}", shown - 1)).unwrap().1;
            let gap = line_y(&texts, 0).unwrap() - last_file;
            // Half a file row, the separator and half a patch line.
            assert!(gap < v.file_pitch / 2.0 + v.body_pitch / 2.0 + 12.0, "{count} files: gap {gap}");
        }
    }
}
