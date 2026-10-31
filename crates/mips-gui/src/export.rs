//! Exporting the program and the machine state: machine-code dumps (hex
//! words, binary text, raw little-endian bytes), a listing with addresses,
//! machine code, basic instructions and source, a hex dump of the data
//! segments (with `.space` areas, the heap and the stack in use), any memory
//! range, and the registers.
//!
//! Everything here is pure: the caller supplies the [`Program`] and a
//! [`MachineView`] of the current machine state, and writes the result to disk.

use crate::format::{double_text, float_text, printable};
use crate::run_loop::group_thousands;
use mips_core::cpu::{cause, status};
use mips_core::exceptions::ExceptionCause;
use mips_core::isa::registers::{CP0_BADVADDR, CP0_CAUSE, CP0_EPC, CP0_STATUS, gpr_name};
use mips_core::isa::{DisasmOptions, decode, disassemble};
use mips_core::layout::{HEAP_BASE, SP_INIT, Segment};
use mips_core::program::{DataItem, DataKind, Program, SourceLoc, TextEntry};
use mips_core::{CpuState, Machine};
use std::fmt::Write as _;

/// Largest address span a single export will cover (guards against programs
/// that place code or data at two far-apart addresses).
pub const MAX_SPAN: u32 = 16 * 1024 * 1024;

/// Data ranges closer than this (after rounding to 16-byte rows) are dumped
/// as one, so alignment padding does not split a segment into many pieces.
const MERGE_GAP: u32 = 64;

/// The available export formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExportKind {
    /// User `.text` as one 8-digit hexadecimal word per line (MARS "Hexadecimal Text").
    TextHex,
    /// User `.text` as one 32-digit binary word per line (MARS "Binary Text").
    TextBinary,
    /// User `.text` as raw little-endian bytes (MARS "Binary").
    TextRaw,
    /// Hex + ASCII dump of the data segments, heap and stack, from current memory.
    DataDump,
    /// Any address range of current memory (asks for the range first).
    MemoryRange,
    /// Every register, in hexadecimal and decimal.
    Registers,
    /// Address, machine code, basic instruction and source for every word.
    Listing,
}

impl ExportKind {
    /// Every export, in menu order (the menu draws [`ExportKind::MENU_GROUPS`]).
    #[cfg(test)]
    pub const ALL: [ExportKind; 7] = [
        ExportKind::TextHex,
        ExportKind::TextBinary,
        ExportKind::TextRaw,
        ExportKind::DataDump,
        ExportKind::MemoryRange,
        ExportKind::Registers,
        ExportKind::Listing,
    ];

    /// The menu's groups (separated by lines): the program image, the machine
    /// state, and the listing.
    pub const MENU_GROUPS: [&'static [ExportKind]; 3] = [
        &[ExportKind::TextHex, ExportKind::TextBinary, ExportKind::TextRaw],
        &[ExportKind::DataDump, ExportKind::MemoryRange, ExportKind::Registers],
        &[ExportKind::Listing],
    ];

    /// Menu item text.
    pub fn menu_label(self) -> &'static str {
        match self {
            ExportKind::TextHex => "Text segment as hex words…",
            ExportKind::TextBinary => "Text segment as binary text…",
            ExportKind::TextRaw => "Text segment as raw bytes…",
            ExportKind::DataDump => "Data segment dump…",
            ExportKind::MemoryRange => "Memory range…",
            ExportKind::Registers => "Registers…",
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
                "Save a hex + ASCII dump of the .data, .extern and .kdata segments (.space areas \
                 included), the heap the program allocated with sbrk and the stack in use, with their \
                 CURRENT contents, so you can inspect what the program wrote."
            }
            ExportKind::MemoryRange => {
                "Save any part of memory as it is now: choose the start and end (addresses, labels or \
                 registers such as $sp) and the format."
            }
            ExportKind::Registers => {
                "Save the current value of every register (integer, HI/LO/PC, floating point and \
                 coprocessor 0) in hexadecimal and decimal."
            }
            ExportKind::Listing => {
                "Save a listing showing, for every instruction word: its address, machine code, the \
                 real (basic) instruction and the source line it came from, followed by the data labels \
                 and the initial data."
            }
        }
    }

    /// Default file extension (without the dot).
    pub fn extension(self) -> &'static str {
        match self {
            ExportKind::TextHex => "hex",
            ExportKind::TextBinary => "txt",
            ExportKind::TextRaw => "bin",
            ExportKind::DataDump | ExportKind::MemoryRange | ExportKind::Registers => "txt",
            ExportKind::Listing => "lst",
        }
    }

    /// Name of the file-type filter in the save dialog.
    pub fn filter_name(self) -> &'static str {
        match self {
            ExportKind::TextHex => "Hexadecimal text",
            ExportKind::TextBinary => "Binary text",
            ExportKind::TextRaw => "Raw binary",
            ExportKind::DataDump | ExportKind::MemoryRange | ExportKind::Registers => "Text",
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
            ExportKind::MemoryRange => "memory",
            ExportKind::Registers => "registers",
            ExportKind::Listing => "listing",
        };
        format!("{stem}_{suffix}.{}", self.extension())
    }

    /// Whether the export shows the machine's current state (memory or
    /// registers), so it reflects the run so far and needs a loaded program.
    pub fn uses_machine_state(self) -> bool {
        matches!(self, ExportKind::DataDump | ExportKind::MemoryRange | ExportKind::Registers)
    }

    /// The export sheet's list label: the menu label without its "…", except
    /// "Memory range…", which still opens a window (WN §14.2).
    pub fn sheet_label(self) -> &'static str {
        match self {
            ExportKind::MemoryRange => self.menu_label(),
            _ => self.menu_label().trim_end_matches('…'),
        }
    }

    /// The export sheet's description under the label (WN §14.2, verbatim);
    /// [`ExportKind::tooltip`] stays the longer hover text.
    pub fn short_description(self) -> &'static str {
        match self {
            ExportKind::TextHex => "One 32-bit word per line in hexadecimal (e.g. 3c011001); gaps filled with zeros.",
            ExportKind::TextBinary => "One word per line, written as 32 binary digits.",
            ExportKind::TextRaw => "4 bytes per instruction, little-endian, exactly as it sits in memory.",
            ExportKind::DataDump => {
                ".data, .extern, .kdata (.space included), heap and stack in use — current contents."
            }
            ExportKind::MemoryRange => "Any part of memory as it is now: addresses, labels or registers such as $sp.",
            ExportKind::Registers => "Integer, HI/LO/PC, floating point and CP0 — in hexadecimal and decimal.",
            ExportKind::Listing => "Address, machine code, basic instruction and source line per word, then the data.",
        }
    }

    /// Whether the export is a binary file (shown as bytes in the preview;
    /// the sheet tells from the data itself, so only tests ask).
    #[cfg(test)]
    pub fn is_binary(self) -> bool {
        self == ExportKind::TextRaw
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

    /// The first `n` lines of a text export, without their line ends (none
    /// for raw bytes: see [`byte_rows`]).
    pub fn first_lines(&self, n: usize) -> Vec<&str> {
        match self {
            ExportData::Text(s) => s.lines().take(n).collect(),
            ExportData::Bytes(_) => Vec::new(),
        }
    }

    /// How many lines a text export has, counting at most `cap`: `Some((n,
    /// false))` exactly, `Some((cap, true))` when there are more; `None` for
    /// raw bytes (a binary file has no lines).
    pub fn line_count(&self, cap: usize) -> Option<(usize, bool)> {
        let ExportData::Text(s) = self else { return None };
        let mut count = 0;
        for _ in s.lines() {
            if count == cap {
                return Some((cap, true));
            }
            count += 1;
        }
        Some((count, false))
    }
}

/// The size of a file for people: "{n} bytes" below 1 KB, else "about {x.y}
/// KB" (and "about {x.y} MB" from 1 MB on).
pub fn describe_size(bytes: usize) -> String {
    const KB: f64 = 1024.0;
    match bytes {
        1 => "1 byte".to_string(),
        n if n < 1024 => format!("{} bytes", group_thousands(n as u64)),
        n if n < 1024 * 1024 => format!("about {:.1} KB", n as f64 / KB),
        n => format!("about {:.1} MB", n as f64 / (KB * KB)),
    }
}

/// The first `rows` rows of 16 bytes of a binary file for the preview:
/// "{offset hex4}:  {16 bytes}", the bytes in two groups of eight.
pub fn byte_rows(bytes: &[u8], rows: usize) -> Vec<String> {
    bytes
        .chunks(16)
        .take(rows)
        .enumerate()
        .map(|(row, chunk)| {
            let mut line = format!("{:04x}: ", row * 16);
            for (i, b) in chunk.iter().enumerate() {
                if i == 8 {
                    line.push(' ');
                }
                let _ = write!(line, " {b:02x}");
            }
            line
        })
        .collect()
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

/// The machine's current state, for the exports that show it.
pub struct MachineView<'a> {
    /// The current value of a memory byte.
    pub read: &'a dyn Fn(u32) -> u8,
    /// The registers.
    pub cpu: &'a CpuState,
    /// The next address `sbrk` hands out (the end of the heap in use).
    pub heap_end: u32,
    /// One past the highest stack address in use (normally `SP_INIT + 4`).
    pub stack_top: u32,
    /// Instructions executed so far (named in the register dump's header).
    pub executed: u64,
}

/// Produce the export `kind` for `program`, reading the machine state from
/// `view`. [`ExportKind::MemoryRange`] needs a range: use [`memory_range`].
pub fn export(
    kind: ExportKind,
    program: &Program,
    view: &MachineView,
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
        ExportKind::DataDump => data_dump(program, view).map(ExportData::Text),
        ExportKind::MemoryRange => Err("Choose the range to export first.".to_string()),
        ExportKind::Registers => Ok(ExportData::Text(registers_text(main_file_name(program), view))),
        ExportKind::Listing => Ok(ExportData::Text(listing(program, opts))),
    }
}

/// Produce the export `kind` of `program` from `machine` as it is now: the
/// one path both the export sheet's preview and the saved file go through,
/// so what the sheet shows is what is written.
pub fn export_machine(
    kind: ExportKind,
    program: &Program,
    machine: &Machine,
    opts: ListingOptions,
) -> Result<ExportData, String> {
    let read = |addr: u32| machine.mem.peek_u8(addr);
    // Program arguments may sit in the page above the initial stack pointer.
    let stack_top = if machine.mem.is_mapped(SP_INIT + 4) { 0x8000_0000 } else { SP_INIT + 4 };
    let view = MachineView {
        read: &read,
        cpu: &machine.cpu,
        heap_end: machine.sys.heap_ptr,
        stack_top,
        executed: machine.stats.instructions,
    };
    export(kind, program, &view, opts)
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

/// Address ranges `[start, end)` (16-byte rows) covering every data
/// declaration of the program — initialised data *and* `.space` / `.extern`
/// areas ([`Program::data_ranges`]) — in address order, each with its
/// segment. Ranges of one segment that are close together are merged.
pub fn data_ranges(program: &Program) -> Vec<(Segment, u32, u32)> {
    let mut spans = program.data_ranges();
    if program.data_items.is_empty() {
        let extra = label_spans(program, &spans);
        spans.extend(extra);
        spans.sort_unstable();
    }
    let mut ranges: Vec<(Segment, u32, u32)> = Vec::new();
    for (start, end) in spans {
        let seg = Segment::of(start);
        let start = start & !15;
        let end = round_up_16(u64::from(end));
        match ranges.last_mut() {
            Some(last) if last.0 == seg && start <= last.2.saturating_add(MERGE_GAP) => last.2 = last.2.max(end),
            _ => ranges.push((seg, start, end)),
        }
    }
    ranges
}

/// For a program without recorded declarations ([`Program::data_items`]
/// empty), the areas reserved without initial bytes (`.space`) are known only
/// by their labels: a data label outside every initialised span reaches to
/// the next label or span of its segment (one row when nothing follows).
fn label_spans(program: &Program, spans: &[(u32, u32)]) -> Vec<(u32, u32)> {
    let mut labels: Vec<u32> = program.symbols.iter().filter(|s| !s.segment().is_code()).map(|s| s.addr).collect();
    labels.sort_unstable();
    labels.dedup();
    let covered = |a: u32| spans.iter().any(|&(s, e)| a >= s && a < e);
    labels
        .iter()
        .filter(|&&a| !covered(a))
        .map(|&a| {
            let seg = Segment::of(a);
            let next = labels
                .iter()
                .copied()
                .chain(spans.iter().map(|s| s.0))
                .filter(|&b| b > a && Segment::of(b) == seg)
                .min();
            (a, next.unwrap_or(a.saturating_add(16)).min(a.saturating_add(MAX_SPAN)))
        })
        .collect()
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

/// One section of a memory dump.
struct DumpSection {
    title: String,
    start: u32,
    end: u32,
}

/// The sections of a data dump: every data range, then the heap in use
/// (when `sbrk` allocated any) and the stack in use (from `$sp` up).
fn dump_sections(program: &Program, view: &MachineView) -> Vec<DumpSection> {
    let mut sections: Vec<DumpSection> = data_ranges(program)
        .into_iter()
        .map(|(seg, start, end)| DumpSection { title: seg.name().to_string(), start, end })
        .collect();
    if view.heap_end > HEAP_BASE {
        let end = round_up_16(u64::from(view.heap_end));
        sections.push(DumpSection { title: "heap (allocated with sbrk)".to_string(), start: HEAP_BASE, end });
    }
    // `$sp` points at the last word pushed; at its initial value nothing is.
    let sp = view.cpu.gpr[29];
    if Segment::of(sp) == Segment::Stack && sp.saturating_add(4) < view.stack_top {
        let start = sp & !15;
        sections.push(DumpSection { title: "stack (from $sp up)".to_string(), start, end: view.stack_top });
    }
    sections
}

/// Dump of every data segment the program declares (including `.space`
/// buffers), the heap and the stack in use, from current memory.
pub fn data_dump(program: &Program, view: &MachineView) -> Result<String, String> {
    let sections = dump_sections(program, view);
    if sections.is_empty() {
        return Err("The program has no data (.data, .extern or .kdata), heap or stack contents to export.".to_string());
    }
    let mut out = format!("# Data segment dump of {} (current memory contents)\n", main_file_name(program));
    for s in &sections {
        out.push_str(&format!(
            "# {}: 0x{:08x} - 0x{:08x} ({} bytes)\n",
            s.title,
            s.start,
            s.end.wrapping_sub(1),
            s.end.wrapping_sub(s.start)
        ));
    }
    let labels = data_label_lines(program);
    if !labels.is_empty() {
        out.push_str("#\n# Data labels:\n");
        out.push_str(&labels);
    }
    for s in &sections {
        out.push_str(&format!("\n# ---- {} ----\n", s.title));
        if s.end.wrapping_sub(s.start) > MAX_SPAN {
            out.push_str(&format!("# (skipped: {} bytes is too large to dump)\n", s.end.wrapping_sub(s.start)));
            continue;
        }
        out.push_str(&hex_dump(s.start, s.end, view.read));
    }
    Ok(out)
}

/// `# name  0x10010000  (.data)  .word x 3, 12 bytes` for every data label,
/// with its declaration when the assembler recorded one.
fn data_label_lines(program: &Program) -> String {
    let data_syms: Vec<_> = program.symbols.iter().filter(|s| !s.segment().is_code()).collect();
    let w = data_syms.iter().map(|s| s.name.chars().count()).max().unwrap_or(0);
    let mut out = String::new();
    for s in data_syms {
        let decl = program
            .data_items
            .iter()
            .find(|d| d.addr == s.addr && d.labels.iter().any(|l| l == &s.name))
            .map(|d| format!("  {}", declaration_text(d)))
            .unwrap_or_default();
        out.push_str(&format!("# {:<w$}  0x{:08x}  ({}){decl}\n", s.name, s.addr, s.segment().name()));
    }
    out
}

/// `.word x 3, 12 bytes`, `.asciiz, 6 bytes`, `.space, 40 bytes`.
fn declaration_text(d: &DataItem) -> String {
    let count = d.count();
    let elements = d.kind.element_size() > 1 || d.kind == DataKind::Byte;
    let bytes = format!("{} byte{}", d.size, plural(d.size as usize));
    if elements && count != 1 {
        format!("{} x {count}, {bytes}", d.kind.directive())
    } else {
        format!("{}, {bytes}", d.kind.directive())
    }
}

/// How a [`memory_range`] export is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RangeFormat {
    /// 16 bytes per line in hexadecimal, with the characters.
    HexDump,
    /// One word per line: address, hexadecimal, signed and unsigned decimal.
    Words,
    /// The bytes themselves (a binary file).
    Raw,
}

impl RangeFormat {
    pub const ALL: [RangeFormat; 3] = [RangeFormat::HexDump, RangeFormat::Words, RangeFormat::Raw];

    pub fn label(self) -> &'static str {
        match self {
            RangeFormat::HexDump => "Hex + ASCII dump (16 bytes per line)",
            RangeFormat::Words => "Words (hex and decimal, one per line)",
            RangeFormat::Raw => "Raw bytes (binary file)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            RangeFormat::HexDump | RangeFormat::Words => "txt",
            RangeFormat::Raw => "bin",
        }
    }

    pub fn filter_name(self) -> &'static str {
        match self {
            RangeFormat::HexDump | RangeFormat::Words => "Text",
            RangeFormat::Raw => "Raw binary",
        }
    }
}

/// Check a range for [`memory_range`]: `end` must follow `start` and the
/// span must not exceed [`MAX_SPAN`].
pub fn check_range(start: u32, end: u32) -> Result<(), String> {
    if end <= start {
        return Err(format!("The end (0x{end:08x}) must be after the start (0x{start:08x})."));
    }
    let span = end - start;
    if span > MAX_SPAN {
        return Err(format!("{span} bytes is too much to export at once (at most {MAX_SPAN} bytes, 16 MiB)."));
    }
    Ok(())
}

/// Export `[start, end)` of current memory. The text formats start at the
/// row (16 bytes) or word containing `start`; raw bytes are exactly the range.
pub fn memory_range(start: u32, end: u32, format: RangeFormat, read: &dyn Fn(u32) -> u8) -> Result<ExportData, String> {
    check_range(start, end)?;
    let header = format!("# Memory 0x{start:08x} - 0x{:08x} ({} bytes, current contents)\n", end - 1, end - start);
    Ok(match format {
        RangeFormat::HexDump => {
            let first = start & !15;
            let last = round_up_16(u64::from(end)).max(first.saturating_add(16));
            ExportData::Text(header + &hex_dump(first, last, read))
        }
        RangeFormat::Words => {
            let mut out = header;
            out.push_str("# Address      Hex          Signed       Unsigned\n");
            let mut addr = start & !3;
            while addr < end {
                let w = u32::from_le_bytes([read(addr), read(addr + 1), read(addr + 2), read(addr + 3)]);
                let _ = writeln!(out, "0x{addr:08x}:  0x{w:08x}  {:>11}  {w:>10}", w as i32);
                match addr.checked_add(4) {
                    Some(next) => addr = next,
                    None => break,
                }
            }
            ExportData::Text(out)
        }
        RangeFormat::Raw => ExportData::Bytes((start..end).map(read).collect()),
    })
}

/// Every register in hexadecimal and decimal: the 32 integer registers, PC,
/// HI and LO, the floating-point registers (as floats, even pairs also as
/// doubles) and condition flags, and coprocessor 0 with its fields decoded.
pub fn registers_text(file_name: &str, view: &MachineView) -> String {
    let cpu = view.cpu;
    let mut out = format!(
        "# Registers of {file_name} after {} instruction{} (PC = 0x{:08x})\n",
        view.executed,
        plural(view.executed as usize),
        cpu.pc
    );
    out.push_str("\n# ---- integer registers ----\n");
    out.push_str("# Name    Number  Hex           Signed decimal\n");
    for (i, &v) in cpu.gpr.iter().enumerate() {
        let name = format!("${}", gpr_name(i));
        let _ = writeln!(out, "{name:<8}  ${i:<5}  0x{v:08x}  {:>14}", v as i32);
    }
    for (name, v) in [("pc", cpu.pc), ("hi", cpu.hi), ("lo", cpu.lo)] {
        let _ = writeln!(out, "{name:<8}  {:<6}  0x{v:08x}  {:>14}", "", v as i32);
    }
    out.push_str("\n# ---- floating-point registers (coprocessor 1) ----\n");
    out.push_str("# Name   Hex           Float               Double (even/odd pair)\n");
    for i in 0..32 {
        let mut line = format!("$f{i:<4}  0x{:08x}  {:<18}", cpu.fpr[i], float_text(cpu.f32(i)));
        if i % 2 == 0 {
            let _ = write!(line, "  $f{i}/$f{}: {}", i + 1, double_text(cpu.f64(i)));
        }
        out.push_str(line.trim_end());
        out.push('\n');
    }
    let flags: Vec<String> = (0..8).map(|c| format!("{c}={}", u8::from(cpu.fcc(c)))).collect();
    let _ = writeln!(out, "# condition flags: {}", flags.join(" "));

    out.push_str("\n# ---- coprocessor 0 ----\n");
    let st = cpu.cp0[CP0_STATUS];
    let ca = cpu.cp0[CP0_CAUSE];
    let code = (ca & cause::EXC_CODE_MASK) >> cause::EXC_CODE_SHIFT;
    let exc = ExceptionCause::from_code(code).map_or("?", ExceptionCause::mnemonic);
    let rows = [
        ("BadVAddr", CP0_BADVADDR, String::new()),
        (
            "Status",
            CP0_STATUS,
            format!(
                "IM={:08b} UM={} EXL={} IE={}",
                (st & status::IM_MASK) >> 8,
                u8::from(st & status::UM != 0),
                u8::from(st & status::EXL != 0),
                u8::from(st & status::IE != 0)
            ),
        ),
        (
            "Cause",
            CP0_CAUSE,
            format!(
                "BD={} IP={:08b} ExcCode={code} ({exc})",
                u8::from(ca & cause::BD != 0),
                (ca & cause::IP_MASK) >> 8
            ),
        ),
        ("EPC", CP0_EPC, String::new()),
    ];
    for (name, n, fields) in rows {
        let v = cpu.cp0[n];
        let line = format!("{name:<8}  ${n:<5}  0x{v:08x}  {fields}");
        out.push_str(line.trim_end());
        out.push('\n');
    }
    out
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

    // Data labels are listed even when no data is initialised (e.g. only .space).
    let labels = data_label_lines(program);
    if !labels.is_empty() {
        out.push_str("\n# ---- data labels ----\n");
        out.push_str(&labels);
    }
    let image = |addr: u32| -> u8 {
        program
            .data
            .iter()
            .find(|c| addr >= c.addr && ((addr - c.addr) as usize) < c.bytes.len())
            .map(|c| c.bytes[(addr - c.addr) as usize])
            .unwrap_or(0)
    };
    for (seg, start, end) in data_ranges(program) {
        out.push_str(&format!("\n# ---- {} (initial contents) ----\n", seg.name()));
        if end.wrapping_sub(start) > MAX_SPAN {
            out.push_str("# (too large to list)\n");
            continue;
        }
        out.push_str(&hex_dump(start, end, &image));
    }
    out
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::layout::{DATA_BASE, EXCEPTION_HANDLER, SP_INIT, TEXT_BASE};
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
            data_items: vec![DataItem {
                addr: DATA_BASE,
                kind: DataKind::Asciiz,
                size: 4,
                labels: vec!["msg".into()],
                loc: SourceLoc::new(0, 2),
            }],
            diagnostics: vec![],
        }
    }

    fn no_mem(_: u32) -> u8 {
        0
    }

    /// A machine view over `read`, with the stack and heap untouched.
    fn view<'a>(read: &'a dyn Fn(u32) -> u8, cpu: &'a CpuState) -> MachineView<'a> {
        MachineView { read, cpu, heap_end: HEAP_BASE, stack_top: SP_INIT + 4, executed: 0 }
    }

    fn reset_cpu() -> CpuState {
        CpuState::reset(TEXT_BASE)
    }

    fn text(data: ExportData) -> String {
        match data {
            ExportData::Text(s) => s,
            ExportData::Bytes(_) => panic!("text expected"),
        }
    }

    #[test]
    fn hex_and_binary_text() {
        let p = sample();
        let cpu = reset_cpu();
        let v = view(&no_mem, &cpu);
        let hex = text(export(ExportKind::TextHex, &p, &v, ListingOptions::default()).unwrap());
        assert_eq!(hex, "20080005\n3c011001\n34240000\n0000000c\n");
        let bin = text(export(ExportKind::TextBinary, &p, &v, ListingOptions::default()).unwrap());
        let first = bin.lines().next().unwrap();
        assert_eq!(first, "00100000000010000000000000000101");
        assert_eq!(bin.lines().count(), 4);
        assert!(bin.lines().all(|l| l.len() == 32));
    }

    #[test]
    fn raw_bytes_are_little_endian() {
        let p = sample();
        let cpu = reset_cpu();
        let data = export(ExportKind::TextRaw, &p, &view(&no_mem, &cpu), ListingOptions::default()).unwrap();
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
        let cpu = reset_cpu();
        let err = export(ExportKind::TextHex, &p, &view(&no_mem, &cpu), ListingOptions::default()).unwrap_err();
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
        // Far-apart data in one segment is dumped as two ranges, not one huge one.
        p.data.push(DataChunk { addr: DATA_BASE + 0x1_0000, bytes: vec![3; 2] });
        let r = data_ranges(&p);
        assert_eq!(r.len(), 3);
        assert_eq!(r[2], (Segment::Data, DATA_BASE + 0x1_0000, DATA_BASE + 0x1_0010));
    }

    /// `.space` reserves memory without initialising it: the dump still covers
    /// it, since that is where programs store their results.
    fn space_program() -> Program {
        let mut p = sample();
        p.symbols.push(sym("frame", DATA_BASE + 4));
        p.data_items.push(DataItem {
            addr: DATA_BASE + 4,
            kind: DataKind::Space,
            size: 4096,
            labels: vec!["frame".into()],
            loc: SourceLoc::new(0, 3),
        });
        p
    }

    #[test]
    fn data_dump_reads_current_memory_including_space_areas() {
        let p = space_program();
        let cpu = reset_cpu();
        let mem = |a: u32| match a {
            DATA_BASE => b'Y',
            a if a == DATA_BASE + 0x800 => 0x5a,
            _ => 0,
        };
        let dump = text(export(ExportKind::DataDump, &p, &view(&mem, &cpu), ListingOptions::default()).unwrap());
        assert!(dump.starts_with("# Data segment dump of demo.asm"), "{dump}");
        assert!(dump.contains("# .data: 0x10010000 - 0x1001100f (4112 bytes)"), "{dump}");
        assert!(dump.contains("0x10010000:  59 00"), "{dump}");
        assert!(dump.contains("0x10010800:  5a 00"), "the .space buffer is dumped:\n{dump}");
        assert!(dump.contains("# frame  0x10010004  (.data)  .space, 4096 bytes"), "{dump}");
        assert!(!dump.contains("heap") && !dump.contains("stack"), "nothing allocated, nothing pushed");
        // Only .space: still exported (MARS shows these buffers too).
        let mut only = space_program();
        only.data.clear();
        only.data_items.remove(0);
        let dump = data_dump(&only, &view(&mem, &cpu)).unwrap();
        assert!(dump.contains("0x10010000:"), "{dump}");
        let mut empty = sample();
        empty.data.clear();
        empty.data_items.clear();
        empty.symbols.retain(|s| s.segment().is_code());
        assert!(data_dump(&empty, &view(&mem, &cpu)).unwrap_err().contains("no data"));
    }

    /// Without recorded declarations, a `.space` area is found from its
    /// label: it reaches the next label (here bitmap_demo's layout).
    #[test]
    fn labels_stand_in_for_unrecorded_space_areas() {
        let mut p = sample();
        p.data_items.clear();
        p.data = vec![DataChunk { addr: DATA_BASE + 4096, bytes: b"done\0".to_vec() }];
        p.symbols = vec![sym("main", TEXT_BASE), sym("frame", DATA_BASE), sym("s_done", DATA_BASE + 4096)];
        assert_eq!(data_ranges(&p), vec![(Segment::Data, DATA_BASE, DATA_BASE + 4096 + 16)]);
        // A trailing one gets one row.
        p.symbols.push(sym("tail", DATA_BASE + 8192));
        assert_eq!(data_ranges(&p)[1], (Segment::Data, DATA_BASE + 8192, DATA_BASE + 8192 + 16));
    }

    #[test]
    fn data_dump_adds_the_heap_and_the_stack_in_use() {
        let p = sample();
        let mut cpu = reset_cpu();
        cpu.gpr[29] = SP_INIT - 20; // five words pushed
        let mem = |a: u32| if a == HEAP_BASE { 0x88 } else { 0 };
        let v = MachineView { read: &mem, cpu: &cpu, heap_end: HEAP_BASE + 8, stack_top: SP_INIT + 4, executed: 7 };
        let dump = data_dump(&p, &v).unwrap();
        assert!(dump.contains("# heap (allocated with sbrk): 0x10040000 - 0x1004000f (16 bytes)"), "{dump}");
        assert!(dump.contains("0x10040000:  88 00"), "{dump}");
        assert!(dump.contains("# stack (from $sp up): 0x7fffefe0 - 0x7fffefff (32 bytes)"), "{dump}");
        assert!(dump.contains("0x7fffeff0:"), "{dump}");
    }

    #[test]
    fn memory_ranges_in_every_format() {
        let mem = |a: u32| (a & 0xff) as u8;
        let dump = text(memory_range(0x1001_0004, 0x1001_0014, RangeFormat::HexDump, &mem).unwrap());
        assert!(dump.starts_with("# Memory 0x10010004 - 0x10010013 (16 bytes"), "{dump}");
        assert_eq!(dump.lines().filter(|l| l.starts_with("0x")).count(), 2, "{dump}");
        let words = text(memory_range(0x1001_0000, 0x1001_0008, RangeFormat::Words, &mem).unwrap());
        assert!(words.contains("0x10010000:  0x03020100     50462976    50462976"), "{words}");
        assert_eq!(words.lines().filter(|l| l.starts_with("0x")).count(), 2);
        let ExportData::Bytes(raw) = memory_range(0x10, 0x14, RangeFormat::Raw, &mem).unwrap() else {
            panic!("bytes expected")
        };
        assert_eq!(raw, vec![0x10, 0x11, 0x12, 0x13]);
        assert!(memory_range(8, 8, RangeFormat::Raw, &mem).unwrap_err().contains("must be after"));
        assert!(check_range(0, MAX_SPAN + 1).unwrap_err().contains("too much"));
        assert!(check_range(0, MAX_SPAN).is_ok());
        let p = sample();
        let cpu = reset_cpu();
        assert!(export(ExportKind::MemoryRange, &p, &view(&mem, &cpu), ListingOptions::default()).is_err());
    }

    #[test]
    fn register_dump_shows_every_register_in_hex_and_decimal() {
        let p = sample();
        let mut cpu = reset_cpu();
        cpu.gpr[8] = -5i32 as u32;
        cpu.hi = 7;
        cpu.set_f32(0, 1.5);
        cpu.set_f64(2, -2.25);
        cpu.set_fcc(3, true);
        cpu.cp0[CP0_CAUSE] = (12 << cause::EXC_CODE_SHIFT) | (1 << 8);
        let mut v = view(&no_mem, &cpu);
        v.executed = 42;
        let dump = text(export(ExportKind::Registers, &p, &v, ListingOptions::default()).unwrap());
        assert!(dump.starts_with("# Registers of demo.asm after 42 instructions (PC = 0x00400000)"), "{dump}");
        assert!(dump.contains("$t0       $8      0xfffffffb              -5"), "{dump}");
        assert!(dump.contains("$sp       $29     0x7fffeffc      2147479548"), "{dump}");
        assert!(dump.contains("hi                0x00000007               7"), "{dump}");
        assert!(dump.contains("$f0     0x3fc00000  1.5"), "{dump}");
        assert!(dump.contains("$f2/$f3: -2.25"), "{dump}");
        assert!(dump.contains("# condition flags: 0=0 1=0 2=0 3=1"), "{dump}");
        assert!(dump.contains("Status    $12     0x0000ff11  IM=11111111 UM=1 EXL=0 IE=1"), "{dump}");
        assert!(dump.contains("ExcCode=12 (Ov)") && dump.contains("IP=00000001"), "{dump}");
        let integer = dump.lines().filter(|l| l.starts_with('$') && (!l.starts_with("$f") || l.starts_with("$fp")));
        assert_eq!(integer.count(), 32, "{dump}");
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
        // Data section with labels (and their declarations) and initial bytes.
        assert!(text.contains("# msg  0x10010000  (.data)  .asciiz, 4 bytes"), "{text}");
        assert!(text.contains("0x10010000:  48 69 21 00"), "{text}");
        assert!(text.contains("|Hi!."), "{text}");
    }

    #[test]
    fn listing_names_data_labels_of_space_only_programs() {
        let mut p = space_program();
        p.data.clear();
        p.data_items.remove(0);
        p.symbols.retain(|s| s.name != "msg");
        let text = listing(&p, ListingOptions::default());
        assert!(text.contains("# ---- data labels ----"), "{text}");
        assert!(text.contains("# frame  0x10010004  (.data)  .space, 4096 bytes"), "{text}");
        assert!(text.contains("# ---- .data (initial contents) ----"), "{text}");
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
    fn declarations_are_described() {
        let item = |kind, size| DataItem { addr: 0, kind, size, labels: vec![], loc: SourceLoc::default() };
        assert_eq!(declaration_text(&item(DataKind::Word, 12)), ".word x 3, 12 bytes");
        assert_eq!(declaration_text(&item(DataKind::Word, 4)), ".word, 4 bytes");
        assert_eq!(declaration_text(&item(DataKind::Byte, 3)), ".byte x 3, 3 bytes");
        assert_eq!(declaration_text(&item(DataKind::Asciiz, 1)), ".asciiz, 1 byte");
        assert_eq!(declaration_text(&item(DataKind::Space, 40)), ".space, 40 bytes");
    }

    #[test]
    fn sheet_labels_and_descriptions() {
        assert_eq!(ExportKind::TextHex.sheet_label(), "Text segment as hex words");
        assert_eq!(ExportKind::Listing.sheet_label(), "Listing (address, code, source)");
        assert_eq!(ExportKind::MemoryRange.sheet_label(), "Memory range…", "it still opens a window");
        assert_eq!(ExportKind::TextBinary.short_description(), "One word per line, written as 32 binary digits.");
        for k in ExportKind::ALL {
            assert!(!k.sheet_label().ends_with('…') || k == ExportKind::MemoryRange, "{k:?}");
            assert!(k.short_description().ends_with('.'), "{k:?}");
            assert_ne!(k.short_description(), k.tooltip(), "{k:?}: the tooltip stays the long text");
        }
        assert!(ExportKind::TextRaw.is_binary() && !ExportKind::TextHex.is_binary());
    }

    #[test]
    fn preview_helpers_count_and_cut() {
        let text = ExportData::Text(String::from("one\ntwo\nthree\n"));
        assert_eq!(text.first_lines(2), vec!["one", "two"]);
        assert_eq!(text.first_lines(9), vec!["one", "two", "three"]);
        assert_eq!(text.line_count(100), Some((3, false)));
        assert_eq!(text.line_count(3), Some((3, false)), "exactly the cap");
        assert_eq!(text.line_count(2), Some((2, true)), "more than the cap");
        assert_eq!(ExportData::Text("no newline".into()).line_count(10), Some((1, false)));
        assert_eq!(ExportData::Text(String::new()).line_count(10), Some((0, false)));
        let bytes = ExportData::Bytes((0u8..40).collect());
        assert_eq!(bytes.line_count(10), None, "a binary file has no lines");
        assert!(bytes.first_lines(3).is_empty());
        assert_eq!(
            byte_rows(&(0u8..40).collect::<Vec<_>>(), 8),
            vec![
                "0000:  00 01 02 03 04 05 06 07  08 09 0a 0b 0c 0d 0e 0f",
                "0010:  10 11 12 13 14 15 16 17  18 19 1a 1b 1c 1d 1e 1f",
                "0020:  20 21 22 23 24 25 26 27",
            ]
        );
        assert_eq!(byte_rows(&[0xff; 64], 2).len(), 2, "at most `rows` rows");
        assert_eq!(describe_size(0), "0 bytes");
        assert_eq!(describe_size(1), "1 byte");
        assert_eq!(describe_size(1023), "1,023 bytes");
        assert_eq!(describe_size(1024), "about 1.0 KB");
        assert_eq!(describe_size(2_662), "about 2.6 KB");
        assert_eq!(describe_size(5 * 1024 * 1024 + 512 * 1024), "about 5.5 MB");
    }

    #[test]
    fn kinds_have_metadata() {
        for k in ExportKind::ALL {
            assert!(!k.menu_label().is_empty());
            assert!(!k.tooltip().is_empty());
            assert!(k.default_file_name("hello").starts_with("hello_"));
            assert!(k.default_file_name("hello").ends_with(k.extension()));
        }
        let grouped: Vec<ExportKind> = ExportKind::MENU_GROUPS.iter().flat_map(|g| g.iter().copied()).collect();
        assert_eq!(grouped, ExportKind::ALL.to_vec(), "the menu offers every export once, in order");
        assert!(ExportKind::DataDump.uses_machine_state() && ExportKind::Registers.uses_machine_state());
        assert!(ExportKind::MemoryRange.uses_machine_state());
        assert!(!ExportKind::Listing.uses_machine_state());
        assert_eq!(ExportData::Text("ab".into()).len(), 2);
        assert!(ExportData::Bytes(vec![]).is_empty());
        for f in RangeFormat::ALL {
            assert!(!f.label().is_empty() && !f.extension().is_empty() && !f.filter_name().is_empty());
        }
    }
}
