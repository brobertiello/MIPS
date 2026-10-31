//! Application shell: the workbench frame (header, status bar, history bar,
//! the stage's dock, windows and toasts), stage routing, the run loop,
//! assembling, file handling, dialogs and persistence.
//!
//! Each frame the shell (SS §4.4)
//! 1. applies the theme/fonts and tracks keyboard navigation, handles
//!    window-close and dropped files and consumes its keyboard shortcuts;
//! 2. advances the run loop (so every surface draws the newest state), drains
//!    machine events into the message log and updates the run view;
//! 3. draws the header, the status bar, the Run stage's history bar and the
//!    stage's dock (one `Workbench::show`), then the windows, the toasts,
//!    Phosphor's scanlines and the drop hint;
//! 4. processes the [`Action`]s and [`Command`]s queued while drawing,
//!    routing them by stage (SS §5.7);
//! 5. applies changed settings, updates the window title and schedules the
//!    next repaint.
//!
//! This file holds [`MipsApp`], the shell state, the frame loop and the
//! action / command dispatch with its stage routing. The rest of the shell is
//! split by concern into child modules, each extending `impl MipsApp` with
//! `pub(in crate::app)` methods: [`run`] (run handling), [`assemble`],
//! [`files`], [`breakpoints`], [`export`] and [`windows`] (every window's
//! state and drawing). The methods that cross those files are the app hooks
//! of PLAN §3 C21.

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
use crate::build_report::Outcome;
use crate::commands::{AsmState, Command, EditorCommand, FontChange, SettingToggle, ShellWindow, UiState};
use crate::dialogs::PendingOp;
use crate::document::Document;
use crate::examples::{EXAMPLES, default_program};
use crate::files::LineEnding;
use crate::header::{self, HeaderAnchors, HeaderCtx, StageInputs};
use crate::history_bar::{self, HistoryBarCtx};
use crate::menus::MenuCtx;
use crate::notify::{self as notices, NoticeAction, NoticeBuilder, NoticeKind, Notifier, SEE_MESSAGES, UndoToken};
use crate::panels::log::LogSource;
use crate::panels::{Action, Chrome, LogEntry, LogKind, MessageLog, Nav, PanelCtx, Panels, RunInfo, Tab, console};
use crate::persist::{self, KEY_BREAKPOINTS, KEY_SESSION, LayoutNote, Session};
use crate::reports;
use crate::run_controls::run_controls;
use crate::run_loop::{RunLoop, StepKind, speed_label};
use crate::run_state::{LastStop, RunView, SnapshotKey};
use crate::settings::Settings;
use crate::shortcuts::{self, ShellKey};
use crate::status_bar::{self, Note, NoteKind, StatusClick, StatusKind};
use crate::theme::palette_ctx;
use crate::toasts::{self, ToastAnchor};
use crate::wb;
use crate::workbench::{LayoutMode, Stage, Workbench};
use crate::{assemble_stage, write_stage};
use eframe::egui;
use mips_core::program::SourceFile;
use mips_core::{Machine, SourceLoc, Status};
use std::time::{Instant, SystemTime};

/// Window title suffix.
const APP_TITLE: &str = "MIPS Assembly Simulator";

/// The layer over everything (the drop hint, then Phosphor's scanlines):
/// `Order::Debug`, above the modals at `Order::Tooltip` and their tooltips.
pub fn overlay_layer() -> egui::LayerId {
    egui::LayerId::new(egui::Order::Debug, egui::Id::new("mips-overlay"))
}

/// The layer `wb::canvas::scanlines` paints on.
const KIT_SCANLINE_LAYER: &str = "wb-scanlines";

/// Phosphor's scanlines over every layer (R74): the kit paints them on the
/// foreground layer, which the modals (`Order::Tooltip`) and their tooltips
/// cover, so the shell moves that mesh onto [`overlay_layer`], which egui
/// paints last. Nothing in the other themes.
pub fn paint_scanlines(ctx: &egui::Context) {
    wb::canvas::scanlines(ctx, ctx.content_rect());
    let kit = egui::LayerId::new(egui::Order::Foreground, egui::Id::new(KIT_SCANLINE_LAYER));
    ctx.graphics_mut(|g| {
        let Some(list) = g.get_mut(kit) else { return };
        let shapes: Vec<egui::epaint::ClippedShape> = list.all_entries().cloned().collect();
        for i in 0..shapes.len() {
            list.reset_shape(egui::layers::ShapeIdx(i));
        }
        let top = g.entry(overlay_layer());
        for shape in shapes {
            top.add(shape.clip_rect, shape.shape);
        }
    });
}

/// How far the toast stack sits above the bottom chrome (design px, scaled;
/// SS §9.3, WN §4.2): 12 over the Run stage's history bar, 16 over the
/// status bar in Write and Assemble.
const TOAST_LIFT_RUN: f32 = 12.0;
const TOAST_LIFT: f32 = 16.0;

/// The one-time note after an old single-dock layout was reset (SS §5.8 rule 3, PLAN §9.1 R8).
pub const LEGACY_LAYOUT_NOTE: &str =
    "Panel layout reset for the new Write · Assemble · Run workbench. View ▸ Reset layout restores it any time.";

/// `"<file> - MIPS Assembly Simulator"`.
pub fn window_title(doc_title: &str) -> String {
    format!("{doc_title} - {APP_TITLE}")
}

/// The commands that execute the program: given in Write or Assemble, they
/// show the Run stage once they did something (SS §5.7).
fn is_run_command(action: &Action) -> bool {
    matches!(
        action,
        Action::Run
            | Action::RunTo(_)
            | Action::Step
            | Action::StepOver
            | Action::StepOut
            | Action::StepBack
            | Action::Reset
            | Action::RunAgain
    )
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
    /// Status notes and toasts.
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
    /// The header's button rects this frame (windows anchor under them).
    pub anchors: HeaderAnchors,
    /// The header's logo (the app menu button) this frame.
    pub logo: egui::Rect,
    /// The workspace rect of the last frame (between the header and the bottom chrome).
    pub workspace: egui::Rect,
    /// Debugger edits so far (`chrome.state_edited`), for `snapshot_gen`.
    pub state_edits: u64,
    /// Loads and resets so far, for `snapshot_gen`.
    pub loads: u64,
    /// The observable state `snapshot_gen` last changed for.
    pub snapshot_key: Option<SnapshotKey>,
    /// While a run command given in Write or Assemble executes: `Some(true)`
    /// until an automatic assembly fails. Its stops count as stops in Run,
    /// because the command shows the Run stage (SS §5.7).
    pub run_command: Option<bool>,
    /// The settings as last applied (`apply_settings_changes`): taken at the
    /// start of each frame, and again whenever changes are applied mid-frame.
    pub settings_seen: Settings,
    /// The sticky "Assembly failed" card, dismissed when a later assembly
    /// succeeds or another document becomes current (R44).
    pub asm_failed_notice: Option<u64>,
    /// Why a settings change last reassembled the program, for the Settings
    /// window's notice while it stays open (`LoadedState`, R70).
    pub last_reassemble_reason: Option<String>,
    /// The stuck-handler diagnostic was logged for the current exception streak.
    pub stuck_reported: bool,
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
            logo: egui::Rect::NOTHING,
            workspace: egui::Rect::NOTHING,
            state_edits: 0,
            loads: 0,
            snapshot_key: None,
            run_command: None,
            settings_seen: Settings::default(),
            asm_failed_notice: None,
            last_reassemble_reason: None,
            stuck_reported: false,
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
            match note {
                LayoutNote::StageReset(stage) => app
                    .log
                    .push(LogKind::Info, format!("The {} layout could not be read and was reset.", stage.label())),
                LayoutNote::LegacyReset => {
                    app.log.push(LogKind::Info, LEGACY_LAYOUT_NOTE);
                    // Shown once at startup (SS §5.8 rule 3); like the restore
                    // cards, it waits while Welcome covers it.
                    app.shell.notifier.push(0.0, NoticeBuilder::new(NoticeKind::Info, LEGACY_LAYOUT_NOTE).toast());
                }
            }
        }
        app.shell.windows.show_welcome = app.settings.show_welcome;
        let key = StyleKey::of(&app.settings);
        appearance::apply(&cc.egui_ctx, key);
        app.shell.style_key = Some(key);
        app.shell.settings_seen = app.settings.clone();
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

    /// Show a status note (through the notifier, which applies the toast policy).
    pub(in crate::app) fn note(&mut self, ctx: &egui::Context, kind: NoteKind, text: impl Into<String>) {
        let now = ctx.input(|i| i.time);
        self.shell.notifier.note(now, kind, &text.into());
    }

    /// Show a notice built in full (a toast with an action, an Undo, …); returns its id.
    pub(in crate::app) fn notify(&mut self, ctx: &egui::Context, notice: NoticeBuilder) -> u64 {
        let now = ctx.input(|i| i.time);
        self.shell.notifier.push(now, notice)
    }

    /// Log a message from `source` at `loc` (RB §10.1): a location in an
    /// `.include`d file carries that file's display path. Returns the
    /// entry's index (for `MessageLog::reveal`).
    pub(in crate::app) fn log_at(
        &mut self,
        source: LogSource,
        kind: LogKind,
        text: impl Into<String>,
        loc: Option<SourceLoc>,
    ) -> usize {
        let mut entry = LogEntry::new(kind, text, loc).from_source(source);
        if let Some(path) = loc.filter(|l| l.file != 0).and_then(|l| self.file_path_label(l.file)) {
            entry = entry.with_file(path);
        }
        self.log.push_entry(entry);
        self.log.entries.len() - 1
    }

    /// The display path of source file `file`: its path when known, else
    /// its name (the loaded program's files, else the last assembly's).
    pub(in crate::app) fn file_path_label(&self, file: u16) -> Option<String> {
        let i = usize::from(file);
        let program = self.machine.program.as_ref().map(|p| p.files.as_slice()).filter(|f| f.len() > i);
        let f = program.unwrap_or(&self.shell.source_files).get(i)?;
        Some(f.path.as_ref().map_or_else(|| f.name.clone(), |p| p.display().to_string()))
    }

    /// The name of source file `file` of the loaded program (or of the last assembly).
    pub(in crate::app) fn file_name_of(&self, file: u16) -> String {
        let i = usize::from(file);
        self.machine
            .program
            .as_ref()
            .and_then(|p| p.files.get(i))
            .map(|f| f.name.clone())
            .or_else(|| self.shell.file_names.get(i).cloned())
            .unwrap_or_else(|| if file == 0 { self.display_name() } else { "an included file".to_string() })
    }

    /// 1-based line and column of the editor's text cursor, once known.
    pub(in crate::app) fn editor_cursor(&self) -> Option<(u32, u32)> {
        let (line, col) = self.panels.editor.cursor_line_col()?;
        let clamp = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
        Some((clamp(line), clamp(col)))
    }

    /// Forward an Edit command to the editor (D58, D62). The editor carries it
    /// out the next time it is drawn, so show Write with the editor in front.
    fn editor_command(&mut self, cmd: EditorCommand) {
        self.workbench.focus(Tab::Editor);
        self.panels.editor.request(cmd.request());
    }

    /// Bring the Console to the front and put the keyboard focus in its input line.
    pub(in crate::app) fn focus_console_input(&mut self, ctx: &egui::Context) {
        self.workbench.focus(Tab::Console);
        ctx.memory_mut(|m| m.request_focus(console::ConsolePanel::input_id()));
    }

    /// What tells whether a run command did something: running, the step
    /// count, loads and resets, the machine status and the PC.
    fn run_signature(&self) -> (bool, u64, u64, Status, u32) {
        let m = &self.machine;
        (self.run.running, m.stats.instructions, self.shell.loads, m.status.clone(), m.cpu.pc)
    }

    /// Handle one action with the stage routing of SS §5.7: a run command
    /// given in Write or Assemble shows Run once it did something (after a
    /// successful automatic assembly), and entering Assemble assembles a stale
    /// or missing build (D14).
    fn handle_action(&mut self, ctx: &egui::Context, frame: &eframe::Frame, action: Action) {
        let from = self.workbench.stage;
        if from != Stage::Run && is_run_command(&action) {
            let before = self.run_signature();
            let outer = self.shell.run_command.replace(true);
            self.dispatch_action(ctx, frame, action);
            let go = std::mem::replace(&mut self.shell.run_command, outer) == Some(true);
            if go && self.machine.status != Status::Idle && self.run_signature() != before {
                self.workbench.switch(Stage::Run);
            }
            return;
        }
        let navigation = matches!(action, Action::SwitchStage(_) | Action::Focus(_));
        self.dispatch_action(ctx, frame, action);
        if navigation && from != Stage::Assemble && self.workbench.stage == Stage::Assemble {
            self.assemble_on_entry(ctx);
        }
    }

    fn dispatch_action(&mut self, ctx: &egui::Context, frame: &eframe::Frame, action: Action) {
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
            // F5 on a finished program runs it again (D4).
            Action::Run if self.machine.is_halted() && !self.run.running => self.run_again(ctx),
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
            // Write → Assemble's Listing; Assemble → the Listing; Run → the Code view in place.
            Action::ShowInText(addr) => {
                self.workbench.focus(Tab::TextSegment);
                self.nav.text_addr = Some(addr);
            }
            // D10: the Write dock's Reference card in Write, the Reference window elsewhere.
            Action::ShowReference(target) => {
                if self.workbench.stage == Stage::Write {
                    self.workbench.focus(Tab::Reference);
                    self.nav.reference = Some(target);
                } else {
                    self.shell.windows.reference_window.open(Some(target));
                }
            }
            Action::SwitchStage(stage) => self.workbench.switch(stage),
            Action::RunAgain => self.run_again(ctx),
            Action::JumpToLatest => self.jump_to_latest(ctx),
            Action::RewindTo(step) => self.rewind_to(ctx, step),
            Action::FocusConsoleInput => self.focus_console_input(ctx),
            Action::PopOut(tab) => {
                let body = if self.shell.workspace.is_positive() { self.shell.workspace } else { ctx.content_rect() };
                self.workbench.pop_out(tab, body);
            }
            Action::ShowInPipeline(addr) => {
                self.workbench.focus(Tab::Pipeline);
                self.nav.pipeline_select = Some(addr);
            }
            Action::ShowInStack(addr) => {
                self.workbench.focus(Tab::Stack);
                self.nav.stack_addr = Some(addr);
            }
            Action::SetBreakpointEnabled(addr, on) => self.set_breakpoint_enabled(ctx, addr, on),
            Action::OpenSettingsAt(focus) => self.shell.windows.settings_ui.open(Some(focus.page()), Some(focus)),
            Action::Note(kind, text) => self.note(ctx, kind, text),
            Action::LocateInclude(loc) => self.locate_include(ctx, loc),
            Action::OpenExportSheet(kind) => self.shell.windows.export_sheet.open(kind),
            Action::OpenReferenceWindow(target) => self.shell.windows.reference_window.open(target),
        }
    }

    /// Entering the Assemble stage with a stale or missing build assembles it,
    /// routed like an explicit F3 (D14), when the source is not blank,
    /// auto-assemble is on and no program is running. Otherwise the stage
    /// shows the stale state.
    fn assemble_on_entry(&mut self, ctx: &egui::Context) {
        if !self.settings.auto_assemble || self.run.running || self.doc.text.trim().is_empty() {
            return;
        }
        self.check_includes_now();
        let current = !self.doc.includes_changed
            && self.doc.last_build.as_ref().is_some_and(|build| build.revision == self.doc.revision);
        if !current {
            self.assemble(ctx, true);
        }
    }

    /// Show a source line (SS §5.7, WA §7.1): a line of the main file in the
    /// editor (switching to Write); a line of an `.include`d file in Write in
    /// the editor's include tab (`nav.editor_line`, which the editor opens),
    /// elsewhere in the read-only "Included file" window (the program stays
    /// loaded, the stage stays).
    fn goto_source(&mut self, ctx: &egui::Context, loc: SourceLoc) {
        if loc.file == 0 || self.workbench.stage == Stage::Write {
            self.workbench.focus(Tab::Editor);
            self.nav.editor_line = Some(loc);
            return;
        }
        let known = self.shell.source_files.get(loc.file as usize).is_some_and(|f| f.path.is_some());
        if known {
            self.shell.windows.include_viewer.open_at(loc);
            return;
        }
        let name = self.file_name_of(loc.file);
        self.note(ctx, NoteKind::Info, format!("That is line {} of {name} (an .include'd file).", loc.line));
    }

    fn handle_command(&mut self, ctx: &egui::Context, frame: &eframe::Frame, cmd: Command) {
        match cmd {
            Command::Act(action) => self.handle_action(ctx, frame, action),
            Command::Exit => self.request_file_op(ctx, frame, PendingOp::Exit),
            Command::Export(kind) => self.shell.windows.export_sheet.open(Some(kind)),
            Command::ResetLayout => {
                let before = self.workbench.snapshot();
                self.workbench.reset(None);
                // An Undo card: it lives 10 s by the notifier's rule (SS §9.4).
                let undo = NoticeAction::Undo(UndoToken::Layout(Box::new(before)));
                self.notify(ctx, NoticeBuilder::new(NoticeKind::Info, "Layout reset").toast().action(undo));
            }
            Command::ToggleTab(tab) => self.workbench.toggle_tab(tab),
            // View ▸ Console / Machine dock / Registers dock show the stage they change (SS §7.2).
            Command::ToggleGroup(group) => {
                self.workbench.toggle_group(group);
                self.workbench.switch(crate::workbench::layout::group_stage(group));
            }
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

    /// A toast's action button was pressed.
    fn handle_notice_action(&mut self, ctx: &egui::Context, frame: &eframe::Frame, action: NoticeAction) {
        match action {
            // D25: in Write the editor's Messages popover, elsewhere the Messages tab.
            NoticeAction::OpenMessages if self.workbench.stage == Stage::Write => {
                self.workbench.focus(Tab::Editor);
                self.nav.open_messages_popover = true;
            }
            NoticeAction::OpenMessages => self.handle_action(ctx, frame, Action::Focus(Tab::Messages)),
            NoticeAction::Undo(token) => self.undo(ctx, token),
            NoticeAction::Dismiss => {}
            NoticeAction::Assemble => self.handle_action(ctx, frame, Action::Assemble),
            NoticeAction::ShowStage(stage) => self.handle_action(ctx, frame, Action::SwitchStage(stage)),
            NoticeAction::GoToConsole => self.handle_action(ctx, frame, Action::FocusConsoleInput),
        }
    }

    /// Put back what an Undo toast captured (SS §9.4): the layouts, the
    /// breakpoints, or the settings (applied at once).
    pub(in crate::app) fn undo(&mut self, ctx: &egui::Context, token: UndoToken) {
        match token {
            UndoToken::Layout(snapshot) => self.workbench.restore(*snapshot),
            UndoToken::Breakpoints(book) => self.restore_breakpoints(*book),
            UndoToken::Settings(settings) => {
                self.settings = *settings;
                self.apply_pending_settings(ctx);
            }
        }
    }

    /// Process everything queued during this frame.
    fn process(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        // Handling one item can queue more (e.g. a welcome choice); a few rounds suffice.
        for _ in 0..4 {
            let notices = self.shell.notifier.take_triggered();
            let actions = std::mem::take(&mut self.actions);
            let commands = std::mem::take(&mut self.shell.commands);
            if notices.is_empty() && actions.is_empty() && commands.is_empty() {
                return;
            }
            for notice in notices {
                self.handle_notice_action(ctx, frame, notice);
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

    /// Apply the settings changed since they were last applied.
    fn apply_pending_settings(&mut self, ctx: &egui::Context) {
        let before = std::mem::replace(&mut self.shell.settings_seen, self.settings.clone());
        self.apply_settings_changes(ctx, &before);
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
            let text = format!("{what}: the program was reassembled and reset.");
            self.log.push_from(LogSource::Assemble, LogKind::Info, text);
            // The Settings window says so while it stays open (R70).
            self.shell.last_reassemble_reason = Some(what);
        } else {
            let text = format!("{what}: reassembling found errors (see above).");
            self.log.push_from(LogSource::Assemble, LogKind::Info, text);
        }
    }

    /// The shell's shortcuts (SS §10), unless a modal window is open (D61).
    /// Outside Write, the editor's Ctrl+F / Ctrl+H / Ctrl+G / Ctrl+/ switch
    /// to Write and go to the editor, and F1 opens the Reference window (D62,
    /// D10); in Write the editor handles them.
    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if self.modal_open() {
            return;
        }
        for key in ctx.input_mut(shortcuts::consume) {
            let cmd = match key {
                ShellKey::Assemble => Command::Act(Action::Assemble),
                // On a finished program this runs it again (D4, `handle_action`).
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
                ShellKey::StageWrite => Command::Act(Action::SwitchStage(Stage::Write)),
                ShellKey::StageAssemble => Command::Act(Action::SwitchStage(Stage::Assemble)),
                ShellKey::StageRun => Command::Act(Action::SwitchStage(Stage::Run)),
            };
            self.shell.commands.push(cmd);
        }
        if self.workbench.stage != Stage::Write {
            for cmd in ctx.input_mut(shortcuts::consume_editor_keys) {
                self.shell.commands.push(Command::Editor(cmd));
            }
            if ctx.input_mut(|i| shortcuts::consume_exact(i, &shortcuts::REFERENCE)) {
                self.shell.commands.push(Command::OpenWindow(ShellWindow::Reference(None)));
            }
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

    /// The state of the last assembly. A failed last build is Failed even
    /// while an older build stays loaded (D18, R28).
    pub(in crate::app) fn asm_state(&self) -> AsmState {
        let doc = &self.doc;
        let missing =
            |d: &[mips_core::Diagnostic]| d.iter().any(|d| d.message.starts_with("cannot read included file"));
        if let Some(build) = doc.last_build.as_deref().filter(|b| b.outcome == Outcome::Failed) {
            let errors = build.diagnostics.iter().filter(|d| d.is_error()).count();
            let warnings = build.diagnostics.len() - errors;
            let missing_include = !build.include_failures.is_empty() || missing(&build.diagnostics);
            return AsmState::Failed { errors, warnings, missing_include };
        }
        let errors = doc.diagnostics.iter().filter(|d| d.is_error()).count();
        let warnings = doc.diagnostics.len() - errors;
        match doc.assembled_revision {
            Some(_) if doc.needs_assemble() => AsmState::Stale { edits: doc.stale_hunks().len() },
            Some(_) => AsmState::Ok { warnings },
            None if errors > 0 => AsmState::Failed { errors, warnings, missing_include: missing(&doc.diagnostics) },
            None => AsmState::NotAssembled,
        }
    }

    /// What the status bar says while the unsaved-changes prompt is open
    /// (R28): "opening {name}" for a file or an example, else the
    /// operation's verb ("creating a new file", "quitting").
    pub(in crate::app) fn pending_prompt(&self) -> Option<String> {
        let op = self.shell.windows.pending.as_ref()?;
        let name = match op {
            PendingOp::OpenPath(path) => Some(crate::files::display_name(path)),
            PendingOp::OpenExample(i) => EXAMPLES.get(*i).map(|e| e.file_name.to_string()),
            _ => None,
        };
        Some(name.map_or_else(|| op.verb().to_string(), |name| format!("opening {name}")))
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

    /// What the header and status models read (C13), with the document
    /// values precomputed so header and status code never call `Document` methods.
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
            pending_prompt: self.pending_prompt(),
            file_label: self.display_name(),
            now,
            unsaved_edits: self.doc.unsaved_edits(),
            dirty_since: self.doc.dirty_since(),
            stale_edits: self.doc.needs_assemble().then(|| self.doc.stale_hunks().len()),
            problem_counts: (problems.errors, problems.warnings),
            kept_build_at: self.doc.kept_build_at,
        }
    }

    /// Stage, tab and notice reactions after an assembly (SS §5.7, WA §6.1);
    /// `assemble()` itself never focuses a tab.
    ///
    /// * explicit success → Assemble when "show the Listing after assembling"
    ///   is on (or Assemble is shown already), with the Report in front when
    ///   there are warnings;
    /// * explicit failure → Assemble with the Report (the failure view);
    /// * automatic success → stay;
    /// * automatic failure → stay.
    ///
    /// Every failure shows the sticky Error card "Assembly failed: {n}
    /// error(s) (see Messages)" with **Open Messages**; a later success
    /// dismisses it (R44).
    pub(in crate::app) fn after_assemble(&mut self, ctx: &egui::Context, outcome: AssembleOutcome) {
        if outcome.ok {
            if let Some(id) = self.shell.asm_failed_notice.take() {
                self.shell.notifier.dismiss(id);
            }
        } else {
            if let Some(go) = &mut self.shell.run_command {
                // A run command whose automatic assembly failed stays where it was given.
                *go = false;
            }
            let s = if outcome.errors == 1 { "" } else { "s" };
            let text = format!("Assembly failed: {} error{s} {SEE_MESSAGES}", outcome.errors);
            let now = ctx.input(|i| i.time);
            let id = self.shell.notifier.note(now, NoticeKind::Error, &text);
            // One failure card: a failure with another error count replaces
            // the previous card (an equal one was restarted in place).
            if let Some(old) = self.shell.asm_failed_notice.replace(id).filter(|&old| old != id) {
                self.shell.notifier.dismiss(old);
            }
        }
        match (outcome.explicit, outcome.ok) {
            (true, true) => {
                if self.settings.show_text_after_assemble || self.workbench.stage == Stage::Assemble {
                    self.workbench.switch(Stage::Assemble);
                    if outcome.warnings > 0 {
                        self.workbench.focus(Tab::Report);
                    }
                }
            }
            (true, false) => {
                self.workbench.switch(Stage::Assemble);
                self.workbench.focus(Tab::Report);
            }
            (false, _) => {}
        }
    }

    /// Every stage, tab and notice reaction to a stop or an input wait (SS
    /// §5.7, D66, WN §4.3); `app/run.rs` never focuses a tab and gives no
    /// notice for these events.
    ///
    /// * In Run: stay; a breakpoint brings the Code view to the front, a
    ///   runtime error the Messages tab, an input wait the Console's input
    ///   (in Compact the drawer opens through `set_input_waiting`); the
    ///   notice follows the toast policy.
    /// * In Assemble: show Run, then as in Run.
    /// * In Write: never leave the editor; the notice is a card offering
    ///   **Show** (Run) or, for an input wait, **Go to console**.
    ///
    /// The stops of a run command given in Write or Assemble count as stops
    /// in Run, since that command shows Run.
    pub(in crate::app) fn after_stop(&mut self, ctx: &egui::Context, ev: StopEvent) {
        let stage = if self.shell.run_command == Some(true) { Stage::Run } else { self.workbench.stage };
        if stage == Stage::Write {
            if let Some(notice) = self.stop_notice(ev) {
                self.notify(ctx, notice);
            }
            return;
        }
        self.workbench.switch(Stage::Run);
        match ev {
            StopEvent::Breakpoint { .. } => self.workbench.focus(Tab::Code),
            StopEvent::RuntimeError => self.workbench.focus(Tab::Messages),
            StopEvent::InputWait => self.focus_console_input(ctx),
            StopEvent::Halted => {}
        }
        if let Some(notice) = self.stop_notice_in(ev, Stage::Run) {
            self.notify(ctx, notice);
        }
    }

    /// The notice for a stop while the user is in Write (SS §5.7): a card
    /// whose **Show** switches to Run; an input wait offers **Go to console**
    /// (once per wait; stepping again while it waits says it in the status bar).
    pub(in crate::app) fn stop_notice(&self, ev: StopEvent) -> Option<NoticeBuilder> {
        self.stop_notice_in(ev, Stage::Write)
    }

    /// The notice for a stop seen in `stage` (Write, or Run for Assemble and
    /// Run): the texts of WN §4.3 ("Paused at breakpoint" + "{file} line {n}
    /// · hit {k} times", "Reached the cursor line", the halt message,
    /// "Runtime error" + "(see Messages)", the input-wait note).
    pub(in crate::app) fn stop_notice_in(&self, ev: StopEvent, stage: Stage) -> Option<NoticeBuilder> {
        let notice = match ev {
            StopEvent::Breakpoint { .. } if matches!(self.run_view.last, LastStop::RunTo { .. }) => {
                NoticeBuilder::new(NoticeKind::Info, "Reached the cursor line").toast()
            }
            StopEvent::Breakpoint { addr } => {
                NoticeBuilder::new(NoticeKind::Info, "Paused at breakpoint").detail(self.breakpoint_place(addr)).toast()
            }
            StopEvent::RuntimeError => notices::classify(NoticeKind::Error, &format!("Runtime error {SEE_MESSAGES}")),
            StopEvent::Halted => {
                let (kind, text) = match &self.machine.status {
                    Status::Halted(halt) => reports::halt_message(halt),
                    _ => (LogKind::Success, "The program finished.".to_string()),
                };
                let kind = if kind == LogKind::Success { NoticeKind::Success } else { NoticeKind::Warning };
                notices::classify(kind, &text)
            }
            StopEvent::InputWait => {
                let req = self.machine.pending_request()?;
                let note = notices::classify(NoticeKind::Warning, &reports::input_wait_note(req));
                return Some(if stage == Stage::Write && !self.shell.was_waiting {
                    note.toast().action(NoticeAction::GoToConsole)
                } else {
                    note.status_only()
                });
            }
        };
        Some(if stage == Stage::Write { notice.toast().action(NoticeAction::ShowStage(Stage::Run)) } else { notice })
    }

    /// Where a breakpoint stop is, for its card: "fact.asm line 34 · hit 3 times".
    fn breakpoint_place(&self, addr: u32) -> String {
        let hits = self.shell.breakpoints.hits(addr);
        let times = if hits == 1 {
            "1 time".to_string()
        } else {
            format!("{} times", crate::run_loop::group_thousands(u64::from(hits)))
        };
        match self.machine.program.as_ref().and_then(|p| p.text_at(addr)).map(|e| e.loc) {
            Some(loc) => format!("{} line {} · hit {times}", self.file_name_of(loc.file), loc.line),
            None => format!("0x{addr:08x} · hit {times}"),
        }
    }

    /// The header, the status bar and (Run) the history bar (SS §4.1, §4.4 steps 5–7).
    fn show_chrome(&mut self, ui: &mut egui::Ui, mode: LayoutMode) {
        let ctx = ui.ctx().clone();
        let m = wb::metrics::metrics_ctx(&ctx);
        let p = palette_ctx(&ctx);
        let stage = self.workbench.stage;
        let state = &self.shell.frame_ui;
        let inputs = self.stage_inputs(SystemTime::now());
        let write = write_stage::header(&inputs);
        let assemble = assemble_stage::header(&inputs);
        let breakpoints = self.shell.breakpoints.total();
        let run = run_controls(state, &self.run_view.situation, self.settings.run_speed, breakpoints);
        let menu = MenuCtx { state, settings: &self.settings, workbench: &self.workbench, breakpoints };
        let cx = HeaderCtx {
            inputs: &inputs,
            stage,
            mode,
            // SS §6.6: Assemble and Run greyed while the document is blank, Run
            // also after a failed assembly; greyed tabs stay clickable.
            greyed: header::stage_greying(&self.doc),
            write: &write,
            assemble: &assemble,
            run: &run,
            menu: &menu,
        };
        let mut commands = Vec::new();
        let header = egui::Panel::top("wb-header")
            .exact_size(m.header_h)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(p.panel))
            .show(ui, |ui| header::show(ui, &cx, &mut commands));
        let rect = header.response.rect;
        let rule = p.header_rule;
        ui.painter().hline(rect.x_range(), rect.bottom() - rule.width / 2.0, rule);

        let line = status_bar::line_for(stage, &inputs);
        let clicked = egui::Panel::bottom("wb-status")
            .exact_size(m.status_h)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE.fill(p.status_bg))
            .show(ui, |ui| status_bar::show(ui, &line))
            .inner;

        let rewind = (stage == Stage::Run)
            .then(|| {
                let history =
                    HistoryBarCtx { machine: &self.machine, run_view: &self.run_view, settings: &self.settings };
                egui::Panel::bottom("wb-history")
                    .exact_size(m.history_h)
                    .resizable(false)
                    .show_separator_line(false)
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| history_bar::show(ui, &history))
                    .inner
            })
            .flatten();

        self.shell.anchors = header.inner.anchors;
        self.shell.logo = header.inner.logo.rect;
        self.shell.commands.extend(commands);
        match clicked {
            Some(StatusClick::Statistics) => self.actions.push(Action::ShowStatistics),
            Some(StatusClick::Machine) => self.actions.push(Action::Focus(Tab::Machine)),
            None => {}
        }
        self.actions.extend(rewind);
    }

    /// The body (SS §4.4 step 8): the canvas grid over the whole workspace,
    /// then exactly one `Workbench::show` for the stage's dock, inset by the
    /// gutter. Afterwards a debugger edit made by a panel drops the recorded
    /// future (`on_state_edited`).
    fn show_body(&mut self, ui: &mut egui::Ui, mode: LayoutMode) {
        egui::CentralPanel::no_frame().show(ui, |ui| {
            let workspace = ui.max_rect();
            self.shell.workspace = workspace;
            wb::canvas::grid(ui.painter(), workspace, &palette_ctx(ui.ctx()));
            let body = Self::dock_body(workspace, mode);
            self.workbench.prepare(body, mode);
            let mut dock_ui = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(*ui.layout()));
            let mut cx = PanelCtx {
                machine: &mut self.machine,
                doc: &mut self.doc,
                settings: &mut self.settings,
                log: &mut self.log,
                run: &self.run,
                nav: &mut self.nav,
                actions: &mut self.actions,
                stage: self.workbench.stage,
                mode,
                ui: &self.shell.frame_ui,
                run_view: &self.run_view,
                breakpoints: &self.shell.breakpoints,
                chrome: &mut self.shell.chrome,
            };
            self.workbench.show(&mut dock_ui, &mut self.panels, &mut cx);
        });
        if std::mem::take(&mut self.shell.chrome.state_edited) {
            self.on_state_edited();
        }
    }

    /// The dock's rect in the workspace: inset by the gutter at the sides
    /// (20 / 16 / 16) and by the dock gap from the header and the bottom
    /// chrome (16 / 12 / 12), as on the boards (SS §4.1, §11.1).
    pub fn dock_body(workspace: egui::Rect, mode: LayoutMode) -> egui::Rect {
        workspace.shrink2(egui::vec2(mode.gutter(), mode.gap()))
    }

    /// Where the toast stack sits (SS §9.3): over the workspace, 12 px above
    /// the history bar in Run and 16 px above the status bar elsewhere.
    pub(in crate::app) fn toast_anchor(&self, m: &wb::metrics::Metrics) -> ToastAnchor {
        let run = self.workbench.stage == Stage::Run;
        let history = if run { m.history_h } else { 0.0 };
        let lift = if run { TOAST_LIFT_RUN } else { TOAST_LIFT };
        ToastAnchor { workspace: self.shell.workspace, bottom_chrome: m.status_h + history, gap: lift * m.s }
    }

    /// The toast cards, over the workspace and above the bottom chrome (SS §9.3).
    fn show_toasts(&mut self, ctx: &egui::Context, time: f64) {
        let anchor = self.toast_anchor(&wb::metrics::metrics_ctx(ctx));
        toasts::show(ctx, &mut self.shell.notifier, anchor, time);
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
        // 1. Style and keyboard-navigation tracking.
        self.apply_style(&ctx);
        wb::focus::track(&ctx);
        self.shell.settings_seen = self.settings.clone();

        // 2. Window close, dropped files and shortcuts.
        self.handle_close_request(&ctx);
        self.handle_dropped_files(&ctx);
        self.handle_shortcuts(&ctx);

        // 3. Execute first so every surface draws this frame's state.
        self.tick_run_loop(&ctx, now);
        self.drain_events(&ctx);
        self.track_waiting(&ctx);
        self.update_run_view(now);
        self.tick_live_check(&ctx);

        // 4. This frame's state.
        let time = ctx.input(|i| i.time);
        // Cards under a modal wait for it to close (R70, R75).
        self.shell.notifier.hold_timers(self.toasts_covered());
        self.shell.notifier.tick(time, None);
        self.shell.frame_ui = self.ui_state(&ctx, now);
        self.shell.frame_note = self.shell.notifier.status_note(time);
        let mode = LayoutMode::of(ctx.content_rect().width());
        let waiting = self.machine.pending_request().is_some_and(|r| r.is_console());
        self.workbench.set_input_waiting(waiting);

        // 5–8. Header, status bar, history bar, then the stage's dock.
        self.show_chrome(ui, mode);
        self.show_body(ui, mode);

        // 9–10. Windows, toasts, the drop hint and Phosphor's scanlines (over every layer, R74).
        self.show_windows(&ctx, frame);
        self.show_toasts(&ctx, time);
        self.paint_drop_hint(&ctx);
        paint_scanlines(&ctx);

        // 11. What the frame asked for, then the frame's upkeep.
        self.process(&ctx, frame);
        self.apply_pending_settings(&ctx);
        self.sync_breakpoint_lines();
        self.watch_includes(&ctx);
        self.workbench.after_frame();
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
        if session.dirty {
            // "auto-saved draft {hh:mm}" in the editor's file tab (WA §9).
            self.doc.draft_saved_at = Some(SystemTime::now());
        }
        persist::save(storage, &self.settings, &session, &self.shell.bp_store);
        persist::save_workbench(storage, &self.workbench);
    }
}
