//! README.md must describe the simulator as it is: the instructions the
//! assembler really accepts (and those it does not) and the real undo limit.

use mips_core::assembler::pseudo_mnemonics;
use mips_core::{MachineConfig, Op};
use std::path::Path;

fn readme() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
        .replace("\r\n", "\n")
}

/// The Markdown list item (with its continuation lines) that starts with `start`.
fn bullet<'a>(text: &'a str, start: &str) -> &'a str {
    let at = text.find(&format!("\n- {start}")).unwrap_or_else(|| panic!("README has no item starting {start:?}"));
    let item = &text[at + 3..];
    let end = [item.find("\n- "), item.find("\n\n")].into_iter().flatten().min().unwrap_or(item.len());
    &item[..end]
}

/// The `code` spans in `text`.
fn code_spans(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

/// Whether the assembler accepts `name`, or a family of instructions written
/// without its format suffix (`c.eq` for `c.eq.s` and `c.eq.d`).
fn is_instruction(name: &str) -> bool {
    let known = |n: &str| Op::from_mnemonic(n).is_some() || pseudo_mnemonics().contains(&n);
    known(name) || known(&format!("{name}.s")) || known(&format!("{name}.d"))
}

/// `n` with thousands separators, as the README writes numbers (50,000).
fn with_commas(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[test]
fn readme_lists_the_instructions_the_assembler_accepts() {
    let text = readme();
    assert!(!text.contains("every MIPS32"), "the simulator does not implement every MIPS32 instruction");
    let supported = code_spans(bullet(&text, "Instructions:"));
    assert!(supported.len() >= 20, "the Instructions item should name the instructions: {supported:?}");
    let unknown: Vec<&str> = supported.iter().copied().filter(|s| !is_instruction(s)).collect();
    assert!(unknown.is_empty(), "README names instructions the assembler rejects: {unknown:?}");

    let missing = code_spans(bullet(&text, "Not simulated:"));
    assert!(missing.len() >= 5, "the Not simulated item should name instructions: {missing:?}");
    let known: Vec<&str> = missing.iter().copied().filter(|s| is_instruction(s)).collect();
    assert!(known.is_empty(), "README says these are not simulated, but the assembler accepts them: {known:?}");
}

#[test]
fn readme_states_the_real_undo_limit() {
    let text = readme();
    let limit = with_commas(MachineConfig::default().history_limit);
    assert!(
        text.contains(&format!("undo up to {limit} instructions")),
        "README should say step back can undo up to {limit} instructions by default"
    );
    assert!(!text.contains("any number of instructions"), "the undo history is bounded");
}

/// The shortcut table lists every debugger key, including Step Over (F10)
/// and Step Out (F11).
#[test]
fn readme_lists_every_debugger_shortcut() {
    let text = readme();
    let keys = [
        ("F3", "Assemble"),
        ("F5", "Run"),
        ("F6", "Pause"),
        ("F7", "Step"),
        ("F8", "Step back"),
        ("F9", "Toggle breakpoint"),
        ("F10", "Step over"),
        ("F11", "Step out"),
        ("F12", "Reset"),
    ];
    for (key, action) in keys {
        assert!(text.contains(&format!("| {key} | {action}")), "README's shortcut table should list {key} ({action})");
    }
}

#[test]
fn with_commas_groups_thousands() {
    assert_eq!(with_commas(0), "0");
    assert_eq!(with_commas(999), "999");
    assert_eq!(with_commas(50_000), "50,000");
    assert_eq!(with_commas(10_000_000), "10,000,000");
}
