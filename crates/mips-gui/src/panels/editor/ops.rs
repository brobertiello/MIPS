//! Pure text-editing helpers behind the editor's keyboard commands:
//! auto-indent on Enter, Tab / Shift+Tab (soft tabs), Ctrl+/ comment
//! toggling, plus line/column and char/byte conversions.
//!
//! egui text cursors count *characters*, Rust strings are indexed by *bytes*;
//! the public functions take and return character indices ([`Selection`]) and
//! convert internally.

use super::highlight::{Raw, is_register, lex, strip_comment};
use std::ops::Range;

/// A text selection in character indices. `cursor` is the end that moves
/// (egui's "primary" cursor); `anchor` stays put. Equal ends = a plain caret.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: usize,
    pub cursor: usize,
}

impl Selection {
    /// An empty selection (caret) at `at`.
    pub fn caret(at: usize) -> Self {
        Self { anchor: at, cursor: at }
    }

    /// A selection from `anchor` to `cursor` (either order).
    pub fn new(anchor: usize, cursor: usize) -> Self {
        Self { anchor, cursor }
    }

    /// The lower end.
    pub fn start(&self) -> usize {
        self.anchor.min(self.cursor)
    }

    /// The upper end.
    pub fn end(&self) -> usize {
        self.anchor.max(self.cursor)
    }

    /// Whether nothing is selected (a plain caret).
    pub fn is_empty(&self) -> bool {
        self.anchor == self.cursor
    }
}

// ---------------------------------------------------------------- conversions

/// Byte offset of character `char_idx` (clamped to the end of the text).
pub fn char_to_byte(text: &str, char_idx: usize) -> usize {
    text.char_indices().nth(char_idx).map_or(text.len(), |(b, _)| b)
}

/// Number of characters before byte offset `byte_idx` (clamped, and rounded
/// down to a character boundary).
pub fn byte_to_char(text: &str, byte_idx: usize) -> usize {
    let mut b = byte_idx.min(text.len());
    while !text.is_char_boundary(b) {
        b -= 1;
    }
    text[..b].chars().count()
}

/// Number of lines (a trailing `'\n'` starts a new, empty line).
pub fn line_count(text: &str) -> usize {
    text.bytes().filter(|&b| b == b'\n').count() + 1
}

/// Byte offset where the line containing byte `b` starts.
fn line_start_at(text: &str, b: usize) -> usize {
    text[..b].rfind('\n').map_or(0, |i| i + 1)
}

/// Byte offset where the line containing byte `b` ends (its `'\n'` or the end of text).
fn line_end_at(text: &str, b: usize) -> usize {
    text[b..].find('\n').map_or(text.len(), |i| b + i)
}

/// Byte offset of the start of 0-based line `line` (clamped to the last line).
pub fn line_start_byte(text: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    let mut seen = 0;
    let mut last_start = 0;
    for (i, b) in text.bytes().enumerate() {
        if b == b'\n' {
            seen += 1;
            last_start = i + 1;
            if seen == line {
                return i + 1;
            }
        }
    }
    last_start
}

/// 0-based (line, column) of a character index; the column counts characters.
pub fn line_col(text: &str, char_idx: usize) -> (usize, usize) {
    let b = char_to_byte(text, char_idx);
    let line = text.as_bytes()[..b].iter().filter(|&&c| c == b'\n').count();
    let start = line_start_at(text, b);
    (line, text[start..b].chars().count())
}

/// Character index of the first non-blank character of 0-based `line`
/// (or its end if blank). Lines past the end clamp to the last line.
pub fn line_first_code_char(text: &str, line: usize) -> usize {
    let start = line_start_byte(text, line);
    let end = line_end_at(text, start);
    let ws = text[start..end].len() - text[start..end].trim_start_matches([' ', '\t']).len();
    byte_to_char(text, start + ws)
}

/// Byte range of 0-based `line`, excluding its `'\n'`.
pub fn line_range(text: &str, line: usize) -> Range<usize> {
    let start = line_start_byte(text, line);
    start..line_end_at(text, start)
}

/// Parse the go-to-line box. Numbers past the end go to the last line.
pub fn parse_line_number(input: &str, line_count: usize) -> Result<usize, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("Type a line number.".to_string());
    }
    match s.parse::<u64>() {
        Ok(0) => Err("Line numbers start at 1.".to_string()),
        Ok(n) => Ok((n.min(line_count.max(1) as u64)) as usize),
        Err(_) => Err(format!("\"{s}\" is not a line number.")),
    }
}

/// Character range of `line` to underline for a diagnostic: the token at the
/// 1-based `column` when known, otherwise the statement (the line without
/// indentation and comment). Never empty.
pub fn diagnostic_span(line: &str, column: Option<u32>) -> Range<usize> {
    use super::highlight::{TokenKind, classify_line};
    if let Some(col) = column.filter(|&c| c >= 1) {
        let at = char_to_byte(line, col as usize - 1);
        if at < line.len() {
            let tokens = classify_line(line, None);
            if let Some(t) = tokens.iter().find(|t| t.range.end > at && t.kind != TokenKind::Whitespace) {
                let start = byte_to_char(line, t.range.start);
                return start..byte_to_char(line, t.range.end).max(start + 1);
            }
        }
    }
    let code = strip_comment(line).trim_end();
    let (from, to) = if code.trim().is_empty() {
        let lead = leading_ws(line).len();
        (lead, line.trim_end().len().max(lead))
    } else {
        (leading_ws(code).len(), code.len())
    };
    let start = byte_to_char(line, from);
    start..byte_to_char(line, to).max(start + 1)
}

// ---------------------------------------------------------------- indentation

/// Clamp a user-configured tab width to something sensible.
pub fn sane_tab_width(tab_width: usize) -> usize {
    tab_width.clamp(1, 16)
}

/// The leading spaces/tabs of a line.
pub fn leading_ws(line: &str) -> &str {
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// Visual column after `prefix`, expanding tabs to `tab_width` stops.
pub fn visual_col(prefix: &str, tab_width: usize) -> usize {
    let tw = sane_tab_width(tab_width);
    prefix.chars().fold(0, |col, c| if c == '\t' { (col / tw + 1) * tw } else { col + 1 })
}

/// Indentation for a new line typed after `before` (the current line's text
/// up to the caret, which must contain non-blank text):
/// * after a line holding only label(s) (`main:`): the label's indentation plus one tab width;
/// * after `label:  statement`: aligned with the statement (so columns line up);
/// * after `.macro ...`: one level deeper;
/// * otherwise: the same indentation as the current line.
pub fn newline_indent(before: &str, tab_width: usize) -> String {
    let tw = sane_tab_width(tab_width);
    let leading = leading_ws(before);
    let code = strip_comment(before);
    let raws = lex(code);
    let sig: Vec<&(Raw, Range<usize>)> = raws.iter().filter(|(r, _)| !matches!(r, Raw::Ws | Raw::Comment)).collect();
    let mut k = 0;
    let mut had_label = false;
    while k + 1 < sig.len()
        && sig[k].0 == Raw::Word
        && sig[k + 1].0 == Raw::Colon
        && !is_register(&code[sig[k].1.clone()])
    {
        k += 2;
        had_label = true;
    }
    match sig.get(k) {
        None if had_label => format!("{leading}{}", " ".repeat(tw)),
        None => leading.to_string(),
        Some((_, r)) if had_label => " ".repeat(visual_col(&code[..r.start], tw)),
        Some((Raw::Word, r)) if code[r.clone()].eq_ignore_ascii_case(".macro") => {
            format!("{leading}{}", " ".repeat(tw))
        }
        Some(_) => leading.to_string(),
    }
}

// ---------------------------------------------------------------- edits

/// One replacement in original byte coordinates.
struct LineEdit {
    at: usize,
    delete: usize,
    insert: String,
    /// Whether a position exactly at `at` moves after the inserted text.
    stick_after: bool,
}

/// Map a byte position through `edits` (sorted, non-overlapping, original coordinates).
fn map_pos(p: usize, edits: &[LineEdit]) -> usize {
    let mut delta: isize = 0;
    for e in edits {
        let ins = e.insert.len() as isize;
        let stick = if e.stick_after { ins } else { 0 };
        if p < e.at {
            break;
        }
        if p == e.at {
            delta += stick;
            break;
        }
        if p < e.at + e.delete {
            delta += -((p - e.at) as isize) + stick;
            break;
        }
        delta += ins - e.delete as isize;
    }
    (p as isize + delta).max(0) as usize
}

/// Apply `edits` to `text` and map the selection (character indices) through them.
fn apply(text: &mut String, edits: Vec<LineEdit>, sel: Selection) -> Selection {
    let anchor = map_pos(char_to_byte(text, sel.anchor), &edits);
    let cursor = map_pos(char_to_byte(text, sel.cursor), &edits);
    for e in edits.iter().rev() {
        text.replace_range(e.at..e.at + e.delete, &e.insert);
    }
    Selection::new(byte_to_char(text, anchor), byte_to_char(text, cursor))
}

/// Start offsets of the lines a selection touches. A multi-line selection
/// ending at column 0 does not include that last line.
fn touched_lines(text: &str, sel: Selection) -> Vec<usize> {
    let s = char_to_byte(text, sel.start());
    let mut e = char_to_byte(text, sel.end());
    if e > s && line_start_at(text, e) == e {
        e -= 1;
    }
    let mut starts = vec![line_start_at(text, s)];
    for (i, b) in text[s..e].bytes().enumerate() {
        if b == b'\n' {
            starts.push(s + i + 1);
        }
    }
    starts
}

/// Replace the selection with `s`; the caret ends after the inserted text.
pub fn insert_text(text: &mut String, sel: Selection, s: &str) -> Selection {
    let a = char_to_byte(text, sel.start());
    let b = char_to_byte(text, sel.end());
    text.replace_range(a..b, s);
    Selection::caret(byte_to_char(text, a + s.len()))
}

/// Enter: replace the selection with a newline plus automatic indentation
/// (see [`newline_indent`]). Splitting a line removes the whitespace around
/// the split; pressing Enter inside leading whitespace keeps it all.
pub fn insert_newline(text: &mut String, sel: Selection, tab_width: usize) -> Selection {
    let s = char_to_byte(text, sel.start());
    let e = char_to_byte(text, sel.end());
    let ls = line_start_at(text, s);
    let before = &text[ls..s];
    let (from, to, insert) = if before.trim().is_empty() {
        (s, e, format!("\n{before}"))
    } else {
        let indent = newline_indent(before, tab_width);
        let from = ls + before.trim_end_matches([' ', '\t']).len();
        let le = line_end_at(text, e);
        let to = e + (text[e..le].len() - text[e..le].trim_start_matches([' ', '\t']).len());
        (from, to, format!("\n{indent}"))
    };
    text.replace_range(from..to, &insert);
    Selection::caret(byte_to_char(text, from + insert.len()))
}

/// Tab: with no selection insert spaces up to the next tab stop; with a
/// selection indent every touched line by one tab width.
pub fn indent(text: &mut String, sel: Selection, tab_width: usize) -> Selection {
    let tw = sane_tab_width(tab_width);
    if sel.is_empty() {
        let b = char_to_byte(text, sel.cursor);
        let col = visual_col(&text[line_start_at(text, b)..b], tw);
        let spaces = " ".repeat(tw - col % tw);
        return insert_text(text, sel, &spaces);
    }
    let lines = touched_lines(text, sel);
    let multi = lines.len() > 1;
    let edits = lines
        .into_iter()
        .filter(|&ls| !(multi && line_end_at(text, ls) == ls))
        .map(|ls| LineEdit { at: ls, delete: 0, insert: " ".repeat(tw), stick_after: false })
        .collect();
    apply(text, edits, sel)
}

/// Shift+Tab: remove one level of indentation (a tab, or up to `tab_width`
/// spaces) from every touched line.
pub fn unindent(text: &mut String, sel: Selection, tab_width: usize) -> Selection {
    let tw = sane_tab_width(tab_width);
    let edits = touched_lines(text, sel)
        .into_iter()
        .filter_map(|ls| {
            let rest = &text.as_bytes()[ls..line_end_at(text, ls)];
            let n =
                if rest.first() == Some(&b'\t') { 1 } else { rest.iter().take(tw).take_while(|&&b| b == b' ').count() };
            (n > 0).then(|| LineEdit { at: ls, delete: n, insert: String::new(), stick_after: false })
        })
        .collect();
    apply(text, edits, sel)
}

/// Ctrl+/: comment out the touched lines with `# ` (aligned at their smallest
/// indentation), or remove the comment marker if every non-blank touched
/// line is already a comment. Blank lines are left alone.
pub fn toggle_comment(text: &mut String, sel: Selection) -> Selection {
    let lines: Vec<Range<usize>> = touched_lines(text, sel).into_iter().map(|ls| ls..line_end_at(text, ls)).collect();
    let code: Vec<&Range<usize>> = lines.iter().filter(|r| !text[(*r).clone()].trim().is_empty()).collect();
    if code.is_empty() {
        let r = &lines[0];
        let at = r.start + leading_ws(&text[r.clone()]).len();
        let edit = LineEdit { at, delete: 0, insert: "# ".into(), stick_after: true };
        return apply(text, vec![edit], sel);
    }
    let all_commented = code.iter().all(|r| text[(*r).clone()].trim_start().starts_with('#'));
    let edits = if all_commented {
        code.iter()
            .map(|r| {
                let line = &text[(*r).clone()];
                let at = r.start + leading_ws(line).len();
                let delete = if text[at + 1..r.end].starts_with(' ') { 2 } else { 1 };
                LineEdit { at, delete, insert: String::new(), stick_after: false }
            })
            .collect()
    } else {
        let indent = code.iter().map(|r| leading_ws(&text[(*r).clone()]).len()).min().unwrap_or(0);
        code.iter()
            .map(|r| LineEdit { at: r.start + indent, delete: 0, insert: "# ".into(), stick_after: indent > 0 })
            .collect()
    };
    apply(text, edits, sel)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parse a test fixture where `|` marks the caret and `[`...`]` a
    /// selection (anchor at `[`, cursor at `]`, unless written `]...[`).
    fn fixture(s: &str) -> (String, Selection) {
        let mut text = String::new();
        let (mut anchor, mut cursor) = (None, None);
        for c in s.chars() {
            let at = text.chars().count();
            match c {
                '|' => {
                    anchor = Some(at);
                    cursor = Some(at);
                }
                '[' => anchor = Some(at),
                ']' => cursor = Some(at),
                _ => text.push(c),
            }
        }
        (text, Selection::new(anchor.expect("anchor"), cursor.expect("cursor")))
    }

    /// Render text + selection back in fixture notation.
    fn render(text: &str, sel: Selection) -> String {
        let mut out = String::new();
        for (i, c) in text.chars().chain(std::iter::once('\0')).enumerate() {
            if sel.is_empty() && i == sel.cursor {
                out.push('|');
            } else if !sel.is_empty() && i == sel.anchor {
                out.push('[');
            } else if !sel.is_empty() && i == sel.cursor {
                out.push(']');
            }
            if c != '\0' {
                out.push(c);
            }
        }
        out
    }

    fn run(input: &str, f: impl Fn(&mut String, Selection) -> Selection) -> String {
        let (mut text, sel) = fixture(input);
        let sel = f(&mut text, sel);
        render(&text, sel)
    }

    #[test]
    fn conversions() {
        let t = "aé\nbc";
        assert_eq!(char_to_byte(t, 2), 3);
        assert_eq!(char_to_byte(t, 99), t.len());
        assert_eq!(byte_to_char(t, 3), 2);
        assert_eq!(byte_to_char(t, 2), 1, "rounds down inside a character");
        assert_eq!(line_count(t), 2);
        assert_eq!(line_count(""), 1);
        assert_eq!(line_count("a\n"), 2);
        assert_eq!(line_col(t, 4), (1, 1));
        assert_eq!(line_col(t, 0), (0, 0));
        assert_eq!(line_start_byte(t, 1), 4);
        assert_eq!(line_start_byte(t, 7), 4, "clamps to the last line");
        assert_eq!(line_range("ab\ncd\n", 1), 3..5);
        assert_eq!(line_first_code_char("x\n    li $t0, 1", 1), 6);
    }

    #[test]
    fn visual_columns_expand_tabs() {
        assert_eq!(visual_col("ab", 4), 2);
        assert_eq!(visual_col("\t", 4), 4);
        assert_eq!(visual_col("a\tb", 4), 5);
        assert_eq!(visual_col("a\tb", 0), 3, "tab width is clamped to at least 1");
    }

    #[test]
    fn newline_indentation_rules() {
        assert_eq!(newline_indent("    li $t0, 1", 4), "    ");
        assert_eq!(newline_indent("main:", 4), "    ");
        assert_eq!(newline_indent("  loop:   # comment", 4), "      ");
        assert_eq!(newline_indent("main:   li $v0, 4", 4), "        ");
        assert_eq!(newline_indent("msg:\t.asciiz \"x\"", 8), "        ");
        assert_eq!(newline_indent(".macro print(%x)", 2), "  ");
        assert_eq!(newline_indent("\t# just a comment", 4), "\t");
        assert_eq!(newline_indent("$t0: nop", 4), "", "a register is not a label");
    }

    #[test]
    fn enter_auto_indents() {
        let tw = |t: &mut String, s| insert_newline(t, s, 4);
        assert_eq!(run("    li $t0, 1|", tw), "    li $t0, 1\n    |");
        assert_eq!(run("main:|", tw), "main:\n    |");
        assert_eq!(run("main:   li $v0, 4|\nx", tw), "main:   li $v0, 4\n        |\nx");
        // Splitting a line drops the whitespace around the split.
        assert_eq!(run("    add $t0, $t1, $t2   |   # c", tw), "    add $t0, $t1, $t2\n    |# c");
        // Inside leading whitespace all of it is kept.
        assert_eq!(run("  |  nop", tw), "  \n  |  nop");
        // A selection is replaced.
        assert_eq!(run("    [abc]def", tw), "    \n    |def");
        assert_eq!(run("|", tw), "\n|");
    }

    #[test]
    fn tab_inserts_spaces_to_the_next_stop() {
        assert_eq!(run("|nop", |t, s| indent(t, s, 4)), "    |nop");
        assert_eq!(run("ab|c", |t, s| indent(t, s, 4)), "ab  |c");
        assert_eq!(run("abcd|", |t, s| indent(t, s, 4)), "abcd    |");
        assert_eq!(run("é|", |t, s| indent(t, s, 2)), "é |");
    }

    #[test]
    fn tab_indents_selected_lines() {
        assert_eq!(run("[a\nb\n]c", |t, s| indent(t, s, 2)), "[  a\n  b\n]c");
        assert_eq!(run("x[y\nz]w", |t, s| indent(t, s, 2)), "  x[y\n  z]w");
        // Empty lines inside a multi-line selection are not indented.
        assert_eq!(run("[a\n\nb]", |t, s| indent(t, s, 2)), "[  a\n\n  b]");
        // A single-line selection indents its line and keeps the selection.
        assert_eq!(run("a[bc]", |t, s| indent(t, s, 4)), "    a[bc]");
        // Reversed selection keeps its direction.
        assert_eq!(run("]a\nb[", |t, s| indent(t, s, 1)), "] a\n b[");
    }

    #[test]
    fn shift_tab_unindents() {
        assert_eq!(run("      li|", |t, s| unindent(t, s, 4)), "  li|");
        assert_eq!(run("  |li", |t, s| unindent(t, s, 4)), "|li");
        assert_eq!(run("\t\tli|", |t, s| unindent(t, s, 4)), "\tli|");
        assert_eq!(run("[    a\n  b\nc]", |t, s| unindent(t, s, 4)), "[a\nb\nc]");
        assert_eq!(run("nothing|", |t, s| unindent(t, s, 4)), "nothing|");
    }

    #[test]
    fn toggle_comment_adds_and_removes() {
        assert_eq!(run("    li $t0, 1|", toggle_comment), "    # li $t0, 1|");
        assert_eq!(run("    # li $t0, 1|", toggle_comment), "    li $t0, 1|");
        assert_eq!(run("#nop|", toggle_comment), "nop|");
        // Aligned at the smallest indentation; blank lines untouched.
        assert_eq!(run("[  a\n\n    b]", toggle_comment), "[  # a\n\n  #   b]");
        assert_eq!(run("[  # a\n\n  #   b]", toggle_comment), "[  a\n\n    b]");
        // Mixed: comment everything.
        assert_eq!(run("[# a\nb]", toggle_comment), "[# # a\n# b]");
        // Selection ending at column 0 excludes that line.
        assert_eq!(run("[a\n]b", toggle_comment), "[# a\n]b");
        // A blank line gets a fresh comment marker.
        assert_eq!(run("    |", toggle_comment), "    # |");
        // Caret at column 0 stays before the marker.
        assert_eq!(run("|nop", toggle_comment), "|# nop");
    }

    #[test]
    fn line_numbers_parse() {
        assert_eq!(parse_line_number(" 12 ", 40), Ok(12));
        assert_eq!(parse_line_number("99", 40), Ok(40), "clamped to the last line");
        assert!(parse_line_number("0", 40).is_err());
        assert!(parse_line_number("", 40).is_err());
        assert!(parse_line_number("abc", 40).unwrap_err().contains("abc"));
        assert!(parse_line_number("-3", 40).is_err());
    }

    #[test]
    fn diagnostic_spans() {
        let line = "    addi $t0, $t9x, 5   # c";
        // Column at `$t9x` (1-based 15) underlines that token.
        assert_eq!(diagnostic_span(line, Some(15)), 14..18);
        // Column inside a token underlines the whole token.
        assert_eq!(diagnostic_span(line, Some(16)), 14..18);
        // Column on whitespace moves to the next token.
        assert_eq!(diagnostic_span(line, Some(5)), 4..8);
        // No column: the statement without indentation and comment.
        assert_eq!(diagnostic_span(line, None), 4..21);
        assert_eq!(diagnostic_span(line, Some(999)), 4..21);
        assert_eq!(diagnostic_span("", None), 0..1);
        assert_eq!(diagnostic_span("  # only", None), 2..8);
    }

    #[test]
    fn insert_text_replaces_selection() {
        assert_eq!(run("a[bc]d", |t, s| insert_text(t, s, "XY")), "aXY|d");
        assert_eq!(run("é|", |t, s| insert_text(t, s, "ü")), "éü|");
    }
}
