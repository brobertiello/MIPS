//! Table helpers: row fills and bars, dashed rules, header cells (SS §3.8).

use crate::theme::Palette;
use eframe::egui::{self, Color32, Painter, Rect, Response, RichText, Shape, Stroke, Ui, pos2};

/// The state of a table or code row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Normal,
    Hot,
    Selected,
    Current,
    Running,
    Warning,
    Error,
    Expansion,
}

/// Fill a row for its state, with the 4 px left bar of the code-line states.
pub fn row_bg(painter: &Painter, rect: Rect, state: RowState, p: &Palette) {
    // stub → KIT: exact fills per SS §1.1.
    let (fill, bar) = match state {
        RowState::Normal => return,
        RowState::Hot | RowState::Selected => (p.hi_bg, None),
        RowState::Current => (p.cur_bg, Some(p.cur_bar)),
        RowState::Running => (p.run_bg, Some(p.run_bar)),
        RowState::Warning => (p.warn_line_bg, Some(p.warn)),
        RowState::Error => (p.bad_bg, Some(p.error)),
        RowState::Expansion => (p.expansion_bg, None),
    };
    painter.rect_filled(rect, 0.0, fill);
    if let Some(bar) = bar {
        let bar_rect = Rect::from_min_max(rect.min, pos2(rect.min.x + 4.0, rect.max.y));
        painter.rect_filled(bar_rect, 0.0, bar);
    }
}

/// A 1 px dashed horizontal rule (3 px dashes, 3 px gaps).
pub fn dashed_rule(painter: &Painter, y: f32, x: egui::Rangef, color: Color32) {
    let line = [pos2(x.min, y), pos2(x.max, y)];
    painter.extend(Shape::dashed_line(&line, Stroke::new(1.0, color), 3.0, 3.0));
}

/// A dashed rectangle outline.
pub fn dashed_rect(painter: &Painter, rect: Rect, stroke: Stroke) {
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
    painter.extend(Shape::dashed_line(&corners, stroke, 3.0, 3.0));
}

/// A table header cell (muted, semi-bold).
pub fn header_cell(ui: &mut Ui, text: &str) -> Response {
    // stub → KIT
    ui.label(RichText::new(text).strong().weak())
}
