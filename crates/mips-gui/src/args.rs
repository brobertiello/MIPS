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

/// The arguments in `text`, or why the line can't be split (a quote is not
/// closed).
pub fn split_args(text: &str) -> Result<Vec<String>, String> {
    split_program_args(text).map_err(|e| {
        let mut e = e;
        if let Some(first) = e.get(..1) {
            e.replace_range(..1, &first.to_uppercase());
        }
        format!("{e}: close it, or the arguments stay as they were.")
    })
}

/// One line that [`split_args`] turns back into `args`.
pub fn join_args(args: &[String]) -> String {
    join_program_args(args)
}

/// `argc = 3: «a» «b c» «»`, a preview of what the program receives.
pub fn describe_args(args: &[String]) -> String {
    if args.is_empty() {
        return "No arguments: $a0 and $a1 start at 0.".to_string();
    }
    let list: Vec<String> = args.iter().map(|a| format!("«{a}»")).collect();
    format!("argc = {}: {}", args.len(), list.join(" "))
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
        let error = split_args("a \"b c").unwrap_err();
        assert!(error.starts_with("Missing closing \""), "{error}");
        assert!(error.contains("stay as they were"), "{error}");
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

    #[test]
    fn previews_what_the_program_gets() {
        assert!(describe_args(&[]).contains("No arguments"));
        assert_eq!(describe_args(&v(&["a", "b c"])), "argc = 2: «a» «b c»");
    }
}
