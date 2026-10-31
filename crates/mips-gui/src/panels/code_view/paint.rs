//! CODE view row painting (RC §3.1, §3.5): one painter pass per row, no
//! widgets per cell.
//!
//! A row is `[gutter 26][line no. 32|50 + 14][label 86][mnemonic 54]
//! [operands 230 (180 below 640 px)][comment flex][hint, margin 10 / 14]`,
//! every width scaled by `code_font_size / 13` ([`Columns`]). The hint is laid
//! out first, the comment gets what is left; operands, comments and labels on
//! lines with a mnemonic end in `…` when they do not fit, and a label on a
//! line of its own runs on to the right.
//!
//! Row kinds (cur / run / bad / warn), the selected and the revealed row set
//! the fill, the 4 px bar and the colours: `faint` stays on the panel only,
//! tinted rows use `muted`, and on Phosphor's inverted current row every glyph
//! is `cur_ink`. The laid-out texts are cached per row in [`RowCache`], keyed
//! by (snapshot, theme, font size, width).

use super::hints::Hint;
use super::lines::{CodeLine, MnKind};
use super::story::RowKind;
use crate::theme::{Palette, ThemeId};
use crate::wb::TypeRole;
use crate::wb::metrics::text_w;
use crate::wb::table::{self, RowState};
use crate::wb::text::{self, GlyphText, Weight};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{Color32, FontId, Painter, Pos2, Rect, Stroke, StrokeKind, Ui, pos2};
use std::collections::HashMap;

/// Board widths (px at 13 px code text).
pub const GUTTER_PX: f32 = 26.0;
pub const NUMBER_PX: f32 = 32.0;
pub const NUMBER_PAD_PX: f32 = 14.0;
pub const LABEL_PX: f32 = 86.0;
pub const MNEMONIC_PX: f32 = 54.0;
pub const OPERANDS_PX: f32 = 230.0;
/// The operand column below [`NARROW_PX`].
pub const OPERANDS_NARROW_PX: f32 = 180.0;
/// Room kept at the end of the operand column.
pub const OPERANDS_PAD_PX: f32 = 8.0;
/// Panels narrower than this get the narrow operand column.
pub const NARROW_PX: f32 = 640.0;
pub const HINT_LEFT_PX: f32 = 10.0;
/// The narrowest room a hint or a comment is cut into; with less it is
/// dropped from the row (and shown in its tooltip).
pub const HINT_MIN_PX: f32 = 28.0;
pub const HINT_RIGHT_PX: f32 = 14.0;
/// The breakpoint dot's diameter.
pub const DOT_PX: f32 = 10.0;
/// How strongly a revealed row is tinted with the accent at the start of its flash.
pub const FLASH_ALPHA: f32 = 0.3;

/// The x offsets (from the row's left edge) of the columns.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Columns {
    /// The row's width.
    pub width: f32,
    pub gutter: f32,
    /// Right edge of the right-aligned line numbers.
    pub number_right: f32,
    pub label: f32,
    pub mnemonic: f32,
    pub operands: f32,
    /// Where the comment starts.
    pub comment: f32,
    /// Room kept at the end of the operand column.
    pub operands_pad: f32,
    pub hint_left: f32,
    pub hint_right: f32,
}

impl Columns {
    /// The columns of a `width` points wide panel whose widest line number is
    /// `widest` points wide.
    pub fn new(ui: &Ui, width: f32, widest: f32) -> Self {
        let w = |px: f32| text_w(ui, px, true);
        let gutter = w(GUTTER_PX);
        let number_right = gutter + w(NUMBER_PX).max(widest.ceil());
        let label = number_right + w(NUMBER_PAD_PX);
        let mnemonic = label + w(LABEL_PX);
        let operands = mnemonic + w(MNEMONIC_PX);
        let ops_w = if width < NARROW_PX * crate::wb::metrics(ui).s { OPERANDS_NARROW_PX } else { OPERANDS_PX };
        Self {
            width,
            gutter,
            number_right,
            label,
            mnemonic,
            operands,
            comment: operands + w(ops_w),
            operands_pad: w(OPERANDS_PAD_PX),
            hint_left: w(HINT_LEFT_PX),
            hint_right: w(HINT_RIGHT_PX),
        }
    }
}

/// Whether the line has an enabled or a disabled breakpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dot {
    None,
    On,
    Off,
}

/// Everything that decides how a row looks.
#[derive(Clone, Copy, Debug)]
pub struct RowLook {
    pub kind: RowKind,
    pub selected: bool,
    /// The revealed row's flash, 1 → 0.
    pub flash: Option<f32>,
    pub dot: Dot,
    pub gutter_hovered: bool,
}

impl RowLook {
    fn state(&self) -> RowState {
        match self.kind {
            RowKind::Normal => RowState::Normal,
            RowKind::Cur => RowState::Current,
            RowKind::Run => RowState::Running,
            RowKind::Bad => RowState::Error,
            RowKind::Warn => RowState::Warning,
        }
    }

    /// Whether the row sits on a tint (faint text switches to muted there).
    pub fn tinted(&self) -> bool {
        self.kind != RowKind::Normal || self.selected
    }
}

/// The colours of a row's texts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Inks {
    pub number: Color32,
    pub label: Color32,
    pub mnemonic: Color32,
    pub operands: Color32,
    pub string: Color32,
    pub comment: Color32,
    pub hint: Color32,
}

/// The colours of a row of `kind` (on a tint when `tinted`) for a mnemonic of `mn`.
pub fn inks(p: &Palette, kind: RowKind, tinted: bool, mn: Option<MnKind>) -> Inks {
    let quiet = if tinted { p.muted } else { p.faint };
    let mnemonic = match mn {
        Some(MnKind::Pseudo) => p.syn.pseudo,
        Some(MnKind::Directive) => p.syn.dir,
        Some(MnKind::Macro) => p.syn.mac,
        _ => p.syn.ins,
    };
    let hint = match kind {
        RowKind::Normal => quiet,
        RowKind::Cur => p.hi_ink,
        RowKind::Run => p.accent,
        RowKind::Bad => p.error,
        RowKind::Warn => p.warn,
    };
    // `label` never sits on `field` (SS §1.2), the Light running row's fill: there it darkens to `hi_ink`.
    let label = if kind == RowKind::Run && p.run_bg == p.field && p.syn.lab == p.label { p.hi_ink } else { p.syn.lab };
    let inks = Inks { number: quiet, label, mnemonic, operands: p.syn.reg, string: p.syn.string, comment: quiet, hint };
    // Phosphor's inverted current row: one ink, syntax colours off.
    match (kind, p.cur_ink) {
        (RowKind::Cur, Some(ink)) => {
            Inks { number: ink, label: ink, mnemonic: ink, operands: ink, string: ink, comment: ink, hint: ink }
        }
        _ => inks,
    }
}

/// The weight of a row kind's hint (`strong` hints only).
pub fn hint_weight(kind: RowKind, strong: bool) -> Weight {
    match kind {
        _ if !strong => Weight::Regular,
        RowKind::Normal => Weight::Regular,
        RowKind::Warn => Weight::SemiBold,
        RowKind::Cur | RowKind::Run | RowKind::Bad => Weight::Bold,
    }
}

/// The weight of instructions and labels (`syn_w`: 600, 700 on Phosphor).
fn strong_weight(p: &Palette) -> Weight {
    if p.syn_strong_weight >= 700 { Weight::Bold } else { Weight::SemiBold }
}

/// A row's laid-out texts (positions relative to the row's left edge).
#[derive(Clone)]
pub struct RowText {
    /// What the texts were laid out for.
    stamp: (RowKind, bool, Option<Hint>),
    number: GlyphText,
    label: Option<GlyphText>,
    mnemonic: Option<GlyphText>,
    operands: Option<GlyphText>,
    comment: Option<GlyphText>,
    hint: Option<GlyphText>,
    /// Where the operands start (after a mnemonic that overflowed its column).
    operands_x: f32,
    /// Where the comment starts (after operands that overflowed their column).
    comment_x: f32,
    /// Texts cut with "…" (shown in full in the row's tooltip).
    pub elided: Vec<String>,
}

/// The cache key of laid-out rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CacheKey {
    pub snapshot_gen: u64,
    pub theme: ThemeId,
    pub font_size: f32,
    pub width: f32,
    /// Which file's rows (with the program's identity) the rows index.
    pub file: (usize, u16),
}

/// Laid-out rows, kept while the key holds.
#[derive(Default)]
pub struct RowCache {
    key: Option<CacheKey>,
    rows: HashMap<usize, RowText>,
}

impl std::fmt::Debug for RowCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RowCache").field("key", &self.key).field("rows", &self.rows.len()).finish()
    }
}

impl RowCache {
    /// Forget every row when the key changes.
    pub fn begin(&mut self, key: CacheKey) {
        if self.key != Some(key) {
            self.key = Some(key);
            self.rows.clear();
        }
    }

    /// How many rows are laid out.
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The laid-out texts of row `index`, laid out again when its look or hint changed.
    pub fn get(
        &mut self,
        ui: &Ui,
        index: usize,
        line: &CodeLine,
        look: &RowLook,
        hint: Option<&Hint>,
        cols: &Columns,
    ) -> &RowText {
        let stamp = (look.kind, look.tinted(), hint.cloned());
        let fresh = self.rows.get(&index).is_some_and(|r| r.stamp == stamp);
        if !fresh {
            let laid = layout_row(ui, line, look, hint, cols, stamp);
            self.rows.insert(index, laid);
        }
        &self.rows[&index]
    }
}

fn one_line(ui: &Ui, runs: &[(&str, TextFormat)], max: f32) -> GlyphText {
    let wrap = if max.is_finite() {
        TextWrapping { max_width: max.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') }
    } else {
        TextWrapping::no_max_width()
    };
    text::layout_glyphs(ui.ctx(), runs, wrap)
}

/// The operands with string and character literals in their own colour.
fn operand_runs(text: &str, plain: &TextFormat, string: &TextFormat) -> Vec<(String, TextFormat)> {
    let mut runs: Vec<(String, TextFormat)> = Vec::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut current = String::new();
    let push = |runs: &mut Vec<(String, TextFormat)>, s: &mut String, in_str: bool| {
        if !s.is_empty() {
            runs.push((std::mem::take(s), if in_str { string.clone() } else { plain.clone() }));
        }
    };
    for c in text.chars() {
        match quote {
            Some(q) => {
                current.push(c);
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                    push(&mut runs, &mut current, true);
                }
            }
            None if c == '"' || c == '\'' => {
                push(&mut runs, &mut current, false);
                quote = Some(c);
                current.push(c);
            }
            None => current.push(c),
        }
    }
    push(&mut runs, &mut current, quote.is_some());
    runs
}

fn layout_row(
    ui: &Ui,
    line: &CodeLine,
    look: &RowLook,
    hint: Option<&Hint>,
    cols: &Columns,
    stamp: (RowKind, bool, Option<Hint>),
) -> RowText {
    let width = cols.width;
    let p = crate::theme::palette(ui);
    let ink = inks(&p, look.kind, look.tinted(), line.mn_kind);
    let regular = text::font(ui, TypeRole::Code);
    let strong = text::font_weighted(ui, TypeRole::Code, strong_weight(&p));
    let fmt = |font: &FontId, color: Color32| TextFormat::simple(font.clone(), color);
    let mut elided = Vec::new();

    let number = one_line(ui, &[(&super::lines::line_number(line.loc.line), fmt(&regular, ink.number))], f32::INFINITY);

    let has_statement = !line.mnemonic.is_empty();
    // The statement first: its mnemonic and operands are never covered. The
    // operands are cut at the row's end in a narrow panel with large text.
    let mnemonic = has_statement.then(|| {
        let font = if matches!(line.mn_kind, Some(MnKind::Real | MnKind::Pseudo)) { &strong } else { &regular };
        one_line(ui, &[(&line.mnemonic, fmt(font, ink.mnemonic))], f32::INFINITY)
    });
    let space = ui.ctx().fonts_mut(|f| f.glyph_width(&regular, ' '));
    let operands_x = match &mnemonic {
        Some(m) => cols.operands.max(cols.mnemonic + m.size().x + space),
        None => cols.operands,
    };
    let operands = (!line.operands.is_empty()).then(|| {
        let runs = operand_runs(&line.operands, &fmt(&regular, ink.operands), &fmt(&regular, ink.string));
        let refs: Vec<(&str, TextFormat)> = runs.iter().map(|(t, f)| (t.as_str(), f.clone())).collect();
        let end = (cols.comment - cols.operands_pad).min(width - cols.hint_right);
        let laid = one_line(ui, &refs, end - operands_x);
        if laid.galley.elided {
            elided.push(line.operands.clone());
        }
        laid
    });
    let statement_end = match (&operands, &mnemonic) {
        (Some(o), _) => operands_x + o.size().x,
        (None, Some(m)) => cols.mnemonic + m.size().x,
        (None, None) => cols.label,
    };

    // Then the hint, right-aligned in the room the statement leaves (R89): it
    // is cut with "…" there, or dropped when not even a few characters fit
    // (its text is then in the row's tooltip). The comment gets what is left.
    let hint_laid = hint.filter(|h| !h.text.is_empty()).and_then(|h| {
        let weight = hint_weight(look.kind, h.strong);
        let font = text::font_weighted(ui, TypeRole::CodeHint, weight);
        let free = width - cols.hint_right - cols.hint_left - if has_statement { statement_end } else { cols.label };
        let max = (width - cols.comment).max(40.0).min(free);
        if max < text_w(ui, HINT_MIN_PX, true) {
            elided.push(h.text.clone());
            return None;
        }
        let laid = one_line(ui, &[(&h.text, fmt(&font, ink.hint))], max);
        if laid.galley.elided {
            elided.push(h.text.clone());
        }
        Some(laid)
    });
    let hint_room = hint_laid.as_ref().map_or(cols.hint_right, |h| h.size().x + cols.hint_left + cols.hint_right);

    let label = (!line.labels.is_empty()).then(|| {
        // A label on a line of its own runs on to the right; next to a mnemonic it is cut.
        let max = if has_statement { cols.mnemonic - cols.label - 4.0 } else { width - hint_room - cols.label };
        let laid = one_line(ui, &[(&line.labels, fmt(&strong, ink.label))], max);
        if laid.galley.elided {
            elided.push(line.labels.clone());
        }
        laid
    });
    let comment_x = match &operands {
        Some(o) => cols.comment.max(operands_x + o.size().x + space),
        None => cols.comment,
    };
    let comment = (!line.comment.is_empty()).then_some(line.comment.as_str()).and_then(|c| {
        let room = width - hint_room - comment_x;
        if room < text_w(ui, HINT_MIN_PX, true) {
            // No room left for even "…": the comment is in the tooltip only.
            elided.push(c.to_string());
            return None;
        }
        let laid = one_line(ui, &[(c, fmt(&regular, ink.comment))], room);
        if laid.galley.elided {
            elided.push(c.to_string());
        }
        Some(laid)
    });
    RowText { stamp, number, label, mnemonic, operands, comment, hint: hint_laid, operands_x, comment_x, elided }
}

/// Paint a row's fill, bar, selection, flash and breakpoint dot.
pub fn paint_background(painter: &Painter, rect: Rect, cols: &Columns, look: &RowLook, p: &Palette, s: f32) {
    let state = look.state();
    if look.selected && state == RowState::Normal {
        painter.rect_filled(rect, 0.0, p.raised);
    }
    table::row_bg(painter, rect, state, p);
    if look.selected && state != RowState::Normal {
        painter.rect_stroke(rect.shrink(0.5), 0.0, Stroke::new(1.0, p.accent), StrokeKind::Inside);
    }
    if let Some(f) = look.flash {
        painter.rect_filled(rect, 0.0, p.accent.gamma_multiply(FLASH_ALPHA * f.clamp(0.0, 1.0)));
    }
    let center = pos2(rect.left() + cols.gutter / 2.0, rect.center().y);
    let r = DOT_PX / 2.0 * s;
    match look.dot {
        Dot::On => {
            painter.circle_filled(center, r, p.bp);
        }
        Dot::Off => {
            painter.circle_filled(center, r, p.bp_off);
        }
        Dot::None if look.gutter_hovered => {
            painter.circle_stroke(center, r - 0.75, Stroke::new(1.5, p.bp.gamma_multiply(0.7)));
        }
        Dot::None => {}
    }
}

/// Paint a row's texts (`ink` colours anything laid out without a colour).
pub fn paint_texts(painter: &Painter, rect: Rect, cols: &Columns, laid: &RowText, ink: Color32) {
    let cy = rect.center().y;
    let at = |g: &GlyphText, x: f32| -> Pos2 { pos2(rect.left() + x, cy - g.size().y / 2.0) };
    let put = |g: &GlyphText, x: f32| g.paint(painter, at(g, x), ink);
    put(&laid.number, cols.number_right - laid.number.size().x);
    if let Some(g) = &laid.label {
        put(g, cols.label);
    }
    if let Some(g) = &laid.mnemonic {
        put(g, cols.mnemonic);
    }
    if let Some(g) = &laid.operands {
        put(g, laid.operands_x);
    }
    if let Some(g) = &laid.comment {
        put(g, laid.comment_x);
    }
    if let Some(g) = &laid.hint {
        put(g, rect.width() - cols.hint_right - g.size().x);
    }
}

/// The size of a row: `code_font_size + 12` points tall (25 at 13 px).
pub fn row_height(ui: &Ui) -> f32 {
    (text::font(ui, TypeRole::Code).size + 12.0).round()
}

/// The width of `text` in the code font.
pub fn code_width(ui: &Ui, text: &str) -> f32 {
    let font = text::font(ui, TypeRole::Code);
    one_line(ui, &[(text, TextFormat::simple(font, Color32::PLACEHOLDER))], f32::INFINITY).size().x
}
