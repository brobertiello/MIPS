//! Register read/write sets of each instruction, used for pipeline hazard
//! analysis.
//!
//! [`reg_usage`] answers "which registers does this instruction read, and
//! which does it write?" for every real instruction in [`Op`]. The answer is
//! *static*: it depends only on the instruction word, never on register
//! values, so conditional writes (`movn`, `movz`, `movf`, `movt`, `sc`, ...)
//! are reported as writes.
//!
//! The conditional moves do **not** read their destination. MIPS32 defines
//! `movn rd, rs, rt` as "if GPR[rt] != 0 then GPR[rd] <- GPR[rs]": when the
//! condition fails the write is simply suppressed and `rd` keeps its value.
//! In the in-order 5-stage pipeline every earlier writer of `rd` writes back
//! before the move does, so the old value is never needed as an operand
//! (unlike `ins`, `lwl` and `lwr`, which merge new bits into the old `rt`).
//! A later reader of `rd` is charged against the move, its latest writer.
//!
//! Conventions:
//! * `$zero` is never reported: reading it never waits for anything and
//!   writes to it are discarded.
//! * Double-precision operands name an even/odd register pair; both halves
//!   are reported (the even register and the following odd one).
//! * Coprocessor 0 registers are not tracked (`mfc0` writes its GPR, `mtc0`
//!   reads its GPR, `eret` reads EPC which is not part of [`Reg`]).
//! * `syscall` is reported conservatively for the MARS services: it reads
//!   `$v0` (the service number), `$a0`-`$a3` and `$f12`/`$f13` (arguments) and
//!   writes `$v0`, `$a0`, `$a1` and `$f0`/`$f1` (results).

use super::registers::{A0, A1, A2, A3, RA, V0, gpr_display, gpr_name};
use super::{Instr, Op};
use std::fmt;

/// A register that an instruction can depend on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reg {
    /// General-purpose register `$0`..`$31` (never `$zero` in a [`RegUsage`]).
    Gpr(u8),
    /// Floating-point register `$f0`..`$f31`.
    Fpr(u8),
    /// The multiply/divide HI register.
    Hi,
    /// The multiply/divide LO register.
    Lo,
    /// FPU condition flag 0..7.
    Fcc(u8),
}

impl Reg {
    /// Number of distinct registers, i.e. the size of a table indexed by
    /// [`Reg::index`]: 32 GPRs, 32 FPRs, HI, LO and 8 condition flags.
    pub const COUNT: usize = 32 + 32 + 2 + 8;

    /// A dense index in `0..Reg::COUNT`, handy for lookup tables.
    pub fn index(self) -> usize {
        match self {
            Reg::Gpr(n) => (n & 31) as usize,
            Reg::Fpr(n) => 32 + (n & 31) as usize,
            Reg::Hi => 64,
            Reg::Lo => 65,
            Reg::Fcc(n) => 66 + (n & 7) as usize,
        }
    }

    /// Inverse of [`Reg::index`]; `None` for indices out of range.
    pub fn from_index(index: usize) -> Option<Reg> {
        Some(match index {
            0..32 => Reg::Gpr(index as u8),
            32..64 => Reg::Fpr((index - 32) as u8),
            64 => Reg::Hi,
            65 => Reg::Lo,
            66..74 => Reg::Fcc((index - 66) as u8),
            _ => return None,
        })
    }

    /// Display text: `$t0` / `$8` (depending on `names`), `$f2`, `hi`, `lo`, `fcc0`.
    pub fn display(self, names: bool) -> String {
        match self {
            Reg::Gpr(n) => gpr_display(n as usize, names),
            other => other.to_string(),
        }
    }
}

impl fmt::Display for Reg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Reg::Gpr(n) => write!(f, "${}", gpr_name(*n as usize)),
            Reg::Fpr(n) => write!(f, "$f{}", n & 31),
            Reg::Hi => f.write_str("hi"),
            Reg::Lo => f.write_str("lo"),
            Reg::Fcc(n) => write!(f, "fcc{}", n & 7),
        }
    }
}

/// Maximum number of registers in one [`RegSet`]. The largest set is the
/// reads of `syscall` (7 registers); next come the double-precision
/// arithmetic and `madd`-style reads (4).
pub const REG_SET_CAPACITY: usize = 8;

/// A small set of registers stored inline (no allocation), in insertion
/// order without duplicates. Dereferences to a slice, so `iter()`,
/// `contains()`, `len()` and indexing all work.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegSet {
    regs: [Reg; REG_SET_CAPACITY],
    len: u8,
}

impl RegSet {
    /// The empty set.
    pub const fn new() -> Self {
        Self { regs: [Reg::Hi; REG_SET_CAPACITY], len: 0 }
    }

    /// Add a register, ignoring `$zero` and duplicates. Registers beyond
    /// [`REG_SET_CAPACITY`] are dropped (no instruction needs that many).
    pub fn insert(&mut self, reg: Reg) {
        if reg == Reg::Gpr(0) || self.as_slice().contains(&reg) {
            return;
        }
        if (self.len as usize) < REG_SET_CAPACITY {
            self.regs[self.len as usize] = reg;
            self.len += 1;
        } else {
            debug_assert!(false, "RegSet capacity exceeded");
        }
    }

    /// The registers, in insertion order.
    pub fn as_slice(&self) -> &[Reg] {
        &self.regs[..self.len as usize]
    }
}

impl Default for RegSet {
    fn default() -> Self {
        Self::new()
    }
}

impl std::ops::Deref for RegSet {
    type Target = [Reg];

    fn deref(&self) -> &[Reg] {
        self.as_slice()
    }
}

impl fmt::Debug for RegSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_set().entries(self.as_slice()).finish()
    }
}

impl fmt::Display for RegSet {
    /// Comma-separated register names, e.g. `$t1, $t2`; `-` when empty.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return f.write_str("-");
        }
        for (i, r) in self.iter().enumerate() {
            if i > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{r}")?;
        }
        Ok(())
    }
}

/// The registers an instruction reads and writes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct RegUsage {
    /// Source registers (values needed to execute the instruction).
    pub reads: RegSet,
    /// Destination registers (values produced by the instruction).
    pub writes: RegSet,
}

impl RegUsage {
    /// Whether this instruction reads `reg`.
    pub fn reads_reg(&self, reg: Reg) -> bool {
        self.reads.contains(&reg)
    }

    /// Whether this instruction writes `reg`.
    pub fn writes_reg(&self, reg: Reg) -> bool {
        self.writes.contains(&reg)
    }
}

/// The registers `instr` reads and writes. See the module docs for the
/// conventions (`$zero` excluded, double pairs, conditional writes, syscall).
pub fn reg_usage(instr: &Instr) -> RegUsage {
    use Op::*;
    let mut u = RegUsage::default();
    let gpr = |n: usize| Reg::Gpr(n as u8 & 31);
    let fpr = |n: usize| Reg::Fpr(n as u8 & 31);
    let rs = gpr(instr.rs());
    let rt = gpr(instr.rt());
    let rd = gpr(instr.rd());

    // Small helpers so every arm reads like the instruction's definition.
    let r = |u: &mut RegUsage, reg: Reg| u.reads.insert(reg);
    let w = |u: &mut RegUsage, reg: Reg| u.writes.insert(reg);
    // Both halves of a double-precision register pair: the even register of
    // the aligned pair containing `n`, and the odd one after it.
    let pair = |n: usize| {
        let even = n & 30;
        [fpr(even), fpr(even + 1)]
    };
    let r_pair = |u: &mut RegUsage, n: usize| pair(n).into_iter().for_each(|reg| u.reads.insert(reg));
    let w_pair = |u: &mut RegUsage, n: usize| pair(n).into_iter().for_each(|reg| u.writes.insert(reg));

    let fs = instr.fs();
    let ft = instr.ft();
    let fd = instr.fd();

    match instr.op {
        // ---- three-register integer ALU: rd = rs op rt
        Add | Addu | Sub | Subu | And | Or | Xor | Nor | Slt | Sltu | Mul => {
            r(&mut u, rs);
            r(&mut u, rt);
            w(&mut u, rd);
        }
        // ---- immediate ALU: rt = rs op imm
        Addi | Addiu | Andi | Ori | Xori | Slti | Sltiu => {
            r(&mut u, rs);
            w(&mut u, rt);
        }
        Lui => w(&mut u, rt),
        // ---- multiply / divide into HI:LO
        Mult | Multu | Div | Divu => {
            r(&mut u, rs);
            r(&mut u, rt);
            w(&mut u, Reg::Hi);
            w(&mut u, Reg::Lo);
        }
        // Accumulating forms also read the old HI:LO.
        Madd | Maddu | Msub | Msubu => {
            r(&mut u, rs);
            r(&mut u, rt);
            r(&mut u, Reg::Hi);
            r(&mut u, Reg::Lo);
            w(&mut u, Reg::Hi);
            w(&mut u, Reg::Lo);
        }
        Mfhi => {
            r(&mut u, Reg::Hi);
            w(&mut u, rd);
        }
        Mflo => {
            r(&mut u, Reg::Lo);
            w(&mut u, rd);
        }
        Mthi => {
            r(&mut u, rs);
            w(&mut u, Reg::Hi);
        }
        Mtlo => {
            r(&mut u, rs);
            w(&mut u, Reg::Lo);
        }
        // ---- shifts: rd = rt shifted by sa / by rs
        Sll | Srl | Sra | Rotr => {
            r(&mut u, rt);
            w(&mut u, rd);
        }
        Sllv | Srlv | Srav | Rotrv => {
            r(&mut u, rt);
            r(&mut u, rs);
            w(&mut u, rd);
        }
        // ---- conditional moves: if cond then rd = rs (a false condition
        // suppresses the write; the old rd is not an input, see module docs)
        Movn | Movz => {
            r(&mut u, rs);
            r(&mut u, rt);
            w(&mut u, rd);
        }
        Movf | Movt => {
            r(&mut u, rs);
            r(&mut u, Reg::Fcc(instr.cc_hi() as u8));
            w(&mut u, rd);
        }
        // ---- bit manipulation
        Clo | Clz => {
            r(&mut u, rs);
            w(&mut u, rd);
        }
        Seb | Seh | Wsbh => {
            r(&mut u, rt);
            w(&mut u, rd);
        }
        Ext => {
            r(&mut u, rs);
            w(&mut u, rt);
        }
        // `ins` merges a field of rs into the existing rt.
        Ins => {
            r(&mut u, rs);
            r(&mut u, rt);
            w(&mut u, rt);
        }
        // ---- branches
        Beq | Bne => {
            r(&mut u, rs);
            r(&mut u, rt);
        }
        Blez | Bgtz | Bltz | Bgez => r(&mut u, rs),
        Bltzal | Bgezal => {
            r(&mut u, rs);
            w(&mut u, gpr(RA));
        }
        // ---- jumps
        J => {}
        Jal => w(&mut u, gpr(RA)),
        Jr => r(&mut u, rs),
        Jalr => {
            r(&mut u, rs);
            w(&mut u, rd);
        }
        // ---- loads: rt = mem[rs + offset]
        Lb | Lbu | Lh | Lhu | Lw | Ll => {
            r(&mut u, rs);
            w(&mut u, rt);
        }
        // `lwl`/`lwr` merge bytes into the existing rt.
        Lwl | Lwr => {
            r(&mut u, rs);
            r(&mut u, rt);
            w(&mut u, rt);
        }
        // ---- stores: mem[rs + offset] = rt
        Sb | Sh | Sw | Swl | Swr => {
            r(&mut u, rs);
            r(&mut u, rt);
        }
        // `sc` also writes its success flag into rt.
        Sc => {
            r(&mut u, rs);
            r(&mut u, rt);
            w(&mut u, rt);
        }
        // ---- traps
        Teq | Tne | Tge | Tgeu | Tlt | Tltu => {
            r(&mut u, rs);
            r(&mut u, rt);
        }
        Teqi | Tnei | Tgei | Tgeiu | Tlti | Tltiu => r(&mut u, rs),
        // ---- system / coprocessor 0
        Syscall => {
            for n in [V0, A0, A1, A2, A3] {
                r(&mut u, gpr(n));
            }
            r_pair(&mut u, 12);
            for n in [V0, A0, A1] {
                w(&mut u, gpr(n));
            }
            w_pair(&mut u, 0);
        }
        Break | Eret => {}
        Mfc0 => w(&mut u, rt),
        Mtc0 => r(&mut u, rt),
        // ---- coprocessor 1 moves, loads, stores, branches
        Mfc1 => {
            r(&mut u, fpr(fs));
            w(&mut u, rt);
        }
        Mtc1 => {
            r(&mut u, rt);
            w(&mut u, fpr(fs));
        }
        Lwc1 => {
            r(&mut u, rs);
            w(&mut u, fpr(ft));
        }
        Ldc1 => {
            r(&mut u, rs);
            w_pair(&mut u, ft);
        }
        Swc1 => {
            r(&mut u, rs);
            r(&mut u, fpr(ft));
        }
        Sdc1 => {
            r(&mut u, rs);
            r_pair(&mut u, ft);
        }
        Bc1f | Bc1t => r(&mut u, Reg::Fcc(instr.cc_hi() as u8)),
        // ---- FP arithmetic: fd = fs op ft
        AddS | SubS | MulS | DivS => {
            r(&mut u, fpr(fs));
            r(&mut u, fpr(ft));
            w(&mut u, fpr(fd));
        }
        AddD | SubD | MulD | DivD => {
            r_pair(&mut u, fs);
            r_pair(&mut u, ft);
            w_pair(&mut u, fd);
        }
        // ---- FP unary: fd = op fs
        SqrtS | AbsS | NegS | MovS => {
            r(&mut u, fpr(fs));
            w(&mut u, fpr(fd));
        }
        SqrtD | AbsD | NegD | MovD => {
            r_pair(&mut u, fs);
            w_pair(&mut u, fd);
        }
        // ---- FP conditional moves: if cond then fd = fs (old fd is not an input)
        MovfS | MovtS => {
            r(&mut u, fpr(fs));
            r(&mut u, Reg::Fcc(instr.cc_hi() as u8));
            w(&mut u, fpr(fd));
        }
        MovfD | MovtD => {
            r_pair(&mut u, fs);
            r(&mut u, Reg::Fcc(instr.cc_hi() as u8));
            w_pair(&mut u, fd);
        }
        MovzS | MovnS => {
            r(&mut u, fpr(fs));
            r(&mut u, rt);
            w(&mut u, fpr(fd));
        }
        MovzD | MovnD => {
            r_pair(&mut u, fs);
            r(&mut u, rt);
            w_pair(&mut u, fd);
        }
        // ---- conversions
        CvtSW | CvtWS | RoundWS | TruncWS | CeilWS | FloorWS => {
            r(&mut u, fpr(fs));
            w(&mut u, fpr(fd));
        }
        CvtSD | CvtWD | RoundWD | TruncWD | CeilWD | FloorWD => {
            r_pair(&mut u, fs);
            w(&mut u, fpr(fd));
        }
        CvtDS | CvtDW => {
            r(&mut u, fpr(fs));
            w_pair(&mut u, fd);
        }
        // ---- compares: fcc[cc] = fs cond ft
        CEqS | CLtS | CLeS => {
            r(&mut u, fpr(fs));
            r(&mut u, fpr(ft));
            w(&mut u, Reg::Fcc(instr.cc_lo() as u8));
        }
        CEqD | CLtD | CLeD => {
            r_pair(&mut u, fs);
            r_pair(&mut u, ft);
            w(&mut u, Reg::Fcc(instr.cc_lo() as u8));
        }
    }
    u
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::isa::registers::SP;
    use crate::isa::{Fields, OPS, decode, encode};

    const T0: usize = 8;
    const T1: usize = 9;
    const T2: usize = 10;

    fn instr(op: Op, f: Fields) -> Instr {
        let word = encode(op, &f);
        let i = decode(word).unwrap_or_else(|| panic!("{op:?} did not decode"));
        assert_eq!(i.op, op);
        i
    }

    fn g(n: usize) -> Reg {
        Reg::Gpr(n as u8)
    }

    fn f(n: u8) -> Reg {
        Reg::Fpr(n)
    }

    fn usage(op: Op, fields: Fields) -> (Vec<Reg>, Vec<Reg>) {
        let u = reg_usage(&instr(op, fields));
        let mut reads = u.reads.to_vec();
        let mut writes = u.writes.to_vec();
        reads.sort();
        writes.sort();
        (reads, writes)
    }

    fn sorted(mut v: Vec<Reg>) -> Vec<Reg> {
        v.sort();
        v
    }

    #[test]
    fn display_names() {
        assert_eq!(Reg::Gpr(8).to_string(), "$t0");
        assert_eq!(Reg::Gpr(0).to_string(), "$zero");
        assert_eq!(Reg::Fpr(2).to_string(), "$f2");
        assert_eq!(Reg::Hi.to_string(), "hi");
        assert_eq!(Reg::Lo.to_string(), "lo");
        assert_eq!(Reg::Fcc(0).to_string(), "fcc0");
        assert_eq!(Reg::Gpr(8).display(false), "$8");
        assert_eq!(Reg::Gpr(8).display(true), "$t0");
        assert_eq!(Reg::Fcc(3).display(false), "fcc3");
    }

    #[test]
    fn index_round_trips() {
        let mut seen = std::collections::HashSet::new();
        for i in 0..Reg::COUNT {
            let r = Reg::from_index(i).unwrap();
            assert_eq!(r.index(), i);
            assert!(seen.insert(r));
        }
        assert_eq!(Reg::from_index(Reg::COUNT), None);
    }

    #[test]
    fn regset_ignores_zero_and_duplicates() {
        let mut s = RegSet::new();
        s.insert(Reg::Gpr(0));
        s.insert(g(T0));
        s.insert(g(T0));
        s.insert(Reg::Hi);
        assert_eq!(s.as_slice(), &[g(T0), Reg::Hi]);
        assert_eq!(s.to_string(), "$t0, hi");
        assert_eq!(RegSet::new().to_string(), "-");
    }

    #[test]
    fn alu_ops() {
        // add $t0, $t1, $t2
        let fl = Fields { rd: 8, rs: 9, rt: 10, ..Default::default() };
        assert_eq!(usage(Op::Add, fl), (vec![g(T1), g(T2)], vec![g(T0)]));
        // add $t0, $t1, $t1 reads $t1 once
        let fl = Fields { rd: 8, rs: 9, rt: 9, ..Default::default() };
        assert_eq!(usage(Op::Addu, fl), (vec![g(T1)], vec![g(T0)]));
        // addi $t0, $zero, 5: $zero is not a dependency
        let fl = Fields { rt: 8, rs: 0, imm: 5, ..Default::default() };
        assert_eq!(usage(Op::Addi, fl), (vec![], vec![g(T0)]));
        // lui $t0, 1
        let fl = Fields { rt: 8, imm: 1, ..Default::default() };
        assert_eq!(usage(Op::Lui, fl), (vec![], vec![g(T0)]));
        // sll $t0, $t1, 2 reads rt only
        let fl = Fields { rd: 8, rt: 9, sa: 2, ..Default::default() };
        assert_eq!(usage(Op::Sll, fl), (vec![g(T1)], vec![g(T0)]));
        // sllv $t0, $t1, $t2
        let fl = Fields { rd: 8, rt: 9, rs: 10, ..Default::default() };
        assert_eq!(usage(Op::Sllv, fl), (vec![g(T1), g(T2)], vec![g(T0)]));
        // nop writes nothing ($zero)
        assert_eq!(usage(Op::Sll, Fields::default()), (vec![], vec![]));
    }

    #[test]
    fn writes_to_zero_are_ignored() {
        // add $zero, $t1, $t2
        let fl = Fields { rd: 0, rs: 9, rt: 10, ..Default::default() };
        assert_eq!(usage(Op::Add, fl), (vec![g(T1), g(T2)], vec![]));
    }

    #[test]
    fn hi_lo() {
        let fl = Fields { rs: 9, rt: 10, ..Default::default() };
        assert_eq!(usage(Op::Mult, fl), (vec![g(T1), g(T2)], vec![Reg::Hi, Reg::Lo]));
        assert_eq!(usage(Op::Divu, fl), (vec![g(T1), g(T2)], vec![Reg::Hi, Reg::Lo]));
        assert_eq!(usage(Op::Madd, fl), (vec![g(T1), g(T2), Reg::Hi, Reg::Lo], vec![Reg::Hi, Reg::Lo]));
        assert_eq!(usage(Op::Msubu, fl), (vec![g(T1), g(T2), Reg::Hi, Reg::Lo], vec![Reg::Hi, Reg::Lo]));
        let fl = Fields { rd: 8, ..Default::default() };
        assert_eq!(usage(Op::Mfhi, fl), (vec![Reg::Hi], vec![g(T0)]));
        assert_eq!(usage(Op::Mflo, fl), (vec![Reg::Lo], vec![g(T0)]));
        let fl = Fields { rs: 9, ..Default::default() };
        assert_eq!(usage(Op::Mthi, fl), (vec![g(T1)], vec![Reg::Hi]));
        assert_eq!(usage(Op::Mtlo, fl), (vec![g(T1)], vec![Reg::Lo]));
        // mul (SPECIAL2) writes rd only
        let fl = Fields { rd: 8, rs: 9, rt: 10, ..Default::default() };
        assert_eq!(usage(Op::Mul, fl), (vec![g(T1), g(T2)], vec![g(T0)]));
    }

    #[test]
    fn conditional_moves_do_not_read_destination() {
        // movn $t0, $t1, $t2: reads the source and the condition only.
        let fl = Fields { rd: 8, rs: 9, rt: 10, ..Default::default() };
        assert_eq!(usage(Op::Movn, fl), (vec![g(T1), g(T2)], vec![g(T0)]));
        assert_eq!(usage(Op::Movz, fl), (vec![g(T1), g(T2)], vec![g(T0)]));
        let fl = Fields { rd: 8, rs: 9, cc: 2, ..Default::default() };
        assert_eq!(usage(Op::Movt, fl), (vec![g(T1), Reg::Fcc(2)], vec![g(T0)]));
        assert_eq!(usage(Op::Movf, fl), (vec![g(T1), Reg::Fcc(2)], vec![g(T0)]));
        // movn $t0, $t0, $t1 reads $t0 as its source, not as the old destination.
        let fl = Fields { rd: 8, rs: 8, rt: 9, ..Default::default() };
        assert_eq!(usage(Op::Movn, fl), (vec![g(T0), g(T1)], vec![g(T0)]));
    }

    #[test]
    fn bit_manipulation() {
        let fl = Fields { rd: 8, rs: 9, ..Default::default() };
        assert_eq!(usage(Op::Clz, fl), (vec![g(T1)], vec![g(T0)]));
        let fl = Fields { rd: 8, rt: 9, ..Default::default() };
        assert_eq!(usage(Op::Seb, fl), (vec![g(T1)], vec![g(T0)]));
        assert_eq!(usage(Op::Wsbh, fl), (vec![g(T1)], vec![g(T0)]));
        let fl = Fields { rt: 8, rs: 9, pos: 4, size: 8, ..Default::default() };
        assert_eq!(usage(Op::Ext, fl), (vec![g(T1)], vec![g(T0)]));
        assert_eq!(usage(Op::Ins, fl), (vec![g(T0), g(T1)], vec![g(T0)]));
    }

    #[test]
    fn branches_and_jumps() {
        let fl = Fields { rs: 8, rt: 9, imm: 3, ..Default::default() };
        assert_eq!(usage(Op::Beq, fl), (vec![g(T0), g(T1)], vec![]));
        let fl = Fields { rs: 8, imm: 3, ..Default::default() };
        assert_eq!(usage(Op::Bgtz, fl), (vec![g(T0)], vec![]));
        assert_eq!(usage(Op::Bltzal, fl), (vec![g(T0)], vec![g(RA)]));
        assert_eq!(usage(Op::Bgezal, fl), (vec![g(T0)], vec![g(RA)]));
        // bal = bgezal $zero: no read
        let fl = Fields { rs: 0, imm: 3, ..Default::default() };
        assert_eq!(usage(Op::Bgezal, fl), (vec![], vec![g(RA)]));
        let fl = Fields { target: 0x10_0000, ..Default::default() };
        assert_eq!(usage(Op::J, fl), (vec![], vec![]));
        assert_eq!(usage(Op::Jal, fl), (vec![], vec![g(RA)]));
        let fl = Fields { rs: 31, ..Default::default() };
        assert_eq!(usage(Op::Jr, fl), (vec![g(RA)], vec![]));
        let fl = Fields { rs: 9, rd: 31, ..Default::default() };
        assert_eq!(usage(Op::Jalr, fl), (vec![g(T1)], vec![g(RA)]));
        let fl = Fields { cc: 1, imm: 2, ..Default::default() };
        assert_eq!(usage(Op::Bc1t, fl), (vec![Reg::Fcc(1)], vec![]));
        assert_eq!(usage(Op::Bc1f, fl), (vec![Reg::Fcc(1)], vec![]));
    }

    #[test]
    fn loads_and_stores() {
        // lw $t0, 4($sp)
        let fl = Fields { rt: 8, rs: SP as u32, imm: 4, ..Default::default() };
        assert_eq!(usage(Op::Lw, fl), (vec![g(SP)], vec![g(T0)]));
        assert_eq!(usage(Op::Lbu, fl), (vec![g(SP)], vec![g(T0)]));
        assert_eq!(usage(Op::Ll, fl), (vec![g(SP)], vec![g(T0)]));
        // lwl/lwr merge into rt
        assert_eq!(usage(Op::Lwl, fl), (sorted(vec![g(SP), g(T0)]), vec![g(T0)]));
        assert_eq!(usage(Op::Lwr, fl), (sorted(vec![g(SP), g(T0)]), vec![g(T0)]));
        // sw $t0, 4($sp) reads data and base, writes nothing
        assert_eq!(usage(Op::Sw, fl), (sorted(vec![g(SP), g(T0)]), vec![]));
        assert_eq!(usage(Op::Sb, fl), (sorted(vec![g(SP), g(T0)]), vec![]));
        // sc writes its success flag
        assert_eq!(usage(Op::Sc, fl), (sorted(vec![g(SP), g(T0)]), vec![g(T0)]));
        // FP loads/stores: ldc1 $f4, 0($t1)
        let fl = Fields { ft: 4, rs: 9, ..Default::default() };
        assert_eq!(usage(Op::Lwc1, fl), (vec![g(T1)], vec![f(4)]));
        assert_eq!(usage(Op::Ldc1, fl), (vec![g(T1)], vec![f(4), f(5)]));
        assert_eq!(usage(Op::Swc1, fl), (sorted(vec![g(T1), f(4)]), vec![]));
        assert_eq!(usage(Op::Sdc1, fl), (sorted(vec![g(T1), f(4), f(5)]), vec![]));
    }

    #[test]
    fn traps_and_system() {
        let fl = Fields { rs: 8, rt: 9, ..Default::default() };
        assert_eq!(usage(Op::Teq, fl), (vec![g(T0), g(T1)], vec![]));
        let fl = Fields { rs: 8, imm: 1, ..Default::default() };
        assert_eq!(usage(Op::Tlti, fl), (vec![g(T0)], vec![]));
        assert_eq!(usage(Op::Break, Fields::default()), (vec![], vec![]));
        assert_eq!(usage(Op::Eret, Fields::default()), (vec![], vec![]));
        let fl = Fields { rt: 26, rd: 13, ..Default::default() };
        assert_eq!(usage(Op::Mfc0, fl), (vec![], vec![g(26)]));
        assert_eq!(usage(Op::Mtc0, fl), (vec![g(26)], vec![]));
    }

    #[test]
    fn syscall_is_conservative() {
        let (reads, writes) = usage(Op::Syscall, Fields::default());
        assert_eq!(reads, sorted(vec![g(V0), g(A0), g(A1), g(A2), g(A3), f(12), f(13)]));
        assert_eq!(writes, sorted(vec![g(V0), g(A0), g(A1), f(0), f(1)]));
    }

    #[test]
    fn fp_moves() {
        let fl = Fields { rt: 8, fs: 2, ..Default::default() };
        assert_eq!(usage(Op::Mfc1, fl), (vec![f(2)], vec![g(T0)]));
        assert_eq!(usage(Op::Mtc1, fl), (vec![g(T0)], vec![f(2)]));
        let fl = Fields { fd: 0, fs: 2, ..Default::default() };
        assert_eq!(usage(Op::MovS, fl), (vec![f(2)], vec![f(0)]));
        assert_eq!(usage(Op::MovD, fl), (vec![f(2), f(3)], vec![f(0), f(1)]));
        // FP conditional moves read fs and the condition, never the old fd.
        let fl = Fields { fd: 0, fs: 2, cc: 5, ..Default::default() };
        assert_eq!(usage(Op::MovtS, fl), (sorted(vec![f(2), Reg::Fcc(5)]), vec![f(0)]));
        assert_eq!(usage(Op::MovfD, fl), (sorted(vec![f(2), f(3), Reg::Fcc(5)]), vec![f(0), f(1)]));
        let fl = Fields { fd: 0, fs: 2, rt: 9, ..Default::default() };
        assert_eq!(usage(Op::MovzS, fl), (sorted(vec![f(2), g(T1)]), vec![f(0)]));
        assert_eq!(usage(Op::MovnD, fl), (sorted(vec![f(2), f(3), g(T1)]), vec![f(0), f(1)]));
    }

    #[test]
    fn fp_arithmetic_uses_pairs_for_doubles() {
        let fl = Fields { fd: 0, fs: 2, ft: 4, ..Default::default() };
        assert_eq!(usage(Op::AddS, fl), (vec![f(2), f(4)], vec![f(0)]));
        assert_eq!(usage(Op::MulD, fl), (vec![f(2), f(3), f(4), f(5)], vec![f(0), f(1)]));
        assert_eq!(usage(Op::SqrtS, fl), (vec![f(2)], vec![f(0)]));
        assert_eq!(usage(Op::NegD, fl), (vec![f(2), f(3)], vec![f(0), f(1)]));
    }

    #[test]
    fn conversions() {
        let fl = Fields { fd: 6, fs: 2, ..Default::default() };
        assert_eq!(usage(Op::CvtSW, fl), (vec![f(2)], vec![f(6)]));
        assert_eq!(usage(Op::CvtSD, fl), (vec![f(2), f(3)], vec![f(6)]));
        assert_eq!(usage(Op::CvtDS, fl), (vec![f(2)], vec![f(6), f(7)]));
        assert_eq!(usage(Op::CvtDW, fl), (vec![f(2)], vec![f(6), f(7)]));
        assert_eq!(usage(Op::RoundWD, fl), (vec![f(2), f(3)], vec![f(6)]));
        assert_eq!(usage(Op::FloorWS, fl), (vec![f(2)], vec![f(6)]));
    }

    #[test]
    fn compares_write_condition_flags() {
        let fl = Fields { fs: 2, ft: 4, cc: 3, ..Default::default() };
        assert_eq!(usage(Op::CLtS, fl), (vec![f(2), f(4)], vec![Reg::Fcc(3)]));
        assert_eq!(usage(Op::CEqD, fl), (vec![f(2), f(3), f(4), f(5)], vec![Reg::Fcc(3)]));
    }

    /// Every op is covered (the match is exhaustive at compile time) and no
    /// op ever reports `$zero` or overflows the inline set, whatever its fields.
    #[test]
    fn every_op_is_well_formed() {
        for info in OPS {
            for fields in [
                Fields::default(),
                Fields {
                    rs: 31,
                    rt: 31,
                    rd: 31,
                    sa: 31,
                    imm: 0xFFFF,
                    target: 1,
                    code: 1,
                    fs: 30,
                    ft: 30,
                    fd: 30,
                    cc: 7,
                    pos: 0,
                    size: 1,
                },
            ] {
                let word = encode(info.op, &fields);
                let Some(i) = decode(word) else { continue };
                let u = reg_usage(&i);
                assert!(!u.reads.contains(&Reg::Gpr(0)), "{} reads $zero", info.mnemonic);
                assert!(!u.writes.contains(&Reg::Gpr(0)), "{} writes $zero", info.mnemonic);
                assert!(u.reads.len() <= REG_SET_CAPACITY);
            }
        }
    }

    #[test]
    fn odd_double_register_uses_aligned_pair() {
        // add.d $f1, $f3, $f5 is only reachable via a raw .word (it raises RI);
        // the usage still names whole aligned pairs.
        let word = (0x11 << 26) | (0x11 << 21) | (5 << 16) | (3 << 11) | (1 << 6);
        let i = decode(word).unwrap();
        assert_eq!(i.op, Op::AddD);
        let u = reg_usage(&i);
        assert_eq!(sorted(u.reads.to_vec()), vec![f(2), f(3), f(4), f(5)]);
        assert_eq!(u.writes.to_vec(), vec![f(0), f(1)]);
    }
}
