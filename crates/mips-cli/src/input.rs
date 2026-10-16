//! Where the program's input lines come from: a script (`--input`,
//! `--input-file`) or standard input.

use std::collections::VecDeque;
use std::io::{BufRead, IsTerminal};

/// A source of input lines. Every line handed out ends with `'\n'`.
pub enum LineSource {
    /// Pre-supplied text, consumed one line at a time.
    Script { lines: VecDeque<String>, origin: &'static str },
    /// Standard input, read lazily.
    Stdin { terminal: bool },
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
        LineSource::Stdin { terminal: std::io::stdin().is_terminal() }
    }

    /// True when a person types the input live (so it is already visible).
    pub fn is_interactive(&self) -> bool {
        matches!(self, LineSource::Stdin { terminal: true })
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
            LineSource::Stdin { .. } => {
                let mut line = String::new();
                if std::io::stdin().lock().read_line(&mut line)? == 0 {
                    return Ok(None);
                }
                Ok(Some(normalize_line(line)))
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
    fn line_normalisation() {
        assert_eq!(normalize_line("abc\r\n".into()), "abc\n");
        assert_eq!(normalize_line("abc".into()), "abc\n");
        assert_eq!(normalize_line("\n".into()), "\n");
        assert_eq!(file_text("a\r\nb\r\n"), "a\nb\n");
    }
}
