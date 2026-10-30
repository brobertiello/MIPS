//! The Assemble listing's .data view model (WA §5.3.5): pure, built once per
//! program from its data declarations and their initial bytes.
//!
//! Every 4-byte word inside a declaration is one row: its address, the
//! initial word (little-endian), and the declaration form of that word
//! (`.word 87`, `.half 1, 2`, `.byte 1, 2, 3, 0`, `.ascii "Recu"`,
//! `.float 3.1415927`, `.double 1.79…e308 (low word)`). A `.space` (or
//! `.extern`) area is all zeros at load time, so it is one row,
//! `.space 64 (zeros)`, spanning the whole run. The first row of a
//! declaration carries its line and labels; the source text itself is read
//! by the panel ([`declaration_text`]).

use crate::format::{double_text, float_text};
use crate::panels::symbols::vars::quoted;
use mips_core::layout::Segment;
use mips_core::program::{DataChunk, DataKind, Program, SourceLoc};

/// One row of the .data view.
#[derive(Clone, Debug, PartialEq)]
pub struct DataRow {
    /// Address of the row's first byte.
    pub addr: u32,
    /// Bytes of the declaration the row covers (4, fewer at the end of a
    /// declaration, or the whole run of a collapsed `.space`).
    pub len: u32,
    /// The initial word at `addr` (little-endian; bytes nothing initialised read 0).
    pub word: u32,
    /// The declaration form of this word, e.g. `.word 87`.
    pub basic: String,
    /// Index into `program.data_items`.
    pub item: usize,
    /// The first row of its declaration (it shows the line, labels and source).
    pub first: bool,
    /// The declaration's line.
    pub loc: SourceLoc,
}

impl DataRow {
    /// Whether `addr` lies in the bytes this row covers.
    pub fn contains(&self, addr: u32) -> bool {
        addr >= self.addr && addr - self.addr < self.len.max(1)
    }
}

/// Every row of the .data view of one program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DataModel {
    pub rows: Vec<DataRow>,
    /// Declarations shown.
    pub declarations: usize,
    /// Bytes they declare (`.space` included).
    pub bytes: u64,
}

impl DataModel {
    /// The rows of `program`'s user data (`.data` and `.extern`; `.kdata` is
    /// not part of this view).
    pub fn build(program: &Program) -> DataModel {
        let bytes = InitialBytes::new(&program.data);
        let mut model = DataModel::default();
        for (index, item) in program.data_items.iter().enumerate() {
            if Segment::of(item.addr) == Segment::KData {
                continue;
            }
            model.declarations += 1;
            model.bytes += u64::from(item.size);
            let row = |addr: u32, len: u32, basic: String, first: bool| DataRow {
                addr,
                len,
                word: bytes.word(addr),
                basic,
                item: index,
                first,
                loc: item.loc,
            };
            match item.kind {
                DataKind::Space | DataKind::Extern => {
                    let basic = format!("{} {} (zeros)", item.kind.directive(), item.size);
                    model.rows.push(row(item.addr, item.size, basic, true));
                }
                kind => {
                    let words = item.size.div_ceil(4).max(1);
                    for k in 0..words {
                        let addr = item.addr.wrapping_add(4 * k);
                        let len = (item.size - (4 * k).min(item.size)).min(4);
                        let basic = basic_text(kind, &bytes, item.addr, item.size, addr, len);
                        model.rows.push(row(addr, len, basic, k == 0));
                    }
                }
            }
        }
        model
    }

    /// The row whose bytes contain `addr`.
    pub fn row_of_addr(&self, addr: u32) -> Option<usize> {
        let i = self.rows.partition_point(|r| r.addr <= addr);
        let row = i.checked_sub(1)?;
        self.rows[row].contains(addr).then_some(row)
    }

    /// `[start, end)` of the declarations shown.
    pub fn range(&self) -> Option<(u32, u32)> {
        let first = self.rows.first()?;
        let end = self.rows.iter().map(|r| r.addr.wrapping_add(r.len)).max()?;
        Some((first.addr, end))
    }
}

/// The initial data bytes, looked up by address.
struct InitialBytes<'a> {
    chunks: Vec<&'a DataChunk>,
}

impl<'a> InitialBytes<'a> {
    fn new(chunks: &'a [DataChunk]) -> Self {
        let mut chunks: Vec<&DataChunk> = chunks.iter().collect();
        chunks.sort_by_key(|c| c.addr);
        Self { chunks }
    }

    fn byte(&self, addr: u32) -> u8 {
        let i = self.chunks.partition_point(|c| c.addr <= addr);
        let Some(chunk) = i.checked_sub(1).map(|i| self.chunks[i]) else { return 0 };
        chunk.bytes.get((addr - chunk.addr) as usize).copied().unwrap_or(0)
    }

    fn bytes(&self, addr: u32, len: u32) -> Vec<u8> {
        (0..len).map(|k| self.byte(addr.wrapping_add(k))).collect()
    }

    fn word(&self, addr: u32) -> u32 {
        let b = self.bytes(addr, 4);
        u32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }
}

/// The declaration form of the `len` bytes at `addr` of a declaration of
/// `kind` that starts at `start` and is `size` bytes long.
fn basic_text(kind: DataKind, bytes: &InitialBytes, start: u32, size: u32, addr: u32, len: u32) -> String {
    let raw = bytes.bytes(addr, len);
    let list = |values: Vec<String>| format!("{} {}", kind.directive(), values.join(", "));
    match kind {
        DataKind::Word => list(vec![(bytes.word(addr) as i32).to_string()]),
        DataKind::Float => list(vec![float_text(f32::from_bits(bytes.word(addr)))]),
        DataKind::Half => {
            list(raw.chunks(2).map(|h| i16::from_le_bytes([h[0], *h.get(1).unwrap_or(&0)]).to_string()).collect())
        }
        DataKind::Byte => list(raw.iter().map(|&b| (b as i8).to_string()).collect()),
        DataKind::Double => {
            // Which half of its double this word is.
            let offset = addr.wrapping_sub(start) % 8;
            let lo = addr.wrapping_sub(offset);
            let value = f64::from_bits(u64::from(bytes.word(lo)) | (u64::from(bytes.word(lo.wrapping_add(4))) << 32));
            let half = if offset == 0 { "low word" } else { "high word" };
            format!(".double {} ({half})", short_number(&double_text(value)))
        }
        DataKind::Ascii => format!(".ascii {}", quoted(&raw, usize::MAX)),
        DataKind::Asciiz => {
            // The row that holds the declaration's final NUL shows it as `.asciiz`.
            let last = addr.wrapping_add(len) == start.wrapping_add(size);
            match raw.split_last() {
                Some((0, body)) if last => format!(".asciiz {}", quoted(body, usize::MAX)),
                _ => format!(".ascii {}", quoted(&raw, usize::MAX)),
            }
        }
        DataKind::Space | DataKind::Extern => format!("{} {len} (zeros)", kind.directive()),
    }
}

/// A long number cut to fit the BASIC column: `1.7976931348623157e308` →
/// `1.79…e308`, `0.30000000000000004` → `0.30000000…`.
pub fn short_number(text: &str) -> String {
    const MAX: usize = 12;
    if text.chars().count() <= MAX {
        return text.to_string();
    }
    match text.split_once('e') {
        Some((mantissa, exp)) => format!("{}…e{exp}", mantissa.chars().take(4).collect::<String>()),
        None => format!("{}…", text.chars().take(10).collect::<String>()),
    }
}

/// The declaration a source line holds, without its labels and comment:
/// `s_title: .asciiz "Hi\n"   # title` → `.asciiz "Hi\n"`.
pub fn declaration_text(line: &str) -> String {
    let code = strip_comment(line).trim();
    let mut rest = code;
    // Leading `name:` labels (a label never contains a quote or a space).
    while let Some(colon) = rest.find(':') {
        let head = &rest[..colon];
        if head.is_empty() || head.contains(|c: char| c.is_whitespace() || c == '"' || c == '\'') {
            break;
        }
        rest = rest[colon + 1..].trim_start();
    }
    rest.to_string()
}

/// A line without its `#` comment (a `#` inside a string or character literal stays).
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' => return &line[..i],
            None => {}
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::assembler::{AsmOptions, assemble};
    use mips_core::layout::DATA_BASE;
    use mips_core::program::DataItem;

    fn program(src: &str) -> Program {
        assemble(src, &AsmOptions::default()).unwrap_or_else(|d| panic!("{d:?}"))
    }

    fn basics(m: &DataModel) -> Vec<&str> {
        m.rows.iter().map(|r| r.basic.as_str()).collect()
    }

    #[test]
    fn words_halves_and_bytes_are_one_row_per_word() {
        let p = program(".data\nw: .word 87, -1\nh: .half 1, 2, 3\nb: .byte 1, 2, 3, 0, 200\n.text\nmain: nop\n");
        let m = DataModel::build(&p);
        assert_eq!(
            basics(&m),
            [".word 87", ".word -1", ".half 1, 2", ".half 3", ".byte 1, 2, 3, 0", ".byte -56"],
            "{m:#?}"
        );
        assert_eq!(m.rows[0].addr, DATA_BASE);
        assert_eq!(m.rows[0].word, 87);
        assert_eq!(m.rows[1].word, u32::MAX);
        assert!(m.rows[0].first && !m.rows[1].first && m.rows[2].first && !m.rows[3].first);
        assert_eq!((m.rows[3].addr, m.rows[3].len), (DATA_BASE + 12, 2));
        assert_eq!((m.declarations, m.bytes), (3, 8 + 6 + 5));
        assert_eq!(m.rows[0].loc.line, 2);
        assert_eq!(m.rows[4].loc.line, 4);
    }

    #[test]
    fn strings_are_quoted_four_bytes_at_a_time() {
        let p = program(".data\ns: .asciiz \"Recursive\\n\"\nt: .ascii \"ab\\\"c\"\n.text\nmain: nop\n");
        let m = DataModel::build(&p);
        assert_eq!(
            basics(&m),
            [".ascii \"Recu\"", ".ascii \"rsiv\"", ".asciiz \"e\\n\"", ".ascii \"ab\\\"c\""],
            "{m:#?}"
        );
        assert_eq!(m.rows[0].word, u32::from_le_bytes(*b"Recu"));
        // The last row of the .asciiz holds its NUL; .ascii has none.
        assert_eq!((m.rows[2].addr, m.rows[2].len), (DATA_BASE + 8, 3));
        assert_eq!(m.rows[3].addr, DATA_BASE + 11, "declarations need not be word-aligned");
    }

    #[test]
    fn space_runs_collapse_into_one_row() {
        let p = program(".data\nbuf: .space 64\nx: .word 5\n.text\nmain: nop\n");
        let m = DataModel::build(&p);
        assert_eq!(basics(&m), [".space 64 (zeros)", ".word 5"]);
        assert_eq!((m.rows[0].addr, m.rows[0].len, m.rows[0].word), (DATA_BASE, 64, 0));
        assert_eq!(m.row_of_addr(DATA_BASE + 40), Some(0), "the run is one row");
        assert_eq!(m.row_of_addr(DATA_BASE + 64), Some(1));
        assert_eq!(m.row_of_addr(DATA_BASE + 68), None);
        assert_eq!(m.range(), Some((DATA_BASE, DATA_BASE + 68)));
        assert_eq!((m.declarations, m.bytes), (2, 68));
    }

    #[test]
    fn doubles_take_two_rows_and_floats_one() {
        let p = program(".data\nd: .double 1.7976931348623157e308, 2.5\nf: .float 3.1415927\n.text\nmain: nop\n");
        let m = DataModel::build(&p);
        assert_eq!(
            basics(&m),
            [
                ".double 1.79…e308 (low word)",
                ".double 1.79…e308 (high word)",
                ".double 2.5 (low word)",
                ".double 2.5 (high word)",
                ".float 3.1415927",
            ],
            "{m:#?}"
        );
        assert_eq!(m.rows[1].word, (f64::MAX.to_bits() >> 32) as u32);
    }

    #[test]
    fn kernel_data_is_not_in_the_view() {
        let mut p = program(".data\nx: .word 1\n.text\nmain: nop\n");
        p.data_items.push(DataItem {
            addr: mips_core::layout::KDATA_BASE,
            kind: DataKind::Word,
            size: 4,
            labels: vec![],
            loc: SourceLoc::new(0, 9),
        });
        assert_eq!(DataModel::build(&p).rows.len(), 1);
        assert_eq!(DataModel::build(&Program::default()), DataModel::default());
    }

    #[test]
    fn long_numbers_are_shortened() {
        assert_eq!(short_number("1.7976931348623157e308"), "1.79…e308");
        assert_eq!(short_number("0.30000000000000004"), "0.30000000…");
        assert_eq!(short_number("2.5"), "2.5");
    }

    #[test]
    fn declaration_text_drops_labels_and_comments() {
        assert_eq!(declaration_text("s_title: .asciiz \"Hi # there\\n\"   # title"), ".asciiz \"Hi # there\\n\"");
        assert_eq!(declaration_text("  a: b:  .word 1, 2"), ".word 1, 2");
        assert_eq!(declaration_text("        .byte ':'"), ".byte ':'");
        assert_eq!(declaration_text("# only a comment"), "");
    }
}
