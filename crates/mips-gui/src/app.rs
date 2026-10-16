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
use crate::breakpoints;
use crate::commands::{Command, EditorCommand, FontChange, SettingToggle, ShellWindow, UiState};
use crate::dialogs::{self, PendingOp, PromptChoice, SyscallDialog, WelcomeChoice};
use crate::docking;
use crate::document::{Document, UNTITLED};
use crate::examples::{EXAMPLES, default_program};
use crate::export::{self, ExportKind, ListingOptions};
use crate::files::{self, LineEnding};
use crate::menus::{self, MenuCtx, tab_description};
use crate::panels::{
    Action, LogKind, MessageLog, Nav, PanelCtx, RefTarget, RunInfo, Tab, bitmap, console, editor, inspector, keyboard,
    memory, messages, pipeline, reference, registers, symbols, text_segment,
};
use crate::persist::{self, KEY_SESSION, Session};
use crate::reports;
use crate::run_loop::{RunLoop, Tick, speed_label};
use crate::settings::Settings;
use crate::shortcuts::{self, ShellKey};
use crate::status_bar::{self, NOTE_SECONDS, Note, NoteKind, StatusBarInfo, StatusKind};
use crate::theme::palette_ctx;
use crate::toolbar;
use eframe::egui::{self, Id, LayerId, Rect};
use egui_dock::{DockArea, DockState, NodeIndex, Style, TabViewer};
use mips_core::{AsmOptions, Halt, Machine, MachineEvent, RunOutcome, SourceLoc, Status, StepOutcome, assemble};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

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
    /// Rect and layer of the editor tab, when it was drawn this frame.
    editor_area: Option<(Rect, LayerId)>,
    /// Id of the editor's text widget, once it has had keyboard focus.
    editor_text_id: Option<Id>,
    /// Key events to inject at the start of the next frame (Edit menu → editor).
    synthetic: Vec<egui::Event>,
    note: Option<Note>,
    /// A halt was already written to the log.
    halt_reported: bool,
    /// The machine was waiting for console input last frame.
    was_waiting: bool,
    /// Warned that the source changed since the last assemble (until the next assemble).
    stale_warned: bool,
    /// `(revision, char index)` → `(line, column)` of the editor cursor.
    cursor_cache: Option<((u64, usize), (u32, u32))>,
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
            editor_area: None,
            editor_text_id: None,
            synthetic: Vec::new(),
            note: None,
            halt_reported: false,
            was_waiting: false,
            stale_warned: false,
            cursor_cache: None,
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
                    self.doc = Document::new(src.text, Some(path.clone()));
                    self.shell.line_ending = src.line_ending;
                    self.log.push(LogKind::Info, format!("Reopened {}.", files::display_name(&path)));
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
            (Some(path), _) => files::display_name(path),
            (None, Some(example)) => example.clone(),
            (None, None) => UNTITLED.to_string(),
        }
    }

    /// Name plus a `•` when there are unsaved changes.
    fn display_title(&self) -> String {
        if self.doc.dirty { format!("{} •", self.display_name()) } else { self.display_name() }
    }

    fn note(&mut self, ctx: &egui::Context, kind: NoteKind, text: impl Into<String>) {
        let until = ctx.input(|i| i.time) + NOTE_SECONDS;
        self.shell.note = Some(Note { text: text.into(), kind, until });
    }

    fn line_ending_for_new_files() -> LineEnding {
        if cfg!(windows) { LineEnding::CrLf } else { LineEnding::Lf }
    }

    /// Replace the document, forgetting the loaded program and its breakpoints.
    fn replace_document(&mut self, doc: Document, example: Option<String>, line_ending: LineEnding) {
        self.stop_running();
        self.doc = doc;
        self.shell.example_name = example;
        self.shell.line_ending = line_ending;
        self.shell.cursor_cache = None;
        self.machine.breakpoints.clear();
        if self.machine.status != Status::Idle {
            self.machine.unload();
        }
        self.after_load();
        docking::focus(&mut self.dock, Tab::Editor);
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
                let lossy = src.lossy;
                let doc = Document::new(src.text, Some(path.clone()));
                self.replace_document(doc, None, src.line_ending);
                self.settings.add_recent(path.clone());
                let name = files::display_name(&path);
                self.log.push(LogKind::Info, format!("Opened {name} ({lines} lines). Press F3 to assemble it."));
                if lossy {
                    self.log.push(
                        LogKind::Warning,
                        format!(
                            "{name} contains bytes that are not valid UTF-8 text; they are shown as \u{FFFD}. Saving \
                             will write them that way."
                        ),
                    );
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
        let stale = self.doc.needs_assemble();
        if self.machine.program.is_none() || (stale && self.settings.auto_assemble && !self.run.running) {
            if !self.assemble(ctx, false) {
                self.note(ctx, NoteKind::Error, "Fix the assembly errors before exporting.");
                return;
            }
        } else if stale {
            self.log.push(
                LogKind::Warning,
                "The source changed since it was last assembled; the export uses the previously assembled program.",
            );
        }
        let Some(program) = self.machine.program.clone() else { return };
        let mem = &self.machine.mem;
        let read = |addr: u32| mem.peek_u8(addr);
        let result = export::export(kind, &program, &read, ListingOptions { reg_names: self.settings.reg_names });
        let data = match result {
            Ok(data) => data,
            Err(msg) => {
                self.log.push(LogKind::Warning, format!("Nothing exported: {msg}"));
                self.note(ctx, NoteKind::Warning, msg);
                return;
            }
        };
        if data.is_empty() {
            self.note(ctx, NoteKind::Warning, "There was nothing to export.");
            return;
        }
        let default_name = kind.default_file_name(&files::stem(&self.display_name()));
        let Some(path) = self
            .file_dialog(frame, (kind.filter_name(), &[kind.extension()]))
            .set_title("Export")
            .set_file_name(default_name)
            .save_file()
        else {
            return;
        };
        let path = files::with_default_extension(path, kind.extension());
        let size = data.len();
        match files::write_atomic(&path, &data.into_bytes()) {
            Ok(()) => {
                let what = kind.menu_label().trim_end_matches('…');
                let when = if kind.uses_memory() { " (memory as it is now)" } else { "" };
                self.log.push(LogKind::Success, format!("Exported {what}{when} to {} ({size} bytes).", path.display()));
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

    // ------------------------------------------------------------ assembling

    /// Assemble the editor's source and load it. `explicit` is true for the
    /// Assemble command (F3), false when assembling automatically.
    fn assemble(&mut self, ctx: &egui::Context, explicit: bool) -> bool {
        self.stop_running();
        if self.settings.clear_log_on_assemble {
            self.log.clear();
        }
        self.shell.stale_warned = false;
        let name = self.display_name();
        let base_dir = self.doc.dir();
        let opts = AsmOptions {
            allow_pseudo: self.settings.allow_pseudo,
            delay_slots: self.settings.machine.delay_slots,
            file_name: name.clone(),
            base_dir: base_dir.clone(),
        };
        match assemble(&self.doc.text, &opts) {
            Ok(program) => {
                let names: Vec<String> = program.files.iter().map(|f| f.name.clone()).collect();
                let summary = reports::assemble_success(&program, &name);
                let warnings = program.diagnostics.clone();
                let mut config = self.settings.machine.clone();
                config.working_dir = base_dir;
                self.machine.set_config(config);
                // Keep breakpoints on the same source lines, even if their addresses moved.
                let old_program = self.machine.program.clone();
                let old_breakpoints = std::mem::take(&mut self.machine.breakpoints);
                let program = Arc::new(program);
                self.machine.load(Arc::clone(&program));
                self.machine.breakpoints = breakpoints::remap(old_program.as_deref(), &program, &old_breakpoints);
                self.after_load();
                self.doc.assembled_revision = Some(self.doc.revision);
                self.log.push(LogKind::Success, summary);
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
            Err(diags) => {
                let names = if diags.iter().any(|d| d.loc.file != 0) {
                    files::include_file_names(&name, &self.doc.text, base_dir.as_deref(), &|p: &Path| {
                        files::read_source(p).ok().map(|s| s.text)
                    })
                } else {
                    vec![name.clone()]
                };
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
        // Events from the previous program are no longer relevant.
        self.machine.events.clear();
    }

    /// Make sure an up-to-date program is loaded before Run/Step.
    fn ensure_assembled(&mut self, ctx: &egui::Context) -> bool {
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
        self.stop_running();
        let pc = self.machine.cpu.pc;
        let at = self.describe_pc(pc);
        self.log.push(LogKind::Info, format!("Paused before {at}."));
        self.note(ctx, NoteKind::Info, "Paused");
        self.nav.text_addr = Some(pc);
    }

    fn step(&mut self, ctx: &egui::Context) {
        if self.run.running {
            self.pause(ctx);
            return;
        }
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
                    docking::focus(&mut self.dock, Tab::Console);
                    self.note(ctx, NoteKind::Warning, reports::input_wait_note(&req));
                }
                self.shell.runner.step_pending = true;
            }
            Status::Ready => self.do_step(ctx),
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
            StepOutcome::NeedsInput => self.shell.runner.step_pending = true,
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

    fn toggle_breakpoint_at_line(&mut self, ctx: &egui::Context, loc: SourceLoc) {
        if self.machine.program.is_none() {
            if self.settings.auto_assemble && !self.run.running {
                if !self.assemble(ctx, false) {
                    return;
                }
            } else {
                self.note(ctx, NoteKind::Warning, "Assemble the program (F3) before setting breakpoints.");
                return;
            }
        }
        let Some(program) = self.machine.program.clone() else { return };
        match program.first_address_for_line(loc) {
            Some(addr) => {
                self.toggle_breakpoint(ctx, addr);
                if self.doc.needs_assemble() && !self.shell.stale_warned {
                    self.shell.stale_warned = true;
                    self.log.push(
                        LogKind::Warning,
                        "The source changed since it was assembled, so breakpoints use the old line numbers. \
                         Press F3 to assemble your changes.",
                    );
                }
            }
            None => self.note(ctx, NoteKind::Warning, reports::no_code_on_line(loc.line)),
        }
    }

    /// F9: the editor's cursor line when the editor has focus, else the current instruction.
    fn toggle_breakpoint_here(&mut self, ctx: &egui::Context) {
        let editor_focused =
            self.shell.editor_text_id.is_some() && ctx.memory(|m| m.focused()) == self.shell.editor_text_id;
        if editor_focused && let Some((line, _)) = self.editor_cursor(ctx) {
            self.toggle_breakpoint_at_line(ctx, SourceLoc::new(0, line));
            return;
        }
        if self.machine.program.is_some() {
            self.toggle_breakpoint(ctx, self.machine.cpu.pc);
        } else {
            self.note(ctx, NoteKind::Warning, "Click a line in the editor (or assemble with F3) to set a breakpoint.");
        }
    }

    fn run_to_cursor(&mut self, ctx: &egui::Context) {
        let Some((line, _)) = self.editor_cursor(ctx) else {
            self.note(ctx, NoteKind::Warning, "Click on a line in the editor first.");
            return;
        };
        if !self.ensure_assembled(ctx) {
            return;
        }
        let addr = self.machine.program.as_ref().and_then(|p| p.first_address_for_line(SourceLoc::new(0, line)));
        match addr {
            Some(addr) => self.start_run(ctx, Some(addr)),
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
        self.machine.push_input(&files::input_for_request(request.as_ref(), text));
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
        let Tick::Ran(burst) = tick else { return };
        if burst.executed > 0 || !writes.is_empty() {
            self.run.prev_cpu = prev;
            self.run.recent_writes = writes;
            self.run.last_burst = burst.executed;
        }
        match burst.outcome {
            RunOutcome::Budget | RunOutcome::Sleep(_) | RunOutcome::NeedsInput => {}
            RunOutcome::Breakpoint(addr) => {
                self.stop_running();
                let at = self.describe_pc(addr);
                if run_to == Some(addr) && !self.machine.breakpoints.contains(&addr) {
                    self.shell.runner.paused_at_breakpoint = None;
                    self.log.push(LogKind::Info, format!("Reached {at} (run to cursor)."));
                    self.note(ctx, NoteKind::Info, "Reached the cursor line");
                } else {
                    self.log.push(LogKind::Info, format!("Paused at breakpoint {at}."));
                    self.note(ctx, NoteKind::Info, "Paused at breakpoint");
                }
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
    fn drain_events(&mut self, ctx: &egui::Context) {
        for event in self.machine.drain_events() {
            match event {
                MachineEvent::ExceptionVectored { cause, pc, message } => {
                    let text = reports::exception_message(cause, pc, &message);
                    match self.machine.program.as_ref().and_then(|p| p.text_at(pc)).map(|e| e.loc) {
                        Some(loc) => self.log.push_at(LogKind::Runtime, text, loc),
                        None => self.log.push(LogKind::Runtime, text),
                    }
                }
                MachineEvent::Halted(halt) => self.report_halt(ctx, &halt),
                MachineEvent::Info(text) => self.log.push(LogKind::Runtime, text),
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

    /// Focus the Console when the program starts waiting for console input.
    fn track_waiting(&mut self, ctx: &egui::Context) {
        let request = self.machine.pending_request().cloned();
        let waiting = request.is_some();
        if waiting
            && !self.shell.was_waiting
            && let Some(req) = request.filter(|r| r.is_console())
        {
            docking::focus(&mut self.dock, Tab::Console);
            self.note(ctx, NoteKind::Warning, reports::input_wait_note(&req));
        }
        self.shell.was_waiting = waiting;
    }

    // ------------------------------------------------------------ editor integration

    /// Line and column of the editor's text cursor, if known.
    fn editor_cursor(&mut self, ctx: &egui::Context) -> Option<(u32, u32)> {
        let id = self.shell.editor_text_id?;
        let state = egui::TextEdit::load_state(ctx, id)?;
        let index = state.cursor.char_range()?.primary.index.0;
        let key = (self.doc.revision, index);
        if let Some((k, v)) = self.shell.cursor_cache
            && k == key
        {
            return Some(v);
        }
        let value = files::line_col_at_char(&self.doc.text, index);
        self.shell.cursor_cache = Some((key, value));
        Some(value)
    }

    /// Remember the editor's text widget once it has keyboard focus.
    fn track_editor_focus(&mut self, ctx: &egui::Context) {
        let Some(id) = ctx.memory(|m| m.focused()) else { return };
        if Some(id) == self.shell.editor_text_id || egui::TextEdit::load_state(ctx, id).is_none() {
            return;
        }
        let (Some((rect, layer)), Some(resp)) = (self.shell.editor_area, ctx.read_response(id)) else { return };
        if resp.layer_id == layer && rect.intersects(resp.rect) {
            self.shell.editor_text_id = Some(id);
            self.shell.cursor_cache = None;
        }
    }

    /// Forward an Edit-menu command to the editor as its keyboard shortcut.
    fn editor_command(&mut self, ctx: &egui::Context, cmd: EditorCommand) {
        docking::focus(&mut self.dock, Tab::Editor);
        match self.shell.editor_text_id {
            Some(id) => ctx.memory_mut(|m| m.request_focus(id)),
            None if cmd.needs_text_focus() => {
                self.note(ctx, NoteKind::Info, "Click in the editor first, then try again.");
                return;
            }
            None => {}
        }
        let sc = cmd.shortcut();
        let modifiers = shortcuts::command_modifiers(ctx.os() == egui::os::OperatingSystem::Mac);
        for pressed in [true, false] {
            self.shell.synthetic.push(egui::Event::Key {
                key: sc.logical_key,
                physical_key: Some(sc.logical_key),
                pressed,
                repeat: false,
                modifiers,
            });
        }
        ctx.request_repaint();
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
            Action::StepBack => self.step_back(ctx),
            Action::Reset => self.reset(ctx),
            Action::RunTo(addr) => self.start_run(ctx, Some(addr)),
            Action::ToggleBreakpoint(addr) => self.toggle_breakpoint(ctx, addr),
            Action::ToggleBreakpointAtLine(loc) => self.toggle_breakpoint_at_line(ctx, loc),
            Action::ClearBreakpoints => {
                let n = self.machine.breakpoints.len();
                self.machine.breakpoints.clear();
                let s = if n == 1 { "" } else { "s" };
                self.note(ctx, NoteKind::Info, format!("Removed {n} breakpoint{s}"));
            }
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

    fn goto_source(&mut self, ctx: &egui::Context, loc: SourceLoc) {
        if loc.file == 0 {
            docking::focus(&mut self.dock, Tab::Editor);
            self.nav.editor_line = Some(loc);
            return;
        }
        let name = self
            .machine
            .program
            .as_ref()
            .and_then(|p| p.files.get(loc.file as usize))
            .map(|f| f.name.clone())
            .unwrap_or_else(|| "an included file".to_string());
        self.note(
            ctx,
            NoteKind::Info,
            format!("That is line {} of {name} (an .include'd file); open it with File › Open to see it.", loc.line),
        );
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
            Command::Editor(cmd) => self.editor_command(ctx, cmd),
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
            cursor_known: self.shell.editor_text_id.is_some(),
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
            instruction: if loaded {
                status_bar::current_instruction_text(&self.machine, self.settings.reg_names)
            } else {
                None
            },
            executed: self.machine.stats.instructions,
            history: self.machine.history.len(),
            history_limit: self.machine.history.limit(),
            file_title: self.display_title(),
            cursor: self.editor_cursor(ctx),
            note: self.shell.note.clone(),
        }
    }

    fn show_dock(&mut self, ui: &mut egui::Ui) {
        self.shell.editor_area = None;
        let style = Style::from_egui(ui.style().as_ref());
        let mut viewer = Viewer {
            panels: &mut self.panels,
            editor_area: &mut self.shell.editor_area,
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
            crate::settings_ui::settings_window(ctx, &mut self.shell.show_settings, &mut self.settings);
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

/// Draws each dock tab with its panel.
struct Viewer<'a> {
    panels: &'a mut Panels,
    editor_area: &'a mut Option<(Rect, LayerId)>,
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
            Tab::Editor => {
                *self.editor_area = Some((ui.max_rect(), ui.layer_id()));
                p.editor.ui(ui, cx)
            }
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
        egui::Panel::bottom("mips-status-bar").show(ui, |ui| status_bar::show(ui, &info));
        self.show_dock(ui);
        self.show_windows(&ctx, frame);
        self.paint_drop_hint(&ctx);
        self.track_editor_focus(&ctx);

        self.process(&ctx, frame);
        self.apply_settings_changes(&ctx, &settings_before);
        self.update_title(&ctx);
        self.schedule_repaint(&ctx, now);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        let session = Session::capture(
            &self.doc,
            self.shell.example_name.as_deref(),
            self.shell.line_ending,
            self.shell.discard_draft,
        );
        persist::save(storage, &self.settings, &self.dock, &session);
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        raw_input.events.append(&mut self.shell.synthetic);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Pos2, Vec2};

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
        h.frames(3);
        assert!(h.app.shell.show_settings && h.app.shell.show_about && h.app.shell.show_shortcuts);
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
    fn edit_menu_injects_editor_shortcuts() {
        let mut h = Harness::new();
        h.app.shell.commands.push(Command::Editor(EditorCommand::Find));
        h.frame();
        assert_eq!(h.app.shell.synthetic.len(), 2, "press and release queued");
        h.frame();
        assert!(h.app.shell.synthetic.is_empty(), "delivered at the start of the next frame");
        // Undo needs a focused editor; without one the user gets a hint instead.
        h.app.shell.note = None;
        h.app.shell.commands.push(Command::Editor(EditorCommand::Undo));
        h.frame();
        assert!(h.app.shell.synthetic.is_empty());
        assert!(h.app.shell.note.is_some());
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
