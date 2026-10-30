//! The CODE view's line model (RC §3.1, §3.2, §3.9): every line of one source
//! file split into the view's columns — labels, mnemonic, operands, comment —
//! with the listing entries (`Program::text` indices) the line produced and
//! the kind of line it is.
//!
//! Lines come from the source snapshot taken when the program was assembled
//! (`RunView::sources`), not from the editor, whose text may have changed
//! since. When a file's text could not be captured, its rows are rebuilt from
//! the assembled statements (`TextEntry::source`, one row per statement) and
//! [`FileLines::fallback`] is set, so the view can say so.
//!
//! [`LineModel`] builds each file once per (program, snapshot) pair, on first
//! use.

use super::hints::LineSpan;
use crate::panels::text_segment::model;
use crate::run_state::SourceSnapshot;
use mips_core::isa::{Op, decode};
use mips_core::{Program, SourceLoc};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// Columns a tab stops at, for tabs inside comments and operands.
pub const TAB_STOP: usize = 4;

/// What the mnemonic column holds (it picks the mnemonic's colour).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MnKind {
    /// A real instruction written as-is.
    Real,
    /// A pseudo-instruction (or another form the assembler rewrote).
    Pseudo,
    /// A directive (`.word`, `.asciiz`, `.text`, …).
    Directive,
    /// A macro call.
    Macro,
}

/// The kind of a source line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineKind {
    /// An instruction or macro call (with code when `entries` is not empty).
    Code,
    /// A directive line.
    Directive,
    /// Only labels (and maybe a comment).
    LabelOnly,
    /// Only a comment.
    Comment,
    /// Nothing at all.
    Blank,
}

/// One source line, split into the view's columns.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeLine {
    pub loc: SourceLoc,
    /// The line's label definitions as written, each with its colon (`fact:`), space-separated.
    pub labels: String,
    pub mnemonic: String,
    pub mn_kind: Option<MnKind>,
    pub operands: String,
    /// The comment with its `#`, tabs expanded.
    pub comment: String,
    /// Indices into `Program::text` of the words the line produced (empty without code).
    pub entries: Range<usize>,
    pub kind: LineKind,
}

impl CodeLine {
    /// Whether the line produced instruction words.
    pub fn has_code(&self) -> bool {
        !self.entries.is_empty()
    }

    /// The line's source text as shown (labels, statement, comment).
    pub fn source_text(&self) -> String {
        let statement = match (self.mnemonic.is_empty(), self.operands.is_empty()) {
            (true, _) => String::new(),
            (false, true) => self.mnemonic.clone(),
            (false, false) => format!("{} {}", self.mnemonic, self.operands),
        };
        [self.labels.as_str(), statement.as_str(), self.comment.as_str()]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A source line taken apart (see [`parse`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub labels: Vec<String>,
    pub mnemonic: String,
    pub operands: String,
    pub comment: String,
}

/// Expand tabs to [`TAB_STOP`] columns.
pub fn expand_tabs(text: &str) -> String {
    if !text.contains('\t') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + 8);
    let mut col = 0usize;
    for c in text.chars() {
        if c == '\t' {
            let n = TAB_STOP - col % TAB_STOP;
            out.extend(std::iter::repeat_n(' ', n));
            col += n;
        } else {
            out.push(c);
            col += 1;
        }
    }
    out
}

/// The byte index of the `#` that starts the comment of `line`, if any: a `#`
/// inside a string (`"a # b"`) or a character literal (`'#'`), escapes
/// included, does not count.
pub fn comment_start(line: &str) -> Option<usize> {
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
            None => match c {
                '"' | '\'' => quote = Some(c),
                '#' => return Some(i),
                _ => {}
            },
        }
    }
    None
}

fn is_label_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$')
}

/// Take a label definition (`name:`) off the front of `code`.
fn take_label(code: &str) -> Option<(&str, &str)> {
    let end = code.find(|c: char| !is_label_char(c)).unwrap_or(code.len());
    if end == 0 {
        return None;
    }
    let rest = code[end..].trim_start_matches([' ', '\t']);
    let rest = rest.strip_prefix(':')?;
    Some((&code[..end], rest))
}

/// Split one source line into labels, mnemonic, operands and comment. A
/// trailing `\r` (CRLF files) is dropped; tabs in the operands become single
/// spaces and tabs in the comment are expanded.
pub fn parse(line: &str) -> Parsed {
    let line = line.trim_end_matches(['\r', '\n']);
    let (code, comment) = match comment_start(line) {
        Some(i) => (&line[..i], expand_tabs(line[i..].trim_end())),
        None => (line, String::new()),
    };
    let mut rest = code.trim_start();
    let mut labels = Vec::new();
    while let Some((name, after)) = take_label(rest) {
        labels.push(name.to_owned());
        rest = after.trim_start();
    }
    let rest = rest.trim_end();
    let split = rest.find(|c: char| c.is_whitespace() || c == '(').unwrap_or(rest.len());
    let mnemonic = rest[..split].to_owned();
    let operands = rest[split..].trim().replace('\t', " ");
    Parsed { labels, mnemonic, operands, comment }
}

/// The names of every macro the files define (`.macro name …`).
pub fn macro_names(sources: &SourceSnapshot) -> HashSet<String> {
    let mut names = HashSet::new();
    for text in sources.files.iter().flatten() {
        for line in text.lines() {
            let parsed = parse(line);
            if parsed.mnemonic.eq_ignore_ascii_case(".macro") {
                let name = parsed.operands.split(|c: char| c.is_whitespace() || c == '(').next().unwrap_or("");
                if !name.is_empty() {
                    names.insert(name.to_owned());
                }
            }
        }
    }
    names
}

/// The lines of one file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileLines {
    pub file: u16,
    /// Sorted by line number.
    pub lines: Vec<CodeLine>,
    /// The file's text was not captured: the rows are the assembled statements.
    pub fallback: bool,
}

impl FileLines {
    /// The lines of `file` of `program`, from its source `text` when there is
    /// one, else from the assembled statements.
    pub fn build(program: &Program, file: u16, text: Option<&str>, macros: &HashSet<String>) -> Self {
        let ranges = entry_ranges(program, file);
        let mut lines = Vec::new();
        match text {
            Some(text) => {
                for (i, raw) in text.split('\n').enumerate() {
                    let loc = SourceLoc::new(file, i as u32 + 1);
                    let entries = ranges.get(&loc.line).cloned().unwrap_or(0..0);
                    lines.push(code_line(program, loc, parse(raw), entries, macros));
                }
                // A trailing newline leaves one empty line that no editor shows.
                if text.ends_with('\n') && lines.last().is_some_and(|l| l.kind == LineKind::Blank) {
                    lines.pop();
                }
            }
            None => {
                let mut seen = HashSet::new();
                for e in program.text.iter().filter(|e| e.loc.file == file && e.expansion_index == 0) {
                    if !seen.insert(e.loc.line) {
                        continue;
                    }
                    let mut parsed = parse(&e.source);
                    parsed.labels = model::labels_at(&program.symbols, e.addr).map(|s| s.name.clone()).collect();
                    let entries = ranges.get(&e.loc.line).cloned().unwrap_or(0..0);
                    lines.push(code_line(program, e.loc, parsed, entries, macros));
                }
                lines.sort_by_key(|l| l.loc.line);
            }
        }
        Self { file, lines, fallback: text.is_none() }
    }

    /// The row showing source line `line`.
    pub fn row_of(&self, line: u32) -> Option<usize> {
        self.lines.binary_search_by_key(&line, |l| l.loc.line).ok()
    }

    /// The hint engine's spans of `rows`.
    pub fn spans(&self, rows: Range<usize>) -> Vec<LineSpan> {
        let rows = rows.start.min(self.lines.len())..rows.end.min(self.lines.len());
        self.lines[rows].iter().map(|l| LineSpan { loc: l.loc, entries: l.entries.clone() }).collect()
    }

    /// The nearest row with code before (`forward == false`) or after `from`;
    /// from no row, the first (or last) row with code.
    pub fn next_code_row(&self, from: Option<usize>, forward: bool) -> Option<usize> {
        let has = |i: &usize| self.lines[*i].has_code();
        match (from, forward) {
            (Some(r), true) => (r + 1..self.lines.len()).find(has),
            (Some(r), false) => (0..r.min(self.lines.len())).rev().find(has),
            (None, true) => (0..self.lines.len()).find(has),
            (None, false) => (0..self.lines.len()).rev().find(has),
        }
    }

    /// The widest line number of the file, formatted as shown (`1,213`).
    pub fn widest_number(&self) -> String {
        line_number(self.lines.last().map_or(0, |l| l.loc.line))
    }
}

/// A line number as the view shows it (`1,213`).
pub fn line_number(line: u32) -> String {
    crate::run_loop::group_thousands(u64::from(line))
}

/// `Program::text` index ranges of every line of `file` that produced words.
fn entry_ranges(program: &Program, file: u16) -> HashMap<u32, Range<usize>> {
    let mut ranges: HashMap<u32, Range<usize>> = HashMap::new();
    for (i, e) in program.text.iter().enumerate().filter(|(_, e)| e.loc.file == file) {
        ranges
            .entry(e.loc.line)
            .and_modify(|r| {
                r.start = r.start.min(i);
                r.end = r.end.max(i + 1);
            })
            .or_insert(i..i + 1);
    }
    ranges
}

fn code_line(
    program: &Program,
    loc: SourceLoc,
    parsed: Parsed,
    entries: Range<usize>,
    macros: &HashSet<String>,
) -> CodeLine {
    let Parsed { labels, mnemonic, operands, comment } = parsed;
    let mn_kind = (!mnemonic.is_empty()).then(|| {
        if mnemonic.starts_with('.') {
            MnKind::Directive
        } else if macros.contains(&mnemonic) {
            MnKind::Macro
        } else if let Some(entry) = program.text.get(entries.start).filter(|_| !entries.is_empty()) {
            match model::source_kind(entry, decode(entry.word).map(|i| i.op)) {
                model::SourceKind::Real => MnKind::Real,
                model::SourceKind::Directive => MnKind::Directive,
                model::SourceKind::Pseudo => MnKind::Pseudo,
            }
        } else if Op::from_mnemonic(&mnemonic).is_some() {
            MnKind::Real
        } else {
            MnKind::Pseudo
        }
    });
    let kind = match mn_kind {
        Some(MnKind::Directive) => LineKind::Directive,
        Some(_) => LineKind::Code,
        None if !labels.is_empty() => LineKind::LabelOnly,
        None if !comment.is_empty() => LineKind::Comment,
        None => LineKind::Blank,
    };
    let labels = labels.iter().map(|l| format!("{l}:")).collect::<Vec<_>>().join(" ");
    CodeLine { loc, labels, mnemonic, mn_kind, operands, comment, entries, kind }
}

/// Every file's lines for one (program, snapshot) pair, built on first use.
pub struct LineModel {
    program: Arc<Program>,
    sources: Arc<SourceSnapshot>,
    macros: HashSet<String>,
    files: HashMap<u16, Arc<FileLines>>,
}

impl std::fmt::Debug for LineModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LineModel").field("files", &self.files.len()).finish_non_exhaustive()
    }
}

impl LineModel {
    pub fn new(program: Arc<Program>, sources: Arc<SourceSnapshot>) -> Self {
        let macros = macro_names(&sources);
        Self { program, sources, macros, files: HashMap::new() }
    }

    /// Whether the model was built for this program and snapshot.
    pub fn is_for(&self, program: &Arc<Program>, sources: &Arc<SourceSnapshot>) -> bool {
        Arc::ptr_eq(&self.program, program) && Arc::ptr_eq(&self.sources, sources)
    }

    /// The lines of `file`.
    pub fn file(&mut self, file: u16) -> Arc<FileLines> {
        let Self { program, sources, macros, files } = self;
        files
            .entry(file)
            .or_insert_with(|| {
                let text = sources.files.get(usize::from(file)).and_then(Option::as_deref);
                Arc::new(FileLines::build(program, file, text, macros))
            })
            .clone()
    }

    /// The display name of `file`.
    pub fn file_name(&self, file: u16) -> String {
        match self.program.files.get(usize::from(file)) {
            Some(f) if !f.name.is_empty() => f.name.clone(),
            _ => format!("file {file}"),
        }
    }
}
