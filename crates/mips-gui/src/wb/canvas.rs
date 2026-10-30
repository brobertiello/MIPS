//! The workbench canvas: the background grid and Phosphor's scanlines (SS §4.2, §1.4).

use crate::theme::Palette;
use eframe::egui::{Context, Painter, Rect};

/// Paint the 24 px background grid.
pub fn grid(painter: &Painter, rect: Rect, p: &Palette) {
    // stub → KIT
    let _ = (painter, rect, p);
}

/// Paint the Phosphor scanline overlay over `rect` (nothing in other themes).
pub fn scanlines(ctx: &Context, rect: Rect) {
    // stub → KIT
    let _ = (ctx, rect);
}
