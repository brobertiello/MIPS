//! Assemble dock Report tab: the build report (WA §5.4.1, PLAN D18).
//!
//! [`ReportModel`] is pure: it turns `doc.last_build` (plus the unused-label
//! lints of the same revision and whether the build is out of date) into the
//! status card, the 3 × 2 stats grid, the instruction mix, the message cards
//! and the call to action. [`ReportPanel::ui`] draws it under the dock-wide
//! stale strip, with the CTA row pinned to the bottom.

#[cfg(test)]
pub mod tests;

#[cfg(test)]
mod shots;

use super::{Action, BadgeMark, PanelCtx, TabBadge};
use crate::assemble_stage::{self, BuildState, EXPORT_FAILED_REASON};
use crate::build_report::{BuildReport, ErrorKind, Lint, LintKind, MixKind, Outcome};
use crate::clock;
use crate::header::counted;
use crate::reports;
use crate::run_loop::group_thousands;
use crate::theme::{Palette, palette};
use crate::wb::button::allocate;
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{self, Icon, Tone, TypeRole, focus, icons, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Layout, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use mips_core::{Severity, SourceLoc};
use std::time::SystemTime;

/// Above this many warnings, identical ones share one card (×N).
pub const GROUP_ABOVE: usize = 20;
/// Error cards drawn at most; the rest are counted in a line under them.
pub const MAX_ERROR_CARDS: usize = 50;
/// The primary CTA of a failed build (verbatim).
pub const GO_TO_FIRST: &str = "Go to first error in Write";
/// The side CTA (verbatim).
pub const EXPORT: &str = "Export dump…";
/// What the tab shows before the first assembly.
pub const NO_BUILD: &str = "Assemble the program (F3) to see its report.";

/// Which of the four report variants a build shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReportOutcome {
    /// Assembled, no assembler warnings (lints may add warning cards).
    Ok,
    /// Assembled with assembler warnings: they don't block Run.
    Warnings,
    /// Assembled, but the source (or an include) changed since.
    Stale,
    Failed,
}

/// One cell of the stats grid.
#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub value: String,
    pub key: String,
    pub tone: Tone,
}

/// One row of INSTRUCTION MIX.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MixRow {
    pub kind: MixKind,
    pub count: usize,
    /// Bar length, 0.01 ..= 1 of the track.
    pub fraction: f32,
}

/// The kind of a message card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Error,
    FollowOn,
    Warning,
    Note,
    Messages,
}

impl MessageKind {
    /// The bold lead-in of the card.
    pub fn label(self) -> &'static str {
        match self {
            MessageKind::Error => "Error",
            MessageKind::FollowOn => "Follow-on",
            MessageKind::Warning => "Warning",
            MessageKind::Note => "Note",
            MessageKind::Messages => "Messages",
        }
    }

    /// The colour of the lead-in and the 4 px bar.
    pub fn tone(self) -> Tone {
        match self {
            MessageKind::Error | MessageKind::FollowOn => Tone::Error,
            MessageKind::Warning => Tone::Warn,
            MessageKind::Note | MessageKind::Messages => Tone::Muted,
        }
    }
}

/// One message card.
#[derive(Clone, Debug, PartialEq)]
pub struct Message {
    pub kind: MessageKind,
    /// Where a click goes (the first of a group).
    pub loc: Option<SourceLoc>,
    /// The location link: `line 8`, `util.asm:14`, `lines 12–1,840`.
    pub place: String,
    pub text: String,
    /// Identical warnings in this card (×N when more than one).
    pub count: usize,
}

/// The primary button of the CTA row.
#[derive(Clone, Debug, PartialEq)]
pub enum Cta {
    /// `Run ▸  (F5)`, `Re-assemble & run ▸  (F5)` or `Run old build ▸  (F5)`.
    Run { label: String, action: Action },
    /// Go to first error in Write (disabled without a location).
    GoToError(Option<SourceLoc>),
}

/// What the model needs besides the build.
#[derive(Clone, Copy, Debug)]
pub struct ReportInputs<'a> {
    /// The source (or an include) changed since the build.
    pub stale: bool,
    /// Only this include changed on disk (the stale card's include variant).
    pub include_changed: Option<&'a str>,
    /// The lints of the build's revision (only unused labels are reported).
    pub lints: &'a [Lint],
    /// D18: a failed assembly kept the build made then.
    pub kept_at: Option<SystemTime>,
    pub now: SystemTime,
    pub auto_assemble: bool,
    /// The program finished: Run starts it over.
    pub halted: bool,
}

/// Everything the Report shows.
#[derive(Clone, Debug, PartialEq)]
pub struct ReportModel {
    pub outcome: ReportOutcome,
    pub icon: Icon,
    pub title: String,
    pub sub: String,
    pub stats: Vec<Stat>,
    /// Only for ok and stale.
    pub mix: Option<Vec<MixRow>>,
    pub head: &'static str,
    pub messages: Vec<Message>,
    /// Error cards past [`MAX_ERROR_CARDS`].
    pub more: usize,
    pub cta: Cta,
    /// Export dump… is enabled (not after a failed assembly).
    pub export: bool,
}

fn g(n: usize) -> String {
    group_thousands(n as u64)
}

/// `10:42:07`, or `2 min ago` when the local time zone is unknown.
pub fn stamp(t: SystemTime, now: SystemTime) -> String {
    clock::hh_mm_ss(t).unwrap_or_else(|| clock::ago(t, now))
}

/// `line 8` in the document, `util.asm:14` in an included file.
pub fn place(build: &BuildReport, loc: SourceLoc) -> String {
    if loc.file == 0 {
        return format!("line {}", g(loc.line as usize));
    }
    let name = build.files.get(usize::from(loc.file)).map_or_else(|| format!("file {}", loc.file), |f| f.name.clone());
    format!("{name}:{}", g(loc.line as usize))
}

/// The includes that could not be read (they are not in `build.files`).
fn missing_includes(build: &BuildReport) -> usize {
    build.include_failures.iter().filter(|f| f.message.starts_with("cannot read included file")).count()
}

/// The includes of the build: the files read plus the ones missing.
pub fn include_count(build: &BuildReport) -> usize {
    build.files.len().saturating_sub(1) + missing_includes(build)
}

/// ` + macros.asm` for one include, ` + 2 includes` for more.
fn includes_suffix(build: &BuildReport) -> String {
    match build.files.len().saturating_sub(1) {
        0 => String::new(),
        1 => format!(" + {}", build.files[1].name),
        k => format!(" + {} includes", g(k)),
    }
}

/// `{name} is undefined only because its include failed`, for a follow-on error.
pub fn follow_on_text(message: &str) -> String {
    let name = ["label '", "unknown instruction '"]
        .iter()
        .find_map(|prefix| message.strip_prefix(prefix))
        .and_then(|rest| rest.split('\'').next())
        .filter(|n| !n.is_empty());
    match name {
        Some(name) => format!("{name} is undefined only because its include failed"),
        None => message.to_string(),
    }
}

/// The Note card: `11 pseudo-instructions (la, li, move) became 13 real ones. …`.
pub fn pseudo_note(build: &BuildReport) -> Option<String> {
    let st = &build.stats;
    let (p, r) = (st.pseudo_ops, st.real_from_pseudo);
    if p == 0 {
        return None;
    }
    if p > 1000 {
        return Some(format!("{} pseudo-instructions expanded to {} real ones.", g(p), g(r)));
    }
    let names =
        if st.pseudo_mnemonics.is_empty() { String::new() } else { format!(" ({})", st.pseudo_mnemonics.join(", ")) };
    Some(format!(
        "{}{names} became {}. Toggle \u{201c}Show pseudo expansions\u{201d} in the listing.",
        counted(p, "pseudo-instruction", "pseudo-instructions"),
        counted(r, "real one", "real ones")
    ))
}

/// The warnings of a build: the assembler's and the unused-label lints, in
/// source order; above [`GROUP_ABOVE`] identical texts share one card.
pub fn warning_messages(build: &BuildReport, lints: &[Lint]) -> Vec<Message> {
    let mut all: Vec<(SourceLoc, String)> = build
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .map(|d| (d.loc, d.message.clone()))
        .chain(lints.iter().filter(|l| l.kind == LintKind::UnusedLabel).map(|l| (l.loc, l.text.clone())))
        .collect();
    all.sort_by_key(|(loc, _)| *loc);
    let single = |loc: SourceLoc, text: String| Message {
        kind: MessageKind::Warning,
        loc: Some(loc),
        place: place(build, loc),
        text,
        count: 1,
    };
    if all.len() <= GROUP_ABOVE {
        return all.into_iter().map(|(loc, text)| single(loc, text)).collect();
    }
    let mut groups: Vec<(String, Vec<SourceLoc>)> = Vec::new();
    for (loc, text) in all {
        match groups.iter_mut().find(|(t, _)| *t == text) {
            Some((_, locs)) => locs.push(loc),
            None => groups.push((text, vec![loc])),
        }
    }
    groups
        .into_iter()
        .map(|(text, locs)| {
            if locs.len() == 1 {
                return single(locs[0], text);
            }
            // Line numbers of two files never share one range: the document's
            // lines when it has some, else those of the first file.
            let file = if locs.iter().any(|l| l.file == 0) { 0 } else { locs[0].file };
            let lines = locs.iter().filter(|l| l.file == file).map(|l| l.line);
            let (a, b) = lines.fold((u32::MAX, 0), |(a, b), l| (a.min(l), b.max(l)));
            let range = if a == b { g(a as usize) } else { format!("{}\u{2013}{}", g(a as usize), g(b as usize)) };
            let place = match (file, a == b) {
                (0, true) => format!("line {range}"),
                (0, false) => format!("lines {range}"),
                _ => format!("{}:{range}", build.files.get(usize::from(file)).map_or("?", |f| f.name.as_str())),
            };
            Message { kind: MessageKind::Warning, loc: Some(locs[0]), place, text, count: locs.len() }
        })
        .collect()
}

/// Warnings the Report counts: the assembler's plus the unused-label lints.
pub fn warning_count(build: &BuildReport, lints: &[Lint]) -> usize {
    build.warning_count() + lints.iter().filter(|l| l.kind == LintKind::UnusedLabel).count()
}

fn stat(value: String, key: &str, tone: Tone) -> Stat {
    Stat { value, key: key.to_string(), tone }
}

fn noun<'a>(n: usize, one: &'a str, many: &'a str) -> &'a str {
    if n == 1 { one } else { many }
}

impl ReportModel {
    /// The report of `build`.
    pub fn build(build: &BuildReport, inputs: ReportInputs<'_>) -> ReportModel {
        let st = &build.stats;
        let warnings = warning_count(build, inputs.lints);
        let assembler_warnings = build.warning_count();
        let outcome = match build.outcome {
            Outcome::Failed => ReportOutcome::Failed,
            Outcome::Ok if inputs.stale => ReportOutcome::Stale,
            Outcome::Ok if assembler_warnings > 0 => ReportOutcome::Warnings,
            Outcome::Ok => ReportOutcome::Ok,
        };
        let when = stamp(build.when, inputs.now);
        let file = &build.file_name;
        let includes = include_count(build);
        let ms = (build.took.as_secs_f64() * 1000.0).round() as usize;
        // A sub-millisecond assembly says so instead of "took 0 ms".
        let ms = if ms == 0 { "<1".to_string() } else { g(ms) };
        let (icon, title, sub) = match outcome {
            ReportOutcome::Ok => (
                Icon::Check,
                format!("Assembled {file}{}", includes_suffix(build)),
                format!(
                    "{when} \u{b7} 0 errors \u{b7} {} \u{b7} took {ms} ms",
                    counted(warnings, "warning", "warnings")
                ),
            ),
            ReportOutcome::Warnings => (
                Icon::Triangle,
                format!(
                    "Assembled {file}{} \u{2014} with {}",
                    includes_suffix(build),
                    counted(warnings, "warning", "warnings")
                ),
                format!(
                    "{when} \u{b7} 0 errors \u{b7} {} \u{b7} Run is enabled",
                    counted(warnings, "warning", "warnings")
                ),
            ),
            ReportOutcome::Stale => {
                let why = match inputs.include_changed {
                    Some(include) => format!("{include} changed on disk"),
                    None => "the editor has newer changes".to_string(),
                };
                (
                    Icon::Refresh,
                    format!("Assembled {file}{} \u{2014} out of date", includes_suffix(build)),
                    format!("From {when} \u{b7} {why}"),
                )
            }
            ReportOutcome::Failed => {
                let follow = build.follow_on_count();
                let errors = build.error_count() - follow;
                let mut sub = format!("{when} \u{b7} {}", counted(errors, "error", "errors"));
                if follow > 0 {
                    sub.push_str(&format!(" + {} follow-on", g(follow)));
                } else {
                    sub.push_str(&format!(" \u{b7} {}", counted(warnings, "warning", "warnings")));
                }
                match inputs.kept_at.and_then(clock::hh_mm) {
                    Some(at) => sub.push_str(&format!(" \u{b7} your last good build ({at}) is untouched")),
                    None => sub.push_str(" \u{b7} nothing was loaded"),
                }
                (Icon::Cross, "Assembly failed".to_string(), sub)
            }
        };

        let stats = match outcome {
            ReportOutcome::Failed => {
                let errors = build.error_count();
                let first = st.first_error_line.map_or_else(|| "\u{2014}".to_string(), |l| g(l.line as usize));
                vec![
                    stat("\u{2014}".into(), "instructions", Tone::Disabled),
                    stat("\u{2014}".into(), "data bytes", Tone::Disabled),
                    stat(g(errors), noun(errors, "error", "errors"), Tone::Error),
                    stat(
                        g(warnings),
                        noun(warnings, "warning", "warnings"),
                        if warnings == 0 { Tone::Muted } else { Tone::Warn },
                    ),
                    stat(first, "first error line", Tone::Error),
                    stat(g(includes), noun(includes, "include", "includes"), Tone::Normal),
                ]
            }
            _ => {
                let fourth = if outcome == ReportOutcome::Warnings {
                    stat(g(warnings), noun(warnings, "warning", "warnings"), Tone::Warn)
                } else {
                    stat(g(st.pseudo_ops), noun(st.pseudo_ops, "pseudo-op", "pseudo-ops"), Tone::Normal)
                };
                vec![
                    stat(g(st.instructions), noun(st.instructions, "instruction", "instructions"), Tone::Normal),
                    stat(g(st.data_bytes), noun(st.data_bytes, "data byte", "data bytes"), Tone::Normal),
                    stat(g(st.labels), noun(st.labels, "label", "labels"), Tone::Normal),
                    fourth,
                    stat(g(st.procedures), noun(st.procedures, "procedure", "procedures"), Tone::Normal),
                    stat(g(includes), noun(includes, "include", "includes"), Tone::Normal),
                ]
            }
        };

        let mix = matches!(outcome, ReportOutcome::Ok | ReportOutcome::Stale).then(|| {
            let max = build.mix.iter().map(|(_, n)| *n).max().unwrap_or(0).max(1);
            build
                .mix
                .iter()
                .map(|&(kind, count)| MixRow { kind, count, fraction: (count as f32 / max as f32).max(0.01) })
                .collect()
        });

        let head = match outcome {
            ReportOutcome::Failed => "FIX THESE FIRST",
            ReportOutcome::Warnings => "WARNINGS \u{b7} THE PROGRAM STILL RUNS",
            _ => "MESSAGES",
        };

        let mut messages = Vec::new();
        let mut more = 0;
        if outcome == ReportOutcome::Failed {
            for entry in &build.errors {
                if messages.len() == MAX_ERROR_CARDS {
                    more += 1;
                    continue;
                }
                let Some(d) = build.diagnostics.get(entry.diag_index) else { continue };
                let (kind, text) = match entry.kind {
                    ErrorKind::Error => (MessageKind::Error, d.message.clone()),
                    ErrorKind::FollowOn => (MessageKind::FollowOn, follow_on_text(&d.message)),
                };
                messages.push(Message { kind, loc: Some(d.loc), place: place(build, d.loc), text, count: 1 });
            }
        }
        messages.extend(warning_messages(build, inputs.lints));
        if matches!(outcome, ReportOutcome::Ok | ReportOutcome::Stale)
            && let Some(text) = pseudo_note(build)
        {
            messages.push(Message { kind: MessageKind::Note, loc: None, place: String::new(), text, count: 1 });
        }
        if outcome == ReportOutcome::Warnings
            && let Some(program) = &build.program
        {
            let text = format!("\u{201c}{}\u{201d}", reports::assemble_success_with(program, file, warnings));
            messages.push(Message { kind: MessageKind::Messages, loc: None, place: String::new(), text, count: 1 });
        }

        let run = if inputs.halted { Action::RunAgain } else { Action::Run };
        let cta = match outcome {
            ReportOutcome::Failed => {
                let first = build.errors.first().and_then(|e| build.diagnostics.get(e.diag_index)).map(|d| d.loc);
                Cta::GoToError(first.or(st.first_error_line))
            }
            ReportOutcome::Stale if inputs.auto_assemble => {
                Cta::Run { label: "Re-assemble & run \u{25b8}  (F5)".to_string(), action: run }
            }
            ReportOutcome::Stale => Cta::Run { label: "Run old build \u{25b8}  (F5)".to_string(), action: run },
            ReportOutcome::Ok | ReportOutcome::Warnings => {
                Cta::Run { label: "Run \u{25b8}  (F5)".to_string(), action: run }
            }
        };

        ReportModel {
            outcome,
            icon,
            title,
            sub,
            stats,
            mix,
            head,
            messages,
            more,
            cta,
            export: outcome != ReportOutcome::Failed,
        }
    }
}

/// The tab badge: `Report · 3 ✕` after a failed assembly, `Report · 5 ▲`
/// when the assembler warned (`assembler` warnings: the visual "warnings"
/// outcome, WA §2.4). The number is the state's count, which adds the
/// unused-label lints, as everywhere else (R89).
pub fn badge_for(state: BuildState, assembler: usize) -> Option<TabBadge> {
    match state {
        BuildState::Failed { errors, .. } => {
            Some(TabBadge { text: Some(g(errors)), mark: Some(BadgeMark::ErrorCross) })
        }
        BuildState::Ok { warnings } if warnings > 0 && assembler > 0 => {
            Some(TabBadge { text: Some(g(warnings)), mark: Some(BadgeMark::WarnTriangle) })
        }
        _ => None,
    }
}

/// The lints the Report shows with `build` ([`assemble_stage::build_lints`]).
fn build_lints<'a>(cx: &'a PanelCtx, build: &BuildReport) -> &'a [Lint] {
    assemble_stage::build_lints(cx.doc, build)
}

/// The include that alone changed on disk since `build`, as the stale strip names it.
fn include_changed(cx: &PanelCtx, build: &BuildReport) -> Option<String> {
    if build.revision != cx.doc.revision || !cx.doc.includes_changed {
        return None;
    }
    let names: Vec<&str> = build.files.iter().skip(1).map(|f| f.name.as_str()).collect();
    Some(if names.len() == 1 { names[0].to_string() } else { "an included file".to_string() })
}

/// The model of the document's last build as the panel shows it now.
pub fn model_for(cx: &PanelCtx, build: &BuildReport, now: SystemTime) -> ReportModel {
    let stale = assemble_stage::build_state(cx.doc, cx.ui) == BuildState::Stale;
    let include = if stale { include_changed(cx, build) } else { None };
    ReportModel::build(
        build,
        ReportInputs {
            stale,
            include_changed: include.as_deref(),
            lints: build_lints(cx, build),
            kept_at: cx.doc.kept_build_at,
            now,
            auto_assemble: cx.settings.auto_assemble,
            halted: cx.ui.halted,
        },
    )
}

/// What the user clicked in the Report.
#[derive(Clone, Debug, PartialEq)]
enum Click {
    Goto(SourceLoc),
    Cta,
    Export,
    /// The folded list's Show all link.
    ShowAll,
}

/// The Report tab of the Assemble dock.
#[derive(Debug, Default)]
pub struct ReportPanel {
    /// The build (its time) whose folded message list was opened with Show
    /// all; a new build folds again.
    show_all: Option<SystemTime>,
}

impl ReportPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        assemble_stage::stale_strip(ui, cx);
        let Some(build) = cx.doc.last_build.clone() else {
            empty_state(ui, NO_BUILD);
            return;
        };
        let model = model_for(cx, &build, SystemTime::now());
        let show_all = self.show_all == Some(build.when);
        if let Some(click) = show(ui, &model, show_all) {
            match click {
                Click::ShowAll => self.show_all = Some(build.when),
                Click::Goto(loc) => cx.act(Action::GotoSource(loc)),
                Click::Cta => match &model.cta {
                    Cta::Run { action, .. } => cx.act(action.clone()),
                    Cta::GoToError(Some(loc)) => cx.act(Action::GotoSource(*loc)),
                    Cta::GoToError(None) => {}
                },
                Click::Export => cx.act(Action::OpenExportSheet(None)),
            }
        }
    }

    /// The tab's badge: `Report · N ✕` when failed, `Report · N ▲` with assembler warnings.
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let assembler = cx.doc.last_build.as_deref().map_or(0, BuildReport::warning_count);
        badge_for(assemble_stage::build_state(cx.doc, cx.ui), assembler)
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

/// A muted line in the middle of an empty tab.
pub fn empty_state(ui: &mut Ui, message: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let rect = ui.available_rect_before_wrap();
    let pad = 14.0 * s;
    let width = (rect.width() - 2.0 * pad).max(1.0);
    let laid = text::glyph_text(ui, TypeRole::Body13, message, p.muted, TextWrapping::wrap_at_width(width));
    let pos = pos2(rect.center().x - laid.size().x / 2.0, rect.top() + 4.0 * pad);
    laid.paint(ui.painter(), pos, p.muted);
    ui.advance_cursor_after_rect(rect);
}

/// Text in a role's font set in another weight, one run.
fn weighted(ui: &Ui, role: TypeRole, weight: Weight, text: &str, color: Color32, wrap: TextWrapping) -> GlyphText {
    let format = text::format_with(text::font_weighted(ui, role, weight), role, color);
    text::layout_glyphs(ui.ctx(), &[(text, format)], wrap)
}

/// Draw the report in `ui`'s whole rect: the body scrolls, the CTA row stays
/// at the bottom. Unless `show_all`, a message list taller than the room left
/// above the CTA row is folded so its last card shows in full (R89), with a
/// "… and N more messages · Show all" line; when not even one card fits there
/// (a short dock or large text), every card is listed and the body scrolls.
fn show(ui: &mut Ui, model: &ReportModel, show_all: bool) -> Option<Click> {
    let p = palette(ui);
    let s = metrics(ui).s;
    let rect = ui.available_rect_before_wrap();
    let pad = 14.0 * s;
    let gap = 12.0 * s;
    let cta_h = cta_height(ui);
    let bottom = Rect::from_min_max(
        pos2(rect.left() + pad, (rect.bottom() - pad - cta_h).max(rect.top())),
        pos2(rect.right() - pad, rect.bottom() - pad),
    );
    let body = Rect::from_min_max(rect.min, pos2(rect.right(), (bottom.top() - gap / 2.0).max(rect.top())));
    let mut click = None;

    let mut body_ui =
        ui.new_child(UiBuilder::new().max_rect(body).id_salt("report-body").layout(Layout::top_down(Align::Min)));
    body_ui.set_clip_rect(body.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt("report-scroll").auto_shrink([false, false]).show(&mut body_ui, |ui| {
        let margin = egui::Margin { left: pad as i8, right: pad as i8, top: pad as i8, bottom: (gap / 2.0) as i8 };
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_width(ui.available_width());
            // The bottom of the room above the CTA row, in this ui's (scrolled) coordinates.
            let limit = ui.max_rect().top() + body.height() - f32::from(margin.top) - f32::from(margin.bottom);
            ui.spacing_mut().item_spacing = vec2(0.0, gap);
            status_card(ui, model, &p);
            stats_grid(ui, &model.stats, &p);
            if let Some(mix) = &model.mix {
                mix_rows(ui, mix, &p);
            }
            let mut folded = 0;
            if !model.messages.is_empty() {
                wb::eyebrow(ui, model.head, Tone::Muted);
                let cards: Vec<CardLayout> = model.messages.iter().map(|m| card_layout(ui, m, &p)).collect();
                let heights: Vec<f32> = cards.iter().map(|c| c.height).collect();
                let line_h = text::row_height(ui, TypeRole::Body);
                let more_h = if model.more > 0 { line_h + gap } else { 0.0 };
                let shown = if show_all {
                    cards.len()
                } else {
                    fitting(&heights, ui.cursor().top(), limit - more_h, gap, line_h)
                };
                folded = cards.len() - shown;
                for (i, (m, card)) in model.messages.iter().zip(cards).take(shown).enumerate() {
                    if let Some(loc) = message_card(ui, m, card, i, &p) {
                        click = Some(Click::Goto(loc));
                    }
                }
            }
            if folded > 0 && fold_line(ui, folded, &p) {
                click = Some(Click::ShowAll);
            }
            if model.more > 0 {
                let line = format!("\u{2026} and {} more \u{2014} see Problems in Write", g(model.more));
                text::label_with_glyphs(ui, TypeRole::Ui, &line, p.muted);
            }
        });
    });

    let mut row = ui.new_child(
        UiBuilder::new().max_rect(bottom).id_salt("report-cta").layout(Layout::right_to_left(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 8.0 * s;
    let export = export_button(&mut row, model.export);
    if export.clicked() {
        click = Some(Click::Export);
    }
    let width = row.available_width();
    if cta_button(&mut row, &model.cta, width).clicked() {
        click = Some(Click::Cta);
    }
    ui.advance_cursor_after_rect(rect);
    click
}

/// The status card: a 2 px border in the outcome's colour, its icon, the title and the sub-line.
fn status_card(ui: &mut Ui, model: &ReportModel, p: &Palette) {
    let s = metrics(ui).s;
    let (color, fill) = match model.outcome {
        ReportOutcome::Ok => (p.ok, p.panel),
        ReportOutcome::Warnings => (p.warn, p.warn_bg),
        ReportOutcome::Stale => (p.warn, p.panel),
        ReportOutcome::Failed => (p.error, p.error_bg),
    };
    let width = ui.available_width();
    let border = 2.0;
    let pad = vec2(12.0, 10.0) * s;
    let icon = 20.0 * s;
    let gap = 10.0 * s;
    let room = (width - 2.0 * (pad.x + border) - icon - gap).max(1.0);
    let title = text::glyph_text(ui, TypeRole::ReportTitle, &model.title, p.ink, TextWrapping::wrap_at_width(room));
    let sub = text::glyph_text(ui, TypeRole::Ui, &model.sub, p.muted, TextWrapping::wrap_at_width(room));
    let text_h = title.size().y + sub.size().y;
    let height = text_h.max(icon) + 2.0 * (pad.y + border);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    painter.rect(rect, CornerRadius::same(p.btn_radius), fill, Stroke::new(border, color), StrokeKind::Inside);
    let left = rect.left() + border + pad.x;
    let icon_rect = Rect::from_min_size(pos2(left, rect.center().y - icon / 2.0), vec2(icon, icon));
    icons::paint(painter, icon_rect.shrink(1.0 * s), model.icon, color);
    let x = icon_rect.right() + gap;
    let top = rect.center().y - text_h / 2.0;
    title.paint(painter, pos2(x, top), p.ink);
    sub.paint(painter, pos2(x, top + title.size().y), p.muted);
}

/// The 3 × 2 stats grid: 1 px `border` cells, the value in the Stat role and its key.
fn stats_grid(ui: &mut Ui, stats: &[Stat], p: &Palette) {
    let s = metrics(ui).s;
    let width = ui.available_width();
    let gap = 8.0 * s;
    let pad = vec2(10.0, 8.0) * s;
    let cell_w = ((width - 2.0 * gap) / 3.0).max(1.0);
    let value_h = text::row_height(ui, TypeRole::Stat);
    let key_h = text::row_height(ui, TypeRole::Caption);
    let cell_h = value_h + key_h + 2.0 * pad.y + 2.0;
    let rows = stats.len().div_ceil(3);
    let height = rows as f32 * cell_h + rows.saturating_sub(1) as f32 * gap;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let inner_w = (cell_w - 2.0 * pad.x - 2.0).max(1.0);
    for (i, st) in stats.iter().enumerate() {
        let (r, c) = (i / 3, i % 3);
        let cell = Rect::from_min_size(
            pos2(rect.left() + c as f32 * (cell_w + gap), rect.top() + r as f32 * (cell_h + gap)),
            vec2(cell_w, cell_h),
        );
        painter.rect_stroke(cell, CornerRadius::same(p.btn_radius), Stroke::new(1.0, p.border), StrokeKind::Inside);
        let color = st.tone.color(p);
        let value = text::glyph_text(ui, TypeRole::Stat, &st.value, color, TextWrapping::truncate_at_width(inner_w));
        let key = text::glyph_text(ui, TypeRole::Caption, &st.key, p.muted, TextWrapping::truncate_at_width(inner_w));
        let origin = cell.min + vec2(1.0, 1.0) + pad;
        value.paint(painter, origin, color);
        key.paint(painter, origin + vec2(0.0, value_h), p.muted);
    }
}

/// INSTRUCTION MIX: five rows of label | bar | count.
fn mix_rows(ui: &mut Ui, mix: &[MixRow], p: &Palette) {
    let s = metrics(ui).s;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0 * s;
        wb::eyebrow(ui, "INSTRUCTION MIX", Tone::Muted);
        let width = ui.available_width();
        let gap = 8.0 * s;
        let label_w = wb::metrics::text_w(ui, 110.0, false);
        let count_w = wb::metrics::text_w(ui, 44.0, true);
        let bar_w = (width - label_w - count_w - 2.0 * gap).max(1.0);
        let row_h = text::row_height(ui, TypeRole::Ui);
        let track_h = 10.0 * s;
        for row in mix {
            let (rect, _) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let painter = ui.painter();
            let cy = rect.center().y;
            let label =
                text::glyph_text(ui, TypeRole::Ui, row.kind.label(), p.ink, TextWrapping::truncate_at_width(label_w));
            label.paint(painter, pos2(rect.left(), cy - label.size().y / 2.0), p.ink);
            let track =
                Rect::from_min_size(pos2(rect.left() + label_w + gap, cy - track_h / 2.0), vec2(bar_w, track_h));
            painter.rect_filled(track, 0.0, p.raised);
            let fill = Rect::from_min_size(track.min, vec2((bar_w * row.fraction).max(1.0), track_h));
            painter.rect_filled(fill, 0.0, p.accent);
            let count = text::glyph_text(
                ui,
                TypeRole::CodeHint,
                &g(row.count),
                p.ink,
                TextWrapping::truncate_at_width(count_w),
            );
            count.paint(painter, pos2(rect.right() - count.size().x, cy - count.size().y / 2.0), p.ink);
        }
    });
}

/// How many cards of these `heights` show in full between `top` and `limit` when the rest
/// fold into one line of `line_h`: all of them when they all fit, and all of
/// them too when not even one fits beside the fold line (then the body scrolls).
pub fn fitting(heights: &[f32], top: f32, limit: f32, gap: f32, line_h: f32) -> usize {
    let mut bottoms = Vec::with_capacity(heights.len());
    let mut y = top;
    for h in heights {
        y += h;
        bottoms.push(y);
        y += gap;
    }
    if bottoms.last().is_none_or(|&b| b <= limit) {
        return heights.len();
    }
    let k = bottoms.iter().take_while(|&&b| b + gap + line_h <= limit).count();
    if k == 0 { heights.len() } else { k }
}

/// The line under a folded list: `… and N more messages ·` and the Show all
/// link. Returns whether Show all was clicked.
fn fold_line(ui: &mut Ui, folded: usize, p: &Palette) -> bool {
    let noun = if folded == 1 { "message" } else { "messages" };
    let lead = format!("\u{2026} and {} more {noun} \u{b7}", g(folded));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0 * metrics(ui).s;
        text::label_with_glyphs(ui, TypeRole::Body, &lead, p.muted);
        wb::button::link(ui, SHOW_ALL).on_hover_text("List every message; the report then scrolls.").clicked()
    })
    .inner
}

/// The folded list's link (R89).
pub const SHOW_ALL: &str = "Show all";

/// A message card laid out for the width of its ui ([`message_card`]).
struct CardLayout {
    laid: GlyphText,
    count: Option<GlyphText>,
    /// Room under the text for `×N` when it does not fit on the last line.
    extra: f32,
    height: f32,
}

/// Lay out the card of `m` for [`message_card`].
fn card_layout(ui: &Ui, m: &Message, p: &Palette) -> CardLayout {
    let s = metrics(ui).s;
    let width = ui.available_width();
    let bar = wb::CARD_BAR_W * s;
    let pad = vec2(10.0, 8.0) * s;
    let inner_w = (width - bar - 1.0 - 2.0 * pad.x).max(1.0);
    let color = m.kind.tone().color(p);
    let body = text::format(ui, TypeRole::Body, p.ink);
    let line_height = body.line_height;
    let kind = TextFormat {
        line_height,
        ..text::format_with(text::font_weighted(ui, TypeRole::Body, Weight::Bold), TypeRole::Body, color)
    };
    // The link's underline is drawn by hand just under its baseline (R61):
    // egui's underline sits at the bottom of the Body-high row, too low.
    let link = TextFormat { line_height, ..text::format(ui, TypeRole::Mono, p.accent) };
    let lead = format!("{} ", m.kind.label());
    let rest = format!(" {}", m.text);
    let mut runs: Vec<(&str, TextFormat)> = vec![(&lead, kind)];
    if !m.place.is_empty() {
        runs.push((&m.place, link));
        runs.push((&rest, body.clone()));
    } else {
        runs.push((&m.text, body.clone()));
    }
    let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::wrap_at_width(inner_w));
    let count = (m.count > 1).then(|| {
        let label = format!("\u{d7}{}", g(m.count));
        weighted(ui, TypeRole::Mono, Weight::SemiBold, &label, color, TextWrapping::no_max_width())
    });
    // ×N sits at the end of the last line when it fits there, else under it.
    let last_w = laid.galley.rows.last().map_or(0.0, |r| r.rect().right());
    let count_room = count.as_ref().map(|c| c.size().x + 8.0 * s);
    let extra = match count_room {
        Some(w) if last_w + w > inner_w => text::row_height(ui, TypeRole::Body),
        _ => 0.0,
    };
    let height = laid.size().y + extra + 2.0 * pad.y;
    CardLayout { laid, count, extra, height }
}

/// One message card: a 1 px `border` frame with a 4 px bar in the kind's
/// colour, the bold kind, the location link and the text in one paragraph,
/// and `×N` on the right. Returns the location when the card was clicked.
fn message_card(ui: &mut Ui, m: &Message, card: CardLayout, index: usize, p: &Palette) -> Option<SourceLoc> {
    let s = metrics(ui).s;
    let width = ui.available_width();
    let bar = wb::CARD_BAR_W * s;
    let pad = vec2(10.0, 8.0) * s;
    let color = m.kind.tone().color(p);
    let CardLayout { laid, count, extra, height } = card;
    let link_chars = {
        let start = m.kind.label().chars().count() + 1;
        start..start + m.place.chars().count()
    };
    let clickable = m.loc.is_some();
    let sense = if clickable { Sense::click() } else { Sense::hover() };
    let rect = ui.allocate_space(vec2(width, height)).1;
    let response = ui.interact(rect, ui.id().with(("report-card", index)), sense);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let fill = if clickable && response.hovered() { p.raised } else { p.panel };
        painter.rect(rect, CornerRadius::same(p.btn_radius), fill, Stroke::new(1.0, p.border), StrokeKind::Inside);
        let r = p.btn_radius;
        let bar_rect = Rect::from_min_max(rect.min, pos2(rect.left() + bar, rect.bottom()));
        painter.rect_filled(bar_rect, CornerRadius { nw: r, sw: r, ne: 0, se: 0 }, color);
        let origin = pos2(rect.left() + bar + pad.x, rect.top() + pad.y);
        laid.paint(painter, origin, p.ink);
        if !m.place.is_empty() {
            underline_chars(painter, &laid, origin, link_chars, LINK_UNDERLINE_GAP * s, Stroke::new(1.0, p.accent));
        }
        if let Some(count) = &count {
            let row_top = origin.y + laid.size().y - text::row_height(ui, TypeRole::Body) + extra;
            let row_h = text::row_height(ui, TypeRole::Body);
            let pos = pos2(rect.right() - pad.x - count.size().x, row_top + (row_h - count.size().y) / 2.0);
            count.paint(painter, pos, color);
        }
        focus::ring(ui, &response);
    }
    let label = format!("{} {} {}", m.kind.label(), m.place, m.text);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
    if clickable {
        let response = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Show this line in Write");
        if response.clicked() {
            return m.loc;
        }
    }
    None
}

/// How far below the baseline a location link's underline sits (board px).
pub const LINK_UNDERLINE_GAP: f32 = 2.0;

/// The spans `(left, right, baseline)` on screen of the chars `chars` of
/// `laid` painted at `origin`, one per row they are on.
pub fn char_spans(laid: &GlyphText, origin: Pos2, chars: std::ops::Range<usize>) -> Vec<(f32, f32, f32)> {
    let mut spans = Vec::new();
    let mut index = 0usize;
    for placed in &laid.galley.rows {
        let mut span: Option<(f32, f32, f32)> = None;
        for glyph in &placed.row.glyphs {
            if chars.contains(&index) {
                let left = origin.x + placed.pos.x + glyph.pos.x;
                let right = left + glyph.advance_width;
                let baseline = origin.y + placed.pos.y + glyph.pos.y;
                span = Some(span.map_or((left, right, baseline), |(l, _, b)| (l, right, b)));
            }
            index += 1;
        }
        if placed.ends_with_newline {
            index += 1;
        }
        spans.extend(span);
    }
    spans
}

/// A 1 px line `gap` below the baseline of the glyphs `chars`.
fn underline_chars(
    painter: &eframe::egui::Painter,
    laid: &GlyphText,
    origin: Pos2,
    chars: std::ops::Range<usize>,
    gap: f32,
    stroke: Stroke,
) {
    for (left, right, baseline) in char_spans(laid, origin, chars) {
        let y = (baseline + gap).round() + 0.5;
        painter.hline(left..=right, y, stroke);
    }
}

/// The CTA row's height: one 13 px line and 9 px padding above and below.
fn cta_height(ui: &Ui) -> f32 {
    let font = text::font_weighted(ui, TypeRole::Body13, Weight::SemiBold);
    ui.ctx().fonts_mut(|f| f.row_height(&font)) + 18.0 * metrics(ui).s
}

/// One line of 13 px text in `weight`, without the role's line height.
fn button_text(ui: &Ui, label: &str, weight: Weight, wrap: TextWrapping) -> GlyphText {
    let format = TextFormat {
        line_height: None,
        ..text::format_with(text::font_weighted(ui, TypeRole::Body13, weight), TypeRole::Body13, Color32::PLACEHOLDER)
    };
    text::layout_glyphs(ui.ctx(), &[(label, format)], wrap)
}

/// The primary CTA, `width` wide: `accent` fill (Run) or `error` fill (Go to first error).
fn cta_button(ui: &mut Ui, cta: &Cta, width: f32) -> Response {
    let p = palette(ui);
    let (label, enabled, fill, fg) = match cta {
        Cta::Run { label, .. } => (label.as_str(), true, p.accent, p.on_accent),
        Cta::GoToError(loc) => (GO_TO_FIRST, loc.is_some(), p.error, p.on_error),
    };
    // A label wider than the room (large text in a narrow dock) is cut with
    // "…" and shown in full on hover, never drawn past the dock's edge.
    let room = (width - 16.0 * metrics(ui).s).max(1.0);
    let laid = button_text(ui, label, Weight::SemiBold, TextWrapping::truncate_at_width(room));
    let cut = laid.galley.elided;
    let height = cta_height(ui);
    let (rect, response) = allocate(ui, vec2(width, height), enabled, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    let response = if cut { response.on_hover_text(label) } else { response };
    if ui.is_rect_visible(rect) {
        let (bg, fg, border) = if enabled {
            let bg = if response.hovered() { fill.lerp_to_gamma(fg, wb::button::HOVER_TINT) } else { fill };
            (bg, fg, Stroke::NONE)
        } else {
            (p.raised, p.disabled, Stroke::new(1.0, p.cell_border))
        };
        ui.painter().rect(rect, CornerRadius::same(p.btn_radius), bg, border, StrokeKind::Inside);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, fg);
        focus::ring(ui, &response);
    }
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

/// Export dump…: 1 px `ink` border, padding 9 × 12; disabled after a failed assembly.
fn export_button(ui: &mut Ui, enabled: bool) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let laid = button_text(ui, EXPORT, Weight::Regular, TextWrapping::no_max_width());
    let size = vec2(laid.size().x + 24.0 * s, cta_height(ui));
    let (rect, response) = allocate(ui, size, enabled, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, EXPORT));
    if ui.is_rect_visible(rect) {
        let (bg, fg, line) = if enabled {
            (if response.hovered() { p.btn_hover } else { p.panel }, p.ink, p.ink)
        } else {
            (p.panel, p.disabled, p.cell_border)
        };
        ui.painter().rect(rect, CornerRadius::same(p.btn_radius), bg, Stroke::new(1.0, line), StrokeKind::Inside);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, fg);
        focus::ring(ui, &response);
    }
    if enabled {
        response
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Save the machine code, data or registers to a file.")
    } else {
        response.on_disabled_hover_text(EXPORT_FAILED_REASON)
    }
}
