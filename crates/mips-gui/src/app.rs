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

use crate::appearance::{self, StyleKey};
use crate::breakpoint_list::{self, BreakpointEvent, BreakpointStore, SavedBreakpoint};
use crate::commands::{Command, EditorCommand, FontChange, SettingToggle, ShellWindow, UiState};
use crate::dialogs::{self, PendingOp, PromptChoice, SyscallDialog, WelcomeChoice};
use crate::docking;
use crate::document::{Document, UNTITLED};
use crate::examples::{EXAMPLES, default_program};
use crate::export::{self, ExportData, ExportKind, ListingOptions, MachineView};
use crate::files::{self, LineEnding};
use crate::include_viewer::{IncludeViewer, ViewerCtx, ViewerEvent};
use crate::menus::{self, MenuCtx, tab_description};
use crate::panels::{
    Action, LogEntry, LogKind, MessageLog, Nav, PanelCtx, RefTarget, RepeatKey, RunInfo, Tab, bitmap, console, editor,
    inspector, keyboard, memory, messages, pipeline, reference, registers, symbols, text_segment,
};
use crate::persist::{self, KEY_BREAKPOINTS, KEY_SESSION, Session};
use crate::range_dialog::{RangeDialog, RangeRequest};
use crate::reports;
use crate::run_loop::{ActiveGoal, RunLoop, StepKind, Tick, speed_label};
use crate::settings::Settings;
use crate::settings_ui::{LoadedState, SettingsUi};
use crate::shortcuts::{self, ShellKey};
use crate::statistics::StatisticsWindow;
use crate::status_bar::{self, NOTE_SECONDS, Note, NoteKind, StatusBarInfo, StatusKind};
use crate::theme::palette_ctx;
use crate::toolbar;
use eframe::egui::{self, Id, LayerId};
use egui_dock::{DockArea, DockState, NodeIndex, Style, TabViewer};
use mips_core::assembler::assemble_report;
use mips_core::isa::registers::RA;
use mips_core::layout::SP_INIT;
use mips_core::program::SourceFile;
use mips_core::{AsmOptions, Goal, Halt, Machine, MachineEvent, Program, RunOutcome, SourceLoc, Status, StepOutcome};
use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

/// How often (seconds) the `.include`d files are checked for changes on disk.
const INCLUDE_CHECK_SECS: f64 = 1.0;

/// Where and how an export is saved.
struct ExportTarget {
    /// For the log: "Data segment dump (as it is now)".
    what: String,
    filter: &'static str,
    extension: &'static str,
    /// Suggested file name.
    file_name: String,
}

/// One instance of every panel.
pub struct Panels {
    pub editor: editor::EditorPanel,
    pub messages: messages::MessagesPanel,
    pub text_segment: text_segment::TextSegmentPanel,
    pub inspector: inspector::InspectorPanel,
    pub symbols: symbols::SymbolsPanel,
    pub registers: registers::RegistersPanel,
    pub memory: memory::MemoryPanel,
    pub pipeline: pipeline::PipelinePanel,
    pub reference: reference::ReferencePanel,
    pub console: console::ConsolePanel,
    pub bitmap: bitmap::BitmapPanel,
    pub keyboard: keyboard::KeyboardPanel,
}

impl Panels {
    /// Create every panel.
    pub fn new() -> Self {
        Self {
            editor: editor::EditorPanel::new(),
            messages: messages::MessagesPanel::new(),
            text_segment: text_segment::TextSegmentPanel::new(),
            inspector: inspector::InspectorPanel::new(),
            symbols: symbols::SymbolsPanel::new(),
            registers: registers::RegistersPanel::new(),
            memory: memory::MemoryPanel::new(),
            pipeline: pipeline::PipelinePanel::new(),
            reference: reference::ReferencePanel::new(),
            console: console::ConsolePanel::new(),
            bitmap: bitmap::BitmapPanel::new(),
            keyboard: keyboard::KeyboardPanel::new(),
        }
    }
}

impl Default for Panels {
    fn default() -> Self {
        Self::new()
    }
}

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

/// File-dialog filter for assembly sources.
const ASM_FILTER: (&str, &[&str]) = (files::ASM_FILTER_NAME, &files::ASM_EXTENSIONS);

/// Window title suffix.
const APP_TITLE: &str = "MIPS Assembly Simulator";

/// `"<file> - MIPS Assembly Simulator"`.
pub fn window_title(doc_title: &str) -> String {
    format!("{doc_title} - {APP_TITLE}")
}

/// Shell state that the panels never see.
struct Shell {
    runner: RunLoop,
    commands: Vec<Command>,
    /// Suggested file name for an untitled example (used by Save As and titles).
    example_name: Option<String>,
    line_ending: LineEnding,
    syscall_dialog: SyscallDialog,
    /// Operation waiting for the unsaved-changes prompt.
    pending: Option<PendingOp>,
    show_settings: bool,
    show_about: bool,
    show_shortcuts: bool,
    show_welcome: bool,
    /// The user confirmed quitting; let the next close request through.
    allow_close: bool,
    /// The user chose "Don't save" when quitting: don't keep the draft.
    discard_draft: bool,
    style_key: Option<StyleKey>,
    title: String,
    note: Option<Note>,
    /// A halt was already written to the log.
    halt_reported: bool,
    /// The machine was already known to be waiting for input (so it is announced once).
    was_waiting: bool,
    /// Warned that the source changed since the last assemble (until the next assemble).
    stale_warned: bool,
    /// Names of the source files of the last assembly (index = `SourceLoc::file`),
    /// so locations in `.include`d files can be named even when assembly failed.
    file_names: Vec<String>,
    /// The source files of the last assembly, with their paths (index = `SourceLoc::file`).
    source_files: Vec<SourceFile>,
    /// The settings window's own state (the program-arguments line as typed).
    settings_ui: SettingsUi,
    show_statistics: bool,
    statistics: StatisticsWindow,
    show_breakpoints: bool,
    /// The breakpoints by source line, kept in step with `machine.breakpoints`
    /// while a program is loaded (and kept while none is, e.g. after a failed
    /// assembly), so they come back on the same lines.
    bp_lines: Vec<SavedBreakpoint>,
    /// `machine.breakpoints` when `bp_lines` was last brought up to date.
    bp_addrs: BTreeSet<u32>,
    /// Breakpoint lines remembered for other files (persisted).
    bp_store: BreakpointStore,
    /// The read-only "Included file" window.
    include_viewer: IncludeViewer,
    /// File › Export › Memory range….
    range_dialog: RangeDialog,
    /// Program arguments the loaded program received at its last load/reset.
    loaded_args: Option<Vec<String>>,
    /// `egui` time of the last check of the `.include`d files on disk.
    includes_checked_at: f64,
    /// The source file (index) the PC was in when execution last stopped.
    last_stop_file: Option<u16>,
}

impl Shell {
    fn new() -> Self {
        Self {
            runner: RunLoop::default(),
            commands: Vec::new(),
            example_name: None,
            line_ending: LineEnding::default(),
            syscall_dialog: SyscallDialog::default(),
            pending: None,
            show_settings: false,
            show_about: false,
            show_shortcuts: false,
            show_welcome: false,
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
            settings_ui: SettingsUi::default(),
            show_statistics: false,
            statistics: StatisticsWindow::default(),
            show_breakpoints: false,
            bp_lines: Vec::new(),
            bp_addrs: BTreeSet::new(),
            bp_store: BreakpointStore::default(),
            include_viewer: IncludeViewer::default(),
            range_dialog: RangeDialog::default(),
            loaded_args: None,
            includes_checked_at: 0.0,
            last_stop_file: None,
        }
    }
}

/// The application.
pub struct MipsApp {
    machine: Machine,
    doc: Document,
    settings: Settings,
    log: MessageLog,
    run: RunInfo,
    nav: Nav,
    actions: Vec<Action>,
    dock: DockState<Tab>,
    panels: Panels,
    shell: Shell,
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
        app.shell.show_welcome = app.settings.show_welcome;
        let key = StyleKey::of(&app.settings);
        appearance::apply(&cc.egui_ctx, key);
        app.shell.style_key = Some(key);
        app
    }

    // ------------------------------------------------------------ session & document

    fn restore_session(&mut self, session: Option<Session>) {
        let Some(s) = session else {
            self.load_default_program();
            self.log.push(LogKind::Info, "Welcome! Press F3 to assemble the program in the editor, then F5 to run it.");
            return;
        };
        self.shell.line_ending = s.line_ending;
        // Breakpoints come back on their lines after the first assemble.
        let restored_bps = s.breakpoints.clone();
        let session_file = s.file.clone();
        if let Some(text) = s.text {
            let name = s
                .file
                .as_deref()
                .map(files::display_name)
                .or_else(|| s.example_name.clone())
                .unwrap_or_else(|| UNTITLED.to_string());
            self.doc = Document::new(text, s.file);
            self.doc.dirty = s.dirty;
            self.shell.example_name = s.example_name;
            if s.dirty {
                self.log.push(LogKind::Info, format!("Restored your unsaved changes to {name} from the last session."));
            }
        } else if let Some(path) = s.file {
            match files::read_source(&path) {
                Ok(src) => {
                    let name = files::display_name(&path);
                    let warning = src.open_warning(&name);
                    self.doc = Document::new(src.text, Some(path.clone()));
                    self.shell.line_ending = src.line_ending;
                    self.log.push(LogKind::Info, format!("Reopened {name}."));
                    if let Some(warning) = warning {
                        self.log.push(LogKind::Warning, warning);
                    }
                }
                Err(e) => {
                    self.log.push(
                        LogKind::Warning,
                        format!("Could not reopen {}: {}.", path.display(), files::describe_io_error(&e)),
                    );
                    self.load_default_program();
                }
            }
        } else {
            self.load_default_program();
        }
        // (Not when the file could not be reopened and the default program came instead.)
        self.shell.bp_lines = if self.doc.path != session_file {
            Vec::new()
        } else if !restored_bps.is_empty() {
            restored_bps
        } else {
            self.doc.path.as_deref().map(|p| self.shell.bp_store.get(p)).unwrap_or_default()
        };
        self.shell.bp_addrs.clear();
    }

    fn load_default_program(&mut self) {
        let source = default_program();
        self.doc = Document::new(source.to_string(), None);
        self.shell.example_name = EXAMPLES.iter().find(|e| e.source == source).map(|e| e.file_name.to_string());
        self.shell.line_ending = LineEnding::default();
    }

    /// File name shown in titles and diagnostics.
    fn display_name(&self) -> String {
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

    fn note(&mut self, ctx: &egui::Context, kind: NoteKind, text: impl Into<String>) {
        let until = ctx.input(|i| i.time) + NOTE_SECONDS;
        self.shell.note = Some(Note { text: text.into(), kind, until });
    }

    fn line_ending_for_new_files() -> LineEnding {
        if cfg!(windows) { LineEnding::CrLf } else { LineEnding::Lf }
    }

    /// Replace the document, forgetting the loaded program. Its breakpoints
    /// are remembered for its file, and the new file's remembered ones come
    /// back (on their lines) once it is assembled.
    fn replace_document(&mut self, doc: Document, example: Option<String>, line_ending: LineEnding) {
        self.stop_running();
        self.remember_breakpoints();
        self.doc = doc;
        self.shell.example_name = example;
        self.shell.line_ending = line_ending;
        self.shell.file_names.clear();
        self.shell.source_files.clear();
        self.shell.include_viewer.open = false;
        self.shell.include_viewer.reload();
        self.machine.breakpoints.clear();
        self.shell.bp_addrs.clear();
        self.shell.bp_lines = self.doc.path.as_deref().map(|p| self.shell.bp_store.get(p)).unwrap_or_default();
        if self.machine.status != Status::Idle {
            self.machine.unload();
        }
        self.after_load();
        docking::focus(&mut self.dock, Tab::Editor);
    }

    // ------------------------------------------------------------ breakpoints by line

    /// Bring the source-line image of the breakpoints up to date after any
    /// change to `machine.breakpoints`.
    fn sync_breakpoint_lines(&mut self) {
        if self.machine.breakpoints == self.shell.bp_addrs {
            return;
        }
        self.shell.bp_addrs = self.machine.breakpoints.clone();
        match &self.machine.program {
            Some(program) => self.shell.bp_lines = breakpoint_list::to_lines(program, &self.machine.breakpoints),
            // Without a program the lines cannot be known; only clearing them is.
            None if self.machine.breakpoints.is_empty() => self.shell.bp_lines.clear(),
            None => {}
        }
    }

    /// Store the document's breakpoints for its file (so reopening it brings them back).
    fn remember_breakpoints(&mut self) {
        self.sync_breakpoint_lines();
        if let Some(path) = self.doc.path.clone() {
            self.shell.bp_store.set(&path, self.shell.bp_lines.clone());
        }
    }

    /// Remove every breakpoint (also the ones remembered by line).
    fn clear_breakpoints(&mut self, ctx: &egui::Context) {
        let n = self.machine.breakpoints.len().max(self.shell.bp_lines.len());
        self.machine.breakpoints.clear();
        self.shell.bp_lines.clear();
        self.shell.bp_addrs.clear();
        let s = if n == 1 { "" } else { "s" };
        self.note(ctx, NoteKind::Info, format!("Removed {n} breakpoint{s}"));
    }

    fn new_document(&mut self, ctx: &egui::Context) {
        let doc = Document::new(files::NEW_FILE_TEMPLATE.to_string(), None);
        self.replace_document(doc, None, Self::line_ending_for_new_files());
        self.log
            .push(LogKind::Info, "Created a new program. Write your code below 'main:', then press F3 to assemble.");
        self.note(ctx, NoteKind::Info, "New file");
    }

    fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        match files::read_source(&path) {
            Ok(src) => {
                let lines = src.text.lines().count();
                let name = files::display_name(&path);
                let warning = src.open_warning(&name);
                let doc = Document::new(src.text, Some(path.clone()));
                self.replace_document(doc, None, src.line_ending);
                self.settings.add_recent(path.clone());
                self.log.push(LogKind::Info, format!("Opened {name} ({lines} lines). Press F3 to assemble it."));
                if let Some(warning) = warning {
                    self.log.push(LogKind::Warning, warning);
                }
                self.note(ctx, NoteKind::Success, format!("Opened {name}"));
            }
            Err(e) => {
                let why = files::describe_io_error(&e);
                self.log.push(LogKind::Error, format!("Could not open {}: {why}.", path.display()));
                self.note(ctx, NoteKind::Error, format!("Could not open {}", files::display_name(&path)));
                if e.kind() == std::io::ErrorKind::NotFound {
                    self.settings.recent_files.retain(|p| p != &path);
                }
            }
        }
    }

    fn open_example(&mut self, ctx: &egui::Context, index: usize) {
        let Some(ex) = EXAMPLES.get(index) else {
            self.note(ctx, NoteKind::Error, "That example does not exist.");
            return;
        };
        let doc = Document::new(ex.source.to_string(), None);
        self.replace_document(doc, Some(ex.file_name.to_string()), Self::line_ending_for_new_files());
        self.log.push(
            LogKind::Info,
            format!("Opened the example \"{}\": {} Press F3 to assemble it and F5 to run.", ex.title, ex.description),
        );
        self.note(ctx, NoteKind::Success, format!("Example: {}", ex.title));
    }

    /// A file dialog over the main window, starting in the document's folder,
    /// with `filter` as the default file type.
    fn file_dialog(&self, frame: &eframe::Frame, filter: (&str, &[&str])) -> rfd::FileDialog {
        let mut dialog =
            rfd::FileDialog::new().add_filter(filter.0, filter.1).add_filter("All files", &["*"]).set_parent(frame);
        let dir = self
            .doc
            .dir()
            .or_else(|| self.settings.recent_files.first().and_then(|p| p.parent()).map(Path::to_path_buf));
        if let Some(dir) = dir.filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        dialog
    }

    /// Ask for the operation; prompts first when the document has unsaved changes.
    fn request_file_op(&mut self, ctx: &egui::Context, frame: &eframe::Frame, op: PendingOp) {
        let op = match op {
            // Choose the file before asking about unsaved changes, so cancelling the
            // dialog never prompts.
            PendingOp::Open => {
                let Some(path) = self.file_dialog(frame, ASM_FILTER).set_title("Open").pick_file() else { return };
                PendingOp::OpenPath(path)
            }
            other => other,
        };
        if self.doc.dirty {
            self.shell.pending = Some(op);
        } else {
            self.perform_file_op(ctx, frame, op);
        }
    }

    fn perform_file_op(&mut self, ctx: &egui::Context, frame: &eframe::Frame, op: PendingOp) {
        match op {
            PendingOp::New => self.new_document(ctx),
            PendingOp::Open => self.request_file_op(ctx, frame, PendingOp::Open),
            PendingOp::OpenPath(path) => self.open_path(ctx, path),
            PendingOp::OpenExample(i) => self.open_example(ctx, i),
            PendingOp::Exit => {
                self.shell.allow_close = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    fn resolve_prompt(&mut self, ctx: &egui::Context, frame: &eframe::Frame, choice: PromptChoice) {
        let Some(op) = self.shell.pending.take() else { return };
        match choice {
            PromptChoice::Save => {
                if self.save(ctx, frame) {
                    self.perform_file_op(ctx, frame, op);
                }
            }
            PromptChoice::Discard => {
                if op == PendingOp::Exit {
                    self.shell.discard_draft = true;
                }
                self.perform_file_op(ctx, frame, op);
            }
            PromptChoice::Cancel => {}
        }
    }

    fn write_document(&mut self, ctx: &egui::Context, path: &Path) -> bool {
        match files::write_source(path, &self.doc.text, self.shell.line_ending) {
            Ok(()) => {
                self.doc.dirty = false;
                self.settings.add_recent(path.to_path_buf());
                let name = files::display_name(path);
                self.log.push(LogKind::Success, format!("Saved {name}."));
                self.note(ctx, NoteKind::Success, format!("Saved {name}"));
                true
            }
            Err(e) => {
                self.log.push(
                    LogKind::Error,
                    format!("Could not save {}: {}.", path.display(), files::describe_io_error(&e)),
                );
                self.note(ctx, NoteKind::Error, "Save failed - see Messages");
                docking::focus(&mut self.dock, Tab::Messages);
                false
            }
        }
    }

    /// Save to the document's file (asking for a name if it has none). Returns true if saved.
    fn save(&mut self, ctx: &egui::Context, frame: &eframe::Frame) -> bool {
        match self.doc.path.clone() {
            Some(path) => self.write_document(ctx, &path),
            None => self.save_as(ctx, frame),
        }
    }

    /// Save under a new name. Returns true if saved.
    fn save_as(&mut self, ctx: &egui::Context, frame: &eframe::Frame) -> bool {
        let Some(path) =
            self.file_dialog(frame, ASM_FILTER).set_title("Save As").set_file_name(self.display_name()).save_file()
        else {
            return false;
        };
        let path = files::with_default_extension(path, "asm");
        if !self.write_document(ctx, &path) {
            return false;
        }
        let dir_changed = self.doc.dir().as_deref() != path.parent();
        self.doc.path = Some(path);
        self.shell.example_name = None;
        if dir_changed && self.machine.status != Status::Idle {
            // File syscalls resolve relative paths against the source's directory.
            let mut config = self.machine.config.clone();
            config.working_dir = self.doc.dir();
            self.machine.set_config(config);
        }
        true
    }

    // ------------------------------------------------------------ export

    fn export(&mut self, ctx: &egui::Context, frame: &eframe::Frame, kind: ExportKind) {
        if kind == ExportKind::MemoryRange {
            if self.machine.program.is_none() {
                self.note(ctx, NoteKind::Warning, "Nothing to export yet: assemble (F3) and run the program first.");
                return;
            }
            let program = self.machine.program.clone();
            self.shell.range_dialog.open_with(self.nav.memory_view, program.as_deref());
            return;
        }
        let Some(data) = self.export_data(ctx, kind) else { return };
        let what = kind.menu_label().trim_end_matches('…').to_string();
        let target = ExportTarget {
            what: if kind.uses_machine_state() { format!("{what} (as it is now)") } else { what },
            filter: kind.filter_name(),
            extension: kind.extension(),
            file_name: kind.default_file_name(&files::stem(&self.display_name())),
        };
        self.save_export(ctx, frame, target, data);
    }

    /// File › Export › Memory range…, once the range is chosen.
    fn export_range(&mut self, ctx: &egui::Context, frame: &eframe::Frame, req: RangeRequest) {
        let mem = &self.machine.mem;
        let read = |addr: u32| mem.peek_u8(addr);
        let data = match export::memory_range(req.start, req.end, req.format, &read) {
            Ok(data) => data,
            Err(msg) => {
                self.note(ctx, NoteKind::Warning, msg);
                return;
            }
        };
        if self.machine.program.is_some() && self.doc.needs_assemble() {
            self.log.push(LogKind::Warning, reports::stale_export_warning(true));
        }
        let target = ExportTarget {
            what: format!("memory 0x{:08x}-0x{:08x} (as it is now)", req.start, req.end - 1),
            filter: req.format.filter_name(),
            extension: req.format.extension(),
            file_name: format!(
                "{}_memory_{:08x}.{}",
                files::stem(&self.display_name()),
                req.start,
                req.format.extension()
            ),
        };
        self.save_export(ctx, frame, target, data);
    }

    /// Ask where to save an export and write it.
    fn save_export(&mut self, ctx: &egui::Context, frame: &eframe::Frame, target: ExportTarget, data: ExportData) {
        let Some(path) = self
            .file_dialog(frame, (target.filter, &[target.extension]))
            .set_title("Export")
            .set_file_name(target.file_name)
            .save_file()
        else {
            return;
        };
        let path = files::with_default_extension(path, target.extension);
        let size = data.len();
        match files::write_atomic(&path, &data.into_bytes()) {
            Ok(()) => {
                let what = &target.what;
                self.log.push(LogKind::Success, format!("Exported {what} to {} ({size} bytes).", path.display()));
                self.note(ctx, NoteKind::Success, format!("Exported {}", files::display_name(&path)));
            }
            Err(e) => {
                self.log.push(
                    LogKind::Error,
                    format!("Could not write {}: {}.", path.display(), files::describe_io_error(&e)),
                );
                self.note(ctx, NoteKind::Error, "Export failed - see Messages");
            }
        }
    }

    /// The options the editor's source is assembled with.
    fn asm_options(&self) -> AsmOptions {
        AsmOptions {
            allow_pseudo: self.settings.allow_pseudo,
            delay_slots: self.settings.machine.delay_slots,
            file_name: self.display_name(),
            base_dir: self.doc.dir(),
        }
    }

    /// The contents of an export (before asking where to save it), or `None`
    /// when there is nothing to export (the reason is shown).
    ///
    /// Exporting never reassembles or resets anything: it uses the loaded
    /// program (and says so when the source changed since it was assembled),
    /// so a paused run, its step-back history and the Messages log are kept.
    /// Only when no program is loaded are the program-only exports (text
    /// segment, listing) made from a fresh assembly of the source, which is
    /// not loaded.
    fn export_data(&mut self, ctx: &egui::Context, kind: ExportKind) -> Option<ExportData> {
        let program: Arc<Program> = match self.machine.program.clone() {
            Some(program) => {
                self.check_includes_now();
                if self.doc.needs_assemble() {
                    self.log.push(LogKind::Warning, reports::stale_export_warning(kind.uses_machine_state()));
                }
                program
            }
            None if kind.uses_machine_state() => {
                self.note(ctx, NoteKind::Warning, "Nothing to export yet: assemble (F3) and run the program first.");
                return None;
            }
            None => match assemble_report(&self.doc.text, &self.asm_options()).program {
                Some(program) => Arc::new(program),
                None => {
                    let msg = "Nothing exported: the program does not assemble. Press F3 to see the errors.";
                    self.log.push(LogKind::Warning, msg);
                    self.note(ctx, NoteKind::Error, "Fix the assembly errors before exporting.");
                    return None;
                }
            },
        };
        let m = &self.machine;
        let read = |addr: u32| m.mem.peek_u8(addr);
        // Program arguments may sit in the page above the initial stack pointer.
        let stack_top = if m.mem.is_mapped(SP_INIT + 4) { 0x8000_0000 } else { SP_INIT + 4 };
        let view = MachineView {
            read: &read,
            cpu: &m.cpu,
            heap_end: m.sys.heap_ptr,
            stack_top,
            executed: m.stats.instructions,
        };
        let result = export::export(kind, &program, &view, ListingOptions { reg_names: self.settings.reg_names });
        match result {
            Ok(data) if data.is_empty() => {
                self.note(ctx, NoteKind::Warning, "There was nothing to export.");
                None
            }
            Ok(data) => Some(data),
            Err(msg) => {
                self.log.push(LogKind::Warning, format!("Nothing exported: {msg}"));
                self.note(ctx, NoteKind::Warning, msg);
                None
            }
        }
    }

    // ------------------------------------------------------------ assembling

    /// Assemble the editor's source and load it. `explicit` is true for the
    /// Assemble command (F3), false when assembling automatically.
    fn assemble(&mut self, ctx: &egui::Context, explicit: bool) -> bool {
        self.stop_running();
        self.sync_breakpoint_lines();
        if self.settings.clear_log_on_assemble {
            self.log.clear();
        }
        self.shell.stale_warned = false;
        let name = self.display_name();
        let base_dir = self.doc.dir();
        let opts = self.asm_options();
        let report = assemble_report(&self.doc.text, &opts);
        // The report names every source file, including `.include`d ones, even on failure.
        let mut names: Vec<String> = report.files.iter().map(|f| f.name.clone()).collect();
        if names.is_empty() {
            names.push(name.clone());
        }
        self.shell.file_names = names.clone();
        self.shell.source_files = report.files.clone();
        self.shell.include_viewer.reload();
        // Editing an included file on disk makes this assembly out of date too.
        self.doc.record_includes(report.files.iter().skip(1).filter_map(|f| f.path.clone()));
        match report.program {
            Some(program) => {
                let summary = reports::assemble_success(&program, &name);
                let warnings = program.diagnostics.clone();
                let mut config = self.settings.machine.clone();
                config.working_dir = base_dir;
                self.machine.set_config(config);
                // Keep breakpoints on the same source lines, even if their
                // addresses moved (also after a failed assembly, a reopened
                // file or a restart, from the lines remembered then).
                let fresh = self.machine.program.is_none();
                let program = Arc::new(program);
                self.machine.load(Arc::clone(&program));
                self.machine.breakpoints = breakpoint_list::to_addresses(&program, &self.shell.bp_lines);
                let restored = self.machine.breakpoints.len();
                self.shell.bp_addrs = self.machine.breakpoints.clone();
                self.shell.bp_lines = breakpoint_list::to_lines(&program, &self.machine.breakpoints);
                self.after_load();
                self.doc.assembled_revision = Some(self.doc.revision);
                self.log.push(LogKind::Success, summary);
                if fresh && restored > 0 {
                    let s = if restored == 1 { "" } else { "s" };
                    let list = menus::BREAKPOINTS_LABEL.trim_end_matches('…');
                    self.log.push(
                        LogKind::Info,
                        format!(
                            "{restored} breakpoint{s} set again on the same lines as before (Run › {list} lists them)."
                        ),
                    );
                }
                for d in &warnings {
                    self.log.push_at(LogKind::Warning, reports::format_diagnostic(d, &names), d.loc);
                }
                self.doc.diagnostics = warnings;
                if explicit && self.settings.show_text_after_assemble {
                    docking::focus(&mut self.dock, Tab::TextSegment);
                }
                self.nav.text_addr = Some(self.machine.cpu.pc);
                self.note(ctx, NoteKind::Success, "Assembled successfully");
                true
            }
            None => {
                let diags = report.diagnostics;
                if self.machine.status != Status::Idle {
                    self.machine.unload();
                }
                self.after_load();
                self.doc.assembled_revision = None;
                let errors = diags.iter().filter(|d| d.is_error()).count();
                self.log.push(LogKind::Error, reports::assemble_failure(&name, errors, diags.len() - errors));
                for d in &diags {
                    let kind = if d.is_error() { LogKind::Error } else { LogKind::Warning };
                    self.log.push_at(kind, reports::format_diagnostic(d, &names), d.loc);
                }
                if let Some(first) = diags.iter().find(|d| d.is_error() && d.loc.file == 0) {
                    self.nav.editor_line = Some(first.loc);
                }
                self.doc.diagnostics = diags;
                docking::focus(&mut self.dock, Tab::Messages);
                let s = if errors == 1 { "" } else { "s" };
                self.note(ctx, NoteKind::Error, format!("Assembly failed: {errors} error{s} (see Messages)"));
                false
            }
        }
    }

    /// Reset shell run state after a program was loaded, reset or unloaded.
    fn after_load(&mut self) {
        self.shell.runner.clear();
        self.run.running = false;
        self.run.prev_cpu = self.machine.cpu;
        self.run.recent_writes.clear();
        self.run.last_burst = 0;
        self.shell.syscall_dialog.reset();
        self.shell.halt_reported = false;
        self.shell.was_waiting = false;
        self.shell.last_stop_file = None;
        // What the program received in $a0/$a1 (Settings › Program arguments).
        self.shell.loaded_args =
            (self.machine.status != Status::Idle).then(|| self.machine.config.program_args.clone());
        // Events from the previous program are no longer relevant.
        self.machine.events.clear();
    }

    /// Look for `.include`d files changed on disk since the last assemble;
    /// say so once (from then on the program counts as out of date).
    fn check_includes_now(&mut self) {
        for path in self.doc.check_includes() {
            let name = files::display_name(&path);
            let what = if self.settings.auto_assemble {
                "Run and Step assemble it again (or press F3)"
            } else {
                "press F3 to assemble it again"
            };
            self.log.push(
                LogKind::Warning,
                format!("{name} (an .include'd file) changed on disk since the program was assembled: {what}."),
            );
        }
    }

    /// Make sure an up-to-date program is loaded before Run/Step.
    fn ensure_assembled(&mut self, ctx: &egui::Context) -> bool {
        self.check_includes_now();
        if self.doc.needs_assemble() && self.settings.auto_assemble {
            return self.assemble(ctx, false);
        }
        if self.machine.status == Status::Idle {
            self.note(ctx, NoteKind::Warning, "Nothing to run yet: press F3 to assemble the program.");
            return false;
        }
        if self.doc.needs_assemble() && !self.shell.stale_warned {
            self.shell.stale_warned = true;
            self.log.push(
                LogKind::Warning,
                "The source changed since it was last assembled, so the old version is running. Press F3 to \
                 assemble your changes.",
            );
        }
        true
    }

    // ------------------------------------------------------------ execution

    fn describe_pc(&self, addr: u32) -> String {
        reports::describe_addr(self.machine.program.as_deref(), addr)
    }

    fn stop_running(&mut self) {
        self.run.running = false;
        self.shell.runner.stop();
    }

    fn start_run(&mut self, ctx: &egui::Context, run_to: Option<u32>) {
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

    fn pause(&mut self, ctx: &egui::Context) {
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
    fn follow_included_stop(&mut self) {
        let file = self.machine.source_loc_at_pc().map(|l| l.file);
        if let Some(loc) = self.machine.source_loc_at_pc().filter(|l| l.file > 0)
            && self.shell.last_stop_file != Some(loc.file)
            && self.shell.source_files.get(loc.file as usize).is_some_and(|f| f.path.is_some())
        {
            self.shell.include_viewer.open_at(loc);
        }
        self.shell.last_stop_file = file;
    }

    /// Step Over (F10) and Step Out (F11).
    fn goal_step(&mut self, ctx: &egui::Context, kind: StepKind) {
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
                    self.focus_console_input(ctx);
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
    fn start_goal_run(&mut self, ctx: &egui::Context, kind: StepKind, goal: Goal) {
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
    fn finish_goal(&mut self, ctx: &egui::Context, goal: ActiveGoal) {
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

    fn step(&mut self, ctx: &egui::Context) {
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
                    self.focus_console_input(ctx);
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
    fn do_step(&mut self, ctx: &egui::Context) {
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

    fn step_back(&mut self, ctx: &egui::Context) {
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
        self.shell.syscall_dialog.reset();
        if !self.machine.is_halted() {
            self.shell.halt_reported = false;
        }
        self.shell.was_waiting = self.machine.pending_request().is_some();
        self.machine.events.clear();
    }

    fn reset(&mut self, ctx: &egui::Context) {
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
        let start = self.describe_pc(self.machine.cpu.pc);
        self.log.push(LogKind::Info, format!("Program reset. Execution will start at {start}."));
        self.note(ctx, NoteKind::Info, "Reset");
        self.nav.text_addr = Some(self.machine.cpu.pc);
    }

    fn toggle_breakpoint(&mut self, ctx: &egui::Context, addr: u32) {
        let set = self.machine.toggle_breakpoint(addr);
        let at = self.describe_pc(addr);
        if set {
            let is_instruction = self.machine.program.as_ref().is_none_or(|p| p.text_at(addr).is_some());
            if is_instruction {
                self.note(ctx, NoteKind::Info, format!("Breakpoint set at {at}"));
            } else {
                self.note(ctx, NoteKind::Warning, format!("Breakpoint set at {at}, but no instruction is there"));
            }
        } else {
            self.note(ctx, NoteKind::Info, format!("Breakpoint removed from {at}"));
        }
    }

    /// Toggle a breakpoint on the first instruction of a source line (editor
    /// gutter, F9 in the editor). Breakpoints live on assembled instructions,
    /// so a missing or out-of-date program is assembled first when
    /// auto-assemble is on.
    fn toggle_breakpoint_at_line(&mut self, ctx: &egui::Context, loc: SourceLoc) {
        self.check_includes_now();
        if self.machine.program.is_none() || self.doc.needs_assemble() {
            if self.settings.auto_assemble && !self.run.running {
                if !self.assemble(ctx, false) {
                    return;
                }
            } else if self.machine.program.is_none() {
                self.log.push(
                    LogKind::Info,
                    "Breakpoints go on assembled instructions: assemble the program (F3) first, then set them.",
                );
                self.note(ctx, NoteKind::Warning, "Assemble the program (F3) before setting breakpoints.");
                return;
            } else if !self.shell.stale_warned {
                self.shell.stale_warned = true;
                self.log.push(
                    LogKind::Warning,
                    "The source changed since it was assembled, so breakpoints use the old line numbers. \
                     Press F3 to assemble your changes.",
                );
            }
        }
        let Some(program) = self.machine.program.clone() else { return };
        match program.first_address_for_line(loc) {
            Some(addr) => self.toggle_breakpoint(ctx, addr),
            None => {
                let text = reports::no_code_on_line(loc.line);
                self.log.push_at(LogKind::Info, text.clone(), loc);
                self.note(ctx, NoteKind::Info, text);
            }
        }
    }

    /// F9: the editor's cursor line while the editor has the keyboard focus;
    /// else the selected row while the Text Segment tab is in front; else
    /// the editor's cursor line while the Editor tab is in front; else the
    /// current instruction.
    fn toggle_breakpoint_here(&mut self, ctx: &egui::Context) {
        let editor_line = docking::is_active(&self.dock, Tab::Editor).then(|| self.editor_cursor()).flatten();
        let typing = ctx.memory(|m| m.has_focus(editor::text_id()));
        if typing && let Some((line, _)) = editor_line {
            self.toggle_breakpoint_at_line(ctx, SourceLoc::new(0, line));
            return;
        }
        if docking::is_active(&self.dock, Tab::TextSegment)
            && let Some(addr) = self.panels.text_segment.selected()
            && self.machine.program.as_ref().is_some_and(|p| p.text_at(addr).is_some())
        {
            self.toggle_breakpoint(ctx, addr);
            return;
        }
        if let Some((line, _)) = editor_line {
            self.toggle_breakpoint_at_line(ctx, SourceLoc::new(0, line));
            return;
        }
        if self.machine.program.is_some() {
            self.toggle_breakpoint(ctx, self.machine.cpu.pc);
        } else {
            self.note(ctx, NoteKind::Warning, "Click a line in the editor (or assemble with F3) to set a breakpoint.");
        }
    }

    /// Run › Run to cursor: run until the first instruction of the editor's cursor line.
    fn run_to_cursor(&mut self, ctx: &egui::Context) {
        let Some((line, _)) = self.editor_cursor() else {
            self.note(ctx, NoteKind::Warning, "Click on a line in the editor first.");
            return;
        };
        if !self.ensure_assembled(ctx) {
            return;
        }
        let addr = self.machine.program.as_ref().and_then(|p| p.first_address_for_line(SourceLoc::new(0, line)));
        match addr {
            Some(addr) => self.actions.push(Action::RunTo(addr)),
            None => self.note(ctx, NoteKind::Warning, format!("Line {line} has no instruction to run to.")),
        }
    }

    fn submit_input(&mut self, ctx: &egui::Context, text: &str) {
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
    fn resume_after_input(&mut self, ctx: &egui::Context) {
        if self.machine.is_runnable() && self.shell.runner.step_pending && !self.run.running {
            self.shell.runner.step_pending = false;
            self.do_step(ctx);
        }
        self.shell.was_waiting = self.machine.pending_request().is_some();
        ctx.request_repaint();
    }

    /// Advance continuous execution for this frame.
    fn tick_run_loop(&mut self, ctx: &egui::Context, now: Instant) {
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
                }
                self.follow_included_stop();
                docking::focus(&mut self.dock, Tab::TextSegment);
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
    fn drain_events(&mut self, ctx: &egui::Context) {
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
            }
        }
        // The engine should always announce a halt; report it from the status if it did not.
        if !self.shell.halt_reported
            && let Status::Halted(halt) = self.machine.status.clone()
        {
            self.report_halt(ctx, &halt);
        }
    }

    fn report_halt(&mut self, ctx: &egui::Context, halt: &Halt) {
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
            docking::focus(&mut self.dock, Tab::Messages);
            self.nav.text_addr = Some(e.pc);
            self.note(ctx, NoteKind::Error, "Runtime error - see Messages");
        } else {
            let note_kind = if kind == LogKind::Warning { NoteKind::Warning } else { NoteKind::Success };
            self.note(ctx, note_kind, text);
        }
    }

    /// Bring the Console to the front and put the keyboard focus in its input line.
    fn focus_console_input(&mut self, ctx: &egui::Context) {
        docking::focus(&mut self.dock, Tab::Console);
        ctx.memory_mut(|m| m.request_focus(console::ConsolePanel::input_id()));
    }

    /// The program just blocked on input (a step or run returned `NeedsInput`):
    /// for a console read, focus the Console's input line and say what is
    /// expected (once per wait). Dialog requests show their own window.
    fn announce_input_wait(&mut self, ctx: &egui::Context) {
        let Some(req) = self.machine.pending_request().cloned() else { return };
        if req.is_console() {
            self.focus_console_input(ctx);
            if !self.shell.was_waiting {
                self.note(ctx, NoteKind::Warning, reports::input_wait_note(&req));
            }
        }
        self.shell.was_waiting = true;
    }

    /// Announce a wait that started some other way (once).
    fn track_waiting(&mut self, ctx: &egui::Context) {
        let waiting = self.machine.pending_request().is_some();
        if waiting && !self.shell.was_waiting {
            self.announce_input_wait(ctx);
        }
        self.shell.was_waiting = waiting;
    }

    // ------------------------------------------------------------ editor integration

    /// 1-based line and column of the editor's text cursor, once known.
    fn editor_cursor(&self) -> Option<(u32, u32)> {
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

    // ------------------------------------------------------------ commands & actions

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
            Action::ShowBreakpoints => self.shell.show_breakpoints = true,
            Action::ShowStatistics => self.shell.show_statistics = true,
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
            self.shell.include_viewer.open_at(loc);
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
                ShellWindow::Settings => self.shell.show_settings = true,
                ShellWindow::About => self.shell.show_about = true,
                ShellWindow::Shortcuts => self.shell.show_shortcuts = true,
                ShellWindow::Welcome => self.shell.show_welcome = true,
            },
            Command::Editor(cmd) => self.editor_command(cmd),
            Command::ToggleBreakpointHere => self.toggle_breakpoint_here(ctx),
            Command::RunToCursor => self.run_to_cursor(ctx),
            Command::SetTheme(theme) => self.settings.theme = theme,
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

    // ------------------------------------------------------------ frame parts

    fn modal_open(&self) -> bool {
        self.shell.pending.is_some() || self.machine.pending_request().is_some_and(|r| !r.is_console())
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.shell.allow_close {
            return;
        }
        if self.doc.dirty {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.shell.pending = Some(PendingOp::Exit);
        }
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if dropped.is_empty() {
            return;
        }
        let path = dropped.iter().find(|p| files::is_asm_path(p)).or_else(|| dropped.first()).cloned();
        if let Some(path) = path {
            self.actions.push(Action::OpenPath(path));
        }
    }

    fn paint_drop_hint(&self, ctx: &egui::Context) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let p = palette_ctx(ctx);
        let rect = ctx.content_rect();
        let painter = ctx.layer_painter(LayerId::new(egui::Order::Foreground, Id::new("mips-drop-hint")));
        painter.rect_filled(rect, 0.0, ctx.global_style().visuals.extreme_bg_color.gamma_multiply(0.85));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Drop an assembly file to open it",
            egui::FontId::proportional(24.0),
            p.info,
        );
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

    fn show_windows(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        // Syscall dialogs (50-59).
        if let Some(req) = self.machine.pending_request().filter(|r| !r.is_console()).cloned()
            && let Some(response) = self.shell.syscall_dialog.show(ctx, &req)
        {
            self.machine.respond_dialog(response);
            self.resume_after_input(ctx);
        }
        // Unsaved-changes prompt.
        if let Some(op) = self.shell.pending.clone()
            && let Some(choice) = dialogs::unsaved_prompt(ctx, &self.display_name(), &op)
        {
            self.resolve_prompt(ctx, frame, choice);
        }
        if self.shell.show_settings {
            let loaded = LoadedState { program_args: self.shell.loaded_args.as_deref() };
            crate::settings_ui::settings_window(
                ctx,
                &mut self.shell.show_settings,
                &mut self.settings,
                &mut self.shell.settings_ui,
                loaded,
            );
        }
        if self.shell.show_statistics {
            let running = self.run.running;
            self.shell.statistics.show(
                ctx,
                &mut self.shell.show_statistics,
                &self.machine,
                &self.settings.pipeline,
                running,
            );
        }
        if self.shell.show_breakpoints {
            self.sync_breakpoint_lines();
            let pending = if self.machine.program.is_none() { self.shell.bp_lines.len() } else { 0 };
            let events = breakpoint_list::breakpoints_window(
                ctx,
                &mut self.shell.show_breakpoints,
                self.machine.program.as_deref(),
                &self.machine.breakpoints,
                pending,
            );
            for event in events {
                match event {
                    BreakpointEvent::Remove(addr) => self.actions.push(Action::ToggleBreakpoint(addr)),
                    BreakpointEvent::ClearAll => self.actions.push(Action::ClearBreakpoints),
                    // The main file's line in the editor (the Text Segment scrolls
                    // there too once shown); other code in the Text Segment.
                    BreakpointEvent::Show { addr, loc } => match loc {
                        Some(loc) if loc.file == 0 => {
                            self.nav.text_addr = Some(addr);
                            self.actions.push(Action::GotoSource(loc));
                        }
                        Some(loc) => {
                            self.actions.push(Action::ShowInText(addr));
                            self.actions.push(Action::GotoSource(loc));
                        }
                        None => self.actions.push(Action::ShowInText(addr)),
                    },
                }
            }
        }
        self.show_include_viewer(ctx);
        if self.shell.range_dialog.open {
            let program = self.machine.program.clone();
            let request =
                self.shell.range_dialog.show(ctx, program.as_deref(), &self.machine.cpu, self.machine.sys.heap_ptr);
            if let Some(req) = request {
                self.export_range(ctx, frame, req);
            }
        }
        if self.shell.show_about {
            dialogs::about_window(ctx, &mut self.shell.show_about);
        }
        if self.shell.show_shortcuts {
            dialogs::shortcuts_window(ctx, &mut self.shell.show_shortcuts);
        }
        if self.shell.show_welcome {
            let example = EXAMPLES
                .iter()
                .position(|e| e.file_name == "hello.asm")
                .or((!EXAMPLES.is_empty()).then_some(0))
                .map(|i| (i, EXAMPLES[i].title));
            let choice =
                dialogs::welcome_window(ctx, &mut self.shell.show_welcome, &mut self.settings.show_welcome, example);
            match choice {
                Some(WelcomeChoice::GettingStarted) => self
                    .shell
                    .commands
                    .push(Command::Act(Action::ShowReference(RefTarget::Topic("getting-started".to_string())))),
                Some(WelcomeChoice::OpenExample(i)) => self.shell.commands.push(Command::Act(Action::OpenExample(i))),
                Some(WelcomeChoice::Reference) => self.shell.commands.push(Command::Act(Action::Focus(Tab::Reference))),
                None => {}
            }
        }
    }

    /// The read-only "Included file" window.
    fn show_include_viewer(&mut self, ctx: &egui::Context) {
        if !self.shell.include_viewer.open {
            return;
        }
        let breakpoint_lines: HashSet<SourceLoc> = match &self.machine.program {
            Some(p) => self.machine.breakpoints.iter().filter_map(|&a| p.text_at(a)).map(|e| e.loc).collect(),
            None => HashSet::new(),
        };
        let stale = self.doc.changed_includes();
        let pc_loc = if self.machine.status == Status::Idle { None } else { self.machine.source_loc_at_pc() };
        let cx = ViewerCtx {
            files: &self.shell.source_files,
            pc_loc,
            breakpoint_lines: &breakpoint_lines,
            diagnostics: &self.doc.diagnostics,
            stale: &stale,
        };
        for event in self.shell.include_viewer.show(ctx, &cx) {
            match event {
                ViewerEvent::ToggleBreakpoint(loc) => self.actions.push(Action::ToggleBreakpointAtLine(loc)),
            }
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = window_title(&self.display_title());
        if title != self.shell.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.shell.title = title;
        }
    }

    /// Check the `.include`d files on disk about once a second while a
    /// program is loaded, so the editor's "source changed" banner and the
    /// Included file window notice edits made in another editor.
    fn watch_includes(&mut self, ctx: &egui::Context) {
        if self.doc.includes.is_empty() || self.machine.program.is_none() || self.doc.includes_changed {
            return;
        }
        let now = ctx.input(|i| i.time);
        if now - self.shell.includes_checked_at >= INCLUDE_CHECK_SECS {
            self.shell.includes_checked_at = now;
            self.check_includes_now();
        }
        ctx.request_repaint_after_secs(INCLUDE_CHECK_SECS as f32);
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

/// Draws each dock tab with its panel.
struct Viewer<'a> {
    panels: &'a mut Panels,
    cx: PanelCtx<'a>,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::new(("mips-tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        let cx = &mut self.cx;
        let p = &mut *self.panels;
        match tab {
            Tab::Editor => p.editor.ui(ui, cx),
            Tab::TextSegment => p.text_segment.ui(ui, cx),
            Tab::Inspector => p.inspector.ui(ui, cx),
            Tab::Registers => p.registers.ui(ui, cx),
            Tab::Memory => p.memory.ui(ui, cx),
            Tab::Console => p.console.ui(ui, cx),
            Tab::Messages => p.messages.ui(ui, cx),
            Tab::Symbols => p.symbols.ui(ui, cx),
            Tab::Reference => p.reference.ui(ui, cx),
            Tab::Pipeline => p.pipeline.ui(ui, cx),
            Tab::Bitmap => p.bitmap.ui(ui, cx),
            Tab::Keyboard => p.keyboard.ui(ui, cx),
        }
    }

    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        response.clone().on_hover_text(tab_description(*tab));
    }

    /// Panels manage their own scroll areas.
    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        [false, false]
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

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Pos2, Rect, Vec2};
    use mips_core::IoRequest;

    /// A headless app plus the context and frame to drive it.
    struct Harness {
        ctx: egui::Context,
        frame: eframe::Frame,
        app: MipsApp,
        time: f64,
    }

    impl Harness {
        fn new() -> Self {
            let ctx = egui::Context::default();
            let app = MipsApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
            Self { ctx, frame: eframe::Frame::_new_kittest(), app, time: 0.0 }
        }

        /// Run one frame with these input events; returns the viewport commands sent.
        fn frame_with(&mut self, events: Vec<egui::Event>, edit: impl FnOnce(&mut egui::RawInput)) -> FrameOut {
            self.time += 1.0 / 60.0;
            let mut input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            edit(&mut input);
            let (app, frame) = (&mut self.app, &mut self.frame);
            eframe::App::raw_input_hook(app, &self.ctx, &mut input);
            let mut out = self.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, frame));
            out.textures_delta.clear();
            let commands = out.viewport_output.values().flat_map(|v| v.commands.iter().cloned()).collect();
            FrameOut { commands }
        }

        fn frame(&mut self) -> FrameOut {
            self.frame_with(Vec::new(), |_| {})
        }

        fn frames(&mut self, n: usize) {
            for _ in 0..n {
                self.frame();
            }
        }
    }

    struct FrameOut {
        commands: Vec<egui::ViewportCommand>,
    }

    /// Lines: 1 `.text`, 2 `main: li`, 3 `addi`, 4 comment, 5 `li $v0, 10`, 6 `syscall`.
    const PROGRAM: &str = "        .text\nmain:   li $t0, 5\n        addi $t0, $t0, 1\n        # nothing to run here\n        \
                           li $v0, 10\n        syscall\n";

    impl Harness {
        /// An app editing `src` (not assembled yet), with the welcome window closed.
        fn with_source(src: &str) -> Self {
            let mut h = Self::new();
            h.app.shell.show_welcome = false;
            h.app.shell.example_name = None;
            h.app.doc = Document::new(src.to_string(), None);
            h.frame();
            h
        }

        /// Queue an action and run the frame that handles it.
        fn act(&mut self, action: Action) {
            self.app.actions.push(action);
            self.frame();
        }

        /// Put the editor's text cursor on a line (as clicking a message does).
        fn put_cursor_on_line(&mut self, line: u32) {
            self.act(Action::GotoSource(SourceLoc::new(0, line)));
            self.frames(2);
            assert_eq!(self.app.editor_cursor().map(|(l, _)| l), Some(line), "editor cursor placed");
        }
    }

    fn key(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
    }

    #[test]
    fn title_format() {
        assert_eq!(window_title("hello.asm •"), "hello.asm • - MIPS Assembly Simulator");
    }

    #[test]
    fn panels_construct() {
        let _ = Panels::new();
    }

    #[test]
    fn starts_with_an_example_and_sets_the_title() {
        let mut h = Harness::new();
        assert!(!h.app.doc.text.is_empty());
        assert!(!h.app.doc.dirty);
        assert!(h.app.shell.show_welcome, "welcome window on first run");
        let out = h.frame();
        let title = out.commands.iter().find_map(|c| match c {
            egui::ViewportCommand::Title(t) => Some(t.clone()),
            _ => None,
        });
        assert_eq!(title, Some(window_title(&h.app.display_title())));
        assert!(h.app.shell.style_key.is_some());
        h.frames(2);
        assert_eq!(h.app.machine.status, Status::Idle, "nothing runs until the user asks");
    }

    #[test]
    fn every_window_renders() {
        let mut h = Harness::new();
        h.app.shell.show_settings = true;
        h.app.shell.show_about = true;
        h.app.shell.show_shortcuts = true;
        h.app.shell.show_welcome = true;
        h.app.actions.push(Action::ShowStatistics);
        h.app.actions.push(Action::ShowBreakpoints);
        h.app.shell.range_dialog.open_with(None, None);
        h.frames(3);
        assert!(h.app.shell.show_settings && h.app.shell.show_about && h.app.shell.show_shortcuts);
        assert!(h.app.shell.show_statistics && h.app.shell.show_breakpoints && h.app.shell.range_dialog.open);
        // The syscall dialog renders every kind of request.
        for req in [
            mips_core::IoRequest::Confirm { message: "Continue?".into() },
            mips_core::IoRequest::InputInt { message: "n =".into() },
            mips_core::IoRequest::InputString { message: "name".into(), max_len: 8 },
            mips_core::IoRequest::Message { message: "hi".into(), kind: mips_core::MessageKind::Warning },
            mips_core::IoRequest::MessageValue { message: "x = ".into(), value: "42".into() },
        ] {
            let mut dialog = SyscallDialog::default();
            let ctx = h.ctx.clone();
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {
                assert_eq!(dialog.show(&ctx, &req), None);
            });
            out.textures_delta.clear();
        }
    }

    #[test]
    fn f3_assembles_and_reports() {
        let mut h = Harness::new();
        h.frame_with(vec![key(egui::Key::F3, egui::Modifiers::NONE)], |_| {});
        h.frame();
        assert!(!h.app.log.entries.is_empty());
        let assembled = h.app.doc.assembled_revision.is_some();
        assert!(assembled || !h.app.doc.diagnostics.is_empty(), "either a program or diagnostics");
        if !assembled {
            assert!(h.app.log.entries.iter().any(|e| e.kind == LogKind::Error && e.loc.is_some()));
            assert!(docking::is_open(&h.app.dock, Tab::Messages));
        }
    }

    #[test]
    fn view_commands_change_the_dock() {
        let mut h = Harness::new();
        h.app.shell.commands.push(Command::ToggleTab(Tab::Pipeline));
        h.frame();
        assert!(!docking::is_open(&h.app.dock, Tab::Pipeline));
        h.app.shell.commands.push(Command::Act(Action::Focus(Tab::Pipeline)));
        h.frame();
        assert!(docking::is_open(&h.app.dock, Tab::Pipeline));
        h.app.shell.commands.push(Command::ToggleTab(Tab::Memory));
        h.app.shell.commands.push(Command::ResetLayout);
        h.frame();
        assert!(docking::is_open(&h.app.dock, Tab::Memory));
        h.app.actions.push(Action::ShowInMemory(0x1001_0000));
        h.app.actions.push(Action::ShowReference(RefTarget::Topic("getting-started".into())));
        h.app.actions.push(Action::GotoSource(SourceLoc::new(0, 3)));
        h.frame();
        assert!(h.app.shell.commands.is_empty() && h.app.actions.is_empty());
        let path = h.app.dock.find_tab(&Tab::Reference).unwrap();
        let leaf = h.app.dock.leaf(path.node_path()).unwrap();
        assert_eq!(leaf.tabs()[leaf.active.0], Tab::Reference);
    }

    #[test]
    fn settings_commands() {
        let mut h = Harness::new();
        let size = h.app.settings.font_size;
        h.app.shell.commands.push(Command::FontSize(FontChange::Larger));
        h.app.shell.commands.push(Command::SetTheme(crate::settings::ThemePref::Light));
        h.app.shell.commands.push(Command::SetSpeed(10));
        h.app.shell.commands.push(Command::Toggle(SettingToggle::RegNames));
        h.frames(2);
        assert_eq!(h.app.settings.font_size, size + 1.0);
        assert_eq!(h.app.settings.run_speed, 10);
        assert!(!h.app.settings.reg_names);
        assert!(!h.ctx.global_style().visuals.dark_mode, "light theme applied");
        let body = h.ctx.global_style().text_styles[&egui::TextStyle::Body].size;
        assert_eq!(body, size + 1.0);
    }

    #[test]
    fn edit_menu_commands_are_editor_requests() {
        let mut h = Harness::with_source("nop\nnop\n");
        // Behind the Text Segment the editor is not drawn: the command brings it to the front.
        docking::focus(&mut h.app.dock, Tab::TextSegment);
        h.frame();
        h.app.shell.commands.push(Command::Editor(EditorCommand::ToggleComment));
        h.frame();
        assert!(docking::is_active(&h.app.dock, Tab::Editor));
        h.frame();
        assert_eq!(h.app.doc.text, "# nop\nnop\n", "carried out by the editor, without key injection");
        assert!(h.app.doc.dirty);
        h.app.shell.commands.push(Command::Editor(EditorCommand::Undo));
        h.frames(2);
        assert_eq!(h.app.doc.text, "nop\nnop\n");
        h.app.shell.commands.push(Command::Editor(EditorCommand::Redo));
        h.frames(2);
        assert_eq!(h.app.doc.text, "# nop\nnop\n");
        // Find / Go to line open the editor's bars, whose field takes the keyboard focus.
        for cmd in [EditorCommand::Find, EditorCommand::Replace, EditorCommand::GotoLine] {
            h.ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            docking::focus(&mut h.app.dock, Tab::TextSegment);
            h.frame();
            h.app.shell.commands.push(Command::Editor(cmd));
            h.frames(3);
            assert!(docking::is_active(&h.app.dock, Tab::Editor), "{cmd:?}");
            assert!(h.ctx.memory(|m| m.focused()).is_some(), "{cmd:?} focuses its bar");
        }
    }

    #[test]
    fn editor_shortcuts_are_left_for_the_editor() {
        let mut h = Harness::with_source(PROGRAM);
        h.put_cursor_on_line(3);
        let editor_text = h.ctx.memory(|m| m.focused());
        assert!(editor_text.is_some(), "the editor has the keyboard focus");
        // Ctrl+F is not swallowed by the shell: the editor opens its find bar.
        h.frame_with(vec![key(egui::Key::F, egui::Modifiers::COMMAND)], |_| {});
        h.frames(2);
        let focused = h.ctx.memory(|m| m.focused());
        assert!(focused.is_some() && focused != editor_text, "the find field took the focus");
        // Ctrl+/ toggles the comment on the cursor line.
        h.put_cursor_on_line(3);
        h.frame_with(vec![key(egui::Key::Slash, egui::Modifiers::COMMAND)], |_| {});
        assert_eq!(h.app.doc.text.lines().nth(2).map(str::trim_start), Some("# addi $t0, $t0, 1"));
    }

    #[test]
    fn status_bar_shows_the_editor_cursor() {
        let mut h = Harness::with_source(PROGRAM);
        let (ctx, now) = (h.ctx.clone(), Instant::now());
        let state = h.app.ui_state(now);
        assert!(!state.cursor_known);
        assert_eq!(h.app.status_info(&ctx, &state).cursor, None);
        h.put_cursor_on_line(5);
        let state = h.app.ui_state(now);
        assert!(state.cursor_known, "Run to cursor becomes available");
        let (line, col) = h.app.status_info(&ctx, &state).cursor.expect("cursor shown");
        assert_eq!(line, 5);
        assert_eq!(Some((line as usize, col as usize)), h.app.panels.editor.cursor_line_col());
    }

    #[test]
    fn f9_toggles_the_editor_line_or_the_pc() {
        let mut h = Harness::with_source(PROGRAM);
        h.put_cursor_on_line(3);
        h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
        // Assembled automatically, then the breakpoint goes on line 3's instruction.
        let program = h.app.machine.program.clone().expect("assembled for the breakpoint");
        let line3 = program.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
        assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![line3]);
        // Again: removed.
        h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
        assert!(h.app.machine.breakpoints.is_empty());
        // With the Text Segment in front, F9 toggles the current instruction.
        docking::focus(&mut h.app.dock, Tab::TextSegment);
        h.frame();
        h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
        let pc = h.app.machine.cpu.pc;
        assert_ne!(pc, line3);
        assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![pc]);
        h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
        assert!(h.app.machine.breakpoints.is_empty());
        // ... or the row selected there, as its tooltips say.
        let line5 = program.first_address_for_line(SourceLoc::new(0, 5)).unwrap();
        h.app.panels.text_segment.select(line5);
        h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
        assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![line5]);
        // Back in the editor, F9 uses its cursor line again.
        h.put_cursor_on_line(3);
        h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
        let mut set: Vec<u32> = h.app.machine.breakpoints.iter().copied().collect();
        set.sort_unstable();
        assert_eq!(set, vec![line3, line5]);
    }

    /// The find, replace and go-to fields are not the code: while one of them
    /// has the focus, the cursor line (status bar, F9, Run to cursor) is still
    /// the code's caret.
    #[test]
    fn f9_with_the_find_field_focused_uses_the_code_caret() {
        let mut h = Harness::with_source(PROGRAM);
        h.put_cursor_on_line(3);
        h.frame_with(vec![key(egui::Key::F, egui::Modifiers::COMMAND)], |_| {});
        h.frames(2);
        h.frame_with(vec![egui::Event::Text("zzz".into())], |_| {});
        h.frame();
        let focused = h.ctx.memory(|m| m.focused());
        assert!(focused.is_some() && focused != Some(editor::text_id()), "typing in the find field");
        assert_eq!(h.app.editor_cursor().map(|(line, _)| line), Some(3));
        h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
        let program = h.app.machine.program.clone().expect("assembled for the breakpoint");
        let line3 = program.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
        assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![line3]);
    }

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
        h.app.shell.note = None;
        h.put_cursor_on_line(4);
        h.app.shell.commands.push(Command::RunToCursor);
        h.frame();
        assert!(!h.app.run.running);
        assert!(h.app.shell.note.as_ref().is_some_and(|n| n.text.contains("Line 4 has no instruction")));
    }

    #[test]
    fn line_breakpoints_assemble_first_and_explain_empty_lines() {
        let mut h = Harness::with_source(PROGRAM);
        assert!(h.app.machine.program.is_none());
        h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 3)));
        let program = h.app.machine.program.clone().expect("assembled automatically");
        assert_eq!(h.app.doc.assembled_revision, Some(h.app.doc.revision));
        let line3 = program.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
        assert!(h.app.machine.breakpoints.contains(&line3));
        // A comment line has no instruction: a friendly message, no breakpoint.
        h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 4)));
        assert_eq!(h.app.machine.breakpoints.len(), 1);
        let msg = "Line 4 has no instruction - breakpoints go on instructions, not labels, comments or directives.";
        let entry = h.app.log.entries.iter().find(|e| e.text == msg).expect("explained in Messages");
        assert_eq!(entry.kind, LogKind::Info);
        assert_eq!(entry.loc, Some(SourceLoc::new(0, 4)));
        // After an edit the program is reassembled first, so the new line numbers count.
        h.app.doc.text.insert_str(0, "# header\n");
        h.app.doc.mark_edited();
        h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 6)));
        assert_eq!(h.app.doc.assembled_revision, Some(h.app.doc.revision));
        let program = h.app.machine.program.clone().unwrap();
        let line6 = program.first_address_for_line(SourceLoc::new(0, 6)).unwrap();
        assert_eq!(program.text_at(line6).map(|e| e.source.as_str()), Some("li $v0, 10"));
        assert!(h.app.machine.breakpoints.contains(&line6));
        // Without auto-assemble and without a program, it only explains.
        let mut h = Harness::with_source(PROGRAM);
        h.app.settings.auto_assemble = false;
        h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 3)));
        assert!(h.app.machine.program.is_none() && h.app.machine.breakpoints.is_empty());
        assert!(h.app.log.entries.iter().any(|e| e.kind == LogKind::Info && e.text.contains("assemble the program")));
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
        docking::focus(&mut h.app.dock, Tab::Messages);
        h.frame();
        h.act(Action::Step);
        assert!(!docking::is_active(&h.app.dock, Tab::Console));
        h.act(Action::Step);
        assert_eq!(h.app.machine.pending_request(), Some(&IoRequest::ReadInt));
        assert!(docking::is_active(&h.app.dock, Tab::Console));
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(input_id), "focus requested by the shell");
        h.frame();
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(input_id));
        assert!(h.app.shell.note.as_ref().is_some_and(|n| n.text.contains("enter an integer")));
        // Running into the read.
        let mut h = Harness::with_source(SRC);
        h.app.settings.run_speed = 0;
        docking::focus(&mut h.app.dock, Tab::Pipeline);
        h.act(Action::Run);
        h.frames(2);
        assert_eq!(h.app.machine.pending_request(), Some(&IoRequest::ReadInt));
        assert!(docking::is_active(&h.app.dock, Tab::Console));
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(input_id));
    }

    #[test]
    fn assembly_errors_name_included_files() {
        let dir = std::env::temp_dir().join(format!("mips-gui-include-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.asm"), "# helpers\n        bogus $t0\n").unwrap();
        let main = dir.join("main.asm");
        let src = "        .include \"lib.asm\"\n        .text\nmain:   nop\n";
        std::fs::write(&main, src).unwrap();
        let mut h = Harness::new();
        h.app.shell.show_welcome = false;
        h.app.doc = Document::new(src.into(), Some(main));
        h.act(Action::Assemble);
        assert!(h.app.machine.program.is_none());
        let entry = h
            .app
            .log
            .entries
            .iter()
            .find(|e| e.kind == LogKind::Error && e.loc.is_some_and(|l| l.file != 0))
            .expect("an error in the included file");
        assert!(entry.text.starts_with("lib.asm:2"), "{}", entry.text);
        // Jumping to it shows the included file (read-only), at that line.
        let loc = entry.loc.unwrap();
        h.act(Action::GotoSource(loc));
        assert!(h.app.shell.include_viewer.open);
        assert_eq!(h.app.shell.include_viewer.file, loc.file);
        assert_eq!(h.app.shell.source_files[loc.file as usize].name, "lib.asm");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A main file that calls a helper in an `.include`d file.
    fn include_project(tag: &str) -> (PathBuf, Harness) {
        let dir = std::env::temp_dir().join(format!("mips-gui-include-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.asm"), "# helpers\nhelper: li $v0, 1\n        jr $ra\n").unwrap();
        let main = dir.join("main.asm");
        let src = "        .text\nmain:   jal helper\n        move $s0, $v0\n        li $v0, 10\n        syscall\n        \
                   .include \"lib.asm\"\n";
        std::fs::write(&main, src).unwrap();
        let mut h = Harness::new();
        h.app.shell.show_welcome = false;
        h.app.doc = Document::new(src.into(), Some(main));
        h.act(Action::Assemble);
        assert!(h.app.machine.program.is_some());
        (dir, h)
    }

    /// Included files can be looked at (and stepped through) without
    /// unloading the program, and editing one on disk makes it stale.
    #[test]
    fn included_files_are_shown_and_their_changes_noticed() {
        let (dir, mut h) = include_project("viewer");
        let lib = dir.join("lib.asm");
        h.act(Action::Step); // jal helper: into lib.asm
        assert_eq!(h.app.machine.source_loc_at_pc(), Some(SourceLoc::new(1, 2)));
        assert!(h.app.shell.include_viewer.open, "stepping into an included file shows it");
        assert_eq!(h.app.shell.include_viewer.file, 1);
        h.frame();
        // A breakpoint set from the viewer's gutter goes on that file's line.
        h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(1, 3)));
        let jr = h.app.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(1, 3)).unwrap();
        assert!(h.app.machine.breakpoints.contains(&jr));
        assert_eq!(h.app.machine.stats.instructions, 1, "the paused run goes on");
        // Edit lib.asm in "another editor": the program is now out of date.
        let later = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
        std::fs::write(&lib, "# helpers\nhelper: li $v0, 7\n        jr $ra\n").unwrap();
        std::fs::File::options().write(true).open(&lib).unwrap().set_modified(later).unwrap();
        h.app.shell.includes_checked_at = -10.0;
        h.frame();
        assert!(h.app.doc.needs_assemble(), "noticed without any action");
        assert!(
            h.app.log.entries.iter().any(|e| e.kind == LogKind::Warning && e.text.contains("lib.asm (an .include'd"))
        );
        // Run reassembles (auto-assemble) and runs the new helper; the breakpoint stays on its line.
        h.app.settings.run_speed = 0;
        h.act(Action::Run);
        h.frames(3);
        assert!(!h.app.doc.needs_assemble());
        assert!(!h.app.run.running);
        assert_eq!(h.app.machine.source_loc_at_pc(), Some(SourceLoc::new(1, 3)), "stopped at the kept breakpoint");
        assert_eq!(h.app.machine.cpu.reg(2), 7, "the edited helper ran");
        std::fs::remove_dir_all(&dir).unwrap();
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
        docking::focus(&mut h.app.dock, Tab::Messages);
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

    #[test]
    fn a_data_dump_never_reassembles_and_shows_the_current_memory() {
        const SRC: &str = "        .data\nx:      .word 0\n        .text\nmain:   li $t0, 0x1234abcd\n        sw $t0, x\n  \
                           li $v0, 10\n        syscall\n";
        let mut h = Harness::with_source(SRC);
        h.act(Action::Assemble);
        for _ in 0..4 {
            h.act(Action::Step); // lui, ori, lui $at, sw
        }
        assert_eq!(h.app.machine.mem.peek_u32(0x1001_0000), 0x1234_abcd);
        // Any edit, even a comment, makes the loaded program stale.
        h.app.doc.text.push_str("# a comment\n");
        h.app.doc.mark_edited();
        let executed = h.app.machine.stats.instructions;
        let ctx = h.ctx.clone();
        let dump = h.app.export_data(&ctx, ExportKind::DataDump).expect("a dump");
        assert_eq!(h.app.machine.stats.instructions, executed, "the paused run was not reset");
        assert!(h.app.doc.needs_assemble(), "not reassembled");
        let text = String::from_utf8(dump.into_bytes()).unwrap();
        assert!(text.contains("0x10010000:  cd ab 34 12"), "the value the program stored:\n{text}");
        let warning = h.app.log.entries.last().unwrap();
        assert_eq!(warning.kind, LogKind::Warning);
        assert!(
            warning.text.contains("the export shows the loaded (previously assembled) program"),
            "{}",
            warning.text
        );
    }

    /// Exporting is read-only: a listing or machine-code export of a paused,
    /// edited program uses the loaded program and keeps the run, its undo
    /// history and the Messages log (it used to reassemble and reset them).
    #[test]
    fn exports_never_reassemble_or_reset_a_paused_run() {
        let mut h = Harness::with_source(PROGRAM);
        h.act(Action::Assemble);
        for _ in 0..3 {
            h.act(Action::Step);
        }
        let before = (h.app.machine.stats.instructions, h.app.machine.cpu.pc, h.app.machine.history.len());
        h.app.log.push(LogKind::Info, "marker");
        h.app.doc.text.push_str("# a comment\n");
        h.app.doc.mark_edited();
        let ctx = h.ctx.clone();
        for kind in [ExportKind::Listing, ExportKind::TextHex, ExportKind::TextBinary, ExportKind::TextRaw] {
            h.app.export_data(&ctx, kind).expect("exported");
            let after = (h.app.machine.stats.instructions, h.app.machine.cpu.pc, h.app.machine.history.len());
            assert_eq!(after, before, "{kind:?} kept the paused run");
        }
        assert!(h.app.doc.needs_assemble(), "not reassembled");
        assert!(h.app.log.entries.iter().any(|e| e.text == "marker"), "the log was not cleared");
        let warning = h.app.log.entries.last().unwrap();
        assert!(warning.text.contains("the export uses the loaded (previously assembled) program"), "{}", warning.text);
        // With nothing loaded, the program-only exports assemble a copy without loading it.
        let mut h = Harness::with_source(PROGRAM);
        h.app.log.push(LogKind::Info, "marker");
        let ctx = h.ctx.clone();
        let hex = h.app.export_data(&ctx, ExportKind::TextHex).expect("assembled for the export");
        assert_eq!(String::from_utf8(hex.into_bytes()).unwrap().lines().count(), 4);
        assert_eq!(h.app.machine.status, Status::Idle, "nothing loaded");
        assert!(h.app.log.entries.iter().any(|e| e.text == "marker"));
        // ... but the state exports need a program that ran.
        assert!(h.app.export_data(&ctx, ExportKind::Registers).is_none());
        assert!(h.app.shell.note.as_ref().is_some_and(|n| n.text.contains("assemble (F3) and run")));
        // A source that does not assemble is reported, not loaded.
        let mut h = Harness::with_source("bogus $t0\n");
        let ctx = h.ctx.clone();
        assert!(h.app.export_data(&ctx, ExportKind::Listing).is_none());
        assert!(h.app.log.entries.iter().any(|e| e.text.contains("does not assemble")));
    }

    /// bitmap_demo draws into a 4 KB `.space` frame: the dump has every row of it.
    #[test]
    fn the_data_dump_covers_space_buffers() {
        let ex = EXAMPLES.iter().find(|e| e.file_name == "bitmap_demo.asm").expect("the example exists");
        let mut h = Harness::with_source(ex.source);
        h.app.settings.run_speed = 0;
        h.act(Action::Run);
        for _ in 0..200 {
            if h.app.machine.is_halted() {
                break;
            }
            h.frame();
        }
        assert!(h.app.machine.is_halted(), "{:?}", h.app.machine.status);
        let ctx = h.ctx.clone();
        let dump = String::from_utf8(h.app.export_data(&ctx, ExportKind::DataDump).unwrap().into_bytes()).unwrap();
        let frame = h.app.machine.program.as_ref().unwrap().symbol("frame").unwrap().addr;
        assert!(dump.contains(&format!("0x{frame:08x}:")), "the frame's first row:\n{}", &dump[..dump.len().min(800)]);
        assert!(dump.contains(&format!("0x{:08x}:", frame + 4080)), "and its last row");
        // The drawn pixels are there: the first unit is the white border.
        let first = h.app.machine.mem.peek_u32(frame);
        assert_ne!(first, 0, "the program drew into the frame");
        let bytes = first.to_le_bytes();
        let row = format!("0x{frame:08x}:  {:02x} {:02x} {:02x} {:02x}", bytes[0], bytes[1], bytes[2], bytes[3]);
        assert!(dump.contains(&row), "{row}");
        let listing = String::from_utf8(h.app.export_data(&ctx, ExportKind::Listing).unwrap().into_bytes()).unwrap();
        let label = listing.lines().find(|l| l.starts_with("# frame ")).expect("data labels are listed");
        assert!(label.contains(&format!("0x{frame:08x}  (.data)")), "{label}");
    }

    /// File › Export › Registers and Memory range read the machine as it is now.
    #[test]
    fn registers_and_memory_ranges_are_exported() {
        let mut h = Harness::with_source(PROGRAM);
        h.act(Action::Assemble);
        h.act(Action::Step);
        let ctx = h.ctx.clone();
        let regs = String::from_utf8(h.app.export_data(&ctx, ExportKind::Registers).unwrap().into_bytes()).unwrap();
        assert!(regs.contains("after 1 instruction (PC = 0x00400004)"), "{regs}");
        assert!(regs.contains("$t0       $8      0x00000005               5"), "{regs}");
        // Memory range opens its window, prefilled.
        let frame = eframe::Frame::_new_kittest();
        h.app.export(&ctx, &frame, ExportKind::MemoryRange);
        assert!(h.app.shell.range_dialog.open);
        assert!(!h.app.shell.range_dialog.start.is_empty());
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
        assert!(h.app.shell.note.as_ref().is_some_and(|n| n.text.starts_with("Returned to the caller")));
    }

    #[test]
    fn breakpoints_and_input_waits_interrupt_step_over() {
        let mut h = Harness::with_source(FACT);
        h.act(Action::Assemble);
        h.act(Action::Step);
        let mul =
            h.app.machine.program.as_ref().unwrap().text.iter().find(|e| e.source.starts_with("mul")).unwrap().addr;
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
        assert!(docking::is_active(&h.app.dock, Tab::Console));
        h.act(Action::SubmitInput("7".into()));
        run_until_stopped(&mut h);
        assert_eq!(h.app.machine.cpu.pc, 0x0040_0004, "after the jal");
        assert_eq!(h.app.machine.cpu.reg(2), 7);
    }

    #[test]
    fn breakpoints_stay_on_their_lines_through_failed_assemblies_and_restarts() {
        let mut h = Harness::with_source(PROGRAM);
        h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 3)));
        let line3 =
            |h: &Harness| h.app.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(0, 3)).unwrap();
        assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![line3(&h)]);
        // A typo that does not assemble unloads the program (it used to take the breakpoints along)...
        h.app.doc.text = h.app.doc.text.replacen("addi $t0, $t0, 1", "addx $t0, $t0, 1", 1);
        h.app.doc.mark_edited();
        h.act(Action::Assemble);
        assert!(h.app.machine.program.is_none());
        // ... fixed, and lines added further down: the breakpoint is back on its line.
        h.app.doc.text = h.app.doc.text.replacen("addx", "addi", 1) + "        nop\n";
        h.app.doc.mark_edited();
        h.act(Action::Assemble);
        let program = h.app.machine.program.clone().unwrap();
        let addi = line3(&h);
        assert_eq!(program.text_at(addi).unwrap().source, "addi $t0, $t0, 1");
        assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![addi]);
        assert!(h.app.log.entries.iter().any(|e| e.text.starts_with("1 breakpoint set again")));
        // The Breakpoints window lists it.
        h.act(Action::ShowBreakpoints);
        assert!(h.app.shell.show_breakpoints);
        // Saved with the session and restored after a restart.
        let mut storage = MemStorage::default();
        eframe::App::save(&mut h.app, &mut storage);
        let session: Session = persist::load(Some(&storage), KEY_SESSION).unwrap();
        assert_eq!(session.breakpoints, vec![SavedBreakpoint { file: None, line: 3, word: 0 }]);
        let mut h2 = Harness::new();
        h2.app.restore_session(Some(session));
        h2.act(Action::Assemble);
        assert_eq!(h2.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![addi]);
        // Clear All forgets them for good.
        h2.act(Action::ClearBreakpoints);
        h2.act(Action::Assemble);
        assert!(h2.app.machine.breakpoints.is_empty());
    }

    #[test]
    fn breakpoints_are_remembered_per_file() {
        let dir = std::env::temp_dir().join(format!("mips-gui-bp-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.asm"), dir.join("b.asm"));
        std::fs::write(&a, PROGRAM).unwrap();
        std::fs::write(&b, "main: nop\n      nop\n").unwrap();
        let mut h = Harness::new();
        h.app.shell.show_welcome = false;
        let ctx = h.ctx.clone();
        h.app.open_path(&ctx, a.clone());
        h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 5)));
        assert_eq!(h.app.machine.breakpoints.len(), 1);
        h.app.open_path(&ctx, b.clone());
        h.act(Action::Assemble);
        assert!(h.app.machine.breakpoints.is_empty(), "b.asm has none");
        h.app.open_path(&ctx, a.clone());
        h.act(Action::Assemble);
        let line5 = h.app.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(0, 5)).unwrap();
        assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![line5], "back on line 5");
        std::fs::remove_dir_all(&dir).unwrap();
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

    #[derive(Default)]
    struct MemStorage(std::collections::HashMap<String, String>);

    impl eframe::Storage for MemStorage {
        fn get_string(&self, key: &str) -> Option<String> {
            self.0.get(key).cloned()
        }
        fn set_string(&mut self, key: &str, value: String) {
            self.0.insert(key.to_string(), value);
        }
        fn remove_string(&mut self, key: &str) {
            self.0.remove(key);
        }
        fn flush(&mut self) {}
    }

    #[test]
    fn status_bar_says_when_the_program_has_ended() {
        let mut h = Harness::with_source(PROGRAM);
        let ctx = h.ctx.clone();
        h.app.settings.run_speed = 0;
        h.act(Action::Assemble);
        let state = h.app.ui_state(Instant::now());
        let info = h.app.status_info(&ctx, &state);
        assert!(matches!(&info.instruction, Some(status_bar::PcInstruction::Code(t)) if t.starts_with("addiu")));
        h.act(Action::Run);
        h.frames(2);
        assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
        let state = h.app.ui_state(Instant::now());
        let info = h.app.status_info(&ctx, &state);
        assert_eq!(info.instruction, Some(status_bar::PcInstruction::EndOfProgram));
    }

    #[test]
    fn navigation_actions_focus_the_right_tab_and_fill_nav() {
        let mut h = Harness::with_source(PROGRAM);
        let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
        let act = |h: &mut Harness, action: Action| h.app.handle_action(&ctx, &frame, action);
        act(&mut h, Action::Focus(Tab::Inspector));
        assert!(docking::is_active(&h.app.dock, Tab::Inspector));
        act(&mut h, Action::ShowInText(0x0040_0004));
        assert!(docking::is_active(&h.app.dock, Tab::TextSegment));
        assert_eq!(h.app.nav.text_addr, Some(0x0040_0004));
        act(&mut h, Action::ShowInMemory(0x1001_0000));
        assert!(docking::is_active(&h.app.dock, Tab::Memory));
        assert_eq!(h.app.nav.memory_addr, Some(0x1001_0000));
        let target = RefTarget::Topic("getting-started".into());
        act(&mut h, Action::ShowReference(target.clone()));
        assert!(docking::is_active(&h.app.dock, Tab::Reference));
        assert_eq!(h.app.nav.reference, Some(target));
        act(&mut h, Action::GotoSource(SourceLoc::new(0, 3)));
        assert!(docking::is_active(&h.app.dock, Tab::Editor));
        assert_eq!(h.app.nav.editor_line, Some(SourceLoc::new(0, 3)));
        // The shell never pins the Inspector: it keeps following the PC.
        for action in [Action::Assemble, Action::Step, Action::Step, Action::Reset, Action::StepBack] {
            act(&mut h, action);
        }
        assert!(h.app.machine.program.is_some());
        assert_eq!(h.app.nav.inspect_addr, None);
    }

    #[test]
    fn panels_manage_their_own_scrolling() {
        let mut h = Harness::new();
        let app = &mut h.app;
        let viewer = Viewer {
            panels: &mut app.panels,
            cx: PanelCtx {
                machine: &mut app.machine,
                doc: &mut app.doc,
                settings: &mut app.settings,
                log: &mut app.log,
                run: &app.run,
                nav: &mut app.nav,
                actions: &mut app.actions,
            },
        };
        for tab in Tab::ALL {
            assert_eq!(viewer.scroll_bars(&tab), [false, false], "{tab:?}");
        }
    }

    #[test]
    fn unsaved_changes_prompt_before_new_file() {
        let mut h = Harness::new();
        h.app.doc.text.push_str("\n# edited\n");
        h.app.doc.mark_edited();
        h.app.actions.push(Action::NewFile);
        h.frame();
        assert_eq!(h.app.shell.pending, Some(PendingOp::New));
        assert!(h.app.doc.text.contains("# edited"), "nothing replaced before the user answers");
        h.frame();
        let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
        h.app.resolve_prompt(&ctx, &frame, PromptChoice::Cancel);
        assert!(h.app.doc.text.contains("# edited"));
        h.app.shell.pending = Some(PendingOp::New);
        h.app.resolve_prompt(&ctx, &frame, PromptChoice::Discard);
        assert_eq!(h.app.doc.text, files::NEW_FILE_TEMPLATE);
        assert!(!h.app.doc.dirty);
        assert_eq!(h.app.shell.pending, None);
    }

    #[test]
    fn close_request_with_unsaved_changes_is_intercepted() {
        let mut h = Harness::new();
        h.app.doc.mark_edited();
        let request_close = |input: &mut egui::RawInput| {
            let info = egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() };
            input.viewports.insert(egui::ViewportId::ROOT, info);
        };
        let out = h.frame_with(Vec::new(), request_close);
        assert!(out.commands.contains(&egui::ViewportCommand::CancelClose));
        assert_eq!(h.app.shell.pending, Some(PendingOp::Exit));
        // "Don't save" lets the window close and drops the draft.
        let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
        h.app.resolve_prompt(&ctx, &frame, PromptChoice::Discard);
        assert!(h.app.shell.allow_close && h.app.shell.discard_draft);
        let out = h.frame_with(Vec::new(), request_close);
        assert!(!out.commands.contains(&egui::ViewportCommand::CancelClose));
    }

    #[test]
    fn exit_without_changes_closes_immediately() {
        let mut h = Harness::new();
        h.app.shell.commands.push(Command::Exit);
        let first = h.frame();
        assert!(h.app.shell.allow_close);
        let second = h.frame();
        let sent = |out: &FrameOut| out.commands.contains(&egui::ViewportCommand::Close);
        assert!(sent(&first) || sent(&second));
    }

    #[derive(Debug)]
    struct Dropped(PathBuf);

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }

    #[test]
    fn dropping_a_file_opens_it_and_records_it() {
        let dir = std::env::temp_dir().join(format!("mips-gui-app-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dropped.asm");
        std::fs::write(&path, "# dropped\r\nnop\r\n").unwrap();
        let mut h = Harness::new();
        let p = path.clone();
        h.frame_with(Vec::new(), move |input| input.dropped_files.push(Arc::new(Dropped(p))));
        assert_eq!(h.app.doc.path.as_deref(), Some(path.as_path()));
        assert_eq!(h.app.doc.text, "# dropped\nnop\n");
        assert_eq!(h.app.shell.line_ending, LineEnding::CrLf);
        assert_eq!(h.app.settings.recent_files.first(), Some(&path));
        assert_eq!(h.app.display_name(), "dropped.asm");
        // Saving writes the original line endings back.
        h.app.doc.text.push_str("syscall\n");
        h.app.doc.mark_edited();
        let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
        assert!(h.app.save(&ctx, &frame));
        assert_eq!(std::fs::read(&path).unwrap(), b"# dropped\r\nnop\r\nsyscall\r\n");
        assert!(!h.app.doc.dirty);
        // A missing file is reported and removed from the recent list.
        let missing = dir.join("missing.asm");
        h.app.settings.add_recent(missing.clone());
        h.app.open_path(&ctx, missing.clone());
        assert!(!h.app.settings.recent_files.contains(&missing));
        assert!(h.app.log.entries.iter().any(|e| e.kind == LogKind::Error && e.text.contains("does not exist")));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn examples_open_untitled_with_a_suggested_name() {
        let mut h = Harness::new();
        assert!(!EXAMPLES.is_empty());
        h.app.actions.push(Action::OpenExample(0));
        h.frame();
        assert_eq!(h.app.doc.text, EXAMPLES[0].source);
        assert_eq!(h.app.doc.path, None);
        assert_eq!(h.app.display_name(), EXAMPLES[0].file_name);
        // Out-of-range indices are reported, not a crash.
        h.app.shell.note = None;
        h.app.actions.push(Action::OpenExample(usize::MAX));
        h.frame();
        assert!(h.app.shell.note.is_some());
    }

    #[test]
    fn session_restore_prefers_the_draft() {
        let mut h = Harness::new();
        let draft = Session { text: Some("# draft\n".into()), dirty: true, file: None, ..Default::default() };
        h.app.restore_session(Some(draft));
        assert_eq!(h.app.doc.text, "# draft\n");
        assert!(h.app.doc.dirty);
        assert!(h.app.log.entries.iter().any(|e| e.text.contains("Restored your unsaved changes")));
        let gone = Session { file: Some(PathBuf::from("Z:/definitely/missing.asm")), ..Default::default() };
        h.app.restore_session(Some(gone));
        assert_eq!(h.app.doc.text, default_program());
        assert!(h.app.log.entries.iter().any(|e| e.kind == LogKind::Warning && e.text.contains("Could not reopen")));
    }

    #[test]
    fn idle_execution_commands_explain_themselves() {
        let mut h = Harness::new();
        h.app.settings.auto_assemble = false;
        for action in [Action::Run, Action::Step, Action::Reset, Action::StepBack, Action::SubmitInput("5".into())] {
            h.app.shell.note = None;
            h.app.actions.push(action.clone());
            h.frame();
            assert!(h.app.shell.note.is_some(), "{action:?} should explain why nothing happened");
            assert_eq!(h.app.machine.status, Status::Idle);
            assert!(!h.app.run.running);
        }
    }
}
