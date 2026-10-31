//! Coverage and consistency tests for the reference content.

use super::*;
use crate::assembler::{AsmOptions, assemble, directive_names, pseudo_mnemonics};
use crate::isa::registers::{CP0_VISIBLE, GPR_NAMES};
use crate::isa::{Fields, OPS, decode, encode};
use crate::{Halt, Machine, MachineConfig, Program, Status};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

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

/// The cells of a pipe-table row (`| a | b |` → `["a", "b"]`, trimmed);
/// a `|` inside an inline code span does not split.
fn table_cells(line: &str) -> Vec<String> {
    let inner = line.strip_prefix('|').and_then(|l| l.strip_suffix('|')).unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut in_code = false;
    for c in inner.chars() {
        if c == '|' && !in_code {
            cells.push(String::new());
            continue;
        }
        if c == '`' {
            in_code = !in_code;
        }
        if let Some(cell) = cells.last_mut() {
            cell.push(c);
        }
    }
    cells.into_iter().map(|c| c.trim().to_string()).collect()
}

/// Whether a table cell is a separator (`---`, `:---`, `---:`, `:---:`).
fn is_separator_cell(cell: &str) -> bool {
    let dashes = cell.strip_prefix(':').unwrap_or(cell);
    let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
    dashes.len() >= 3 && dashes.bytes().all(|b| b == b'-')
}

/// Inline formatting of one line or cell: balanced backticks; outside code
/// spans only **bold**, no links or images.
fn validate_inline(text: &str) -> Result<(), &'static str> {
    if !text.matches('`').count().is_multiple_of(2) {
        return Err("unbalanced inline code backticks");
    }
    let prose: String = text.split('`').step_by(2).collect::<Vec<_>>().join(" ");
    if !prose.matches("**").count().is_multiple_of(2) {
        return Err("unbalanced ** bold markers");
    }
    if prose.replace("**", "").contains('*') {
        return Err("stray '*' (only **bold** is supported; put code in backticks)");
    }
    if prose.contains("](") || prose.contains("![") {
        return Err("links and images are not supported");
    }
    Ok(())
}

/// The table being read: its column count and how many rows it has so far.
struct TableRows {
    columns: usize,
    rows: usize,
}

/// A table that ended: it needs a header, a separator and a body row.
fn table_complete(table: Option<&TableRows>) -> Result<(), String> {
    match table {
        Some(t) if t.rows < 3 => {
            Err("a table needs a header row, a | --- | separator row and at least one body row".to_string())
        }
        _ => Ok(()),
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
        TableRow,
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
    let mut table: Option<TableRows> = None;
    for (i, line) in body.lines().enumerate() {
        let n = i + 1;
        let err = |msg: &str| Err(format!("line {n}: {msg}: {line:?}"));
        if line.ends_with(' ') {
            return err("trailing whitespace");
        }
        if prev == Prev::TableRow && !line.starts_with('|') {
            table_complete(table.as_ref()).map_err(|e| format!("line {n}: {e}"))?;
            table = None;
            if !line.is_empty() {
                return err("a blank line must follow a table");
            }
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
        if line.starts_with('|') {
            if line.len() < 2 || !line.ends_with('|') {
                return err("a table row must start and end with '|'");
            }
            let cells = table_cells(line);
            match (prev, table.as_mut()) {
                (Prev::Start | Prev::Blank, _) => {
                    if cells.iter().any(String::is_empty) {
                        return err("every header cell needs a title");
                    }
                    table = Some(TableRows { columns: cells.len(), rows: 1 });
                }
                (Prev::TableRow, Some(t)) => {
                    if cells.len() != t.columns {
                        return err(&format!(
                            "ragged table: {} cells in a table of {} columns",
                            cells.len(),
                            t.columns
                        ));
                    }
                    let separator = cells.iter().all(|c| is_separator_cell(c));
                    if t.rows == 1 && !separator {
                        return err("the second row of a table must be the | --- | separator");
                    }
                    if t.rows > 1 && separator {
                        return err("a table has only one separator row");
                    }
                    t.rows += 1;
                }
                _ => return err("a table must follow a blank line"),
            }
            for cell in &cells {
                if let Err(e) = validate_inline(cell) {
                    return err(e);
                }
            }
            prev = Prev::TableRow;
            continue;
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
            if line.starts_with('>') {
                return err("block quotes are not supported");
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
        if let Err(e) = validate_inline(line) {
            return err(e);
        }
        prev = kind;
    }
    if in_code {
        return Err("unclosed code block".into());
    }
    table_complete(table.as_ref())?;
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

/// Code blocks worth assembling: complete programs (defining `main`) and
/// declarations that switch segments. Programs that `.include` other files
/// cannot be assembled on their own.
fn is_assemblable(block: &str) -> bool {
    !block.contains(".include")
        && block.lines().any(|l| {
            l.starts_with("main:")
                || matches!(l.split_whitespace().next(), Some(".text" | ".data" | ".ktext" | ".kdata"))
        })
}

/// Complete programs: code blocks that define `main`.
fn is_program(block: &str) -> bool {
    is_assemblable(block) && block.lines().any(|l| l.starts_with("main:"))
}

/// The text of section `## heading` of a topic body, up to the next section.
fn section<'a>(body: &'a str, heading: &str) -> &'a str {
    let marker = format!("## {heading}\n");
    let start = body.find(&marker).unwrap_or_else(|| panic!("no section {heading:?}")) + marker.len();
    let rest = &body[start..];
    &rest[..rest.find("\n## ").unwrap_or(rest.len())]
}

/// The lines of a topic body outside code blocks.
fn prose_lines(body: &str) -> Vec<&str> {
    let mut in_code = false;
    let mut lines = Vec::new();
    for line in body.lines() {
        if line == "```" {
            in_code = !in_code;
        } else if !in_code {
            lines.push(line);
        }
    }
    lines
}

/// Assemble `source` (panicking with the errors if it does not assemble).
fn assemble_ok(what: &str, source: &str, delay_slots: bool) -> Program {
    let opts = AsmOptions { delay_slots, ..Default::default() };
    assemble(source, &opts).unwrap_or_else(|errors| {
        let messages: Vec<&str> = errors.iter().filter(|d| d.is_error()).map(|d| d.message.as_str()).collect();
        panic!("{what} does not assemble: {messages:?}\n{source}")
    })
}

/// Load `program`, queue console `input` and keyboard `keys`, and run at most `steps` instructions.
fn run_program(program: Program, config: MachineConfig, input: &str, keys: &str, steps: u64) -> Machine {
    let mut m = Machine::new(config);
    m.load(Arc::new(program));
    if !input.is_empty() {
        m.push_input(input);
    }
    for key in keys.bytes() {
        m.mem.devices.push_key(key);
    }
    m.run(steps);
    m
}

/// A machine configuration that never touches real files.
fn sandbox() -> MachineConfig {
    MachineConfig { file_io: false, ..Default::default() }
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
    // ld/sd accept every address form of §5.5, like the other loads and stores.
    for mn in ["ld", "sd"] {
        for operand in ["offset($rs)", "label", "label($rs)"] {
            let form = format!("{mn} $rt, {operand}");
            assert!(pseudo_docs().iter().any(|d| d.syntax == form), "{form} is not documented");
        }
    }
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

/// Each documented expansion is what the assembler produces for the page's
/// own example. Forms whose expansion depends on the operand (alternatives
/// introduced by `# imm in ...:` / `# otherwise:`, or `li $at, imm`) are left
/// to the assembler's tests.
#[test]
fn pseudo_expansions_match_the_assembler() {
    let mut compared = 0;
    for doc in pseudo_docs() {
        let alternatives = ["# imm in", "# -imm in", "# otherwise", "# any other"];
        if alternatives.iter().any(|a| doc.expansion.contains(a)) || doc.expansion.contains("li $at") {
            continue;
        }
        let what = format!("pseudo {}", doc.syntax);
        let documented: Vec<&str> =
            doc.expansion.lines().filter(|l| !l.starts_with('#')).filter_map(|l| l.split_whitespace().next()).collect();
        let source = format!("        .text\n{}\n", doc.example);
        let program = assemble_ok(&what, &source, false);
        // The last example line that uses the mnemonic (earlier lines set up operands).
        let uses = |l: &&str| l.split('#').next().unwrap_or("").split_whitespace().any(|w| w == doc.mnemonic);
        let line = source
            .lines()
            .enumerate()
            .filter(|(_, l)| uses(l))
            .map(|(i, _)| i as u32 + 1)
            .last()
            .unwrap_or_else(|| panic!("{what}: the example does not use {}", doc.mnemonic));
        let assembled: Vec<&str> = program
            .text
            .iter()
            .filter(|e| e.loc.line == line)
            .map(|e| decode(e.word).map_or("?", |i| i.op.mnemonic()))
            .collect();
        assert_eq!(assembled, documented, "{what}: the assembler expands the example differently");
        compared += 1;
    }
    assert!(compared > 50, "only {compared} expansions were compared");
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
    // .asciz (GNU spelling) is documented on the .asciiz page.
    let asciiz = directive_doc(".asciz").expect(".asciz resolves to the .asciiz page");
    assert_eq!(asciiz.name, ".asciiz");
    assert!(asciiz.syntax.contains(".asciz") && asciiz.description.contains(".asciz"), "{asciiz:?}");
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

/// The register names a line mentions in `code` spans, with ranges such as
/// `` `$s0`-`$s7` `` expanded.
fn registers_named(line: &str) -> BTreeSet<String> {
    let parts: Vec<&str> = line.split('`').collect();
    let mut names = BTreeSet::new();
    for i in (1..parts.len()).step_by(2) {
        let name = parts[i];
        if !name.starts_with('$') {
            continue;
        }
        names.insert(name.to_string());
        let range_end = parts.get(i + 2).filter(|_| parts.get(i + 1) == Some(&"-"));
        if let Some(end) = range_end {
            let digits = |s: &str| s.trim_start_matches(|c: char| !c.is_ascii_digit()).parse::<u32>().ok();
            let prefix = name.trim_end_matches(|c: char| c.is_ascii_digit());
            if let (Some(a), Some(b)) = (digits(name), digits(end)) {
                names.extend((a..=b).map(|n| format!("{prefix}{n}")));
            }
        }
    }
    names
}

/// Registers outside the caller/callee-saved convention have no "preserved"
/// verdict ($zero is a constant, $k0/$k1 belong to exception handlers, pc
/// and CP0 are not saved by functions), and the Registers and Calling
/// Conventions topic lists exactly the callee-saved registers.
#[test]
fn register_conventions_apply_only_where_they_mean_something() {
    let gprs = gpr_docs();
    let outside: Vec<&str> = gprs.iter().filter(|d| d.convention().is_none()).map(|d| d.name).collect();
    assert_eq!(outside, ["$zero", "$k0", "$k1", "pc"]);
    let callee: BTreeSet<String> =
        gprs.iter().filter(|d| d.convention() == Some(true)).map(|d| d.name.to_string()).collect();
    let expected = ["$s0", "$s1", "$s2", "$s3", "$s4", "$s5", "$s6", "$s7", "$gp", "$sp", "$fp"];
    assert_eq!(callee, expected.iter().map(|s| s.to_string()).collect());
    for d in gprs.iter().filter(|d| d.convention().is_some()) {
        assert_eq!(d.convention(), Some(d.preserved), "{}", d.name);
    }
    for d in cp0_docs() {
        assert_eq!(d.convention(), None, "{}", d.name);
    }
    for (i, d) in fpr_docs().iter().enumerate() {
        assert_eq!(d.convention(), Some((20..32).contains(&i)), "{}", d.name);
    }

    let body = topic("registers-and-conventions").unwrap().body;
    let bullet = |start: &str| body.lines().find(|l| l.starts_with(start)).unwrap_or_else(|| panic!("{start}"));
    assert_eq!(registers_named(bullet("- **Callee-saved")), callee, "the topic's callee-saved list");
    let caller = registers_named(bullet("- **Caller-saved"));
    for name in &caller {
        let doc = gprs.iter().find(|d| d.name == name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(doc.convention(), Some(false), "{name} is listed as caller-saved");
    }
    assert!(caller.contains("$t9") && caller.contains("$a3") && caller.contains("$ra"), "{caller:?}");
}

#[test]
fn register_ranges_are_expanded() {
    let names = registers_named("- `$s0`-`$s2`, `$sp` and `x`");
    assert_eq!(names, ["$s0", "$s1", "$s2", "$sp"].iter().map(|s| s.to_string()).collect());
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
    for key in ["F3", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12"] {
        assert!(body.contains(key), "getting-started should mention {key}");
    }
    for feature in ["**Step over (F10)**", "**Step out (F11)**", "Labels & Variables", "Program arguments"] {
        assert!(body.contains(feature), "getting-started should describe {feature}");
    }
    for stage in ["**Write**", "**Assemble**", "**Run**", "Ctrl+1"] {
        assert!(body.contains(stage), "getting-started should describe the {stage} stage");
    }
    for panel in [
        "Editor",
        "Listing",
        "Code",
        "Registers",
        "Memory",
        "Stack",
        "Variables",
        "Console",
        "Messages",
        "Labels",
        "Inspector",
        "Reference",
        "Pipeline",
        "Bitmap Display",
        "Keyboard & Display",
    ] {
        assert!(body.contains(panel), "getting-started should mention the {panel} panel");
    }
    let tips = topic("debugging-tips").unwrap().body;
    for key in ["F7", "F8", "F9", "F10", "F11"] {
        assert!(tips.contains(key), "debugging-tips should mention {key}");
    }
    for feature in ["**Step over (F10)**", "**Step out (F11)**", "Labels & Variables", "Program arguments"] {
        assert!(tips.contains(feature), "debugging-tips should describe {feature}");
    }
}

/// The Step Over / Step Out descriptions match the goals the GUI uses
/// (`Machine::step_over_goal` / `step_out_goal`), on the recursive factorial
/// of the Functions and the Stack topic.
#[test]
fn step_over_and_step_out_work_as_described() {
    let block = code_blocks(topic("functions-and-the-stack").unwrap().body)
        .into_iter()
        .find(|b| b.starts_with("# Recursive factorial: prints 120"))
        .expect("the recursive factorial program");
    let mut m = Machine::new(sandbox());
    m.load(Arc::new(assemble_ok("factorial", &block, false)));
    let run_to = |m: &mut Machine, mut goal: crate::Goal| {
        for _ in 0..100_000 {
            if m.goal_reached(&mut goal) {
                return;
            }
            m.step();
        }
        panic!("goal not reached");
    };
    // Step Over on main's jal: one command, the whole recursion, the next instruction.
    while m.current_instruction().map(|i| i.op) != Some(Op::Jal) {
        assert_eq!(m.step_over_goal(), None, "Step Over is a plain step on other instructions");
        m.step();
    }
    let (call, sp) = (m.cpu.pc, m.cpu.gpr[29]);
    let goal = m.step_over_goal().expect("a jal is a call");
    run_to(&mut m, goal);
    assert_eq!((m.cpu.pc, m.cpu.gpr[29], m.cpu.gpr[2]), (call + 4, sp, 120), "fact(5) ran as one step");
    // Step Out from inside a recursive activation stops in its caller, just after the jal.
    m.reset();
    let mut calls = 0;
    while calls < 3 {
        if m.current_instruction().map(|i| i.op) == Some(Op::Jal) {
            calls += 1;
        }
        m.step();
    }
    let ra = m.cpu.gpr[31];
    let goal = m.step_out_goal();
    run_to(&mut m, goal);
    assert_eq!(m.cpu.pc, ra, "Step Out stops where the current function returns to");
    assert!(matches!(m.status, Status::Ready));
}

#[test]
fn markdown_validator_rejects_unsupported_syntax() {
    assert!(validate_markdown("Text.\n\n## Section\n\n- a\n- b\n\n```\nnop\n```\n").is_ok());
    assert!(validate_markdown("Text with `code` and **bold**.\n").is_ok());
    for bad in [
        "Text.\n\n```\nnop\n",             // unclosed fence
        "Text.\n\n```asm\nnop\n```\n",     // language tag
        "### Too deep\n",                  // h3
        "| a | b |\n",                     // a table row without separator and body
        "> quoted\n",                      // block quote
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

/// Pipe tables (D53): a header row, a `| --- |` separator and body rows,
/// with inline code and bold in the cells; ragged or incomplete tables fail.
#[test]
fn markdown_validator_accepts_well_formed_tables() {
    let good = [
        "Intro.\n\n| A | B |\n| --- | --- |\n| `$t0` | **yes** |\n| x | y |\n\nAfter.\n",
        "| Register | Kept? |\n| :--- | ---: |\n| `$s0`-`$s7` | yes |\n",
        "## Who saves what\n\n| a | b | c |\n| --- | --- | --- |\n| `a|b` | 2 | 3 |\n",
    ];
    for body in good {
        assert_eq!(validate_markdown(body), Ok(()), "{body:?}");
    }
    let bad = [
        ("| A | B |\n| --- | --- |\n| 1 | 2 | 3 |\n", "ragged"),
        ("| A | B |\n| --- |\n| 1 | 2 |\n", "ragged"),
        ("| A | B |\n| 1 | 2 |\n| 3 | 4 |\n", "separator"),
        ("| A | B |\n| --- | --- |\n", "body row"),
        ("| A | B |\n| --- | --- |\n| 1 | 2 |\nText right after.\n", "blank line"),
        ("Para.\n| A | B |\n| --- | --- |\n| 1 | 2 |\n", "blank line"),
        ("| A | B |\n| --- | --- |\n| 1 | 2 |\n| --- | --- |\n", "one separator"),
        ("| A |  |\n| --- | --- |\n| 1 | 2 |\n", "title"),
        ("| A | B\n| --- | --- |\n| 1 | 2 |\n", "start and end"),
        ("| A | B |\n| --- | --- |\n| `1 | 2 |\n", "ragged"),
        ("| A | B |\n| --- | --- |\n| *1* | 2 |\n", "stray"),
    ];
    for (body, why) in bad {
        let e = validate_markdown(body).expect_err(body);
        assert!(e.contains(why), "{body:?}: {e}");
    }
    assert_eq!(table_cells("| `$a0`-`$a3`, `$v0` | **no** |"), ["`$a0`-`$a3`, `$v0`", "**no**"]);
}

/// The Registers and Calling Conventions topic has the "Who saves what"
/// table, and its rows agree with the register docs.
#[test]
fn the_calling_convention_topic_has_the_who_saves_what_table() {
    let body = topic("registers-and-conventions").unwrap().body;
    let table: Vec<&str> = section(body, "Who saves what").lines().filter(|l| l.starts_with('|')).collect();
    assert!(table.len() >= 5, "{table:?}");
    assert_eq!(table_cells(table[0]), ["Registers", "Kept across calls?", "Who saves them"]);
    let callee: BTreeSet<String> =
        gpr_docs().iter().filter(|d| d.convention() == Some(true)).map(|d| d.name.to_string()).collect();
    let kept = table[2..].iter().map(|row| table_cells(row)).find(|cells| cells[1] == "yes").expect("a yes row");
    assert_eq!(registers_named(&kept[0]), callee, "the callee-saved row");
    for row in &table[2..] {
        let cells = table_cells(row);
        if cells[1] == "no" {
            for name in registers_named(&cells[0]) {
                let doc = gpr_docs().iter().find(|d| d.name == name).unwrap_or_else(|| panic!("{name}"));
                assert_eq!(doc.convention(), Some(false), "{name} is not kept across calls");
            }
        }
    }
}

// ------------------------------------------------------------------ examples assemble

/// Every example in the reference must assemble. Skipped while the assembler
/// is still a stub (e.g. in a partial checkout), so the content can be tested
/// on its own; it runs for real once the assembler exists.
#[test]
fn examples_assemble() {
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
    // The alias documented on the .asciiz page, once the assembler accepts it.
    if directive_names().contains(&".asciz") {
        check("directive .asciz".into(), "        .data\nmsg:    .asciz \"hi\"\n".into());
    }
    // Complete programs (those defining `main`) and declarations that switch
    // segments (`.data`, `.text`, ...) must assemble; fragments and programs
    // that `.include` other files are not checked.
    for t in topics() {
        for block in code_blocks(t.body).into_iter().filter(|b| is_assemblable(b)) {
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
    // The operation shows the link being consumed, too.
    assert_eq!(
        render(Op::Sc, Fields { rt: 8, rs: 4, imm: 0, ..Default::default() }, 0x0040_0000),
        "if (LLbit == 1) MEM32[$a0 + 0] = $t0; $t0 = LLbit; LLbit = 0"
    );
    assert!(text(Op::CvtWS).contains("toward zero") && text(Op::CvtWD).contains("toward zero"));
    assert!(text(Op::RoundWS).contains("ties to even") && text(Op::RoundWD).contains("ties to even"));
    assert!(text(Op::Mtc0).contains("only bits 8 and 9 of Cause"), "{}", text(Op::Mtc0));
    assert!(text(Op::Div).contains("unchanged if") && text(Op::Divu).contains("unchanged if"));
    for op in [Op::Jal, Op::Jalr, Op::Bltzal, Op::Bgezal] {
        assert!(text(op).contains("PC + 4") && text(op).contains("PC + 8"), "{}", text(op));
    }
}

// ------------------------------------------------------------------ examples run

/// What a complete topic program does when it runs.
struct Expected {
    /// The first line of the code block (usually its title comment).
    first_line: &'static str,
    delay_slots: bool,
    /// Console input typed before the run.
    input: &'static str,
    /// Keys typed into the Keyboard & Display panel before the run.
    keys: &'static str,
    /// Program arguments (the Settings window's Program arguments field).
    args: &'static [&'static str],
    console: &'static str,
    display: &'static str,
}

const fn expect(first_line: &'static str, console: &'static str) -> Expected {
    Expected { first_line, delay_slots: false, input: "", keys: "", args: &[], console, display: "" }
}

/// Every complete program in the topics runs without a runtime error, and the
/// programs whose output the text describes print exactly that.
#[test]
fn topic_programs_run_correctly() {
    let expected = [
        expect("# hello.asm - print a greeting and exit", "Hello, MIPS!\n"),
        expect("# sum.asm - add two numbers stored in memory and print the result", "x + y = 42"),
        expect("# Calling convention demo: prints 64", "64"),
        expect("# Print -6 in four different ways", "-6\n0xfffffffa\n11111111111111111111111111111010\n4294967290"),
        Expected { input: "5\n", ..expect("# Read n and print 1 + 2 + ... + n", "Enter n: 5\nSum = 15") },
        expect("# Sum the elements of an array: prints 31", "31"),
        Expected {
            input: "hello\n",
            ..expect("# Read a line and print it in upper case", "Type a word: hello\nHELLO\n")
        },
        expect("# Recursive factorial: prints 120", "120"),
        Expected {
            input: "5\n7\n",
            ..expect("# Read two integers and print their sum", "First number: 5\nSecond number: 7\nThe sum is 12\n")
        },
        Expected {
            input: "1\n",
            ..expect("# Area of a circle: read the radius and print pi * r * r", "Radius: 1\nArea = 3.141592653589793")
        },
        expect("        .eqv SYS_PRINT_INT 1", "20"),
        expect("        .eqv  SYS_PRINT_INT    1", "Counted to 5"),
        expect(
            "# An exception handler that reports the problem and skips the faulting instruction",
            "Exception caught, code 12\nException caught, code 4\nBack in main\n",
        ),
        // Keys typed faster than the main loop takes them must all arrive.
        Expected {
            keys: "hi q",
            ..expect("# Keyboard interrupts: keys typed in the Keyboard & Display panel are echoed; q quits", "hi q")
        },
        Expected {
            keys: "abq",
            display: "abq",
            ..expect("# Echo keys from the keyboard to the display until q is typed", "")
        },
        expect("# Run this twice: with delay slots off (the default) and on", "10"),
        Expected { delay_slots: true, ..expect("# Run this twice: with delay slots off (the default) and on", "30") },
        expect("# show(%reg): print a register in hex followed by a newline", "0x00001234\n0x00012340\n"),
        expect("# Print the program arguments, one per line", ""),
        Expected {
            args: &["one", "two words", "3"],
            ..expect("# Print the program arguments, one per line", "one\ntwo words\n3\n")
        },
        expect("# Characters are bytes: prints é twice", "éé"),
    ];
    let mut matched = vec![false; expected.len()];
    let mut failures = Vec::new();
    for t in topics() {
        for block in code_blocks(t.body).into_iter().filter(|b| is_program(b)) {
            let first_line = block.lines().next().unwrap_or("");
            let what = format!("topic {} program {first_line:?}", t.id);
            let runs: Vec<usize> = (0..expected.len()).filter(|&i| expected[i].first_line == first_line).collect();
            if runs.is_empty() {
                // Its output is not described: it must at least run without an error.
                let m = run_program(assemble_ok(&what, &block, false), sandbox(), "", "", 100_000);
                if let Status::Halted(Halt::Error(e)) = &m.status {
                    failures.push(format!("{what}: {e}"));
                }
                continue;
            }
            for i in runs {
                matched[i] = true;
                let e = &expected[i];
                let program_args = e.args.iter().map(|a| a.to_string()).collect();
                let config = MachineConfig { delay_slots: e.delay_slots, program_args, ..sandbox() };
                let m = run_program(assemble_ok(&what, &block, e.delay_slots), config, e.input, e.keys, 1_000_000);
                let (console, display) = (m.console.text(), m.mem.devices.display_text());
                if !matches!(m.status, Status::Halted(Halt::Exited { code: 0 }))
                    || console != e.console
                    || display != e.display
                {
                    failures.push(format!(
                        "{what} (delay slots {}): ended {:?} with console {console:?} and display {display:?}, \
                         expected exit 0 with console {:?} and display {:?}",
                        e.delay_slots, m.status, e.console, e.display
                    ));
                }
            }
        }
    }
    for (e, found) in expected.iter().zip(matched) {
        assert!(found, "no topic program starts with {:?}", e.first_line);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// Data declarations whose comment starts with an address (`a: .byte 1  # 0x10010000`)
/// are assembled exactly there.
#[test]
fn commented_data_addresses_match_the_assembler() {
    let mut checked = 0;
    for t in topics() {
        for block in code_blocks(t.body).into_iter().filter(|b| is_assemblable(b)) {
            let program = assemble_ok(t.id, &block, false);
            for line in block.lines() {
                let (code, comment) = line.split_once('#').unwrap_or((line, ""));
                let Some((label, rest)) = code.split_once(':') else { continue };
                let Some(hex) = comment.trim().split([' ', ':']).next().and_then(|w| w.strip_prefix("0x")) else {
                    continue;
                };
                if !rest.trim_start().starts_with('.') {
                    continue;
                }
                let addr = u32::from_str_radix(hex, 16).unwrap_or_else(|_| panic!("{line}"));
                let symbol = program.symbols.iter().find(|s| s.name == label.trim());
                assert_eq!(symbol.map(|s| s.addr), Some(addr), "topic {}: {line}", t.id);
                checked += 1;
            }
        }
    }
    assert!(checked >= 5, "the memory-layout topic documents the addresses of its alignment example");
}

/// Every instruction, pseudo-instruction and directive example, run with the
/// argument registers pointing at an 8-byte-aligned buffer and every other
/// register as after reset (in particular `$sp` = 0x7fffeffc, which is only a
/// multiple of 4), makes no misaligned or out-of-range data access.
#[test]
fn reference_examples_make_valid_memory_accesses() {
    use crate::layout::DATA_BASE;
    let wrap = |example: &str| format!("        .text\n{example}\n");
    let mut examples: Vec<(String, String)> = instructions::INSTR_DOCS
        .iter()
        .map(|d| (format!("instruction {}", d.op.mnemonic()), wrap(d.example)))
        .collect();
    examples.extend(pseudo_docs().iter().map(|d| (format!("pseudo {}", d.syntax), wrap(d.example))));
    examples.extend(
        directive_docs()
            .iter()
            .filter(|d| d.name != ".include")
            .map(|d| (format!("directive {}", d.name), format!("{}\n", d.example))),
    );
    let mut failures = Vec::new();
    for (what, source) in examples {
        // Examples that do not assemble are reported by `examples_assemble`.
        let Ok(program) = assemble(&source, &AsmOptions::default()) else {
            continue;
        };
        let mut m = Machine::new(sandbox());
        m.load(Arc::new(program));
        for reg in 4..=7 {
            m.cpu.gpr[reg] = DATA_BASE;
        }
        m.run(1000);
        if let Status::Halted(Halt::Error(e)) = &m.status {
            // Fetch errors (e.g. `jr $ra` with $ra = 0) have BadVAddr = PC.
            let data_access = matches!(e.cause, Some(ExceptionCause::AddressLoad | ExceptionCause::AddressStore))
                && e.bad_addr != Some(e.pc);
            if data_access {
                failures.push(format!("{what}: {e}"));
            }
        }
    }
    assert!(failures.is_empty(), "examples with bad memory accesses:\n{}", failures.join("\n"));
}

/// Doubles need 8-byte-aligned addresses, and the initial `$sp` is not one.
#[test]
fn double_alignment_advice() {
    for i in 20..32 {
        let usage = fpr_doc(i).usage;
        assert!(usage.contains("multiple of 8") && usage.contains("swc1"), "$f{i}: {usage}");
    }
    let fp = topic("floating-point").unwrap().body;
    assert!(
        fp.contains("multiple of 8") && fp.contains("0x7fffeffc"),
        "the floating-point topic should warn about $sp"
    );
}

/// Advice to add 4 to EPC explains what happens when the fault was in a delay slot.
#[test]
fn skipping_a_fault_explains_delay_slots() {
    let eret = instr_doc(Op::Eret);
    let texts = [
        ("eret", format!("{} {}", eret.description, eret.notes)),
        ("EPC", cp0_doc(14).unwrap().usage.to_string()),
        (
            "exceptions topic",
            section(topic("exceptions-and-interrupts").unwrap().body, "Writing a handler").to_string(),
        ),
    ];
    for (what, text) in texts {
        assert!(text.contains("add 4"), "{what}: {text}");
        assert!(
            text.contains("BD") && text.contains("EPC + 8"),
            "{what} should explain faults in a delay slot: {text}"
        );
    }
    let pitfalls = section(topic("delay-slots").unwrap().body, "Pitfalls");
    assert!(pitfalls.contains("add 4") && pitfalls.contains("Exceptions and Interrupts"), "{pitfalls}");
}

/// The Status page describes what `mtc0`/`mfc0` really do with the other bits.
#[test]
fn status_doc_matches_the_cpu() {
    let usage = cp0_doc(12).unwrap().usage;
    assert!(!usage.contains("read as 0") && usage.contains("read back"), "{usage}");
    let source = "        .text\nmain:   li   $t0, 0xfffffffc\n        mtc0 $t0, $12\n        mfc0 $t1, $12\n        li   $v0, 10\n        syscall\n";
    let m = run_program(assemble_ok("status", source, false), sandbox(), "", "", 100);
    assert_eq!(m.cpu.gpr[9], 0xffff_fffc, "every Status bit reads back as written");
}

/// Freeing a frame moves `$sp` up, so the freed words are below it.
#[test]
fn freed_stack_memory_is_below_sp() {
    let mistakes = section(topic("functions-and-the-stack").unwrap().body, "Common mistakes");
    assert!(mistakes.contains("below `$sp`") && !mistakes.contains("above `$sp`"), "{mistakes}");
}

/// Renamed macro labels (`label_M<n>`) that a topic mentions exist in its examples.
#[test]
fn renamed_macro_labels_named_in_topics_exist() {
    let is_renamed = |s: &&str| {
        s.rsplit_once("_M")
            .is_some_and(|(name, n)| !name.is_empty() && !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let mut checked = 0;
    for t in topics() {
        let mentioned: Vec<&str> =
            prose_lines(t.body).into_iter().flat_map(|l| l.split('`').skip(1).step_by(2)).filter(is_renamed).collect();
        if mentioned.is_empty() {
            continue;
        }
        let symbols: HashSet<String> = code_blocks(t.body)
            .into_iter()
            .filter(|b| is_assemblable(b))
            .flat_map(|b| assemble_ok(t.id, &b, false).symbols.into_iter().map(|s| s.name))
            .collect();
        for name in mentioned {
            assert!(symbols.contains(name), "topic {}: `{name}` is not a label of its examples: {symbols:?}", t.id);
            checked += 1;
        }
    }
    assert!(checked >= 2, "the macros topic names the renamed labels");
}

/// Menu paths the topics may use: a snapshot of the app menu built in
/// `crates/mips-gui/src/menus.rs` (the columns File, Edit, Run, View and Help
/// under the logo), plus the Settings window's pages and rows in
/// `settings_ui.rs` as "Settings > page > row" (update it when an item is
/// renamed).
const MENU_PATHS: &[&str] = &[
    "File > New",
    "File > Open…",
    "File > Open Recent",
    "File > Examples",
    "File > Examples > Basics > Hello, World",
    "File > Save",
    "File > Save As…",
    "File > Export",
    "File > Export > Data segment dump…",
    "File > Export > Memory range…",
    "File > Export > Registers…",
    "File > Exit",
    "Edit > Undo",
    "Edit > Redo",
    "Edit > Cut",
    "Edit > Copy",
    "Edit > Paste",
    "Edit > Find",
    "Edit > Replace",
    "Edit > Go to line…",
    "Edit > Toggle comment",
    "Run > Assemble",
    "Run > Run",
    "Run > Continue",
    "Run > Run again",
    "Run > Pause",
    "Run > Step",
    "Run > Back",
    "Run > Step over",
    "Run > Step out",
    "Run > Reset",
    "Run > Run to cursor",
    "Run > Toggle breakpoint",
    "Run > Breakpoints…",
    "Run > Clear all breakpoints",
    "Run > Program arguments…",
    "Run > Branch delay slots",
    "View > Console",
    "View > Machine dock",
    "View > Registers dock",
    "View > Go to panel",
    "View > Statistics…",
    "View > Reset layout",
    "View > Larger text",
    "View > Smaller text",
    "View > Reset text size",
    "View > Theme",
    "View > Settings…",
    "Help > Getting started",
    "Help > Reference",
    "Help > Keyboard shortcuts",
    "Help > Welcome tips",
    "Help > About MIPS/LAB",
    "Settings > Machine > Branch delay slots",
    "Settings > Machine > Start at main",
    "Settings > Machine > Allow self-modifying code",
    "Settings > Machine > Step-back history",
    "Settings > Assembler > Allow pseudo-instructions and extended forms",
    "Settings > Assembler > Assemble automatically before Run / Step",
    "Settings > Assembler > Check as you type",
];

/// Topics name menu items, other topics and simulator messages exactly as
/// the program shows them.
#[test]
fn topics_use_the_gui_names() {
    let titles: Vec<&str> = topics().iter().map(|t| t.title).collect();
    let is_topic = |name: &str| {
        titles.iter().any(|t| *t == name || t.strip_prefix("The ") == Some(name) || t.split(':').next() == Some(name))
    };
    let roots = ["File", "Edit", "Run", "View", "Settings", "Help"];
    let mut failures = Vec::new();
    for t in topics() {
        for line in prose_lines(t.body) {
            if line.contains("dropped off the bottom") {
                failures.push(format!("{}: the simulator reports \"execution ran past the last instruction\"", t.id));
            }
            let prose = line.split('`').step_by(2).collect::<Vec<_>>().join("`...`");
            // Menu paths are written in bold, exactly as the menus show them.
            for (i, part) in prose.split("**").enumerate() {
                if i % 2 == 1 && part.contains(" > ") && !MENU_PATHS.contains(&part) {
                    failures.push(format!("{}: no menu item {part:?}", t.id));
                }
                if i % 2 == 0 && roots.iter().any(|r| part.contains(&format!("{r} > "))) {
                    failures.push(format!("{}: write menu paths in bold: {part:?}", t.id));
                }
            }
            // "(see Title)" and "the Title topic" name existing topics.
            for (start, _) in prose.match_indices("(see ") {
                let name = prose[start + 5..].split(')').next().unwrap_or("");
                if name.starts_with(char::is_uppercase) && !is_topic(name) {
                    failures.push(format!("{}: no topic is called {name:?}", t.id));
                }
            }
            for (end, _) in prose.match_indices(" topic") {
                if prose[end + 6..].starts_with(char::is_alphabetic) {
                    continue;
                }
                let before = &prose[prose[..end].rfind(". ").map_or(0, |i| i + 2)..end];
                let candidates: Vec<&str> = before
                    .match_indices("the ")
                    .chain(before.match_indices("The "))
                    .map(|(i, _)| &before[i + 4..])
                    .filter(|c| c.starts_with(char::is_uppercase))
                    .collect();
                if !candidates.is_empty() && !candidates.iter().any(|c| is_topic(c)) {
                    failures.push(format!("{}: no topic is called {candidates:?}", t.id));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The reference-notation topic shows operations as the Reference page shows
/// them (placeholders without braces; one statement per line) and as the
/// Instruction Inspector renders them (`render_operation`).
#[test]
fn reference_notation_samples_match_the_pages() {
    let body = topic("reference-notation").unwrap().body;
    let mut checked = 0;
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("Reference:") {
            let (syntax, shown) = rest.trim().split_once("  ").unwrap_or_else(|| panic!("{line}"));
            let op = Op::from_mnemonic(syntax.split_whitespace().next().unwrap()).unwrap();
            let template = instr_doc(op).operation;
            assert!(!template.contains("; "), "{syntax}: the page shows one statement per line");
            let mut page = template.to_string();
            for reg in ["rd", "rs", "rt", "fd", "fs", "ft"] {
                page = page.replace(&format!("{{{reg}}}"), &format!("${reg}"));
            }
            for other in ["imm", "sa", "cc", "label", "pos", "size"] {
                page = page.replace(&format!("{{{other}}}"), other);
            }
            assert_eq!(shown.trim(), page, "Reference page for {syntax}");
            checked += 1;
        } else if let Some(rest) = line.strip_prefix("Inspector:") {
            let (asm, shown) = rest.trim().split_once("  ").unwrap_or_else(|| panic!("{line}"));
            let program = assemble_ok(asm, &format!("        .text\n        {asm}\n"), false);
            let instr = decode(program.text[0].word).unwrap();
            assert_eq!(shown.trim(), render_operation(&instr, program.text[0].addr), "Inspector for {asm}");
            checked += 1;
        }
    }
    assert_eq!(checked, 6);
}

/// Runtime errors quoted in the topics use the simulator's wording
/// (`RuntimeError`'s Display: message, then mnemonic and description).
#[test]
fn quoted_runtime_errors_use_the_simulator_wording() {
    use crate::RuntimeError;
    let misaligned = RuntimeError {
        pc: 0x0040_0024,
        cause: Some(ExceptionCause::AddressLoad),
        bad_addr: Some(0x1001_0002),
        message: "fetch address not aligned on word boundary 0x10010002".into(),
    };
    let tips = section(topic("debugging-tips").unwrap().body, "Understand run-time errors");
    assert!(tips.contains(&format!("\"{misaligned}\"")), "{tips}");
    assert!(tips.contains("\"address out of range 0x00000004\""), "{tips}");
    let without = section(topic("exceptions-and-interrupts").unwrap().body, "Without a handler");
    let cause = ExceptionCause::Overflow;
    assert!(
        without.contains("\"Runtime exception at 0x00400010: arithmetic overflow in add")
            && without.contains(&format!("[{} - {}]\"", cause.mnemonic(), cause.description())),
        "{without}"
    );
}

/// The first error message for `statement` assembled in a `main` text segment,
/// or `None` when it assembles.
fn first_error(statement: &str, allow_pseudo: bool) -> Option<String> {
    let opts = AsmOptions { allow_pseudo, ..Default::default() };
    let source = format!("        .data\nlen:    .word 5\nend:\n        .text\nmain:   {statement}\n");
    match assemble(&source, &opts) {
        Ok(_) => None,
        Err(diagnostics) => diagnostics.into_iter().find(|d| d.is_error()).map(|d| d.message),
    }
}

/// The assembler messages the Debugging Tips topic describes are the ones the
/// assembler produces, with the settings the topic names (G34): a disabled
/// pseudo-instruction is "not allowed", not an unknown instruction, and an
/// out-of-range `andi` constant is an error only with pseudo-instructions off.
#[test]
fn debugging_tips_describe_the_real_assembler_messages() {
    let tips = section(topic("debugging-tips").unwrap().body, "Read the assembler messages");
    assert!(tips.contains("`addd`") && tips.contains("suggests the closest instruction"), "{tips}");
    let typo = first_error("addd $t0, $t1, $t2", true).unwrap();
    assert!(typo.starts_with("unknown instruction 'addd'") && typo.contains("did you mean 'add'"), "{typo}");

    let quoted = "\"pseudo-instruction ... not allowed (turn on pseudo-instructions)\"";
    assert!(
        tips.contains(quoted)
            && tips.contains("**Settings > Assembler > Allow pseudo-instructions and extended forms**"),
        "{tips}"
    );
    for pseudo in ["li $t0, 5", "blt $t0, $t1, main", "move $t0, $t1"] {
        assert!(first_error(pseudo, true).is_none(), "{pseudo}");
        let msg = first_error(pseudo, false).unwrap();
        assert!(
            msg.starts_with("pseudo-instruction '") && msg.ends_with("not allowed (turn on pseudo-instructions)"),
            "{pseudo}: {msg}"
        );
    }
    assert!(!tips.contains("pseudo-instruction while"), "a disabled pseudo-instruction is not an unknown instruction");

    assert!(tips.contains("`sll $t0, $t1, 32`"), "{tips}");
    assert!(first_error("sll $t0, $t1, 32", true).unwrap().contains("out of range"));
    assert!(tips.contains("`andi $t0, $t1, -1` is not an error"), "{tips}");
    assert_eq!(first_error("andi $t0, $t1, -1", true), None, "with pseudo-instructions on, andi -1 expands");
    for outside in ["andi $t0, $t1, -1", "andi $t0, $t1, 65536"] {
        assert!(first_error(outside, false).unwrap().contains("out of range"), "{outside}");
    }
    assert_eq!(first_error("andi $t0, $t1, 65535", false), None);
}

/// Team decision D3: a label where an instruction expects a number is an error
/// with this message, which the topics quote; a difference of two labels is a
/// number.
#[test]
fn label_where_a_number_is_expected() {
    const QUOTE: &str =
        "'len' is a label (an address): use la to load its address, or lw to load the word stored there";
    for id in ["debugging-tips", "program-structure"] {
        assert!(topic(id).unwrap().body.contains(QUOTE), "{id} should quote the message");
    }
    let pseudo = topic("pseudo-instructions").unwrap().body;
    assert!(pseudo.contains(&QUOTE.replace("'len'", "'msg'")), "the pseudo-instructions topic quotes it for msg");
    for difference in ["li $t0, end - len", "addi $t0, $zero, end - len", "ori $t0, $zero, end - len"] {
        assert_eq!(first_error(difference, true), None, "{difference}: the distance between labels is a number");
    }
    for statement in ["li $t1, len", "addi $t2, $zero, len", "ori $t2, $zero, len"] {
        let msg = first_error(statement, true).unwrap_or_else(|| panic!("{statement} should be an error"));
        assert!(msg.contains(QUOTE), "{statement}: {msg}");
    }
}

/// Team decision D4: characters are Latin-1 bytes, as the System Calls topic
/// and the syscall pages say.
#[test]
fn text_is_latin1_as_documented() {
    let body = topic("syscalls-and-io").unwrap().body;
    let section = section(body, "Characters are bytes");
    for claim in ["Latin-1", "assembly error", "`?` (63)", "file descriptors 1 and 2"] {
        assert!(section.contains(claim), "{claim}: {section}");
    }
    for n in [4, 8, 11, 12, 14, 15, 54] {
        assert!(syscall_doc(n).unwrap().notes.contains("Latin-1"), "syscall {n} should mention Latin-1");
    }
    let program = assemble("        .data\ns:      .asciiz \"é\"\n", &AsmOptions::default()).expect("é is Latin-1");
    assert_eq!(program.data[0].bytes, [0xe9, 0], "é is the single byte 233");
    for outside in ["        .data\ns:      .asciiz \"€\"\n", "        .text\nmain:   li $t0, '€'\n"] {
        assert!(assemble(outside, &AsmOptions::default()).is_err(), "{outside}");
    }
    let program = assemble("        .text\nmain:   li $t0, 'é'\n", &AsmOptions::default()).expect("assembles");
    let mut m = Machine::new(sandbox());
    m.load(Arc::new(program));
    m.step();
    assert_eq!(m.cpu.gpr[8], 233);
    // Typed input outside Latin-1 reaches the program as '?'.
    let source = "        .data\nbuf:    .space 8\n        .text\nmain:   la $a0, buf\n        li $a1, 8\n        li $v0, 8\n        syscall\n";
    let m = run_program(assemble_ok("read_string", source, false), sandbox(), "é€\n", "", 100);
    let stored: Vec<u8> = (0..4).map(|i| m.mem.peek_u8(crate::layout::DATA_BASE + i)).collect();
    assert_eq!(stored, [0xe9, b'?', b'\n', 0]);
}

/// Relative file names: the open (13) page and the System Calls topic give the
/// rule the Settings window gives (G37), and the machine follows it: the
/// saved file's folder (`working_dir`), otherwise the process's directory.
#[test]
fn relative_file_names_cover_unsaved_programs() {
    let open = syscall_doc(13).unwrap().notes;
    let files = section(topic("syscalls-and-io").unwrap().body, "Files");
    for text in [open, files] {
        for claim in ["saved source file", "not been saved", "File > Examples", "working directory", "mips-cli"] {
            assert!(text.contains(claim), "{claim:?} missing from: {text}");
        }
        assert!(text.contains("current directory"), "{text}");
    }
    let dir = std::env::temp_dir().join(format!("mips-docs-relative-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let name = "mips-docs-relative-name.txt";
    std::fs::write(dir.join(name), "x").unwrap();
    let source = format!(
        "        .data\nname:   .asciiz \"{name}\"\n        .text\nmain:   la $a0, name\n        li $a1, 0\n        li $v0, 13\n        syscall\n"
    );
    let open_fd = |working_dir: Option<std::path::PathBuf>| {
        let config = MachineConfig { file_io: true, working_dir, ..Default::default() };
        let m = run_program(assemble_ok("open", &source, false), config, "", "", 100);
        m.cpu.gpr[2] as i32
    };
    assert!(open_fd(Some(dir.clone())) >= 3, "resolved against the saved file's folder");
    assert_eq!(open_fd(None), -1, "an unsaved program resolves against the process's working directory");
    let _ = std::fs::remove_dir_all(&dir);
}
