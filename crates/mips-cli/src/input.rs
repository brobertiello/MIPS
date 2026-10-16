//! Where the program's input lines come from: a script (`--input`,
//! `--input-file`) or standard input.
//!
//! Input is text; the simulator stores each character as one Latin-1 byte
//! (DESIGN §6). Input that is UTF-8 is read as UTF-8. A line that is not
//! valid UTF-8 (a file saved in a legacy code page such as Windows-1252) is
//! read as Latin-1, one character per byte, so the program receives exactly
//! the bytes of that line instead of replacement characters. Input that
//! starts with a UTF-16 byte-order mark (Windows PowerShell 5.1's `>`) is
//! converted from UTF-16.

use mips_core::syscalls::{TextEncoding, bytes_to_text, decode_text};
use std::collections::VecDeque;
use std::io::{BufRead, IsTerminal, Read as _};
use std::path::Path;

/// A source of input lines. Every line handed out ends with `'\n'`.
pub enum LineSource {
    /// Pre-supplied text, consumed one line at a time.
    Script { lines: VecDeque<String>, origin: &'static str },
    /// Standard input, read lazily. `started`: a line has been read (only
    /// the first can carry a byte-order mark); `warned`: the note about
    /// input that is not UTF-8 has been shown.
    Stdin { terminal: bool, started: bool, warned: bool },
}

/// One line read from a byte stream.
#[derive(Debug, PartialEq)]
struct RawLine {
    text: String,
    /// The bytes were not UTF-8 and were read as Latin-1.
    latin1: bool,
}

/// Decode one line of input: UTF-8 when it is valid UTF-8, else Latin-1
/// (each byte is the character with that code), which keeps the bytes.
fn decode_line(bytes: Vec<u8>) -> RawLine {
    match String::from_utf8(bytes) {
        Ok(text) => RawLine { text, latin1: false },
        Err(e) => RawLine { text: bytes_to_text(e.as_bytes()), latin1: true },
    }
}

/// How [`decode_input`] read some input, for a note to the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputDecoding {
    /// UTF-8 (a byte-order mark, if any, was dropped).
    Utf8,
    /// Some lines were not UTF-8 and were read as Latin-1.
    Latin1Lines,
    /// UTF-16 with a byte-order mark, converted.
    Utf16(TextEncoding),
}

impl InputDecoding {
    /// The note to show for input from `origin`, if any.
    pub fn note(self, origin: &str) -> Option<String> {
        match self {
            InputDecoding::Utf8 => None,
            InputDecoding::Latin1Lines => Some(format!(
                "note: {origin} is not valid UTF-8; lines that are not were read as Latin-1 (one character per byte)"
            )),
            InputDecoding::Utf16(encoding) => {
                Some(format!("note: {origin} is saved as {}; it was converted", encoding.describe()))
            }
        }
    }
}

/// Decode a whole input (an `--input-file`, or standard input that starts
/// with a UTF-16 byte-order mark): see the module documentation.
pub fn decode_input(bytes: &[u8]) -> (String, InputDecoding) {
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let decoded = decode_text(bytes);
        return (decoded.text, InputDecoding::Utf16(decoded.encoding));
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let mut text = String::with_capacity(bytes.len());
    let mut decoding = InputDecoding::Utf8;
    for line in bytes.split_inclusive(|&b| b == b'\n') {
        let line = decode_line(line.to_vec());
        if line.latin1 {
            decoding = InputDecoding::Latin1Lines;
        }
        text.push_str(&line.text);
    }
    (text, decoding)
}

/// Read an `--input-file`, printing a note when it is not plain UTF-8.
pub fn read_input_file(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read `{}`: {e}", path.display()))?;
    let (text, decoding) = decode_input(&bytes);
    if let Some(note) = decoding.note(&format!("`{}`", path.display())) {
        eprintln!("{note}");
    }
    Ok(text)
}

/// Read the next line (up to and including `'\n'`) from `reader`, or `None`
/// at the end. A line that is not UTF-8 is read as Latin-1 (see the module
/// documentation), and a UTF-8 byte-order mark at the start (Windows
/// PowerShell sends one before piped text) is dropped when `first`.
fn read_raw_line(reader: &mut impl BufRead, first: bool) -> std::io::Result<Option<RawLine>> {
    let mut bytes = Vec::new();
    if reader.read_until(b'\n', &mut bytes)? == 0 {
        return Ok(None);
    }
    if first && bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        bytes.drain(..3);
    }
    Ok(Some(decode_line(bytes)))
}

/// Whether `reader` starts with a UTF-16 byte-order mark (without consuming it).
fn starts_with_utf16_bom(reader: &mut impl BufRead) -> std::io::Result<bool> {
    let start = reader.fill_buf()?;
    Ok(start.starts_with(&[0xFF, 0xFE]) || start.starts_with(&[0xFE, 0xFF]))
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
            LineSource::Stdin { terminal, started, warned } => {
                let mut stdin = std::io::stdin().lock();
                if !*started && !*terminal && starts_with_utf16_bom(&mut stdin)? {
                    // UTF-16 cannot be split at '\n' bytes: convert all of it
                    // (piped or redirected input, so it has an end).
                    let mut bytes = Vec::new();
                    stdin.read_to_end(&mut bytes)?;
                    let (text, decoding) = decode_input(&bytes);
                    if let Some(note) = decoding.note("standard input") {
                        eprintln!("{note}");
                    }
                    *self = LineSource::from_text(&file_text(&text), "standard input");
                    return self.next_line();
                }
                let Some(line) = read_raw_line(&mut stdin, !*started)? else {
                    return Ok(None);
                };
                *started = true;
                if line.latin1 && !*warned {
                    *warned = true;
                    if let Some(note) = InputDecoding::Latin1Lines.note("standard input") {
                        eprintln!("{note}");
                    }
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
        assert_eq!(line, RawLine { text: "12\n".into(), latin1: false });
        // Only the very first line can start with a byte-order mark.
        let line = read_raw_line(&mut reader, false).unwrap().unwrap();
        assert_eq!(line.text, "\u{feff}34\n");
        assert_eq!(read_raw_line(&mut reader, false).unwrap(), None);
    }

    #[test]
    fn raw_lines_that_are_not_utf8_are_read_as_latin1() {
        let mut reader = std::io::Cursor::new(&b"caf\xe9\nok \xc3\xa9\nlast"[..]);
        let line = read_raw_line(&mut reader, true).unwrap().unwrap();
        assert_eq!(line, RawLine { text: "café\n".into(), latin1: true });
        let line = read_raw_line(&mut reader, false).unwrap().unwrap();
        assert_eq!(line, RawLine { text: "ok é\n".into(), latin1: false }, "a UTF-8 line stays UTF-8");
        assert_eq!(read_raw_line(&mut reader, false).unwrap().unwrap().text, "last");
        assert_eq!(read_raw_line(&mut reader, false).unwrap(), None);
    }

    #[test]
    fn whole_inputs_are_decoded_line_by_line() {
        assert_eq!(decode_input(b"12\n34\n"), ("12\n34\n".to_string(), InputDecoding::Utf8));
        assert_eq!(decode_input("\u{feff}x\n".as_bytes()), ("x\n".to_string(), InputDecoding::Utf8));
        assert_eq!(decode_input(b"Jos\xe9\nZo\xc3\xab"), ("José\nZoë".to_string(), InputDecoding::Latin1Lines));
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend("5\r\nAda\r\n".encode_utf16().flat_map(u16::to_le_bytes));
        assert_eq!(decode_input(&utf16), ("5\r\nAda\r\n".to_string(), InputDecoding::Utf16(TextEncoding::Utf16Le)));
        assert_eq!(InputDecoding::Utf8.note("x"), None);
        assert!(InputDecoding::Latin1Lines.note("standard input").unwrap().contains("read as Latin-1"));
        assert!(InputDecoding::Utf16(TextEncoding::Utf16Be).note("`in.txt`").unwrap().contains("UTF-16 (big-endian)"));
    }

    #[test]
    fn a_utf16_byte_order_mark_is_seen_without_consuming_it() {
        let mut reader = std::io::Cursor::new(&[0xFF, 0xFE, b'1', 0][..]);
        assert!(starts_with_utf16_bom(&mut reader).unwrap());
        assert_eq!(reader.position(), 0);
        assert!(!starts_with_utf16_bom(&mut std::io::Cursor::new(&b"12\n"[..])).unwrap());
    }

    #[test]
    fn line_normalisation() {
        assert_eq!(normalize_line("abc\r\n".into()), "abc\n");
        assert_eq!(normalize_line("abc".into()), "abc\n");
        assert_eq!(normalize_line("\n".into()), "\n");
        assert_eq!(file_text("a\r\nb\r\n"), "a\nb\n");
    }
}
