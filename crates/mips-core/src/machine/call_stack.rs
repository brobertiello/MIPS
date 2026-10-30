//! The call stack the debugger keeps while a program runs (RB §11.1).
//!
//! SCAFFOLD declares the types and stubs that report an empty stack; CORE-A
//! maintains the frames.

use super::Machine;
use crate::exceptions::ExceptionCause;

/// One activation on the call stack. `main` is implicit and never listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallFrame {
    /// The callee's address (the target of the linking instruction).
    pub entry: u32,
    /// Address of the `jal` / `jalr` / `bal` / `bgezal` / `bltzal` that made the call.
    pub call_site: u32,
    /// The value written to `$ra` (or `rd` for `jalr`).
    pub return_addr: u32,
    /// `$sp` when the call executed.
    pub sp_at_call: u32,
    /// `$a0`..`$a3` at the call.
    pub args: [u32; 4],
    /// A call, or the entry of an exception handler (`eret` pops it).
    pub kind: FrameKind,
}

/// What pushed a [`CallFrame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    /// A linking instruction.
    Call,
    /// An exception or interrupt entering the kernel handler.
    Exception { cause: ExceptionCause },
}

impl Machine {
    /// The frames of the calls in progress, oldest first; `main` is implicit.
    pub fn call_stack(&self) -> &[CallFrame] {
        &[] // stub → CORE-A
    }

    /// Frames not kept because the call stack reached its cap.
    pub fn call_stack_dropped(&self) -> u64 {
        0 // stub → CORE-A
    }
}
