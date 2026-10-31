//! The Assemble listing's failure view (WA §5.3.6, PLAN D18): replaces the
//! table when the last assembly failed.
//!
//! A header (a 40 px `error` square with a painted ✕, the title and the
//! sub-line), up to [`MAX_CARDS`] error cards (include problems first,
//! follow-on errors last, each with its location link, the assembler's
//! message verbatim, an action chip and the source line with carets under
//! the diagnostic's span and a hint), a link to the rest in Problems, and a
//! bottom row with Go to first error in Write. [`FailureModel`] is pure;
//! [`show`] draws it and returns what the user clicked.

use super::line_no;
use crate::build_report::{BuildReport, ErrorAction, ErrorKind, QuickFix};
use crate::header;
use crate::panels::editor::ops::diagnostic_span;
use crate::theme::{Palette, palette};
use crate::wb::button::{ButtonKind, ButtonSize, WbButton, allocate};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{Icon, TypeRole, focus, icons, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Layout, Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    pos2, vec2,
};
use mips_core::SourceLoc;
use std::ops::Range;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

/// At most this many error cards; the rest are in Problems (WA §5.3.6).
pub const MAX_CARDS: usize = 20;

/// The bottom button (verbatim).
pub const GO_TO_FIRST: &str = "Go to first error in Write";
/// The note next to it (verbatim).
pub const BOTTOM_NOTE: &str = "or press F3 again after fixing — Write shows the same errors as you type";
/// Why a Fix chip no longer applies.
pub const FIX_GONE: &str = "This line changed since the assembly — press F3 to check it again.";

/// One error card.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub kind: ErrorKind,
    /// `Error 2` / `Follow-on`.
    pub title: String,
    pub loc: SourceLoc,
    /// The location link: `line 24` / `util.asm:14`.
    pub place: String,
    /// The assembler's message, verbatim.
    pub message: String,
    /// The diagnostic's 1-based column.
    pub column: Option<u32>,
    pub action: ErrorAction,
    /// The action chip: `Fix: use fact` / `Locate file…` / `Open util.asm` / `Go to line`.
    pub chip: String,
    /// The source line (tabs expanded), when it could be read.
    pub line: Option<String>,
    /// Characters of `line` under the carets.
    pub caret: Range<usize>,
    /// The text after the carets.
    pub hint: Option<String>,
}

/// Everything the failure view shows.
#[derive(Clone, Debug, PartialEq)]
pub struct FailureModel {
    /// `fact.asm didn’t assemble` (`— an include is missing`).
    pub title: String,
    /// `3 errors · nothing was loaded into memory` (D18 variants).
    pub sub: String,
    pub cards: Vec<Card>,
    /// Errors past [`MAX_CARDS`].
    pub more: usize,
    /// Where "Go to first error in Write" goes: the first card's line.
    pub first: Option<SourceLoc>,
    /// Errors that are not follow-on errors.
    pub errors: usize,
    pub follow_on: usize,
    /// The build has include failures.
    pub include_problem: bool,
}

impl FailureModel {
    /// The model of a failed `build`. `kept` is the time of the last good
    /// build that stays loaded (`doc.kept_build_at`, as `hh:mm`), `line` reads
    /// a source line (1-based, any file), `tab_width` expands tabs.
    pub fn build(
        build: &BuildReport,
        kept: Option<&str>,
        line: &mut dyn FnMut(SourceLoc) -> Option<String>,
        tab_width: usize,
    ) -> FailureModel {
        let follow_on = build.follow_on_count();
        let errors = build.errors.len() - follow_on;
        let include_problem = !build.include_failures.is_empty();
        let title = if include_problem {
            format!("{} didn’t assemble — an include is missing", build.file_name)
        } else {
            format!("{} didn’t assemble", build.file_name)
        };
        let mut sub = header::counted(errors, "error", "errors");
        if follow_on > 0 {
            sub.push_str(&format!(" + {follow_on} follow-on"));
        }
        match kept {
            Some(at) => sub.push_str(&format!(" · your last good build ({at}) is untouched")),
            None => sub.push_str(" · nothing was loaded into memory"),
        }
        let mut number = 0;
        let mut cards = Vec::new();
        for entry in build.errors.iter().take(MAX_CARDS) {
            let Some(d) = build.diagnostics.get(entry.diag_index) else { continue };
            let title = match entry.kind {
                ErrorKind::Error => {
                    number += 1;
                    format!("Error {number}")
                }
                ErrorKind::FollowOn => "Follow-on".to_string(),
            };
            let file_name = |file: u16| build.files.get(usize::from(file)).map(|f| f.name.clone()).unwrap_or_default();
            let place = if d.loc.file == 0 {
                format!("line {}", line_no(d.loc.line))
            } else {
                format!("{}:{}", file_name(d.loc.file), line_no(d.loc.line))
            };
            let chip = match &entry.action {
                ErrorAction::Fix(fix) => format!("Fix: use {}", fix.replacement),
                ErrorAction::Locate => "Locate file…".to_string(),
                ErrorAction::OpenFile(path) => format!("Open {}", open_name(build, d.loc.file, path)),
                ErrorAction::GoToLine => "Go to line".to_string(),
            };
            let source = line(d.loc);
            let (line_text, caret) = match &source {
                Some(src) => {
                    let span = diagnostic_span(src, d.column);
                    let (expanded, map) = expand_tabs(src, tab_width);
                    let caret = map(span.start)..map(span.end);
                    (Some(expanded), caret)
                }
                None => (None, 0..0),
            };
            cards.push(Card {
                kind: entry.kind,
                title,
                loc: d.loc,
                place,
                message: d.message.clone(),
                column: d.column,
                action: entry.action.clone(),
                chip,
                line: line_text,
                caret,
                hint: hint(build, entry.kind, d.loc, &d.message, line),
            });
        }
        FailureModel {
            title,
            sub,
            more: build.errors.len().saturating_sub(MAX_CARDS),
            first: cards.first().map(|c| c.loc).or(build.stats.first_error_line),
            cards,
            errors,
            follow_on,
            include_problem,
        }
    }
}

/// The name an Open chip shows: the include's name, else the file name of `path`.
fn open_name(build: &BuildReport, file: u16, path: &Path) -> String {
    build
        .files
        .get(usize::from(file))
        .map(|f| f.name.clone())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()))
}

/// The hint after the carets: where a missing include was looked for, where a
/// follow-on error's name would be defined, or the message part after ` - `.
fn hint(
    build: &BuildReport,
    kind: ErrorKind,
    loc: SourceLoc,
    message: &str,
    line: &mut dyn FnMut(SourceLoc) -> Option<String>,
) -> Option<String> {
    if let Some(f) = build.include_failures.iter().find(|f| f.loc == loc && f.message == message) {
        let dir = short_dir(f.looked_in.as_ref()?);
        return Some(format!("looked in {dir} (next to {})", build.file_name));
    }
    if kind == ErrorKind::FollowOn {
        let include = build.include_failures.iter().rfind(|f| f.loc.file == loc.file && f.loc.line < loc.line)?;
        let written = line(include.loc).and_then(|l| quoted_path(&l)).unwrap_or_else(|| include.path.clone());
        return Some(format!("defined in {written}"));
    }
    message.split_once(" - ").map(|(_, rest)| rest.to_string())
}

/// A folder as the hint shows it, with a trailing separator; a long path
/// keeps only its last three parts (`…\labs\lab5\lib\`).
pub fn short_dir(dir: &Path) -> String {
    let sep = MAIN_SEPARATOR.to_string();
    let parts: Vec<String> = dir
        .components()
        .filter(|c| matches!(c, std::path::Component::Normal(_)))
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    let shown = if parts.len() > 3 {
        format!("…{sep}{}", parts[parts.len() - 3..].join(&sep))
    } else {
        dir.display().to_string()
    };
    if shown.ends_with(['/', '\\']) { shown } else { format!("{shown}{sep}") }
}

/// The path of an `.include "…"` line, as written.
fn quoted_path(line: &str) -> Option<String> {
    let start = line.find('"')? + 1;
    let len = line[start..].find('"')?;
    Some(line[start..start + len].to_string())
}

/// `line` with its tabs expanded to `tab_width` columns, and the map from a
/// char index of `line` to one of the expanded text.
fn expand_tabs(line: &str, tab_width: usize) -> (String, impl Fn(usize) -> usize) {
    let tab = tab_width.clamp(1, 16);
    let mut out = String::with_capacity(line.len());
    let mut starts = Vec::with_capacity(line.len() + 1);
    let mut col = 0usize;
    for c in line.chars() {
        starts.push(col);
        if c == '\t' {
            let n = tab - col % tab;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    starts.push(col);
    (out, move |i: usize| starts.get(i).copied().unwrap_or(col))
}

/// What the user clicked in the failure view.
#[derive(Clone, Debug, PartialEq)]
pub enum FailureEvent {
    /// The Fix chip of this card.
    Fix(usize),
    Locate(SourceLoc),
    Open(PathBuf),
    /// Go to this line in Write.
    GoTo(SourceLoc),
    /// The "…and N more" link: Problems in Write.
    MoreProblems,
}

/// The fix a card's chip applies now, read again from the current `line`
/// (`None` once the line no longer has the mistake, e.g. after the fix).
pub fn current_fix(card: &Card, line: Option<&str>) -> Option<QuickFix> {
    let ErrorAction::Fix(fix) = &card.action else { return None };
    let found = crate::quickfix::extract(&card.message, line?, card.loc, card.column)?;
    (found.replacement == fix.replacement).then_some(found)
}

/// Draw the failure view in `ui`'s whole rect. `fixable[i]` says whether
/// card `i`'s Fix chip still applies.
pub fn show(ui: &mut Ui, model: &FailureModel, fixable: &[bool]) -> Vec<FailureEvent> {
    let p = palette(ui);
    let s = metrics(ui).s;
    let mut events = Vec::new();
    let rect = ui.available_rect_before_wrap();
    let pad = vec2(28.0, 22.0) * s;
    let gap = 16.0 * s;
    // The bottom row is pinned to the bottom ("margin-top: auto").
    let button = WbButton::new(GO_TO_FIRST).size(ButtonSize::Footer).kind(ButtonKind::DangerPrimary);
    let button_h = metrics(ui).footer_button_h;
    let bottom =
        Rect::from_min_max(pos2(rect.left() + pad.x, rect.bottom() - pad.y - button_h), rect.max - vec2(pad.x, pad.y));
    let body = Rect::from_min_max(rect.min, pos2(rect.right(), bottom.top() - gap * 0.5));

    let mut scroll_ui =
        ui.new_child(UiBuilder::new().max_rect(body).id_salt("listing-failure").layout(Layout::top_down(Align::Min)));
    // Keep scrolled cards off the strip above (the scroll area clips a few points outside its rect).
    scroll_ui.set_clip_rect(body.intersect(ui.clip_rect()));
    egui::ScrollArea::vertical().id_salt("listing-failure-scroll").auto_shrink([false, false]).show(
        &mut scroll_ui,
        |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(pad.x as i8, pad.y as i8)).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = gap;
                head(ui, model, &p);
                for (i, card) in model.cards.iter().enumerate() {
                    card_ui(ui, card, fixable.get(i).copied().unwrap_or(true), i, &mut events, &p);
                }
                if model.more > 0 {
                    let text = format!(
                        "…and {} more — see Problems in Write",
                        crate::run_loop::group_thousands(model.more as u64)
                    );
                    if link(ui, &text).clicked() {
                        events.push(FailureEvent::MoreProblems);
                    }
                }
            });
        },
    );

    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(bottom)
            .id_salt("listing-failure-bottom")
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 10.0 * s;
    let go = button.enabled(model.first.is_some()).show(&mut row);
    if go.clicked()
        && let Some(loc) = model.first
    {
        events.push(FailureEvent::GoTo(loc));
    }
    let note = text::glyph_text(
        &row,
        TypeRole::Body13,
        BOTTOM_NOTE,
        p.muted,
        TextWrapping::truncate_at_width(row.available_width().max(1.0)),
    );
    let (note_rect, _) = row.allocate_exact_size(note.size(), Sense::hover());
    note.paint(row.painter(), note_rect.min, p.muted);
    ui.advance_cursor_after_rect(rect);
    events
}

/// The 40 px error square with ✕, the title and the sub-line.
fn head(ui: &mut Ui, model: &FailureModel, p: &Palette) {
    let s = metrics(ui).s;
    let square = 40.0 * s;
    let gap = 14.0 * s;
    let width = ui.available_width();
    let room = (width - square - gap).max(1.0);
    let title = text::glyph_text(ui, TypeRole::Title, &model.title, p.ink, TextWrapping::wrap_at_width(room));
    let sub = text::glyph_text(ui, TypeRole::Body13, &model.sub, p.muted, TextWrapping::wrap_at_width(room));
    let text_h = title.size().y + sub.size().y;
    let (rect, _) = ui.allocate_exact_size(vec2(width, text_h.max(square)), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let sq = Rect::from_min_size(pos2(rect.left(), rect.center().y - square / 2.0), vec2(square, square));
    ui.painter().rect_filled(sq, 0.0, p.error);
    icons::paint(ui.painter(), Rect::from_center_size(sq.center(), vec2(18.0, 18.0) * s), Icon::Cross, p.on_error);
    let x = sq.right() + gap;
    let top = rect.center().y - text_h / 2.0;
    title.paint(ui.painter(), pos2(x, top), p.ink);
    sub.paint(ui.painter(), pos2(x, top + title.size().y), p.muted);
}

/// Text laid out in a role's font with another weight.
fn weighted(ui: &Ui, role: TypeRole, weight: Weight, text: &str, wrap: TextWrapping) -> GlyphText {
    let format = text::format_with(text::font_weighted(ui, role, weight), role, Color32::PLACEHOLDER);
    text::layout_glyphs(ui.ctx(), &[(text, format)], wrap)
}

/// The code block's mono format (Mono 13 / 19).
fn code_format(ui: &Ui, weight: Weight, color: Color32) -> TextFormat {
    let font = text::font_weighted(ui, TypeRole::Input, weight);
    let line = 19.0 / 13.0 * font.size;
    TextFormat { line_height: Some(line), ..text::format_with(font, TypeRole::Input, color) }
}

/// One error card: a 1 px `border` frame with a 4 px `error` bar on the
/// left, the head row, and the code block on `canvas`.
fn card_ui(ui: &mut Ui, card: &Card, fixable: bool, index: usize, events: &mut Vec<FailureEvent>, p: &Palette) {
    let s = metrics(ui).s;
    let width = ui.available_width();
    let bar = 4.0 * s;
    let pad = vec2(12.0, 8.0) * s;
    let gap = 10.0 * s;
    let inner_w = (width - bar - 1.0 - 2.0 * pad.x).max(1.0);

    // Head row: title, location link, message (wraps), chip on the right.
    let title = weighted(ui, TypeRole::Body13, Weight::Bold, &card.title, TextWrapping::no_max_width());
    let place = text::layout_glyphs(
        ui.ctx(),
        &[(&card.place, text::format(ui, TypeRole::Input, Color32::PLACEHOLDER))],
        TextWrapping::no_max_width(),
    );
    let chip = weighted(ui, TypeRole::Ui, Weight::SemiBold, &card.chip, TextWrapping::no_max_width());
    let chip_size = chip.size() + 2.0 * vec2(8.0, 2.0) * s + vec2(2.0, 2.0);
    let msg_room = (inner_w - title.size().x - place.size().x - chip_size.x - 3.0 * gap).max(40.0);
    let message = text::glyph_text(ui, TypeRole::Body13, &card.message, p.ink, TextWrapping::wrap_at_width(msg_room));
    let line_h = text::row_height(ui, TypeRole::Body13);
    let head_h = message.size().y.max(chip_size.y).max(line_h) + 2.0 * pad.y;

    // Code block: the line and the carets.
    let code = card.line.as_deref().map(|src| code_block(ui, card, src, p));
    let code_pad = (6.0 * s, 8.0 * s);
    let code_h = code.as_ref().map_or(0.0, |c| c.height + code_pad.0 + code_pad.1);

    let (rect, response) = ui.allocate_exact_size(vec2(width, head_h + code_h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 0.0, p.panel);
    let x0 = rect.left() + bar + pad.x;
    let first_line = rect.top() + pad.y + line_h / 2.0;
    // Title, link and message share the first line's centre.
    title.paint(&painter, pos2(x0, first_line - title.size().y / 2.0), p.error);
    let place_rect =
        Rect::from_min_size(pos2(x0 + title.size().x + gap, first_line - place.size().y / 2.0), place.size());
    let place_response = ui.interact(place_rect, response.id.with(("place", index)), Sense::click());
    place.paint(&painter, place_rect.min, p.accent);
    painter.hline(place_rect.x_range(), place_rect.bottom() - 1.0, Stroke::new(1.0, p.accent));
    focus::ring(ui, &place_response);
    if place_response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Show this line in Write").clicked() {
        events.push(FailureEvent::GoTo(card.loc));
    }
    let msg_top = rect.top() + pad.y + (line_h - text::row_height(ui, TypeRole::Body13)) / 2.0;
    message.paint(&painter, pos2(place_rect.right() + gap, msg_top), p.ink);
    let chip_rect =
        Rect::from_min_size(pos2(rect.right() - pad.x - chip_size.x, first_line - chip_size.y / 2.0), chip_size);
    let enabled = fixable || !matches!(card.action, ErrorAction::Fix(_));
    let chip_response = chip_button(ui, chip_rect, &chip, enabled, response.id.with(("chip", index)), p);
    let chip_response = if enabled { chip_response } else { chip_response.on_disabled_hover_text(FIX_GONE) };
    if chip_response.clicked() {
        events.push(match &card.action {
            ErrorAction::Fix(_) => FailureEvent::Fix(index),
            ErrorAction::Locate => FailureEvent::Locate(card.loc),
            ErrorAction::OpenFile(path) => FailureEvent::Open(path.clone()),
            ErrorAction::GoToLine => FailureEvent::GoTo(card.loc),
        });
    }

    if let Some(code) = code {
        let block = Rect::from_min_max(
            pos2(rect.left() + bar, rect.top() + head_h),
            pos2(rect.right() - 1.0, rect.bottom() - 1.0),
        );
        painter.rect_filled(block, 0.0, p.canvas);
        let clip = painter.with_clip_rect(block.intersect(painter.clip_rect()));
        let origin = pos2(block.left() + pad.x, block.top() + code_pad.0);
        code.paint(&clip, origin, p);
    }
    painter.rect_stroke(rect, CornerRadius::ZERO, Stroke::new(1.0, p.border), StrokeKind::Inside);
    painter.rect_filled(Rect::from_min_max(rect.min, pos2(rect.left() + bar, rect.bottom())), 0.0, p.error);
}

/// The two lines of a card's code block, laid out.
struct CodeBlock {
    number: GlyphText,
    source: GlyphText,
    carets: GlyphText,
    /// Left edge of the carets, from the source's left edge.
    caret_x: f32,
    gutter_w: f32,
    space_w: f32,
    line_h: f32,
    height: f32,
}

impl CodeBlock {
    fn paint(&self, painter: &egui::Painter, origin: egui::Pos2, p: &Palette) {
        self.number.paint(painter, pos2(origin.x + self.gutter_w - self.number.size().x, origin.y), p.ink);
        let bar_x = origin.x + self.gutter_w + self.space_w;
        painter.vline(bar_x, origin.y + 2.0..=origin.y + self.height - 2.0, Stroke::new(1.5, p.label));
        let src_x = bar_x + self.space_w;
        self.source.paint(painter, pos2(src_x, origin.y), p.ink);
        self.carets.paint(painter, pos2(src_x + self.caret_x, origin.y + self.line_h), p.error);
    }
}

fn code_block(ui: &Ui, card: &Card, src: &str, p: &Palette) -> CodeBlock {
    let ctx = ui.ctx();
    let plain = code_format(ui, Weight::Regular, p.ink);
    let bold = code_format(ui, Weight::Bold, p.error);
    let line_h = plain.line_height.unwrap_or(plain.font_id.size * 1.4);
    let space_w = ctx.fonts_mut(|f| f.glyph_width(&plain.font_id, ' '));
    let number = text::layout_glyphs(ctx, &[(&line_no(card.loc.line), plain.clone())], TextWrapping::no_max_width());
    let source = text::layout_glyphs(ctx, &[(src, plain.clone())], TextWrapping::no_max_width());
    let carets = "^".repeat(card.caret.len().max(1));
    let tail = card.hint.as_ref().map(|h| format!("{carets} {h}")).unwrap_or(carets);
    let carets = text::layout_glyphs(ctx, &[(&tail, bold)], TextWrapping::no_max_width());
    let prefix: String = src.chars().take(card.caret.start).collect();
    let caret_x = if prefix.is_empty() {
        0.0
    } else {
        text::layout_glyphs(ctx, &[(&prefix, plain)], TextWrapping::no_max_width()).size().x
    };
    CodeBlock { gutter_w: number.size().x, number, source, carets, caret_x, space_w, line_h, height: 2.0 * line_h }
}

/// A card's action chip: 1 px `ink` border, 12/600 text, padding 2 × 8.
fn chip_button(ui: &mut Ui, rect: Rect, text: &GlyphText, enabled: bool, id: egui::Id, p: &Palette) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let response = ui.interact(rect, id, sense);
    let label = text.galley.text().to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &label));
    let (border, fg) = if enabled { (p.ink, p.ink) } else { (p.cell_border, p.disabled) };
    let bg = if enabled && response.hovered() { p.btn_hover } else { p.panel };
    ui.painter().rect(rect, CornerRadius::same(p.btn_radius), bg, Stroke::new(1.0, border), StrokeKind::Inside);
    text.paint(ui.painter(), rect.center() - text.size() / 2.0, fg);
    focus::ring(ui, &response);
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

/// An `accent` Body13 link, underlined while hovered.
fn link(ui: &mut Ui, label: &str) -> Response {
    let p = palette(ui);
    let laid = text::glyph_text(
        ui,
        TypeRole::Body13,
        label,
        p.accent,
        TextWrapping::wrap_at_width(ui.available_width().max(1.0)),
    );
    let (rect, response) = allocate(ui, laid.size(), true, Sense::click());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, p.accent);
        if response.hovered() {
            ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, p.accent));
        }
    }
    focus::ring(ui, &response);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_name_short_folders_and_written_paths() {
        let sep = MAIN_SEPARATOR;
        let long: PathBuf = ["labs", "lab5", "course", "lib"].iter().collect();
        assert_eq!(short_dir(&long), format!("…{sep}lab5{sep}course{sep}lib{sep}"));
        let short: PathBuf = ["lab5", "lib"].iter().collect();
        assert_eq!(short_dir(&short), format!("lab5{sep}lib{sep}"));
        assert_eq!(quoted_path("        .include \"lib/print_macros.asm\"  # io"), Some("lib/print_macros.asm".into()));
        assert_eq!(quoted_path(".include lib"), None);
        let (expanded, map) = expand_tabs("\tjal\tfac", 4);
        assert_eq!(expanded, "    jal fac");
        assert_eq!((map(0), map(1), map(4), map(5), map(8)), (0, 4, 7, 8, 11));
    }
}
