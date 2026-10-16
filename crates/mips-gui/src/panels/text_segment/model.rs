//! Pure (GUI-free) logic behind the Text Segment table, plus small program
//! lookups shared with the Inspector and Labels panels.
//!
//! The table shows `program.text` as a flat list of rows: a section header
//! for the user `.text` words, the words themselves, then (if present) a
//! header for the kernel `.ktext` words followed by those words. The model is
//! built once per assembled program, so drawing a frame only touches the
//! rows that are visible.

use crate::format::{hex32, parse_address};
use mips_core::isa::Op;
use mips_core::layout::{EXCEPTION_HANDLER, KTEXT_BASE};
use mips_core::program::{Program, SourceLoc, Symbol, TextEntry};
use std::ops::Range;

/// A code section of the text table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Section {
    /// User code assembled after `.text` (addresses below `0x80000000`).
    User,
    /// Kernel code assembled after `.ktext` (exception handler and friends).
    Kernel,
}

impl Section {
    /// The directive that introduces this section.
    pub(crate) fn directive(self) -> &'static str {
        match self {
            Section::User => ".text",
            Section::Kernel => ".ktext",
        }
    }

    /// Short plain-language description of the section.
    pub(crate) fn description(self) -> &'static str {
        match self {
            Section::User => "user code",
            Section::Kernel => "kernel code (exception handler)",
        }
    }
}

/// One row of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Row {
    /// A header introducing a section.
    Header(Section),
    /// The instruction word at this index of `program.text`.
    Entry(usize),
}

/// All rows of the table for one program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct RowModel {
    /// Rows in display order.
    pub(crate) rows: Vec<Row>,
    /// Index into `program.text` of the first kernel word (`entries` if none).
    kernel_start: usize,
    /// Total number of instruction words.
    entries: usize,
}

impl RowModel {
    /// Build the rows for `text`, which must be sorted by address (as
    /// [`Program::text`] is).
    pub(crate) fn build(text: &[TextEntry]) -> Self {
        let kernel_start = text.partition_point(|e| e.addr < KTEXT_BASE);
        let mut rows = Vec::with_capacity(text.len() + 2);
        if kernel_start > 0 {
            rows.push(Row::Header(Section::User));
            rows.extend((0..kernel_start).map(Row::Entry));
        }
        if kernel_start < text.len() {
            rows.push(Row::Header(Section::Kernel));
            rows.extend((kernel_start..text.len()).map(Row::Entry));
        }
        Self { rows, kernel_start, entries: text.len() }
    }

    /// Indices into `program.text` of the words in `section`.
    pub(crate) fn section_entries(&self, section: Section) -> Range<usize> {
        match section {
            Section::User => 0..self.kernel_start,
            Section::Kernel => self.kernel_start..self.entries,
        }
    }

    /// The row that shows `program.text[entry]`.
    pub(crate) fn row_of_entry(&self, entry: usize) -> Option<usize> {
        if entry >= self.entries {
            return None;
        }
        let headers_before = usize::from(self.kernel_start > 0) + usize::from(entry >= self.kernel_start);
        Some(entry + headers_before)
    }

    /// The row that shows the instruction at `addr`, if there is one.
    pub(crate) fn row_of_addr(&self, program: &Program, addr: u32) -> Option<usize> {
        program.text_index(addr).and_then(|i| self.row_of_entry(i))
    }

    /// Text of a section's header row, e.g.
    /// `.text — user code · 12 words · 0x00400000 – 0x0040002f`.
    pub(crate) fn header_text(&self, section: Section, text: &[TextEntry]) -> String {
        let range = self.section_entries(section);
        let count = range.len();
        let words = if count == 1 { "1 word".to_string() } else { format!("{count} words") };
        let span = match (text.get(range.start), range.end.checked_sub(1).and_then(|i| text.get(i))) {
            (Some(first), Some(last)) => {
                format!(" · {} – {}", hex32(first.addr), hex32(last.addr.wrapping_add(3)))
            }
            _ => String::new(),
        };
        let handler = if section == Section::Kernel && text.iter().any(|e| e.addr == EXCEPTION_HANDLER) {
            format!(" · handler at {}", hex32(EXCEPTION_HANDLER))
        } else {
            String::new()
        };
        format!("{} — {} · {words}{span}{handler}", section.directive(), section.description())
    }
}

/// Every label defined exactly at `addr` (symbols must be sorted by address).
pub(crate) fn labels_at(symbols: &[Symbol], addr: u32) -> impl Iterator<Item = &Symbol> {
    let start = symbols.partition_point(|s| s.addr < addr);
    symbols[start..].iter().take_while(move |s| s.addr == addr)
}

/// The labels at `addr` joined with `", "` (empty if there are none).
pub(crate) fn label_names_at(symbols: &[Symbol], addr: u32) -> String {
    let mut out = String::new();
    for s in labels_at(symbols, addr) {
        if !out.is_empty() {
            out.push_str(", ");
        }
        out.push_str(&s.name);
    }
    out
}

/// The closest label at or before `addr` in the same memory segment, with the
/// byte offset from it: `("loop", 8)` reads as `loop+8`.
pub(crate) fn label_offset(symbols: &[Symbol], addr: u32) -> Option<(&str, u32)> {
    let end = symbols.partition_point(|s| s.addr <= addr);
    let last = symbols.get(end.checked_sub(1)?)?;
    let first_at_that_addr = symbols.partition_point(|s| s.addr < last.addr);
    let sym = &symbols[first_at_that_addr];
    (sym.segment() == mips_core::layout::Segment::of(addr)).then(|| (sym.name.as_str(), addr - sym.addr))
}

/// `name` or `name+offset` for `addr`, if a label precedes it in its segment.
pub(crate) fn label_offset_text(symbols: &[Symbol], addr: u32) -> Option<String> {
    label_offset(symbols, addr).map(|(name, off)| if off == 0 { name.to_string() } else { format!("{name}+{off}") })
}

/// Split assembly text into its mnemonic and the rest:
/// `"addi $t0, $t0, 1"` → `("addi", " $t0, $t0, 1")`.
pub(crate) fn split_mnemonic(text: &str) -> (&str, &str) {
    match text.find(char::is_whitespace) {
        Some(i) => text.split_at(i),
        None => (text, ""),
    }
}

/// What kind of statement produced a text word, for colouring the Source column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SourceKind {
    /// A real instruction written as-is.
    Real,
    /// A pseudo-instruction (or an alternate form) that the assembler turned
    /// into different real instruction(s).
    Pseudo,
    /// A directive that emitted the word directly (`.word` in `.text`).
    Directive,
}

/// Classify the statement behind `entry`. `decoded` is the real instruction
/// the word decodes to, if any.
pub(crate) fn source_kind(entry: &TextEntry, decoded: Option<Op>) -> SourceKind {
    let (mnemonic, _) = split_mnemonic(entry.source.trim_start());
    if mnemonic.starts_with('.') {
        SourceKind::Directive
    } else if entry.is_expanded() {
        SourceKind::Pseudo
    } else if decoded.is_some_and(|op| op.mnemonic().eq_ignore_ascii_case(mnemonic)) {
        SourceKind::Real
    } else {
        SourceKind::Pseudo
    }
}

/// A source location as shown to the user: `12` for the main file,
/// `macros.asm:12` for an included file.
pub(crate) fn loc_text(program: &Program, loc: SourceLoc) -> String {
    if loc.file == 0 {
        return loc.line.to_string();
    }
    match program.files.get(usize::from(loc.file)) {
        Some(f) if !f.name.is_empty() => format!("{}:{}", f.name, loc.line),
        _ => format!("file {}:{}", loc.file, loc.line),
    }
}

/// Resolve what the user typed into an address box: a label of the program
/// (exact, case-sensitive) or an address (`0x00400010`, bare hex `400010`, or
/// any form [`parse_address`] accepts).
pub(crate) fn resolve_address(input: &str, program: Option<&Program>) -> Result<u32, String> {
    let t = input.trim();
    if t.is_empty() {
        return Err("Type an address (e.g. 0x00400010) or a label name.".to_string());
    }
    if let Some(sym) = program.and_then(|p| p.symbol(t)) {
        return Ok(sym.addr);
    }
    if let Some(addr) = parse_address(t) {
        return Ok(addr);
    }
    Err(match program {
        Some(_) => format!("\"{t}\" is not a label of this program or a valid address."),
        None => format!("\"{t}\" is not a valid address (labels work once the program is assembled)."),
    })
}

/// Where a go-to request lands in the text table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GotoTarget {
    /// There is an instruction exactly at the address.
    Exact(usize),
    /// No instruction at the address itself; this is the next one after it.
    Following(usize),
}

/// Find the text entry to show for `addr`: the word at that address, or else
/// the next word after it within the same section. `None` when `addr` is
/// outside the assembled code.
pub(crate) fn goto_target(text: &[TextEntry], addr: u32) -> Option<GotoTarget> {
    let i = text.partition_point(|e| e.addr < addr);
    let entry = text.get(i)?;
    if entry.addr == addr {
        return Some(GotoTarget::Exact(i));
    }
    // Only land on a following word when `addr` lies inside the code of the
    // same section (between two words, or inside a misaligned word).
    let prev = text.get(i.checked_sub(1)?)?;
    let same_section = (prev.addr < KTEXT_BASE) == (entry.addr < KTEXT_BASE);
    (same_section && addr > prev.addr).then_some(GotoTarget::Following(i))
}

/// The address of the instruction word before (`forward == false`) or after
/// `addr` in `text`. `addr` itself need not be an instruction address.
pub(crate) fn adjacent_entry(text: &[TextEntry], addr: u32, forward: bool) -> Option<u32> {
    let i = text.partition_point(|e| e.addr < addr);
    let j =
        if forward { if text.get(i).is_some_and(|e| e.addr == addr) { i + 1 } else { i } } else { i.checked_sub(1)? };
    text.get(j).map(|e| e.addr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::program::SourceFile;

    fn entry(addr: u32, line: u32) -> TextEntry {
        TextEntry {
            addr,
            word: 0,
            loc: SourceLoc::new(0, line),
            source: "nop".into(),
            expansion_index: 0,
            expansion_len: 1,
        }
    }

    fn sym(name: &str, addr: u32) -> Symbol {
        Symbol { name: name.into(), addr, global: false, loc: SourceLoc::new(0, 1) }
    }

    fn program(text: Vec<TextEntry>, symbols: Vec<Symbol>) -> Program {
        Program { text, symbols, ..Default::default() }
    }

    #[test]
    fn empty_program_has_no_rows() {
        let m = RowModel::build(&[]);
        assert!(m.rows.is_empty());
        assert_eq!(m.row_of_entry(0), None);
    }

    #[test]
    fn user_only_rows() {
        let text = vec![entry(0x0040_0000, 1), entry(0x0040_0004, 2)];
        let m = RowModel::build(&text);
        assert_eq!(m.rows, vec![Row::Header(Section::User), Row::Entry(0), Row::Entry(1)]);
        assert_eq!(m.row_of_entry(0), Some(1));
        assert_eq!(m.row_of_entry(1), Some(2));
        assert_eq!(m.row_of_entry(2), None);
        assert_eq!(m.section_entries(Section::User), 0..2);
        assert!(m.section_entries(Section::Kernel).is_empty());
    }

    #[test]
    fn kernel_only_rows() {
        let text = vec![entry(0x8000_0180, 1)];
        let m = RowModel::build(&text);
        assert_eq!(m.rows, vec![Row::Header(Section::Kernel), Row::Entry(0)]);
        assert_eq!(m.row_of_entry(0), Some(1));
    }

    #[test]
    fn user_then_kernel_rows() {
        let text = vec![entry(0x0040_0000, 1), entry(0x0040_0004, 2), entry(0x8000_0180, 9), entry(0x8000_0184, 10)];
        let m = RowModel::build(&text);
        assert_eq!(
            m.rows,
            vec![
                Row::Header(Section::User),
                Row::Entry(0),
                Row::Entry(1),
                Row::Header(Section::Kernel),
                Row::Entry(2),
                Row::Entry(3),
            ]
        );
        // Every entry maps to the row that displays it.
        for i in 0..text.len() {
            let row = m.row_of_entry(i).unwrap();
            assert_eq!(m.rows[row], Row::Entry(i));
        }
        let p = program(text.clone(), vec![]);
        assert_eq!(m.row_of_addr(&p, 0x8000_0184), Some(5));
        assert_eq!(m.row_of_addr(&p, 0x0040_0008), None);
    }

    #[test]
    fn header_texts() {
        let text = vec![entry(0x0040_0000, 1), entry(0x0040_0004, 2), entry(0x8000_0180, 9)];
        let m = RowModel::build(&text);
        assert_eq!(m.header_text(Section::User, &text), ".text — user code · 2 words · 0x00400000 – 0x00400007");
        assert_eq!(
            m.header_text(Section::Kernel, &text),
            ".ktext — kernel code (exception handler) · 1 word · 0x80000180 – 0x80000183 · handler at 0x80000180"
        );
    }

    #[test]
    fn labels_lookup() {
        let symbols = vec![sym("main", 0x0040_0000), sym("start", 0x0040_0000), sym("loop", 0x0040_0008)];
        let names: Vec<&str> = labels_at(&symbols, 0x0040_0000).map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["main", "start"]);
        assert_eq!(label_names_at(&symbols, 0x0040_0000), "main, start");
        assert_eq!(label_names_at(&symbols, 0x0040_0004), "");
        assert_eq!(label_names_at(&symbols, 0x0040_0008), "loop");
    }

    #[test]
    fn label_offsets() {
        let symbols = vec![sym("main", 0x0040_0000), sym("loop", 0x0040_0008), sym("msg", 0x1001_0000)];
        assert_eq!(label_offset(&symbols, 0x0040_0000), Some(("main", 0)));
        assert_eq!(label_offset(&symbols, 0x0040_0004), Some(("main", 4)));
        assert_eq!(label_offset(&symbols, 0x0040_0010), Some(("loop", 8)));
        assert_eq!(label_offset_text(&symbols, 0x0040_0010).as_deref(), Some("loop+8"));
        assert_eq!(label_offset_text(&symbols, 0x0040_0008).as_deref(), Some("loop"));
        // Before the first label, or in a segment whose nearest label is elsewhere.
        assert_eq!(label_offset(&symbols, 0x0010_0000), None);
        assert_eq!(label_offset(&symbols, 0x8000_0180), None);
        assert_eq!(label_offset(&symbols, 0x1001_0004), Some(("msg", 4)));
        assert_eq!(label_offset(&[], 0x0040_0000), None);
    }

    #[test]
    fn mnemonic_split() {
        assert_eq!(split_mnemonic("addi $t0, $t0, 1"), ("addi", " $t0, $t0, 1"));
        assert_eq!(split_mnemonic("syscall"), ("syscall", ""));
        assert_eq!(split_mnemonic(""), ("", ""));
    }

    #[test]
    fn source_kinds() {
        let mut e = entry(0x0040_0000, 1);
        e.source = "addi $t0, $t0, 1".into();
        assert_eq!(source_kind(&e, Some(Op::Addi)), SourceKind::Real);
        e.source = "ADDI $t0, $t0, 1".into();
        assert_eq!(source_kind(&e, Some(Op::Addi)), SourceKind::Real);
        // Single-word pseudo-instructions assemble to a different real mnemonic.
        e.source = "li $t0, 5".into();
        assert_eq!(source_kind(&e, Some(Op::Addiu)), SourceKind::Pseudo);
        e.source = "nop".into();
        assert_eq!(source_kind(&e, Some(Op::Sll)), SourceKind::Pseudo);
        // Multi-word expansions are pseudo even when the mnemonic is also real.
        e.source = "mul $t0, $t1, 100".into();
        e.expansion_len = 2;
        assert_eq!(source_kind(&e, Some(Op::Mul)), SourceKind::Pseudo);
        e.source = ".word 0x12345678".into();
        e.expansion_len = 1;
        assert_eq!(source_kind(&e, None), SourceKind::Directive);
    }

    #[test]
    fn location_text() {
        let mut p = program(vec![], vec![]);
        p.files = vec![
            SourceFile { name: "main.asm".into(), path: None },
            SourceFile { name: "macros.asm".into(), path: None },
        ];
        assert_eq!(loc_text(&p, SourceLoc::new(0, 12)), "12");
        assert_eq!(loc_text(&p, SourceLoc::new(1, 3)), "macros.asm:3");
        assert_eq!(loc_text(&p, SourceLoc::new(5, 3)), "file 5:3");
    }

    #[test]
    fn address_resolution() {
        let p = program(vec![], vec![sym("main", 0x0040_0000), sym("data1", 0x1001_0000)]);
        assert_eq!(resolve_address("main", Some(&p)), Ok(0x0040_0000));
        assert_eq!(resolve_address("  data1 ", Some(&p)), Ok(0x1001_0000));
        assert_eq!(resolve_address("0x00400010", Some(&p)), Ok(0x0040_0010));
        assert_eq!(resolve_address("400010", None), Ok(0x0040_0010));
        assert!(resolve_address("", Some(&p)).is_err());
        assert!(resolve_address("nowhere", Some(&p)).unwrap_err().contains("nowhere"));
        assert!(resolve_address("nowhere", None).unwrap_err().contains("assembled"));
    }

    #[test]
    fn adjacent_entries() {
        let text = vec![entry(0x0040_0000, 1), entry(0x0040_0004, 2), entry(0x8000_0180, 3)];
        assert_eq!(adjacent_entry(&text, 0x0040_0000, true), Some(0x0040_0004));
        assert_eq!(adjacent_entry(&text, 0x0040_0004, true), Some(0x8000_0180));
        assert_eq!(adjacent_entry(&text, 0x8000_0180, true), None);
        assert_eq!(adjacent_entry(&text, 0x0040_0000, false), None);
        assert_eq!(adjacent_entry(&text, 0x8000_0180, false), Some(0x0040_0004));
        // From an address between words.
        assert_eq!(adjacent_entry(&text, 0x0040_0002, true), Some(0x0040_0004));
        assert_eq!(adjacent_entry(&text, 0x0040_0002, false), Some(0x0040_0000));
        assert_eq!(adjacent_entry(&[], 0x0040_0000, true), None);
    }

    #[test]
    fn goto_targets() {
        let text = vec![entry(0x0040_0000, 1), entry(0x0040_0004, 2), entry(0x0040_0010, 3), entry(0x8000_0180, 4)];
        assert_eq!(goto_target(&text, 0x0040_0004), Some(GotoTarget::Exact(1)));
        assert_eq!(goto_target(&text, 0x0040_0006), Some(GotoTarget::Following(2)));
        assert_eq!(goto_target(&text, 0x0040_0008), Some(GotoTarget::Following(2)));
        assert_eq!(goto_target(&text, 0x8000_0180), Some(GotoTarget::Exact(3)));
        // Before the first word, between sections, and after the last word.
        assert_eq!(goto_target(&text, 0x0000_0010), None);
        assert_eq!(goto_target(&text, 0x1001_0000), None);
        assert_eq!(goto_target(&text, 0x8000_0200), None);
    }
}
