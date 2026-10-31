//! The editor's hover card (WA §3.3.7): the diagnostics of the hovered
//! token, then its help in typed sections ([`Help`]), in a 456 px card
//! anchored below the token (above it when there is no room below). The card
//! never follows the pointer and takes no input, so the code under it keeps
//! its hover.

use super::help::Help;
use crate::theme::{Palette, palette};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{self, TypeRole, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    Area, Color32, FontId, Id, LayerId, Margin, Order, Pos2, Rect, Response, Sense, Ui, UiBuilder, Vec2, pos2, vec2,
};
use mips_core::Severity;

/// Width of the card (board px, at the default text size).
pub const CARD_W: f32 = 456.0;
/// The card is at most this share of the pane's width.
pub const MAX_PANE_SHARE: f32 = 0.6;
/// Gap between the token and the card (px, × chrome scale; WbWriteHover).
const GAP: f32 = 8.0;

/// The id of the card's area.
pub fn card_id() -> Id {
    Id::new("mips_editor_hover_card")
}

/// Where a card of `size` goes for a token at `anchor` inside `pane`: below
/// the token, or above it when it fits there and not below; its left edge a
/// little left of the token's, kept inside the pane.
pub fn card_pos(anchor: Rect, size: Vec2, pane: Rect, s: f32) -> Pos2 {
    let gap = GAP * s;
    let x = (anchor.left() - 24.0 * s).min(pane.right() - size.x - gap).max(pane.left() + gap);
    let below = anchor.bottom() + gap;
    let above = anchor.top() - gap - size.y;
    let fits_below = below + size.y <= pane.bottom();
    let fits_above = above >= pane.top();
    let y = if fits_below || !fits_above { below } else { above };
    pos2(x, y)
}

/// The hover card for `help` and the line's diagnostics, placed by `anchor`
/// (the hovered token's rect) inside `pane`. A `help` with an empty title
/// shows only the diagnostics. Returns the card's response (it senses nothing).
///
/// The card is measured before it is placed, so a card for a new token opens
/// at its final place on its first frame (R50: placing it by the previous
/// card's size made it jump for one frame).
pub fn card(ui: &mut Ui, help: &Help, diags: &[(Severity, &str)], anchor: Rect, pane: Rect) -> Response {
    let ctx = ui.ctx().clone();
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = wb::metrics::text_w(ui, CARD_W, false).min(pane.width() * MAX_PANE_SHARE).max(160.0 * s);
    let id = card_id();
    let size = measure(ui, help, diags, &p, width);
    let pos = card_pos(anchor, vec2(width, size.y), pane, s);
    Area::new(id)
        .order(Order::Tooltip)
        .fixed_pos(pos)
        .interactable(false)
        .constrain(false)
        .fade_in(false)
        .show(&ctx, |ui| framed(ui, help, diags, &p, width))
        .response
}

/// The size of the card, from an invisible sizing pass of its content.
pub fn measure(ui: &Ui, help: &Help, diags: &[(Severity, &str)], p: &Palette, width: f32) -> Vec2 {
    let id = card_id().with("measure");
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(width, f32::INFINITY));
    let builder = UiBuilder::new().layer_id(LayerId::new(Order::Tooltip, id)).max_rect(rect).invisible().sizing_pass();
    let mut measuring = Ui::new(ui.ctx().clone(), id, builder);
    *measuring.style_mut() = (**ui.style()).clone();
    framed(&mut measuring, help, diags, p, width);
    measuring.min_rect().size()
}

/// The card's frame with its sections.
fn framed(ui: &mut Ui, help: &Help, diags: &[(Severity, &str)], p: &Palette, width: f32) {
    let s = metrics(ui).s;
    let pad = Margin::symmetric((12.0 * s).round() as i8, (10.0 * s).round() as i8);
    wb::popover_frame(p, p.ink).shadow(p.shadow_menu).inner_margin(pad).show(ui, |ui| {
        let inner = width - 2.0 * (12.0 * s) - 4.0;
        ui.set_width(inner);
        ui.spacing_mut().item_spacing = vec2(0.0, 6.0 * s);
        body(ui, help, diags, p, inner);
    });
}

/// The sections, top to bottom.
fn body(ui: &mut Ui, help: &Help, diags: &[(Severity, &str)], p: &Palette, width: f32) {
    let s = metrics(ui).s;
    for (severity, message) in diags {
        let (glyph, kind, color) = match severity {
            Severity::Error => ("\u{2716}", "Error", p.error),
            Severity::Warning => ("\u{26a0}", "Warning", p.warn),
        };
        let line = format!("{glyph} {kind}: {message}");
        paint_text(ui, &wrapped(ui, &[(&line, fmt(ui, TypeRole::Body, color))], width), color);
    }
    if help.title.is_empty() {
        return;
    }
    if !diags.is_empty() {
        dashed_rule(ui, p, width);
    }
    // Title row: the name (Mono 14 bold) — summary.
    let name_font = sized(ui, true, Weight::Bold, 14.0);
    let title = [
        (help.title.as_str(), TextFormat { font_id: name_font, color: p.ink, ..Default::default() }),
        (" \u{2014} ", fmt(ui, TypeRole::Body, p.body)),
        (help.summary.as_str(), fmt(ui, TypeRole::Body, p.body)),
    ];
    paint_text(ui, &wrapped(ui, &title, width), p.ink);
    if !help.syntax.is_empty() {
        let code = help.syntax.join("\n");
        boxed(ui, &code, sized(ui, true, Weight::Regular, 12.5), (p.ink, p.raised), vec2(8.0, 3.0) * s, width, true);
    }
    if let Some(kind) = &help.kind {
        paint_text(ui, &wrapped(ui, &[(kind, fmt(ui, TypeRole::Caption, p.faint))], width), p.faint);
    }
    if let Some(d) = &help.description {
        paint_text(ui, &wrapped(ui, &[(d, fmt(ui, TypeRole::Body, p.ink))], width), p.ink);
    }
    if let Some(op) = &help.operation {
        boxed(ui, op, sized(ui, true, Weight::Regular, 12.0), (p.ink, p.raised), vec2(8.0, 2.0) * s, width, false);
    }
    if let Some(line) = &help.on_this_line {
        on_this_line(ui, line, p, width);
    }
    for note in &help.notes {
        paint_text(ui, &wrapped(ui, &[(note, fmt(ui, TypeRole::Body, p.body))], width), p.body);
    }
    for hint in &help.hints {
        paint_text(ui, &wrapped(ui, &[(hint, fmt(ui, TypeRole::Caption, p.muted))], width), p.muted);
    }
    if let Some(footer) = &help.footer {
        dashed_rule(ui, p, width);
        let key = sized(ui, false, Weight::Bold, 11.5);
        let runs = footer.runs();
        let runs: Vec<(&str, TextFormat)> = runs
            .iter()
            .map(|(t, bold)| {
                let format = if *bold {
                    TextFormat { font_id: key.clone(), color: p.ink, ..fmt(ui, TypeRole::Caption, p.ink) }
                } else {
                    fmt(ui, TypeRole::Caption, p.muted)
                };
                (t.as_str(), format)
            })
            .collect();
        paint_text(ui, &wrapped(ui, &runs, width), p.muted);
    }
}

/// `on this line` (muted) and the instantiated operation on `hi_bg`.
fn on_this_line(ui: &mut Ui, line: &str, p: &Palette, width: f32) {
    let s = metrics(ui).s;
    let label = text::layout_glyphs(
        ui.ctx(),
        &[("on this line", fmt(ui, TypeRole::Ui, p.muted))],
        TextWrapping::no_max_width(),
    );
    let gap = 8.0 * s;
    let pad = vec2(8.0, 2.0) * s;
    let chip_font = sized(ui, true, Weight::SemiBold, 12.0);
    let room = (width - label.size().x - gap - 2.0 * pad.x).max(40.0);
    let chip = text::layout_glyphs(
        ui.ctx(),
        &[(line, TextFormat { font_id: chip_font, color: p.hi_ink, ..Default::default() })],
        TextWrapping::truncate_at_width(room),
    );
    let h = label.size().y.max(chip.size().y + 2.0 * pad.y);
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    label.paint(ui.painter(), pos2(rect.left(), rect.center().y - label.size().y / 2.0), p.muted);
    let chip_rect = Rect::from_min_size(
        pos2(rect.left() + label.size().x + gap, rect.center().y - chip.size().y / 2.0 - pad.y),
        chip.size() + 2.0 * pad,
    );
    ui.painter().rect_filled(chip_rect, 0.0, p.hi_bg);
    chip.paint(ui.painter(), chip_rect.min + pad, p.hi_ink);
}

/// Text on a fill with padding: the syntax box (full width) or the operation chip.
fn boxed(ui: &mut Ui, code: &str, font: FontId, (color, fill): (Color32, Color32), pad: Vec2, width: f32, full: bool) {
    let laid = text::layout_glyphs(
        ui.ctx(),
        &[(code, TextFormat { font_id: font, color, ..Default::default() })],
        TextWrapping::wrap_at_width((width - 2.0 * pad.x).max(20.0)),
    );
    let w = if full { width } else { (laid.size().x + 2.0 * pad.x).min(width) };
    let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * pad.y), Sense::hover());
    let fill_rect = Rect::from_min_size(rect.min, vec2(w, rect.height()));
    ui.painter().rect_filled(fill_rect, 0.0, fill);
    laid.paint(ui.painter(), rect.min + pad, color);
}

/// A 1 px dashed rule across the card.
fn dashed_rule(ui: &mut Ui, p: &Palette, width: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
    wb::table::dashed_rule(ui.painter(), rect.center().y, rect.x_range(), p.dashed);
}

/// The format of a role in `color`.
fn fmt(ui: &Ui, role: TypeRole, color: Color32) -> TextFormat {
    text::format(ui, role, color)
}

/// A font of `px` board px in the sans or mono family of `weight`.
fn sized(ui: &Ui, mono: bool, weight: Weight, px: f32) -> FontId {
    FontId::new(px * text::scale(ui.style(), mono), text::family(ui.ctx(), mono, weight))
}

/// Runs laid out wrapped at `width`.
fn wrapped(ui: &Ui, runs: &[(&str, TextFormat)], width: f32) -> GlyphText {
    text::layout_glyphs(ui.ctx(), runs, TextWrapping::wrap_at_width(width.max(20.0)))
}

/// Allocate and paint laid-out text.
fn paint_text(ui: &mut Ui, laid: &GlyphText, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min - laid.galley.rect.min.to_vec2(), color);
    }
}

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;
