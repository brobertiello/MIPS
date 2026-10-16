//! The simulated computer: CPU + memory + devices + I/O + debugger state.
//!
//! OWNED BY: execution agent — see DESIGN.md. Public field names and method
//! signatures in this file are a contract used by the GUI, CLI and syscalls;
//! keep them. Bodies marked `todo!()` are to be implemented.

use crate::config::MachineConfig;
use crate::cpu::CpuState;
use crate::exceptions::{ExceptionCause, RuntimeError};
use crate::history::History;
use crate::io::{Console, DialogResponse, InputBuffer, IoRequest};
use crate::isa::{Instr, decode};
use crate::memory::Memory;
use crate::program::{Program, SourceLoc};
use crate::syscalls::{FileTable, SysState};
use crate::trace::{Stats, Trace};
use std::collections::BTreeSet;
use std::sync::Arc;

/// Why a program stopped for good.
#[derive(Clone, Debug, PartialEq)]
pub enum Halt {
    /// `exit` (syscall 10, code 0) or `exit2` (syscall 17).
    Exited { code: i32 },
    /// Execution ran past the last instruction of `.text`.
    DroppedOff { pc: u32 },
    /// Unhandled exception or invalid syscall.
    Error(RuntimeError),
}

impl std::fmt::Display for Halt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Halt::Exited { code } => write!(f, "program finished (exit code {code})"),
            Halt::DroppedOff { .. } => write!(f, "program finished running (dropped off bottom)"),
            Halt::Error(e) => write!(f, "{e}"),
        }
    }
}

/// Execution status of the machine.
#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    /// No program loaded.
    Idle,
    /// Loaded and able to execute the instruction at `cpu.pc`.
    Ready,
    /// Blocked in a syscall until the user provides input or answers a dialog.
    WaitingForInput(IoRequest),
    /// Finished or crashed; must be reset to run again (step-back still works).
    Halted(Halt),
}

/// Result of [`Machine::step`].
#[derive(Clone, Debug, PartialEq)]
pub enum StepOutcome {
    /// One instruction executed normally.
    Executed,
    /// The instruction raised an exception (or an interrupt arrived) and control
    /// transferred to the kernel handler at 0x80000180.
    ExceptionTaken(ExceptionCause),
    /// Blocked waiting for input; nothing executed. See [`Status::WaitingForInput`].
    NeedsInput,
    /// A sleep syscall completed; the runner should pause this long.
    Sleep(u32),
    /// The program halted during this step (see [`Status::Halted`]).
    Halted,
    /// Nothing to do: no program loaded, already halted, or still waiting for input.
    NotRunnable,
}

/// Result of [`Machine::run`].
#[derive(Clone, Debug, PartialEq)]
pub enum RunOutcome {
    /// Executed the full instruction budget; still runnable.
    Budget,
    /// Stopped *before* executing the instruction at this breakpoint address.
    Breakpoint(u32),
    NeedsInput,
    Sleep(u32),
    Halted,
    NotRunnable,
}

/// Notable runtime events for the GUI message log / CLI. The GUI drains this.
#[derive(Clone, Debug, PartialEq)]
pub enum MachineEvent {
    /// An exception was taken and execution continued in the kernel handler.
    ExceptionVectored { cause: ExceptionCause, pc: u32, message: String },
    /// The program halted.
    Halted(Halt),
    /// Informational note (e.g. "self-modifying store at 0x...").
    Info(String),
}

pub struct Machine {
    pub cpu: CpuState,
    pub mem: Memory,
    pub config: MachineConfig,
    /// The loaded program (source map, symbols); `None` when idle.
    pub program: Option<Arc<Program>>,
    pub console: Console,
    pub input: InputBuffer,
    pub sys: SysState,
    pub files: FileTable,
    /// Instruction addresses with breakpoints set.
    pub breakpoints: BTreeSet<u32>,
    pub history: History,
    pub trace: Trace,
    pub stats: Stats,
    pub status: Status,
    /// Answer to a pending dialog request, consumed by the syscall when it re-executes.
    pub dialog_response: Option<DialogResponse>,
    /// Byte addresses written by the most recent step (for highlighting).
    pub last_writes: Vec<u32>,
    /// Events since the GUI last drained them.
    pub events: Vec<MachineEvent>,
}

impl Machine {
    pub fn new(config: MachineConfig) -> Self {
        let mut mem = Memory::new();
        mem.allow_text_write = config.self_modifying_code;
        Self {
            cpu: CpuState::default(),
            mem,
            history: History::new(config.history_limit),
            trace: Trace::new(config.trace_capacity),
            config,
            program: None,
            console: Console::default(),
            input: InputBuffer::default(),
            sys: SysState::new(),
            files: FileTable::new(),
            breakpoints: BTreeSet::new(),
            stats: Stats::default(),
            status: Status::Idle,
            dialog_response: None,
            last_writes: Vec::new(),
            events: Vec::new(),
        }
    }

    /// Load an assembled program: clear memory, copy text and data, reset the
    /// registers (`$sp`, `$gp`, Status, PC = entry point), clear console,
    /// input, history, trace and stats, close files. Breakpoints that no longer
    /// point at an instruction are dropped. Status becomes `Ready`.
    pub fn load(&mut self, program: Arc<Program>) {
        let _ = program;
        todo!("execution agent")
    }

    /// Reload the current program from scratch (same as `load` with the same
    /// program). Keeps breakpoints. No-op when idle.
    pub fn reset(&mut self) {
        todo!("execution agent")
    }

    /// Forget the program and return to `Idle`.
    pub fn unload(&mut self) {
        todo!("execution agent")
    }

    /// Apply a new configuration. History/trace limits apply immediately;
    /// `delay_slots` and `start_at_main` take effect on the next load/reset.
    pub fn set_config(&mut self, config: MachineConfig) {
        let _ = config;
        todo!("execution agent")
    }

    pub fn is_runnable(&self) -> bool {
        self.status == Status::Ready
    }

    pub fn is_halted(&self) -> bool {
        matches!(self.status, Status::Halted(_))
    }

    /// Execute exactly one instruction (recording undo history and trace).
    pub fn step(&mut self) -> StepOutcome {
        todo!("execution agent")
    }

    /// Execute up to `max_instructions`. Stops before executing an instruction
    /// whose address has a breakpoint — except the very first instruction of
    /// this call, so that continuing from a breakpoint works.
    pub fn run(&mut self, max_instructions: u64) -> RunOutcome {
        let _ = max_instructions;
        todo!("execution agent")
    }

    /// Undo the most recent step. Returns false if there is nothing to undo.
    pub fn step_back(&mut self) -> bool {
        todo!("execution agent")
    }

    pub fn can_step_back(&self) -> bool {
        !self.history.is_empty()
    }

    /// Provide console input (append `'\n'` for a line). If the machine was
    /// waiting on a console read it becomes `Ready` again.
    pub fn push_input(&mut self, text: &str) {
        let _ = text;
        todo!("execution agent")
    }

    /// Answer a pending dialog request; the machine becomes `Ready`.
    pub fn respond_dialog(&mut self, response: DialogResponse) {
        let _ = response;
        todo!("execution agent")
    }

    /// The pending input request, if the machine is blocked on one.
    pub fn pending_request(&self) -> Option<&IoRequest> {
        match &self.status {
            Status::WaitingForInput(r) => Some(r),
            _ => None,
        }
    }

    /// Toggle a breakpoint; returns true if it is now set.
    pub fn toggle_breakpoint(&mut self, addr: u32) -> bool {
        if self.breakpoints.remove(&addr) {
            false
        } else {
            self.breakpoints.insert(addr);
            true
        }
    }

    /// The decoded instruction at the current PC (without side effects).
    pub fn current_instruction(&self) -> Option<Instr> {
        decode(self.mem.peek_u32(self.cpu.pc))
    }

    /// Source location of the instruction at the current PC.
    pub fn source_loc_at_pc(&self) -> Option<SourceLoc> {
        self.program.as_ref()?.text_at(self.cpu.pc).map(|e| e.loc)
    }

    /// Whether the loaded program contains a kernel exception handler.
    pub fn exception_handler_present(&self) -> bool {
        self.program.as_ref().is_some_and(|p| p.has_exception_handler())
    }

    /// Take the accumulated events.
    pub fn drain_events(&mut self) -> Vec<MachineEvent> {
        std::mem::take(&mut self.events)
    }
}
