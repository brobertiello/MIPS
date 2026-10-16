//! Coverage and consistency tests for the reference content.

use super::*;
use crate::assembler::{directive_names, pseudo_mnemonics};
use crate::isa::registers::{CP0_VISIBLE, GPR_NAMES};
use crate::isa::{Fields, OPS, decode, encode};
use std::collections::{BTreeSet, HashSet};

// ------------------------------------------------------------------ helpers

/// Encode `op` with `fields` and decode it back.
fn instr(op: Op, fields: Fields) -> Instr {
    let word = encode(op, &fields);
    let instr = decode(word).unwrap_or_else(|| panic!("{op:?} encoding 0x{word:08x} does not decode"));
    assert_eq!(instr.op, op);
    instr
}

fn render(op: Op, fields: Fields, pc: u32) -> String {
    render_operation(&instr(op, fields), pc)
}

/// The `{name}` placeholders used in a template.
fn placeholders(template: &str) -> BTreeSet<&str> {
    let mut found = BTreeSet::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let end = after.find('}').unwrap_or_else(|| panic!("unclosed brace in {template:?}"));
        found.insert(&after[..end]);
        rest = &after[end + 1..];
    }
    found
}

/// The placeholders that describe the operands of each syntax.
fn operands_of(syntax: Syntax) -> &'static [&'static str] {
    use Syntax::*;
    match syntax {
        None => &[],
        Code => &["imm"],
        RdRsRt | RdRtRs => &["rd", "rs", "rt"],
        RdRtSa => &["rd", "rt", "sa"],
        RsRt => &["rs", "rt"],
        Rs => &["rs"],
        Rd => &["rd"],
        RdRs => &["rd", "rs"],
        RdRt => &["rd", "rt"],
        RdRsCc => &["rd", "rs", "cc"],
        RtRsImm | RtMem => &["rt", "rs", "imm"],
        RtImm => &["rt", "imm"],
        RsImm => &["rs", "imm"],
        RsRtLabel => &["rs", "rt", "label"],
        RsLabel => &["rs", "label"],
        Label => &["label"],
        RtRsPosSize => &["rt", "rs", "pos", "size"],
        RtCp0 => &["rt", "rd"],
        RtFs => &["rt", "fs"],
        FtMem => &["ft", "rs", "imm"],
        CcLabel => &["cc", "label"],
        FdFsFt => &["fd", "fs", "ft"],
        FdFs => &["fd", "fs"],
        FdFsCc => &["fd", "fs", "cc"],
        FdFsRt => &["fd", "fs", "rt"],
        CcFsFt => &["cc", "fs", "ft"],
    }
}

/// Plausible operands for every op (even FP registers, valid ext/ins fields).
fn sample_fields() -> Fields {
    Fields {
        rs: 9,
        rt: 10,
        rd: 8,
        sa: 3,
        imm: 0xFFFC,
        target: 0x0010_0004,
        code: 7,
        fs: 2,
        ft: 4,
        fd: 6,
        cc: 3,
        pos: 4,
        size: 8,
    }
}

/// Check a topic body against the lightweight markdown the reference panel renders.
fn validate_markdown(body: &str) -> Result<(), String> {
    #[derive(PartialEq, Clone, Copy)]
    enum Prev {
        Start,
        Blank,
        Heading,
        Paragraph,
        Bullet,
        FenceClose,
    }
    if body.contains('\t') || body.contains('\r') {
        return Err("tabs and carriage returns are not allowed".into());
    }
    if body.starts_with('\n') || !body.ends_with('\n') || body.ends_with("\n\n") {
        return Err("body must start with text and end with exactly one newline".into());
    }
    let mut in_code = false;
    let mut code_lines = 0;
    let mut fences = 0usize;
    let mut prev = Prev::Start;
    for (i, line) in body.lines().enumerate() {
        let n = i + 1;
        let err = |msg: &str| Err(format!("line {n}: {msg}: {line:?}"));
        if line.ends_with(' ') {
            return err("trailing whitespace");
        }
        if line.starts_with("```") {
            if line != "```" {
                return err("code fences must be exactly ``` (no language tag)");
            }
            if in_code {
                if code_lines == 0 {
                    return err("empty code block");
                }
                in_code = false;
                prev = Prev::FenceClose;
            } else {
                if !matches!(prev, Prev::Start | Prev::Blank) {
                    return err("a code block must follow a blank line");
                }
                in_code = true;
                code_lines = 0;
            }
            fences += 1;
            continue;
        }
        if in_code {
            code_lines += 1;
            continue;
        }
        if line.is_empty() {
            prev = Prev::Blank;
            continue;
        }
        if prev == Prev::FenceClose || prev == Prev::Heading {
            return err("a blank line must follow a heading or a code block");
        }
        if line.starts_with(' ') {
            return err("indented text outside a code block");
        }
        let kind = if line.starts_with('#') {
            if !(line.starts_with("# ") || line.starts_with("## ")) || line.trim_start_matches('#').trim().is_empty() {
                return err("only '# ' and '## ' headings are supported");
            }
            if !matches!(prev, Prev::Start | Prev::Blank) {
                return err("a heading must follow a blank line");
            }
            Prev::Heading
        } else if let Some(item) = line.strip_prefix("- ") {
            if item.trim().is_empty() {
                return err("empty bullet");
            }
            if prev == Prev::Paragraph {
                return err("a list must be separated from the paragraph before it by a blank line");
            }
            Prev::Bullet
        } else {
            if line.starts_with("* ") || line.starts_with("+ ") {
                return err("bullets must use '- '");
            }
            if line.starts_with('|') || line.starts_with('>') {
                return err("tables and block quotes are not supported");
            }
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            if digits > 0 && line[digits..].starts_with(". ") {
                return err("numbered lists are not supported");
            }
            if matches!(prev, Prev::Paragraph | Prev::Bullet) {
                return err("paragraphs and bullets must be single lines (join the lines or add a blank line)");
            }
            Prev::Paragraph
        };
        // Inline formatting: balanced backticks; outside code spans only **bold**, no links or images.
        if !line.matches('`').count().is_multiple_of(2) {
            return err("unbalanced inline code backticks");
        }
        let prose: String = line.split('`').step_by(2).collect::<Vec<_>>().join(" ");
        if !prose.matches("**").count().is_multiple_of(2) {
            return err("unbalanced ** bold markers");
        }
        if prose.replace("**", "").contains('*') {
            return err("stray '*' (only **bold** is supported; put code in backticks)");
        }
        if prose.contains("](") || prose.contains("![") {
            return err("links and images are not supported");
        }
        prev = kind;
    }
    if in_code {
        return Err("unclosed code block".into());
    }
    if !fences.is_multiple_of(2) {
        return Err("unbalanced code fences".into());
    }
    Ok(())
}

/// Fenced code blocks of a topic body.
fn code_blocks(body: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current: Option<String> = None;
    for line in body.lines() {
        if line == "```" {
            match current.take() {
                Some(block) => blocks.push(block),
                None => current = Some(String::new()),
            }
        } else if let Some(block) = current.as_mut() {
            block.push_str(line);
            block.push('\n');
        }
    }
    blocks
}

// ------------------------------------------------------------------ instructions

#[test]
fn every_op_has_a_complete_doc_in_table_order() {
    assert_eq!(instructions::INSTR_DOCS.len(), OPS.len(), "one InstrDoc per Op");
    for (i, info) in OPS.iter().enumerate() {
        assert_eq!(instructions::INSTR_DOCS[i].op, info.op, "INSTR_DOCS[{i}] should document {}", info.mnemonic);
    }
    for op in Op::all() {
        let doc = instr_doc(op);
        let mn = op.mnemonic();
        assert_eq!(doc.op, op);
        assert!(!doc.summary.is_empty(), "{mn}: summary");
        assert!(!doc.description.is_empty(), "{mn}: description");
        assert!(!doc.operation.is_empty(), "{mn}: operation");
        assert!(!doc.example.is_empty(), "{mn}: example");
        assert!(!doc.summary.ends_with('.'), "{mn}: summaries are titles, without a final period");
        assert!(doc.description.ends_with('.'), "{mn}: descriptions are sentences");
        assert!(doc.notes.is_empty() || doc.notes.ends_with('.'), "{mn}: notes are sentences");
        assert!(
            doc.example.lines().any(|l| l.contains(mn) && l.contains('#')),
            "{mn}: the example should use the instruction, with a comment"
        );
    }
}

#[test]
fn operation_placeholders_match_the_syntax() {
    for op in Op::all() {
        let doc = instr_doc(op);
        let used = placeholders(doc.operation);
        let allowed: BTreeSet<&str> = operands_of(op.syntax()).iter().copied().collect();
        let extra: Vec<_> = used.difference(&allowed).collect();
        assert!(extra.is_empty(), "{}: placeholders {extra:?} are not operands of {:?}", op.mnemonic(), op.syntax());
        // Every operand should appear, except the optional syscall code.
        if op != Op::Syscall {
            let missing: Vec<_> = allowed.difference(&used).collect();
            assert!(missing.is_empty(), "{}: operation does not mention {missing:?}", op.mnemonic());
        }
    }
}

#[test]
fn rendering_substitutes_every_placeholder() {
    for op in Op::all() {
        let mut f = sample_fields();
        if op.syntax() == Syntax::RsLabel {
            f.rt = 0;
        }
        let text = render(op, f, 0x0040_0100);
        assert!(!text.contains('{') && !text.contains('}'), "{}: {text}", op.mnemonic());
    }
}

#[test]
fn render_operation_samples() {
    let pc = 0x0040_0000;
    // R-type registers.
    assert_eq!(render(Op::Add, Fields { rd: 8, rs: 9, rt: 10, ..Default::default() }, pc), "$t0 = $t1 + $t2");
    let add = instr(Op::Add, Fields { rd: 8, rs: 9, rt: 10, ..Default::default() });
    assert_eq!(render_operation_with(&add, pc, false), "$8 = $9 + $10");
    // Signed immediates: decimal, negative folded into subtraction.
    assert_eq!(render(Op::Addi, Fields { rt: 8, rs: 0, imm: 5, ..Default::default() }, pc), "$t0 = $zero + 5");
    assert_eq!(
        render(Op::Addi, Fields { rt: 8, rs: 9, imm: (-5i32) as u32, ..Default::default() }, pc),
        "$t0 = $t1 - 5"
    );
    assert_eq!(
        render(Op::Sltiu, Fields { rt: 8, rs: 9, imm: 0xFFFF, ..Default::default() }, pc),
        "$t0 = (unsigned($t1) < unsigned(-1)) ? 1 : 0"
    );
    assert_eq!(
        render(Op::Teqi, Fields { rs: 2, imm: (-1i32) as u32, ..Default::default() }, pc),
        "if ($v0 == -1) raise Trap exception"
    );
    // Unsigned immediates in hex.
    assert_eq!(render(Op::Ori, Fields { rt: 8, rs: 8, imm: 0x20, ..Default::default() }, pc), "$t0 = $t0 | 0x0020");
    assert_eq!(render(Op::Lui, Fields { rt: 1, imm: 0x1001, ..Default::default() }, pc), "$at = 0x1001 << 16");
    assert_eq!(render(Op::Andi, Fields { rt: 8, rs: 9, imm: 0xFFFF, ..Default::default() }, pc), "$t0 = $t1 & 0xffff");
    // Memory operands.
    assert_eq!(render(Op::Lw, Fields { rt: 8, rs: 29, imm: 4, ..Default::default() }, pc), "$t0 = MEM32[$sp + 4]");
    assert_eq!(
        render(Op::Sw, Fields { rt: 31, rs: 30, imm: (-8i32) as u32, ..Default::default() }, pc),
        "MEM32[$fp - 8] = $ra"
    );
    assert_eq!(
        render(Op::Lbu, Fields { rt: 8, rs: 4, imm: 0, ..Default::default() }, pc),
        "$t0 = zero_extend(MEM8[$a0 + 0])"
    );
    assert_eq!(render(Op::Ldc1, Fields { ft: 2, rs: 4, imm: 8, ..Default::default() }, pc), "$f2 = MEM64[$a0 + 8]");
    // Shifts.
    assert_eq!(render(Op::Sll, Fields { rd: 8, rt: 9, sa: 2, ..Default::default() }, pc), "$t0 = $t1 << 2");
    assert_eq!(render(Op::Sllv, Fields { rd: 8, rt: 9, rs: 10, ..Default::default() }, pc), "$t0 = $t1 << ($t2 & 31)");
    // Branches: target address relative to PC + 4.
    assert_eq!(
        render(Op::Beq, Fields { rs: 0, rt: 0, imm: 0xFFFF, ..Default::default() }, pc),
        "if ($zero == $zero) PC = 0x00400000"
    );
    assert_eq!(
        render(Op::Bne, Fields { rs: 8, rt: 4, imm: 3, ..Default::default() }, 0x0040_0010),
        "if ($t0 != $a0) PC = 0x00400020"
    );
    assert_eq!(
        render(Op::Bgezal, Fields { rs: 4, imm: 1, ..Default::default() }, pc),
        "$ra = PC + 4; if ($a0 >= 0) PC = 0x00400008"
    );
    // Jumps.
    assert_eq!(
        render(Op::Jal, Fields { target: 0x0040_0000 >> 2, ..Default::default() }, 0x0040_0010),
        "$ra = PC + 4; PC = 0x00400000"
    );
    assert_eq!(render(Op::Jr, Fields { rs: 31, ..Default::default() }, pc), "PC = $ra");
    assert_eq!(render(Op::Jalr, Fields { rd: 31, rs: 25, ..Default::default() }, pc), "$ra = PC + 4; PC = $t9");
    // HI/LO.
    assert_eq!(render(Op::Mult, Fields { rs: 8, rt: 9, ..Default::default() }, pc), "HI:LO = $t0 * $t1");
    assert_eq!(
        render(Op::Div, Fields { rs: 8, rt: 9, ..Default::default() }, pc),
        "LO = $t0 / $t1; HI = $t0 % $t1   (both unchanged if $t1 == 0)"
    );
    assert_eq!(render(Op::Mfhi, Fields { rd: 10, ..Default::default() }, pc), "$t2 = HI");
    // Bit fields.
    assert_eq!(
        render(Op::Ext, Fields { rt: 8, rs: 9, pos: 4, size: 8, ..Default::default() }, pc),
        "$t0 = (unsigned($t1) >> 4) & ((1 << 8) - 1)"
    );
    assert_eq!(
        render(Op::Ins, Fields { rt: 8, rs: 9, pos: 8, size: 4, ..Default::default() }, pc),
        "mask = ((1 << 4) - 1) << 8; $t0 = ($t0 & ~mask) | (($t1 << 8) & mask)"
    );
    // Conditional move on an FP flag.
    assert_eq!(
        render(Op::Movt, Fields { rd: 2, rs: 8, cc: 5, ..Default::default() }, pc),
        "if (FCC[5] == 1) $v0 = $t0"
    );
    // Coprocessor 0.
    assert_eq!(render(Op::Mfc0, Fields { rt: 26, rd: 13, ..Default::default() }, pc), "$k0 = CP0 $13 (Cause)");
    assert_eq!(render(Op::Mtc0, Fields { rt: 8, rd: 12, ..Default::default() }, pc), "CP0 $12 (Status) = $t0");
    assert_eq!(render(Op::Mfc0, Fields { rt: 8, rd: 5, ..Default::default() }, pc), "$t0 = CP0 $5");
    // System.
    assert_eq!(render(Op::Break, Fields { code: 7, ..Default::default() }, pc), "raise Breakpoint exception (code 7)");
    assert_eq!(render(Op::Eret, Fields::default(), pc), "PC = EPC; Status.EXL = 0; LLbit = 0");
    // FPU.
    assert_eq!(render(Op::AddS, Fields { fd: 0, fs: 1, ft: 2, ..Default::default() }, pc), "$f0 = $f1 + $f2");
    assert_eq!(
        render(Op::Mtc1, Fields { rt: 8, fs: 12, ..Default::default() }, pc),
        "$f12 = $t0   (raw bits, no conversion)"
    );
    assert_eq!(render(Op::CEqD, Fields { cc: 3, fs: 2, ft: 4, ..Default::default() }, pc), "FCC[3] = ($f2 == $f4)");
    assert_eq!(
        render(Op::Bc1t, Fields { cc: 2, imm: 4, ..Default::default() }, pc),
        "if (FCC[2] == 1) PC = 0x00400014"
    );
    assert_eq!(render(Op::MovzS, Fields { fd: 0, fs: 2, rt: 8, ..Default::default() }, pc), "if ($t0 == 0) $f0 = $f2");
    assert_eq!(
        render(Op::MovfD, Fields { fd: 0, fs: 2, cc: 1, ..Default::default() }, pc),
        "if (FCC[1] == 0) $f0 = $f2"
    );
}

#[test]
fn render_leaves_unknown_braces_alone() {
    let mut out = String::new();
    push_operand(&mut out, OperandValue::Signed(-3));
    assert_eq!(out, "-3");
    let mut out = String::from("x - ");
    push_operand(&mut out, OperandValue::Signed(-3));
    assert_eq!(out, "x + 3");
    let mut out = String::from("x + ");
    push_operand(&mut out, OperandValue::Signed(i16::MIN as i32));
    assert_eq!(out, "x - 32768");
    let add = instr(Op::Add, Fields::default());
    assert!(operand_value(&add, 0, "nonsense", true).is_none());
}

// ------------------------------------------------------------------ pseudo-instructions

#[test]
fn every_pseudo_mnemonic_is_documented() {
    for mn in pseudo_mnemonics() {
        assert!(pseudo_docs_for(mn).next().is_some(), "pseudo-instruction {mn} has no PseudoDoc");
    }
    // Every form documented in DESIGN.md 5.5, including extended forms of real instructions.
    for mn in [
        "addi", "addiu", "slti", "sltiu", "andi", "ori", "xori", "add", "addu", "sub", "subu", "and", "or", "xor",
        "nor", "slt", "sltu", "lb", "lbu", "lh", "lhu", "lw", "lwl", "lwr", "ll", "sb", "sh", "sw", "swl", "swr", "sc",
        "lwc1", "swc1", "ldc1", "sdc1",
    ] {
        assert!(pseudo_docs_for(mn).next().is_some(), "extended form of {mn} is not documented");
    }
    assert_eq!(pseudo_docs_for("BLT").count(), 2, "blt has a register and an immediate form");
    assert_eq!(pseudo_docs_for("la").count(), 5);
}

#[test]
fn pseudo_docs_are_complete_and_consistent() {
    let known: HashSet<&str> = pseudo_mnemonics().iter().copied().chain(OPS.iter().map(|i| i.mnemonic)).collect();
    let mut forms = HashSet::new();
    for doc in pseudo_docs() {
        let what = format!("{} ({})", doc.mnemonic, doc.syntax);
        assert!(known.contains(doc.mnemonic), "{what}: unknown mnemonic");
        assert!(!doc.summary.is_empty() && !doc.expansion.is_empty() && !doc.example.is_empty(), "{what}");
        assert!(
            doc.syntax == doc.mnemonic || doc.syntax.starts_with(&format!("{} ", doc.mnemonic)),
            "{what}: syntax must start with the mnemonic"
        );
        assert!(forms.insert(doc.syntax), "{what}: duplicate form");
        assert!(
            doc.example.lines().any(|l| l.split_whitespace().any(|w| w == doc.mnemonic)),
            "{what}: the example should use the pseudo-instruction"
        );
        // Each expansion line is a real instruction (or `li`, documented separately).
        let mut real = 0;
        for line in doc.expansion.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let mn = line.split_whitespace().next().unwrap_or("");
            assert!(mn == "li" || Op::from_mnemonic(mn).is_some(), "{what}: '{line}' is not a real instruction");
            real += 1;
        }
        assert!(real > 0, "{what}: expansion has no instructions");
    }
}

#[test]
fn pseudo_expansions_match_design_examples() {
    let find = |syntax: &str| pseudo_docs().iter().find(|d| d.syntax == syntax).unwrap_or_else(|| panic!("{syntax}"));
    assert_eq!(find("nop").expansion, "sll $zero, $zero, 0");
    assert_eq!(find("move $rd, $rs").expansion, "addu $rd, $zero, $rs");
    assert_eq!(find("blt $rs, $rt, label").expansion, "slt $at, $rs, $rt\nbne $at, $zero, label");
    assert_eq!(find("ble $rs, $rt, label").expansion, "slt $at, $rt, $rs\nbeq $at, $zero, label");
    assert_eq!(find("bal label").expansion, "bgezal $zero, label");
    assert_eq!(find("not $rd, $rs").expansion, "nor $rd, $rs, $zero");
    assert_eq!(find("seq $rd, $rs, $rt").expansion, "subu $rd, $rs, $rt\nsltiu $rd, $rd, 1");
    assert_eq!(find("lw $rt, label").expansion, "lui $at, hiadj(label)\nlw $rt, lo(label)($at)");
    assert_eq!(
        find("sdc1 $ft, label($rs)").expansion,
        "lui $at, hiadj(label)\naddu $at, $at, $rs\nsdc1 $ft, lo(label)($at)"
    );
    assert_eq!(find("ulw $rt, offset($rs)").expansion, "lwr $rt, offset($rs)\nlwl $rt, offset+3($rs)");
    assert!(find("div $rd, $rs, $rt").expansion.starts_with("bne $rt, $zero, +1"));
}

// ------------------------------------------------------------------ directives and syscalls

#[test]
fn every_directive_is_documented() {
    for name in directive_names() {
        assert!(directive_doc(name).is_some(), "directive {name} has no DirectiveDoc");
    }
    for name in [".ent", ".end", ".frame", ".mask", ".fmask", ".type", ".size", ".section"] {
        assert!(directive_doc(name).is_some(), "ignored directive {name} has no DirectiveDoc");
    }
    let mut seen = HashSet::new();
    for doc in directive_docs() {
        assert!(doc.name.starts_with('.') && doc.name == doc.name.to_ascii_lowercase(), "{}", doc.name);
        assert!(seen.insert(doc.name), "duplicate {}", doc.name);
        assert!(doc.syntax.starts_with(doc.name), "{}: syntax", doc.name);
        assert!(!doc.summary.is_empty() && !doc.description.is_empty() && !doc.example.is_empty(), "{}", doc.name);
    }
    assert_eq!(directive_doc("word").map(|d| d.name), Some(".word"));
    assert_eq!(directive_doc(".ASCIIZ").map(|d| d.name), Some(".asciiz"));
    assert!(directive_doc(".nonsense").is_none());
}

#[test]
fn syscall_numbers_are_exactly_the_design_set() {
    let expected: Vec<u32> = (1..=17).chain(30..=36).chain(40..=44).chain(50..=59).collect();
    let actual: Vec<u32> = syscall_docs().iter().map(|d| d.number).collect();
    assert_eq!(actual, expected);
    let mut names = HashSet::new();
    for doc in syscall_docs() {
        assert!(!doc.name.is_empty() && !doc.summary.is_empty(), "syscall {}", doc.number);
        assert!(names.insert(doc.name), "duplicate syscall name {}", doc.name);
    }
    assert_eq!(syscall_doc(4).map(|d| d.name), Some("print_string"));
    assert_eq!(syscall_doc(10).map(|d| d.name), Some("exit"));
    assert!(syscall_doc(18).is_none());
    // Services that take or return values say so.
    for n in [1, 4, 8, 9, 13, 14, 15, 17, 40, 42, 54, 55] {
        assert!(!syscall_doc(n).unwrap().arguments.is_empty(), "syscall {n} arguments");
    }
    for n in [5, 6, 7, 9, 12, 13, 14, 30, 41, 42, 43, 44, 50, 51] {
        assert!(!syscall_doc(n).unwrap().results.is_empty(), "syscall {n} results");
    }
}

// ------------------------------------------------------------------ registers and exceptions

#[test]
fn register_docs_cover_every_register() {
    let gprs = gpr_docs();
    assert_eq!(gprs.len(), 35);
    for (i, name) in GPR_NAMES.iter().enumerate() {
        assert_eq!(gprs[i].name, format!("${name}"));
        assert_eq!(gprs[i].number, i as u32);
        assert!(std::ptr::eq(gpr_doc(i), &gprs[i]));
    }
    assert_eq!([gprs[32].name, gprs[33].name, gprs[34].name], ["hi", "lo", "pc"]);
    for doc in gprs {
        assert!(!doc.usage.is_empty(), "{}", doc.name);
    }
    let preserved: Vec<&str> = gprs.iter().filter(|d| d.preserved).map(|d| d.name).collect();
    assert_eq!(
        preserved,
        ["$zero", "$s0", "$s1", "$s2", "$s3", "$s4", "$s5", "$s6", "$s7", "$gp", "$sp", "$fp"],
        "callee-saved registers"
    );

    let fprs = fpr_docs();
    assert_eq!(fprs.len(), 40);
    for (i, doc) in fprs.iter().take(32).enumerate() {
        assert_eq!(doc.name, format!("$f{i}"));
        assert_eq!(doc.number, i as u32);
        assert_eq!(doc.preserved, i >= 20, "$f{i}");
        assert!(std::ptr::eq(fpr_doc(i), doc));
    }
    for cc in 0..8 {
        assert_eq!(fprs[32 + cc].name, format!("FCC{cc}"));
        assert_eq!(fprs[32 + cc].number, cc as u32);
    }
    assert!(fprs[12].usage.contains("argument") && fprs[0].usage.contains("result"));

    let cp0: Vec<u32> = cp0_docs().iter().map(|d| d.number).collect();
    assert_eq!(cp0, CP0_VISIBLE.iter().map(|&n| n as u32).collect::<Vec<_>>());
    for doc in cp0_docs() {
        let name = crate::isa::registers::cp0_name(doc.number as usize);
        assert_eq!(doc.name, format!("${} ({name})", doc.number));
        assert!(doc.usage.contains("Bit"), "{}: bit layout", doc.name);
    }
    assert_eq!(cp0_doc(13).map(|d| d.name), Some("$13 (Cause)"));
    assert!(cp0_doc(3).is_none());
}

#[test]
fn every_exception_cause_is_documented() {
    use ExceptionCause::*;
    let all = [
        Interrupt,
        AddressLoad,
        AddressStore,
        BusInstruction,
        BusData,
        Syscall,
        Breakpoint,
        ReservedInstruction,
        CoprocessorUnusable,
        Overflow,
        Trap,
        FloatingPoint,
    ];
    assert_eq!(exception_docs().len(), all.len());
    for cause in all {
        let doc = exception_doc(cause);
        assert_eq!(doc.cause, cause);
        assert!(!doc.description.is_empty(), "{cause:?}");
    }
    let codes: Vec<u32> = exception_docs().iter().map(|d| d.cause.code()).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    assert_eq!(codes, sorted, "exceptions are listed by ExcCode");
}

// ------------------------------------------------------------------ topics

const REQUIRED_TOPICS: [&str; 18] = [
    "getting-started",
    "program-structure",
    "registers-and-conventions",
    "memory-layout",
    "instruction-formats",
    "number-representation",
    "pseudo-instructions",
    "branches-and-loops",
    "functions-and-the-stack",
    "arrays-and-strings",
    "syscalls-and-io",
    "floating-point",
    "exceptions-and-interrupts",
    "memory-mapped-io",
    "pipelining",
    "delay-slots",
    "macros-and-eqv",
    "debugging-tips",
];

#[test]
fn all_required_topics_exist() {
    for id in REQUIRED_TOPICS {
        assert!(topic(id).is_some(), "missing topic {id}");
    }
    assert_eq!(topics()[0].id, "getting-started", "the first topic is the starting point");
    let mut ids = HashSet::new();
    for t in topics() {
        assert!(ids.insert(t.id), "duplicate topic id {}", t.id);
        assert!(!t.title.is_empty(), "{}: title", t.id);
        assert!(t.id.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'), "{}: id style", t.id);
    }
}

#[test]
fn topics_use_only_the_supported_markdown() {
    for t in topics() {
        if let Err(e) = validate_markdown(t.body) {
            panic!("topic {}: {e}", t.id);
        }
        assert!(t.body.len() > 2500, "topic {} is too short to be a useful tutorial", t.id);
        assert!(!code_blocks(t.body).is_empty(), "topic {} has no code example", t.id);
        assert!(t.body.contains("## "), "topic {} has no sections", t.id);
    }
}

#[test]
fn getting_started_covers_the_simulator_workflow() {
    let body = topic("getting-started").unwrap().body;
    for key in ["F3", "F5", "F6", "F7", "F8", "F9", "F12"] {
        assert!(body.contains(key), "getting-started should mention {key}");
    }
    for panel in [
        "Editor",
        "Text Segment",
        "Registers",
        "Memory",
        "Console",
        "Messages",
        "Labels",
        "Instruction Inspector",
        "Reference",
        "Pipeline",
        "Bitmap Display",
        "Keyboard & Display",
    ] {
        assert!(body.contains(panel), "getting-started should mention the {panel} panel");
    }
    let tips = topic("debugging-tips").unwrap().body;
    for key in ["F7", "F8", "F9"] {
        assert!(tips.contains(key), "debugging-tips should mention {key}");
    }
}

#[test]
fn markdown_validator_rejects_unsupported_syntax() {
    assert!(validate_markdown("Text.\n\n## Section\n\n- a\n- b\n\n```\nnop\n```\n").is_ok());
    assert!(validate_markdown("Text with `code` and **bold**.\n").is_ok());
    for bad in [
        "Text.\n\n```\nnop\n",             // unclosed fence
        "Text.\n\n```asm\nnop\n```\n",     // language tag
        "### Too deep\n",                  // h3
        "| a | b |\n",                     // table
        "See [this](http://x).\n",         // link
        "1. first\n",                      // numbered list
        "* item\n",                        // wrong bullet
        "Line one\nline two\n",            // hard-wrapped paragraph
        "Para.\n- item\n",                 // list glued to paragraph
        "Unbalanced `code.\n",             // backticks
        "Some *emphasis*.\n",              // italics
        "Text.\n```\nnop\n```\n",          // fence without blank line
        "## Heading\nText right after.\n", // heading without blank line
        "Trailing space \n",               // whitespace
    ] {
        assert!(validate_markdown(bad).is_err(), "should reject {bad:?}");
    }
}

// ------------------------------------------------------------------ examples assemble

/// Every example in the reference must assemble. Skipped while the assembler
/// is still a stub (e.g. in a partial checkout), so the content can be tested
/// on its own; it runs for real once the assembler exists.
#[test]
fn examples_assemble() {
    use crate::assembler::{AsmOptions, assemble};
    let opts = AsmOptions::default();
    if assemble("nop\n", &opts).is_err() {
        eprintln!("assembler not available: skipping the example check");
        return;
    }
    let mut failures = Vec::new();
    let mut check = |what: String, source: String| {
        if let Err(errors) = assemble(&source, &opts) {
            let messages: Vec<String> =
                errors.iter().filter(|d| d.is_error()).map(|d| format!("line {}: {}", d.loc.line, d.message)).collect();
            failures.push(format!("{what}: {}\n{source}", messages.join("; ")));
        }
    };
    for doc in instructions::INSTR_DOCS {
        check(format!("instruction {}", doc.op.mnemonic()), format!("        .text\n{}\n", doc.example));
    }
    for doc in pseudo_docs() {
        check(format!("pseudo {}", doc.syntax), format!("        .text\n{}\n", doc.example));
    }
    for doc in directive_docs().iter().filter(|d| d.name != ".include") {
        check(format!("directive {}", doc.name), format!("{}\n", doc.example));
    }
    // Complete programs (those defining `main`) must assemble; fragments and
    // programs that `.include` other files are not checked.
    for t in topics() {
        let programs = code_blocks(t.body)
            .into_iter()
            .filter(|b| b.lines().any(|l| l.starts_with("main:")) && !b.contains(".include"));
        for block in programs {
            check(format!("topic {}", t.id), block);
        }
    }
    assert!(failures.is_empty(), "{} examples do not assemble:\n\n{}", failures.len(), failures.join("\n\n"));
}

/// The reference pages describe the rules the CPU actually implements
/// (DESIGN.md §4.4/§4.5, cross-checked against `cpu::exec`).
#[test]
fn reference_matches_the_implemented_rules() {
    let text = |op: Op| {
        let d = instr_doc(op);
        format!("{} {} {}", d.description, d.operation, d.notes)
    };
    assert!(text(Op::Sc).contains("successful sc consumes it"), "{}", text(Op::Sc));
    assert!(text(Op::Ll).contains("by a successful sc"), "{}", text(Op::Ll));
    assert!(text(Op::CvtWS).contains("toward zero") && text(Op::CvtWD).contains("toward zero"));
    assert!(text(Op::RoundWS).contains("ties to even") && text(Op::RoundWD).contains("ties to even"));
    assert!(text(Op::Mtc0).contains("only bits 8 and 9 of Cause"), "{}", text(Op::Mtc0));
    assert!(text(Op::Div).contains("unchanged if") && text(Op::Divu).contains("unchanged if"));
    for op in [Op::Jal, Op::Jalr, Op::Bltzal, Op::Bgezal] {
        assert!(text(op).contains("PC + 4") && text(op).contains("PC + 8"), "{}", text(op));
    }
}
