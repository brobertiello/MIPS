//! Run handling tests: run to cursor, input, step over / out, change highlights and program
//! arguments.

use super::*;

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
    h.app.doc.text = "this is not assembly\n".into();
    h.app.doc.mark_edited();
    h.act(Action::Assemble);
    assert_eq!(h.app.machine.status, Status::Idle, "unloaded after the failed assembly");
    fresh(&h);
    h.app.doc = Document::new(SRC.into(), None);
    h.act(Action::Assemble);
    step_until_written(&mut h);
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
