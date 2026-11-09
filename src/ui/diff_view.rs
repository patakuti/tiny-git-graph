//! The diff area under the graph: commit info, the changed files, and the patch of the selected file.
//! It only holds data and draws; `App` decides when to load what and which pane has the focus.

use super::nav::NavKeys;
use super::theme;
use crate::git::diff::CommitFiles;
use crate::git::parse::{Commit, DiffKind, FileChange, FileDiff};
use eframe::egui::{self, Align2, FontId, Pos2, Rect, RichText, Sense, Stroke, TextStyle, Vec2};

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
    /// Why the files or the patch could not be loaded; cleared when the commit or the file changes.
    error: Option<String>,
    file_pending: Option<f32>,
    file_scroll_y: f32,
    file_viewport_h: f32,
    file_pitch: f32,
    body_pending: Option<f32>,
    body_scroll_y: f32,
    body_viewport_h: f32,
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
            self.body_pending = Some(0.0);
        }
    }

    pub fn set_error(&mut self, message: String) {
        self.error = Some(message);
    }

    pub fn select_file(&mut self, index: usize) {
        let total = self.files.as_ref().map_or(0, |f| f.files.len());
        let index = index.min(total.saturating_sub(1));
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

    /// Applies the navigation keys while the diff has the focus: `j` / `k` choose the file, pages scroll
    /// the patch, `g` / `G` jump in the file list.
    pub fn navigate(&mut self, nav: &NavKeys) {
        let total = self.files.as_ref().map_or(0, |f| f.files.len());
        if total == 0 {
            return;
        }
        if nav.first {
            self.select_file(0);
        } else if nav.last {
            self.select_file(total - 1);
        } else if nav.lines != 0 {
            self.select_file(self.selected.saturating_add_signed(nav.lines));
        }
        if nav.pages != 0 {
            let step = (self.body_viewport_h * 0.9).max(1.0);
            let y = self.body_scroll_y + nav.pages as f32 * step;
            self.body_pending = Some(y.max(0.0));
        }
    }

    /// Draws the area. `commit` is the selected commit (for the header); `focused` is whether the diff
    /// has the keyboard focus.
    pub fn show(&mut self, ui: &mut egui::Ui, commit: Option<&Commit>, focused: bool) {
        // A panel is as tall as what is drawn in it, so fill the height it was given; otherwise the border
        // would jump whenever the content gets shorter (another commit, fewer files).
        ui.set_min_height(ui.available_height());
        let dark = ui.visuals().dark_mode;
        let accent = ui.visuals().selection.stroke.color;
        let top = ui.max_rect().top();
        let (left, right) = (ui.max_rect().left(), ui.max_rect().right());
        // The focus is shown by the colour of the border above the area.
        let border = if focused { Stroke::new(3.0, accent) } else { Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color) };
        ui.painter().hline(left..=right, top, border);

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

        // File list.
        let font: FontId = TextStyle::Monospace.resolve(ui.style());
        let row_h = ui.text_style_height(&TextStyle::Monospace) + 4.0;
        self.file_pitch = row_h;
        let mut area = egui::ScrollArea::vertical().id_salt("diff_files").max_height(row_h * FILE_ROWS).auto_shrink([false, true]);
        if let Some(y) = self.file_pending.take() {
            area = area.vertical_scroll_offset(y);
        }
        let mut clicked = None;
        let selected = self.selected;
        let out = area.show_rows(ui, row_h, files.files.len(), |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            for i in range {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click());
                if resp.clicked() {
                    clicked = Some(i);
                }
                if ui.is_rect_visible(rect) {
                    paint_file_row(ui, rect, &files.files[i], i == selected, focused, &font, dark);
                }
            }
        });
        self.file_scroll_y = out.state.clamped_offset().y;
        self.file_viewport_h = out.inner_rect.height();
        if let Some(i) = clicked {
            self.select_file(i);
        }

        ui.separator();

        // Patch of the selected file.
        let Some((path, diff)) = &self.diff else {
            ui.weak("Loading...");
            return;
        };
        if self.selected_file().is_none_or(|f| f.path != *path) {
            ui.weak("Loading...");
            return;
        }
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
        let mut area = egui::ScrollArea::vertical().id_salt("diff_body").auto_shrink(false);
        if let Some(y) = self.body_pending.take() {
            area = area.vertical_scroll_offset(y);
        }
        let truncated = diff.truncated;
        let total = diff.lines.len() + usize::from(truncated);
        let out = area.show_rows(ui, line_h, total, |ui, range| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let width = ui.available_width();
            for i in range {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(width, line_h), Sense::hover());
                let painter = ui.painter_at(rect);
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
                painter.text(rect.left_center() + Vec2::new(4.0, 0.0), Align2::LEFT_CENTER, &line.text, font.clone(), color);
            }
        });
        self.body_scroll_y = out.state.clamped_offset().y;
        self.body_viewport_h = out.inner_rect.height();
    }
}

fn paint_file_row(ui: &egui::Ui, rect: Rect, f: &FileChange, selected: bool, focused: bool, font: &FontId, dark: bool) {
    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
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
        FileDiff { lines: vec![DiffLine { kind: DiffKind::Add, text: "+x".into() }], binary: false, truncated: false }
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
        v.navigate(&NavKeys { lines: 1, ..Default::default() });
        assert_eq!(v.selected_file().unwrap().path, "b");
        assert_eq!(v.needs_diff().unwrap().path, "b");
        v.navigate(&NavKeys { last: true, ..Default::default() });
        assert_eq!(v.selected_file().unwrap().path, "c");
        v.navigate(&NavKeys { lines: 5, ..Default::default() });
        assert_eq!(v.selected_file().unwrap().path, "c", "stops at the end");
        v.navigate(&NavKeys { first: true, ..Default::default() });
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
        v.navigate(&NavKeys { lines: 1, ..Default::default() });
        assert_eq!(v.needs_diff().unwrap().path, "b", "another file is tried");
        v.set_error("boom".into());
        v.reset("bbb");
        assert!(v.needs_files());
    }
}
