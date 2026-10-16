//! Text conversions used by the syscall services:
//!
//! * Java-compatible floating-point formatting ([`java_float_string`],
//!   [`java_double_string`]) so that `print_float`/`print_double` print exactly
//!   what MARS (which uses `Float.toString` / `Double.toString`) prints;
//! * guest byte strings → host text ([`bytes_to_text`]) and host text → guest
//!   bytes ([`utf8_prefix`]);
//! * lenient parsing of numbers typed by the user ([`parse_int`],
//!   [`parse_f32`], [`parse_f64`]).

/// Formats `x` exactly like Java's `Float.toString` (JDK 19 and later), which
/// is what MARS prints for syscalls 2 (`print_float`) and 57.
///
/// * `NaN`, `Infinity`, `-Infinity`; zero is `0.0` or `-0.0`.
/// * If `10⁻³ ≤ |x| < 10⁷`: plain decimal with at least one digit after the
///   point (`1.0`, `0.1`, `123.456`, `1234567.0`).
/// * Otherwise "computerized scientific notation" `d.dddE±n` (`1.0E7`,
///   `1.0E-4`, `-3.4028235E38`).
///
/// The digits are the shortest decimal that reads back as exactly `x`. As in
/// Java, when that shortest decimal has a single digit, the closest
/// two-digit decimal that still reads back as `x` is used instead — which is
/// why the smallest subnormal prints as `1.4E-45` rather than `1.0E-45`.
pub fn java_float_string(x: f32) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let a = x.abs();
    if a == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let (digits, exp) = shortest_digits(&format!("{a:e}"), || format!("{a:.1e}"), |s| s.parse::<f32>().ok() == Some(a));
    layout(x.is_sign_negative(), &digits, exp)
}

/// Formats `x` exactly like Java's `Double.toString` (JDK 19 and later), which
/// is what MARS prints for syscalls 3 (`print_double`) and 58.
///
/// Same rules as [`java_float_string`] with double precision, e.g.
/// `0.1 + 0.2` prints as `0.30000000000000004` and the smallest subnormal as
/// `4.9E-324`.
pub fn java_double_string(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let a = x.abs();
    if a == 0.0 {
        return if x.is_sign_negative() { "-0.0" } else { "0.0" }.into();
    }
    let (digits, exp) = shortest_digits(&format!("{a:e}"), || format!("{a:.1e}"), |s| s.parse::<f64>().ok() == Some(a));
    layout(x.is_sign_negative(), &digits, exp)
}

/// Splits Rust's `{:e}` output (`"1.2345e-7"`) into its significant digits
/// (`"12345"`, no trailing zeros) and decimal exponent (`-7`), so that the
/// value is `d₀.d₁d₂… × 10^exp`.
fn split_scientific(s: &str) -> (String, i32) {
    let (mantissa, exp) = s.split_once('e').unwrap_or((s, "0"));
    let mut digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    (digits, exp.parse().unwrap_or(0))
}

/// Shortest round-trip digits, widened to the closest round-tripping two-digit
/// decimal when the shortest has only one digit (Java's rule).
fn shortest_digits(
    shortest: &str,
    two_digits: impl FnOnce() -> String,
    round_trips: impl FnOnce(&str) -> bool,
) -> (String, i32) {
    let (digits, exp) = split_scientific(shortest);
    if digits.len() == 1 {
        // `{:.1e}` is the exact value correctly rounded to two digits. It is
        // only a different (and better) choice for values with very few bits
        // of precision (deep subnormals); for everything else it is `d.0`.
        let candidate = two_digits();
        if round_trips(&candidate) {
            return split_scientific(&candidate);
        }
    }
    (digits, exp)
}

/// Lays out significant digits in Java's `toString` style.
fn layout(negative: bool, digits: &str, exp: i32) -> String {
    let mut s = String::with_capacity(digits.len() + 8);
    if negative {
        s.push('-');
    }
    // Like Java, decide on the decimal exponent of the chosen digits:
    // -3..=6 is exactly 10⁻³ ≤ |x| < 10⁷.
    if (-3..7).contains(&exp) {
        if exp >= 0 {
            let int_len = exp as usize + 1;
            if digits.len() <= int_len {
                s.push_str(digits);
                s.extend(std::iter::repeat_n('0', int_len - digits.len()));
                s.push_str(".0");
            } else {
                s.push_str(&digits[..int_len]);
                s.push('.');
                s.push_str(&digits[int_len..]);
            }
        } else {
            s.push_str("0.");
            s.extend(std::iter::repeat_n('0', (-exp - 1) as usize));
            s.push_str(digits);
        }
    } else {
        s.push_str(&digits[..1]);
        s.push('.');
        s.push_str(if digits.len() > 1 { &digits[1..] } else { "0" });
        s.push('E');
        s.push_str(&exp.to_string());
    }
    s
}

/// Converts bytes from simulated memory to display text.
///
/// Valid UTF-8 sequences (what the assembler produces for non-ASCII string
/// literals) are decoded as UTF-8; any other byte is taken as a Latin-1
/// character, which is how MARS (Java `(char) byte`) shows it.
pub fn bytes_to_text(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    let mut rest = bytes;
    while !rest.is_empty() {
        match std::str::from_utf8(rest) {
            Ok(s) => {
                out.push_str(s);
                break;
            }
            Err(e) => {
                let (valid, after) = rest.split_at(e.valid_up_to());
                // `valid_up_to` guarantees this prefix is valid UTF-8.
                out.push_str(std::str::from_utf8(valid).unwrap_or_default());
                let bad = e.error_len().unwrap_or(after.len()).max(1);
                out.extend(after[..bad].iter().map(|&b| char::from(b)));
                rest = &after[bad..];
            }
        }
    }
    out
}

/// The UTF-8 bytes of the longest prefix of `s` made of whole characters that
/// fits in `max` bytes.
pub fn utf8_prefix(s: &str, max: usize) -> &[u8] {
    if s.len() <= max {
        return s.as_bytes();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s.as_bytes()[..end]
}

/// Parses an integer typed by the user: surrounding whitespace is ignored; a
/// decimal number with optional sign (`42`, `-7`, `+3`, range of a 32-bit
/// signed integer) or a hexadecimal number with `0x` prefix (`0x1F`, up to
/// `0xFFFFFFFF`, which is read as the 32-bit pattern, i.e. -1).
pub fn parse_int(text: &str) -> Option<i32> {
    let t = text.trim();
    let (negative, body) = match t.as_bytes().first()? {
        b'-' => (true, &t[1..]),
        b'+' => (false, &t[1..]),
        _ => (false, t),
    };
    let hex = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X"));
    let value = match hex {
        Some(h) => {
            if h.is_empty() || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let v = u32::from_str_radix(h, 16).ok()? as i32;
            if negative { v.wrapping_neg() } else { v }
        }
        None => {
            if body.is_empty() || !body.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let v: i64 = body.parse().ok()?;
            i32::try_from(if negative { -v } else { v }).ok()?
        }
    };
    Some(value)
}

/// Strips Java's optional float/double type suffix (`1.5f`, `2d`) when what
/// remains is still a number (so `inf` keeps its `f`).
fn strip_java_suffix(t: &str) -> &str {
    match t.strip_suffix(['f', 'F', 'd', 'D']) {
        Some(rest) if rest.ends_with(|c: char| c.is_ascii_digit() || c == '.') => rest,
        _ => t,
    }
}

/// Parses a single-precision number typed by the user (`3.14`, `-2.5e3`, `7`,
/// `.5`, `NaN`, `Infinity`, `1.5f`), ignoring surrounding whitespace.
/// Rounds correctly to the nearest `f32` (not via `f64`).
pub fn parse_f32(text: &str) -> Option<f32> {
    let t = strip_java_suffix(text.trim());
    if t.is_empty() {
        return None;
    }
    t.parse::<f32>().ok()
}

/// Parses a double-precision number typed by the user; see [`parse_f32`].
pub fn parse_f64(text: &str) -> Option<f64> {
    let t = strip_java_suffix(text.trim());
    if t.is_empty() {
        return None;
    }
    t.parse::<f64>().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn java_float_table() {
        let cases: &[(f32, &str)] = &[
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (-1.0, "-1.0"),
            (0.1, "0.1"),
            (0.5, "0.5"),
            (100.0, "100.0"),
            (123.456, "123.456"),
            (1234567.0, "1234567.0"),
            (9999999.0, "9999999.0"),
            (1.2345678E7, "1.2345678E7"),
            (1.0E7, "1.0E7"),
            (1.0E-4, "1.0E-4"),
            (1.234E-5, "1.234E-5"),
            (0.001, "0.001"),
            (0.0123, "0.0123"),
            (3.4028235E38, "3.4028235E38"),
            (-3.4028235E38, "-3.4028235E38"),
            (1.4E-45, "1.4E-45"),
            (f32::from_bits(3), "4.2E-45"),
            // Shortest digits (JDK 19+); older JDKs printed the longer 1.17549435E-38.
            (f32::MIN_POSITIVE, "1.1754944E-38"),
            (f32::NAN, "NaN"),
            (f32::INFINITY, "Infinity"),
            (f32::NEG_INFINITY, "-Infinity"),
            (2.5e-3, "0.0025"),
            (1.0 / 3.0, "0.33333334"),
            (2.5E10, "2.5E10"),
            (1.0E10, "1.0E10"),
            (16777216.0, "1.6777216E7"),
        ];
        for &(x, want) in cases {
            assert_eq!(java_float_string(x), want, "formatting {x:?}");
        }
    }

    #[test]
    fn java_double_table() {
        let cases: &[(f64, &str)] = &[
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (0.1, "0.1"),
            (0.1 + 0.2, "0.30000000000000004"),
            (100.0, "100.0"),
            (1234567.0, "1234567.0"),
            (1.2345678E7, "1.2345678E7"),
            (1.0E7, "1.0E7"),
            (1.0E-4, "1.0E-4"),
            (0.001, "0.001"),
            (1.0 / 3.0, "0.3333333333333333"),
            (2.0 / 3.0, "0.6666666666666666"),
            (3.4028234663852886E38, "3.4028234663852886E38"),
            (f64::MAX, "1.7976931348623157E308"),
            (f64::MIN_POSITIVE, "2.2250738585072014E-308"),
            (5e-324, "4.9E-324"),
            (1.0E23, "1.0E23"),
            (2.0E23, "2.0E23"),
            (-123.0e-20, "-1.23E-18"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "Infinity"),
            (f64::NEG_INFINITY, "-Infinity"),
            (std::f64::consts::PI, "3.141592653589793"),
        ];
        for &(x, want) in cases {
            assert_eq!(java_double_string(x), want, "formatting {x:?}");
        }
    }

    #[test]
    fn java_strings_round_trip() {
        // Every output must read back as exactly the same value.
        let mut bits: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..20_000 {
            bits ^= bits << 13;
            bits ^= bits >> 7;
            bits ^= bits << 17;
            let d = f64::from_bits(bits);
            let f = f32::from_bits(bits as u32);
            if d.is_finite() {
                assert_eq!(java_double_string(d).parse::<f64>().unwrap(), d, "{d:e}");
            }
            if f.is_finite() {
                assert_eq!(java_float_string(f).parse::<f32>().unwrap(), f, "{f:e}");
            }
        }
    }

    #[test]
    fn text_from_bytes() {
        assert_eq!(bytes_to_text(b"Hello\n"), "Hello\n");
        assert_eq!(bytes_to_text("héllo".as_bytes()), "héllo");
        // Lone non-UTF-8 bytes are Latin-1, like MARS.
        assert_eq!(bytes_to_text(&[b'a', 0xE9, b'b']), "aéb");
        assert_eq!(bytes_to_text(&[0xFF]), "ÿ");
        // Truncated multi-byte sequence at the end.
        assert_eq!(bytes_to_text(&[b'x', 0xC3]), "xÃ");
        assert_eq!(bytes_to_text(&[]), "");
    }

    #[test]
    fn utf8_prefixes() {
        assert_eq!(utf8_prefix("hello", 10), b"hello");
        assert_eq!(utf8_prefix("hello", 3), b"hel");
        assert_eq!(utf8_prefix("héllo", 2), b"h");
        assert_eq!(utf8_prefix("héllo", 3), "hé".as_bytes());
        assert_eq!(utf8_prefix("abc", 0), b"");
    }

    #[test]
    fn integers() {
        assert_eq!(parse_int("42"), Some(42));
        assert_eq!(parse_int("  -7 \n"), Some(-7));
        assert_eq!(parse_int("+3"), Some(3));
        assert_eq!(parse_int("0x1F"), Some(31));
        assert_eq!(parse_int("0XfF"), Some(255));
        assert_eq!(parse_int("0xffffffff"), Some(-1));
        assert_eq!(parse_int("-0x10"), Some(-16));
        assert_eq!(parse_int("2147483647"), Some(i32::MAX));
        assert_eq!(parse_int("-2147483648"), Some(i32::MIN));
        assert_eq!(parse_int("2147483648"), None);
        assert_eq!(parse_int("0x100000000"), None);
        assert_eq!(parse_int(""), None);
        assert_eq!(parse_int("   "), None);
        assert_eq!(parse_int("abc"), None);
        assert_eq!(parse_int("12abc"), None);
        assert_eq!(parse_int("--5"), None);
        assert_eq!(parse_int("+-5"), None);
        assert_eq!(parse_int("0x"), None);
        assert_eq!(parse_int("1.5"), None);
        assert_eq!(parse_int("1 2"), None);
    }

    #[test]
    fn floats() {
        assert_eq!(parse_f32("3.75"), Some(3.75));
        assert_eq!(parse_f32(" -2.5e3 "), Some(-2500.0));
        assert_eq!(parse_f32("7"), Some(7.0));
        assert_eq!(parse_f32(".5"), Some(0.5));
        assert_eq!(parse_f32("1.5f"), Some(1.5));
        assert_eq!(parse_f32("Infinity"), Some(f32::INFINITY));
        assert_eq!(parse_f32("-Infinity"), Some(f32::NEG_INFINITY));
        assert_eq!(parse_f32("inf"), Some(f32::INFINITY));
        assert!(parse_f32("NaN").unwrap().is_nan());
        assert_eq!(parse_f32("abc"), None);
        assert_eq!(parse_f32(""), None);
        assert_eq!(parse_f32("1,5"), None);
        // Correct single rounding (not via f64).
        assert_eq!(parse_f32("16777217"), Some(16777216.0));
        assert_eq!(parse_f64("0.1"), Some(0.1));
        assert_eq!(parse_f64("2d"), Some(2.0));
        assert_eq!(parse_f64("1e308"), Some(1e308));
        assert_eq!(parse_f64("x1"), None);
    }
}
