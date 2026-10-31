//! "Variables": data labels shown the way they were declared. A label on
//! `.word 3, 1, 2` reads as `[3, 1, 2]`, one on `.asciiz "Hi\n"` as
//! `"Hi\n"`, one on `.double 0.1` as `0.1` — always with the values that are
//! in memory *now*, so they change as the program runs.
//!
//! Everything here is pure (memory is read through a `peek` function), so it
//! is unit-tested without a GUI.

use crate::format;
use crate::run_loop::group_thousands;
use crate::wb::Tone;
use mips_core::layout::{Segment, TEXT_BASE};
use mips_core::program::{DataItem, DataKind, Program, Symbol};
use std::collections::HashSet;
use std::ops::Range;

/// Most declarations merged into one variable (unlabelled `.word` lines
/// following a labelled one belong to it).
const MAX_MERGED: usize = 4096;

/// What a data label names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variable {
    pub kind: DataKind,
    pub addr: u32,
    /// Bytes covered: the labelled declaration plus the unlabelled ones of the
    /// same kind that directly follow it.
    pub size: u32,
    /// Number of declarations (directive lines) it spans.
    pub decls: usize,
}

impl Variable {
    /// Number of elements (characters for strings, bytes for `.space`).
    pub fn count(&self) -> u32 {
        self.size / self.kind.element_size()
    }

    pub fn end(&self) -> u32 {
        self.addr.wrapping_add(self.size)
    }

    /// Whether the variable holds text.
    #[cfg(test)]
    fn is_text(&self) -> bool {
        matches!(self.kind, DataKind::Ascii | DataKind::Asciiz)
    }

    /// `.word ×3`, `.asciiz`, `.space 32`, `.double`.
    pub fn type_text(&self) -> String {
        let d = self.kind.directive();
        match self.kind {
            DataKind::Ascii | DataKind::Asciiz => d.to_string(),
            DataKind::Space | DataKind::Extern => format!("{d} {}", self.size),
            _ if self.count() == 1 => d.to_string(),
            _ => format!("{d} ×{}", self.count()),
        }
    }

    /// One sentence describing the declaration, for tooltips.
    pub fn description(&self) -> String {
        let decls = if self.decls > 1 { format!(" (over {} directive lines)", self.decls) } else { String::new() };
        let n = self.count();
        let what = match self.kind {
            DataKind::Byte => format!("{n} byte{}", plural(n)),
            DataKind::Half => format!("{n} halfword{} (16 bits each)", plural(n)),
            DataKind::Word => format!("{n} word{} (32-bit integers)", plural(n)),
            DataKind::Float => format!("{n} single-precision float{}", plural(n)),
            DataKind::Double => format!("{n} double{} (8 bytes each)", plural(n)),
            DataKind::Ascii => format!("text of {n} byte{}, no terminating NUL", plural(n)),
            DataKind::Asciiz => format!("NUL-terminated text, {n} byte{} including the NUL", plural(n)),
            DataKind::Space => format!("{n} byte{} of space, zero at the start", plural(n)),
            DataKind::Extern => format!("{n} byte{} of .extern space", plural(n)),
        };
        format!("{} declares {what}{decls}.", self.kind.directive())
    }
}

fn plural(n: u32) -> &'static str {
    if n == 1 { "" } else { "s" }
}

/// Kinds that continue a variable when an unlabelled declaration of `next`
/// follows one of `prev`: the same kind, or more text after `.ascii`.
fn continues(prev: DataKind, next: DataKind) -> bool {
    prev == next || prev == DataKind::Ascii && next == DataKind::Asciiz
}

/// The variable `sym` names, if it labels a data declaration.
pub fn variable_for(program: &Program, sym: &Symbol) -> Option<Variable> {
    if sym.segment().is_code() {
        return None;
    }
    let items = &program.data_items;
    let start = items
        .iter()
        .position(|d| d.addr == sym.addr && d.labels.contains(&sym.name))
        .or_else(|| items.iter().position(|d| d.addr == sym.addr && d.size > 0))?;
    let first: &DataItem = &items[start];
    let mut v = Variable { kind: first.kind, addr: first.addr, size: first.size, decls: 1 };
    let mut prev_kind = first.kind;
    for next in items[start + 1..].iter().take(MAX_MERGED) {
        if !next.labels.is_empty() || next.addr != v.end() || !continues(prev_kind, next.kind) {
            break;
        }
        // `.ascii` + `.asciiz` is one string.
        if v.kind == DataKind::Ascii && next.kind == DataKind::Asciiz {
            v.kind = DataKind::Asciiz;
        }
        v.size = v.size.wrapping_add(next.size);
        v.decls += 1;
        prev_kind = next.kind;
    }
    Some(v)
}

/// For every symbol (same order as `program.symbols`), the variable it names.
pub fn variables(program: &Program) -> Vec<Option<Variable>> {
    program.symbols.iter().map(|s| variable_for(program, s)).collect()
}

/// One element of a variable, as shown in its tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg(test)]
pub struct Element {
    pub addr: u32,
    pub size: u32,
    /// Readable value, e.g. `-7`, `1.5`, `"Hi"`.
    pub text: String,
    /// The raw bits in hex (e.g. `0xfffffff9`).
    pub hex: String,
}

/// Reads one byte of memory without side effects.
pub type Peek<'a> = &'a dyn Fn(u32) -> u8;

fn read_le(peek: Peek, addr: u32, n: u32) -> u64 {
    (0..n).rev().fold(0u64, |acc, i| (acc << 8) | u64::from(peek(addr.wrapping_add(i))))
}

/// The label whose address `value` is (for pointer tables such as `.word case0, case1`).
fn label_named_by(symbols: &[Symbol], value: u32) -> Option<&str> {
    if value < TEXT_BASE || Segment::of(value) == Segment::Mmio {
        return None;
    }
    let i = symbols.partition_point(|s| s.addr < value);
    symbols.get(i).filter(|s| s.addr == value).map(|s| s.name.as_str())
}

/// A character as it appears inside a quoted string: escapes for control
/// characters, quotes and backslashes; other bytes are Latin-1 characters
/// (as the console prints them).
fn push_escaped(out: &mut String, b: u8) {
    match b {
        b'\n' => out.push_str("\\n"),
        b'\t' => out.push_str("\\t"),
        b'\r' => out.push_str("\\r"),
        0 => out.push_str("\\0"),
        b'"' => out.push_str("\\\""),
        b'\\' => out.push_str("\\\\"),
        0x20..=0x7e | 0xa0..=0xff => out.push(char::from(b)),
        _ => out.push_str(&format!("\\x{b:02x}")),
    }
}

/// `"text"` with escapes, of at most `max_chars` characters (then `…`).
pub fn quoted(bytes: &[u8], max_chars: usize) -> String {
    let mut out = String::from("\"");
    for (i, &b) in bytes.iter().enumerate() {
        if i == max_chars {
            out.push_str("\"…");
            return out;
        }
        push_escaped(&mut out, b);
    }
    out.push('"');
    out
}

/// The strings of an `.asciiz` area: split at each NUL (the last NUL ends the
/// last string; text after it without a NUL is shown too).
fn strings(bytes: &[u8]) -> Vec<&[u8]> {
    let body = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    body.split(|&b| b == 0).collect()
}

/// Whether `bytes` looks like a text buffer: printable characters, then
/// (optionally) NULs.
fn looks_like_text(bytes: &[u8]) -> bool {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    end > 0
        && bytes[..end].iter().all(|&b| (0x20..0x7f).contains(&b) || matches!(b, b'\n' | b'\t' | b'\r'))
        && bytes[end..].iter().all(|&b| b == 0)
}

/// How a `.space` / `.extern` area is best shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpaceView {
    Zero,
    Text,
    Words,
    Bytes,
}

fn space_view(v: &Variable, peek: Peek) -> SpaceView {
    let n = v.size.min(4096);
    let bytes: Vec<u8> = (0..n).map(|i| peek(v.addr.wrapping_add(i))).collect();
    if bytes.iter().all(|&b| b == 0) {
        SpaceView::Zero
    } else if looks_like_text(&bytes) {
        SpaceView::Text
    } else if v.addr.is_multiple_of(4) && v.size.is_multiple_of(4) {
        SpaceView::Words
    } else {
        SpaceView::Bytes
    }
}

/// Readable text of one element of `kind` at `addr`.
fn element_text(kind: DataKind, addr: u32, peek: Peek, symbols: &[Symbol], single: bool) -> String {
    match kind {
        DataKind::Byte => {
            let b = peek(addr);
            let n = (b as i8).to_string();
            if single && (0x20..0x7f).contains(&b) { format!("{n} '{}'", char::from(b)) } else { n }
        }
        DataKind::Half => (read_le(peek, addr, 2) as u16 as i16).to_string(),
        DataKind::Word => {
            let w = read_le(peek, addr, 4) as u32;
            match label_named_by(symbols, w) {
                Some(name) => format!("→{name}"),
                None => (w as i32).to_string(),
            }
        }
        DataKind::Float => format::float_text(f32::from_bits(read_le(peek, addr, 4) as u32)),
        DataKind::Double => format::double_text(f64::from_bits(read_le(peek, addr, 8))),
        _ => format!("0x{:02x}", peek(addr)),
    }
}

/// The current value of `v`, readable and short (at most about `max_chars`
/// characters): `42`, `[3, 1, 2]`, `[1, 2, … 98 more]`, `"Hello\n"`, `0.1`.
pub fn summary(v: &Variable, peek: Peek, symbols: &[Symbol], max_chars: usize) -> String {
    let max_chars = max_chars.max(8);
    let bytes = |n: u32| -> Vec<u8> { (0..n).map(|i| peek(v.addr.wrapping_add(i))).collect() };
    match v.kind {
        DataKind::Ascii => quoted(&bytes(v.size.min(max_chars as u32 + 1)), max_chars),
        DataKind::Asciiz => {
            let all = bytes(v.size.min(4 * max_chars as u32 + 1));
            let parts = strings(&all);
            let mut out = String::new();
            for (i, s) in parts.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                if out.chars().count() >= max_chars {
                    out.push_str(&format!("… {} more", parts.len() - i));
                    break;
                }
                out.push_str(&quoted(s, max_chars.saturating_sub(out.chars().count()).max(4)));
            }
            out
        }
        DataKind::Space | DataKind::Extern => match space_view(v, peek) {
            SpaceView::Zero => format!("all zero ({} bytes)", v.size),
            SpaceView::Text => {
                let all = bytes(v.size.min(max_chars as u32 + 1));
                let end = all.iter().position(|&b| b == 0).unwrap_or(all.len());
                quoted(&all[..end], max_chars)
            }
            SpaceView::Words => list(v.size / 4, max_chars, |i| {
                element_text(DataKind::Word, v.addr.wrapping_add(4 * i), peek, symbols, false)
            }),
            SpaceView::Bytes => {
                let shown = v.size.min(max_chars as u32 / 3);
                let mut out: Vec<String> = bytes(shown).iter().map(|b| format!("{b:02x}")).collect();
                if shown < v.size {
                    out.push("…".to_string());
                }
                out.join(" ")
            }
        },
        kind => {
            let size = kind.element_size();
            let n = v.count();
            if n == 1 {
                return element_text(kind, v.addr, peek, symbols, true);
            }
            list(n, max_chars, |i| element_text(kind, v.addr.wrapping_add(size * i), peek, symbols, false))
        }
    }
}

/// `[a, b, c]`, cut with `… N more]` to stay within about `max_chars`.
fn list(n: u32, max_chars: usize, item: impl Fn(u32) -> String) -> String {
    let mut out = String::from("[");
    for i in 0..n {
        let text = item(i);
        let sep = if i == 0 { 0 } else { 2 };
        if i > 0 && out.chars().count() + sep + text.chars().count() > max_chars {
            out.push_str(&format!(", … {} more]", n - i));
            return out;
        }
        if i > 0 {
            out.push_str(", ");
        }
        out.push_str(&text);
    }
    out.push(']');
    out
}

/// Every element of `v` (at most `limit`), for the tooltip's full listing.
/// Strings are one element per string.
#[cfg(test)]
pub fn elements(v: &Variable, peek: Peek, symbols: &[Symbol], limit: usize) -> Vec<Element> {
    let hex_of = |addr: u32, n: u32| format!("0x{:0width$x}", read_le(peek, addr, n), width = 2 * n as usize);
    let kind = match v.kind {
        DataKind::Space | DataKind::Extern => match space_view(v, peek) {
            SpaceView::Words => DataKind::Word,
            SpaceView::Text | SpaceView::Zero => DataKind::Asciiz,
            SpaceView::Bytes => DataKind::Byte,
        },
        k => k,
    };
    match kind {
        DataKind::Ascii | DataKind::Asciiz => {
            let all: Vec<u8> = (0..v.size.min(1 << 16)).map(|i| peek(v.addr.wrapping_add(i))).collect();
            let parts = if kind == DataKind::Ascii || !v.is_text() && kind == DataKind::Asciiz {
                // A text buffer (.space) shows its text up to the first NUL.
                let end = all.iter().position(|&b| b == 0).unwrap_or(all.len());
                vec![&all[..if v.is_text() { all.len() } else { end }]]
            } else {
                strings(&all)
            };
            let mut offset = 0u32;
            parts
                .into_iter()
                .take(limit)
                .map(|s| {
                    let addr = v.addr.wrapping_add(offset);
                    offset += s.len() as u32 + 1;
                    Element {
                        addr,
                        size: s.len() as u32,
                        text: quoted(s, 1024),
                        hex: format!("{} byte{}", s.len(), plural(s.len() as u32)),
                    }
                })
                .collect()
        }
        kind => {
            let size = kind.element_size();
            let n = if matches!(v.kind, DataKind::Space | DataKind::Extern) { v.size / size } else { v.count() };
            (0..n.min(limit as u32))
                .map(|i| {
                    let addr = v.addr.wrapping_add(size * i);
                    Element { addr, size, text: element_text(kind, addr, peek, symbols, true), hex: hex_of(addr, size) }
                })
                .collect()
        }
    }
}

/// Number of elements [`elements`] would list without a limit.
#[cfg(test)]
pub fn element_count(v: &Variable, peek: Peek) -> usize {
    match v.kind {
        DataKind::Asciiz => {
            let all: Vec<u8> = (0..v.size.min(1 << 16)).map(|i| peek(v.addr.wrapping_add(i))).collect();
            strings(&all).len()
        }
        DataKind::Ascii => 1,
        DataKind::Space | DataKind::Extern => match space_view(v, peek) {
            SpaceView::Words => (v.size / 4) as usize,
            SpaceView::Text | SpaceView::Zero => 1,
            SpaceView::Bytes => v.size as usize,
        },
        _ => v.count() as usize,
    }
}

/// Whether any byte of `[addr, addr + size)` satisfies `written`. Cheap for
/// big areas: checks whichever is smaller, the area or the written set.
pub fn any_written(addr: u32, size: u32, written: &HashSet<u32>) -> bool {
    if (size as usize) <= written.len() {
        (0..size).any(|i| written.contains(&addr.wrapping_add(i)))
    } else {
        let end = addr as u64 + size as u64;
        written.iter().any(|&a| a >= addr && (a as u64) < end)
    }
}

// ---------------------------------------------------------------- Run tab
//
// The Run stage's Variables tab (RB §8.2) reads values a little differently
// from the Labels & Variables tab above: arrays end in ", …]" (and show their
// count and ▸ when long), cut strings say how long they are, and odd bytes in
// a text buffer become tokens. `summary` stays as it is for the Assemble stage.

/// How a variable's integers are shown in the Run Variables tab ("Show as",
/// chosen per label for the session).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShowAs {
    /// As declared: signed decimal (and a label name for pointers).
    #[default]
    Signed,
    /// Hexadecimal, two digits per byte (`0x57`).
    Hex,
    /// Character literals (`'W'`, `'\\'`).
    Char,
}

impl ShowAs {
    pub const ALL: [ShowAs; 3] = [ShowAs::Signed, ShowAs::Hex, ShowAs::Char];

    /// The submenu item.
    pub fn label(self) -> &'static str {
        match self {
            ShowAs::Signed => "Signed",
            ShowAs::Hex => "Hex",
            ShowAs::Char => "Char",
        }
    }
}

/// The value cell of a Run Variables row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunValue {
    /// `[1, 1, 2, …]`, `"Hi\n"`, `64 zero bytes`, …
    pub text: String,
    /// [`Tone::Warn`] for values that need a look (NaN, a missing NUL, odd
    /// bytes in a text buffer), else [`Tone::Normal`].
    pub tone: Tone,
    /// Byte ranges of `text` painted as control-byte tokens (`NUL`, `BEL`, …).
    pub tokens: Vec<Range<usize>>,
    /// The cell is filled with `hi_bg` even when nothing changed (`.ascii`
    /// without its NUL).
    pub hot: bool,
    /// An array: its elements can be listed under the row.
    pub expandable: bool,
}

impl RunValue {
    fn plain(text: String) -> Self {
        Self { text, tone: Tone::Normal, tokens: Vec::new(), hot: false, expandable: false }
    }

    fn warn(self) -> Self {
        Self { tone: Tone::Warn, ..self }
    }
}

/// Arrays with at least this many elements show their count and a ▸.
pub const COUNT_FROM: u32 = 100;
/// Bytes of a `.space` area read to judge it (bigger areas by their start).
const SCAN_BYTES: u32 = 1 << 20;
/// `.space` areas bigger than this with under 10 % non-zero bytes read as counts.
const SPARSE_ABOVE: u32 = 256;
/// Appended to an `.ascii` text that no NUL byte ends.
pub const NO_NUL: &str = " \u{26a0} no NUL \u{2014} print_string would keep reading";

/// Kinds whose values can be shown as signed, hex or char.
pub fn is_integer(kind: DataKind) -> bool {
    matches!(kind, DataKind::Byte | DataKind::Half | DataKind::Word)
}

/// The token a control byte reads as (`NUL`, `BEL`, `BS`, `VT`, `FF`, `ESC`,
/// `DEL`, `0x…` for the others), or `None` for a byte shown as a character
/// (printable ASCII, `\n` `\t` `\r` as escapes, Latin-1 letters).
pub fn control_token(b: u8) -> Option<String> {
    let name = match b {
        0 => "NUL",
        7 => "BEL",
        8 => "BS",
        0x0b => "VT",
        0x0c => "FF",
        0x1b => "ESC",
        0x7f => "DEL",
        0x20..=0x7e | 0xa0..=0xff | b'\n' | b'\t' | b'\r' => return None,
        _ => return Some(format!("0x{b:02x}")),
    };
    Some(name.to_string())
}

/// A character literal: `'W'`, `'\\'`, `'\n'`, `'\x01'`; values above 255 in hex.
fn char_literal(v: u32) -> String {
    match u8::try_from(v) {
        Ok(b'\'') => "'\\''".to_string(),
        Ok(b'"') => "'\"'".to_string(),
        Ok(b) => {
            let mut out = String::from("'");
            push_escaped(&mut out, b);
            out.push('\'');
            out
        }
        Err(_) => format!("0x{v:x}"),
    }
}

/// One element of `kind` at `addr` as the Run tab shows it.
pub fn run_element_text(
    kind: DataKind,
    addr: u32,
    peek: Peek,
    symbols: &[Symbol],
    show: ShowAs,
    single: bool,
) -> String {
    if !is_integer(kind) || show == ShowAs::Signed {
        return element_text(kind, addr, peek, symbols, single);
    }
    let size = kind.element_size();
    let raw = read_le(peek, addr, size) as u32;
    match show {
        ShowAs::Hex => format!("0x{raw:0width$x}", width = 2 * size as usize),
        _ => char_literal(raw),
    }
}

/// Whether the float or double at `addr` is NaN or infinite.
fn is_special(kind: DataKind, addr: u32, peek: Peek) -> bool {
    match kind {
        DataKind::Float => !f32::from_bits(read_le(peek, addr, 4) as u32).is_finite(),
        DataKind::Double => !f64::from_bits(read_le(peek, addr, 8)).is_finite(),
        _ => false,
    }
}

/// `[a, b, c]`, or as many elements as fit in `max_chars` followed by `, …]`.
fn array_text(n: u32, max_chars: usize, item: impl Fn(u32) -> String) -> String {
    let mut out = String::from("[");
    let mut len = 1usize;
    for i in 0..n {
        let text = item(i);
        let sep = if i == 0 { 0 } else { 2 };
        let close = if i + 1 == n { 1 } else { 4 };
        if i > 0 && len + sep + text.chars().count() + close > max_chars {
            out.push_str(", \u{2026}]");
            return out;
        }
        if i > 0 {
            out.push_str(", ");
        }
        len += sep + text.chars().count();
        out.push_str(&text);
    }
    out.push(']');
    out
}

/// An array's value: [`array_text`], plus ` ({count}) ▸` from [`COUNT_FROM`] elements.
fn array_value(n: u32, max_chars: usize, item: impl Fn(u32) -> String) -> RunValue {
    let suffix = if n >= COUNT_FROM { format!(" ({}) \u{25b8}", group_thousands(u64::from(n))) } else { String::new() };
    let room = max_chars.saturating_sub(suffix.chars().count()).max(8);
    let mut text = array_text(n, room, item);
    text.push_str(&suffix);
    RunValue { expandable: true, ..RunValue::plain(text) }
}

/// `"text"`, or when longer than `max_chars`: `"the start…" ({n} chars)`.
fn cut_string(bytes: &[u8], max_chars: usize) -> String {
    let full = quoted(bytes, usize::MAX);
    if full.chars().count() <= max_chars {
        return full;
    }
    let suffix = format!(" ({} chars)", group_thousands(bytes.len() as u64));
    let room = max_chars.saturating_sub(suffix.chars().count() + 3).max(4);
    let mut out = String::from("\"");
    let mut count = 0;
    for &b in bytes {
        let mut one = String::new();
        push_escaped(&mut one, b);
        let n = one.chars().count();
        if count + n > room {
            break;
        }
        out.push_str(&one);
        count += n;
    }
    out.push_str("\u{2026}\"");
    out.push_str(&suffix);
    out
}

/// How a `.space` / `.extern` area reads in the Run tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunSpace {
    /// Every byte zero.
    Zero,
    /// Printable text up to the first NUL (its length), zeros after it.
    Text(usize),
    /// Mostly text with control or non-ASCII bytes: the bytes used (up to
    /// the last non-zero one).
    Odd(usize),
    /// Big and nearly empty: the number of non-zero bytes.
    Sparse(usize),
    Words,
    Bytes,
}

/// Mostly text: starts with a printable character, and at least half the
/// bytes read as characters.
fn odd_text(bytes: &[u8]) -> bool {
    let chars = bytes.iter().filter(|&&b| control_token(b).is_none()).count();
    bytes.first().is_some_and(|b| (0x20..0x7f).contains(b)) && 2 * chars >= bytes.len()
}

fn run_space_view(v: &Variable, peek: Peek) -> (RunSpace, Vec<u8>) {
    let n = v.size.min(SCAN_BYTES);
    let bytes: Vec<u8> = (0..n).map(|i| peek(v.addr.wrapping_add(i))).collect();
    let used = bytes.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
    let view = if used == 0 {
        RunSpace::Zero
    } else if looks_like_text(&bytes) {
        RunSpace::Text(bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len()))
    } else if odd_text(&bytes[..used]) {
        RunSpace::Odd(used)
    } else {
        let nonzero = bytes.iter().filter(|&&b| b != 0).count();
        if v.size > SPARSE_ABOVE && (nonzero as u64) * 10 < u64::from(n) {
            RunSpace::Sparse(nonzero)
        } else if v.addr.is_multiple_of(4) && v.size.is_multiple_of(4) {
            RunSpace::Words
        } else {
            RunSpace::Bytes
        }
    };
    (view, bytes)
}

/// `"Ana" NUL BEL "é" — 6 of 32 bytes used`, with the tokens marked.
fn odd_value(bytes: &[u8], size: u32, max_chars: usize) -> RunValue {
    let mut text = String::new();
    let mut tokens = Vec::new();
    let mut chars = 0usize;
    let mut open = false;
    let mut cut = false;
    for &b in bytes {
        if chars >= max_chars {
            cut = true;
            break;
        }
        let before = text.len();
        match control_token(b) {
            None => {
                if !open {
                    if !text.is_empty() {
                        text.push(' ');
                    }
                    text.push('"');
                    open = true;
                }
                push_escaped(&mut text, b);
            }
            Some(token) => {
                if open {
                    text.push('"');
                    open = false;
                }
                if !text.is_empty() {
                    text.push(' ');
                }
                let start = text.len();
                text.push_str(&token);
                tokens.push(start..text.len());
            }
        }
        chars += text[before..].chars().count();
    }
    if open {
        text.push('"');
    }
    if cut {
        text.push_str(" \u{2026}");
    }
    let used = group_thousands(bytes.len() as u64);
    text.push_str(&format!(" \u{2014} {used} of {} bytes used", group_thousands(u64::from(size))));
    RunValue { tokens, ..RunValue::plain(text) }.warn()
}

fn space_value(v: &Variable, peek: Peek, symbols: &[Symbol], max_chars: usize, show: ShowAs) -> RunValue {
    let (view, bytes) = run_space_view(v, peek);
    match view {
        RunSpace::Zero => RunValue::plain(format!("{} zero bytes", group_thousands(u64::from(v.size)))),
        RunSpace::Text(end) => RunValue::plain(cut_string(&bytes[..end], max_chars)),
        RunSpace::Odd(used) => odd_value(&bytes[..used], v.size, max_chars),
        RunSpace::Sparse(nonzero) => RunValue::plain(format!(
            "{} bytes \u{b7} {} non-zero",
            group_thousands(u64::from(v.size)),
            group_thousands(nonzero as u64)
        )),
        RunSpace::Words => array_value(v.size / 4, max_chars, |i| {
            run_element_text(DataKind::Word, v.addr.wrapping_add(4 * i), peek, symbols, show, false)
        }),
        RunSpace::Bytes => RunValue::plain(summary(v, peek, symbols, max_chars)),
    }
}

/// The value of `v` in the Run stage's Variables tab, in about `max_chars`
/// characters (RB §8.2): element text for one value (NaN and ±Infinity
/// warn), `[1, 1, 0, …]` for arrays (with ` (4,096) ▸` from 100 elements),
/// quoted text (`"…" (74 chars)` when cut), `.ascii` without a NUL (warn,
/// hot), `64 zero bytes`, text buffers with odd bytes as tokens, big sparse
/// areas as counts.
#[cfg(test)]
pub fn run_summary(v: &Variable, peek: Peek, symbols: &[Symbol], max_chars: usize) -> RunValue {
    run_summary_as(v, peek, symbols, max_chars, ShowAs::Signed)
}

/// [`run_summary`] with integers shown as `show`.
pub fn run_summary_as(v: &Variable, peek: Peek, symbols: &[Symbol], max_chars: usize, show: ShowAs) -> RunValue {
    let max_chars = max_chars.max(8);
    let bytes = |n: u32| -> Vec<u8> { (0..n).map(|i| peek(v.addr.wrapping_add(i))).collect() };
    match v.kind {
        DataKind::Ascii => {
            let body = bytes(v.size.min(1 << 16));
            if peek(v.end()) == 0 {
                return RunValue::plain(cut_string(&body, max_chars));
            }
            // The text keeps some room; the warning after it may be cut when painted.
            let room = max_chars.saturating_sub(NO_NUL.chars().count()).max(16);
            let text = cut_string(&body, room) + NO_NUL;
            RunValue { hot: true, ..RunValue::plain(text) }.warn()
        }
        DataKind::Asciiz => {
            let all = bytes(v.size.min(1 << 16));
            match strings(&all).as_slice() {
                [one] => RunValue::plain(cut_string(one, max_chars)),
                _ => RunValue::plain(summary(v, peek, symbols, max_chars)),
            }
        }
        DataKind::Space | DataKind::Extern => space_value(v, peek, symbols, max_chars, show),
        kind => {
            let size = kind.element_size();
            let n = v.count();
            if n == 1 {
                let value = RunValue::plain(run_element_text(kind, v.addr, peek, symbols, show, true));
                return if is_special(kind, v.addr, peek) { value.warn() } else { value };
            }
            array_value(n, max_chars, |i| {
                run_element_text(kind, v.addr.wrapping_add(size * i), peek, symbols, show, false)
            })
        }
    }
}

/// The elements an expanded row lists: their kind and number, for arrays
/// (several numbers, or a `.space` area holding words); `None` otherwise.
pub fn array_shape(v: &Variable, peek: Peek) -> Option<(DataKind, u32)> {
    match v.kind {
        DataKind::Byte | DataKind::Half | DataKind::Word | DataKind::Float | DataKind::Double if v.count() > 1 => {
            Some((v.kind, v.count()))
        }
        DataKind::Space | DataKind::Extern if run_space_view(v, peek).0 == RunSpace::Words => {
            Some((DataKind::Word, v.size / 4))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::layout::DATA_BASE;
    use mips_core::program::SourceLoc;
    use std::collections::HashMap;

    fn item(addr: u32, kind: DataKind, size: u32, labels: &[&str]) -> DataItem {
        DataItem { addr, kind, size, labels: labels.iter().map(|s| s.to_string()).collect(), loc: SourceLoc::new(0, 1) }
    }

    fn sym(name: &str, addr: u32) -> Symbol {
        Symbol { name: name.to_string(), addr, global: false, loc: SourceLoc::new(0, 1) }
    }

    /// A hand-built program, as the assembler would produce for:
    /// ```text
    /// count: .word 5
    /// arr:   .word 3, -1, 2
    ///        .word 7
    /// msg:   .asciiz "Hi\n"
    /// pi:    .double 0.1
    /// half:  .float 1.5
    /// names: .ascii "ab"
    ///        .asciiz "c"
    /// buf:   .space 8
    /// ch:    .byte 'A'
    /// jt:    .word count, 9
    /// list:  .asciiz "x", "yz"
    /// ```
    fn sample() -> (Program, HashMap<u32, u8>) {
        let mut mem = HashMap::new();
        let mut put = |addr: u32, bytes: &[u8]| {
            for (i, &b) in bytes.iter().enumerate() {
                mem.insert(addr + i as u32, b);
            }
        };
        let d = DATA_BASE;
        put(d, &5u32.to_le_bytes());
        put(d + 4, &3u32.to_le_bytes());
        put(d + 8, &(-1i32).to_le_bytes());
        put(d + 12, &2u32.to_le_bytes());
        put(d + 16, &7u32.to_le_bytes());
        put(d + 20, b"Hi\n\0");
        put(d + 24, &0.1f64.to_le_bytes());
        put(d + 32, &1.5f32.to_le_bytes());
        put(d + 36, b"abc\0");
        put(d + 48, b"A");
        put(d + 52, &d.to_le_bytes());
        put(d + 56, &9u32.to_le_bytes());
        put(d + 60, b"x\0yz\0");
        let program = Program {
            symbols: vec![
                sym("main", TEXT_BASE),
                sym("count", d),
                sym("arr", d + 4),
                sym("msg", d + 20),
                sym("pi", d + 24),
                sym("half", d + 32),
                sym("names", d + 36),
                sym("buf", d + 40),
                sym("ch", d + 48),
                sym("jt", d + 52),
                sym("list", d + 60),
                sym("end", d + 65),
            ],
            data_items: vec![
                item(d, DataKind::Word, 4, &["count"]),
                item(d + 4, DataKind::Word, 12, &["arr"]),
                item(d + 16, DataKind::Word, 4, &[]),
                item(d + 20, DataKind::Asciiz, 4, &["msg"]),
                item(d + 24, DataKind::Double, 8, &["pi"]),
                item(d + 32, DataKind::Float, 4, &["half"]),
                item(d + 36, DataKind::Ascii, 2, &["names"]),
                item(d + 38, DataKind::Asciiz, 2, &[]),
                item(d + 40, DataKind::Space, 8, &["buf"]),
                item(d + 48, DataKind::Byte, 1, &["ch"]),
                item(d + 52, DataKind::Word, 8, &["jt"]),
                item(d + 60, DataKind::Asciiz, 5, &["list"]),
            ],
            ..Default::default()
        };
        (program, mem)
    }

    fn var(p: &Program, name: &str) -> Option<Variable> {
        variable_for(p, p.symbol(name).unwrap())
    }

    #[test]
    fn labels_find_their_declarations() {
        let (p, _) = sample();
        let arr = var(&p, "arr").unwrap();
        assert_eq!((arr.kind, arr.size, arr.decls, arr.count()), (DataKind::Word, 16, 2, 4), "unlabelled .word joins");
        assert_eq!(arr.type_text(), ".word ×4");
        assert!(arr.description().contains("4 words") && arr.description().contains("2 directive lines"));
        assert_eq!(var(&p, "count").unwrap().type_text(), ".word");
        let names = var(&p, "names").unwrap();
        assert_eq!((names.kind, names.size), (DataKind::Asciiz, 4), ".ascii + .asciiz is one string");
        assert_eq!(var(&p, "buf").unwrap().type_text(), ".space 8");
        assert_eq!(var(&p, "pi").unwrap().type_text(), ".double");
        assert_eq!(var(&p, "end"), None, "a label after the last declaration names nothing");
        assert_eq!(var(&p, "main"), None, "code labels are not variables");
        assert_eq!(variables(&p).iter().filter(|v| v.is_some()).count(), 10);
        // Without declarations (a program from before data items existed) nothing is guessed.
        let bare = Program { symbols: p.symbols.clone(), ..Default::default() };
        assert!(variables(&bare).iter().all(Option::is_none));
    }

    #[test]
    fn values_read_as_declared() {
        let (p, mem) = sample();
        let peek = |a: u32| mem.get(&a).copied().unwrap_or(0);
        let s = |name: &str| summary(&var(&p, name).unwrap(), &peek, &p.symbols, 60);
        assert_eq!(s("count"), "5");
        assert_eq!(s("arr"), "[3, -1, 2, 7]");
        assert_eq!(s("msg"), "\"Hi\\n\"");
        assert_eq!(s("pi"), "0.1");
        assert_eq!(s("half"), "1.5");
        assert_eq!(s("names"), "\"abc\"");
        assert_eq!(s("buf"), "all zero (8 bytes)");
        assert_eq!(s("ch"), "65 'A'");
        assert_eq!(s("jt"), "[→count, 9]", "a word holding a label's address names it");
        assert_eq!(s("list"), "\"x\", \"yz\"");
    }

    #[test]
    fn values_follow_memory() {
        let (p, mut mem) = sample();
        // The program stores into the array, reads a string into the buffer, overwrites the double.
        mem.insert(DATA_BASE + 8, 42);
        mem.insert(DATA_BASE + 9, 0);
        mem.insert(DATA_BASE + 10, 0);
        mem.insert(DATA_BASE + 11, 0);
        for (i, &b) in b"Bob\n".iter().enumerate() {
            mem.insert(DATA_BASE + 40 + i as u32, b);
        }
        for (i, b) in 2.5f64.to_le_bytes().into_iter().enumerate() {
            mem.insert(DATA_BASE + 24 + i as u32, b);
        }
        let peek = |a: u32| mem.get(&a).copied().unwrap_or(0);
        let s = |name: &str| summary(&var(&p, name).unwrap(), &peek, &p.symbols, 60);
        assert_eq!(s("arr"), "[3, 42, 2, 7]");
        assert_eq!(s("buf"), "\"Bob\\n\"");
        assert_eq!(s("pi"), "2.5");
        // Non-text in a word-aligned .space reads as words; unaligned bytes as hex.
        for (i, b) in [1u8, 0, 0, 0, 0xff, 0xff, 0xff, 0xff].into_iter().enumerate() {
            mem.insert(DATA_BASE + 40 + i as u32, b);
        }
        let peek = |a: u32| mem.get(&a).copied().unwrap_or(0);
        let buf = var(&p, "buf").unwrap();
        assert_eq!(summary(&buf, &peek, &p.symbols, 60), "[1, -1]");
        let odd = Variable { kind: DataKind::Space, addr: DATA_BASE + 43, size: 3, decls: 1 };
        assert_eq!(summary(&odd, &peek, &p.symbols, 60), "00 ff ff");
    }

    #[test]
    fn long_values_are_cut_and_listed_in_full() {
        let mut mem = HashMap::new();
        for i in 0..100u32 {
            for (k, b) in (i * i).to_le_bytes().into_iter().enumerate() {
                mem.insert(DATA_BASE + 4 * i + k as u32, b);
            }
        }
        let peek = |a: u32| mem.get(&a).copied().unwrap_or(0);
        let v = Variable { kind: DataKind::Word, addr: DATA_BASE, size: 400, decls: 1 };
        let s = summary(&v, &peek, &[], 40);
        assert!(s.starts_with("[0, 1, 4, 9, 16") && s.ends_with("more]"), "{s}");
        assert!(s.chars().count() <= 52, "{s}");
        let all = elements(&v, &peek, &[], 1000);
        assert_eq!(all.len(), 100);
        assert_eq!(element_count(&v, &peek), 100);
        assert_eq!(all[3], Element { addr: DATA_BASE + 12, size: 4, text: "9".into(), hex: "0x00000009".into() });
        assert_eq!(elements(&v, &peek, &[], 10).len(), 10);
        // Strings: one element each, with escapes and their own addresses.
        let text: Vec<u8> = b"one\0tw\"o\0".to_vec();
        let peek = |a: u32| text.get((a - DATA_BASE) as usize).copied().unwrap_or(0);
        let v = Variable { kind: DataKind::Asciiz, addr: DATA_BASE, size: text.len() as u32, decls: 1 };
        let e = elements(&v, &peek, &[], 10);
        assert_eq!(e.len(), 2);
        assert_eq!((e[1].addr, e[1].text.as_str()), (DATA_BASE + 4, "\"tw\\\"o\""));
        assert_eq!(element_count(&v, &peek), 2);
        assert_eq!(summary(&v, &peek, &[], 60), "\"one\", \"tw\\\"o\"");
    }

    #[test]
    fn quoting() {
        assert_eq!(quoted(b"a\tb\r\n\0\\", 20), "\"a\\tb\\r\\n\\0\\\\\"");
        assert_eq!(quoted(&[0x01, 0xe9], 20), "\"\\x01é\"", "Latin-1 bytes are characters");
        assert_eq!(quoted(b"abcdef", 3), "\"abc\"…");
        assert_eq!(list(3, 60, |i| i.to_string()), "[0, 1, 2]");
        assert_eq!(list(0, 60, |i| i.to_string()), "[]");
    }

    #[test]
    fn written_ranges() {
        let set: HashSet<u32> = [DATA_BASE + 5].into_iter().collect();
        assert!(any_written(DATA_BASE + 4, 4, &set));
        assert!(!any_written(DATA_BASE, 4, &set));
        // A big area is checked through the (smaller) set.
        assert!(any_written(DATA_BASE, 1 << 20, &set));
        assert!(!any_written(DATA_BASE + 6, 1 << 20, &set));
    }

    /// Memory holding `bytes` at each address, zero elsewhere.
    fn memory(parts: &[(u32, &[u8])]) -> HashMap<u32, u8> {
        let mut mem = HashMap::new();
        for &(addr, bytes) in parts {
            for (i, &b) in bytes.iter().enumerate() {
                mem.insert(addr + i as u32, b);
            }
        }
        mem
    }

    fn words(values: &[i32]) -> Vec<u8> {
        values.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    fn run_value(v: &Variable, mem: &HashMap<u32, u8>, max_chars: usize) -> RunValue {
        let peek = |a: u32| mem.get(&a).copied().unwrap_or(0);
        run_summary(v, &peek, &[], max_chars)
    }

    #[test]
    fn run_values_of_single_numbers() {
        let (p, mem) = sample();
        let peek = |a: u32| mem.get(&a).copied().unwrap_or(0);
        let r = |name: &str| run_summary(&var(&p, name).unwrap(), &peek, &p.symbols, 60);
        assert_eq!(r("count"), RunValue::plain("5".into()));
        assert_eq!(r("pi").text, "0.1");
        assert_eq!(r("half").text, "1.5");
        assert_eq!(r("ch").text, "65 'A'");
        // NaN and ±Infinity are warnings.
        let f = Variable { kind: DataKind::Float, addr: DATA_BASE, size: 4, decls: 1 };
        let nan = run_value(&f, &memory(&[(DATA_BASE, &f32::NAN.to_le_bytes())]), 40);
        assert_eq!((nan.text.as_str(), nan.tone), ("NaN", Tone::Warn));
        let d = Variable { kind: DataKind::Double, addr: DATA_BASE, size: 8, decls: 1 };
        let inf = run_value(&d, &memory(&[(DATA_BASE, &f64::NEG_INFINITY.to_le_bytes())]), 40);
        assert_eq!((inf.text.as_str(), inf.tone), ("-Infinity", Tone::Warn));
        let big = run_value(&d, &memory(&[(DATA_BASE, &f64::MAX.to_le_bytes())]), 40);
        assert_eq!((big.text.as_str(), big.tone), ("1.7976931348623157e308", Tone::Normal));
    }

    #[test]
    fn run_values_of_arrays() {
        let (p, mem) = sample();
        let peek = |a: u32| mem.get(&a).copied().unwrap_or(0);
        let arr = run_summary(&var(&p, "arr").unwrap(), &peek, &p.symbols, 60);
        assert_eq!(arr, RunValue { expandable: true, ..RunValue::plain("[3, -1, 2, 7]".into()) });
        assert_eq!(run_summary(&var(&p, "jt").unwrap(), &peek, &p.symbols, 60).text, "[\u{2192}count, 9]");
        // As many as fit, then ", …]".
        let results = Variable { kind: DataKind::Word, addr: DATA_BASE, size: 52, decls: 1 };
        let mem = memory(&[(DATA_BASE, &words(&[1, 1, 2, 6, 24, 120, 720, 5040, 40320, 362_880, 0, 0, 0]))]);
        let r = run_value(&results, &mem, 24);
        assert_eq!(r.text, "[1, 1, 2, 6, 24, 120, \u{2026}]");
        assert!(r.text.chars().count() <= 24 && r.expandable && r.tone == Tone::Normal);
        // From 100 elements: the count and ▸.
        let mut scores: Vec<i32> = vec![87, 92, -1, 100, 64, 71, 55, 99];
        scores.resize(4096, 50);
        let input = Variable { kind: DataKind::Word, addr: DATA_BASE, size: 4 * 4096, decls: 1 };
        let r = run_value(&input, &memory(&[(DATA_BASE, &words(&scores))]), 48);
        assert_eq!(r.text, "[87, 92, -1, 100, 64, 71, 55, 99, \u{2026}] (4,096) \u{25b8}");
        let ninety_nine = Variable { size: 4 * 99, ..input };
        assert!(!run_value(&ninety_nine, &memory(&[]), 48).text.contains('('), "below 100 there is no count");
        assert_eq!(array_shape(&input, &|_| 0), Some((DataKind::Word, 4096)));
        assert_eq!(array_shape(&var(&p, "count").unwrap(), &peek), None, "one word is not an array");
        assert_eq!(array_shape(&var(&p, "msg").unwrap(), &peek), None);
    }

    #[test]
    fn run_values_of_strings() {
        let (p, mem) = sample();
        let peek = |a: u32| mem.get(&a).copied().unwrap_or(0);
        assert_eq!(run_summary(&var(&p, "msg").unwrap(), &peek, &p.symbols, 60).text, "\"Hi\\n\"");
        assert_eq!(run_summary(&var(&p, "list").unwrap(), &peek, &p.symbols, 60).text, "\"x\", \"yz\"");
        // A cut string says how long it is.
        let prompt = b"Enter the number of scores you want to sort (max 4096), then press Enter: \0";
        let v = Variable { kind: DataKind::Asciiz, addr: DATA_BASE, size: prompt.len() as u32, decls: 1 };
        let r = run_value(&v, &memory(&[(DATA_BASE, prompt)]), 40);
        assert_eq!(r.text, "\"Enter the number of scores\u{2026}\" (74 chars)");
        assert!(r.text.chars().count() <= 40 && r.tone == Tone::Normal);
        // .ascii followed by a NUL reads as text; without one it warns and is hot.
        let v = Variable { kind: DataKind::Ascii, addr: DATA_BASE, size: 4, decls: 1 };
        assert_eq!(run_value(&v, &memory(&[(DATA_BASE, b"ABCD\0")]), 80), RunValue::plain("\"ABCD\"".into()));
        let r = run_value(&v, &memory(&[(DATA_BASE, b"ABCDEFGH")]), 80);
        assert_eq!(r.text, "\"ABCD\" \u{26a0} no NUL \u{2014} print_string would keep reading");
        assert!(r.hot && r.tone == Tone::Warn && !r.expandable);
        assert_eq!(run_value(&v, &memory(&[(DATA_BASE, b"ABCDEFGH")]), 30).text, r.text, "short text is not cut");
    }

    #[test]
    fn run_values_of_space() {
        let space = |size| Variable { kind: DataKind::Space, addr: DATA_BASE, size, decls: 1 };
        // All zero.
        assert_eq!(run_value(&space(64), &memory(&[]), 40), RunValue::plain("64 zero bytes".into()));
        assert_eq!(run_value(&space(16384), &memory(&[]), 40).text, "16,384 zero bytes");
        // A clean text buffer.
        assert_eq!(run_value(&space(32), &memory(&[(DATA_BASE, b"Bob\n")]), 40).text, "\"Bob\\n\"");
        // A text buffer with odd bytes: tokens, the bytes used, a warning.
        let r = run_value(&space(32), &memory(&[(DATA_BASE, b"Ana\0\x07\xe9")]), 60);
        assert_eq!(r.text, "\"Ana\" NUL BEL \"\u{e9}\" \u{2014} 6 of 32 bytes used");
        assert_eq!(r.tone, Tone::Warn);
        let tokens: Vec<&str> = r.tokens.iter().map(|t| &r.text[t.clone()]).collect();
        assert_eq!(tokens, ["NUL", "BEL"]);
        let r = run_value(&space(32), &memory(&[(DATA_BASE, b"Hi\x1b[0m\x80")]), 60);
        let tokens: Vec<&str> = r.tokens.iter().map(|t| &r.text[t.clone()]).collect();
        assert_eq!(tokens, ["ESC", "0x80"], "{}", r.text);
        // Big and sparse: a count.
        let mut parts: Vec<(u32, &[u8])> = Vec::new();
        for i in 0..12 {
            parts.push((DATA_BASE + 1000 * i + 3, &[0x5a]));
        }
        let r = run_value(&space(16384), &memory(&parts), 40);
        assert_eq!(r, RunValue::plain("16,384 bytes \u{b7} 12 non-zero".into()));
        // Words and bytes (EXISTS lists).
        let words_mem = memory(&[(DATA_BASE, &words(&[1, -1]))]);
        let r = run_value(&space(8), &words_mem, 40);
        assert_eq!((r.text.as_str(), r.expandable), ("[1, -1]", true));
        assert_eq!(array_shape(&space(8), &|a| words_mem.get(&a).copied().unwrap_or(0)), Some((DataKind::Word, 2)));
        let odd = Variable { kind: DataKind::Space, addr: DATA_BASE + 1, size: 3, decls: 1 };
        assert_eq!(run_value(&odd, &memory(&[(DATA_BASE + 1, &[0, 0xff, 0xff])]), 40).text, "00 ff ff");
    }

    #[test]
    fn run_values_show_as_hex_or_char() {
        let v = Variable { kind: DataKind::Byte, addr: DATA_BASE, size: 2, decls: 1 };
        let mem = memory(&[(DATA_BASE, b"W\\")]);
        let peek = |a: u32| mem.get(&a).copied().unwrap_or(0);
        assert_eq!(run_summary_as(&v, &peek, &[], 40, ShowAs::Signed).text, "[87, 92]");
        assert_eq!(run_summary_as(&v, &peek, &[], 40, ShowAs::Hex).text, "[0x57, 0x5c]");
        assert_eq!(run_summary_as(&v, &peek, &[], 40, ShowAs::Char).text, "['W', '\\\\']");
        let w = Variable { kind: DataKind::Word, addr: DATA_BASE, size: 4, decls: 1 };
        let mem = memory(&[(DATA_BASE, &words(&[-2]))]);
        let peek = |a: u32| mem.get(&a).copied().unwrap_or(0);
        assert_eq!(run_summary_as(&w, &peek, &[], 40, ShowAs::Hex).text, "0xfffffffe");
        assert_eq!(run_summary_as(&w, &peek, &[], 40, ShowAs::Char).text, "0xfffffffe");
        assert_eq!(char_literal(u32::from(b'\'')), "'\\''");
        assert_eq!(char_literal(10), "'\\n'");
        assert!(is_integer(DataKind::Half) && !is_integer(DataKind::Float) && !is_integer(DataKind::Asciiz));
    }

    #[test]
    fn control_tokens() {
        let names: Vec<Option<String>> =
            [0u8, 7, 8, 0x0b, 0x0c, 0x1b, 0x7f, 0x01, 0x9b, b'a', b'\n', 0xe9].into_iter().map(control_token).collect();
        let expected = ["NUL", "BEL", "BS", "VT", "FF", "ESC", "DEL", "0x01", "0x9b"];
        for (got, want) in names.iter().zip(expected) {
            assert_eq!(got.as_deref(), Some(want));
        }
        assert!(names[9..].iter().all(Option::is_none), "printable bytes are characters");
    }
}
