//! The simulated computer: CPU + memory + devices + I/O + debugger state.
//!
//! [`Machine`] ties the pieces together and implements the stepping model of
//! DESIGN.md section 4: fetch, interrupts, exceptions, delay slots, the
//! syscall dispatch, undo history (step-back), the execution trace,
//! statistics and breakpoints. Instruction semantics live in
//! `cpu::exec`.
//!
//! The public field names and method signatures are a contract used by the
//! GUI, the CLI and the syscall services.

pub mod call_stack;
mod code_map;
mod goals;
pub mod preview;
#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;

use crate::config::MachineConfig;
use crate::cpu::exec::{self, Flow, SW_INTERRUPT_LATCH};
use crate::cpu::{CpuState, cause, status};
use crate::exceptions::{Exception, ExceptionCause, RuntimeError};
use crate::history::{History, StepExtra, StepRecord};
use crate::io::{Console, DialogResponse, InputBuffer, IoRequest};
use crate::isa::registers::{self, CP0_BADVADDR, CP0_CAUSE, CP0_EPC, CP0_STATUS, gpr_display};
use crate::isa::{Category, DisasmOptions, Instr, Op, decode, disassemble};
use crate::layout::{EXCEPTION_HANDLER, SP_INIT, Segment, TEXT_BASE};
use crate::memory::{MemError, MemFault, MemUndo, Memory};
use crate::mmio::Devices;
use crate::program::{Program, SourceLoc};
use crate::syscalls::{self, FileTable, SysState, SyscallOutcome};
use crate::trace::{ExecRecord, MemAccess, Stats, Trace};
pub use call_stack::{CallFrame, DeepestCall, FrameKind};
use code_map::CodeMap;
pub use goals::Goal;
pub use preview::{MemPreview, Preview, RegSlot};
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
    /// Blocked waiting for console input or a dialog answer.
    NeedsInput,
    /// A sleep syscall completed; the runner should pause this many milliseconds.
    Sleep(u32),
    /// The program halted (see [`Status::Halted`]).
    Halted,
    /// Nothing to do: no program loaded, already halted, or still waiting for input.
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
    /// `div` / `divu` at `pc` divided by zero: no exception, HI and LO
    /// unchanged, as in MARS (PLAN D49). Pushed once per such execution; see
    /// also [`Machine::last_div_by_zero`]. Never sent as [`MachineEvent::Info`],
    /// so front ends that ignore it (the CLI) print what they always did.
    DivByZero { pc: u32 },
}

/// A register a debugger edit writes (see [`Machine::edit_registers`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegTarget {
    /// A general-purpose register, `$0`..`$31` (writes to `$zero` are discarded).
    Gpr(u8),
    Pc,
    Hi,
    Lo,
    /// A floating-point register, `$f0`..`$f31` (raw bits).
    Fpr(u8),
    /// A floating-point condition flag, `0`..`7` (non-zero sets it).
    Fcc(u8),
    /// A coprocessor 0 register, by number.
    Cp0(u8),
}

/// A completed control transfer: a taken branch, a jump or `eret`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlTransfer {
    /// Address of the branch, jump or `eret`.
    pub from: u32,
    /// Its instruction word.
    pub word: u32,
    /// Where it sent execution (for `jr`/`jalr` the register value, for
    /// `eret` the EPC). With delay slots on, the delay-slot instruction runs
    /// first.
    pub target: u32,
}

/// The whole simulated computer plus debugger state.
pub struct Machine {
    /// Registers.
    pub cpu: CpuState,
    /// Memory and memory-mapped devices.
    pub mem: Memory,
    /// Execution options (see [`Machine::set_config`] for when changes apply).
    pub config: MachineConfig,
    /// The loaded program (source map, symbols); `None` when idle.
    pub program: Option<Arc<Program>>,
    /// Text printed by the program.
    pub console: Console,
    /// Typed console input not yet consumed by the program.
    pub input: InputBuffer,
    /// Undoable syscall state (heap pointer, random generators, ...).
    pub sys: SysState,
    /// Files opened by the file syscalls.
    pub files: FileTable,
    /// Instruction addresses with breakpoints set.
    pub breakpoints: BTreeSet<u32>,
    /// Undo records for step-back, newest last.
    pub history: History,
    /// The most recently executed instructions (for the pipeline view).
    pub trace: Trace,
    /// Counters for the current execution.
    pub stats: Stats,
    /// Whether the machine can run, is blocked, or has halted.
    pub status: Status,
    /// Answer to a pending dialog request, consumed by the syscall when it re-executes.
    pub dialog_response: Option<DialogResponse>,
    /// Byte addresses written by the most recent step (for highlighting).
    pub last_writes: Vec<u32>,
    /// Events since the GUI last drained them.
    pub events: Vec<MachineEvent>,

    // ------------------------------------------------------------ private
    /// Pre-decoded instruction words of the loaded program.
    code: CodeMap,
    /// Set while code may have been modified by self-modifying stores, so the
    /// decode cache is re-synchronised before it is trusted again.
    code_dirty: bool,
    /// `mem.generation()` after the machine's own last change; any other value
    /// means memory was edited from outside (e.g. the GUI's memory panel).
    mem_generation: u64,
    /// One past the last user `.text` word (where execution "drops off").
    user_text_end: u32,
    /// The program has a kernel exception handler at 0x80000180.
    has_handler: bool,
    /// Delay-slot mode of the current run (fixed at load/reset).
    delay_slots: bool,
    /// The most recent taken branch, jump or `eret` (undone by step-back).
    last_transfer: Option<ControlTransfer>,
    /// The debugger's call stack, oldest first (see `call_stack.rs`).
    calls: Vec<CallFrame>,
    /// Frames not pushed because `calls` was full.
    calls_dropped: u64,
    /// Number of [`FrameKind::Call`] frames in `calls`.
    call_depth: usize,
    /// High-water mark of `call_depth` since load or reset.
    deepest: Option<DeepestCall>,
    /// Executions per instruction word, indexed by the code map's flat index.
    exec: Vec<u64>,
    /// The `div` / `divu` that last divided by zero, until HI/LO are written.
    div_by_zero: Option<u32>,
    /// Dialog answers kept by step-back, the next one needed last, replayed
    /// by the next dialog syscalls instead of asking again (RUNCORE-04).
    replay_answers: Vec<DialogResponse>,
}

/// What the fetch stage found at the PC.
enum Fetched {
    /// A valid instruction.
    Instr(Instr),
    /// An instruction word that does not decode (Reserved Instruction).
    Reserved(u32),
    /// The PC is misaligned or in reserved memory (AdEL).
    Fault(Exception),
    /// The PC is one past the end of the user program.
    DroppedOff,
    /// The PC does not point at an instruction.
    NotCode,
}

impl Machine {
    /// A machine with no program loaded (`Status::Idle`).
    pub fn new(config: MachineConfig) -> Self {
        let mut mem = Memory::new();
        mem.allow_text_write = config.self_modifying_code;
        mem.devices.set_key_queue_cap(config.key_queue_cap);
        let mem_generation = mem.generation();
        let mut trace = Trace::new(config.trace_capacity);
        trace.retain_evicted(config.history_limit);
        Self {
            cpu: CpuState::default(),
            mem,
            history: History::new(config.history_limit),
            trace,
            delay_slots: config.delay_slots,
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
            code: CodeMap::default(),
            code_dirty: false,
            mem_generation,
            user_text_end: TEXT_BASE,
            has_handler: false,
            last_transfer: None,
            calls: Vec::new(),
            calls_dropped: 0,
            call_depth: 0,
            deepest: None,
            exec: Vec::new(),
            div_by_zero: None,
            replay_answers: Vec::new(),
        }
    }

    /// Load an assembled program: clear memory and reset the MMIO devices,
    /// copy text and data, reset the registers (`$sp`, `$gp`, Status, PC =
    /// entry point), clear console, input, history, trace, stats and any
    /// pending dialog answer, start with fresh syscall state (heap pointer and
    /// random generators; the generators are seeded from `config.random_seed`
    /// when they are first used) and close files. Breakpoints that no longer
    /// point at an instruction are dropped. Status becomes `Ready`. The call
    /// stack, execution counts, division-by-zero marker and dialog answers
    /// kept for replay start afresh, and the keyboard takes
    /// `config.key_queue_cap`.
    ///
    /// With `config.program_args`, the arguments are placed on the stack and
    /// passed in `$a0` (argc) and `$a1` (argv), see
    /// [`Machine::program_args_layout`].
    pub fn load(&mut self, program: Arc<Program>) {
        self.mem.clear();
        self.mem.allow_text_write = self.config.self_modifying_code;
        self.mem.devices.set_key_queue_cap(self.config.key_queue_cap);
        for entry in &program.text {
            self.mem.load_image(entry.addr, &entry.word.to_le_bytes());
        }
        for chunk in &program.data {
            self.mem.load_image(chunk.addr, &chunk.bytes);
        }
        self.cpu = CpuState::reset(program.entry_point(self.config.start_at_main));
        self.place_program_args();
        self.delay_slots = self.config.delay_slots;
        self.code = CodeMap::build(&program);
        self.code_dirty = false;
        self.user_text_end = program.user_text_range().map_or(TEXT_BASE, |(_, end)| end);
        self.has_handler = program.has_exception_handler();
        self.breakpoints.retain(|&addr| program.text_at(addr).is_some());
        self.clear_run_state();
        self.status = Status::Ready;
        self.mem_generation = self.mem.generation();
        self.program = Some(program);
    }

    /// Reload the current program from scratch (same as `load` with the same
    /// program). Keeps breakpoints. No-op when idle.
    pub fn reset(&mut self) {
        if let Some(program) = self.program.clone() {
            self.load(program);
        }
    }

    /// Forget the program and return to `Idle`. Memory, registers, console,
    /// history, trace and statistics are cleared; breakpoints are kept so that
    /// re-assembling the same source restores them.
    pub fn unload(&mut self) {
        self.program = None;
        self.mem.clear();
        self.mem.allow_text_write = self.config.self_modifying_code;
        self.mem.devices.set_key_queue_cap(self.config.key_queue_cap);
        self.cpu = CpuState::default();
        self.delay_slots = self.config.delay_slots;
        self.code = CodeMap::default();
        self.code_dirty = false;
        self.user_text_end = TEXT_BASE;
        self.has_handler = false;
        self.clear_run_state();
        self.status = Status::Idle;
        self.mem_generation = self.mem.generation();
    }

    /// Apply a new configuration. History/trace limits, self-modifying code
    /// and the key queue cap apply immediately; `delay_slots`,
    /// `start_at_main` and `program_args` take effect on the next load/reset.
    pub fn set_config(&mut self, config: MachineConfig) {
        self.history.set_limit(config.history_limit);
        self.mem.devices.set_key_queue_cap(config.key_queue_cap);
        self.trace.set_capacity(config.trace_capacity);
        // Step-back restores trace records pushed out of the ring, for as
        // many steps as can be undone.
        self.trace.retain_evicted(config.history_limit);
        if self.mem.allow_text_write != config.self_modifying_code {
            self.mem.allow_text_write = config.self_modifying_code;
            self.code_dirty = true;
        }
        self.config = config;
    }

    /// Whether branch delay slots are modelled for the current run. This is
    /// `config.delay_slots` as it was at the last load/reset.
    pub fn delay_slots_active(&self) -> bool {
        self.delay_slots
    }

    pub fn is_runnable(&self) -> bool {
        self.status == Status::Ready
    }

    pub fn is_halted(&self) -> bool {
        matches!(self.status, Status::Halted(_))
    }

    /// Execute exactly one instruction (recording undo history and trace).
    ///
    /// A pending interrupt is taken instead of executing an instruction (and
    /// counts as a step of its own). A syscall that has to wait for input
    /// undoes the whole step (including the device tick) and records nothing:
    /// the machine is exactly as before, except that the status is
    /// `WaitingForInput`, and the syscall runs again once input arrives.
    /// Every halt pushes exactly one [`MachineEvent::Halted`].
    pub fn step(&mut self) -> StepOutcome {
        if !matches!(self.status, Status::Ready) {
            return StepOutcome::NotRunnable;
        }
        self.sync_code_cache();

        let mut rec = StepRecord::new(self.cpu, self.stats, Status::Ready);
        rec.last_transfer = self.last_transfer;
        self.mem.begin_log();
        self.mem.tick_devices();
        self.mirror_interrupt_lines();
        if self.has_handler && interrupt_pending(&self.cpu) {
            return self.take_interrupt(rec);
        }

        let pc = self.cpu.pc;
        let in_delay_slot = self.cpu.in_delay_slot;
        let ins = match self.fetch(pc) {
            Fetched::Instr(ins) => ins,
            Fetched::Reserved(word) => {
                let e = Exception::new(
                    ExceptionCause::ReservedInstruction,
                    format!("reserved instruction: 0x{word:08x} is not a valid MIPS32 instruction"),
                );
                return self.raise(rec, pc, word, None, None, in_delay_slot, e);
            }
            Fetched::Fault(mut e) => {
                e.message.push_str(&self.arrival_note(pc));
                return self.fetch_fault(rec, e);
            }
            Fetched::DroppedOff => return self.halt_without_executing(rec, Halt::DroppedOff { pc }),
            Fetched::NotCode => {
                let error = RuntimeError {
                    pc,
                    cause: None,
                    bad_addr: None,
                    message: format!("attempt to execute non-instruction at 0x{pc:08x}{}", self.arrival_note(pc)),
                };
                return self.halt_without_executing(rec, Halt::Error(error));
            }
        };

        let link = pc.wrapping_add(if self.delay_slots { 8 } else { 4 });
        // A silent division by zero (D49), detected before executing: HI and
        // LO stay unchanged, so the result would not show it.
        let div_by_zero = matches!(ins.op, Op::Div | Op::Divu) && self.cpu.reg(ins.rt()) == 0;
        let mut access = None;
        let flow = match exec::execute(&mut self.cpu, &mut self.mem, ins, pc, link, &mut access) {
            Ok(Flow::Syscall) => return self.syscall(rec, ins, in_delay_slot),
            Ok(flow) => flow,
            Err(e) => return self.raise(rec, pc, ins.word, Some(ins.op), access, in_delay_slot, e),
        };

        let taken = self.advance(flow);
        if taken {
            let target = match flow {
                Flow::Branch { target, .. } | Flow::Jump(target) => target,
                // `eret` continues at EPC immediately.
                _ => self.cpu.pc,
            };
            self.last_transfer = Some(ControlTransfer { from: pc, word: ins.word, target });
        }
        if flow != Flow::Next {
            self.track_control(&mut rec, ins.op, pc, flow);
        } else if in_delay_slot && self.delay_slots {
            self.arrive(&mut rec, pc);
        }
        if div_by_zero || self.div_by_zero.is_some() {
            self.track_div_by_zero(&mut rec, ins.op, pc, div_by_zero);
        }
        count_category(&mut self.stats, ins.op, taken);
        self.stats.instructions += 1;
        let trace = ExecRecord {
            seq: rec.stats.instructions,
            pc,
            word: ins.word,
            op: Some(ins.op),
            mem: access,
            taken,
            next_pc: self.cpu.pc,
            in_delay_slot,
            exception: None,
        };
        self.finish_step(rec, Some(trace));
        StepOutcome::Executed
    }

    /// Execute up to `max_instructions`. Stops before executing an instruction
    /// whose address has a breakpoint — except the very first instruction of
    /// this call, so that continuing from a breakpoint works.
    pub fn run(&mut self, max_instructions: u64) -> RunOutcome {
        if !self.is_runnable() {
            return RunOutcome::NotRunnable;
        }
        for i in 0..max_instructions {
            if i > 0 && !self.breakpoints.is_empty() && self.breakpoints.contains(&self.cpu.pc) {
                return RunOutcome::Breakpoint(self.cpu.pc);
            }
            match self.step() {
                StepOutcome::Executed | StepOutcome::ExceptionTaken(_) => {}
                StepOutcome::NeedsInput => return RunOutcome::NeedsInput,
                StepOutcome::Sleep(ms) => return RunOutcome::Sleep(ms),
                StepOutcome::Halted => return RunOutcome::Halted,
                StepOutcome::NotRunnable => return RunOutcome::NotRunnable,
            }
        }
        RunOutcome::Budget
    }

    /// Undo the most recent step. Returns false if there is nothing to undo.
    ///
    /// Restores registers, statistics, status, memory and devices, syscall
    /// state, console output and consumed input, the call stack, execution
    /// counts and division-by-zero marker, and removes the step's trace
    /// entry. A dialog answer the step consumed is kept and replayed by the
    /// next dialog syscall (RUNCORE-04). Works from `Halted` and while waiting
    /// for input. File effects (syscalls 13–16) cannot be undone.
    ///
    /// A debugger edit ([`Machine::edit_registers`], [`Machine::edit_memory`])
    /// is undone like a step, newest first: its registers, memory and
    /// division-by-zero marker are restored, and nothing else changes.
    ///
    /// Halts that execute nothing (dropping off the end of the program,
    /// jumping to a non-instruction, a fetch address error without a handler)
    /// are not recorded, so the first step-back after them returns to
    /// `Ready` *and* undoes the last executed instruction.
    pub fn step_back(&mut self) -> bool {
        let Some(rec) = self.history.pop() else {
            return false;
        };
        let StepRecord {
            cpu,
            stats,
            status,
            mem,
            sys,
            console_len,
            input_consumed,
            traced,
            last_transfer,
            edit,
            calls,
            extra,
        } = rec;
        if traced && let Some(i) = self.code.index(cpu.pc) {
            self.exec[i] = self.exec[i].saturating_sub(1);
        }
        self.cpu = cpu;
        self.last_writes.clear();
        self.last_writes.extend(mem.bytes.iter().map(|&(addr, _)| addr));
        normalize_addresses(&mut self.last_writes);
        self.rollback_memory(mem);
        self.undo_calls(calls);
        if let Some(extra) = extra {
            let StepExtra { dialog, div_by_zero } = *extra;
            if let Some(before) = div_by_zero {
                self.div_by_zero = before;
            }
            if let Some(answer) = dialog {
                self.replay_answers.push(answer);
            }
        }
        if edit {
            return true;
        }
        self.stats = stats;
        self.status = status;
        self.last_transfer = last_transfer;
        if let Some(sys) = sys {
            self.sys = *sys;
        }
        if let Some(len) = console_len {
            self.console.truncate(len);
        }
        if !input_consumed.is_empty() {
            self.input.unread(&input_consumed);
        }
        if traced {
            self.trace.pop();
        }
        self.dialog_response = None;
        true
    }

    pub fn can_step_back(&self) -> bool {
        !self.history.is_empty()
    }

    /// Provide console input (append `'\n'` for a line). If the machine was
    /// waiting on a console read it becomes `Ready` again. New input means the
    /// run no longer follows the one stepped back over, so dialog answers kept
    /// for replay are dropped.
    pub fn push_input(&mut self, text: &str) {
        if !text.is_empty() {
            self.replay_answers.clear();
        }
        self.input.push(text);
        if matches!(&self.status, Status::WaitingForInput(req) if req.is_console()) {
            self.status = Status::Ready;
        }
    }

    /// Declare that no more console input will ever arrive (for batch front
    /// ends such as the CLI with scripted or piped input). From now on console
    /// reads use whatever is buffered instead of waiting: a final line without
    /// `'\n'` counts as a line, `read` on fd 0 returns 0, `read_string` stores
    /// an empty string and the other reads halt with an "end of input" error
    /// (see [`FileTable::set_stdin_eof`]). A machine blocked on a console read
    /// becomes `Ready`, so the read runs again and sees the end of input.
    /// The flag survives [`Machine::load`] and [`Machine::reset`].
    pub fn end_input(&mut self) {
        self.files.set_stdin_eof(true);
        if matches!(&self.status, Status::WaitingForInput(req) if req.is_console()) {
            self.status = Status::Ready;
        }
    }

    /// Answer a pending dialog request; the machine becomes `Ready`.
    /// Ignored when the machine is not waiting for a dialog. An answer that
    /// differs from the next one kept for replay drops the replay answers (an
    /// equal one takes that answer's place).
    pub fn respond_dialog(&mut self, response: DialogResponse) {
        if matches!(&self.status, Status::WaitingForInput(req) if !req.is_console()) {
            if self.replay_answers.last() == Some(&response) {
                self.replay_answers.pop();
            } else {
                self.replay_answers.clear();
            }
            self.dialog_response = Some(response);
            self.status = Status::Ready;
        }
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

    /// The most recent taken branch, jump or `eret` of this run (step-back
    /// restores the previous one), e.g. to show where execution came from.
    pub fn last_transfer(&self) -> Option<ControlTransfer> {
        self.last_transfer
    }

    /// Where the program arguments (`config.program_args`) are placed by
    /// `load`/`reset`, for a run with `args`: `None` without arguments.
    ///
    /// As in MARS and SPIM, `$sp` points at a word holding argc, followed by
    /// the argv array (argc string pointers and a NULL word) at `$sp + 4`; the
    /// strings themselves (Latin-1 bytes, each NUL-terminated, in order) lie
    /// just below the initial stack pointer, so the whole area is above the
    /// new `$sp` and the program's own stack grows below it. `$sp` is 8-byte
    /// aligned.
    pub fn program_args_layout(args: &[String]) -> Option<ProgramArgsLayout> {
        if args.is_empty() {
            return None;
        }
        let strings: u32 = args.iter().map(|a| a.chars().count() as u32 + 1).sum();
        let strings_start = SP_INIT.wrapping_sub(strings);
        let argv_words = args.len() as u32 + 1;
        let sp = (strings_start & !3).wrapping_sub(4 * argv_words + 4) & !7;
        Some(ProgramArgsLayout { sp, argv: sp + 4, strings: strings_start })
    }

    // ================================================================ internals

    /// Store `config.program_args` as described by
    /// [`Machine::program_args_layout`] and set `$a0`, `$a1` and `$sp`. Loading
    /// bypasses the undo journal, like the program image.
    fn place_program_args(&mut self) {
        let Some(layout) = Self::program_args_layout(&self.config.program_args) else { return };
        let argc = self.config.program_args.len() as u32;
        let mut pointers = Vec::with_capacity(self.config.program_args.len() + 1);
        let mut addr = layout.strings;
        for arg in &self.config.program_args {
            pointers.push(addr);
            let mut bytes = latin1_bytes(arg);
            bytes.push(0);
            self.mem.load_image(addr, &bytes);
            addr += bytes.len() as u32;
        }
        pointers.push(0);
        let words: Vec<u8> = std::iter::once(argc).chain(pointers).flat_map(u32::to_le_bytes).collect();
        self.mem.load_image(layout.sp, &words);
        self.cpu.set_reg(registers::SP, layout.sp);
        self.cpu.set_reg(registers::A0, argc);
        self.cpu.set_reg(registers::A1, layout.argv);
    }

    /// Explain how execution reached `pc`, which holds no instruction (or
    /// cannot be fetched), for the error message: the jump that led there,
    /// with a hint for the classic mistake of ending `main` with `jr $ra`, or
    /// the instruction that execution ran on from. Empty when neither applies
    /// (e.g. the PC was edited in the debugger).
    fn arrival_note(&self, pc: u32) -> String {
        if let Some(t) = self.last_transfer.filter(|t| t.target == pc) {
            let program = self.program.as_deref();
            let ins = decode(t.word);
            let text = program
                .and_then(|p| p.text_at(t.from))
                .filter(|e| e.word == t.word && !e.source.is_empty())
                .map(|e| e.source.clone())
                .or_else(|| ins.map(|i| disassemble(&i, t.from, &DisasmOptions::default())))
                .unwrap_or_else(|| format!("0x{:08x}", t.word));
            let line = program.and_then(|p| describe_line(p, t.from)).unwrap_or_default();
            let with = if line.is_empty() { " with" } else { ", with" };
            let (verb, register) = match ins.map(|i| (i.op, i.rs())) {
                Some((Op::Jr | Op::Jalr, rs)) => {
                    ("jumped", format!("{with} {} = 0x{:08x}", gpr_display(rs, true), t.target))
                }
                Some((Op::Eret, _)) => ("returned", format!("{with} EPC = 0x{:08x}", t.target)),
                _ => ("jumped", String::new()),
            };
            let hint = match ins {
                Some(i) if i.op == Op::Jr && i.rs() == registers::RA && t.target == 0 => {
                    " - did main return with jr $ra instead of calling exit (syscall 10)?"
                }
                _ => "",
            };
            return format!(" ({verb} here from '{text}' at 0x{:08x}{line}{register}{hint})", t.from);
        }
        let previous = pc.wrapping_sub(4);
        if pc >= TEXT_BASE + 4 && pc & 3 == 0 && self.is_executable(previous) {
            let hint = if Segment::of(pc) == Segment::KText { " - end the exception handler with eret" } else { "" };
            return format!(" (execution ran past the last instruction, at 0x{previous:08x}{hint})");
        }
        String::new()
    }

    /// A clearer message for a `break` that belongs to the expansion of a
    /// pseudo-instruction that checks with `break`: `div`/`divu`/`rem`/`remu`
    /// with a register divisor (division by zero) and `mulo`/`mulou`
    /// (overflow), so the message names the student's statement rather than
    /// a `break` they never wrote. The exception cause stays Breakpoint.
    fn explain_break(&self, pc: u32, e: &mut Exception) {
        let Some(entry) = self.program.as_deref().and_then(|p| p.text_at(pc)) else { return };
        if !entry.is_expanded() || entry.word != self.mem.peek_u32(pc) {
            return;
        }
        let source = entry.source.as_str();
        let (mnemonic, operands) = source.split_once(' ').unwrap_or((source, ""));
        let operands: Vec<&str> = operands.split(',').map(str::trim).collect();
        e.message = match mnemonic.to_ascii_lowercase().as_str() {
            "div" | "divu" | "rem" | "remu" => match operands.as_slice() {
                [_, _, divisor] => format!("division by zero in '{source}' (the divisor {divisor} is 0)"),
                _ => format!("division by zero in '{source}'"),
            },
            "mulo" => {
                format!("arithmetic overflow in '{source}' (the product does not fit in a signed 32-bit register)")
            }
            "mulou" => format!("arithmetic overflow in '{source}' (the product does not fit in 32 bits)"),
            _ => return,
        };
    }

    /// Reset everything that belongs to one execution of a program.
    fn clear_run_state(&mut self) {
        self.last_transfer = None;
        self.clear_calls();
        self.exec.clear();
        self.exec.resize(self.code.len(), 0);
        self.div_by_zero = None;
        self.replay_answers.clear();
        self.console.clear();
        self.input.clear();
        self.sys = SysState::new();
        self.files.close_all();
        self.history.clear();
        self.trace.clear();
        self.stats = Stats::default();
        self.dialog_response = None;
        self.last_writes.clear();
    }

    /// Bring the decode cache up to date if memory may have changed behind
    /// the CPU's back. With self-modifying code on, instructions are always
    /// read from memory, so the cache is only re-synchronised once that mode
    /// is switched off again.
    #[inline]
    fn sync_code_cache(&mut self) {
        if self.mem.allow_text_write {
            self.code_dirty = true;
        } else if self.code_dirty || self.mem.generation() != self.mem_generation {
            self.code.refresh(&self.mem);
            self.code_dirty = false;
        }
    }

    /// Cause.IP mirrors the device interrupt lines, ORed with the software
    /// interrupt bits written by `mtc0`.
    #[inline]
    fn mirror_interrupt_lines(&mut self) {
        let lines = self.mem.devices.interrupt_lines() | self.cpu.cp0[SW_INTERRUPT_LATCH];
        let c = &mut self.cpu.cp0[CP0_CAUSE];
        *c = (*c & !cause::IP_MASK) | (lines & cause::IP_MASK);
    }

    /// Fetch stage (DESIGN 4.2). Whether the PC holds an instruction is
    /// decided by [`Machine::is_executable`], the one implementation of that
    /// rule (views use it too).
    #[inline]
    fn fetch(&mut self, pc: u32) -> Fetched {
        if pc & 3 != 0 || pc < TEXT_BASE {
            return Fetched::Fault(fetch_address_error(pc));
        }
        if !self.is_executable(pc) {
            return if pc == self.user_text_end { Fetched::DroppedOff } else { Fetched::NotCode };
        }
        if !self.mem.allow_text_write
            && let Some(w) = self.code.get(pc)
        {
            // The decode cache holds exactly the program's words, up to date.
            return match w.instr() {
                Some(ins) => Fetched::Instr(ins),
                None => Fetched::Reserved(w.word),
            };
        }
        // Self-modifying code: words come from memory (a zero word is a `nop`).
        match self.mem.fetch(pc) {
            Ok(word) => match decode(word) {
                Some(ins) => Fetched::Instr(ins),
                None => Fetched::Reserved(word),
            },
            Err(_) => Fetched::Fault(fetch_address_error(pc)),
        }
    }

    /// Update `pc`/`npc`/`in_delay_slot` after an instruction completed.
    /// Returns whether control was transferred (branch taken, jump, `eret`).
    #[inline]
    fn advance(&mut self, flow: Flow) -> bool {
        let cpu = &mut self.cpu;
        let (redirects, taken, target) = match flow {
            Flow::Next | Flow::Syscall => (false, false, 0),
            Flow::Branch { taken, target } => (true, taken, target),
            Flow::Jump(target) => (true, true, target),
            Flow::Eret => {
                // No delay slot: continue at EPC immediately.
                cpu.set_pc(cpu.cp0[CP0_EPC]);
                return true;
            }
        };
        if self.delay_slots {
            let next = cpu.npc;
            cpu.pc = next;
            cpu.npc = if taken { target } else { next.wrapping_add(4) };
            // The instruction after any branch or jump runs in its delay slot.
            cpu.in_delay_slot = redirects;
        } else if taken {
            cpu.set_pc(target);
        } else {
            let next = cpu.npc;
            cpu.set_pc(next);
        }
        taken
    }

    /// Enter the kernel exception handler (DESIGN 4.6).
    fn enter_exception(&mut self, exc: ExceptionCause, bad_addr: Option<u32>) {
        self.record_exception(exc, bad_addr);
        self.cpu.set_pc(EXCEPTION_HANDLER);
    }

    /// Record an exception in CP0 without transferring control: Cause.ExcCode
    /// and Cause.BD, EPC (the faulting instruction, or the branch when it is
    /// in a delay slot), BadVAddr for address errors and Status.EXL; the link
    /// bit is cleared. Unhandled exceptions are recorded too before the
    /// machine halts, as MARS does, so the Coprocessor 0 registers show what
    /// went wrong.
    fn record_exception(&mut self, exc: ExceptionCause, bad_addr: Option<u32>) {
        let cpu = &mut self.cpu;
        let in_delay_slot = cpu.in_delay_slot;
        let mut c = cpu.cp0[CP0_CAUSE] & !(cause::EXC_CODE_MASK | cause::BD);
        c |= (exc.code() << cause::EXC_CODE_SHIFT) & cause::EXC_CODE_MASK;
        if in_delay_slot {
            c |= cause::BD;
        }
        cpu.cp0[CP0_CAUSE] = c;
        // In a delay slot EPC points at the branch, so `eret` re-executes it.
        cpu.cp0[CP0_EPC] = if in_delay_slot { cpu.pc.wrapping_sub(4) } else { cpu.pc };
        if let Some(addr) = bad_addr {
            cpu.cp0[CP0_BADVADDR] = addr;
        }
        cpu.cp0[CP0_STATUS] |= status::EXL;
        cpu.ll_bit = false;
    }

    /// Take a pending interrupt instead of executing an instruction.
    fn take_interrupt(&mut self, mut rec: StepRecord) -> StepOutcome {
        let pc = self.cpu.pc;
        let message = describe_interrupt(&self.cpu);
        self.enter_exception(ExceptionCause::Interrupt, None);
        self.push_exception(&mut rec, pc, ExceptionCause::Interrupt);
        self.stats.interrupts += 1;
        self.events.push(MachineEvent::ExceptionVectored { cause: ExceptionCause::Interrupt, pc, message });
        self.finish_step(rec, None);
        StepOutcome::ExceptionTaken(ExceptionCause::Interrupt)
    }

    /// An executed instruction raised `e`: vector to the handler or halt.
    #[allow(clippy::too_many_arguments)]
    fn raise(
        &mut self,
        mut rec: StepRecord,
        pc: u32,
        word: u32,
        op: Option<Op>,
        mem: Option<MemAccess>,
        in_delay_slot: bool,
        mut e: Exception,
    ) -> StepOutcome {
        if e.cause == ExceptionCause::Breakpoint {
            self.explain_break(pc, &mut e);
        }
        self.stats.instructions += 1;
        self.stats.exceptions += 1;
        let cause = e.cause;
        let mut trace = ExecRecord {
            seq: rec.stats.instructions,
            pc,
            word,
            op,
            mem,
            taken: false,
            next_pc: pc,
            in_delay_slot,
            exception: Some(cause),
        };
        let outcome = if self.has_handler {
            self.enter_exception(cause, e.bad_addr);
            self.push_exception(&mut rec, pc, cause);
            trace.next_pc = self.cpu.pc;
            self.events.push(MachineEvent::ExceptionVectored { cause, pc, message: e.message });
            StepOutcome::ExceptionTaken(cause)
        } else {
            self.record_exception(cause, e.bad_addr);
            self.halt(Halt::Error(RuntimeError::from_exception(pc, &e)));
            StepOutcome::Halted
        };
        self.finish_step(rec, Some(trace));
        outcome
    }

    /// The fetch itself failed (misaligned or reserved PC): AdEL without an
    /// executed instruction, so nothing is traced.
    fn fetch_fault(&mut self, mut rec: StepRecord, e: Exception) -> StepOutcome {
        let pc = self.cpu.pc;
        if !self.has_handler {
            // Nothing executed, so the step is not recorded; CP0 is updated
            // after the rollback so that it shows the fault. The previous
            // history record restores CP0 when that instruction is undone.
            self.abandon_step(rec);
            self.last_writes.clear();
            self.record_exception(e.cause, e.bad_addr);
            self.halt(Halt::Error(RuntimeError::from_exception(pc, &e)));
            return StepOutcome::Halted;
        }
        self.stats.exceptions += 1;
        let cause = e.cause;
        self.enter_exception(cause, e.bad_addr);
        self.push_exception(&mut rec, pc, cause);
        self.events.push(MachineEvent::ExceptionVectored { cause, pc, message: e.message });
        self.finish_step(rec, None);
        StepOutcome::ExceptionTaken(cause)
    }

    /// Dispatch a `syscall` instruction to the syscall services.
    fn syscall(&mut self, mut rec: StepRecord, ins: Instr, in_delay_slot: bool) -> StepOutcome {
        let pc = self.cpu.pc;
        let mut exception = None;
        let outcome = match syscalls::handle(self, &mut rec) {
            Ok(SyscallOutcome::NeedsInput(request)) => {
                // Leave everything exactly as before the step; the syscall is
                // executed again once input (or a dialog answer) is available.
                self.abandon_step(rec);
                self.status = Status::WaitingForInput(request);
                return StepOutcome::NeedsInput;
            }
            Ok(SyscallOutcome::Continue) => {
                self.advance(Flow::Next);
                StepOutcome::Executed
            }
            Ok(SyscallOutcome::Sleep(ms)) => {
                self.advance(Flow::Next);
                StepOutcome::Sleep(ms)
            }
            Ok(SyscallOutcome::Exit(code)) => {
                self.advance(Flow::Next);
                self.halt(Halt::Exited { code });
                StepOutcome::Halted
            }
            // Syscall errors always halt; they are never routed to a handler.
            // CP0 records them like any other unhandled exception (MARS sets
            // the registers for syscall exceptions too), so the Coprocessor 0
            // registers explain the halt. The PC has not advanced, so EPC is
            // the syscall; step-back restores CP0 from the record.
            Err(e) => {
                exception = Some(e.cause);
                self.record_exception(e.cause, e.bad_addr);
                self.halt(Halt::Error(RuntimeError::from_exception(pc, &e)));
                StepOutcome::Halted
            }
        };

        if in_delay_slot && exception.is_none() && self.delay_slots {
            self.arrive(&mut rec, pc);
        }
        self.stats.instructions += 1;
        self.stats.syscalls += 1;
        let trace = ExecRecord {
            seq: rec.stats.instructions,
            pc,
            word: ins.word,
            op: Some(ins.op),
            mem: None,
            taken: false,
            next_pc: self.cpu.pc,
            in_delay_slot,
            exception,
        };
        self.finish_step(rec, Some(trace));
        outcome
    }

    /// Halt for a reason that involves no executed instruction (dropped off
    /// the end, non-instruction). The step's side effects (device tick,
    /// Cause mirror) are undone and nothing is recorded, so step-back from
    /// here undoes the last real instruction.
    fn halt_without_executing(&mut self, rec: StepRecord, halt: Halt) -> StepOutcome {
        self.abandon_step(rec);
        self.last_writes.clear();
        self.halt(halt);
        StepOutcome::Halted
    }

    /// Roll back everything done since the step started, without recording
    /// it: the memory/device journal (including the step's device tick), the
    /// registers (including the Cause mirror), statistics, syscall state,
    /// console output and consumed input. Nothing is traced or pushed to the
    /// history and `last_writes` keeps describing the previous step.
    fn abandon_step(&mut self, rec: StepRecord) {
        let undo = self.mem.end_log();
        if !undo.is_empty() {
            self.rollback_memory(undo);
        }
        self.cpu = rec.cpu;
        self.stats = rec.stats;
        self.last_transfer = rec.last_transfer;
        // Nothing that ends here has changed the call stack or the
        // division-by-zero marker; undo them anyway, so a future path cannot
        // leave them inconsistent.
        self.undo_calls(rec.calls);
        if let Some(before) = rec.extra.as_ref().and_then(|x| x.div_by_zero) {
            self.div_by_zero = before;
        }
        // The syscall contract says nothing changes before `NeedsInput`, but
        // restore defensively so a waiting machine is always consistent.
        if let Some(sys) = rec.sys {
            self.sys = *sys;
        }
        if let Some(len) = rec.console_len {
            self.console.truncate(len);
        }
        if !rec.input_consumed.is_empty() {
            self.input.unread(&rec.input_consumed);
        }
        self.mem_generation = self.mem.generation();
    }

    /// Undo a step's memory and device effects, keeping the decode cache
    /// honest: it must be re-read if memory was edited from outside since the
    /// machine's last change (a debugger edit made before this step-back),
    /// or if the rollback itself puts code bytes back (a self-modifying store
    /// undone after self-modifying code was switched off).
    fn rollback_memory(&mut self, undo: MemUndo) {
        if self.mem.generation() != self.mem_generation || undo.bytes.iter().any(|&(a, _)| Segment::of(a).is_code()) {
            self.code_dirty = true;
        }
        self.mem.rollback(undo);
        self.mem_generation = self.mem.generation();
    }

    /// Complete a recorded step: collect the memory journal, update
    /// `last_writes`, push the trace entry and the undo record.
    fn finish_step(&mut self, mut rec: StepRecord, trace: Option<ExecRecord>) {
        rec.mem = self.mem.end_log();
        self.last_writes.clear();
        self.last_writes.extend(rec.mem.bytes.iter().map(|&(addr, _)| addr));
        if let Some(t) = trace {
            if let Some(i) = self.code.index(t.pc) {
                self.exec[i] += 1;
            }
            // Device registers are not byte-journaled; report MMIO stores directly.
            if let Some(MemAccess { addr, size, store: true }) = t.mem
                && t.exception.is_none()
                && Devices::contains(addr)
            {
                self.last_writes.extend((0..size as u32).map(|i| addr.wrapping_add(i)));
            }
            self.trace.push(t);
            rec.traced = true;
        }
        normalize_addresses(&mut self.last_writes);
        if self.mem.allow_text_write
            && let Some(&addr) = self.last_writes.iter().find(|&&a| Segment::of(a).is_code())
        {
            self.events.push(MachineEvent::Info(format!(
                "self-modifying code: the instruction at 0x{:08x} stored into code at 0x{:08x}",
                rec.cpu.pc,
                addr & !3
            )));
        }
        // A record dropped from a full history (or every record, with
        // history off) donates its journal buffer to the next step.
        if let Some(old) = self.history.push(rec) {
            self.mem.recycle_log(old.mem);
        }
        self.mem_generation = self.mem.generation();
    }

    fn halt(&mut self, halt: Halt) {
        self.events.push(MachineEvent::Halted(halt.clone()));
        self.status = Status::Halted(halt);
    }
}

/// Debugger views and edits (PLAN §3 C17).
impl Machine {
    /// How many times the instruction at `addr` has executed since the last
    /// load or reset; 0 where the program has no instruction (including any
    /// address that is not word-aligned). An instruction that raised an
    /// exception counts, as in `stats.instructions`; an interrupt taken
    /// instead of an instruction does not. Step-back takes the execution back.
    pub fn exec_count(&self, addr: u32) -> u64 {
        if addr & 3 != 0 {
            return 0;
        }
        self.code.index(addr).map_or(0, |i| self.exec[i])
    }

    /// `(address, count)` for every instruction of the program that has
    /// executed since the last load or reset, by ascending address.
    pub fn exec_counts(&self) -> impl Iterator<Item = (u32, u64)> + '_ {
        self.code.addresses().zip(self.exec.iter().copied()).filter(|&(_, n)| n > 0)
    }

    /// Debugger edit of registers, as one undoable record (no record when
    /// the history limit is 0): step-back undoes the newest edit before any
    /// instruction. Statistics, the trace and the status are not touched. An
    /// edit of HI or LO ends the [`Machine::last_div_by_zero`] mark.
    pub fn edit_registers(&mut self, edits: &[(RegTarget, u32)]) {
        if edits.is_empty() {
            return;
        }
        let mut rec = self.edit_record();
        let cpu = &mut self.cpu;
        for &(target, value) in edits {
            match target {
                RegTarget::Gpr(i) => cpu.set_reg(usize::from(i), value),
                RegTarget::Pc => cpu.set_pc(value),
                RegTarget::Hi => cpu.hi = value,
                RegTarget::Lo => cpu.lo = value,
                RegTarget::Fpr(i) => cpu.fpr[usize::from(i) & 31] = value,
                RegTarget::Fcc(cc) => cpu.set_fcc(usize::from(cc), value != 0),
                RegTarget::Cp0(i) => cpu.cp0[usize::from(i) & 31] = value,
            }
        }
        if edits.iter().any(|(t, _)| matches!(t, RegTarget::Hi | RegTarget::Lo)) {
            self.set_div_by_zero(rec.as_mut(), None);
        }
        self.push_edit(rec);
    }

    /// Debugger edit of the bytes from `addr` on, as one undoable record (no
    /// record when the history limit is 0). No checks: any address can be
    /// written, device registers included (with their usual side effects,
    /// which step-back also undoes). Edited code is what executes next.
    pub fn edit_memory(&mut self, addr: u32, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        let Some(mut rec) = self.edit_record() else {
            for (i, &b) in bytes.iter().enumerate() {
                self.mem.poke_u8(addr.wrapping_add(i as u32), b);
            }
            return;
        };
        // Pokes are not journaled byte by byte, so note the old bytes here;
        // the journal still records the pages they create and the device
        // state, which step-back restores.
        let mut old = Vec::with_capacity(bytes.len());
        self.mem.begin_log();
        for (i, &b) in bytes.iter().enumerate() {
            let a = addr.wrapping_add(i as u32);
            if !Devices::contains(a) {
                old.push((a, self.mem.peek_u8(a)));
            }
            self.mem.poke_u8(a, b);
        }
        rec.mem = self.mem.end_log();
        rec.mem.bytes = old;
        // `mem_generation` is left alone, so the next step re-reads the
        // decode cache in case the edit changed code.
        self.push_edit(Some(rec));
    }

    /// The PC of the `div` / `divu` that most recently divided by zero (no
    /// exception, HI and LO unchanged, as in MARS; see
    /// [`MachineEvent::DivByZero`]), until HI or LO is written again (by an
    /// instruction or a debugger edit), the program is loaded or reset, or
    /// step-back undoes that division.
    pub fn last_div_by_zero(&self) -> Option<u32> {
        self.div_by_zero
    }

    /// Dialog answers kept by step-back for replay, the next one to be used
    /// last (RUNCORE-04).
    pub fn replay_answers(&self) -> &[DialogResponse] {
        &self.replay_answers
    }

    /// Drop the dialog answers kept for replay, so the next dialogs ask again.
    pub fn clear_dialog_replay(&mut self) {
        self.replay_answers.clear();
    }

    /// For the dialog syscalls: the next answer kept for replay, if `fits`
    /// accepts it for the dialog being shown. One that does not fit means the
    /// run has gone another way, so every kept answer is dropped.
    pub(crate) fn take_replayed_answer(
        &mut self,
        fits: impl FnOnce(&DialogResponse) -> bool,
    ) -> Option<DialogResponse> {
        let next = self.replay_answers.last()?;
        if fits(next) {
            self.replay_answers.pop()
        } else {
            self.replay_answers.clear();
            None
        }
    }

    /// An undo record for a debugger edit, or `None` with the history off.
    fn edit_record(&self) -> Option<StepRecord> {
        (self.history.limit() > 0).then(|| {
            let mut rec = StepRecord::new(self.cpu, self.stats, self.status.clone());
            rec.last_transfer = self.last_transfer;
            rec.edit = true;
            rec
        })
    }

    fn push_edit(&mut self, rec: Option<StepRecord>) {
        if let Some(rec) = rec
            && let Some(old) = self.history.push(rec)
        {
            self.mem.recycle_log(old.mem);
        }
    }

    /// After `op` at `pc` executed: a division by zero is reported and
    /// marked; any other write to HI/LO ends the mark.
    fn track_div_by_zero(&mut self, rec: &mut StepRecord, op: Op, pc: u32, div_by_zero: bool) {
        let mark = if div_by_zero {
            self.events.push(MachineEvent::DivByZero { pc });
            Some(pc)
        } else if writes_hi_lo(op) {
            None
        } else {
            return;
        };
        self.set_div_by_zero(Some(rec), mark);
    }

    /// Set the division-by-zero mark, noting the old one in `rec` for undo.
    fn set_div_by_zero(&mut self, rec: Option<&mut StepRecord>, mark: Option<u32>) {
        if self.div_by_zero != mark {
            if let Some(rec) = rec {
                rec.extra_mut().div_by_zero = Some(self.div_by_zero);
            }
            self.div_by_zero = mark;
        }
    }
}

/// Instructions that write HI and/or LO (a `div` / `divu` by zero is
/// handled separately: it leaves them unchanged).
#[inline]
fn writes_hi_lo(op: Op) -> bool {
    matches!(
        op,
        Op::Mult | Op::Multu | Op::Div | Op::Divu | Op::Madd | Op::Maddu | Op::Msub | Op::Msubu | Op::Mthi | Op::Mtlo
    )
}

/// Where `load`/`reset` put the program arguments (see
/// [`Machine::program_args_layout`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProgramArgsLayout {
    /// The initial `$sp`: the word holding argc (8-byte aligned).
    pub sp: u32,
    /// The argv array (`$a1`): argc string pointers, then a NULL word.
    pub argv: u32,
    /// The first byte of the first argument string; the strings follow one
    /// another (each NUL-terminated) up to just below the usual initial `$sp`.
    pub strings: u32,
}

/// `text` as Latin-1 bytes, the simulator's character set (as in MARS):
/// characters above U+00FF become `'?'`.
fn latin1_bytes(text: &str) -> Vec<u8> {
    text.chars().map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?')).collect()
}

/// `", line N"` (plus `" of file.asm"` for an included file) for the
/// statement that produced the instruction at `addr`.
fn describe_line(program: &Program, addr: u32) -> Option<String> {
    let loc = program.text_at(addr)?.loc;
    Some(match program.files.get(loc.file as usize) {
        Some(file) if loc.file != 0 => format!(", line {} of {}", loc.line, file.name),
        _ => format!(", line {}", loc.line),
    })
}

/// Interrupts are taken when enabled (IE = 1), not already handling an
/// exception (EXL = 0) and some pending line is unmasked.
#[inline]
fn interrupt_pending(cpu: &CpuState) -> bool {
    let st = cpu.cp0[CP0_STATUS];
    st & status::IE != 0 && st & status::EXL == 0 && cpu.cp0[CP0_CAUSE] & st & cause::IP_MASK != 0
}

/// Human-readable description of the interrupt about to be taken.
fn describe_interrupt(cpu: &CpuState) -> String {
    let pending = cpu.cp0[CP0_CAUSE] & cpu.cp0[CP0_STATUS] & cause::IP_MASK;
    let software = cpu.cp0[SW_INTERRUPT_LATCH];
    let sources: Vec<String> = (8..16)
        .filter(|bit| pending & (1 << bit) != 0)
        .map(|bit| match bit {
            8 | 9 if software & (1 << bit) != 0 => format!("software interrupt {}", bit - 8),
            8 => "keyboard".to_string(),
            9 => "display".to_string(),
            _ => format!("interrupt line IP{}", bit - 8),
        })
        .collect();
    format!("interrupt ({}) taken at 0x{:08x}", sources.join(", "), cpu.pc)
}

/// AdEL for an instruction fetch from a misaligned or reserved address, with
/// the same (MARS) wording as a data load.
#[cold]
fn fetch_address_error(pc: u32) -> Exception {
    let fault = if pc & 3 != 0 { MemFault::Misaligned } else { MemFault::Reserved };
    let e = MemError { fault, addr: pc, store: false };
    Exception::with_addr(e.cause(), pc, e.message())
}

/// Statistics by instruction category. Every completed instruction is counted
/// in at most one category: integer ALU work, loads (including `lwc1`/`ldc1`),
/// stores (including `swc1`/`sdc1`), branches (including `bc1t`/`bc1f`),
/// jumps, or FPU arithmetic/conversion/compare/move. Traps, `break`, `eret`
/// and CP0 moves only count as instructions; syscalls are counted separately.
#[inline]
fn count_category(stats: &mut Stats, op: Op, taken: bool) {
    match op.category() {
        Category::Arithmetic
        | Category::MulDiv
        | Category::Logical
        | Category::Shift
        | Category::Compare
        | Category::CondMove
        | Category::BitManip => stats.alu += 1,
        Category::Load => stats.loads += 1,
        Category::Store => stats.stores += 1,
        Category::FpLoadStore => {
            if op.is_load() {
                stats.loads += 1;
            } else {
                stats.stores += 1;
            }
        }
        Category::Branch | Category::FpBranch => {
            stats.branches += 1;
            if taken {
                stats.branches_taken += 1;
            }
        }
        Category::Jump => stats.jumps += 1,
        Category::FpArith | Category::FpConvert | Category::FpCompare | Category::FpMove => stats.fp += 1,
        Category::Trap | Category::System => {}
    }
}

/// Sort and de-duplicate a list of byte addresses (a no-op for the common
/// case of a single store, whose bytes are already ascending).
#[inline]
fn normalize_addresses(addrs: &mut Vec<u32>) {
    if !addrs.windows(2).all(|w| w[0] < w[1]) {
        addrs.sort_unstable();
        addrs.dedup();
    }
}
