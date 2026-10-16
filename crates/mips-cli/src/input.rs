//! Where the program's input lines come from: a script (`--input`,
//! `--input-file`) or standard input.

use std::collections::VecDeque;
use std::io::{BufRead, IsTerminal};

/// A source of input lines. Every line handed out ends with `'\n'`.
pub enum LineSource {
    /// Pre-supplied text, consumed one line at a time.
    Script { lines: VecDeque<String>, origin: &'static str },
    /// Standard input, read lazily. `started`: a line has been read (only
    /// the first can carry a byte-order mark); `warned`: the "not valid
    /// UTF-8" warning has been shown.
    Stdin { terminal: bool, started: bool, warned: bool },
}

/// One line read from a byte stream.
#[derive(Debug, PartialEq)]
struct RawLine {
    text: String,
    /// Some bytes were not UTF-8 and were replaced by U+FFFD.
    replaced: bool,
}

/// Read the next line (up to and including `'\n'`) from `reader`, or `None`
/// at the end. Like `--input-file` (see `source::read_text_file`), bytes that
/// are not UTF-8 (text in a legacy code page) are replaced rather than
/// failing, and a UTF-8 byte-order mark at the start (Windows PowerShell
/// sends one before piped text) is dropped when `first`.
fn read_raw_line(reader: &mut impl BufRead, first: bool) -> std::io::Result<Option<RawLine>> {
    let mut bytes = Vec::new();
    if reader.read_until(b'\n', &mut bytes)? == 0 {
        return Ok(None);
    }
    let (mut text, replaced) = match String::from_utf8(bytes) {
        Ok(text) => (text, false),
        Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), true),
    };
    if first && text.starts_with('\u{feff}') {
        text.drain(..'\u{feff}'.len_utf8());
    }
    Ok(Some(RawLine { text, replaced }))
}

impl LineSource {
    /// Lines from `--input TEXT` after escape processing.
    pub fn from_text(text: &str, origin: &'static str) -> Self {
        let mut lines: VecDeque<String> = text.split_inclusive('\n').map(str::to_string).collect();
        if let Some(last) = lines.back_mut()
            && !last.ends_with('\n')
        {
            last.push('\n');
        }
        LineSource::Script { lines, origin }
    }

    /// Standard input; remembers whether a person is typing at a terminal.
    pub fn stdin() -> Self {
        LineSource::Stdin { terminal: std::io::stdin().is_terminal(), started: false, warned: false }
    }

    /// True when a person types the input live (so it is already visible).
    pub fn is_interactive(&self) -> bool {
        matches!(self, LineSource::Stdin { terminal: true, .. })
    }

    /// Describes the source for messages, e.g. "standard input".
    pub fn origin(&self) -> &'static str {
        match self {
            LineSource::Script { origin, .. } => origin,
            LineSource::Stdin { .. } => "standard input",
        }
    }

    /// The next line including its `'\n'` (CRLF is normalised), or `None` at
    /// the end of the input.
    pub fn next_line(&mut self) -> std::io::Result<Option<String>> {
        match self {
            LineSource::Script { lines, .. } => Ok(lines.pop_front()),
            LineSource::Stdin { started, warned, .. } => {
                let Some(line) = read_raw_line(&mut std::io::stdin().lock(), !*started)? else {
                    return Ok(None);
                };
                *started = true;
                if line.replaced && !*warned {
                    *warned = true;
                    eprintln!("warning: standard input is not valid UTF-8; unreadable bytes were replaced");
                }
                Ok(Some(normalize_line(line.text)))
            }
        }
    }
}

/// Turn "text\r\n" or "text" (last line without newline) into "text\n".
fn normalize_line(mut line: String) -> String {
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    line.push('\n');
    line
}

/// Process the escapes allowed in `--input TEXT`: `\n` newline, `\t` tab,
/// `\r` (dropped: line ends are always `\n`), `\\` backslash. Any other
/// backslash is kept as written. Real newlines (from a file) pass through.
pub fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.peek() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => {}
            Some('\\') => out.push('\\'),
            _ => {
                out.push('\\');
                continue;
            }
        }
        chars.next();
    }
    out
}

/// Normalise the contents of an `--input-file` (Windows line ends).
pub fn file_text(contents: &str) -> String {
    contents.replace("\r\n", "\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes() {
        assert_eq!(unescape(r"Ada\n36\n"), "Ada\n36\n");
        assert_eq!(unescape(r"a\tb\\c"), "a\tb\\c");
        assert_eq!(unescape(r"line\r\n"), "line\n");
        assert_eq!(unescape(r"keep \q and \"), "keep \\q and \\");
        assert_eq!(unescape("real\nnewline"), "real\nnewline");
    }

    #[test]
    fn script_lines_always_end_with_newline() {
        let mut src = LineSource::from_text("one\ntwo", "--input");
        assert_eq!(src.next_line().unwrap().as_deref(), Some("one\n"));
        assert_eq!(src.next_line().unwrap().as_deref(), Some("two\n"));
        assert_eq!(src.next_line().unwrap(), None);
        assert_eq!(src.origin(), "--input");
        assert!(!src.is_interactive());
    }

    #[test]
    fn empty_script_has_no_lines() {
        let mut src = LineSource::from_text("", "--input");
        assert_eq!(src.next_line().unwrap(), None);
    }

    #[test]
    fn blank_lines_are_kept() {
        let mut src = LineSource::from_text("\n\nx\n", "--input");
        assert_eq!(src.next_line().unwrap().as_deref(), Some("\n"));
        assert_eq!(src.next_line().unwrap().as_deref(), Some("\n"));
        assert_eq!(src.next_line().unwrap().as_deref(), Some("x\n"));
    }

    #[test]
    fn raw_lines_drop_a_leading_byte_order_mark() {
        let mut reader = std::io::Cursor::new("\u{feff}12\n\u{feff}34\n".as_bytes());
        let line = read_raw_line(&mut reader, true).unwrap().unwrap();
        assert_eq!(line, RawLine { text: "12\n".into(), replaced: false });
        // Only the very first line can start with a byte-order mark.
        let line = read_raw_line(&mut reader, false).unwrap().unwrap();
        assert_eq!(line.text, "\u{feff}34\n");
        assert_eq!(read_raw_line(&mut reader, false).unwrap(), None);
    }

    #[test]
    fn raw_lines_replace_bytes_that_are_not_utf8() {
        let mut reader = std::io::Cursor::new(&b"caf\xe9\nok\nlast"[..]);
        let line = read_raw_line(&mut reader, true).unwrap().unwrap();
        assert_eq!(line, RawLine { text: "caf\u{fffd}\n".into(), replaced: true });
        let line = read_raw_line(&mut reader, false).unwrap().unwrap();
        assert_eq!(line, RawLine { text: "ok\n".into(), replaced: false });
        assert_eq!(read_raw_line(&mut reader, false).unwrap().unwrap().text, "last");
        assert_eq!(read_raw_line(&mut reader, false).unwrap(), None);
    }

    #[test]
    fn line_normalisation() {
        assert_eq!(normalize_line("abc\r\n".into()), "abc\n");
        assert_eq!(normalize_line("abc".into()), "abc\n");
        assert_eq!(normalize_line("\n".into()), "\n");
        assert_eq!(file_text("a\r\nb\r\n"), "a\nb\n");
    }
}
