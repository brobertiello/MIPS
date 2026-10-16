//! The output of the assembler: an assembled program ready to load.

use crate::layout::{EXCEPTION_HANDLER, Segment, TEXT_BASE};
use std::path::PathBuf;

/// A position in the source code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceLoc {
    /// Index into [`Program::files`] (0 = the main file being assembled).
    pub file: u16,
    /// 1-based line number.
    pub line: u32,
}

impl SourceLoc {
    pub fn new(file: u16, line: u32) -> Self {
        Self { file, line }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Severity {
    Error,
    Warning,
}

/// An assembler error or warning.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub loc: SourceLoc,
    /// 1-based column of the offending token, when known.
    pub column: Option<u32>,
    pub message: String,
}

impl Diagnostic {
    pub fn error(loc: SourceLoc, message: impl Into<String>) -> Self {
        Self { severity: Severity::Error, loc, column: None, message: message.into() }
    }

    pub fn warning(loc: SourceLoc, message: impl Into<String>) -> Self {
        Self { severity: Severity::Warning, loc, column: None, message: message.into() }
    }

    pub fn at_column(mut self, column: u32) -> Self {
        self.column = Some(column);
        self
    }

    pub fn is_error(&self) -> bool {
        self.severity == Severity::Error
    }
}

/// One source file that contributed to the program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceFile {
    /// Display name (file name, or "untitled").
    pub name: String,
    pub path: Option<PathBuf>,
}

/// One assembled instruction word in a code segment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEntry {
    pub addr: u32,
    pub word: u32,
    pub loc: SourceLoc,
    /// The source statement as written, with label definitions and comments
    /// removed and whitespace tidied, e.g. `li $t0, 5`. Every word of a
    /// pseudo-instruction expansion carries the same text.
    pub source: String,
    /// Position of this word within its statement's expansion (0 = first).
    pub expansion_index: u8,
    /// Number of words the statement expanded to (1 for real instructions).
    pub expansion_len: u8,
}

impl TextEntry {
    /// True for words produced by expanding a pseudo-instruction (or macro-like
    /// directive) rather than a single real instruction.
    pub fn is_expanded(&self) -> bool {
        self.expansion_len > 1
    }
}

/// A block of initialised data to copy into memory at load time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataChunk {
    pub addr: u32,
    pub bytes: Vec<u8>,
}

/// What a data directive declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DataKind {
    Byte,
    Half,
    Word,
    Float,
    Double,
    /// `.ascii`: characters, no terminator.
    Ascii,
    /// `.asciiz` / `.asciz`: characters followed by a NUL.
    Asciiz,
    /// `.space n`: n zero bytes.
    Space,
    /// `.extern sym size`.
    Extern,
}

impl DataKind {
    /// Size of one element in bytes (1 for strings and space).
    pub fn element_size(self) -> u32 {
        match self {
            DataKind::Half => 2,
            DataKind::Word | DataKind::Float => 4,
            DataKind::Double => 8,
            _ => 1,
        }
    }

    /// The directive that declares this kind, e.g. `.word`.
    pub fn directive(self) -> &'static str {
        match self {
            DataKind::Byte => ".byte",
            DataKind::Half => ".half",
            DataKind::Word => ".word",
            DataKind::Float => ".float",
            DataKind::Double => ".double",
            DataKind::Ascii => ".ascii",
            DataKind::Asciiz => ".asciiz",
            DataKind::Space => ".space",
            DataKind::Extern => ".extern",
        }
    }
}

/// One data declaration (a directive statement in a data segment), so views can
/// show memory "as declared": `.word 1, 2, 3` as three integers, `.asciiz` as a
/// string, `.double` as doubles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataItem {
    /// Address of the first byte (after alignment).
    pub addr: u32,
    pub kind: DataKind,
    /// Total size in bytes (for `.asciiz` including every terminating NUL).
    pub size: u32,
    /// Labels defined at `addr` for this declaration (may be empty).
    pub labels: Vec<String>,
    pub loc: SourceLoc,
}

impl DataItem {
    /// Number of elements (`size / element_size`).
    pub fn count(&self) -> u32 {
        self.size / self.kind.element_size()
    }

    pub fn end(&self) -> u32 {
        self.addr.wrapping_add(self.size)
    }
}

/// A label (or `.extern` symbol).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub addr: u32,
    /// Declared with `.globl` / `.global`.
    pub global: bool,
    pub loc: SourceLoc,
}

impl Symbol {
    pub fn segment(&self) -> Segment {
        Segment::of(self.addr)
    }
}

/// An assembled program.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Program {
    /// Source files; index 0 is the main file, followed by `.include`d files.
    pub files: Vec<SourceFile>,
    /// Every instruction word (user `.text` and kernel `.ktext`), sorted by address.
    pub text: Vec<TextEntry>,
    /// Initialised data (`.data`, `.kdata`, `.extern`), in any order.
    pub data: Vec<DataChunk>,
    /// Labels, sorted by address then name.
    pub symbols: Vec<Symbol>,
    /// Every data declaration in `.data`/`.kdata`/`.extern`, sorted by address
    /// (includes `.space`, which has no bytes in [`Program::data`]).
    pub data_items: Vec<DataItem>,
    /// Warnings produced by a successful assembly.
    pub diagnostics: Vec<Diagnostic>,
}

impl Program {
    /// Index into [`Program::text`] of the word at `addr`.
    pub fn text_index(&self, addr: u32) -> Option<usize> {
        self.text.binary_search_by_key(&addr, |e| e.addr).ok()
    }

    /// The instruction word at `addr`, if the assembler produced one.
    pub fn text_at(&self, addr: u32) -> Option<&TextEntry> {
        self.text_index(addr).map(|i| &self.text[i])
    }

    /// Look up a label by name.
    pub fn symbol(&self, name: &str) -> Option<&Symbol> {
        self.symbols.iter().find(|s| s.name == name)
    }

    /// The first label defined at `addr`.
    pub fn label_at(&self, addr: u32) -> Option<&str> {
        let i = self.symbols.partition_point(|s| s.addr < addr);
        self.symbols.get(i).filter(|s| s.addr == addr).map(|s| s.name.as_str())
    }

    /// All instruction addresses generated from the given source line.
    pub fn addresses_for_line(&self, loc: SourceLoc) -> Vec<u32> {
        self.text.iter().filter(|e| e.loc == loc).map(|e| e.addr).collect()
    }

    /// The first instruction address generated from the given source line.
    pub fn first_address_for_line(&self, loc: SourceLoc) -> Option<u32> {
        self.text.iter().find(|e| e.loc == loc && e.expansion_index == 0).map(|e| e.addr)
    }

    /// `[start, end)` of the user `.text` words, if there are any.
    pub fn user_text_range(&self) -> Option<(u32, u32)> {
        let user: Vec<&TextEntry> = self.text.iter().filter(|e| Segment::of(e.addr) == Segment::Text).collect();
        Some((user.first()?.addr, user.last()?.addr + 4))
    }

    /// Whether a kernel exception handler was assembled at 0x80000180.
    pub fn has_exception_handler(&self) -> bool {
        self.text_at(EXCEPTION_HANDLER).is_some()
    }

    /// Where execution starts: `main` when `start_at_main` is set and a `main`
    /// label exists in `.text`, otherwise the first `.text` word (or the
    /// `.text` base address if the program has no user code).
    pub fn entry_point(&self, start_at_main: bool) -> u32 {
        if start_at_main {
            if let Some(s) = self.symbol("main") {
                if s.segment() == Segment::Text {
                    return s.addr;
                }
            }
        }
        self.user_text_range().map(|(start, _)| start).unwrap_or(TEXT_BASE)
    }

    /// Number of user + kernel instruction words.
    pub fn instruction_count(&self) -> usize {
        self.text.len()
    }

    /// Total bytes of initialised data.
    pub fn data_size(&self) -> usize {
        self.data.iter().map(|d| d.bytes.len()).sum()
    }

    /// The declaration containing `addr`, if any.
    pub fn data_item_at(&self, addr: u32) -> Option<&DataItem> {
        let i = self.data_items.partition_point(|d| d.addr <= addr);
        self.data_items[..i].iter().rev().find(|d| addr < d.end())
    }

    /// Address ranges `[start, end)` covered by data declarations (initialised
    /// data *and* `.space`/`.extern` areas), merged where they touch, sorted.
    pub fn data_ranges(&self) -> Vec<(u32, u32)> {
        let mut spans: Vec<(u32, u32)> = self
            .data_items
            .iter()
            .map(|d| (d.addr, d.end()))
            .chain(self.data.iter().map(|c| (c.addr, c.addr.wrapping_add(c.bytes.len() as u32))))
            .filter(|(a, b)| b > a)
            .collect();
        spans.sort_unstable();
        let mut merged: Vec<(u32, u32)> = Vec::new();
        for (a, b) in spans {
            match merged.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        merged
    }
}
