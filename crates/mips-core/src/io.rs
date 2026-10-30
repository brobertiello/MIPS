//! Console output, buffered console input, and interactive I/O requests.

use std::collections::VecDeque;

/// The console keeps at most this many bytes of text by default; when the
/// output grows beyond that, the oldest text is dropped (like a terminal's
/// scrollback limit), so a runaway print loop cannot exhaust memory.
pub const CONSOLE_LIMIT: usize = 4 * 1024 * 1024;

/// Text the program has printed (syscalls 1–4, 11, 34–36, file writes to fd 1/2)
/// plus echoed console input.
///
/// Only the most recent [`Console::limit`] bytes are retained: when printing
/// passes the limit, the oldest text is dropped (the kept text starts at a
/// line when one starts nearby) and [`Console::dropped_bytes`] counts it
/// ([`Console::dropped_lines`] counts its lines).
/// Positions are *logical*: [`Console::len`] is the length of everything
/// ever printed (dropped + retained), so the lengths that undo records note
/// stay valid, and [`Console::truncate`] works on logical lengths too.
#[derive(Clone, Debug)]
pub struct Console {
    /// The retained (most recent) text.
    text: String,
    /// Bytes of older output dropped from the front.
    dropped: usize,
    /// Newlines in the dropped bytes.
    dropped_lines: u64,
    /// `(dropped bytes, dropped lines)` after recent drops, oldest first, so
    /// that [`Console::truncate`] into the dropped part can lower the line
    /// count again. Thinned out when it grows past [`DROP_MARKS`].
    drop_marks: Vec<(usize, u64)>,
    /// Most bytes of text retained.
    limit: usize,
    generation: u64,
}

/// Most drop points [`Console`] remembers (it keeps every other one when
/// there are more, so the list stays small however often text is dropped).
const DROP_MARKS: usize = 64;

impl Default for Console {
    fn default() -> Self {
        Self {
            text: String::new(),
            dropped: 0,
            dropped_lines: 0,
            drop_marks: Vec::new(),
            limit: CONSOLE_LIMIT,
            generation: 0,
        }
    }
}

impl Console {
    pub fn print(&mut self, s: &str) {
        if !s.is_empty() {
            self.text.push_str(s);
            self.enforce_limit();
            self.generation += 1;
        }
    }

    pub fn print_char(&mut self, c: char) {
        self.text.push(c);
        self.enforce_limit();
        self.generation += 1;
    }

    /// The retained text: everything printed except the
    /// [`Console::dropped_bytes`] oldest bytes.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The retained text from logical position `pos` (a value of
    /// [`Console::len`]) on: what was printed since then, for front ends that
    /// stream the output. If text after `pos` has already been dropped, this
    /// is all of the retained text.
    pub fn text_since(&self, pos: usize) -> &str {
        let start = pos.saturating_sub(self.dropped).min(self.text.len());
        self.text.get(start..).unwrap_or(&self.text)
    }

    /// Logical length: every byte printed since the console was cleared,
    /// including the dropped ones.
    pub fn len(&self) -> usize {
        self.dropped + self.text.len()
    }

    /// Nothing has been printed since the console was cleared.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Number of old bytes dropped from the front to respect the limit
    /// (front ends show "N earlier bytes not shown").
    pub fn dropped_bytes(&self) -> usize {
        self.dropped
    }

    /// Most bytes of text retained (default [`CONSOLE_LIMIT`]).
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Change how much text is retained (at least 1 KiB; `usize::MAX` keeps
    /// everything). Applies from the next print.
    pub fn set_limit(&mut self, bytes: usize) {
        self.limit = bytes.max(1024);
    }

    /// Drop the retained text before logical position `pos` (for front ends
    /// that have already copied it elsewhere, such as a CLI that wrote it to
    /// standard output); [`Console::len`] does not change.
    pub fn discard_before(&mut self, pos: usize) {
        let mut cut = pos.saturating_sub(self.dropped).min(self.text.len());
        while !self.text.is_char_boundary(cut) {
            cut -= 1;
        }
        if cut > 0 {
            self.drop_front(cut);
            self.generation += 1;
        }
    }

    /// Shrink back to logical length `len` (used by step-back; `len` is a
    /// value previously returned by [`Console::len`]). When `len` lies in the
    /// dropped part, the retained text is cleared and the console continues
    /// from `len`, so later undo steps and prints stay consistent.
    pub fn truncate(&mut self, len: usize) {
        if len >= self.len() {
            return;
        }
        if len >= self.dropped {
            let mut keep = len - self.dropped;
            while !self.text.is_char_boundary(keep) {
                keep -= 1;
            }
            self.text.truncate(keep);
        } else {
            self.text.clear();
            self.dropped = len;
            // The dropped text after `len` is gone, so its lines cannot be
            // counted: fall back to the newest drop point at or before `len`.
            while self.drop_marks.last().is_some_and(|&(at, _)| at > len) {
                self.drop_marks.pop();
            }
            self.dropped_lines = self.drop_marks.last().map_or(0, |&(_, lines)| lines);
        }
        self.generation += 1;
    }

    /// Erase all output (the logical length starts again at 0).
    pub fn clear(&mut self) {
        self.text.clear();
        self.dropped = 0;
        self.dropped_lines = 0;
        self.drop_marks.clear();
        self.generation += 1;
    }

    /// Incremented on every change, so views can cheaply detect updates.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Lines of older output no longer retained: the newlines in the
    /// [`Console::dropped_bytes`] oldest bytes (dropped to respect the limit,
    /// or by [`Console::discard_before`]). Reset by [`Console::clear`].
    ///
    /// Exact, except after [`Console::truncate`] shrinks the output back into
    /// the dropped part (a step-back past text that is no longer retained):
    /// that text cannot be counted any more, so the count falls back to that
    /// of a recent drop at or before the new length.
    pub fn dropped_lines(&self) -> u64 {
        self.dropped_lines
    }

    /// Drop the first `cut` bytes of the retained text (a char boundary),
    /// counting its lines.
    fn drop_front(&mut self, cut: usize) {
        let lines = self.text.as_bytes()[..cut].iter().filter(|&&b| b == b'\n').count() as u64;
        self.text.drain(..cut);
        self.dropped += cut;
        self.dropped_lines += lines;
        if self.drop_marks.len() >= DROP_MARKS {
            // Keep every other mark (the newest included): the list stays
            // short and the marks spread over the whole dropped part.
            let mut i = self.drop_marks.len();
            self.drop_marks.retain(|_| {
                i -= 1;
                i.is_multiple_of(2)
            });
        }
        self.drop_marks.push((self.dropped, self.dropped_lines));
    }

    /// Drop the oldest text once the retained text passes the limit, keeping
    /// the newest three quarters of it (starting at a line if one starts
    /// within the next 1 KiB), so trimming happens rarely.
    fn enforce_limit(&mut self) {
        if self.text.len() <= self.limit {
            return;
        }
        let keep = self.limit - self.limit / 4;
        let mut cut = self.text.len() - keep;
        while !self.text.is_char_boundary(cut) {
            cut += 1;
        }
        if let Some(nl) = self.text.as_bytes()[cut..].iter().take(1024).position(|&b| b == b'\n') {
            cut += nl + 1;
        }
        self.drop_front(cut);
    }
}

/// Characters typed by the user that the program has not consumed yet.
#[derive(Clone, Debug, Default)]
pub struct InputBuffer {
    chars: VecDeque<char>,
}

impl InputBuffer {
    /// Append typed text. GUI line submissions should end with `'\n'`.
    pub fn push(&mut self, s: &str) {
        self.chars.extend(s.chars());
    }

    /// Put previously consumed text back at the front (used by step-back).
    pub fn unread(&mut self, s: &str) {
        for c in s.chars().rev() {
            self.chars.push_front(c);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn len(&self) -> usize {
        self.chars.len()
    }

    /// Whether a complete line (terminated by `'\n'`) is available.
    pub fn has_line(&self) -> bool {
        self.chars.contains(&'\n')
    }

    /// Remove and return the next line including its `'\n'`, if a full line is buffered.
    pub fn take_line(&mut self) -> Option<String> {
        let end = self.chars.iter().position(|&c| c == '\n')?;
        Some(self.chars.drain(..=end).collect())
    }

    /// Remove and return up to `max` characters, stopping after a `'\n'`.
    /// Returns `None` if no full line is buffered and fewer than `max` chars are available.
    pub fn take_upto(&mut self, max: usize) -> Option<String> {
        let newline = self.chars.iter().position(|&c| c == '\n');
        let n = match newline {
            Some(i) => (i + 1).min(max),
            None if self.chars.len() >= max => max,
            None => return None,
        };
        Some(self.chars.drain(..n).collect())
    }

    /// Remove and return the next character.
    pub fn take_char(&mut self) -> Option<char> {
        self.chars.pop_front()
    }

    pub fn clear(&mut self) {
        self.chars.clear();
    }

    /// The buffered text (for display).
    pub fn pending(&self) -> String {
        self.chars.iter().collect()
    }
}

/// Icon/type of a message dialog (syscall 55, `$a1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Error,
    Information,
    Warning,
    Question,
    Plain,
}

impl MessageKind {
    pub fn from_code(code: i32) -> Self {
        match code {
            0 => MessageKind::Error,
            1 => MessageKind::Information,
            2 => MessageKind::Warning,
            3 => MessageKind::Question,
            _ => MessageKind::Plain,
        }
    }
}

/// Something the program is waiting for the user to provide.
#[derive(Clone, Debug, PartialEq)]
pub enum IoRequest {
    /// Syscall 5: a line containing an integer.
    ReadInt,
    /// Syscall 6: a line containing a float.
    ReadFloat,
    /// Syscall 7: a line containing a double.
    ReadDouble,
    /// Syscall 8: a line of text; at most `max_len - 1` characters are stored.
    ReadString { max_len: u32 },
    /// Syscall 12: a single character.
    ReadChar,
    /// Syscall 14 on fd 0 (stdin): a line of text.
    ReadFile,
    /// Syscall 50: yes / no / cancel.
    Confirm { message: String },
    /// Syscall 51.
    InputInt { message: String },
    /// Syscall 52.
    InputFloat { message: String },
    /// Syscall 53.
    InputDouble { message: String },
    /// Syscall 54.
    InputString { message: String, max_len: u32 },
    /// Syscall 55: show a message and wait for OK.
    Message { message: String, kind: MessageKind },
    /// Syscalls 56–59: show a message followed by a value and wait for OK.
    MessageValue { message: String, value: String },
}

impl IoRequest {
    /// Console reads are satisfied by typing into the console (`Machine::push_input`);
    /// everything else is a dialog answered with `Machine::respond_dialog`.
    pub fn is_console(&self) -> bool {
        matches!(
            self,
            IoRequest::ReadInt
                | IoRequest::ReadFloat
                | IoRequest::ReadDouble
                | IoRequest::ReadString { .. }
                | IoRequest::ReadChar
                | IoRequest::ReadFile
        )
    }

    /// Short prompt describing what is expected.
    pub fn prompt(&self) -> String {
        match self {
            IoRequest::ReadInt => "Enter an integer".into(),
            IoRequest::ReadFloat => "Enter a float".into(),
            IoRequest::ReadDouble => "Enter a double".into(),
            IoRequest::ReadString { max_len } => {
                format!("Enter a string (up to {} characters)", max_len.saturating_sub(1))
            }
            IoRequest::ReadChar => "Press a key (one character)".into(),
            IoRequest::ReadFile => "Enter input for stdin".into(),
            IoRequest::Confirm { message }
            | IoRequest::InputInt { message }
            | IoRequest::InputFloat { message }
            | IoRequest::InputDouble { message }
            | IoRequest::InputString { message, .. }
            | IoRequest::Message { message, .. }
            | IoRequest::MessageValue { message, .. } => message.clone(),
        }
    }
}

/// Answer to a confirm dialog (syscall 50 returns 0, 1, 2 in `$a0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmChoice {
    Yes = 0,
    No = 1,
    Cancel = 2,
}

/// The user's answer to a dialog request.
#[derive(Clone, Debug, PartialEq)]
pub enum DialogResponse {
    Confirm(ConfirmChoice),
    /// Text typed into an input dialog; `None` means the user pressed Cancel.
    Input(Option<String>),
    /// OK pressed on a message dialog.
    Ack,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_lines() {
        let mut b = InputBuffer::default();
        b.push("12\nab");
        assert!(b.has_line());
        assert_eq!(b.take_line().as_deref(), Some("12\n"));
        assert_eq!(b.take_line(), None);
        assert_eq!(b.take_char(), Some('a'));
        b.unread("xa");
        assert_eq!(b.pending(), "xab");
        assert_eq!(b.take_upto(2).as_deref(), Some("xa"));
    }

    /// The `i`-th line of test output: 40 to 79 bytes, some of them two-byte
    /// characters, ending in a newline.
    fn line(i: usize) -> String {
        let letter = |k: usize| if k.is_multiple_of(17) { 'é' } else { (b'a' + (k % 26) as u8) as char };
        let body: String = (0..40 + i % 40).map(|j| letter(i + j)).collect();
        format!("{body}\n")
    }

    #[test]
    fn console_is_bounded_and_keeps_the_newest_text() {
        let mut c = Console::default();
        assert_eq!(c.limit(), CONSOLE_LIMIT);
        c.set_limit(4096);
        let mut full = String::new();
        for i in 0..1000 {
            let l = line(i);
            c.print(&l);
            full.push_str(&l);
            assert!(c.text().len() <= 4096, "retained {} bytes", c.text().len());
            assert_eq!(c.len(), full.len(), "the logical length counts every byte");
            assert_eq!(c.dropped_bytes() + c.text().len(), full.len());
        }
        assert!(c.dropped_bytes() > 0);
        assert_eq!(&full[c.dropped_bytes()..], c.text(), "the retained text is the newest output, unchanged");
        assert_eq!(full.as_bytes()[c.dropped_bytes() - 1], b'\n', "and starts at a line");
        assert!(!c.is_empty());

        // A single print larger than the limit keeps its end.
        let big: String = (0..300).map(line).collect();
        c.print(&big);
        assert!(c.text().len() <= 4096 && big.ends_with(c.text()));
        c.print_char('x');
        assert!(c.text().ends_with("\nx"));

        // Clearing starts again at logical position 0 and keeps the limit.
        c.clear();
        assert!(c.is_empty() && c.text().is_empty());
        assert_eq!((c.len(), c.dropped_bytes(), c.limit()), (0, 0, 4096));
    }

    #[test]
    fn the_default_limit_bounds_a_runaway_program() {
        let mut c = Console::default();
        let chunk = "0123456789abcdef".repeat(4096); // 64 KiB
        for _ in 0..100 {
            c.print(&chunk);
        }
        assert!(c.text().len() <= CONSOLE_LIMIT);
        assert!(c.text().len() >= CONSOLE_LIMIT / 2);
        assert_eq!(c.len(), 100 * chunk.len());
    }

    #[test]
    fn undo_across_the_dropped_boundary() {
        // Simulate steps that print one line each, noting the length before
        // each print as an undo record does, then undo them all.
        let mut c = Console::default();
        c.set_limit(2048);
        let mut full = String::new();
        let mut before = Vec::new();
        for i in 0..200 {
            before.push(c.len());
            let l = line(i);
            c.print(&l);
            full.push_str(&l);
        }
        let dropped = c.dropped_bytes();
        assert!(dropped > 0);
        while let Some(len) = before.pop() {
            c.truncate(len);
            assert_eq!(c.len(), len, "the logical length is always exact");
            if len >= dropped {
                assert_eq!(c.text(), &full[dropped..len], "undo above the dropped point is exact");
            } else {
                assert_eq!(c.text(), "", "below it the retained text is cleared");
            }
        }
        assert!(c.is_empty() && c.text().is_empty());

        // Undo into the dropped part, then print again: the new output is
        // appended at the restored logical position and later undo still works.
        let mut c = Console::default();
        c.set_limit(2048);
        for i in 0..100 {
            c.print(&line(i));
        }
        let dropped = c.dropped_bytes();
        c.truncate(dropped / 2);
        assert_eq!((c.len(), c.text()), (dropped / 2, ""));
        c.print("again\n");
        assert_eq!((c.len(), c.text()), (dropped / 2 + 6, "again\n"));
        c.truncate(dropped / 2 + 2);
        assert_eq!(c.text(), "ag");
        c.truncate(dropped / 4);
        assert_eq!((c.len(), c.text()), (dropped / 4, ""));
    }

    /// Newlines in `s`.
    fn lines_in(s: impl AsRef<[u8]>) -> u64 {
        s.as_ref().iter().filter(|&&b| b == b'\n').count() as u64
    }

    #[test]
    fn dropped_lines_count_the_newlines_of_every_drop() {
        let mut c = Console::default();
        c.set_limit(4096);
        assert_eq!(c.dropped_lines(), 0);
        let mut full = String::new();
        let mut drops = 0;
        for i in 0..1000 {
            let before = c.dropped_bytes();
            let l = line(i);
            c.print(&l);
            full.push_str(&l);
            drops += usize::from(c.dropped_bytes() != before);
            assert_eq!(c.dropped_lines(), lines_in(&full[..c.dropped_bytes()]), "after line {i}");
        }
        assert!(drops > 10, "the limit trimmed the text {drops} times");
        // Text without newlines, a single print larger than the limit, and
        // print_char: still exact.
        c.print(&"x".repeat(5000));
        c.print(&(0..200).map(line).collect::<String>());
        c.print_char('\n');
        let full = format!("{full}{}{}\n", "x".repeat(5000), (0..200).map(line).collect::<String>());
        assert_eq!(c.dropped_bytes() + c.text().len(), full.len());
        assert_eq!(c.dropped_lines(), lines_in(&full[..c.dropped_bytes()]));
        assert_eq!(c.dropped_lines() + lines_in(c.text()), lines_in(&full), "every line is either kept or counted");

        // Clearing resets the count.
        c.clear();
        assert_eq!((c.dropped_bytes(), c.dropped_lines()), (0, 0));
        c.print("a\nb\n");
        assert_eq!(c.dropped_lines(), 0);
    }

    #[test]
    fn discard_before_counts_the_lines_it_drops() {
        let mut c = Console::default();
        c.set_limit(usize::MAX);
        c.print("one\ntwo\nthr");
        c.discard_before(4);
        assert_eq!((c.dropped_bytes(), c.dropped_lines(), c.text()), (4, 1, "two\nthr"));
        c.print("ee\nfour");
        let len = c.len();
        c.discard_before(len - 2);
        assert_eq!((c.dropped_lines(), c.text()), (3, "ur"));
        c.discard_before(1); // already gone: no change
        assert_eq!(c.dropped_lines(), 3);
        // Discarding many times (a CLI streams after every print) stays exact.
        let mut full = String::from("one\ntwo\nthree\nfour");
        for i in 0..500 {
            let l = line(i);
            c.print(&l);
            full.push_str(&l);
            c.discard_before(c.len() - i % 7);
            assert_eq!(c.dropped_lines(), lines_in(&full[..c.dropped_bytes()]));
        }
        c.clear();
        assert_eq!(c.dropped_lines(), 0);
    }

    #[test]
    fn dropped_lines_after_undo_into_the_dropped_part() {
        let mut c = Console::default();
        c.set_limit(2048);
        let mut full = String::new();
        let mut marks = Vec::new();
        for i in 0..1500 {
            let before = c.dropped_bytes();
            let l = line(i);
            c.print(&l);
            full.push_str(&l);
            if c.dropped_bytes() != before {
                marks.push(c.dropped_bytes());
            }
        }
        assert!(marks.len() > 2 * DROP_MARKS, "enough drops to thin out the marks: {}", marks.len());
        // Undo above the dropped point: nothing changes.
        let (dropped, lines) = (c.dropped_bytes(), c.dropped_lines());
        c.truncate(dropped + 10);
        assert_eq!(c.dropped_lines(), lines);
        // Undo to the drop before the last one: exact there.
        let recent = marks[marks.len() - 2];
        c.truncate(recent);
        assert_eq!(c.dropped_lines(), lines_in(&full.as_bytes()[..recent]));
        // Further back, the count is that of an earlier drop point, so it
        // never exceeds the lines before the new length.
        for len in [recent - 100, recent / 2, 3000, 10] {
            c.truncate(len);
            let n = c.dropped_lines();
            assert!(n <= lines_in(&full.as_bytes()[..len]), "{n} lines dropped before {len}");
            assert!(n == 0 || marks.iter().any(|&m| m <= len && lines_in(&full.as_bytes()[..m]) == n), "{n} at {len}");
        }
        c.truncate(0);
        assert_eq!((c.len(), c.dropped_lines()), (0, 0));
        // Printing again counts from the restored state.
        for i in 0..100 {
            c.print(&line(i));
        }
        let again: String = (0..100).map(line).collect();
        assert_eq!(c.dropped_lines(), lines_in(&again[..c.dropped_bytes()]));
    }

    #[test]
    fn streaming_with_text_since_and_discard_before() {
        let mut c = Console::default();
        c.set_limit(1024);
        let mut printed = 0;
        let mut streamed = String::new();
        let mut full = String::new();
        for i in 0..100 {
            let l = line(i);
            c.print(&l);
            full.push_str(&l);
            streamed.push_str(c.text_since(printed));
            printed = c.len();
        }
        assert_eq!(streamed, full, "streaming after every print loses nothing");
        assert_eq!(c.text_since(c.len()), "");
        assert_eq!(c.text_since(0), c.text(), "text already dropped is not available any more");

        // A streaming front end can also drop what it has copied, keeping
        // everything else (with an unlimited console nothing is ever lost).
        let mut c = Console::default();
        c.set_limit(usize::MAX);
        c.print("héllo ");
        let pos = c.len();
        c.print("world");
        c.discard_before(pos);
        assert_eq!((c.text(), c.len(), c.dropped_bytes()), ("world", pos + 5, pos));
        c.discard_before(2); // already gone: no change
        assert_eq!(c.text(), "world");
        c.discard_before(c.len() + 10);
        assert_eq!((c.text(), c.len()), ("", pos + 5));
        c.truncate(pos + 2);
        assert_eq!(c.len(), pos + 2);
    }
}
