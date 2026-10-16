//! Facts about real instructions derived from the ISA tables alone (so the
//! reference is useful even without written documentation): operand syntax,
//! what each operand means, the encoding template and a sample encoding.

use mips_core::isa::{
    Category, DisasmOptions, EVEN_FD, EVEN_FS, EVEN_FT, Fields, ImmKind, Instr, Op, Syntax, decode, disassemble,
    encode, field_layout,
};
use mips_core::layout::TEXT_BASE;

/// One way of writing an instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyntaxForm {
    /// e.g. `add $rd, $rs, $rt`.
    pub text: String,
    /// When this is a shorthand, what it means.
    pub note: Option<&'static str>,
}

fn form(text: String) -> SyntaxForm {
    SyntaxForm { text, note: None }
}

fn short(text: String, note: &'static str) -> SyntaxForm {
    SyntaxForm { text, note: Some(note) }
}

/// The operand template of an instruction, e.g. `add $rd, $rs, $rt`.
pub fn syntax_template(op: Op) -> String {
    let mn = op.mnemonic();
    let ops = match op.syntax() {
        Syntax::None => "",
        Syntax::Code => "code",
        Syntax::RdRsRt => "$rd, $rs, $rt",
        Syntax::RdRtRs => "$rd, $rt, $rs",
        Syntax::RdRtSa => "$rd, $rt, sa",
        Syntax::RsRt => "$rs, $rt",
        Syntax::Rs => "$rs",
        Syntax::Rd => "$rd",
        Syntax::RdRs => "$rd, $rs",
        Syntax::RdRt => "$rd, $rt",
        Syntax::RdRsCc => "$rd, $rs, cc",
        Syntax::RtRsImm => "$rt, $rs, imm",
        Syntax::RtImm => "$rt, imm",
        Syntax::RsImm => "$rs, imm",
        Syntax::RtMem => "$rt, offset($rs)",
        Syntax::RsRtLabel => "$rs, $rt, label",
        Syntax::RsLabel => "$rs, label",
        Syntax::Label => "label",
        Syntax::RtRsPosSize => "$rt, $rs, pos, size",
        Syntax::RtCp0 => "$rt, $rd",
        Syntax::RtFs => "$rt, $fs",
        Syntax::FtMem => "$ft, offset($rs)",
        Syntax::CcLabel => "cc, label",
        Syntax::FdFsFt => "$fd, $fs, $ft",
        Syntax::FdFs => "$fd, $fs",
        Syntax::FdFsCc => "$fd, $fs, cc",
        Syntax::FdFsRt => "$fd, $fs, $rt",
        Syntax::CcFsFt => "cc, $fs, $ft",
    };
    if ops.is_empty() { mn.to_string() } else { format!("{mn} {ops}") }
}

/// Every accepted way to write a real instruction: the full template first,
/// then the shorthand forms the assembler also accepts.
pub fn syntax_forms(op: Op) -> Vec<SyntaxForm> {
    let mn = op.mnemonic();
    let full = syntax_template(op);
    match op.syntax() {
        Syntax::Code => vec![form(mn.to_string()), short(full, "with an explicit 20-bit code")],
        Syntax::RdRs if op == Op::Jalr => vec![form(full), short(format!("{mn} $rs"), "links into $ra")],
        Syntax::RdRsCc => vec![form(full), short(format!("{mn} $rd, $rs"), "tests condition flag 0")],
        Syntax::CcLabel => vec![form(full), short(format!("{mn} label"), "tests condition flag 0")],
        Syntax::FdFsCc => vec![form(full), short(format!("{mn} $fd, $fs"), "tests condition flag 0")],
        Syntax::CcFsFt => vec![form(full), short(format!("{mn} $fs, $ft"), "sets condition flag 0")],
        Syntax::RtMem | Syntax::FtMem => {
            let reg = if op.syntax() == Syntax::RtMem { "$rt" } else { "$ft" };
            vec![form(full), short(format!("{mn} {reg}, ($rs)"), "offset 0")]
        }
        _ => vec![form(full)],
    }
}

const BRANCH_LABEL: &str = "branch target label; encoded as a signed 16-bit count of instructions from PC+4 \
                            (about ±32K instructions)";

fn fpr_note(role: &str, op: Op, bit: u8) -> String {
    if op.even_fpr_mask() & bit != 0 {
        format!("{role} (must be even: a double uses the pair $fN, $fN+1)")
    } else {
        role.to_string()
    }
}

fn alignment_note(op: Op) -> &'static str {
    match op {
        Op::Lw | Op::Sw | Op::Ll | Op::Sc | Op::Lwc1 | Op::Swc1 => "; the address must be a multiple of 4",
        Op::Ldc1 | Op::Sdc1 => "; the address must be a multiple of 8",
        Op::Lh | Op::Lhu | Op::Sh => "; the address must be a multiple of 2",
        _ => "",
    }
}

/// What each operand of an instruction means, in source order.
pub fn operand_notes(op: Op) -> Vec<(&'static str, String)> {
    let s = |t: &str| t.to_string();
    let imm = match op.info().imm {
        ImmKind::Unsigned => s("16-bit unsigned immediate, 0 … 65535 (zero-extended)"),
        _ => s("16-bit signed immediate, -32768 … 32767 (sign-extended to 32 bits)"),
    };
    let offset = format!("16-bit signed byte offset, -32768 … 32767{}", alignment_note(op));
    let cc_test = s("FP condition flag 0 … 7 to test (optional, default 0)");
    match op.syntax() {
        Syntax::None => vec![],
        Syntax::Code if op == Op::Syscall => {
            vec![("code", s("optional 20-bit code, ignored; the service number goes in $v0"))]
        }
        Syntax::Code => vec![("code", s("optional 20-bit code (0 … 1048575) that an exception handler can read"))],
        Syntax::RdRsRt => match op {
            Op::Movn | Op::Movz => vec![
                ("$rd", s("destination (written only when the condition holds)")),
                ("$rs", s("value to copy")),
                ("$rt", s("condition: movn copies when $rt ≠ 0, movz when $rt = 0")),
            ],
            Op::Slt | Op::Sltu => vec![
                ("$rd", s("destination: 1 if $rs < $rt, otherwise 0")),
                ("$rs", s("first value compared")),
                ("$rt", s("second value compared")),
            ],
            _ => vec![
                ("$rd", s("destination register")),
                ("$rs", s("first source register")),
                ("$rt", s("second source register")),
            ],
        },
        Syntax::RdRtRs => vec![
            ("$rd", s("destination register")),
            ("$rt", s("value to shift or rotate")),
            ("$rs", s("register whose low 5 bits give the amount")),
        ],
        Syntax::RdRtSa => vec![
            ("$rd", s("destination register")),
            ("$rt", s("value to shift or rotate")),
            ("sa", s("amount, 0 … 31")),
        ],
        Syntax::RsRt => match op {
            Op::Div | Op::Divu => vec![("$rs", s("dividend")), ("$rt", s("divisor"))],
            _ if op.category() == Category::Trap => {
                vec![("$rs", s("first value compared")), ("$rt", s("second value compared"))]
            }
            _ => vec![("$rs", s("first operand")), ("$rt", s("second operand"))],
        },
        Syntax::Rs => match op {
            Op::Jr => vec![("$rs", s("register holding the target address (e.g. $ra to return)"))],
            _ => vec![("$rs", s("value to copy"))],
        },
        Syntax::Rd => vec![("$rd", s("destination register"))],
        Syntax::RdRs => match op {
            Op::Jalr => vec![
                ("$rd", s("receives the return address (default $ra)")),
                ("$rs", s("register holding the target address")),
            ],
            _ => vec![("$rd", s("destination: the count, 0 … 32")), ("$rs", s("value examined"))],
        },
        Syntax::RdRt => vec![("$rd", s("destination register")), ("$rt", s("source value"))],
        Syntax::RdRsCc => vec![("$rd", s("destination register")), ("$rs", s("value to copy")), ("cc", cc_test)],
        Syntax::RtRsImm => vec![("$rt", s("destination register")), ("$rs", s("source register")), ("imm", imm)],
        Syntax::RtImm => vec![
            ("$rt", s("destination register")),
            ("imm", s("16-bit value placed in the upper half; the lower half becomes 0")),
        ],
        Syntax::RsImm => vec![("$rs", s("value compared")), ("imm", imm)],
        Syntax::RtMem => {
            let rt = match op {
                Op::Sc => s("value to store; afterwards 1 if the store happened, otherwise 0"),
                _ if op.is_store() => s("register whose value is stored"),
                _ => s("destination register"),
            };
            vec![("$rt", rt), ("offset", offset), ("$rs", s("base register: address = $rs + offset"))]
        }
        Syntax::RsRtLabel => {
            vec![("$rs", s("first value compared")), ("$rt", s("second value compared")), ("label", s(BRANCH_LABEL))]
        }
        Syntax::RsLabel => vec![("$rs", s("value compared with zero")), ("label", s(BRANCH_LABEL))],
        Syntax::Label => vec![(
            "label",
            s("jump target; must be in the same 256 MiB region as PC+4 (the top 4 address bits are kept)"),
        )],
        Syntax::RtRsPosSize => {
            let (rt, rs) = if op == Op::Ins {
                ("destination: the field is replaced, other bits are kept", "source: its low `size` bits are inserted")
            } else {
                ("destination: receives the field, right-aligned", "source the field is taken from")
            };
            vec![
                ("$rt", s(rt)),
                ("$rs", s(rs)),
                ("pos", s("lowest bit of the field, 0 … 31")),
                ("size", s("number of bits, 1 … 32 (pos + size ≤ 32)")),
            ]
        }
        Syntax::RtCp0 => vec![
            ("$rt", if op == Op::Mfc0 { s("destination register") } else { s("value to write") }),
            ("$rd", s("coprocessor-0 register number: $8 BadVAddr, $12 Status, $13 Cause, $14 EPC")),
        ],
        Syntax::RtFs => match op {
            Op::Mfc1 => vec![("$rt", s("destination register")), ("$fs", s("FP register whose raw bits are copied"))],
            _ => vec![("$rt", s("register whose raw bits are copied")), ("$fs", s("destination FP register"))],
        },
        Syntax::FtMem => {
            let role = if op.is_store() { "FP register stored" } else { "FP register loaded" };
            vec![
                ("$ft", fpr_note(role, op, EVEN_FT)),
                ("offset", offset),
                ("$rs", s("base register: address = $rs + offset")),
            ]
        }
        Syntax::CcLabel => vec![("cc", cc_test), ("label", s(BRANCH_LABEL))],
        Syntax::FdFsFt => vec![
            ("$fd", fpr_note("destination", op, EVEN_FD)),
            ("$fs", fpr_note("first operand", op, EVEN_FS)),
            ("$ft", fpr_note("second operand", op, EVEN_FT)),
        ],
        Syntax::FdFs => vec![("$fd", fpr_note("destination", op, EVEN_FD)), ("$fs", fpr_note("source", op, EVEN_FS))],
        Syntax::FdFsCc => vec![
            ("$fd", fpr_note("destination", op, EVEN_FD)),
            ("$fs", fpr_note("value to copy", op, EVEN_FS)),
            ("cc", cc_test),
        ],
        Syntax::FdFsRt => vec![
            ("$fd", fpr_note("destination", op, EVEN_FD)),
            ("$fs", fpr_note("value to copy", op, EVEN_FS)),
            ("$rt", s("general-purpose register tested against zero")),
        ],
        Syntax::CcFsFt => vec![
            ("cc", s("FP condition flag 0 … 7 to set (optional, default 0)")),
            ("$fs", fpr_note("first value compared", op, EVEN_FS)),
            ("$ft", fpr_note("second value compared", op, EVEN_FT)),
        ],
    }
}

/// Recognisable operands used for the sample encoding, e.g. `add $t0, $t1, $t2`
/// or `lw $t2, 8($sp)`.
pub fn sample_fields(op: Op) -> Fields {
    let mut f = Fields {
        rs: 9,  // $t1
        rt: 10, // $t2
        rd: 8,  // $t0
        sa: 4,
        imm: 100,
        target: (TEXT_BASE + 0x20) >> 2,
        code: 0,
        fs: 2,
        ft: 4,
        fd: 0,
        cc: 0,
        pos: 4,
        size: 8,
    };
    match op.syntax() {
        Syntax::RsRtLabel | Syntax::RsLabel | Syntax::CcLabel => f.imm = 3,
        Syntax::RtMem | Syntax::FtMem => {
            f.imm = 8;
            f.rs = 29; // $sp
        }
        Syntax::RtCp0 => {
            f.rt = 8;
            f.rd = 12; // Status
        }
        Syntax::RtImm => f.imm = 0x1001,
        Syntax::RtFs => f.rt = 8,
        _ => {}
    }
    if op == Op::Jalr {
        f.rd = 31;
    }
    f
}

/// The sample instruction (always decodes back to `op`).
pub fn sample_instr(op: Op) -> Option<Instr> {
    decode(encode(op, &sample_fields(op))).filter(|i| i.op == op)
}

/// The sample written as assembly (located at the start of `.text`).
pub fn sample_assembly(instr: &Instr) -> String {
    disassemble(instr, TEXT_BASE, &DisasmOptions::default())
}

/// Bits that change when operand values change, i.e. the operand fields of
/// the encoding (the rest is the fixed opcode / function pattern).
pub fn operand_bits(op: Op) -> u32 {
    let base_fields = Fields { size: 1, ..Fields::default() };
    let base = encode(op, &base_fields);
    let samples = [
        Fields { rs: 31, ..base_fields },
        Fields { rt: 31, ..base_fields },
        Fields { rd: 31, ..base_fields },
        Fields { sa: 31, ..base_fields },
        Fields { imm: 0xFFFF, ..base_fields },
        Fields { target: 0x03FF_FFFF, ..base_fields },
        Fields { code: 0xF_FFFF, ..base_fields },
        Fields { fs: 31, ..base_fields },
        Fields { ft: 31, ..base_fields },
        Fields { fd: 31, ..base_fields },
        Fields { cc: 7, ..base_fields },
        Fields { pos: 31, size: 1, ..base_fields },
        Fields { pos: 0, size: 32, ..base_fields },
    ];
    samples.iter().fold(0, |mask, f| mask | (encode(op, f) ^ base))
}

/// One field of the encoding template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncodingField {
    /// Field name as taught (`op`, `rs`, `imm`, `funct`, ...).
    pub name: &'static str,
    /// Highest and lowest bit (inclusive).
    pub hi: u8,
    pub lo: u8,
    /// The fixed bit pattern (binary) for opcode/function fields; `None` for operand fields.
    pub fixed: Option<String>,
    /// What the field holds.
    pub meaning: String,
}

impl EncodingField {
    /// Number of bits in the field.
    pub fn width(&self) -> u8 {
        self.hi - self.lo + 1
    }
}

fn operand_field_meaning(op: Op, name: &str) -> String {
    let syntax = op.syntax();
    match name {
        "rs" if syntax == Syntax::RtMem => "$rs (base register)".into(),
        "rs" => "$rs".into(),
        "rt" if matches!(op, Op::Clz | Op::Clo) => "copy of $rd (MIPS32 requires rt = rd)".into(),
        "rt" => "$rt".into(),
        "rd" if syntax == Syntax::RtCp0 => "$rd (CP0 register number)".into(),
        "rd" => "$rd".into(),
        "shamt" => "sa (shift amount)".into(),
        "imm" if matches!(syntax, Syntax::RsRtLabel | Syntax::RsLabel) => {
            "label offset = (label − (PC + 4)) ÷ 4".into()
        }
        "imm" if syntax == Syntax::RtMem => "offset".into(),
        "offset" if syntax == Syntax::CcLabel => "label offset = (label − (PC + 4)) ÷ 4".into(),
        "target" => "label address ÷ 4 (low 26 bits)".into(),
        "base" => "$rs (base register)".into(),
        "ft" | "fs" | "fd" => format!("${name}"),
        "cc" => "cc (condition flag)".into(),
        "msbd" => "size − 1".into(),
        "msb" => "pos + size − 1".into(),
        "lsb" => "pos".into(),
        other => other.to_string(),
    }
}

/// The instruction's encoding as named fields, most significant first, with
/// the fixed opcode/function bits filled in.
pub fn encoding_template(op: Op) -> Vec<EncodingField> {
    let Some(instr) = sample_instr(op) else {
        return Vec::new();
    };
    let operands = operand_bits(op);
    field_layout(&instr)
        .into_iter()
        .map(|span| {
            let width_mask = if span.width() >= 32 { u32::MAX } else { ((1u32 << span.width()) - 1) << span.lo };
            if operands & width_mask != 0 {
                EncodingField {
                    name: span.name,
                    hi: span.hi,
                    lo: span.lo,
                    fixed: None,
                    meaning: operand_field_meaning(op, span.name),
                }
            } else {
                let meaning = if span.meaning.is_empty() || span.meaning.starts_with('$') || span.meaning == "0" {
                    if span.value == 0 { "always 0".to_string() } else { String::new() }
                } else {
                    span.meaning.clone()
                };
                EncodingField { name: span.name, hi: span.hi, lo: span.lo, fixed: Some(span.bits()), meaning }
            }
        })
        .collect()
}

/// Make a docs `operation` template readable: register placeholders become
/// `$rd`, `$fs`, ..., other placeholders lose their braces, and `; `
/// separated statements go on separate lines.
pub fn readable_operation(template: &str) -> String {
    let mut s = template.replace("; ", "\n");
    for reg in ["rd", "rs", "rt", "fd", "fs", "ft"] {
        s = s.replace(&format!("{{{reg}}}"), &format!("${reg}"));
    }
    for other in ["imm", "sa", "cc", "label", "pos", "size"] {
        s = s.replace(&format!("{{{other}}}"), other);
    }
    s
}

/// The sample encoding's bits, grouped by field (`000000 01001 01010 ...`).
pub fn grouped_bits(instr: &Instr) -> String {
    field_layout(instr).iter().map(|s| s.bits()).collect::<Vec<_>>().join(" ")
}

/// Short behaviour tags (label, explanation) shown under the title.
pub fn behaviour_tags(op: Op) -> Vec<(&'static str, &'static str)> {
    let mut tags = Vec::new();
    if op.is_load() {
        tags.push(("reads memory", "Loads a value from memory."));
    }
    if op.is_store() {
        tags.push(("writes memory", "Stores a value to memory."));
    }
    if op.has_delay_slot() {
        tags.push((
            "delay slot",
            "With delay slots enabled (Settings), the instruction after this one always executes \
             before the branch or jump takes effect.",
        ));
    }
    if op.links() {
        tags.push((
            "links",
            "Saves the return address (PC + 4, or PC + 8 with delay slots) so that jr $ra can come back.",
        ));
    }
    if matches!(op, Op::Add | Op::Addi | Op::Sub) {
        tags.push((
            "traps on overflow",
            "Signed overflow raises an Overflow exception and the destination is not written. \
             The 'u' version (addu, addiu, subu) never traps.",
        ));
    }
    if op.category() == Category::Trap {
        tags.push(("may trap", "Raises a Trap exception when the condition is true."));
    }
    if matches!(
        op,
        Op::Mult
            | Op::Multu
            | Op::Div
            | Op::Divu
            | Op::Madd
            | Op::Maddu
            | Op::Msub
            | Op::Msubu
            | Op::Mfhi
            | Op::Mflo
            | Op::Mthi
            | Op::Mtlo
    ) {
        tags.push(("HI/LO", "Uses the special HI and LO registers that hold 64-bit products and division results."));
    }
    if op.category().is_fp() {
        tags.push(("FPU", "A coprocessor 1 (floating-point unit) instruction."));
    }
    if matches!(op, Op::Rotr | Op::Rotrv | Op::Seb | Op::Seh | Op::Wsbh | Op::Ext | Op::Ins) {
        tags.push(("MIPS32 Release 2", "Added in Release 2 of the MIPS32 architecture."));
    }
    tags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates() {
        assert_eq!(syntax_template(Op::Add), "add $rd, $rs, $rt");
        assert_eq!(syntax_template(Op::Sll), "sll $rd, $rt, sa");
        assert_eq!(syntax_template(Op::Lw), "lw $rt, offset($rs)");
        assert_eq!(syntax_template(Op::Eret), "eret");
        assert_eq!(syntax_template(Op::J), "j label");
        assert_eq!(syntax_template(Op::AddD), "add.d $fd, $fs, $ft");
        assert_eq!(syntax_template(Op::Mfc0), "mfc0 $rt, $rd");
    }

    #[test]
    fn short_forms() {
        let forms = syntax_forms(Op::Syscall);
        assert_eq!(forms[0].text, "syscall");
        assert_eq!(forms[1].text, "syscall code");
        let forms = syntax_forms(Op::Bc1t);
        assert_eq!(forms.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), ["bc1t cc, label", "bc1t label"]);
        assert_eq!(syntax_forms(Op::Jalr)[1].text, "jalr $rs");
        assert_eq!(syntax_forms(Op::Add).len(), 1);
    }

    #[test]
    fn every_op_has_operand_notes_matching_its_template() {
        for op in Op::all() {
            let template = syntax_template(op);
            for (operand, note) in operand_notes(op) {
                assert!(template.contains(operand), "{}: `{operand}` not in `{template}`", op.mnemonic());
                assert!(!note.is_empty());
            }
        }
        let fp = operand_notes(Op::AddD);
        assert!(fp.iter().all(|(_, n)| n.contains("must be even")));
        assert!(!operand_notes(Op::AddS).iter().any(|(_, n)| n.contains("must be even")));
        assert!(operand_notes(Op::Lw)[1].1.contains("multiple of 4"));
    }

    #[test]
    fn samples_decode_and_read_well() {
        for op in Op::all() {
            assert!(sample_instr(op).is_some(), "{} sample does not decode", op.mnemonic());
        }
        let s = |op| sample_assembly(&sample_instr(op).unwrap());
        assert_eq!(s(Op::Add), "add $t0, $t1, $t2");
        assert_eq!(s(Op::Lw), "lw $t2, 8($sp)");
        assert_eq!(s(Op::Addi), "addi $t2, $t1, 100");
        assert_eq!(s(Op::Mfc0), "mfc0 $t0, $12");
        assert_eq!(s(Op::Beq), "beq $t1, $t2, 0x00400010");
        assert_eq!(s(Op::J), "j 0x00400020");
        assert_eq!(s(Op::CEqD), "c.eq.d $f2, $f4");
        assert_eq!(grouped_bits(&sample_instr(Op::Add).unwrap()), "000000 01001 01010 01000 00000 100000");
    }

    #[test]
    fn add_encoding_template() {
        let t = encoding_template(Op::Add);
        let names: Vec<_> = t.iter().map(|f| f.name).collect();
        assert_eq!(names, ["op", "rs", "rt", "rd", "shamt", "funct"]);
        assert_eq!(t[0].fixed.as_deref(), Some("000000"));
        assert_eq!(t[0].meaning, "SPECIAL");
        assert_eq!(t[1].fixed, None);
        assert_eq!(t[1].meaning, "$rs");
        assert_eq!(t[4].fixed.as_deref(), Some("00000"));
        assert_eq!(t[4].meaning, "always 0");
        assert_eq!(t[5].fixed.as_deref(), Some("100000"));
        assert_eq!(t[5].meaning, "add");
    }

    #[test]
    fn fixed_and_operand_fields_follow_the_syntax() {
        // sll has rs fixed at 0 but shamt as an operand.
        let t = encoding_template(Op::Sll);
        assert_eq!(t[1].fixed.as_deref(), Some("00000"));
        assert_eq!(t[4].fixed, None);
        // rotr's rs field is the fixed "1 (rotate)" marker.
        let t = encoding_template(Op::Rotr);
        assert_eq!(t[1].fixed.as_deref(), Some("00001"));
        // REGIMM branches: rt is a fixed sub-opcode.
        let t = encoding_template(Op::Bgezal);
        assert_eq!(t[2].fixed.as_deref(), Some("10001"));
        assert!(t[3].meaning.contains("label offset"));
        // ext: every field except op/funct is an operand.
        let t = encoding_template(Op::Ext);
        assert_eq!(t.iter().filter(|f| f.fixed.is_none()).count(), 4);
        // Every template covers all 32 bits.
        for op in Op::all() {
            let total: u32 = encoding_template(op).iter().map(|f| f.width() as u32).sum();
            assert_eq!(total, 32, "{}", op.mnemonic());
        }
    }

    #[test]
    fn operand_bits_of_known_formats() {
        assert_eq!(operand_bits(Op::Add), 0x03FF_F800);
        assert_eq!(operand_bits(Op::Addi), 0x03FF_FFFF);
        assert_eq!(operand_bits(Op::J), 0x03FF_FFFF);
        assert_eq!(operand_bits(Op::Eret), 0);
        assert_eq!(operand_bits(Op::Syscall), 0x03FF_FFC0);
    }

    #[test]
    fn operations_read_naturally() {
        assert_eq!(readable_operation("{rd} = {rs} + {rt}"), "$rd = $rs + $rt");
        assert_eq!(readable_operation("{ft} = MEM[{rs} + {imm}]; x = {label}"), "$ft = MEM[$rs + imm]\nx = label");
        assert_eq!(readable_operation("HI = {rs} % {rt}"), "HI = $rs % $rt");
    }

    #[test]
    fn tags() {
        assert!(behaviour_tags(Op::Jal).iter().any(|t| t.0 == "links"));
        assert!(behaviour_tags(Op::Add).iter().any(|t| t.0 == "traps on overflow"));
        assert!(behaviour_tags(Op::Addu).is_empty());
        assert!(behaviour_tags(Op::Lw).iter().any(|t| t.0 == "reads memory"));
    }
}
