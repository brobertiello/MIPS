//! Pure (GUI-free) logic behind the Listing, plus small program lookups
//! shared with the Inspector, Labels and Report panels.
//!
//! The Listing shows one code section at a time (`.text` or `.ktext`, WA
//! §5.3.1): a [`RowModel`] lists the words of that section, leaving out the
//! continuation words of multi-word pseudo-instructions while expansions are
//! hidden. Models are built once per program and view, so drawing a frame
//! only touches the rows that are visible.

use crate::format::parse_address;
use mips_core::isa::Op;
use mips_core::layout::KTEXT_BASE;
use mips_core::program::{Program, SourceLoc, Symbol, TextEntry};

/// A code section of the Listing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    /// User code assembled after `.text` (addresses below `0x80000000`).
    User,
    /// Kernel code assembled after `.ktext` (exception handler and friends).
    Kernel,
}

impl Section {
    /// The directive that introduces this section.
    pub fn directive(self) -> &'static str {
        match self {
            Section::User => ".text",
            Section::Kernel => ".ktext",
        }
    }

    /// Short plain-language description of the section.
    pub fn description(self) -> &'static str {
        match self {
            Section::User => "user code",
            Section::Kernel => "kernel code (exception handler)",
        }
    }

    /// The section an instruction address belongs to.
    pub fn of(addr: u32) -> Section {
        if addr < KTEXT_BASE { Section::User } else { Section::Kernel }
    }

    /// Indices into `text` (sorted by address) of this section's words.
    pub fn entries(self, text: &[TextEntry]) -> std::ops::Range<usize> {
        let kernel_start = text.partition_point(|e| e.addr < KTEXT_BASE);
        match self {
            Section::User => 0..kernel_start,
            Section::Kernel => kernel_start..text.len(),
        }
    }
}

/// The rows of one code section of a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowModel {
    /// Indices into `program.text`, in display order.
    pub rows: Vec<usize>,
    pub section: Section,
    /// Continuation words of multi-word statements are rows too.
    pub expansions: bool,
}

impl RowModel {
    /// The rows of `section` of `text` (sorted by address, as [`Program::text`]
    /// is); without `expansions`, only the first word of each statement.
    pub fn build(text: &[TextEntry], section: Section, expansions: bool) -> Self {
        let rows =
            section.entries(text).filter(|&i| expansions || text[i].expansion_index == 0).collect::<Vec<usize>>();
        Self { rows, section, expansions }
    }

    /// The row that shows `program.text[entry]` itself.
    pub fn row_of_entry(&self, entry: usize) -> Option<usize> {
        self.rows.binary_search(&entry).ok()
    }

    /// The row that shows `text[entry]`: its own row, or the row of its
    /// statement's first word while the continuation words are hidden.
    pub fn row_showing(&self, text: &[TextEntry], entry: usize) -> Option<usize> {
        let e = text.get(entry)?;
        self.row_of_entry(entry).or_else(|| self.row_of_entry(entry.checked_sub(usize::from(e.expansion_index))?))
    }

    /// The row that shows the instruction at `addr`, if this section has it.
    pub fn row_of_addr(&self, program: &Program, addr: u32) -> Option<usize> {
        program.text_index(addr).and_then(|i| self.row_showing(&program.text, i))
    }

    /// The address of the row before (`forward == false`) or after the row
    /// showing `addr`; the first row when `addr` is not in this section.
    pub fn adjacent(&self, program: &Program, addr: Option<u32>, forward: bool) -> Option<u32> {
        let row = match addr.and_then(|a| self.row_of_addr(program, a)) {
            Some(row) if forward => row + 1,
            Some(row) => row.checked_sub(1)?,
            None => 0,
        };
        self.rows.get(row).map(|&i| program.text[i].addr)
    }

    /// How many words the row of `text[entry]` hides (the `+N` badge): the
    /// rest of a multi-word statement while expansions are off.
    pub fn hidden_words(&self, entry: &TextEntry) -> u8 {
        if self.expansions || entry.expansion_index != 0 { 0 } else { entry.expansion_len.saturating_sub(1) }
    }
}

/// Every label defined exactly at `addr` (symbols must be sorted by address).
pub fn labels_at(symbols: &[Symbol], addr: u32) -> impl Iterator<Item = &Symbol> {
    let start = symbols.partition_point(|s| s.addr < addr);
    symbols[start..].iter().take_while(move |s| s.addr == addr)
}

/// The labels at `addr` joined with `", "` (empty if there are none).
pub fn label_names_at(symbols: &[Symbol], addr: u32) -> String {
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
pub fn label_offset(symbols: &[Symbol], addr: u32) -> Option<(&str, u32)> {
    let end = symbols.partition_point(|s| s.addr <= addr);
    let last = symbols.get(end.checked_sub(1)?)?;
    let first_at_that_addr = symbols.partition_point(|s| s.addr < last.addr);
    let sym = &symbols[first_at_that_addr];
    (sym.segment() == mips_core::layout::Segment::of(addr)).then(|| (sym.name.as_str(), addr - sym.addr))
}

/// `name` or `name+offset` for `addr`, if a label precedes it in its segment.
pub fn label_offset_text(symbols: &[Symbol], addr: u32) -> Option<String> {
    label_offset(symbols, addr).map(|(name, off)| if off == 0 { name.to_string() } else { format!("{name}+{off}") })
}

/// Split assembly text into its mnemonic and the rest:
/// `"addi $t0, $t0, 1"` → `("addi", " $t0, $t0, 1")`.
pub fn split_mnemonic(text: &str) -> (&str, &str) {
    match text.find(char::is_whitespace) {
        Some(i) => text.split_at(i),
        None => (text, ""),
    }
}

/// What kind of statement produced a text word, for colouring the Source column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceKind {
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
pub fn source_kind(entry: &TextEntry, decoded: Option<Op>) -> SourceKind {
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
pub fn loc_text(program: &Program, loc: SourceLoc) -> String {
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
pub fn resolve_address(input: &str, program: Option<&Program>) -> Result<u32, String> {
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
pub enum GotoTarget {
    /// There is an instruction exactly at the address.
    Exact(usize),
    /// No instruction at the address itself; this is the next one after it.
    Following(usize),
}

/// Find the text entry to show for `addr`: the word at that address, or else
/// the next word after it within the same section. `None` when `addr` is
/// outside the assembled code.
pub fn goto_target(text: &[TextEntry], addr: u32) -> Option<GotoTarget> {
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
pub fn adjacent_entry(text: &[TextEntry], addr: u32, forward: bool) -> Option<u32> {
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

    fn pseudo(addr: u32, line: u32, index: u8, len: u8) -> TextEntry {
        TextEntry { expansion_index: index, expansion_len: len, source: "la $a0, msg".into(), ..entry(addr, line) }
    }

    #[test]
    fn empty_program_has_no_rows() {
        for section in [Section::User, Section::Kernel] {
            let m = RowModel::build(&[], section, true);
            assert!(m.rows.is_empty());
            assert_eq!(m.row_of_entry(0), None);
        }
    }

    #[test]
    fn each_section_has_its_own_rows() {
        let text = vec![entry(0x0040_0000, 1), entry(0x0040_0004, 2), entry(0x8000_0180, 9), entry(0x8000_0184, 10)];
        let user = RowModel::build(&text, Section::User, true);
        let kernel = RowModel::build(&text, Section::Kernel, true);
        assert_eq!(user.rows, vec![0, 1]);
        assert_eq!(kernel.rows, vec![2, 3]);
        assert_eq!(Section::User.entries(&text), 0..2);
        assert_eq!(Section::Kernel.entries(&text), 2..4);
        assert_eq!((Section::of(0x0040_0004), Section::of(0x8000_0180)), (Section::User, Section::Kernel));
        // Every entry maps to the row that displays it, in its own section only.
        assert_eq!(user.row_of_entry(1), Some(1));
        assert_eq!(user.row_of_entry(2), None);
        assert_eq!(kernel.row_of_entry(3), Some(1));
        let p = program(text.clone(), vec![]);
        assert_eq!(kernel.row_of_addr(&p, 0x8000_0184), Some(1));
        assert_eq!(user.row_of_addr(&p, 0x8000_0184), None);
        assert_eq!(user.row_of_addr(&p, 0x0040_0008), None);
        // Only user words: no kernel rows.
        let only_user = &text[..2];
        assert!(RowModel::build(only_user, Section::Kernel, true).rows.is_empty());
    }

    #[test]
    fn hidden_expansions_show_the_statement_row() {
        let text = vec![
            entry(0x0040_0000, 1),
            pseudo(0x0040_0004, 2, 0, 3),
            pseudo(0x0040_0008, 2, 1, 3),
            pseudo(0x0040_000c, 2, 2, 3),
            entry(0x0040_0010, 3),
        ];
        let p = program(text.clone(), vec![]);
        let all = RowModel::build(&text, Section::User, true);
        assert_eq!(all.rows, vec![0, 1, 2, 3, 4]);
        assert_eq!(all.hidden_words(&text[1]), 0);
        let folded = RowModel::build(&text, Section::User, false);
        assert_eq!(folded.rows, vec![0, 1, 4]);
        assert_eq!(folded.hidden_words(&text[1]), 2, "+2 on the first word");
        assert_eq!(folded.hidden_words(&text[0]), 0);
        // A hidden word (the PC, a selection) is shown on its statement's row.
        assert_eq!(folded.row_of_addr(&p, 0x0040_000c), Some(1));
        assert_eq!(folded.row_showing(&text, 2), Some(1));
        assert_eq!(folded.row_of_addr(&p, 0x0040_0010), Some(2));
        // Up/Down move between the rows shown.
        assert_eq!(folded.adjacent(&p, Some(0x0040_0004), true), Some(0x0040_0010));
        assert_eq!(folded.adjacent(&p, Some(0x0040_0008), true), Some(0x0040_0010));
        assert_eq!(folded.adjacent(&p, Some(0x0040_0010), false), Some(0x0040_0004));
        assert_eq!(folded.adjacent(&p, Some(0x0040_0000), false), None);
        assert_eq!(folded.adjacent(&p, Some(0x0040_0010), true), None);
        assert_eq!(folded.adjacent(&p, None, true), Some(0x0040_0000), "nothing selected: the first row");
        assert_eq!(all.adjacent(&p, Some(0x0040_0004), true), Some(0x0040_0008));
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
