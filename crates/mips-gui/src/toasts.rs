//! Toast cards (WN §4.2): the notifier's toasts stacked over the workspace.
//!
//! Stub → NOTIFY: draws nothing yet.

use crate::notify::Notifier;
use eframe::egui::{self, Rect};

/// Where the toast stack sits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToastAnchor {
    /// The workspace (between the header and the bottom chrome).
    pub workspace: Rect,
    /// Height of the history bar and status bar below the workspace.
    pub bottom_chrome: f32,
    /// Gap between cards and from the edges.
    pub gap: f32,
}

/// Draw the toast cards.
pub fn show(ctx: &egui::Context, notifier: &mut Notifier, anchor: ToastAnchor, now: f64) {
    // stub → NOTIFY
    let _ = (ctx, notifier, anchor, now);
}
