//! The run situation model (RC §2): one classification of "where the run is",
//! computed once per frame by the shell and read by every Run surface, and
//! the shell-maintained [`RunView`] it is computed from.

use crate::run_loop::{RunLoop, StepKind};
use mips_core::isa::{Instr, Op, decode, registers};
use mips_core::layout::{Segment, TEXT_BASE};
use mips_core::machine::ControlTransfer;
use mips_core::syscalls;
use mips_core::{ExceptionCause, Halt, IoRequest, Machine, RuntimeError, Status};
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

/// A run toward a goal: Step Over, Step Out or Run to cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoalKind {
    Over,
    Out,
    RunTo,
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
    pub from: u32,
    /// The call's disassembly, e.g. `jal msort`.
    pub from_text: String,
    pub func: Option<String>,
    pub start_count: u64,
    /// Stepping out of code no function called (`$ra` = 0).
    pub from_main: bool,
}

/// The last exception taken, with how often it repeated in a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExceptionInfo {
    pub cause: ExceptionCause,
    pub pc: u32,
    pub repeats: u64,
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
/// loop, the last stop as the shell recorded it, and the step count.
///
/// Basic classifier (HOOKS): every phase, and the `Stop` kinds that follow
/// from the runtime error itself. The overlays stay at their defaults until
/// RUN-MODEL fills them (wave 3).
pub fn classify(machine: &Machine, view: &RunView, runner: &RunLoop, now: Instant) -> RunSituation {
    let phase = match &machine.status {
        Status::Idle => Phase::Idle,
        Status::Halted(Halt::Exited { code }) => Phase::Finished { code: *code, exit2: exited_with_exit2(machine) },
        Status::Halted(Halt::DroppedOff { .. }) => Phase::DroppedOff,
        Status::Halted(Halt::Error(e)) => Phase::Stopped(stop_of(machine, e)),
        Status::WaitingForInput(req) => Phase::Waiting(req.clone()),
        Status::Ready if runner.is_running() => {
            let goal = match runner.goal.map(|g| g.kind) {
                Some(StepKind::Over) => Some(GoalKind::Over),
                Some(StepKind::Out) => Some(GoalKind::Out),
                None => runner.run_to.map(|_| GoalKind::RunTo),
            };
            let sleeping = runner.sleep_until.filter(|&t| t > now).map(|t| t - now);
            Phase::Running { goal, sleeping }
        }
        Status::Ready if machine.stats.instructions == 0 => Phase::Ready,
        Status::Ready => Phase::Paused,
    };
    RunSituation { phase, last: view.last.clone(), overlays: Overlays::default(), step: machine.stats.instructions }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_loop::ActiveGoal;
    use mips_core::{MachineConfig, RunOutcome};

    /// A machine with `src` assembled and loaded (step 0).
    fn loaded(src: &str) -> Machine {
        let program = mips_core::assemble(src, &mips_core::AsmOptions::default()).expect("assembles");
        let mut machine = Machine::new(MachineConfig::default());
        machine.load(Arc::new(program));
        machine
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
        assert_eq!(sit.overlays, Overlays::default(), "RUN-MODEL fills the overlays");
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
}
