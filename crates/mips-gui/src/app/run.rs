//! Run handling (RUN-00): running, pausing, stepping (over, out, back), resetting, run to cursor,
//! program input, and the machine's events and halts.

use super::{MipsApp, StopEvent};
use crate::files;
use crate::panels::{Action, LogEntry, LogKind, RepeatKey};
use crate::reports;
use crate::run_loop::{ActiveGoal, StepKind, Tick};
use crate::run_state::{SnapshotKey, classify};
use crate::status_bar::NoteKind;
use eframe::egui;
use mips_core::assembler::AsmReport;
use mips_core::isa::registers::RA;
use mips_core::{Goal, Halt, MachineEvent, RunOutcome, SourceLoc, Status, StepOutcome};
use std::collections::HashSet;
use std::time::Instant;

impl MipsApp {
    pub(in crate::app) fn describe_pc(&self, addr: u32) -> String {
        reports::describe_addr(self.machine.program.as_deref(), addr)
    }

    pub(in crate::app) fn stop_running(&mut self) {
        self.run.running = false;
        self.shell.runner.stop();
    }

    pub(in crate::app) fn start_run(&mut self, ctx: &egui::Context, run_to: Option<u32>) {
        if self.run.running {
            if run_to.is_some() {
                self.shell.runner.run_to = run_to;
            }
            return;
        }
        if !self.ensure_assembled(ctx) {
            return;
        }
        match &self.machine.status {
            Status::Idle => return,
            Status::Halted(_) => {
                self.note(ctx, NoteKind::Warning, "The program has finished. Press Reset (F12) to run it again.");
                return;
            }
            Status::Ready | Status::WaitingForInput(_) => {}
        }
        if let Some(addr) = run_to {
            let valid = self.machine.program.as_ref().is_some_and(|p| p.text_at(addr).is_some());
            if !valid {
                self.note(
                    ctx,
                    NoteKind::Warning,
                    format!("0x{addr:08x} is not an instruction, so execution can't stop there."),
                );
                return;
            }
        }
        self.shell.runner.start(Instant::now());
        self.shell.runner.run_to = run_to;
        self.run.running = true;
        self.run.prev_cpu = self.machine.cpu;
        self.run.recent_writes.clear();
        self.run.last_burst = 0;
        if let Some(addr) = run_to {
            self.note(ctx, NoteKind::Info, format!("Running to {}", self.describe_pc(addr)));
        }
        ctx.request_repaint();
    }

    pub(in crate::app) fn pause(&mut self, ctx: &egui::Context) {
        if !self.run.running {
            return;
        }
        let goal = self.shell.runner.goal;
        self.stop_running();
        let pc = self.machine.cpu.pc;
        let at = self.describe_pc(pc);
        let during = match goal.map(|g| g.kind) {
            Some(StepKind::Over) => " (the step over did not finish)",
            Some(StepKind::Out) => " (the step out did not finish)",
            None => "",
        };
        self.log.push(LogKind::Info, format!("Paused before {at}{during}."));
        self.note(ctx, NoteKind::Info, "Paused");
        self.nav.text_addr = Some(pc);
        self.follow_included_stop();
    }

    /// Execution stopped: when the PC has moved into an `.include`d file,
    /// show that file (the editor holds only the main file).
    pub(in crate::app) fn follow_included_stop(&mut self) {
        let file = self.machine.source_loc_at_pc().map(|l| l.file);
        if let Some(loc) = self.machine.source_loc_at_pc().filter(|l| l.file > 0)
            && self.shell.last_stop_file != Some(loc.file)
            && self.shell.source_files.get(loc.file as usize).is_some_and(|f| f.path.is_some())
        {
            self.shell.windows.include_viewer.open_at(loc);
        }
        self.shell.last_stop_file = file;
    }

    /// Step Over (F10) and Step Out (F11).
    pub(in crate::app) fn goal_step(&mut self, ctx: &egui::Context, kind: StepKind) {
        if self.run.running {
            self.pause(ctx);
            return;
        }
        self.check_includes_now();
        let will_assemble = self.doc.needs_assemble() && self.settings.auto_assemble;
        if !self.ensure_assembled(ctx) {
            return;
        }
        let key = match kind {
            StepKind::Over => "F10",
            StepKind::Out => "F11",
        };
        if will_assemble && self.machine.status == Status::Ready {
            let start = self.describe_pc(self.machine.cpu.pc);
            self.note(ctx, NoteKind::Info, format!("Assembled. Next: {start}. Press {key} again to continue."));
            return;
        }
        match self.machine.status.clone() {
            Status::Idle => {}
            Status::Halted(_) => {
                self.note(ctx, NoteKind::Warning, "The program has finished. Press Reset (F12) to start again.");
            }
            Status::WaitingForInput(req) => {
                if req.is_console() {
                    self.after_stop(ctx, StopEvent::InputWait);
                    self.note(ctx, NoteKind::Warning, reports::input_wait_note(&req));
                }
                match kind {
                    // The waiting syscall is not a call: an ordinary step, finished once input arrives.
                    StepKind::Over => self.shell.runner.step_pending = true,
                    StepKind::Out => self.start_goal_run(ctx, kind, self.machine.step_out_goal()),
                }
            }
            Status::Ready => {
                let goal = match kind {
                    StepKind::Over => self.machine.step_over_goal(),
                    StepKind::Out => Some(self.machine.step_out_goal()),
                };
                match goal {
                    // Not a call: Step Over is an ordinary step.
                    None => {
                        self.do_step(ctx);
                        self.follow_included_stop();
                    }
                    Some(goal) => self.start_goal_run(ctx, kind, goal),
                }
            }
        }
    }

    /// Run until `goal` is reached (or a breakpoint, input wait or halt intervenes).
    pub(in crate::app) fn start_goal_run(&mut self, ctx: &egui::Context, kind: StepKind, goal: Goal) {
        let pc = self.machine.cpu.pc;
        self.shell.runner.start(Instant::now());
        self.shell.runner.goal =
            Some(ActiveGoal { kind, goal, from: pc, start_count: self.machine.stats.instructions });
        self.run.running = true;
        self.run.prev_cpu = self.machine.cpu;
        self.run.recent_writes.clear();
        self.run.last_burst = 0;
        let text = match kind {
            StepKind::Over => format!("Stepping over the call at {}…", self.describe_pc(pc)),
            StepKind::Out => "Stepping out of the current function…".to_string(),
        };
        if kind == StepKind::Out && self.machine.cpu.reg(RA) == 0 {
            self.log.push(
                LogKind::Info,
                "Step Out: $ra is 0, so no function called the code running now; it runs until the program \
                 ends, a breakpoint or Pause (F6).",
            );
        }
        self.note(ctx, NoteKind::Info, text);
        ctx.request_repaint();
    }

    /// A Step Over / Step Out reached its goal.
    pub(in crate::app) fn finish_goal(&mut self, ctx: &egui::Context, goal: ActiveGoal) {
        self.stop_running();
        let pc = self.machine.cpu.pc;
        let n = self.machine.stats.instructions.saturating_sub(goal.start_count);
        let count = format!("{} instruction{}", crate::run_loop::group_thousands(n), if n == 1 { "" } else { "s" });
        let next = self.describe_pc(pc);
        match goal.kind {
            StepKind::Over => {
                let from = self.describe_pc(goal.from);
                self.log.push(LogKind::Info, format!("Stepped over the call at {from} ({count}). Next: {next}."));
                self.note(ctx, NoteKind::Info, format!("Stepped over the call ({count})"));
            }
            StepKind::Out => {
                self.log.push(LogKind::Info, format!("Stepped out: the function returned ({count}). Next: {next}."));
                self.note(ctx, NoteKind::Info, format!("Returned to the caller ({count})"));
            }
        }
        self.nav.text_addr = Some(pc);
        self.follow_included_stop();
    }

    pub(in crate::app) fn step(&mut self, ctx: &egui::Context) {
        if self.run.running {
            self.pause(ctx);
            return;
        }
        self.check_includes_now();
        let will_assemble = self.doc.needs_assemble() && self.settings.auto_assemble;
        if !self.ensure_assembled(ctx) {
            return;
        }
        if will_assemble && self.machine.status == Status::Ready {
            // Stop at the entry point first, so the student sees where execution starts.
            let start = self.describe_pc(self.machine.cpu.pc);
            self.note(ctx, NoteKind::Info, format!("Assembled. Next: {start}. Press F7 again to execute it."));
            return;
        }
        match self.machine.status.clone() {
            Status::Idle => {}
            Status::Halted(_) => {
                self.note(ctx, NoteKind::Warning, "The program has finished. Press Reset (F12) to start again.");
            }
            Status::WaitingForInput(req) => {
                if req.is_console() {
                    self.after_stop(ctx, StopEvent::InputWait);
                    self.note(ctx, NoteKind::Warning, reports::input_wait_note(&req));
                }
                self.shell.runner.step_pending = true;
            }
            Status::Ready => {
                self.do_step(ctx);
                self.follow_included_stop();
            }
        }
    }

    /// Execute one instruction and record what it changed.
    pub(in crate::app) fn do_step(&mut self, ctx: &egui::Context) {
        self.run.prev_cpu = self.machine.cpu;
        self.run.recent_writes.clear();
        let before = self.machine.stats.instructions;
        let outcome = self.machine.step();
        self.run.recent_writes.extend(self.machine.last_writes.iter().copied());
        self.run.last_burst = self.machine.stats.instructions.saturating_sub(before);
        self.shell.runner.paused_at_breakpoint = None;
        match outcome {
            StepOutcome::NeedsInput => {
                self.shell.runner.step_pending = true;
                self.announce_input_wait(ctx);
            }
            StepOutcome::NotRunnable => {
                self.note(ctx, NoteKind::Warning, "Nothing to execute: assemble (F3) or reset (F12) the program.");
            }
            StepOutcome::Executed | StepOutcome::ExceptionTaken(_) | StepOutcome::Sleep(_) | StepOutcome::Halted => {
                self.shell.runner.step_pending = false;
            }
        }
        self.drain_events(ctx);
    }

    pub(in crate::app) fn step_back(&mut self, ctx: &egui::Context) {
        self.stop_running();
        if !self.machine.can_step_back() {
            let msg = if self.machine.history.limit() == 0 {
                "Step back is off: set a step-back history limit above 0 in Settings."
            } else {
                "Nothing to undo: no instruction has been executed since the program was loaded or reset."
            };
            self.note(ctx, NoteKind::Warning, msg);
            return;
        }
        self.run.prev_cpu = self.machine.cpu;
        self.run.recent_writes.clear();
        self.run.last_burst = 0;
        if !self.machine.step_back() {
            self.note(ctx, NoteKind::Warning, "Nothing to undo.");
        }
        self.shell.runner.step_pending = false;
        self.shell.runner.paused_at_breakpoint = None;
        self.shell.windows.syscall_dialog.reset();
        if !self.machine.is_halted() {
            self.shell.halt_reported = false;
        }
        self.shell.was_waiting = self.machine.pending_request().is_some();
        self.machine.events.clear();
    }

    pub(in crate::app) fn reset(&mut self, ctx: &egui::Context) {
        self.stop_running();
        self.check_includes_now();
        if self.doc.needs_assemble() && self.settings.auto_assemble {
            self.assemble(ctx, false);
            return;
        }
        if self.machine.status == Status::Idle {
            self.note(ctx, NoteKind::Warning, "Nothing to reset: press F3 to assemble the program first.");
            return;
        }
        let keep = (!self.settings.clear_console_on_reset).then(|| self.machine.console.text().to_string());
        self.machine.reset();
        if let Some(text) = keep.filter(|t| !t.is_empty()) {
            self.machine.console.print(&text);
        }
        self.after_load();
        self.on_timeline_reset();
        let start = self.describe_pc(self.machine.cpu.pc);
        self.log.push(LogKind::Info, format!("Program reset. Execution will start at {start}."));
        self.note(ctx, NoteKind::Info, "Reset");
        self.nav.text_addr = Some(self.machine.cpu.pc);
    }

    /// Run › Run to cursor: run until the first instruction of the cursor line ([`Self::cursor_loc`]).
    pub(in crate::app) fn run_to_cursor(&mut self, ctx: &egui::Context) {
        let Some(loc) = self.cursor_loc() else {
            self.note(ctx, NoteKind::Warning, "Click on a line in the editor first.");
            return;
        };
        if !self.ensure_assembled(ctx) {
            return;
        }
        let addr = self.machine.program.as_ref().and_then(|p| p.first_address_for_line(loc));
        match addr {
            Some(addr) => self.actions.push(Action::RunTo(addr)),
            None => self.note(ctx, NoteKind::Warning, format!("Line {} has no instruction to run to.", loc.line)),
        }
    }

    pub(in crate::app) fn submit_input(&mut self, ctx: &egui::Context, text: &str) {
        match &self.machine.status {
            Status::Idle => {
                self.note(ctx, NoteKind::Warning, "No program is loaded: assemble (F3) and run (F5) it first.");
                return;
            }
            Status::Halted(_) => {
                self.note(ctx, NoteKind::Warning, "The program has finished, so the input was not used.");
                return;
            }
            _ => {}
        }
        let request = self.machine.pending_request().cloned();
        if request.as_ref().is_some_and(|r| !r.is_console()) {
            self.note(ctx, NoteKind::Warning, "The program is waiting for an answer in its dialog window.");
            return;
        }
        // read_char takes the text exactly as typed; line reads get a newline.
        let input = files::input_for_request(request.as_ref(), text);
        if input.is_empty() {
            return;
        }
        self.machine.push_input(&input);
        self.resume_after_input(ctx);
    }

    /// Input or a dialog answer arrived: finish an interrupted single step.
    /// (A run continues by itself on the next frame.)
    pub(in crate::app) fn resume_after_input(&mut self, ctx: &egui::Context) {
        if self.machine.is_runnable() && self.shell.runner.step_pending && !self.run.running {
            self.shell.runner.step_pending = false;
            self.do_step(ctx);
        }
        self.shell.was_waiting = self.machine.pending_request().is_some();
        ctx.request_repaint();
    }

    /// Advance continuous execution for this frame.
    pub(in crate::app) fn tick_run_loop(&mut self, ctx: &egui::Context, now: Instant) {
        if !self.run.running {
            return;
        }
        let waiting = self.machine.pending_request().is_some();
        let prev = self.machine.cpu;
        let run_to = self.shell.runner.run_to;
        let mut writes = HashSet::new();
        let tick = self.shell.runner.tick(&mut self.machine, now, self.settings.run_speed, waiting, &mut writes);
        let goal = self.shell.runner.goal;
        let Tick::Ran(burst) = tick else { return };
        if burst.executed > 0 || !writes.is_empty() {
            self.run.prev_cpu = prev;
            self.run.recent_writes = writes;
            self.run.last_burst = burst.executed;
        }
        if burst.goal_reached
            && let Some(goal) = goal
        {
            self.finish_goal(ctx, goal);
            return;
        }
        match burst.outcome {
            RunOutcome::Budget | RunOutcome::Sleep(_) => {}
            RunOutcome::NeedsInput => self.announce_input_wait(ctx),
            RunOutcome::Breakpoint(addr) => {
                self.stop_running();
                let at = self.describe_pc(addr);
                if run_to == Some(addr) && !self.machine.breakpoints.contains(&addr) {
                    self.shell.runner.paused_at_breakpoint = None;
                    self.log.push(LogKind::Info, format!("Reached {at} (run to cursor)."));
                    self.note(ctx, NoteKind::Info, "Reached the cursor line");
                } else {
                    let during = match goal.map(|g| g.kind) {
                        Some(StepKind::Over) => ", before the call being stepped over returned",
                        Some(StepKind::Out) => ", before the function being stepped out of returned",
                        None => "",
                    };
                    self.log.push(LogKind::Info, format!("Paused at breakpoint {at}{during}."));
                    self.note(ctx, NoteKind::Info, "Paused at breakpoint");
                    self.shell.breakpoints.record_hit(addr);
                }
                self.follow_included_stop();
                self.after_stop(ctx, StopEvent::Breakpoint { addr });
                self.nav.text_addr = Some(addr);
            }
            RunOutcome::Halted => {
                self.stop_running();
                self.drain_events(ctx);
            }
            RunOutcome::NotRunnable => {
                self.stop_running();
                self.note(ctx, NoteKind::Warning, "The program can't run: assemble (F3) or reset (F12) it.");
            }
        }
    }

    /// Copy machine events into the message log (and report a halt once).
    /// The same exception at the same PC over and over (e.g. a handler that
    /// returns without skipping the faulting instruction) is one entry with a
    /// repeat count, so the log, and the work per frame, stay small.
    pub(in crate::app) fn drain_events(&mut self, ctx: &egui::Context) {
        for event in self.machine.drain_events() {
            match event {
                MachineEvent::ExceptionVectored { cause, pc, message } => {
                    let program = self.machine.program.as_deref();
                    self.log.push_repeating(RepeatKey::Exception(cause, pc), || {
                        let text = reports::exception_message(cause, pc, &message);
                        LogEntry::new(LogKind::Runtime, text, program.and_then(|p| p.text_at(pc)).map(|e| e.loc))
                    });
                }
                MachineEvent::Halted(halt) => self.report_halt(ctx, &halt),
                MachineEvent::Info(text) => {
                    self.log
                        .push_repeating(RepeatKey::Note(text.clone()), || LogEntry::new(LogKind::Runtime, text, None));
                }
                // Logged by RUN-MODEL once CORE-A emits it (PLAN D49).
                MachineEvent::DivByZero { .. } => {}
            }
        }
        // The engine should always announce a halt; report it from the status if it did not.
        if !self.shell.halt_reported
            && let Status::Halted(halt) = self.machine.status.clone()
        {
            self.report_halt(ctx, &halt);
        }
    }

    pub(in crate::app) fn report_halt(&mut self, ctx: &egui::Context, halt: &Halt) {
        if self.shell.halt_reported {
            return;
        }
        self.shell.halt_reported = true;
        self.stop_running();
        let (kind, text) = reports::halt_message(halt);
        match reports::halt_location(halt, self.machine.program.as_deref()) {
            Some(loc) => self.log.push_at(kind, text.clone(), loc),
            None => self.log.push(kind, text.clone()),
        }
        if let Halt::Error(e) = halt {
            self.after_stop(ctx, StopEvent::RuntimeError);
            self.nav.text_addr = Some(e.pc);
            self.note(ctx, NoteKind::Error, "Runtime error - see Messages");
        } else {
            self.after_stop(ctx, StopEvent::Halted);
            let note_kind = if kind == LogKind::Warning { NoteKind::Warning } else { NoteKind::Success };
            self.note(ctx, note_kind, text);
        }
    }

    /// The program just blocked on input (a step or run returned `NeedsInput`):
    /// for a console read, focus the Console's input line and say what is
    /// expected (once per wait). Dialog requests show their own window.
    pub(in crate::app) fn announce_input_wait(&mut self, ctx: &egui::Context) {
        let Some(req) = self.machine.pending_request().cloned() else { return };
        if req.is_console() {
            self.after_stop(ctx, StopEvent::InputWait);
            if !self.shell.was_waiting {
                self.note(ctx, NoteKind::Warning, reports::input_wait_note(&req));
            }
        }
        self.shell.was_waiting = true;
    }

    /// Announce a wait that started some other way (once).
    pub(in crate::app) fn track_waiting(&mut self, ctx: &egui::Context) {
        let waiting = self.machine.pending_request().is_some();
        if waiting && !self.shell.was_waiting {
            self.announce_input_wait(ctx);
        }
        self.shell.was_waiting = waiting;
    }

    // ---- App hooks (PLAN §3 C21) owned by this file.

    /// Classify the run and keep `snapshot_gen` (D65), once per frame. It
    /// changes only when observable state changes: instructions, history
    /// length, memory generation, a debugger edit, a load or reset, or the
    /// breakpoint book. Stub → RUN-MODEL: the rest of the RunView upkeep and the
    /// live throttle (SNAPSHOT_HZ).
    pub(in crate::app) fn update_run_view(&mut self, now: Instant) {
        // stub → RUN-MODEL: the rest of the RunView upkeep and the live throttle.
        let book = &self.shell.breakpoints;
        let key = SnapshotKey {
            instructions: self.machine.stats.instructions,
            history_len: self.machine.history.len(),
            mem_generation: self.machine.mem.generation(),
            edits: self.shell.state_edits,
            loads: self.shell.loads,
            breakpoints: (book.total(), book.disabled_count(), book.hits.values().map(|&h| u64::from(h)).sum()),
        };
        if self.shell.snapshot_key != Some(key) {
            self.shell.snapshot_key = Some(key);
            self.run_view.snapshot_gen = self.run_view.snapshot_gen.wrapping_add(1);
        }
        self.run_view.speed = self.shell.runner.effective_speed(self.settings.run_speed);
        self.run_view.situation = classify(&self.machine, &self.run_view, &self.shell.runner, now);
    }

    /// The program was assembled, loaded or reset: drop the recorded future.
    pub(in crate::app) fn on_timeline_reset(&mut self) {
        // stub → RUN-MODEL
    }

    /// A panel edited machine state (`chrome.state_edited`): drop the recorded future.
    pub(in crate::app) fn on_state_edited(&mut self) {
        // stub → RUN-MODEL: drop the recorded future.
        self.shell.state_edits += 1;
    }

    /// The source line F9 and Run to cursor act on. Stub → RUN-MODEL: the
    /// editor's cursor line (in Run, the code view's selection comes first).
    pub(in crate::app) fn cursor_loc(&self) -> Option<SourceLoc> {
        // stub → RUN-MODEL
        self.editor_cursor().map(|(line, _)| SourceLoc::new(0, line))
    }

    /// Run again: Reset, then Run.
    pub(in crate::app) fn run_again(&mut self, ctx: &egui::Context) {
        // stub → RUN-MODEL
        self.reset(ctx);
        self.start_run(ctx, None);
    }

    /// Seek to the newest recorded step.
    pub(in crate::app) fn jump_to_latest(&mut self, ctx: &egui::Context) {
        // stub → RUN-MODEL
        let _ = ctx;
        self.log.push(LogKind::Info, "Jumping to the latest step is not available yet.");
    }

    /// Seek to a step of the recorded history.
    pub(in crate::app) fn rewind_to(&mut self, ctx: &egui::Context, step: u64) {
        // stub → RUN-MODEL
        let _ = (ctx, step);
        self.log.push(LogKind::Info, "Rewinding to a step is not available yet.");
    }

    /// Keep the source text of every file of the assembled program for the Run views.
    pub(in crate::app) fn capture_sources(&mut self, report: &AsmReport) {
        // stub → RUN-MODEL
        let _ = report;
    }
}
