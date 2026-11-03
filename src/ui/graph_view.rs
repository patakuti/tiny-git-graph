//! Commit list with graph lines, ref labels and keyboard selection.
//! Rows are fixed-height and only the visible range is painted.

use super::theme;
use crate::git::parse::{Commit, RefLabel};
use crate::graph::{GraphRow, Half};
use eframe::egui::{
    self, epaint::CubicBezierShape, Align2, Color32, FontId, Key, Pos2, Rect, Sense, Stroke, TextStyle, Vec2,
};

const AUTHOR_WIDTH: f32 = 140.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelKind {
    /// The local branch HEAD points at.
    Head,
    /// HEAD detached from any branch.
    DetachedHead,
    Local,
    Remote,
    Tag,
}

/// Turns a commit's refs into display labels. `HEAD -> main` becomes one `Head` label for `main`.
pub fn labels(commit: &Commit) -> Vec<(String, LabelKind)> {
    let mut out = Vec::new();
    let mut head_next = false;
    for (i, r) in commit.refs.iter().enumerate() {
        match r {
            RefLabel::Head => match commit.refs.get(i + 1) {
                Some(RefLabel::LocalBranch(_)) => head_next = true,
                _ => out.push(("HEAD".to_string(), LabelKind::DetachedHead)),
            },
            RefLabel::LocalBranch(b) => {
                let kind = if std::mem::take(&mut head_next) { LabelKind::Head } else { LabelKind::Local };
                out.push((b.clone(), kind));
            }
            RefLabel::RemoteBranch(b) => out.push((b.clone(), LabelKind::Remote)),
            RefLabel::Tag(t) => out.push((t.clone(), LabelKind::Tag)),
        }
    }
    out
}

pub struct GraphView {
    /// Lanes beyond this are drawn squeezed into the last lane.
    max_graph_lanes: usize,
    selected: usize,
    /// Scroll position and viewport height from the previous frame.
    scroll_y: f32,
    viewport_h: f32,
    row_pitch: f32,
    pending_scroll: Option<f32>,
}

pub struct ShowOutput {
    /// One past the last row that was painted.
    pub visible_end: usize,
}

impl GraphView {
    pub fn new(max_graph_lanes: usize) -> Self {
        Self {
            max_graph_lanes: max_graph_lanes.max(1),
            selected: 0,
            scroll_y: 0.0,
            viewport_h: 0.0,
            row_pitch: 0.0,
            pending_scroll: None,
        }
    }

    #[cfg(test)]
    pub fn max_graph_lanes(&self) -> usize {
        self.max_graph_lanes
    }

    pub fn selected(&self) -> usize {
        self.selected
    }

    pub fn select(&mut self, index: usize, total: usize) {
        self.selected = index.min(total.saturating_sub(1));
        self.scroll_to_selected();
    }

    fn rows_per_page(&self) -> usize {
        if self.row_pitch > 0.0 {
            ((self.viewport_h / self.row_pitch) as usize).saturating_sub(1).max(1)
        } else {
            10
        }
    }

    fn scroll_to_selected(&mut self) {
        if self.row_pitch <= 0.0 {
            return;
        }
        let top = self.selected as f32 * self.row_pitch;
        let bottom = top + self.row_pitch;
        if top < self.scroll_y {
            self.pending_scroll = Some(top);
        } else if bottom > self.scroll_y + self.viewport_h {
            self.pending_scroll = Some(bottom - self.viewport_h);
        }
    }

    /// Applies navigation keys and returns the hash to copy when `y` is pressed.
    pub fn handle_keys(&mut self, ctx: &egui::Context, commits: &[Commit]) -> Option<String> {
        let total = commits.len();
        if total == 0 {
            return None;
        }
        let page = self.rows_per_page();
        let (mut delta, mut copy) = (0isize, false);
        let mut target = None;
        ctx.input(|i| {
            // Shortcuts with modifiers (Ctrl+P, ...) belong to the app, not to list navigation.
            // Only Shift is allowed, for `G` and `Shift+Space`.
            let shift = i.modifiers.matches_exact(egui::Modifiers::SHIFT);
            if shift {
                if i.key_pressed(Key::G) {
                    target = Some(total - 1);
                }
                if i.key_pressed(Key::Space) {
                    delta -= page as isize;
                }
                return;
            }
            if !i.modifiers.is_none() {
                return;
            }
            if i.key_pressed(Key::Space) {
                delta += page as isize;
            }
            if i.key_pressed(Key::B) {
                delta -= page as isize;
            }
            if i.key_pressed(Key::G) {
                target = Some(0);
            }
            if i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::J) {
                delta += 1;
            }
            if i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::K) {
                delta -= 1;
            }
            if i.key_pressed(Key::PageDown) {
                delta += page as isize;
            }
            if i.key_pressed(Key::PageUp) {
                delta -= page as isize;
            }
            if i.key_pressed(Key::Home) {
                target = Some(0);
            }
            if i.key_pressed(Key::End) {
                target = Some(total - 1);
            }
            copy = i.key_pressed(Key::Y);
        });
        if let Some(t) = target {
            self.select(t, total);
        } else if delta != 0 {
            self.select(self.selected.saturating_add_signed(delta), total);
        }
        copy.then(|| commits[self.selected.min(total - 1)].id.clone())
    }

    pub fn show(&mut self, ui: &mut egui::Ui, commits: &[Commit], rows: &[GraphRow], max_lanes: usize) -> ShowOutput {
        let font: FontId = TextStyle::Body.resolve(ui.style());
        let row_h = ui.text_style_height(&TextStyle::Body) + 6.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        self.row_pitch = row_h;
        let lane_w = row_h * 0.8;
        let graph_w = lane_w * max_lanes.clamp(1, self.max_graph_lanes) as f32;
        let date_w = ui.fonts_mut(|f| f.layout_no_wrap("0000-00-00 00:00".into(), font.clone(), Color32::WHITE).size().x);

        let mut area = egui::ScrollArea::vertical().auto_shrink(false);
        if let Some(y) = self.pending_scroll.take() {
            area = area.vertical_scroll_offset(y.max(0.0));
        }
        let mut visible_end = 0;
        let out = area.show_rows(ui, row_h, commits.len(), |ui, range| {
            visible_end = range.end;
            let width = ui.available_width();
            for i in range {
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::click());
                if resp.clicked() {
                    self.selected = i;
                }
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                paint_row(ui, rect, &commits[i], &rows[i], i == self.selected, &font, lane_w, graph_w, date_w, self.max_graph_lanes);
            }
        });
        self.scroll_y = out.state.clamped_offset().y;
        self.viewport_h = out.inner_rect.height();
        ShowOutput { visible_end }
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_row(
    ui: &egui::Ui,
    rect: Rect,
    commit: &Commit,
    row: &GraphRow,
    selected: bool,
    font: &FontId,
    lane_w: f32,
    graph_w: f32,
    date_w: f32,
    max_graph_lanes: usize,
) {
    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    let dark = visuals.dark_mode;
    if selected {
        painter.rect_filled(rect, 0.0, visuals.selection.bg_fill);
    } else if commit.is_head() {
        painter.rect_filled(rect, 0.0, theme::head_row_tint(dark));
    }

    // Graph lines.
    let lane_x = |lane: u16| rect.left() + lane_w * (lane as usize).min(max_graph_lanes - 1) as f32 + lane_w / 2.0;
    let (y0, ym, y1) = (rect.top(), rect.center().y, rect.bottom());
    for s in &row.segments {
        let stroke = Stroke::new(2.0, theme::lane_color(s.color, dark));
        let (ya, yb) = match s.half {
            Half::Top => (y0, ym),
            Half::Bottom => (ym, y1),
        };
        let (a, b) = (Pos2::new(lane_x(s.from_lane), ya), Pos2::new(lane_x(s.to_lane), yb));
        // Top segments run from the edge to the node, so `from` is at the edge in both halves' geometry.
        if a.x == b.x {
            painter.line_segment([a, b], stroke);
        } else {
            let mid = (ya + yb) / 2.0;
            painter.add(CubicBezierShape::from_points_stroke(
                [a, Pos2::new(a.x, mid), Pos2::new(b.x, mid), b],
                false,
                Color32::TRANSPARENT,
                stroke,
            ));
        }
    }
    let node = Pos2::new(lane_x(row.node_lane), ym);
    let color = theme::lane_color(row.node_color, dark);
    if commit.is_head() {
        painter.circle_filled(node, 5.0, visuals.extreme_bg_color);
        painter.circle_stroke(node, 5.0, Stroke::new(2.5, color));
    } else {
        painter.circle_filled(node, 4.0, color);
    }

    // Right-aligned columns: date, author. The remaining width goes to labels and subject.
    let text_color = visuals.text_color();
    let weak = visuals.weak_text_color();
    let right = rect.right() - 8.0;
    painter.text(Pos2::new(right, ym), Align2::RIGHT_CENTER, &commit.date, font.clone(), weak);
    let author_right = right - date_w - 12.0;
    let author_painter = painter.with_clip_rect(Rect::from_min_max(
        Pos2::new(author_right - AUTHOR_WIDTH, rect.top()),
        Pos2::new(author_right, rect.bottom()),
    ));
    author_painter.text(Pos2::new(author_right, ym), Align2::RIGHT_CENTER, &commit.author, font.clone(), weak);

    let content_right = author_right - AUTHOR_WIDTH - 8.0;
    let content = painter.with_clip_rect(Rect::from_min_max(
        Pos2::new(rect.left() + graph_w, rect.top()),
        Pos2::new(content_right.max(rect.left() + graph_w), rect.bottom()),
    ));
    let mut x = rect.left() + graph_w + 6.0;
    for (name, kind) in labels(commit) {
        let (bg, bold) = match kind {
            LabelKind::Head | LabelKind::DetachedHead => (theme::LABEL_HEAD, true),
            LabelKind::Local => (theme::LABEL_LOCAL, false),
            LabelKind::Remote => (theme::LABEL_REMOTE, false),
            LabelKind::Tag => (theme::LABEL_TAG, false),
        };
        let text = if kind == LabelKind::Tag { format!("tag: {name}") } else { name };
        let galley = content.layout_no_wrap(text, font.clone(), Color32::WHITE);
        let size = galley.size() + Vec2::new(8.0, 2.0);
        let r = Rect::from_min_size(Pos2::new(x, ym - size.y / 2.0), size);
        content.rect_filled(r, 3.0, bg);
        if bold {
            content.rect_stroke(r, 3.0, Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Inside);
        }
        content.galley(r.min + Vec2::new(4.0, 1.0), galley, Color32::WHITE);
        x += size.x + 4.0;
    }
    content.text(Pos2::new(x + 2.0, ym), Align2::LEFT_CENTER, &commit.subject, font.clone(), text_color);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(refs: Vec<RefLabel>) -> Commit {
        Commit { id: "x".into(), parents: vec![], refs, author: String::new(), date: String::new(), subject: String::new() }
    }

    #[test]
    fn head_with_branch_becomes_one_head_label() {
        let c = commit(vec![
            RefLabel::Head,
            RefLabel::LocalBranch("main".into()),
            RefLabel::RemoteBranch("origin/main".into()),
            RefLabel::Tag("v1".into()),
        ]);
        assert_eq!(
            labels(&c),
            vec![
                ("main".into(), LabelKind::Head),
                ("origin/main".into(), LabelKind::Remote),
                ("v1".into(), LabelKind::Tag),
            ]
        );
    }

    #[test]
    fn detached_head_and_plain_branch() {
        assert_eq!(labels(&commit(vec![RefLabel::Head])), vec![("HEAD".into(), LabelKind::DetachedHead)]);
        assert_eq!(
            labels(&commit(vec![RefLabel::LocalBranch("dev".into())])),
            vec![("dev".into(), LabelKind::Local)]
        );
    }
}
