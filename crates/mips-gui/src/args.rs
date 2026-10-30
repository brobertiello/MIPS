//! Program arguments typed as one line of text (Settings › Program
//! arguments), split by the engine's own rule
//! ([`mips_core::config::split_program_args`]), so the field means the same
//! in every front end: blanks separate arguments, and quotes group blanks into
//! one.
//!
//! * `"two words"` and `'two words'` are one argument; `""` is an empty one.
//! * Backslashes are kept as typed (`C:\data\in.txt` needs no escaping),
//!   except directly before a quote, as on the Windows command line: `\"` is a
//!   literal quote and `\\"` a backslash followed by a quote.
//! * Quoted and unquoted parts next to each other join (`a"b c"` is `ab c`).

use mips_core::config::{join_program_args, split_program_args};

/// The arguments in `text`, or why the line can't be split: a quote is not
/// closed (WN §5.2): "Unclosed quote — add a closing {q} after {tail}. Until
/// then the previous arguments are kept.", where `{q}` is the opening quote
/// and `{tail}` the text after it (trimmed, at most 24 characters, "…" when cut).
pub fn split_args(text: &str) -> Result<Vec<String>, String> {
    split_program_args(text).map_err(|e| match unclosed_quote(text) {
        Some((quote, tail)) => format!(
            "Unclosed quote — add a closing {quote} after {}. Until then the previous arguments are kept.",
            cut_tail(tail)
        ),
        None => {
            let mut e = e;
            if let Some(first) = e.get(..1) {
                e.replace_range(..1, &first.to_uppercase());
            }
            format!("{e}. Until then the previous arguments are kept.")
        }
    })
}

/// Longest tail an error quotes (characters).
const TAIL_CHARS: usize = 24;

/// `tail` trimmed, cut to [`TAIL_CHARS`] with "…".
fn cut_tail(tail: &str) -> String {
    let tail = tail.trim();
    if tail.chars().count() <= TAIL_CHARS {
        return tail.to_string();
    }
    let kept: String = tail.chars().take(TAIL_CHARS - 1).collect();
    format!("{}…", kept.trim_end())
}

/// The quote left open in `text` and the text after it, scanning by the
/// rules of [`split_program_args`] (a backslash run escapes a quote only when
/// it is odd and right before that quote).
fn unclosed_quote(text: &str) -> Option<(char, &str)> {
    let mut open: Option<(char, usize)> = None;
    let mut iter = text.char_indices().peekable();
    while let Some((at, c)) = iter.next() {
        if c == '\\' {
            let mut run = 1;
            while iter.peek().is_some_and(|&(_, b)| b == '\\') {
                iter.next();
                run += 1;
            }
            let quotes = |n: char| match open {
                Some((q, _)) => n == q,
                None => n == '"' || n == '\'',
            };
            if run % 2 == 1 && iter.peek().is_some_and(|&(_, n)| quotes(n)) {
                iter.next();
            }
            continue;
        }
        match open {
            Some((q, _)) if c == q => open = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => open = Some((c, at + c.len_utf8())),
            None => {}
        }
    }
    open.map(|(q, after)| (q, &text[after..]))
}

/// One line that [`split_args`] turns back into `args`.
pub fn join_args(args: &[String]) -> String {
    join_program_args(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Vec<String> {
        split_args(text).unwrap_or_else(|e| panic!("{text:?}: {e}"))
    }

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn splits_like_a_command_line() {
        assert_eq!(split(""), Vec::<String>::new());
        assert_eq!(split("   "), Vec::<String>::new());
        assert_eq!(split("input.txt 42"), v(&["input.txt", "42"]));
        assert_eq!(split("  a \t b  "), v(&["a", "b"]));
        assert_eq!(split("\"two words\" x"), v(&["two words", "x"]));
        assert_eq!(split("'it''s' \"\""), v(&["its", ""]));
        assert_eq!(split("a\"b c\"d"), v(&["ab cd"]));
        // Windows paths need no escaping; a backslash only matters before a quote.
        assert_eq!(split(r"C:\data\in.txt out\"), v(&[r"C:\data\in.txt", r"out\"]));
        assert_eq!(split(r#""say \"hi\"" back\\slash"#), v(&["say \"hi\"", r"back\\slash"]));
        assert_eq!(split("é ü"), v(&["é", "ü"]));
    }

    #[test]
    fn an_unclosed_quote_is_reported() {
        // WN §5.2: the opening quote, the text after it, and what happens meanwhile.
        let error = split_args("input.txt -v \"hello world").unwrap_err();
        assert_eq!(
            error,
            "Unclosed quote — add a closing \" after hello world. Until then the previous arguments are kept."
        );
        let error = split_args("a 'it is").unwrap_err();
        assert!(error.contains("closing ' after it is."), "{error}");
        // A long tail is cut with "…"; an escaped quote does not open one.
        let error = split_args("\"one two three four five six seven").unwrap_err();
        assert!(error.contains("after one two three four five…. Until"), "{error}");
        let error = split_args(r#"x\" "y"#).unwrap_err();
        assert!(error.contains("closing \" after y."), "{error}");
        assert!(split_args(r#"x\" y"#).is_ok());
    }

    #[test]
    fn join_round_trips() {
        let samples =
            [v(&[]), v(&["a", "b"]), v(&["two words", "", "quote\"d", r"back\slash", r"C:\dir\", "it's", "tab\there"])];
        for args in samples {
            let line = join_args(&args);
            assert_eq!(split(&line), args, "{line}");
        }
        assert_eq!(join_args(&v(&["x", "y z"])), "x \"y z\"");
    }
}
