//! The Run stage's 30 px history bar (RC §5): the recorded steps, breakpoint
//! ticks and the rewind knob.
//!
//! Transitional (CONTRACTS): draws nothing. HOOKS draws its label, R-STORY
//! the bar (stub → HOOKS).

use crate::panels::Action;
use crate::run_state::RunView;
use crate::settings::Settings;
use eframe::egui::Ui;
use mips_core::Machine;

/// What the history bar reads.
pub struct HistoryBarCtx<'a> {
    pub machine: &'a Machine,
    pub run_view: &'a RunView,
    pub settings: &'a Settings,
}

/// Draw the bar; returns `Action::RewindTo(step)` while the knob is dragged.
pub fn show(ui: &mut Ui, cx: &HistoryBarCtx) -> Option<Action> {
    // stub → HOOKS
    let _ = (ui, cx);
    None
}
