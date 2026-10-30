//! Run handling tests: run to cursor, input, step over / out, change highlights, program
//! arguments, and the run view (last stops, Run again, rewind and replay, breakpoint ticks,
//! repeating exceptions, the snapshot clock, the source snapshot).

use super::*;
use crate::app::run::div_by_zero_warning;
use crate::run_state::{BackRefusal, GoalKind, LastStop, Phase, REPLAY_FILE_NOTE, SEEK_STEPS_PER_FRAME};
use crate::workbench::Stage;
use std::time::Duration;

#[test]
fn run_to_cursor_stops_at_the_cursor_line() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.run_speed = 0;
    h.put_cursor_on_line(5);
    h.app.shell.commands.push(Command::RunToCursor);
    h.frames(4);
    let program = h.app.machine.program.clone().expect("assembled to run");
    let target = program.first_address_for_line(SourceLoc::new(0, 5)).unwrap();
    assert!(!h.app.run.running);
    assert_eq!(h.app.machine.cpu.pc, target);
    assert_eq!(h.app.machine.status, Status::Ready);
    assert!(h.app.machine.breakpoints.is_empty(), "the temporary breakpoint is gone");
    // A line without an instruction is explained instead.
    h.app.shell.notifier = Notifier::default();
    h.put_cursor_on_line(4);
    h.app.shell.commands.push(Command::RunToCursor);
    h.frame();
    assert!(!h.app.run.running);
    assert!(h.status_note().is_some_and(|n| n.text.contains("Line 4 has no instruction")));
}

#[test]
fn loading_resetting_and_unloading_forget_change_highlights() {
    const SRC: &str = "        .data\nx:      .word 0\n        .text\nmain:   li $t0, 7\n        sw $t0, x\n        \
                       li $v0, 10\n        syscall\n";
    let fresh = |h: &Harness| {
        assert_eq!(h.app.run.prev_cpu, h.app.machine.cpu, "no register shows as changed");
        assert!(h.app.run.recent_writes.is_empty(), "no memory shows as written");
    };
    let mut h = Harness::with_source(SRC);
    h.act(Action::Assemble);
    fresh(&h);
    let step_until_written = |h: &mut Harness| {
        // li, then the two words of the sw pseudo-instruction.
        for _ in 0..3 {
            h.act(Action::Step);
        }
        assert!(!h.app.run.recent_writes.is_empty(), "the sw wrote memory");
        assert_ne!(h.app.run.prev_cpu, h.app.machine.cpu);
    };
    step_until_written(&mut h);
    h.act(Action::Reset);
    fresh(&h);
    step_until_written(&mut h);
    h.act(Action::Assemble);
    fresh(&h);
    step_until_written(&mut h);
    // A failed assembly no longer unloads the program (D18 keeps the last good build; the
    // assembly tests cover it), so unloading is New file.
    h.act(Action::NewFile);
    assert_eq!(h.app.machine.status, Status::Idle);
    fresh(&h);
}

#[test]
fn read_char_input_is_delivered_exactly_as_typed() {
    const SRC: &str = "main:   li $v0, 12\n        syscall\n        move $t1, $v0\n        li $v0, 12\n        \
                       syscall\n        move $t2, $v0\n        li $v0, 5\n        syscall\n        move $t3, $v0\n        \
                       li $v0, 10\n        syscall\n";
    let mut h = Harness::with_source(SRC);
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    h.frames(2);
    assert_eq!(h.app.machine.pending_request(), Some(&IoRequest::ReadChar));
    // Nothing typed: nothing delivered, still waiting.
    h.act(Action::SubmitInput(String::new()));
    assert_eq!(h.app.machine.pending_request(), Some(&IoRequest::ReadChar));
    assert!(h.app.machine.input.is_empty());
    h.act(Action::SubmitInput("a".into()));
    h.frames(2);
    assert_eq!(h.app.machine.cpu.gpr[9], u32::from(b'a'));
    // No newline was left behind for the second read_char.
    assert_eq!(h.app.machine.pending_request(), Some(&IoRequest::ReadChar));
    assert!(h.app.machine.input.is_empty());
    h.act(Action::SubmitInput("\n".into()));
    h.frames(2);
    assert_eq!(h.app.machine.cpu.gpr[10], u32::from(b'\n'));
    // Line reads still get their newline.
    assert_eq!(h.app.machine.pending_request(), Some(&IoRequest::ReadInt));
    h.act(Action::SubmitInput("42".into()));
    h.frames(2);
    assert_eq!(h.app.machine.cpu.gpr[11], 42);
    assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
}

#[test]
fn console_reads_focus_the_console_input() {
    const SRC: &str = "main:   li $v0, 5\n        syscall\n        li $v0, 10\n        syscall\n";
    let input_id = console::ConsolePanel::input_id();
    // Stepping into the read.
    let mut h = Harness::with_source(SRC);
    h.act(Action::Assemble);
    h.app.workbench.focus(Tab::Messages);
    h.frame();
    h.act(Action::Step);
    assert!(!h.app.workbench.is_active(Tab::Console));
    h.act(Action::Step);
    assert_eq!(h.app.machine.pending_request(), Some(&IoRequest::ReadInt));
    assert!(h.app.workbench.is_active(Tab::Console));
    assert_eq!(h.ctx.memory(|m| m.focused()), Some(input_id), "focus requested by the shell");
    h.frame();
    assert_eq!(h.ctx.memory(|m| m.focused()), Some(input_id));
    assert!(h.status_note().is_some_and(|n| n.text.contains("enter an integer")));
    // Running into the read.
    let mut h = Harness::with_source(SRC);
    h.app.settings.run_speed = 0;
    h.app.workbench.focus(Tab::Pipeline);
    h.act(Action::Run);
    h.frames(2);
    assert_eq!(h.app.machine.pending_request(), Some(&IoRequest::ReadInt));
    assert!(h.app.workbench.is_active(Tab::Console));
    assert_eq!(h.ctx.memory(|m| m.focused()), Some(input_id));
}

/// A handler that returns with `eret` without skipping the faulting
/// instruction loops forever. MARS just spins; the GUI must too, without
/// one log entry per exception (hundreds of MB per second before).
#[test]
fn an_exception_loop_logs_one_counted_entry_and_stays_fast() {
    const SRC: &str = "        .text\nmain:   li $t0, 0x7fffffff\nloop:   addi $t1, $t0, 1\n        j loop\n        \
                       .ktext 0x80000180\n        eret\n";
    let mut h = Harness::with_source(SRC);
    h.app.settings.run_speed = 0;
    h.act(Action::Assemble);
    h.app.workbench.focus(Tab::Messages);
    h.act(Action::Run);
    let start = Instant::now();
    let mut slowest = std::time::Duration::ZERO;
    for _ in 0..30 {
        let frame = Instant::now();
        h.frame();
        slowest = slowest.max(frame.elapsed());
    }
    assert!(h.app.run.running, "still running the loop");
    let runtime: Vec<&LogEntry> = h.app.log.entries.iter().filter(|e| e.kind == LogKind::Runtime).collect();
    assert_eq!(runtime.len(), 1, "one entry for the repeated exception");
    let entry = runtime[0];
    assert!(entry.text.contains("Exception at 0x00400008") && entry.text.contains("[Ov"), "{}", entry.text);
    assert_eq!(entry.loc, Some(SourceLoc::new(0, 3)));
    assert!(entry.repeat > 1_000, "counted: {}", entry.repeat);
    assert_eq!(h.app.machine.stats.exceptions, entry.repeat, "every exception is counted");
    assert!(h.app.log.entries.len() < 10, "{} entries", h.app.log.entries.len());
    assert!(slowest.as_secs_f64() < 0.5, "slowest frame {slowest:?} ({:?} in all)", start.elapsed());
}

/// The factorial program: `main` calls the recursive `fact(4)`.
const FACT: &str = "        .text\nmain:   li   $a0, 4\n        jal  fact\n        move $s0, $v0\n        li   $v0, 10\n        \
                    syscall\nfact:   addi $sp, $sp, -8\n        sw   $ra, 4($sp)\n        sw   $a0, 0($sp)\n        \
                    li   $v0, 1\n        blez $a0, done\n        addi $a0, $a0, -1\n        jal  fact\n        \
                    lw   $a0, 0($sp)\n        mul  $v0, $v0, $a0\ndone:   lw   $ra, 4($sp)\n        \
                    addi $sp, $sp, 8\n        jr   $ra\n";

fn run_until_stopped(h: &mut Harness) {
    for _ in 0..100 {
        if !h.app.run.running {
            return;
        }
        h.frame();
    }
    panic!("still running");
}

#[test]
fn step_over_runs_a_recursive_call_and_stops_after_it() {
    let mut h = Harness::with_source(FACT);
    h.app.settings.run_speed = 1; // a goal run ignores the slow speed
    h.act(Action::Assemble);
    h.act(Action::Step); // li $a0, 4
    let call = h.app.machine.cpu.pc;
    // F10 is Step Over.
    h.frame_with(vec![key(egui::Key::F10, egui::Modifiers::NONE)], |_| {});
    run_until_stopped(&mut h);
    assert_eq!(h.app.machine.cpu.pc, call + 4, "stopped right after the call");
    assert_eq!(h.app.machine.cpu.reg(2), 24, "4! = 24");
    assert_eq!(h.app.machine.cpu.reg(29), SP_INIT);
    let entry = h.app.log.entries.iter().find(|e| e.text.starts_with("Stepped over the call")).expect("logged");
    assert!(entry.text.contains("(line 3: jal fact)") && entry.text.contains("Next: 0x"), "{}", entry.text);
    assert_eq!(h.app.shell.runner.goal, None);
    // On an ordinary instruction Step Over is a plain step.
    let pc = h.app.machine.cpu.pc;
    h.act(Action::StepOver);
    assert_eq!(h.app.machine.cpu.pc, pc + 4);
    assert!(!h.app.run.running);
    // Step back undoes the whole call one instruction at a time.
    assert!(h.app.machine.can_step_back());
}

#[test]
fn step_out_returns_from_the_current_activation() {
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    // Into fact(4), then into fact(3) (two jal executed).
    let mut calls = 0;
    while calls < 2 {
        if h.app.machine.current_instruction().map(|i| i.op) == Some(mips_core::Op::Jal) {
            calls += 1;
        }
        h.act(Action::Step);
    }
    let sp = h.app.machine.cpu.reg(29);
    h.frame_with(vec![key(egui::Key::F11, egui::Modifiers::NONE)], |_| {});
    run_until_stopped(&mut h);
    assert_eq!(h.app.machine.cpu.reg(29), sp, "fact(3)'s frame popped");
    assert_eq!(h.app.machine.cpu.reg(2), 6, "3! returned into fact(4)");
    assert_eq!(h.app.machine.current_instruction().map(|i| i.op), Some(mips_core::Op::Lw));
    assert!(h.app.log.entries.iter().any(|e| e.text.starts_with("Stepped out: the function returned")));
    assert!(h.status_note().is_some_and(|n| n.text.starts_with("Returned to the caller")));
}

#[test]
fn breakpoints_and_input_waits_interrupt_step_over() {
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    h.act(Action::Step);
    let mul = h.app.machine.program.as_ref().unwrap().text.iter().find(|e| e.source.starts_with("mul")).unwrap().addr;
    h.act(Action::ToggleBreakpoint(mul));
    h.act(Action::StepOver);
    run_until_stopped(&mut h);
    assert_eq!(h.app.machine.cpu.pc, mul, "the breakpoint inside the call stops it");
    let entry = h.app.log.entries.iter().rev().find(|e| e.text.starts_with("Paused at breakpoint")).unwrap();
    assert!(entry.text.contains("before the call being stepped over returned"), "{}", entry.text);
    assert_eq!(h.app.shell.runner.goal, None, "the step over is over");

    // A call that reads input: the step over waits for it, then finishes.
    const READ: &str = "main:   jal getn\n        move $s0, $v0\n        li $v0, 10\n        syscall\n\
                        getn:   li $v0, 5\n        syscall\n        jr $ra\n";
    let mut h = Harness::with_source(READ);
    h.act(Action::Assemble);
    h.act(Action::StepOver);
    h.frames(3);
    assert!(h.app.run.running && h.app.machine.pending_request().is_some(), "waiting inside the call");
    assert!(h.app.workbench.is_active(Tab::Console));
    h.act(Action::SubmitInput("7".into()));
    run_until_stopped(&mut h);
    assert_eq!(h.app.machine.cpu.pc, 0x0040_0004, "after the jal");
    assert_eq!(h.app.machine.cpu.reg(2), 7);
}

#[test]
fn program_arguments_are_passed_on_load_and_reset() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.machine.program_args = vec!["in.txt".into(), "two words".into()];
    h.act(Action::Assemble);
    let args = vec!["in.txt".to_string(), "two words".to_string()];
    assert_eq!(h.app.machine.config.program_args, args);
    assert_eq!(h.app.shell.loaded_args.as_ref(), Some(&args));
    // Changed in Settings: the machine gets them, the loaded program at the next reset.
    let before = h.app.settings.clone();
    h.app.settings.machine.program_args = vec!["x".into()];
    let ctx = h.ctx.clone();
    h.app.apply_settings_changes(&ctx, &before);
    assert_eq!(h.app.machine.status, Status::Ready, "not reassembled");
    assert_eq!(h.app.machine.config.program_args, vec!["x".to_string()]);
    assert_eq!(h.app.shell.loaded_args.as_ref(), Some(&args), "not reloaded behind the student's back");
    h.act(Action::Reset);
    assert_eq!(h.app.shell.loaded_args, Some(vec!["x".to_string()]));
}

/// `snapshot_gen` (D65) changes only when observable state changes: a step,
/// a debugger edit, the breakpoint book, a reset or an assembly; a plain
/// repaint (the pointer moving while paused) never changes it.
#[test]
fn snapshot_gen_changes_only_with_observable_state() {
    fn settle(h: &mut Harness) -> u64 {
        h.frames(2);
        let generation = h.app.run_view.snapshot_gen;
        h.frames(2);
        assert_eq!(h.app.run_view.snapshot_gen, generation, "stable while nothing changes");
        generation
    }
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    let mut last = settle(&mut h);
    h.frame_with(vec![egui::Event::PointerMoved(Pos2::new(400.0, 300.0))], |_| {});
    h.frame_with(vec![egui::Event::PointerMoved(Pos2::new(420.0, 310.0))], |_| {});
    assert_eq!(h.app.run_view.snapshot_gen, last, "a repaint never changes it");
    let addr = h.app.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(0, 3)).unwrap();
    for what in ["a step", "a debugger edit", "a breakpoint", "a reset", "an assembly"] {
        match what {
            "a step" => h.act(Action::Step),
            "a debugger edit" => h.app.shell.chrome.state_edited = true,
            "a breakpoint" => h.act(Action::ToggleBreakpoint(addr)),
            "a reset" => h.act(Action::Reset),
            _ => h.act(Action::Assemble),
        }
        let now = settle(&mut h);
        assert_ne!(now, last, "{what} changes it");
        last = now;
    }
}

// ---- The run view (RUN-MODEL): last stops, Run again, seeks, ticks, repeats, snapshots, sources.

/// Runs `h` at maximum speed until it stops (halts, waits or pauses).
fn run_at_max(h: &mut Harness) {
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    run_until_stopped(h);
}

/// The address of the first instruction whose statement starts with `prefix`.
fn addr_of(h: &Harness, prefix: &str) -> u32 {
    let program = h.app.machine.program.as_deref().expect("assembled");
    program.text.iter().find(|e| e.source.starts_with(prefix)).map(|e| e.addr).expect("statement")
}

/// Reads n, then prints 1 .. n separated by spaces.
const COUNT: &str = "main:   li   $v0, 5\n        syscall\n        move $t0, $v0\n        li   $t1, 1\n\
                     loop:   move $a0, $t1\n        li   $v0, 1\n        syscall\n        li   $a0, 32\n        \
                     li   $v0, 11\n        syscall\n        addi $t1, $t1, 1\n        ble  $t1, $t0, loop\n        \
                     li   $v0, 10\n        syscall\n";

#[test]
fn every_command_records_why_the_machine_stopped() {
    let mut h = Harness::with_source(FACT);
    h.app.settings.run_speed = 0;
    h.act(Action::Assemble);
    assert_eq!(h.app.run_view.last, LastStop::Loaded);
    h.act(Action::Step);
    assert_eq!(h.app.run_view.last, LastStop::Step);
    h.act(Action::StepBack);
    assert_eq!(h.app.run_view.last, LastStop::StepBack);
    h.act(Action::Step); // li $a0, 4
    let call = h.app.machine.cpu.pc;
    let fact = h.app.machine.program.as_deref().and_then(|p| p.symbol("fact")).map(|s| s.addr);
    h.act(Action::StepOver);
    run_until_stopped(&mut h);
    let LastStop::GoalDone { kind, from, count, callee } = h.app.run_view.last.clone() else {
        panic!("{:?}", h.app.run_view.last)
    };
    assert_eq!((kind, from, callee), (GoalKind::Over, call, fact));
    assert!(count > 20, "the whole recursion ran: {count}");
    // A reset starts a fresh timeline; Run to cursor stops on its line.
    h.act(Action::Reset);
    assert_eq!(h.app.run_view.last, LastStop::Loaded);
    let lw = addr_of(&h, "lw $ra");
    h.act(Action::RunTo(lw));
    run_until_stopped(&mut h);
    assert_eq!(h.app.run_view.last, LastStop::RunTo { addr: lw });
    // A breakpoint stop carries its hit count.
    let mul = addr_of(&h, "mul");
    h.act(Action::Reset);
    h.act(Action::ToggleBreakpoint(mul));
    run_at_max(&mut h);
    assert_eq!(h.app.run_view.last, LastStop::Breakpoint { addr: mul, hit: 1 });
    h.act(Action::Run);
    run_until_stopped(&mut h);
    assert_eq!(h.app.run_view.last, LastStop::Breakpoint { addr: mul, hit: 2 });
    h.act(Action::RewindTo(5));
    assert_eq!(h.app.run_view.last, LastStop::Seek);
    h.frame();
    assert_eq!(h.app.run_view.situation.last, LastStop::Seek, "the situation follows each frame");
}

#[test]
fn a_goal_in_progress_is_described_until_it_ends() {
    // `spin` never returns, so the step over keeps running until paused.
    const SPIN: &str = "main:   jal  spin\n        li   $v0, 10\n        syscall\nspin:   j    spin\n";
    let mut h = Harness::with_source(SPIN);
    h.app.settings.run_speed = 0;
    h.act(Action::Assemble);
    h.act(Action::StepOver);
    h.frames(2);
    assert!(h.app.run.running);
    let goal = h.app.run_view.goal.clone().expect("the step over is described");
    assert_eq!((goal.kind, goal.from_text.as_str(), goal.func.as_deref()), (GoalKind::Over, "jal spin", Some("spin")));
    assert!(h.app.run_view.live, "goal runs go at Max");
    assert!(matches!(h.app.run_view.situation.phase, Phase::Running { goal: Some(GoalKind::Over), .. }));
    h.act(Action::Pause);
    assert_eq!(h.app.run_view.last, LastStop::UserPause { during: Some(GoalKind::Over) });
    h.frame();
    assert_eq!(h.app.run_view.goal, None, "over once paused");
    assert!(!h.app.run_view.live);
}

#[test]
fn run_again_restarts_from_every_halted_state() {
    const PRINT: &str = "main:   li $a0, 7\n        li $v0, 1\n        syscall\n";
    let programs = [
        ("exit 0", format!("{PRINT}        li $v0, 10\n        syscall\n")),
        ("exit2", format!("{PRINT}        li $a0, 3\n        li $v0, 17\n        syscall\n")),
        ("dropped off", format!("{PRINT}        nop\n")),
        ("runtime error", format!("{PRINT}        li $t0, 0x7fffffff\n        addi $t0, $t0, 1\n")),
    ];
    for (what, src) in &programs {
        let mut h = Harness::with_source(src);
        h.app.settings.clear_console_on_reset = true;
        run_at_max(&mut h);
        assert!(h.app.machine.is_halted(), "{what}: halted");
        let (status, steps) = (h.app.machine.status.clone(), h.app.machine.stats.instructions);
        assert_eq!(h.app.machine.console.text(), "7", "{what}");
        h.act(Action::RunAgain);
        run_until_stopped(&mut h);
        assert_eq!(h.app.machine.status, status, "{what}: the same end again");
        assert_eq!(h.app.machine.stats.instructions, steps, "{what}: from the first instruction");
        assert_eq!(h.app.machine.console.text(), "7", "{what}: the output once, from the new run");
        assert!(h.app.log.entries.iter().any(|e| e.text.starts_with("Program reset.")), "{what}: reset first");
    }
    // An out-of-date source is assembled first, then run.
    let mut h = Harness::with_source(&programs[0].1);
    run_at_max(&mut h);
    h.app.doc.text = programs[0].1.replace("li $a0, 7", "li $a0, 8");
    h.app.doc.mark_edited();
    h.act(Action::RunAgain);
    run_until_stopped(&mut h);
    assert_eq!(h.app.machine.console.text(), "8", "the edited program ran");
    // Nothing loaded: nothing to run again.
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.auto_assemble = false;
    h.act(Action::RunAgain);
    assert!(!h.app.run.running);
    assert_eq!(h.app.machine.status, Status::Idle);
}

#[test]
fn rewind_and_replay_round_trip() {
    let mut h = Harness::with_source(COUNT);
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    h.frames(2);
    assert_eq!(h.app.machine.pending_request(), Some(&IoRequest::ReadInt));
    h.act(Action::SubmitInput("5".into()));
    run_until_stopped(&mut h);
    assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
    let (cpu, console, newest) =
        (h.app.machine.cpu, h.app.machine.console.text().to_string(), h.app.machine.stats.instructions);
    assert!(console.ends_with("1 2 3 4 5 "), "{console:?}");
    assert_eq!(h.app.run_view.newest_step, newest);
    let logged = h.app.log.entries.len();
    for target in [12, 1, 0] {
        h.act(Action::RewindTo(target));
        assert_eq!(h.app.machine.stats.instructions, target, "rewound to step {target}");
        assert_eq!(h.app.run_view.last, LastStop::Seek);
        assert!(h.app.machine.console.text().len() < console.len(), "the later output is undone");
        h.frame();
        assert_eq!(h.app.run_view.situation.overlays.rewound, Some((target, newest)));
        // Replaying reads the same input again and ends the same way.
        h.act(Action::JumpToLatest);
        assert_eq!(h.app.machine.stats.instructions, newest, "from step {target}");
        assert_eq!(h.app.machine.cpu, cpu, "registers identical after replaying from step {target}");
        assert_eq!(h.app.machine.console.text(), console, "output identical after replaying from step {target}");
        assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
        h.frame();
        assert_eq!(h.app.run_view.situation.overlays.rewound, None);
        assert!(matches!(h.app.run_view.situation.phase, Phase::Finished { code: 0, .. }));
    }
    assert_eq!(h.app.log.entries.len(), logged, "a replay logs nothing again (not even the halt)");
}

#[test]
fn a_replay_reproduces_a_halt_that_executed_nothing() {
    let mut h = Harness::with_source("main:   li $t0, 1\n        li $t1, 2\n");
    run_at_max(&mut h);
    assert!(matches!(h.app.machine.status, Status::Halted(Halt::DroppedOff { .. })));
    h.act(Action::RewindTo(1));
    assert_eq!(h.app.machine.status, Status::Ready);
    h.act(Action::JumpToLatest);
    assert!(matches!(h.app.machine.status, Status::Halted(Halt::DroppedOff { .. })), "dropped off again");
    assert_eq!(h.app.machine.stats.instructions, 2);
    // A bad `jr` (the fetch at 0 executes nothing) and a runtime error (the faulting
    // instruction counts as a step) come back the same way, as the same Stop.
    for src in ["main:   li $t0, 1\n        jr $ra\n", "main:   li $t0, 0x7fffffff\n        addi $t0, $t0, 1\n"] {
        let mut h = Harness::with_source(src);
        run_at_max(&mut h);
        let (status, newest) = (h.app.machine.status.clone(), h.app.machine.stats.instructions);
        assert!(matches!(status, Status::Halted(Halt::Error(_))), "{src}: {status:?}");
        h.frame();
        let stop = h.app.run_view.situation.phase.clone();
        assert!(matches!(stop, Phase::Stopped(_)), "{stop:?}");
        h.act(Action::RewindTo(0));
        assert_eq!(h.app.machine.status, Status::Ready);
        h.act(Action::JumpToLatest);
        assert_eq!((&h.app.machine.status, h.app.machine.stats.instructions), (&status, newest), "{src}");
        h.frame();
        assert_eq!(h.app.run_view.situation.phase, stop, "{src}: the same stop again");
    }
}

#[test]
fn a_seek_stops_at_the_oldest_recorded_step() {
    let mut h = Harness::with_source(FACT);
    h.app.settings.machine.history_limit = 5;
    h.act(Action::Assemble);
    for _ in 0..12 {
        h.act(Action::Step);
    }
    h.act(Action::RewindTo(0));
    assert_eq!(h.app.machine.stats.instructions, 7, "Back keeps only the newest 5 steps");
    assert_eq!(h.app.run_view.last, LastStop::Seek);
    h.frame();
    assert_eq!(h.app.run_view.situation.overlays.rewound, Some((7, 12)));
    h.act(Action::JumpToLatest);
    assert_eq!(h.app.machine.stats.instructions, 12);
}

#[test]
fn seeks_ignore_breakpoints_but_continue_stops_at_them() {
    let mut h = Harness::with_source(FACT);
    run_at_max(&mut h);
    let newest = h.app.machine.stats.instructions;
    let mul = addr_of(&h, "mul");
    h.act(Action::ToggleBreakpoint(mul));
    h.act(Action::RewindTo(3));
    h.act(Action::JumpToLatest);
    assert_eq!(h.app.machine.stats.instructions, newest, "the seek went past the breakpoint");
    assert!(h.app.machine.is_halted());
    h.act(Action::RewindTo(3));
    h.act(Action::Run);
    run_until_stopped(&mut h);
    assert_eq!(h.app.machine.cpu.pc, mul, "Continue stops at the breakpoint");
    assert_eq!(h.app.run_view.last, LastStop::Breakpoint { addr: mul, hit: 1 });
    assert_eq!(h.app.run_view.newest_step, newest, "the recorded future is still there");
}

#[test]
fn a_long_seek_goes_on_over_several_frames() {
    // Every pass divides by zero (a silent event per pass, logged as one merged warning).
    const LONG: &str = "main:   li   $t0, 20000\n        li   $t2, 0\nloop:   div  $t0, $t2\n        \
                        addi $t0, $t0, -1\n        bgtz $t0, loop\n        li   $v0, 10\n        syscall\n";
    let mut h = Harness::with_source(LONG);
    h.app.settings.machine.history_limit = 100_000;
    run_at_max(&mut h);
    let newest = h.app.machine.stats.instructions;
    assert!(newest > SEEK_STEPS_PER_FRAME, "{newest} steps");
    assert_eq!(h.app.machine.history.len() as u64, newest, "the history keeps every step");
    let logged = h.app.log.entries.len();
    h.act(Action::RewindTo(0));
    assert!(h.app.machine.stats.instructions > 0, "one frame undoes at most {SEEK_STEPS_PER_FRAME} steps");
    h.frames(3);
    assert_eq!(h.app.machine.stats.instructions, 0);
    assert_eq!(h.app.run_view.last, LastStop::Seek);
    h.act(Action::JumpToLatest);
    assert!(h.app.machine.stats.instructions < newest, "still replaying");
    assert!(h.app.machine.events.is_empty(), "the replayed divisions are not logged again");
    h.frames(3);
    assert_eq!(h.app.machine.stats.instructions, newest);
    assert!(h.app.machine.is_halted());
    assert_eq!(h.app.log.entries.len(), logged, "the seeks logged nothing");
    // Another command ends a seek in progress: the step runs where the seek had got to.
    h.app.actions.push(Action::RewindTo(0));
    h.app.actions.push(Action::Step);
    h.frame();
    let at = h.app.machine.stats.instructions;
    assert_eq!(at, newest - SEEK_STEPS_PER_FRAME + 1);
    h.frames(2);
    assert_eq!(h.app.machine.stats.instructions, at, "the seek is over");
}

#[test]
fn replay_stops_before_a_file_syscall() {
    const OPEN: &str = "        .data\nname:   .asciiz \"mips-gui-replay-test-missing.txt\"\n        .text\n\
                        main:   li   $t0, 1\n        la   $a0, name\n        li   $a1, 0\n        li   $a2, 0\n        \
                        li   $v0, 13\n        syscall\n        li   $t0, 2\n        li   $v0, 10\n        syscall\n";
    let mut h = Harness::with_source(OPEN);
    run_at_max(&mut h);
    assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
    let newest = h.app.machine.stats.instructions;
    h.act(Action::RewindTo(1));
    h.act(Action::JumpToLatest);
    let syscall = h.app.machine.current_instruction().map(|i| i.op);
    assert_eq!(syscall, Some(mips_core::Op::Syscall), "stopped before the open");
    assert_eq!(h.app.machine.cpu.reg(2), 13);
    assert!(h.app.machine.stats.instructions < newest);
    assert!(h.status_note().is_some_and(|n| n.text == REPLAY_FILE_NOTE), "{:?}", h.status_note());
    // Step runs it; then the seek can go on to the end.
    h.act(Action::Step);
    h.act(Action::JumpToLatest);
    assert_eq!(h.app.machine.stats.instructions, newest);
    assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
}

#[test]
fn breakpoint_stops_leave_ticks_in_the_history() {
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    let mul = addr_of(&h, "mul");
    h.act(Action::ToggleBreakpoint(mul));
    run_at_max(&mut h);
    let first = h.app.machine.stats.instructions;
    h.act(Action::Run);
    run_until_stopped(&mut h);
    let second = h.app.machine.stats.instructions;
    assert_eq!(h.app.run_view.hit_steps, vec![(first, mul), (second, mul)]);
    // Run to cursor targets are no breakpoint hits.
    let lw = addr_of(&h, "lw $ra");
    h.act(Action::RunTo(lw));
    run_until_stopped(&mut h);
    assert_eq!(h.app.run_view.last, LastStop::RunTo { addr: lw });
    assert_eq!(h.app.run_view.hit_steps.len(), 2);
    // Back and seeks keep the ticks of the recorded future.
    h.act(Action::RewindTo(first - 1));
    assert_eq!(h.app.run_view.hit_steps.len(), 2);
    // Continue replays that future and stops at the same breakpoint again: the
    // breakpoint counts one more hit (D12), but its tick is already there.
    h.act(Action::Run);
    run_until_stopped(&mut h);
    assert_eq!(h.app.run_view.last, LastStop::Breakpoint { addr: mul, hit: 3 });
    assert_eq!(h.app.machine.stats.instructions, first);
    assert_eq!(h.app.run_view.hit_steps, vec![(first, mul), (second, mul)], "no second tick at the same step");
    // A reset forgets them.
    h.act(Action::Reset);
    assert!(h.app.run_view.hit_steps.is_empty());
}

#[test]
fn a_debugger_edit_drops_the_recorded_future() {
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    for _ in 0..6 {
        h.act(Action::Step);
    }
    h.act(Action::StepBack);
    h.act(Action::StepBack);
    h.frame();
    assert_eq!(h.app.run_view.situation.overlays.rewound, Some((4, 6)));
    // A panel edits a register (as the register editor does).
    h.app.machine.edit_registers(&[(mips_core::RegTarget::Gpr(8), 99)]);
    h.app.shell.chrome.state_edited = true;
    h.frames(2);
    assert_eq!(h.app.run_view.newest_step, 4, "the future after the edit is gone");
    assert_eq!(h.app.run_view.situation.overlays.rewound, None);
    h.act(Action::JumpToLatest);
    assert_eq!(h.app.machine.stats.instructions, 4, "nothing to replay");
    assert_eq!(h.app.machine.cpu.reg(8), 99, "the edit stays");
    // Stepping on, then seeking back past the edit: replay cannot redo it, so the future ends there.
    h.act(Action::Step);
    h.act(Action::Step);
    assert_eq!(h.app.run_view.newest_step, 6);
    h.act(Action::RewindTo(2));
    assert_eq!(h.app.machine.stats.instructions, 2);
    assert_eq!(h.app.run_view.newest_step, 4, "the recorded future ends at the undone edit");
    assert_ne!(h.app.machine.cpu.reg(8), 99, "the edit is undone");
}

#[test]
fn a_repeating_exception_is_counted_in_the_run_view() {
    const LOOP: &str = "        .text\nmain:   li $t0, 0x7fffffff\nloop:   addi $t1, $t0, 1\n        j loop\n        \
                        .ktext 0x80000180\n        eret\n";
    let mut h = Harness::with_source(LOOP);
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    h.frames(3);
    h.act(Action::Pause);
    let entry = h.app.log.entries.iter().find(|e| e.kind == LogKind::Runtime).expect("logged once");
    let info = h.app.run_view.last_exception.expect("the run view counts the exceptions");
    assert_eq!((info.cause, info.handled), (mips_core::ExceptionCause::Overflow, true));
    assert_eq!(info.repeats, entry.repeat, "the same count as the log");
    h.frame();
    let sit = &h.app.run_view.situation;
    assert_eq!(sit.last, LastStop::UserPause { during: None });
    assert_eq!(sit.overlays.handler_loop, Some(info.repeats));
    assert!(info.repeats >= crate::run_state::HANDLER_LOOP_MIN);
    // A stop without a handler is noted too (not handled).
    let mut h = Harness::with_source("main:   li $t0, 0x7fffffff\n        addi $t0, $t0, 1\n");
    run_at_max(&mut h);
    let info = h.app.run_view.last_exception.expect("noted");
    assert_eq!((info.cause, info.repeats, info.handled), (mips_core::ExceptionCause::Overflow, 1, false));
}

#[test]
fn div_by_zero_event_logs_one_merged_warning() {
    const DIV: &str = "main:   li   $t1, 0\n        li   $t2, 3\nloop:   div  $t0, $t1\n        \
                       addi $t2, $t2, -1\n        bgtz $t2, loop\n        li   $v0, 10\n        syscall\n";
    let mut h = Harness::with_source(DIV);
    run_at_max(&mut h);
    let div = addr_of(&h, "div");
    let text = div_by_zero_warning(div);
    assert_eq!(text, format!("div by zero at 0x{div:08x}: HI and LO unchanged (no exception, as in MARS)"));
    let warnings: Vec<&LogEntry> = h.app.log.entries.iter().filter(|e| e.text == text).collect();
    assert_eq!(warnings.len(), 1, "one entry for the repeated division");
    assert_eq!((warnings[0].kind, warnings[0].repeat), (LogKind::Warning, 3));
    assert_eq!(warnings[0].loc, Some(SourceLoc::new(0, 3)));
    assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }), "no exception");
}

#[test]
fn back_refusals_show_until_the_next_command_or_ten_seconds() {
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    h.act(Action::StepBack);
    assert_eq!(h.app.run_view.back_refused, Some(BackRefusal::NothingToUndo));
    h.frame();
    assert_eq!(h.app.run_view.situation.overlays.back_refused, Some(BackRefusal::NothingToUndo));
    h.act(Action::Step);
    assert_eq!(h.app.run_view.back_refused, None, "the next command clears it");
    h.act(Action::Reset);
    h.act(Action::StepBack);
    assert!(h.app.run_view.back_refused.is_some());
    h.app.update_run_view(Instant::now() + Duration::from_secs(11));
    assert_eq!(h.app.run_view.back_refused, None, "gone after ten seconds");
    // History off.
    let mut config = h.app.machine.config.clone();
    config.history_limit = 0;
    h.app.machine.set_config(config);
    h.act(Action::Step);
    h.act(Action::StepBack);
    assert_eq!(h.app.run_view.back_refused, Some(BackRefusal::HistoryOff));
    h.frame();
    let overlays = &h.app.run_view.situation.overlays;
    assert!(overlays.history_off && overlays.back_refused == Some(BackRefusal::HistoryOff), "{overlays:?}");
}

#[test]
fn f9_and_run_to_cursor_use_the_code_view_selection_in_run() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.run_speed = 0;
    h.act(Action::Assemble);
    h.put_cursor_on_line(3);
    h.app.workbench.switch(Stage::Run);
    h.frame();
    assert_eq!(h.app.cursor_loc(), Some(SourceLoc::new(0, 3)), "no selection: the editor's cursor");
    h.app.panels.code_view.select_loc(Some(SourceLoc::new(0, 5)));
    h.frame();
    assert_eq!(h.app.cursor_loc(), Some(SourceLoc::new(0, 5)), "the code view's line in Run");
    h.app.workbench.switch(Stage::Write);
    assert_eq!(h.app.cursor_loc(), Some(SourceLoc::new(0, 3)), "the editor's line elsewhere");
    h.app.workbench.switch(Stage::Run);
    let line5 = SourceLoc::new(0, 5);
    let target = h.app.machine.program.as_ref().and_then(|p| p.first_address_for_line(line5)).unwrap();
    h.app.shell.commands.push(Command::RunToCursor);
    h.frames(4);
    assert_eq!(h.app.machine.cpu.pc, target, "Run to cursor went to the selected line");
    assert_eq!(h.app.run_view.last, LastStop::RunTo { addr: target });
    // (F9 itself: `f9_toggles_the_code_view_selection_in_run`, after the app/breakpoints.rs fixup.)
}

/// F9 in the Run stage toggles the breakpoint on the code view's selected line. It needs
/// `toggle_breakpoint_here` (app/breakpoints.rs, not a RUN-MODEL file) to try `cursor_loc()`'s
/// code-view selection in Run first: the cross-owner fixup listed in RUN-MODEL's report.
#[test]
#[ignore = "needs the app/breakpoints.rs fixup listed in the RUN-MODEL report (wave 3)"]
fn f9_toggles_the_code_view_selection_in_run() {
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    h.app.workbench.switch(Stage::Run);
    h.app.panels.code_view.select_loc(Some(SourceLoc::new(0, 5)));
    h.frame();
    let line5 = SourceLoc::new(0, 5);
    let target = h.app.machine.program.as_ref().and_then(|p| p.first_address_for_line(line5)).unwrap();
    h.app.shell.commands.push(Command::ToggleBreakpointHere);
    h.frame();
    assert!(h.app.machine.breakpoints.contains(&target), "{:?}", h.app.machine.breakpoints);
    assert_eq!(h.app.machine.breakpoints.len(), 1, "not the PC's line");
}

#[test]
fn snapshot_gen_is_stable_while_paused() {
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    h.act(Action::Step);
    h.frames(2);
    let generation = h.app.run_view.snapshot_gen;
    for i in 0..30u8 {
        let pos = Pos2::new(300.0 + f32::from(i) * 7.0, 200.0 + f32::from(i) * 3.0);
        h.frame_with(vec![egui::Event::PointerMoved(pos)], |_| {});
    }
    h.app.update_run_view(Instant::now() + Duration::from_secs(5));
    assert_eq!(h.app.run_view.snapshot_gen, generation, "repaints and time alone never change it");
    assert!(!h.app.run_view.live);
}

#[test]
fn snapshot_gen_is_throttled_while_live() {
    const SPIN: &str = "main:   addi $t0, $t0, 1\n        j main\n";
    let mut h = Harness::with_source(SPIN);
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    h.frame();
    assert!(h.app.run.running && h.app.run_view.live, "a run at Max is live");
    // Drive the clock by hand (rule 13: no wall-clock timing), changing the state between updates.
    let t0 = Instant::now() + Duration::from_secs(60);
    let step_and_update = |h: &mut Harness, ms: u64| {
        h.app.machine.step();
        h.app.update_run_view(t0 + Duration::from_millis(ms));
        h.app.run_view.snapshot_gen
    };
    let g0 = step_and_update(&mut h, 0);
    assert_eq!(step_and_update(&mut h, 100), g0, "not within a quarter second");
    assert_eq!(step_and_update(&mut h, 200), g0);
    let g1 = step_and_update(&mut h, 260);
    assert_ne!(g1, g0, "four times a second");
    // Paused: every change at once.
    h.act(Action::Pause);
    let g2 = step_and_update(&mut h, 270);
    assert!(!h.app.run_view.live);
    assert_ne!(g2, g1, "no throttle while paused");
}

#[test]
fn sources_are_captured_and_included_stops_stay_in_the_run_stage() {
    let dir = std::env::temp_dir().join(format!("mips-gui-run-sources-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib = "        .text\nhelper: li $t1, 2\n        jr $ra\n";
    std::fs::write(dir.join("helper.asm"), lib).unwrap();
    let main = dir.join("main.asm");
    let src =
        "        .text\nmain:   jal helper\n        li $v0, 10\n        syscall\n        .include \"helper.asm\"\n";
    std::fs::write(&main, src).unwrap();
    let mut h = Harness::new();
    h.app.shell.windows.show_welcome = false;
    h.app.doc = Document::new(src.into(), Some(main));
    h.act(Action::Assemble);
    let sources = h.app.run_view.sources.clone();
    assert_eq!(sources.files.len(), 2);
    assert_eq!(sources.files[0].as_deref(), Some(src), "the main file as assembled");
    assert_eq!(sources.files[1].as_deref(), Some(lib), "the included file, read from disk");
    // In the Run stage, a stop in the included file is left to the code view.
    h.app.workbench.switch(Stage::Run);
    h.frame();
    h.act(Action::Step);
    assert_eq!(h.app.machine.source_loc_at_pc().map(|l| l.file), Some(1));
    assert!(!h.app.shell.windows.include_viewer.open, "no Included file window over the Run stage");
    // Elsewhere the window shows the included file.
    h.app.workbench.switch(Stage::Write);
    h.app.shell.last_stop_file = None;
    h.app.follow_included_stop();
    assert!(h.app.shell.windows.include_viewer.open);
    // A new document has no sources.
    h.act(Action::NewFile);
    assert!(h.app.run_view.sources.files.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

/// `capture_sources` reads success from the diagnostics, so it works whether or not the
/// assemble path has already taken the program out of the report; a failed report keeps
/// the snapshot of the build that stays loaded.
#[test]
fn capturing_sources_does_not_need_the_program_in_the_report() {
    let mut h = Harness::with_source(PROGRAM);
    let opts = h.app.asm_options();
    let mut report = mips_core::assembler::assemble_report(PROGRAM, &opts);
    assert!(report.program.take().is_some(), "assembled");
    h.app.capture_sources(&report);
    assert_eq!(h.app.run_view.sources.files.len(), 1);
    assert_eq!(h.app.run_view.sources.files[0].as_deref(), Some(PROGRAM));
    h.app.doc.text = "this is not assembly\n".into();
    let failed = mips_core::assembler::assemble_report(&h.app.doc.text, &opts);
    h.app.capture_sources(&failed);
    assert_eq!(h.app.run_view.sources.files[0].as_deref(), Some(PROGRAM), "the kept build's text");
}

#[test]
fn run_view_strings_are_drawable() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    for text in [REPLAY_FILE_NOTE, "Stepping over the call at 0x00400000…", "Running again from the start"] {
        let missing = crate::wb::text::missing_glyphs(&ctx, &egui::FontFamily::Proportional, text);
        assert!(missing.is_empty(), "{missing:?} in {text:?}");
    }
}

/// The Run stage in states the run model produces (PLAN §0 rule 14), to compare with
/// `design/screens/3-states/WbRunRewound.png` and `WbRunBreakpoint.png`. RUN-MODEL draws no
/// surface of its own: these check that seeks and breakpoint stops leave the Run stage showing
/// the state the model reports (step, PC, console, registers).
mod shots {
    use super::*;
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};

    /// The factorial example assembled and stepped `steps` times, in the Run stage.
    fn factorial(theme: ThemeChoice, steps: usize) -> Shot {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| app.settings.set_theme_choice(theme))
            .example("factorial.asm")
            .key(egui::Key::F3, egui::Modifiers::NONE);
        for _ in 0..steps {
            shot.key(egui::Key::F7, egui::Modifiers::NONE);
        }
        shot.app(|app| app.workbench.switch(Stage::Run));
        shot
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_run_model_rewound() {
        for (theme, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
            let mut shot = factorial(theme, 52);
            shot.app(|app| app.actions.push(Action::RewindTo(40)));
            shot.app(|app| {
                assert_eq!(app.machine.stats.instructions, 40);
                assert_eq!(app.run_view.situation.overlays.rewound, Some((40, 52)));
                assert_eq!(app.run_view.situation.last, LastStop::Seek);
            });
            shot.save(out_dir("run_model").join(format!("rewound_40_of_52_{name}.png")));
        }
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_run_model_breakpoint() {
        let mut shot = factorial(ThemeChoice::Light, 0);
        shot.app(|app| {
            let program = app.machine.program.clone().expect("assembled");
            let entry = program.symbol("fact").map(|s| s.addr).expect("fact");
            app.actions.push(Action::ToggleBreakpoint(entry));
            app.settings.run_speed = 0;
            app.actions.push(Action::Run);
        });
        shot.app(|app| {
            assert!(matches!(app.run_view.last, LastStop::Breakpoint { hit: 1, .. }), "{:?}", app.run_view.last);
            assert_eq!(app.run_view.hit_steps.len(), 1);
            app.workbench.switch(Stage::Run);
        });
        shot.save(out_dir("run_model").join("breakpoint_light.png"));
    }
}
