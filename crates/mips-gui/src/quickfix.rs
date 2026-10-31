//! Quick fixes extracted from assembler messages ("did you mean 'X'", WA §2.2).
//!
//! The assembler suggests a replacement in messages such as
//! `label 'fac' is not defined - did you mean 'fact'?`,
//! `label 't0' is not defined - did you mean the register '$t0'?` or
//! `unknown instruction 'word' - did you mean the directive '.word'? …`.
//! The fix replaces the token the diagnostic points at
//! ([`diagnostic_span`]) with the suggestion.

use crate::build_report::QuickFix;
use crate::panels::editor::ops::diagnostic_span;
use mips_core::SourceLoc;
#[cfg(test)]
use std::collections::HashMap;

/// The suggestion `X` of a message's `did you mean 'X'`, `did you mean the
/// register 'X'` or `did you mean the directive 'X'`.
pub fn suggestion(message: &str) -> Option<&str> {
    const MEAN: &str = "did you mean ";
    let at = message.find(MEAN)?;
    let mut rest = &message[at + MEAN.len()..];
    for what in ["the register ", "the directive "] {
        if let Some(r) = rest.strip_prefix(what) {
            rest = r;
            break;
        }
    }
    let rest = rest.strip_prefix('\'')?;
    let end = rest.find('\'')?;
    Some(&rest[..end])
}

/// The fix a message suggests for its line, if any: the token at the
/// diagnostic's column replaced by the suggestion. Offered only when that
/// token differs from the suggestion and neither contains spaces (a span
/// without a column is the whole statement, which is never replaced).
pub fn extract(message: &str, line_text: &str, loc: SourceLoc, column: Option<u32>) -> Option<QuickFix> {
    let x = suggestion(message)?;
    if x.is_empty() || x.chars().any(char::is_whitespace) {
        return None;
    }
    let chars = diagnostic_span(line_text, column);
    let token: String = line_text.chars().skip(chars.start).take(chars.len()).collect();
    if token.is_empty() || token == x || token.chars().any(char::is_whitespace) {
        return None;
    }
    Some(QuickFix { loc, chars, replacement: x.to_string(), count: 1 })
}

/// The fixes that apply more than once, as "Fix all N": every fix whose
/// replacement is suggested more than once, with `count` set to how many
/// times (in the order given; exact duplicates are listed once).
///
/// A [`QuickFix`] does not carry its message, so this groups by the
/// replacement; pass the fixes of one message to group by (message,
/// replacement) as WA §2.2 does. Applying every fix of a group is safe,
/// because each one is a valid fix on its own.
#[cfg(test)]
pub fn fix_all(fixes: &[QuickFix]) -> Vec<QuickFix> {
    let mut unique: Vec<&QuickFix> = Vec::new();
    for f in fixes {
        if !unique.iter().any(|u| u.loc == f.loc && u.chars == f.chars && u.replacement == f.replacement) {
            unique.push(f);
        }
    }
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for f in &unique {
        *counts.entry(f.replacement.as_str()).or_default() += 1;
    }
    unique
        .into_iter()
        .filter_map(|f| {
            let count = counts[f.replacement.as_str()];
            (count > 1).then(|| QuickFix { count, ..f.clone() })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::assembler::{AsmOptions, assemble_report};

    fn loc(line: u32) -> SourceLoc {
        SourceLoc::new(0, line)
    }

    #[test]
    fn suggestions_are_read_from_the_three_message_forms() {
        assert_eq!(suggestion("label 'fac' is not defined - did you mean 'fact'?"), Some("fact"));
        assert_eq!(suggestion("label 't0' is not defined - did you mean the register '$t0'?"), Some("$t0"));
        assert_eq!(
            suggestion("unknown instruction 'word' - did you mean the directive '.word'? (directives start with '.')"),
            Some(".word")
        );
        assert_eq!(suggestion("label 'zzz' is not defined"), None);
        assert_eq!(suggestion("did you mean"), None);
    }

    /// Every fix is checked on the assembler's real messages.
    #[test]
    fn fixes_on_real_assembler_output() {
        let cases = [
            // (source line, the line after the fix)
            ("        addd $t0, $t1, $t2", "        add $t0, $t1, $t2"),
            ("main:   jal fac\nfact:   jr $ra", "main:   jal fact"),
            ("        li t0, 5", "        li $t0, 5"),
            ("        lw $t0, 4(t1)", "        lw $t0, 4($t1)"),
            ("        lw $t0, $t1", "        lw $t0, ($t1)"),
            ("        word 5", "        .word 5"),
            ("        mov $t0, $t1", "        move $t0, $t1"),
        ];
        for (src, fixed) in cases {
            let report = assemble_report(src, &AsmOptions::default());
            let d = report.diagnostics.iter().find(|d| d.is_error()).unwrap_or_else(|| panic!("{src}: no error"));
            let line = src.lines().nth(d.loc.line as usize - 1).unwrap();
            let fix = extract(&d.message, line, d.loc, d.column).unwrap_or_else(|| panic!("{}: no fix", d.message));
            let mut out: Vec<char> = line.chars().collect();
            out.splice(fix.chars.clone(), fix.replacement.chars());
            assert_eq!(out.into_iter().collect::<String>(), fixed, "{}", d.message);
            assert_eq!(fix.count, 1);
        }
    }

    #[test]
    fn no_fix_without_a_usable_suggestion() {
        // No suggestion at all.
        assert_eq!(extract("label 'zzz' is not defined", "j zzz", loc(1), Some(3)), None);
        // The token already is the suggestion.
        assert_eq!(extract("x - did you mean 'add'?", "add $t0", loc(1), Some(1)), None);
        // A suggestion with spaces is advice, not a replacement.
        assert_eq!(extract("x - did you mean 'li $v0, 10'?", "exit", loc(1), Some(1)), None);
        // Without a column the span is the whole statement: never replaced.
        assert_eq!(extract("x - did you mean 'add'?", "addd $t0, $t1, $t2", loc(1), None), None);
        // A one-word statement without a column is still one token.
        let fix = extract("unknown instruction 'syscal' - did you mean 'syscall'?", "  syscal", loc(4), None).unwrap();
        assert_eq!((fix.chars, fix.replacement.as_str()), (2..8, "syscall"));
    }

    #[test]
    fn fix_all_groups_repeated_replacements() {
        let fix = |line, r: &str| QuickFix { loc: loc(line), chars: 4..7, replacement: r.into(), count: 1 };
        let fixes = [fix(3, "fact"), fix(9, "move"), fix(12, "fact"), fix(12, "fact"), fix(20, "fact")];
        let all = fix_all(&fixes);
        assert_eq!(all.iter().map(|f| (f.loc.line, f.count)).collect::<Vec<_>>(), vec![(3, 3), (12, 3), (20, 3)]);
        assert!(all.iter().all(|f| f.replacement == "fact"));
        assert!(fix_all(&[fix(1, "a"), fix(2, "b")]).is_empty());
    }
}
