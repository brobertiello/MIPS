//! Fault context: what the faulting instruction was doing.

use mips_core::machine::ControlTransfer;
use mips_core::{Machine, SourceLoc};

/// What the faulting instruction was doing (the registers it read, its width, address).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaultContext {
    pub pc: u32,
    pub instruction: Option<String>,
    pub loc: Option<SourceLoc>,
    /// The registers it read.
    pub operands: Vec<u8>,
    /// Access width in bytes.
    pub width: Option<u8>,
    /// (base register, offset) of a load or store.
    pub base_offset: Option<(u8, i32)>,
    pub bad_vaddr: Option<u32>,
    pub last_transfer: Option<ControlTransfer>,
    /// A `break` inside a division pseudo-instruction.
    pub div_pseudo: bool,
}

impl FaultContext {
    /// The context of the runtime error the machine stopped with, if any.
    pub fn from_machine(machine: &Machine) -> Option<FaultContext> {
        // stub → B-REGS
        let _ = machine;
        None
    }
}
