//! Helpers for tests: build [`Program`]s directly from encoded machine words
//! (no assembler needed) and run them on a [`Machine`].

use super::{Machine, RunOutcome};
use crate::config::MachineConfig;
use crate::isa::{Fields, Op, encode};
use crate::layout::{EXCEPTION_HANDLER, TEXT_BASE};
use crate::program::{DataChunk, Program, SourceLoc, Symbol, TextEntry};
use std::sync::Arc;

/// GPR numbers.
#[allow(dead_code)]
pub mod reg {
    pub const ZERO: u32 = 0;
    pub const AT: u32 = 1;
    pub const V0: u32 = 2;
    pub const V1: u32 = 3;
    pub const A0: u32 = 4;
    pub const A1: u32 = 5;
    pub const T0: u32 = 8;
    pub const T1: u32 = 9;
    pub const T2: u32 = 10;
    pub const T3: u32 = 11;
    pub const T4: u32 = 12;
    pub const T5: u32 = 13;
    pub const T6: u32 = 14;
    pub const T7: u32 = 15;
    pub const S0: u32 = 16;
    pub const S1: u32 = 17;
    pub const S2: u32 = 18;
    pub const T9: u32 = 25;
    pub const K0: u32 = 26;
    pub const K1: u32 = 27;
    pub const SP: u32 = 29;
    pub const RA: u32 = 31;
}

/// Something that contributes instruction words to a [`code!`] list.
pub trait Emit {
    fn emit(self, out: &mut Vec<u32>);
}

impl Emit for u32 {
    fn emit(self, out: &mut Vec<u32>) {
        out.push(self);
    }
}

impl<const N: usize> Emit for [u32; N] {
    fn emit(self, out: &mut Vec<u32>) {
        out.extend_from_slice(&self);
    }
}

impl Emit for Vec<u32> {
    fn emit(self, out: &mut Vec<u32>) {
        out.extend(self);
    }
}

/// Concatenate words, word arrays and vectors into one `Vec<u32>`.
macro_rules! code {
    ($($e:expr),* $(,)?) => {{
        #[allow(unused_mut)]
        let mut v: Vec<u32> = Vec::new();
        $( $crate::machine::test_support::Emit::emit($e, &mut v); )*
        v
    }};
}
pub(crate) use code;

// ------------------------------------------------------------------ encoders

/// `op $rd, $rs, $rt`.
pub fn r3(op: Op, rd: u32, rs: u32, rt: u32) -> u32 {
    encode(op, &Fields { rd, rs, rt, ..Default::default() })
}

/// `op $rs, $rt` (mult/div/traps).
pub fn r2(op: Op, rs: u32, rt: u32) -> u32 {
    encode(op, &Fields { rs, rt, ..Default::default() })
}

/// `op $rd, $rs` (clz/clo/jalr) — also sets `rt = rd` as clz/clo require.
pub fn rd_rs(op: Op, rd: u32, rs: u32) -> u32 {
    encode(op, &Fields { rd, rs, ..Default::default() })
}

/// `op $rd, $rt` (seb/seh/wsbh).
pub fn rd_rt(op: Op, rd: u32, rt: u32) -> u32 {
    encode(op, &Fields { rd, rt, ..Default::default() })
}

/// `mfhi`/`mflo $rd`.
pub fn mf(op: Op, rd: u32) -> u32 {
    encode(op, &Fields { rd, ..Default::default() })
}

/// `mthi`/`mtlo`/`jr $rs`.
pub fn rs_only(op: Op, rs: u32) -> u32 {
    encode(op, &Fields { rs, ..Default::default() })
}

/// `op $rt, $rs, imm` (the immediate is truncated to 16 bits).
pub fn ri(op: Op, rt: u32, rs: u32, imm: i32) -> u32 {
    encode(op, &Fields { rt, rs, imm: imm as u32, ..Default::default() })
}

/// `op $rs, imm` (trap-immediate forms).
pub fn rs_imm(op: Op, rs: u32, imm: i32) -> u32 {
    encode(op, &Fields { rs, imm: imm as u32, ..Default::default() })
}

/// `op $rd, $rt, sa`.
pub fn sh(op: Op, rd: u32, rt: u32, sa: u32) -> u32 {
    encode(op, &Fields { rd, rt, sa, ..Default::default() })
}

/// `op $rd, $rt, $rs` (variable shifts).
pub fn shv(op: Op, rd: u32, rt: u32, rs: u32) -> u32 {
    encode(op, &Fields { rd, rt, rs, ..Default::default() })
}

/// Load/store `op $rt, offset($base)`.
pub fn ls(op: Op, rt: u32, offset: i32, base: u32) -> u32 {
    encode(op, &Fields { rt, rs: base, ft: rt, imm: offset as u32, ..Default::default() })
}

/// `beq/bne $rs, $rt, +offset` (offset in words from PC+4).
pub fn br2(op: Op, rs: u32, rt: u32, offset: i32) -> u32 {
    encode(op, &Fields { rs, rt, imm: offset as u32, ..Default::default() })
}

/// `bgez`-style `op $rs, +offset`.
pub fn br1(op: Op, rs: u32, offset: i32) -> u32 {
    encode(op, &Fields { rs, imm: offset as u32, ..Default::default() })
}

/// `j`/`jal addr`.
pub fn jump(op: Op, addr: u32) -> u32 {
    encode(op, &Fields { target: addr >> 2, ..Default::default() })
}

/// `ext`/`ins $rt, $rs, pos, size`.
pub fn bitfield(op: Op, rt: u32, rs: u32, pos: u32, size: u32) -> u32 {
    encode(op, &Fields { rt, rs, pos, size, ..Default::default() })
}

/// `movf`/`movt $rd, $rs, cc`.
pub fn movcc(op: Op, rd: u32, rs: u32, cc: u32) -> u32 {
    encode(op, &Fields { rd, rs, cc, ..Default::default() })
}

/// `mfc0`/`mtc0 $rt, $n`.
pub fn cop0(op: Op, rt: u32, n: u32) -> u32 {
    encode(op, &Fields { rt, rd: n, ..Default::default() })
}

/// `mfc1`/`mtc1 $rt, $fs`.
pub fn cop1(op: Op, rt: u32, fs: u32) -> u32 {
    encode(op, &Fields { rt, fs, ..Default::default() })
}

/// `op $fd, $fs, $ft`.
pub fn f3(op: Op, fd: u32, fs: u32, ft: u32) -> u32 {
    encode(op, &Fields { fd, fs, ft, ..Default::default() })
}

/// `op $fd, $fs`.
pub fn f2(op: Op, fd: u32, fs: u32) -> u32 {
    encode(op, &Fields { fd, fs, ..Default::default() })
}

/// `movf.fmt`/`movt.fmt $fd, $fs, cc`.
pub fn fmovcc(op: Op, fd: u32, fs: u32, cc: u32) -> u32 {
    encode(op, &Fields { fd, fs, cc, ..Default::default() })
}

/// `movz.fmt`/`movn.fmt $fd, $fs, $rt`.
pub fn fmovr(op: Op, fd: u32, fs: u32, rt: u32) -> u32 {
    encode(op, &Fields { fd, fs, rt, ..Default::default() })
}

/// `c.cond.fmt cc, $fs, $ft`.
pub fn fcmp(op: Op, cc: u32, fs: u32, ft: u32) -> u32 {
    encode(op, &Fields { cc, fs, ft, ..Default::default() })
}

/// `bc1t`/`bc1f cc, +offset`.
pub fn fbr(op: Op, cc: u32, offset: i32) -> u32 {
    encode(op, &Fields { cc, imm: offset as u32, ..Default::default() })
}

/// `syscall`.
pub fn syscall() -> u32 {
    encode(Op::Syscall, &Fields::default())
}

/// `break code`.
pub fn brk(code: u32) -> u32 {
    encode(Op::Break, &Fields { code, ..Default::default() })
}

/// `eret`.
pub fn eret() -> u32 {
    encode(Op::Eret, &Fields::default())
}

/// `nop` (`sll $zero, $zero, 0`).
pub fn nop() -> u32 {
    0
}

/// Load a full 32-bit constant: `lui $rt, hi` + `ori $rt, $rt, lo` (always two words).
pub fn li(rt: u32, value: u32) -> [u32; 2] {
    [ri(Op::Lui, rt, 0, (value >> 16) as i32), ri(Op::Ori, rt, rt, (value & 0xFFFF) as i32)]
}

/// Load a single-precision constant into `$fd` through `$at`.
pub fn li_s(fd: u32, value: f32) -> Vec<u32> {
    code![li(reg::AT, value.to_bits()), cop1(Op::Mtc1, reg::AT, fd)]
}

/// Load a double-precision constant into the pair `$fd`/`$fd+1` through `$at`.
pub fn li_d(fd: u32, value: f64) -> Vec<u32> {
    let bits = value.to_bits();
    code![
        li(reg::AT, bits as u32),
        cop1(Op::Mtc1, reg::AT, fd),
        li(reg::AT, (bits >> 32) as u32),
        cop1(Op::Mtc1, reg::AT, fd + 1),
    ]
}

// ------------------------------------------------------------------ programs

/// Builds a [`Program`] from user text, an optional kernel handler, data and labels.
#[derive(Default)]
pub struct ProgramBuilder {
    text: Vec<u32>,
    handler: Vec<u32>,
    data: Vec<DataChunk>,
    symbols: Vec<Symbol>,
}

impl ProgramBuilder {
    pub fn new(text: Vec<u32>) -> Self {
        Self { text, ..Default::default() }
    }

    /// Kernel code assembled at 0x80000180 (makes `has_exception_handler()` true).
    pub fn handler(mut self, words: Vec<u32>) -> Self {
        self.handler = words;
        self
    }

    /// Initialised data bytes at `addr`.
    pub fn data(mut self, addr: u32, bytes: &[u8]) -> Self {
        self.data.push(DataChunk { addr, bytes: bytes.to_vec() });
        self
    }

    /// Initialised words at `addr`.
    pub fn words(self, addr: u32, words: &[u32]) -> Self {
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.data(addr, &bytes)
    }

    /// A label at `addr`.
    pub fn label(mut self, name: &str, addr: u32) -> Self {
        self.symbols.push(Symbol { name: name.to_string(), addr, global: false, loc: SourceLoc::new(0, 1) });
        self
    }

    pub fn build(self) -> Program {
        let entry = |addr: u32, word: u32, line: u32| TextEntry {
            addr,
            word,
            loc: SourceLoc::new(0, line),
            source: String::new(),
            expansion_index: 0,
            expansion_len: 1,
        };
        let mut text: Vec<TextEntry> =
            self.text.iter().enumerate().map(|(i, &w)| entry(TEXT_BASE + 4 * i as u32, w, i as u32 + 1)).collect();
        let base_line = text.len() as u32 + 1;
        text.extend(
            self.handler
                .iter()
                .enumerate()
                .map(|(i, &w)| entry(EXCEPTION_HANDLER + 4 * i as u32, w, base_line + i as u32)),
        );
        let mut symbols = self.symbols;
        symbols.sort_by(|a, b| (a.addr, &a.name).cmp(&(b.addr, &b.name)));
        Program { text, data: self.data, symbols, ..Default::default() }
    }
}

/// Address of the `index`-th user instruction.
pub fn at(index: usize) -> u32 {
    TEXT_BASE + 4 * index as u32
}

/// A machine with the default configuration and `program` loaded.
pub fn machine(program: Program) -> Machine {
    machine_with(program, MachineConfig::default())
}

/// A machine with `config` and `program` loaded.
pub fn machine_with(program: Program, config: MachineConfig) -> Machine {
    let mut m = Machine::new(config);
    m.load(Arc::new(program));
    m
}

/// Load `words` as user text and run until the program stops.
pub fn run_words(words: Vec<u32>) -> Machine {
    let mut m = machine(ProgramBuilder::new(words).build());
    let outcome = m.run(1_000_000);
    assert_eq!(outcome, RunOutcome::Halted, "program did not halt: {:?}", m.status);
    m
}

/// Delay-slot configuration.
pub fn delay_slot_config() -> MachineConfig {
    MachineConfig { delay_slots: true, ..MachineConfig::default() }
}
