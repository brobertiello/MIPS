//! Value formatting, parsing and explanations shared by the Registers and
//! Memory panels.
//!
//! Everything here is pure (no egui) so it can be unit-tested: the text shown
//! in every-format tooltips, the text pre-filled into an edit box, parsing of
//! what the user typed (with friendly error messages), and a breakdown of
//! IEEE-754 bit patterns for teaching.

use crate::format::{self, NumFormat};

/// Hint shown when an edit cannot be understood.
pub const INPUT_HINT: &str =
    "Use decimal (42, -7), hex (0x2a), binary (0b101010), characters ('A' or 'abcd') or a float (1.5).";

/// The value written in every supported format, for tooltips:
/// `(label, text)` pairs in a fixed order.
pub fn value_details(v: u32) -> Vec<(&'static str, String)> {
    vec![
        ("Hex", format::hex32(v)),
        ("Signed", (v as i32).to_string()),
        ("Unsigned", v.to_string()),
        ("Binary", format::bin32(v)),
        ("ASCII", format!("'{}'", format::ascii4(v))),
        ("Float", format::float_text(f32::from_bits(v))),
    ]
}

/// The four bytes of `v` as stored in (little-endian) memory, lowest address
/// first, e.g. `2a 00 00 00`.
pub fn le_bytes_text(v: u32) -> String {
    let b = v.to_le_bytes();
    format!("{:02x} {:02x} {:02x} {:02x}", b[0], b[1], b[2], b[3])
}

/// Whether a byte can be shown inside a quoted character literal without escaping.
fn plain_char(b: u8) -> bool {
    (0x20..0x7f).contains(&b) && b != b'\'' && b != b'\\'
}

/// Text to pre-fill an edit box with, so that pressing Enter without changes
/// writes back exactly the same value. Formats that do not round-trip
/// through the parser (binary digit groups, unprintable characters, NaN, ...)
/// fall back to hexadecimal.
pub fn edit_text(v: u32, fmt: NumFormat) -> String {
    match fmt {
        NumFormat::Hex => format::hex32(v),
        NumFormat::Signed => (v as i32).to_string(),
        NumFormat::Unsigned => v.to_string(),
        NumFormat::Binary => format!("0b{v:032b}"),
        NumFormat::Ascii => {
            let bytes = v.to_le_bytes();
            if bytes.iter().all(|&b| plain_char(b)) {
                format!("'{}'", bytes.iter().map(|&b| b as char).collect::<String>())
            } else {
                format::hex32(v)
            }
        }
        NumFormat::Float => {
            let f = f32::from_bits(v);
            if f.is_finite() { format::float_text(f) } else { format::hex32(v) }
        }
    }
}

/// Text to pre-fill when editing a single byte (round-trips through
/// [`parse_byte_input`]).
pub fn byte_edit_text(b: u8, fmt: NumFormat) -> String {
    match fmt {
        NumFormat::Hex | NumFormat::Float => format!("0x{b:02x}"),
        NumFormat::Signed => (b as i8).to_string(),
        NumFormat::Unsigned => b.to_string(),
        NumFormat::Binary => format!("0b{b:08b}"),
        NumFormat::Ascii if plain_char(b) => format!("'{}'", b as char),
        NumFormat::Ascii => format!("0x{b:02x}"),
    }
}

/// Decode the inside of a quoted character literal (`abcd`, `\n`, `a\0`)
/// into bytes. Returns `None` for unknown escapes or non-ASCII characters.
fn char_literal_bytes(inner: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        let b = if c == '\\' {
            match chars.next()? {
                'n' => b'\n',
                't' => b'\t',
                'r' => b'\r',
                '0' => 0,
                '\\' => b'\\',
                '\'' => b'\'',
                '"' => b'"',
                _ => return None,
            }
        } else if c.is_ascii() {
            c as u8
        } else {
            return None;
        };
        out.push(b);
    }
    Some(out)
}

/// Parse a hexadecimal or binary literal with an optional `0x`/`0b` prefix
/// already removed; spaces and underscores between digits are allowed.
fn parse_radix(digits: &str, radix: u32) -> Option<u64> {
    let cleaned: String = digits.chars().filter(|c| !c.is_whitespace() && *c != '_').collect();
    if cleaned.is_empty() {
        return None;
    }
    u64::from_str_radix(&cleaned, radix).ok()
}

/// Parse what the user typed into a 32-bit value.
///
/// Accepts everything [`format::parse_value`] does, plus: multi-character
/// literals `'abcd'` (lowest address first, as in memory), spaces between
/// hex/binary digits (`0b0000 0101`), bare hex containing letters (`2a`,
/// `ff00`), and, when the current format is `Float`, plain numbers are taken
/// as floats (`2` = `2.0`, `inf`, `nan`).
pub fn parse_input(s: &str, fmt: NumFormat) -> Result<u32, String> {
    let t = s.trim();
    if t.is_empty() {
        return Err(format!("Type a value. {INPUT_HINT}"));
    }
    // Character literals: 'A', '\n', 'abcd'.
    if t.len() >= 2 && t.starts_with('\'') && t.ends_with('\'') {
        let bytes = char_literal_bytes(&t[1..t.len() - 1])
            .ok_or_else(|| format!("'{t}' is not a valid character literal (escapes: \\n \\t \\r \\0 \\\\ \\')."))?;
        return match bytes.len() {
            0 => Err("An empty character literal has no value.".to_string()),
            1..=4 => {
                let mut word = [0u8; 4];
                word[..bytes.len()].copy_from_slice(&bytes);
                Ok(u32::from_le_bytes(word))
            }
            _ => Err("At most 4 characters fit in a 32-bit word.".to_string()),
        };
    }
    let lower = t.to_ascii_lowercase();
    let (neg, body) = match lower.strip_prefix('-') {
        Some(rest) => (true, rest.trim_start()),
        None => (false, lower.strip_prefix('+').unwrap_or(&lower)),
    };
    let radix_value = if let Some(h) = body.strip_prefix("0x") {
        Some(parse_radix(h, 16).ok_or_else(|| format!("'{t}' is not a valid hexadecimal number."))?)
    } else if let Some(b) = body.strip_prefix("0b") {
        Some(parse_radix(b, 2).ok_or_else(|| format!("'{t}' is not a valid binary number."))?)
    } else {
        None
    };
    if let Some(v) = radix_value {
        return if neg {
            if v <= 1 << 31 { Ok((v as i64).wrapping_neg() as u32) } else { Err(out_of_range(t)) }
        } else if v <= u32::MAX as u64 {
            Ok(v as u32)
        } else {
            Err(out_of_range(t))
        };
    }
    if fmt == NumFormat::Float {
        return t
            .parse::<f32>()
            .map(f32::to_bits)
            .map_err(|_| format!("'{t}' is not a number. Type a float such as 1.5, -0.25, 3e8, inf or nan."));
    }
    if let Ok(i) = t.parse::<i64>() {
        return if (i32::MIN as i64..=u32::MAX as i64).contains(&i) { Ok(i as u32) } else { Err(out_of_range(t)) };
    }
    if t.chars().all(|c| c.is_ascii_digit() || c == '-' || c == '+') && t.chars().any(|c| c.is_ascii_digit()) {
        // Too many digits for i64.
        return Err(out_of_range(t));
    }
    if let Some(v) = format::parse_value(t) {
        return Ok(v);
    }
    // Bare hex with at least one letter, e.g. `ff` or `2a` (cannot be decimal).
    if !neg && body.chars().all(|c| c.is_ascii_hexdigit()) && body.chars().any(|c| c.is_ascii_alphabetic()) {
        if let Some(v) = parse_radix(body, 16).filter(|&v| v <= u32::MAX as u64) {
            return Ok(v as u32);
        }
        return Err(out_of_range(t));
    }
    Err(format!("Could not understand '{t}'. {INPUT_HINT}"))
}

fn out_of_range(t: &str) -> String {
    format!("'{t}' does not fit in 32 bits (allowed: -2147483648 to 4294967295, or up to 0xffffffff).")
}

/// Parse a byte value (`-128..=255`, any notation accepted by [`parse_input`]).
pub fn parse_byte_input(s: &str, fmt: NumFormat) -> Result<u8, String> {
    // A byte can never be a float; read numbers as integers.
    let fmt = if fmt == NumFormat::Float { NumFormat::Hex } else { fmt };
    let v = parse_input(s, fmt)?;
    let signed = v as i32;
    if v <= 0xff {
        Ok(v as u8)
    } else if (-128..0).contains(&signed) {
        Ok(signed as i8 as u8)
    } else {
        Err(format!("'{}' does not fit in a byte (allowed: -128 to 255, or 0x00 to 0xff).", s.trim()))
    }
}

/// Parse a single-precision float typed into an FPU register's float column.
/// `0x`/`0b` input is taken as the raw IEEE-754 bits instead.
pub fn parse_f32_input(s: &str) -> Result<u32, String> {
    let t = s.trim().to_ascii_lowercase();
    if t.starts_with("0x") || t.starts_with("0b") || t.starts_with("-0x") || t.starts_with("-0b") {
        return parse_input(&t, NumFormat::Hex);
    }
    parse_input(&t, NumFormat::Float)
}

/// Parse a double typed into an FPU register pair's double column.
/// `0x` input (up to 16 hex digits) is taken as the raw 64-bit pattern.
pub fn parse_f64_input(s: &str) -> Result<u64, String> {
    let t = s.trim().to_ascii_lowercase();
    if t.is_empty() {
        return Err("Type a number such as 1.5, -2e-3, inf or nan.".to_string());
    }
    if let Some(h) = t.strip_prefix("0x") {
        return parse_radix(h, 16).ok_or_else(|| format!("'{}' is not a valid 64-bit hexadecimal pattern.", s.trim()));
    }
    t.parse::<f64>()
        .map(f64::to_bits)
        .map_err(|_| format!("'{}' is not a number. Type a double such as 1.5, -2e-3, inf or nan.", s.trim()))
}

/// Text to pre-fill when editing a double: its shortest round-trip decimal,
/// or the raw 64-bit pattern for NaN / infinity.
pub fn double_edit_text(bits: u64) -> String {
    let d = f64::from_bits(bits);
    if d.is_finite() { format::double_text(d) } else { format!("0x{bits:016x}") }
}

/// Text to pre-fill when editing a single-precision float column.
pub fn float_edit_text(bits: u32) -> String {
    edit_text(bits, NumFormat::Float)
}

/// Kind of value an IEEE-754 bit pattern encodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FloatKind {
    Zero,
    Subnormal,
    Normal,
    Infinity,
    NaN,
}

/// The three fields of an IEEE-754 number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FloatParts {
    /// 0 = positive, 1 = negative.
    pub sign: u32,
    /// Biased exponent field.
    pub exponent: u32,
    /// Fraction (mantissa without the hidden bit).
    pub fraction: u64,
    pub kind: FloatKind,
}

fn classify(exponent: u32, max_exp: u32, fraction: u64) -> FloatKind {
    match (exponent, fraction) {
        (0, 0) => FloatKind::Zero,
        (0, _) => FloatKind::Subnormal,
        (e, 0) if e == max_exp => FloatKind::Infinity,
        (e, _) if e == max_exp => FloatKind::NaN,
        _ => FloatKind::Normal,
    }
}

/// Split a single-precision bit pattern into sign / exponent / fraction.
pub fn f32_parts(bits: u32) -> FloatParts {
    let exponent = (bits >> 23) & 0xff;
    let fraction = (bits & 0x7f_ffff) as u64;
    FloatParts { sign: bits >> 31, exponent, fraction, kind: classify(exponent, 0xff, fraction) }
}

/// Split a double-precision bit pattern into sign / exponent / fraction.
pub fn f64_parts(bits: u64) -> FloatParts {
    let exponent = ((bits >> 52) & 0x7ff) as u32;
    let fraction = bits & 0x000f_ffff_ffff_ffff;
    FloatParts { sign: (bits >> 63) as u32, exponent, fraction, kind: classify(exponent, 0x7ff, fraction) }
}

/// One-line explanation of how the fields produce the value, e.g.
/// `+1.5 × 2^0 (sign 0, exponent 127 - 127 = 0, fraction 0x400000)`.
fn explain(p: FloatParts, bias: i32, frac_bits: u32, hex_digits: usize) -> String {
    let sign = if p.sign == 1 { "-" } else { "+" };
    let frac_hex = format!("0x{:0width$x}", p.fraction, width = hex_digits);
    let fields = format!("sign {}, exponent field {}, fraction {frac_hex}", p.sign, p.exponent);
    let scale = (1u64 << frac_bits) as f64;
    match p.kind {
        FloatKind::Zero => format!("{sign}0 - exponent and fraction are all zero ({fields})"),
        FloatKind::Infinity => format!("{sign}infinity - exponent all ones, fraction zero ({fields})"),
        FloatKind::NaN => format!("NaN (not a number) - exponent all ones, fraction non-zero ({fields})"),
        FloatKind::Normal => {
            let significand = 1.0 + p.fraction as f64 / scale;
            let e = p.exponent as i32 - bias;
            format!(
                "{sign}{} × 2^{e}  (sign {}, exponent {} - {bias} = {e}, fraction {frac_hex})",
                format::double_text(significand),
                p.sign,
                p.exponent
            )
        }
        FloatKind::Subnormal => {
            let significand = p.fraction as f64 / scale;
            let e = 1 - bias;
            format!(
                "{sign}{} × 2^{e}  (subnormal: exponent field 0, no hidden 1; sign {}, fraction {frac_hex})",
                format::double_text(significand),
                p.sign
            )
        }
    }
}

/// Explain a single-precision bit pattern for students.
pub fn explain_f32(bits: u32) -> String {
    explain(f32_parts(bits), 127, 23, 6)
}

/// Explain a double-precision bit pattern for students.
pub fn explain_f64(bits: u64) -> String {
    explain(f64_parts(bits), 1023, 52, 13)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_cover_all_formats() {
        let d = value_details(42);
        let labels: Vec<&str> = d.iter().map(|(l, _)| *l).collect();
        assert_eq!(labels, ["Hex", "Signed", "Unsigned", "Binary", "ASCII", "Float"]);
        assert_eq!(d[0].1, "0x0000002a");
        assert_eq!(d[1].1, "42");
        assert_eq!(value_details(u32::MAX)[1].1, "-1");
        assert_eq!(value_details(u32::MAX)[2].1, "4294967295");
        assert_eq!(value_details(0x6463_6261)[4].1, "'abcd'");
        assert_eq!(value_details(1.5f32.to_bits())[5].1, "1.5");
    }

    #[test]
    fn le_bytes() {
        assert_eq!(le_bytes_text(0x1122_3344), "44 33 22 11");
    }

    #[test]
    fn edit_text_round_trips_in_every_format() {
        let samples = [0u32, 1, 42, 0x7fff_ffff, 0x8000_0000, u32::MAX, 0x6463_6261, 1.5f32.to_bits(), 0x7fc0_0000];
        for &v in &samples {
            for fmt in NumFormat::ALL {
                let text = edit_text(v, fmt);
                assert_eq!(parse_input(&text, fmt), Ok(v), "value {v:#x} format {fmt:?} text {text:?}");
            }
        }
    }

    #[test]
    fn edit_text_falls_back_to_hex() {
        assert_eq!(edit_text(0x0000_0a41, NumFormat::Ascii), "0x00000a41");
        assert_eq!(edit_text(0x7f80_0000, NumFormat::Float), "0x7f800000");
        assert_eq!(edit_text(5, NumFormat::Binary), format!("0b{:032b}", 5));
    }

    #[test]
    fn parses_numbers() {
        use NumFormat::*;
        assert_eq!(parse_input("42", Hex), Ok(42));
        assert_eq!(parse_input("  -1 ", Hex), Ok(u32::MAX));
        assert_eq!(parse_input("0x2A", Signed), Ok(42));
        assert_eq!(parse_input("0xffff ffff", Hex), Ok(u32::MAX));
        assert_eq!(parse_input("0b0000 0101", Hex), Ok(5));
        assert_eq!(parse_input("0b1_0", Hex), Ok(2));
        assert_eq!(parse_input("-0x10", Hex), Ok(-16i32 as u32));
        assert_eq!(parse_input("4294967295", Unsigned), Ok(u32::MAX));
        assert_eq!(parse_input("-2147483648", Signed), Ok(0x8000_0000));
        assert_eq!(parse_input("ff", Hex), Ok(255));
        assert_eq!(parse_input("1.5", Hex), Ok(1.5f32.to_bits()));
        assert_eq!(parse_input("2", Float), Ok(2.0f32.to_bits()));
        assert_eq!(parse_input("inf", Float), Ok(f32::INFINITY.to_bits()));
        assert_eq!(parse_input("0x3fc00000", Float), Ok(1.5f32.to_bits()));
    }

    #[test]
    fn parses_characters() {
        use NumFormat::*;
        assert_eq!(parse_input("'A'", Hex), Ok(65));
        assert_eq!(parse_input("'\\n'", Hex), Ok(10));
        assert_eq!(parse_input("'abcd'", Ascii), Ok(0x6463_6261));
        assert_eq!(parse_input("'ab'", Ascii), Ok(0x6261));
        assert!(parse_input("'abcde'", Ascii).unwrap_err().contains("4 characters"));
        assert!(parse_input("''", Ascii).is_err());
        assert!(parse_input("'\\q'", Ascii).is_err());
    }

    #[test]
    fn rejects_bad_input_with_helpful_messages() {
        use NumFormat::*;
        assert!(parse_input("", Hex).unwrap_err().contains("Type a value"));
        assert!(parse_input("4294967296", Hex).unwrap_err().contains("does not fit"));
        assert!(parse_input("-2147483649", Hex).unwrap_err().contains("does not fit"));
        assert!(parse_input("99999999999999999999999", Hex).unwrap_err().contains("does not fit"));
        assert!(parse_input("0x1_0000_0000", Hex).unwrap_err().contains("does not fit"));
        assert!(parse_input("0xzz", Hex).unwrap_err().contains("hexadecimal"));
        assert!(parse_input("0b102", Hex).unwrap_err().contains("binary"));
        assert!(parse_input("hello", Hex).unwrap_err().contains("Could not understand"));
        assert!(parse_input("abc", Float).unwrap_err().contains("not a number"));
    }

    #[test]
    fn parses_bytes() {
        use NumFormat::*;
        assert_eq!(parse_byte_input("255", Hex), Ok(255));
        assert_eq!(parse_byte_input("-1", Signed), Ok(0xff));
        assert_eq!(parse_byte_input("-128", Signed), Ok(0x80));
        assert_eq!(parse_byte_input("'z'", Ascii), Ok(b'z'));
        assert_eq!(parse_byte_input("0x7f", Float), Ok(0x7f));
        assert!(parse_byte_input("256", Hex).unwrap_err().contains("byte"));
        assert!(parse_byte_input("-129", Hex).unwrap_err().contains("byte"));
        for b in 0..=255u8 {
            for fmt in NumFormat::ALL {
                assert_eq!(parse_byte_input(&byte_edit_text(b, fmt), fmt), Ok(b), "byte {b} format {fmt:?}");
            }
        }
    }

    #[test]
    fn parses_floats_and_doubles() {
        assert_eq!(parse_f32_input("1.5"), Ok(1.5f32.to_bits()));
        assert_eq!(parse_f32_input("3"), Ok(3.0f32.to_bits()));
        assert_eq!(parse_f32_input("0x3f800000"), Ok(1.0f32.to_bits()));
        assert!(parse_f32_input("x").is_err());
        assert_eq!(parse_f64_input("2.5"), Ok(2.5f64.to_bits()));
        assert_eq!(parse_f64_input("0x3ff0000000000000"), Ok(1.0f64.to_bits()));
        assert!(parse_f64_input("").is_err());
        assert!(parse_f64_input("0x1_0000_0000_0000_0000").is_err());
        assert_eq!(parse_f64_input(&double_edit_text(0.1f64.to_bits())), Ok(0.1f64.to_bits()));
        assert_eq!(parse_f64_input(&double_edit_text(f64::NAN.to_bits())), Ok(f64::NAN.to_bits()));
        assert_eq!(parse_f32_input(&float_edit_text(f32::NEG_INFINITY.to_bits())), Ok(f32::NEG_INFINITY.to_bits()));
    }

    #[test]
    fn float_breakdown() {
        let p = f32_parts(1.5f32.to_bits());
        assert_eq!((p.sign, p.exponent, p.fraction, p.kind), (0, 127, 0x40_0000, FloatKind::Normal));
        assert_eq!(f32_parts(0).kind, FloatKind::Zero);
        assert_eq!(f32_parts(1).kind, FloatKind::Subnormal);
        assert_eq!(f32_parts(f32::INFINITY.to_bits()).kind, FloatKind::Infinity);
        assert_eq!(f32_parts(f32::NAN.to_bits()).kind, FloatKind::NaN);
        assert_eq!(f32_parts((-2.0f32).to_bits()).sign, 1);
        assert_eq!(f64_parts(1.0f64.to_bits()).exponent, 1023);
        assert_eq!(f64_parts(f64::NEG_INFINITY.to_bits()).kind, FloatKind::Infinity);

        assert!(explain_f32(1.5f32.to_bits()).starts_with("+1.5 × 2^0"));
        assert!(explain_f32((-6.0f32).to_bits()).starts_with("-1.5 × 2^2"));
        assert!(explain_f32(0x8000_0000).starts_with("-0"));
        assert!(explain_f32(1).contains("subnormal"));
        assert!(explain_f32(f32::NAN.to_bits()).starts_with("NaN"));
        assert!(explain_f64(0.75f64.to_bits()).starts_with("+1.5 × 2^-1"));
    }
}
