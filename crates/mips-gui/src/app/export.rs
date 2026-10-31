//! File › Export: the export sheet's events, the export flow and saving an
//! export (WN §14.2).
//!
//! Every export opens the preview sheet first (`Command::Export`, the Export
//! menu and `Action::OpenExportSheet` route to `ExportSheet::open`). The
//! sheet previews through `export::export_machine`, the same path
//! [`MipsApp::export_data`] takes, so the saved file is the previewed one;
//! its Save… runs today's Save dialog with the name chosen in the sheet.

use super::MipsApp;
use crate::export::{self, ExportData, ExportKind, ListingOptions};
use crate::export_sheet::ExportSheetEvent;
use crate::files;
use crate::notify::{NoticeBuilder, NoticeKind};
use crate::panels::log::LogSource;
use crate::panels::{Action, LogKind};
use crate::range_dialog::{self, RangeRequest};
use crate::reports;
use crate::run_loop::group_thousands;
use crate::status_bar::NoteKind;
use eframe::egui;
use mips_core::Program;
use mips_core::assembler::assemble_report;
use std::path::PathBuf;
use std::sync::Arc;

/// Where and how an export is saved.
#[derive(Clone, Debug)]
pub struct ExportTarget {
    /// For the log: "Data segment dump (as it is now)".
    what: String,
    filter: &'static str,
    extension: &'static str,
    /// Suggested file name.
    file_name: String,
}

impl ExportTarget {
    /// The target of the export `kind`, suggesting `file_name`.
    pub fn for_kind(kind: ExportKind, file_name: String) -> Self {
        let what = kind.menu_label().trim_end_matches('…').to_string();
        Self {
            what: if kind.uses_machine_state() { format!("{what} (as it is now)") } else { what },
            filter: kind.filter_name(),
            extension: kind.extension(),
            file_name,
        }
    }
}

impl MipsApp {
    /// What the user did in the export sheet (`app/windows.rs` forwards it
    /// here): Save… runs the Save dialog with the sheet's file name, Choose
    /// range… opens the Memory range window, Assemble F3 assembles (the sheet
    /// stays open and previews the new program), Cancel does nothing.
    pub(in crate::app) fn handle_export_event(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        ev: ExportSheetEvent,
    ) {
        match ev {
            ExportSheetEvent::Save { kind, file_name } => self.export_as(ctx, frame, kind, Some(file_name)),
            ExportSheetEvent::ChooseRange => self.export_as(ctx, frame, ExportKind::MemoryRange, None),
            ExportSheetEvent::Assemble => self.actions.push(Action::Assemble),
            ExportSheetEvent::Cancel => {}
        }
    }

    /// Export `kind`, suggesting `file_name` (or the default) in the save dialog;
    /// a memory range asks for the range first.
    pub(in crate::app) fn export_as(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        kind: ExportKind,
        file_name: Option<String>,
    ) {
        if kind == ExportKind::MemoryRange {
            if self.machine.program.is_none() {
                self.note(ctx, NoteKind::Warning, "Nothing to export yet: assemble (F3) and run the program first.");
                return;
            }
            let program = self.machine.program.clone();
            self.shell.windows.range_dialog.open_with(self.nav.memory_view, program.as_deref());
            return;
        }
        let Some(data) = self.export_data(ctx, kind) else { return };
        let file_name = file_name.unwrap_or_else(|| kind.default_file_name(&files::stem(&self.display_name())));
        let target = ExportTarget::for_kind(kind, file_name);
        self.save_export(ctx, frame, target, data);
    }

    /// File › Export › Memory range…, once the range is chosen.
    pub(in crate::app) fn export_range(&mut self, ctx: &egui::Context, frame: &eframe::Frame, req: RangeRequest) {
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
            self.log.push_from(LogSource::File, LogKind::Warning, reports::stale_export_warning(true));
        }
        let target = ExportTarget {
            what: format!("memory 0x{:08x}-0x{:08x} (as it is now)", req.start, req.end - 1),
            filter: req.format.filter_name(),
            extension: req.format.extension(),
            // The name the range window previews (R76).
            file_name: range_dialog::preview_file_name(&self.display_name(), req.start, req.format),
        };
        self.save_export(ctx, frame, target, data);
    }

    /// Ask where to save an export and write it.
    pub(in crate::app) fn save_export(
        &mut self,
        ctx: &egui::Context,
        frame: &eframe::Frame,
        target: ExportTarget,
        data: ExportData,
    ) {
        let Some(path) = self
            .file_dialog(frame, (target.filter, &[target.extension]))
            .set_title("Export")
            .set_file_name(&target.file_name)
            .save_file()
        else {
            return;
        };
        self.write_export(ctx, path, &target, data);
    }

    /// Write an export to `path` (its extension appended when missing), with
    /// the Messages entry and the note of success or failure.
    pub(in crate::app) fn write_export(
        &mut self,
        ctx: &egui::Context,
        path: PathBuf,
        target: &ExportTarget,
        data: ExportData,
    ) {
        let path = files::with_default_extension(path, target.extension);
        let size = data.len();
        match files::write_atomic(&path, &data.into_bytes()) {
            Ok(()) => {
                let what = &target.what;
                let text = format!("Exported {what} to {} ({size} bytes).", path.display());
                self.log.push_from(LogSource::File, LogKind::Success, text);
                // WN §4.3: "Exported fact_text.hex" + "342 bytes".
                let title = format!("Exported {}", files::display_name(&path));
                let bytes = format!("{} byte{}", group_thousands(size as u64), if size == 1 { "" } else { "s" });
                self.notify(ctx, NoticeBuilder::new(NoticeKind::Success, title).detail(bytes).toast());
            }
            Err(e) => {
                self.log.push_from(
                    LogSource::File,
                    LogKind::Error,
                    format!("Could not write {}: {}.", path.display(), files::describe_io_error(&e)),
                );
                self.note(ctx, NoteKind::Error, "Export failed - see Messages");
            }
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
    pub(in crate::app) fn export_data(&mut self, ctx: &egui::Context, kind: ExportKind) -> Option<ExportData> {
        let program: Arc<Program> = match self.machine.program.clone() {
            Some(program) => {
                self.check_includes_now();
                if self.doc.needs_assemble() {
                    let warning = reports::stale_export_warning(kind.uses_machine_state());
                    self.log.push_from(LogSource::File, LogKind::Warning, warning);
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
                    self.log.push_from(LogSource::File, LogKind::Warning, msg);
                    self.note(ctx, NoteKind::Error, "Fix the assembly errors before exporting.");
                    return None;
                }
            },
        };
        let opts = ListingOptions { reg_names: self.settings.reg_names };
        let result = export::export_machine(kind, &program, &self.machine, opts);
        match result {
            Ok(data) if data.is_empty() => {
                self.note(ctx, NoteKind::Warning, "There was nothing to export.");
                None
            }
            Ok(data) => Some(data),
            Err(msg) => {
                self.log.push_from(LogSource::File, LogKind::Warning, format!("Nothing exported: {msg}"));
                self.note(ctx, NoteKind::Warning, msg);
                None
            }
        }
    }
}
