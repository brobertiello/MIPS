//! The keyboard focus ring (SS §3.10): shown only after keyboard navigation.
//!
//! Stub → KIT: keyboard navigation is not tracked yet, so no ring is drawn.

use crate::theme::Palette;
use eframe::egui::{Context, Painter, Rect, Response, Stroke, StrokeKind, Ui};

/// Note this frame's Tab / arrow keys and pointer presses (once per frame).
pub fn track(ctx: &Context) {
    // stub → KIT
    let _ = ctx;
}

/// Whether the keyboard was used to move the focus since the last pointer press.
pub fn keyboard_nav(ctx: &Context) -> bool {
    // stub → KIT
    let _ = ctx;
    false
}

/// Paint the focus ring around a focused control (keyboard navigation only).
pub fn ring(ui: &Ui, response: &Response) {
    if response.has_focus() && keyboard_nav(ui.ctx()) {
        ring_rect(ui.painter(), response.rect, &crate::theme::palette(ui));
    }
}

/// Paint the focus ring around `rect`: 2 px outline, 2 px gap, focus colour.
pub fn ring_rect(painter: &Painter, rect: Rect, p: &Palette) {
    // stub → KIT: Phosphor's dashed ring.
    painter.rect_stroke(rect.expand(2.0), p.btn_radius, Stroke::new(2.0, p.focus), StrokeKind::Outside);
}
