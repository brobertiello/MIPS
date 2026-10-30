//! The included-file body shared by the Included file window and the editor's include tabs.

use super::ViewerEvent;
use crate::breakpoint_list::BreakpointBook;
use eframe::egui::{Ui, Vec2};
use mips_core::{Diagnostic, Machine};
use std::ops::Range;

/// Scroll and caret state of an include body (one per include tab).
#[derive(Clone, Debug, Default)]
pub struct IncludeScroll {
    pub offset: Vec2,
    pub caret_line: Option<u32>,
}

/// What the include body draws.
pub struct IncludeBodyCtx<'a> {
    pub file: u16,
    pub name: &'a str,
    pub text: &'a str,
    pub diags: &'a [Diagnostic],
    pub breakpoints: &'a BreakpointBook,
    pub machine: &'a Machine,
    pub pc_line: Option<u32>,
    pub scroll_to: Option<u32>,
    /// Find matches (line, byte range).
    pub highlights: &'a [(u32, Range<usize>)],
    /// The current match, outlined.
    pub current: Option<(u32, Range<usize>)>,
    pub scroll: &'a mut IncludeScroll,
}

/// Draw an included file read-only; returns what the user did.
pub fn include_body(ui: &mut Ui, cx: IncludeBodyCtx<'_>) -> Vec<ViewerEvent> {
    // stub → INCLUDE
    let _ = (ui, cx);
    Vec::new()
}
