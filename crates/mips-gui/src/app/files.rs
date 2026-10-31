//! Documents and files: new, open, save, save as, examples, recent files, session restore,
//! loading a program, the close request and dropped files.

use super::MipsApp;
use crate::dialogs::{PendingOp, PromptChoice, reopen_failed_notice, restored_draft_notice};
use crate::document::{Document, UNTITLED};
use crate::examples::{EXAMPLES, default_program};
use crate::files::{self, LineEnding, SourceText};
use crate::panels::log::LogSource;
use crate::panels::{Action, LogKind, Tab};
use crate::persist::Session;
use crate::status_bar::NoteKind;
use crate::theme::palette_ctx;
use crate::wb::text::{self as wb_text, TypeRole};
use eframe::egui::{self, Id, LayerId};
use mips_core::Status;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// The text over the window while a file is dragged over it.
pub const DROP_HINT: &str = "Drop an assembly file to open it";

/// File-dialog filter for assembly sources.
const ASM_FILTER: (&str, &[&str]) = (files::ASM_FILTER_NAME, &files::ASM_EXTENSIONS);

/// A document for a file just read from disk: how it was stored (WA §2.1,
/// WA-25) and, as its saved state, the text and the time it was opened.
fn opened_document(src: SourceText, path: PathBuf) -> Document {
    let now = SystemTime::now();
    let mut doc = Document::new(src.text, Some(path));
    doc.encoding = src.encoding;
    doc.lossy = src.lossy;
    doc.crlf = src.line_ending == LineEnding::CrLf;
    doc.opened_at = Some(now);
    doc.mark_saved(now);
    doc
}

impl MipsApp {
    /// Bring back the last session's document (WN §4.4, SS §9.5): a draft
    /// (with the card "Restored your unsaved draft of **{name}** from
    /// {hh:mm} …"), or the file it had open (a file that cannot be read gives
    /// the card "Couldn’t reopen **{path}** …", and a file that is gone also
    /// leaves Recent). The cards are pushed now; while Welcome covers them
    /// their timers wait (`toasts_covered`), so their 10 s start when it closes.
    pub(in crate::app) fn restore_session(&mut self, session: Option<Session>) {
        let Some(s) = session else {
            self.load_default_program();
            self.log.push(LogKind::Info, "Welcome! Press F3 to assemble the program in the editor, then F5 to run it.");
            return;
        };
        self.shell.line_ending = s.line_ending;
        if let Some(text) = s.text.clone() {
            let name = s
                .file
                .as_deref()
                .map(files::display_name)
                .or_else(|| s.example_name.clone())
                .unwrap_or_else(|| UNTITLED.to_string());
            // A draft: not on disk (untitled) or with unsaved changes, so its
            // saved text is unknown (WA §9).
            self.doc = Document::new(text, s.file.clone());
            self.doc.dirty = s.dirty;
            self.doc.opened_at = Some(SystemTime::now());
            self.doc.crlf = s.line_ending == LineEnding::CrLf;
            self.shell.example_name = s.example_name.clone();
            if s.dirty {
                self.log.push_from(
                    LogSource::File,
                    LogKind::Info,
                    format!("Restored your unsaved changes to {name} from the last session."),
                );
                let time = s.draft_at.and_then(crate::clock::hh_mm);
                self.shell.notifier.push(0.0, restored_draft_notice(&name, time));
            }
        } else if let Some(path) = s.file.clone() {
            match files::read_source(&path) {
                Ok(src) => {
                    let name = files::display_name(&path);
                    let warning = src.open_warning(&name);
                    self.shell.line_ending = src.line_ending;
                    self.doc = opened_document(src, path.clone());
                    self.log.push_from(LogSource::File, LogKind::Info, format!("Reopened {name}."));
                    if let Some(warning) = warning {
                        self.log.push_from(LogSource::File, LogKind::Warning, warning);
                    }
                }
                Err(e) => {
                    let why = files::describe_io_error(&e);
                    self.log.push_from(
                        LogSource::File,
                        LogKind::Warning,
                        format!("Could not reopen {}: {why}.", path.display()),
                    );
                    let shown = path.display().to_string();
                    let gone = e.kind() == std::io::ErrorKind::NotFound;
                    if gone {
                        self.settings.recent_files.retain(|p| p != &path);
                    }
                    self.shell.notifier.push(0.0, reopen_failed_notice(&shown, (!gone).then_some(why.as_str())));
                    self.load_default_program();
                }
            }
        } else {
            self.load_default_program();
        }
        // Breakpoints come back on their lines after the first assemble.
        self.breakpoints_from_session(&s);
    }

    pub(in crate::app) fn load_default_program(&mut self) {
        let source = default_program();
        self.doc = Document::new(source.to_string(), None);
        self.shell.example_name = EXAMPLES.iter().find(|e| e.source == source).map(|e| e.file_name.to_string());
        self.shell.line_ending = LineEnding::default();
    }

    pub(in crate::app) fn line_ending_for_new_files() -> LineEnding {
        if cfg!(windows) { LineEnding::CrLf } else { LineEnding::Lf }
    }

    /// Replace the document, forgetting the loaded program. Its breakpoints
    /// are remembered for its file, and the new file's remembered ones come
    /// back (on their lines) once it is assembled.
    pub(in crate::app) fn replace_document(&mut self, doc: Document, example: Option<String>, line_ending: LineEnding) {
        self.stop_running();
        self.remember_breakpoints();
        // Another document: the old one's sticky "Assembly failed" card goes (R44).
        if let Some(id) = self.shell.asm_failed_notice.take() {
            self.shell.notifier.dismiss(id);
        }
        self.doc = doc;
        self.doc.crlf = line_ending == LineEnding::CrLf;
        self.shell.example_name = example;
        self.shell.line_ending = line_ending;
        self.shell.file_names.clear();
        self.shell.source_files.clear();
        self.shell.windows.include_viewer.open = false;
        self.shell.windows.include_viewer.reload();
        self.machine.breakpoints.clear();
        self.shell.breakpoints.addrs.clear();
        self.shell.breakpoints.lines = self.doc.path.as_deref().map(|p| self.shell.bp_store.get(p)).unwrap_or_default();
        // The new file's disabled breakpoints at once, not at the next sync (R76).
        let disabled = self.doc.path.as_deref().map(|p| self.shell.bp_store.get_disabled(p)).unwrap_or_default();
        self.shell.breakpoints.adopt(self.doc.id, disabled);
        if self.machine.status != Status::Idle {
            self.machine.unload();
        }
        self.after_load();
        self.on_timeline_reset();
        self.workbench.focus(Tab::Editor);
    }

    pub(in crate::app) fn new_document(&mut self, ctx: &egui::Context) {
        // An empty document: the editor offers the template (Blank program) and the other
        // starting points in its start chooser (WA §3.3.9).
        let doc = Document::new(String::new(), None);
        self.replace_document(doc, None, Self::line_ending_for_new_files());
        self.log.push_from(
            LogSource::File,
            LogKind::Info,
            "Created a new program. Write your code below 'main:', then press F3 to assemble.",
        );
        self.note(ctx, NoteKind::Info, "New file");
    }

    pub(in crate::app) fn open_path(&mut self, ctx: &egui::Context, path: PathBuf) {
        match files::read_source(&path) {
            Ok(src) => {
                let lines = src.text.lines().count();
                let name = files::display_name(&path);
                let warning = src.open_warning(&name);
                let line_ending = src.line_ending;
                let doc = opened_document(src, path.clone());
                self.replace_document(doc, None, line_ending);
                self.settings.add_recent(path.clone());
                let text = format!("Opened {name} ({lines} lines). Press F3 to assemble it.");
                self.log.push_from(LogSource::File, LogKind::Info, text);
                if let Some(warning) = warning {
                    self.log.push_from(LogSource::File, LogKind::Warning, warning);
                }
                self.note(ctx, NoteKind::Success, format!("Opened {name}"));
            }
            Err(e) => {
                let why = files::describe_io_error(&e);
                self.log.push_from(
                    LogSource::File,
                    LogKind::Error,
                    format!("Could not open {}: {why}.", path.display()),
                );
                self.note(ctx, NoteKind::Error, format!("Could not open {}", files::display_name(&path)));
                if e.kind() == std::io::ErrorKind::NotFound {
                    self.settings.recent_files.retain(|p| p != &path);
                }
            }
        }
    }

    pub(in crate::app) fn open_example(&mut self, ctx: &egui::Context, index: usize) {
        let Some(ex) = EXAMPLES.get(index) else {
            self.note(ctx, NoteKind::Error, "That example does not exist.");
            return;
        };
        let mut doc = Document::new(ex.source.to_string(), None);
        doc.opened_at = Some(SystemTime::now());
        self.replace_document(doc, Some(ex.file_name.to_string()), Self::line_ending_for_new_files());
        self.log.push_from(
            LogSource::File,
            LogKind::Info,
            format!("Opened the example \"{}\": {} Press F3 to assemble it and F5 to run.", ex.title, ex.description),
        );
        self.note(ctx, NoteKind::Success, format!("Example: {}", ex.title));
    }

    /// A file dialog over the main window, starting in the document's folder,
    /// with `filter` as the default file type.
    pub(in crate::app) fn file_dialog(&self, frame: &eframe::Frame, filter: (&str, &[&str])) -> rfd::FileDialog {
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
    pub(in crate::app) fn request_file_op(&mut self, ctx: &egui::Context, frame: &eframe::Frame, op: PendingOp) {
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
            self.shell.windows.pending = Some(op);
        } else {
            self.perform_file_op(ctx, frame, op);
        }
    }

    pub(in crate::app) fn perform_file_op(&mut self, ctx: &egui::Context, frame: &eframe::Frame, op: PendingOp) {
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

    pub(in crate::app) fn resolve_prompt(&mut self, ctx: &egui::Context, frame: &eframe::Frame, choice: PromptChoice) {
        let Some(op) = self.shell.windows.pending.take() else { return };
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

    pub(in crate::app) fn write_document(&mut self, ctx: &egui::Context, path: &Path) -> bool {
        match files::write_source(path, &self.doc.text, self.shell.line_ending) {
            Ok(()) => {
                // Saving always writes UTF-8 (WA §9), with the file's line endings.
                self.doc.mark_saved(SystemTime::now());
                self.doc.encoding = mips_core::syscalls::TextEncoding::Utf8;
                self.doc.lossy = false;
                self.doc.crlf = self.shell.line_ending == LineEnding::CrLf;
                self.settings.add_recent(path.to_path_buf());
                let name = files::display_name(path);
                self.log.push_from(LogSource::File, LogKind::Success, format!("Saved {name}."));
                self.note(ctx, NoteKind::Success, format!("Saved {name}"));
                true
            }
            Err(e) => {
                self.log.push_from(
                    LogSource::File,
                    LogKind::Error,
                    format!("Could not save {}: {}.", path.display(), files::describe_io_error(&e)),
                );
                self.note(ctx, NoteKind::Error, "Save failed - see Messages");
                self.workbench.focus(Tab::Messages);
                false
            }
        }
    }

    /// Save to the document's file (asking for a name if it has none). Returns true if saved.
    pub(in crate::app) fn save(&mut self, ctx: &egui::Context, frame: &eframe::Frame) -> bool {
        match self.doc.path.clone() {
            Some(path) => self.write_document(ctx, &path),
            None => self.save_as(ctx, frame),
        }
    }

    /// Save under a new name. Returns true if saved.
    pub(in crate::app) fn save_as(&mut self, ctx: &egui::Context, frame: &eframe::Frame) -> bool {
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

    /// Reset shell run state after a program was loaded, reset or unloaded.
    pub(in crate::app) fn after_load(&mut self) {
        self.shell.runner.clear();
        self.run.running = false;
        self.run.prev_cpu = self.machine.cpu;
        self.run.recent_writes.clear();
        self.run.last_burst = 0;
        self.shell.windows.syscall_dialog.reset();
        self.shell.halt_reported = false;
        self.shell.was_waiting = false;
        self.shell.last_stop_file = None;
        // What the program received in $a0/$a1 (Settings › Program arguments).
        self.shell.loaded_args =
            (self.machine.status != Status::Idle).then(|| self.machine.config.program_args.clone());
        // Events from the previous program are no longer relevant.
        self.machine.events.clear();
        // Breakpoint hits count since the last load, assembly or Reset (D12).
        self.shell.breakpoints.clear_hits();
        self.shell.loads += 1;
    }

    pub(in crate::app) fn handle_close_request(&mut self, ctx: &egui::Context) {
        if !ctx.input(|i| i.viewport().close_requested()) || self.shell.allow_close {
            return;
        }
        if self.doc.dirty {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.shell.windows.pending = Some(PendingOp::Exit);
        }
    }

    pub(in crate::app) fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if dropped.is_empty() {
            return;
        }
        let path = dropped.iter().find(|p| files::is_asm_path(p)).or_else(|| dropped.first()).cloned();
        if let Some(path) = path {
            self.actions.push(Action::OpenPath(path));
        }
    }

    /// While a file is dragged over the window: the canvas tint over
    /// everything (modals included) and the hint in `accent` (SS §13).
    pub(in crate::app) fn paint_drop_hint(&self, ctx: &egui::Context) {
        if ctx.input(|i| i.raw.hovered_files.is_empty()) {
            return;
        }
        let p = palette_ctx(ctx);
        let rect = ctx.content_rect();
        let painter = ctx.layer_painter(LayerId::new(egui::Order::Debug, Id::new("mips-drop-hint")));
        painter.rect_filled(rect, 0.0, p.canvas.gamma_multiply(0.9));
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            DROP_HINT,
            wb_text::font_ctx(ctx, TypeRole::H1),
            p.accent,
        );
    }
}
