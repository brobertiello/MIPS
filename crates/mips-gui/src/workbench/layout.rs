//! Default dock trees.
//!
//! Stub → WORKBENCH-BASE: today's single IDE-style layout, shared by every
//! stage, until the per-stage trees of SS §5.3 and their px targets land.

use crate::panels::Tab;
use egui_dock::{DockState, NodeIndex};

/// The default IDE-style layout (the twelve original tabs).
pub fn default_layout() -> DockState<Tab> {
    // stub → WORKBENCH-BASE
    let mut dock = DockState::new(vec![Tab::Editor, Tab::TextSegment]);
    let tree = dock.main_surface_mut();
    let [left, right] = tree.split_right(NodeIndex::root(), 0.58, vec![Tab::Registers]);
    tree.split_below(left, 0.68, vec![Tab::Console, Tab::Messages, Tab::Pipeline]);
    let [_regs, lower_right] = tree.split_below(right, 0.45, vec![Tab::Memory, Tab::Symbols]);
    tree.split_below(lower_right, 0.5, vec![Tab::Inspector, Tab::Reference, Tab::Bitmap, Tab::Keyboard]);
    dock
}
