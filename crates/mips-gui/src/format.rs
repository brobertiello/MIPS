//! Number formatting and parsing shared by the panels.

use serde::{Deserialize, Serialize};

/// How to show a 32-bit value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum NumFormat {
    /// `0x0000002a`
    #[default]
    Hex,
    /// `42` / `-1`
    Signed,
    /// `4294967295`
    Unsigned,
    /// `0000 0000 ... 0010 1010`
    Binary,
    /// Four bytes as characters, lowest address first: `'*...'`
    Ascii,
    /// IEEE-754 single precision: `1.5`
    Float,
}

impl NumFormat {
    pub const ALL: [NumFormat; 6] =
        [NumFormat::Hex, NumFormat::Signed, NumFormat::Unsigned, NumFormat::Binary, NumFormat::Ascii, NumFormat::Float];

    pub fn label(self) -> &'static str {
        match self {
            NumFormat::Hex => "Hex",
            NumFormat::Signed => "Decimal",
            NumFormat::Unsigned => "Unsigned",
            NumFormat::Binary => "Binary",
            NumFormat::Ascii => "ASCII",
            NumFormat::Float => "Float",
        }
    }
}

/// `0x0000002a`
pub fn hex32(v: u32) -> String {
    format!("0x{v:08x}")
}

/// `0000 0000 0000 0000 0000 0000 0010 1010` (nibble-grouped).
pub fn bin32(v: u32) -> String {
    let s = format!("{v:032b}");
    let mut out = String::with_capacity(39);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push(' ');
        }
        out.push(ch);
    }
    out
}

/// Printable form of one byte: the character itself, or `.` for control/non-ASCII.
pub fn printable(b: u8) -> char {
    if (0x20..0x7f).contains(&b) { b as char } else { '.' }
}

/// Four bytes of a little-endian word as characters, lowest address first.
pub fn ascii4(v: u32) -> String {
    v.to_le_bytes().iter().map(|&b| printable(b)).collect()
}

/// Shortest round-trip float text, always with a decimal point or exponent.
pub fn float_text(f: f32) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else {
        format!("{f:?}")
    }
}

/// Same as [`float_text`] for doubles.
pub fn double_text(f: f64) -> String {
    if f.is_nan() {
        "NaN".into()
    } else if f.is_infinite() {
        if f > 0.0 { "Infinity".into() } else { "-Infinity".into() }
    } else {
        format!("{f:?}")
    }
}

/// Format a word in the requested style.
pub fn fmt_word(v: u32, f: NumFormat) -> String {
    match f {
        NumFormat::Hex => hex32(v),
        NumFormat::Signed => (v as i32).to_string(),
        NumFormat::Unsigned => v.to_string(),
        NumFormat::Binary => bin32(v),
        NumFormat::Ascii => format!("'{}'", ascii4(v)),
        NumFormat::Float => float_text(f32::from_bits(v)),
    }
}

/// Parse a user-typed value: `42`, `-7`, `0x1f`, `0b1010`, `'A'`, or (if it
/// contains `.`/`e`) a float stored as its IEEE-754 bits.
pub fn parse_value(s: &str) -> Option<u32> {
    let t = s.trim().replace('_', "");
    if t.is_empty() {
        return None;
    }
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u32::from_str_radix(h, 16).ok();
    }
    if let Some(b) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        return u32::from_str_radix(b, 2).ok();
    }
    if t.len() >= 3 && t.starts_with('\'') && t.ends_with('\'') {
        let inner: Vec<char> = t[1..t.len() - 1].chars().collect();
        return match inner.as_slice() {
            [c] => Some(*c as u32),
            ['\\', 'n'] => Some(10),
            ['\\', 't'] => Some(9),
            ['\\', '0'] => Some(0),
            ['\\', '\\'] => Some(92),
            _ => None,
        };
    }
    if let Ok(i) = t.parse::<i64>() {
        if (i32::MIN as i64..=u32::MAX as i64).contains(&i) {
            return Some(i as u32);
        }
        return None;
    }
    if t.contains(['.', 'e', 'E']) {
        return t.parse::<f32>().ok().map(f32::to_bits);
    }
    None
}

/// Parse an address. Bare digits are hexadecimal (`10010000` = `0x10010000`);
/// otherwise any form accepted by [`parse_value`].
pub fn parse_address(s: &str) -> Option<u32> {
    let t = s.trim();
    if !t.is_empty() && t.chars().all(|c| c.is_ascii_hexdigit()) {
        return u32::from_str_radix(t, 16).ok();
    }
    parse_value(t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(hex32(42), "0x0000002a");
        assert_eq!(bin32(5), "0000 0000 0000 0000 0000 0000 0000 0101");
        assert_eq!(fmt_word(-1i32 as u32, NumFormat::Signed), "-1");
        assert_eq!(ascii4(0x0064_6c72), "rld.");
        assert_eq!(fmt_word(1.5f32.to_bits(), NumFormat::Float), "1.5");
        assert_eq!(parse_value("0x10"), Some(16));
        assert_eq!(parse_value("-1"), Some(u32::MAX));
        assert_eq!(parse_value("'A'"), Some(65));
        assert_eq!(parse_address("10010000"), Some(0x1001_0000));
    }
}
