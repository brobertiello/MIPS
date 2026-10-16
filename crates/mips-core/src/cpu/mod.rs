//! CPU register state and instruction execution.
//!
//! [`CpuState`] is a plain `Copy` value so the undo history can snapshot it
//! cheaply before every step. Instruction semantics live in [`exec`].

pub(crate) mod exec;

use crate::isa::registers::{CP0_STATUS, GP, SP};
use crate::layout::{GP_INIT, SP_INIT};

/// CP0 Status register bits.
pub mod status {
    /// Interrupt enable.
    pub const IE: u32 = 1 << 0;
    /// Exception level (set while handling an exception).
    pub const EXL: u32 = 1 << 1;
    /// User mode.
    pub const UM: u32 = 1 << 4;
    /// Interrupt mask bits IM7..IM0.
    pub const IM_MASK: u32 = 0xFF00;
    /// Value at reset (MARS): user mode, interrupts enabled, all lines unmasked.
    pub const RESET: u32 = 0x0000_FF11;
}

/// CP0 Cause register bits.
pub mod cause {
    /// Exception occurred in a branch delay slot.
    pub const BD: u32 = 1 << 31;
    /// Pending interrupt bits IP7..IP0.
    pub const IP_MASK: u32 = 0xFF00;
    /// Keyboard (receiver) interrupt line (MARS).
    pub const IP_KEYBOARD: u32 = 1 << 8;
    /// Display (transmitter) interrupt line (MARS).
    pub const IP_DISPLAY: u32 = 1 << 9;
    /// ExcCode field (bits 6..2).
    pub const EXC_CODE_MASK: u32 = 0x7C;
    pub const EXC_CODE_SHIFT: u32 = 2;
}

/// The NaN that floating-point results are stored as (see [`CpuState::set_f32`]).
pub const CANONICAL_NAN_F32: u32 = 0x7fc0_0000;
/// The NaN that double-precision results are stored as (see [`CpuState::set_f64`]).
pub const CANONICAL_NAN_F64: u64 = 0x7ff8_0000_0000_0000;

/// The complete architectural register state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CpuState {
    /// General-purpose registers; `gpr[0]` is always 0.
    pub gpr: [u32; 32],
    pub hi: u32,
    pub lo: u32,
    /// Address of the next instruction to execute.
    pub pc: u32,
    /// Address of the instruction after `pc` (differs from `pc + 4` when `pc`
    /// is in the delay slot of a taken branch).
    pub npc: u32,
    /// The instruction at `pc` is in a branch delay slot.
    pub in_delay_slot: bool,
    /// Coprocessor 0 registers (only BadVAddr, Status, Cause, EPC are modelled).
    pub cp0: [u32; 32],
    /// Coprocessor 1 (FPU) registers as raw bits. A double occupies an even/odd
    /// pair with the low word in the even register.
    pub fpr: [u32; 32],
    /// The eight FPU condition flags, bit *n* = flag *n*.
    pub fcc: u8,
    /// Load-linked bit for `ll`/`sc`.
    pub ll_bit: bool,
}

impl Default for CpuState {
    fn default() -> Self {
        Self::reset(crate::layout::TEXT_BASE)
    }
}

impl CpuState {
    /// Power-on state with execution about to begin at `entry`.
    pub fn reset(entry: u32) -> Self {
        let mut gpr = [0u32; 32];
        gpr[SP] = SP_INIT;
        gpr[GP] = GP_INIT;
        let mut cp0 = [0u32; 32];
        cp0[CP0_STATUS] = status::RESET;
        Self {
            gpr,
            hi: 0,
            lo: 0,
            pc: entry,
            npc: entry.wrapping_add(4),
            in_delay_slot: false,
            cp0,
            fpr: [0; 32],
            fcc: 0,
            ll_bit: false,
        }
    }

    #[inline]
    pub fn reg(&self, i: usize) -> u32 {
        self.gpr[i & 31]
    }

    /// Write a GPR; writes to `$zero` are discarded.
    #[inline]
    pub fn set_reg(&mut self, i: usize, v: u32) {
        if i & 31 != 0 {
            self.gpr[i & 31] = v;
        }
    }

    #[inline]
    pub fn f32(&self, i: usize) -> f32 {
        f32::from_bits(self.fpr[i & 31])
    }

    /// Write a single-precision value. Any NaN is stored as the canonical
    /// quiet NaN `0x7fc00000`: the NaN bits a host FPU produces are not
    /// specified (x86 gives the negative `0xffc00000`), and this is the value
    /// MARS shows, since Java's `Float.floatToIntBits` canonicalises NaN.
    /// (Legacy MIPS hardware would produce `0x7fbfffff`; we follow MARS so
    /// the results agree with it and are the same on every host.) Raw moves
    /// (`mtc1`, `lwc1`, `mov.s`, `abs.s`, `neg.s`) write `fpr` directly and
    /// keep the bits.
    #[inline]
    pub fn set_f32(&mut self, i: usize, v: f32) {
        self.fpr[i & 31] = if v.is_nan() { CANONICAL_NAN_F32 } else { v.to_bits() };
    }

    /// Read the double stored in the pair `$f(i)` (low word) / `$f(i+1)` (high word).
    #[inline]
    pub fn f64(&self, i: usize) -> f64 {
        let i = i & 30;
        f64::from_bits(((self.fpr[i + 1] as u64) << 32) | self.fpr[i] as u64)
    }

    /// Write a double into the pair `$f(i)`/`$f(i+1)`. Any NaN is stored as
    /// the canonical quiet NaN `0x7ff8000000000000`, as in MARS (see
    /// [`CpuState::set_f32`]).
    #[inline]
    pub fn set_f64(&mut self, i: usize, v: f64) {
        let i = i & 30;
        let bits = if v.is_nan() { CANONICAL_NAN_F64 } else { v.to_bits() };
        self.fpr[i] = bits as u32;
        self.fpr[i + 1] = (bits >> 32) as u32;
    }

    #[inline]
    pub fn fcc(&self, cc: usize) -> bool {
        self.fcc & (1 << (cc & 7)) != 0
    }

    #[inline]
    pub fn set_fcc(&mut self, cc: usize, v: bool) {
        if v {
            self.fcc |= 1 << (cc & 7);
        } else {
            self.fcc &= !(1 << (cc & 7));
        }
    }

    /// Jump to `addr` immediately (used for debugging edits and `eret`).
    pub fn set_pc(&mut self, addr: u32) {
        self.pc = addr;
        self.npc = addr.wrapping_add(4);
        self.in_delay_slot = false;
    }
}
