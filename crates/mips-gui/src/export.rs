//! Exporting the assembled program: machine-code dumps (hex words, binary
//! text, raw little-endian bytes), a listing with addresses, machine code,
//! basic instructions and source, and a hex dump of the data segments.
//!
//! Everything here is pure: the caller supplies the [`Program`] and a byte
//! reader for current memory contents, and writes the result to disk.

use crate::format::printable;
use mips_core::isa::{DisasmOptions, decode, disassemble};
use mips_core::layout::Segment;
use mips_core::program::{Program, SourceLoc, TextEntry};

/// Largest address span a single export will cover (guards against programs
/// that place code or data at two far-apart addresses).
pub const MAX_SPAN: u32 = 16 * 1024 * 1024;

/// The available export formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExportKind {
    /// User `.text` as one 8-digit hexadecimal word per line (MARS "Hexadecimal Text").
    TextHex,
    /// User `.text` as one 32-digit binary word per line (MARS "Binary Text").
    TextBinary,
    /// User `.text` as raw little-endian bytes (MARS "Binary").
    TextRaw,
    /// Hex + ASCII dump of the data segments, from current memory.
    DataDump,
    /// Address, machine code, basic instruction and source for every word.
    Listing,
}

impl ExportKind {
    /// Every export, in menu order.
    pub const ALL: [ExportKind; 5] =
        [ExportKind::TextHex, ExportKind::TextBinary, ExportKind::TextRaw, ExportKind::DataDump, ExportKind::Listing];

    /// Menu item text.
    pub fn menu_label(self) -> &'static str {
        match self {
            ExportKind::TextHex => "Text segment as hex words…",
            ExportKind::TextBinary => "Text segment as binary text…",
            ExportKind::TextRaw => "Text segment as raw bytes…",
            ExportKind::DataDump => "Data segment dump…",
            ExportKind::Listing => "Listing (address, code, source)…",
        }
    }

    /// Menu item tooltip.
    pub fn tooltip(self) -> &'static str {
        match self {
            ExportKind::TextHex => {
                "Save the machine code of the user .text segment as text, one 32-bit word per line in \
                 hexadecimal (e.g. 2008000a). Gaps between words are filled with zeros."
            }
            ExportKind::TextBinary => {
                "Save the machine code of the user .text segment as text, one 32-bit word per line \
                 written as 32 binary digits."
            }
            ExportKind::TextRaw => {
                "Save the machine code of the user .text segment as a binary file: 4 bytes per \
                 instruction, little-endian (lowest byte first), exactly as it sits in memory."
            }
            ExportKind::DataDump => {
                "Save a hex + ASCII dump of the .data (and .extern / .kdata) segments with their \
                 CURRENT contents, so you can inspect what the program wrote."
            }
            ExportKind::Listing => {
                "Save a listing showing, for every instruction word: its address, machine code, the \
                 real (basic) instruction and the source line it came from, followed by the data."
            }
        }
    }

    /// Default file extension (without the dot).
    pub fn extension(self) -> &'static str {
        match self {
            ExportKind::TextHex => "hex",
            ExportKind::TextBinary => "txt",
            ExportKind::TextRaw => "bin",
            ExportKind::DataDump => "txt",
            ExportKind::Listing => "lst",
        }
    }

    /// Name of the file-type filter in the save dialog.
    pub fn filter_name(self) -> &'static str {
        match self {
            ExportKind::TextHex => "Hexadecimal text",
            ExportKind::TextBinary => "Binary text",
            ExportKind::TextRaw => "Raw binary",
            ExportKind::DataDump => "Text",
            ExportKind::Listing => "Listing",
        }
    }

    /// Suggested file name for a source file with the given stem.
    pub fn default_file_name(self, stem: &str) -> String {
        let suffix = match self {
            ExportKind::TextHex => "text",
            ExportKind::TextBinary => "text_bin",
            ExportKind::TextRaw => "text",
            ExportKind::DataDump => "data",
            ExportKind::Listing => "listing",
        };
        format!("{stem}_{suffix}.{}", self.extension())
    }

    /// Whether the export reads current memory (and so reflects the run so far).
    pub fn uses_memory(self) -> bool {
        self == ExportKind::DataDump
    }
}

/// The produced file contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportData {
    Text(String),
    Bytes(Vec<u8>),
}

impl ExportData {
    /// The bytes to write to disk.
    pub fn into_bytes(self) -> Vec<u8> {
        match self {
            ExportData::Text(s) => s.into_bytes(),
            ExportData::Bytes(b) => b,
        }
    }

    /// Size in bytes.
    pub fn len(&self) -> usize {
        match self {
            ExportData::Text(s) => s.len(),
            ExportData::Bytes(b) => b.len(),
        }
    }

    /// Whether nothing would be written.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Options for disassembly in listings.
#[derive(Clone, Copy, Debug)]
pub struct ListingOptions {
    /// `$t0` (true) or `$8` (false).
    pub reg_names: bool,
}

impl Default for ListingOptions {
    fn default() -> Self {
        Self { reg_names: true }
    }
}

/// Produce the export `kind` for `program`. `read` returns the current value of
/// a memory byte (used by [`ExportKind::DataDump`]).
pub fn export(
    kind: ExportKind,
    program: &Program,
    read: &dyn Fn(u32) -> u8,
    opts: ListingOptions,
) -> Result<ExportData, String> {
    match kind {
        ExportKind::TextHex => {
            let (_, words) = user_text_image(program)?;
            Ok(ExportData::Text(words.iter().map(|w| format!("{w:08x}\n")).collect()))
        }
        ExportKind::TextBinary => {
            let (_, words) = user_text_image(program)?;
            Ok(ExportData::Text(words.iter().map(|w| format!("{w:032b}\n")).collect()))
        }
        ExportKind::TextRaw => {
            let (_, words) = user_text_image(program)?;
            Ok(ExportData::Bytes(words.iter().flat_map(|w| w.to_le_bytes()).collect()))
        }
        ExportKind::DataDump => data_dump(program, read).map(ExportData::Text),
        ExportKind::Listing => Ok(ExportData::Text(listing(program, opts))),
    }
}

/// The user `.text` words as a contiguous memory image: start address and
/// words, with gaps between assembled words filled with zeros.
pub fn user_text_image(program: &Program) -> Result<(u32, Vec<u32>), String> {
    let user: Vec<&TextEntry> = program.text.iter().filter(|e| Segment::of(e.addr) == Segment::Text).collect();
    let (Some(start), Some(last)) = (user.iter().map(|e| e.addr).min(), user.iter().map(|e| e.addr).max()) else {
        return Err("The program has no instructions in the .text segment to export.".to_string());
    };
    let span = u64::from(last - start) + 4;
    if span > u64::from(MAX_SPAN) {
        return Err(format!(
            "The .text segment spans {span} bytes (0x{start:08x} to 0x{:08x}), which is too large to export.",
            last.saturating_add(3)
        ));
    }
    let mut words = vec![0u32; span.div_ceil(4) as usize];
    for e in user {
        words[((e.addr - start) / 4) as usize] = e.word;
    }
    Ok((start, words))
}

/// Address ranges `[start, end)` (16-byte aligned) covered by the program's
/// initialised data, one per segment, in address order.
pub fn data_ranges(program: &Program) -> Vec<(Segment, u32, u32)> {
    let mut ranges: Vec<(Segment, u32, u32)> = Vec::new();
    for chunk in program.data.iter().filter(|c| !c.bytes.is_empty()) {
        let seg = Segment::of(chunk.addr);
        let start = chunk.addr & !15;
        let end_exact = (chunk.addr as u64 + chunk.bytes.len() as u64).min(u32::MAX as u64 + 1);
        let end = round_up_16(end_exact);
        match ranges.iter_mut().find(|r| r.0 == seg) {
            Some(r) => {
                r.1 = r.1.min(start);
                r.2 = r.2.max(end);
            }
            None => ranges.push((seg, start, end)),
        }
    }
    ranges.sort_by_key(|r| r.1);
    ranges
}

/// Round an exclusive end address up to a 16-byte row boundary. The result is
/// clamped to the start of the last row of the address space, which only
/// matters for data placed in the final 16 bytes of memory.
fn round_up_16(end: u64) -> u32 {
    ((end + 15) & !15).min(0xffff_fff0) as u32
}

/// Classic hex dump of `[start, end)`: 16 bytes per line, address, hex bytes
/// in two groups of eight, and the printable characters.
pub fn hex_dump(start: u32, end: u32, read: &dyn Fn(u32) -> u8) -> String {
    let mut out = String::new();
    let mut addr = start;
    while addr < end {
        let bytes: Vec<u8> = (0..16u32).map(|i| read(addr.wrapping_add(i))).collect();
        out.push_str(&format!("0x{addr:08x}: "));
        for (i, b) in bytes.iter().enumerate() {
            if i == 8 {
                out.push(' ');
            }
            out.push_str(&format!(" {b:02x}"));
        }
        out.push_str("  |");
        out.extend(bytes.iter().map(|&b| printable(b)));
        out.push_str("|\n");
        match addr.checked_add(16) {
            Some(next) => addr = next,
            None => break,
        }
    }
    out
}

/// Dump of every data segment the program initialises, from current memory.
pub fn data_dump(program: &Program, read: &dyn Fn(u32) -> u8) -> Result<String, String> {
    let ranges = data_ranges(program);
    if ranges.is_empty() {
        return Err("The program has no data segment (.data, .extern or .kdata) to export.".to_string());
    }
    let mut out = format!("# Data segment dump of {} (current memory contents)\n", main_file_name(program));
    for &(seg, start, end) in &ranges {
        out.push_str(&format!(
            "# {}: 0x{start:08x} - 0x{:08x} ({} bytes)\n",
            seg.name(),
            end.wrapping_sub(1),
            end.wrapping_sub(start)
        ));
    }
    for &(seg, start, end) in &ranges {
        out.push_str(&format!("\n# ---- {} ----\n", seg.name()));
        if end.wrapping_sub(start) > MAX_SPAN {
            out.push_str(&format!("# (skipped: {} bytes is too large to dump)\n", end.wrapping_sub(start)));
            continue;
        }
        out.push_str(&hex_dump(start, end, read));
    }
    Ok(out)
}

fn main_file_name(program: &Program) -> &str {
    program.files.first().map(|f| f.name.as_str()).filter(|n| !n.is_empty()).unwrap_or("untitled.asm")
}

/// "12" for the main file, "lib.asm:12" for an included file.
pub fn line_label(program: &Program, loc: SourceLoc) -> String {
    if loc.file == 0 {
        loc.line.to_string()
    } else {
        match program.files.get(loc.file as usize) {
            Some(f) => format!("{}:{}", f.name, loc.line),
            None => format!("file{}:{}", loc.file, loc.line),
        }
    }
}

/// The real instruction a word encodes, with label names for branch targets.
pub fn basic_text(program: &Program, addr: u32, word: u32, opts: ListingOptions) -> String {
    match decode(word) {
        Some(instr) => {
            let lookup = |a: u32| program.label_at(a).map(str::to_string);
            let dis = DisasmOptions { reg_names: opts.reg_names, hex_imm: false, symbols: Some(&lookup) };
            disassemble(&instr, addr, &dis)
        }
        None => format!(".word 0x{word:08x}"),
    }
}

/// A complete listing of the program.
pub fn listing(program: &Program, opts: ListingOptions) -> String {
    let rows: Vec<(&TextEntry, String, String)> = program
        .text
        .iter()
        .map(|e| {
            let line = if e.expansion_index == 0 { line_label(program, e.loc) } else { String::new() };
            (e, basic_text(program, e.addr, e.word, opts), line)
        })
        .collect();
    let basic_w = rows.iter().map(|r| r.1.chars().count()).max().unwrap_or(0).clamp(5, 40);
    let line_w = rows.iter().map(|r| r.2.chars().count()).max().unwrap_or(0).max(4);
    let source_col = 10 + 2 + 10 + 2;

    let user_words = rows.iter().filter(|r| Segment::of(r.0.addr) == Segment::Text).count();
    let kernel_words = rows.len() - user_words;
    let mut out = format!("# Listing of {}\n", main_file_name(program));
    out.push_str(&format!(
        "# {} instruction word{} in .text, {} in .ktext, {} byte{} of initialised data\n#\n",
        user_words,
        plural(user_words),
        kernel_words,
        program.data_size(),
        plural(program.data_size())
    ));
    out.push_str(&format!(
        "# {:<10}  {:<10}  {:<basic_w$}  {:>line_w$}  {}\n",
        "Address", "Code", "Basic", "Line", "Source"
    ));

    let mut current_seg: Option<Segment> = None;
    for (e, basic, line) in &rows {
        let seg = Segment::of(e.addr);
        if current_seg != Some(seg) {
            let title = if seg == Segment::KText { ".ktext (kernel code)" } else { ".text (user code)" };
            out.push_str(&format!("\n# ---- {title} ----\n"));
            current_seg = Some(seg);
        }
        let i = program.symbols.partition_point(|s| s.addr < e.addr);
        for sym in program.symbols[i..].iter().take_while(|s| s.addr == e.addr) {
            out.push_str(&format!("{:source_col$}{}:\n", "", sym.name));
        }
        let source = if e.expansion_index == 0 { e.source.as_str() } else { "" };
        let row = format!("0x{:08x}  0x{:08x}  {basic:<basic_w$}  {line:>line_w$}  {source}", e.addr, e.word);
        out.push_str(row.trim_end());
        out.push('\n');
    }
    if rows.is_empty() {
        out.push_str("\n# (no instructions)\n");
    }

    let ranges = data_ranges(program);
    if !ranges.is_empty() {
        let image = |addr: u32| -> u8 {
            program
                .data
                .iter()
                .find(|c| addr >= c.addr && ((addr - c.addr) as usize) < c.bytes.len())
                .map(|c| c.bytes[(addr - c.addr) as usize])
                .unwrap_or(0)
        };
        let data_syms: Vec<_> = program.symbols.iter().filter(|s| !s.segment().is_code()).collect();
        if !data_syms.is_empty() {
            out.push_str("\n# ---- data labels ----\n");
            let w = data_syms.iter().map(|s| s.name.chars().count()).max().unwrap_or(0);
            for s in data_syms {
                out.push_str(&format!("# {:<w$}  0x{:08x}  ({})\n", s.name, s.addr, s.segment().name()));
            }
        }
        for (seg, start, end) in ranges {
            out.push_str(&format!("\n# ---- {} (initial contents) ----\n", seg.name()));
            if end.wrapping_sub(start) > MAX_SPAN {
                out.push_str("# (too large to list)\n");
                continue;
            }
            out.push_str(&hex_dump(start, end, &image));
        }
    }
    out
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::layout::{DATA_BASE, EXCEPTION_HANDLER, TEXT_BASE};
    use mips_core::program::{DataChunk, SourceFile, Symbol};

    fn entry(addr: u32, word: u32, line: u32, source: &str, index: u8, len: u8) -> TextEntry {
        TextEntry {
            addr,
            word,
            loc: SourceLoc::new(0, line),
            source: source.to_string(),
            expansion_index: index,
            expansion_len: len,
        }
    }

    fn sym(name: &str, addr: u32) -> Symbol {
        Symbol { name: name.to_string(), addr, global: false, loc: SourceLoc::new(0, 1) }
    }

    fn sample() -> Program {
        Program {
            files: vec![SourceFile { name: "demo.asm".into(), path: None }],
            text: vec![
                entry(TEXT_BASE, 0x2008_0005, 5, "addi $t0, $zero, 5", 0, 1),
                entry(TEXT_BASE + 4, 0x3c01_1001, 6, "la $a0, msg", 0, 2),
                entry(TEXT_BASE + 8, 0x3424_0000, 6, "la $a0, msg", 1, 2),
                entry(TEXT_BASE + 12, 0x0000_000c, 7, "syscall", 0, 1),
            ],
            data: vec![DataChunk { addr: DATA_BASE, bytes: b"Hi!\0".to_vec() }],
            symbols: vec![sym("main", TEXT_BASE), sym("msg", DATA_BASE)],
            diagnostics: vec![],
        }
    }

    fn no_mem(_: u32) -> u8 {
        0
    }

    #[test]
    fn hex_and_binary_text() {
        let p = sample();
        let ExportData::Text(hex) = export(ExportKind::TextHex, &p, &no_mem, ListingOptions::default()).unwrap() else {
            panic!("text expected")
        };
        assert_eq!(hex, "20080005\n3c011001\n34240000\n0000000c\n");
        let ExportData::Text(bin) = export(ExportKind::TextBinary, &p, &no_mem, ListingOptions::default()).unwrap()
        else {
            panic!("text expected")
        };
        let first = bin.lines().next().unwrap();
        assert_eq!(first, "00100000000010000000000000000101");
        assert_eq!(bin.lines().count(), 4);
        assert!(bin.lines().all(|l| l.len() == 32));
    }

    #[test]
    fn raw_bytes_are_little_endian() {
        let p = sample();
        let data = export(ExportKind::TextRaw, &p, &no_mem, ListingOptions::default()).unwrap();
        let ExportData::Bytes(b) = data else { panic!("bytes expected") };
        assert_eq!(b.len(), 16);
        assert_eq!(&b[0..4], &[0x05, 0x00, 0x08, 0x20]);
        assert_eq!(&b[12..16], &[0x0c, 0, 0, 0]);
    }

    #[test]
    fn text_image_fills_gaps_and_ignores_kernel() {
        let mut p = sample();
        p.text.push(entry(TEXT_BASE + 24, 0x0000_000c, 9, "syscall", 0, 1));
        p.text.push(entry(EXCEPTION_HANDLER, 0x4200_0018, 20, "eret", 0, 1));
        let (start, words) = user_text_image(&p).unwrap();
        assert_eq!(start, TEXT_BASE);
        assert_eq!(words.len(), 7);
        assert_eq!(words[4], 0);
        assert_eq!(words[5], 0);
        assert_eq!(words[6], 0x0000_000c);
    }

    #[test]
    fn text_export_errors_are_friendly() {
        let mut p = sample();
        p.text.clear();
        let err = export(ExportKind::TextHex, &p, &no_mem, ListingOptions::default()).unwrap_err();
        assert!(err.contains("no instructions"), "{err}");
        p.text.push(entry(TEXT_BASE, 0, 1, "nop", 0, 1));
        p.text.push(entry(0x0ff0_0000, 0, 2, "nop", 0, 1));
        let err = user_text_image(&p).unwrap_err();
        assert!(err.contains("too large"), "{err}");
    }

    #[test]
    fn hex_dump_format() {
        let mem = |a: u32| (a & 0xff) as u8;
        let dump = hex_dump(0x41, 0x61, &mem);
        let lines: Vec<&str> = dump.lines().collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], "0x00000041:  41 42 43 44 45 46 47 48  49 4a 4b 4c 4d 4e 4f 50  |ABCDEFGHIJKLMNOP|");
        assert!(lines[1].ends_with("|QRSTUVWXYZ[\\]^_`|"), "{}", lines[1]);
        // The very top of memory does not wrap around.
        let top = hex_dump(0xffff_fff0, 0xffff_ffff, &|_| 0);
        assert_eq!(top.lines().count(), 1);
    }

    #[test]
    fn data_ranges_group_by_segment() {
        let mut p = sample();
        p.data.push(DataChunk { addr: DATA_BASE + 0x20, bytes: vec![1; 3] });
        p.data.push(DataChunk { addr: 0x1000_0000, bytes: vec![2; 4] });
        p.data.push(DataChunk { addr: DATA_BASE + 0x100, bytes: vec![] });
        let r = data_ranges(&p);
        assert_eq!(r, vec![(Segment::Extern, 0x1000_0000, 0x1000_0010), (Segment::Data, DATA_BASE, DATA_BASE + 0x30)]);
    }

    #[test]
    fn data_dump_reads_current_memory() {
        let p = sample();
        let mem = |a: u32| if a == DATA_BASE { b'Y' } else { 0 };
        let ExportData::Text(dump) = export(ExportKind::DataDump, &p, &mem, ListingOptions::default()).unwrap() else {
            panic!("text expected")
        };
        assert!(dump.starts_with("# Data segment dump of demo.asm"), "{dump}");
        assert!(dump.contains("# .data: 0x10010000 - 0x1001000f (16 bytes)"), "{dump}");
        assert!(dump.contains("0x10010000:  59 00"), "{dump}");
        let mut empty = sample();
        empty.data.clear();
        assert!(data_dump(&empty, &mem).unwrap_err().contains("no data segment"));
    }

    #[test]
    fn listing_shows_code_basic_and_source() {
        let p = sample();
        let text = listing(&p, ListingOptions::default());
        assert!(text.starts_with("# Listing of demo.asm\n"), "{text}");
        assert!(text.contains("4 instruction words in .text, 0 in .ktext, 4 bytes of initialised data"), "{text}");
        assert!(text.contains("main:\n"), "{text}");
        let row = text.lines().find(|l| l.starts_with("0x00400000")).unwrap();
        assert!(row.contains("0x20080005"), "{row}");
        assert!(row.contains("addi $t0, $zero, 5"), "{row}");
        assert!(row.trim_end().ends_with("5  addi $t0, $zero, 5"), "{row}");
        // Continuation words of an expansion show no source.
        let cont = text.lines().find(|l| l.starts_with("0x00400008")).unwrap();
        assert!(cont.contains("ori $a0, $at, 0"), "{cont}");
        assert!(!cont.contains("la $a0"), "{cont}");
        let first = text.lines().find(|l| l.starts_with("0x00400004")).unwrap();
        assert!(first.contains("lui $at, 0x1001") && first.ends_with("la $a0, msg"), "{first}");
        // Data section with labels and initial bytes.
        assert!(text.contains("# msg  0x10010000  (.data)"), "{text}");
        assert!(text.contains("0x10010000:  48 69 21 00"), "{text}");
        assert!(text.contains("|Hi!."), "{text}");
    }

    #[test]
    fn listing_register_numbers_and_included_files() {
        let mut p = sample();
        p.files.push(SourceFile { name: "lib.asm".into(), path: None });
        p.text[3].loc = SourceLoc::new(1, 2);
        let text = listing(&p, ListingOptions { reg_names: false });
        assert!(text.contains("addi $8, $0, 5"), "{text}");
        assert!(text.contains("lib.asm:2  syscall"), "{text}");
        assert_eq!(line_label(&p, SourceLoc::new(7, 3)), "file7:3");
    }

    #[test]
    fn kinds_have_metadata() {
        for k in ExportKind::ALL {
            assert!(!k.menu_label().is_empty());
            assert!(!k.tooltip().is_empty());
            assert!(k.default_file_name("hello").starts_with("hello_"));
            assert!(k.default_file_name("hello").ends_with(k.extension()));
        }
        assert!(ExportKind::DataDump.uses_memory());
        assert!(!ExportKind::Listing.uses_memory());
        assert_eq!(ExportData::Text("ab".into()).len(), 2);
        assert!(ExportData::Bytes(vec![]).is_empty());
    }
}
