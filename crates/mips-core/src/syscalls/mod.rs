//! MARS-compatible syscall services. OWNED BY: syscalls/devices agent — see
//! DESIGN.md. This file is a stub with the required public API.

use crate::exceptions::{Exception, ExceptionCause};
use crate::history::StepRecord;
use crate::io::IoRequest;
use crate::layout::HEAP_BASE;
use crate::machine::Machine;

/// Mutable state owned by syscall services that must be undoable
/// (snapshotted with [`StepRecord::note_sys`] before the first change in a step).
#[derive(Clone, Debug, PartialEq)]
pub struct SysState {
    /// Next address `sbrk` (syscall 9) will hand out.
    pub heap_ptr: u32,
}

impl SysState {
    pub fn new() -> Self {
        Self { heap_ptr: HEAP_BASE }
    }
}

impl Default for SysState {
    fn default() -> Self {
        Self::new()
    }
}

/// Open files for syscalls 13–16. File effects are not undoable.
#[derive(Debug, Default)]
pub struct FileTable {}

impl FileTable {
    pub fn new() -> Self {
        Self::default()
    }

    /// Close every open file (on reset / reload).
    pub fn close_all(&mut self) {}

    /// Number of currently open files (excluding stdin/stdout/stderr).
    pub fn open_count(&self) -> usize {
        0
    }
}

/// Result of a syscall that did not fail.
#[derive(Clone, Debug, PartialEq)]
pub enum SyscallOutcome {
    /// Done; continue with the next instruction.
    Continue,
    /// Needs user input first. The syscall made NO changes; the machine will
    /// re-execute it once input / a dialog response is available.
    NeedsInput(IoRequest),
    /// Terminate the program with this exit code (syscall 10 → 0, syscall 17 → `$a0`).
    Exit(i32),
    /// Done; the runner should pause for this many milliseconds (syscalls 32, 33).
    Sleep(u32),
}

/// Execute the syscall selected by `$v0`. Errors halt the program (they are
/// never routed to a kernel exception handler).
pub fn handle(m: &mut Machine, rec: &mut StepRecord) -> Result<SyscallOutcome, Exception> {
    let _ = rec;
    let service = m.cpu.reg(crate::isa::registers::V0);
    Err(Exception::new(ExceptionCause::Syscall, format!("syscall {service} is not implemented yet")))
}
