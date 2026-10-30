//! A side-effect-free preview of what the next instruction will do (RC RUNCORE-03).
//!
//! SCAFFOLD declares the types and a stub that previews nothing; CORE-B
//! computes the preview.

use super::Machine;
use crate::exceptions::ExceptionCause;

/// A register the next instruction writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegSlot {
    /// A general-purpose register, `$0`..`$31`.
    Gpr(u8),
    /// A floating-point register, `$f0`..`$f31`.
    Fpr(u8),
    Hi,
    Lo,
    /// A coprocessor 0 register, by number.
    Cp0(u8),
    /// A floating-point condition flag, `0`..`7`.
    Fcc(u8),
}

/// The memory access of the next instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemPreview {
    /// The effective address.
    pub addr: u32,
    /// Bytes accessed (1, 2, 4 or 8).
    pub size: u8,
    /// A store (else a load).
    pub store: bool,
    /// The value stored, or the value the load will read.
    pub value: u64,
}

/// What executing the instruction at the PC would do, computed without
/// changing anything observable.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// The registers written, with their new values.
    pub writes: Vec<(RegSlot, u32)>,
    /// The memory access, if any.
    pub mem: Option<MemPreview>,
    /// For a branch: whether it will be taken.
    pub taken: Option<bool>,
    /// The PC after the instruction.
    pub next_pc: u32,
    /// The exception the instruction will raise, if any.
    pub exception: Option<ExceptionCause>,
    /// For a `syscall`: the service number in `$v0`.
    pub syscall: Option<u32>,
}

impl Machine {
    /// Preview the instruction at the PC. Never changes observable state.
    pub fn preview_next(&mut self) -> Option<Preview> {
        None // stub → CORE-B
    }
}
