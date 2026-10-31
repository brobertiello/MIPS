//! Number converter: type a value in any notation (decimal, hex, binary, a
//! character, a real number) and see it in every form a MIPS program can hold
//! it in — the 32-bit word as signed / unsigned / hex / binary / characters,
//! its IEEE-754 single-precision fields, and the double-precision encoding —
//! with bits that can be clicked to flip them. Independent of the loaded
//! program, so it works at any time.
//!
//! The parsing and the explanations are pure functions, unit-tested below;
//! the egui code only lays them out.

use crate::format::{bin32, double_text, float_text, hex32};
use crate::panels::registers::values::{FloatKind, FloatParts, f32_parts, f64_parts};
use crate::theme::Palette;
use crate::wb::chip::dropdown_chip;
use crate::wb::input::{Field as Field_, FieldState, text_field_h};
use crate::wb::menu::{self, MenuItem};
use crate::wb::text::{self, Weight};
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{self, Color32, FontId, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

/// How the typed text is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadAs {
    /// Decide from the notation: `0x`, `0b`, quotes, a decimal point ...
    Auto,
    Decimal,
    Hex,
    Binary,
    Char,
    /// A real number (stored as float / double).
    Real,
}

impl ReadAs {
    pub const ALL: [ReadAs; 6] =
        [ReadAs::Auto, ReadAs::Decimal, ReadAs::Hex, ReadAs::Binary, ReadAs::Char, ReadAs::Real];

    pub fn label(self) -> &'static str {
        match self {
            ReadAs::Auto => "Auto",
            ReadAs::Decimal => "Decimal integer",
            ReadAs::Hex => "Hexadecimal",
            ReadAs::Binary => "Binary",
            ReadAs::Char => "Characters",
            ReadAs::Real => "Real number",
        }
    }
}

/// A parsed value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// An integer or bit pattern that fits in a 32-bit word (decimal, hex,
    /// binary or characters).
    Word(u32),
    /// A real number (stored as the nearest float / double).
    Real(f64),
    /// A 64-bit pattern (more than 32 bits of hex or binary): a double's bits.
    Bits64(u64),
}

/// Strip `_` and spaces used to group digits.
fn digits_only(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace() && *c != '_').collect()
}

fn parse_radix(digits: &str, radix: u32, what: &str, original: &str) -> Result<Value, String> {
    let d = digits_only(digits);
    if d.is_empty() || !d.chars().all(|c| c.is_digit(radix)) {
        return Err(format!("\"{original}\" is not a {what} number."));
    }
    let significant = d.trim_start_matches('0');
    let bits_per_digit = if radix == 16 { 4 } else { 1 };
    let bits = significant.len() * bits_per_digit;
    if bits > 64 {
        return Err(format!("\"{original}\" has more than 64 bits."));
    }
    let v = u64::from_str_radix(if significant.is_empty() { "0" } else { significant }, radix)
        .map_err(|_| format!("\"{original}\" is not a {what} number."))?;
    // More digits than a word holds (counting leading zeros) means a 64-bit pattern.
    if d.len() * bits_per_digit > 32 || v > u64::from(u32::MAX) {
        Ok(Value::Bits64(v))
    } else {
        Ok(Value::Word(v as u32))
    }
}

/// A decimal integer in the 32-bit range (signed or unsigned).
fn parse_decimal(t: &str) -> Result<Value, String> {
    let d = digits_only(t);
    let n: i128 = d.parse().map_err(|_| format!("\"{t}\" is not a decimal integer."))?;
    if (i32::MIN as i128..=u32::MAX as i128).contains(&n) {
        Ok(Value::Word(n as i64 as u32))
    } else {
        Err(format!(
            "{t} does not fit in a 32-bit word (-2147483648 to 4294967295). \
             Type it as a real number (for example {t}.0) to see its floating-point encoding."
        ))
    }
}

/// Characters, as a program stores them: one byte each (Latin-1), the first
/// character at the lowest address. Quotes are optional; `\n`, `\t`, `\r`,
/// `\0`, `\\`, `\'` and `\"` escapes are understood.
fn parse_chars(t: &str) -> Result<Value, String> {
    let inner = t
        .strip_prefix('\'')
        .and_then(|s| s.strip_suffix('\''))
        .or_else(|| t.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
        .unwrap_or(t);
    let mut bytes = Vec::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        let c = if c == '\\' {
            match chars.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some('0') => '\0',
                Some(c @ ('\\' | '\'' | '"')) => c,
                Some(other) => return Err(format!("\\{other} is not an escape (use \\n \\t \\r \\0 \\\\ \\')")),
                None => '\\',
            }
        } else {
            c
        };
        let code = u32::from(c);
        if code > 0xff {
            return Err(format!(
                "'{c}' (U+{code:04X}) is not a single byte: MIPS programs (and MARS) store one byte per \
                 character, Latin-1 (codes 0 to 255)."
            ));
        }
        bytes.push(code as u8);
    }
    match bytes.len() {
        0 => Err("Type at least one character.".to_string()),
        1..=4 => {
            let mut w = [0u8; 4];
            w[..bytes.len()].copy_from_slice(&bytes);
            Ok(Value::Word(u32::from_le_bytes(w)))
        }
        _ => Err("At most 4 characters fit in a 32-bit word.".to_string()),
    }
}

/// A real number: decimal with a fraction or exponent, `inf`, `nan`.
fn parse_real(t: &str) -> Result<Value, String> {
    let lower = t.to_ascii_lowercase();
    let body = lower.trim_start_matches(['+', '-']);
    let special = matches!(body, "inf" | "infinity" | "nan");
    let numeric = !body.is_empty() && body.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | '+' | '-'));
    if !(special || numeric) {
        return Err(format!("\"{t}\" is not a number. Try 3.14, -0.5, 1e-3, inf or nan."));
    }
    t.parse::<f64>().map(Value::Real).map_err(|_| format!("\"{t}\" is not a number. Try 3.14, -0.5, 1e-3, inf or nan."))
}

/// Parse what the user typed.
pub fn parse(input: &str, read_as: ReadAs) -> Result<Value, String> {
    let t = input.trim();
    if t.is_empty() {
        return Err("Type a number: 42, -7, 0x2a, 0b101010, 'A', 3.14 or 1e-3.".to_string());
    }
    let lower = t.to_ascii_lowercase();
    let (neg, unsigned) = match lower.strip_prefix('-') {
        Some(rest) => (true, rest.trim_start().to_string()),
        None => (false, lower.strip_prefix('+').unwrap_or(&lower).to_string()),
    };
    let negate = |v: Value| -> Result<Value, String> {
        match v {
            Value::Word(w) if !neg => Ok(Value::Word(w)),
            Value::Word(w) if w <= 1 << 31 => Ok(Value::Word((w as i32).wrapping_neg() as u32)),
            Value::Word(_) => Err(format!("{t} does not fit in a 32-bit word.")),
            Value::Bits64(_) if neg => Err("A 64-bit pattern cannot be negative; type its bits.".to_string()),
            other => Ok(other),
        }
    };
    match read_as {
        ReadAs::Auto => {
            if t.starts_with('\'') || t.starts_with('"') {
                parse_chars(t)
            } else if let Some(h) = unsigned.strip_prefix("0x") {
                negate(parse_radix(h, 16, "hexadecimal", t)?)
            } else if let Some(b) = unsigned.strip_prefix("0b") {
                negate(parse_radix(b, 2, "binary", t)?)
            } else if unsigned.chars().all(|c| c.is_ascii_digit() || c == '_') {
                parse_decimal(t)
            } else if unsigned.chars().all(|c| c.is_ascii_hexdigit() || c == '_' || c == ' ')
                && unsigned.chars().any(|c| c.is_ascii_alphabetic())
                && unsigned.parse::<f64>().is_err()
            {
                // Bare hex with letters, e.g. `ff` or `2a`.
                negate(parse_radix(&unsigned, 16, "hexadecimal", t)?)
            } else {
                parse_real(t)
            }
        }
        ReadAs::Decimal => parse_decimal(t),
        ReadAs::Hex => negate(parse_radix(unsigned.strip_prefix("0x").unwrap_or(&unsigned), 16, "hexadecimal", t)?),
        ReadAs::Binary => negate(parse_radix(unsigned.strip_prefix("0b").unwrap_or(&unsigned), 2, "binary", t)?),
        ReadAs::Char => parse_chars(t),
        ReadAs::Real => parse_real(t),
    }
}

/// A byte as a character literal: `'A'`, `'\n'`, `'\0'`, or its hex code.
fn char_of(b: u8) -> String {
    match b {
        b'\n' => "'\\n'".into(),
        b'\t' => "'\\t'".into(),
        b'\r' => "'\\r'".into(),
        0 => "'\\0'".into(),
        b'\'' => "'\\''".into(),
        b'\\' => "'\\\\'".into(),
        0x20..=0x7e | 0xa0..=0xff => format!("'{}'", char::from(b)),
        _ => format!("0x{b:02x}"),
    }
}

/// Every reading of a 32-bit word: `(label, text, hint)`.
pub fn word_rows(w: u32) -> Vec<(&'static str, String, &'static str)> {
    let bytes = w.to_le_bytes();
    let chars: Vec<String> = bytes.iter().map(|&b| char_of(b)).collect();
    vec![
        ("Hexadecimal", hex32(w), "Each hex digit stands for 4 bits."),
        ("Binary", bin32(w), "All 32 bits, most significant first, in groups of four (one per hex digit)."),
        (
            "Signed",
            (w as i32).to_string(),
            "Two's complement: bit 31 counts as -2^31. This is how add, slt and lw see it.",
        ),
        ("Unsigned", w.to_string(), "All bits count positive. This is how addu's result, sltu and lbu see it."),
        (
            "Bytes in memory",
            format!("{:02x} {:02x} {:02x} {:02x}", bytes[0], bytes[1], bytes[2], bytes[3]),
            "As sw stores the word: lowest address first (MIPS in MARS is little-endian).",
        ),
        ("As characters", chars.join(" "), "The four bytes as characters, lowest address first (Latin-1)."),
        ("Same bits as a float", float_text(f32::from_bits(w)), "What lwc1 / mtc1 would put in an FP register."),
    ]
}

/// Smallest number of decimal places that shows `bits` exactly.
fn exact_places(p: FloatParts, bias: i32, frac_bits: i32) -> usize {
    match p.kind {
        FloatKind::Subnormal => (bias - 1 + frac_bits) as usize,
        FloatKind::Normal => (bias + frac_bits - p.exponent as i32).max(0) as usize,
        _ => 0,
    }
}

/// The exact decimal value of a float or double (every binary fraction has a
/// finite decimal expansion), without trailing zeros.
fn exact_text(value: f64, places: usize) -> String {
    if !value.is_finite() {
        return double_text(value);
    }
    let s = format!("{value:.places$}");
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

/// The exact value stored for a single-precision pattern.
pub fn exact_f32(bits: u32) -> String {
    exact_text(f64::from(f32::from_bits(bits)), exact_places(f32_parts(bits), 127, 23))
}

/// The exact value stored for a double-precision pattern.
pub fn exact_f64(bits: u64) -> String {
    exact_text(f64::from_bits(bits), exact_places(f64_parts(bits), 1023, 52))
}

/// `typed` (a decimal such as `0.1`, `-2.5e-3`, `7`) as a plain decimal
/// without exponent, leading or trailing zeros, for comparing with
/// [`exact_f32`] / [`exact_f64`]. `None` for anything else.
pub fn plain_decimal(typed: &str) -> Option<String> {
    let t = typed.trim();
    let (neg, t) = match t.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    let (mantissa, exp) = match t.find(['e', 'E']) {
        Some(i) => (&t[..i], t[i + 1..].parse::<i64>().ok()?),
        None => (t, 0),
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if int.is_empty() && frac.is_empty() || !int.chars().chain(frac.chars()).all(|c| c.is_ascii_digit()) {
        return None;
    }
    if exp.abs() > 2000 {
        return None;
    }
    let digits: String = format!("{int}{frac}");
    let point = int.len() as i64 + exp; // position of the decimal point in `digits`
    let (int_part, frac_part) = if point <= 0 {
        (String::from("0"), format!("{}{digits}", "0".repeat((-point) as usize)))
    } else if point as usize >= digits.len() {
        (format!("{digits}{}", "0".repeat(point as usize - digits.len())), String::new())
    } else {
        (digits[..point as usize].to_string(), digits[point as usize..].to_string())
    };
    let int_part = int_part.trim_start_matches('0');
    let int_part = if int_part.is_empty() { "0" } else { int_part };
    let frac_part = frac_part.trim_end_matches('0');
    let body = if frac_part.is_empty() { int_part.to_string() } else { format!("{int_part}.{frac_part}") };
    Some(if neg { format!("-{body}") } else { body })
}

/// Rows describing the IEEE-754 fields of a pattern: `(label, text)`.
fn ieee_rows(p: FloatParts, bias: i32, exp_bits: u32, frac_bits: u32, value: f64) -> Vec<(&'static str, String)> {
    let sign = if p.sign == 1 { "1: negative" } else { "0: positive" };
    let exp_field = format!("{:0w$b}", p.exponent, w = exp_bits as usize);
    let frac_hex = format!("0x{:0w$x}", p.fraction, w = frac_bits.div_ceil(4) as usize);
    let scale = (1u64 << frac_bits) as f64;
    let (exponent, significand, kind) = match p.kind {
        FloatKind::Normal => {
            let e = p.exponent as i32 - bias;
            (
                format!("{exp_field} = {} → {} - {bias} = {e}", p.exponent, p.exponent),
                format!(
                    "{frac_hex} → 1 + {frac_hex} / 2^{frac_bits} = {}",
                    double_text(1.0 + p.fraction as f64 / scale)
                ),
                "normal: the leading 1. is implied (not stored)".to_string(),
            )
        }
        FloatKind::Subnormal => (
            format!("{exp_field} = 0 → 1 - {bias} = {} (subnormal)", 1 - bias),
            format!("{frac_hex} → 0 + {frac_hex} / 2^{frac_bits} = {}", double_text(p.fraction as f64 / scale)),
            "subnormal: exponent field 0, no implied 1 (tiny numbers close to zero)".to_string(),
        ),
        FloatKind::Zero => {
            (format!("{exp_field} = 0"), frac_hex.clone(), "zero: exponent and fraction all zero".to_string())
        }
        FloatKind::Infinity => (
            format!("{exp_field} (all ones)"),
            frac_hex.clone(),
            "infinity: exponent all ones, fraction zero".to_string(),
        ),
        FloatKind::NaN => (
            format!("{exp_field} (all ones)"),
            frac_hex.clone(),
            "NaN (not a number): exponent all ones, fraction not zero".to_string(),
        ),
    };
    let formula = match p.kind {
        FloatKind::Normal => format!(
            "{}{} × 2^{} = {}",
            if p.sign == 1 { "-" } else { "+" },
            double_text(1.0 + p.fraction as f64 / scale),
            p.exponent as i32 - bias,
            double_text(value)
        ),
        FloatKind::Subnormal => format!(
            "{}{} × 2^{} = {}",
            if p.sign == 1 { "-" } else { "+" },
            double_text(p.fraction as f64 / scale),
            1 - bias,
            double_text(value)
        ),
        _ => double_text(value),
    };
    vec![
        ("Sign", sign.to_string()),
        ("Exponent", exponent),
        ("Fraction (mantissa)", significand),
        ("Kind", kind),
        ("Value", formula),
    ]
}

/// The fields of a single-precision pattern, for the table under its bits.
pub fn f32_rows(bits: u32) -> Vec<(&'static str, String)> {
    ieee_rows(f32_parts(bits), 127, 8, 23, f64::from(f32::from_bits(bits)))
}

/// The fields of a double-precision pattern.
pub fn f64_rows(bits: u64) -> Vec<(&'static str, String)> {
    ieee_rows(f64_parts(bits), 1023, 11, 52, f64::from_bits(bits))
}

/// How well a typed real number is stored: `None` when exactly, else the
/// exact stored value (shortened) for the note.
fn rounding_note(typed: &str, exact: &str) -> Option<String> {
    let plain = plain_decimal(typed)?;
    (plain != exact).then(|| shorten(exact, 60))
}

/// At most `max` characters of `s`, with `…` when cut.
fn shorten(s: &str, max: usize) -> String {
    match s.char_indices().nth(max) {
        Some((b, _)) => format!("{}…", &s[..b]),
        None => s.to_string(),
    }
}

/// One field of a bit strip: bits `hi..=lo`, a name, its colour (name and
/// border) and its fill.
struct Field {
    hi: u32,
    lo: u32,
    name: &'static str,
    color: Color32,
    fill: Color32,
}

/// The three IEEE-754 fields (RC §7.4): sign `label` on `hi_bg`, exponent
/// `accent` on `field`, fraction `ok` on `ok_bg`.
fn ieee_fields(p: &Palette, exp_hi: u32, frac_hi: u32) -> [Field; 3] {
    [
        Field { hi: exp_hi + 1, lo: exp_hi + 1, name: "sign", color: p.label, fill: p.hi_bg },
        Field { hi: exp_hi, lo: frac_hi + 1, name: "exponent", color: p.accent, fill: p.field },
        Field { hi: frac_hi, lo: 0, name: "fraction", color: p.ok, fill: p.ok_bg },
    ]
}

/// Lay out one run on one line.
fn one_line(ui: &egui::Ui, run: &str, format: TextFormat) -> text::GlyphText {
    text::layout_glyphs(ui.ctx(), &[(run, format)], TextWrapping::no_max_width())
}

/// A text format of a role at another board size.
fn sized(ui: &egui::Ui, role: TypeRole, weight: Weight, px: f32, color: Color32) -> TextFormat {
    let font = text::font_weighted(ui, role, weight);
    let size = font.size * px / text::spec(role).mock_px;
    text::format_with(FontId::new(size, font.family), role, color)
}

/// Draw `width` bits of `bits` (most significant first, 32 per line) as
/// cells of their field's colours under a legend of the field names (RC
/// §7.4: `1fr` × 32, gap 2, Mono 11). A hovered cell gets a 2 px `ink`
/// border and says which bit it is. Returns the bit the user clicked.
fn bit_strip(ui: &mut egui::Ui, id: &str, bits: u64, width: u32, fields: &[Field]) -> Option<u32> {
    let p = crate::theme::palette(ui);
    let s = metrics(ui).s;
    let gap = 2.0 * s;
    let per_line = width.min(32);
    let avail = ui.available_width();
    let bw = ((avail - gap * (per_line as f32 - 1.0)) / per_line as f32).max(6.0);
    let mono = sized(ui, TypeRole::MonoSmall, Weight::SemiBold, 11.0, p.ink);
    let cell_h = 18.0 * mono.font_id.size / 11.0;
    let legend_base = sized(ui, TypeRole::Micro, Weight::SemiBold, 10.0, p.ink);
    let legend_fmt = |color| TextFormat { color, ..legend_base.clone() };
    let legend_h = one_line(ui, "s", legend_fmt(p.ink)).size().y + 2.0 * s;
    let mut clicked = None;
    for line in 0..width / per_line {
        let top_bit = width - 1 - line * per_line;
        let (rect, _) = ui.allocate_exact_size(vec2(avail, legend_h + cell_h), Sense::hover());
        let painter = ui.painter_at(rect.expand(2.0));
        for k in 0..per_line {
            let bit = top_bit - k;
            let field = fields.iter().find(|f| bit <= f.hi && bit >= f.lo);
            let x = rect.left() + k as f32 * (bw + gap);
            let cell = Rect::from_min_size(pos2(x, rect.top() + legend_h), vec2(bw, cell_h));
            if let Some(f) = field
                && (bit == f.hi || k == 0)
            {
                // A one-bit field is too narrow for its name.
                let name = if f.hi == f.lo { &f.name[..1] } else { f.name };
                one_line(ui, name, legend_fmt(f.color)).paint(&painter, pos2(x, rect.top()), f.color);
            }
            let resp = ui.interact(cell, ui.id().with((id, bit)), Sense::click());
            let (fill, border) = field.map_or((p.panel, p.border), |f| (f.fill, f.color));
            // Phosphor's highlight fill is inverted: its text is the dark highlight ink.
            let ink = if fill == p.hi_bg && p.is_phosphor() { p.hi_ink } else { p.ink };
            painter.rect_filled(cell, 0.0, fill);
            if resp.hovered() {
                painter.rect_stroke(cell, 0.0, Stroke::new(2.0, p.ink), StrokeKind::Inside);
            } else {
                painter.rect_stroke(cell, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
            }
            let one = (bits >> bit) & 1 == 1;
            let laid = one_line(ui, if one { "1" } else { "0" }, TextFormat { color: ink, ..mono.clone() });
            laid.paint(&painter, cell.center() - laid.size() / 2.0, ink);
            let field_name = field.map_or("", |f| f.name);
            if resp.on_hover_text(format!("Bit {bit} ({field_name}). Click to flip it.")).clicked() {
                clicked = Some(bit);
            }
        }
    }
    clicked
}

/// A section title: Sans 700 12 with a muted 11 px tail (`· .float, lwc1, add.s · bias 127`).
fn section_title(ui: &mut egui::Ui, title: &str, tail: &str, color: Color32) {
    let p = crate::theme::palette(ui);
    let runs = [
        (title, sized(ui, TypeRole::Ui, Weight::Bold, 12.0, color)),
        (tail, sized(ui, TypeRole::Micro, Weight::Regular, 11.0, p.muted)),
    ];
    let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::wrap_at_width(ui.available_width().max(1.0)));
    let (r, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    laid.paint(ui.painter(), r.min, color);
}

/// State of the converter.
pub struct Converter {
    pub input: String,
    pub read_as: ReadAs,
}

impl Default for Converter {
    fn default() -> Self {
        Self { input: "0.1".to_string(), read_as: ReadAs::Auto }
    }
}

impl Converter {
    pub fn ui(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let s = metrics(ui).s;
        ui.spacing_mut().item_spacing.y = 4.0 * s;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;
            ui.label(
                text::rich(ui, TypeRole::Ui, "Value")
                    .font(text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold))
                    .color(pal.ink),
            );
            text_field_h(
                ui,
                Field_ {
                    text: &mut self.input,
                    id_salt: egui::Id::new("converter_input"),
                    width: Some(crate::wb::metrics::text_w(ui, 150.0, true)),
                    hint: "42, 0x2a, 'A', 0.1",
                    state: FieldState::Normal,
                    role: TypeRole::CodeHint,
                },
                24.0,
            )
            .on_hover_text(
                "Type a value in any form to see how a MIPS program stores it: 42, -7, 0x2a, 0b101010, 'A', \
                 3.14, 1e-3, inf, nan, or a 64-bit pattern such as 0x3fb999999999999a. Click a bit to flip it.",
            );
            ui.label(text::rich(ui, TypeRole::Ui, "read as").color(pal.ink));
            let current = self.read_as;
            let (chip, picked) = dropdown_chip(ui, "converter_read_as", current.label(), |ui| {
                let mut picked = None;
                for r in ReadAs::ALL {
                    if menu::item(ui, MenuItem::new(r.label()).check(r == current)).clicked() {
                        picked = Some(r);
                    }
                }
                if picked.is_some() {
                    ui.close();
                }
                picked
            });
            chip.on_hover_text(
                "Auto decides from the notation: 0x hex, 0b binary, quotes for characters, a point or e for real \
                 numbers.",
            );
            if let Some(Some(r)) = picked {
                self.read_as = r;
            }
            let hint_fmt = sized(ui, TypeRole::Micro, Weight::Regular, 11.0, pal.faint);
            let mut wrap = TextWrapping::truncate_at_width(ui.available_width().max(1.0));
            wrap.max_rows = 1;
            let hint = text::layout_glyphs(ui.ctx(), &[("Auto: a point or e → real number", hint_fmt)], wrap);
            let (r, resp) = ui.allocate_exact_size(hint.size(), Sense::hover());
            hint.paint(ui.painter(), r.min, pal.faint);
            if hint.galley.elided {
                resp.on_hover_text("Auto: a point or e → real number");
            }
        });
        let value = match parse(&self.input, self.read_as) {
            Ok(v) => v,
            Err(e) => {
                ui.label(text::rich(ui, TypeRole::Ui, e).color(pal.error));
                return;
            }
        };
        let mut new_input: Option<(String, ReadAs)> = None;
        match value {
            Value::Word(w) => {
                self.word_section(ui, pal, w, &mut new_input);
                ui.add_space(4.0 * s);
                if let Some(bits) = self.single_section(ui, pal, w, None) {
                    new_input = Some((format!("0x{bits:08x}"), ReadAs::Auto));
                }
                let d = f64::from(w as i32);
                let title = format!("The integer {} as an IEEE-754 double (what cvt.d.w makes of it)", w as i32);
                if let Some(bits) = self.double_section(ui, pal, &title, d.to_bits(), None) {
                    new_input = Some((format!("0x{bits:016x}"), ReadAs::Auto));
                }
            }
            Value::Real(x) => {
                let single = (x as f32).to_bits();
                if let Some(bits) = self.single_section(ui, pal, single, Some(&self.input.clone())) {
                    new_input = Some((format!("0x{bits:08x}"), ReadAs::Auto));
                }
                if let Some(bits) = self.double_section(
                    ui,
                    pal,
                    "IEEE-754 double precision (64 bits)",
                    x.to_bits(),
                    Some(&self.input.clone()),
                ) {
                    new_input = Some((format!("0x{bits:016x}"), ReadAs::Auto));
                }
                ui.add_space(4.0 * s);
                egui::CollapsingHeader::new(
                    text::rich(ui, TypeRole::CardTitle, "The float's 32 bits as an integer").color(pal.ink),
                )
                .id_salt("converter_float_word")
                .default_open(false)
                .show(ui, |ui| rows_grid(ui, &word_rows(single)));
            }
            Value::Bits64(bits) => {
                ui.label(
                    text::rich(
                        ui,
                        TypeRole::Caption,
                        format!(
                            "A 64-bit pattern: high word {} and low word {} (in memory the low word comes first; \
                             in $f0/$f1 the low word is in $f0).",
                            hex32((bits >> 32) as u32),
                            hex32(bits as u32)
                        ),
                    )
                    .color(pal.muted),
                );
                if let Some(b) = self.double_section(ui, pal, "IEEE-754 double precision (64 bits)", bits, None) {
                    new_input = Some((format!("0x{b:016x}"), ReadAs::Auto));
                }
            }
        }
        if let Some((text, read_as)) = new_input {
            self.input = text;
            self.read_as = read_as;
        }
    }

    fn word_section(&self, ui: &mut egui::Ui, pal: &Palette, w: u32, new_input: &mut Option<(String, ReadAs)>) {
        section_title(ui, "As a 32-bit word", " · a register or a .word", pal.ink);
        rows_grid(ui, &word_rows(w));
        let n = w as i32;
        if n != 0 {
            let as_float = (n as f32).to_bits();
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    text::rich(
                        ui,
                        TypeRole::Caption,
                        format!(
                            "Note: the number {n} converted to a float (cvt.s.w) has different bits: {}.",
                            hex32(as_float)
                        ),
                    )
                    .color(pal.muted),
                );
                if crate::wb::button::small_button(ui, &format!("Show {n}.0"), true)
                    .on_hover_text("Convert the real number instead.")
                    .clicked()
                {
                    *new_input = Some((format!("{n}.0"), ReadAs::Auto));
                }
            });
        }
    }

    /// The single-precision fields of `bits`. `typed` is the real number the
    /// user typed (to say whether it is stored exactly). Returns the new
    /// pattern when a bit was clicked.
    fn single_section(&self, ui: &mut egui::Ui, pal: &Palette, bits: u32, typed: Option<&str>) -> Option<u32> {
        let s = metrics(ui).s;
        ui.add_space(2.0 * s);
        section_title(ui, "IEEE-754 single precision (32 bits)", " · .float, lwc1, add.s · bias 127", pal.ink);
        let fields = ieee_fields(pal, 30, 22);
        let flipped = bit_strip(ui, "converter_f32", u64::from(bits), 32, &fields);
        ui.add_space(2.0 * s);
        rows_grid_plain(ui, &f32_rows(bits));
        let exact = exact_f32(bits);
        ui.label(
            text::rich(ui, TypeRole::MonoSmall, format!("Stored value, exactly: {}", shorten(&exact, 60)))
                .color(pal.ink),
        )
        .on_hover_text(exact.clone());
        if let Some(typed) = typed {
            match rounding_note(typed, &exact) {
                Some(stored) => {
                    let x: f64 = typed.trim().parse().unwrap_or(f64::NAN);
                    let err = (f64::from(f32::from_bits(bits)) - x).abs();
                    ui.label(
                        text::rich(
                            ui,
                            TypeRole::Caption,
                            format!(
                                "{} cannot be stored exactly as a float: the nearest float is {stored} \
                                 (off by about {err:.3e}). A float keeps about 7 significant digits.",
                                typed.trim()
                            ),
                        )
                        .color(pal.warn),
                    );
                }
                None if f32::from_bits(bits).is_finite() => {
                    ui.label(
                        text::rich(ui, TypeRole::Caption, format!("{} is stored exactly.", typed.trim())).color(pal.ok),
                    );
                }
                None => {}
            }
        }
        flipped.map(|b| bits ^ (1 << b))
    }

    /// The double-precision fields of `bits`, under a dashed rule.
    fn double_section(
        &self,
        ui: &mut egui::Ui,
        pal: &Palette,
        title: &str,
        bits: u64,
        typed: Option<&str>,
    ) -> Option<u64> {
        let s = metrics(ui).s;
        ui.add_space(2.0 * s);
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        crate::wb::table::dashed_rule(ui.painter(), r.center().y, r.x_range(), pal.dashed);
        let head = format!("{title} · 0x{bits:016x}");
        section_title(ui, &head, " · scroll ↓", pal.muted);
        ui.label(
            text::rich(
                ui,
                TypeRole::Caption,
                "The format of .double, ldc1 / sdc1 and add.d: 1 sign bit, 11 exponent bits (bias 1023), 52 fraction \
                 bits, in two words (the low word first in memory, and in the even register of a pair).",
            )
            .color(pal.muted),
        );
        let fields = ieee_fields(pal, 62, 51);
        let flipped = bit_strip(ui, "converter_f64", bits, 64, &fields);
        let mut rows = f64_rows(bits);
        rows.insert(
            0,
            (
                "Bits",
                format!("0x{bits:016x} (high word {}, low word {})", hex32((bits >> 32) as u32), hex32(bits as u32)),
            ),
        );
        ui.add_space(2.0 * s);
        rows_grid_plain(ui, &rows);
        let exact = exact_f64(bits);
        ui.label(
            text::rich(ui, TypeRole::MonoSmall, format!("Stored value, exactly: {}", shorten(&exact, 60)))
                .color(pal.ink),
        )
        .on_hover_text(shorten(&exact, 1200));
        if let Some(typed) = typed {
            match rounding_note(typed, &exact) {
                Some(stored) => {
                    ui.label(
                        text::rich(
                            ui,
                            TypeRole::Caption,
                            format!(
                                "{} cannot be stored exactly as a double either: the nearest double is {stored}. \
                                 A double keeps about 16 significant digits.",
                                typed.trim()
                            ),
                        )
                        .color(pal.warn),
                    );
                }
                None if f64::from_bits(bits).is_finite() => {
                    ui.label(
                        text::rich(ui, TypeRole::Caption, format!("{} is stored exactly.", typed.trim())).color(pal.ok),
                    );
                }
                None => {}
            }
        }
        flipped.map(|b| bits ^ (1 << b))
    }
}

/// A rows grid: 128 px labels (Caption 11.5 `muted`), Mono 11.5 values cut with `…`.
fn grid_rows(ui: &mut egui::Ui, rows: &[(&str, String, Option<&str>)]) {
    let p = crate::theme::palette(ui);
    let s = metrics(ui).s;
    // 128 px, or wider when a label needs it (Phosphor's monospace labels).
    let widest = rows
        .iter()
        .map(|(label, _, _)| one_line(ui, label, text::format(ui, TypeRole::Caption, p.muted)).size().x)
        .fold(0.0, f32::max);
    let label_w = crate::wb::metrics::text_w(ui, 128.0, false).max(widest + 10.0 * s).min(ui.available_width() * 0.5);
    let line_h = 16.0 * text::font(ui, TypeRole::Caption).size / 11.5;
    for (label, value, hint) in rows {
        let width = ui.available_width();
        let (r, resp) = ui.allocate_exact_size(vec2(width, line_h), Sense::hover());
        let l = one_line(ui, label, text::format(ui, TypeRole::Caption, p.muted));
        l.paint(ui.painter(), pos2(r.left(), r.center().y - l.size().y / 2.0), p.muted);
        let mut wrap = TextWrapping::truncate_at_width((width - label_w).max(1.0));
        wrap.max_rows = 1;
        let v = text::layout_glyphs(ui.ctx(), &[(value, text::format(ui, TypeRole::MonoSmall, p.ink))], wrap);
        v.paint(ui.painter(), pos2(r.left() + label_w, r.center().y - v.size().y / 2.0), p.ink);
        match (hint, v.galley.elided) {
            (Some(h), true) => {
                resp.on_hover_text(format!("{value}\n\n{h}"));
            }
            (Some(h), false) => {
                resp.on_hover_text(*h);
            }
            (None, true) => {
                resp.on_hover_text(value.as_str());
            }
            (None, false) => {}
        }
    }
}

/// `(label, value, hint)` rows.
fn rows_grid(ui: &mut egui::Ui, rows: &[(&str, String, &str)]) {
    let rows: Vec<(&str, String, Option<&str>)> = rows.iter().map(|(l, v, h)| (*l, v.clone(), Some(*h))).collect();
    grid_rows(ui, &rows);
}

/// `(label, value)` rows.
fn rows_grid_plain(ui: &mut egui::Ui, rows: &[(&str, String)]) {
    let rows: Vec<(&str, String, Option<&str>)> = rows.iter().map(|(l, v)| (*l, v.clone(), None)).collect();
    grid_rows(ui, &rows);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auto(s: &str) -> Result<Value, String> {
        parse(s, ReadAs::Auto)
    }

    #[test]
    fn reads_every_notation() {
        assert_eq!(auto("42"), Ok(Value::Word(42)));
        assert_eq!(auto("-7"), Ok(Value::Word(-7i32 as u32)));
        assert_eq!(auto("4294967295"), Ok(Value::Word(u32::MAX)));
        assert_eq!(auto("-2147483648"), Ok(Value::Word(0x8000_0000)));
        assert_eq!(auto("0x2A"), Ok(Value::Word(42)));
        assert_eq!(auto("-0x10"), Ok(Value::Word(-16i32 as u32)));
        assert_eq!(auto("0xffff_ffff"), Ok(Value::Word(u32::MAX)));
        assert_eq!(auto("0b1010"), Ok(Value::Word(10)));
        assert_eq!(auto("0b0000 0101"), Ok(Value::Word(5)));
        assert_eq!(auto("ff"), Ok(Value::Word(255)));
        assert_eq!(auto("beef"), Ok(Value::Word(0xbeef)), "bare hex, even with an e");
        assert_eq!(auto("1e5"), Ok(Value::Real(1e5)), "but 1e5 is a real number");
        assert_eq!(auto("'A'"), Ok(Value::Word(65)));
        assert_eq!(auto("'\\n'"), Ok(Value::Word(10)));
        assert_eq!(auto("'abcd'"), Ok(Value::Word(0x6463_6261)), "first character at the lowest address");
        assert_eq!(auto("\"é\""), Ok(Value::Word(0xe9)), "Latin-1");
        assert_eq!(auto("0.1"), Ok(Value::Real(0.1)));
        assert_eq!(auto("-2.5e-3"), Ok(Value::Real(-2.5e-3)));
        assert_eq!(auto("1e10"), Ok(Value::Real(1e10)));
        assert!(matches!(auto("nan"), Ok(Value::Real(x)) if x.is_nan()));
        assert_eq!(auto("-inf"), Ok(Value::Real(f64::NEG_INFINITY)));
        assert_eq!(auto("0x3fb999999999999a"), Ok(Value::Bits64(0x3fb9_9999_9999_999a)));
        assert_eq!(auto("0x0000000000000001"), Ok(Value::Bits64(1)), "16 digits: a double's bits");
    }

    #[test]
    fn explicit_readings() {
        assert_eq!(parse("10", ReadAs::Hex), Ok(Value::Word(16)));
        assert_eq!(parse("10", ReadAs::Binary), Ok(Value::Word(2)));
        assert_eq!(parse("10", ReadAs::Real), Ok(Value::Real(10.0)));
        assert_eq!(parse("A", ReadAs::Char), Ok(Value::Word(65)));
        assert_eq!(parse("Hi", ReadAs::Char), Ok(Value::Word(0x6948)));
        assert_eq!(parse("123", ReadAs::Decimal), Ok(Value::Word(123)));
        assert!(parse("12a", ReadAs::Decimal).is_err());
    }

    #[test]
    fn explains_bad_input() {
        assert!(auto("").unwrap_err().contains("Type a number"));
        assert!(auto("4294967296").unwrap_err().contains("does not fit"));
        assert!(auto("4294967296").unwrap_err().contains("4294967296.0"));
        assert!(auto("0xzz").unwrap_err().contains("not a hexadecimal"));
        assert!(auto("0x1_0000_0000_0000_0000").unwrap_err().contains("64 bits"));
        assert!(auto("'€'").unwrap_err().contains("Latin-1"));
        assert!(auto("'abcde'").unwrap_err().contains("At most 4"));
        assert!(auto("hello").unwrap_err().contains("not a number"));
        assert!(auto("-0x80000001").unwrap_err().contains("does not fit"));
    }

    #[test]
    fn word_readings() {
        let rows = word_rows(-5i32 as u32);
        let get = |label: &str| rows.iter().find(|r| r.0 == label).map(|r| r.1.clone()).unwrap();
        assert_eq!(get("Hexadecimal"), "0xfffffffb");
        assert_eq!(get("Binary"), "1111 1111 1111 1111 1111 1111 1111 1011");
        assert_eq!(get("Signed"), "-5");
        assert_eq!(get("Unsigned"), "4294967291");
        assert_eq!(get("Bytes in memory"), "fb ff ff ff");
        let rows = word_rows(0x0a41);
        assert_eq!(rows.iter().find(|r| r.0 == "As characters").unwrap().1, "'A' '\\n' '\\0' '\\0'");
        assert_eq!(word_rows(1.5f32.to_bits()).last().unwrap().1, "1.5");
    }

    #[test]
    fn ieee_breakdowns() {
        let rows = f32_rows(10.0f32.to_bits());
        let get = |rows: &[(&str, String)], label: &str| rows.iter().find(|r| r.0 == label).unwrap().1.clone();
        assert_eq!(get(&rows, "Sign"), "0: positive");
        assert_eq!(get(&rows, "Exponent"), "10000010 = 130 → 130 - 127 = 3");
        assert_eq!(get(&rows, "Fraction (mantissa)"), "0x200000 → 1 + 0x200000 / 2^23 = 1.25");
        assert_eq!(get(&rows, "Value"), "+1.25 × 2^3 = 10.0");
        let rows = f32_rows(1);
        assert!(get(&rows, "Kind").starts_with("subnormal"));
        assert!(get(&rows, "Exponent").contains("1 - 127 = -126"));
        assert!(get(&f32_rows(0x8000_0000), "Kind").starts_with("zero"));
        assert_eq!(get(&f32_rows(0x8000_0000), "Sign"), "1: negative");
        assert!(get(&f32_rows(f32::INFINITY.to_bits()), "Kind").starts_with("infinity"));
        assert!(get(&f32_rows(f32::NAN.to_bits()), "Kind").starts_with("NaN"));
        let rows = f64_rows((-0.75f64).to_bits());
        assert_eq!(get(&rows, "Exponent"), "01111111110 = 1022 → 1022 - 1023 = -1");
        assert_eq!(get(&rows, "Value"), "-1.5 × 2^-1 = -0.75");
    }

    #[test]
    fn exact_values_and_rounding() {
        assert_eq!(exact_f32(0.1f32.to_bits()), "0.100000001490116119384765625");
        assert_eq!(exact_f32(0.5f32.to_bits()), "0.5");
        assert_eq!(exact_f32(10.0f32.to_bits()), "10");
        assert_eq!(exact_f32(1), format!("{:.149}", f64::from(f32::from_bits(1))).trim_end_matches('0'));
        assert_eq!(exact_f64(0.1f64.to_bits()), "0.1000000000000000055511151231257827021181583404541015625");
        assert_eq!(exact_f64(f64::INFINITY.to_bits()), "Infinity");
        assert_eq!(exact_f64((-2.0f64).to_bits()), "-2");
        assert_eq!(plain_decimal("0.1").as_deref(), Some("0.1"));
        assert_eq!(plain_decimal("-2.50e-3").as_deref(), Some("-0.0025"));
        assert_eq!(plain_decimal("1e3").as_deref(), Some("1000"));
        assert_eq!(plain_decimal("007.500").as_deref(), Some("7.5"));
        assert_eq!(plain_decimal(".5").as_deref(), Some("0.5"));
        assert_eq!(plain_decimal("inf"), None);
        // 0.1 is not exact in binary; 0.5 and 1e3 are.
        assert!(rounding_note("0.1", &exact_f32(0.1f32.to_bits())).is_some());
        assert_eq!(rounding_note("0.5", &exact_f32(0.5f32.to_bits())), None);
        assert_eq!(rounding_note("1e3", &exact_f64(1000.0f64.to_bits())), None);
        assert_eq!(shorten("abcdef", 3), "abc…");
    }

    #[test]
    fn converter_draws_every_kind_of_value() {
        let ctx = egui::Context::default();
        let pal = crate::theme::DARK;
        for (input, read_as) in [
            ("0.1", ReadAs::Auto),
            ("-5", ReadAs::Auto),
            ("'A'", ReadAs::Auto),
            ("0x3fb999999999999a", ReadAs::Auto),
            ("1", ReadAs::Real),
            ("nan", ReadAs::Auto),
            ("bad input", ReadAs::Auto),
            ("0", ReadAs::Auto),
        ] {
            let mut c = Converter { input: input.to_string(), read_as };
            let out = ctx.run_ui(egui::RawInput::default(), |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| c.ui(ui, &pal));
            });
            out.drop_without_applying_deltas();
        }
    }
}
