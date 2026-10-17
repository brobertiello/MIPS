//! Incremental line index for large, append-mostly text (console output and
//! the MMIO display).
//!
//! Rendering a multi-megabyte string as one label every frame is far too slow,
//! so the views split the text into *display rows* once and then only draw the
//! rows that are visible (`ScrollArea::show_rows`). The index is kept up to
//! date incrementally, so that no change costs a scan of the whole text:
//!
//! * text appended (a program printing): only the new tail is scanned;
//! * text shortened at the end (step back over a print): the rows past the
//!   new end are dropped and only the last remaining row is scanned again;
//! * text dropped at the front (the console keeps only its newest output;
//!   [`LineIndex::update_at`] is told the logical offset of the first byte
//!   kept): the rows before it are dropped.
//!
//! Row positions are *logical* offsets (bytes since the text began, including
//! the dropped ones), so dropping at the front does not move the other rows.
//! Cheap checks (the first and last bytes, and the byte before a sample of row
//! starts) detect a text that was replaced rather than appended to or
//! shortened (clear, reset, a new program); only then is the index rebuilt.

use std::borrow::Cow;

/// Number of trailing bytes remembered to detect that the text was replaced
/// rather than appended to.
const TAIL_LEN: usize = 64;

/// Number of leading bytes remembered to detect that a shorter text is not
/// the old text shortened.
const HEAD_LEN: usize = 64;

/// How many row starts are checked when the text gets shorter: the last ones
/// kept, plus as many spread over the rest.
const CHECKED_ROWS: usize = 64;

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
    /// Logical offset of the first byte of the indexed text (bytes before it
    /// were dropped by the text's owner).
    base: usize,
    /// Logical start offset of every row; never empty, `starts[0] == base`.
    starts: Vec<usize>,
    /// For every row start after the first, the byte just before it: `'\n'`
    /// for a row that follows a line break, the last byte of the previous
    /// row where an over-long line was split. Used to check that a shortened
    /// text still has the same rows.
    before: Vec<u8>,
    /// Logical length of the indexed text (`base` + its length).
    len: usize,
    /// The last bytes (up to [`TAIL_LEN`]) of the indexed text.
    tail: Vec<u8>,
    /// The first bytes (up to [`HEAD_LEN`]) of the indexed text.
    head: Vec<u8>,
    max_row_bytes: usize,
    /// Number of full rebuilds performed (for tests and diagnostics).
    rebuilds: u64,
    /// Total bytes scanned for line breaks (for tests).
    scanned: u64,
}

impl Default for LineIndex {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_ROW_BYTES)
    }
}

impl LineIndex {
    /// An empty index splitting rows longer than `max_row_bytes` (at least 16).
    pub fn new(max_row_bytes: usize) -> Self {
        Self {
            base: 0,
            starts: vec![0],
            before: vec![0],
            len: 0,
            tail: Vec::new(),
            head: Vec::new(),
            max_row_bytes: max_row_bytes.max(16),
            rebuilds: 0,
            scanned: 0,
        }
    }

    /// Bring the index up to date with `text` (a text that has never dropped
    /// anything at its front). See [`LineIndex::update_at`].
    pub fn update(&mut self, text: &str) {
        self.update_at(text, 0);
    }

    /// Bring the index up to date with `text`, whose first byte is byte
    /// `base` of the whole output (the owner dropped `base` older bytes).
    /// Cheap when nothing changed; proportional to the new bytes when text was
    /// appended; about one row of work when it was shortened at the end or
    /// dropped at the front.
    pub fn update_at(&mut self, text: &str, base: usize) {
        let bytes = text.as_bytes();
        let new_len = base + bytes.len();
        if base < self.base || base > self.base && (base >= self.len || new_len < self.len) {
            // Fewer bytes dropped than before (the text was cleared), everything
            // indexed so far was dropped, or old text was dropped *and* the
            // end shortened at once (rare): start again.
            self.rebuild(text, base);
            return;
        }
        let dropped_front = base > self.base;
        if dropped_front {
            self.drop_front(text, base);
        }
        let ok = if new_len >= self.len {
            // Appended, or unchanged: the bytes we saw last at the end must still be there.
            let tail_start = self.len - self.tail.len();
            let from = tail_start.max(base);
            bytes.get(from - base..self.len - base) == Some(&self.tail[from - tail_start..])
        } else {
            self.still_a_prefix(text)
        };
        if !ok {
            self.rebuild(text, base);
            return;
        }
        if new_len == self.len && !dropped_front {
            self.remember_ends(bytes);
            return;
        }
        if new_len < self.len {
            // Shortened: drop the rows that start at or past the new end. The
            // last remaining row is scanned again below; it re-creates a final
            // empty row if the text now ends in a line break.
            while self.starts.len() > 1 && *self.starts.last().unwrap_or(&0) >= new_len {
                self.starts.pop();
                self.before.pop();
            }
        }
        // The last row may have grown or shrunk, so rescan from its start.
        let from = *self.starts.last().unwrap_or(&base);
        self.scan(text, from);
        self.len = new_len;
        self.remember_ends(bytes);
    }

    /// Forget the rows before logical offset `base` (dropped by the owner).
    /// `text` starts at `base` and holds at least everything indexed so far.
    fn drop_front(&mut self, text: &str, base: usize) {
        // Keep the row containing `base` (it now starts at `base`) and all later ones.
        let first_kept = self.starts.partition_point(|&s| s <= base).saturating_sub(1);
        self.starts.drain(..first_kept);
        self.before.drain(..first_kept);
        self.starts[0] = base;
        self.before[0] = 0;
        self.base = base;
        // The kept text's first bytes are not known yet; `remember_ends` refreshes them.
        self.head.clear();
        // Where a long line was split depends on where it starts, so the
        // splits of the (now shorter) first line are found again, up to the
        // next line break. Rows after that are unaffected.
        let next_line = (1..self.starts.len()).find(|&k| self.before[k] == b'\n');
        let end = next_line.unwrap_or(self.starts.len());
        self.starts.drain(1..end);
        self.before.drain(1..end);
        let Some(&line_end) = next_line.and(self.starts.get(1)) else {
            // One line so far: the caller rescans it from `base`.
            return;
        };
        let bytes = text.as_bytes();
        let max = self.max_row_bytes;
        let newline = line_end - 1 - base;
        let mut p = 0;
        let mut splits = Vec::new();
        while newline - p > max {
            let split = floor_char_boundary(text, p + max);
            p = if split > p { split } else { ceil_char_boundary(text, p + max) };
            splits.push((base + p, bytes[p - 1]));
        }
        self.scanned += newline as u64;
        self.starts.splice(1..1, splits.iter().map(|&(s, _)| s));
        self.before.splice(1..1, splits.iter().map(|&(_, b)| b));
    }

    /// Whether `text` (shorter than the indexed text) looks like the indexed
    /// text cut short: same first bytes, and a sample of the remaining row
    /// starts (the last ones, and some spread over the rest) still follow the
    /// same byte as before.
    fn still_a_prefix(&self, text: &str) -> bool {
        let bytes = text.as_bytes();
        let n = self.head.len().min(bytes.len());
        if bytes[..n] != self.head[..n] {
            return false;
        }
        let new_len = self.base + bytes.len();
        let kept = self.starts.partition_point(|&s| s < new_len);
        let check = |k: usize| {
            let s = self.starts[k];
            s == self.base || bytes.get(s - 1 - self.base) == Some(&self.before[k])
        };
        let last = (kept.saturating_sub(CHECKED_ROWS)..kept).all(check);
        let step = (kept / CHECKED_ROWS).max(1);
        last && (0..kept).step_by(step).all(check)
    }

    /// Index from scratch.
    fn rebuild(&mut self, text: &str, base: usize) {
        self.base = base;
        self.starts.clear();
        self.starts.push(base);
        self.before.clear();
        self.before.push(0);
        self.rebuilds += 1;
        self.scan(text, base);
        self.len = base + text.len();
        self.remember_ends(text.as_bytes());
    }

    fn remember_ends(&mut self, bytes: &[u8]) {
        self.tail.clear();
        self.tail.extend_from_slice(&bytes[bytes.len().saturating_sub(TAIL_LEN)..]);
        self.head.clear();
        self.head.extend_from_slice(&bytes[..bytes.len().min(HEAD_LEN)]);
    }

    /// Index rows starting at logical offset `from` (which must be the start
    /// of the last row).
    fn scan(&mut self, text: &str, from: usize) {
        let bytes = text.as_bytes();
        let base = self.base;
        let max = self.max_row_bytes;
        let mut p = from - base;
        self.scanned += (bytes.len() - p.min(bytes.len())) as u64;
        loop {
            // A newline right after a full-length row still ends that row.
            let search_end = (p + max + 1).min(bytes.len());
            if let Some(nl) = bytes[p..search_end].iter().position(|&b| b == b'\n') {
                p += nl + 1;
                self.starts.push(base + p);
                self.before.push(b'\n');
            } else if p + max < bytes.len() {
                // Split an over-long line; `max >= 16` guarantees progress
                // past any multi-byte character.
                let split = floor_char_boundary(text, p + max);
                p = if split > p { split } else { ceil_char_boundary(text, p + max) };
                self.starts.push(base + p);
                self.before.push(bytes[p - 1]);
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

    /// Bytes scanned for line breaks so far.
    #[cfg(test)]
    pub fn scanned(&self) -> u64 {
        self.scanned
    }

    /// The text of row `i` without its terminating newline (and without a
    /// trailing `'\r'`). Out-of-range rows are empty. `text` must be the text
    /// last passed to [`LineIndex::update`] / [`LineIndex::update_at`].
    pub fn row<'a>(&self, text: &'a str, i: usize) -> &'a str {
        let Some(&start) = self.starts.get(i) else {
            return "";
        };
        let start = start - self.base;
        let end = self.starts.get(i + 1).map_or(self.len, |&s| s).saturating_sub(self.base).min(text.len());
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

    /// The rows a fresh index gives for `text`.
    fn fresh(text: &str, max: usize) -> Vec<String> {
        let mut idx = LineIndex::new(max);
        idx.update(text);
        rows(&idx, text)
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
        let scanned = idx.scanned();
        idx.update(&text);
        assert_eq!(idx.rebuilds(), 0);
        assert_eq!(idx.scanned(), scanned);
    }

    #[test]
    fn rebuilds_after_replace_or_clear() {
        let mut idx = LineIndex::default();
        idx.update("one\ntwo\nthree");
        // Same length but different content (e.g. reset and a new program).
        idx.update("xyz\nab\ncdefg");
        assert_eq!(rows(&idx, "xyz\nab\ncdefg"), vec!["xyz", "ab", "cdefg"]);
        // Shorter and different.
        idx.update("q\nrs");
        assert_eq!(rows(&idx, "q\nrs"), vec!["q", "rs"]);
        idx.update("");
        assert_eq!(rows(&idx, ""), vec![""]);
        assert!(idx.rebuilds() >= 2);
    }

    #[test]
    fn stepping_back_over_output_costs_about_one_row() {
        // A big output, as after a long run.
        let mut text = String::new();
        for i in 0..50_000 {
            text.push_str(&format!("line {i}: some output\n"));
        }
        let mut idx = LineIndex::default();
        idx.update(&text);
        let (rebuilds, scanned) = (idx.rebuilds(), idx.scanned());
        // Step back over the last few prints, one at a time.
        let mut len = text.len();
        for _ in 0..20 {
            len = text[..len - 1].rfind('\n').map_or(0, |p| p + 1);
            idx.update(&text[..len]);
            assert_eq!(idx.row_count(), text[..len].matches('\n').count() + 1);
        }
        // Cut in the middle of a line, too.
        len -= 5;
        idx.update(&text[..len]);
        assert_eq!(rows(&idx, &text[..len]), fresh(&text[..len], DEFAULT_MAX_ROW_BYTES));
        assert_eq!(idx.rebuilds(), rebuilds, "shortening never rebuilds");
        assert!(idx.scanned() - scanned < 2_000, "scanned {} bytes", idx.scanned() - scanned);
        // ...and growing again afterwards is still incremental.
        idx.update(&text);
        assert_eq!(rows(&idx, &text), fresh(&text, DEFAULT_MAX_ROW_BYTES));
        assert_eq!(idx.rebuilds(), rebuilds);
    }

    #[test]
    fn a_shorter_replacement_is_detected() {
        // Reset and re-run: the same first line, then different output, shorter than before.
        let old = "Enter n: 5\nfact = 120\nbye\n";
        let new = "Enter n: 12\nfact";
        let mut idx = LineIndex::default();
        idx.update(old);
        idx.update(new);
        assert_eq!(rows(&idx, new), vec!["Enter n: 12", "fact"]);
        // A completely different first line.
        let mut idx = LineIndex::default();
        idx.update("aaaa\nbbbb\ncc");
        idx.update("x\nyyyyyy");
        assert_eq!(rows(&idx, "x\nyyyyyy"), vec!["x", "yyyyyy"]);
    }

    #[test]
    fn dropping_old_text_at_the_front_keeps_the_rows() {
        let mut whole = String::new();
        for i in 0..2_000 {
            whole.push_str(&format!("row {i}\n"));
        }
        let mut idx = LineIndex::default();
        idx.update(&whole);
        let rebuilds = idx.rebuilds();
        // The owner drops the oldest 1000 lines (at a line start), then more output arrives.
        let cut = whole.match_indices('\n').nth(999).unwrap().0 + 1;
        idx.update_at(&whole[cut..], cut);
        assert_eq!(idx.rebuilds(), rebuilds, "no rebuild");
        assert_eq!(idx.row(&whole[cut..], 0), "row 1000");
        assert_eq!(rows(&idx, &whole[cut..]), fresh(&whole[cut..], DEFAULT_MAX_ROW_BYTES));
        // A cut in the middle of a line: the partial line becomes the first row.
        let cut2 = cut + 3000 + 2;
        whole.push_str("more\n");
        idx.update_at(&whole[cut2..], cut2);
        assert_eq!(rows(&idx, &whole[cut2..]), fresh(&whole[cut2..], DEFAULT_MAX_ROW_BYTES));
        // Shortened at the end afterwards (step back), then cleared.
        let end = whole.len() - 5;
        idx.update_at(&whole[cut2..end], cut2);
        assert_eq!(rows(&idx, &whole[cut2..end]), fresh(&whole[cut2..end], DEFAULT_MAX_ROW_BYTES));
        assert_eq!(idx.rebuilds(), rebuilds);
        idx.update_at("new", 0);
        assert_eq!(rows(&idx, "new"), vec!["new"]);
        // Everything indexed dropped at once.
        idx.update_at("tail\nend", 10_000);
        assert_eq!(rows(&idx, "tail\nend"), vec!["tail", "end"]);
    }

    /// Small deterministic generator for the randomised test.
    struct Rng(u64);
    impl Rng {
        fn next(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }
    }

    #[test]
    fn random_edits_match_a_fresh_index() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        for max in [16, 40] {
            let mut idx = LineIndex::new(max);
            // The whole output and how much of its front was dropped.
            let mut whole = String::new();
            let mut dropped = 0usize;
            for step in 0..3_000 {
                match rng.next(10) {
                    0..=4 => {
                        for _ in 0..rng.next(60) {
                            let c = match rng.next(12) {
                                0 => '\n',
                                1 => 'é',
                                2 => '\t',
                                n => char::from(b'a' + n as u8),
                            };
                            whole.push(c);
                        }
                    }
                    5 | 6 => {
                        // Step back: cut somewhere after the dropped part, at a char boundary.
                        let keep = whole.len() - dropped;
                        let mut cut = dropped + rng.next(keep + 1);
                        while !whole.is_char_boundary(cut) {
                            cut += 1;
                        }
                        whole.truncate(cut);
                    }
                    7 | 8 => {
                        // The owner drops old text at the front.
                        let keep = whole.len() - dropped;
                        let mut d = dropped + rng.next(keep / 2 + 1);
                        while !whole.is_char_boundary(d) {
                            d += 1;
                        }
                        dropped = d;
                    }
                    _ => {
                        // Cleared, then new output of a different kind ('X' never appears otherwise).
                        whole.clear();
                        dropped = 0;
                        for _ in 0..rng.next(30) {
                            whole.push(if rng.next(5) == 0 { '\n' } else { 'X' });
                        }
                    }
                }
                let text = &whole[dropped..];
                idx.update_at(text, dropped);
                assert_eq!(rows(&idx, text), fresh(text, max), "step {step}, max {max}");
            }
        }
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
