//! Outline model: the sections and labels of the source (WA §2.5).
//!
//! Pure: built from the document text, the names it defines ([`DocNames`])
//! and the texts of its `.include`d files, never by assembling. Lines are
//! walked with [`classify_line`]:
//!
//! * **Sections** in source order (`.data`, `.text`, `.ktext`, `.kdata`, a
//!   section that appears twice is one section), then one branch per include.
//!   Statements before any section directive are in `.text`.
//! * **Items** in source order: data labels with their directive (`.word ×13`,
//!   `.space 64`), the entry (`main`) with the procedures it calls and the
//!   syscalls it makes, procedures (`jal` targets: recursive / leaf, and the
//!   registers saved on the stack), local labels, duplicates, macros.
//! * **Bodies:** a procedure runs from its label to the next procedure or
//!   entry label (or the next section directive).
//! * **Folding:** more than 20 local labels in a section fold into one row;
//!   more than 50 data labels, or more than 20 procedures, fold after the
//!   first 3.
//! * A program without `.ktext` gets a `.ktext` section with one row:
//!   no handler, exceptions stop the program.

use crate::panels::editor::highlight::{DocNames, TokenKind, classify_line, strip_comment};
use crate::run_loop::group_thousands;
use mips_core::SourceLoc;
use std::collections::HashSet;
use std::ops::Range;

/// More local labels than this in a section fold into one row.
pub const FOLD_LOCALS_ABOVE: usize = 20;
/// More data labels than this in a section fold after the first [`FOLD_KEEP`].
pub const FOLD_DATA_ABOVE: usize = 50;
/// More procedures than this in a section fold after the first [`FOLD_KEEP`].
pub const FOLD_PROCEDURES_ABOVE: usize = 20;
/// Rows of a folded kind that stay visible.
pub const FOLD_KEEP: usize = 3;

/// The name of the missing-handler row.
pub const NO_HANDLER: &str = "no handler";
/// The detail of the missing-handler row (PLAN D29).
pub const NO_HANDLER_DETAIL: &str = "exceptions stop the program";

/// Mnemonics whose label operand is a procedure call.
const CALLS: &[&str] = &["jal", "bal", "bgezal", "bltzal"];

/// Directives that put values into a data section.
const DATA_DIRECTIVES: &[&str] =
    &[".word", ".half", ".byte", ".float", ".double", ".ascii", ".asciiz", ".asciz", ".space"];

/// What a section of the outline is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SectionKind {
    Data,
    Text,
    KText,
    KData,
    /// An `.include`d file.
    Include,
}

impl SectionKind {
    fn directive(self) -> &'static str {
        match self {
            SectionKind::Data => ".data",
            SectionKind::Text => ".text",
            SectionKind::KText => ".ktext",
            SectionKind::KData => ".kdata",
            SectionKind::Include => ".include",
        }
    }

    fn of_directive(d: &str) -> Option<SectionKind> {
        Some(match d {
            ".data" => SectionKind::Data,
            ".text" => SectionKind::Text,
            ".ktext" => SectionKind::KText,
            ".kdata" => SectionKind::KData,
            _ => return None,
        })
    }

    fn is_code(self) -> bool {
        matches!(self, SectionKind::Text | SectionKind::KText)
    }
}

/// Which rows a folded group holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fold {
    Data,
    Procedures,
    Locals,
}

/// What a row of the outline is (WA §2.5 table).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemKind {
    /// ▪ a label in a data section.
    Data,
    /// ▶ `main`.
    Entry,
    /// ƒ a `jal` target.
    Procedure,
    /// · any other code label.
    Local,
    /// ✕ a label defined a second time (row on `bad_bg`).
    Duplicate,
    /// ◇ a `.macro`.
    Macro,
    /// ▸ a folded group of rows.
    Folded(Fold),
    /// ⚠ the missing `.ktext` handler.
    NoHandler,
}

/// One row of the outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub kind: ItemKind,
    pub name: String,
    /// Shown after the name in `muted` (`.word ×13`, `recursive · saves $ra`).
    pub detail: String,
    /// Where the definition is (`None` for folded groups and the missing handler).
    pub loc: Option<SourceLoc>,
    /// 0-based character column of the name on its line.
    pub column: u32,
    /// The right-hand column: `line 30`, `1,185`, `m:4`, `—`.
    pub line_text: String,
    /// The lines a procedure body or a data label's values cover (1-based,
    /// end exclusive): the caret inside makes the row hot. Empty otherwise.
    pub extent: Range<u32>,
    /// The rows of a folded group.
    pub children: Vec<Item>,
}

impl Item {
    /// Whether the caret on `line` of `file` lies inside this row's extent.
    pub fn contains(&self, file: u16, line: u32) -> bool {
        self.loc.is_some_and(|l| l.file == file) && self.extent.contains(&line)
    }
}

/// One section (or included file) of the outline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Section {
    pub kind: SectionKind,
    /// The file it belongs to (0 = the document).
    pub file: u16,
    /// `.data`, `.text`, … or the included file's name.
    pub head: String,
    /// `6 labels · 144 bytes`, `2 procedures`, `.include · 9 macros`.
    pub note: String,
    pub items: Vec<Item>,
}

/// The outline of a document.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outline {
    pub sections: Vec<Section>,
    /// Distinct labels defined (the document and its includes).
    pub labels: usize,
    /// Lines of the document.
    pub lines: u32,
    /// Some rows were folded.
    pub folded: bool,
}

impl Outline {
    /// No sections and no labels: the empty state.
    pub fn is_empty(&self) -> bool {
        self.sections.is_empty()
    }

    /// Every row, folded children included.
    #[cfg(test)]
    pub fn all_items(&self) -> impl Iterator<Item = &Item> {
        self.sections.iter().flat_map(|s| s.items.iter().flat_map(|i| std::iter::once(i).chain(i.children.iter())))
    }
}

/// An `.include`d file's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncludeText {
    /// Its index in the build's file list (`SourceLoc::file`).
    pub file: u16,
    pub name: String,
    pub text: String,
}

/// What a data label holds.
#[derive(Clone, Debug, PartialEq, Eq)]
struct DataDesc {
    directive: String,
    count: usize,
    /// The argument of `.space`.
    space: Option<String>,
}

/// A label definition.
struct LabelDef {
    name: String,
    line: u32,
    column: u32,
    section: SectionKind,
    /// The line of the first definition when this one is a duplicate.
    first: Option<u32>,
    data: Option<DataDesc>,
}

/// A statement of a code section: its mnemonic and operands (no punctuation).
struct Stmt {
    line: u32,
    mnemonic: String,
    ops: Vec<(TokenKind, String)>,
}

impl Stmt {
    /// The label a call statement calls.
    fn call_target(&self) -> Option<&str> {
        if !CALLS.contains(&self.mnemonic.as_str()) {
            return None;
        }
        self.ops
            .iter()
            .rev()
            .find(|(k, _)| matches!(k, TokenKind::LabelRef | TokenKind::Identifier))
            .map(|(_, t)| t.as_str())
    }
}

/// A `.macro` definition.
struct MacroDef {
    name: String,
    params: Vec<String>,
    line: u32,
    column: u32,
    section: SectionKind,
}

/// One file, walked once.
#[derive(Default)]
struct FileScan {
    /// Sections in order of first appearance.
    order: Vec<SectionKind>,
    labels: Vec<LabelDef>,
    stmts: Vec<Stmt>,
    macros: Vec<MacroDef>,
    /// Lines of the section directives.
    switches: Vec<u32>,
    has_ktext: bool,
    lines: u32,
}

impl FileScan {
    fn note_section(&mut self, section: SectionKind) {
        if !self.order.contains(&section) {
            self.order.push(section);
        }
    }

    /// The first line after `line` where the section changes (or the end).
    fn next_switch(&self, line: u32) -> u32 {
        self.switches.iter().copied().find(|&l| l > line).unwrap_or(self.lines + 1)
    }
}

/// The number of values of a data directive's operands, and its first argument.
fn count_values(directive: &str, operands: &str) -> (usize, String) {
    let mut pieces = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in operands.chars() {
        match quote {
            Some(q) => {
                current.push(c);
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => {
                quote = Some(c);
                current.push(c);
            }
            None if c == ',' => pieces.push(std::mem::take(&mut current)),
            None => current.push(c),
        }
    }
    pieces.push(current);
    let pieces: Vec<&str> = pieces.iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
    let first = pieces.first().map(|p| p.to_string()).unwrap_or_default();
    let count = if directive == ".space" {
        1
    } else {
        pieces
            .iter()
            .map(|p| match p.rsplit_once(':') {
                // `value : n` repeats the value n times.
                Some((_, n)) if !p.starts_with('"') => n.trim().parse::<usize>().unwrap_or(1).max(1),
                _ => 1,
            })
            .sum()
    };
    (count, first)
}

/// Walk one file's lines.
fn scan(text: &str, names: &DocNames) -> FileScan {
    use TokenKind as K;
    let mut s = FileScan::default();
    let mut section = SectionKind::Text;
    let mut in_macro = false;
    let mut first_def: std::collections::HashMap<String, u32> = std::collections::HashMap::new();
    // The data label collecting values, and whether it may take more lines of the same directive.
    let mut data_label: Option<usize> = None;
    for (idx, raw) in text.split('\n').enumerate() {
        let line_no = idx as u32 + 1;
        s.lines = line_no;
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        let tokens = classify_line(line, Some(names));
        let sig: Vec<(K, &str, Range<usize>)> = tokens
            .iter()
            .filter(|t| !matches!(t.kind, K::Whitespace | K::Comment))
            .map(|t| (t.kind, &line[t.range.clone()], t.range.clone()))
            .collect();
        let mut k = 0;
        while k + 1 < sig.len() && sig[k].0 == K::LabelDef && sig[k].1 != ":" && sig[k + 1].1 == ":" {
            if !in_macro {
                let name = sig[k].1.to_string();
                s.note_section(section);
                let column = line[..sig[k].2.start].chars().count() as u32;
                let first = first_def.get(&name).copied();
                if first.is_none() {
                    first_def.insert(name.clone(), line_no);
                }
                s.labels.push(LabelDef { name, line: line_no, column, section, first, data: None });
                data_label = (!section.is_code() && first.is_none()).then(|| s.labels.len() - 1);
            }
            k += 2;
        }
        let rest = &sig[k..];
        let Some((kind, word, range)) = rest.first() else { continue };
        let lower = word.to_ascii_lowercase();
        if *kind == K::Directive {
            match lower.as_str() {
                ".macro" => {
                    if !in_macro && let Some((_, name, name_range)) = rest.get(1) {
                        let params = rest[2..].iter().filter(|t| t.0 == K::MacroParam).map(|t| t.1.to_string());
                        s.note_section(section);
                        s.macros.push(MacroDef {
                            name: name.to_string(),
                            params: params.collect(),
                            line: line_no,
                            column: line[..name_range.start].chars().count() as u32,
                            section,
                        });
                    }
                    in_macro = true;
                }
                ".end_macro" => in_macro = false,
                _ if in_macro => {}
                d => {
                    if let Some(next) = SectionKind::of_directive(d) {
                        section = next;
                        s.note_section(section);
                        s.switches.push(line_no);
                        s.has_ktext |= next == SectionKind::KText;
                        data_label = None;
                    } else if DATA_DIRECTIVES.contains(&d) {
                        let operands = strip_comment(&line[range.end..]);
                        let (count, first) = count_values(d, operands);
                        if let Some(i) = data_label {
                            let label = &mut s.labels[i];
                            match &mut label.data {
                                None => {
                                    let space = (d == ".space").then_some(first);
                                    label.data = Some(DataDesc { directive: d.to_string(), count, space });
                                }
                                Some(desc) if desc.directive == d && d != ".space" => desc.count += count,
                                Some(_) => data_label = None,
                            }
                        }
                    }
                }
            }
            continue;
        }
        if in_macro {
            continue;
        }
        if matches!(kind, K::Instruction | K::Pseudo | K::Identifier | K::MacroName) {
            s.note_section(section);
            let ops = rest[1..].iter().filter(|t| t.0 != K::Punct).map(|t| (t.0, t.1.to_string())).collect();
            s.stmts.push(Stmt { line: line_no, mnemonic: lower, ops });
        }
    }
    s
}

/// `1 label`, `2 labels`.
fn plural(n: usize, one: &str) -> String {
    format!("{} {one}{}", group_thousands(n as u64), if n == 1 { "" } else { "s" })
}

/// `144 bytes`, `18.4 KB`.
pub fn bytes_text(bytes: usize) -> String {
    if bytes < 1024 { plural(bytes, "byte") } else { format!("{:.1} KB", bytes as f64 / 1024.0) }
}

/// The right-hand column of a row: `line {n}` in files under 1,000 lines,
/// otherwise `{n}` grouped; `{initial}:{n}` for an included file's rows.
pub fn line_text(loc: SourceLoc, main_lines: u32, include_name: Option<&str>) -> String {
    match include_name {
        Some(name) => {
            let initial = name.chars().next().map_or_else(String::new, |c| c.to_lowercase().collect());
            format!("{initial}:{}", group_thousands(u64::from(loc.line)))
        }
        None if main_lines < 1000 => format!("line {}", loc.line),
        None => group_thousands(u64::from(loc.line)),
    }
}

/// `$v0` / `$2`.
fn is_v0(reg: &str) -> bool {
    reg == "$v0" || reg == "$2"
}

fn is_zero(reg: &str) -> bool {
    reg == "$zero" || reg == "$0"
}

fn is_sp(reg: &str) -> bool {
    reg == "$sp" || reg == "$29"
}

/// A number token's value.
fn number(text: &str) -> Option<i64> {
    let (neg, digits) = match text.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => digits.parse::<i64>().ok()?,
    };
    Some(if neg { -value } else { value })
}

/// What a procedure body does.
#[derive(Default)]
struct Body {
    calls: Vec<String>,
    syscalls: Vec<i64>,
    saves: Vec<String>,
}

/// Calls, syscall numbers (`li $v0, N` before `syscall`) and the registers
/// stored to `($sp)` of the statements on `lines`.
fn body(stmts: &[Stmt], lines: &Range<u32>) -> Body {
    let mut b = Body::default();
    let mut v0: Option<i64> = None;
    for st in stmts.iter().filter(|s| lines.contains(&s.line)) {
        let regs: Vec<&str> =
            st.ops.iter().filter(|(k, _)| *k == TokenKind::Register).map(|(_, t)| t.as_str()).collect();
        let num = st.ops.iter().find(|(k, _)| *k == TokenKind::Number).and_then(|(_, t)| number(t));
        if let Some(target) = st.call_target() {
            if !b.calls.iter().any(|c| c == target) {
                b.calls.push(target.to_string());
            }
            v0 = None;
            continue;
        }
        match st.mnemonic.as_str() {
            "li" if regs.first().is_some_and(|r| is_v0(r)) => v0 = num,
            "addi" | "addiu" | "ori" if regs.len() == 2 && is_v0(regs[0]) && is_zero(regs[1]) => v0 = num,
            "syscall" => {
                if let Some(n) = v0
                    && !b.syscalls.contains(&n)
                {
                    b.syscalls.push(n);
                }
            }
            "sw" if regs.len() == 2 && is_sp(regs[1]) => {
                if !b.saves.iter().any(|r| r == regs[0]) {
                    b.saves.push(regs[0].to_string());
                }
            }
            _ => {
                // Any other write to $v0 makes its value unknown.
                if regs.first().is_some_and(|r| is_v0(r)) && !st.mnemonic.starts_with('s') {
                    v0 = None;
                }
            }
        }
    }
    b
}

/// The detail of the entry row: `entry · calls fact · syscalls 4/5/1/10`.
fn entry_detail(b: &Body) -> String {
    let mut parts = vec!["entry".to_string()];
    if !b.calls.is_empty() {
        parts.push(format!("calls {}", b.calls.join(", ")));
    }
    if !b.syscalls.is_empty() {
        let numbers: Vec<String> = b.syscalls.iter().map(i64::to_string).collect();
        parts.push(format!("syscalls {}", numbers.join("/")));
    }
    parts.join(" · ")
}

/// The detail of a procedure row: `recursive · saves $ra, $a0`, `leaf`.
fn procedure_detail(name: &str, b: &Body) -> String {
    let mut parts = Vec::new();
    if b.calls.iter().any(|c| c == name) {
        parts.push("recursive".to_string());
    } else if b.calls.is_empty() {
        parts.push("leaf".to_string());
    }
    if !b.saves.is_empty() {
        parts.push(format!("saves {}", b.saves.join(", ")));
    }
    parts.join(" · ")
}

/// The detail of a data label: `.word ×13`, `.space 64`, `.asciiz`.
fn data_detail(desc: Option<&DataDesc>) -> String {
    match desc {
        None => String::new(),
        Some(DataDesc { directive, space: Some(arg), .. }) => format!("{directive} {arg}"),
        Some(DataDesc { directive, count, .. }) if *count > 1 => {
            format!("{directive} \u{d7}{}", group_thousands(*count as u64))
        }
        Some(d) => d.directive.clone(),
    }
}

/// The rows of one file, each with its section, in source order.
fn file_items(
    scan: &FileScan,
    file: u16,
    targets: &HashSet<String>,
    main_lines: u32,
    include_name: Option<&str>,
) -> Vec<(SectionKind, Item)> {
    let loc_text = |line: u32| line_text(SourceLoc::new(file, line), main_lines, include_name);
    let is_head = |l: &LabelDef| {
        l.first.is_none() && l.section.is_code() && ((file == 0 && l.name == "main") || targets.contains(&l.name))
    };
    let head_lines: Vec<u32> = scan.labels.iter().filter(|l| is_head(l)).map(|l| l.line).collect();
    let label_lines: Vec<u32> = scan.labels.iter().map(|l| l.line).collect();
    let mut rows: Vec<(u32, SectionKind, Item)> = Vec::new();
    for l in &scan.labels {
        let loc = SourceLoc::new(file, l.line);
        let mut item = Item {
            kind: ItemKind::Local,
            name: l.name.clone(),
            detail: String::new(),
            loc: Some(loc),
            column: l.column,
            line_text: loc_text(l.line),
            extent: l.line..l.line,
            children: Vec::new(),
        };
        if let Some(first) = l.first {
            item.kind = ItemKind::Duplicate;
            item.detail = format!("duplicate \u{2014} already defined on line {}", group_thousands(u64::from(first)));
        } else if !l.section.is_code() {
            let next = label_lines.iter().copied().find(|&n| n > l.line).unwrap_or(u32::MAX);
            item.kind = ItemKind::Data;
            item.detail = data_detail(l.data.as_ref());
            item.extent = l.line..next.min(scan.next_switch(l.line));
        } else if is_head(l) {
            let next = head_lines.iter().copied().find(|&n| n > l.line).unwrap_or(u32::MAX);
            let extent = l.line..next.min(scan.next_switch(l.line));
            let b = body(&scan.stmts, &extent);
            if file == 0 && l.name == "main" {
                item.kind = ItemKind::Entry;
                item.detail = entry_detail(&b);
            } else {
                item.kind = ItemKind::Procedure;
                item.detail = procedure_detail(&l.name, &b);
            }
            item.extent = extent;
        } else {
            item.detail = "local label".to_string();
        }
        rows.push((l.line, l.section, item));
    }
    for m in &scan.macros {
        let detail = if m.params.is_empty() { "macro".to_string() } else { format!("macro ({})", m.params.join(", ")) };
        let item = Item {
            kind: ItemKind::Macro,
            name: m.name.clone(),
            detail,
            loc: Some(SourceLoc::new(file, m.line)),
            column: m.column,
            line_text: loc_text(m.line),
            extent: m.line..m.line,
            children: Vec::new(),
        };
        rows.push((m.line, m.section, item));
    }
    rows.sort_by_key(|(line, ..)| *line);
    rows.into_iter().map(|(_, s, i)| (s, i)).collect()
}

/// A folded group's row.
fn folded(fold: Fold, children: Vec<Item>) -> Item {
    let n = group_thousands(children.len() as u64);
    let (name, detail) = match fold {
        Fold::Data => (format!("{n} more data labels"), String::new()),
        Fold::Procedures => (format!("{n} more procedures"), String::new()),
        Fold::Locals => {
            let first: Vec<&str> = children.iter().take(FOLD_KEEP).map(|i| i.name.as_str()).collect();
            (format!("{n} local labels ({}\u{2026})", first.join(", ")), "collapsed".to_string())
        }
    };
    Item {
        kind: ItemKind::Folded(fold),
        name,
        detail,
        loc: None,
        column: 0,
        line_text: String::new(),
        extent: 0..0,
        children,
    }
}

/// Fold a section's rows (module docs); returns whether anything folded.
fn fold(items: Vec<Item>) -> (Vec<Item>, bool) {
    let count = |f: fn(&ItemKind) -> bool| items.iter().filter(|i| f(&i.kind)).count();
    let fold_data = count(|k| *k == ItemKind::Data) > FOLD_DATA_ABOVE;
    let fold_procs = count(|k| matches!(k, ItemKind::Entry | ItemKind::Procedure)) > FOLD_PROCEDURES_ABOVE;
    let fold_locals = count(|k| *k == ItemKind::Local) > FOLD_LOCALS_ABOVE;
    if !(fold_data || fold_procs || fold_locals) {
        return (items, false);
    }
    let (mut kept, mut data, mut procs, mut locals) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    let (mut data_seen, mut procs_seen) = (0, 0);
    for item in items {
        match item.kind {
            ItemKind::Data if fold_data => {
                data_seen += 1;
                if data_seen <= FOLD_KEEP { kept.push(item) } else { data.push(item) }
            }
            ItemKind::Entry | ItemKind::Procedure if fold_procs => {
                procs_seen += 1;
                if procs_seen <= FOLD_KEEP { kept.push(item) } else { procs.push(item) }
            }
            ItemKind::Local if fold_locals => locals.push(item),
            _ => kept.push(item),
        }
    }
    for (fold_kind, children) in [(Fold::Data, data), (Fold::Procedures, procs), (Fold::Locals, locals)] {
        if !children.is_empty() {
            kept.push(folded(fold_kind, children));
        }
    }
    (kept, true)
}

/// The note of a document section.
fn section_note(kind: SectionKind, items: &[Item], data_bytes: Option<usize>) -> String {
    let all = || items.iter().flat_map(|i| std::iter::once(i).chain(i.children.iter()));
    let of = |f: fn(&ItemKind) -> bool| all().filter(|i| f(&i.kind)).count();
    match kind {
        SectionKind::Data | SectionKind::KData => {
            let n = of(|k| *k == ItemKind::Data);
            let mut note = plural(n, "label");
            if kind == SectionKind::Data
                && let Some(bytes) = data_bytes
            {
                note.push_str(" \u{b7} ");
                note.push_str(&bytes_text(bytes));
            }
            note
        }
        SectionKind::Text => {
            let procs = of(|k| matches!(k, ItemKind::Entry | ItemKind::Procedure));
            let locals = of(|k| *k == ItemKind::Local);
            if procs == 0 {
                return if locals == 0 { String::new() } else { plural(locals, "label") };
            }
            let mut note = plural(procs, "procedure");
            if items.iter().any(|i| i.kind == ItemKind::Folded(Fold::Locals)) {
                note.push_str(" \u{b7} ");
                note.push_str(&plural(locals, "local label"));
            }
            note
        }
        SectionKind::KText => "exception handler".to_string(),
        SectionKind::Include => {
            let macros = of(|k| *k == ItemKind::Macro);
            if macros > 0 {
                format!(".include \u{b7} {}", plural(macros, "macro"))
            } else {
                plural(of(|k| !matches!(k, ItemKind::Macro | ItemKind::Folded(_))), "label")
            }
        }
    }
}

/// Build the outline of `text` (WA §2.5). `names` are the names `text`
/// defines; `includes` are the texts of its included files; `data_bytes`
/// is the size of `.data` in the last build, when there is one.
pub fn build(text: &str, names: &DocNames, includes: &[IncludeText], data_bytes: Option<usize>) -> Outline {
    let main = scan(text, names);
    let scans: Vec<FileScan> = includes
        .iter()
        .map(|inc| {
            let mut inc_names = crate::lints::doc_names(&inc.text);
            for (k, v) in &names.labels {
                inc_names.labels.entry(k.clone()).or_insert(*v);
            }
            for (k, v) in &names.macros {
                inc_names.macros.entry(k.clone()).or_insert(*v);
            }
            scan(&inc.text, &inc_names)
        })
        .collect();
    let targets: HashSet<String> = std::iter::once(&main)
        .chain(&scans)
        .flat_map(|s| s.stmts.iter().filter_map(|st| st.call_target().map(str::to_string)))
        .collect();
    let mut outline = Outline { lines: main.lines, ..Outline::default() };
    let mut distinct: HashSet<&str> = HashSet::new();
    for s in std::iter::once(&main).chain(&scans) {
        distinct.extend(s.labels.iter().map(|l| l.name.as_str()));
    }
    outline.labels = distinct.len();
    let main_rows = file_items(&main, 0, &targets, main.lines, None);
    let has_includes = scans.iter().any(|s| !s.labels.is_empty() || !s.macros.is_empty());
    if main.order.is_empty() && main_rows.is_empty() && !has_includes {
        return outline;
    }
    for kind in &main.order {
        let items: Vec<Item> = main_rows.iter().filter(|(k, _)| k == kind).map(|(_, i)| i.clone()).collect();
        let (items, folded) = fold(items);
        outline.folded |= folded;
        let note = section_note(*kind, &items, data_bytes);
        outline.sections.push(Section { kind: *kind, file: 0, head: kind.directive().to_string(), note, items });
    }
    if !main.has_ktext && !scans.iter().any(|s| s.has_ktext) {
        outline.sections.push(Section {
            kind: SectionKind::KText,
            file: 0,
            head: SectionKind::KText.directive().to_string(),
            note: String::new(),
            items: vec![Item {
                kind: ItemKind::NoHandler,
                name: NO_HANDLER.to_string(),
                detail: NO_HANDLER_DETAIL.to_string(),
                loc: None,
                column: 0,
                line_text: "\u{2014}".to_string(),
                extent: 0..0,
                children: Vec::new(),
            }],
        });
    }
    for (inc, s) in includes.iter().zip(&scans) {
        let rows = file_items(s, inc.file, &targets, main.lines, Some(&inc.name));
        if rows.is_empty() {
            continue;
        }
        let (items, folded) = fold(rows.into_iter().map(|(_, i)| i).collect());
        outline.folded |= folded;
        let note = section_note(SectionKind::Include, &items, None);
        outline.sections.push(Section {
            kind: SectionKind::Include,
            file: inc.file,
            head: inc.name.clone(),
            note,
            items,
        });
    }
    outline
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::lints::doc_names;

    /// The fact.asm of the boards (WbWrite, DockWriteOutline).
    pub const FACT: &str = "\
# fact.asm: n! by recursion
.data
s_title: .asciiz \"Factorial\\n\"
results: .word 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
pi:      .float 3.14159
buffer:  .space 64
.text
.globl main
main:
    la   $a0, s_title
    li   $v0, 4
    syscall
ask:
    li   $v0, 5
    syscall
    move $a0, $v0
    jal  fact
    move $a0, $v0
    li   $v0, 1
    syscall
    li   $v0, 10
    syscall
fact:
    addi $sp, $sp, -8
    sw   $ra, 4($sp)
    sw   $a0, 0($sp)
    slti $t0, $a0, 2
    beq  $t0, $zero, recurse
    li   $v0, 1
    addi $sp, $sp, 8
    jr   $ra
recurse:
    addi $a0, $a0, -1
    jal  fact
    lw   $a0, 0($sp)
    lw   $ra, 4($sp)
    mul  $v0, $a0, $v0
    addi $sp, $sp, 8
    jr   $ra
";

    fn outline(text: &str) -> Outline {
        build(text, &doc_names(text), &[], None)
    }

    fn rows(s: &Section) -> Vec<(ItemKind, &str, &str, &str)> {
        s.items.iter().map(|i| (i.kind, i.name.as_str(), i.detail.as_str(), i.line_text.as_str())).collect()
    }

    #[test]
    fn sections_procedures_and_data_of_the_board_program() {
        let o = build(FACT, &doc_names(FACT), &[], Some(144));
        let heads: Vec<&str> = o.sections.iter().map(|s| s.head.as_str()).collect();
        assert_eq!(heads, [".data", ".text", ".ktext"]);
        assert_eq!(o.sections[0].note, "4 labels \u{b7} 144 bytes");
        assert_eq!(
            rows(&o.sections[0]),
            [
                (ItemKind::Data, "s_title", ".asciiz", "line 3"),
                (ItemKind::Data, "results", ".word \u{d7}13", "line 4"),
                (ItemKind::Data, "pi", ".float", "line 5"),
                (ItemKind::Data, "buffer", ".space 64", "line 6"),
            ]
        );
        assert_eq!(o.sections[1].note, "2 procedures");
        assert_eq!(
            rows(&o.sections[1]),
            [
                (ItemKind::Entry, "main", "entry \u{b7} calls fact \u{b7} syscalls 4/5/1/10", "line 9"),
                (ItemKind::Local, "ask", "local label", "line 13"),
                (ItemKind::Procedure, "fact", "recursive \u{b7} saves $ra, $a0", "line 23"),
                (ItemKind::Local, "recurse", "local label", "line 32"),
            ]
        );
        assert_eq!((o.labels, o.lines, o.folded), (8, 40, false));
        // Bodies: main runs to fact, fact to the end; the caret inside makes them hot.
        let main = &o.sections[1].items[0];
        let fact = &o.sections[1].items[2];
        assert_eq!((main.extent.clone(), fact.extent.clone()), (9..23, 23..41));
        assert!(fact.contains(0, 34) && !main.contains(0, 34) && !fact.contains(1, 34));
        assert_eq!(main.column, 0);
        // A data label covers its values up to the next label.
        assert_eq!(o.sections[0].items[1].extent, 4..5);
    }

    #[test]
    fn leaf_procedures_and_calls_from_the_entry() {
        let text = "main:\n  jal  helper\n  jal  helper\n  jal  other\n  li $v0, 10\n  syscall\n\
                    helper:\n  addi $v0, $a0, 1\n  jr $ra\nother:\n  sw $ra, 0($sp)\n  jal helper\n  jr $ra\n";
        let o = outline(text);
        assert_eq!(o.sections[0].head, ".text", "code before any directive is in .text");
        assert_eq!(
            rows(&o.sections[0]),
            [
                (ItemKind::Entry, "main", "entry \u{b7} calls helper, other \u{b7} syscalls 10", "line 1"),
                (ItemKind::Procedure, "helper", "leaf", "line 7"),
                (ItemKind::Procedure, "other", "saves $ra", "line 10"),
            ]
        );
    }

    #[test]
    fn duplicates_are_flagged_where_they_are() {
        let text = ".data\ntmp: .word 1\nx: .byte 2\ntmp: .space 8\n";
        let o = outline(text);
        assert_eq!(
            rows(&o.sections[0]),
            [
                (ItemKind::Data, "tmp", ".word", "line 2"),
                (ItemKind::Data, "x", ".byte", "line 3"),
                (ItemKind::Duplicate, "tmp", "duplicate \u{2014} already defined on line 2", "line 4"),
            ]
        );
        assert_eq!(o.labels, 2);
    }

    #[test]
    fn many_labels_fold() {
        // 25 local labels in .text fold into one row; 60 data labels after the first 3.
        let mut text = String::from(".data\n");
        for i in 0..60 {
            text += &format!("d{i}: .word {i}\n");
        }
        text += ".text\nmain:\n";
        for i in 0..25 {
            text += &format!("L{i}: nop\n");
        }
        let o = outline(&text);
        assert!(o.folded);
        let data = &o.sections[0];
        assert_eq!(data.items.len(), 4);
        assert_eq!(data.items[3].kind, ItemKind::Folded(Fold::Data));
        assert_eq!(data.items[3].name, "57 more data labels");
        assert_eq!(data.items[3].children.len(), 57);
        assert_eq!(data.note, "60 labels");
        let code = &o.sections[1];
        assert_eq!(code.items.len(), 2);
        assert_eq!(code.items[1].kind, ItemKind::Folded(Fold::Locals));
        assert_eq!(code.items[1].name, "25 local labels (L0, L1, L2\u{2026})");
        assert_eq!(code.items[1].detail, "collapsed");
        assert_eq!(code.note, "1 procedure \u{b7} 25 local labels");
        // 23 procedures fold after the first 3.
        let mut text = String::from("main:\n");
        for i in 0..22 {
            text += &format!("  jal p{i}\n");
        }
        for i in 0..22 {
            text += &format!("p{i}:\n  jr $ra\n");
        }
        let o = outline(&text);
        let code = &o.sections[0];
        assert_eq!(code.note, "23 procedures");
        let names: Vec<&str> = code.items.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["main", "p0", "p1", "20 more procedures"]);
        // Every row stays reachable through the groups.
        assert_eq!(o.all_items().filter(|i| i.kind == ItemKind::Procedure).count(), 22);
    }

    #[test]
    fn a_missing_ktext_says_there_is_no_handler() {
        let o = outline(FACT);
        let ktext = o.sections.last().unwrap();
        assert_eq!((ktext.kind, ktext.head.as_str()), (SectionKind::KText, ".ktext"));
        assert_eq!(rows(ktext), [(ItemKind::NoHandler, "no handler", "exceptions stop the program", "\u{2014}")]);
        let with_handler = format!("{FACT}.ktext 0x80000180\nhandler:\n  eret\n");
        let o = outline(&with_handler);
        let ktext = o.sections.last().unwrap();
        assert_eq!((ktext.head.as_str(), ktext.note.as_str()), (".ktext", "exception handler"));
        assert_eq!(rows(ktext), [(ItemKind::Local, "handler", "local label", "line 41")]);
        assert!(o.all_items().all(|i| i.kind != ItemKind::NoHandler));
    }

    #[test]
    fn macros_and_their_bodies() {
        let text = ".macro print_int (%n)\n  li $v0, 1\nloop: nop\n.end_macro\n.macro done\n  li $v0, 10\n  syscall\n\
                    .end_macro\n.text\nmain: print_int(5)\n  done\n";
        let o = outline(text);
        let all: Vec<(ItemKind, &str, &str)> =
            o.all_items().map(|i| (i.kind, i.name.as_str(), i.detail.as_str())).collect();
        assert_eq!(
            all[..3],
            [
                (ItemKind::Macro, "print_int", "macro (%n)"),
                (ItemKind::Macro, "done", "macro"),
                (ItemKind::Entry, "main", "entry"),
            ]
        );
        assert!(all.iter().all(|(_, name, _)| *name != "loop"), "labels inside a macro are its own");
    }

    #[test]
    fn included_files_are_their_own_branch() {
        let main = ".include \"macros.asm\"\n.text\nmain:\n  print_int($t0)\n  jal shared\n";
        let inc = IncludeText {
            file: 1,
            name: "macros.asm".to_string(),
            text: "# macros\n\n\n.macro print_int (%n)\n  move $a0, %n\n.end_macro\n.text\nshared:\n  jr $ra\n"
                .to_string(),
        };
        let o = build(main, &doc_names(main), &[inc], None);
        let branch = o.sections.iter().find(|s| s.kind == SectionKind::Include).expect("include branch");
        assert_eq!(
            (branch.head.as_str(), branch.note.as_str(), branch.file),
            ("macros.asm", ".include \u{b7} 1 macro", 1)
        );
        assert_eq!(
            rows(branch),
            [(ItemKind::Macro, "print_int", "macro (%n)", "m:4"), (ItemKind::Procedure, "shared", "leaf", "m:8")]
        );
        assert_eq!(branch.items[1].loc, Some(SourceLoc::new(1, 8)));
        // The include comes after the document's sections.
        assert_eq!(o.sections.last().unwrap().kind, SectionKind::Include);
    }

    #[test]
    fn empty_documents_have_no_outline() {
        assert!(outline("").is_empty());
        assert!(outline("# just a comment\n\n").is_empty());
        assert!(!outline(".data\n").is_empty());
    }

    #[test]
    fn line_texts_and_byte_counts() {
        assert_eq!(line_text(SourceLoc::new(0, 30), 54, None), "line 30");
        assert_eq!(line_text(SourceLoc::new(0, 1185), 1856, None), "1,185");
        assert_eq!(line_text(SourceLoc::new(1, 22), 1856, Some("macros.asm")), "m:22");
        assert_eq!(bytes_text(144), "144 bytes");
        assert_eq!(bytes_text(1), "1 byte");
        assert_eq!(bytes_text(18_842), "18.4 KB");
        let big = format!(".data\nx: .word 1\n{}", "\n".repeat(1200));
        assert_eq!(outline(&big).sections[0].items[0].line_text, "2");
    }

    #[test]
    fn data_values_are_counted_across_lines() {
        let text = ".data\na: .word 1, 2,\n   3\n   .word 4:5\nb: .byte 'a', ','\nc: .asciiz \"x, y\", \"z\"\n";
        let o = outline(text);
        let details: Vec<&str> = o.sections[0].items.iter().map(|i| i.detail.as_str()).collect();
        // `3` on a line of its own is not a directive: only the directive lines count.
        assert_eq!(details, [".word \u{d7}7", ".byte \u{d7}2", ".asciiz \u{d7}2"]);
    }
}
