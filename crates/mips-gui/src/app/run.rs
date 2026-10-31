//! Run handling (RUN-00, RUN-09): running, pausing, stepping (over, out, back), resetting, Run again,
//! run to cursor, seeking in the recorded history, program input, the machine's events and halts, and
//! the upkeep of the run view ([`RunView`](crate::run_state::RunView)) every Run surface reads.
//!
//! Every command sets `run_view.last` (why the machine is where it is). The newest step reached is a
//! high-water mark: Back and seeks move behind it ("rewound"), Step, Continue and seeks forward replay
//! the same recorded future, and a load, reset, assembly or debugger edit drops it. This file never
//! focuses a tab: every reaction to a stop goes through `after_stop` (C21, D66).

use super::{MipsApp, StopEvent};
use crate::files;
use crate::panels::log::LogSource;
use crate::panels::{Action, LogEntry, LogKind, RepeatKey};
use crate::reports;
use crate::run_loop::{ActiveGoal, StepKind, Tick};
use crate::run_state::{
    self, BACK_REFUSED_FOR, BackRefusal, GoalKind, LastStop, REPLAY_FILE_NOTE, SEEK_STEPS_PER_FRAME, STUCK_REPEATS,
    SnapshotKey, SourceSnapshot, classify,
};
use crate::status_bar::NoteKind;
use crate::workbench::Stage;
use eframe::egui;
use mips_core::assembler::AsmReport;
use mips_core::isa::registers::RA;
use mips_core::{ExceptionCause, Goal, Halt, MachineEvent, RunOutcome, SourceLoc, Status, StepOutcome};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

/// How a [`MipsApp::restart`] went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Restart {
    /// The program is back at its first instruction.
    Reset,
    /// The source was out of date, so it was assembled (and loaded) instead.
    Assembled,
    /// Nothing is ready to run: nothing loaded, or the assembly failed.
    Nothing,
}

impl MipsApp {
    pub(in crate::app) fn describe_pc(&self, addr: u32) -> String {
        reports::describe_addr(self.machine.program.as_deref(), addr)
    }

    /// The source line of the instruction at `addr`, if it is in the program.
    fn loc_at(&self, addr: u32) -> Option<SourceLoc> {
        self.machine.program.as_deref().and_then(|p| p.text_at(addr)).map(|e| e.loc)
    }

    /// Log a run message at the line of the instruction at `addr` (RB §10.1:
    /// source Run); returns its index.
    fn log_run(&mut self, kind: LogKind, text: impl Into<String>, addr: u32) -> usize {
        let loc = self.loc_at(addr);
        self.log_at(LogSource::Run, kind, text, loc)
    }

    pub(in crate::app) fn stop_running(&mut self) {
        self.run.running = false;
        self.shell.runner.stop();
    }

    /// A run command begins: F8's refusal and a seek in progress end.
    fn begin_command(&mut self) {
        self.run_view.back_refused = None;
        self.shell.runner.track.back_refused_at = None;
        self.shell.runner.track.seek = None;
    }

    pub(in crate::app) fn start_run(&mut self, ctx: &egui::Context, run_to: Option<u32>) {
        self.begin_command();
        if self.run.running {
            if run_to.is_some() {
                self.shell.runner.run_to = run_to;
                if self.shell.runner.goal.is_none() {
                    self.run_view.goal = Some(run_state::goal_info(&self.machine, GoalKind::RunTo, run_to));
                }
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
        self.run_view.goal = run_to.map(|addr| run_state::goal_info(&self.machine, GoalKind::RunTo, Some(addr)));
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
        self.begin_command();
        let goal = self.shell.runner.goal;
        let during = match goal {
            Some(g) => Some(GoalKind::from(g.kind)),
            None => self.shell.runner.run_to.map(|_| GoalKind::RunTo),
        };
        self.stop_running();
        let pc = self.machine.cpu.pc;
        let at = self.describe_pc(pc);
        let during_text = match goal.map(|g| g.kind) {
            Some(StepKind::Over) => " (the step over did not finish)",
            Some(StepKind::Out) => " (the step out did not finish)",
            None => "",
        };
        self.log_run(LogKind::Info, format!("Paused before {at}{during_text}."), pc);
        self.note(ctx, NoteKind::Info, "Paused");
        self.run_view.last = LastStop::UserPause { during };
        self.nav.text_addr = Some(pc);
        self.follow_included_stop();
    }

    /// Execution stopped: when the PC has moved into an `.include`d file,
    /// show that file (the editor holds only the main file). Not while the
    /// Run stage is shown: its code view already shows every file.
    pub(in crate::app) fn follow_included_stop(&mut self) {
        let file = self.machine.source_loc_at_pc().map(|l| l.file);
        // The loaded program's files: after a failed assembly that kept an
        // older build (D18), the last assembly's file list is not the one
        // the PC runs in (R28).
        let has_path = |f: u16| {
            let program = self.machine.program.as_deref();
            program.and_then(|p| p.files.get(usize::from(f))).is_some_and(|f| f.path.is_some())
        };
        if self.workbench.stage != Stage::Run
            && let Some(loc) = self.machine.source_loc_at_pc().filter(|l| l.file > 0)
            && self.shell.last_stop_file != Some(loc.file)
            && has_path(loc.file)
        {
            self.shell.windows.include_viewer.open_at(loc);
        }
        self.shell.last_stop_file = file;
    }

    /// Step over (F10) and Step out (F11).
    pub(in crate::app) fn goal_step(&mut self, ctx: &egui::Context, kind: StepKind) {
        self.begin_command();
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
        self.run_view.goal = Some(run_state::goal_info(&self.machine, kind.into(), None));
        self.shell.runner.track.goal_callee = run_state::goal_callee(&self.machine, kind.into());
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
            self.log_run(
                LogKind::Info,
                "Step out: $ra is 0, so no function called the code running now; it runs until the program \
                 ends, a breakpoint or Pause (F6).",
                pc,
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
        // The result is logged at the call's line and shown in Messages (RB §10.1).
        let index = match goal.kind {
            StepKind::Over => {
                let from = self.describe_pc(goal.from);
                let text = format!("Stepped over the call at {from} ({count}). Next: {next}.");
                self.note(ctx, NoteKind::Info, format!("Stepped over the call ({count})"));
                self.log_run(LogKind::Info, text, goal.from)
            }
            StepKind::Out => {
                let text = format!("Stepped out: the function returned ({count}). Next: {next}.");
                self.note(ctx, NoteKind::Info, format!("Returned to the caller ({count})"));
                self.log_run(LogKind::Info, text, pc)
            }
        };
        self.log.reveal(index);
        let callee = self.shell.runner.track.goal_callee.take();
        self.run_view.last = LastStop::GoalDone { kind: goal.kind.into(), from: goal.from, count: n, callee };
        self.nav.text_addr = Some(pc);
        self.follow_included_stop();
    }

    pub(in crate::app) fn step(&mut self, ctx: &egui::Context) {
        self.begin_command();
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
                self.run_view.last = LastStop::Step;
            }
        }
        self.track_newest();
        self.drain_events(ctx);
    }

    pub(in crate::app) fn step_back(&mut self, ctx: &egui::Context) {
        self.begin_command();
        self.stop_running();
        if !self.machine.can_step_back() {
            let (refusal, msg) = if self.machine.history.limit() == 0 {
                (BackRefusal::HistoryOff, "Step back is off: set a step-back history limit above 0 in Settings.")
            } else {
                (
                    BackRefusal::NothingToUndo,
                    "Nothing to undo: no instruction has been executed since the program was loaded or reset.",
                )
            };
            self.run_view.back_refused = Some(refusal);
            self.shell.runner.track.back_refused_at = Some(Instant::now());
            self.note(ctx, NoteKind::Warning, msg);
            return;
        }
        self.run.prev_cpu = self.machine.cpu;
        self.run.recent_writes.clear();
        self.run.last_burst = 0;
        // Undoing a debugger edit: replay cannot redo it, so the recorded future ends here.
        let edit = self.machine.history.last().is_some_and(|r| r.edit);
        if !self.machine.step_back() {
            self.note(ctx, NoteKind::Warning, "Nothing to undo.");
        } else if edit {
            self.drop_future();
        }
        self.run_view.last = LastStop::StepBack;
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
        self.begin_command();
        if self.restart(ctx) == Restart::Reset {
            self.note(ctx, NoteKind::Info, "Reset");
        }
    }

    /// Put the program back at its first instruction: assemble it when the
    /// source is out of date and auto-assemble is on, else reset the machine
    /// (keeping the console when the setting says so).
    fn restart(&mut self, ctx: &egui::Context) -> Restart {
        self.stop_running();
        self.check_includes_now();
        if self.doc.needs_assemble() && self.settings.auto_assemble {
            return if self.assemble(ctx, false) { Restart::Assembled } else { Restart::Nothing };
        }
        if self.machine.status == Status::Idle {
            self.note(ctx, NoteKind::Warning, "Nothing to reset: press F3 to assemble the program first.");
            return Restart::Nothing;
        }
        let keep = (!self.settings.clear_console_on_reset).then(|| self.machine.console.text().to_string());
        self.machine.reset();
        if let Some(text) = keep.filter(|t| !t.is_empty()) {
            self.machine.console.print(&text);
        }
        self.after_load();
        self.on_timeline_reset();
        let start = self.describe_pc(self.machine.cpu.pc);
        self.log.push_from(LogSource::Run, LogKind::Info, format!("Program reset. Execution will start at {start}."));
        self.nav.text_addr = Some(self.machine.cpu.pc);
        Restart::Reset
    }

    /// Run › Run to cursor: run until the first instruction of the cursor line ([`Self::cursor_loc`]).
    pub(in crate::app) fn run_to_cursor(&mut self, ctx: &egui::Context) {
        self.begin_command();
        let Some(loc) = self.cursor_loc() else {
            let text = if self.workbench.stage == Stage::Run {
                "Select a line in the code view first."
            } else {
                "Click on a line in the editor first."
            };
            self.note(ctx, NoteKind::Warning, text);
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
        self.begin_command();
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

    /// Advance continuous execution (or a seek in progress) for this frame.
    pub(in crate::app) fn tick_run_loop(&mut self, ctx: &egui::Context, now: Instant) {
        if self.shell.runner.track.seek.is_some() {
            self.continue_seek(ctx);
        }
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
        self.track_newest();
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
                    self.log_run(LogKind::Info, format!("Reached {at} (run to cursor)."), addr);
                    self.run_view.last = LastStop::RunTo { addr };
                } else {
                    let during = match goal.map(|g| g.kind) {
                        Some(StepKind::Over) => ", before the call being stepped over returned",
                        Some(StepKind::Out) => ", before the function being stepped out of returned",
                        None => "",
                    };
                    // The same breakpoint again: counted on its line (×3).
                    let text = format!("Paused at breakpoint {at}{during}.");
                    let loc = self.loc_at(addr);
                    self.log.push_repeating(RepeatKey::Note(text.clone()), || {
                        LogEntry::new(LogKind::Info, text, loc).from_source(LogSource::Run)
                    });
                    self.shell.breakpoints.record_hit(addr);
                    let hit = self.shell.breakpoints.hits(addr);
                    self.run_view.last = LastStop::Breakpoint { addr, hit };
                    self.run_view.record_hit(self.machine.stats.instructions, addr);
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
    /// repeat count, so the log, and the work per frame, stay small; the run
    /// view counts the repeats (`last_exception`).
    pub(in crate::app) fn drain_events(&mut self, ctx: &egui::Context) {
        for event in self.machine.drain_events() {
            match event {
                MachineEvent::ExceptionVectored { cause, pc, message } => {
                    let last = self.run_view.last_exception;
                    self.run_view.last_exception = Some(run_state::note_exception(last, cause, pc, true));
                    let loc = self.loc_at(pc);
                    self.log.push_repeating(RepeatKey::Exception(cause, pc), || {
                        let text = reports::exception_message(cause, pc, &message);
                        LogEntry::new(LogKind::Runtime, text, loc).from_source(LogSource::Run)
                    });
                }
                MachineEvent::Halted(halt) => self.report_halt(ctx, &halt),
                MachineEvent::Info(text) => {
                    self.log.push_repeating(RepeatKey::Note(text.clone()), || {
                        LogEntry::new(LogKind::Runtime, text, None).from_source(LogSource::Run)
                    });
                }
                // A silent division by zero (D49): one warning at its line,
                // merged while it repeats. The overlay reads
                // `Machine::last_div_by_zero`, never this text.
                MachineEvent::DivByZero { pc } => {
                    let text = div_by_zero_warning(pc);
                    let loc = self.loc_at(pc);
                    self.log.push_repeating(RepeatKey::Note(text.clone()), || {
                        LogEntry::new(LogKind::Warning, text, loc).from_source(LogSource::Run)
                    });
                }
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
        self.track_newest();
        let (kind, text) = reports::halt_message(halt);
        let loc = reports::halt_location(halt, self.machine.program.as_deref());
        let index = self.log_at(LogSource::Run, kind, text, loc);
        if let Halt::Error(e) = halt {
            if let Some(cause) = e.cause {
                let last = self.run_view.last_exception;
                self.run_view.last_exception = Some(run_state::note_exception(last, cause, e.pc, false));
            }
            // The Messages tab selects and expands the error (RB §10.1).
            self.log.reveal(index);
            self.after_stop(ctx, StopEvent::RuntimeError);
            self.nav.text_addr = Some(e.pc);
        } else {
            self.after_stop(ctx, StopEvent::Halted);
        }
    }

    /// The program just blocked on input (a step or run returned `NeedsInput`):
    /// for a console read, focus the Console's input line and say what is
    /// expected (`after_stop`). Dialog requests show their own window.
    pub(in crate::app) fn announce_input_wait(&mut self, ctx: &egui::Context) {
        let Some(req) = self.machine.pending_request().cloned() else { return };
        if req.is_console() {
            self.after_stop(ctx, StopEvent::InputWait);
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

    /// The machine may have executed: keep the newest step (a high-water
    /// mark) and whether the newest state is a halt.
    fn track_newest(&mut self) {
        let step = self.machine.stats.instructions;
        self.run_view.note_step(step);
        if step == self.run_view.newest_step {
            self.shell.runner.track.halt_at_newest = self.machine.is_halted();
        }
    }

    /// Drop the recorded future: the current step becomes the newest one.
    fn drop_future(&mut self) {
        self.run_view.drop_future(self.machine.stats.instructions);
        self.shell.runner.track.halt_at_newest = self.machine.is_halted();
        self.shell.runner.track.seek = None;
    }

    /// Undo or replay toward the seek target, at most [`SEEK_STEPS_PER_FRAME`]
    /// steps per frame (the rest goes on next frame). Replay ignores
    /// breakpoints and sleeps (D33) and stops at an input wait, at a halt and
    /// before a file syscall (D32).
    fn continue_seek(&mut self, ctx: &egui::Context) {
        let Some(target) = self.shell.runner.track.seek else { return };
        let mut budget = SEEK_STEPS_PER_FRAME;
        let mut blocked = false;
        let mut file_syscall = false;
        let m = &mut self.machine;
        while m.stats.instructions > target && budget > 0 {
            let edit = m.history.last().is_some_and(|r| r.edit);
            if !m.step_back() {
                // The oldest recorded step: as far back as it goes.
                blocked = true;
                break;
            }
            budget -= 1;
            if edit {
                // Replay cannot redo a debugger edit: the recorded future ends here
                // (the seek itself goes on, so not `Self::drop_future`).
                self.run_view.drop_future(m.stats.instructions);
                self.shell.runner.track.halt_at_newest = m.is_halted();
            }
        }
        while m.stats.instructions < target && budget > 0 {
            if !m.is_runnable() {
                blocked = true;
                break;
            }
            if run_state::next_is_file_syscall(m) {
                blocked = true;
                file_syscall = true;
                break;
            }
            budget -= 1;
            if matches!(m.step(), StepOutcome::NeedsInput | StepOutcome::Halted | StepOutcome::NotRunnable) {
                blocked = true;
                break;
            }
        }
        if !blocked && m.stats.instructions != target {
            // Not there yet: go on next frame. What the replay ran again was
            // logged when it first ran, so its events are dropped.
            m.events.clear();
            ctx.request_repaint();
            return;
        }
        // The newest state was a halt that executed nothing (dropping off the
        // end, jumping to a non-instruction): show it again.
        if m.stats.instructions == self.run_view.newest_step
            && self.shell.runner.track.halt_at_newest
            && m.is_runnable()
            && !m.is_executable(m.cpu.pc)
        {
            let before = m.stats.instructions;
            m.step();
            if m.stats.instructions > before {
                m.step_back();
            }
        }
        self.shell.runner.track.seek = None;
        self.finish_seek(ctx, file_syscall);
    }

    /// A seek is over: the machine is where the history bar put it.
    fn finish_seek(&mut self, ctx: &egui::Context, file_syscall: bool) {
        // What the replay ran again was logged when it first ran.
        self.machine.events.clear();
        self.run_view.last = LastStop::Seek;
        self.shell.runner.step_pending = false;
        self.shell.runner.paused_at_breakpoint = None;
        self.shell.windows.syscall_dialog.reset();
        self.shell.halt_reported = self.machine.is_halted();
        self.shell.was_waiting = self.machine.pending_request().is_some();
        self.nav.text_addr = Some(self.machine.cpu.pc);
        self.follow_included_stop();
        if file_syscall {
            self.log.push_from(LogSource::Run, LogKind::Info, REPLAY_FILE_NOTE);
            self.note(ctx, NoteKind::Warning, REPLAY_FILE_NOTE);
        }
        ctx.request_repaint();
    }

    // ---- App hooks (PLAN §3 C21) owned by this file.

    /// Keep the run view, once per frame (RC §8): the newest step, F8's
    /// refusal (until the next command or [`BACK_REFUSED_FOR`]), the goal,
    /// speed, live flag, sleep and run time, `snapshot_gen` (D65) and the
    /// situation ([`classify`]). `snapshot_gen` changes only when observable
    /// state changes (instructions, history length, memory generation, a
    /// debugger edit, a load or reset, the breakpoint book), and while live
    /// at most `SNAPSHOT_HZ` times a second.
    pub(in crate::app) fn update_run_view(&mut self, now: Instant) {
        self.track_newest();
        let refused_at = self.shell.runner.track.back_refused_at;
        if refused_at.is_none_or(|t| now.saturating_duration_since(t) >= BACK_REFUSED_FOR) {
            self.run_view.back_refused = None;
            self.shell.runner.track.back_refused_at = None;
        }
        if !self.run.running {
            self.run_view.goal = None;
        }
        let waiting = self.machine.pending_request().is_some();
        let speed = self.shell.runner.effective_speed(self.settings.run_speed);
        self.run_view.speed = speed;
        self.run_view.live = run_state::is_live(self.run.running, waiting, speed);
        self.run_view.sleep_left = self.shell.runner.sleep_left(now);
        self.run_view.run_wall = self.shell.runner.run_wall(now);
        let book = &self.shell.breakpoints;
        let key = SnapshotKey {
            instructions: self.machine.stats.instructions,
            history_len: self.machine.history.len(),
            mem_generation: self.machine.mem.generation(),
            edits: self.shell.state_edits,
            loads: self.shell.loads,
            breakpoints: (book.total(), book.disabled_count(), book.hits.values().map(|&h| u64::from(h)).sum()),
        };
        if self.shell.snapshot_key != Some(key)
            && run_state::snapshot_due(self.run_view.live, self.shell.runner.track.snapshot_at, now)
        {
            self.shell.snapshot_key = Some(key);
            self.shell.runner.track.snapshot_at = Some(now);
            self.run_view.snapshot_gen = self.run_view.snapshot_gen.wrapping_add(1);
        }
        self.run_view.situation = classify(&self.machine, &self.run_view, &self.shell.runner, now);
        self.report_stuck_handler();
    }

    /// A handler keeps returning to the instruction that fires again: once
    /// the run stops, say so in Messages, once per streak, as an Error with
    /// the kind label "Exception" (RB §10.1). Not while it runs, so the
    /// repeated exception stays one counted entry.
    fn report_stuck_handler(&mut self) {
        let stuck = self.run_view.last_exception.filter(|e| e.handled && e.repeats >= STUCK_REPEATS);
        let Some(e) = stuck else {
            self.shell.stuck_reported = false;
            return;
        };
        if self.shell.stuck_reported || self.run.running {
            return;
        }
        self.shell.stuck_reported = true;
        let mnemonic = crate::panels::code_view::story::mnemonic(&self.machine, e.pc);
        let entry = LogEntry::new(LogKind::Error, stuck_diagnostic(e.cause, &mnemonic), self.loc_at(e.pc));
        self.log.push_entry(entry.from_source(LogSource::Run).with_label(STUCK_LABEL));
    }

    /// The program was assembled, loaded or reset (or the reassembling
    /// settings changed): drop the recorded future. A machine back at step 0
    /// (or with nothing loaded) starts a fresh timeline, so how the last one
    /// went is forgotten too.
    pub(in crate::app) fn on_timeline_reset(&mut self) {
        self.drop_future();
        if self.machine.program.is_none() || self.machine.stats.instructions == 0 {
            self.run_view.last = LastStop::Loaded;
            self.run_view.hit_steps.clear();
            self.run_view.last_exception = None;
            self.run_view.goal = None;
            self.run_view.back_refused = None;
            self.shell.runner.track.back_refused_at = None;
            self.shell.runner.track.goal_callee = None;
        }
        if self.machine.program.is_none() {
            self.run_view.sources = Arc::default();
        }
    }

    /// A panel edited machine state (`chrome.state_edited`): drop the recorded
    /// future, and with it the dialog answers kept for replay (R15).
    pub(in crate::app) fn on_state_edited(&mut self) {
        self.shell.state_edits += 1;
        self.drop_future();
        self.machine.clear_dialog_replay();
    }

    /// The source line F9 and Run to cursor act on: in the Run stage the code
    /// view's selected line, else (and in the other stages) the editor's cursor line.
    pub(in crate::app) fn cursor_loc(&self) -> Option<SourceLoc> {
        if self.workbench.stage == Stage::Run
            && let Some(loc) = self.panels.code_view.selected_loc()
        {
            return Some(loc);
        }
        self.editor_cursor().map(|(line, _)| SourceLoc::new(0, line))
    }

    /// Run again (RC §4, D4): back to the first instruction (assembling an
    /// out-of-date source first), then Run.
    pub(in crate::app) fn run_again(&mut self, ctx: &egui::Context) {
        self.begin_command();
        if self.restart(ctx) == Restart::Nothing || !self.machine.is_runnable() {
            return;
        }
        self.note(ctx, NoteKind::Info, "Running again from the start");
        self.start_run(ctx, None);
    }

    /// Seek to the newest recorded step (the end of the recorded future).
    pub(in crate::app) fn jump_to_latest(&mut self, ctx: &egui::Context) {
        self.track_newest();
        let newest = self.run_view.newest_step;
        self.rewind_to(ctx, newest);
    }

    /// Seek to a step of the recorded history (the history bar, RC §5): undo
    /// steps back to it, or replay the recorded future up to it (no further
    /// than the newest step). Seeks ignore breakpoints (D33); long seeks go on
    /// over the next frames.
    pub(in crate::app) fn rewind_to(&mut self, ctx: &egui::Context, step: u64) {
        self.begin_command();
        self.stop_running();
        if self.machine.program.is_none() {
            return;
        }
        self.track_newest();
        self.run.prev_cpu = self.machine.cpu;
        self.run.recent_writes.clear();
        self.run.last_burst = 0;
        self.shell.runner.track.seek = Some(step.min(self.run_view.newest_step));
        self.continue_seek(ctx);
    }

    /// Keep the source text of every file of the assembled program for the
    /// Run views (RC §3.9): file 0 is the editor's text as assembled, and the
    /// `.include`d files are read from disk. A failed assembly leaves the
    /// snapshot of the build that stays loaded. Success is read from the
    /// diagnostics, not `report.program`, so the caller may already have
    /// taken the program out of the report.
    pub(in crate::app) fn capture_sources(&mut self, report: &AsmReport) {
        if report.diagnostics.iter().any(|d| d.is_error()) {
            return;
        }
        let mut sources: Vec<Option<Arc<str>>> = Vec::with_capacity(report.files.len().max(1));
        sources.push(Some(Arc::from(self.doc.text.as_str())));
        for file in report.files.iter().skip(1) {
            let text = file.path.as_deref().and_then(|path| files::read_source(path).ok());
            sources.push(text.map(|t| Arc::from(t.text)));
        }
        self.run_view.sources = Arc::new(SourceSnapshot { files: sources });
    }
}

/// The kind-column label of the stuck-handler diagnostic (RB §10.1).
pub const STUCK_LABEL: &str = "Exception";

/// The Messages error once a handler has returned to the same faulting
/// instruction [`STUCK_REPEATS`] times (RB §10.1): "Arithmetic overflow in
/// add — your handler returns to the same add every time (EPC not advanced)".
pub fn stuck_diagnostic(cause: ExceptionCause, mnemonic: &str) -> String {
    let what = cause.description();
    let mut chars = what.chars();
    let what: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
    let mn = if mnemonic.is_empty() { "instruction" } else { mnemonic };
    format!("{what} in {mn} \u{2014} your handler returns to the same {mn} every time (EPC not advanced)")
}

/// The Messages warning for a silent division by zero at `pc` (D49).
pub fn div_by_zero_warning(pc: u32) -> String {
    format!("div by zero at 0x{pc:08x}: HI and LO unchanged (no exception, as in MARS)")
}
