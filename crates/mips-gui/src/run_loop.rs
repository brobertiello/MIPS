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
//! The logic is written against the small [`Engine`] trait so it can be unit
//! tested without a real machine.

use mips_core::{Machine, RunOutcome};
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
}

/// Execute one burst.
///
/// * `exempt_first`: skip the breakpoint check before the first instruction
///   (continuing from a breakpoint, or re-executing a syscall that blocked).
/// * `run_to`: a temporary breakpoint, active only during this burst.
/// * `writes`: receives every byte address written (as reported after each
///   `run` call).
pub fn burst<E: Engine>(
    engine: &mut E,
    budget: Budget,
    chunk: u64,
    exempt_first: bool,
    run_to: Option<u32>,
    writes: &mut HashSet<u32>,
) -> Burst {
    let start = engine.executed();
    let temporary = run_to.filter(|&addr| engine.insert_breakpoint(addr));
    let chunk = chunk.max(1);
    let mut exempt = exempt_first;
    let mut remaining = match budget {
        Budget::Instructions(n) => n,
        Budget::Until(_) => u64::MAX,
    };
    let outcome = loop {
        if remaining == 0 {
            break RunOutcome::Budget;
        }
        let pc = engine.pc();
        if !exempt && engine.has_breakpoint(pc) {
            break RunOutcome::Breakpoint(pc);
        }
        exempt = false;
        let n = match budget {
            Budget::Instructions(_) => 1,
            Budget::Until(_) => chunk,
        };
        let out = engine.run_chunk(n);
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
    Burst { outcome, executed: engine.executed().saturating_sub(start) }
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
    /// Resume execution at this instant (after a `sleep` syscall).
    pub sleep_until: Option<Instant>,
    /// A single step blocked on input; finish it once input arrives.
    pub step_pending: bool,
    /// The breakpoint the program is paused at, if it stopped at one.
    pub paused_at_breakpoint: Option<u32>,
}

impl RunLoop {
    /// Begin (or continue) running at `now`.
    pub fn start(&mut self, now: Instant) {
        self.governor.restart();
        self.last_tick = Some(now);
        self.exempt_next = true;
        self.sleep_until = None;
        self.step_pending = false;
        self.paused_at_breakpoint = None;
    }

    /// Stop running (pause, halt, breakpoint, reset).
    pub fn stop(&mut self) {
        self.last_tick = None;
        self.run_to = None;
        self.sleep_until = None;
    }

    /// Forget everything (new program loaded or machine reset).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Whether a `sleep` syscall is still being waited out.
    pub fn is_sleeping(&self, now: Instant) -> bool {
        self.sleep_until.is_some_and(|t| now < t)
    }

    /// Advance continuous execution by one frame.
    ///
    /// `waiting` is true while the machine is blocked on input; `speed` is in
    /// instructions per second (0 = maximum).
    pub fn tick<E: Engine>(
        &mut self,
        engine: &mut E,
        now: Instant,
        speed: u32,
        waiting: bool,
        writes: &mut HashSet<u32>,
    ) -> Tick {
        if waiting {
            // No credit accumulates while blocked.
            self.last_tick = Some(now);
            return Tick::Blocked;
        }
        if let Some(until) = self.sleep_until {
            if now < until {
                self.last_tick = Some(now);
                return Tick::Sleeping(until - now);
            }
            self.sleep_until = None;
            self.governor.restart();
        }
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
        let mut result = burst(engine, budget, chunk, self.exempt_next, self.run_to, writes);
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
                    let more = burst(engine, budget, chunk, false, self.run_to, writes);
                    result = Burst { outcome: more.outcome, executed: result.executed + more.executed };
                }
                _ => {
                    self.sleep_until = Some(wake);
                    break;
                }
            }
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
        self.governor.until_next(speed)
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
        let b = burst(&mut m, Budget::Instructions(5), 1, true, None, &mut writes);
        assert_eq!(b, Burst { outcome: RunOutcome::Budget, executed: 5 });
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
        let b = burst(&mut m, Budget::Instructions(10), 1, false, None, &mut w);
        assert_eq!(b, Burst { outcome: RunOutcome::Breakpoint(BASE), executed: 0 });
        // Continuing from it executes the first instruction, then stops at the next breakpoint.
        let b = burst(&mut m, Budget::Instructions(10), 1, true, None, &mut w);
        assert_eq!(b, Burst { outcome: RunOutcome::Breakpoint(BASE + 8), executed: 2 });
    }

    #[test]
    fn burst_checks_breakpoints_between_chunks() {
        let mut m = Fake::new(1000);
        // Exactly at a chunk boundary: Machine::run would skip it as its first instruction.
        m.breakpoints.insert(BASE + 4 * 10);
        let mut w = HashSet::new();
        let past = Instant::now() - Duration::from_secs(1);
        let b = burst(&mut m, Budget::Until(past), 10, true, None, &mut w);
        // The deadline has passed, so only one chunk runs.
        assert_eq!(b, Burst { outcome: RunOutcome::Budget, executed: 10 });
        let b = burst(&mut m, Budget::Until(past), 10, false, None, &mut w);
        assert_eq!(b, Burst { outcome: RunOutcome::Breakpoint(BASE + 40), executed: 0 });
    }

    #[test]
    fn run_to_is_temporary() {
        let mut m = Fake::new(100);
        let mut w = HashSet::new();
        let target = BASE + 12;
        let b = burst(&mut m, Budget::Instructions(50), 1, true, Some(target), &mut w);
        assert_eq!(b.outcome, RunOutcome::Breakpoint(target));
        assert_eq!(b.executed, 3);
        assert!(!m.breakpoints.contains(&target), "temporary breakpoint removed");
        // A real breakpoint at the same address is kept.
        m.breakpoints.insert(BASE + 40);
        let b = burst(&mut m, Budget::Instructions(50), 1, true, Some(BASE + 40), &mut w);
        assert_eq!(b.outcome, RunOutcome::Breakpoint(BASE + 40));
        assert!(m.breakpoints.contains(&(BASE + 40)));
    }

    #[test]
    fn burst_reports_halt_and_input() {
        let mut m = Fake::new(3);
        let mut w = HashSet::new();
        let b = burst(&mut m, Budget::Instructions(10), 1, true, None, &mut w);
        assert_eq!(b, Burst { outcome: RunOutcome::Halted, executed: 3 });

        let mut m = Fake::new(10);
        m.special.push((BASE + 4, RunOutcome::NeedsInput));
        let b = burst(&mut m, Budget::Instructions(10), 1, true, None, &mut w);
        assert_eq!(b, Burst { outcome: RunOutcome::NeedsInput, executed: 1 });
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
        assert_eq!(
            rl.tick(&mut m, t0, 10, false, &mut w),
            Tick::Ran(Burst { outcome: RunOutcome::Budget, executed: 1 })
        );
        // 50 ms later at 10/s nothing is due yet.
        match rl.tick(&mut m, t0 + Duration::from_millis(50), 10, false, &mut w) {
            Tick::Wait(d) => assert!(d <= Duration::from_millis(51), "{d:?}"),
            other => panic!("{other:?}"),
        }
        // Another 60 ms makes one instruction due.
        let t = t0 + Duration::from_millis(110);
        assert_eq!(
            rl.tick(&mut m, t, 10, false, &mut w),
            Tick::Ran(Burst { outcome: RunOutcome::Budget, executed: 1 })
        );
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
            Tick::Ran(b) => assert_eq!(b, Burst { outcome: RunOutcome::Sleep(500), executed: 2 }),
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
        assert_eq!(
            rl.tick(&mut m, t0, 1_000, false, &mut w),
            Tick::Ran(Burst { outcome: RunOutcome::NeedsInput, executed: 0 })
        );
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
    fn short_sleeps_do_not_end_the_frame_at_max_speed() {
        // A loop of `sleep 0`: every one ends at once, so the frame keeps running.
        let mut m = Fake::new(100);
        for k in 1..=5 {
            m.special.push((BASE + 8 * k, RunOutcome::Sleep(0)));
        }
        let mut w = HashSet::new();
        let mut rl = RunLoop::default();
        let t0 = Instant::now();
        rl.start(t0);
        match rl.tick(&mut m, t0, 0, false, &mut w) {
            Tick::Ran(b) => assert_eq!(b, Burst { outcome: RunOutcome::Halted, executed: 100 }),
            other => panic!("{other:?}"),
        }
        assert_eq!(rl.sleep_until, None);
        // A sleep longer than the frame still ends it.
        let mut m = Fake::new(100);
        m.special.push((BASE + 8, RunOutcome::Sleep(200)));
        rl.start(t0);
        match rl.tick(&mut m, Instant::now(), 0, false, &mut w) {
            Tick::Ran(b) => assert_eq!(b, Burst { outcome: RunOutcome::Sleep(200), executed: 3 }),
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
}
