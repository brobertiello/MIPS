//! The editor's hover card.

use super::help::Help;
use eframe::egui::{Rect, Response, Sense, Ui, Vec2};
use mips_core::Severity;

/// The hover card for `help` and the line's diagnostics, placed by `anchor` inside `pane`.
pub fn card(ui: &mut Ui, help: &Help, diags: &[(Severity, &str)], anchor: Rect, pane: Rect) -> Response {
    // stub → W-HELP
    let _ = (help, diags, anchor, pane);
    ui.allocate_response(Vec2::ZERO, Sense::hover())
}
