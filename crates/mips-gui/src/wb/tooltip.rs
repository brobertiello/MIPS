//! Tooltips (SS §3.11).
//!
//! Standard tooltips are egui's, themed by the visuals. The dark tip explains
//! why a header control is disabled (boards `WbRun state=histstart/histoff`):
//! a 300 px card in the status-bar colours below the control, with a 6 px
//! arrow pointing at it, shown while the pointer is over the control (also
//! when it is disabled).

use super::TypeRole;
use super::metrics::metrics_ctx;
use super::text::{self, Weight};
use crate::theme::{Palette, ThemeId, palette_ctx};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    Area, Color32, Context, CornerRadius, Frame, Id, Margin, Order, Pos2, Rect, Response, Sense, Shape, Stroke, Ui,
    pos2, vec2,
};

/// Width of the dark tip (px, × chrome scale).
pub const DARK_TIP_W: f32 = 300.0;
/// Length of the arrow that points at the control (px).
pub const ARROW: f32 = 6.0;

/// Fill, title and note colours of the dark tip.
pub fn dark_colors(p: &Palette) -> (Color32, Color32, Color32) {
    let note = match p.id {
        ThemeId::Light => p.dashed,
        ThemeId::Dark => p.muted,
        ThemeId::Phosphor => p.status_fg,
    };
    (p.status_bg, p.status_fg, note)
}

/// Where the tip goes: below `anchor`, its left edge under the control's left
/// edge (board `WbRun state=histstart`), slid left when it would leave
/// `screen`; the arrow points up at the control's centre. Returns the card's
/// top-left corner and the arrow's tip.
pub fn dark_position(anchor: Rect, size: eframe::egui::Vec2, screen: Rect) -> (Pos2, Pos2) {
    let x = anchor.left().clamp(screen.left() + 4.0, (screen.right() - size.x - 4.0).max(screen.left()));
    // The arrow stays on the card (a control wider than the card gets it near the card's right end).
    let reach = 2.0 * ARROW;
    let tip_x = anchor.center().x.clamp(x + reach, (x + size.x - reach).max(x + reach));
    let tip = pos2(tip_x, anchor.bottom() + 2.0);
    (pos2(x, tip.y + ARROW), tip)
}

fn dark_body(ui: &mut Ui, p: &Palette, width: f32, title: &str, note: &str) {
    let (_, title_color, note_color) = dark_colors(p);
    let title_font = text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold);
    let title_job = text::layout_glyphs(
        ui.ctx(),
        &[(title, text::format_with(title_font, TypeRole::Ui, title_color))],
        TextWrapping::wrap_at_width(width),
    );
    let note_font = text::font(ui, TypeRole::Caption);
    let note_job = text::layout_glyphs(
        ui.ctx(),
        &[(note, text::format_with(note_font, TypeRole::Caption, note_color))],
        TextWrapping::wrap_at_width(width),
    );
    for laid in [title_job, note_job] {
        if laid.galley.is_empty() {
            continue;
        }
        let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y), Sense::hover());
        laid.paint(ui.painter(), rect.min, title_color);
    }
}

/// Show the dark tip for `response` now (no hover check).
pub fn show_dark(ctx: &Context, id: Id, anchor: Rect, title: &str, note: &str) {
    let p = palette_ctx(ctx);
    let s = metrics_ctx(ctx).s;
    let width = DARK_TIP_W * s;
    let pad = vec2(10.0, 8.0) * s;
    let inner_w = width - 2.0 * pad.x;
    let (bg, _, _) = dark_colors(&p);
    let screen = ctx.content_rect();
    // The height is known from the last frame; the first frame guesses.
    let size_id = id.with("size");
    let size = ctx.data(|d| d.get_temp(size_id)).unwrap_or(vec2(width, 52.0 * s));
    let (pos, tip) = dark_position(anchor, size, screen);
    let shown =
        Area::new(id).order(Order::Tooltip).fixed_pos(pos).interactable(false).constrain(false).show(ctx, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 2.0 * s);
            Frame::new()
                .fill(bg)
                .corner_radius(CornerRadius::same(p.btn_radius))
                .shadow(p.shadow_pop)
                .inner_margin(Margin::symmetric(pad.x as i8, pad.y as i8))
                .show(ui, |ui| {
                    ui.set_width(inner_w);
                    dark_body(ui, &p, inner_w, title, note);
                });
            let arrow = [tip, pos2(tip.x - ARROW, tip.y + ARROW), pos2(tip.x + ARROW, tip.y + ARROW)];
            ui.painter().add(Shape::convex_polygon(arrow.to_vec(), bg, Stroke::NONE));
        });
    let rect = shown.response.rect;
    ctx.data_mut(|d| d.insert_temp(size_id, rect.size()));
}

/// The dark two-line tip (title + note) shown while the pointer is over `response`.
pub fn dark(response: &Response, title: &str, note: &str) {
    if response.contains_pointer() && !response.ctx.input(|i| i.pointer.any_down()) {
        show_dark(&response.ctx, response.id.with("wb-dark-tip"), response.rect, title, note);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Vec2;

    #[test]
    fn the_tip_sits_below_the_control_inside_the_screen() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0));
        let size = Vec2::new(300.0, 50.0);
        let (pos, tip) = dark_position(Rect::from_min_size(pos2(400.0, 10.0), vec2(60.0, 36.0)), size, screen);
        assert_eq!(tip, pos2(430.0, 48.0));
        // The card starts under the control's left edge, below the arrow.
        assert_eq!(pos, pos2(400.0, 54.0));
        // Near the right edge the card slides left but the arrow stays on the control.
        let (pos, tip) = dark_position(Rect::from_min_size(pos2(760.0, 10.0), vec2(36.0, 36.0)), size, screen);
        assert_eq!(pos.x, 800.0 - 300.0 - 4.0);
        assert_eq!(tip.x, 778.0);
        // Under a control wider than the card the arrow stays on the card.
        let (pos, tip) = dark_position(Rect::from_min_size(pos2(10.0, 10.0), vec2(500.0, 36.0)), size, screen);
        assert_eq!(pos.x, 10.0);
        assert!(tip.x <= pos.x + size.x - ARROW, "{tip:?}");
    }

    #[test]
    fn dark_tip_colours_come_from_the_status_tokens() {
        for p in [crate::theme::LIGHT, crate::theme::DARK, crate::theme::PHOSPHOR] {
            let (bg, title, _) = dark_colors(&p);
            assert_eq!(bg, p.status_bg);
            assert_eq!(title, p.status_fg);
        }
    }
}
