//! Console output: wrapped lines, tokens and folding (RB §9.2).
//!
//! * [`Folds`] finds runs of identical consecutive rows, incrementally: an
//!   append only looks at the new rows, a step back that stays inside the
//!   newest run costs nothing, anything else starts over.
//! * [`DisplayMap`] maps the rows shown (≥ [`FOLD_MIN`] identical rows show
//!   the first [`FOLD_SHOWN`] and then one fold row) to index rows.
//! * [`pieces`] and [`paint_row`] draw one row: text runs in the Console role,
//!   tabs expanded to their stops, and control characters as boxed tokens
//!   (`NUL`, `BEL`, `0x02`, …) instead of the boxes a font would draw.

use super::lines::{LineIndex, char_columns, control_token};
use crate::run_loop::group_thousands;
use crate::theme::Palette;
use crate::wb::text::{self, TypeRole};
use eframe::egui::text::TextWrapping;
use eframe::egui::{Color32, FontId, Painter, Rect, Stroke, StrokeKind, Ui, pos2, vec2};
use std::borrow::Cow;
use std::collections::HashSet;

/// Identical consecutive rows from which a run is folded.
pub const FOLD_MIN: usize = 5;
/// Rows of a folded run shown before its fold row.
pub const FOLD_SHOWN: usize = 4;

/// The fold row's text: `⋯ the same line 996 more times`.
pub fn fold_text(more: usize) -> String {
    let times = if more == 1 { "time" } else { "times" };
    format!("⋯ the same line {} more {times}", group_thousands(more as u64))
}

/// A run of identical rows (index rows `start..start + len`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FoldRun {
    pub start: usize,
    pub len: usize,
}

/// Runs of identical consecutive rows of a [`LineIndex`], kept up to date
/// incrementally. Only complete rows (every row but the last) take part:
/// the last row can still grow. Empty rows never fold.
#[derive(Clone, Debug, Default)]
pub struct Folds {
    /// Closed runs of at least [`FOLD_MIN`] rows, in order.
    runs: Vec<FoldRun>,
    /// The run that ends at the last complete row examined (`len` 0: none).
    open: FoldRun,
    /// The first row not examined yet (the last row when it was examined).
    next: usize,
    /// The index state examined: rebuild count, base and logical length.
    seen: (u64, usize, usize),
    /// Folded runs the user expanded, by their first row.
    expanded: HashSet<usize>,
}

impl Folds {
    /// Bring the runs up to date with `idx` (indexing `text`).
    pub fn update(&mut self, idx: &LineIndex, text: &str) {
        let (rebuilds, base, len) = (idx.rebuilds(), idx.base(), idx.logical_len());
        let last = idx.row_count() - 1;
        if (rebuilds, base) != (self.seen.0, self.seen.1) {
            self.reset();
        } else if len < self.seen.2 && last < self.next {
            self.shorten(idx, text, last);
        }
        self.seen = (rebuilds, base, len);
        for i in self.next..last {
            let row = idx.row(text, i);
            if row.is_empty() {
                self.close();
                self.open = FoldRun { start: i + 1, len: 0 };
            } else if self.open.len > 0 && idx.row(text, self.open.start) == row {
                self.open.len += 1;
            } else {
                self.close();
                self.open = FoldRun { start: i, len: 1 };
            }
        }
        self.next = self.next.max(last);
    }

    /// The text was shortened (a step back) and row `last` is now its last
    /// row: forget what was found at and after it, without examining the
    /// rows before it again (a run of at least [`FOLD_MIN`] rows reaching
    /// `last` is the open or a closed run; a shorter one is found by looking
    /// back at most [`FOLD_MIN`] rows).
    fn shorten(&mut self, idx: &LineIndex, text: &str, last: usize) {
        self.next = last;
        if self.open.len > 0 && self.open.start < last {
            self.open.len = self.open.len.min(last - self.open.start);
            return;
        }
        while self.runs.last().is_some_and(|r| r.start >= last) {
            self.runs.pop();
        }
        if let Some(run) = self.runs.last().copied().filter(|r| r.start + r.len >= last) {
            self.runs.pop();
            self.open = FoldRun { start: run.start, len: last - run.start };
            return;
        }
        // Row `last - 1` ends a run shorter than FOLD_MIN (or there is none).
        let Some(end) = last.checked_sub(1) else {
            self.open = FoldRun::default();
            return;
        };
        let row = idx.row(text, end);
        if row.is_empty() {
            self.open = FoldRun { start: last, len: 0 };
            return;
        }
        let floor = self.runs.last().map_or(0, |r| r.start + r.len);
        let mut start = end;
        while start > floor && end - start + 1 < FOLD_MIN && idx.row(text, start - 1) == row {
            start -= 1;
        }
        self.open = FoldRun { start, len: end - start + 1 };
    }

    fn reset(&mut self) {
        self.runs.clear();
        self.open = FoldRun::default();
        self.next = 0;
        self.expanded.clear();
    }

    fn close(&mut self) {
        if self.open.len >= FOLD_MIN {
            self.runs.push(self.open);
        }
    }

    /// Every run of at least [`FOLD_MIN`] identical rows, in order.
    pub fn runs(&self) -> impl Iterator<Item = FoldRun> + '_ {
        self.runs.iter().copied().chain((self.open.len >= FOLD_MIN).then_some(self.open))
    }

    /// Rows in the run that ends at the last complete row (the "same output"
    /// of a program stuck in a loop), 0 when there is none.
    pub fn tail_run(&self) -> usize {
        self.open.len
    }

    /// Show every row of the run starting at `start`.
    pub fn expand(&mut self, start: usize) {
        self.expanded.insert(start);
    }

    /// The rows shown for the first `rows` index rows.
    pub fn display(&self, rows: usize) -> DisplayMap {
        let mut marks = Vec::new();
        let mut hidden = 0;
        for run in self.runs().filter(|r| !self.expanded.contains(&r.start) && r.start + r.len <= rows) {
            marks.push(Mark { display: run.start + FOLD_SHOWN - hidden, run });
            hidden += run.len - FOLD_SHOWN - 1;
        }
        DisplayMap { marks, count: rows - hidden }
    }
}

/// A fold row's place among the rows shown.
#[derive(Clone, Copy, Debug)]
struct Mark {
    display: usize,
    run: FoldRun,
}

/// What one shown row is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    /// Index row `i`.
    Row(usize),
    /// The fold row of the run starting at index row `start`, hiding `more` rows.
    Fold { start: usize, more: usize },
}

/// The rows shown, with folded runs collapsed.
#[derive(Clone, Debug)]
pub struct DisplayMap {
    marks: Vec<Mark>,
    count: usize,
}

impl DisplayMap {
    /// Number of rows shown.
    pub fn count(&self) -> usize {
        self.count
    }

    /// The `d`-th row shown.
    pub fn item(&self, d: usize) -> Item {
        let k = self.marks.partition_point(|m| m.display <= d);
        let Some(m) = k.checked_sub(1).map(|k| self.marks[k]) else { return Item::Row(d) };
        if d == m.display {
            Item::Fold { start: m.run.start, more: m.run.len - FOLD_SHOWN }
        } else {
            Item::Row(m.run.start + m.run.len + (d - m.display - 1))
        }
    }
}

/// One run of a row as it is drawn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    /// Printable text (tabs already expanded).
    Text(Cow<'a, str>),
    /// A control character's token, e.g. `NUL`.
    Token(Cow<'static, str>),
}

/// A row split into text and tokens: tabs expand to [`TAB_WIDTH`](super::lines::TAB_WIDTH) stops
/// (counting a token as the columns [`char_columns`] gives it), carriage
/// returns are dropped. A plain row is one borrowed piece.
pub fn pieces(row: &str) -> Vec<Piece<'_>> {
    if !row.chars().any(char::is_control) {
        return if row.is_empty() { Vec::new() } else { vec![Piece::Text(Cow::Borrowed(row))] };
    }
    let mut out = Vec::new();
    let mut text = String::new();
    let mut col = 0usize;
    for c in row.chars() {
        let w = char_columns(c, col);
        if c == '\t' {
            text.extend(std::iter::repeat_n(' ', w));
        } else if let Some(token) = control_token(c) {
            if !text.is_empty() {
                out.push(Piece::Text(Cow::Owned(std::mem::take(&mut text))));
            }
            out.push(Piece::Token(token));
        } else if c != '\r' {
            text.push(c);
        }
        col += w;
    }
    if !text.is_empty() {
        out.push(Piece::Text(Cow::Owned(text)));
    }
    out
}

/// Fonts and sizes of the output rows.
#[derive(Clone, Debug)]
pub struct RowStyle {
    /// The Console role's font.
    pub font: FontId,
    /// The tokens' font (10.5 px on the boards).
    pub token_font: FontId,
    /// Height of a row (the role's 19 px line).
    pub row_h: f32,
    /// Width of one column.
    pub char_w: f32,
    /// Chrome scale.
    pub s: f32,
}

impl RowStyle {
    pub fn new(ui: &Ui, s: f32) -> Self {
        let font = text::font(ui, TypeRole::Console);
        let token_font = FontId::new(font.size * 10.5 / 12.5, font.family.clone());
        let row_h = text::row_height(ui, TypeRole::Console);
        let char_w = ui.fonts_mut(|f| f.glyph_width(&font, '0')).max(1.0);
        Self { font, token_font, row_h, char_w, s }
    }

    /// Whole columns that fit in `width`.
    pub fn columns(&self, width: f32) -> usize {
        ((width / self.char_w).floor() as usize).max(1)
    }
}

/// Paint `row` at the left of `rect` in `color`; tokens are boxed in
/// `border` with `muted` text. Returns the x just after the last piece.
pub fn paint_row(
    ui: &Ui,
    painter: &Painter,
    rect: Rect,
    row: &str,
    style: &RowStyle,
    p: &Palette,
    color: Color32,
) -> f32 {
    let mut x = rect.left();
    let format = text::format_with(style.font.clone(), TypeRole::Console, Color32::PLACEHOLDER);
    for piece in pieces(row) {
        match piece {
            Piece::Text(t) => {
                let laid = text::layout_glyphs(ui.ctx(), &[(&t, format.clone())], TextWrapping::no_max_width());
                let y = rect.center().y - laid.size().y / 2.0;
                laid.paint(painter, pos2(x, y), color);
                x += laid.size().x;
            }
            Piece::Token(t) => {
                let cols = t.len() + 1;
                let room = cols as f32 * style.char_w;
                let galley = painter.layout_no_wrap(t.into_owned(), style.token_font.clone(), p.muted);
                let pad = 3.0 * style.s;
                let w = (galley.size().x + 2.0 * pad).min(room - 2.0 * style.s);
                let h = (galley.size().y + 2.0 * style.s).min(style.row_h - 2.0 * style.s);
                let boxed = Rect::from_center_size(pos2(x + room / 2.0, rect.center().y), vec2(w, h));
                painter.rect_stroke(boxed, 0.0, Stroke::new(1.0, p.border), StrokeKind::Inside);
                painter.galley(boxed.center() - galley.size() / 2.0, galley, p.muted);
                x += room;
            }
        }
    }
    x
}

/// The block caret (0.55 em × 1 em, `ink`) at `x` of a row.
pub fn paint_caret(painter: &Painter, rect: Rect, x: f32, style: &RowStyle, color: Color32) {
    let em = style.font.size;
    let caret = Rect::from_min_size(pos2(x, rect.center().y - em / 2.0), vec2(0.55 * em, em));
    painter.rect_filled(caret, 0.0, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::console::lines::TAB_WIDTH;

    fn index(text: &str) -> LineIndex {
        let mut idx = LineIndex::default();
        idx.update(text);
        idx
    }

    /// The shown rows as text (`[fold n]` for a fold row).
    fn shown(folds: &Folds, idx: &LineIndex, text: &str) -> Vec<String> {
        let map = folds.display(idx.row_count());
        (0..map.count())
            .map(|d| match map.item(d) {
                Item::Row(i) => idx.row(text, i).to_string(),
                Item::Fold { more, .. } => format!("[fold {more}]"),
            })
            .collect()
    }

    #[test]
    fn five_identical_rows_fold_after_the_fourth() {
        let mut text = "start\n".to_string() + &"Overflow caught!\n".repeat(1_000) + "end\n";
        let idx = index(&text);
        let mut folds = Folds::default();
        folds.update(&idx, &text);
        let rows = shown(&folds, &idx, &text);
        assert_eq!(rows.len(), 1 + 4 + 1 + 1 + 1);
        assert_eq!(
            rows[1..6],
            [
                "Overflow caught!".to_string(),
                "Overflow caught!".into(),
                "Overflow caught!".into(),
                "Overflow caught!".into(),
                "[fold 996]".into()
            ]
        );
        assert_eq!(rows[6], "end");
        assert_eq!(fold_text(996), "⋯ the same line 996 more times");
        assert_eq!(fold_text(1), "⋯ the same line 1 more time");
        // Four identical rows do not fold.
        text = "a\na\na\na\nb\n".into();
        let idx = index(&text);
        let mut folds = Folds::default();
        folds.update(&idx, &text);
        assert_eq!(shown(&folds, &idx, &text).len(), 6);
        // Empty rows never fold.
        text = "\n".repeat(10);
        let idx = index(&text);
        let mut folds = Folds::default();
        folds.update(&idx, &text);
        assert_eq!(shown(&folds, &idx, &text).len(), 11);
    }

    #[test]
    fn expanding_shows_every_row() {
        let text = "x\n".repeat(7);
        let idx = index(&text);
        let mut folds = Folds::default();
        folds.update(&idx, &text);
        let map = folds.display(idx.row_count());
        assert_eq!(map.count(), 4 + 1 + 1);
        assert_eq!(map.item(4), Item::Fold { start: 0, more: 3 });
        assert_eq!(map.item(5), Item::Row(7));
        folds.expand(0);
        assert_eq!(folds.display(idx.row_count()).count(), 8);
    }

    #[test]
    fn the_tail_run_grows_with_appends_and_shrinks_with_step_back() {
        let mut idx = LineIndex::default();
        let mut folds = Folds::default();
        let mut text = String::from("hello\n");
        for _ in 0..150 {
            text.push_str("Overflow caught!\n");
            idx.update(&text);
            folds.update(&idx, &text);
        }
        assert_eq!(folds.tail_run(), 150);
        // A fresh index of the same text gives the same runs.
        let mut fresh = Folds::default();
        fresh.update(&index(&text), &text);
        assert_eq!(fresh.runs().collect::<Vec<_>>(), folds.runs().collect::<Vec<_>>());
        // Step back over two prints: no rescan, the run is two rows shorter.
        let rebuilds = idx.rebuilds();
        text.truncate(text.len() - 2 * "Overflow caught!\n".len());
        idx.update(&text);
        folds.update(&idx, &text);
        assert_eq!(idx.rebuilds(), rebuilds);
        assert_eq!(folds.tail_run(), 148);
        assert_eq!(folds.runs().collect::<Vec<_>>(), vec![FoldRun { start: 1, len: 148 }]);
        // Back past the run's start: everything is examined again.
        text.truncate(3);
        idx.update(&text);
        folds.update(&idx, &text);
        assert_eq!(folds.tail_run(), 0);
        assert_eq!(folds.runs().count(), 0);
        // Different output afterwards.
        text = "ab\n".repeat(6);
        idx.update(&text);
        folds.update(&idx, &text);
        assert_eq!(folds.runs().collect::<Vec<_>>(), vec![FoldRun { start: 0, len: 6 }]);
    }

    #[test]
    fn random_appends_and_step_backs_match_a_fresh_scan() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let mut idx = LineIndex::default();
        let mut folds = Folds::default();
        let mut text = String::new();
        for step in 0..3_000 {
            if next(3) == 0 && !text.is_empty() {
                // Step back over a few prints (a cut at a char boundary).
                let cut = text.len() - next(text.len().min(12) + 1);
                text.truncate(cut);
            } else {
                for _ in 0..next(4) + 1 {
                    text.push_str(["same\n", "same\n", "same\n", "other\n", "\n", "sa"][next(6)]);
                }
            }
            idx.update(&text);
            folds.update(&idx, &text);
            let mut fresh = Folds::default();
            fresh.update(&index(&text), &text);
            assert_eq!(folds.runs().collect::<Vec<_>>(), fresh.runs().collect::<Vec<_>>(), "step {step}: {text:?}");
            assert_eq!(folds.tail_run(), fresh.tail_run(), "step {step}: {text:?}");
        }
    }

    #[test]
    fn rows_split_into_text_and_tokens() {
        assert_eq!(pieces("plain"), vec![Piece::Text(Cow::Borrowed("plain"))]);
        assert!(pieces("").is_empty());
        assert_eq!(
            pieces("Name: Ana\0\u{7}é ✓"),
            vec![
                Piece::Text("Name: Ana".into()),
                Piece::Token("NUL".into()),
                Piece::Token("BEL".into()),
                Piece::Text("é ✓".into())
            ]
        );
        // Tabs reach the next stop, counting a token's columns.
        assert_eq!(pieces("a\tb"), vec![Piece::Text(format!("a{}b", " ".repeat(TAB_WIDTH - 1)).into())]);
        assert_eq!(
            pieces("\0\tx"),
            vec![Piece::Token("NUL".into()), Piece::Text(format!("{}x", " ".repeat(TAB_WIDTH - 4)).into())]
        );
        assert_eq!(pieces("50%\r"), vec![Piece::Text("50%".into())]);
        assert_eq!(pieces("\u{1b}[0m"), vec![Piece::Token("ESC".into()), Piece::Text("[0m".into())]);
    }
}
