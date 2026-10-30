//! The register edit popover.

use crate::panels::PanelCtx;
use eframe::egui::{Rect, Ui};
use mips_core::RegTarget;

/// The register edit popover's state.
#[derive(Clone, Debug, PartialEq)]
pub struct EditPopover {
    pub target: RegTarget,
    pub name: String,
    pub text: String,
    pub anchor: Rect,
    pub error: Option<String>,
}

impl EditPopover {
    /// A popover editing `target` (shown as `name`), starting from its current value.
    pub fn new(target: RegTarget, name: impl Into<String>, current: u32, anchor: Rect) -> Self {
        Self { target, name: name.into(), text: format!("0x{current:08x}"), anchor, error: None }
    }
}

/// What happened to the popover this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverOutcome {
    Open,
    Saved(u32),
    Cancelled,
}

/// Draw the popover; saving commits through `edit_registers` and `mark_state_edited`.
pub fn show(ui: &mut Ui, pop: &mut EditPopover, cx: &mut PanelCtx) -> PopoverOutcome {
    // stub → B-REGS
    let _ = (ui, pop, cx);
    PopoverOutcome::Open
}
