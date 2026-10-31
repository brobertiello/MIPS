//! The included-file body shared by the Included file window and the editor's
//! include tabs (WA §7.1–7.2, WN §10): a read-only, virtualised view of one
//! `.include`d file.
//!
//! * Rows are Mono 13 on 25 px (the `Code` role), with 6 px above the first
//!   and below the last.
//! * A 26 px gutter holds the breakpoint: a filled `bp` dot, a disabled one as
//!   a `bp_off` ring, and on the hovered row a ghost (`panel` dot in a 2 px
//!   `border` ring) on a `canvas` row with the hint
//!   `hover · click the gutter to add a breakpoint` at the right (Mono 12, as on the board). Clicking
//!   the gutter (dot or number) toggles the line's breakpoint.
//! * Line numbers: 32 px, right-aligned, 14 px before the code, `faint`
//!   (`muted` on a tinted row), in the error / warning colour when the
//!   assembler reported something on the line (hover = the messages).
//! * Code is coloured by the editor's highlighter
//!   ([`highlight::classify_line`] + [`highlight::CodeStyle`]), so there is
//!   one MIPS highlighter in the app.
//! * The PC line: `cur_bg` with the 4 px `cur_bar` and `next →` at the right
//!   (Phosphor's inverted rows set every run in `cur_ink`).
//! * Find matches (W-CHROME's read-only find) sit on `hi_bg`; the current
//!   one is outlined in `accent`.
//!
//! The gutter stays put while the code scrolls sideways under it.

use super::ViewerEvent;
use crate::breakpoint_list::BreakpointBook;
use crate::panels::editor::gutter::{self, Mark, NumberTone};
use crate::panels::editor::highlight::{self, CodeStyle, DocNames, TokenKind};
use crate::theme::{Palette, palette};
use crate::wb::table::{self, RowState};
use crate::wb::text::{self, Weight};
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::{CCursor, LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CursorIcon, FontId, Id, Pos2, Rect, ScrollArea, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};
use mips_core::program::SourceLoc;
use mips_core::{Diagnostic, Machine, Severity};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;

/// Board px of the breakpoint column.
pub const GUTTER_PX: f32 = 26.0;
/// Board px of the line-number column.
pub const NUMBERS_PX: f32 = 32.0;
/// Board px between a number and the code.
pub const NUMBER_PAD_PX: f32 = 14.0;
/// Board px above the first row and below the last.
pub const PAD_Y_PX: f32 = 6.0;
/// Board px between a row's hint and the right edge.
pub const HINT_PAD_PX: f32 = 14.0;
/// Board px of a breakpoint dot.
pub const DOT_PX: f32 = 10.0;

/// The hint on the hovered row of a line that can hold a breakpoint (WA §7.2).
pub const ADD_HINT: &str = "hover · click the gutter to add a breakpoint";
/// The hint on the hovered row of a line that has a breakpoint.
pub const REMOVE_HINT: &str = "hover · click the gutter to remove the breakpoint";
/// The hint on the PC line.
pub const NEXT_HINT: &str = "next →";

/// Scroll and caret state of an include body (one per include tab).
#[derive(Clone, Debug, Default)]
pub struct IncludeScroll {
    pub offset: Vec2,
    pub caret_line: Option<u32>,
}

/// What the include body draws.
pub struct IncludeBodyCtx<'a> {
    pub file: u16,
    pub name: &'a str,
    pub text: &'a str,
    pub diags: &'a [Diagnostic],
    pub breakpoints: &'a BreakpointBook,
    pub machine: &'a Machine,
    pub pc_line: Option<u32>,
    pub scroll_to: Option<u32>,
    /// Find matches (line, byte range).
    pub highlights: &'a [(u32, Range<usize>)],
    /// The current match, outlined.
    pub current: Option<(u32, Range<usize>)>,
    pub scroll: &'a mut IncludeScroll,
}

/// Whether the loaded program's file `file` is the included file `name`
/// (after a failed assembly the build's file list can differ from the
/// program's, so addresses are only trusted when the names agree).
fn program_has(machine: &Machine, file: u16, name: &str) -> bool {
    machine.program.as_ref().and_then(|p| p.files.get(usize::from(file))).is_some_and(|f| f.name == name)
}

/// The breakpoints on the lines of included file `file` (named `name`):
/// line → enabled. From the loaded program's addresses when it has this
/// file, else from the lines the book remembers for `name`.
pub fn breakpoint_lines(file: u16, name: &str, machine: &Machine, book: &BreakpointBook) -> HashMap<u32, bool> {
    let mut out = HashMap::new();
    if program_has(machine, file, name)
        && let Some(program) = &machine.program
    {
        let line_of = |addr: &u32| program.text_at(*addr).map(|e| e.loc).filter(|l| l.file == file).map(|l| l.line);
        for line in machine.breakpoints.iter().filter_map(line_of) {
            out.insert(line, true);
        }
        for line in book.disabled_addrs.iter().filter_map(line_of) {
            out.entry(line).or_insert(false);
        }
    } else {
        let mine = |b: &&crate::breakpoint_list::SavedBreakpoint| b.file.as_deref() == Some(name);
        for b in book.lines.iter().filter(mine) {
            out.insert(b.line, true);
        }
        for b in book.disabled.iter().filter(mine) {
            out.entry(b.line).or_insert(false);
        }
    }
    out
}

/// The lines of `file` that hold assembled code (`None`: unknown, every line may).
pub fn code_lines(file: u16, name: &str, machine: &Machine) -> Option<HashSet<u32>> {
    if !program_has(machine, file, name) {
        return None;
    }
    let program = machine.program.as_ref()?;
    Some(program.text.iter().filter(|e| e.loc.file == file).map(|e| e.loc.line).collect())
}

/// What the assembler said about one line: the worst severity and every message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineDiag {
    pub severity: Severity,
    pub messages: Vec<String>,
}

/// The diagnostics of `file`, by line.
pub fn line_diags(file: u16, diags: &[Diagnostic]) -> HashMap<u32, LineDiag> {
    let mut out: HashMap<u32, LineDiag> = HashMap::new();
    for d in diags.iter().filter(|d| d.loc.file == file) {
        let entry = out.entry(d.loc.line).or_insert_with(|| LineDiag { severity: d.severity, messages: Vec::new() });
        if d.is_error() {
            entry.severity = Severity::Error;
        }
        entry.messages.push(d.message.clone());
    }
    out
}

/// The text of one line, without the `'\r'` of a CRLF file.
fn line_text(line: &str) -> &str {
    line.strip_suffix('\r').unwrap_or(line)
}

/// The names `text` defines, cached in egui's memory per file and text.
fn names_of(ui: &Ui, file: u16, text: &str) -> Arc<DocNames> {
    let mut hasher = std::hash::DefaultHasher::new();
    text.hash(&mut hasher);
    let hash = hasher.finish();
    let id = Id::new(("mips-include-names", file));
    if let Some((h, names)) = ui.data(|d| d.get_temp::<(u64, Arc<DocNames>)>(id))
        && h == hash
    {
        return names;
    }
    let names = Arc::new(highlight::collect_names(text));
    ui.data_mut(|d| d.insert_temp(id, (hash, names.clone())));
    names
}

/// How a row is set: plain, the PC line, or hovered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowLook {
    Plain,
    Pc,
    Hover,
}

impl RowLook {
    /// The row's fill (`None` = the panel).
    pub fn fill(self, p: &Palette) -> Option<Color32> {
        match self {
            RowLook::Plain => None,
            RowLook::Pc => Some(p.cur_bg),
            RowLook::Hover => Some(p.canvas),
        }
    }

    /// The colour every run of the row takes instead of its own (Phosphor's PC line).
    pub fn ink(self, p: &Palette) -> Option<Color32> {
        match self {
            RowLook::Pc => table::row_ink(RowState::Current, p),
            _ => None,
        }
    }
}

/// The highlighted layout job of one line: the editor's token colours
/// ([`highlight::CodeStyle::format`], comments `muted` on the PC line),
/// find matches on `hi_bg` (in `hi_ink` on Phosphor), every run in the
/// row's ink on an inverted Phosphor row.
pub fn line_job(
    line: &str,
    names: &DocNames,
    style: &CodeStyle,
    p: &Palette,
    look: RowLook,
    matches: &[Range<usize>],
) -> LayoutJob {
    let mut job = LayoutJob { wrap: TextWrapping::no_max_width(), ..Default::default() };
    job.keep_trailing_whitespace = true;
    let ink = look.ink(p);
    let tinted = look == RowLook::Pc;
    let mut push = |range: Range<usize>, kind: TokenKind, hit: bool| {
        if range.is_empty() {
            return;
        }
        let mut format: TextFormat = style.format(kind, p, p.ink, tinted);
        format.valign = egui::Align::Min;
        if let Some(ink) = ink {
            format.color = ink;
        }
        if hit {
            format.background = p.hi_bg;
            if p.is_phosphor() {
                format.color = p.hi_ink;
            }
        }
        job.append(&line[range], 0.0, format);
    };
    for tok in highlight::classify_line(line, Some(names)) {
        // Split the token at the edges of the find matches.
        let mut at = tok.range.start;
        let mut cuts: Vec<(usize, usize)> = matches
            .iter()
            .filter(|m| m.start < tok.range.end && m.end > tok.range.start)
            .map(|m| (m.start.max(tok.range.start), m.end.min(tok.range.end)))
            .collect();
        cuts.sort_unstable();
        for (start, end) in cuts {
            if start < at || !line.is_char_boundary(start) || !line.is_char_boundary(end) {
                continue;
            }
            push(at..start, tok.kind, false);
            push(start..end, tok.kind, true);
            at = end;
        }
        push(at..tok.range.end, tok.kind, false);
    }
    if job.sections.is_empty() {
        job.append("", 0.0, style.format(TokenKind::Whitespace, p, p.ink, tinted));
    }
    job
}

/// Horizontal and vertical layout of the body, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    pub gutter_w: f32,
    pub numbers_w: f32,
    pub number_pad: f32,
    pub row_h: f32,
    pub pad_y: f32,
    pub hint_pad: f32,
    /// Chrome scale.
    pub s: f32,
}

impl Geometry {
    pub fn of(ui: &Ui) -> Self {
        let s = metrics(ui).s;
        Self {
            gutter_w: GUTTER_PX * s,
            numbers_w: metrics::text_w(ui, NUMBERS_PX, true),
            number_pad: NUMBER_PAD_PX * s,
            row_h: text::row_height(ui, TypeRole::Code).round(),
            pad_y: PAD_Y_PX * s,
            hint_pad: HINT_PAD_PX * s,
            s,
        }
    }

    /// Gutter, numbers and their padding: where the code starts.
    pub fn code_left(&self) -> f32 {
        self.gutter_w + self.numbers_w + self.number_pad
    }

    /// The height of `rows` rows with the padding.
    pub fn height(&self, rows: usize) -> f32 {
        rows as f32 * self.row_h + 2.0 * self.pad_y
    }
}

/// The style of the code: the `Code` role's font, instructions and labels in
/// the theme's strong weight, rows of the role's line height.
fn code_style(ui: &Ui, row_h: f32) -> CodeStyle {
    let font = text::font(ui, TypeRole::Code);
    let weight = if palette(ui).syn_strong_weight >= 600 { Weight::SemiBold } else { Weight::Regular };
    let strong = FontId::new(font.size, text::family(ui.ctx(), true, weight));
    CodeStyle { font, strong, row_height: Some(row_h) }
}

/// Paint a gutter marker: a filled `bp` dot, a disabled `bp_off` ring, or the
/// hover ghost (a `panel` dot in a 2 px `border` ring).
fn paint_marker(painter: &egui::Painter, center: Pos2, mark: Option<Mark>, s: f32, p: &Palette) {
    let r = DOT_PX / 2.0 * s;
    match mark {
        Some(Mark::Ghost) => {
            painter.circle(center, r - s, p.panel, Stroke::new(2.0 * s, p.border));
        }
        Some(mark) => gutter::paint_mark(painter, center, mark, s, p),
        None => {}
    }
}

/// Draw an included file read-only; returns what the user did.
pub fn include_body(ui: &mut Ui, cx: IncludeBodyCtx<'_>) -> Vec<ViewerEvent> {
    let mut events = Vec::new();
    let p = palette(ui);
    let g = Geometry::of(ui);
    let style = code_style(ui, g.row_h);
    let lines: Vec<&str> = cx.text.split('\n').map(line_text).collect();
    let names = names_of(ui, cx.file, cx.text);
    let bps = breakpoint_lines(cx.file, cx.name, cx.machine, cx.breakpoints);
    let code = code_lines(cx.file, cx.name, cx.machine);
    let diags = line_diags(cx.file, cx.diags);
    let char_w = ui.fonts_mut(|f| f.glyph_width(&style.font, '0'));
    let widest = lines.iter().map(|l| l.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>()).max();
    let content_w = g.code_left() + widest.unwrap_or(0) as f32 * char_w + g.hint_pad;
    let content = vec2(content_w, g.height(lines.len()));

    let id = ui.make_persistent_id(("mips-include-body", cx.file));
    let mut area = ScrollArea::both().id_salt(id).auto_shrink([false, false]).scroll_offset(cx.scroll.offset);
    if let Some(line) = cx.scroll_to {
        // The line a third of the way down.
        let target = g.pad_y + line.saturating_sub(1) as f32 * g.row_h - ui.available_height() / 3.0;
        area = area.vertical_scroll_offset(target.clamp(0.0, (content.y - ui.available_height()).max(0.0)));
    }
    let output = area.show_viewport(ui, |ui, viewport| {
        let origin = ui.min_rect().min;
        ui.set_min_size(content.max(viewport.size()));
        let view = viewport.translate(origin.to_vec2());
        let code_clip =
            Rect::from_min_max(pos2(view.left() + g.code_left() - g.number_pad / 2.0, view.top()), view.max)
                .intersect(ui.clip_rect());
        let first = ((viewport.top() - g.pad_y) / g.row_h).floor().max(0.0) as usize;
        let last = (((viewport.bottom() - g.pad_y) / g.row_h).ceil().max(0.0) as usize).min(lines.len());
        for (idx, &text) in lines.iter().enumerate().take(last).skip(first) {
            let line_no = idx as u32 + 1;
            let top = origin.y + g.pad_y + idx as f32 * g.row_h;
            let row = Rect::from_min_size(pos2(view.left(), top), vec2(view.width(), g.row_h));
            let gutter_rect =
                Rect::from_min_size(row.min, vec2(g.gutter_w + g.numbers_w + g.number_pad / 2.0, g.row_h));
            let row_resp = ui.interact(row, id.with(("row", idx)), Sense::click());
            let gutter_resp = ui
                .interact(gutter_rect, id.with(("gutter", idx)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            let hovered = row_resp.hovered() || gutter_resp.hovered();
            let bp = bps.get(&line_no).copied();
            let breakable = code.as_ref().is_none_or(|c| c.contains(&line_no));
            let is_pc = cx.pc_line == Some(line_no);
            let look = if is_pc {
                RowLook::Pc
            } else if hovered {
                RowLook::Hover
            } else {
                RowLook::Plain
            };
            let painter = ui.painter();
            if look == RowLook::Pc {
                table::row_bg(painter, row, RowState::Current, &p);
            } else if let Some(fill) = look.fill(&p) {
                painter.rect_filled(row, 0.0, fill);
            }
            crate::wb::focus::ring(ui, &row_resp);
            crate::wb::focus::ring(ui, &gutter_resp);
            // Code.
            let matches: Vec<Range<usize>> =
                cx.highlights.iter().filter(|(l, _)| *l == line_no).map(|(_, r)| r.clone()).collect();
            let job = line_job(text, &names, &style, &p, look, &matches);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let text_pos = pos2(origin.x + g.code_left(), top + (g.row_h - galley.size().y) / 2.0);
            let code_painter = painter.with_clip_rect(code_clip);
            code_painter.galley(text_pos, galley.clone(), p.ink);
            if let Some((_, range)) = cx.current.as_ref().filter(|(l, _)| *l == line_no)
                && text.is_char_boundary(range.start.min(text.len()))
                && text.is_char_boundary(range.end.min(text.len()))
            {
                let start = text[..range.start.min(text.len())].chars().count();
                let end = text[..range.end.min(text.len())].chars().count();
                let a = galley.pos_from_cursor(CCursor::new(start));
                let b = galley.pos_from_cursor(CCursor::new(end));
                let rect = Rect::from_min_max(a.min, pos2(b.max.x, a.max.y)).translate(text_pos.to_vec2());
                code_painter.rect_stroke(rect.expand(1.0), 0.0, Stroke::new(1.5 * g.s, p.accent), StrokeKind::Outside);
            }
            // Gutter: marker and number.
            let ghost = hovered && breakable && !is_pc;
            let mark = match bp {
                Some(true) => Some(Mark::Breakpoint),
                Some(false) => Some(Mark::DisabledBreakpoint),
                None => ghost.then_some(Mark::Ghost),
            };
            paint_marker(painter, pos2(row.left() + g.gutter_w / 2.0, row.center().y), mark, g.s, &p);
            let diag = diags.get(&line_no);
            let tone = if look == RowLook::Pc {
                NumberTone::Tinted
            } else if cx.scroll.caret_line == Some(line_no) {
                NumberTone::Caret
            } else {
                NumberTone::Plain
            };
            let (mut num_color, bold) = gutter::number_color(tone, &p);
            if let Some(d) = diag {
                num_color = if d.severity == Severity::Error { p.error } else { p.warn };
            }
            if let Some(ink) = look.ink(&p) {
                num_color = ink;
            }
            let num_font = if bold {
                FontId::new(style.font.size, text::family(ui.ctx(), true, Weight::SemiBold))
            } else {
                style.font.clone()
            };
            let num = painter.layout_no_wrap(line_no.to_string(), num_font, num_color);
            let num_right = row.left() + g.gutter_w + g.numbers_w;
            painter.galley(pos2(num_right - num.size().x, top + (g.row_h - num.size().y) / 2.0), num, num_color);
            // Hint at the right.
            let hint = if is_pc {
                Some((NEXT_HINT, Weight::Bold, look.ink(&p).unwrap_or(p.hi_ink)))
            } else if hovered && (breakable || bp.is_some()) {
                Some((if bp.is_some() { REMOVE_HINT } else { ADD_HINT }, Weight::Regular, p.muted))
            } else {
                None
            };
            if let Some((hint, weight, color)) = hint {
                let format = TextFormat {
                    font_id: text::font_weighted(ui, TypeRole::CodeHint, weight),
                    color,
                    ..Default::default()
                };
                let laid = text::layout_glyphs(ui.ctx(), &[(hint, format)], TextWrapping::no_max_width());
                let pos = pos2(row.right() - g.hint_pad - laid.size().x, row.center().y - laid.size().y / 2.0);
                let behind = Rect::from_min_size(pos, laid.size()).expand2(vec2(6.0 * g.s, 0.0));
                let fill = look.fill(&p).unwrap_or(p.panel);
                ui.painter().rect_filled(behind.intersect(row), 0.0, fill);
                laid.paint(ui.painter(), pos, color);
            }
            // Clicks: the gutter toggles the breakpoint, the code places the caret.
            let gutter_resp = match diag {
                Some(d) => gutter_resp.on_hover_text(d.messages.join("\n")),
                None => gutter_resp,
            };
            if gutter_resp.clicked() {
                events.push(ViewerEvent::ToggleBreakpoint(SourceLoc::new(cx.file, line_no)));
            } else if row_resp.clicked() {
                cx.scroll.caret_line = Some(line_no);
            }
        }
    });
    cx.scroll.offset = output.state.offset;
    events
}

#[cfg(test)]
mod tests;
