//! Table helpers: row fills and bars, dashed rules, header cells (SS §3.8).
//!
//! Tables are hand-drawn virtual lists or `egui_extras` tables: a header in
//! muted 600 Caption text, rows of 24 px (values 22 px) separated by 1 px
//! dashed rules, the hot row on the highlight fill, values that never wrap.
//! Code rows use the code-line state fills with a 4 px bar on the left edge
//! (SS §1.1).

use crate::theme::Palette;
use eframe::egui::{self, Color32, Painter, Rect, Shape, Stroke, pos2};
#[cfg(test)]
use {
    super::TypeRole,
    super::text::{self, Weight},
    crate::theme::palette,
    eframe::egui::text::TextWrapping,
    eframe::egui::{Response, Sense, Ui, vec2},
};

/// The state of a table or code row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowState {
    Normal,
    Hot,
    #[cfg(test)]
    Selected,
    Current,
    Running,
    Warning,
    Error,
    #[cfg(test)]
    Expansion,
}

/// Width of the bar that marks a code row's state (px).
pub const ROW_BAR_W: f32 = 4.0;

/// Fill and left-bar colour of a row state (`None` = no fill / no bar).
pub fn row_colors(state: RowState, p: &Palette) -> (Option<Color32>, Option<Color32>) {
    match state {
        RowState::Normal => (None, None),
        RowState::Hot => (Some(p.hi_bg), None),
        #[cfg(test)]
        RowState::Selected => (Some(p.field), None),
        RowState::Current => (Some(p.cur_bg), Some(p.cur_bar)),
        RowState::Running => (Some(p.run_bg), Some(p.run_bar)),
        RowState::Warning => (Some(p.warn_line_bg), None),
        RowState::Error => (Some(p.bad_bg), Some(p.error)),
        #[cfg(test)]
        RowState::Expansion => (Some(p.expansion_bg), None),
    }
}

/// The text colour that replaces every other colour on a row (Phosphor's
/// inverted highlight: `cur_ink` / `hi_ink` on the current and hot rows).
pub fn row_ink(state: RowState, p: &Palette) -> Option<Color32> {
    match state {
        RowState::Current => p.cur_ink,
        RowState::Hot if p.is_phosphor() => Some(p.hi_ink),
        _ => None,
    }
}

/// Whether `faint` text may stay on a row (faint lives on panel and canvas
/// only; tinted rows use `muted`, SS §1.2).
#[cfg(test)]
pub fn row_allows_faint(state: RowState) -> bool {
    state == RowState::Normal
}

/// Fill a row for its state, with the 4 px left bar of the code-line states.
pub fn row_bg(painter: &Painter, rect: Rect, state: RowState, p: &Palette) {
    let (fill, bar) = row_colors(state, p);
    if let Some(fill) = fill {
        painter.rect_filled(rect, 0.0, fill);
    }
    if let Some(bar) = bar {
        let bar_rect = Rect::from_min_max(rect.min, pos2(rect.min.x + ROW_BAR_W, rect.max.y));
        painter.rect_filled(bar_rect, 0.0, bar);
    }
}

/// A 1 px dashed horizontal rule (3 px dashes, 3 px gaps).
pub fn dashed_rule(painter: &Painter, y: f32, x: egui::Rangef, color: Color32) {
    // On the pixel centre, so the 1 px line stays crisp.
    let y = (y - 0.5).round() + 0.5;
    let line = [pos2(x.min, y), pos2(x.max, y)];
    painter.extend(Shape::dashed_line(&line, Stroke::new(1.0, color), 3.0, 3.0));
}

/// A dashed rectangle outline.
pub fn dashed_rect(painter: &Painter, rect: Rect, stroke: Stroke) {
    let corners = [rect.left_top(), rect.right_top(), rect.right_bottom(), rect.left_bottom(), rect.left_top()];
    painter.extend(Shape::dashed_line(&corners, stroke, 3.0, 3.0));
}

/// A table header cell: Caption-size text in muted 600, one line, cut with "…".
#[cfg(test)]
pub fn header_cell(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    let font = text::font_weighted(ui, TypeRole::Caption, Weight::SemiBold);
    let format = text::format_with(font, TypeRole::Ui, p.muted);
    let width = ui.available_width().max(1.0);
    let laid = text::layout_glyphs(ui.ctx(), &[(text, format)], TextWrapping::truncate_at_width(width));
    let (rect, response) = ui.allocate_exact_size(vec2(laid.size().x, laid.size().y), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, p.muted);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, PHOSPHOR};

    #[test]
    fn row_states_use_the_code_line_tokens() {
        for p in [LIGHT, DARK, PHOSPHOR] {
            assert_eq!(row_colors(RowState::Normal, &p), (None, None));
            assert_eq!(row_colors(RowState::Hot, &p), (Some(p.hi_bg), None));
            assert_eq!(row_colors(RowState::Current, &p), (Some(p.cur_bg), Some(p.cur_bar)));
            assert_eq!(row_colors(RowState::Running, &p), (Some(p.run_bg), Some(p.run_bar)));
            assert_eq!(row_colors(RowState::Warning, &p), (Some(p.warn_line_bg), None));
            assert_eq!(row_colors(RowState::Error, &p), (Some(p.bad_bg), Some(p.error)));
            assert_eq!(row_colors(RowState::Expansion, &p).0, Some(p.expansion_bg));
            assert_eq!(row_ink(RowState::Current, &p), p.cur_ink);
            assert!(row_allows_faint(RowState::Normal) && !row_allows_faint(RowState::Running));
        }
    }

    #[test]
    fn row_bg_paints_fill_and_bar() {
        let ctx = egui::Context::default();
        let out = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| {
            let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 24.0));
            row_bg(ui.painter(), rect, RowState::Error, &LIGHT);
            row_bg(ui.painter(), rect, RowState::Normal, &LIGHT);
            dashed_rule(ui.painter(), 24.0, egui::Rangef::new(0.0, 30.0), LIGHT.dashed);
        });
        let rects: Vec<_> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Rect(r) => Some((r.rect, r.fill)),
                _ => None,
            })
            .collect();
        assert_eq!(rects.len(), 2, "fill and bar only: {rects:?}");
        assert_eq!(rects[0].1, LIGHT.bad_bg);
        assert_eq!((rects[1].0.width(), rects[1].1), (ROW_BAR_W, LIGHT.error));
        let dashes = out.shapes.iter().filter(|c| matches!(c.shape, Shape::LineSegment { .. })).count();
        assert_eq!(dashes, 5, "30 px of 3 px dashes and 3 px gaps");
    }
}
