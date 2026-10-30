//! Programmatic edits of the document as one undo step (quick fixes, Locate
//! file, Insert template, replace in the find bar; WA §2.2, PLAN D26).
//!
//! The editor's `TextEdit` keeps its undo history in egui memory (under
//! [`super::text_id`]). An edit made here records the text before and after
//! it in that history, so one Ctrl+Z undoes the whole edit, and places the
//! caret, as the editor would after typing.

use super::ops::Selection;
use crate::document::Document;
use eframe::egui;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use std::ops::Range;

/// Replace a character range of a line (1-based) with `replacement`.
///
/// `chars` counts characters from the start of `line`; its start lies on that
/// line (at most its end), and its end may run on into the following lines
/// (to replace a selection that spans lines).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEditOp {
    pub line: u32,
    pub chars: Range<usize>,
    pub replacement: String,
}

/// Apply `edits` (back to front) as one undo step; returns the new selection:
/// a caret just after the first (topmost) replacement. `None` when there is
/// nothing to apply or an edit does not fit the text (a line past the end, a
/// range outside the text, overlapping edits); the document is then unchanged.
pub fn apply_edits(ctx: &egui::Context, doc: &mut Document, edits: &[TextEditOp]) -> Option<Selection> {
    let (text, sel) = edited_text(&doc.text, edits)?;
    replace_text(ctx, doc, text, sel);
    Some(sel)
}

/// The text with `edits` applied, and a caret just after the first
/// (topmost) replacement (see [`apply_edits`]).
pub fn edited_text(text: &str, edits: &[TextEditOp]) -> Option<(String, Selection)> {
    if edits.is_empty() {
        return None;
    }
    let starts = line_starts(text);
    let mut spans: Vec<(Range<usize>, &str)> = Vec::with_capacity(edits.len());
    for e in edits {
        let first = *starts.get((e.line as usize).checked_sub(1)?)?;
        let line_end = text[first..].find('\n').map_or(text.len(), |i| first + i);
        if e.chars.start > e.chars.end {
            return None;
        }
        let start = nth_char(&text[first..], e.chars.start).map(|b| first + b).filter(|&b| b <= line_end)?;
        let end = start + nth_char(&text[start..], e.chars.end - e.chars.start)?;
        spans.push((start..end, e.replacement.as_str()));
    }
    spans.sort_by_key(|(r, _)| (r.start, r.end));
    if spans.windows(2).any(|w| w[0].0.end > w[1].0.start) {
        return None;
    }
    let mut out = String::with_capacity(text.len() + spans.iter().map(|(_, r)| r.len()).sum::<usize>());
    let mut at = 0;
    let mut caret = None;
    for (range, replacement) in &spans {
        out.push_str(&text[at..range.start]);
        out.push_str(replacement);
        caret.get_or_insert_with(|| out.chars().count());
        at = range.end;
    }
    out.push_str(&text[at..]);
    Some((out, Selection::caret(caret.unwrap_or(0))))
}

/// Replace the whole document text as one undoable step and place the
/// selection (the edit helper the editor's own commands use too).
pub fn replace_text(ctx: &egui::Context, doc: &mut Document, text: String, sel: Selection) {
    if text == doc.text {
        return;
    }
    let id = super::text_id();
    let mut state = TextEditState::load(ctx, id).unwrap_or_default();
    let old_range = state.cursor.char_range().unwrap_or_default();
    let mut undoer = state.undoer();
    undoer.add_undo(&(old_range, std::mem::take(&mut doc.text)));
    doc.text = text;
    let range = CCursorRange::two(CCursor::new(sel.anchor), CCursor::new(sel.cursor));
    undoer.add_undo(&(range, doc.text.clone()));
    state.set_undoer(undoer);
    state.cursor.set_char_range(Some(range));
    state.store(ctx, id);
    doc.mark_edited();
}

/// Byte offset where each line starts.
fn line_starts(text: &str) -> Vec<usize> {
    std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect()
}

/// Byte offset of character `n` of `s` (`s.len()` for the end); `None` past the end.
fn nth_char(s: &str, n: usize) -> Option<usize> {
    s.char_indices().map(|(b, _)| b).chain(std::iter::once(s.len())).nth(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(line: u32, chars: Range<usize>, replacement: &str) -> TextEditOp {
        TextEditOp { line, chars, replacement: replacement.into() }
    }

    #[test]
    fn edits_apply_back_to_front_on_the_original_positions() {
        let text = "main: jal fac\n      jal fac\nfact: jr $ra\n";
        let (out, sel) = edited_text(text, &[op(2, 10..13, "fact"), op(1, 10..13, "fact")]).unwrap();
        assert_eq!(out, "main: jal fact\n      jal fact\nfact: jr $ra\n");
        assert_eq!(sel, Selection::caret(14), "after the topmost replacement");
        // Two edits on one line.
        let (out, _) = edited_text("add $t0, t1, t2", &[op(1, 9..11, "$t1"), op(1, 13..15, "$t2")]).unwrap();
        assert_eq!(out, "add $t0, $t1, $t2");
        // Characters, not bytes.
        let (out, sel) = edited_text("é x é\n", &[op(1, 2..3, "y")]).unwrap();
        assert_eq!((out.as_str(), sel), ("é y é\n", Selection::caret(3)));
    }

    #[test]
    fn insertions_and_ranges_that_span_lines() {
        let (out, sel) = edited_text("a\nb\n", &[op(2, 0..0, "x ")]).unwrap();
        assert_eq!((out.as_str(), sel), ("a\nx b\n", Selection::caret(4)));
        // At the very end (the empty last line).
        let (out, _) = edited_text("a\n", &[op(2, 0..0, "b")]).unwrap();
        assert_eq!(out, "a\nb");
        // A range from line 1 into line 2 (a selection).
        let (out, _) = edited_text("abc\ndef\n", &[op(1, 1..5, "-")]).unwrap();
        assert_eq!(out, "a-ef\n");
    }

    #[test]
    fn edits_that_do_not_fit_are_refused() {
        assert_eq!(edited_text("a\n", &[]), None);
        assert_eq!(edited_text("a\n", &[op(3, 0..0, "x")]), None, "no line 3");
        assert_eq!(edited_text("a\n", &[op(0, 0..0, "x")]), None, "lines are 1-based");
        assert_eq!(edited_text("ab\ncd", &[op(1, 3..3, "x")]), None, "starts past the line");
        assert_eq!(edited_text("ab", &[op(1, 1..9, "x")]), None, "ends past the text");
        assert_eq!(edited_text("abcd", &[op(1, 0..2, "x"), op(1, 1..3, "y")]), None, "overlap");
        let backwards = TextEditOp { line: 1, chars: Range { start: 2, end: 1 }, replacement: "x".into() };
        assert_eq!(edited_text("abcd", &[backwards]), None, "a backwards range");
    }

    #[test]
    fn one_undo_step_restores_the_text() {
        let ctx = egui::Context::default();
        let mut doc = Document::new("main: jal fac\n".into(), None);
        let sel = apply_edits(&ctx, &mut doc, &[op(1, 10..13, "fact")]).unwrap();
        assert_eq!(doc.text, "main: jal fact\n");
        assert!(doc.dirty && doc.revision == 1);
        let state = TextEditState::load(&ctx, super::super::text_id()).unwrap();
        let range = state.cursor.char_range().unwrap();
        assert_eq!(range.primary.index.0, sel.cursor, "the caret is placed");
        let mut undoer = state.undoer();
        let undone = undoer.undo(&(range, doc.text.clone())).cloned().expect("an undo step");
        assert_eq!(undone.1, "main: jal fac\n");
        // A refused edit changes nothing.
        assert_eq!(apply_edits(&ctx, &mut doc, &[op(9, 0..0, "x")]), None);
        assert_eq!((doc.text.as_str(), doc.revision), ("main: jal fact\n", 1));
    }
}
