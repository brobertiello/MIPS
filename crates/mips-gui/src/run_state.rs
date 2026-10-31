//! The run situation model (RC §2): one classification of "where the run is",
//! computed once per frame by the shell and read by every Run surface, and
//! the shell-maintained [`RunView`] it is computed from.
//!
//! `app/run.rs` keeps the view up to date (RC §8): the last stop of every
//! command, the newest recorded step and the breakpoint ticks, the repeating
//! exception, the goal in progress, the live flag and the snapshot clock
//! (D65). [`classify`] turns machine, view and run loop into the phase and
//! the overlays of the RC §2.2 table. The helpers after it are the pure parts
//! of that upkeep, so they can be tested without the app.

use crate::run_loop::{RunLoop, StepKind};
use mips_core::cpu::{cause as cause_bits, status as status_bits};
use mips_core::isa::registers::{self, CP0_CAUSE, CP0_EPC, CP0_STATUS, RA};
use mips_core::isa::{DisasmOptions, Instr, Op, decode, disassemble};
use mips_core::layout::{Segment, TEXT_BASE};
use mips_core::machine::ControlTransfer;
use mips_core::syscalls;
use mips_core::{CallFrame, ExceptionCause, FrameKind, Halt, IoRequest, Machine, Program, RuntimeError, Status};
use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How often a live (fast-running) view refreshes its snapshot.
pub const SNAPSHOT_HZ: f64 = 4.0;
/// Below this many instructions per second, views animate every step.
pub const ANIMATE_BELOW: u32 = 60;
/// The same exception at the same PC this many times in a row is a handler loop (D59).
pub const HANDLER_LOOP_MIN: u64 = 100;
/// The bottom dock's name for [`HANDLER_LOOP_MIN`].
pub const STUCK_REPEATS: u64 = HANDLER_LOOP_MIN;
/// Most steps a seek (`RewindTo`, `JumpToLatest`) undoes or replays in one
/// frame; a longer seek goes on in the next frame (RC §8).
pub const SEEK_STEPS_PER_FRAME: u64 = 50_000;
/// Most breakpoint stops [`RunView::hit_steps`] keeps; the oldest go first.
pub const HIT_STEPS_CAP: usize = 10_000;
/// How long F8's refusal ([`RunView::back_refused`]) stays without another command.
pub const BACK_REFUSED_FOR: Duration = Duration::from_secs(10);
/// The file syscalls (open, read, write, close) a seek stops before (D32):
/// replaying them would repeat what they did on disk.
pub const FILE_SYSCALLS: RangeInclusive<u32> = 13..=16;
/// What a seek says when it stopped before a file syscall (D32, verbatim).
pub const REPLAY_FILE_NOTE: &str = "Replay stopped before a file syscall — Step (F7) runs it again.";

/// A run toward a goal: Step Over, Step Out or Run to cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalKind {
    Over,
    Out,
    RunTo,
}

impl From<StepKind> for GoalKind {
    fn from(kind: StepKind) -> Self {
        match kind {
            StepKind::Over => GoalKind::Over,
            StepKind::Out => GoalKind::Out,
        }
    }
}

/// What the program is doing.
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    /// No program loaded.
    Idle,
    /// Loaded or reset, step 0.
    Ready,
    Running {
        goal: Option<GoalKind>,
        sleeping: Option<Duration>,
    },
    /// A console read or a dialog (syscalls 50–59).
    Waiting(IoRequest),
    /// Stopped part-way, not running.
    Paused,
    /// Exited (syscall 10 / 17).
    Finished {
        code: i32,
        exit2: bool,
    },
    /// Ran past the last instruction.
    DroppedOff,
    /// Stopped by a runtime error.
    Stopped(Stop),
}

/// Why a run stopped with an error (derived from the runtime error and its context).
#[derive(Clone, Debug, PartialEq)]
pub enum Stop {
    MemFault {
        cause: ExceptionCause,
        pc: u32,
        addr: u32,
        align: u32,
        text_store: bool,
    },
    Overflow {
        pc: u32,
    },
    Trap {
        pc: u32,
    },
    /// `in_div`: a `break` inside a div/divu/rem expansion.
    Break {
        pc: u32,
        code: u32,
        in_div: bool,
    },
    ReservedInstruction {
        pc: u32,
    },
    BadJump {
        from: Option<ControlTransfer>,
        target: u32,
    },
    InvalidSyscall {
        pc: u32,
        service: u32,
    },
    Other {
        pc: u32,
        message: String,
    },
}

/// Why the machine is paused where it is (shell-maintained).
#[derive(Clone, Debug, PartialEq)]
pub enum LastStop {
    Loaded,
    Step,
    StepBack,
    Seek,
    UserPause { during: Option<GoalKind> },
    Breakpoint { addr: u32, hit: u32 },
    RunTo { addr: u32 },
    GoalDone { kind: GoalKind, from: u32, count: u64, callee: Option<u32> },
}

/// Why Back (F8) did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackRefusal {
    NothingToUndo,
    HistoryOff,
}

/// The device whose interrupt is being handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IrqSource {
    Keyboard { key: u8 },
    Display,
}

/// The exception handler is running (EXL = 1 and the PC in `.ktext`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandlerInfo {
    pub cause: ExceptionCause,
    pub epc: u32,
    pub interrupt: Option<IrqSource>,
}

/// States that can hold on top of any phase.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Overlays {
    pub in_handler: Option<HandlerInfo>,
    /// The same (cause, EPC) exception taken this many times in a row (≥ `HANDLER_LOOP_MIN`).
    pub handler_loop: Option<u64>,
    /// (current step, newest recorded step) while rewound.
    pub rewound: Option<(u64, u64)>,
    pub history_off: bool,
    pub history_full: bool,
    pub back_refused: Option<BackRefusal>,
    /// The address of a div/divu that divided by zero, while its HI/LO are stale.
    pub silent_div_zero: Option<u32>,
}

/// Where the run is.
#[derive(Clone, Debug, PartialEq)]
pub struct RunSituation {
    pub phase: Phase,
    pub last: LastStop,
    pub overlays: Overlays,
    /// Instructions executed (`stats.instructions`).
    pub step: u64,
}

impl Default for RunSituation {
    fn default() -> Self {
        Self { phase: Phase::Idle, last: LastStop::Loaded, overlays: Overlays::default(), step: 0 }
    }
}

/// The Step Over / Step Out (or Run to cursor) in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct GoalInfo {
    pub kind: GoalKind,
    /// The PC when the command was given.
    pub from: u32,
    /// Step Over: the call's statement, e.g. `jal msort`. Step Out: the call
    /// that entered the function being left (the statement at the PC in code
    /// no function called). Run to cursor: where the run goes, e.g. `line 12`.
    pub from_text: String,
    /// The function the goal is about: the one called (Step Over), the one
    /// being left (Step Out), the one holding the target (Run to cursor).
    pub func: Option<String>,
    pub start_count: u64,
    /// Stepping out of code no function called (`$ra` = 0).
    pub from_main: bool,
    /// Call frames on the stack when the command was given (R41): the Step
    /// Over crumb shows exactly these, also when the call stepped over
    /// recurses through the same call site.
    pub call_depth: usize,
}

/// The last exception taken, with how often it repeated in a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExceptionInfo {
    pub cause: ExceptionCause,
    pub pc: u32,
    pub repeats: u64,
    /// The program's handler took it (false: it stopped the program).
    pub handled: bool,
}

/// The source text of every file of the loaded program (index = `SourceLoc::file`).
#[derive(Clone, Debug, Default)]
pub struct SourceSnapshot {
    pub files: Vec<Option<Arc<str>>>,
}

/// Run state maintained by the shell for the classifier and the panels (`cx.run_view`).
#[derive(Clone, Debug)]
pub struct RunView {
    /// Computed once per frame by the shell ([`classify`]).
    pub situation: RunSituation,
    pub last: LastStop,
    /// High-water mark of `stats.instructions` in this timeline.
    pub newest_step: u64,
    /// (step, addr) of every breakpoint stop, newest last.
    pub hit_steps: Vec<(u64, u32)>,
    pub last_exception: Option<ExceptionInfo>,
    pub goal: Option<GoalInfo>,
    pub sleep_left: Option<Duration>,
    /// Effective speed (0 = max; goal runs are 0).
    pub speed: u32,
    /// Running fast enough that views show snapshots.
    pub live: bool,
    /// The cache key of every live view; changes only when observable state changes (D65).
    pub snapshot_gen: u64,
    pub back_refused: Option<BackRefusal>,
    pub sources: Arc<SourceSnapshot>,
    /// Accumulated run time.
    pub run_wall: Duration,
}

impl Default for RunView {
    fn default() -> Self {
        Self {
            situation: RunSituation::default(),
            last: LastStop::Loaded,
            newest_step: 0,
            hit_steps: Vec::new(),
            last_exception: None,
            goal: None,
            sleep_left: None,
            speed: 0,
            live: false,
            snapshot_gen: 0,
            back_refused: None,
            sources: Arc::default(),
            run_wall: Duration::ZERO,
        }
    }
}

impl RunView {
    /// The machine reached `step`: the newest recorded step only grows.
    pub fn note_step(&mut self, step: u64) {
        self.newest_step = self.newest_step.max(step);
    }

    /// Drop the recorded future: `step` becomes the newest step, and the
    /// breakpoint ticks after it go.
    pub fn drop_future(&mut self, step: u64) {
        self.newest_step = step;
        self.hit_steps.retain(|&(s, _)| s <= step);
    }

    /// A breakpoint stop at `step`: one more tick (the oldest go past [`HIT_STEPS_CAP`]).
    /// The ticks stay in step order, and a stop that is already there (the same
    /// breakpoint reached again while Continue replays the recorded future)
    /// adds nothing.
    pub fn record_hit(&mut self, step: u64, addr: u32) {
        let at = self.hit_steps.partition_point(|&tick| tick <= (step, addr));
        if at > 0 && self.hit_steps[at - 1] == (step, addr) {
            return;
        }
        self.hit_steps.insert(at, (step, addr));
        let over = self.hit_steps.len().saturating_sub(HIT_STEPS_CAP);
        if over > 0 {
            self.hit_steps.drain(..over);
        }
    }
}

/// Shell bookkeeping behind the [`RunView`] that no panel reads. It lives in
/// the run loop (`RunLoop::track`), so loading or resetting a program
/// (`RunLoop::clear`) forgets it; stopping a run does not.
#[derive(Clone, Debug, Default)]
pub struct RunTrack {
    /// The step a seek (`RewindTo`, `JumpToLatest`) still has to reach.
    pub seek: Option<u64>,
    /// The function of the Step Over / Step Out in progress (`GoalDone::callee`).
    pub goal_callee: Option<u32>,
    /// When F8 last refused (`back_refused` goes after [`BACK_REFUSED_FOR`]).
    pub back_refused_at: Option<Instant>,
    /// When `snapshot_gen` last changed (the live throttle).
    pub snapshot_at: Option<Instant>,
    /// The newest recorded step is a halt, so a seek to it halts again (also
    /// a halt that executed nothing, like dropping off the end).
    pub halt_at_newest: bool,
}

/// The observable state `snapshot_gen` follows (D65): when any part changes,
/// the generation changes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SnapshotKey {
    pub instructions: u64,
    pub history_len: usize,
    pub mem_generation: u64,
    /// Debugger edits so far (`chrome.state_edited`).
    pub edits: u64,
    /// Loads and resets so far.
    pub loads: u64,
    /// (total, disabled, total hits) of the breakpoint book.
    pub breakpoints: (usize, usize, u64),
}

/// Classify the run (RC §2.2): the phase from the machine status and the run
/// loop, the last stop as the shell recorded it, the overlays and the step count.
pub fn classify(machine: &Machine, view: &RunView, runner: &RunLoop, now: Instant) -> RunSituation {
    let phase = match &machine.status {
        Status::Idle => Phase::Idle,
        Status::Halted(Halt::Exited { code }) => Phase::Finished { code: *code, exit2: exited_with_exit2(machine) },
        Status::Halted(Halt::DroppedOff { .. }) => Phase::DroppedOff,
        Status::Halted(Halt::Error(e)) => Phase::Stopped(stop_of(machine, e)),
        Status::WaitingForInput(req) => Phase::Waiting(req.clone()),
        Status::Ready if runner.is_running() => {
            let goal = match runner.goal.map(|g| g.kind) {
                Some(kind) => Some(GoalKind::from(kind)),
                None => runner.run_to.map(|_| GoalKind::RunTo),
            };
            Phase::Running { goal, sleeping: runner.sleep_left(now) }
        }
        Status::Ready if machine.stats.instructions == 0 => Phase::Ready,
        Status::Ready => Phase::Paused,
    };
    RunSituation { phase, last: view.last.clone(), overlays: overlays(machine, view), step: machine.stats.instructions }
}

/// The states that hold on top of the phase (RC §2.2).
pub fn overlays(machine: &Machine, view: &RunView) -> Overlays {
    let step = machine.stats.instructions;
    let limit = machine.history.limit();
    Overlays {
        in_handler: handler_info(machine),
        handler_loop: view.last_exception.filter(|e| e.handled && e.repeats >= HANDLER_LOOP_MIN).map(|e| e.repeats),
        rewound: (step < view.newest_step).then_some((step, view.newest_step)),
        history_off: limit == 0,
        history_full: limit > 0 && machine.history.len() >= limit,
        back_refused: view.back_refused,
        silent_div_zero: machine.last_div_by_zero(),
    }
}

/// The exception handler is running: Status.EXL = 1 and the PC in `.ktext`.
/// The cause is Cause.ExcCode; for an interrupt, the device comes from
/// [`irq_source`].
pub fn handler_info(machine: &Machine) -> Option<HandlerInfo> {
    let cp0 = &machine.cpu.cp0;
    if cp0[CP0_STATUS] & status_bits::EXL == 0 || Segment::of(machine.cpu.pc) != Segment::KText {
        return None;
    }
    let code = (cp0[CP0_CAUSE] & cause_bits::EXC_CODE_MASK) >> cause_bits::EXC_CODE_SHIFT;
    let cause = ExceptionCause::from_code(code)?;
    let interrupt = if cause == ExceptionCause::Interrupt { irq_source(machine) } else { None };
    Some(HandlerInfo { cause, epc: cp0[CP0_EPC], interrupt })
}

/// The device behind the interrupt being handled: the raised Cause IP line
/// (keyboard IP0, display IP1). A handler that already acknowledged its
/// device (read the key) has cleared the line; then the device whose
/// interrupts are enabled stands for it. The key is the one in the receiver.
pub fn irq_source(machine: &Machine) -> Option<IrqSource> {
    let devices = &machine.mem.devices;
    let lines = machine.cpu.cp0[CP0_CAUSE] & cause_bits::IP_MASK;
    let keyboard = IrqSource::Keyboard { key: devices.receiver_data() };
    if lines & cause_bits::IP_KEYBOARD != 0 && devices.receiver_interrupt_enabled() {
        Some(keyboard)
    } else if lines & cause_bits::IP_DISPLAY != 0 || devices.display_interrupt_pending() {
        Some(IrqSource::Display)
    } else if devices.receiver_interrupt_enabled() {
        Some(keyboard)
    } else if devices.transmitter_interrupt_enabled() {
        Some(IrqSource::Display)
    } else {
        None
    }
}

/// The record of the last exception after one more (RC §8): the same cause
/// at the same PC, handled the same way, repeats it; anything else starts
/// over. Interrupts never repeat: a program that waits in a loop for keys
/// takes every keyboard interrupt at the same PC, and nothing is wrong.
pub fn note_exception(last: Option<ExceptionInfo>, cause: ExceptionCause, pc: u32, handled: bool) -> ExceptionInfo {
    match last {
        Some(e) if e.cause == cause && e.pc == pc && e.handled == handled && cause != ExceptionCause::Interrupt => {
            ExceptionInfo { repeats: e.repeats.saturating_add(1), ..e }
        }
        _ => ExceptionInfo { cause, pc, repeats: 1, handled },
    }
}

/// What a goal run starting now is about ([`RunView::goal`]), read before
/// its first instruction runs. `run_to` is Run to cursor's target.
pub fn goal_info(machine: &Machine, kind: GoalKind, run_to: Option<u32>) -> GoalInfo {
    let pc = machine.cpu.pc;
    let program = machine.program.as_deref();
    let (from_text, func) = match kind {
        GoalKind::Over => (statement(machine, pc), goal_callee(machine, kind).and_then(|a| function_name(program, a))),
        GoalKind::Out => match innermost_call(machine) {
            Some(frame) => (statement(machine, frame.call_site), function_name(program, frame.entry)),
            None => (statement(machine, pc), function_name(program, pc)),
        },
        GoalKind::RunTo => {
            let target = run_to.unwrap_or(pc);
            let line = program.and_then(|p| p.text_at(target)).map(|e| e.loc.line);
            let text = line.map_or_else(|| format!("0x{target:08x}"), |n| format!("line {n}"));
            (text, function_name(program, target))
        }
    };
    GoalInfo {
        kind,
        from: pc,
        from_text,
        func,
        start_count: machine.stats.instructions,
        from_main: kind == GoalKind::Out && machine.cpu.reg(RA) == 0,
        call_depth: machine.call_stack().iter().filter(|f| f.kind == FrameKind::Call).count(),
    }
}

/// The entry of the function a goal run is about ([`LastStop::GoalDone`]'s
/// `callee`), read before its first instruction runs: for Step Over the
/// function the call at the PC enters, for Step Out the one being left
/// (`None` in code no function called); none for Run to cursor.
pub fn goal_callee(machine: &Machine, kind: GoalKind) -> Option<u32> {
    match kind {
        GoalKind::Over => {
            let ins = machine.current_instruction().filter(|i| i.op.links())?;
            match ins.op {
                Op::Jalr => Some(machine.cpu.reg(ins.rs())),
                _ => ins.static_target(machine.cpu.pc),
            }
        }
        GoalKind::Out => innermost_call(machine).map(|f| f.entry),
        GoalKind::RunTo => None,
    }
}

/// The newest call frame (exception frames are skipped).
fn innermost_call(machine: &Machine) -> Option<CallFrame> {
    machine.call_stack().iter().rev().find(|f| f.kind == FrameKind::Call).copied()
}

/// The source statement of the instruction at `addr` (`jal fact`), else its disassembly.
fn statement(machine: &Machine, addr: u32) -> String {
    let program = machine.program.as_deref();
    if let Some(entry) = program.and_then(|p| p.text_at(addr)) {
        return entry.source.clone();
    }
    match decode(machine.mem.peek_u32(addr)) {
        Some(ins) => {
            let names = |a: u32| program.and_then(|p| p.label_at(a)).map(str::to_string);
            disassemble(&ins, addr, &DisasmOptions { symbols: Some(&names), ..DisasmOptions::default() })
        }
        None => format!("0x{addr:08x}"),
    }
}

/// The function holding `addr`: the nearest label at or before it in the same segment.
fn function_name(program: Option<&Program>, addr: u32) -> Option<String> {
    let symbols = &program?.symbols;
    let before = symbols.partition_point(|s| s.addr <= addr);
    let label = symbols[..before].last().filter(|s| Segment::of(s.addr) == Segment::of(addr))?;
    Some(label.name.clone())
}

/// The next instruction is a file syscall (13–16), which a seek does not replay (D32).
pub fn next_is_file_syscall(machine: &Machine) -> bool {
    machine.current_instruction().is_some_and(|i| i.op == Op::Syscall)
        && FILE_SYSCALLS.contains(&machine.cpu.reg(registers::V0))
}

/// Views show snapshots (RB §2.4) while a run goes at [`ANIMATE_BELOW`]
/// steps a second or faster, at Max, or toward a goal (`effective_speed` 0),
/// and is not blocked on input.
pub fn is_live(running: bool, waiting: bool, effective_speed: u32) -> bool {
    running && !waiting && (effective_speed == 0 || effective_speed >= ANIMATE_BELOW)
}

/// Whether `snapshot_gen` may follow a change of observable state now (D65):
/// at once unless live; while live at most [`SNAPSHOT_HZ`] times a second
/// (`last` = when it last changed).
pub fn snapshot_due(live: bool, last: Option<Instant>, now: Instant) -> bool {
    !live || last.is_none_or(|t| now.saturating_duration_since(t).as_secs_f64() >= 1.0 / SNAPSHOT_HZ)
}

/// The program ended with `exit2` (syscall 17): the service number is still in `$v0`.
fn exited_with_exit2(machine: &Machine) -> bool {
    machine.cpu.reg(registers::V0) == EXIT2_SERVICE
}

/// The `exit2` syscall service number.
const EXIT2_SERVICE: u32 = 17;

/// Why the program stopped, from the runtime error and the machine around it.
fn stop_of(machine: &Machine, e: &RuntimeError) -> Stop {
    let pc = e.pc;
    let Some(cause) = e.cause else {
        // The one simulator-level halt without a cause: the PC reached a
        // word that is not an instruction (a jump into data, a bad `jr`).
        return Stop::BadJump { from: machine.last_transfer(), target: pc };
    };
    match cause {
        // A fetch fault: the PC itself is misaligned or outside the code.
        ExceptionCause::AddressLoad | ExceptionCause::BusInstruction if e.bad_addr.is_none_or(|a| a == pc) => {
            Stop::BadJump { from: machine.last_transfer(), target: pc }
        }
        ExceptionCause::AddressLoad | ExceptionCause::AddressStore | ExceptionCause::BusData => {
            let addr = e.bad_addr.unwrap_or(0);
            let align = access_width(machine, pc);
            let text_store = cause == ExceptionCause::AddressStore
                && addr.is_multiple_of(align)
                && addr >= TEXT_BASE
                && Segment::of(addr).is_code();
            Stop::MemFault { cause, pc, addr, align, text_store }
        }
        ExceptionCause::Overflow => Stop::Overflow { pc },
        ExceptionCause::Trap => Stop::Trap { pc },
        ExceptionCause::Breakpoint => {
            let code = instruction_at(machine, pc).map_or(0, |i| (i.word >> 6) & 0xF_FFFF);
            Stop::Break { pc, code, in_div: in_division_check(machine, pc) }
        }
        ExceptionCause::ReservedInstruction => Stop::ReservedInstruction { pc },
        ExceptionCause::Syscall => {
            let service = machine.cpu.reg(registers::V0);
            if syscalls::service_name(service).is_none() {
                Stop::InvalidSyscall { pc, service }
            } else {
                Stop::Other { pc, message: e.message.clone() }
            }
        }
        _ => Stop::Other { pc, message: e.message.clone() },
    }
}

/// The instruction in memory at `pc`, if it decodes.
fn instruction_at(machine: &Machine, pc: u32) -> Option<Instr> {
    decode(machine.mem.peek_u32(pc))
}

/// The bytes the load or store at `pc` accesses (4 when it is not one).
fn access_width(machine: &Machine, pc: u32) -> u32 {
    match instruction_at(machine, pc).map(|i| i.op) {
        Some(Op::Lb | Op::Lbu | Op::Sb) => 1,
        Some(Op::Lh | Op::Lhu | Op::Sh) => 2,
        Some(Op::Ldc1 | Op::Sdc1) => 8,
        _ => 4,
    }
}

/// The `break` at `pc` belongs to the expansion of a `div`/`divu`/`rem`/`remu`
/// that checks its divisor for zero.
fn in_division_check(machine: &Machine, pc: u32) -> bool {
    let Some(entry) = machine.program.as_deref().and_then(|p| p.text_at(pc)) else { return false };
    if !entry.is_expanded() {
        return false;
    }
    let mnemonic = entry.source.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    matches!(mnemonic.as_str(), "div" | "divu" | "rem" | "remu")
}

// One test per row of the RC §2.2 table (board `WbRun state=…` → test):
// `paused` → `row_paused_after_a_step_or_a_step_over`, `running`/`sleeping`/`stepover` →
// `running_with_and_without_a_goal_or_a_sleep` (and `row_sleeping_after_a_sleep_syscall`), `breakpoint` → `row_breakpoint`, `exception`/`textstore` →
// `stopped_by_memory_faults`, `exited`/`exit2` → `finished_with_exit_and_exit2`, `rewound` → `row_rewound`,
// `stress` → `row_stress_history_full`, `input` → `waiting_for_input_even_while_a_run_is_active`,
// `paused6` → `row_paused6_user_pause`, `handler` → `row_handler`, `interrupt` → `row_interrupt`,
// `stuck` → `row_stuck_handler_loop`, `badjump` → `stopped_by_bad_jumps`, `syscallerr` →
// `stopped_by_syscall_errors`, `falloff` → `dropped_off_the_end`, `overflow`/`trap`/`brk`/`divzero` →
// `stopped_by_arithmetic_traps_and_breaks`, `divraw` → `row_divraw_silent_division_by_zero`, `histstart` →
// `row_histstart`, `histoff` → `row_histoff`, `stepout` → `row_stepout`, `outmain` → `row_outmain`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_loop::ActiveGoal;
    use mips_core::{MachineConfig, MachineEvent, RunOutcome};

    /// A machine with `src` assembled and loaded (step 0), configured by `config`.
    fn loaded_with(src: &str, config: MachineConfig) -> Machine {
        let program = mips_core::assemble(src, &mips_core::AsmOptions::default()).expect("assembles");
        let mut machine = Machine::new(config);
        machine.load(Arc::new(program));
        machine
    }

    /// A machine with `src` assembled and loaded (step 0).
    fn loaded(src: &str) -> Machine {
        loaded_with(src, MachineConfig::default())
    }

    /// Run `src` until it stops.
    fn ran(src: &str) -> Machine {
        let mut machine = loaded(src);
        let outcome = machine.run(10_000);
        assert!(matches!(outcome, RunOutcome::Halted | RunOutcome::NeedsInput), "{src}: {outcome:?}");
        machine
    }

    fn phase(machine: &Machine, runner: &RunLoop) -> Phase {
        classify(machine, &RunView::default(), runner, Instant::now()).phase
    }

    fn stop(src: &str) -> Stop {
        match phase(&ran(src), &RunLoop::default()) {
            Phase::Stopped(stop) => stop,
            other => panic!("{src}: {other:?}"),
        }
    }

    /// The situation of a paused machine (no run in progress).
    fn situation(machine: &Machine, view: &RunView) -> RunSituation {
        classify(machine, view, &RunLoop::default(), Instant::now())
    }

    /// The address of the first instruction whose statement starts with `prefix`.
    fn addr_of(machine: &Machine, prefix: &str) -> u32 {
        let program = machine.program.as_deref().expect("loaded");
        program.text.iter().find(|e| e.source.starts_with(prefix)).map(|e| e.addr).expect("statement")
    }

    fn symbol(machine: &Machine, name: &str) -> u32 {
        machine.program.as_deref().and_then(|p| p.symbol(name)).map(|s| s.addr).expect("label")
    }

    /// `main` calls the recursive `fact(3)`.
    const FACT: &str = "main: li $a0, 3\njal fact\nmove $s0, $v0\nli $v0, 10\nsyscall\nfact: addi $sp, $sp, -8\n\
                        sw $ra, 4($sp)\nsw $a0, 0($sp)\nli $v0, 1\nblez $a0, done\naddi $a0, $a0, -1\njal fact\n\
                        lw $a0, 0($sp)\nmul $v0, $v0, $a0\ndone: lw $ra, 4($sp)\naddi $sp, $sp, 8\njr $ra\n";

    /// Run a core goal to completion (as the run loop does, one instruction at a time).
    fn run_goal(machine: &mut Machine, mut goal: mips_core::Goal) {
        for _ in 0..10_000 {
            if machine.goal_reached(&mut goal) {
                return;
            }
            machine.step();
        }
        panic!("the goal was never reached");
    }

    #[test]
    fn idle_without_a_program() {
        let machine = Machine::new(MachineConfig::default());
        let sit = classify(&machine, &RunView::default(), &RunLoop::default(), Instant::now());
        assert_eq!(sit, RunSituation::default());
    }

    #[test]
    fn ready_at_step_zero_and_paused_after_a_step() {
        let mut machine = loaded("main: nop\nnop\n");
        assert_eq!(phase(&machine, &RunLoop::default()), Phase::Ready);
        machine.step();
        let view = RunView { last: LastStop::Step, ..RunView::default() };
        let sit = classify(&machine, &view, &RunLoop::default(), Instant::now());
        assert_eq!((sit.phase, sit.last, sit.step), (Phase::Paused, LastStop::Step, 1));
        assert_eq!(sit.overlays, Overlays::default(), "nothing holds on top of a plain step");
    }

    #[test]
    fn running_with_and_without_a_goal_or_a_sleep() {
        let mut machine = loaded("main: jal f\nnop\nf: jr $ra\n");
        machine.step();
        let now = Instant::now();
        let mut runner = RunLoop::default();
        runner.start(now);
        assert_eq!(phase(&machine, &runner), Phase::Running { goal: None, sleeping: None });
        runner.sleep_until = Some(now + Duration::from_millis(300));
        let sit = classify(&machine, &RunView::default(), &runner, now);
        assert_eq!(sit.phase, Phase::Running { goal: None, sleeping: Some(Duration::from_millis(300)) });
        // A sleep that is over no longer counts.
        let later = classify(&machine, &RunView::default(), &runner, now + Duration::from_secs(1));
        assert_eq!(later.phase, Phase::Running { goal: None, sleeping: None });
        runner.sleep_until = None;
        let out =
            ActiveGoal { kind: StepKind::Out, goal: machine.step_out_goal(), from: machine.cpu.pc, start_count: 1 };
        runner.goal = Some(out);
        assert_eq!(phase(&machine, &runner), Phase::Running { goal: Some(GoalKind::Out), sleeping: None });
        runner.goal = Some(ActiveGoal { kind: StepKind::Over, ..out });
        assert_eq!(phase(&machine, &runner), Phase::Running { goal: Some(GoalKind::Over), sleeping: None });
        runner.goal = None;
        runner.run_to = Some(machine.cpu.pc + 4);
        assert_eq!(phase(&machine, &runner), Phase::Running { goal: Some(GoalKind::RunTo), sleeping: None });
        runner.stop();
        assert_eq!(phase(&machine, &runner), Phase::Paused);
    }

    /// `sleeping`: a run waiting out a real `sleep` syscall (32), driven by the run loop.
    #[test]
    fn row_sleeping_after_a_sleep_syscall() {
        let mut machine = loaded("main: li $a0, 5000\nli $v0, 32\nsyscall\nli $v0, 10\nsyscall\n");
        let t0 = Instant::now();
        let mut runner = RunLoop::default();
        runner.start(t0);
        let tick = runner.tick(&mut machine, t0, 0, false, &mut std::collections::HashSet::new());
        assert!(matches!(&tick, crate::run_loop::Tick::Ran(b) if b.outcome == RunOutcome::Sleep(5000)), "{tick:?}");
        let sit = classify(&machine, &RunView::default(), &runner, t0);
        let Phase::Running { goal: None, sleeping: Some(left) } = sit.phase else { panic!("{:?}", sit.phase) };
        assert!(left >= Duration::from_secs(5), "{left:?} left of the 5 s sleep");
        let later = classify(&machine, &RunView::default(), &runner, t0 + Duration::from_secs(60));
        assert_eq!(later.phase, Phase::Running { goal: None, sleeping: None }, "the sleep is over");
    }

    #[test]
    fn waiting_for_input_even_while_a_run_is_active() {
        let machine = ran("main: li $v0, 5\nsyscall\n");
        assert_eq!(phase(&machine, &RunLoop::default()), Phase::Waiting(IoRequest::ReadInt));
        let mut runner = RunLoop::default();
        runner.start(Instant::now());
        assert_eq!(phase(&machine, &runner), Phase::Waiting(IoRequest::ReadInt));
    }

    #[test]
    fn finished_with_exit_and_exit2() {
        let exit = ran("main: li $v0, 10\nsyscall\n");
        assert_eq!(phase(&exit, &RunLoop::default()), Phase::Finished { code: 0, exit2: false });
        let exit2 = ran("main: li $a0, 3\nli $v0, 17\nsyscall\n");
        assert_eq!(phase(&exit2, &RunLoop::default()), Phase::Finished { code: 3, exit2: true });
    }

    #[test]
    fn dropped_off_the_end() {
        let machine = ran("main: nop\nnop\n");
        assert_eq!(phase(&machine, &RunLoop::default()), Phase::DroppedOff);
    }

    #[test]
    fn stopped_by_memory_faults() {
        let src = ".data\nx: .word 0\n.text\nmain: la $t0, x\nsw $t1, 2($t0)\n";
        let Stop::MemFault { cause, addr, align, text_store, .. } = stop(src) else { panic!("{:?}", stop(src)) };
        assert_eq!((cause, addr, align, text_store), (ExceptionCause::AddressStore, 0x1001_0002, 4, false));
        let src = ".data\nx: .word 0\n.text\nmain: la $t0, x\nlh $t1, 1($t0)\n";
        let Stop::MemFault { cause, align, .. } = stop(src) else { panic!("{:?}", stop(src)) };
        assert_eq!((cause, align), (ExceptionCause::AddressLoad, 2));
        // A store into .text while self-modifying code is off.
        let src = "main: la $t0, main\nsw $zero, 0($t0)\n";
        let Stop::MemFault { cause, addr, text_store, .. } = stop(src) else { panic!("{:?}", stop(src)) };
        assert_eq!((cause, addr, text_store), (ExceptionCause::AddressStore, TEXT_BASE, true));
    }

    #[test]
    fn stopped_by_arithmetic_traps_and_breaks() {
        assert!(matches!(stop("main: li $t0, 0x7fffffff\naddi $t0, $t0, 1\n"), Stop::Overflow { .. }));
        assert!(matches!(stop("main: teq $zero, $zero\n"), Stop::Trap { .. }));
        let Stop::Break { code, in_div, .. } = stop("main: break 1\n") else { panic!("not a break") };
        assert_eq!((code, in_div), (1, false));
        let src = "main: li $t0, 6\nli $t1, 0\ndiv $t2, $t0, $t1\n";
        let Stop::Break { in_div, .. } = stop(src) else { panic!("{:?}", stop(src)) };
        assert!(in_div, "the break checks the divisor of a div pseudo-instruction");
    }

    #[test]
    fn stopped_by_a_reserved_instruction() {
        const RESERVED: u32 = 0xFC00_0000;
        assert!(decode(RESERVED).is_none());
        let mut machine = loaded("main: nop\nnop\n");
        machine.mem.poke_u32(TEXT_BASE + 4, RESERVED);
        machine.run(10);
        let phase = phase(&machine, &RunLoop::default());
        assert_eq!(phase, Phase::Stopped(Stop::ReservedInstruction { pc: TEXT_BASE + 4 }));
    }

    #[test]
    fn stopped_by_syscall_errors() {
        let Stop::InvalidSyscall { service, .. } = stop("main: li $v0, 99\nsyscall\n") else { panic!("not invalid") };
        assert_eq!(service, 99);
        // A known service that fails is not an invalid syscall.
        let mut machine = loaded("main: li $v0, 5\nsyscall\n");
        machine.input.push("forty-two\n");
        machine.run(10);
        assert!(matches!(phase(&machine, &RunLoop::default()), Phase::Stopped(Stop::Other { .. })));
    }

    #[test]
    fn stopped_by_bad_jumps() {
        // `jr $ra` with $ra = 0: the fetch at 0 faults.
        let Stop::BadJump { from, target } = stop("main: jr $ra\n") else { panic!("not a bad jump") };
        assert_eq!((from.map(|t| t.from), target), (Some(TEXT_BASE), 0));
        // A jump into .data: not an instruction.
        let Stop::BadJump { from, target } = stop(".data\nx: .word 0\n.text\nmain: la $t0, x\njr $t0\n") else {
            panic!("not a bad jump")
        };
        assert_eq!((from.is_some(), target), (true, 0x1001_0000));
    }

    /// `paused`: a plain step, or a Step Over that finished (GoalDone with the callee).
    #[test]
    fn row_paused_after_a_step_or_a_step_over() {
        let mut machine = loaded(FACT);
        machine.step(); // li $a0, 3
        let info = goal_info(&machine, GoalKind::Over, None);
        assert_eq!((info.from_text.as_str(), info.func.as_deref(), info.from_main), ("jal fact", Some("fact"), false));
        let callee = goal_callee(&machine, GoalKind::Over);
        assert_eq!(callee, Some(symbol(&machine, "fact")));
        let goal = machine.step_over_goal().expect("a call");
        run_goal(&mut machine, goal);
        let count = machine.stats.instructions - info.start_count;
        let last = LastStop::GoalDone { kind: GoalKind::Over, from: info.from, count, callee };
        let view = RunView { last: last.clone(), newest_step: machine.stats.instructions, ..RunView::default() };
        let sit = situation(&machine, &view);
        assert_eq!((sit.phase, sit.last, sit.overlays), (Phase::Paused, last, Overlays::default()));
        assert_eq!(machine.cpu.pc, addr_of(&machine, "move"), "stopped after the call");
    }

    /// `breakpoint`: paused at a breakpoint, with its hit count.
    #[test]
    fn row_breakpoint() {
        let mut machine = loaded(FACT);
        let mul = addr_of(&machine, "mul");
        machine.breakpoints.insert(mul);
        assert_eq!(machine.run(1_000), RunOutcome::Breakpoint(mul));
        let last = LastStop::Breakpoint { addr: mul, hit: 1 };
        let view = RunView { last: last.clone(), ..RunView::default() };
        let sit = situation(&machine, &view);
        assert_eq!((sit.phase, sit.last), (Phase::Paused, last));
    }

    /// `rewound`: behind the newest recorded step, until stepping catches up.
    #[test]
    fn row_rewound() {
        let mut machine = loaded(FACT);
        let mut view = RunView::default();
        for _ in 0..10 {
            machine.step();
            view.note_step(machine.stats.instructions);
        }
        assert!(machine.step_back() && machine.step_back());
        view.note_step(machine.stats.instructions);
        let sit = situation(&machine, &RunView { last: LastStop::Seek, ..view.clone() });
        assert_eq!((sit.phase, sit.overlays.rewound), (Phase::Paused, Some((8, 10))));
        machine.step();
        machine.step();
        assert_eq!(situation(&machine, &view).overlays.rewound, None, "caught up with the newest step");
    }

    /// `stress`: the history holds as many steps as it may.
    #[test]
    fn row_stress_history_full() {
        let mut machine = loaded_with(FACT, MachineConfig { history_limit: 4, ..MachineConfig::default() });
        for _ in 0..3 {
            machine.step();
        }
        assert!(!situation(&machine, &RunView::default()).overlays.history_full);
        for _ in 0..3 {
            machine.step();
        }
        let sit = situation(&machine, &RunView::default());
        assert_eq!((sit.phase, sit.overlays.history_full, sit.overlays.history_off), (Phase::Paused, true, false));
    }

    /// `paused6`: paused with F6, during a plain run or a goal run.
    #[test]
    fn row_paused6_user_pause() {
        let mut machine = loaded(FACT);
        machine.run(20);
        for during in [None, Some(GoalKind::Over)] {
            let last = LastStop::UserPause { during };
            let sit = situation(&machine, &RunView { last: last.clone(), ..RunView::default() });
            assert_eq!((sit.phase, sit.last), (Phase::Paused, last));
        }
    }

    /// An overflow handler that skips the faulting instruction.
    const OV_HANDLED: &str = ".text\nmain: li $t0, 0x7fffffff\naddi $t1, $t0, 1\nli $v0, 10\nsyscall\n\
                              .ktext 0x80000180\nmfc0 $k0, $14\naddi $k0, $k0, 4\nmtc0 $k0, $14\neret\n";

    /// `handler`: paused inside the exception handler (EXL = 1, PC in .ktext).
    #[test]
    fn row_handler() {
        let mut machine = loaded(OV_HANDLED);
        let addi = addr_of(&machine, "addi");
        while Segment::of(machine.cpu.pc) != Segment::KText {
            assert!(machine.stats.instructions < 10, "never entered the handler");
            machine.step();
        }
        let sit = situation(&machine, &RunView::default());
        let handler = HandlerInfo { cause: ExceptionCause::Overflow, epc: addi, interrupt: None };
        assert_eq!((sit.phase, sit.overlays.in_handler), (Phase::Paused, Some(handler)));
        while Segment::of(machine.cpu.pc) == Segment::KText {
            machine.step();
        }
        assert_eq!(situation(&machine, &RunView::default()).overlays.in_handler, None, "back in the program");
    }

    /// `interrupt`: the handler runs for a keyboard interrupt, with the key.
    #[test]
    fn row_interrupt() {
        const KEYS: &str = ".text\nmain: lui $t1, 0xffff\nli $t0, 2\nsw $t0, 0($t1)\nloop: j loop\n\
                            .ktext 0x80000180\nlui $k1, 0xffff\nlw $k0, 4($k1)\neret\n";
        let mut machine = loaded(KEYS);
        for _ in 0..5 {
            machine.step();
        }
        let idle = machine.cpu.pc;
        assert_eq!(idle, symbol(&machine, "loop"));
        machine.mem.devices.push_key(b'a');
        for _ in 0..5 {
            if Segment::of(machine.cpu.pc) == Segment::KText {
                break;
            }
            machine.step();
        }
        let expected = HandlerInfo {
            cause: ExceptionCause::Interrupt,
            epc: idle,
            interrupt: Some(IrqSource::Keyboard { key: b'a' }),
        };
        assert_eq!(situation(&machine, &RunView::default()).overlays.in_handler, Some(expected));
        // Once the handler has read the key, the keyboard still stands for the interrupt.
        machine.step();
        machine.step();
        assert_eq!(machine.cpu.reg(26), u32::from(b'a'), "the handler read the key");
        assert_eq!(situation(&machine, &RunView::default()).overlays.in_handler, Some(expected));
    }

    /// `stuck`: the handler returns to the faulting instruction over and over.
    #[test]
    fn row_stuck_handler_loop() {
        const LOOP: &str = ".text\nmain: li $t0, 0x7fffffff\nloop: addi $t1, $t0, 1\nj loop\n.ktext 0x80000180\neret\n";
        let mut machine = loaded(LOOP);
        machine.run(2_000);
        let mut last = None;
        for event in machine.drain_events() {
            if let MachineEvent::ExceptionVectored { cause, pc, .. } = event {
                last = Some(note_exception(last, cause, pc, true));
            }
        }
        let last = last.expect("exceptions were taken");
        assert_eq!((last.cause, last.pc), (ExceptionCause::Overflow, symbol(&machine, "loop")));
        assert!(last.repeats >= HANDLER_LOOP_MIN, "{} repeats", last.repeats);
        let paused = LastStop::UserPause { during: None };
        let view = RunView { last: paused.clone(), last_exception: Some(last), ..RunView::default() };
        let sit = situation(&machine, &view);
        assert_eq!((sit.phase, sit.last, sit.overlays.handler_loop), (Phase::Paused, paused, Some(last.repeats)));
        // Below the threshold, or not handled, it is no loop.
        let few = ExceptionInfo { repeats: HANDLER_LOOP_MIN - 1, ..last };
        let view = RunView { last_exception: Some(few), ..RunView::default() };
        assert_eq!(situation(&machine, &view).overlays.handler_loop, None);
        let unhandled = ExceptionInfo { handled: false, ..last };
        let view = RunView { last_exception: Some(unhandled), ..RunView::default() };
        assert_eq!(situation(&machine, &view).overlays.handler_loop, None);
    }

    /// `divraw`: a real `div` divided by zero; HI and LO are stale, nothing stopped.
    #[test]
    fn row_divraw_silent_division_by_zero() {
        let mut machine = loaded("main: li $t1, 0\nli $t0, 7\ndiv $t0, $t1\nnop\nmflo $t2\n");
        for _ in 0..3 {
            machine.step();
        }
        let div = addr_of(&machine, "div");
        let sit = situation(&machine, &RunView::default());
        assert_eq!((sit.phase, sit.overlays.silent_div_zero), (Phase::Paused, Some(div)));
        assert!(machine.drain_events().contains(&MachineEvent::DivByZero { pc: div }));
    }

    /// `histstart`: Back pressed before anything ran.
    #[test]
    fn row_histstart() {
        let machine = loaded(FACT);
        let view = RunView { back_refused: Some(BackRefusal::NothingToUndo), ..RunView::default() };
        let sit = situation(&machine, &view);
        assert_eq!((sit.phase, sit.overlays.back_refused), (Phase::Ready, Some(BackRefusal::NothingToUndo)));
    }

    /// `histoff`: no history is kept, and Back said so.
    #[test]
    fn row_histoff() {
        let mut machine = loaded_with(FACT, MachineConfig { history_limit: 0, ..MachineConfig::default() });
        for _ in 0..3 {
            machine.step();
        }
        let view = RunView { back_refused: Some(BackRefusal::HistoryOff), ..RunView::default() };
        let sit = situation(&machine, &view);
        assert_eq!(sit.phase, Phase::Paused);
        let o = sit.overlays;
        assert_eq!((o.history_off, o.history_full, o.back_refused), (true, false, Some(BackRefusal::HistoryOff)));
    }

    /// `stepout`: a Step Out finished, back in the caller.
    #[test]
    fn row_stepout() {
        let mut machine = loaded(FACT);
        machine.step(); // li
        machine.step(); // jal fact
        let fact = symbol(&machine, "fact");
        assert_eq!(machine.cpu.pc, fact);
        let info = goal_info(&machine, GoalKind::Out, None);
        assert_eq!((info.from_text.as_str(), info.func.as_deref(), info.from_main), ("jal fact", Some("fact"), false));
        let callee = goal_callee(&machine, GoalKind::Out);
        assert_eq!(callee, Some(fact));
        let goal = machine.step_out_goal();
        run_goal(&mut machine, goal);
        assert_eq!(machine.cpu.pc, addr_of(&machine, "move"), "back in main after the call");
        let count = machine.stats.instructions - info.start_count;
        let last = LastStop::GoalDone { kind: GoalKind::Out, from: info.from, count, callee };
        let sit = situation(&machine, &RunView { last: last.clone(), ..RunView::default() });
        assert_eq!((sit.phase, sit.last), (Phase::Paused, last));
    }

    /// `outmain`: Step Out from code no function called ($ra = 0) runs on.
    #[test]
    fn row_outmain() {
        let mut machine = loaded(FACT);
        machine.step();
        let info = goal_info(&machine, GoalKind::Out, None);
        assert!(info.from_main, "$ra is 0 in main");
        assert_eq!((info.func.as_deref(), goal_callee(&machine, GoalKind::Out)), (Some("main"), None));
        let mut runner = RunLoop::default();
        runner.start(Instant::now());
        let goal = machine.step_out_goal();
        runner.goal = Some(ActiveGoal { kind: StepKind::Out, goal, from: info.from, start_count: info.start_count });
        assert_eq!(phase(&machine, &runner), Phase::Running { goal: Some(GoalKind::Out), sleeping: None });
    }

    #[test]
    fn run_to_cursor_goals_name_the_target_line() {
        let machine = loaded(FACT);
        let target = addr_of(&machine, "mul");
        let info = goal_info(&machine, GoalKind::RunTo, Some(target));
        assert_eq!((info.from, info.from_text.as_str()), (machine.cpu.pc, "line 14"));
        assert_eq!((info.func.as_deref(), info.from_main), (Some("fact"), false));
        assert_eq!(goal_callee(&machine, GoalKind::RunTo), None);
    }

    #[test]
    fn exceptions_repeat_only_at_the_same_place_and_never_for_interrupts() {
        let ov = |last, pc| note_exception(last, ExceptionCause::Overflow, pc, true);
        let first = ov(None, 0x0040_0004);
        assert_eq!(first.repeats, 1);
        let again = ov(Some(first), 0x0040_0004);
        assert_eq!((again.repeats, again.pc), (2, 0x0040_0004));
        assert_eq!(ov(Some(again), 0x0040_0008).repeats, 1, "another PC starts over");
        let trap = note_exception(Some(again), ExceptionCause::Trap, 0x0040_0004, true);
        assert_eq!(trap.repeats, 1, "another cause starts over");
        let halted = note_exception(Some(again), ExceptionCause::Overflow, 0x0040_0004, false);
        assert_eq!((halted.repeats, halted.handled), (1, false));
        let int = note_exception(None, ExceptionCause::Interrupt, 0x0040_000c, true);
        assert_eq!(note_exception(Some(int), ExceptionCause::Interrupt, 0x0040_000c, true).repeats, 1);
    }

    #[test]
    fn file_syscalls_are_recognised_before_they_run() {
        let mut machine = loaded("main: li $v0, 13\nsyscall\nli $v0, 1\nsyscall\nli $v0, 16\nsyscall\n");
        assert!(!next_is_file_syscall(&machine), "li is no syscall");
        machine.step();
        assert!(next_is_file_syscall(&machine), "open");
        machine.cpu.set_reg(2, 1);
        assert!(!next_is_file_syscall(&machine), "print_int is no file syscall");
        machine.cpu.set_reg(2, 16);
        assert!(next_is_file_syscall(&machine), "close");
    }

    #[test]
    fn views_are_live_at_fast_speeds_only_while_running() {
        assert!(is_live(true, false, 0), "Max (and goal runs)");
        assert!(is_live(true, false, ANIMATE_BELOW));
        assert!(is_live(true, false, 1_000));
        assert!(!is_live(true, false, ANIMATE_BELOW - 1), "slow runs animate every step");
        assert!(!is_live(true, true, 0), "blocked on input");
        assert!(!is_live(false, false, 0), "paused");
    }

    #[test]
    fn the_snapshot_clock_throttles_only_while_live() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        assert!(snapshot_due(false, Some(t0), t0), "paused: every change at once");
        assert!(snapshot_due(true, None, t0), "the first change while live");
        assert!(!snapshot_due(true, Some(t0), t0 + ms(100)), "live: not within a quarter second");
        assert!(!snapshot_due(true, Some(t0), t0 + ms(249)));
        assert!(snapshot_due(true, Some(t0), t0 + ms(250)), "{SNAPSHOT_HZ} times a second");
        assert!(snapshot_due(false, Some(t0), t0 + ms(1)), "the run stopped: at once again");
    }

    #[test]
    fn breakpoint_ticks_are_capped_and_dropped_with_the_future() {
        let mut view = RunView::default();
        for step in 1..=(HIT_STEPS_CAP as u64 + 5) {
            view.record_hit(step, 0x0040_0000);
        }
        assert_eq!(view.hit_steps.len(), HIT_STEPS_CAP);
        assert_eq!(view.hit_steps[0].0, 6, "the oldest went first");
        // The same stop again (Continue replaying the recorded future) adds no tick;
        // another breakpoint reached inside the recorded future goes in step order.
        view.record_hit(50, 0x0040_0000);
        assert_eq!(view.hit_steps.len(), HIT_STEPS_CAP, "no duplicate tick");
        view.record_hit(50, 0x0040_0010);
        assert_eq!(view.hit_steps.len(), HIT_STEPS_CAP, "one more tick, the oldest went");
        let at = view.hit_steps.iter().position(|&h| h == (50, 0x0040_0010)).expect("recorded");
        assert_eq!(view.hit_steps[at - 1], (50, 0x0040_0000));
        assert_eq!(view.hit_steps[at + 1], (51, 0x0040_0000));
        assert!(view.hit_steps.windows(2).all(|w| w[0] < w[1]), "in step order");
        view.note_step(20_000);
        view.note_step(10);
        assert_eq!(view.newest_step, 20_000, "the newest step only grows");
        view.drop_future(100);
        assert_eq!(view.newest_step, 100);
        assert_eq!(view.hit_steps.last().map(|h| h.0), Some(100), "ticks after the new present are gone");
    }
}
