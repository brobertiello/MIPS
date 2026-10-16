//! Binary encoding and decoding of MIPS32 instructions.

use super::registers::{cp0_name, fpr_name, gpr_name};
use super::{Instr, Op, Syntax};

/// Semantic operand values used to build an instruction word with [`encode`].
///
/// Only the fields relevant to the operation are used; the rest are ignored.
/// Every value is masked to its field width.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fields {
    pub rs: u32,
    pub rt: u32,
    pub rd: u32,
    /// Shift amount.
    pub sa: u32,
    /// 16-bit immediate / offset / branch displacement (low 16 bits used).
    pub imm: u32,
    /// 26-bit jump target *word index* (`address >> 2`, low 26 bits used).
    pub target: u32,
    /// 20-bit `syscall` / `break` code.
    pub code: u32,
    pub fs: u32,
    pub ft: u32,
    pub fd: u32,
    /// FP condition code 0..=7.
    pub cc: u32,
    /// `ext` / `ins` bit position.
    pub pos: u32,
    /// `ext` / `ins` field size in bits (1..=32).
    pub size: u32,
}

const FMT_S: u32 = 0x10;
const FMT_D: u32 = 0x11;
const FMT_W: u32 = 0x14;

/// Encode an instruction from its operation and operand fields.
pub fn encode(op: Op, f: &Fields) -> u32 {
    use Op::*;
    let rs = f.rs & 31;
    let rt = f.rt & 31;
    let rd = f.rd & 31;
    let sa = f.sa & 31;
    let imm = f.imm & 0xFFFF;
    let fs = f.fs & 31;
    let ft = f.ft & 31;
    let fd = f.fd & 31;
    let cc = f.cc & 7;

    let special =
        |rs: u32, rt: u32, rd: u32, sa: u32, funct: u32| (rs << 21) | (rt << 16) | (rd << 11) | (sa << 6) | funct;
    let special2 = |rs: u32, rt: u32, rd: u32, funct: u32| (0x1C << 26) | (rs << 21) | (rt << 16) | (rd << 11) | funct;
    let special3 = |rs: u32, rt: u32, rd: u32, sa: u32, funct: u32| {
        (0x1F << 26) | (rs << 21) | (rt << 16) | (rd << 11) | (sa << 6) | funct
    };
    let itype = |opc: u32, rs: u32, rt: u32| (opc << 26) | (rs << 21) | (rt << 16) | imm;
    let regimm = |sub: u32| (0x01 << 26) | (rs << 21) | (sub << 16) | imm;
    let cop1 = |fmt: u32, ft: u32, fs: u32, fd: u32, funct: u32| {
        (0x11 << 26) | (fmt << 21) | (ft << 16) | (fs << 11) | (fd << 6) | funct
    };

    match op {
        // SPECIAL
        Sll => special(0, rt, rd, sa, 0x00),
        Srl => special(0, rt, rd, sa, 0x02),
        Rotr => special(1, rt, rd, sa, 0x02),
        Sra => special(0, rt, rd, sa, 0x03),
        Sllv => special(rs, rt, rd, 0, 0x04),
        Srlv => special(rs, rt, rd, 0, 0x06),
        Rotrv => special(rs, rt, rd, 1, 0x06),
        Srav => special(rs, rt, rd, 0, 0x07),
        Jr => special(rs, 0, 0, 0, 0x08),
        Jalr => special(rs, 0, rd, 0, 0x09),
        Movz => special(rs, rt, rd, 0, 0x0A),
        Movn => special(rs, rt, rd, 0, 0x0B),
        Movf => special(rs, cc << 2, rd, 0, 0x01),
        Movt => special(rs, (cc << 2) | 1, rd, 0, 0x01),
        Syscall => ((f.code & 0xFFFFF) << 6) | 0x0C,
        Break => ((f.code & 0xFFFFF) << 6) | 0x0D,
        Mfhi => special(0, 0, rd, 0, 0x10),
        Mthi => special(rs, 0, 0, 0, 0x11),
        Mflo => special(0, 0, rd, 0, 0x12),
        Mtlo => special(rs, 0, 0, 0, 0x13),
        Mult => special(rs, rt, 0, 0, 0x18),
        Multu => special(rs, rt, 0, 0, 0x19),
        Div => special(rs, rt, 0, 0, 0x1A),
        Divu => special(rs, rt, 0, 0, 0x1B),
        Add => special(rs, rt, rd, 0, 0x20),
        Addu => special(rs, rt, rd, 0, 0x21),
        Sub => special(rs, rt, rd, 0, 0x22),
        Subu => special(rs, rt, rd, 0, 0x23),
        And => special(rs, rt, rd, 0, 0x24),
        Or => special(rs, rt, rd, 0, 0x25),
        Xor => special(rs, rt, rd, 0, 0x26),
        Nor => special(rs, rt, rd, 0, 0x27),
        Slt => special(rs, rt, rd, 0, 0x2A),
        Sltu => special(rs, rt, rd, 0, 0x2B),
        Tge => special(rs, rt, 0, 0, 0x30),
        Tgeu => special(rs, rt, 0, 0, 0x31),
        Tlt => special(rs, rt, 0, 0, 0x32),
        Tltu => special(rs, rt, 0, 0, 0x33),
        Teq => special(rs, rt, 0, 0, 0x34),
        Tne => special(rs, rt, 0, 0, 0x36),

        // SPECIAL2
        Madd => special2(rs, rt, 0, 0x00),
        Maddu => special2(rs, rt, 0, 0x01),
        Mul => special2(rs, rt, rd, 0x02),
        Msub => special2(rs, rt, 0, 0x04),
        Msubu => special2(rs, rt, 0, 0x05),
        // MIPS32 requires rt == rd for clz/clo.
        Clz => special2(rs, rd, rd, 0x20),
        Clo => special2(rs, rd, rd, 0x21),

        // SPECIAL3
        Ext => special3(rs, rt, f.size.wrapping_sub(1) & 31, f.pos & 31, 0x00),
        Ins => special3(rs, rt, (f.pos + f.size).wrapping_sub(1) & 31, f.pos & 31, 0x04),
        Wsbh => special3(0, rt, rd, 0x02, 0x20),
        Seb => special3(0, rt, rd, 0x10, 0x20),
        Seh => special3(0, rt, rd, 0x18, 0x20),

        // REGIMM
        Bltz => regimm(0x00),
        Bgez => regimm(0x01),
        Tgei => regimm(0x08),
        Tgeiu => regimm(0x09),
        Tlti => regimm(0x0A),
        Tltiu => regimm(0x0B),
        Teqi => regimm(0x0C),
        Tnei => regimm(0x0E),
        Bltzal => regimm(0x10),
        Bgezal => regimm(0x11),

        // J-type
        J => (0x02 << 26) | (f.target & 0x03FF_FFFF),
        Jal => (0x03 << 26) | (f.target & 0x03FF_FFFF),

        // I-type
        Beq => itype(0x04, rs, rt),
        Bne => itype(0x05, rs, rt),
        Blez => itype(0x06, rs, 0),
        Bgtz => itype(0x07, rs, 0),
        Addi => itype(0x08, rs, rt),
        Addiu => itype(0x09, rs, rt),
        Slti => itype(0x0A, rs, rt),
        Sltiu => itype(0x0B, rs, rt),
        Andi => itype(0x0C, rs, rt),
        Ori => itype(0x0D, rs, rt),
        Xori => itype(0x0E, rs, rt),
        Lui => itype(0x0F, 0, rt),
        Lb => itype(0x20, rs, rt),
        Lh => itype(0x21, rs, rt),
        Lwl => itype(0x22, rs, rt),
        Lw => itype(0x23, rs, rt),
        Lbu => itype(0x24, rs, rt),
        Lhu => itype(0x25, rs, rt),
        Lwr => itype(0x26, rs, rt),
        Sb => itype(0x28, rs, rt),
        Sh => itype(0x29, rs, rt),
        Swl => itype(0x2A, rs, rt),
        Sw => itype(0x2B, rs, rt),
        Swr => itype(0x2E, rs, rt),
        Ll => itype(0x30, rs, rt),
        Lwc1 => itype(0x31, rs, ft),
        Ldc1 => itype(0x35, rs, ft),
        Sc => itype(0x38, rs, rt),
        Swc1 => itype(0x39, rs, ft),
        Sdc1 => itype(0x3D, rs, ft),

        // COP0
        Mfc0 => (0x10 << 26) | (rt << 16) | (rd << 11),
        Mtc0 => (0x10 << 26) | (0x04 << 21) | (rt << 16) | (rd << 11),
        Eret => 0x4200_0018,

        // COP1 moves and branches
        Mfc1 => (0x11 << 26) | (rt << 16) | (fs << 11),
        Mtc1 => (0x11 << 26) | (0x04 << 21) | (rt << 16) | (fs << 11),
        Bc1f => (0x11 << 26) | (0x08 << 21) | (cc << 18) | imm,
        Bc1t => (0x11 << 26) | (0x08 << 21) | (cc << 18) | (1 << 16) | imm,

        // COP1 arithmetic
        AddS => cop1(FMT_S, ft, fs, fd, 0x00),
        AddD => cop1(FMT_D, ft, fs, fd, 0x00),
        SubS => cop1(FMT_S, ft, fs, fd, 0x01),
        SubD => cop1(FMT_D, ft, fs, fd, 0x01),
        MulS => cop1(FMT_S, ft, fs, fd, 0x02),
        MulD => cop1(FMT_D, ft, fs, fd, 0x02),
        DivS => cop1(FMT_S, ft, fs, fd, 0x03),
        DivD => cop1(FMT_D, ft, fs, fd, 0x03),
        SqrtS => cop1(FMT_S, 0, fs, fd, 0x04),
        SqrtD => cop1(FMT_D, 0, fs, fd, 0x04),
        AbsS => cop1(FMT_S, 0, fs, fd, 0x05),
        AbsD => cop1(FMT_D, 0, fs, fd, 0x05),
        MovS => cop1(FMT_S, 0, fs, fd, 0x06),
        MovD => cop1(FMT_D, 0, fs, fd, 0x06),
        NegS => cop1(FMT_S, 0, fs, fd, 0x07),
        NegD => cop1(FMT_D, 0, fs, fd, 0x07),
        RoundWS => cop1(FMT_S, 0, fs, fd, 0x0C),
        RoundWD => cop1(FMT_D, 0, fs, fd, 0x0C),
        TruncWS => cop1(FMT_S, 0, fs, fd, 0x0D),
        TruncWD => cop1(FMT_D, 0, fs, fd, 0x0D),
        CeilWS => cop1(FMT_S, 0, fs, fd, 0x0E),
        CeilWD => cop1(FMT_D, 0, fs, fd, 0x0E),
        FloorWS => cop1(FMT_S, 0, fs, fd, 0x0F),
        FloorWD => cop1(FMT_D, 0, fs, fd, 0x0F),
        MovfS => cop1(FMT_S, cc << 2, fs, fd, 0x11),
        MovfD => cop1(FMT_D, cc << 2, fs, fd, 0x11),
        MovtS => cop1(FMT_S, (cc << 2) | 1, fs, fd, 0x11),
        MovtD => cop1(FMT_D, (cc << 2) | 1, fs, fd, 0x11),
        MovzS => cop1(FMT_S, rt, fs, fd, 0x12),
        MovzD => cop1(FMT_D, rt, fs, fd, 0x12),
        MovnS => cop1(FMT_S, rt, fs, fd, 0x13),
        MovnD => cop1(FMT_D, rt, fs, fd, 0x13),
        CvtSD => cop1(FMT_D, 0, fs, fd, 0x20),
        CvtSW => cop1(FMT_W, 0, fs, fd, 0x20),
        CvtDS => cop1(FMT_S, 0, fs, fd, 0x21),
        CvtDW => cop1(FMT_W, 0, fs, fd, 0x21),
        CvtWS => cop1(FMT_S, 0, fs, fd, 0x24),
        CvtWD => cop1(FMT_D, 0, fs, fd, 0x24),
        // c.cond.fmt: cc in bits 10..8 (fd field = cc << 2), funct = 0x30 | cond.
        CEqS => cop1(FMT_S, ft, fs, cc << 2, 0x32),
        CEqD => cop1(FMT_D, ft, fs, cc << 2, 0x32),
        CLtS => cop1(FMT_S, ft, fs, cc << 2, 0x3C),
        CLtD => cop1(FMT_D, ft, fs, cc << 2, 0x3C),
        CLeS => cop1(FMT_S, ft, fs, cc << 2, 0x3E),
        CLeD => cop1(FMT_D, ft, fs, cc << 2, 0x3E),
    }
}

/// Decode a 32-bit word. Returns `None` for words that are not a supported
/// instruction (the CPU raises a Reserved Instruction exception for those).
pub fn decode(word: u32) -> Option<Instr> {
    use Op::*;
    let opcode = word >> 26;
    let rs = (word >> 21) & 31;
    let rt = (word >> 16) & 31;
    let sa = (word >> 6) & 31;
    let funct = word & 63;
    let tf = (word >> 16) & 1 == 1;
    // Bit 17 is `nd` in BC1 (branch-likely, not supported) and must be zero
    // in MOVCI/MOVCF (movf/movt): words with it set are Reserved Instructions.
    let bit17 = (word >> 17) & 1 == 1;

    let op = match opcode {
        0x00 => match funct {
            0x00 => Sll,
            0x01 if bit17 => return None,
            0x01 => {
                if tf {
                    Movt
                } else {
                    Movf
                }
            }
            0x02 => match rs {
                0 => Srl,
                1 => Rotr,
                _ => return None,
            },
            0x03 => Sra,
            0x04 => Sllv,
            0x06 => match sa {
                0 => Srlv,
                1 => Rotrv,
                _ => return None,
            },
            0x07 => Srav,
            0x08 => Jr,
            0x09 => Jalr,
            0x0A => Movz,
            0x0B => Movn,
            0x0C => Syscall,
            0x0D => Break,
            0x10 => Mfhi,
            0x11 => Mthi,
            0x12 => Mflo,
            0x13 => Mtlo,
            0x18 => Mult,
            0x19 => Multu,
            0x1A => Div,
            0x1B => Divu,
            0x20 => Add,
            0x21 => Addu,
            0x22 => Sub,
            0x23 => Subu,
            0x24 => And,
            0x25 => Or,
            0x26 => Xor,
            0x27 => Nor,
            0x2A => Slt,
            0x2B => Sltu,
            0x30 => Tge,
            0x31 => Tgeu,
            0x32 => Tlt,
            0x33 => Tltu,
            0x34 => Teq,
            0x36 => Tne,
            _ => return None,
        },
        0x01 => match rt {
            0x00 => Bltz,
            0x01 => Bgez,
            0x08 => Tgei,
            0x09 => Tgeiu,
            0x0A => Tlti,
            0x0B => Tltiu,
            0x0C => Teqi,
            0x0E => Tnei,
            0x10 => Bltzal,
            0x11 => Bgezal,
            _ => return None,
        },
        0x02 => J,
        0x03 => Jal,
        0x04 => Beq,
        0x05 => Bne,
        0x06 => Blez,
        0x07 => Bgtz,
        0x08 => Addi,
        0x09 => Addiu,
        0x0A => Slti,
        0x0B => Sltiu,
        0x0C => Andi,
        0x0D => Ori,
        0x0E => Xori,
        0x0F => Lui,
        0x10 => {
            if word & (1 << 25) != 0 {
                if funct == 0x18 {
                    Eret
                } else {
                    return None;
                }
            } else {
                match rs {
                    0x00 => Mfc0,
                    0x04 => Mtc0,
                    _ => return None,
                }
            }
        }
        0x11 => match rs {
            0x00 => Mfc1,
            0x04 => Mtc1,
            0x08 if bit17 => return None,
            0x08 => {
                if tf {
                    Bc1t
                } else {
                    Bc1f
                }
            }
            FMT_S | FMT_D => {
                let d = rs == FMT_D;
                let pick = |s: Op, dd: Op| if d { dd } else { s };
                match funct {
                    0x00 => pick(AddS, AddD),
                    0x01 => pick(SubS, SubD),
                    0x02 => pick(MulS, MulD),
                    0x03 => pick(DivS, DivD),
                    0x04 => pick(SqrtS, SqrtD),
                    0x05 => pick(AbsS, AbsD),
                    0x06 => pick(MovS, MovD),
                    0x07 => pick(NegS, NegD),
                    0x0C => pick(RoundWS, RoundWD),
                    0x0D => pick(TruncWS, TruncWD),
                    0x0E => pick(CeilWS, CeilWD),
                    0x0F => pick(FloorWS, FloorWD),
                    0x11 if bit17 => return None,
                    0x11 => {
                        if tf {
                            pick(MovtS, MovtD)
                        } else {
                            pick(MovfS, MovfD)
                        }
                    }
                    0x12 => pick(MovzS, MovzD),
                    0x13 => pick(MovnS, MovnD),
                    0x20 if d => CvtSD,
                    0x21 if !d => CvtDS,
                    0x24 => pick(CvtWS, CvtWD),
                    0x32 => pick(CEqS, CEqD),
                    0x3C => pick(CLtS, CLtD),
                    0x3E => pick(CLeS, CLeD),
                    _ => return None,
                }
            }
            FMT_W => match funct {
                0x20 => CvtSW,
                0x21 => CvtDW,
                _ => return None,
            },
            _ => return None,
        },
        0x1C => match funct {
            0x00 => Madd,
            0x01 => Maddu,
            0x02 => Mul,
            0x04 => Msub,
            0x05 => Msubu,
            0x20 => Clz,
            0x21 => Clo,
            _ => return None,
        },
        0x1F => match funct {
            0x00 => Ext,
            0x04 => Ins,
            0x20 => match sa {
                0x02 => Wsbh,
                0x10 => Seb,
                0x18 => Seh,
                _ => return None,
            },
            _ => return None,
        },
        0x20 => Lb,
        0x21 => Lh,
        0x22 => Lwl,
        0x23 => Lw,
        0x24 => Lbu,
        0x25 => Lhu,
        0x26 => Lwr,
        0x28 => Sb,
        0x29 => Sh,
        0x2A => Swl,
        0x2B => Sw,
        0x2E => Swr,
        0x30 => Ll,
        0x31 => Lwc1,
        0x35 => Ldc1,
        0x38 => Sc,
        0x39 => Swc1,
        0x3D => Sdc1,
        _ => return None,
    };
    Some(Instr { op, word })
}

/// One bit-field of an instruction word, for the "machine code" breakdown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldSpan {
    /// Field name as taught: `op`, `rs`, `rt`, `rd`, `shamt`, `funct`, `imm`, ...
    pub name: &'static str,
    /// Highest bit (inclusive), 31..=0.
    pub hi: u8,
    /// Lowest bit (inclusive).
    pub lo: u8,
    /// Field value.
    pub value: u32,
    /// Human-readable meaning, e.g. `$t1`, `add`, `-4`.
    pub meaning: String,
}

impl FieldSpan {
    pub fn width(&self) -> u8 {
        self.hi - self.lo + 1
    }

    /// The field's bits as a zero-padded binary string.
    pub fn bits(&self) -> String {
        format!("{:0width$b}", self.value, width = self.width() as usize)
    }
}

/// Break an instruction word into its named bit fields (most significant first).
pub fn field_layout(instr: &Instr) -> Vec<FieldSpan> {
    let w = instr.word;
    let bits = |hi: u8, lo: u8| (w >> lo) & ((1u64 << (hi - lo + 1)) - 1) as u32;
    let span =
        |name: &'static str, hi: u8, lo: u8, meaning: String| FieldSpan { name, hi, lo, value: bits(hi, lo), meaning };
    let gpr = |i: u32| format!("${}", gpr_name(i as usize));
    let fpr = |i: u32| format!("${}", fpr_name(i as usize));
    let mn = instr.op.mnemonic().to_string();
    let simm = |v: u32| format!("{}", v as u16 as i16);
    let opcode = instr.opcode();
    let op_meaning = match opcode {
        0x00 => "SPECIAL".to_string(),
        0x01 => "REGIMM".to_string(),
        0x10 => "COP0".to_string(),
        0x11 => "COP1".to_string(),
        0x1C => "SPECIAL2".to_string(),
        0x1F => "SPECIAL3".to_string(),
        _ => mn.clone(),
    };
    let op_field = span("op", 31, 26, op_meaning);
    let fmt_name = |v: u32| match v {
        FMT_S => "S (single)".to_string(),
        FMT_D => "D (double)".to_string(),
        FMT_W => "W (word)".to_string(),
        0x08 => "BC (branch)".to_string(),
        0x00 => "MF (move from)".to_string(),
        0x04 => "MT (move to)".to_string(),
        _ => String::new(),
    };

    match instr.op.syntax() {
        Syntax::Code => vec![op_field, span("code", 25, 6, format!("{}", instr.code())), span("funct", 5, 0, mn)],
        Syntax::Label => {
            vec![op_field, span("target", 25, 0, format!("0x{:08x} >> 2 (low 28 bits)", instr.target() << 2))]
        }
        Syntax::RtImm | Syntax::RtRsImm | Syntax::RsImm | Syntax::RtMem | Syntax::RsRtLabel | Syntax::RsLabel => {
            let imm_meaning = match instr.op.info().imm {
                super::ImmKind::Unsigned => format!("{} (0x{:04x})", instr.zimm(), instr.zimm()),
                _ => match instr.op.syntax() {
                    Syntax::RsRtLabel | Syntax::RsLabel => {
                        format!("{} instructions from PC+4", instr.simm())
                    }
                    _ => simm(w & 0xFFFF),
                },
            };
            let rt_meaning = if opcode == 0x01 {
                mn.clone()
            } else if matches!(instr.op.syntax(), Syntax::RsLabel) {
                "0".to_string()
            } else {
                gpr(bits(20, 16))
            };
            vec![
                op_field,
                span("rs", 25, 21, gpr(bits(25, 21))),
                span("rt", 20, 16, rt_meaning),
                span("imm", 15, 0, imm_meaning),
            ]
        }
        Syntax::FtMem => vec![
            op_field,
            span("base", 25, 21, gpr(bits(25, 21))),
            span("ft", 20, 16, fpr(bits(20, 16))),
            span("offset", 15, 0, simm(w & 0xFFFF)),
        ],
        Syntax::None => vec![
            op_field,
            span("co", 25, 25, "1 (coprocessor operation)".into()),
            span("zero", 24, 6, String::new()),
            span("funct", 5, 0, mn),
        ],
        Syntax::RtCp0 => vec![
            op_field,
            span("sub", 25, 21, fmt_name(bits(25, 21))),
            span("rt", 20, 16, gpr(bits(20, 16))),
            span("rd", 15, 11, format!("${} {}", bits(15, 11), cp0_name(bits(15, 11) as usize))),
            span("zero", 10, 0, String::new()),
        ],
        Syntax::RtFs => vec![
            op_field,
            span("sub", 25, 21, fmt_name(bits(25, 21))),
            span("rt", 20, 16, gpr(bits(20, 16))),
            span("fs", 15, 11, fpr(bits(15, 11))),
            span("zero", 10, 0, String::new()),
        ],
        Syntax::CcLabel => vec![
            op_field,
            span("fmt", 25, 21, fmt_name(bits(25, 21))),
            span("cc", 20, 18, format!("{}", bits(20, 18))),
            span("nd", 17, 17, String::new()),
            span("tf", 16, 16, if bits(16, 16) == 1 { "true".into() } else { "false".into() }),
            span("offset", 15, 0, format!("{} instructions from PC+4", instr.simm())),
        ],
        Syntax::FdFsFt | Syntax::FdFs => {
            let ft_meaning = if instr.op.syntax() == Syntax::FdFsFt { fpr(bits(20, 16)) } else { String::new() };
            vec![
                op_field,
                span("fmt", 25, 21, fmt_name(bits(25, 21))),
                span("ft", 20, 16, ft_meaning),
                span("fs", 15, 11, fpr(bits(15, 11))),
                span("fd", 10, 6, fpr(bits(10, 6))),
                span("funct", 5, 0, mn),
            ]
        }
        Syntax::FdFsRt => vec![
            op_field,
            span("fmt", 25, 21, fmt_name(bits(25, 21))),
            span("rt", 20, 16, gpr(bits(20, 16))),
            span("fs", 15, 11, fpr(bits(15, 11))),
            span("fd", 10, 6, fpr(bits(10, 6))),
            span("funct", 5, 0, mn),
        ],
        Syntax::FdFsCc => vec![
            op_field,
            span("fmt", 25, 21, fmt_name(bits(25, 21))),
            span("cc", 20, 18, format!("{}", bits(20, 18))),
            span("0", 17, 17, String::new()),
            span("tf", 16, 16, if bits(16, 16) == 1 { "true".into() } else { "false".into() }),
            span("fs", 15, 11, fpr(bits(15, 11))),
            span("fd", 10, 6, fpr(bits(10, 6))),
            span("funct", 5, 0, mn),
        ],
        Syntax::CcFsFt => vec![
            op_field,
            span("fmt", 25, 21, fmt_name(bits(25, 21))),
            span("ft", 20, 16, fpr(bits(20, 16))),
            span("fs", 15, 11, fpr(bits(15, 11))),
            span("cc", 10, 8, format!("{}", bits(10, 8))),
            span("0", 7, 6, String::new()),
            span("cond", 5, 0, mn),
        ],
        Syntax::RdRsCc => vec![
            op_field,
            span("rs", 25, 21, gpr(bits(25, 21))),
            span("cc", 20, 18, format!("{}", bits(20, 18))),
            span("0", 17, 17, String::new()),
            span("tf", 16, 16, if bits(16, 16) == 1 { "true".into() } else { "false".into() }),
            span("rd", 15, 11, gpr(bits(15, 11))),
            span("shamt", 10, 6, String::new()),
            span("funct", 5, 0, "MOVCI".into()),
        ],
        Syntax::RtRsPosSize => {
            let (hi_name, hi_meaning) = if instr.op == Op::Ext {
                ("msbd", format!("size-1 = {}", bits(15, 11)))
            } else {
                ("msb", format!("pos+size-1 = {}", bits(15, 11)))
            };
            vec![
                op_field,
                span("rs", 25, 21, gpr(bits(25, 21))),
                span("rt", 20, 16, gpr(bits(20, 16))),
                span(hi_name, 15, 11, hi_meaning),
                span("lsb", 10, 6, format!("pos = {}", bits(10, 6))),
                span("funct", 5, 0, mn),
            ]
        }
        Syntax::RdRt if opcode == 0x1F => vec![
            op_field,
            span("rs", 25, 21, String::new()),
            span("rt", 20, 16, gpr(bits(20, 16))),
            span("rd", 15, 11, gpr(bits(15, 11))),
            span("op2", 10, 6, mn),
            span("funct", 5, 0, "BSHFL".into()),
        ],
        // Plain R-type.
        _ => {
            let rs_meaning = match instr.op {
                Op::Rotr => "1 (rotate)".to_string(),
                _ => gpr(bits(25, 21)),
            };
            let sa_meaning = match instr.op {
                Op::Rotrv => "1 (rotate)".to_string(),
                _ => format!("{}", bits(10, 6)),
            };
            vec![
                op_field,
                span("rs", 25, 21, rs_meaning),
                span("rt", 20, 16, gpr(bits(20, 16))),
                span("rd", 15, 11, gpr(bits(15, 11))),
                span("shamt", 10, 6, sa_meaning),
                span("funct", 5, 0, mn),
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isa::{OPS, Syntax};

    /// Build plausible operand fields for an op so that round-tripping works.
    fn sample_fields(op: Op) -> Fields {
        let mut f = Fields {
            rs: 9,
            rt: 10,
            rd: 8,
            sa: 3,
            imm: 0xFFFC,
            target: 0x0010_0004,
            code: 0,
            fs: 2,
            ft: 4,
            fd: 6,
            cc: 3,
            pos: 4,
            size: 8,
        };
        match op.syntax() {
            Syntax::Code => f.code = 7,
            Syntax::RsLabel => f.rt = 0,
            _ => {}
        }
        f
    }

    #[test]
    fn every_op_round_trips() {
        for info in OPS {
            let f = sample_fields(info.op);
            let word = encode(info.op, &f);
            let instr = decode(word).unwrap_or_else(|| panic!("{} did not decode (0x{word:08x})", info.mnemonic));
            assert_eq!(instr.op, info.op, "{} decoded as {:?} (0x{word:08x})", info.mnemonic, instr.op);
            let layout = field_layout(&instr);
            let total: u32 = layout.iter().map(|s| s.width() as u32).sum();
            assert_eq!(total, 32, "{} field layout does not cover 32 bits", info.mnemonic);
        }
    }

    #[test]
    fn known_encodings() {
        // add $t0, $t1, $t2
        let f = Fields { rd: 8, rs: 9, rt: 10, ..Default::default() };
        assert_eq!(encode(Op::Add, &f), 0x012A_4020);
        // addi $t0, $zero, 5
        let f = Fields { rt: 8, rs: 0, imm: 5, ..Default::default() };
        assert_eq!(encode(Op::Addi, &f), 0x2008_0005);
        // lw $t0, 4($sp)
        let f = Fields { rt: 8, rs: 29, imm: 4, ..Default::default() };
        assert_eq!(encode(Op::Lw, &f), 0x8FA8_0004);
        // syscall
        assert_eq!(encode(Op::Syscall, &Fields::default()), 0x0000_000C);
        // jal 0x00400000
        let f = Fields { target: 0x0040_0000 >> 2, ..Default::default() };
        assert_eq!(encode(Op::Jal, &f), 0x0C10_0000);
        // add.s $f0, $f1, $f2
        let f = Fields { fd: 0, fs: 1, ft: 2, ..Default::default() };
        assert_eq!(encode(Op::AddS, &f), 0x4602_0800);
        // c.eq.d $f2, $f4 (cc 0)
        let f = Fields { fs: 2, ft: 4, ..Default::default() };
        assert_eq!(encode(Op::CEqD, &f), 0x4624_1032);
        // mfc0 $k0, $13
        let f = Fields { rt: 26, rd: 13, ..Default::default() };
        assert_eq!(encode(Op::Mfc0, &f), 0x401A_6800);
        assert_eq!(decode(0x4200_0018).map(|i| i.op), Some(Op::Eret));
        // nop
        assert_eq!(decode(0).map(|i| i.op), Some(Op::Sll));
    }

    #[test]
    fn must_be_zero_bit_17_is_checked() {
        // bc1tl / bc1fl (nd = 1): branch-likely, not supported.
        assert_eq!(decode(0x4503_0002), None);
        assert_eq!(decode(0x4502_0002), None);
        assert_eq!(decode(0x4501_0002).map(|i| i.op), Some(Op::Bc1t));
        assert_eq!(decode(0x4500_0002).map(|i| i.op), Some(Op::Bc1f));
        // movf/movt (SPECIAL funct 1) with bit 17 set.
        assert_eq!(decode(0x0122_5001), None);
        assert_eq!(decode(0x0123_5001), None);
        assert_eq!(decode(0x0120_5001).map(|i| i.op), Some(Op::Movf));
        assert_eq!(decode(0x0121_5001).map(|i| i.op), Some(Op::Movt));
        // movf.fmt/movt.fmt (COP1 funct 0x11) with bit 17 set.
        for op in [Op::MovfS, Op::MovtS, Op::MovfD, Op::MovtD] {
            let word = encode(op, &Fields { fd: 2, fs: 4, cc: 5, ..Default::default() });
            assert_eq!(decode(word).map(|i| i.op), Some(op));
            assert_eq!(decode(word | 1 << 17), None, "{op:?} with bit 17 set");
        }
    }

    #[test]
    fn ext_ins_fields() {
        let f = Fields { rt: 8, rs: 9, pos: 4, size: 8, ..Default::default() };
        let e = decode(encode(Op::Ext, &f)).unwrap();
        assert_eq!((e.pos(), e.size()), (4, 8));
        let i = decode(encode(Op::Ins, &f)).unwrap();
        assert_eq!((i.pos(), i.size()), (4, 8));
    }
}
