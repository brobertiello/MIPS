//! Source lints shown next to the assembler's diagnostics (WA §2.4).

use crate::build_report::Lint;
use crate::panels::editor::highlight::DocNames;
use mips_core::Program;

/// The lints of the source (none when `enabled` is false).
pub fn run(text: &str, names: &DocNames, program: Option<&Program>, delay_slots: bool, enabled: bool) -> Vec<Lint> {
    // stub → WA-MODEL
    let _ = (text, names, program, delay_slots, enabled);
    Vec::new()
}
