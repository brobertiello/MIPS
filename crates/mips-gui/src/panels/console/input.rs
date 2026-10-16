//! What the console input line expects, and validation of typed values
//! before they are handed to a waiting `read_int` / `read_float` /
//! `read_double` syscall (so a typo shows a friendly inline message instead
//! of crashing the program with "invalid integer input").
//!
//! Whether a line is accepted is decided by the syscalls' own parsers
//! ([`syscalls::parse_int`], [`syscalls::parse_f32`], [`syscalls::parse_f64`]),
//! so the console accepts exactly what the program will; this module only
//! adds the explanation when a line is rejected.

use mips_core::IoRequest;
use mips_core::syscalls;

/// How the console input line behaves at the moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputMode {
    /// No read is pending: text typed now is buffered for later reads.
    TypeAhead,
    /// Syscall 5 is waiting for an integer line.
    Int,
    /// Syscall 6 is waiting for a float line.
    Float,
    /// Syscall 7 is waiting for a double line.
    Double,
    /// Syscall 8 is waiting for a line; at most `max_len - 1` characters are stored.
    Str { max_len: u32 },
    /// Syscall 12 is waiting for a single character (sent as soon as it is typed).
    Char,
    /// Syscall 14 on stdin is waiting for a line.
    File,
}

impl InputMode {
    /// The mode for the machine's pending request. `None` (nothing pending)
    /// and dialog requests (answered in a dialog window, not the console)
    /// both mean type-ahead.
    pub fn from_request(req: Option<&IoRequest>) -> InputMode {
        match req {
            Some(IoRequest::ReadInt) => InputMode::Int,
            Some(IoRequest::ReadFloat) => InputMode::Float,
            Some(IoRequest::ReadDouble) => InputMode::Double,
            Some(IoRequest::ReadString { max_len }) => InputMode::Str { max_len: *max_len },
            Some(IoRequest::ReadChar) => InputMode::Char,
            Some(IoRequest::ReadFile) => InputMode::File,
            _ => InputMode::TypeAhead,
        }
    }

    /// Whether the program is blocked waiting for this input.
    pub fn is_waiting(self) -> bool {
        self != InputMode::TypeAhead
    }
}

/// Check a line before submitting it in `mode`. `Err` holds a message for the
/// user explaining what is expected.
pub fn validate(mode: InputMode, text: &str) -> Result<(), String> {
    match mode {
        InputMode::Int => validate_int(text),
        InputMode::Float => validate_float(text, "a float", |t| syscalls::parse_f32(t).is_some()),
        InputMode::Double => validate_float(text, "a double", |t| syscalls::parse_f64(t).is_some()),
        InputMode::TypeAhead | InputMode::Str { .. } | InputMode::Char | InputMode::File => Ok(()),
    }
}

/// An integer exactly as `read_int` ([`syscalls::parse_int`]) accepts it:
/// optional sign and decimal digits in the 32-bit signed range, or `0x`
/// followed by up to 32 bits of hex digits.
pub fn validate_int(text: &str) -> Result<(), String> {
    if syscalls::parse_int(text).is_some() {
        return Ok(());
    }
    // Rejected: explain why.
    let t = text.trim();
    if t.is_empty() {
        return Err("Type an integer (for example 42, -7 or 0x1F), then press Enter.".into());
    }
    let unsigned = t.strip_prefix(['+', '-']).unwrap_or(t);
    if let Some(hex) = unsigned.strip_prefix("0x").or_else(|| unsigned.strip_prefix("0X")) {
        if !hex.is_empty() && hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(format!("\"{t}\" does not fit in 32 bits (the largest is 0xFFFFFFFF)."));
        }
        return Err(format!("\"{t}\" is not a valid hexadecimal number: use digits 0-9 and a-f after 0x."));
    }
    if !unsigned.is_empty() && unsigned.chars().all(|c| c.is_ascii_digit()) {
        return Err(format!("{t} is out of range: read_int accepts {} to {}.", i32::MIN, i32::MAX));
    }
    Err(format!("\"{t}\" is not an integer. Type a whole number such as 42, -7 or 0x1F."))
}

/// A floating-point number as the waiting syscall's parser (`accepts`) takes
/// it: decimal (`3.14`, `-2.5e-3`, `7`, `.5`), `Infinity` or `NaN`.
fn validate_float(text: &str, what: &str, accepts: impl Fn(&str) -> bool) -> Result<(), String> {
    if accepts(text) {
        return Ok(());
    }
    let t = text.trim();
    if t.is_empty() {
        Err(format!("Type {what} (for example 3.14, -2.5e-3 or 7), then press Enter."))
    } else {
        Err(format!("\"{t}\" is not a number. Type {what} such as 3.14, -2.5e-3 or 7."))
    }
}

/// A non-blocking hint when a `read_string` line is longer than what will be
/// stored (`max_len - 1` bytes including the newline, MARS semantics; the
/// syscall counts UTF-8 bytes, so an accented letter takes two or more).
pub fn string_length_hint(text: &str, max_len: u32) -> Option<String> {
    let room = max_len.saturating_sub(1) as usize;
    if room == 0 {
        return Some("The program's buffer has no room for text: only the terminating NUL is stored.".into());
    }
    let unit = if text.is_ascii() { "characters" } else { "bytes (an accented letter or symbol takes several)" };
    (text.len() > room)
        .then(|| format!("Only the first {room} {unit} fit in the program's buffer; the rest is dropped."))
}

/// Make control characters visible, for showing buffered input:
/// newline as `↵`, tab as `⇥` (both glyphs exist in the monospace font).
pub fn visible_input(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' => '↵',
            '\t' => '⇥',
            c if c.is_control() => '·',
            c => c,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_from_requests() {
        assert_eq!(InputMode::from_request(None), InputMode::TypeAhead);
        assert_eq!(InputMode::from_request(Some(&IoRequest::ReadInt)), InputMode::Int);
        assert_eq!(InputMode::from_request(Some(&IoRequest::ReadChar)), InputMode::Char);
        assert_eq!(InputMode::from_request(Some(&IoRequest::ReadString { max_len: 8 })), InputMode::Str { max_len: 8 });
        // Dialogs are answered elsewhere, so the console only buffers.
        let dialog = IoRequest::Confirm { message: "Sure?".into() };
        assert_eq!(InputMode::from_request(Some(&dialog)), InputMode::TypeAhead);
        assert!(!InputMode::TypeAhead.is_waiting());
        assert!(InputMode::Float.is_waiting());
    }

    /// Lines worth checking against both the console and the syscalls.
    const SAMPLES: &[&str] = &[
        "",
        " ",
        "42",
        "  -7 ",
        "+3",
        "0",
        "-0",
        "2147483647",
        "-2147483648",
        "2147483648",
        "-2147483649",
        "99999999999999999999999",
        "0x1F",
        "0XffffFFFF",
        "0x00000000ff",
        "-0x1F",
        "+0x10",
        "0x100000000",
        "0x",
        "0xg1",
        "abc",
        "4.5",
        "12a",
        "-",
        "--3",
        "1 2",
        "3.14",
        "-2.5e-3",
        "7",
        " 1e10 ",
        "1e40",
        "inf",
        "-Infinity",
        "NaN",
        ".5",
        "+2.",
        "1.5f",
        "2d",
        "1.2.3",
        "1,5",
        "0x10",
        "infinity",
        "e5",
        "1e",
    ];

    #[test]
    fn integers_are_accepted_exactly_as_read_int_does() {
        for text in SAMPLES {
            assert_eq!(
                validate(InputMode::Int, text).is_ok(),
                syscalls::parse_int(text).is_some(),
                "console and read_int disagree on {text:?}"
            );
        }
        for ok in ["42", "  -7 ", "+3", "2147483647", "-2147483648", "0x1F", "0XffffFFFF", "-0x1F"] {
            assert!(validate_int(ok).is_ok(), "{ok} should be accepted");
        }
        for bad in ["", "abc", "4.5", "12a", "-", "0x", "0xg1", "--3", "1 2"] {
            assert!(validate_int(bad).is_err(), "{bad} should be rejected");
        }
        assert!(validate_int("").unwrap_err().contains("Type an integer"));
        assert!(validate_int("2147483648").unwrap_err().contains("out of range"));
        assert!(validate_int("99999999999999999999999").unwrap_err().contains("out of range"));
        assert!(validate_int("0x100000000").unwrap_err().contains("32 bits"));
        assert!(validate_int("0xg1").unwrap_err().contains("hexadecimal"));
        assert!(validate_int("4.5").unwrap_err().contains("not an integer"));
    }

    #[test]
    fn floats_are_accepted_exactly_as_read_float_and_read_double_do() {
        for text in SAMPLES {
            assert_eq!(
                validate(InputMode::Float, text).is_ok(),
                syscalls::parse_f32(text).is_some(),
                "console and read_float disagree on {text:?}"
            );
            assert_eq!(
                validate(InputMode::Double, text).is_ok(),
                syscalls::parse_f64(text).is_some(),
                "console and read_double disagree on {text:?}"
            );
        }
        // Java-style suffixes, as MARS accepts them.
        assert!(validate(InputMode::Float, "1.5f").is_ok());
        assert!(validate(InputMode::Double, "2d").is_ok());
        for bad in ["", "abc", "1.2.3", "1,5", "0x10"] {
            assert!(validate(InputMode::Float, bad).is_err(), "{bad} should be rejected");
        }
        assert!(validate(InputMode::Float, " ").unwrap_err().contains("Type a float"));
        assert!(validate(InputMode::Double, "x").unwrap_err().contains("a double"));
    }

    #[test]
    fn other_modes_accept_anything() {
        assert!(validate(InputMode::Str { max_len: 4 }, "anything at all").is_ok());
        assert!(validate(InputMode::TypeAhead, "x").is_ok());
        assert!(validate(InputMode::File, "").is_ok());
    }

    #[test]
    fn string_hints() {
        assert_eq!(string_length_hint("abc", 10), None);
        assert_eq!(string_length_hint("abcdefghi", 10), None);
        assert!(string_length_hint("abcdefghij", 10).unwrap().contains("first 9 characters"));
        assert!(string_length_hint("", 1).unwrap().contains("no room"));
        // read_string stores bytes: "héllo" is 5 characters but 6 bytes.
        assert!(string_length_hint("héllo", 6).unwrap().contains("first 5 bytes"));
        assert_eq!(string_length_hint("héllo", 7), None);
    }

    #[test]
    fn visible_control_characters() {
        assert_eq!(visible_input("12\nab\t"), "12↵ab⇥");
    }
}
