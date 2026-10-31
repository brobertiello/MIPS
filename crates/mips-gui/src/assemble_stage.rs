//! The Assemble stage's header controls, status line and the dock-wide stale
//! strip (WA §5.2, §5.4, SS §6.3, §8.3).
//!
//! The models read the last build (`doc.last_build`, filled after every
//! assembly) and fall back to the shell's [`AsmState`] when there is none.
//! They read document fields and the shell's precomputed values, never the
//! `Document` methods; only [`stale_strip`], which draws inside a dock tab,
//! asks the document for its stale hunks.

use crate::build_report::{BuildReport, Lint, LintKind, Outcome};
use crate::commands::{AsmState, Command, UiState};
use crate::document::Document;
use crate::header::{self, HeaderAction, HeaderControl, StageHeader, StageInputs};
use crate::panels::{Action, PanelCtx};
use crate::status_bar::{StatusItem, StatusLead, StatusLine, StatusRole, status_caps};
use crate::theme::palette;
use crate::wb::button::{ButtonKind, allocate};
use crate::wb::text::{self, Weight};
use crate::wb::{Icon, Tone, TypeRole, focus, metrics};
use crate::workbench::Stage;
use crate::write_stage;
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    Align, Color32, CornerRadius, Layout, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo,
    WidgetType, pos2, vec2,
};
use mips_core::Program;
use std::path::Path;
use std::time::SystemTime;

/// What the last assembly left, for the Write and Assemble models.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildState {
    /// Nothing assembled since the document was opened.
    None,
    /// The last assembly succeeded and still matches the source. `warnings`
    /// is the Report's count (WA §2.4): the assembler's warnings plus the
    /// unused-label lints, the one number the listing strip, the header hint,
    /// the Report and the status bar show. Whether the build *looks* warned
    /// (the visual "warnings" outcome) is [`warned`]: lints alone keep the ok look.
    Ok { warnings: usize },
    /// The last assembly succeeded, but the source or an `.include`d file changed since.
    Stale,
    /// The last assembly failed; `missing` counts the includes it could not
    /// read. `warnings` is the Report's count, as for `Ok`.
    Failed { errors: usize, warnings: usize, missing: usize },
}

/// The message start of an include the assembler could not read.
const MISSING_INCLUDE: &str = "cannot read included file";

/// How many includes of `build` could not be read.
fn missing_includes(build: &BuildReport) -> usize {
    let from_messages = build.diagnostics.iter().filter(|d| d.message.starts_with(MISSING_INCLUDE)).count();
    build.include_failures.len().max(from_messages)
}

/// The state of the last assembly: from the last build when there is one,
/// else from the shell's [`AsmState`].
pub fn build_state(doc: &Document, ui: &UiState) -> BuildState {
    match &doc.last_build {
        Some(build) => {
            let errors = build.error_count();
            let warnings = report_warnings(doc, build);
            match build.outcome {
                Outcome::Failed => BuildState::Failed { errors, warnings, missing: missing_includes(build) },
                Outcome::Ok if build.revision != doc.revision || doc.includes_changed => BuildState::Stale,
                Outcome::Ok => BuildState::Ok { warnings },
            }
        }
        None => match ui.asm {
            AsmState::NotAssembled => BuildState::None,
            AsmState::Ok { warnings } => BuildState::Ok { warnings },
            AsmState::Stale { .. } => BuildState::Stale,
            AsmState::Failed { errors, warnings, missing_include } => {
                BuildState::Failed { errors, warnings, missing: usize::from(missing_include) }
            }
        },
    }
}

/// The file name of a path as written in an `.include` (its last component).
fn file_part(path: &str) -> String {
    Path::new(path).file_name().map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned())
}

/// The include names of the last build: the files it read, then the ones it could not.
fn include_names(build: &BuildReport) -> Vec<String> {
    let mut names: Vec<String> = build.files.iter().skip(1).map(|f| f.name.clone()).collect();
    if build.include_failures.is_empty() {
        for d in build.diagnostics.iter().filter(|d| d.message.starts_with(MISSING_INCLUDE)) {
            if let Some(path) = d.message.split('\'').nth(1) {
                names.push(file_part(path));
            }
        }
    } else {
        names.extend(build.include_failures.iter().map(|f| file_part(&f.path)));
    }
    names
}

/// The files item (SS §8.3): `FACT.ASM`, `FACT.ASM + MACROS.ASM`, or from three
/// files on `FACT.ASM + 2 INCLUDES`.
pub fn files_item(main: &str, includes: &[String]) -> String {
    let main = main.to_uppercase();
    match includes {
        [] => main,
        [one] => format!("{main} + {}", one.to_uppercase()),
        many => format!("{main} + {} INCLUDES", many.len()),
    }
}

/// The includes of the document: those of the last build, else the files of
/// the last assembly.
fn doc_includes(doc: &Document) -> Vec<String> {
    match &doc.last_build {
        Some(build) => include_names(build),
        None => doc
            .includes
            .iter()
            .map(|f| f.path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()))
            .collect(),
    }
}

/// The lints that go with `build`: those of its revision, or, once the
/// source has moved on (stale), those of the newer text, so the stale Report
/// keeps its warning cards (WbAssembleStale) with lines that match the
/// editor. Lints older than the build are never counted.
pub fn build_lints<'a>(doc: &'a Document, build: &BuildReport) -> &'a [Lint] {
    if doc.live.revision >= build.revision { &doc.live.lints } else { &[] }
}

/// The warnings of `build` as the Report counts them (WA §2.4): the
/// assembler's plus the unused-label lints (see [`build_lints`]).
pub fn report_warnings(doc: &Document, build: &BuildReport) -> usize {
    build.warning_count() + build_lints(doc, build).iter().filter(|l| l.kind == LintKind::UnusedLabel).count()
}

/// Whether the last assembly has the visual "warnings" outcome (WA §2.4):
/// the assembler warned. Lint warnings alone keep the ok look (board
/// WbAssemble: "0 ERRORS · 1 WARNING" under a green ● ASSEMBLED), though
/// they are counted in [`BuildState`]'s `warnings`.
pub fn warned(doc: &Document, ui: &UiState) -> bool {
    match &doc.last_build {
        Some(build) => build.warning_count() > 0,
        None => matches!(ui.asm, AsmState::Ok { warnings } if warnings > 0),
    }
}

/// `ENTRY main @ 0x00400000` (label case kept), or `ENTRY 0x00400000` without a label.
pub fn entry_item(program: &Program, start_at_main: bool) -> String {
    let entry = program.entry_point(start_at_main);
    let label = match program.symbol("main") {
        Some(main) if main.addr == entry => Some("main"),
        _ => program.label_at(entry),
    };
    match label {
        Some(label) => format!("ENTRY {label} @ 0x{entry:08x}"),
        None => format!("ENTRY 0x{entry:08x}"),
    }
}

fn control(label: &str, icon: Option<Icon>, key: Option<&str>, action: HeaderAction) -> HeaderControl {
    HeaderControl {
        label: label.to_string(),
        icon,
        key: key.map(str::to_string),
        enabled: true,
        tooltip: None,
        disabled_reason: None,
        action,
        kind: ButtonKind::Normal,
    }
}

/// Why Export dump… is off after a failed assembly (WA §5.2, verbatim).
pub const EXPORT_FAILED_REASON: &str = "Nothing to export: the program didn't assemble.";
/// Why Export dump… is off before the first assembly.
pub const EXPORT_NONE_REASON: &str = "Nothing to export yet: assemble the program first (F3).";

/// `fix 1 error first` / `fix 3 errors first`.
fn fix_hint(errors: usize) -> String {
    format!("fix {} first", header::counted(errors, "error", "errors"))
}

/// `5 warnings — they don’t block Run` / `1 warning — it doesn’t block Run`.
fn warnings_hint(warnings: usize) -> String {
    if warnings == 1 {
        "1 warning — it doesn’t block Run".to_string()
    } else {
        format!("{} — they don’t block Run", header::counted(warnings, "warning", "warnings"))
    }
}

/// The Assemble header (WA §5.2, SS §6.3): ↻ Re-assemble, Export dump… (the
/// Export menu; off when nothing built), Back to edit, and the primary with
/// its hint per outcome.
pub fn header(inputs: &StageInputs) -> StageHeader {
    let doc = inputs.doc;
    let ui = inputs.ui;
    let blank = !write_stage::assemble_available(doc);
    let auto = inputs.settings.auto_assemble;
    let state = build_state(doc, ui);
    let warned = warned(doc, ui);

    let mut assemble = match state {
        BuildState::None => control("Assemble", None, Some("F3"), HeaderAction::Cmd(Command::Act(Action::Assemble))),
        _ => control("Re-assemble", Some(Icon::Refresh), Some("F3"), HeaderAction::Cmd(Command::Act(Action::Assemble))),
    };
    assemble.tooltip = Some(write_stage::ASSEMBLE_TIP.to_string());
    if blank {
        assemble.enabled = false;
        assemble.disabled_reason = Some("Nothing to assemble yet: write some code first.".to_string());
    }
    let mut export = control("Export dump…", None, None, HeaderAction::ExportMenu);
    export.tooltip = Some("Save the machine code, data or registers to a file.".to_string());
    let export_reason = match state {
        BuildState::Failed { .. } => Some(EXPORT_FAILED_REASON),
        BuildState::None => Some(EXPORT_NONE_REASON),
        BuildState::Ok { .. } | BuildState::Stale => None,
    };
    export.enabled = export_reason.is_none();
    export.disabled_reason = export_reason.map(str::to_string);
    let mut back =
        control("Back to edit", None, None, HeaderAction::Cmd(Command::Act(Action::SwitchStage(Stage::Write))));
    back.tooltip = Some("Go back to the Write stage (Ctrl+1).".to_string());

    // Start run starts the program over when it has finished.
    let run = if ui.halted { Action::RunAgain } else { Action::Run };
    let primary = |label: &str, enabled: bool, tooltip: &str, reason: Option<&str>| HeaderControl {
        label: label.to_string(),
        icon: None,
        key: Some("F5".to_string()),
        enabled,
        tooltip: Some(tooltip.to_string()),
        disabled_reason: (!enabled).then(|| reason.unwrap_or_default().to_string()),
        action: HeaderAction::Cmd(Command::Act(run.clone())),
        kind: ButtonKind::Primary,
    };
    const START_TIP: &str = "Start run (F5): run the program until a breakpoint, input or the end.";
    let (primary, hint) = match state {
        BuildState::Ok { warnings } if warnings > 0 && warned => {
            (primary("Start run", true, START_TIP, None), Some((warnings_hint(warnings), Tone::Warn)))
        }
        BuildState::Ok { .. } => (
            primary("Start run", true, START_TIP, None),
            Some(("or Step F7 to begin one instruction at a time".to_string(), Tone::Muted)),
        ),
        BuildState::Stale if auto => (
            primary(
                "Re-assemble & run",
                true,
                "Re-assemble & run (F5): assemble the edited source, then run it.",
                None,
            ),
            Some(("running old code is not allowed".to_string(), Tone::Hi)),
        ),
        BuildState::Stale => (
            primary("Run old build", true, "Run old build (F5): run the program as it was last assembled.", None),
            Some(("auto-assemble is off — F3 re-assembles".to_string(), Tone::Hi)),
        ),
        // D18 + D22: the failed assembly kept the last good build loaded.
        BuildState::Failed { errors, .. } if inputs.kept_build_at.is_some() && !auto => (
            primary("Run old build", true, "Run old build (F5): run the last good build, which is still loaded.", None),
            Some((fix_hint(errors), Tone::Error)),
        ),
        BuildState::Failed { errors, .. } => (
            primary("Start run", false, START_TIP, Some("Fix the errors first: the program didn't assemble.")),
            Some((fix_hint(errors), Tone::Error)),
        ),
        BuildState::None if blank => (
            primary("Start run", false, START_TIP, Some("Nothing to run yet: write some code first.")),
            Some((write_stage::NOTHING_TO_ASSEMBLE.to_string(), Tone::Muted)),
        ),
        BuildState::None => (
            primary("Start run", auto || ui.loaded, START_TIP, Some("Assemble the program first (F3).")),
            Some(("press F3 to see the machine code".to_string(), Tone::Muted)),
        ),
    };
    StageHeader { controls: vec![assemble, export, back], primary, hint }
}

/// The lead of an Assemble status line.
fn lead(icon: Icon, text: impl Into<String>, role: StatusRole) -> Option<StatusLead> {
    Some(StatusLead { icon, text: text.into(), role })
}

/// `0 ERRORS · 1 WARNING`.
fn counts_item(errors: usize, warnings: usize) -> StatusItem {
    header::status_item(format!(
        "{} · {}",
        header::counted(errors, "ERROR", "ERRORS"),
        header::counted(warnings, "WARNING", "WARNINGS")
    ))
}

/// The Assemble status line (WA §5.2, SS §8.3): ● ASSEMBLED, ▲ ASSEMBLED · N
/// WARNINGS, ↻ OUT OF DATE, ✕ ASSEMBLY FAILED (with MISSING FILE for a
/// missing include) or ● NOT ASSEMBLED; a live note replaces the right text.
pub fn status(inputs: &StageInputs) -> StatusLine {
    let doc = inputs.doc;
    let build = doc.last_build.as_deref();
    let includes = doc_includes(doc);
    let files = files_item(&inputs.file_label, &includes);
    let state = build_state(doc, inputs.ui);
    let (lead, items, right) = match state {
        BuildState::Ok { warnings } => {
            let program = build.and_then(|b| b.program.as_deref()).or(inputs.machine.program.as_deref());
            // One count (R89): the lead and the counts item show the same number.
            let mut items = vec![header::status_item(files), counts_item(0, warnings)];
            if let Some(program) = program {
                items.push(header::status_item(entry_item(program, inputs.settings.machine.start_at_main)));
            }
            let lead = if warnings == 0 || !warned(doc, inputs.ui) {
                lead(Icon::Dot, "ASSEMBLED", StatusRole::Ok)
            } else {
                lead(
                    Icon::Triangle,
                    format!("ASSEMBLED · {}", header::counted(warnings, "WARNING", "WARNINGS")),
                    StatusRole::Warn,
                )
            };
            (lead, items, "READY · F5 RUN · F7 STEP".to_string())
        }
        BuildState::Stale => {
            let changed = if build.is_some_and(|b| b.revision == doc.revision) && doc.includes_changed {
                let name =
                    if includes.len() == 1 { includes[0].to_uppercase() } else { "AN INCLUDED FILE".to_string() };
                format!("{name} CHANGED ON DISK")
            } else {
                match inputs.stale_edits.filter(|&k| k > 0) {
                    Some(k) => format!(
                        "{} CHANGED ({})",
                        inputs.file_label.to_uppercase(),
                        header::counted(k, "EDIT", "EDITS")
                    ),
                    None => format!("{} CHANGED", inputs.file_label.to_uppercase()),
                }
            };
            let mut items = vec![header::status_item(changed)];
            if let Some(b) = build {
                items.push(header::status_item(format!(
                    "BUILD FROM {}",
                    header::time_label(b.when, inputs.now).to_uppercase()
                )));
            }
            let right = if inputs.settings.auto_assemble {
                "F3 RE-ASSEMBLES · F5 RE-ASSEMBLES AND RUNS"
            } else {
                "F3 RE-ASSEMBLES"
            };
            (lead(Icon::Refresh, "OUT OF DATE", StatusRole::Warn), items, right.to_string())
        }
        BuildState::Failed { missing, .. } if missing > 0 => (
            lead(Icon::Cross, "ASSEMBLY FAILED", StatusRole::Error),
            vec![header::status_item(files), header::status_item("MISSING FILE")],
            "LOCATE THE FILE OR FIX THE PATH, THEN F3".to_string(),
        ),
        BuildState::Failed { errors, warnings, .. } => (
            lead(Icon::Cross, "ASSEMBLY FAILED", StatusRole::Error),
            vec![header::status_item(files), counts_item(errors, warnings)],
            "FIX IN WRITE, THEN F3".to_string(),
        ),
        BuildState::None => {
            let right =
                if write_stage::assemble_available(doc) { "PRESS F3 TO ASSEMBLE" } else { "NOTHING TO ASSEMBLE YET" };
            (lead(Icon::Dot, "NOT ASSEMBLED", StatusRole::Fg), vec![header::status_item(files)], right.to_string())
        }
    };
    let (right, right_is_note, right_tooltip) = match inputs.note {
        Some(note) => (status_caps(&note.text), true, Some(note.text.clone())),
        None => (right, false, None),
    };
    StatusLine { lead, items, right, right_tooltip, right_is_note }
}

/// Whether the Run stage has something to show: the source is not blank and
/// the last assembly did not fail (SS §6.6; never assembled counts as runnable,
/// F5 assembles first).
pub fn run_available(doc: &Document) -> bool {
    if !write_stage::assemble_available(doc) {
        return false;
    }
    match &doc.last_build {
        Some(build) => build.outcome == Outcome::Ok,
        None => !doc.diagnostics.iter().any(|d| d.is_error()),
    }
}

/// The two texts of the stale strip (WA §5.4): `source changed since 10:42
/// (2 edits)`, or `{include} changed on disk` when only an include changed.
pub fn stale_strip_text(include_changed: Option<&str>, since: Option<&str>, edits: Option<usize>) -> String {
    if let Some(include) = include_changed {
        return format!("{include} changed on disk");
    }
    let mut text = "source changed".to_string();
    if let Some(since) = since {
        text.push_str(&format!(" since {since}"));
    }
    if let Some(k) = edits.filter(|&k| k > 0) {
        text.push_str(&format!(" ({})", header::counted(k, "edit", "edits")));
    }
    text
}

/// The label of the stale strip's chip (WA §5.4, one run of 600 text).
pub const REASSEMBLE_CHIP: &str = "Re-assemble F3";

/// The stale strip's Re-assemble chip (WA §5.4, mockup `DockAssemble`):
/// `primary_bg` with 600 text in `primary_fg`, padding 1 × 8 (17 px tall at
/// the default size, where the kit's smallest button is 22). Phosphor's
/// `primary_bg` is the strip's own green, so there it is a dark secondary box.
fn reassemble_chip(ui: &mut Ui) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let font = text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold);
    // One line, with no extra line height: the chip centres it.
    let format = TextFormat { line_height: None, ..text::format_with(font, TypeRole::Ui, Color32::PLACEHOLDER) };
    let laid = text::layout_glyphs(ui.ctx(), &[(REASSEMBLE_CHIP, format)], TextWrapping::no_max_width());
    let (rect, response) = allocate(ui, laid.size() + 2.0 * vec2(8.0, 1.0) * s, true, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, REASSEMBLE_CHIP));
    if ui.is_rect_visible(rect) {
        let kind = if p.is_phosphor() { ButtonKind::Secondary } else { ButtonKind::Primary };
        let look = kind.look(&p, true, response.hovered() || response.has_focus());
        ui.painter().rect(rect, CornerRadius::same(p.btn_radius), look.bg, look.border, StrokeKind::Inside);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, look.fg);
        focus::ring(ui, &response);
    }
    response.on_hover_text(write_stage::ASSEMBLE_TIP)
}

/// The dock-wide "Out of date" strip of the Assemble dock (WA §5.4): `hi_bg`,
/// a 1 px `label` rule below, bold **Out of date** and what changed in
/// `hi_ink`, and a Re-assemble F3 chip on the right (Action::Assemble).
/// Draws nothing unless the last build is out of date; returns whether it drew.
pub fn stale_strip(ui: &mut Ui, cx: &mut PanelCtx) -> bool {
    if build_state(cx.doc, cx.ui) != BuildState::Stale {
        return false;
    }
    let doc = &*cx.doc;
    let build = doc.last_build.as_deref();
    let now = SystemTime::now();
    let include_only = build.is_some_and(|b| b.revision == doc.revision) && doc.includes_changed;
    let include = include_only.then(|| {
        let names = doc_includes(doc);
        if names.len() == 1 { names[0].clone() } else { "an included file".to_string() }
    });
    let since = build.map(|b| header::time_label(b.when, now));
    let edits = (!include_only).then(|| doc.stale_hunks().len());
    let detail = stale_strip_text(include.as_deref(), since.as_deref(), edits);

    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = vec2(12.0, 6.0) * s;
    // The chip (one Ui line plus 1 px above and below), the padding, and the
    // 1 px rule under the padding.
    let height = text::row_height(ui, TypeRole::Ui) + 2.0 * s + 2.0 * pad.y + 1.0;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return true;
    }
    ui.painter().rect_filled(rect, 0.0, p.hi_bg);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.label));
    let inner = Rect::from_min_max(rect.min + pad, rect.max - pad - vec2(0.0, 1.0));
    // The chip on the right.
    let mut right = ui.new_child(
        UiBuilder::new().id_salt("wb-stale-strip-chip").max_rect(inner).layout(Layout::right_to_left(Align::Center)),
    );
    if reassemble_chip(&mut right).clicked() {
        cx.act(Action::Assemble);
    }
    let text_right = right.min_rect().left() - 8.0 * s;
    // Bold "Out of date", then the detail, cut with "…" before the chip.
    let title_font = text::font_weighted(ui, TypeRole::Ui, Weight::Bold);
    let title = text::layout_glyphs(
        ui.ctx(),
        &[("Out of date", text::format_with(title_font, TypeRole::Ui, Color32::PLACEHOLDER))],
        TextWrapping::no_max_width(),
    );
    let room = (text_right - inner.left() - title.size().x - 8.0 * s).max(1.0);
    let body = text::glyph_text(ui, TypeRole::Ui, &detail, Color32::PLACEHOLDER, TextWrapping::truncate_at_width(room));
    let cy = inner.center().y;
    let clip = Rect::from_min_max(rect.min, pos2(text_right.max(rect.left()), rect.max.y));
    let painter = ui.painter().with_clip_rect(clip);
    title.paint(&painter, pos2(inner.left(), cy - title.size().y / 2.0), p.hi_ink);
    body.paint(&painter, pos2(inner.left() + title.size().x + 8.0 * s, cy - body.size().y / 2.0), p.hi_ink);
    true
}

#[cfg(test)]
mod tests;
