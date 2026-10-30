//! MIPS32 assembler and simulator engine.
//!
//! The crate has no GUI dependencies; the desktop app (`mips-gui`) and the
//! command-line runner (`mips-cli`) are thin front ends over it. See
//! `DESIGN.md` at the repository root for the architecture.

pub mod assembler;
pub mod config;
pub mod cpu;
pub mod docs;
pub mod exceptions;
pub mod history;
pub mod io;
pub mod isa;
pub mod layout;
pub mod machine;
pub mod memory;
pub mod mmio;
pub mod pipeline;
pub mod program;
pub mod syscalls;
pub mod trace;

pub use assembler::{AsmOptions, assemble};
pub use config::MachineConfig;
pub use cpu::CpuState;
pub use exceptions::{Exception, ExceptionCause, RuntimeError};
pub use io::{ConfirmChoice, DialogResponse, IoRequest, MessageKind};
pub use isa::{Instr, Op};
pub use machine::{
    CallFrame, DeepestCall, FrameKind, Goal, Halt, Machine, MachineEvent, MemPreview, Preview, RegSlot, RegTarget,
    RunOutcome, Status, StepOutcome,
};
pub use program::{Diagnostic, Program, Severity, SourceLoc};
