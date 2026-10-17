//! "Variables": data labels shown the way they were declared. A label on
//! `.word 3, 1, 2` reads as `[3, 1, 2]`, one on `.asciiz "Hi\n"` as
//! `"Hi\n"`, one on `.double 0.1` as `0.1` — always with the values that are
//! in memory *now*, so they change as the program runs.
//!
//! Everything here is pure (memory is read through a `peek` function), so it
//! is unit-tested without a GUI.

use crate::format;
use mips_core::layout::{Segment, TEXT_BASE};
use mips_core::program::{DataItem, DataKind, Program, Symbol};
use std::collections::HashSet;

/// Most declarations merged into one variable (unlabelled `.word` lines
/// following a labelled one belong to it).
const MAX_MERGED: usize = 4096;

/// What a data label names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Variable {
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
    pub(crate) fn count(&self) -> u32 {
        self.size / self.kind.element_size()
    }

    pub(crate) fn end(&self) -> u32 {
        self.addr.wrapping_add(self.size)
    }

    /// Whether the variable holds text.
    fn is_text(&self) -> bool {
        matches!(self.kind, DataKind::Ascii | DataKind::Asciiz)
    }

    /// `.word ×3`, `.asciiz`, `.space 32`, `.double`.
    pub(crate) fn type_text(&self) -> String {
        let d = self.kind.directive();
        match self.kind {
            DataKind::Ascii | DataKind::Asciiz => d.to_string(),
            DataKind::Space | DataKind::Extern => format!("{d} {}", self.size),
            _ if self.count() == 1 => d.to_string(),
            _ => format!("{d} ×{}", self.count()),
        }
    }

    /// One sentence describing the declaration, for tooltips.
    pub(crate) fn description(&self) -> String {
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
pub(crate) fn variable_for(program: &Program, sym: &Symbol) -> Option<Variable> {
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
pub(crate) fn variables(program: &Program) -> Vec<Option<Variable>> {
    program.symbols.iter().map(|s| variable_for(program, s)).collect()
}

/// One element of a variable, as shown in its tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Element {
    pub addr: u32,
    pub size: u32,
    /// Readable value, e.g. `-7`, `1.5`, `"Hi"`.
    pub text: String,
    /// The raw bits in hex (e.g. `0xfffffff9`).
    pub hex: String,
}

/// Reads one byte of memory without side effects.
pub(crate) type Peek<'a> = &'a dyn Fn(u32) -> u8;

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
pub(crate) fn quoted(bytes: &[u8], max_chars: usize) -> String {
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
pub(crate) fn summary(v: &Variable, peek: Peek, symbols: &[Symbol], max_chars: usize) -> String {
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
pub(crate) fn elements(v: &Variable, peek: Peek, symbols: &[Symbol], limit: usize) -> Vec<Element> {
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
pub(crate) fn element_count(v: &Variable, peek: Peek) -> usize {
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
pub(crate) fn any_written(addr: u32, size: u32, written: &HashSet<u32>) -> bool {
    if (size as usize) <= written.len() {
        (0..size).any(|i| written.contains(&addr.wrapping_add(i)))
    } else {
        let end = addr as u64 + size as u64;
        written.iter().any(|&a| a >= addr && (a as u64) < end)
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
}
