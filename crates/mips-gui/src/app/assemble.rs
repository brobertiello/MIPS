//! Assembling: the editor's source and the options it is assembled with, the stale-source
//! warnings, and watching `.include`d files for changes on disk.

use super::{AssembleOutcome, MipsApp};
use crate::breakpoint_list;
use crate::build_report::BuildReport;
use crate::files;
use crate::menus;
use crate::panels::LogKind;
use crate::reports;
use crate::status_bar::NoteKind;
use eframe::egui;
use mips_core::assembler::assemble_report;
use mips_core::{AsmOptions, SourceLoc, Status};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

/// How often (seconds) the `.include`d files are checked for changes on disk.
const INCLUDE_CHECK_SECS: f64 = 1.0;

impl MipsApp {
    /// The options the editor's source is assembled with.
    pub(in crate::app) fn asm_options(&self) -> AsmOptions {
        AsmOptions {
            allow_pseudo: self.settings.allow_pseudo,
            delay_slots: self.settings.machine.delay_slots,
            file_name: self.display_name(),
            base_dir: self.doc.dir(),
        }
    }

    /// Assemble the editor's source and load it. `explicit` is true for the
    /// Assemble command (F3), false when assembling automatically. Calls
    /// `on_timeline_reset` and `after_assemble` (C21); it never focuses a tab.
    pub(in crate::app) fn assemble(&mut self, ctx: &egui::Context, explicit: bool) -> bool {
        self.stop_running();
        self.sync_breakpoint_lines();
        if self.settings.clear_log_on_assemble {
            self.log.clear();
        }
        self.shell.stale_warned = false;
        let name = self.display_name();
        let base_dir = self.doc.dir();
        let opts = self.asm_options();
        let started = Instant::now();
        let mut report = assemble_report(&self.doc.text, &opts);
        let took = started.elapsed();
        self.capture_sources(&report);
        // The build report of every assembly, success or failure (WA §2.2;
        // WA-MODEL fills in its statistics and error classes).
        let program = report.program.take().map(Arc::new);
        let build = BuildReport::build(
            &report,
            program.clone(),
            took,
            self.doc.revision,
            &name,
            SystemTime::now(),
            base_dir.as_deref(),
        );
        self.doc.last_build = Some(Arc::new(build));
        // The report names every source file, including `.include`d ones, even on failure.
        let mut names: Vec<String> = report.files.iter().map(|f| f.name.clone()).collect();
        if names.is_empty() {
            names.push(name.clone());
        }
        self.shell.file_names = names.clone();
        self.shell.source_files = report.files.clone();
        self.shell.windows.include_viewer.reload();
        // Editing an included file on disk makes this assembly out of date too.
        self.doc.record_includes(report.files.iter().skip(1).filter_map(|f| f.path.clone()));
        let outcome = match program {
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
                self.machine.load(Arc::clone(&program));
                self.machine.breakpoints = breakpoint_list::to_addresses(&program, &self.shell.breakpoints.lines);
                let restored = self.machine.breakpoints.len();
                self.shell.breakpoints.addrs = self.machine.breakpoints.clone();
                self.shell.breakpoints.lines = breakpoint_list::to_lines(&program, &self.machine.breakpoints);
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
                let warning_count = warnings.len();
                self.doc.diagnostics = warnings;
                self.nav.text_addr = Some(self.machine.cpu.pc);
                self.note(ctx, NoteKind::Success, "Assembled successfully");
                AssembleOutcome { explicit, ok: true, errors: 0, warnings: warning_count, missing_include: false }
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
                let missing_include = diags.iter().any(|d| d.message.starts_with("cannot read included file"));
                let warnings = diags.len() - errors;
                self.doc.diagnostics = diags;
                let s = if errors == 1 { "" } else { "s" };
                self.note(ctx, NoteKind::Error, format!("Assembly failed: {errors} error{s} (see Messages)"));
                AssembleOutcome { explicit, ok: false, errors, warnings, missing_include }
            }
        };
        self.on_timeline_reset();
        self.after_assemble(ctx, outcome);
        outcome.ok
    }

    /// Check the source while it is typed (WA §2.3), once per frame.
    pub(in crate::app) fn tick_live_check(&mut self, ctx: &egui::Context) {
        // stub → WA-MODEL
        let _ = ctx;
    }

    /// Locate a missing `.include`d file and rewrite the directive (WA §7.3).
    pub(in crate::app) fn locate_include(&mut self, ctx: &egui::Context, loc: SourceLoc) {
        // stub → WA-MODEL
        let _ = (ctx, loc);
        self.log.push(LogKind::Info, "Locating an included file is not available yet.");
    }

    /// Look for `.include`d files changed on disk since the last assemble;
    /// say so once (from then on the program counts as out of date).
    pub(in crate::app) fn check_includes_now(&mut self) {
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
    pub(in crate::app) fn ensure_assembled(&mut self, ctx: &egui::Context) -> bool {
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

    /// Check the `.include`d files on disk about once a second while a
    /// program is loaded, so the editor's "source changed" banner and the
    /// Included file window notice edits made in another editor.
    pub(in crate::app) fn watch_includes(&mut self, ctx: &egui::Context) {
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
}
