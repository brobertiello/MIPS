//! Pure logic behind the Memory panel: the virtual window over the 4 GiB
//! address space, reading rows of 16 bytes, cell text in each format,
//! go-to target resolution (addresses, labels, registers), label lookup,
//! pointer descriptions and the stack-view layout.

use crate::format::{self, NumFormat};
use mips_core::cpu::CpuState;
use mips_core::isa::registers::{GPR_NAMES, parse_gpr};
use mips_core::layout::{
    DATA_BASE, EXTERN_BASE, HEAP_BASE, KDATA_BASE, KTEXT_BASE, MMIO_BASE, SP_INIT, STACK_REGION, Segment, TEXT_BASE,
};
use mips_core::memory::Memory;
use mips_core::mmio::Devices;
use mips_core::program::{Program, Symbol};

/// Bytes shown per row in the word and byte views.
pub const ROW_BYTES: u32 = 16;
/// Size of the scrollable window over memory (the rest is reached by paging / go-to).
pub const WINDOW_BYTES: u64 = 1 << 20;
/// How much memory before a jump target the window includes (unless that
/// would cross the start of the target's segment).
pub const LEAD_BYTES: u32 = 64 * 1024;
/// The stack view never lists more words than this.
pub const STACK_MAX_WORDS: u32 = 1 << 18;
/// The stack view lists at least this many words (when memory allows).
pub const STACK_MIN_WORDS: u32 = 16;

/// First address of a segment's address range.
pub fn segment_start(seg: Segment) -> u32 {
    match seg {
        Segment::Reserved => 0,
        Segment::Text => TEXT_BASE,
        Segment::Extern => EXTERN_BASE,
        Segment::Data => DATA_BASE,
        Segment::Heap => HEAP_BASE,
        Segment::Stack => STACK_REGION,
        Segment::KText => KTEXT_BASE,
        Segment::KData => KDATA_BASE,
        Segment::Mmio => MMIO_BASE,
    }
}

/// Highest possible window base (the window must end at or before 2^32).
fn max_window_base() -> u32 {
    ((1u64 << 32) - WINDOW_BYTES) as u32
}

/// Where to place the window so that `target` is inside it with some
/// context before it: `LEAD_BYTES` earlier, but never before the start of the
/// target's segment, and never so late that the window would pass 2^32.
/// Always a multiple of [`ROW_BYTES`].
pub fn window_base_for(target: u32) -> u32 {
    let row = target & !(ROW_BYTES - 1);
    let seg_start = segment_start(Segment::of(target));
    let base = row.saturating_sub(LEAD_BYTES).max(seg_start);
    base.min(max_window_base()) & !(ROW_BYTES - 1)
}

/// Number of 16-byte rows in a window starting at `base`.
pub fn window_rows(base: u32) -> usize {
    let remaining = (1u64 << 32) - base as u64;
    (remaining.min(WINDOW_BYTES) / ROW_BYTES as u64) as usize
}

/// Row index of `addr` within the window at `base`, if it is inside.
pub fn row_in_window(base: u32, addr: u32) -> Option<usize> {
    if addr < base {
        return None;
    }
    let row = ((addr - base) / ROW_BYTES) as usize;
    (row < window_rows(base)).then_some(row)
}

/// Address of the first byte of `row` in the window at `base`.
pub fn row_address(base: u32, row: usize) -> u32 {
    base.wrapping_add((row as u32).wrapping_mul(ROW_BYTES))
}

/// Sixteen bytes of memory as one display row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RowData {
    /// Address of `bytes[0]`.
    pub addr: u32,
    pub bytes: [u8; ROW_BYTES as usize],
    /// Bit *i* set = byte *i* was written recently.
    pub written: u16,
}

impl RowData {
    /// Read a row with side-effect-free `peek` accessors. `written` tells
    /// whether a byte address was written recently (for highlighting).
    pub fn read(mem: &Memory, addr: u32, written: impl Fn(u32) -> bool) -> Self {
        let mut bytes = [0u8; ROW_BYTES as usize];
        let mut mask = 0u16;
        for (i, b) in bytes.iter_mut().enumerate() {
            let a = addr.wrapping_add(i as u32);
            *b = mem.peek_u8(a);
            if written(a) {
                mask |= 1 << i;
            }
        }
        Self { addr, bytes, written: mask }
    }

    /// Little-endian word `i` (0..4) of the row.
    pub fn word(&self, i: usize) -> u32 {
        let k = (i & 3) * 4;
        u32::from_le_bytes([self.bytes[k], self.bytes[k + 1], self.bytes[k + 2], self.bytes[k + 3]])
    }

    /// Address of word `i`.
    pub fn word_addr(&self, i: usize) -> u32 {
        self.addr.wrapping_add(((i & 3) * 4) as u32)
    }

    /// Whether any byte of word `i` was written recently.
    pub fn word_written(&self, i: usize) -> bool {
        (self.written >> ((i & 3) * 4)) & 0xf != 0
    }

    /// Whether byte `i` was written recently.
    pub fn byte_written(&self, i: usize) -> bool {
        (self.written >> (i & 15)) & 1 != 0
    }

    /// Little-endian doubleword `i` (0..2) of the row: word `2i` is its low
    /// half, as `ldc1`/`sdc1` and `.double` store it.
    pub fn double(&self, i: usize) -> u64 {
        let i = (i & 1) * 2;
        u64::from(self.word(i)) | u64::from(self.word(i + 1)) << 32
    }

    /// Address of doubleword `i`.
    pub fn double_addr(&self, i: usize) -> u32 {
        self.addr.wrapping_add(((i & 1) * 8) as u32)
    }

    /// Whether any byte of doubleword `i` was written recently.
    pub fn double_written(&self, i: usize) -> bool {
        (self.written >> ((i & 1) * 8)) & 0xff != 0
    }

    /// The 16 bytes as printable characters (`.` for anything else).
    pub fn ascii(&self) -> String {
        self.bytes.iter().map(|&b| format::printable(b)).collect()
    }
}

/// Text of a word cell. Compact compared to [`format::fmt_word`]: hex has no
/// `0x` prefix and ASCII no quotes (the column header names the format).
pub fn word_cell_text(v: u32, fmt: NumFormat) -> String {
    match fmt {
        NumFormat::Hex => format!("{v:08x}"),
        NumFormat::Ascii => format::ascii4(v),
        other => format::fmt_word(v, other),
    }
}

/// Width of a word cell in characters (long floats are clipped).
pub fn word_cell_chars(fmt: NumFormat) -> usize {
    match fmt {
        NumFormat::Hex => 8,
        NumFormat::Signed => 11,
        NumFormat::Unsigned => 10,
        NumFormat::Binary => 39,
        NumFormat::Ascii => 4,
        NumFormat::Float => 14,
    }
}

/// Width of a double cell in characters (`-1.2345678901234567e-100`).
pub const DOUBLE_CELL_CHARS: usize = 24;

/// Text of a double cell: the 64-bit pattern as an IEEE-754 double.
pub fn double_cell_text(bits: u64) -> String {
    format::double_text(f64::from_bits(bits))
}

/// The doubleword at `addr` (low word at `addr`, high word at `addr + 4`),
/// read without side effects.
pub fn peek_u64(mem: &Memory, addr: u32) -> u64 {
    u64::from(mem.peek_u32(addr)) | u64::from(mem.peek_u32(addr.wrapping_add(4))) << 32
}

/// The 8-byte-aligned doubleword containing the word at `addr`: its address
/// and value. Word `addr` is its low half when `addr` is a multiple of 8.
pub fn double_around(mem: &Memory, addr: u32) -> (u32, u64) {
    let base = addr & !7;
    (base, peek_u64(mem, base))
}

/// Text of a byte cell. Bytes cannot be floats, so `Float` shows hex.
pub fn byte_cell_text(b: u8, fmt: NumFormat) -> String {
    match fmt {
        NumFormat::Hex | NumFormat::Float => format!("{b:02x}"),
        NumFormat::Signed => (b as i8).to_string(),
        NumFormat::Unsigned => b.to_string(),
        NumFormat::Binary => format!("{b:08b}"),
        NumFormat::Ascii => format::printable(b).to_string(),
    }
}

/// Width of a byte cell in characters.
pub fn byte_cell_chars(fmt: NumFormat) -> usize {
    match fmt {
        NumFormat::Hex | NumFormat::Float => 2,
        NumFormat::Signed => 4,
        NumFormat::Unsigned => 3,
        NumFormat::Binary => 8,
        NumFormat::Ascii => 1,
    }
}

/// Numbers read best right-aligned.
pub fn right_aligned(fmt: NumFormat) -> bool {
    matches!(fmt, NumFormat::Signed | NumFormat::Unsigned | NumFormat::Float)
}

/// Symbols whose address lies in `[start, end)` (`end` may be 2^32).
/// `symbols` must be sorted by address, as [`Program::symbols`] is.
pub fn labels_in_range(symbols: &[Symbol], start: u32, end: u64) -> &[Symbol] {
    let lo = symbols.partition_point(|s| s.addr < start);
    let hi = symbols.partition_point(|s| (s.addr as u64) < end);
    if hi > lo { &symbols[lo..hi] } else { &[] }
}

/// The closest label at or before `addr` in the same segment, no further than
/// `max_distance` bytes away: `(name, offset)`.
pub fn nearest_label(symbols: &[Symbol], addr: u32, max_distance: u32) -> Option<(&str, u32)> {
    let i = symbols.partition_point(|s| s.addr <= addr);
    let s = symbols[..i].last()?;
    let off = addr - s.addr;
    (off <= max_distance && Segment::of(s.addr) == Segment::of(addr)).then_some((s.name.as_str(), off))
}

/// `label` or `label+12`.
pub fn label_with_offset(name: &str, off: u32) -> String {
    if off == 0 { name.to_string() } else { format!("{name}+{off}") }
}

/// If `value` looks like an address, say where it points, for tooltips and
/// the stack view: "code: main+8", "data: msg", "stack", ... `heap_ptr` is
/// the current end of the heap (values in `[HEAP_BASE, heap_ptr)` are heap
/// addresses). Returns `None` for values that are probably plain numbers.
pub fn describe_pointer(program: Option<&Program>, value: u32, heap_ptr: u32) -> Option<String> {
    let seg = Segment::of(value);
    let symbols: &[Symbol] = program.map(|p| p.symbols.as_slice()).unwrap_or(&[]);
    if program.is_some_and(|p| p.text_at(value).is_some()) {
        let place = match nearest_label(symbols, value, u32::MAX) {
            Some((name, off)) => label_with_offset(name, off),
            None => format::hex32(value),
        };
        return Some(format!("code: {place}"));
    }
    let labelled = nearest_label(symbols, value, 4096).map(|(n, o)| label_with_offset(n, o));
    match seg {
        Segment::Reserved => None,
        Segment::Text | Segment::KText => labelled.map(|l| format!("code: {l}")),
        Segment::Extern | Segment::Data | Segment::KData => {
            let name = if seg == Segment::KData { "kernel data" } else { seg.name() };
            match labelled {
                Some(l) => Some(format!("{name}: {l}")),
                None if seg == Segment::KData => None,
                None => Some(format!("{name} segment")),
            }
        }
        Segment::Heap => (value < heap_ptr).then(|| "heap (memory from sbrk)".to_string()),
        Segment::Stack => Some("stack".to_string()),
        Segment::Mmio => Devices::contains(value).then(|| "MMIO device register (keyboard / display)".to_string()),
    }
}

/// Resolve the go-to box text into an address. Accepts:
/// * addresses: `0x10010000`, `10010000` (bare digits are hex);
/// * labels: `msg` (case-sensitive; labels win over bare hex like `add`);
/// * registers: `$sp`, `$29`, `$t0`, `pc`;
/// * any of these plus or minus an offset: `msg+8`, `$sp - 0x10`.
pub fn resolve_target(input: &str, program: Option<&Program>, cpu: &CpuState) -> Result<u32, String> {
    let t = input.trim();
    if t.is_empty() {
        return Err("Enter an address (0x10010000), a label (msg), a register ($sp) or e.g. msg+8.".to_string());
    }
    // Split off a trailing `+ offset` / `- offset` (not a leading sign).
    if let Some(pos) = t.char_indices().skip(1).filter(|&(_, c)| c == '+' || c == '-').map(|(i, _)| i).last() {
        let (base_text, rest) = t.split_at(pos);
        let offset_text = rest[1..].trim();
        if !base_text.trim().is_empty() && !offset_text.is_empty() {
            let base = resolve_base(base_text.trim(), program, cpu)?;
            let offset = format::parse_value(offset_text)
                .ok_or_else(|| format!("'{offset_text}' is not a valid offset (e.g. 8, 0x10)."))?;
            return Ok(if rest.starts_with('+') { base.wrapping_add(offset) } else { base.wrapping_sub(offset) });
        }
    }
    resolve_base(t, program, cpu)
}

fn is_identifier(t: &str) -> bool {
    let mut chars = t.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '.')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$')
}

fn resolve_base(t: &str, program: Option<&Program>, cpu: &CpuState) -> Result<u32, String> {
    if let Some(sym) = program.and_then(|p| p.symbol(t)) {
        return Ok(sym.addr);
    }
    let lower = t.to_ascii_lowercase();
    if lower == "pc" || lower == "$pc" {
        return Ok(cpu.pc);
    }
    if t.starts_with('$') {
        return parse_gpr(t)
            .map(|i| cpu.reg(i))
            .ok_or_else(|| format!("'{t}' is not a register. Try $sp, $fp, $gp, $t0 ... or a number like $29."));
    }
    if let Some(a) = format::parse_address(t) {
        return Ok(a);
    }
    if GPR_NAMES.contains(&lower.as_str()) {
        return Err(format!("Registers need a '$': did you mean ${lower}?"));
    }
    if is_identifier(t) {
        return Err(match program {
            None => format!("No program is assembled, so the label '{t}' is unknown. Assemble first (F3)."),
            Some(_) => format!("There is no label named '{t}'. Label names are case-sensitive."),
        });
    }
    Err(format!(
        "Could not understand '{t}'. Enter an address (0x10010000), a label (msg), a register ($sp) or e.g. msg+8."
    ))
}

/// Which words the stack view lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StackLayout {
    /// Address of the first (lowest) listed word.
    pub start: u32,
    /// Number of listed words.
    pub rows: usize,
    /// `$sp` rounded down to a word boundary.
    pub sp: u32,
}

impl StackLayout {
    /// Address of row `i`.
    pub fn addr(&self, i: usize) -> u32 {
        self.start.wrapping_add((i as u32).wrapping_mul(4))
    }
}

/// Lay out the stack view: from `$sp` upward to the initial stack pointer
/// (or `$fp`, if that is higher), at least [`STACK_MIN_WORDS`] words, with
/// `below_words` free words below `$sp` shown first.
pub fn stack_layout(sp: u32, fp: u32, below_words: u32) -> StackLayout {
    let sp_w = sp & !3;
    let mut top = if sp_w <= SP_INIT { SP_INIT } else { sp_w };
    let fp_w = fp & !3;
    if fp_w > top && (fp_w - sp_w) / 4 < STACK_MAX_WORDS {
        top = fp_w;
    }
    let max_possible = ((u32::MAX - sp_w) / 4) as u64 + 1;
    let above =
        (((top - sp_w) / 4) as u64 + 1).max(STACK_MIN_WORDS as u64).min(max_possible).min(STACK_MAX_WORDS as u64);
    let below = below_words.min(sp_w / 4);
    StackLayout { start: sp_w - below * 4, rows: (below as u64 + above) as usize, sp: sp_w }
}

/// `$sp+8`, `$sp+0`, `$sp-4` (byte offset of `addr` from `base`, decimal).
pub fn offset_label(reg: &str, addr: u32, base: u32) -> String {
    let diff = addr.wrapping_sub(base) as i32;
    if diff < 0 { format!("{reg}-{}", diff.unsigned_abs()) } else { format!("{reg}+{diff}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::program::{SourceLoc, TextEntry};

    fn sym(name: &str, addr: u32) -> Symbol {
        Symbol { name: name.to_string(), addr, global: false, loc: SourceLoc::new(0, 1) }
    }

    fn program() -> Program {
        let text = (0..4)
            .map(|i| TextEntry {
                addr: TEXT_BASE + 4 * i,
                word: 0,
                loc: SourceLoc::new(0, i + 1),
                source: "nop".to_string(),
                expansion_index: 0,
                expansion_len: 1,
            })
            .collect();
        Program {
            text,
            symbols: vec![
                sym("main", TEXT_BASE),
                sym("loop", TEXT_BASE + 8),
                sym("msg", DATA_BASE),
                sym("arr", DATA_BASE + 0x20),
                sym("beef", DATA_BASE + 0x40),
            ],
            ..Default::default()
        }
    }

    #[test]
    fn window_placement() {
        assert_eq!(window_base_for(DATA_BASE), DATA_BASE);
        assert_eq!(window_base_for(DATA_BASE + 0x123), DATA_BASE);
        assert_eq!(window_base_for(SP_INIT), (SP_INIT & !15) - LEAD_BYTES);
        assert_eq!(window_base_for(MMIO_BASE), MMIO_BASE.min(max_window_base()));
        assert_eq!(window_base_for(0xffff_fffc), 0xfff0_0000);
        assert_eq!(window_base_for(0), 0);
        assert_eq!(window_base_for(0x5000_0007) % ROW_BYTES, 0);
        assert_eq!(window_rows(0), 65536);
        assert_eq!(window_rows(0xfff0_0000), 65536);
        assert_eq!(window_rows(0xffff_fff0), 1);
        assert_eq!(row_in_window(DATA_BASE, DATA_BASE + 0x25), Some(2));
        assert_eq!(row_in_window(DATA_BASE, DATA_BASE - 1), None);
        assert_eq!(row_in_window(DATA_BASE, DATA_BASE + (1 << 20)), None);
        assert_eq!(row_in_window(0xfff0_0000, 0xffff_ffff), Some(65535));
        assert_eq!(row_address(DATA_BASE, 3), DATA_BASE + 48);
        // Every target lands inside its window.
        for t in [0u32, 0x10, TEXT_BASE, GP_TEST, SP_INIT, KTEXT_BASE, 0x9abc_def0, MMIO_BASE + 12, u32::MAX] {
            let base = window_base_for(t);
            assert!(row_in_window(base, t).is_some(), "target {t:#x} base {base:#x}");
        }
    }

    const GP_TEST: u32 = 0x1000_8000;

    #[test]
    fn row_building() {
        let mut mem = Memory::new();
        mem.poke_u32(DATA_BASE, 0x6c6c_6548); // "Hell"
        mem.poke_u32(DATA_BASE + 4, 0x0000_006f); // "o\0\0\0"
        mem.poke_u32(DATA_BASE + 12, 0xdead_beef);
        let written = |a: u32| a == DATA_BASE + 4 || a == DATA_BASE + 15;
        let row = RowData::read(&mem, DATA_BASE, written);
        assert_eq!(row.addr, DATA_BASE);
        assert_eq!(row.word(0), 0x6c6c_6548);
        assert_eq!(row.word(1), 0x6f);
        assert_eq!(row.word(2), 0);
        assert_eq!(row.word(3), 0xdead_beef);
        assert_eq!(row.word_addr(3), DATA_BASE + 12);
        assert_eq!(row.bytes[0], b'H');
        assert_eq!(row.ascii(), "Hello...........");
        assert!(!row.word_written(0));
        assert!(row.word_written(1));
        assert!(!row.word_written(2));
        assert!(row.word_written(3));
        assert!(row.byte_written(4));
        assert!(!row.byte_written(5));
        assert!(row.byte_written(15));
        // Doublewords: low word first, as `.double` stores them.
        assert_eq!(row.double(0), 0x0000_006f_6c6c_6548);
        assert_eq!(row.double(1), 0xdead_beef_0000_0000);
        assert_eq!(row.double_addr(1), DATA_BASE + 8);
        assert!(row.double_written(0) && row.double_written(1));
        let mut mem = Memory::new();
        mem.poke_u32(DATA_BASE + 8, 0x9999_999a);
        mem.poke_u32(DATA_BASE + 12, 0x3fb9_9999);
        assert_eq!(f64::from_bits(peek_u64(&mem, DATA_BASE + 8)), 0.1);
        assert_eq!(double_around(&mem, DATA_BASE + 12), (DATA_BASE + 8, 0.1f64.to_bits()));
        assert_eq!(double_around(&mem, DATA_BASE + 8).0, DATA_BASE + 8);
    }

    #[test]
    fn row_at_top_of_memory_wraps_safely() {
        let mem = Memory::new();
        let row = RowData::read(&mem, 0xffff_fff0, |_| false);
        assert_eq!(row.word(3), 0);
    }

    #[test]
    fn cell_text() {
        assert_eq!(word_cell_text(42, NumFormat::Hex), "0000002a");
        assert_eq!(word_cell_text(u32::MAX, NumFormat::Signed), "-1");
        assert_eq!(word_cell_text(u32::MAX, NumFormat::Unsigned), "4294967295");
        assert_eq!(word_cell_text(0x6463_6261, NumFormat::Ascii), "abcd");
        assert_eq!(word_cell_text(1.5f32.to_bits(), NumFormat::Float), "1.5");
        for fmt in NumFormat::ALL {
            let widest = [0u32, u32::MAX, 0x8000_0000, 0x7fff_ffff];
            if fmt != NumFormat::Float {
                for v in widest {
                    assert!(word_cell_text(v, fmt).chars().count() <= word_cell_chars(fmt), "{fmt:?}");
                }
            }
            for b in [0u8, 0x7f, 0x80, 0xff] {
                assert!(byte_cell_text(b, fmt).chars().count() <= byte_cell_chars(fmt), "{fmt:?} {b}");
            }
        }
        assert_eq!(byte_cell_text(0xff, NumFormat::Signed), "-1");
        assert_eq!(byte_cell_text(0x41, NumFormat::Ascii), "A");
        assert_eq!(byte_cell_text(0x0a, NumFormat::Ascii), ".");
        assert_eq!(byte_cell_text(0x0a, NumFormat::Float), "0a");
        assert_eq!(byte_cell_text(5, NumFormat::Binary), "00000101");
        assert_eq!(double_cell_text(0.1f64.to_bits()), "0.1");
        for v in [f64::MIN, f64::MIN_POSITIVE, -f64::EPSILON, -1.2345678901234567e-100, f64::NEG_INFINITY, f64::NAN] {
            assert!(double_cell_text(v.to_bits()).chars().count() <= DOUBLE_CELL_CHARS, "{v}");
        }
        assert!(right_aligned(NumFormat::Signed));
        assert!(!right_aligned(NumFormat::Hex));
    }

    #[test]
    fn label_lookup() {
        let p = program();
        let in_row: Vec<&str> =
            labels_in_range(&p.symbols, DATA_BASE, DATA_BASE as u64 + 0x30).iter().map(|s| s.name.as_str()).collect();
        assert_eq!(in_row, ["msg", "arr"]);
        assert!(labels_in_range(&p.symbols, DATA_BASE + 1, DATA_BASE as u64 + 0x20).is_empty());
        assert_eq!(labels_in_range(&p.symbols, 0, 1 << 32).len(), 5);
        assert_eq!(nearest_label(&p.symbols, DATA_BASE + 0x24, 64), Some(("arr", 4)));
        assert_eq!(nearest_label(&p.symbols, DATA_BASE + 0x24, 2), None);
        assert_eq!(nearest_label(&p.symbols, TEXT_BASE - 4, 64), None);
        // Never attribute an address to a label in another segment.
        assert_eq!(nearest_label(&p.symbols, 0x1004_0000, u32::MAX), None);
        assert_eq!(label_with_offset("msg", 0), "msg");
        assert_eq!(label_with_offset("msg", 3), "msg+3");
    }

    #[test]
    fn pointer_descriptions() {
        let p = program();
        assert_eq!(describe_pointer(Some(&p), TEXT_BASE + 12, HEAP_BASE).as_deref(), Some("code: loop+4"));
        assert_eq!(describe_pointer(Some(&p), DATA_BASE + 0x20, HEAP_BASE).as_deref(), Some(".data: arr"));
        assert_eq!(describe_pointer(Some(&p), DATA_BASE + 0x8000, HEAP_BASE).as_deref(), Some(".data segment"));
        assert_eq!(describe_pointer(Some(&p), 42, HEAP_BASE), None);
        assert_eq!(describe_pointer(Some(&p), HEAP_BASE + 8, HEAP_BASE), None);
        assert_eq!(
            describe_pointer(Some(&p), HEAP_BASE + 8, HEAP_BASE + 16).as_deref(),
            Some("heap (memory from sbrk)")
        );
        assert_eq!(describe_pointer(None, SP_INIT, HEAP_BASE).as_deref(), Some("stack"));
        assert_eq!(describe_pointer(None, u32::MAX, HEAP_BASE), None);
        assert!(describe_pointer(None, MMIO_BASE + 4, HEAP_BASE).unwrap().contains("MMIO"));
        assert_eq!(describe_pointer(None, 0x9000_1000, HEAP_BASE), None);
    }

    #[test]
    fn goto_resolution() {
        let p = program();
        let cpu = CpuState::reset(TEXT_BASE);
        let r = |s: &str| resolve_target(s, Some(&p), &cpu);
        assert_eq!(r("0x10010000"), Ok(DATA_BASE));
        assert_eq!(r("10010000"), Ok(DATA_BASE));
        assert_eq!(r("  msg "), Ok(DATA_BASE));
        assert_eq!(r("arr+8"), Ok(DATA_BASE + 0x28));
        assert_eq!(r("arr + 0x10"), Ok(DATA_BASE + 0x30));
        assert_eq!(r("arr-4"), Ok(DATA_BASE + 0x1c));
        assert_eq!(r("beef"), Ok(DATA_BASE + 0x40), "labels win over bare hex");
        assert_eq!(r("0xbeef"), Ok(0xbeef));
        assert_eq!(r("$sp"), Ok(SP_INIT));
        assert_eq!(r("$29"), Ok(SP_INIT));
        assert_eq!(r("$sp+4"), Ok(SP_INIT + 4));
        assert_eq!(r("$gp"), Ok(GP_TEST));
        assert_eq!(r("pc"), Ok(TEXT_BASE));
        assert_eq!(r("main"), Ok(TEXT_BASE));
        assert!(r("").unwrap_err().contains("Enter an address"));
        assert!(r("$xyz").unwrap_err().contains("not a register"));
        assert!(r("sp").unwrap_err().contains("$sp"));
        assert!(r("Msg").unwrap_err().contains("case-sensitive"));
        assert!(r("msg+zz").unwrap_err().contains("offset"));
        assert!(r("1.5.6!").unwrap_err().contains("Could not understand"));
        let none = resolve_target("msg", None, &cpu);
        assert!(none.unwrap_err().contains("Assemble"));
        assert_eq!(resolve_target("0x10", None, &cpu), Ok(0x10));
    }

    #[test]
    fn stack_view_layout() {
        // Initial state: just the word at $sp plus padding up to the minimum.
        let l = stack_layout(SP_INIT, 0, 0);
        assert_eq!(l.start, SP_INIT);
        assert_eq!(l.sp, SP_INIT);
        assert_eq!(l.rows, STACK_MIN_WORDS as usize);
        // After pushing 32 words.
        let sp = SP_INIT - 128;
        let l = stack_layout(sp, 0, 0);
        assert_eq!(l.start, sp);
        assert_eq!(l.rows, 33);
        assert_eq!(l.addr(32), SP_INIT);
        // Free words below $sp come first.
        let l = stack_layout(sp, 0, 4);
        assert_eq!(l.start, sp - 16);
        assert_eq!(l.rows, 37);
        // $fp above the initial $sp extends the list.
        let l = stack_layout(sp, SP_INIT + 64, 0);
        assert_eq!(l.addr(l.rows - 1), SP_INIT + 64);
        // Unaligned $sp is rounded down; near the top of memory the list stops at 2^32.
        let l = stack_layout(0xffff_fff2, 0, 0);
        assert_eq!(l.sp, 0xffff_fff0);
        assert_eq!(l.rows, 4);
        // Very deep stacks are capped.
        let l = stack_layout(0x1000, 0, 0);
        assert_eq!(l.rows, STACK_MAX_WORDS as usize);
        // Below-words never wrap below address 0.
        let l = stack_layout(8, 0, 10);
        assert_eq!(l.start, 0);
    }

    #[test]
    fn offset_labels() {
        assert_eq!(offset_label("$sp", SP_INIT, SP_INIT), "$sp+0");
        assert_eq!(offset_label("$sp", SP_INIT + 8, SP_INIT), "$sp+8");
        assert_eq!(offset_label("$sp", SP_INIT - 4, SP_INIT), "$sp-4");
        assert_eq!(offset_label("$fp", SP_INIT - 12, SP_INIT), "$fp-12");
    }
}
