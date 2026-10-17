//! Program arguments typed as one line of text (Settings › Program
//! arguments), split the way a shell does: words are separated by blanks,
//! and quotes group blanks into a word.
//!
//! * `"two words"` and `'two words'` are one argument; `""` is an empty one.
//! * Inside double quotes and outside quotes a backslash escapes the next
//!   character (`\"`, `\\`, `\ `); inside single quotes everything is literal.
//! * Quoted and unquoted parts next to each other join (`a"b c"` is `ab c`).

/// The arguments in `text`, plus a warning when a quote was not closed (the
/// rest of the line then belongs to the last argument).
pub fn split_args(text: &str) -> (Vec<String>, Option<String>) {
    let mut args = Vec::new();
    let mut current = String::new();
    // A word has started (so `""` gives an empty argument).
    let mut in_word = false;
    let mut quote: Option<char> = None;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some('\''), '\'') => quote = None,
            (Some('\''), c) => current.push(c),
            (Some('"'), '"') => quote = None,
            (_, '\\') => {
                // A trailing backslash is kept as it is.
                current.push(chars.next().unwrap_or('\\'));
                in_word = true;
            }
            (Some(_), c) => current.push(c),
            (None, '"' | '\'') => {
                quote = Some(c);
                in_word = true;
            }
            (None, c) if c.is_whitespace() => {
                if in_word {
                    args.push(std::mem::take(&mut current));
                    in_word = false;
                }
            }
            (None, c) => {
                current.push(c);
                in_word = true;
            }
        }
    }
    if in_word {
        args.push(current);
    }
    let warning = quote.map(|q| format!("A {q} quote is not closed: the rest of the line is the last argument."));
    (args, warning)
}

/// One line that [`split_args`] turns back into `args`: arguments with
/// blanks, quotes or backslashes (or empty ones) are written in double quotes.
pub fn join_args(args: &[String]) -> String {
    args.iter().map(|a| quote_arg(a)).collect::<Vec<_>>().join(" ")
}

fn quote_arg(arg: &str) -> String {
    let plain = !arg.is_empty() && !arg.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '\\'));
    if plain {
        return arg.to_string();
    }
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('"');
    for c in arg.chars() {
        if matches!(c, '"' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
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
        let (args, warning) = split_args(text);
        assert_eq!(warning, None, "{text:?}");
        args
    }

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn splits_like_a_shell() {
        assert_eq!(split(""), Vec::<String>::new());
        assert_eq!(split("   "), Vec::<String>::new());
        assert_eq!(split("input.txt 42"), v(&["input.txt", "42"]));
        assert_eq!(split("  a \t b  "), v(&["a", "b"]));
        assert_eq!(split("\"two words\" x"), v(&["two words", "x"]));
        assert_eq!(split("'it''s' \"\""), v(&["its", ""]));
        assert_eq!(split("a\"b c\"d"), v(&["ab cd"]));
        assert_eq!(split(r#"say \"hi\" back\\slash a\ b"#), v(&["say", "\"hi\"", "back\\slash", "a b"]));
        assert_eq!(split(r#"'single \ stays' "dq \" inside""#), v(&["single \\ stays", "dq \" inside"]));
        assert_eq!(split("é ü"), v(&["é", "ü"]));
    }

    #[test]
    fn an_unclosed_quote_is_reported() {
        let (args, warning) = split_args("a \"b c");
        assert_eq!(args, v(&["a", "b c"]));
        assert!(warning.unwrap().contains("not closed"));
        let (args, warning) = split_args("trailing\\");
        assert_eq!((args, warning), (v(&["trailing\\"]), None));
    }

    #[test]
    fn join_round_trips() {
        let samples = [v(&[]), v(&["a", "b"]), v(&["two words", "", "quote\"d", "back\\slash", "it's", "tab\there"])];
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
