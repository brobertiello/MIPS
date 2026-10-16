//! Incremental line index for large, append-mostly text (console output and
//! the MMIO display).
//!
//! Rendering a multi-megabyte string as one label every frame is far too slow,
//! so the views split the text into *display rows* once and then only draw the
//! rows that are visible (`ScrollArea::show_rows`). Programs mostly append
//! output, so the index is updated incrementally: only the new tail is
//! scanned. If the text was replaced or shortened (clear, step back, reset)
//! the index is rebuilt from scratch.

use std::borrow::Cow;

/// Number of trailing bytes remembered to detect that the text was replaced
/// rather than appended to.
const TAIL_LEN: usize = 64;

/// Tab stops used when expanding `'\t'` for display (like a terminal).
pub const TAB_WIDTH: usize = 8;

/// Default maximum number of bytes in one display row. Longer lines are split
/// into several rows so that a single enormous line stays cheap to draw.
pub const DEFAULT_MAX_ROW_BYTES: usize = 2000;

/// Byte offsets of the display rows of a text.
///
/// A row ends at a `'\n'` (which is not part of the row) or after
/// `max_row_bytes` bytes. A text always has at least one (possibly empty) row;
/// a text ending in `'\n'` has a final empty row, like a terminal's cursor line.
#[derive(Clone, Debug)]
pub struct LineIndex {
    /// Start offset of every row; never empty, `starts[0] == 0`.
    starts: Vec<usize>,
    /// Length of the text that has been indexed.
    len: usize,
    /// The last bytes (up to [`TAIL_LEN`]) of the indexed text.
    tail: Vec<u8>,
    max_row_bytes: usize,
    /// Number of full rebuilds performed (for tests and diagnostics).
    rebuilds: u64,
}

impl Default for LineIndex {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_ROW_BYTES)
    }
}

impl LineIndex {
    /// An empty index splitting rows longer than `max_row_bytes` (at least 16).
    pub fn new(max_row_bytes: usize) -> Self {
        Self { starts: vec![0], len: 0, tail: Vec::new(), max_row_bytes: max_row_bytes.max(16), rebuilds: 0 }
    }

    /// Bring the index up to date with `text`. Cheap when nothing changed and
    /// proportional to the new bytes when text was only appended.
    pub fn update(&mut self, text: &str) {
        let bytes = text.as_bytes();
        let unchanged_prefix = bytes.len() >= self.len && bytes[self.len - self.tail.len()..self.len] == self.tail[..];
        if unchanged_prefix && bytes.len() == self.len {
            return;
        }
        if unchanged_prefix {
            // Appended: the last (incomplete) row may have grown, so rescan from its start.
            let from = *self.starts.last().unwrap_or(&0);
            self.scan(text, from);
        } else {
            self.starts.clear();
            self.starts.push(0);
            self.rebuilds += 1;
            self.scan(text, 0);
        }
        self.len = bytes.len();
        self.tail.clear();
        self.tail.extend_from_slice(&bytes[bytes.len().saturating_sub(TAIL_LEN)..]);
    }

    /// Index rows starting at `from` (which must be the start of the last row).
    fn scan(&mut self, text: &str, from: usize) {
        let bytes = text.as_bytes();
        let max = self.max_row_bytes;
        let mut p = from;
        loop {
            // A newline right after a full-length row still ends that row.
            let search_end = (p + max + 1).min(bytes.len());
            if let Some(nl) = bytes[p..search_end].iter().position(|&b| b == b'\n') {
                p += nl + 1;
                self.starts.push(p);
            } else if p + max < bytes.len() {
                // Split an over-long line; `max >= 16` guarantees progress
                // past any multi-byte character.
                let split = floor_char_boundary(text, p + max);
                p = if split > p { split } else { ceil_char_boundary(text, p + max) };
                self.starts.push(p);
            } else {
                break;
            }
        }
    }

    /// Number of display rows (at least 1).
    pub fn row_count(&self) -> usize {
        self.starts.len()
    }

    /// Number of full rebuilds so far.
    #[cfg(test)]
    pub fn rebuilds(&self) -> u64 {
        self.rebuilds
    }

    /// The text of row `i` without its terminating newline (and without a
    /// trailing `'\r'`). Out-of-range rows are empty. `text` must be the text
    /// last passed to [`LineIndex::update`].
    pub fn row<'a>(&self, text: &'a str, i: usize) -> &'a str {
        let Some(&start) = self.starts.get(i) else {
            return "";
        };
        let end = self.starts.get(i + 1).copied().unwrap_or(self.len).min(text.len());
        let row = text.get(start.min(end)..end).unwrap_or("");
        let row = row.strip_suffix('\n').unwrap_or(row);
        row.strip_suffix('\r').unwrap_or(row)
    }
}

fn floor_char_boundary(s: &str, mut i: usize) -> usize {
    i = i.min(s.len());
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn ceil_char_boundary(s: &str, mut i: usize) -> usize {
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i.min(s.len())
}

/// Prepare one row for display: expand tabs to [`TAB_WIDTH`] stops and drop
/// other control characters (which fonts would draw as boxes). Borrowed when
/// no change is needed.
pub fn display_row(row: &str) -> Cow<'_, str> {
    if !row.chars().any(char::is_control) {
        return Cow::Borrowed(row);
    }
    let mut out = String::with_capacity(row.len() + 8);
    let mut col = 0usize;
    for c in row.chars() {
        if c == '\t' {
            let spaces = TAB_WIDTH - col % TAB_WIDTH;
            out.extend(std::iter::repeat_n(' ', spaces));
            col += spaces;
        } else if !c.is_control() {
            out.push(c);
            col += 1;
        }
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(idx: &LineIndex, text: &str) -> Vec<String> {
        (0..idx.row_count()).map(|i| idx.row(text, i).to_string()).collect()
    }

    #[test]
    fn empty_text_has_one_empty_row() {
        let mut idx = LineIndex::default();
        idx.update("");
        assert_eq!(rows(&idx, ""), vec![""]);
    }

    #[test]
    fn splits_on_newlines_with_trailing_cursor_row() {
        let mut idx = LineIndex::default();
        let t = "hello\nworld\n";
        idx.update(t);
        assert_eq!(rows(&idx, t), vec!["hello", "world", ""]);
        let t = "a\r\nb";
        idx.update(t);
        assert_eq!(rows(&idx, t), vec!["a", "b"]);
    }

    #[test]
    fn appends_incrementally() {
        let mut idx = LineIndex::default();
        let mut text = String::from("Enter a number: ");
        idx.update(&text);
        // Growing from empty is an append, not a rebuild.
        assert_eq!(idx.rebuilds(), 0);
        text.push_str("42\nThe square is ");
        idx.update(&text);
        text.push_str("1764\n");
        idx.update(&text);
        assert_eq!(rows(&idx, &text), vec!["Enter a number: 42", "The square is 1764", ""]);
        // Every update was incremental; an unchanged text costs nothing.
        idx.update(&text);
        assert_eq!(idx.rebuilds(), 0);
    }

    #[test]
    fn rebuilds_after_truncate_or_replace() {
        let mut idx = LineIndex::default();
        idx.update("one\ntwo\nthree");
        idx.update("one\ntw");
        assert_eq!(rows(&idx, "one\ntw"), vec!["one", "tw"]);
        // Same length but different content (e.g. reset and a new program).
        idx.update("xyz\nab");
        assert_eq!(rows(&idx, "xyz\nab"), vec!["xyz", "ab"]);
        idx.update("");
        assert_eq!(rows(&idx, ""), vec![""]);
        assert!(idx.rebuilds() >= 3);
    }

    #[test]
    fn long_lines_are_split_into_rows() {
        let mut idx = LineIndex::new(16);
        let text = "a".repeat(40) + "\nb";
        idx.update(&text);
        let r = rows(&idx, &text);
        assert_eq!(r, vec!["a".repeat(16), "a".repeat(16), "a".repeat(8), "b".to_string()]);
        // Growing a long line incrementally gives the same rows as indexing at once.
        let mut inc = LineIndex::new(16);
        let mut grow = String::new();
        for c in text.chars() {
            grow.push(c);
            inc.update(&grow);
        }
        assert_eq!(rows(&inc, &grow), r);
    }

    #[test]
    fn full_length_line_then_newline_has_no_extra_row() {
        let mut idx = LineIndex::new(16);
        let text = "b".repeat(16) + "\nc";
        idx.update(&text);
        assert_eq!(rows(&idx, &text), vec!["b".repeat(16), "c".to_string()]);
    }

    #[test]
    fn splits_respect_utf8_boundaries() {
        let mut idx = LineIndex::new(16);
        let text = "é".repeat(20); // 40 bytes, 2 bytes per char
        idx.update(&text);
        let joined: String = rows(&idx, &text).concat();
        assert_eq!(joined, text);
        assert!(idx.row_count() >= 3);
    }

    #[test]
    fn out_of_range_rows_are_empty() {
        let mut idx = LineIndex::default();
        idx.update("x");
        assert_eq!(idx.row("x", 5), "");
    }

    #[test]
    fn display_row_expands_tabs_and_drops_controls() {
        assert!(matches!(display_row("plain"), Cow::Borrowed("plain")));
        assert_eq!(display_row("a\tb"), "a       b");
        assert_eq!(display_row("abcdefgh\tx"), "abcdefgh        x");
        assert_eq!(display_row("bell\u{7}!"), "bell!");
        assert_eq!(display_row("\t"), " ".repeat(8));
    }
}
