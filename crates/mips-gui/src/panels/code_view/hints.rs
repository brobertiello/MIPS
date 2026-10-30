//! The hint engine: per-line value hints for the CODE view.

use super::story::{RowKind, StoryCtx};
use mips_core::isa::Op;
use mips_core::{Machine, Preview, RegSlot, SourceLoc};
use std::collections::HashMap;
use std::ops::Range;

/// The listing entries of one visible source line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineSpan {
    pub loc: SourceLoc,
    pub entries: Range<usize>,
}

/// The hint shown at the end of a code line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub text: String,
    pub kind: Option<RowKind>,
    pub strong: bool,
}

/// Computes the hints of the visible lines, cached per snapshot.
#[derive(Debug, Default)]
pub struct HintEngine {
    hints: HashMap<SourceLoc, Hint>,
}

impl HintEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// The hints of the visible lines.
    pub fn hints(
        &mut self,
        machine: &Machine,
        cx: &StoryCtx,
        preview: Option<&Preview>,
        visible: &[LineSpan],
    ) -> &HashMap<SourceLoc, Hint> {
        // stub → R-STORY
        let _ = (machine, cx, preview, visible);
        self.hints.clear();
        &self.hints
    }
}

/// A value as a hint shows it (by the register and the instruction that produced it).
pub fn fmt_value(reg: Option<RegSlot>, value: u32, producer: Option<Op>) -> String {
    // stub → R-STORY
    let _ = (reg, producer);
    format!("0x{value:08x}")
}
