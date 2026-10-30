//! Programmatic edits of the document as one undo step (quick fixes, Locate
//! file, Insert template; WA §2.2, PLAN D26).

use super::ops::Selection;
use crate::document::Document;
use eframe::egui;
use std::ops::Range;

/// Replace a character range of a line (1-based) with `replacement`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEditOp {
    pub line: u32,
    pub chars: Range<usize>,
    pub replacement: String,
}

/// Apply `edits` (back to front) as one undo step; returns the new selection.
pub fn apply_edits(ctx: &egui::Context, doc: &mut Document, edits: &[TextEditOp]) -> Option<Selection> {
    // stub → WA-MODEL
    let _ = (ctx, doc, edits);
    None
}
