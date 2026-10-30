//! Quick fixes extracted from assembler messages ("did you mean 'X'", WA §2.2).

use crate::build_report::QuickFix;
use mips_core::SourceLoc;

/// The fix a message suggests for its line, if any.
pub fn extract(message: &str, line_text: &str, loc: SourceLoc, column: Option<u32>) -> Option<QuickFix> {
    // stub → WA-MODEL
    let _ = (message, line_text, loc, column);
    None
}

/// The fixes that apply more than once (same message and replacement), as "Fix all N".
pub fn fix_all(fixes: &[QuickFix]) -> Vec<QuickFix> {
    // stub → WA-MODEL
    let _ = fixes;
    Vec::new()
}
