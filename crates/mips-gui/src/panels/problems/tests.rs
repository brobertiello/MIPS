//! Pure tests of the Problems model: cards, grouping, counts, locations, fixes (WA §2.4, §4.3).

use super::*;
use crate::build_report::{LintKind, Problem, ProblemFix, ProblemView, QuickFix};
use mips_core::{Severity, SourceLoc};

fn problem(severity: Severity, file: u16, line: u32, text: &str) -> Problem {
    Problem {
        severity,
        loc: SourceLoc::new(file, line),
        column: None,
        text: text.to_string(),
        source_line: format!("line {line}"),
        fix: None,
        lint: None,
    }
}

fn view(problems: Vec<Problem>) -> ProblemView {
    let errors = problems.iter().filter(|p| p.severity == Severity::Error).count();
    let warnings = problems.len() - errors;
    ProblemView { problems, errors, warnings, from_live: true, checked_at: None }
}

fn delay(line: u32) -> Problem {
    Problem { lint: Some(LintKind::DelaySlot), ..problem(Severity::Warning, 0, line, &format!("delay {line}")) }
}

fn fix_all(line: u32, count: usize) -> Problem {
    let q = QuickFix { loc: SourceLoc::new(0, line), chars: 0..3, replacement: "lw".into(), count };
    Problem {
        fix: Some(ProblemFix::FixAll(q)),
        ..problem(Severity::Error, 0, line, "unknown instruction 'lwz' - did you mean 'lw'?")
    }
}

#[test]
fn errors_come_first_and_delay_slots_share_a_card() {
    let v = view(vec![
        problem(Severity::Warning, 0, 8, "unused"),
        delay(12),
        problem(Severity::Error, 0, 24, "label 'fac' is not defined"),
        delay(34),
        delay(40),
    ]);
    let c = cards(&v, Order::Source, None);
    let members: Vec<Vec<usize>> = c.iter().map(|c| c.members.clone()).collect();
    assert_eq!(members, [vec![2], vec![0], vec![1, 3, 4]], "errors first, then source order");
    assert_eq!(location(&c[2], &v, &[]), "lines 12 \u{2013} 40");
    assert_eq!(location(&c[0], &v, &[]), "line 24");
    assert_eq!(auto_order(&v), Order::Source);
    // A chip shows one kind alone.
    let errors = cards(&v, Order::Source, Some(Severity::Error));
    assert_eq!(errors.len(), 1);
    assert_eq!(errors[0].severity, Severity::Error);
    assert_eq!(cards(&v, Order::Source, Some(Severity::Warning)).len(), 2);
}

#[test]
fn many_problems_group_by_message_errors_first() {
    let mut problems = vec![problem(Severity::Error, 0, 1186, "Missing )")];
    problems.extend((0..38).map(|i| fix_all(1201 + i * 10, 38)));
    problems.extend((0..21).map(|i| problem(Severity::Warning, 0, 12 + i, "Unaligned .word")));
    problems.sort_by_key(|p| p.loc);
    let v = view(problems);
    assert_eq!(v.problems.len(), 60);
    assert_eq!(auto_order(&v), Order::ByMessage);
    let c = cards(&v, Order::ByMessage, None);
    let shape: Vec<(Severity, usize)> = c.iter().map(|c| (c.severity, c.members.len())).collect();
    assert_eq!(shape, [(Severity::Error, 1), (Severity::Error, 38), (Severity::Warning, 21)]);
    assert_eq!(location(&c[0], &v, &[]), "line 1,186 (first)", "the tip's first error");
    assert_eq!(location(&c[1], &v, &[]), "lines 1,201 \u{2013} 1,571");
    assert_eq!(location(&c[2], &v, &[]), "lines 12 \u{2013} 32");
    assert_eq!(
        grouped_footer(c.len(), v.problems.len()),
        "Showing 3 groups (60 problems). Only the first 50 per group are listed \u{2014} fix the first error and re-check."
    );
    // Fix all: one edit per occurrence, all applied together.
    let (text, action) = fix_line(&c[1], &v, &[]).unwrap();
    assert_eq!(text, "Fix all 38 at once");
    let Some(FixAction::Edit(ops)) = action else { panic!("an edit") };
    assert_eq!(ops.len(), 38);
    assert!(ops.iter().all(|o| o.replacement == "lw" && o.chars == (0..3)));
    // Below the threshold the same list stays in source order.
    let small = view(v.problems[..40].to_vec());
    assert_eq!(auto_order(&small), Order::Source);
}

#[test]
fn counts_and_the_badge() {
    let v = view(vec![problem(Severity::Error, 0, 24, "e"), problem(Severity::Warning, 0, 8, "w"), delay(34)]);
    assert_eq!(badge_for(&v), Some(TabBadge { text: Some("3".into()), mark: Some(BadgeMark::Error) }));
    let v = ProblemView { errors: 212, warnings: 1071, ..view(Vec::new()) };
    assert_eq!(badge_for(&v).unwrap().text.as_deref(), Some("1,283"));
    let warnings_only = ProblemView { errors: 0, warnings: 2, ..view(Vec::new()) };
    assert_eq!(badge_for(&warnings_only).unwrap().mark, None);
    assert_eq!(badge_for(&view(Vec::new())), None);
    assert_eq!(count_text(1, "error"), "1 error");
    assert_eq!(count_text(1071, "warning"), "1,071 warnings");
}

#[test]
fn included_files_name_their_lines() {
    let names = vec!["fact.asm".to_string(), "macros.asm".to_string()];
    let v = view((0..173).map(|_| problem(Severity::Error, 1, 88, "Macro expects 1 argument")).collect());
    let c = cards(&v, Order::ByMessage, None);
    assert_eq!(c.len(), 1);
    assert_eq!(location(&c[0], &v, &names), "macros.asm:88 \u{b7} used on 173 lines");
    let one = view(vec![Problem {
        fix: Some(ProblemFix::OpenFile(SourceLoc::new(1, 88))),
        ..problem(Severity::Error, 1, 88, "in macro")
    }]);
    let c = cards(&one, Order::Source, None);
    assert_eq!(location(&c[0], &one, &names), "macros.asm:88");
    assert_eq!(
        fix_line(&c[0], &one, &names),
        Some(("Open macros.asm:88".to_string(), Some(FixAction::Open(SourceLoc::new(1, 88)))))
    );
    let spread = view(vec![problem(Severity::Warning, 1, 4, "w"), problem(Severity::Warning, 1, 9, "w")]);
    let c = cards(&spread, Order::ByMessage, None);
    assert_eq!(location(&c[0], &spread, &names), "macros.asm:4 \u{2013} 9");
    // A message reported in the document and in an included file: the range
    // covers the document's lines only (line numbers of two files never mix).
    let mixed = view(vec![
        problem(Severity::Error, 0, 30, "m"),
        problem(Severity::Error, 0, 12, "m"),
        problem(Severity::Error, 1, 900, "m"),
    ]);
    let c = cards(&mixed, Order::ByMessage, None);
    assert_eq!(c[0].members.len(), 3);
    assert_eq!(location(&c[0], &mixed, &names), "lines 12 \u{2013} 30");
    let only_includes = view(vec![problem(Severity::Error, 1, 1200, "m"), problem(Severity::Error, 2, 7, "m")]);
    let names3 = vec!["fact.asm".to_string(), "macros.asm".to_string(), "io.asm".to_string()];
    let c = cards(&only_includes, Order::ByMessage, None);
    assert_eq!(location(&c[0], &only_includes, &names3), "macros.asm:1,200", "the first problem's file");
    // Open … names a long file's line with separators.
    let far = view(vec![Problem {
        fix: Some(ProblemFix::OpenFile(SourceLoc::new(1, 1200))),
        ..problem(Severity::Error, 1, 1200, "in macro")
    }]);
    let c = cards(&far, Order::Source, None);
    assert_eq!(fix_line(&c[0], &far, &names).unwrap().0, "Open macros.asm:1,200");
}

#[test]
fn fix_lines() {
    let q = QuickFix { loc: SourceLoc::new(0, 24), chars: 10..13, replacement: "fact".into(), count: 1 };
    let v = view(vec![
        Problem { fix: Some(ProblemFix::Quick(q)), ..problem(Severity::Error, 0, 24, "label 'fac' is not defined") },
        Problem {
            fix: Some(ProblemFix::Text("Remove it, or ignore this warning".into())),
            lint: Some(LintKind::UnusedLabel),
            ..problem(Severity::Warning, 0, 30, "\u{201c}buffer\u{201d} is declared but never used")
        },
        problem(Severity::Warning, 0, 40, "no fix"),
    ]);
    let c = cards(&v, Order::Source, None);
    let (text, action) = fix_line(&c[0], &v, &[]).unwrap();
    assert_eq!(text, "Quick fix: change to fact");
    assert_eq!(action, Some(FixAction::Edit(vec![TextEditOp { line: 24, chars: 10..13, replacement: "fact".into() }])));
    assert_eq!(fix_line(&c[1], &v, &[]), Some(("Remove it, or ignore this warning".to_string(), None)));
    assert_eq!(fix_line(&c[2], &v, &[]), None);
}

#[test]
fn goto_selects_the_diagnostic_token() {
    let text = "main:\n    jal  fac   # v0 = fact(n)\n";
    let p = Problem { column: Some(10), ..problem(Severity::Error, 0, 2, "label 'fac' is not defined") };
    assert_eq!(goto(&p, text), Ok(EditorSelect { loc: SourceLoc::new(0, 2), column: 10, len: 3 }));
    // No column: the statement.
    let p = problem(Severity::Error, 0, 2, "x");
    assert_eq!(goto(&p, text), Ok(EditorSelect { loc: SourceLoc::new(0, 2), column: 5, len: 8 }));
    let p = problem(Severity::Error, 1, 7, "x");
    assert_eq!(goto(&p, text), Err(SourceLoc::new(1, 7)));
}

#[test]
fn the_note_says_where_the_list_comes_from() {
    let live = view(Vec::new());
    assert_eq!(source_note(&live), "checked as you type");
    let built = ProblemView { from_live: false, checked_at: None, ..view(Vec::new()) };
    assert_eq!(source_note(&built), "from the last assemble");
    let at = std::time::SystemTime::now();
    let built = ProblemView { from_live: false, checked_at: Some(at), ..view(Vec::new()) };
    let hh_mm = crate::clock::hh_mm(at).unwrap();
    assert_eq!(source_note(&built), format!("from the last assemble ({hh_mm})"));
}
