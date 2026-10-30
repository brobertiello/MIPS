//! Continuous execution on the UI thread, with speed control.
//!
//! The app shell calls [`RunLoop::tick`] once per frame while a program is
//! running. At "Max" speed it executes `Machine::run(10_000)` repeatedly for
//! about 12 ms; at a paced speed it credits the elapsed time and executes that
//! many instructions one at a time (so every step's memory writes are seen and
//! breakpoints are checked before every instruction). A `sleep` syscall
//! pauses execution for its duration counted from when it ran; at "Max" speed
//! a sleep that ends within the frame's budget is waited out in the frame.
//!
//! `Machine::run` never checks the breakpoint on the *first* instruction of a
//! call (so that continuing from a breakpoint works). Because the loop calls
//! `run` many times, it performs that check itself before every call except
//! the very first one after the user pressed Run / Continue.
//!
//! **Step Over / Step Out** run with a [`Goal`] (see `mips_core::Goal`): the
//! loop then executes one instruction per `run` call and checks the goal
//! before each one, so it stops exactly where the call returns. Breakpoints
//! and input waits work as in an ordinary run, and these runs always go at
//! maximum speed (a step should not take minutes at a slow speed setting).
//!
//! The logic is written against the small [`Engine`] trait so it can be unit
//! tested without a real machine.

use crate::run_state::RunTrack;
use mips_core::{Goal, Machine, RunOutcome};
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// Speed presets offered in the toolbar, in instructions per second.
/// `0` means "as fast as possible".
pub const SPEED_PRESETS: [u32; 9] = [1, 2, 5, 10, 30, 100, 1_000, 10_000, 0];

/// Instructions per `Machine::run` call at maximum speed.
pub const MAX_SPEED_CHUNK: u64 = 10_000;

/// Execution time budget per frame at maximum speed.
pub const MAX_SPEED_FRAME: Duration = Duration::from_millis(12);

/// Longest frame interval credited to the paced accumulator, so that a stall
/// (e.g. a blocking file dialog) does not cause a huge burst afterwards.
const MAX_CREDIT_SECS: f64 = 0.25;

/// Human-readable label for a speed value, e.g. `"Max"` or `"1,000 instr/s"`.
pub fn speed_label(speed: u32) -> String {
    match speed {
        0 => "Max".to_string(),
        1 => "1 instr/s".to_string(),
        n => format!("{} instr/s", group_thousands(n as u64)),
    }
}

/// Short label for the header's Speed button: `"30/s"`, `"1,000/s"` or `"Max"`.
pub fn speed_short(speed: u32) -> String {
    match speed {
        0 => "Max".to_string(),
        n => format!("{}/s", group_thousands(u64::from(n))),
    }
}

/// `1234567` → `"1,234,567"`.
pub fn group_thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Paces execution at a fixed number of instructions per second by
/// accumulating fractional instruction credit between frames.
#[derive(Clone, Debug, Default)]
pub struct Governor {
    credit: f64,
}

impl Governor {
    /// Start a new run: the first instruction is due immediately.
    pub fn restart(&mut self) {
        self.credit = 1.0;
    }

    /// Credit `dt` seconds at `speed` instructions/second and return how many
    /// whole instructions should execute now.
    pub fn take(&mut self, dt: f64, speed: u32) -> u64 {
        if speed == 0 {
            return 0;
        }
        let dt = if dt.is_finite() { dt.clamp(0.0, MAX_CREDIT_SECS) } else { 0.0 };
        self.credit += dt * f64::from(speed);
        let whole = self.credit.floor();
        self.credit -= whole;
        whole as u64
    }

    /// Time until the next instruction is due at `speed`.
    pub fn until_next(&self, speed: u32) -> Duration {
        if speed == 0 {
            return Duration::ZERO;
        }
        let missing = (1.0 - self.credit).max(0.0);
        Duration::from_secs_f64(missing / f64::from(speed))
    }
}

/// The parts of [`Machine`] the run loop needs.
pub trait Engine {
    /// Address of the next instruction to execute.
    fn pc(&self) -> u32;
    /// Whether `addr` has a breakpoint.
    fn has_breakpoint(&self, addr: u32) -> bool;
    /// Set a breakpoint; returns true if it was not already set.
    fn insert_breakpoint(&mut self, addr: u32) -> bool;
    /// Clear a breakpoint.
    fn remove_breakpoint(&mut self, addr: u32);
    /// Execute up to `max` instructions (see [`Machine::run`]).
    fn run_chunk(&mut self, max: u64) -> RunOutcome;
    /// Byte addresses written by the most recent instruction.
    fn last_writes(&self) -> &[u32];
    /// Instructions executed so far (statistics counter).
    fn executed(&self) -> u64;
    /// Check a Step Over / Step Out goal before the next instruction (see
    /// [`Machine::goal_reached`]).
    fn goal_reached(&self, goal: &mut Goal) -> bool;
}

impl Engine for Machine {
    fn pc(&self) -> u32 {
        self.cpu.pc
    }

    fn has_breakpoint(&self, addr: u32) -> bool {
        self.breakpoints.contains(&addr)
    }

    fn insert_breakpoint(&mut self, addr: u32) -> bool {
        self.breakpoints.insert(addr)
    }

    fn remove_breakpoint(&mut self, addr: u32) {
        self.breakpoints.remove(&addr);
    }

    fn run_chunk(&mut self, max: u64) -> RunOutcome {
        self.run(max)
    }

    fn last_writes(&self) -> &[u32] {
        &self.last_writes
    }

    fn executed(&self) -> u64 {
        self.stats.instructions
    }

    fn goal_reached(&self, goal: &mut Goal) -> bool {
        Machine::goal_reached(self, goal)
    }
}

/// Which debugger command a [`Goal`] belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
    /// Step Over: run a call to completion.
    Over,
    /// Step Out: run until the current function returns.
    Out,
}

/// A Step Over / Step Out in progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActiveGoal {
    pub kind: StepKind,
    pub goal: Goal,
    /// PC when the command was given.
    pub from: u32,
    /// Instructions executed (statistics counter) when the command was given.
    pub start_count: u64,
}

/// How much work one burst may do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Budget {
    /// Exactly this many instructions (paced speeds), one per `run` call.
    Instructions(u64),
    /// `run(chunk)` calls until the deadline passes (maximum speed).
    Until(Instant),
}

/// What a burst did.
#[derive(Clone, Debug, PartialEq)]
pub struct Burst {
    /// Why the burst ended; `Budget` means the program is still runnable.
    pub outcome: RunOutcome,
    /// Instructions executed during the burst.
    pub executed: u64,
    /// The burst stopped because the Step Over / Step Out goal was reached
    /// (before executing the instruction at the PC; `outcome` is `Budget`).
    pub goal_reached: bool,
}

/// Execute one burst.
///
/// * `exempt_first`: skip the breakpoint check before the first instruction
///   (continuing from a breakpoint, or re-executing a syscall that blocked).
/// * `run_to`: a temporary breakpoint, active only during this burst.
/// * `goal`: a Step Over / Step Out goal, checked before every instruction
///   (the first one too); the burst then executes one instruction per `run`
///   call. It is updated only for instructions that really executed (not
///   for a syscall that blocked on input, nor when an interrupt was taken
///   instead), so it is advanced exactly once per executed instruction.
/// * `writes`: receives every byte address written (as reported after each
///   `run` call).
#[allow(clippy::too_many_arguments)]
pub fn burst<E: Engine>(
    engine: &mut E,
    budget: Budget,
    chunk: u64,
    exempt_first: bool,
    run_to: Option<u32>,
    mut goal: Option<&mut Goal>,
    writes: &mut HashSet<u32>,
) -> Burst {
    let start = engine.executed();
    let temporary = run_to.filter(|&addr| engine.insert_breakpoint(addr));
    let chunk = chunk.max(1);
    let mut exempt = exempt_first;
    let mut reached = false;
    let mut remaining = match budget {
        Budget::Instructions(n) => n,
        Budget::Until(_) => u64::MAX,
    };
    let outcome = loop {
        if remaining == 0 {
            break RunOutcome::Budget;
        }
        let pc = engine.pc();
        // The goal as it will be once the instruction at the PC has executed.
        let mut next_goal = None;
        if let Some(g) = goal.as_deref() {
            let mut next = *g;
            if engine.goal_reached(&mut next) {
                reached = true;
                break RunOutcome::Budget;
            }
            next_goal = Some(next);
        }
        if !exempt && engine.has_breakpoint(pc) {
            break RunOutcome::Breakpoint(pc);
        }
        exempt = false;
        let n = match budget {
            _ if goal.is_some() => 1,
            Budget::Instructions(_) => 1,
            Budget::Until(_) => chunk,
        };
        let before = engine.executed();
        let out = engine.run_chunk(n);
        if let (Some(g), Some(next)) = (goal.as_deref_mut(), next_goal)
            && engine.executed() > before
        {
            *g = next;
        }
        writes.extend(engine.last_writes().iter().copied());
        match out {
            RunOutcome::Budget => {
                remaining = remaining.saturating_sub(n);
                if let Budget::Until(deadline) = budget
                    && Instant::now() >= deadline
                {
                    break RunOutcome::Budget;
                }
            }
            other => break other,
        }
    };
    if let Some(addr) = temporary {
        engine.remove_breakpoint(addr);
    }
    Burst { outcome, executed: engine.executed().saturating_sub(start), goal_reached: reached }
}

/// Result of one [`RunLoop::tick`].
#[derive(Clone, Debug, PartialEq)]
pub enum Tick {
    /// Nothing is due yet (paced speed); call again after this long.
    Wait(Duration),
    /// Sleeping after a `sleep` syscall; call again after this long.
    Sleeping(Duration),
    /// Blocked until the user provides input or answers a dialog.
    Blocked,
    /// Instructions were executed.
    Ran(Burst),
}

/// State of continuous execution, owned by the app shell.
#[derive(Clone, Debug, Default)]
pub struct RunLoop {
    governor: Governor,
    last_tick: Option<Instant>,
    /// Skip the breakpoint check on the next instruction.
    pub exempt_next: bool,
    /// Temporary breakpoint for "Run to cursor".
    pub run_to: Option<u32>,
    /// The Step Over / Step Out in progress, if any.
    pub goal: Option<ActiveGoal>,
    /// Resume execution at this instant (after a `sleep` syscall).
    pub sleep_until: Option<Instant>,
    /// A single step blocked on input; finish it once input arrives.
    pub step_pending: bool,
    /// The breakpoint the program is paused at, if it stopped at one.
    pub paused_at_breakpoint: Option<u32>,
    /// Run time before the current stretch (see [`RunLoop::run_wall`]).
    wall: Duration,
    /// When the current stretch of running began (`None` while stopped or blocked on input).
    wall_since: Option<Instant>,
    /// The run view's bookkeeping (seek, goal callee, refusal and snapshot times).
    pub track: RunTrack,
}

impl RunLoop {
    /// Begin (or continue) running at `now`.
    pub fn start(&mut self, now: Instant) {
        self.governor.restart();
        self.last_tick = Some(now);
        self.wall_since = Some(now);
        self.exempt_next = true;
        self.sleep_until = None;
        self.step_pending = false;
        self.paused_at_breakpoint = None;
    }

    /// Stop running (pause, halt, breakpoint, reset).
    pub fn stop(&mut self) {
        self.pause_wall(Instant::now());
        self.last_tick = None;
        self.run_to = None;
        self.goal = None;
        self.sleep_until = None;
    }

    /// The speed to run at: Step Over / Step Out always run at maximum speed.
    pub fn effective_speed(&self, speed: u32) -> u32 {
        if self.goal.is_some() { 0 } else { speed }
    }

    /// Forget everything (new program loaded or machine reset).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether continuous execution is active (between `start` and `stop`).
    pub fn is_running(&self) -> bool {
        self.last_tick.is_some()
    }

    /// Whether a `sleep` syscall is still being waited out.
    pub fn is_sleeping(&self, now: Instant) -> bool {
        self.sleep_until.is_some_and(|t| now < t)
    }

    /// What is left of the `sleep` being waited out (`None` when not sleeping).
    pub fn sleep_left(&self, now: Instant) -> Option<Duration> {
        self.sleep_until.filter(|&t| t > now).map(|t| t - now)
    }

    /// How long the program has run since it was loaded or reset (the wall
    /// time of the run): every stretch between `start` and `stop`, without
    /// the time spent blocked on input. Sleeps count.
    pub fn run_wall(&self, now: Instant) -> Duration {
        self.wall + self.wall_since.map_or(Duration::ZERO, |t| now.saturating_duration_since(t))
    }

    /// End the current stretch of running time at `now`.
    fn pause_wall(&mut self, now: Instant) {
        if let Some(since) = self.wall_since.take() {
            self.wall += now.saturating_duration_since(since);
        }
    }

    /// Advance continuous execution by one frame.
    ///
    /// `waiting` is true while the machine is blocked on input; `speed` is in
    /// instructions per second (0 = maximum; a Step Over / Step Out always
    /// runs at maximum speed).
    pub fn tick<E: Engine>(
        &mut self,
        engine: &mut E,
        now: Instant,
        speed: u32,
        waiting: bool,
        writes: &mut HashSet<u32>,
    ) -> Tick {
        if waiting {
            // No credit (and no run time) accumulates while blocked.
            self.last_tick = Some(now);
            self.pause_wall(now);
            return Tick::Blocked;
        }
        if self.wall_since.is_none() {
            self.wall_since = Some(now);
        }
        if let Some(until) = self.sleep_until {
            if now < until {
                self.last_tick = Some(now);
                return Tick::Sleeping(until - now);
            }
            self.sleep_until = None;
            self.governor.restart();
        }
        let speed = self.effective_speed(speed);
        let dt = self.last_tick.map(|t| now.saturating_duration_since(t).as_secs_f64()).unwrap_or(0.0);
        self.last_tick = Some(now);
        let (budget, chunk) = if speed == 0 {
            (Budget::Until(now + MAX_SPEED_FRAME), MAX_SPEED_CHUNK)
        } else {
            let n = self.governor.take(dt, speed);
            if n == 0 {
                return Tick::Wait(self.governor.until_next(speed));
            }
            (Budget::Instructions(n), 1)
        };
        let mut goal = self.goal.map(|g| g.goal);
        let mut result = burst(engine, budget, chunk, self.exempt_next, self.run_to, goal.as_mut(), writes);
        self.exempt_next = false;
        while let RunOutcome::Sleep(ms) = result.outcome {
            // The sleep lasts `ms` from when the syscall ran, not from the
            // start of the frame (the burst may already have run for a while).
            let wake = Instant::now().max(now) + Duration::from_millis(u64::from(ms));
            match budget {
                // At maximum speed a sleep that ends within this frame's budget
                // is waited out here and the burst goes on, so that a loop of
                // short sleeps is not slowed down to one sleep per frame.
                Budget::Until(deadline) if wake < deadline => {
                    std::thread::sleep(wake.saturating_duration_since(Instant::now()));
                    let more = burst(engine, budget, chunk, false, self.run_to, goal.as_mut(), writes);
                    result = Burst {
                        outcome: more.outcome,
                        executed: result.executed + more.executed,
                        goal_reached: more.goal_reached,
                    };
                }
                _ => {
                    self.sleep_until = Some(wake);
                    break;
                }
            }
        }
        if let (Some(active), Some(goal)) = (self.goal.as_mut(), goal) {
            active.goal = goal;
        }
        match result.outcome {
            // The blocked syscall re-executes once input arrives; do not stop
            // at its breakpoint a second time.
            RunOutcome::NeedsInput => self.exempt_next = true,
            RunOutcome::Breakpoint(addr) => self.paused_at_breakpoint = Some(addr),
            _ => {}
        }
        Tick::Ran(result)
    }

    /// How long the UI may wait before the next tick is useful.
    pub fn repaint_after(&self, now: Instant, speed: u32) -> Duration {
        if let Some(until) = self.sleep_until {
            return until.saturating_duration_since(now);
        }
        self.governor.until_next(self.effective_speed(speed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fake machine: executes `program_len` instructions linearly from 0x0040_0000,
    /// with scripted special outcomes at given addresses.
    struct Fake {
        pc: u32,
        executed: u64,
        breakpoints: HashSet<u32>,
        writes: Vec<u32>,
        /// Address → outcome returned instead of executing that instruction.
        special: Vec<(u32, RunOutcome)>,
        end: u32,
        calls: Vec<u64>,
    }

    const BASE: u32 = 0x0040_0000;

    /// A burst that ended without reaching a goal.
    fn done(outcome: RunOutcome, executed: u64) -> Burst {
        Burst { outcome, executed, goal_reached: false }
    }

    impl Fake {
        fn new(len: u32) -> Self {
            Self {
                pc: BASE,
                executed: 0,
                breakpoints: HashSet::new(),
                writes: Vec::new(),
                special: Vec::new(),
                end: BASE + 4 * len,
                calls: Vec::new(),
            }
        }
    }

    impl Engine for Fake {
        fn pc(&self) -> u32 {
            self.pc
        }
        fn has_breakpoint(&self, addr: u32) -> bool {
            self.breakpoints.contains(&addr)
        }
        fn insert_breakpoint(&mut self, addr: u32) -> bool {
            self.breakpoints.insert(addr)
        }
        fn remove_breakpoint(&mut self, addr: u32) {
            self.breakpoints.remove(&addr);
        }
        fn run_chunk(&mut self, max: u64) -> RunOutcome {
            self.calls.push(max);
            for i in 0..max {
                if i > 0 && self.breakpoints.contains(&self.pc) {
                    return RunOutcome::Breakpoint(self.pc);
                }
                if self.pc >= self.end {
                    return RunOutcome::Halted;
                }
                if let Some((_, out)) = self.special.iter().find(|(a, _)| *a == self.pc) {
                    let out = out.clone();
                    if out != RunOutcome::NeedsInput {
                        self.pc += 4;
                        self.executed += 1;
                    }
                    return out;
                }
                self.writes = vec![self.pc];
                self.pc += 4;
                self.executed += 1;
            }
            RunOutcome::Budget
        }
        fn last_writes(&self) -> &[u32] {
            &self.writes
        }
        fn executed(&self) -> u64 {
            self.executed
        }
        /// Only `Return` goals (by address) are modelled: the fake has no instructions.
        fn goal_reached(&self, goal: &mut Goal) -> bool {
            matches!(*goal, Goal::Return { addr, .. } if addr == self.pc)
        }
    }

    #[test]
    fn governor_paces_whole_instructions() {
        let mut g = Governor::default();
        g.restart();
        // First instruction is due immediately.
        assert_eq!(g.take(0.0, 2), 1);
        // 0.25 s at 2/s = half an instruction.
        assert_eq!(g.take(0.25, 2), 0);
        assert_eq!(g.take(0.25, 2), 1);
        // Long stalls are clamped to 0.25 s of credit.
        assert_eq!(g.take(10.0, 100), 25);
        assert_eq!(g.take(f64::NAN, 100), 0);
        assert_eq!(g.take(1.0, 0), 0);
    }

    #[test]
    fn governor_reports_time_until_next() {
        let mut g = Governor::default();
        assert_eq!(g.until_next(0), Duration::ZERO);
        assert_eq!(g.until_next(10), Duration::from_millis(100));
        g.take(0.05, 10); // half an instruction of credit
        let wait = g.until_next(10).as_secs_f64();
        assert!((wait - 0.05).abs() < 1e-9, "{wait}");
    }

    #[test]
    fn labels() {
        assert_eq!(speed_label(0), "Max");
        assert_eq!(speed_label(1), "1 instr/s");
        assert_eq!(speed_label(10_000), "10,000 instr/s");
        assert_eq!(speed_short(0), "Max");
        assert_eq!(speed_short(30), "30/s");
        assert_eq!(speed_short(1_000), "1,000/s");
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1_000), "1,000");
        assert_eq!(group_thousands(1_234_567), "1,234,567");
        assert!(SPEED_PRESETS.contains(&0));
    }

    #[test]
    fn burst_counts_instructions_and_writes() {
        let mut m = Fake::new(100);
        let mut writes = HashSet::new();
        let b = burst(&mut m, Budget::Instructions(5), 1, true, None, None, &mut writes);
        assert_eq!(b, done(RunOutcome::Budget, 5));
        assert_eq!(m.pc, BASE + 20);
        assert_eq!(writes.len(), 5, "paced bursts see every step's writes");
        assert!(m.calls.iter().all(|&n| n == 1));
    }

    #[test]
    fn burst_stops_before_breakpoint_except_first() {
        let mut m = Fake::new(100);
        m.breakpoints.insert(BASE);
        m.breakpoints.insert(BASE + 8);
        let mut w = HashSet::new();
        // Starting on a breakpoint without exemption stops immediately.
        let b = burst(&mut m, Budget::Instructions(10), 1, false, None, None, &mut w);
        assert_eq!(b, done(RunOutcome::Breakpoint(BASE), 0));
        // Continuing from it executes the first instruction, then stops at the next breakpoint.
        let b = burst(&mut m, Budget::Instructions(10), 1, true, None, None, &mut w);
        assert_eq!(b, done(RunOutcome::Breakpoint(BASE + 8), 2));
    }

    #[test]
    fn burst_checks_breakpoints_between_chunks() {
        let mut m = Fake::new(1000);
        // Exactly at a chunk boundary: Machine::run would skip it as its first instruction.
        m.breakpoints.insert(BASE + 4 * 10);
        let mut w = HashSet::new();
        let past = Instant::now() - Duration::from_secs(1);
        let b = burst(&mut m, Budget::Until(past), 10, true, None, None, &mut w);
        // The deadline has passed, so only one chunk runs.
        assert_eq!(b, done(RunOutcome::Budget, 10));
        let b = burst(&mut m, Budget::Until(past), 10, false, None, None, &mut w);
        assert_eq!(b, done(RunOutcome::Breakpoint(BASE + 40), 0));
    }

    #[test]
    fn run_to_is_temporary() {
        let mut m = Fake::new(100);
        let mut w = HashSet::new();
        let target = BASE + 12;
        let b = burst(&mut m, Budget::Instructions(50), 1, true, Some(target), None, &mut w);
        assert_eq!(b.outcome, RunOutcome::Breakpoint(target));
        assert_eq!(b.executed, 3);
        assert!(!m.breakpoints.contains(&target), "temporary breakpoint removed");
        // A real breakpoint at the same address is kept.
        m.breakpoints.insert(BASE + 40);
        let b = burst(&mut m, Budget::Instructions(50), 1, true, Some(BASE + 40), None, &mut w);
        assert_eq!(b.outcome, RunOutcome::Breakpoint(BASE + 40));
        assert!(m.breakpoints.contains(&(BASE + 40)));
    }

    #[test]
    fn burst_reports_halt_and_input() {
        let mut m = Fake::new(3);
        let mut w = HashSet::new();
        let b = burst(&mut m, Budget::Instructions(10), 1, true, None, None, &mut w);
        assert_eq!(b, done(RunOutcome::Halted, 3));

        let mut m = Fake::new(10);
        m.special.push((BASE + 4, RunOutcome::NeedsInput));
        let b = burst(&mut m, Budget::Instructions(10), 1, true, None, None, &mut w);
        assert_eq!(b, done(RunOutcome::NeedsInput, 1));
        assert_eq!(m.pc, BASE + 4, "blocked syscall not executed");
    }

    #[test]
    fn tick_paced_and_blocked() {
        let mut m = Fake::new(100);
        let mut w = HashSet::new();
        let mut rl = RunLoop::default();
        let t0 = Instant::now();
        rl.start(t0);
        // First instruction immediately.
        assert_eq!(rl.tick(&mut m, t0, 10, false, &mut w), Tick::Ran(done(RunOutcome::Budget, 1)));
        // 50 ms later at 10/s nothing is due yet.
        match rl.tick(&mut m, t0 + Duration::from_millis(50), 10, false, &mut w) {
            Tick::Wait(d) => assert!(d <= Duration::from_millis(51), "{d:?}"),
            other => panic!("{other:?}"),
        }
        // Another 60 ms makes one instruction due.
        let t = t0 + Duration::from_millis(110);
        assert_eq!(rl.tick(&mut m, t, 10, false, &mut w), Tick::Ran(done(RunOutcome::Budget, 1)));
        // Blocked: no credit accrues.
        assert_eq!(rl.tick(&mut m, t + Duration::from_secs(5), 10, true, &mut w), Tick::Blocked);
        assert!(matches!(rl.tick(&mut m, t + Duration::from_millis(5_010), 10, false, &mut w), Tick::Wait(_)));
    }

    #[test]
    fn tick_handles_sleep_and_input_exemption() {
        let mut m = Fake::new(100);
        m.special.push((BASE + 4, RunOutcome::Sleep(500)));
        let mut w = HashSet::new();
        let mut rl = RunLoop::default();
        let t0 = Instant::now();
        rl.start(t0);
        match rl.tick(&mut m, t0, 0, false, &mut w) {
            Tick::Ran(b) => assert_eq!(b, done(RunOutcome::Sleep(500), 2)),
            other => panic!("{other:?}"),
        }
        assert!(rl.is_sleeping(t0 + Duration::from_millis(100)));
        // About 400 ms are left (the sleep began when the syscall ran, a moment after t0).
        let about_400 = |d: Duration| d >= Duration::from_millis(400) && d < Duration::from_millis(450);
        match rl.tick(&mut m, t0 + Duration::from_millis(100), 0, false, &mut w) {
            Tick::Sleeping(d) => assert!(about_400(d), "{d:?}"),
            other => panic!("{other:?}"),
        }
        assert!(about_400(rl.repaint_after(t0 + Duration::from_millis(100), 0)));
        assert!(!rl.is_sleeping(t0 + Duration::from_millis(600)));

        // A syscall with a breakpoint that blocks on input is not stopped at again on resume.
        let mut m = Fake::new(100);
        m.special.push((BASE, RunOutcome::NeedsInput));
        m.breakpoints.insert(BASE);
        let mut rl = RunLoop::default();
        rl.start(t0);
        assert_eq!(rl.tick(&mut m, t0, 1_000, false, &mut w), Tick::Ran(done(RunOutcome::NeedsInput, 0)));
        assert!(rl.exempt_next);
        m.special.clear(); // input arrived
        match rl.tick(&mut m, t0 + Duration::from_millis(5), 1_000, false, &mut w) {
            Tick::Ran(b) => assert_eq!(b.outcome, RunOutcome::Budget),
            other => panic!("{other:?}"),
        }
        assert!(m.pc > BASE);
    }

    /// An engine whose every `run` call takes `delay` (a long burst).
    struct Slow {
        inner: Fake,
        delay: Duration,
    }

    impl Engine for Slow {
        fn pc(&self) -> u32 {
            self.inner.pc()
        }
        fn has_breakpoint(&self, addr: u32) -> bool {
            self.inner.has_breakpoint(addr)
        }
        fn insert_breakpoint(&mut self, addr: u32) -> bool {
            self.inner.insert_breakpoint(addr)
        }
        fn remove_breakpoint(&mut self, addr: u32) {
            self.inner.remove_breakpoint(addr)
        }
        fn run_chunk(&mut self, max: u64) -> RunOutcome {
            std::thread::sleep(self.delay);
            self.inner.run_chunk(max)
        }
        fn last_writes(&self) -> &[u32] {
            self.inner.last_writes()
        }
        fn executed(&self) -> u64 {
            self.inner.executed()
        }
        fn goal_reached(&self, goal: &mut Goal) -> bool {
            self.inner.goal_reached(goal)
        }
    }

    #[test]
    fn a_sleep_starts_when_the_syscall_runs() {
        let mut inner = Fake::new(10);
        inner.special.push((BASE, RunOutcome::Sleep(50)));
        let mut m = Slow { inner, delay: Duration::from_millis(30) };
        let mut w = HashSet::new();
        let mut rl = RunLoop::default();
        let t0 = Instant::now();
        rl.start(t0);
        match rl.tick(&mut m, t0, 1_000, false, &mut w) {
            Tick::Ran(b) => assert_eq!(b.outcome, RunOutcome::Sleep(50)),
            other => panic!("{other:?}"),
        }
        // The syscall ran 30 ms into the frame: the program sleeps until 80 ms, not 50.
        let until = rl.sleep_until.expect("sleeping");
        assert!(until >= t0 + Duration::from_millis(80), "woke {:?} after the frame start", until - t0);
    }

    #[test]
    #[ignore = "wall-clock: asserts a 12 ms frame budget (PLAN §0 rule 13); run with --ignored"]
    fn short_sleeps_do_not_end_the_frame_at_max_speed() {
        // A loop of `sleep 0`: every one ends at once, so the frame keeps running.
        // (The frame has a 12 ms budget: on a heavily loaded machine the test
        // thread can be descheduled for longer, so a few attempts are allowed.)
        let mut w = HashSet::new();
        let mut rl = RunLoop::default();
        let t0 = Instant::now();
        let mut last = None;
        for _attempt in 0..5 {
            let mut m = Fake::new(100);
            for k in 1..=5 {
                m.special.push((BASE + 8 * k, RunOutcome::Sleep(0)));
            }
            rl = RunLoop::default();
            let now = Instant::now();
            rl.start(now);
            let tick = rl.tick(&mut m, now, 0, false, &mut w);
            if tick == Tick::Ran(done(RunOutcome::Halted, 100)) {
                last = None;
                break;
            }
            last = Some(tick);
        }
        assert_eq!(last, None, "the frame stopped at a sleep 0");
        assert_eq!(rl.sleep_until, None);
        // A sleep longer than the frame still ends it.
        let mut m = Fake::new(100);
        m.special.push((BASE + 8, RunOutcome::Sleep(200)));
        rl.start(t0);
        match rl.tick(&mut m, Instant::now(), 0, false, &mut w) {
            Tick::Ran(b) => assert_eq!(b, done(RunOutcome::Sleep(200), 3)),
            other => panic!("{other:?}"),
        }
        assert!(rl.is_sleeping(Instant::now()));
    }

    #[test]
    fn tick_records_breakpoint_and_stop_clears_run_to() {
        let mut m = Fake::new(100);
        m.breakpoints.insert(BASE + 8);
        let mut w = HashSet::new();
        let mut rl = RunLoop::default();
        let t0 = Instant::now();
        rl.start(t0);
        rl.run_to = Some(BASE + 40);
        match rl.tick(&mut m, t0, 0, false, &mut w) {
            Tick::Ran(b) => assert_eq!(b.outcome, RunOutcome::Breakpoint(BASE + 8)),
            other => panic!("{other:?}"),
        }
        assert_eq!(rl.paused_at_breakpoint, Some(BASE + 8));
        rl.stop();
        assert_eq!(rl.run_to, None);
        rl.start(t0);
        assert_eq!(rl.paused_at_breakpoint, None);
        assert!(rl.exempt_next);
    }

    #[test]
    fn a_goal_stops_before_the_instruction_where_it_is_reached() {
        let mut m = Fake::new(100);
        let mut w = HashSet::new();
        let mut goal = Goal::Return { addr: BASE + 12, sp: 0 };
        let soon = Instant::now() + Duration::from_secs(10);
        // Even at maximum speed (chunks of 10) the goal is checked before every instruction.
        let b = burst(&mut m, Budget::Until(soon), 10, true, None, Some(&mut goal), &mut w);
        assert_eq!(b, Burst { outcome: RunOutcome::Budget, executed: 3, goal_reached: true });
        assert!(m.calls.iter().all(|&n| n == 1), "one instruction per run call: {:?}", m.calls);
        // A breakpoint before the goal still stops the command.
        let mut m = Fake::new(100);
        m.breakpoints.insert(BASE + 8);
        let b = burst(&mut m, Budget::Until(soon), 10, true, None, Some(&mut goal), &mut w);
        assert_eq!(b, done(RunOutcome::Breakpoint(BASE + 8), 2));
        // The goal is checked on the first instruction too (which is exempt from its breakpoint).
        let mut m = Fake::new(100);
        let mut here = Goal::Return { addr: BASE, sp: 0 };
        let b = burst(&mut m, Budget::Instructions(5), 1, true, None, Some(&mut here), &mut w);
        assert!(b.goal_reached && b.executed == 0);
    }

    /// An engine whose goal check counts calls (as Step Out counts `jal`s) and
    /// whose instructions all block on input.
    struct Blocked(Fake);

    impl Engine for Blocked {
        fn pc(&self) -> u32 {
            self.0.pc()
        }
        fn has_breakpoint(&self, addr: u32) -> bool {
            self.0.has_breakpoint(addr)
        }
        fn insert_breakpoint(&mut self, addr: u32) -> bool {
            self.0.insert_breakpoint(addr)
        }
        fn remove_breakpoint(&mut self, addr: u32) {
            self.0.remove_breakpoint(addr)
        }
        fn run_chunk(&mut self, _max: u64) -> RunOutcome {
            RunOutcome::NeedsInput
        }
        fn last_writes(&self) -> &[u32] {
            &[]
        }
        fn executed(&self) -> u64 {
            self.0.executed()
        }
        fn goal_reached(&self, goal: &mut Goal) -> bool {
            if let Goal::Out { depth } = goal {
                *depth += 1;
            }
            false
        }
    }

    #[test]
    fn a_goal_advances_only_for_instructions_that_executed() {
        let mut m = Blocked(Fake::new(10));
        let mut w = HashSet::new();
        let mut goal = Goal::Out { depth: 0 };
        for _ in 0..3 {
            let b = burst(&mut m, Budget::Instructions(5), 1, true, None, Some(&mut goal), &mut w);
            assert_eq!(b.outcome, RunOutcome::NeedsInput);
        }
        assert_eq!(goal, Goal::Out { depth: 0 }, "the blocked instruction is counted once it runs, not before");
    }

    /// `main` reads n, calls the recursive `fact(n)` and exits.
    const FACT: &str = "
        .text
main:   li   $v0, 5
        syscall
        move $a0, $v0
        jal  fact
        move $s0, $v0
        li   $v0, 10
        syscall
fact:   addi $sp, $sp, -8
        sw   $ra, 4($sp)
        sw   $a0, 0($sp)
        li   $v0, 1
        blez $a0, done
        addi $a0, $a0, -1
        jal  fact
        lw   $a0, 0($sp)
        mul  $v0, $v0, $a0
done:   lw   $ra, 4($sp)
        addi $sp, $sp, 8
        jr   $ra
";

    fn fact_machine() -> Machine {
        let program = mips_core::assemble(FACT, &mips_core::AsmOptions::default()).expect("assembles");
        let mut m = Machine::new(mips_core::MachineConfig::default());
        m.load(std::sync::Arc::new(program));
        m
    }

    fn start_goal(rl: &mut RunLoop, m: &Machine, kind: StepKind, goal: Goal, now: Instant) {
        rl.start(now);
        rl.goal = Some(ActiveGoal { kind, goal, from: m.cpu.pc, start_count: m.stats.instructions });
    }

    #[test]
    fn step_over_a_recursive_call_runs_at_full_speed_and_stops_after_it() {
        let mut m = fact_machine();
        let mut w = HashSet::new();
        m.push_input("5\n");
        for _ in 0..3 {
            m.step(); // li, syscall (read 5), move
        }
        let call = m.cpu.pc;
        let goal = m.step_over_goal().expect("jal is a call");
        let mut rl = RunLoop::default();
        let t0 = Instant::now();
        start_goal(&mut rl, &m, StepKind::Over, goal, t0);
        // At 1 instruction per second a step over still finishes in one frame.
        match rl.tick(&mut m, t0, 1, false, &mut w) {
            Tick::Ran(b) => assert!(b.goal_reached && b.executed > 40, "{b:?}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(m.cpu.pc, call + 4, "stopped right after the call");
        assert_eq!(m.cpu.reg(2), 120, "5! computed");
        assert_eq!(m.cpu.reg(29), mips_core::layout::SP_INIT, "every frame popped");
        assert_eq!(rl.goal.map(|g| g.kind), Some(StepKind::Over), "the shell clears it when it stops");
        rl.stop();
        assert_eq!(rl.goal, None);
        assert_eq!(rl.effective_speed(10), 10);
    }

    #[test]
    fn breakpoints_and_input_waits_interrupt_a_step_over() {
        let program = mips_core::assemble(FACT, &mips_core::AsmOptions::default()).unwrap();
        let mul = program.text.iter().find(|e| e.source.starts_with("mul")).unwrap().addr;
        let mut m = fact_machine();
        let mut w = HashSet::new();
        // Step over the read: it blocks (the run keeps its goal), then continues once input arrives.
        m.step(); // li $v0, 5
        assert_eq!(m.step_over_goal(), None, "a syscall is not a call: Step Over is a plain step");
        let mut rl = RunLoop::default();
        let t0 = Instant::now();
        m.step(); // blocks on read_int
        assert!(m.pending_request().is_some());
        m.push_input("3\n");
        assert_eq!(m.step(), mips_core::StepOutcome::Executed);
        m.step(); // move $a0, $v0
        let goal = m.step_over_goal().unwrap();
        m.breakpoints.insert(mul);
        start_goal(&mut rl, &m, StepKind::Over, goal, t0);
        match rl.tick(&mut m, t0, 0, false, &mut w) {
            Tick::Ran(b) => assert_eq!((b.outcome, b.goal_reached), (RunOutcome::Breakpoint(mul), false)),
            other => panic!("{other:?}"),
        }
        assert_eq!(m.cpu.pc, mul);
    }

    #[test]
    fn step_out_returns_to_the_caller_of_the_current_activation() {
        let mut m = fact_machine();
        let mut w = HashSet::new();
        m.push_input("4\n");
        // Into fact(4), then into fact(3).
        let mut calls = 0;
        while calls < 2 {
            if m.current_instruction().map(|i| i.op) == Some(mips_core::isa::Op::Jal) {
                calls += 1;
            }
            m.step();
        }
        let sp = m.cpu.reg(29);
        let mut rl = RunLoop::default();
        let t0 = Instant::now();
        start_goal(&mut rl, &m, StepKind::Out, m.step_out_goal(), t0);
        match rl.tick(&mut m, t0, 0, false, &mut w) {
            Tick::Ran(b) => assert!(b.goal_reached, "{b:?}"),
            other => panic!("{other:?}"),
        }
        assert_eq!(m.cpu.reg(29), sp, "fact(3)'s frame popped, back in fact(4)");
        assert_eq!(m.current_instruction().map(|i| i.op), Some(mips_core::isa::Op::Lw));
        assert_eq!(m.cpu.reg(2), 6, "fact(3) returned 3! = 6");
    }

    #[test]
    fn run_wall_counts_running_time_but_not_input_waits() {
        let t0 = Instant::now();
        let s = Duration::from_secs;
        let mut rl = RunLoop::default();
        assert_eq!(rl.run_wall(t0), Duration::ZERO, "nothing ran yet");
        rl.start(t0);
        assert_eq!(rl.run_wall(t0 + s(2)), s(2));
        let mut fake = Fake::new(1_000);
        let mut w = HashSet::new();
        // Blocked on input from 2 s to 5 s: not counted.
        assert_eq!(rl.tick(&mut fake, t0 + s(2), 1, true, &mut w), Tick::Blocked);
        assert_eq!(rl.run_wall(t0 + s(5)), s(2));
        rl.tick(&mut fake, t0 + s(5), 1, false, &mut w);
        assert_eq!(rl.run_wall(t0 + s(6)), s(3), "running again from 5 s");
        rl.clear();
        assert_eq!(rl.run_wall(t0 + s(7)), Duration::ZERO, "a load or reset starts over");
    }

    #[test]
    fn sleep_left_counts_down_to_none() {
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        let mut rl = RunLoop::default();
        assert_eq!(rl.sleep_left(t0), None);
        rl.sleep_until = Some(t0 + ms(300));
        assert_eq!(rl.sleep_left(t0), Some(ms(300)));
        assert_eq!(rl.sleep_left(t0 + ms(100)), Some(ms(200)));
        assert_eq!(rl.sleep_left(t0 + ms(300)), None, "over");
    }
}
