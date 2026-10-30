//! Simulator configuration.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Options that change how programs execute.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MachineConfig {
    /// Model branch delay slots: the instruction after a branch/jump always
    /// executes, and `jal` links to PC+8. Off by default (as in MARS).
    pub delay_slots: bool,
    /// Begin execution at the `main` label if one exists in `.text`.
    pub start_at_main: bool,
    /// Allow stores into the text segments (self-modifying code).
    pub self_modifying_code: bool,
    /// Maximum number of steps remembered for step-back (0 disables undo).
    /// Each remembered step costs about 0.75 KB (see the default).
    pub history_limit: usize,
    /// Number of recent instructions kept for the pipeline view.
    pub trace_capacity: usize,
    /// Allow the file syscalls (13–16) to touch the real file system.
    pub file_io: bool,
    /// Copy text consumed by console-read syscalls into the console output, so
    /// the transcript shows what was typed (the GUI wants this; an interactive
    /// terminal, which already shows typing, does not).
    pub echo_input: bool,
    /// Seed for the random-number syscalls (40–44); `None` seeds from the clock.
    pub random_seed: Option<u64>,
    /// Program arguments (MARS "program arguments"): when non-empty, `load`
    /// and `reset` store the strings on the stack (Latin-1, each
    /// NUL-terminated, just below the usual initial `$sp`), with argc at the
    /// new `$sp` (8-byte aligned) and the NULL-terminated argv pointer array
    /// at `$sp + 4`, and pass `argc` in `$a0` and `argv` in `$a1`. See
    /// `Machine::program_args_layout`.
    pub program_args: Vec<String>,
    /// Directory that relative paths in file syscalls resolve against
    /// (normally the directory of the source file). Not persisted.
    #[serde(skip)]
    pub working_dir: Option<PathBuf>,
    /// Most keys that may wait in the keyboard's queue (PLAN D31): `None`
    /// (the default) keeps the queue unbounded; the GUI's opt-in setting uses
    /// `Some(Devices::KEY_QUEUE_CAP)`, and keys typed beyond it are lost
    /// (`Devices::dropped_keys`). Applied by load, reset and `set_config`.
    pub key_queue_cap: Option<usize>,
}

impl Default for MachineConfig {
    fn default() -> Self {
        Self {
            delay_slots: false,
            start_at_main: true,
            self_modifying_code: false,
            // Measured (release build, a full history): each remembered step
            // costs about 750 bytes (the 704-byte record plus the trace entry
            // that step-back restores), up to about 810 bytes for steps that
            // touch the keyboard/display MMIO, so 50,000 steps use about 38 MB.
            // The history grows with use and never past the limit, so memory
            // is roughly 0.75 KB × history_limit.
            history_limit: 50_000,
            trace_capacity: 512,
            file_io: true,
            echo_input: true,
            random_seed: None,
            program_args: Vec::new(),
            working_dir: None,
            key_queue_cap: None,
        }
    }
}

/// Split a line typed into a "Program arguments" field into arguments, the
/// way a shell does: whitespace separates arguments, and `"..."` or `'...'`
/// quote text containing spaces (the quotes are removed; `""` is an empty
/// argument). Backslashes are kept as typed, so Windows paths such as
/// `C:\data\in.txt` need no escaping, except directly before a quote
/// character (as on the Windows command line): there `\"` is a literal quote
/// and `\\` one backslash, so `"say \"hi\""` gives `say "hi"`. An
/// unterminated quote is an error.
pub fn split_program_args(line: &str) -> Result<Vec<String>, String> {
    let chars: Vec<char> = line.chars().collect();
    let mut args = Vec::new();
    let mut current = String::new();
    let mut in_arg = false;
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            // A run of backslashes: special only before a quote that would
            // otherwise open or close a quoted part.
            let run = chars[i..].iter().take_while(|&&b| b == '\\').count();
            let next = chars.get(i + run).copied();
            let before_quote = next.is_some_and(|n| match quote {
                Some(q) => n == q,
                None => n == '"' || n == '\'',
            });
            i += run;
            if before_quote {
                current.extend(std::iter::repeat_n('\\', run / 2));
                if run % 2 == 1 {
                    current.extend(next);
                    i += 1;
                }
            } else {
                current.extend(std::iter::repeat_n('\\', run));
            }
            in_arg = true;
            continue;
        }
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => current.push(c),
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                in_arg = true;
            }
            None if c.is_whitespace() => {
                if in_arg {
                    args.push(std::mem::take(&mut current));
                    in_arg = false;
                }
            }
            None => {
                current.push(c);
                in_arg = true;
            }
        }
        i += 1;
    }
    if let Some(q) = quote {
        return Err(format!("missing closing {q} in the program arguments"));
    }
    if in_arg {
        args.push(current);
    }
    Ok(args)
}

/// The inverse of [`split_program_args`]: the arguments as one line, quoting
/// those that contain whitespace or quotes (or are empty), for showing a
/// saved argument list in an editable text field.
pub fn join_program_args(args: &[String]) -> String {
    let quoted = |a: &String| {
        if !a.is_empty() && !a.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'') {
            return a.clone();
        }
        let mut out = String::from('"');
        let mut backslashes = 0;
        for c in a.chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    out.extend(std::iter::repeat_n('\\', 2 * backslashes + 1));
                    out.push('"');
                    backslashes = 0;
                }
                _ => {
                    out.extend(std::iter::repeat_n('\\', backslashes));
                    out.push(c);
                    backslashes = 0;
                }
            }
        }
        // Backslashes before the closing quote are doubled.
        out.extend(std::iter::repeat_n('\\', 2 * backslashes));
        out.push('"');
        out
    };
    args.iter().map(quoted).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The defaults documented in DESIGN.md (§4.7 and the MARS defaults).
    #[test]
    fn defaults() {
        let c = MachineConfig::default();
        assert!(!c.delay_slots && c.start_at_main && !c.self_modifying_code);
        assert_eq!(c.history_limit, 50_000);
        assert_eq!(c.trace_capacity, 512);
        assert!(c.file_io && c.echo_input);
        assert_eq!((c.random_seed, c.working_dir), (None, None));
        assert!(c.program_args.is_empty());
        assert_eq!(c.key_queue_cap, None, "the key queue is unbounded unless the setting is on");
    }

    fn split(line: &str) -> Vec<String> {
        split_program_args(line).unwrap()
    }

    #[test]
    fn program_arguments_split_like_a_shell() {
        assert_eq!(split(""), Vec::<String>::new());
        assert_eq!(split("   "), Vec::<String>::new());
        assert_eq!(split("one two\tthree"), ["one", "two", "three"]);
        assert_eq!(split("  a   b  "), ["a", "b"]);
        assert_eq!(split(r#""two words" 'single quoted' x"#), ["two words", "single quoted", "x"]);
        assert_eq!(split(r#"pre"fix suf"fix"#), ["prefix suffix"]);
        assert_eq!(split(r#""" '' x"#), ["", "", "x"], "empty quotes are empty arguments");
        assert_eq!(split(r#"it\'s "say \"hi\"" a\ b"#), ["it's", "say \"hi\"", r"a\", "b"]);
        assert_eq!(split(r#"'don"t' "it's""#), ["don\"t", "it's"]);
        assert_eq!(split(r"C:\data\in.txt \\server\share"), [r"C:\data\in.txt", r"\\server\share"]);
        assert_eq!(split(r#""C:\my dir\\" next"#), [r"C:\my dir\", "next"], "\\\\ before a quote is one backslash");
        assert_eq!(split(r#"a\\\"b"#), [r#"a\"b"#]);
        assert_eq!(split("wörld €"), ["wörld", "€"]);
        assert_eq!(split_program_args("\"open"), Err("missing closing \" in the program arguments".to_string()));
        assert!(split_program_args("'open").is_err());
    }

    #[test]
    fn joined_program_arguments_split_back() {
        let cases: Vec<Vec<String>> = vec![
            vec![],
            vec!["a".into(), "b".into()],
            vec!["two words".into(), "".into(), "tab\there".into()],
            vec!["say \"hi\"".into(), "it's".into(), "both ' and \"".into()],
            vec![r"C:\data\in.txt".into(), "wörld".into()],
            vec![r"C:\my dir\".into(), r"a\".into(), r#"x\"y z"#.into(), r"\\".into(), r#"\"#.into()],
        ];
        for args in cases {
            let line = join_program_args(&args);
            assert_eq!(split(&line), args, "{line}");
        }
        assert_eq!(join_program_args(&["a b".to_string(), "c".to_string()]), "\"a b\" c");
    }
}
