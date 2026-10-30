//! Source lints shown next to the assembler's diagnostics (WA §2.4, PLAN D21).
//!
//! Three checks the assembler does not make:
//!
//! * [`LintKind::UnusedLabel`]: a label declared in `.data` / `.kdata` that is
//!   never referred to.
//! * [`LintKind::DelaySlot`] (only while delay slots are off): a branch or jump
//!   whose next statement is not a `nop`, which would behave differently with
//!   delay slots on.
//! * [`LintKind::KernelRegister`]: a write to `$k0` / `$k1` outside `.ktext`.
//!
//! When the source assembled, the delay-slot and `$k0`/`$k1` checks read the
//! program's words (exact, also through pseudo-instructions and macros);
//! otherwise they read the text.

use crate::build_report::{Lint, LintKind};
use crate::panels::editor::highlight::{DocNames, TokenKind, classify_line, strip_comment};
use crate::run_loop::group_thousands;
use mips_core::isa::registers::parse_gpr;
use mips_core::isa::usage::{Reg, reg_usage};
use mips_core::isa::{Op, decode};
use mips_core::layout::Segment;
use mips_core::{Program, SourceLoc};
use std::collections::HashSet;

/// The fix line of an unused label (verbatim, WA §2.4).
pub const UNUSED_LABEL_FIX: &str = "Remove it, or ignore this warning";

/// The fix line of the delay-slot check (verbatim, WA §2.4).
pub const DELAY_SLOT_FIX: &str = "Add a nop after it to behave the same in both modes";

/// `$k0` and `$k1`.
const KERNEL_REGS: [usize; 2] = [26, 27];

/// Pseudo-instructions that end in a branch (the real branch mnemonics are
/// recognised through [`Op::has_delay_slot`]).
const BRANCH_PSEUDOS: &[&str] =
    &["b", "bal", "beqz", "bnez", "blt", "bltu", "bgt", "bgtu", "ble", "bleu", "bge", "bgeu"];

/// Mnemonics whose first register operand is read, not written.
const READS_FIRST: &[&str] = &[
    "sb", "sh", "sw", "swl", "swr", "sc", "swc1", "sdc1", "s.s", "s.d", "sd", "usw", "ush", "jr", "mtc0", "mtc1",
    "mtc1.d", "mthi", "mtlo", "mult", "multu", "madd", "maddu", "msub", "msubu", "teq", "tne", "tge", "tgeu", "tlt",
    "tltu", "teqi", "tnei", "tgei", "tgeiu", "tlti", "tltiu",
];

/// Directives that put words into the segment they appear in.
const DATA_DIRECTIVES: &[&str] =
    &[".word", ".half", ".byte", ".float", ".double", ".ascii", ".asciiz", ".asciz", ".space"];

/// The text of an unused-label lint (verbatim pattern).
pub fn unused_label_text(name: &str) -> String {
    format!("\u{201c}{name}\u{201d} is declared but never used")
}

/// The text of a delay-slot lint; `next_line` is the 1-based line that would also run.
pub fn delay_slot_text(next_line: u32) -> String {
    format!(
        "Delay-slot check: if delay slots are turned on, line {} would also run when this branch is taken.",
        group_thousands(u64::from(next_line))
    )
}

/// The text of a `$k0` / `$k1` lint.
pub fn kernel_register_text(reg: &str) -> String {
    format!("{reg} belongs to the exception handler \u{2014} the handler may overwrite it at any time.")
}

/// The labels, macros and `.eqv` constants `text` defines, each with the
/// 1-based line of its first definition (as the editor's highlighter
/// gathers them).
pub fn doc_names(text: &str) -> DocNames {
    let mut names = DocNames::default();
    for (idx, line) in text.split('\n').enumerate() {
        let line_no = idx as u32 + 1;
        let tokens = classify_line(line, None);
        let mut words = tokens.iter().filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment));
        let mut directive: Option<String> = None;
        for t in words.by_ref() {
            let text = &line[t.range.clone()];
            match t.kind {
                TokenKind::LabelDef if text != ":" => {
                    names.labels.entry(text.to_string()).or_insert(line_no);
                }
                TokenKind::LabelDef => {}
                TokenKind::Directive => {
                    directive = Some(text.to_ascii_lowercase());
                    break;
                }
                _ => break,
            }
        }
        let Some(directive) = directive else { continue };
        let Some(name) = words.next() else { continue };
        let name_text = &line[name.range.clone()];
        match (directive.as_str(), name.kind) {
            (".macro", TokenKind::MacroName) => {
                names.macros.entry(name_text.to_string()).or_insert(line_no);
            }
            (".eqv", TokenKind::EqvName) => {
                let value = strip_comment(&line[name.range.end..]).trim().to_string();
                names.eqvs.entry(name_text.to_string()).or_insert((line_no, value));
            }
            _ => {}
        }
    }
    names
}

/// Which segment the following statements go to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Text,
    KText,
    Data,
}

/// One statement of a code section, as read from the text.
struct Statement<'a> {
    line: u32,
    section: Section,
    mnemonic: String,
    /// The register operands as written.
    registers: Vec<&'a str>,
    /// The number of operands (commas + 1).
    operands: usize,
}

impl Statement<'_> {
    fn is_branch(&self) -> bool {
        Op::from_mnemonic(&self.mnemonic).is_some_and(Op::has_delay_slot)
            || BRANCH_PSEUDOS.contains(&self.mnemonic.as_str())
    }

    fn is_nop(&self) -> bool {
        self.mnemonic == "nop"
    }

    /// The register this statement writes as its first operand, if any.
    fn first_written(&self) -> Option<&str> {
        let first = *self.registers.first()?;
        let m = self.mnemonic.as_str();
        let reads = READS_FIRST.contains(&m)
            || (self.is_branch() && m != "jalr")
            || (m == "jalr" && self.operands < 2)
            || (matches!(m, "div" | "divu") && self.operands < 3);
        (!reads).then_some(first)
    }
}

/// What one pass over the text finds.
#[derive(Default)]
struct Scan<'a> {
    statements: Vec<Statement<'a>>,
    /// Labels declared in a data section: (name, line).
    data_labels: Vec<(&'a str, u32)>,
    /// Every name used as a label reference.
    used: HashSet<&'a str>,
}

fn scan<'a>(text: &'a str, names: &DocNames) -> Scan<'a> {
    let mut out = Scan::default();
    let mut section = Section::Text;
    let mut in_macro = false;
    for (idx, raw) in text.split('\n').enumerate() {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let line_no = idx as u32 + 1;
        let tokens = classify_line(line, Some(names));
        let sig: Vec<(TokenKind, &'a str)> = tokens
            .iter()
            .filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment))
            .map(|t| (t.kind, &line[t.range.clone()]))
            .collect();
        for &(kind, word) in &sig {
            if kind == TokenKind::LabelRef {
                out.used.insert(word);
            }
        }
        let mut rest = sig.as_slice();
        while let [(TokenKind::LabelDef, word), tail @ ..] = rest {
            if *word != ":" && !in_macro && section == Section::Data && names.labels.get(*word) == Some(&line_no) {
                out.data_labels.push((word, line_no));
            }
            rest = tail;
        }
        let Some(&(kind, head)) = rest.first() else { continue };
        let lower = head.to_ascii_lowercase();
        if kind == TokenKind::Directive {
            match lower.as_str() {
                ".text" => section = Section::Text,
                ".ktext" => section = Section::KText,
                ".data" | ".kdata" => section = Section::Data,
                ".macro" => in_macro = true,
                ".end_macro" => in_macro = false,
                _ => {}
            }
            if !(DATA_DIRECTIVES.contains(&lower.as_str()) && section != Section::Data) {
                continue;
            }
        }
        if in_macro || section == Section::Data {
            continue;
        }
        let operands =
            rest[1..].iter().filter(|(k, w)| *k == TokenKind::Punct && *w == ",").count() + usize::from(rest.len() > 1);
        let registers = rest[1..].iter().filter(|(k, _)| *k == TokenKind::Register).map(|&(_, w)| w).collect();
        out.statements.push(Statement { line: line_no, section, mnemonic: lower, registers, operands });
    }
    out
}

/// The lints of the source (none when `enabled` is false). `names` are the
/// names the text defines ([`doc_names`]); `program` is the assembled
/// source, when it assembled; `delay_slots` is the setting it is assembled with.
pub fn run(text: &str, names: &DocNames, program: Option<&Program>, delay_slots: bool, enabled: bool) -> Vec<Lint> {
    if !enabled {
        return Vec::new();
    }
    let scan = scan(text, names);
    let mut lints = Vec::new();
    for &(name, line) in &scan.data_labels {
        if !scan.used.contains(name) {
            lints.push(Lint {
                kind: LintKind::UnusedLabel,
                loc: SourceLoc::new(0, line),
                text: unused_label_text(name),
                fix: Some(UNUSED_LABEL_FIX.to_string()),
            });
        }
    }
    match program {
        Some(p) => {
            if !delay_slots {
                lints.extend(delay_slot_lints_from_program(p));
            }
            lints.extend(kernel_register_lints_from_program(p));
        }
        None => {
            if !delay_slots {
                lints.extend(delay_slot_lints_from_text(&scan.statements));
            }
            lints.extend(kernel_register_lints_from_text(&scan.statements));
        }
    }
    lints.sort_by_key(|l| l.loc);
    lints
}

fn delay_slot_lint(branch: SourceLoc, next_line: u32) -> Lint {
    Lint {
        kind: LintKind::DelaySlot,
        loc: branch,
        text: delay_slot_text(next_line),
        fix: Some(DELAY_SLOT_FIX.to_string()),
    }
}

fn kernel_register_lint(loc: SourceLoc, reg: &str) -> Lint {
    Lint { kind: LintKind::KernelRegister, loc, text: kernel_register_text(reg), fix: None }
}

/// A branch or jump (the last word of its statement) followed by a word that
/// is not a `nop`, in the main file.
fn delay_slot_lints_from_program(program: &Program) -> Vec<Lint> {
    let mut lints = Vec::new();
    for e in &program.text {
        let last_word = u16::from(e.expansion_index) + 1 >= u16::from(e.expansion_len);
        if e.loc.file != 0 || !last_word || !decode(e.word).is_some_and(|i| i.op.has_delay_slot()) {
            continue;
        }
        if let Some(next) = program.text_at(e.addr.wrapping_add(4))
            && next.word != 0
            && next.loc.file == 0
        {
            lints.push(delay_slot_lint(e.loc, next.loc.line));
        }
    }
    lints.dedup_by_key(|l| l.loc);
    lints
}

/// Words outside `.ktext` that write `$k0` / `$k1`, once per line and register.
fn kernel_register_lints_from_program(program: &Program) -> Vec<Lint> {
    let mut seen: HashSet<(SourceLoc, usize)> = HashSet::new();
    let mut lints = Vec::new();
    for e in &program.text {
        if e.loc.file != 0 || Segment::of(e.addr) == Segment::KText {
            continue;
        }
        let Some(instr) = decode(e.word) else { continue };
        let usage = reg_usage(&instr);
        for k in KERNEL_REGS {
            if usage.writes_reg(Reg::Gpr(k as u8)) && seen.insert((e.loc, k)) {
                lints.push(kernel_register_lint(e.loc, if k == 26 { "$k0" } else { "$k1" }));
            }
        }
    }
    lints
}

/// The text form of the delay-slot check: the next statement of the same
/// section (sections continue where they left off).
fn delay_slot_lints_from_text(statements: &[Statement]) -> Vec<Lint> {
    let mut lints = Vec::new();
    let mut pending: [Option<u32>; 2] = [None, None];
    for s in statements {
        let slot = &mut pending[usize::from(s.section == Section::KText)];
        if let Some(branch) = slot.take()
            && !s.is_nop()
        {
            lints.push(delay_slot_lint(SourceLoc::new(0, branch), s.line));
        }
        *slot = s.is_branch().then_some(s.line);
    }
    lints
}

/// The text form of the `$k0`/`$k1` check: the first register operand of a
/// statement outside `.ktext`, when the instruction writes it.
fn kernel_register_lints_from_text(statements: &[Statement]) -> Vec<Lint> {
    statements
        .iter()
        .filter(|s| s.section != Section::KText)
        .filter_map(|s| {
            let reg = s.first_written()?;
            parse_gpr(reg)
                .filter(|n| KERNEL_REGS.contains(n))
                .map(|_| kernel_register_lint(SourceLoc::new(0, s.line), reg))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::assembler::{AsmOptions, assemble};

    fn lints(src: &str, delay_slots: bool) -> Vec<Lint> {
        run(src, &doc_names(src), None, delay_slots, true)
    }

    fn lints_assembled(src: &str) -> Vec<Lint> {
        let program = assemble(src, &AsmOptions::default()).unwrap_or_else(|e| panic!("{e:?}"));
        run(src, &doc_names(src), Some(&program), false, true)
    }

    fn summary(lints: &[Lint]) -> Vec<(LintKind, u32)> {
        lints.iter().map(|l| (l.kind, l.loc.line)).collect()
    }

    const PROGRAM: &str = "        .data
buffer: .space 64
title:  .asciiz \"hi\"
table:  .word 1, 2
        .globl table
        .text
main:   la $a0, title
        li $v0, 4
        syscall
        beq $t0, $zero, done
        nop
        bnez $t1, main
        li $v0, 1
        jal helper
done:   li $v0, 10
        syscall
helper: move $k0, $t0
        sw $k1, 0($sp)
        jr $ra
        .ktext 0x80000180
        mfc0 $k1, $14
        eret
";

    #[test]
    fn doc_names_match_the_definitions() {
        let src = "main: nop\n.macro print(%x)\n.end_macro\n.eqv SIZE 64 # bytes\nmain: nop\n";
        let names = doc_names(src);
        assert_eq!(names.labels.get("main"), Some(&1), "the first definition wins");
        assert_eq!(names.macros.get("print"), Some(&2));
        assert_eq!(names.eqvs.get("SIZE"), Some(&(4, "64".to_string())));
    }

    #[test]
    fn unused_data_labels() {
        let found = lints(PROGRAM, true);
        let unused: Vec<&Lint> = found.iter().filter(|l| l.kind == LintKind::UnusedLabel).collect();
        assert_eq!(unused.len(), 1, "{found:?}");
        assert_eq!(unused[0].loc, SourceLoc::new(0, 2));
        assert_eq!(unused[0].text, "\u{201c}buffer\u{201d} is declared but never used");
        assert_eq!(unused[0].fix.as_deref(), Some("Remove it, or ignore this warning"));
        // Code labels are never reported, and a use anywhere (an .eqv, a .word) counts.
        let src = ".data\nx: .word 1\ny: .word x\n.eqv Z y\n.text\nmain: la $t0, Z\nunused_code: nop\n";
        assert!(lints(src, true).is_empty(), "{:?}", lints(src, true));
    }

    #[test]
    fn delay_slot_check_from_the_text() {
        let found = lints(PROGRAM, false);
        let slots: Vec<&Lint> = found.iter().filter(|l| l.kind == LintKind::DelaySlot).collect();
        // beq (followed by a nop) is fine, bnez and jal are not, the last jr of .text is
        // followed by nothing (.ktext continues elsewhere), and eret has no delay slot.
        assert_eq!(slots.iter().map(|l| l.loc.line).collect::<Vec<_>>(), vec![12, 14]);
        assert_eq!(
            slots[0].text,
            "Delay-slot check: if delay slots are turned on, line 13 would also run when this branch is taken."
        );
        assert_eq!(slots[0].fix.as_deref(), Some("Add a nop after it to behave the same in both modes"));
        // Grouping: every occurrence has its own line, and they share the kind
        // and the fix line, so Problems shows them as one card (×N).
        assert!(slots.iter().all(|l| l.kind == LintKind::DelaySlot && l.fix == slots[0].fix));
        assert_eq!(slots.iter().map(|l| l.loc.line).collect::<HashSet<_>>().len(), slots.len());
        assert!(slots[1].text.contains("line 15"), "{}", slots[1].text);
        // Off while delay slots are on.
        assert!(lints(PROGRAM, true).iter().all(|l| l.kind != LintKind::DelaySlot));
    }

    #[test]
    fn delay_slot_check_from_the_program_agrees() {
        let from_text: Vec<(LintKind, u32)> =
            summary(&lints(PROGRAM, false)).into_iter().filter(|(k, _)| *k == LintKind::DelaySlot).collect();
        let from_program: Vec<(LintKind, u32)> =
            summary(&lints_assembled(PROGRAM)).into_iter().filter(|(k, _)| *k == LintKind::DelaySlot).collect();
        assert_eq!(from_program, from_text);
        // A pseudo branch is checked through its last word.
        let src = "main: blt $t0, $t1, main\n      addi $t0, $t0, 1\n";
        assert_eq!(summary(&lints_assembled(src)), vec![(LintKind::DelaySlot, 1)]);
        assert_eq!(summary(&lints(src, false)), vec![(LintKind::DelaySlot, 1)]);
    }

    #[test]
    fn kernel_registers_outside_the_handler() {
        let expect = vec![(LintKind::KernelRegister, 17)];
        let k = |lints: Vec<Lint>| -> Vec<(LintKind, u32)> {
            summary(&lints).into_iter().filter(|(k, _)| *k == LintKind::KernelRegister).collect()
        };
        assert_eq!(k(lints(PROGRAM, true)), expect, "sw $k1 reads it; .ktext may use it");
        assert_eq!(k(lints_assembled(PROGRAM)), expect);
        let found = lints(PROGRAM, true);
        let lint = found.iter().find(|l| l.kind == LintKind::KernelRegister).unwrap();
        assert_eq!(
            lint.text,
            "$k0 belongs to the exception handler \u{2014} the handler may overwrite it at any time."
        );
        assert_eq!(lint.fix, None);
        // Loads and mfc0 write; mtc0 and stores read.
        let src = "main: lw $k1, 0($sp)\n      mfc0 $k0, $13\n      mtc0 $k0, $12\n      sw $k0, 4($sp)\n";
        assert_eq!(k(lints(src, true)), vec![(LintKind::KernelRegister, 1), (LintKind::KernelRegister, 2)]);
        assert_eq!(k(lints_assembled(src)), vec![(LintKind::KernelRegister, 1), (LintKind::KernelRegister, 2)]);
    }

    #[test]
    fn disabled_lints_report_nothing() {
        assert!(run(PROGRAM, &doc_names(PROGRAM), None, false, false).is_empty());
    }

    #[test]
    fn large_line_numbers_are_grouped() {
        assert_eq!(
            delay_slot_text(1_186),
            "Delay-slot check: if delay slots are turned on, line 1,186 would also run when this branch is taken."
        );
    }

    /// The non-ASCII characters of the lint texts (curly quotes, the dash)
    /// are in the fonts or painted by `wb::icons` (PLAN §0 rule 5).
    #[test]
    fn lint_text_glyphs_are_drawable() {
        let ctx = eframe::egui::Context::default();
        crate::panels::testing::install(&ctx);
        ctx.run_ui(eframe::egui::RawInput::default(), |_| {}).textures_delta.clear();
        for family in [eframe::egui::FontFamily::Proportional, eframe::egui::FontFamily::Monospace] {
            for text in [unused_label_text("buffer"), kernel_register_text("$k0"), delay_slot_text(1_186)] {
                for ch in crate::wb::text::missing_glyphs(&ctx, &family, &text) {
                    assert!(crate::wb::icons::glyph_icon(ch).is_some(), "{ch:?} in {text:?} cannot be drawn");
                }
            }
        }
    }
}
