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
/// The digits are those of the shortest decimal that reads back as exactly
/// `x` (but at least two, so the smallest subnormal prints as `1.4E-45`
/// rather than `1.0E-45`). Of the decimals of that length that read back as
/// `x`, Java picks the one closest to `x`, and when `x` lies exactly halfway
/// between two of them, the one whose last digit is even (`1234567.25f`
/// prints as `1234567.2`).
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
    let (digits, exp) =
        shortest_digits(&format!("{a:e}"), |p| format!("{a:.p$e}"), |s| s.parse::<f32>().ok() == Some(a));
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
    let (digits, exp) =
        shortest_digits(&format!("{a:e}"), |p| format!("{a:.p$e}"), |s| s.parse::<f64>().ok() == Some(a));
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

/// Java's choice of digits: as many as the shortest round-trip decimal has
/// (at least two), and of the decimals with that many digits that read back
/// as the value, the closest one, with ties broken towards an even last digit.
///
/// * `shortest` is Rust's shortest round-trip `{:e}` text. It has the right
///   length, but when the value lies exactly halfway between two decimals of
///   that length, Rust rounds the last digit up instead of to even.
/// * `nearest(p)` must return `{:.pe}`: the exact value correctly rounded to
///   `p + 1` significant digits, ties to even. That is the closest decimal of
///   that length, hence Java's choice whenever it reads back as the value. It
///   may not (just above a power of two the rounding interval is lopsided);
///   then the shortest result, the closest one that does, is kept.
fn shortest_digits(
    shortest: &str,
    nearest: impl FnOnce(usize) -> String,
    round_trips: impl FnOnce(&str) -> bool,
) -> (String, i32) {
    let (digits, exp) = split_scientific(shortest);
    let candidate = nearest(digits.len().max(2) - 1);
    if round_trips(&candidate) {
        return split_scientific(&candidate);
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

/// Parses Java's hexadecimal floating-point syntax, which `Float.parseFloat`
/// and `Double.parseDouble` (so MARS) accept: an optional sign, `0x` or `0X`,
/// hex digits with an optional point (at least one digit), and a required
/// binary exponent `p` or `P` with an optional sign and decimal digits, e.g.
/// `0x1.8p1` = 3.0 or `-0X.4P-2` = -0.0625.
///
/// Returns the IEEE bit pattern of the value rounded once, to nearest with
/// ties to even, to the format with `frac_bits` fraction bits and `exp_bits`
/// exponent bits (overflow gives infinity, underflow subnormals or zero), or
/// `None` when `t` is not in this syntax.
fn parse_hex_bits(t: &str, frac_bits: u32, exp_bits: u32) -> Option<u64> {
    let (negative, body) = match t.as_bytes().first()? {
        b'-' => (true, &t[1..]),
        b'+' => (false, &t[1..]),
        _ => (false, t),
    };
    let body = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X"))?;
    let (significand, exponent) = body.split_once(['p', 'P'])?;
    let (int_part, frac_part) = significand.split_once('.').unwrap_or((significand, ""));
    if int_part.is_empty() && frac_part.is_empty() {
        return None;
    }
    if !int_part.bytes().chain(frac_part.bytes()).all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let (exp_negative, exp_digits) = match exponent.as_bytes().first()? {
        b'-' => (true, &exponent[1..]),
        b'+' => (false, &exponent[1..]),
        _ => (false, exponent),
    };
    if exp_digits.is_empty() || !exp_digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    // Saturating: far beyond every format, yet nowhere near overflowing `i64`
    // with the per-digit adjustments below.
    let p = exp_digits.bytes().fold(0i64, |p, b| (p * 10 + i64::from(b - b'0')).min(1 << 40));
    let mut e = if exp_negative { -p } else { p };

    // The value is `m * 2^e`, plus a little more when `sticky`: the first 15
    // significant hex digits (60 bits) are kept exactly, later ones only
    // matter for rounding.
    let mut m: u64 = 0;
    let mut kept = 0;
    let mut sticky = false;
    for (i, b) in int_part.bytes().chain(frac_part.bytes()).enumerate() {
        let d = u64::from((b as char).to_digit(16)?);
        let in_fraction = i >= int_part.len();
        if m == 0 && d == 0 {
            // A leading zero.
            if in_fraction {
                e -= 4;
            }
        } else if kept < 15 {
            m = m << 4 | d;
            kept += 1;
            if in_fraction {
                e -= 4;
            }
        } else {
            sticky |= d != 0;
            if !in_fraction {
                e += 4;
            }
        }
    }

    let sign = u64::from(negative) << (frac_bits + exp_bits);
    if m == 0 {
        return Some(sign);
    }
    let prec = i64::from(frac_bits) + 1;
    let bias = (1i64 << (exp_bits - 1)) - 1;
    let min_normal_exp = 1 - bias;
    // Exponent of the leading bit, and the weight of the last significand bit
    // (fixed at the subnormal spacing below the normal range).
    let top = e + 63 - i64::from(m.leading_zeros());
    let mut q_exp = (top - (prec - 1)).max(min_normal_exp - (prec - 1));
    let shift = q_exp - e;
    let mut q = if shift <= 0 {
        // Fits exactly (and then nothing was dropped: `sticky` needs 57+ bits).
        m << -shift
    } else if shift >= 128 {
        // Less than half the smallest subnormal.
        0
    } else {
        let wide = u128::from(m);
        let q = (wide >> shift) as u64;
        let rest = wide & ((1u128 << shift) - 1);
        let half = 1u128 << (shift - 1);
        let round_up = rest > half || (rest == half && (sticky || q & 1 == 1));
        q + u64::from(round_up)
    };
    if q == 1 << prec {
        // Rounding carried into a new leading bit.
        q >>= 1;
        q_exp += 1;
    }
    let max_biased = (1i64 << exp_bits) - 1;
    if q < 1 << (prec - 1) {
        // Subnormal (exponent field 0).
        return Some(sign | q);
    }
    let biased = q_exp + (prec - 1) + bias;
    if biased >= max_biased {
        return Some(sign | (max_biased as u64) << frac_bits);
    }
    Some(sign | (biased as u64) << frac_bits | (q & ((1 << frac_bits) - 1)))
}

/// Parses a single-precision number typed by the user (`3.14`, `-2.5e3`, `7`,
/// `.5`, `NaN`, `Infinity`, `1.5f`, hexadecimal `0x1.8p1`), ignoring
/// surrounding whitespace. Rounds correctly to the nearest `f32` (not via
/// `f64`).
pub fn parse_f32(text: &str) -> Option<f32> {
    let t = strip_java_suffix(text.trim());
    if t.is_empty() {
        return None;
    }
    if let Some(bits) = parse_hex_bits(t, 23, 8) {
        return Some(f32::from_bits(bits as u32));
    }
    t.parse::<f32>().ok()
}

/// Parses a double-precision number typed by the user; see [`parse_f32`].
pub fn parse_f64(text: &str) -> Option<f64> {
    let t = strip_java_suffix(text.trim());
    if t.is_empty() {
        return None;
    }
    if let Some(bits) = parse_hex_bits(t, 52, 11) {
        return Some(f64::from_bits(bits));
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
            // Exactly halfway between two shortest decimals: the even digit wins.
            (1234567.25, "1234567.2"),
            (262144.125, "262144.12"),
            (1048576.25, "1048576.2"),
            (2097151.75, "2097151.8"),
            (2f32.powi(-12), "2.4414062E-4"),
        ];
        for &(x, want) in cases {
            assert_eq!(java_float_string(x), want, "formatting {x:?}");
        }
    }

    #[test]
    fn exact_ties_round_to_the_even_digit() {
        // From 2^20 to 2^21 floats are 1/8 apart, so n + 1/4 and n + 3/4 are
        // exactly halfway between two 8-digit decimals (n.2 / n.3, n.7 / n.8).
        for n in 1_048_576..1_050_576u32 {
            assert_eq!(java_float_string(n as f32 + 0.25), format!("{n}.2"));
            assert_eq!(java_float_string(n as f32 + 0.75), format!("{n}.8"));
            assert_eq!(java_float_string(n as f32 + 0.125), format!("{n}.1"), "not a tie");
        }
        // From 2^47 to 2^48 doubles are 1/32 apart: n + k/8 for odd k is a
        // tie between two 17-digit decimals.
        let base = 1u64 << 47;
        for n in base..base + 2_000 {
            for (frac, digits) in [(0.125, "12"), (0.375, "38"), (0.625, "62"), (0.875, "88")] {
                let s = format!("{n}{digits}");
                let want = format!("{}.{}E14", &s[..1], &s[1..]);
                assert_eq!(java_double_string(n as f64 + frac), want);
            }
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
            // Exact ties between two shortest decimals go to the even digit.
            (140737488355328.125, "1.4073748835532812E14"),
            (1234567890123456.25, "1.2345678901234562E15"),
            (2f64.powi(-25), "2.9802322387695312E-8"),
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

    #[test]
    fn hexadecimal_floats() {
        // Java's Float.parseFloat / Double.parseDouble syntax.
        assert_eq!(parse_f32("0x1.8p1"), Some(3.0));
        assert_eq!(parse_f32("-0X1P-2"), Some(-0.25));
        assert_eq!(parse_f32(" +0x.8p1 "), Some(1.0));
        assert_eq!(parse_f32("0x1.p3"), Some(8.0));
        assert_eq!(parse_f32("0x1.8p1f"), Some(3.0));
        assert_eq!(parse_f32("0x0.0p0").map(f32::to_bits), Some(0));
        assert_eq!(parse_f32("-0x0p0").map(f32::to_bits), Some(0x8000_0000));
        assert_eq!(parse_f32("0x00010.0p-4"), Some(1.0));
        assert_eq!(parse_f32("0x1p-149"), Some(f32::from_bits(1)));
        assert_eq!(parse_f32("0x1p-150"), Some(0.0), "a tie with zero rounds to even");
        assert_eq!(parse_f32("0x1.8p-149"), Some(f32::from_bits(2)), "a tie rounds to even");
        assert_eq!(parse_f32("0x1.fffffep127"), Some(f32::MAX));
        assert_eq!(parse_f32("0x1.ffffffp127"), Some(f32::INFINITY));
        assert_eq!(parse_f32("0x1p-126"), Some(f32::MIN_POSITIVE));
        assert_eq!(parse_f32("0x0.fffffffp-126"), Some(f32::MIN_POSITIVE), "rounds up into the normals");
        assert_eq!(parse_f32("0x1.000001p0"), Some(1.0), "a tie rounds to even");
        // 1 + 2^-24 + 2^-60: just above a tie, so it rounds up. Rounding to a
        // double first (1 + 2^-24, a tie) and then to a float would give 1.0.
        assert_eq!(parse_f32("0x1.000001000000001p0"), Some(f32::from_bits(0x3f80_0001)));
        assert_eq!(
            parse_f32("0x123456789abcdef0123456p-88"),
            Some(0x1234_5678_9abc_def0_1234_56u128 as f32 / 2f32.powi(88))
        );
        assert_eq!(parse_f64("0x1.8p1"), Some(3.0));
        assert_eq!(parse_f64("0x1.999999999999ap-4"), Some(0.1));
        assert_eq!(parse_f64("0x1.fffffffffffffp1023"), Some(f64::MAX));
        assert_eq!(parse_f64("0x1p1024"), Some(f64::INFINITY));
        assert_eq!(parse_f64("0x1p-1074"), Some(5e-324));
        assert_eq!(parse_f64("0x1p-1075"), Some(0.0));
        assert_eq!(parse_f64("0x1.0000000000001p-1075"), Some(5e-324), "just above a tie");
        assert_eq!(parse_f64("0x1p99999999999999999999"), Some(f64::INFINITY));
        assert_eq!(parse_f64("-0x1p-99999999999999999999").map(f64::to_bits), Some(1 << 63));
        assert_eq!(parse_f64("0x1.8p1d"), Some(3.0));
        // The binary exponent is required, and there must be a digit.
        for bad in ["0x1.8", "0x1f", "0x.p1", "0xp1", "0x1p", "0x1p+", "0x1.8p1.5", "0x1g p1", "0x1p1x", "--0x1p1"] {
            assert_eq!(parse_f32(bad), None, "{bad}");
            assert_eq!(parse_f64(bad), None, "{bad}");
        }
    }
}
