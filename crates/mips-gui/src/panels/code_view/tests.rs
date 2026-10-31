//! Tests of the run story and the hint engine (RC §3.3–§3.7, §5, §6): every
//! crumb, banner (B1–B27), row and history-label template, table-driven from
//! small assembled programs, and the hint engine's lookup rules.

use super::hints::{Hint, HintEngine, LineSpan, fmt_value, last_writer, preview_text};
use super::story::*;
use crate::breakpoint_list::BreakpointBook;
use crate::panels::{Action, RefTarget};
use crate::run_loop::{ActiveGoal, RunLoop, StepKind};
use crate::run_state::{
    BackRefusal, ExceptionInfo, GoalKind, HANDLER_LOOP_MIN, LastStop, Phase, RunSituation, RunView, classify,
    goal_callee, goal_info, note_exception,
};
use crate::settings::{Settings, SettingsFocus};
use crate::wb::Role;
use mips_core::isa::Op;
use mips_core::layout::{Segment, TEXT_BASE};
use mips_core::{AsmOptions, Machine, MachineConfig, MachineEvent, Program, RegSlot, RunOutcome, SourceLoc};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A recursive factorial, `main` calling `fact(3)` (line numbers in the comments).
const FACT: &str = "\
main:   li   $a0, 3              # 1
        jal  fact                # 2
        move $s0, $v0            # 3
        li   $v0, 10             # 4
        syscall                  # 5
fact:   addi $sp, $sp, -8        # 6
        sw   $ra, 4($sp)         # 7
        sw   $a0, 0($sp)         # 8
        slti $t0, $a0, 2         # 9
        beq  $t0, $zero, recurse # 10
        li   $v0, 1              # 11
        addi $sp, $sp, 8         # 12
        jr   $ra                 # 13
recurse: addi $a0, $a0, -1       # 14
        jal  fact                # 15
        lw   $a0, 0($sp)         # 16
        lw   $ra, 4($sp)         # 17
        mul  $v0, $a0, $v0       # 18
        addi $sp, $sp, 8         # 19
        jr   $ra                 # 20
";

/// An overflow handler that skips the faulting instruction.
const OV_HANDLED: &str = "\
.text
main: li $t0, 0x7fffffff
      addi $t1, $t0, 1
      li $v0, 10
      syscall
.ktext 0x80000180
handler: mfc0 $k0, $14
      addi $k0, $k0, 4
      mtc0 $k0, $14
      eret
";

/// A keyboard interrupt handler; `main` waits in a loop.
const KEYS: &str = "\
.text
main: lui $t1, 0xffff
      li $t0, 2
      sw $t0, 0($t1)
loop: j loop
.ktext 0x80000180
kbd_int: lui $k1, 0xffff
      lw $k0, 4($k1)
      eret
";

/// A handler that never moves EPC past the faulting `addi`.
const STUCK: &str = "\
.text
main: li $t0, 0x7fffffff
loop: addi $t1, $t0, 1
      j loop
.ktext 0x80000180
      eret
";

/// A machine, its run view and run loop, and what the story reads.
struct Fx {
    m: Machine,
    view: RunView,
    runner: RunLoop,
    settings: Settings,
    book: BreakpointBook,
    /// Replaces the classified phase (sleeps).
    phase: Option<Phase>,
}

impl Fx {
    fn load(src: &str) -> Self {
        Self::load_with(src, MachineConfig::default())
    }

    fn load_with(src: &str, config: MachineConfig) -> Self {
        let opts = AsmOptions { file_name: "fact.asm".to_string(), ..AsmOptions::default() };
        let program = mips_core::assemble(src, &opts).unwrap_or_else(|e| panic!("{src}: {e:?}"));
        let mut m = Machine::new(config);
        m.load(Arc::new(program));
        Self {
            m,
            view: RunView::default(),
            runner: RunLoop::default(),
            settings: Settings::default(),
            book: BreakpointBook::default(),
            phase: None,
        }
    }

    fn step(mut self, n: usize) -> Self {
        for _ in 0..n {
            self.m.step();
        }
        self.view.note_step(self.m.stats.instructions);
        self.view.last = LastStop::Step;
        self
    }

    /// Step until `done` holds.
    fn until(mut self, done: impl Fn(&Machine) -> bool) -> Self {
        for _ in 0..10_000 {
            if done(&self.m) {
                self.view.note_step(self.m.stats.instructions);
                self.view.last = LastStop::Step;
                return self;
            }
            self.m.step();
        }
        panic!("never got there");
    }

    /// Run until the program stops (a halt, an input wait or a breakpoint).
    fn run(mut self) -> Self {
        let outcome = self.m.run(100_000);
        assert_ne!(outcome, RunOutcome::Budget, "the program never stopped");
        self.view.note_step(self.m.stats.instructions);
        self
    }

    /// Continue to the next breakpoint stop, as the shell records it.
    fn hit_breakpoint(mut self, addr: u32) -> Self {
        self.m.breakpoints.insert(addr);
        if self.m.cpu.pc == addr {
            self.m.step();
        }
        assert_eq!(self.m.run(100_000), RunOutcome::Breakpoint(addr));
        self.book.record_hit(addr);
        let step = self.m.stats.instructions;
        self.view.record_hit(step, addr);
        self.view.note_step(step);
        self.view.last = LastStop::Breakpoint { addr, hit: self.book.hits(addr) };
        self
    }

    fn sit(&self) -> RunSituation {
        let mut sit = classify(&self.m, &self.view, &self.runner, Instant::now());
        if let Some(phase) = &self.phase {
            sit.phase = phase.clone();
        }
        sit
    }

    fn with<R>(&self, f: impl FnOnce(&StoryCtx) -> R) -> R {
        let sit = self.sit();
        let view = RunView { situation: sit.clone(), ..self.view.clone() };
        let cx = StoryCtx {
            machine: &self.m,
            situation: &sit,
            run_view: &view,
            breakpoints: &self.book,
            settings: &self.settings,
        };
        f(&cx)
    }

    fn crumb(&self) -> String {
        self.with(crumb)
    }

    fn banner(&self) -> Option<BannerSpec> {
        self.with(banner)
    }

    fn rows(&self) -> Vec<RowOverride> {
        self.with(row_overrides)
    }

    fn history(&self) -> String {
        self.with(history_label)
    }

    fn strip(&self) -> Option<(Role, String)> {
        self.with(top_strip)
    }

    fn focus(&self) -> Option<SourceLoc> {
        self.with(focus_line)
    }

    fn program(&self) -> &Program {
        self.m.program.as_deref().expect("loaded")
    }

    /// The first address of source line `n`.
    fn addr(&self, n: u32) -> u32 {
        self.program().first_address_for_line(line(n)).unwrap_or_else(|| panic!("no code on line {n}"))
    }

    fn steps(&self) -> u64 {
        self.m.stats.instructions
    }

    /// The hints of every line (all visible), with the machine's own preview.
    fn hints(&mut self) -> HashMap<SourceLoc, Hint> {
        let preview = self.m.preview_next();
        let spans = spans(self.program());
        let mut engine = HintEngine::new();
        self.with(|cx| engine.hints(cx.machine, cx, preview.as_ref(), &spans).clone())
    }

    /// Hint texts by line number (hints that only carry a row kind left out).
    fn hint_texts(&mut self) -> Vec<(u32, String)> {
        let mut texts: Vec<(u32, String)> =
            self.hints().into_iter().filter(|(_, h)| !h.text.is_empty()).map(|(l, h)| (l.line, h.text)).collect();
        texts.sort();
        texts
    }
}

fn line(n: u32) -> SourceLoc {
    SourceLoc::new(0, n)
}

/// One span per source line with code.
fn spans(program: &Program) -> Vec<LineSpan> {
    let mut out: Vec<LineSpan> = Vec::new();
    for (i, e) in program.text.iter().enumerate() {
        match out.last_mut() {
            Some(s) if s.loc == e.loc && s.entries.end == i => s.entries.end = i + 1,
            _ => out.push(LineSpan { loc: e.loc, entries: i..i + 1 }),
        }
    }
    out
}

fn labels(b: &BannerSpec) -> Vec<&str> {
    b.actions.iter().map(|(l, _)| l.as_str()).collect()
}

/// (role, title, text) of a banner.
fn parts(b: &BannerSpec) -> (Role, &str, &str) {
    (b.role, b.title.as_str(), b.text.as_str())
}

fn row(rows: &[RowOverride], n: u32) -> Option<(RowKind, Option<&str>)> {
    rows.iter().find(|r| r.loc == line(n)).map(|r| (r.kind, r.hint.as_deref()))
}

/// FACT stepped to the first return into `fact(2)` (line 16).
fn fact_first_return() -> Fx {
    Fx::load(FACT).until(|m| m.cpu.pc == 0x0040_003c)
}

// ---------------------------------------------------------------- fmt and helpers

#[test]
fn values_are_hex_for_pointers_cp0_and_large_values_else_signed_decimal() {
    let gpr = |r: u8| Some(RegSlot::Gpr(r));
    assert_eq!(fmt_value(gpr(29), 0x7fff_eff4, None), "7fffeff4", "$sp");
    assert_eq!(fmt_value(gpr(30), 0, None), "00000000", "$fp");
    assert_eq!(fmt_value(gpr(28), 0x1000_8000, None), "10008000", "$gp");
    assert_eq!(fmt_value(gpr(31), 0x0040_0038, None), "00400038", "$ra");
    assert_eq!(fmt_value(Some(RegSlot::Cp0(14)), 0x48, None), "00000048", "CP0");
    assert_eq!(fmt_value(gpr(8), 0x30, Some(Op::Mfc0)), "00000030", "made by mfc0");
    assert_eq!(fmt_value(gpr(4), 0x1001_0000, Some(Op::Lui)), "10010000", "made by lui / la");
    assert_eq!(fmt_value(gpr(8), 0, None), "0");
    assert_eq!(fmt_value(gpr(16), 4096, None), "4096");
    assert_eq!(fmt_value(gpr(8), 65_535, None), "65535");
    assert_eq!(fmt_value(gpr(8), 65_536, None), "00010000", "at 65,536 it turns hex");
    assert_eq!(fmt_value(gpr(8), (-65_535i32) as u32, None), "-65535");
    assert_eq!(fmt_value(gpr(8), (-65_536i32) as u32, None), "ffff0000");
    assert_eq!(fmt_value(None, (-6i32) as u32, None), "-6");
    assert_eq!(fmt_value(gpr(8), 0x8000_0000, None), "80000000", "i32::MIN does not overflow");
}

#[test]
fn ordinals_and_frame_texts() {
    let cases =
        [(1, "1st"), (2, "2nd"), (3, "3rd"), (4, "4th"), (11, "11th"), (12, "12th"), (13, "13th"), (21, "21st")];
    for (n, text) in cases {
        assert_eq!(ordinal(n), text);
    }
    assert_eq!(ordinal(1_001), "1,001st");
    assert_eq!(frame_text("fact", Some(2)), "fact(2)");
    assert_eq!(frame_text("f", Some((-99_999i32) as u32)), "f(-99999)");
    assert_eq!(frame_text("f", Some(100_000)), "f", "a big $a0 is no argument (D30)");
    assert_eq!(frame_text("f", Some((-100_000i32) as u32)), "f");
    assert_eq!(frame_text("main", None), "main");
}

#[test]
fn functions_are_the_entry_and_the_call_targets_not_loop_labels() {
    let fx = Fx::load(FACT);
    let entries = function_entries(fx.program(), true);
    assert_eq!(entries, vec![TEXT_BASE, fx.addr(6)], "main and fact; recurse: is a label, not a function");
    assert_eq!(function_start(&entries, fx.addr(15)), Some(fx.addr(6)));
    assert_eq!(function_name(&fx.m, fx.addr(15)).as_deref(), Some("fact"));
    let fx = Fx::load(OV_HANDLED);
    assert!(function_entries(fx.program(), true).contains(&0x8000_0180), "the handler");
}

// ---------------------------------------------------------------- crumbs (RC §3.3)

#[test]
fn crumbs_name_the_file_the_call_frames_and_the_line() {
    let fx = fact_first_return();
    assert_eq!(fx.crumb(), "fact.asm · main ▸ fact(3) ▸ fact(2) ▸ line 16");
    assert_eq!(fx.focus(), Some(line(16)));
    // Three or more calls of the same function collapse.
    let deep = Fx::load(&FACT.replacen("li   $a0, 3", "li   $a0, 5", 1)).until(|m| m.cpu.pc == 0x0040_0028);
    assert_eq!(deep.crumb(), "fact.asm · main ▸ fact ×5 ▸ line 11");
    // A deep recursion is one part, with the count grouped.
    let src = "main: li $a0, 0
jal f
li $v0, 10
syscall
f: addi $a0, $a0, 1
jal f
";
    let deep = Fx::load(src).until(|m| m.call_stack().len() == 3_000);
    assert_eq!(deep.crumb(), "fact.asm · main ▸ f ×3,000 ▸ line 5");
    // Before anything ran.
    let fresh = Fx::load(FACT);
    assert_eq!(fresh.crumb(), "fact.asm · main ▸ line 1 · just reset — nothing has run yet");
    // Without a program there is no crumb.
    let idle = Fx { m: Machine::new(MachineConfig::default()), ..Fx::load(FACT) };
    assert_eq!(idle.crumb(), "");
    assert_eq!(idle.focus(), None);
}

#[test]
fn crumbs_of_runs_in_progress() {
    // Running live: no position, values come back when paused.
    let mut fx = Fx::load(FACT).step(3);
    fx.runner.start(Instant::now());
    fx.view.live = true;
    assert_eq!(fx.crumb(), "fact.asm · running — values appear when paused");
    // Stepping over a call: the caller's frames and the call.
    let mut fx = Fx::load(FACT).step(1);
    let info = goal_info(&fx.m, GoalKind::Over, None);
    let goal = fx.m.step_over_goal().expect("a call");
    fx.runner.start(Instant::now());
    fx.runner.goal = Some(ActiveGoal { kind: StepKind::Over, goal, from: info.from, start_count: info.start_count });
    fx.view.goal = Some(info);
    fx.view.live = true;
    let fx = fx.step(5);
    assert_eq!(fx.crumb(), "fact.asm · main ▸ line 2 · stepping over jal fact");
    assert_eq!(fx.focus(), Some(line(2)), "the call stays in sight");
    // R85: stepping over the recursive call inside fact(3) names fact(3), not
    // the deeper frames the call pushes while it runs.
    let mut fx = Fx::load(FACT).until(|m| {
        m.call_stack().len() == 1
            && m.program.as_ref().and_then(|p| p.text_at(m.cpu.pc)).map(|t| t.loc.line) == Some(15)
    });
    let info = goal_info(&fx.m, GoalKind::Over, None);
    assert_eq!(info.call_depth, 1);
    let goal = fx.m.step_over_goal().expect("a call");
    fx.runner.start(Instant::now());
    fx.runner.goal = Some(ActiveGoal { kind: StepKind::Over, goal, from: info.from, start_count: info.start_count });
    fx.view.goal = Some(info);
    fx.view.live = true;
    let fx = fx.step(9);
    assert!(fx.m.call_stack().len() >= 2, "inside the deeper call");
    assert_eq!(fx.crumb(), "fact.asm · main ▸ fact(3) ▸ line 15 · stepping over jal fact");
    // Step Out from main runs like Continue.
    let mut fx = Fx::load(FACT).step(1);
    let info = goal_info(&fx.m, GoalKind::Out, None);
    fx.runner.start(Instant::now());
    let goal = fx.m.step_out_goal();
    fx.runner.goal = Some(ActiveGoal { kind: StepKind::Out, goal, from: info.from, start_count: info.start_count });
    fx.view.goal = Some(info);
    fx.view.live = true;
    assert_eq!(fx.crumb(), "fact.asm · F11 pressed in main (line 2, $ra = 0) — running like Continue");
}

#[test]
fn crumbs_of_a_paced_sleep_name_the_loop_and_the_syscall() {
    let src = "main: li $t0, 1\nloop: li $a0, 500\nli $v0, 32\nsyscall\nj loop\n";
    let mut fx = Fx::load(src).step(4);
    fx.runner.start(Instant::now());
    fx.phase = Some(Phase::Running { goal: None, sleeping: Some(Duration::from_millis(312)) });
    assert_eq!(fx.crumb(), "fact.asm · main ▸ loop ▸ line 4 · syscall 32 (sleep)");
    assert_eq!(fx.focus(), Some(line(4)), "the sleeping syscall");
    assert_eq!(row(&fx.rows(), 4), Some((RowKind::Run, Some("◔ sleeping · 312 ms left"))));
    assert_eq!(fx.history(), "recording · 4 steps (sleep adds none)");
    // At Max, a sleep is a running run.
    fx.view.live = true;
    assert_eq!(fx.crumb(), "fact.asm · running — values appear when paused");
}

#[test]
fn crumbs_of_finished_and_stopped_programs() {
    let cases: [(&str, &str); 11] = [
        (FACT, "fact.asm · finished · numbers show how many times each line ran"),
        ("main: li $a0, 3\nli $v0, 17\nsyscall\n", "fact.asm · finished at main ▸ line 3"),
        ("main: nop\nnop\n", "fact.asm · finished after line 2"),
        ("main: jr $ra\n", "fact.asm · stopped after line 1 · PC = 0x00000000"),
        ("main: li $v0, 99\nsyscall\n", "fact.asm · main ▸ line 2 · syscall"),
        ("main: addi $sp, $sp, -6\nsw $ra, 4($sp)\n", "fact.asm · main ▸ line 2 · stopped by an exception"),
        (
            "main: li $t0, 0x7fffffff\nli $t1, 1\nadd $t2, $t0, $t1\n",
            "fact.asm · main ▸ line 3 · stopped by an exception",
        ),
        ("main: li $t1, 0\nteq $t1, $zero\n", "fact.asm · main ▸ line 2 · stopped by a trap"),
        ("main: li $t0, 6\nli $t1, 0\ndiv $t2, $t0, $t1\n", "fact.asm · main ▸ line 3 · stopped inside div"),
        ("main: la $t0, main\nsw $zero, 0($t0)\n", "fact.asm · main ▸ line 2 · Self-modifying code is off"),
        ("main: break 3\n", "fact.asm · main ▸ line 1 · stopped by a break instruction"),
    ];
    for (src, crumb) in cases {
        assert_eq!(Fx::load(src).run().crumb(), crumb, "{src}");
    }
    // A break the last branch jumped to says where from.
    let src = "main: li $t0, 13\nslti $t1, $t0, 13\nbeq $t1, $zero, too_big\nnop\ntoo_big: break 1\n";
    let fx = Fx::load(src).run();
    assert_eq!(fx.crumb(), "fact.asm · main ▸ line 5 · beq on line 3 jumped here");
}

#[test]
fn crumbs_while_waiting_for_input() {
    let fx = Fx::load("main: li $v0, 5\nsyscall\n").run();
    assert_eq!(fx.crumb(), "fact.asm · main ▸ line 2 · syscall 5 (read_int)");
    let fx = Fx::load("main: la $a0, m\nli $v0, 54\nsyscall\n.data\nm: .asciiz \"n?\"\n").run();
    assert_eq!(fx.crumb(), "fact.asm · main ▸ line 3 · syscall 54 (InputDialogString)");
}

#[test]
fn crumbs_in_the_exception_handler() {
    let fx = Fx::load(OV_HANDLED).until(|m| m.cpu.pc == 0x8000_018c);
    assert_eq!(fx.crumb(), "fact.asm · ⚡ exception handler (.ktext) ▸ line 10 · from addi on line 3");
    let fx = keyboard_interrupt();
    assert_eq!(fx.crumb(), "fact.asm · ⚡ interrupt ▸ kbd_int ▸ line 8 · main was at line 5");
    let fx = stuck(false);
    let passes = fx.view.last_exception.expect("exceptions").repeats;
    assert_eq!(
        fx.crumb(),
        format!("fact.asm · ⚡ exception handler · pass {}", crate::run_loop::group_thousands(passes))
    );
}

#[test]
fn crumb_tails_of_paused_states() {
    // Rewound.
    let mut fx = Fx::load(FACT).step(10);
    assert!(fx.m.step_back() && fx.m.step_back());
    fx.view.last = LastStop::Seek;
    assert_eq!(fx.crumb(), "fact.asm · main ▸ fact(3) ▸ line 15 · viewing the past");
    // A silent division by zero.
    let fx = silent_div();
    assert_eq!(fx.crumb(), "fact.asm · main ▸ line 5 · no exception happened");
    // Back refused with the history off.
    let mut fx = Fx::load_with(FACT, MachineConfig { history_limit: 0, ..MachineConfig::default() }).step(3);
    fx.view.back_refused = Some(BackRefusal::HistoryOff);
    assert_eq!(fx.crumb(), "fact.asm · main ▸ fact(3) ▸ line 7 · step-back history is off");
    // Back from a Step Out.
    let fx = stepped_out();
    assert_eq!(fx.crumb(), "fact.asm · main ▸ line 3 · back from fact(3)");
}

// ---------------------------------------------------------------- banners (RC §3.4)

fn run_stop(src: &str) -> Fx {
    let fx = Fx::load(src).run();
    assert!(matches!(fx.sit().phase, Phase::Stopped(_)), "{src}: {:?}", fx.sit().phase);
    fx
}

/// FACT after a Step Out of `fact(3)` back into `main`.
fn stepped_out() -> Fx {
    step_out(Fx::load(FACT).step(2))
}

/// Step Out of the current function, as the shell records it.
fn step_out(mut fx: Fx) -> Fx {
    let info = goal_info(&fx.m, GoalKind::Out, None);
    let callee = goal_callee(&fx.m, GoalKind::Out);
    let mut goal = fx.m.step_out_goal();
    while !fx.m.goal_reached(&mut goal) {
        fx.m.step();
    }
    let count = fx.m.stats.instructions - info.start_count;
    fx.view.note_step(fx.m.stats.instructions);
    fx.view.last = LastStop::GoalDone { kind: GoalKind::Out, from: info.from, count, callee };
    fx
}

/// KEYS, paused in the handler before it reads the key `a`.
fn keyboard_interrupt() -> Fx {
    let mut fx = Fx::load(KEYS).step(5);
    fx.m.mem.devices.push_key(b'a');
    fx.until(|m| Segment::of(m.cpu.pc) == Segment::KText).step(1)
}

/// STUCK after 2,000 steps, paused in the handler with the repeats counted
/// (and, when `rewound`, one step behind the newest).
fn stuck(rewound: bool) -> Fx {
    stuck_at(STUCK, 0x8000_0180, rewound)
}

/// `src` after 2,000 steps of a handler loop, paused at its `eret` with the
/// repeats counted (and, when `rewound`, one step behind the newest).
fn stuck_at(src: &str, eret: u32, rewound: bool) -> Fx {
    let mut fx = Fx::load(src);
    fx.m.run(2_000);
    let mut last = None;
    for event in fx.m.drain_events() {
        if let MachineEvent::ExceptionVectored { cause, pc, .. } = event {
            last = Some(note_exception(last, cause, pc, true));
        }
    }
    let last: ExceptionInfo = last.expect("exceptions were taken");
    assert!(last.repeats >= HANDLER_LOOP_MIN);
    fx.view.last_exception = Some(last);
    let mut fx = fx.until(|m| m.cpu.pc == eret);
    fx.view.last = LastStop::UserPause { during: None };
    if rewound {
        fx.m.step();
        fx.view.note_step(fx.m.stats.instructions);
        assert!(fx.m.step_back());
    }
    fx
}

/// A real `div` by zero, then `mflo` read the stale LO; paused on line 5.
fn silent_div() -> Fx {
    Fx::load("main: li $t1, 0\nli $t0, 7\ndiv $t0, $t1\nmflo $t2\nnop\n").step(4)
}

#[test]
fn b1_to_b10_stops() {
    let ex = || Action::ShowReference(RefTarget::Topic("exceptions-and-interrupts".to_string()));
    // B1: a store into .text.
    let b = run_stop("main: la $t0, main\nsw $zero, 0($t0)\n").banner().expect("B1");
    assert_eq!(
        parts(&b),
        (Role::Error, "Store into .text blocked (AdES)", "0x00400000 is in .text, which is read-only")
    );
    assert_eq!(b.actions[0], ("◀ Back".to_string(), Action::StepBack));
    let setting = Action::OpenSettingsAt(SettingsFocus::SelfModifyingCode);
    assert_eq!(b.actions[1], ("Settings ▸ Self-modifying code".to_string(), setting));
    // B2: a misaligned store, and an access below .text.
    let b = run_stop("main: addi $sp, $sp, -6\nsw $ra, 4($sp)\n").banner().expect("B2");
    assert_eq!(
        parts(&b),
        (Role::Error, "Address error on store (AdES)", "sw needs a multiple of 4 — $sp + 4 = 0x7fffeffa")
    );
    assert_eq!(b.actions, vec![("◀ Back".to_string(), Action::StepBack), ("Explain".to_string(), ex())]);
    let b = run_stop("main: lw $t0, 16($zero)\n").banner().expect("B2 below .text");
    assert_eq!(parts(&b), (Role::Error, "Address error on load (AdEL)", "0x00000010 is below .text (reserved)"));
    // B3: overflow, both ways.
    let b = run_stop("main: li $t0, 0x7fffffff\nli $t1, 1\nadd $t2, $t0, $t1\n").banner().expect("B3");
    let text = "2147483648 needs 33 bits as a signed value · $t2 was not changed · addu would wrap";
    assert_eq!(parts(&b), (Role::Error, "Arithmetic overflow (Ov)", text));
    assert_eq!(labels(&b), ["◀ Back", "Explain"]);
    let b = run_stop("main: li $t0, -2147483648\nli $t1, 1\nsub $t2, $t0, $t1\n").banner().expect("B3 sub");
    assert_eq!(b.text, "-2147483649 needs 33 bits as a signed value · $t2 was not changed · subu would wrap");
    let b = run_stop("main: li $t0, 0x7fffffff\naddi $t3, $t0, 1\n").banner().expect("B3 addi");
    assert_eq!(b.text, "2147483648 needs 33 bits as a signed value · $t3 was not changed · addiu would wrap");
    // B4: a trap.
    let b = run_stop("main: li $t1, 0\nteq $t1, $zero\n").banner().expect("B4");
    let text = "teq $t1, $zero fired: 0 == 0 · a trap is an assertion that stops the program";
    assert_eq!(parts(&b), (Role::Error, "Trap (Tr)", text));
    // B5: division by zero inside a div pseudo-instruction.
    let b = run_stop("main: li $t0, 6\nli $t1, 0\ndiv $t2, $t0, $t1\n").banner().expect("B5");
    let text = "div $t2, $t0, $t1 runs break when the divisor is 0 — so Cause says Bp (9), not a divide error";
    assert_eq!(parts(&b), (Role::Error, "Division by zero", text));
    assert_eq!(b.actions[1], ("Explain".to_string(), Action::ShowReference(RefTarget::Pseudo("div".to_string()))));
    // B6: a break, with and without the jump that landed on it.
    let b = run_stop("main: break 3\n").banner().expect("B6");
    let text = "break instruction executed (code 3) · break stops the program on purpose";
    assert_eq!(parts(&b), (Role::Error, "Break instruction (Bp)", text));
    assert_eq!(b.actions[1], ("Explain".to_string(), Action::ShowReference(RefTarget::Instruction(Op::Break))));
    let src = "main: li $t0, 13\nslti $t1, $t0, 13\nbeq $t1, $zero, too_big\nnop\ntoo_big: break 1\n";
    let fx = run_stop(src);
    let b = fx.banner().expect("B6 jumped");
    assert_eq!(b.actions[1], ("Show line 3".to_string(), Action::ShowInText(fx.addr(3))));
    // B7: a reserved instruction.
    let mut fx = Fx::load("main: nop\nnop\n");
    fx.m.mem.poke_u32(TEXT_BASE + 4, 0xFC00_0000);
    let fx = fx.run();
    let b = fx.banner().expect("B7");
    assert_eq!(parts(&b), (Role::Error, "Reserved instruction (RI)", "0xfc000000 is not a MIPS32 instruction"));
    // B8: an unknown syscall, blaming the line that set $v0.
    let b = run_stop("main: li $v0, 99\nnop\nsyscall\n").banner().expect("B8");
    let text = "$v0 must hold a service number — line 1 sets 99";
    assert_eq!(parts(&b), (Role::Error, "Unknown syscall 99", text));
    let list = Action::ShowReference(RefTarget::Topic("syscalls-and-io".to_string()));
    assert_eq!(b.actions[1], ("Syscall list".to_string(), list));
    // B9: a bad jump, from main's jr $ra and into data.
    let b = run_stop("main: jr $ra\n").banner().expect("B9");
    let text = "main ended with jr $ra but $ra was 0 — end with li $v0, 10 / syscall";
    assert_eq!(parts(&b), (Role::Error, "Address error (AdEL) at 0x00000000", text));
    let b = run_stop(".data\nx: .word 0\n.text\nmain: la $t0, x\njr $t0\n").banner().expect("B9 data");
    assert_eq!(b.text, "jr $t0 jumped to 0x10010000, which is not code");
    // B10: any other runtime error.
    let mut fx = Fx::load("main: li $v0, 5\nsyscall\n");
    fx.m.input.push("forty-two\n");
    let fx = fx.run();
    let b = fx.banner().expect("B10");
    assert_eq!((b.role, b.title.as_str()), (Role::Error, "Runtime error"));
    assert!(!b.text.is_empty());
    assert_eq!(labels(&b), ["◀ Back", "Explain"]);
}

#[test]
fn b11_to_b13_finished_programs() {
    let fx = Fx::load(FACT).run();
    let b = fx.banner().expect("B11");
    let text = format!("exit code 0 · {} steps · fact ran 3×", fx.steps());
    assert_eq!(parts(&b), (Role::Ok, "Program finished", text.as_str()));
    assert_eq!(
        b.actions,
        vec![("Back to review".to_string(), Action::StepBack), ("Statistics".to_string(), Action::ShowStatistics)]
    );
    // Without functions there is nothing to count.
    let b = Fx::load("main: li $v0, 10\nsyscall\n").run().banner().expect("B11 plain");
    assert_eq!(b.text, "exit code 0 · 2 steps");
    let b = Fx::load("main: li $a0, 3\nli $v0, 17\nsyscall\n").run().banner().expect("B12");
    let text = "syscall 17 (exit2) · a non-zero code usually means “something went wrong”";
    assert_eq!(parts(&b), (Role::Warn, "Finished with exit code 3", text));
    assert_eq!(labels(&b), ["Back to review"]);
    let b = Fx::load("main: nop\nnop\n").run().banner().expect("B13");
    let text = "it dropped off the bottom — no syscall 10, so the simulator stopped after the last line";
    assert_eq!(parts(&b), (Role::Ok, "Program finished", text));
}

#[test]
fn b14_handler_loop_and_r30_while_rewound() {
    let fx = stuck(false);
    let b = fx.banner().expect("B14");
    let count = crate::run_loop::group_thousands(fx.view.last_exception.expect("loop").repeats);
    let text = format!("same exception ×{count} — EPC never moves past the addi");
    assert_eq!(parts(&b), (Role::Error, "Handler loop", text.as_str()));
    assert_eq!(labels(&b), ["◀ Back", "Explain"]);
    // Rewound, the loop count is from the newest step: the rewound banner shows (R30).
    let fx = stuck(true);
    assert!(fx.sit().overlays.handler_loop.is_some() && fx.sit().overlays.rewound.is_some());
    let g = crate::run_loop::group_thousands;
    assert_eq!(fx.banner().expect("B15").title, format!("Rewound to step {} of {}", g(fx.steps()), g(fx.steps() + 1)));
}

#[test]
fn b15_rewound() {
    let mut fx = Fx::load(FACT).step(12);
    assert!(fx.m.step_back() && fx.m.step_back());
    fx.view.last = LastStop::Seek;
    let b = fx.banner().expect("B15");
    let text = "Step/Continue replay · editing anything drops the 2 later steps";
    assert_eq!(parts(&b), (Role::Hi, "Rewound to step 10 of 12", text));
    assert_eq!(b.actions, vec![("Jump to latest".to_string(), Action::JumpToLatest)]);
}

#[test]
fn b16_b17_goal_runs() {
    let mut fx = Fx::load(FACT).step(1);
    let info = goal_info(&fx.m, GoalKind::Over, None);
    let goal = fx.m.step_over_goal().expect("a call");
    fx.runner.start(Instant::now());
    fx.runner.goal = Some(ActiveGoal { kind: StepKind::Over, goal, from: info.from, start_count: info.start_count });
    fx.view.goal = Some(info);
    fx.view.live = true;
    let b = fx.banner().expect("B16");
    let text = "line 2: jal fact runs at max speed until it returns · F6, F8 or F12 stops it";
    assert_eq!(parts(&b), (Role::Info, "Stepping over the call…", text));
    assert_eq!(b.actions, vec![("❚❚ Pause (F6)".to_string(), Action::Pause)]);
    let mut fx = Fx::load(FACT).step(1);
    let info = goal_info(&fx.m, GoalKind::Out, None);
    let goal = fx.m.step_out_goal();
    fx.runner.start(Instant::now());
    fx.runner.goal = Some(ActiveGoal { kind: StepKind::Out, goal, from: info.from, start_count: info.start_count });
    fx.view.goal = Some(info);
    let b = fx.banner().expect("B17");
    let text = "$ra was 0 at F11: nothing called main · stops at exit, a breakpoint or F6";
    assert_eq!(parts(&b), (Role::Info, "Step Out from main runs like Continue", text));
    assert_eq!(labels(&b), ["❚❚ Pause (F6)"]);
    // A plain run has no banner.
    let mut fx = Fx::load(FACT).step(1);
    fx.runner.start(Instant::now());
    assert!(fx.banner().is_none());
}

#[test]
fn b18_b19_waiting() {
    let cases = [
        ("li $v0, 5", "type a whole number in the console and press Enter"),
        ("li $v0, 6", "type a number (with a point, e.g. 2.5) in the console and press Enter"),
        ("li $v0, 7", "type a number (with a point, e.g. 2.5) in the console and press Enter"),
        (
            "la $a0, buf\nli $a1, 10\nli $v0, 8",
            "type a line of text in the console and press Enter (at most 9 characters are kept)",
        ),
        ("li $v0, 12", "press one key in the console (no Enter needed)"),
    ];
    for (setup, text) in cases {
        let src = format!("main: {setup}\nsyscall\n.data\nbuf: .space 16\n");
        let b = Fx::load(&src).run().banner().expect("B18");
        assert_eq!(parts(&b), (Role::Hi, "Waiting for input", text), "{setup}");
        assert_eq!(b.actions, vec![("Focus console".to_string(), Action::FocusConsoleInput)]);
    }
    let b = Fx::load("main: la $a0, m\nli $v0, 54\nsyscall\n.data\nm: .asciiz \"n?\"\n").run().banner().expect("B19");
    let text = "the program opened a dialog (InputDialogString) — answer it to continue";
    assert_eq!(parts(&b), (Role::Hi, "Waiting for your answer", text));
    assert!(b.actions.is_empty());
}

#[test]
fn b20_paused_at_a_breakpoint() {
    let fx = Fx::load(FACT);
    let beq = fx.addr(10);
    let fx = fx.hit_breakpoint(beq);
    let b = fx.banner().expect("B20");
    assert_eq!(parts(&b), (Role::Error, "Paused at breakpoint", "line 10 · 1st hit · beq will be taken"));
    let actions = vec![
        ("Disable".to_string(), Action::SetBreakpointEnabled(beq, false)),
        ("Remove".to_string(), Action::ToggleBreakpoint(beq)),
    ];
    assert_eq!(b.actions, actions);
    let fx = fx.hit_breakpoint(beq).hit_breakpoint(beq);
    assert_eq!(fx.banner().expect("B20").text, "line 10 · 3rd hit · beq won’t be taken ($t0 = 1)");
    // Once the PC moved on, the banner goes.
    let fx = fx.step(1);
    let mut fx = fx;
    fx.view.last = LastStop::Breakpoint { addr: beq, hit: 3 };
    assert!(fx.banner().is_none_or(|b| b.title != "Paused at breakpoint"));
    // The register the branch tests is named, not $zero.
    let fx = Fx::load("main: li $t0, 0\nbne $zero, $t0, main\nnop\n");
    let bne = fx.addr(2);
    let fx = fx.hit_breakpoint(bne);
    assert_eq!(fx.banner().expect("B20").text, "line 2 · 1st hit · bne won’t be taken ($t0 = 0)");
}

#[test]
fn b21_returned_from_a_step_out() {
    let fx = stepped_out();
    let LastStop::GoalDone { count, .. } = fx.view.last else { panic!() };
    let b = fx.banner().expect("B21");
    let title = format!("Returned to the caller ({count} instructions)");
    let text = "fact(3) ran to its jr $ra · stopped after the jal on line 2 · logged in Messages";
    assert_eq!(parts(&b), (Role::Ok, title.as_str(), text));
    assert_eq!(b.actions, vec![("◀ Back to fact(3)".to_string(), Action::StepBack)]);
}

#[test]
fn b22_b23_in_the_handler() {
    let fx = Fx::load(OV_HANDLED).until(|m| Segment::of(m.cpu.pc) == Segment::KText);
    let addi = fx.addr(3);
    let b = fx.banner().expect("B22");
    let text = "your .ktext code is handling an overflow from line 3";
    assert_eq!(parts(&b), (Role::Info, "Exception handler", text));
    assert_eq!(b.actions, vec![("Show line 3".to_string(), Action::ShowInText(addi))]);
    let fx = keyboard_interrupt();
    let b = fx.banner().expect("B23");
    let text = "key “a” arrived — your handler runs, then eret resumes main";
    assert_eq!(parts(&b), (Role::Info, "Keyboard interrupt", text));
    assert_eq!(b.actions, vec![("Show main".to_string(), Action::ShowInText(fx.addr(5)))]);
}

#[test]
fn b24_silent_division_by_zero() {
    let fx = silent_div();
    let b = fx.banner().expect("B24");
    let text = "div by 0 raised nothing, HI/LO kept (as in MARS) · mflo read an old 0";
    assert_eq!(parts(&b), (Role::Warn, "Division by zero", text));
    assert_eq!(b.actions, vec![("Explain".to_string(), Action::ShowReference(RefTarget::Instruction(Op::Div)))]);
    // Before anything read the stale LO.
    let fx = Fx::load("main: li $t1, 0\nli $t0, 7\ndiv $t0, $t1\nnop\n").step(3);
    assert_eq!(fx.banner().expect("B24").text, "div by 0 raised nothing, HI/LO kept (as in MARS)");
}

#[test]
fn b25_paused_with_f6() {
    let mut fx = Fx::load(FACT).step(5);
    fx.view.last = LastStop::UserPause { during: None };
    let b = fx.banner().expect("B25");
    assert_eq!(parts(&b), (Role::Neutral, "Paused", "you pressed F6 · Continue (F5) resumes at the same speed"));
    assert!(b.actions.is_empty(), "Run to cursor needs a selected line");
    let b = fx.with(|cx| banner_with_selection(cx, Some(0x0040_0044))).expect("B25");
    assert_eq!(b.actions, vec![(RUN_TO_CURSOR.to_string(), Action::RunTo(0x0040_0044))]);
}

#[test]
fn b26_b27_back_refused() {
    let mut fx = Fx::load(FACT);
    fx.view.back_refused = Some(BackRefusal::NothingToUndo);
    let b = fx.banner().expect("B26");
    let text = "no instruction has been executed since the program was loaded or reset — step (F7) or run (F5) first";
    assert_eq!(parts(&b), (Role::Warn, "Nothing to undo", text));
    assert_eq!(b.actions, vec![("Step (F7)".to_string(), Action::Step)]);
    let mut fx = Fx::load_with(FACT, MachineConfig { history_limit: 0, ..MachineConfig::default() }).step(3);
    fx.view.back_refused = Some(BackRefusal::HistoryOff);
    let b = fx.banner().expect("B27");
    let text = "Settings ▸ Machine ▸ Step-back history is 0 steps, so nothing is recorded · 50,000 is the default";
    assert_eq!(parts(&b), (Role::Warn, "Step back is off", text));
    assert_eq!(b.actions, vec![("Open Settings".to_string(), Action::OpenSettingsAt(SettingsFocus::StepBackHistory))]);
}

#[test]
fn quiet_states_have_no_banner() {
    assert!(Fx::load(FACT).banner().is_none(), "ready");
    assert!(fact_first_return().banner().is_none(), "paused after a step");
    let idle = Fx { m: Machine::new(MachineConfig::default()), ..Fx::load(FACT) };
    assert!(idle.banner().is_none());
}

// ---------------------------------------------------------------- rows (RC §3.6)

#[test]
fn rows_of_paused_running_and_waiting_programs() {
    let fx = fact_first_return();
    assert_eq!(fx.rows(), vec![RowOverride { loc: line(16), kind: RowKind::Cur, hint: None }]);
    let mut fx = fx;
    fx.runner.start(Instant::now());
    assert_eq!(row(&fx.rows(), 16), Some((RowKind::Run, Some("▶ running"))));
    let fx = Fx::load("main: li $v0, 5\nsyscall\n").run();
    assert_eq!(row(&fx.rows(), 2), Some((RowKind::Cur, Some("⏳ waiting for read_int"))));
    let fx = Fx::load("main: la $a0, m\nli $v0, 54\nsyscall\n.data\nm: .asciiz \"n?\"\n").run();
    assert_eq!(row(&fx.rows(), 3), Some((RowKind::Cur, Some("⏳ dialog open — answer it"))));
    // Stepping over: the call runs, the return line waits.
    let mut fx = Fx::load(FACT).step(1);
    let info = goal_info(&fx.m, GoalKind::Over, None);
    let goal = fx.m.step_over_goal().expect("a call");
    fx.runner.start(Instant::now());
    fx.runner.goal = Some(ActiveGoal { kind: StepKind::Over, goal, from: info.from, start_count: info.start_count });
    fx.view.goal = Some(info);
    fx.view.live = true;
    let fx = fx.step(5);
    let rows = fx.rows();
    assert_eq!(row(&rows, 2), Some((RowKind::Run, Some("⮩ in fact · 5 instructions so far"))));
    assert_eq!(row(&rows, 3), Some((RowKind::Normal, Some("stops here when fact returns"))));
    // Finished: counts, no current row; dropping off: nothing.
    assert!(Fx::load(FACT).run().rows().is_empty());
    assert!(Fx::load("main: nop\nnop\n").run().rows().is_empty());
}

#[test]
fn rows_of_stops() {
    let cases: [(&str, u32, RowKind, &str); 10] = [
        ("main: li $a0, 3\nli $v0, 17\nsyscall\n", 3, RowKind::Warn, "■ exit(3)"),
        ("main: addi $sp, $sp, -6\nsw $ra, 4($sp)\n", 2, RowKind::Bad, "✕ 7fffeffa not a multiple of 4"),
        ("main: li $t0, 0x7fffffff\nli $t1, 1\nadd $t2, $t0, $t1\n", 3, RowKind::Bad, "✕ 2147483647 + 1 > 2³¹−1"),
        ("main: li $t0, -2147483648\nli $t1, 1\nsub $t2, $t0, $t1\n", 3, RowKind::Bad, "✕ -2147483648 − 1 < −2³¹"),
        ("main: li $t1, 0\nteq $t1, $zero\n", 2, RowKind::Bad, "✕ trap: 0 == 0"),
        ("main: break 1\n", 1, RowKind::Bad, "✕ break 1 · stopped"),
        ("main: li $t0, 6\nli $t1, 0\ndiv $t2, $t0, $t1\n", 3, RowKind::Bad, "✕ divisor $t1 is 0 → break"),
        ("main: la $t0, main\nsw $zero, 0($t0)\n", 2, RowKind::Bad, "✕ 0x00400000 is in .text (read-only)"),
        ("main: jr $ra\n", 1, RowKind::Bad, "$ra = 0 → jumped to 0x00000000"),
        ("main: li $v0, 99\nsyscall\n", 2, RowKind::Bad, "✕ no syscall service 99"),
    ];
    for (src, n, kind, hint) in cases {
        let rows = Fx::load(src).run().rows();
        assert_eq!(row(&rows, n), Some((kind, Some(hint))), "{src}: {rows:?}");
    }
    // The blocked store's target keeps its code.
    let rows = Fx::load("main: la $t0, target\nsw $zero, 0($t0)\ntarget: nop\n").run().rows();
    assert_eq!(row(&rows, 3), Some((RowKind::Normal, Some("unchanged"))));
}

#[test]
fn rows_of_the_handler_loop_and_the_silent_division() {
    let fx = stuck(false);
    let count = crate::run_loop::group_thousands(fx.view.last_exception.expect("loop").repeats);
    let rows = fx.rows();
    let eret = row(&rows, 6);
    assert_eq!(eret, Some((RowKind::Bad, Some(format!("→ 0x00400008 again · pass {count}").as_str()))));
    // A handler that writes EPC back unchanged: the mtc0 says so, and the eret repeats.
    let src = "\
.text
main: li $t0, 0x7fffffff
loop: addi $t1, $t0, 1
      j loop
.ktext 0x80000180
      mfc0 $k0, $14
      mtc0 $k0, $14
      eret
";
    let mut fx = stuck_at(src, 0x8000_0188, false);
    let count = crate::run_loop::group_thousands(fx.view.last_exception.expect("loop").repeats);
    let hints = fx.hints();
    assert_eq!(hints[&line(6)].text, "$k0 = 00400008", "mfc0 values are hex");
    assert_eq!(hints[&line(7)].text, "EPC ← 00400008 (unchanged)");
    let eret = &hints[&line(8)];
    assert_eq!((eret.kind, eret.text.clone()), (Some(RowKind::Bad), format!("→ 0x00400008 again · pass {count}")));
    let fx = silent_div();
    let rows = fx.rows();
    assert_eq!(row(&rows, 3), Some((RowKind::Warn, Some("⚠ ÷ 0 · HI, LO unchanged"))));
    assert_eq!(row(&rows, 5), Some((RowKind::Cur, None)));
}

// ---------------------------------------------------------------- history labels (RC §5)

#[test]
fn history_labels() {
    let fresh = Fx::load(FACT);
    assert_eq!(fresh.history(), "step 0 · nothing recorded yet · keeps up to 50,000");
    let fx = fact_first_return();
    assert_eq!(fx.history(), "step 24 · drag to rewind");
    let mut running = fact_first_return();
    running.runner.start(Instant::now());
    assert_eq!(running.history(), "recording · 24 steps");
    // Breakpoint ticks.
    let beq = Fx::load(FACT).addr(10);
    let fx = Fx::load(FACT).hit_breakpoint(beq);
    assert_eq!(fx.history(), format!("step {} · ticks = breakpoint hits", fx.steps()));
    let fx = fx.step(1);
    assert_eq!(fx.history(), format!("step {} · ticks = breakpoint hits · drag to rewind", fx.steps()));
    // Full, rewound, handler, Step Out, silent ÷0.
    let full = Fx::load_with(FACT, MachineConfig { history_limit: 4, ..MachineConfig::default() }).step(6);
    assert_eq!(full.history(), "step 6 · history full, oldest dropped");
    let mut over = Fx::load_with(FACT, MachineConfig { history_limit: 4, ..MachineConfig::default() }).step(6);
    over.runner.start(Instant::now());
    assert_eq!(over.history(), "recording · 6 steps (Back keeps the newest 4)");
    let mut rewound = Fx::load(FACT).step(12);
    assert!(rewound.m.step_back() && rewound.m.step_back());
    rewound.view.last = LastStop::Seek;
    assert_eq!(rewound.history(), "step 10 / 12 · ▓ = recorded future");
    let handler = Fx::load(OV_HANDLED).until(|m| Segment::of(m.cpu.pc) == Segment::KText);
    assert_eq!(handler.history(), format!("step {} · Back steps out of the handler too", handler.steps()));
    let out = stepped_out();
    let LastStop::GoalDone { count, .. } = out.view.last else { panic!() };
    assert_eq!(out.history(), format!("step {} · Back undoes the {count} steps one at a time", out.steps()));
    assert_eq!(silent_div().history(), "step 4 · nothing went wrong as far as the CPU knows");
    let off = Fx::load_with(FACT, MachineConfig { history_limit: 0, ..MachineConfig::default() }).step(3);
    assert_eq!(off.history(), "not recording · limit 0 steps");
}

/// Waiting, an interrupt handler and a handler loop read as a plain pause
/// (boards WbRunInput, WbRunInterrupt and WbRunStuck).
#[test]
fn history_labels_of_waits_interrupts_and_handler_loops() {
    let src = "main: li $t0, 0\nask: addi $t0, $t0, 1\nli $v0, 5\nsyscall\nj ask\n";
    let fx = Fx::load(src);
    let ask = fx.addr(2);
    let mut fx = fx.hit_breakpoint(ask);
    fx.m.breakpoints.remove(&ask);
    let mut fx = fx.run();
    fx.view.last = LastStop::Step;
    assert!(matches!(fx.sit().phase, Phase::Waiting(_)), "{:?}", fx.sit().phase);
    assert_eq!(fx.view.hit_steps.len(), 1, "a tick on the bar");
    let plain = |fx: &Fx| format!("step {} · drag to rewind", crate::run_loop::group_thousands(fx.steps()));
    assert_eq!(fx.history(), plain(&fx));
    let fx = keyboard_interrupt();
    assert!(fx.sit().overlays.in_handler.is_some());
    assert_eq!(fx.history(), plain(&fx));
    let fx = stuck(false);
    assert!(fx.sit().overlays.in_handler.is_some() && fx.sit().overlays.handler_loop.is_some());
    assert_eq!(fx.history(), plain(&fx));
}

/// With delay slots on, a call's frame starts after the `jal`'s delay slot
/// and the return lands after the `jr`'s (R16): crumbs, hints and the Step
/// Out banner follow.
#[test]
fn delay_slots_move_frames_and_returns_past_the_slot() {
    let src = "\
main: li $a0, 7
      jal f
      nop
      move $s0, $v0
      li $v0, 10
      syscall
f:    addi $v0, $a0, 1
      jr $ra
      nop
";
    let config = || MachineConfig { delay_slots: true, ..MachineConfig::default() };
    let fx = Fx::load_with(src, config()).step(2);
    assert_eq!(fx.crumb(), "fact.asm · main ▸ line 3", "in the jal's delay slot f is not entered yet");
    let fx = fx.step(1);
    assert_eq!(fx.crumb(), "fact.asm · main ▸ f(7) ▸ line 7");
    let mut fx = fx.step(3);
    assert_eq!(fx.crumb(), "fact.asm · main ▸ line 4", "back after the jr's delay slot");
    let texts = fx.hint_texts();
    let get = |n: u32| texts.iter().find(|(l, _)| *l == n).map(|(_, t)| t.as_str());
    assert_eq!(get(2), Some("returned $v0 = 8"));
    assert_eq!(get(8), Some("→ returned to line 4"));
    // Step Out of f: the banner names the call site, the crumb the callee.
    let fx = step_out(Fx::load_with(src, config()).step(3));
    let b = fx.banner().expect("B21");
    assert_eq!(b.text, "f(7) ran to its jr $ra · stopped after the jal on line 2 · logged in Messages");
    assert_eq!(fx.crumb(), "fact.asm · main ▸ line 4 · back from f(7)");
}

#[test]
fn history_labels_of_finished_and_stopped_programs() {
    let cases: [(&str, &str); 10] = [
        (FACT, "37 steps recorded · drag to review any of them"),
        ("main: li $a0, 3\nli $v0, 17\nsyscall\n", "3 steps recorded · drag to review"),
        ("main: nop\nnop\n", "2 steps recorded"),
        ("main: li $v0, 99\nsyscall\n", "2 steps recorded"),
        ("main: addi $sp, $sp, -6\nsw $ra, 4($sp)\n", "2 steps recorded · Back (F8) returns to the sw"),
        ("main: li $t1, 0\nteq $t1, $zero\n", "2 steps recorded · Back (F8) returns to the teq"),
        ("main: break 1\n", "1 steps recorded · Back (F8) returns to the break"),
        ("main: li $t0, 6\nli $t1, 0\ndiv $t2, $t0, $t1\n", "4 steps recorded · Back (F8) returns to the check"),
        ("main: jr $ra\n", "1 steps recorded · Back returns to the jr"),
        ("main: la $t0, main\nsw $zero, 0($t0)\n", "3 steps recorded · Back (F8), turn the setting on, then Continue"),
    ];
    for (src, label) in cases {
        assert_eq!(Fx::load(src).run().history(), label, "{src}");
    }
    let add = "main: li $t0, 0x7fffffff\nli $t1, 1\nadd $t2, $t0, $t1\n";
    assert_eq!(Fx::load(add).run().history(), "4 steps recorded · Back (F8) returns to the add");
}

#[test]
fn history_range_spans_the_recorded_steps() {
    let fx = Fx::load(FACT);
    assert_eq!(history_range(&fx.m, &fx.view), (0, 1), "nothing recorded: one step wide");
    let fx = Fx::load_with(FACT, MachineConfig { history_limit: 4, ..MachineConfig::default() }).step(10);
    assert_eq!(history_range(&fx.m, &fx.view), (6, 10), "the oldest steps were dropped");
    let mut fx = Fx::load(FACT).step(12);
    assert!(fx.m.step_back());
    assert_eq!(history_range(&fx.m, &fx.view), (0, 12), "the recorded future counts");
    let fx = Fx::load_with(FACT, MachineConfig { history_limit: 0, ..MachineConfig::default() }).step(3);
    assert_eq!(history_range(&fx.m, &fx.view), (3, 4), "history off");
}

// ---------------------------------------------------------------- top strip (RC §6)

#[test]
fn top_strips() {
    let mut fx = Fx::load(FACT).step(2);
    fx.runner.start(Instant::now());
    fx.view.live = true;
    assert_eq!(fx.strip(), Some((Role::Neutral, SNAPSHOT_STRIP_MAX.to_string())));
    fx.view.speed = 1_000;
    let text =
        "Running at 1,000/s — this is a snapshot, refreshed 4× a second (below 60 steps/s it animates every step)";
    assert_eq!(fx.strip(), Some((Role::Neutral, text.to_string())));
    let fault = Fx::load("main: addi $sp, $sp, -6\nsw $ra, 4($sp)\n").run();
    assert_eq!(fault.strip(), Some((Role::Error, MEM_FAULT_STRIP.to_string())));
    let jump = Fx::load("main: jr $ra\n").run();
    assert_eq!(jump.strip(), Some((Role::Error, "Stopped · Back (F8) returns to the jr $ra".to_string())));
    assert_eq!(fact_first_return().strip(), None);
}

// ---------------------------------------------------------------- hints (RC §3.7)

#[test]
fn hints_show_the_last_values_and_what_comes_next() {
    let mut fx = fact_first_return();
    let texts = fx.hint_texts();
    let expected: Vec<(u32, &str)> = vec![
        (1, "$a0 = 3"),
        (2, "⮩ in fact"),
        (6, "$sp = 7fffefe4"),
        (7, "mem ← 0040003c"),
        (8, "mem ← 1"),
        (9, "$t0 = 1"),
        (10, "not taken"),
        (11, "$v0 = 1"),
        (12, "$sp = 7fffefec"),
        (13, "→ returned to line 16"),
        (14, "$a0 = 1"),
        (15, "returned $v0 = 1"),
        (16, "next → $a0 = 2"),
    ];
    let texts: Vec<(u32, &str)> = texts.iter().map(|(n, t)| (*n, t.as_str())).collect();
    assert_eq!(texts, expected);
    let hints = fx.hints();
    let cur = &hints[&line(16)];
    assert_eq!((cur.kind, cur.strong), (Some(RowKind::Cur), true), "the current row");
    assert_eq!(hints[&line(6)].kind, None, "value hints leave the row alone");
}

#[test]
fn lines_after_the_pc_from_an_earlier_pass_say_last_time() {
    // fact(2) returned into fact(3): lines 17-20 ran in fact(2), before this pass.
    let mut fx = fact_first_return().step(1).until(|m| m.cpu.pc == 0x0040_003c);
    let texts = fx.hint_texts();
    let later: Vec<&str> = texts.iter().filter(|(n, _)| *n > 16).map(|(_, t)| t.as_str()).collect();
    assert_eq!(
        later,
        [
            "$ra = 0040003c (last time)",
            "$v0 = 2 (last time)",
            "$sp = 7fffeff4 (last time)",
            "→ returned to line 16 (last time)"
        ]
    );
    assert!(texts.iter().any(|(n, t)| *n == 16 && t == "next → $a0 = 3"));
    // A loop: back at the read, the rest of the loop is from the last pass.
    let src = "main: li $s1, 0\nask: li $v0, 5\nsyscall\nmove $s0, $v0\naddi $s1, $s1, 1\nj ask\n";
    let mut fx = Fx::load(src);
    fx.m.input.push("4\n");
    let mut fx = fx.run();
    let texts = fx.hint_texts();
    let texts: Vec<(u32, &str)> = texts.iter().map(|(n, t)| (*n, t.as_str())).collect();
    let expected = [
        (1, "$s1 = 0"),
        (2, "$v0 = 5"),
        (3, "⏳ waiting for read_int"),
        (4, "$s0 = 4 (last time)"),
        (5, "$s1 = 1 (last time)"),
    ];
    assert_eq!(texts, expected);
}

#[test]
fn finished_programs_count_how_often_each_line_ran() {
    let mut fx = Fx::load(FACT).run();
    let texts = fx.hint_texts();
    let count = |n: u32| texts.iter().find(|(l, _)| *l == n).map(|(_, t)| t.as_str());
    assert_eq!(
        (count(1), count(6), count(11), count(14), count(16)),
        (Some("×1"), Some("×3"), Some("×1"), Some("×2"), Some("×2"))
    );
    assert_eq!(texts.len(), 20, "every line ran");
}

#[test]
fn stops_blame_the_line_that_set_the_bad_value() {
    let mut fx = Fx::load("main: addi $sp, $sp, -6\nnop\nsw $ra, 4($sp)\n").run();
    let hints = fx.hints();
    let blame = &hints[&line(1)];
    assert_eq!((blame.text.as_str(), blame.kind), ("$sp = 7fffeff6  ⚠ not a multiple of 4", Some(RowKind::Warn)));
    assert_eq!(hints[&line(3)].text, "✕ 7fffeffa not a multiple of 4", "the faulting row");
    assert_eq!(hints[&line(3)].kind, Some(RowKind::Bad));
    let mut fx = Fx::load("main: li $v0, 99\nnop\nsyscall\n").run();
    let hints = fx.hints();
    assert_eq!((hints[&line(1)].text.as_str(), hints[&line(1)].kind), ("$v0 = 99", Some(RowKind::Warn)));
    assert_eq!(last_writer(&fx.m, 2, Some(fx.addr(3))), Some((fx.addr(1), 99)));
}

#[test]
fn hints_by_instruction_class() {
    let src = "\
main: la $a0, msg
      li $v0, 4
      syscall
      li $a0, 42
      li $v0, 1
      syscall
      li $a0, 'x'
      li $v0, 11
      syscall
      li $t0, 6
      li $t1, 7
      mult $t0, $t1
      li $a0, 64
      li $v0, 9
      syscall
      mtc0 $t0, $14
      sb $t1, buf
      li $v0, 10
.data
msg: .asciiz \"bye\"
buf: .space 4
";
    let fx = Fx::load(src);
    let last = fx.addr(18);
    let mut fx = fx.until(|m| m.cpu.pc == last);
    let texts = fx.hint_texts();
    let get = |n: u32| texts.iter().find(|(l, _)| *l == n).map(|(_, t)| t.as_str()).unwrap_or("");
    assert_eq!(get(1), "$a0 = 10010000", "la is hex");
    assert_eq!(get(3), "printed \"bye\"");
    assert_eq!(get(6), "printed 42");
    assert_eq!(get(9), "printed 'x'");
    assert_eq!(get(12), "LO = 42, HI = 0");
    assert!(get(15).starts_with("$v0 = 1004"), "sbrk: {}", get(15));
    assert_eq!(get(16), "EPC ← 00000006");
    assert_eq!(get(17), "mem ← 7");
    assert_eq!(get(18), "next → $v0 = 10", "the current row");
}

#[test]
fn previews_of_the_next_instruction() {
    // la folds its expansion; a byte load from the keyboard shows the character.
    let mut fx = Fx::load("main: la $a0, msg\nli $v0, 4\nsyscall\n.data\nmsg: .asciiz \"bye\"\n");
    assert_eq!(fx.hint_texts(), [(1, "next → $a0 = 10010000".to_string())]);
    let mut fx = fx.step(3);
    assert_eq!(fx.hints()[&line(3)].text, "next → prints “bye”");
    let mut fx = keyboard_interrupt();
    assert_eq!(fx.hints()[&line(8)].text, "next → $k0 = 0x61 'a'");
    let mut fx = Fx::load(OV_HANDLED).until(|m| m.cpu.pc == 0x8000_018c);
    assert_eq!(fx.hints()[&line(10)].text, "next → back to 0x0040000c");
    // A branch at a breakpoint, and the read syscall.
    let fx = Fx::load(FACT);
    let beq = fx.addr(10);
    let mut fx = fx.hit_breakpoint(beq);
    assert_eq!(fx.hints()[&line(10)].text, "next → taken");
    let mut fx = Fx::load("main: li $v0, 5\nsyscall\n").step(1);
    assert_eq!(fx.hints()[&line(2)].text, "next → read_int (waits for input)");
    let mut fx = Fx::load(FACT).step(1);
    assert_eq!(fx.hints()[&line(2)].text, "next → calls fact");
    // The preview function itself.
    let mut fx = Fx::load("main: li $t0, 5\nsw $t0, 0($sp)\n").step(1);
    let preview = fx.m.preview_next().expect("a preview");
    assert_eq!(fx.with(|cx| preview_text(&fx.m, cx, &preview)).as_deref(), Some("next → mem ← 5"));
}

#[test]
fn the_silent_division_marks_the_stale_read() {
    let mut fx = silent_div();
    let hints = fx.hints();
    let read = &hints[&line(4)];
    assert_eq!((read.text.as_str(), read.kind), ("$t2 = 0 ← stale LO", Some(RowKind::Warn)));
    assert_eq!(hints[&line(3)].kind, Some(RowKind::Warn));
}

#[test]
fn with_the_history_off_only_the_trace_and_counts_are_left() {
    let src = "main: li $t0, 1\nbeq $t0, $zero, main\nsw $t0, 0($sp)\nli $t1, 2\nnop\n";
    let mut fx = Fx::load_with(src, MachineConfig { history_limit: 0, ..MachineConfig::default() }).step(4);
    let texts = fx.hint_texts();
    let texts: Vec<(u32, &str)> = texts.iter().map(|(n, t)| (*n, t.as_str())).collect();
    assert_eq!(texts, [(1, "×1"), (2, "not taken"), (3, "stored at 7fffeffc"), (4, "×1")]);
}

#[test]
fn the_engine_freezes_hints_while_stepping_over_and_hides_them_while_running() {
    let mut fx = Fx::load(FACT).step(1);
    let preview = fx.m.preview_next();
    let spans = spans(fx.program());
    let mut engine = HintEngine::new();
    let before = fx.with(|cx| engine.hints(cx.machine, cx, preview.as_ref(), &spans).clone());
    assert_eq!(before[&line(1)].text, "$a0 = 3");
    // Step Over at max speed: the hints of when it started stay.
    let info = goal_info(&fx.m, GoalKind::Over, None);
    let goal = fx.m.step_over_goal().expect("a call");
    fx.runner.start(Instant::now());
    fx.runner.goal = Some(ActiveGoal { kind: StepKind::Over, goal, from: info.from, start_count: info.start_count });
    fx.view.goal = Some(info);
    fx.view.live = true;
    let mut fx = fx.step(6);
    fx.view.snapshot_gen += 1;
    let during = fx.with(|cx| engine.hints(cx.machine, cx, None, &spans).clone());
    assert_eq!(during[&line(1)].text, "$a0 = 3", "frozen");
    assert_eq!(during[&line(2)].text, "⮩ in fact · 6 instructions so far");
    assert_eq!(during[&line(2)].kind, Some(RowKind::Run));
    assert!(!during.contains_key(&line(6)), "nothing new while it runs");
    // A plain run at max speed: no values, only the running row.
    fx.runner.goal = None;
    fx.view.goal = None;
    let running = fx.with(|cx| engine.hints(cx.machine, cx, None, &spans).clone());
    let pc_line = fx.m.source_loc_at_pc().expect("a line");
    assert_eq!(running.keys().copied().collect::<Vec<_>>(), [pc_line]);
    assert_eq!(running[&pc_line].text, "▶ running");
    // Only visible lines get hints.
    let few = &spans[..2];
    let paused = fact_first_return();
    let shown = paused.with(|cx| engine.hints(cx.machine, cx, None, few).clone());
    assert!(shown.keys().all(|l| l.line <= 2), "{shown:?}");
}

// ---------------------------------------------------------------- glyphs

/// Every non-ASCII character the story and the hints write is in the fonts or
/// painted by `wb::icons` (PLAN §0 rule 5). `▓` is painted by the history bar.
#[test]
fn story_glyphs_are_drawable() {
    let ctx = eframe::egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(eframe::egui::RawInput::default(), |_| {}).textures_delta.clear();
    let texts = [
        "fact.asm · main ▸ fact(2) ▸ line 40 · ⚡ interrupt — running like Continue",
        "✕ 7fffeffa ⚠ not a multiple of 4 → jumped ⮩ in msort ◔ sleeping ⏳ waiting ▶ running ■ exit(3)",
        "❚❚ Pause (F6) ◀ Back · ÷ 0 · ×1,071 · 2³¹−1 < −2³¹ · “something went wrong” · won’t · Stepping over the call…",
        "← stale LO · prints “bye”",
    ];
    for family in [eframe::egui::FontFamily::Proportional, eframe::egui::FontFamily::Monospace] {
        for text in texts {
            let missing = crate::wb::text::missing_glyphs(&ctx, &family, text);
            let unpainted: Vec<char> =
                missing.into_iter().filter(|&c| crate::wb::icons::glyph_icon(c).is_none()).collect();
            assert!(unpainted.is_empty(), "{family:?}: {unpainted:?} in {text:?}");
        }
    }
    assert!(RECORDED_FUTURE.starts_with('▓'), "the bar splits its label at ▓");
}

#[test]
fn sources_without_a_main_label_still_have_crumbs() {
    let fx = Fx::load("li $t0, 1\nli $t1, 2\n").step(1);
    assert_eq!(fx.crumb(), "fact.asm · line 2");
    assert_eq!(fx.with(|cx| file_name(cx.machine, 9)), "fact.asm", "an unknown file falls back to the first");
}

/// How long a hint lookup takes when it scans the whole history (rule 13: printed, never asserted).
#[test]
#[ignore = "bench: cargo test -p mips-gui --lib -- --ignored bench_hints --nocapture"]
fn bench_hints_scan_the_whole_history() {
    let src = "main: addi $t0, $t0, 1\naddi $t1, $t1, 2\nj main\nnever: nop\n";
    let mut fx = Fx::load(src).step(60_000);
    let spans = spans(fx.program());
    let preview = fx.m.preview_next();
    let mut engine = HintEngine::new();
    let start = Instant::now();
    let runs = 20;
    for i in 0..runs {
        fx.view.snapshot_gen = i;
        fx.with(|cx| {
            engine.hints(cx.machine, cx, preview.as_ref(), &spans);
        });
    }
    let each = start.elapsed() / runs as u32;
    println!("hint engine, {} records scanned for a line that never ran: {each:?} per snapshot", fx.m.history.len());
}
