//! Application shell: menus, toolbar, status bar, dock layout, run loop,
//! assembling, file handling, dialogs and persistence.
//!
//! Each frame the shell
//! 1. applies the theme/fonts, handles window-close and dropped files and
//!    consumes its keyboard shortcuts;
//! 2. advances the run loop (so every panel draws the newest state), drains
//!    machine events into the message log and updates the run view;
//! 3. draws the menu bar, toolbar, status bar, dock (all panels) and windows;
//! 4. processes the [`Action`]s and [`Command`]s queued while drawing;
//! 5. applies changed settings, updates the window title and schedules the
//!    next repaint.
//!
//! This file holds [`MipsApp`], the shell state, the frame loop and the
//! action / command dispatch. The rest of the shell is split by concern into
//! child modules, each extending `impl MipsApp` with `pub(in crate::app)`
//! methods: [`run`] (run handling), [`assemble`], [`files`], [`breakpoints`],
//! [`export`] and [`windows`] (every window's state and drawing). The methods
//! that cross those files are the app hooks of PLAN §3 C21.

pub mod assemble;
pub mod breakpoints;
pub mod export;
pub mod files;
pub mod run;
#[cfg(test)]
mod tests;
pub mod windows;

use self::windows::WindowsState;
use crate::appearance::{self, StyleKey};
use crate::breakpoint_list::{BreakpointBook, BreakpointStore};
use crate::commands::{AsmState, Command, EditorCommand, FontChange, SettingToggle, ShellWindow, UiState};
use crate::dialogs::PendingOp;
use crate::document::Document;
use crate::examples::default_program;
use crate::files::LineEnding;
use crate::header::{HeaderAnchors, StageInputs};
use crate::menus::{self, MenuCtx};
use crate::notify::Notifier;
use crate::panels::{Action, Chrome, LogKind, MessageLog, Nav, PanelCtx, Panels, RunInfo, Tab, console};
use crate::persist::{self, KEY_BREAKPOINTS, KEY_SESSION, LayoutNote, Session};
use crate::run_loop::{RunLoop, StepKind, speed_label};
use crate::run_state::{RunView, SnapshotKey};
use crate::settings::Settings;
use crate::shortcuts::{self, ShellKey};
use crate::status_bar::{self, Note, NoteKind, StatusBarInfo, StatusKind};
use crate::toolbar;
use crate::workbench::Workbench;
use eframe::egui;
use mips_core::program::SourceFile;
use mips_core::{Machine, SourceLoc, Status};
use std::time::{Instant, SystemTime};

/// Window title suffix.
const APP_TITLE: &str = "MIPS Assembly Simulator";

/// `"<file> - MIPS Assembly Simulator"`.
pub fn window_title(doc_title: &str) -> String {
    format!("{doc_title} - {APP_TITLE}")
}

/// Shell state that the panels never see.
pub struct Shell {
    pub runner: RunLoop,
    pub commands: Vec<Command>,
    /// Every window's open flag and state.
    pub windows: WindowsState,
    /// Suggested file name for an untitled example (used by Save As and titles).
    pub example_name: Option<String>,
    pub line_ending: LineEnding,
    /// The user confirmed quitting; let the next close request through.
    pub allow_close: bool,
    /// The user chose "Don't save" when quitting: don't keep the draft.
    pub discard_draft: bool,
    pub style_key: Option<StyleKey>,
    pub title: String,
    /// Status notes (and, once NOTIFY lands, toasts).
    pub notifier: Notifier,
    /// A halt was already written to the log.
    pub halt_reported: bool,
    /// The machine was already known to be waiting for input (so it is announced once).
    pub was_waiting: bool,
    /// Warned that the source changed since the last assemble (until the next assemble).
    pub stale_warned: bool,
    /// Names of the source files of the last assembly (index = `SourceLoc::file`),
    /// so locations in `.include`d files can be named even when assembly failed.
    pub file_names: Vec<String>,
    /// The source files of the last assembly, with their paths (index = `SourceLoc::file`).
    pub source_files: Vec<SourceFile>,
    /// Every breakpoint: the source-line image of `machine.breakpoints`, kept
    /// in step with it while a program is loaded (and kept while none is, e.g.
    /// after a failed assembly, so they come back on the same lines), the
    /// disabled ones and the hit counts.
    pub breakpoints: BreakpointBook,
    /// Breakpoint lines remembered for other files (persisted).
    pub bp_store: BreakpointStore,
    /// Program arguments the loaded program received at its last load/reset.
    pub loaded_args: Option<Vec<String>>,
    /// `egui` time of the last check of the `.include`d files on disk.
    pub includes_checked_at: f64,
    /// The source file (index) the PC was in when execution last stopped.
    pub last_stop_file: Option<u16>,
    /// Per-tab and per-frame chrome shared with the panels.
    pub chrome: Chrome,
    /// This frame's command availability (read by the panels and the stage models).
    pub frame_ui: UiState,
    /// This frame's status note.
    pub frame_note: Option<Note>,
    /// Header button rects (the transitional frame loop draws no header: none).
    pub anchors: HeaderAnchors,
    /// The workspace rect of the last frame (between the top and bottom chrome).
    pub workspace: egui::Rect,
    /// Debugger edits so far (`chrome.state_edited`), for `snapshot_gen`.
    pub state_edits: u64,
    /// Loads and resets so far, for `snapshot_gen`.
    pub loads: u64,
    /// The observable state `snapshot_gen` last changed for.
    pub snapshot_key: Option<SnapshotKey>,
}

impl Shell {
    fn new() -> Self {
        Self {
            runner: RunLoop::default(),
            commands: Vec::new(),
            windows: WindowsState::default(),
            example_name: None,
            line_ending: LineEnding::default(),
            allow_close: false,
            discard_draft: false,
            style_key: None,
            title: String::new(),
            notifier: Notifier::default(),
            halt_reported: false,
            was_waiting: false,
            stale_warned: false,
            file_names: Vec::new(),
            source_files: Vec::new(),
            breakpoints: BreakpointBook::default(),
            bp_store: BreakpointStore::default(),
            loaded_args: None,
            includes_checked_at: 0.0,
            last_stop_file: None,
            chrome: Chrome::default(),
            frame_ui: UiState::default(),
            frame_note: None,
            anchors: HeaderAnchors::default(),
            workspace: egui::Rect::NOTHING,
            state_edits: 0,
            loads: 0,
            snapshot_key: None,
        }
    }
}

/// What an assembly did, for the routing after it (C21 `after_assemble`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssembleOutcome {
    /// F3 (or the Assemble command), not an automatic assembly.
    pub explicit: bool,
    pub ok: bool,
    pub errors: usize,
    pub warnings: usize,
    /// An `.include`d file could not be read.
    pub missing_include: bool,
}

/// Why a run stopped or waits (C21 `after_stop`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopEvent {
    Breakpoint { addr: u32 },
    Halted,
    RuntimeError,
    InputWait,
}

/// The application. The fields are public so that tests and the shots
/// harness (`crate::shots`) can set up state directly.
pub struct MipsApp {
    pub machine: Machine,
    pub doc: Document,
    pub settings: Settings,
    pub log: MessageLog,
    pub run: RunInfo,
    /// Run state for the classifier and the panels (`cx.run_view`).
    pub run_view: RunView,
    pub nav: Nav,
    pub actions: Vec<Action>,
    /// The stage shown and the dock.
    pub workbench: Workbench,
    pub panels: Panels,
    pub shell: Shell,
}

impl MipsApp {
    /// Create the app, restoring settings, layout and the last document from storage.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        // Before the first pass: named font families bind only from the next pass.
        crate::fonts::install(&cc.egui_ctx);
        let storage = cc.storage;
        let settings = persist::load_settings(storage);
        let (workbench, layout_notes) = persist::load_workbench(storage);
        let session: Option<Session> = persist::load(storage, KEY_SESSION);
        let bp_store: BreakpointStore = persist::load(storage, KEY_BREAKPOINTS).unwrap_or_default();
        let mut app = Self {
            machine: Machine::new(settings.machine.clone()),
            doc: Document::new(default_program().to_string(), None),
            settings,
            log: MessageLog::default(),
            run: RunInfo::default(),
            run_view: RunView::default(),
            nav: Nav::default(),
            actions: Vec::new(),
            workbench,
            panels: Panels::new(),
            shell: Shell::new(),
        };
        app.shell.bp_store = bp_store;
        app.restore_session(session);
        for note in layout_notes {
            let text = match note {
                LayoutNote::StageReset(stage) => {
                    format!("The {} layout could not be read and was reset.", stage.label())
                }
                LayoutNote::LegacyReset => "Panel layout reset for the new Write · Assemble · Run workbench. View › \
                                            Reset layout restores it any time."
                    .to_string(),
            };
            app.log.push(LogKind::Info, text);
        }
        app.shell.windows.show_welcome = app.settings.show_welcome;
        let key = StyleKey::of(&app.settings);
        appearance::apply(&cc.egui_ctx, key);
        app.shell.style_key = Some(key);
        app
    }

    /// File name shown in titles and diagnostics.
    pub(in crate::app) fn display_name(&self) -> String {
        match (&self.doc.path, &self.shell.example_name) {
            (None, Some(example)) => example.clone(),
            _ => self.doc.file_name(),
        }
    }

    /// Name plus a `•` when there are unsaved changes.
    fn display_title(&self) -> String {
        match (&self.doc.path, &self.shell.example_name) {
            (None, Some(example)) if self.doc.dirty => format!("{example} •"),
            (None, Some(example)) => example.clone(),
            _ => self.doc.title(),
        }
    }

    /// Show a status note (through the notifier).
    pub(in crate::app) fn note(&mut self, ctx: &egui::Context, kind: NoteKind, text: impl Into<String>) {
        let now = ctx.input(|i| i.time);
        self.shell.notifier.note(now, kind, &text.into());
    }

    /// 1-based line and column of the editor's text cursor, once known.
    pub(in crate::app) fn editor_cursor(&self) -> Option<(u32, u32)> {
        let (line, col) = self.panels.editor.cursor_line_col()?;
        let clamp = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Some((clamp(line), clamp(col)))
    }

    /// Forward an Edit-menu command to the editor. The editor carries it out
    /// the next time it is drawn, so bring its tab to the front.
    fn editor_command(&mut self, cmd: EditorCommand) {
        self.workbench.focus(Tab::Editor);
        self.panels.editor.request(cmd.request());
    }

    /// Bring the Console to the front and put the keyboard focus in its input line.
    pub(in crate::app) fn focus_console_input(&mut self, ctx: &egui::Context) {
        self.workbench.focus(Tab::Console);
        ctx.memory_mut(|m| m.request_focus(console::ConsolePanel::input_id()));
    }

    fn handle_action(&mut self, ctx: &egui::Context, frame: &eframe::Frame, action: Action) {
        match action {
            Action::NewFile => self.request_file_op(ctx, frame, PendingOp::New),
            Action::OpenFile => self.request_file_op(ctx, frame, PendingOp::Open),
            Action::OpenPath(path) => self.request_file_op(ctx, frame, PendingOp::OpenPath(path)),
            Action::OpenExample(i) => self.request_file_op(ctx, frame, PendingOp::OpenExample(i)),
            Action::Save => {
                self.save(ctx, frame);
            }
            Action::SaveAs => {
                self.save_as(ctx, frame);
            }
            Action::Assemble => {
                self.assemble(ctx, true);
            }
            Action::Run => self.start_run(ctx, None),
            Action::Pause => self.pause(ctx),
            Action::Step => self.step(ctx),
            Action::StepOver => self.goal_step(ctx, StepKind::Over),
            Action::StepOut => self.goal_step(ctx, StepKind::Out),
            Action::StepBack => self.step_back(ctx),
            Action::Reset => self.reset(ctx),
            Action::RunTo(addr) => self.start_run(ctx, Some(addr)),
            Action::ToggleBreakpoint(addr) => self.toggle_breakpoint(ctx, addr),
            Action::ToggleBreakpointAtLine(loc) => self.toggle_breakpoint_at_line(ctx, loc),
            Action::ClearBreakpoints => self.clear_breakpoints(ctx),
            Action::ShowBreakpoints => self.shell.windows.breakpoints.open = true,
            Action::ShowStatistics => self.shell.windows.statistics.open = true,
            Action::SubmitInput(text) => self.submit_input(ctx, &text),
            Action::Focus(tab) => self.workbench.focus(tab),
            Action::GotoSource(loc) => self.goto_source(ctx, loc),
            Action::ShowInMemory(addr) => {
                self.workbench.focus(Tab::Memory);
                self.nav.memory_addr = Some(addr);
            }
            Action::ShowInText(addr) => {
                self.workbench.focus(Tab::TextSegment);
                self.nav.text_addr = Some(addr);
            }
            Action::ShowReference(target) => {
                self.workbench.focus(Tab::Reference);
                self.nav.reference = Some(target);
            }
            Action::SwitchStage(stage) => self.workbench.switch(stage),
            Action::RunAgain => self.run_again(ctx),
            Action::JumpToLatest => self.jump_to_latest(ctx),
            Action::RewindTo(step) => self.rewind_to(ctx, step),
            Action::FocusConsoleInput => self.focus_console_input(ctx),
            Action::PopOut(tab) => self.workbench.pop_out(tab, ctx.content_rect()),
            Action::ShowInPipeline(addr) => {
                self.workbench.focus(Tab::Pipeline);
                self.nav.pipeline_select = Some(addr);
            }
            Action::ShowInStack(addr) => {
                self.workbench.focus(Tab::Stack);
                self.nav.stack_addr = Some(addr);
            }
            Action::SetBreakpointEnabled(addr, on) => self.set_breakpoint_enabled(ctx, addr, on),
            Action::OpenSettingsAt(focus) => self.shell.windows.settings_ui.open(None, Some(focus)),
            Action::Note(kind, text) => self.note(ctx, kind, text),
            Action::LocateInclude(loc) => self.locate_include(ctx, loc),
            Action::OpenExportSheet(kind) => self.shell.windows.export_sheet.open(kind),
            Action::OpenReferenceWindow(target) => self.shell.windows.reference_window.open(target),
        }
    }

    /// Show a source line: in the editor for the main file, in the read-only
    /// "Included file" window for an `.include`d one (the program stays loaded).
    fn goto_source(&mut self, ctx: &egui::Context, loc: SourceLoc) {
        if loc.file == 0 {
            self.workbench.focus(Tab::Editor);
            self.nav.editor_line = Some(loc);
            return;
        }
        let known = self.shell.source_files.get(loc.file as usize).is_some_and(|f| f.path.is_some());
        if known {
            self.shell.windows.include_viewer.open_at(loc);
            return;
        }
        let name = self
            .machine
            .program
            .as_ref()
            .and_then(|p| p.files.get(loc.file as usize))
            .map(|f| f.name.clone())
            .or_else(|| self.shell.file_names.get(loc.file as usize).cloned())
            .unwrap_or_else(|| "an included file".to_string());
        self.note(ctx, NoteKind::Info, format!("That is line {} of {name} (an .include'd file).", loc.line));
    }

    fn handle_command(&mut self, ctx: &egui::Context, frame: &eframe::Frame, cmd: Command) {
        match cmd {
            Command::Act(action) => self.handle_action(ctx, frame, action),
            Command::Exit => self.request_file_op(ctx, frame, PendingOp::Exit),
            Command::Export(kind) => self.shell.windows.export_sheet.open(Some(kind)),
            Command::ResetLayout => {
                self.workbench.reset(None);
                self.note(ctx, NoteKind::Info, "Layout reset");
            }
            Command::ToggleTab(tab) => self.workbench.toggle_tab(tab),
            Command::ToggleGroup(group) => self.workbench.toggle_group(group),
            Command::OpenWindow(window) => match window {
                ShellWindow::Settings(page) => self.shell.windows.settings_ui.open(page, None),
                ShellWindow::About => self.shell.windows.show_about = true,
                ShellWindow::Shortcuts => self.shell.windows.show_shortcuts = true,
                ShellWindow::Welcome => self.shell.windows.show_welcome = true,
                ShellWindow::Breakpoints => self.shell.windows.breakpoints.open = true,
                ShellWindow::Statistics => self.shell.windows.statistics.open = true,
                ShellWindow::Reference(target) => self.shell.windows.reference_window.open(target),
            },
            Command::Editor(cmd) => self.editor_command(cmd),
            Command::ToggleBreakpointHere => self.toggle_breakpoint_here(ctx),
            Command::RunToCursor => self.run_to_cursor(ctx),
            Command::SetTheme(theme) => self.settings.set_theme_choice(theme),
            Command::FontSize(change) => match change {
                FontChange::Larger => appearance::bump_font_sizes(&mut self.settings, 1.0),
                FontChange::Smaller => appearance::bump_font_sizes(&mut self.settings, -1.0),
                FontChange::Reset => appearance::reset_font_sizes(&mut self.settings),
            },
            Command::ClearRecent => self.settings.recent_files.clear(),
            Command::SetSpeed(speed) => {
                self.settings.run_speed = speed;
                self.note(ctx, NoteKind::Info, format!("Run speed: {}", speed_label(speed)));
            }
            Command::Toggle(toggle) => {
                let s = &mut self.settings;
                let flag = match toggle {
                    SettingToggle::DelaySlots => &mut s.machine.delay_slots,
                    SettingToggle::Pseudo => &mut s.allow_pseudo,
                    SettingToggle::StartAtMain => &mut s.machine.start_at_main,
                    SettingToggle::AutoAssemble => &mut s.auto_assemble,
                    SettingToggle::SelfModifying => &mut s.machine.self_modifying_code,
                    SettingToggle::RegNames => &mut s.reg_names,
                    SettingToggle::HighlightChanges => &mut s.highlight_changes,
                };
                *flag = !*flag;
            }
        }
    }

    /// Process everything queued during this frame.
    fn process(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        // Handling one item can queue more (e.g. a welcome choice); a few rounds suffice.
        for _ in 0..4 {
            let actions = std::mem::take(&mut self.actions);
            let commands = std::mem::take(&mut self.shell.commands);
            if actions.is_empty() && commands.is_empty() {
                return;
            }
            for action in actions {
                self.handle_action(ctx, frame, action);
            }
            for cmd in commands {
                self.handle_command(ctx, frame, cmd);
            }
            ctx.request_repaint();
        }
    }

    /// React to settings changed this frame (by the settings window, menus or panels).
    fn apply_settings_changes(&mut self, ctx: &egui::Context, before: &Settings) {
        let s = &self.settings;
        if s.machine == before.machine && s.allow_pseudo == before.allow_pseudo {
            return;
        }
        if s.machine != before.machine {
            let mut config = s.machine.clone();
            config.working_dir = self.doc.dir();
            self.machine.set_config(config);
        }
        let mut changes = Vec::new();
        if s.machine.delay_slots != before.machine.delay_slots {
            changes.push(if s.machine.delay_slots { "Delay slots turned on" } else { "Delay slots turned off" });
        }
        if s.allow_pseudo != before.allow_pseudo {
            changes.push(if s.allow_pseudo { "Pseudo-instructions allowed" } else { "Pseudo-instructions disabled" });
        }
        if s.machine.start_at_main != before.machine.start_at_main {
            changes.push(if s.machine.start_at_main { "Start at main turned on" } else { "Start at main turned off" });
        }
        if changes.is_empty() || self.machine.program.is_none() {
            return;
        }
        let what = changes.join("; ");
        self.on_timeline_reset();
        if self.assemble(ctx, false) {
            self.log.push(LogKind::Info, format!("{what}: the program was reassembled and reset."));
        } else {
            self.log.push(LogKind::Info, format!("{what}: reassembling found errors (see above)."));
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.modal_open() {
            return;
        }
        for key in ctx.input_mut(shortcuts::consume) {
            let cmd = match key {
                ShellKey::Assemble => Command::Act(Action::Assemble),
                ShellKey::Run => Command::Act(Action::Run),
                ShellKey::Pause => Command::Act(Action::Pause),
                ShellKey::Step => Command::Act(Action::Step),
                ShellKey::StepOver => Command::Act(Action::StepOver),
                ShellKey::StepOut => Command::Act(Action::StepOut),
                ShellKey::StepBack => Command::Act(Action::StepBack),
                ShellKey::ToggleBreakpoint => Command::ToggleBreakpointHere,
                ShellKey::Reset => Command::Act(Action::Reset),
                ShellKey::New => Command::Act(Action::NewFile),
                ShellKey::Open => Command::Act(Action::OpenFile),
                ShellKey::Save => Command::Act(Action::Save),
                ShellKey::SaveAs => Command::Act(Action::SaveAs),
            };
            self.shell.commands.push(cmd);
        }
    }

    fn apply_style(&mut self, ctx: &egui::Context) {
        let key = StyleKey::of(&self.settings);
        if self.shell.style_key != Some(key) {
            appearance::apply(ctx, key);
            self.shell.style_key = Some(key);
            ctx.request_repaint();
        }
    }

    /// The state of the last assembly, from today's document fields.
    fn asm_state(&self) -> AsmState {
        let doc = &self.doc;
        let errors = doc.diagnostics.iter().filter(|d| d.is_error()).count();
        let warnings = doc.diagnostics.len() - errors;
        match doc.assembled_revision {
            Some(_) if doc.needs_assemble() => AsmState::Stale { edits: doc.stale_hunks().len() },
            Some(_) => AsmState::Ok { warnings },
            None if errors > 0 => AsmState::Failed {
                errors,
                warnings,
                missing_include: doc.diagnostics.iter().any(|d| d.message.starts_with("cannot read included file")),
            },
            None => AsmState::NotAssembled,
        }
    }

    fn ui_state(&self, ctx: &egui::Context, now: Instant) -> UiState {
        let m = &self.machine;
        let status = StatusKind::classify(
            &m.status,
            self.run.running,
            self.shell.runner.is_sleeping(now),
            self.shell.runner.paused_at_breakpoint,
            m.cpu.pc,
            m.stats.instructions,
        );
        UiState {
            running: self.run.running,
            loaded: m.status != Status::Idle,
            halted: m.is_halted(),
            waiting: m.pending_request().is_some(),
            can_undo: m.can_step_back(),
            history_enabled: m.history.limit() > 0,
            has_source: !self.doc.text.trim().is_empty(),
            auto_assemble: self.settings.auto_assemble,
            breakpoints: m.breakpoints.len(),
            delay_slots: self.settings.machine.delay_slots,
            speed: self.settings.run_speed,
            status,
            cursor_known: self.editor_cursor().is_some(),
            stage: self.workbench.stage,
            doc_empty: self.doc.text.trim().is_empty(),
            edit_can_undo: self.panels.editor.can_undo(ctx),
            edit_can_redo: self.panels.editor.can_redo(ctx),
            edit_has_selection: self.panels.editor.has_selection(ctx),
            asm: self.asm_state(),
            history_len: m.history.len(),
            history_limit: m.history.limit(),
        }
    }

    fn status_info(&mut self, ctx: &egui::Context, state: &UiState) -> StatusBarInfo {
        let loaded = self.machine.status != Status::Idle;
        let now = ctx.input(|i| i.time);
        StatusBarInfo {
            kind: Some(state.status),
            pc: loaded.then_some(self.machine.cpu.pc),
            instruction: status_bar::pc_instruction(&self.machine, self.settings.reg_names),
            executed: self.machine.stats.instructions,
            history: self.machine.history.len(),
            history_limit: self.machine.history.limit(),
            file_title: self.display_title(),
            cursor: self.editor_cursor(),
            note: self.shell.notifier.status_note(now),
        }
    }

    /// What the header and status models read (C13), with the document
    /// values precomputed so header and status code never call `Document` methods.
    ///
    /// `pub` (not `pub(in crate::app)`): nothing calls it until SHELL draws the
    /// header and status bar, and rule 10 forbids dead-code allows.
    pub fn stage_inputs(&self, now: SystemTime) -> StageInputs<'_> {
        let problems = self.doc.problems();
        StageInputs {
            doc: &self.doc,
            settings: &self.settings,
            machine: &self.machine,
            ui: &self.shell.frame_ui,
            run_view: &self.run_view,
            breakpoints: &self.shell.breakpoints,
            note: self.shell.frame_note.as_ref(),
            editor_hint: self.panels.editor.status_hint(),
            pending_prompt: self.shell.windows.pending.as_ref().map(|op| op.verb().to_string()),
            file_label: self.display_name(),
            now,
            unsaved_edits: self.doc.unsaved_edits(),
            dirty_since: self.doc.dirty_since(),
            stale_edits: self.doc.needs_assemble().then(|| self.doc.stale_hunks().len()),
            problem_counts: (problems.errors, problems.warnings),
            kept_build_at: self.doc.kept_build_at,
        }
    }

    /// Stage and tab routing after an assembly (SS §5.7). `assemble()` itself
    /// never focuses a tab. Stub → SHELL: today's focus (the Text Segment
    /// after an explicit success when the setting asks for it, Messages after
    /// a failure).
    pub(in crate::app) fn after_assemble(&mut self, ctx: &egui::Context, outcome: AssembleOutcome) {
        // stub → SHELL
        let _ = ctx;
        if outcome.ok {
            if outcome.explicit && self.settings.show_text_after_assemble {
                self.workbench.focus(Tab::TextSegment);
            }
        } else {
            self.workbench.focus(Tab::Messages);
        }
    }

    /// Every stage, tab and notice reaction to a stop or an input wait (SS
    /// §5.7, D66); `app/run.rs` never focuses a tab. Stub → SHELL: today's
    /// focus (the Text Segment on a breakpoint, Messages on a runtime error,
    /// the console input on a wait).
    pub(in crate::app) fn after_stop(&mut self, ctx: &egui::Context, ev: StopEvent) {
        // stub → SHELL
        match ev {
            StopEvent::Breakpoint { .. } => self.workbench.focus(Tab::TextSegment),
            StopEvent::RuntimeError => self.workbench.focus(Tab::Messages),
            StopEvent::InputWait => self.focus_console_input(ctx),
            StopEvent::Halted => {}
        }
    }

    fn show_dock(&mut self, ui: &mut egui::Ui) {
        self.shell.workspace = ui.available_rect_before_wrap();
        let mut cx = PanelCtx {
            machine: &mut self.machine,
            doc: &mut self.doc,
            settings: &mut self.settings,
            log: &mut self.log,
            run: &self.run,
            nav: &mut self.nav,
            actions: &mut self.actions,
            stage: self.workbench.stage,
            mode: self.workbench.mode,
            ui: &self.shell.frame_ui,
            run_view: &self.run_view,
            breakpoints: &self.shell.breakpoints,
            chrome: &mut self.shell.chrome,
        };
        self.workbench.show(ui, &mut self.panels, &mut cx);
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = window_title(&self.display_title());
        if title != self.shell.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.shell.title = title;
        }
    }

    fn schedule_repaint(&self, ctx: &egui::Context, now: Instant) {
        if self.run.running && self.machine.pending_request().is_none() {
            ctx.request_repaint_after(self.shell.runner.repaint_after(now, self.settings.run_speed));
        }
        let time = ctx.input(|i| i.time);
        if let Some(deadline) = self.shell.notifier.next_deadline(time) {
            ctx.request_repaint_after_secs((deadline - time) as f32);
        }
    }
}

impl eframe::App for MipsApp {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = Instant::now();
        self.apply_style(&ctx);
        let settings_before = self.settings.clone();

        self.handle_close_request(&ctx);
        self.handle_dropped_files(&ctx);
        self.handle_shortcuts(&ctx);

        // Execute first so every panel draws this frame's state.
        self.tick_run_loop(&ctx, now);
        self.drain_events(&ctx);
        self.track_waiting(&ctx);
        self.update_run_view(now);
        self.tick_live_check(&ctx);

        let time = ctx.input(|i| i.time);
        self.shell.notifier.tick(time, None);
        let state = self.ui_state(&ctx, now);
        self.shell.frame_ui = state.clone();
        self.shell.frame_note = self.shell.notifier.status_note(time);
        let menu = MenuCtx {
            state: &state,
            settings: &self.settings,
            workbench: &self.workbench,
            breakpoints: self.shell.breakpoints.total(),
        };
        let commands = &mut self.shell.commands;
        egui::Panel::top("mips-menu-bar").show(ui, |ui| menus::menu_bar(ui, &menu, commands));
        egui::Panel::top("mips-toolbar").show(ui, |ui| toolbar::toolbar(ui, &state, commands));
        let info = self.status_info(&ctx, &state);
        if egui::Panel::bottom("mips-status-bar").show(ui, |ui| status_bar::show_legacy(ui, &info)).inner {
            self.actions.push(Action::ShowStatistics);
        }
        self.show_dock(ui);
        if std::mem::take(&mut self.shell.chrome.state_edited) {
            self.on_state_edited();
        }
        self.show_windows(&ctx, frame);
        self.paint_drop_hint(&ctx);

        self.process(&ctx, frame);
        self.apply_settings_changes(&ctx, &settings_before);
        self.sync_breakpoint_lines();
        self.watch_includes(&ctx);
        self.update_title(&ctx);
        self.schedule_repaint(&ctx, now);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        self.remember_breakpoints();
        let mut session = Session::capture(
            &self.doc,
            self.shell.example_name.as_deref(),
            self.shell.line_ending,
            self.shell.discard_draft,
        );
        self.breakpoints_into_session(&mut session);
        persist::save(storage, &self.settings, &session, &self.shell.bp_store);
        persist::save_workbench(storage, &self.workbench);
    }
}
