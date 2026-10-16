//! The MIPS32 instruction set.
//!
//! [`OPS`] is the single source of truth for every *real* (hardware)
//! instruction the simulator understands. The assembler uses it to parse and
//! encode, the CPU uses [`decode`] to execute, the GUI uses [`disassemble`] and
//! [`field_layout`] to show instructions in machine and readable form, and the
//! reference panel lists it. Pseudo-instructions are not in this table; they
//! live in the assembler and expand into these real instructions.

mod codec;
mod disasm;
pub mod registers;
pub mod usage;

pub use codec::{FieldSpan, Fields, decode, encode, field_layout};
pub use disasm::{DisasmOptions, disassemble};

/// Operand syntax of a real instruction as written in assembly source.
///
/// The names list operands in source order. `Mem` means `offset(base)` where
/// the base register lives in the `rs` field. `Label` operands are branch or
/// jump targets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Syntax {
    /// No operands: `eret`.
    None,
    /// Optional 20-bit code: `syscall`, `break`, `break 5`.
    Code,
    /// `add $rd, $rs, $rt`
    RdRsRt,
    /// `sllv $rd, $rt, $rs`
    RdRtRs,
    /// `sll $rd, $rt, sa`
    RdRtSa,
    /// `mult $rs, $rt`, `teq $rs, $rt`
    RsRt,
    /// `jr $rs`, `mthi $rs`
    Rs,
    /// `mfhi $rd`
    Rd,
    /// `jalr $rd, $rs`, `clz $rd, $rs`
    RdRs,
    /// `seb $rd, $rt`
    RdRt,
    /// `movf $rd, $rs, cc`
    RdRsCc,
    /// `addi $rt, $rs, imm`
    RtRsImm,
    /// `lui $rt, imm`
    RtImm,
    /// `teqi $rs, imm`
    RsImm,
    /// `lw $rt, offset($rs)`
    RtMem,
    /// `beq $rs, $rt, label`
    RsRtLabel,
    /// `bgez $rs, label`
    RsLabel,
    /// `j label` (26-bit pseudo-direct target)
    Label,
    /// `ext $rt, $rs, pos, size`
    RtRsPosSize,
    /// `mfc0 $rt, $rd` where `$rd` names a coprocessor-0 register (`$12`).
    RtCp0,
    /// `mfc1 $rt, $fs`
    RtFs,
    /// `lwc1 $ft, offset($rs)`
    FtMem,
    /// `bc1t cc, label`
    CcLabel,
    /// `add.s $fd, $fs, $ft`
    FdFsFt,
    /// `abs.s $fd, $fs`
    FdFs,
    /// `movf.s $fd, $fs, cc`
    FdFsCc,
    /// `movz.s $fd, $fs, $rt`
    FdFsRt,
    /// `c.eq.s cc, $fs, $ft`
    CcFsFt,
}

/// Broad grouping used by the reference panel, statistics and colouring.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    Arithmetic,
    MulDiv,
    Logical,
    Shift,
    Compare,
    CondMove,
    BitManip,
    Branch,
    Jump,
    Load,
    Store,
    Trap,
    System,
    FpArith,
    FpConvert,
    FpCompare,
    FpBranch,
    FpMove,
    FpLoadStore,
}

impl Category {
    pub const ALL: [Category; 19] = [
        Category::Arithmetic,
        Category::MulDiv,
        Category::Logical,
        Category::Shift,
        Category::Compare,
        Category::CondMove,
        Category::BitManip,
        Category::Branch,
        Category::Jump,
        Category::Load,
        Category::Store,
        Category::Trap,
        Category::System,
        Category::FpArith,
        Category::FpConvert,
        Category::FpCompare,
        Category::FpBranch,
        Category::FpMove,
        Category::FpLoadStore,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Arithmetic => "Arithmetic",
            Category::MulDiv => "Multiply / Divide",
            Category::Logical => "Logical",
            Category::Shift => "Shift / Rotate",
            Category::Compare => "Comparison",
            Category::CondMove => "Conditional Move",
            Category::BitManip => "Bit Manipulation",
            Category::Branch => "Branch",
            Category::Jump => "Jump",
            Category::Load => "Load",
            Category::Store => "Store",
            Category::Trap => "Trap",
            Category::System => "System / Coprocessor 0",
            Category::FpArith => "Floating-Point Arithmetic",
            Category::FpConvert => "Floating-Point Conversion",
            Category::FpCompare => "Floating-Point Compare",
            Category::FpBranch => "Floating-Point Branch",
            Category::FpMove => "Floating-Point Move",
            Category::FpLoadStore => "Floating-Point Load / Store",
        }
    }

    pub fn is_fp(self) -> bool {
        matches!(
            self,
            Category::FpArith
                | Category::FpConvert
                | Category::FpCompare
                | Category::FpBranch
                | Category::FpMove
                | Category::FpLoadStore
        )
    }
}

/// How a 16-bit immediate field is interpreted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ImmKind {
    /// No immediate field.
    None,
    /// Sign-extended (arithmetic immediates, offsets, branch displacements).
    Signed,
    /// Zero-extended (`andi`, `ori`, `xori`, `lui`).
    Unsigned,
}

/// Machine-code format, as taught in class (used for field breakdowns).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Format {
    /// Register format: op rs rt rd shamt funct.
    R,
    /// Immediate format: op rs rt immediate.
    I,
    /// Jump format: op target.
    J,
    /// Floating-point register format: op fmt ft fs fd funct.
    FR,
    /// Floating-point immediate/branch format: op fmt cc/ft offset.
    FI,
    /// Coprocessor register move / control: op sub rt rd ...
    Cop,
}

impl Format {
    pub fn label(self) -> &'static str {
        match self {
            Format::R => "R-type",
            Format::I => "I-type",
            Format::J => "J-type",
            Format::FR => "FR-type",
            Format::FI => "FI-type",
            Format::Cop => "Coprocessor",
        }
    }
}

/// Static description of one real instruction.
#[derive(Debug)]
pub struct OpInfo {
    pub op: Op,
    pub mnemonic: &'static str,
    pub syntax: Syntax,
    pub category: Category,
    pub imm: ImmKind,
    pub format: Format,
}

macro_rules! define_ops {
    ($( $op:ident => $mn:literal, $syn:ident, $cat:ident, $imm:ident, $fmt:ident; )*) => {
        /// Every real instruction. The discriminant indexes [`OPS`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Op { $($op),* }

        /// The instruction table, in [`Op`] discriminant order.
        pub static OPS: &[OpInfo] = &[
            $( OpInfo {
                op: Op::$op,
                mnemonic: $mn,
                syntax: Syntax::$syn,
                category: Category::$cat,
                imm: ImmKind::$imm,
                format: Format::$fmt,
            } ),*
        ];
    };
}

define_ops! {
    // ---- integer arithmetic ----
    Add     => "add",     RdRsRt,      Arithmetic, None,     R;
    Addu    => "addu",    RdRsRt,      Arithmetic, None,     R;
    Sub     => "sub",     RdRsRt,      Arithmetic, None,     R;
    Subu    => "subu",    RdRsRt,      Arithmetic, None,     R;
    Addi    => "addi",    RtRsImm,     Arithmetic, Signed,   I;
    Addiu   => "addiu",   RtRsImm,     Arithmetic, Signed,   I;
    // ---- multiply / divide / HI-LO ----
    Mul     => "mul",     RdRsRt,      MulDiv,     None,     R;
    Mult    => "mult",    RsRt,        MulDiv,     None,     R;
    Multu   => "multu",   RsRt,        MulDiv,     None,     R;
    Div     => "div",     RsRt,        MulDiv,     None,     R;
    Divu    => "divu",    RsRt,        MulDiv,     None,     R;
    Madd    => "madd",    RsRt,        MulDiv,     None,     R;
    Maddu   => "maddu",   RsRt,        MulDiv,     None,     R;
    Msub    => "msub",    RsRt,        MulDiv,     None,     R;
    Msubu   => "msubu",   RsRt,        MulDiv,     None,     R;
    Mfhi    => "mfhi",    Rd,          MulDiv,     None,     R;
    Mflo    => "mflo",    Rd,          MulDiv,     None,     R;
    Mthi    => "mthi",    Rs,          MulDiv,     None,     R;
    Mtlo    => "mtlo",    Rs,          MulDiv,     None,     R;
    // ---- logical ----
    And     => "and",     RdRsRt,      Logical,    None,     R;
    Or      => "or",      RdRsRt,      Logical,    None,     R;
    Xor     => "xor",     RdRsRt,      Logical,    None,     R;
    Nor     => "nor",     RdRsRt,      Logical,    None,     R;
    Andi    => "andi",    RtRsImm,     Logical,    Unsigned, I;
    Ori     => "ori",     RtRsImm,     Logical,    Unsigned, I;
    Xori    => "xori",    RtRsImm,     Logical,    Unsigned, I;
    Lui     => "lui",     RtImm,       Logical,    Unsigned, I;
    // ---- shifts / rotates ----
    Sll     => "sll",     RdRtSa,      Shift,      None,     R;
    Srl     => "srl",     RdRtSa,      Shift,      None,     R;
    Sra     => "sra",     RdRtSa,      Shift,      None,     R;
    Sllv    => "sllv",    RdRtRs,      Shift,      None,     R;
    Srlv    => "srlv",    RdRtRs,      Shift,      None,     R;
    Srav    => "srav",    RdRtRs,      Shift,      None,     R;
    Rotr    => "rotr",    RdRtSa,      Shift,      None,     R;
    Rotrv   => "rotrv",   RdRtRs,      Shift,      None,     R;
    // ---- comparison ----
    Slt     => "slt",     RdRsRt,      Compare,    None,     R;
    Sltu    => "sltu",    RdRsRt,      Compare,    None,     R;
    Slti    => "slti",    RtRsImm,     Compare,    Signed,   I;
    Sltiu   => "sltiu",   RtRsImm,     Compare,    Signed,   I;
    // ---- conditional moves ----
    Movn    => "movn",    RdRsRt,      CondMove,   None,     R;
    Movz    => "movz",    RdRsRt,      CondMove,   None,     R;
    Movf    => "movf",    RdRsCc,      CondMove,   None,     R;
    Movt    => "movt",    RdRsCc,      CondMove,   None,     R;
    // ---- bit manipulation (MIPS32 / MIPS32r2) ----
    Clo     => "clo",     RdRs,        BitManip,   None,     R;
    Clz     => "clz",     RdRs,        BitManip,   None,     R;
    Seb     => "seb",     RdRt,        BitManip,   None,     R;
    Seh     => "seh",     RdRt,        BitManip,   None,     R;
    Wsbh    => "wsbh",    RdRt,        BitManip,   None,     R;
    Ext     => "ext",     RtRsPosSize, BitManip,   None,     R;
    Ins     => "ins",     RtRsPosSize, BitManip,   None,     R;
    // ---- branches ----
    Beq     => "beq",     RsRtLabel,   Branch,     Signed,   I;
    Bne     => "bne",     RsRtLabel,   Branch,     Signed,   I;
    Blez    => "blez",    RsLabel,     Branch,     Signed,   I;
    Bgtz    => "bgtz",    RsLabel,     Branch,     Signed,   I;
    Bltz    => "bltz",    RsLabel,     Branch,     Signed,   I;
    Bgez    => "bgez",    RsLabel,     Branch,     Signed,   I;
    Bltzal  => "bltzal",  RsLabel,     Branch,     Signed,   I;
    Bgezal  => "bgezal",  RsLabel,     Branch,     Signed,   I;
    // ---- jumps ----
    J       => "j",       Label,       Jump,       None,     J;
    Jal     => "jal",     Label,       Jump,       None,     J;
    Jr      => "jr",      Rs,          Jump,       None,     R;
    Jalr    => "jalr",    RdRs,        Jump,       None,     R;
    // ---- loads ----
    Lb      => "lb",      RtMem,       Load,       Signed,   I;
    Lbu     => "lbu",     RtMem,       Load,       Signed,   I;
    Lh      => "lh",      RtMem,       Load,       Signed,   I;
    Lhu     => "lhu",     RtMem,       Load,       Signed,   I;
    Lw      => "lw",      RtMem,       Load,       Signed,   I;
    Lwl     => "lwl",     RtMem,       Load,       Signed,   I;
    Lwr     => "lwr",     RtMem,       Load,       Signed,   I;
    Ll      => "ll",      RtMem,       Load,       Signed,   I;
    // ---- stores ----
    Sb      => "sb",      RtMem,       Store,      Signed,   I;
    Sh      => "sh",      RtMem,       Store,      Signed,   I;
    Sw      => "sw",      RtMem,       Store,      Signed,   I;
    Swl     => "swl",     RtMem,       Store,      Signed,   I;
    Swr     => "swr",     RtMem,       Store,      Signed,   I;
    Sc      => "sc",      RtMem,       Store,      Signed,   I;
    // ---- traps ----
    Teq     => "teq",     RsRt,        Trap,       None,     R;
    Tne     => "tne",     RsRt,        Trap,       None,     R;
    Tge     => "tge",     RsRt,        Trap,       None,     R;
    Tgeu    => "tgeu",    RsRt,        Trap,       None,     R;
    Tlt     => "tlt",     RsRt,        Trap,       None,     R;
    Tltu    => "tltu",    RsRt,        Trap,       None,     R;
    Teqi    => "teqi",    RsImm,       Trap,       Signed,   I;
    Tnei    => "tnei",    RsImm,       Trap,       Signed,   I;
    Tgei    => "tgei",    RsImm,       Trap,       Signed,   I;
    Tgeiu   => "tgeiu",   RsImm,       Trap,       Signed,   I;
    Tlti    => "tlti",    RsImm,       Trap,       Signed,   I;
    Tltiu   => "tltiu",   RsImm,       Trap,       Signed,   I;
    // ---- system / coprocessor 0 ----
    Syscall => "syscall", Code,        System,     None,     R;
    Break   => "break",   Code,        System,     None,     R;
    Eret    => "eret",    None,        System,     None,     Cop;
    Mfc0    => "mfc0",    RtCp0,       System,     None,     Cop;
    Mtc0    => "mtc0",    RtCp0,       System,     None,     Cop;
    // ---- coprocessor 1: moves, loads, stores, branches ----
    Mfc1    => "mfc1",    RtFs,        FpMove,     None,     Cop;
    Mtc1    => "mtc1",    RtFs,        FpMove,     None,     Cop;
    Lwc1    => "lwc1",    FtMem,       FpLoadStore, Signed,  I;
    Ldc1    => "ldc1",    FtMem,       FpLoadStore, Signed,  I;
    Swc1    => "swc1",    FtMem,       FpLoadStore, Signed,  I;
    Sdc1    => "sdc1",    FtMem,       FpLoadStore, Signed,  I;
    Bc1f    => "bc1f",    CcLabel,     FpBranch,   Signed,   FI;
    Bc1t    => "bc1t",    CcLabel,     FpBranch,   Signed,   FI;
    // ---- coprocessor 1: arithmetic ----
    AddS    => "add.s",   FdFsFt,      FpArith,    None,     FR;
    AddD    => "add.d",   FdFsFt,      FpArith,    None,     FR;
    SubS    => "sub.s",   FdFsFt,      FpArith,    None,     FR;
    SubD    => "sub.d",   FdFsFt,      FpArith,    None,     FR;
    MulS    => "mul.s",   FdFsFt,      FpArith,    None,     FR;
    MulD    => "mul.d",   FdFsFt,      FpArith,    None,     FR;
    DivS    => "div.s",   FdFsFt,      FpArith,    None,     FR;
    DivD    => "div.d",   FdFsFt,      FpArith,    None,     FR;
    SqrtS   => "sqrt.s",  FdFs,        FpArith,    None,     FR;
    SqrtD   => "sqrt.d",  FdFs,        FpArith,    None,     FR;
    AbsS    => "abs.s",   FdFs,        FpArith,    None,     FR;
    AbsD    => "abs.d",   FdFs,        FpArith,    None,     FR;
    NegS    => "neg.s",   FdFs,        FpArith,    None,     FR;
    NegD    => "neg.d",   FdFs,        FpArith,    None,     FR;
    // ---- coprocessor 1: moves between FP registers ----
    MovS    => "mov.s",   FdFs,        FpMove,     None,     FR;
    MovD    => "mov.d",   FdFs,        FpMove,     None,     FR;
    MovfS   => "movf.s",  FdFsCc,      FpMove,     None,     FR;
    MovfD   => "movf.d",  FdFsCc,      FpMove,     None,     FR;
    MovtS   => "movt.s",  FdFsCc,      FpMove,     None,     FR;
    MovtD   => "movt.d",  FdFsCc,      FpMove,     None,     FR;
    MovzS   => "movz.s",  FdFsRt,      FpMove,     None,     FR;
    MovzD   => "movz.d",  FdFsRt,      FpMove,     None,     FR;
    MovnS   => "movn.s",  FdFsRt,      FpMove,     None,     FR;
    MovnD   => "movn.d",  FdFsRt,      FpMove,     None,     FR;
    // ---- coprocessor 1: conversions ----
    CvtSD   => "cvt.s.d", FdFs,        FpConvert,  None,     FR;
    CvtSW   => "cvt.s.w", FdFs,        FpConvert,  None,     FR;
    CvtDS   => "cvt.d.s", FdFs,        FpConvert,  None,     FR;
    CvtDW   => "cvt.d.w", FdFs,        FpConvert,  None,     FR;
    CvtWS   => "cvt.w.s", FdFs,        FpConvert,  None,     FR;
    CvtWD   => "cvt.w.d", FdFs,        FpConvert,  None,     FR;
    RoundWS => "round.w.s", FdFs,      FpConvert,  None,     FR;
    RoundWD => "round.w.d", FdFs,      FpConvert,  None,     FR;
    TruncWS => "trunc.w.s", FdFs,      FpConvert,  None,     FR;
    TruncWD => "trunc.w.d", FdFs,      FpConvert,  None,     FR;
    CeilWS  => "ceil.w.s",  FdFs,      FpConvert,  None,     FR;
    CeilWD  => "ceil.w.d",  FdFs,      FpConvert,  None,     FR;
    FloorWS => "floor.w.s", FdFs,      FpConvert,  None,     FR;
    FloorWD => "floor.w.d", FdFs,      FpConvert,  None,     FR;
    // ---- coprocessor 1: compares ----
    CEqS    => "c.eq.s",  CcFsFt,      FpCompare,  None,     FR;
    CEqD    => "c.eq.d",  CcFsFt,      FpCompare,  None,     FR;
    CLtS    => "c.lt.s",  CcFsFt,      FpCompare,  None,     FR;
    CLtD    => "c.lt.d",  CcFsFt,      FpCompare,  None,     FR;
    CLeS    => "c.le.s",  CcFsFt,      FpCompare,  None,     FR;
    CLeD    => "c.le.d",  CcFsFt,      FpCompare,  None,     FR;
}

/// `fd` must name an even FP register (double-precision destination).
pub const EVEN_FD: u8 = 1;
/// `fs` must name an even FP register (double-precision source).
pub const EVEN_FS: u8 = 2;
/// `ft` must name an even FP register (double-precision source/target).
pub const EVEN_FT: u8 = 4;

impl Op {
    #[inline]
    pub fn info(self) -> &'static OpInfo {
        &OPS[self as usize]
    }

    #[inline]
    pub fn mnemonic(self) -> &'static str {
        self.info().mnemonic
    }

    #[inline]
    pub fn syntax(self) -> Syntax {
        self.info().syntax
    }

    #[inline]
    pub fn category(self) -> Category {
        self.info().category
    }

    /// Every real instruction, in table order.
    pub fn all() -> impl Iterator<Item = Op> {
        OPS.iter().map(|i| i.op)
    }

    /// Look up a real instruction by mnemonic (case-insensitive).
    pub fn from_mnemonic(name: &str) -> Option<Op> {
        use std::collections::HashMap;
        use std::sync::OnceLock;
        static MAP: OnceLock<HashMap<&'static str, Op>> = OnceLock::new();
        let map = MAP.get_or_init(|| OPS.iter().map(|i| (i.mnemonic, i.op)).collect());
        if let Some(op) = map.get(name) {
            return Some(*op);
        }
        map.get(name.to_ascii_lowercase().as_str()).copied()
    }

    /// Which FP register operands must be even (double-precision pairs),
    /// as a mask of [`EVEN_FD`], [`EVEN_FS`], [`EVEN_FT`].
    pub fn even_fpr_mask(self) -> u8 {
        use Op::*;
        match self {
            AddD | SubD | MulD | DivD => EVEN_FD | EVEN_FS | EVEN_FT,
            SqrtD | AbsD | NegD | MovD | MovfD | MovtD | MovzD | MovnD => EVEN_FD | EVEN_FS,
            CvtSD | CvtWD | RoundWD | TruncWD | CeilWD | FloorWD => EVEN_FS,
            CvtDS | CvtDW => EVEN_FD,
            CEqD | CLtD | CLeD => EVEN_FS | EVEN_FT,
            Ldc1 | Sdc1 => EVEN_FT,
            _ => 0,
        }
    }

    /// Conditional branches (including `bc1t`/`bc1f`).
    pub fn is_branch(self) -> bool {
        matches!(self.category(), Category::Branch | Category::FpBranch)
    }

    /// Unconditional jumps: `j`, `jal`, `jr`, `jalr`.
    pub fn is_jump(self) -> bool {
        self.category() == Category::Jump
    }

    /// Any instruction that can redirect control flow with a delay slot
    /// (branches and jumps). `eret` is excluded: it has no delay slot.
    pub fn has_delay_slot(self) -> bool {
        self.is_branch() || self.is_jump()
    }

    /// Instructions that write a return address (`jal`, `jalr`, `bltzal`, `bgezal`).
    pub fn links(self) -> bool {
        matches!(self, Op::Jal | Op::Jalr | Op::Bltzal | Op::Bgezal)
    }

    pub fn is_load(self) -> bool {
        matches!(self, Op::Lb | Op::Lbu | Op::Lh | Op::Lhu | Op::Lw | Op::Lwl | Op::Lwr | Op::Ll | Op::Lwc1 | Op::Ldc1)
    }

    pub fn is_store(self) -> bool {
        matches!(self, Op::Sb | Op::Sh | Op::Sw | Op::Swl | Op::Swr | Op::Sc | Op::Swc1 | Op::Sdc1)
    }
}

/// A decoded machine instruction: the operation plus the raw word, with
/// accessors for every field. Field accessors simply slice bits; which ones
/// are meaningful depends on `op`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Instr {
    pub op: Op,
    pub word: u32,
}

impl Instr {
    #[inline]
    pub fn opcode(&self) -> u32 {
        self.word >> 26
    }
    #[inline]
    pub fn rs(&self) -> usize {
        ((self.word >> 21) & 31) as usize
    }
    #[inline]
    pub fn rt(&self) -> usize {
        ((self.word >> 16) & 31) as usize
    }
    #[inline]
    pub fn rd(&self) -> usize {
        ((self.word >> 11) & 31) as usize
    }
    /// Shift amount (bits 10..6).
    #[inline]
    pub fn sa(&self) -> u32 {
        (self.word >> 6) & 31
    }
    #[inline]
    pub fn funct(&self) -> u32 {
        self.word & 63
    }
    /// Raw 16-bit immediate.
    #[inline]
    pub fn imm(&self) -> u16 {
        self.word as u16
    }
    /// Sign-extended immediate.
    #[inline]
    pub fn simm(&self) -> i32 {
        self.word as u16 as i16 as i32
    }
    /// Zero-extended immediate.
    #[inline]
    pub fn zimm(&self) -> u32 {
        self.word & 0xFFFF
    }
    /// 26-bit jump target field (word index).
    #[inline]
    pub fn target(&self) -> u32 {
        self.word & 0x03FF_FFFF
    }
    /// 20-bit `syscall`/`break` code (bits 25..6).
    #[inline]
    pub fn code(&self) -> u32 {
        (self.word >> 6) & 0xFFFFF
    }
    /// FP format field (bits 25..21): 0x10 single, 0x11 double, 0x14 word.
    #[inline]
    pub fn fmt(&self) -> u32 {
        (self.word >> 21) & 31
    }
    /// FP `ft` (bits 20..16).
    #[inline]
    pub fn ft(&self) -> usize {
        self.rt()
    }
    /// FP `fs` (bits 15..11).
    #[inline]
    pub fn fs(&self) -> usize {
        self.rd()
    }
    /// FP `fd` (bits 10..6).
    #[inline]
    pub fn fd(&self) -> usize {
        self.sa() as usize
    }
    /// Condition code used by `bc1t/bc1f`, `movf/movt` and `movf.fmt/movt.fmt` (bits 20..18).
    #[inline]
    pub fn cc_hi(&self) -> usize {
        ((self.word >> 18) & 7) as usize
    }
    /// Condition code written by `c.cond.fmt` (bits 10..8).
    #[inline]
    pub fn cc_lo(&self) -> usize {
        ((self.word >> 8) & 7) as usize
    }
    /// The condition code this instruction reads or writes, if any.
    pub fn cc(&self) -> Option<usize> {
        match self.op.syntax() {
            Syntax::CcFsFt => Some(self.cc_lo()),
            Syntax::CcLabel | Syntax::RdRsCc | Syntax::FdFsCc => Some(self.cc_hi()),
            _ => None,
        }
    }
    /// `ext`/`ins` bit position (lsb field).
    #[inline]
    pub fn pos(&self) -> u32 {
        self.sa()
    }
    /// `ext`/`ins` field size in bits.
    pub fn size(&self) -> u32 {
        let msb = self.rd() as u32;
        match self.op {
            Op::Ext => msb + 1,
            Op::Ins => msb + 1 - self.pos().min(msb + 1),
            _ => 0,
        }
    }
    /// Target of a PC-relative branch located at `pc`.
    #[inline]
    pub fn branch_target(&self, pc: u32) -> u32 {
        pc.wrapping_add(4).wrapping_add((self.simm() << 2) as u32)
    }
    /// Target of a `j`/`jal` located at `pc`.
    #[inline]
    pub fn jump_target(&self, pc: u32) -> u32 {
        (pc.wrapping_add(4) & 0xF000_0000) | (self.target() << 2)
    }
    /// Static control-flow target (branches and `j`/`jal`), if encoded in the word.
    pub fn static_target(&self, pc: u32) -> Option<u32> {
        match self.op.syntax() {
            Syntax::RsRtLabel | Syntax::RsLabel | Syntax::CcLabel => Some(self.branch_target(pc)),
            Syntax::Label => Some(self.jump_target(pc)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_is_in_discriminant_order() {
        for (i, info) in OPS.iter().enumerate() {
            assert_eq!(info.op as usize, i, "{} out of order", info.mnemonic);
        }
    }

    #[test]
    fn mnemonics_are_unique_and_lowercase() {
        let mut seen = std::collections::HashSet::new();
        for info in OPS {
            assert!(seen.insert(info.mnemonic), "duplicate {}", info.mnemonic);
            assert_eq!(info.mnemonic, info.mnemonic.to_ascii_lowercase());
            assert_eq!(Op::from_mnemonic(info.mnemonic), Some(info.op));
        }
        assert_eq!(Op::from_mnemonic("ADD.S"), Some(Op::AddS));
    }
}
