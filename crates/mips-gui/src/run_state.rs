//! The run situation model (RC §2): one classification of "where the run is",
//! computed once per frame by the shell and read by every Run surface, and
//! the shell-maintained [`RunView`] it is computed from.

use crate::run_loop::{RunLoop, StepKind};
use mips_core::machine::ControlTransfer;
use mips_core::{ExceptionCause, Halt, IoRequest, Machine, Status};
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

/// Classify the run.
pub fn classify(machine: &Machine, view: &RunView, runner: &RunLoop, now: Instant) -> RunSituation {
    // stub → HOOKS: the basic phases only; overlays stay at their defaults (RUN-MODEL).
    let phase = match &machine.status {
        Status::Idle => Phase::Idle,
        Status::Halted(Halt::Exited { code }) => Phase::Finished { code: *code, exit2: false },
        Status::Halted(Halt::DroppedOff { .. }) => Phase::DroppedOff,
        Status::Halted(Halt::Error(e)) => Phase::Stopped(Stop::Other { pc: e.pc, message: e.message.clone() }),
        Status::WaitingForInput(req) => Phase::Waiting(req.clone()),
        Status::Ready if runner.is_running() => {
            let goal = match runner.goal.map(|g| g.kind) {
                Some(StepKind::Over) => Some(GoalKind::Over),
                Some(StepKind::Out) => Some(GoalKind::Out),
                None => runner.run_to.map(|_| GoalKind::RunTo),
            };
            let sleeping = runner.sleep_until.and_then(|t| t.checked_duration_since(now));
            Phase::Running { goal, sleeping }
        }
        Status::Ready if machine.stats.instructions == 0 => Phase::Ready,
        Status::Ready => Phase::Paused,
    };
    RunSituation { phase, last: view.last.clone(), overlays: Overlays::default(), step: machine.stats.instructions }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::MachineConfig;

    #[test]
    fn classify_basic_phases() {
        let machine = Machine::new(MachineConfig::default());
        let view = RunView::default();
        let runner = RunLoop::default();
        let sit = classify(&machine, &view, &runner, Instant::now());
        assert_eq!(sit.phase, Phase::Idle);
        assert_eq!(sit.last, LastStop::Loaded);
        assert_eq!(sit.overlays, Overlays::default());
        let program = mips_core::assemble("main: nop\nnop\n", &mips_core::AsmOptions::default()).unwrap();
        let mut machine = Machine::new(MachineConfig::default());
        machine.load(Arc::new(program));
        assert_eq!(classify(&machine, &view, &runner, Instant::now()).phase, Phase::Ready);
        machine.step();
        assert_eq!(classify(&machine, &view, &runner, Instant::now()).phase, Phase::Paused);
        let mut running = RunLoop::default();
        running.start(Instant::now());
        let phase = classify(&machine, &view, &running, Instant::now()).phase;
        assert_eq!(phase, Phase::Running { goal: None, sleeping: None });
    }
}
