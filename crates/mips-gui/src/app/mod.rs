//! Application shell: menus, toolbar, status bar, dock layout, run loop,
//! assembling, file handling, dialogs and persistence.
//!
//! Each frame the shell
//! 1. applies the theme/fonts, handles window-close and dropped files and
//!    consumes its keyboard shortcuts;
//! 2. advances the run loop (so every panel draws the newest state) and
//!    drains machine events into the message log;
//! 3. draws the menu bar, toolbar, status bar, dock (all panels) and windows;
//! 4. processes the [`Action`]s and [`Command`]s queued while drawing;
//! 5. applies changed settings, updates the window title and schedules the
//!    next repaint.
//!
//! This file holds [`MipsApp`], the shell state, the frame loop and the
//! action / command dispatch. The rest of the shell is split by concern into
//! child modules, each extending `impl MipsApp` with `pub(in crate::app)`
//! methods: [`run`] (run handling), [`assemble`], [`files`], [`breakpoints`],
//! [`export`] and [`windows`] (every window's state and drawing).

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
use crate::breakpoint_list::{BreakpointStore, SavedBreakpoint};
use crate::commands::{Command, EditorCommand, FontChange, SettingToggle, ShellWindow, UiState};
use crate::dialogs::PendingOp;
use crate::docking;
use crate::document::Document;
use crate::examples::default_program;
use crate::files::LineEnding;
use crate::menus::{self, MenuCtx};
use crate::panels::{Action, LogKind, MessageLog, Nav, PanelCtx, Panels, RunInfo, Tab};
use crate::persist::{self, KEY_BREAKPOINTS, KEY_SESSION, Session};
use crate::run_loop::{RunLoop, StepKind, speed_label};
use crate::settings::Settings;
use crate::shortcuts::{self, ShellKey};
use crate::status_bar::{self, NOTE_SECONDS, Note, NoteKind, StatusBarInfo, StatusKind};
use crate::toolbar;
use crate::workbench::Viewer;
use eframe::egui;
use egui_dock::{DockArea, DockState, NodeIndex, Style};
use mips_core::program::SourceFile;
use mips_core::{Machine, SourceLoc, Status};
use std::collections::BTreeSet;
use std::time::Instant;

/// The default IDE-style layout.
pub fn default_layout() -> DockState<Tab> {
    let mut dock = DockState::new(vec![Tab::Editor, Tab::TextSegment]);
    let tree = dock.main_surface_mut();
    let [left, right] = tree.split_right(NodeIndex::root(), 0.58, vec![Tab::Registers]);
    tree.split_below(left, 0.68, vec![Tab::Console, Tab::Messages, Tab::Pipeline]);
    let [_regs, lower_right] = tree.split_below(right, 0.45, vec![Tab::Memory, Tab::Symbols]);
    tree.split_below(lower_right, 0.5, vec![Tab::Inspector, Tab::Reference, Tab::Bitmap, Tab::Keyboard]);
    dock
}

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
    pub note: Option<Note>,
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
    /// The breakpoints by source line, kept in step with `machine.breakpoints`
    /// while a program is loaded (and kept while none is, e.g. after a failed
    /// assembly), so they come back on the same lines.
    pub bp_lines: Vec<SavedBreakpoint>,
    /// `machine.breakpoints` when `bp_lines` was last brought up to date.
    pub bp_addrs: BTreeSet<u32>,
    /// Breakpoint lines remembered for other files (persisted).
    pub bp_store: BreakpointStore,
    /// Program arguments the loaded program received at its last load/reset.
    pub loaded_args: Option<Vec<String>>,
    /// `egui` time of the last check of the `.include`d files on disk.
    pub includes_checked_at: f64,
    /// The source file (index) the PC was in when execution last stopped.
    pub last_stop_file: Option<u16>,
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
            note: None,
            halt_reported: false,
            was_waiting: false,
            stale_warned: false,
            file_names: Vec::new(),
            source_files: Vec::new(),
            bp_lines: Vec::new(),
            bp_addrs: BTreeSet::new(),
            bp_store: BreakpointStore::default(),
            loaded_args: None,
            includes_checked_at: 0.0,
            last_stop_file: None,
        }
    }
}

/// The application. The fields are public so that tests and the shots
/// harness (`crate::shots`) can set up state directly.
pub struct MipsApp {
    pub machine: Machine,
    pub doc: Document,
    pub settings: Settings,
    pub log: MessageLog,
    pub run: RunInfo,
    pub nav: Nav,
    pub actions: Vec<Action>,
    pub dock: DockState<Tab>,
    pub panels: Panels,
    pub shell: Shell,
}

impl MipsApp {
    /// Create the app, restoring settings, layout and the last document from storage.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let storage = cc.storage;
        let settings = persist::load_settings(storage);
        let dock = persist::load_dock(storage).unwrap_or_else(default_layout);
        let session: Option<Session> = persist::load(storage, KEY_SESSION);
        let bp_store: BreakpointStore = persist::load(storage, KEY_BREAKPOINTS).unwrap_or_default();
        let mut app = Self {
            machine: Machine::new(settings.machine.clone()),
            doc: Document::new(default_program().to_string(), None),
            settings,
            log: MessageLog::default(),
            run: RunInfo::default(),
            nav: Nav::default(),
            actions: Vec::new(),
            dock,
            panels: Panels::new(),
            shell: Shell::new(),
        };
        app.shell.bp_store = bp_store;
        app.restore_session(session);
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

    pub(in crate::app) fn note(&mut self, ctx: &egui::Context, kind: NoteKind, text: impl Into<String>) {
        let until = ctx.input(|i| i.time) + NOTE_SECONDS;
        self.shell.note = Some(Note { text: text.into(), kind, until });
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
        docking::focus(&mut self.dock, Tab::Editor);
        self.panels.editor.request(cmd.request());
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
            Action::ShowBreakpoints => self.shell.windows.show_breakpoints = true,
            Action::ShowStatistics => self.shell.windows.show_statistics = true,
            Action::SubmitInput(text) => self.submit_input(ctx, &text),
            Action::Focus(tab) => docking::focus(&mut self.dock, tab),
            Action::GotoSource(loc) => self.goto_source(ctx, loc),
            Action::ShowInMemory(addr) => {
                docking::focus(&mut self.dock, Tab::Memory);
                self.nav.memory_addr = Some(addr);
            }
            Action::ShowInText(addr) => {
                docking::focus(&mut self.dock, Tab::TextSegment);
                self.nav.text_addr = Some(addr);
            }
            Action::ShowReference(target) => {
                docking::focus(&mut self.dock, Tab::Reference);
                self.nav.reference = Some(target);
            }
        }
    }

    /// Show a source line: in the editor for the main file, in the read-only
    /// "Included file" window for an `.include`d one (the program stays loaded).
    fn goto_source(&mut self, ctx: &egui::Context, loc: SourceLoc) {
        if loc.file == 0 {
            docking::focus(&mut self.dock, Tab::Editor);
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
            Command::Export(kind) => self.export(ctx, frame, kind),
            Command::ResetLayout => {
                self.dock = default_layout();
                self.note(ctx, NoteKind::Info, "Layout reset");
            }
            Command::ToggleTab(tab) => docking::toggle(&mut self.dock, tab),
            Command::OpenWindow(window) => match window {
                ShellWindow::Settings => self.shell.windows.show_settings = true,
                ShellWindow::About => self.shell.windows.show_about = true,
                ShellWindow::Shortcuts => self.shell.windows.show_shortcuts = true,
                ShellWindow::Welcome => self.shell.windows.show_welcome = true,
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

    fn ui_state(&self, now: Instant) -> UiState {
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
        }
    }

    fn status_info(&mut self, ctx: &egui::Context, state: &UiState) -> StatusBarInfo {
        let loaded = self.machine.status != Status::Idle;
        let now = ctx.input(|i| i.time);
        if self.shell.note.as_ref().is_some_and(|n| n.until <= now) {
            self.shell.note = None;
        }
        StatusBarInfo {
            kind: Some(state.status),
            pc: loaded.then_some(self.machine.cpu.pc),
            instruction: status_bar::pc_instruction(&self.machine, self.settings.reg_names),
            executed: self.machine.stats.instructions,
            history: self.machine.history.len(),
            history_limit: self.machine.history.limit(),
            file_title: self.display_title(),
            cursor: self.editor_cursor(),
            note: self.shell.note.clone(),
        }
    }

    fn show_dock(&mut self, ui: &mut egui::Ui) {
        let style = Style::from_egui(ui.style().as_ref());
        let mut viewer = Viewer {
            panels: &mut self.panels,
            cx: PanelCtx {
                machine: &mut self.machine,
                doc: &mut self.doc,
                settings: &mut self.settings,
                log: &mut self.log,
                run: &self.run,
                nav: &mut self.nav,
                actions: &mut self.actions,
            },
        };
        DockArea::new(&mut self.dock).style(style).show_leaf_close_all_buttons(false).show_inside(ui, &mut viewer);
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
        if let Some(note) = &self.shell.note {
            let left = note.until - ctx.input(|i| i.time);
            if left > 0.0 {
                ctx.request_repaint_after_secs(left as f32);
            }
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

        let state = self.ui_state(now);
        let menu = MenuCtx { state: &state, settings: &self.settings, dock: &self.dock };
        let commands = &mut self.shell.commands;
        egui::Panel::top("mips-menu-bar").show(ui, |ui| menus::menu_bar(ui, &menu, commands));
        egui::Panel::top("mips-toolbar").show(ui, |ui| toolbar::toolbar(ui, &state, commands));
        let info = self.status_info(&ctx, &state);
        if egui::Panel::bottom("mips-status-bar").show(ui, |ui| status_bar::show(ui, &info)).inner {
            self.actions.push(Action::ShowStatistics);
        }
        self.show_dock(ui);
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
        // The breakpoints belong to the document the session brings back.
        if session.file.is_some() || session.text.is_some() {
            session.breakpoints = self.shell.bp_lines.clone();
        }
        persist::save(storage, &self.settings, &self.dock, &session, &self.shell.bp_store);
    }
}
