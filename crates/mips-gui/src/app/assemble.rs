//! Assembling: the editor's source and the options it is assembled with, the stale-source
//! warnings, and watching `.include`d files for changes on disk.

use super::{AssembleOutcome, MipsApp};
use crate::breakpoint_list;
use crate::build_report::{BuildReport, LintKind, LiveState, Outcome};
use crate::files;
use crate::lints;
use crate::live_check::LiveKey;
use crate::menus;
use crate::notify::{self as notices, NoticeAction};
use crate::panels::LogKind;
use crate::panels::editor::highlight::{TokenKind, classify_line};
use crate::panels::editor::{self, edits::TextEditOp};
use crate::panels::log::LogSource;
use crate::reports;
use crate::status_bar::NoteKind;
use eframe::egui;
use mips_core::assembler::assemble_report;
use mips_core::{AsmOptions, SourceLoc, Status};
use std::ops::Range;
use std::path::{Component, Path};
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
    ///
    /// Every assembly, success or failure, leaves its [`BuildReport`] in
    /// `doc.last_build` and its diagnostics (with the lints) in `doc.live`
    /// for this revision, so the live check does not run it again (WA §2.3,
    /// §6.1). A failed assembly keeps a program that is already loaded (D18):
    /// `doc.kept_build_at` then says when that build was made.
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
        let revision = self.doc.revision;
        let started = Instant::now();
        let mut report = assemble_report(&self.doc.text, &opts);
        let took = started.elapsed();
        let when = SystemTime::now();
        // D18: when the build that is loaded now was made (it stays if this one fails).
        let loaded_since = self.machine.program.is_some().then(|| self.loaded_build_at(when));
        let program = report.program.take().map(Arc::new);
        if program.is_some() || loaded_since.is_none() {
            self.capture_sources(&report);
        }
        let build = BuildReport::build(&report, program.clone(), took, revision, &name, when, base_dir.as_deref())
            .with_source(&self.doc.text);
        self.doc.last_build = Some(Arc::new(build));
        self.doc.set_problem_options(self.settings.live_check, self.settings.lint_hints);
        let names = lints::doc_names(&self.doc.text);
        let lints = lints::run(&self.doc.text, &names, program.as_deref(), opts.delay_slots, self.settings.lint_hints);
        // The Report counts the unused-label lints as warnings; so does the log line (R89).
        let unused_labels = lints.iter().filter(|l| l.kind == LintKind::UnusedLabel).count();
        let live = LiveState {
            revision,
            diagnostics: report.diagnostics.clone(),
            files: report.files.clone(),
            symbols: report.symbols.clone(),
            lints,
            took,
            pending: false,
        };
        let key = LiveKey { revision, opts, lints: self.settings.lint_hints };
        self.doc.set_live(live, key, when);
        // The report names every source file, including `.include`d ones, even on failure.
        let mut names: Vec<String> = report.files.iter().map(|f| f.name.clone()).collect();
        if names.is_empty() {
            names.push(name.clone());
        }
        self.shell.file_names = names.clone();
        self.shell.source_files = report.files.clone();
        self.shell.windows.include_viewer.reload();
        // Editing an included file on disk makes this assembly out of date
        // too. A failed assembly that keeps the loaded build (D18) keeps
        // watching that build's includes, so an include already seen to have
        // changed on disk still marks the kept build out of date.
        if program.is_some() || loaded_since.is_none() {
            self.doc.record_includes(report.files.iter().skip(1).filter_map(|f| f.path.clone()));
        }
        let outcome = match program {
            Some(program) => {
                let summary =
                    reports::assemble_success_with(&program, &name, program.diagnostics.len() + unused_labels);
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
                self.log.push_from(LogSource::Assemble, LogKind::Success, summary);
                if fresh && restored > 0 {
                    let s = if restored == 1 { "" } else { "s" };
                    let list = menus::BREAKPOINTS_LABEL.trim_end_matches('…');
                    self.log.push_from(
                        LogSource::Assemble,
                        LogKind::Info,
                        format!(
                            "{restored} breakpoint{s} set again on the same lines as before (Run › {list} lists them)."
                        ),
                    );
                }
                for d in &warnings {
                    self.log_at(
                        LogSource::Assemble,
                        LogKind::Warning,
                        reports::format_diagnostic(d, &names),
                        Some(d.loc),
                    );
                }
                let warning_count = warnings.len();
                // With warnings, the listing preselects the first warning's row.
                let first_warning = warnings.iter().find_map(|d| program.first_address_for_line(d.loc));
                self.doc.diagnostics = warnings;
                self.doc.assembled_text = Some(self.doc.text.as_str().into());
                self.doc.kept_build_at = None;
                self.nav.text_addr = Some(first_warning.unwrap_or(self.machine.cpu.pc));
                self.note(ctx, NoteKind::Success, "Assembled successfully");
                AssembleOutcome { explicit, ok: true, errors: 0, warnings: warning_count, missing_include: false }
            }
            None => {
                let diags = report.diagnostics;
                match loaded_since {
                    // D18: the program already loaded stays, untouched, with its
                    // breakpoints, its `assembled_revision` and its text; only
                    // the change highlights of the last step are forgotten.
                    Some(at) => {
                        self.doc.kept_build_at = Some(at);
                        self.run.prev_cpu = self.machine.cpu;
                        self.run.recent_writes.clear();
                    }
                    None => {
                        self.after_load();
                        self.doc.assembled_revision = None;
                        self.doc.assembled_text = None;
                        self.doc.kept_build_at = None;
                    }
                }
                let errors = diags.iter().filter(|d| d.is_error()).count();
                let summary = reports::assemble_failure(&name, errors, diags.len() - errors);
                self.log.push_from(LogSource::Assemble, LogKind::Error, summary);
                for d in &diags {
                    let kind = if d.is_error() { LogKind::Error } else { LogKind::Warning };
                    self.log_at(LogSource::Assemble, kind, reports::format_diagnostic(d, &names), Some(d.loc));
                }
                if let Some(first) = diags.iter().find(|d| d.is_error() && d.loc.file == 0) {
                    self.nav.editor_line = Some(first.loc);
                }
                let missing_include = diags.iter().any(|d| d.message.starts_with("cannot read included file"));
                let warnings = diags.len() - errors;
                self.doc.diagnostics = diags;
                // The "Assembly failed" card comes from `after_assemble`.
                AssembleOutcome { explicit, ok: false, errors, warnings, missing_include }
            }
        };
        self.on_timeline_reset();
        self.after_assemble(ctx, outcome);
        outcome.ok
    }

    /// When the program loaded now was built: the last successful build, or
    /// the build an earlier failed assembly kept (`fallback` when unknown).
    fn loaded_build_at(&self, fallback: SystemTime) -> SystemTime {
        match &self.doc.last_build {
            Some(b) if b.outcome == Outcome::Ok => b.when,
            _ => self.doc.kept_build_at.unwrap_or(fallback),
        }
    }

    /// Check the source while it is typed (WA §2.3), once per frame: the
    /// document's live checker assembles it on a worker thread 350 ms after
    /// the last edit (not while the program runs, and not when
    /// `settings.live_check` is off).
    pub(in crate::app) fn tick_live_check(&mut self, ctx: &egui::Context) {
        self.doc.set_problem_options(self.settings.live_check, self.settings.lint_hints);
        let enabled = self.settings.live_check && !self.run.running;
        let opts = self.asm_options();
        let now = ctx.input(|i| i.time);
        if let Some(after) = self.doc.tick_live_check(&opts, enabled, now) {
            ctx.request_repaint_after(after);
        }
    }

    /// Locate a missing `.include`d file and rewrite the directive (WA §7.3):
    /// an open-file dialog in the document's folder, then [`Self::relink_include`].
    pub(in crate::app) fn locate_include(&mut self, ctx: &egui::Context, loc: SourceLoc) {
        if loc.file != 0 {
            let name = self.shell.file_names.get(usize::from(loc.file)).cloned().unwrap_or_default();
            let text = format!("That .include is on line {} of {name}: open {name} to change its path.", loc.line);
            self.log_at(LogSource::Assemble, LogKind::Info, text, Some(loc));
            return;
        }
        let mut dialog = rfd::FileDialog::new()
            .add_filter(files::ASM_FILTER_NAME, &files::ASM_EXTENSIONS)
            .add_filter("All files", &["*"])
            .set_title("Locate the included file");
        if let Some(dir) = self.doc.dir().filter(|d| d.is_dir()) {
            dialog = dialog.set_directory(dir);
        }
        if let Some(path) = dialog.pick_file() {
            self.relink_include(ctx, loc, &path);
        }
    }

    /// Point the `.include` on line `loc.line` of the document at `picked`:
    /// the path relative to the document's folder, with forward slashes (the
    /// absolute path while the document is untitled), as one undo step; then
    /// assemble again. Returns whether the line was changed.
    pub(in crate::app) fn relink_include(&mut self, ctx: &egui::Context, loc: SourceLoc, picked: &Path) -> bool {
        let line = loc.line;
        let span =
            (line as usize).checked_sub(1).and_then(|i| self.doc.text.split('\n').nth(i)).and_then(include_path_span);
        let Some(chars) = span else {
            let text = format!("Line {line} has no .include \"\u{2026}\" to update.");
            self.log_at(LogSource::Edit, LogKind::Warning, text, Some(loc));
            return false;
        };
        let dir = self.doc.dir();
        let rel = match &dir {
            Some(dir) => relative_path(dir, picked),
            None => forward_slashes(picked),
        };
        let op = TextEditOp { line, chars, replacement: rel.clone() };
        if editor::edits::apply_edits(ctx, &mut self.doc, &[op]).is_none() {
            return false;
        }
        // Assembling may clear the log first, so the note comes after it.
        self.assemble(ctx, true);
        let text = format!("Updated the .include on line {line} to \u{201c}{rel}\u{201d}.");
        self.log_at(LogSource::Edit, LogKind::Info, text, Some(loc));
        if dir.is_none() {
            self.log.push_from(LogSource::Edit, LogKind::Info, "Save the program to use a relative path.");
        }
        true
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
            self.log.push_from(
                LogSource::Assemble,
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
            // A card whose Assemble does what the text asks (WN §4.1).
            let text = "Nothing to run yet: press F3 to assemble the program.";
            let notice = notices::classify(NoteKind::Warning, text).toast().action(NoticeAction::Assemble);
            self.notify(ctx, notice);
            return false;
        }
        if self.doc.needs_assemble() && !self.shell.stale_warned {
            self.shell.stale_warned = true;
            self.log.push_from(
                LogSource::Assemble,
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

/// Character range of the path inside the quotes of a `.include "…"` line.
fn include_path_span(line: &str) -> Option<Range<usize>> {
    let tokens = classify_line(line, None);
    let mut sig = tokens.iter().filter(|t| !matches!(t.kind, TokenKind::Whitespace | TokenKind::Comment));
    sig.by_ref().find(|t| t.kind == TokenKind::Directive && line[t.range.clone()].eq_ignore_ascii_case(".include"))?;
    let lit = sig.next().filter(|t| t.kind == TokenKind::String)?;
    let text = &line[lit.range.clone()];
    let end = if text.len() >= 2 && text.ends_with('"') { lit.range.end - 1 } else { lit.range.end };
    let to_char = |b: usize| line[..b].chars().count();
    Some(to_char(lit.range.start + 1)..to_char(end))
}

/// `path` with forward slashes.
fn forward_slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// `target` relative to the folder `base`, with forward slashes (`../lib/x.asm`);
/// the absolute path when they share no root (another drive).
fn relative_path(base: &Path, target: &Path) -> String {
    let b: Vec<Component> = base.components().collect();
    let t: Vec<Component> = target.components().collect();
    if b.first() != t.first() {
        return forward_slashes(target);
    }
    let common = b.iter().zip(&t).take_while(|(x, y)| x == y).count();
    let ups = (common..b.len()).map(|_| "..".to_string());
    let downs = t[common..].iter().map(|c| c.as_os_str().to_string_lossy().into_owned());
    ups.chain(downs).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn include_paths_are_found_inside_the_quotes() {
        assert_eq!(include_path_span("        .include \"macros.asm\"  # helpers"), Some(18..28));
        assert_eq!(include_path_span(".INCLUDE \"a b.asm\""), Some(10..17));
        assert_eq!(include_path_span("lbl: .include \"x\""), Some(15..16));
        assert_eq!(include_path_span("        nop"), None);
        assert_eq!(include_path_span("# .include \"x\""), None);
    }

    #[test]
    fn relative_paths_use_forward_slashes() {
        let root = std::env::temp_dir();
        let base = root.join("proj");
        assert_eq!(relative_path(&base, &base.join("macros.asm")), "macros.asm");
        assert_eq!(relative_path(&base, &base.join("lib").join("m.asm")), "lib/m.asm");
        assert_eq!(relative_path(&base, &root.join("other").join("m.asm")), "../other/m.asm");
    }

    /// The non-ASCII characters of the Locate-file log lines are drawable (PLAN §0 rule 5).
    #[test]
    fn log_line_glyphs_are_drawable() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let texts = [
            "Updated the .include on line 1 to \u{201c}lib/m.asm\u{201d}.",
            "Line 3 has no .include \"\u{2026}\" to update.",
        ];
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            for text in texts {
                for ch in crate::wb::text::missing_glyphs(&ctx, &family, text) {
                    assert!(crate::wb::icons::glyph_icon(ch).is_some(), "{ch:?} in {text:?} cannot be drawn");
                }
            }
        }
    }
}
