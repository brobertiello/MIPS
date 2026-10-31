//! The Write dock's Reference tab (WA §4.1): a compact reference card for
//! what the editor caret is on, with a search box, category chips and a
//! results list.
//!
//! * **Card.** Every frame the dock reads [`editor::caret_target`] and shows
//!   the card of the instruction, pseudo-instruction, directive or register
//!   under the caret (`UNDER CURSOR · LINE n`). Clicking a result, a See also
//!   link or a suggestion pins that card instead (`REFERENCE`, with
//!   `← back to cursor`); so does F1 in the Write stage, which the shell
//!   routes here through `nav.reference` (D10).
//! * **Results.** `RESULTS FOR “q”` while searching, the chip's entries, or
//!   `MORE IN {CATEGORY}` under a card.
//! * **Empty.** No card and no query: a hint and the BROWSE list.
//! * **No results.** Did-you-mean chips (edit distance ≤ 2) and a note for
//!   mnemonics of other architectures.
//!
//! The full two-pane browser stays in the Reference window (Help ▸ Reference).

#[cfg(test)]
pub mod shots;
#[cfg(test)]
mod tests;

use super::index::{
    self, BrowseGroup, Filter, Page, RefIndex, RegKind, RegRef, Resolved, entry_kind, pseudo_forms, pseudo_groups,
    reg_ref, row_summary,
};
use super::isa_info::encoding_template;
use crate::build_report::LintKind;
use crate::document::Document;
use crate::panels::editor::{self, help::HelpTarget, help::syntax_template};
use crate::panels::{Action, PanelCtx, RefTarget, TabBadge};
use crate::run_loop::group_thousands;
use crate::theme::palette;
use crate::wb::bitfields::{BitFieldsStyle, FieldBox, FieldTone, bit_fields};
use crate::wb::chip::{ChipKind, chip};
use crate::wb::input::{Field, FieldState, text_field_h};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{self, TypeRole, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CursorIcon, FontId, Id, Key, Margin, Response, ScrollArea, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use mips_core::ExceptionCause;
use mips_core::assembler::{directive_names, pseudo_mnemonics};
use mips_core::docs;
use mips_core::isa::registers::parse_gpr;
use mips_core::isa::{ImmKind, Op, Syntax};
use std::sync::Arc;

/// The search box's placeholder (verbatim).
pub const SEARCH_HINT: &str = "Search instructions, syscalls, directives\u{2026}";
/// The empty state's two lines (verbatim).
pub const EMPTY_LINES: [&str; 2] =
    ["Put the cursor on an instruction, register or directive", "and its reference card appears here."];
/// The no-results text after the title (verbatim).
pub const NOT_MIPS: &str = "That instruction isn\u{2019}t part of MIPS32. Did you mean";
/// The no-results text when nothing is close (a phrase, or no near mnemonic).
pub const NOT_FOUND: &str = "Try a mnemonic, a syscall name or a directive.";
/// The no-results text when the query matches entries under another chip.
pub const OTHER_CHIP: &str = "It matches entries under other categories. Show them all:";
/// The link that resumes following the caret (verbatim).
pub const BACK: &str = "\u{2190} back to cursor";
/// The link that inserts the syntax at the caret (verbatim).
pub const INSERT: &str = "Insert template";
/// Most rows a list shows.
pub const LIST_MAX: usize = 60;

/// Mnemonics of other architectures that students often type, by architecture.
const FOREIGN: [(&str, &[&str]); 3] = [
    ("PowerPC", &["lwz", "stw", "stwu", "addis", "lis", "mr", "blr", "mflr", "mtlr", "cmpw"]),
    ("x86", &["mov", "jmp", "cmp", "push", "pop", "call", "ret", "inc", "dec", "lea", "int"]),
    ("ARM", &["ldr", "str", "b", "bl", "bx", "ldm", "stm", "mvn", "adds", "subs"]),
];

/// The Reference tab of the Write dock.
pub struct ReferenceDock {
    /// Built on first use (it only depends on static data).
    index: Option<RefIndex>,
    /// The search text.
    pub query: String,
    /// The selected category chip.
    pub filter: Filter,
    /// The BROWSE row whose entries are listed (with its chip selected).
    pub browse: Option<BrowseGroup>,
    /// A card shown instead of the caret's: a clicked result or F1.
    pub pinned: Option<Page>,
    /// Focus the search box on the next frame.
    focus_search: bool,
    /// The list shown last, by what it was computed from.
    list: Option<(ListKey, Arc<ListSpec>)>,
}

/// What a card shows and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub page: Page,
    /// The caret's 1-based line; `None` for a pinned card.
    pub line: Option<u32>,
}

/// The inputs of the list under the search box.
#[derive(Clone, Debug, PartialEq, Eq)]
struct ListKey {
    query: String,
    filter: Filter,
    browse: Option<BrowseGroup>,
    card: Option<Page>,
}

/// The list under the card: its eyebrow and entries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListSpec {
    /// The eyebrow, upper-cased; `tail` follows it as written.
    pub eyebrow: String,
    /// The quoted query after `RESULTS FOR`.
    pub tail: Option<String>,
    /// Entry indices into the index.
    pub entries: Vec<usize>,
}

/// What a click in the dock asks for.
#[derive(Clone, Debug, PartialEq)]
enum Ev {
    Pin(Page),
    Unpin,
    Insert(String),
    Search(String),
    Filter(Filter),
    Browse(BrowseGroup),
    Window(RefTarget),
}

impl Default for ReferenceDock {
    fn default() -> Self {
        Self::new()
    }
}

impl ReferenceDock {
    /// A dock tab following the caret, with no query.
    pub fn new() -> Self {
        Self {
            index: None,
            query: String::new(),
            filter: Filter::All,
            browse: None,
            pinned: None,
            focus_search: false,
            list: None,
        }
    }

    /// The index, built on first use.
    #[cfg(test)]
    pub fn index(&mut self) -> &RefIndex {
        self.index.get_or_insert_with(RefIndex::build)
    }

    /// Show `target` as a pinned card (F1, as if a result had been clicked).
    /// A free-text search fills the search box and pins the entry the text
    /// names, if any.
    pub fn open_target(&mut self, target: &RefTarget) {
        let index = self.index.get_or_insert_with(RefIndex::build);
        match index.resolve(target) {
            Resolved::Page(page) => self.pinned = Some(page),
            Resolved::Search(text) => {
                self.pinned = index.named_match(&text).map(|i| index.entries[i].page.clone());
                self.query = text;
                self.focus_search = true;
            }
        }
    }

    /// Resume following the caret.
    pub fn back_to_cursor(&mut self) {
        self.pinned = None;
    }

    /// The card to show: the pinned one, else the caret's.
    pub fn shown(&mut self, ctx: &egui::Context, doc: &Document) -> Option<Shown> {
        if let Some(page) = &self.pinned {
            return Some(Shown { page: page.clone(), line: None });
        }
        let (target, line) = editor::caret_target(ctx, doc)?;
        let index = self.index.get_or_insert_with(RefIndex::build);
        caret_page(index, &target).map(|page| Shown { page, line: Some(line) })
    }

    /// The list under the card for the current query, chip and card.
    pub fn list_spec(&mut self, card: Option<&Page>) -> Arc<ListSpec> {
        let key = ListKey {
            query: self.query.trim().to_string(),
            filter: self.filter,
            browse: self.browse,
            card: card.cloned(),
        };
        if let Some((k, spec)) = &self.list
            && *k == key
        {
            return Arc::clone(spec);
        }
        let index = self.index.get_or_insert_with(RefIndex::build);
        let spec = Arc::new(list_for(index, &key));
        self.list = Some((key, Arc::clone(&spec)));
        spec
    }

    /// Draw the tab; consumes `nav.reference` (F1 in the Write stage).
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        if let Some(target) = cx.nav.reference.take() {
            self.open_target(&target);
        }
        let shown = self.shown(ui.ctx(), cx.doc);
        let list = self.list_spec(shown.as_ref().map(|s| &s.page));
        let s = metrics(ui).s;
        let margin = Margin::symmetric((14.0 * s).round() as i8, (12.0 * s).round() as i8);
        let mut events = Vec::new();
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing = vec2(0.0, 12.0 * s);
            self.search_box(ui, &list, &mut events);
            chips(ui, self.filter, &mut events);
            let index = self.index.get_or_insert_with(RefIndex::build);
            ScrollArea::vertical().id_salt("reference-dock-body").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 12.0 * s);
                body(ui, index, (&self.query, self.filter), shown.as_ref(), &list, cx.doc, &mut events);
            });
        });
        for ev in events {
            self.apply(ev, cx);
        }
    }

    /// The search box; Enter pins the best match.
    fn search_box(&mut self, ui: &mut Ui, list: &ListSpec, events: &mut Vec<Ev>) {
        let state = if self.query.is_empty() { FieldState::Normal } else { FieldState::Focus };
        let field = Field {
            text: &mut self.query,
            id_salt: Id::new("reference-dock-search"),
            width: None,
            hint: SEARCH_HINT,
            state,
            role: TypeRole::Body13,
        };
        let response = text_field_h(ui, field, 30.0);
        if std::mem::take(&mut self.focus_search) {
            response.request_focus();
        }
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !self.query.trim().is_empty() {
            let index = self.index.get_or_insert_with(RefIndex::build);
            if let Some(&first) = list.entries.first() {
                events.push(Ev::Pin(index.entries[first].page.clone()));
            }
        }
    }

    fn apply(&mut self, ev: Ev, cx: &mut PanelCtx) {
        match ev {
            Ev::Pin(page) => self.pinned = Some(page),
            Ev::Unpin => self.back_to_cursor(),
            Ev::Insert(text) => cx.nav.editor_insert = Some(text),
            Ev::Search(q) => {
                self.query = q;
                self.focus_search = true;
            }
            Ev::Filter(f) => {
                self.filter = f;
                self.browse = None;
            }
            Ev::Browse(b) => {
                self.filter = b.filter();
                self.browse = Some(b);
            }
            Ev::Window(target) => cx.act(Action::OpenReferenceWindow(Some(target))),
        }
    }

    /// The tab's badge (title suffix and mark): none.
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs: none.
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

// ------------------------------------------------------------------ pure parts

/// The page of a caret target: instructions, pseudo-instructions,
/// directives and registers. Names the program defines (labels, macros,
/// `.eqv` constants and macro parameters) have no card.
pub fn caret_page(index: &RefIndex, target: &HelpTarget) -> Option<Page> {
    match target {
        HelpTarget::Label { .. } | HelpTarget::Macro { .. } | HelpTarget::Eqv { .. } | HelpTarget::MacroParam(_) => {
            None
        }
        _ => match index.resolve(&target.reference()?) {
            Resolved::Page(page) => Some(page),
            Resolved::Search(_) => None,
        },
    }
}

/// The eyebrow over a card: `UNDER CURSOR · LINE {n}` with the kind for
/// directives, registers, pseudo-instructions and syscalls, or `REFERENCE`
/// for a pinned card.
pub fn card_eyebrow(page: &Page, line: Option<u32>) -> String {
    let Some(line) = line else { return "REFERENCE".to_string() };
    let kind = match page {
        Page::Directive(_) => " \u{b7} DIRECTIVE",
        Page::Register(_) => " \u{b7} REGISTER",
        Page::Pseudo(_) => " \u{b7} PSEUDO",
        Page::Syscall(_) => " \u{b7} SYSCALL",
        Page::Topic(_) => " \u{b7} TOPIC",
        _ => "",
    };
    format!("UNDER CURSOR \u{b7} LINE {}{kind}", group_thousands(u64::from(line)))
}

/// The list for `key`: results for a query, a chip's or BROWSE row's
/// entries, or `MORE IN {CATEGORY}` under a card; nothing (the empty state)
/// otherwise.
fn list_for(index: &RefIndex, key: &ListKey) -> ListSpec {
    if !key.query.is_empty() {
        return ListSpec {
            eyebrow: "RESULTS FOR".to_string(),
            tail: Some(format!("\u{201c}{}\u{201d}", key.query)),
            entries: index.filtered(&key.query, key.filter, key.browse),
        };
    }
    if let Some(b) = key.browse {
        return ListSpec {
            eyebrow: b.label().to_uppercase(),
            tail: None,
            entries: index.filtered("", key.filter, Some(b)),
        };
    }
    if key.filter != Filter::All {
        return ListSpec {
            eyebrow: key.filter.label().to_uppercase(),
            tail: None,
            entries: index.filtered("", key.filter, None),
        };
    }
    match &key.card {
        Some(page) => more_in(index, page)
            .map(|(label, entries)| ListSpec {
                eyebrow: format!("MORE IN {}", label.to_uppercase()),
                tail: None,
                entries,
            })
            .unwrap_or_default(),
        None => ListSpec::default(),
    }
}

/// The category of a card's page and its other entries.
pub fn more_in(index: &RefIndex, page: &Page) -> Option<(String, Vec<usize>)> {
    let others = |same: &dyn Fn(&Page) -> bool| -> Vec<usize> {
        index.entries.iter().enumerate().filter(|(_, e)| e.page != *page && same(&e.page)).map(|(i, _)| i).collect()
    };
    let (label, entries) = match page {
        Page::Instruction(op) => {
            let cat = op.category();
            (cat.label().to_string(), others(&|p| matches!(p, Page::Instruction(o) if o.category() == cat)))
        }
        Page::Pseudo(_) => ("pseudo-instructions".to_string(), others(&|p| matches!(p, Page::Pseudo(_)))),
        Page::Directive(_) => ("directives".to_string(), others(&|p| matches!(p, Page::Directive(_)))),
        Page::Syscall(_) => ("syscalls".to_string(), others(&|p| matches!(p, Page::Syscall(_)))),
        Page::Register(i) => {
            let kind = index.registers.get(*i)?.kind;
            let same =
                |p: &Page| matches!(p, Page::Register(j) if index.registers.get(*j).is_some_and(|r| r.kind == kind));
            (format!("{} registers", kind.title()), others(&same))
        }
        Page::Topic(_) => ("topics".to_string(), others(&|p| matches!(p, Page::Topic(_)))),
        Page::Exception(_) => ("exceptions".to_string(), others(&|p| matches!(p, Page::Exception(_)))),
        Page::Home => return None,
    };
    Some((label, entries))
}

/// The Levenshtein distance between two strings (by chars).
pub fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cur = row[j + 1];
            row[j + 1] = if ca == cb { prev } else { 1 + prev.min(cur).min(row[j]) };
            prev = cur;
        }
    }
    row[b.len()]
}

/// Every name a suggestion may be: instruction and pseudo-instruction
/// mnemonics and directives, in table order.
fn known_names() -> impl Iterator<Item = &'static str> {
    Op::all().map(Op::mnemonic).chain(pseudo_mnemonics().iter().copied()).chain(directive_names().iter().copied())
}

/// Whether `query` has results with every chip although none under `filter`
/// (the no-results box then offers All instead of did-you-mean).
pub fn matches_elsewhere(index: &RefIndex, query: &str, filter: Filter) -> bool {
    filter != Filter::All && !query.trim().is_empty() && !index.filtered(query.trim(), Filter::All, None).is_empty()
}

/// Up to 3 mnemonics or directives within edit distance 2 of `query`:
/// nearest first, then the longest shared start, then table order.
pub fn suggestions(query: &str) -> Vec<String> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() || q.contains(char::is_whitespace) {
        return Vec::new();
    }
    let shared = |n: &str| q.chars().zip(n.chars()).take_while(|(a, b)| a == b).count();
    let mut found: Vec<(usize, usize, usize, &str)> = known_names()
        .enumerate()
        .filter_map(|(order, name)| {
            let d = edit_distance(&q, name);
            (d > 0 && d <= 2).then(|| (d, usize::MAX - shared(name), order, name))
        })
        .collect();
    found.sort_unstable();
    let mut out: Vec<String> = Vec::new();
    for (.., name) in found {
        if !out.iter().any(|o| o == name) {
            out.push(name.to_string());
        }
        if out.len() == 3 {
            break;
        }
    }
    out
}

/// `{q} is PowerPC — a common mix-up from other courses.` (or x86, ARM) for
/// a mnemonic of another architecture that MIPS does not have.
pub fn foreign_note(query: &str) -> Option<String> {
    let q = query.trim().to_ascii_lowercase();
    if known_names().any(|n| n.eq_ignore_ascii_case(&q)) {
        return None;
    }
    let (arch, _) = FOREIGN.iter().find(|(_, words)| words.contains(&q.as_str()))?;
    Some(format!("{q} is {arch} \u{2014} a common mix-up from other courses."))
}

/// Up to 4 instructions of the same category as `op`, nearest in table order.
pub fn see_also(op: Op) -> Vec<Op> {
    let same: Vec<Op> = Op::all().filter(|o| o.category() == op.category()).collect();
    let Some(at) = same.iter().position(|&o| o == op) else { return Vec::new() };
    let mut near: Vec<(usize, usize)> = (0..same.len()).filter(|&i| i != at).map(|i| (i.abs_diff(at), i)).collect();
    near.sort_unstable();
    let mut picked: Vec<usize> = near.into_iter().take(4).map(|(_, i)| i).collect();
    picked.sort_unstable();
    picked.into_iter().map(|i| same[i]).collect()
}

/// Up to 4 pseudo-instructions near `mnemonic` in the docs' order.
pub fn see_also_pseudo(mnemonic: &str) -> Vec<String> {
    let all: Vec<String> = pseudo_groups().into_iter().map(|(m, _)| m).collect();
    let Some(at) = all.iter().position(|m| m == mnemonic) else { return Vec::new() };
    let mut near: Vec<(usize, usize)> = (0..all.len()).filter(|&i| i != at).map(|i| (i.abs_diff(at), i)).collect();
    near.sort_unstable();
    let mut picked: Vec<usize> = near.into_iter().take(4).map(|(_, i)| i).collect();
    picked.sort_unstable();
    picked.into_iter().map(|i| all[i].clone()).collect()
}

/// The first line of a docs example that uses `mnemonic`, as code (spaces
/// collapsed, label dropped) and its comment: `lw $t0, 4($sp)` and
/// `$t0 = the word 4 bytes above $sp`.
pub fn example_parts(example: &str, mnemonic: &str) -> Option<(String, String)> {
    let lines: Vec<&str> = example.lines().filter(|l| !l.trim().is_empty()).collect();
    let line = lines
        .iter()
        .find(|l| split_example(l).0.first().is_some_and(|w| w.eq_ignore_ascii_case(mnemonic)))
        .or_else(|| lines.first())?;
    let (words, comment) = split_example(line);
    let code = match words.split_first() {
        Some((mn, rest)) if !rest.is_empty() => format!("{mn} {}", rest.join(" ")),
        Some((mn, _)) => (*mn).to_string(),
        None => return None,
    };
    Some((code, comment))
}

/// The words of an example line's code (label dropped) and its comment.
fn split_example(line: &str) -> (Vec<&str>, String) {
    let (code, comment) = line.split_once('#').unwrap_or((line, ""));
    let code = match code.split_once(':') {
        Some((label, rest)) if !label.trim().is_empty() && !label.trim().contains(char::is_whitespace) => rest,
        _ => code,
    };
    (code.split_whitespace().collect(), comment.trim().to_string())
}

/// The first sentence of a paragraph.
pub fn first_sentence(text: &str) -> &str {
    let text = text.trim();
    text.find(". ").map_or(text, |i| &text[..=i])
}

/// The opcode (and, when the opcode is shared, the function code) of `op`,
/// e.g. `opcode 0x23` or `opcode 0x00 · funct 0x20`.
pub fn opcode_text(op: Op) -> Option<String> {
    let fields = encoding_template(op);
    let value = |name: &str| {
        fields
            .iter()
            .find(|f| f.name == name)
            .and_then(|f| f.fixed.as_deref())
            .and_then(|b| u32::from_str_radix(b, 2).ok())
    };
    let opcode = value("op")?;
    Some(match value("funct").filter(|_| matches!(opcode, 0x00 | 0x1c | 0x1f)) {
        Some(funct) => format!("opcode 0x{opcode:02x} \u{b7} funct 0x{funct:02x}"),
        None => format!("opcode 0x{opcode:02x}"),
    })
}

/// The meta text after an instruction's mnemonic: summary · format · opcode.
pub fn instruction_meta(op: Op) -> String {
    let summary = index::instr_doc(op).map_or("Real MIPS instruction", |d| d.summary);
    let mut parts = vec![summary.to_string(), op.info().format.label().to_string()];
    parts.extend(opcode_text(op));
    parts.join(" \u{b7} ")
}

/// The encoding strip of `op`: (bits or name, width, fixed).
pub fn strip_fields(op: Op) -> Vec<(String, u8, bool)> {
    let syntax = op.syntax();
    encoding_template(op)
        .into_iter()
        .map(|f| match &f.fixed {
            Some(bits) => (bits.clone(), f.width(), true),
            None => {
                let name = match f.name {
                    "imm" if matches!(syntax, Syntax::RtMem | Syntax::RsRtLabel | Syntax::RsLabel) => {
                        "offset (signed 16)".to_string()
                    }
                    "offset" => "offset (signed 16)".to_string(),
                    "imm" if op.info().imm == ImmKind::Unsigned => "imm (unsigned 16)".to_string(),
                    "imm" => "imm (signed 16)".to_string(),
                    "target" => "target (26 bits)".to_string(),
                    other => other.to_string(),
                };
                (name, f.width(), false)
            }
        })
        .collect()
}

/// The 1-based main-file line of the first write to GPR `n` that the
/// KernelRegister lint flagged.
pub fn kernel_write_line(doc: &Document, n: usize) -> Option<u32> {
    doc.problems()
        .problems
        .iter()
        .filter(|p| p.lint == Some(LintKind::KernelRegister) && p.loc.file == 0)
        .find(|p| p.text.split_whitespace().next().and_then(parse_gpr) == Some(n))
        .map(|p| p.loc.line)
}

/// The warn line of the register card (verbatim pattern).
pub fn kernel_write_text(reg: &str, line: u32) -> String {
    format!(
        "Your code writes {reg} on line {} \u{2014} the handler may overwrite it at any time.",
        group_thousands(u64::from(line))
    )
}

// ------------------------------------------------------------------ drawing

/// The chips row.
fn chips(ui: &mut Ui, current: Filter, events: &mut Vec<Ev>) {
    let s = metrics(ui).s;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0 * s, 4.0 * s);
        for f in Filter::ALL {
            let kind = if f == current { ChipKind::Selected } else { ChipKind::Outline };
            if chip(ui, f.label(), kind).clicked() && f != current {
                events.push(Ev::Filter(f));
            }
        }
    });
}

/// Everything below the chips.
fn body(
    ui: &mut Ui,
    index: &RefIndex,
    (query, filter): (&str, Filter),
    shown: Option<&Shown>,
    list: &ListSpec,
    doc: &Document,
    events: &mut Vec<Ev>,
) {
    let searching = !query.trim().is_empty();
    if searching && list.entries.is_empty() {
        no_results(ui, query.trim(), matches_elsewhere(index, query, filter), events);
    }
    if let Some(shown) = shown {
        card_eyebrow_row(ui, shown, events);
        card(ui, index, &shown.page, doc, events);
    }
    if list.eyebrow.is_empty() {
        if shown.is_none() {
            empty_state(ui, index, events);
        }
        return;
    }
    if list.entries.is_empty() {
        return;
    }
    let p = palette(ui);
    let s = metrics(ui).s;
    ui.add_space(4.0 * s);
    eyebrow(ui, &list.eyebrow, list.tail.as_deref(), p.muted);
    if searching && let Some(note) = foreign_note(query) {
        para(ui, &[(&note, fmt(ui, TypeRole::Ui, p.muted))]);
    }
    let width = ui.available_width();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for &i in list.entries.iter().take(LIST_MAX) {
            let entry = &index.entries[i];
            if result_row(ui, entry, width).clicked() {
                events.push(Ev::Pin(entry.page.clone()));
            }
        }
    });
    if list.entries.len() > LIST_MAX {
        let more = format!(
            "\u{2026} and {} more \u{2014} type to narrow the list",
            group_thousands((list.entries.len() - LIST_MAX) as u64)
        );
        para(ui, &[(&more, fmt(ui, TypeRole::Ui, p.muted))]);
    }
}

/// The eyebrow over the card, with `← back to cursor` for a pinned card.
fn card_eyebrow_row(ui: &mut Ui, shown: &Shown, events: &mut Vec<Ev>) {
    let p = palette(ui);
    let text = card_eyebrow(&shown.page, shown.line);
    ui.horizontal(|ui| {
        eyebrow(ui, &text, None, p.label);
        if shown.line.is_none() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if link(ui, BACK, TypeRole::Ui).clicked() {
                    events.push(Ev::Unpin);
                }
            });
        }
    });
}

/// The card of `page`.
fn card(ui: &mut Ui, index: &RefIndex, page: &Page, doc: &Document, events: &mut Vec<Ev>) {
    match page {
        Page::Register(i) => {
            if let Some(reg) = index.registers.get(*i) {
                register_card(ui, reg, doc);
            }
            return;
        }
        Page::Home => return,
        _ => {}
    }
    let p = palette(ui);
    let s = metrics(ui).s;
    let margin = Margin::symmetric((14.0 * s).round() as i8, (12.0 * s).round() as i8);
    egui::Frame::new().stroke(Stroke::new(2.0, p.ink)).inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(0.0, 8.0 * s);
        match page {
            Page::Instruction(op) => instruction_card(ui, *op, events),
            Page::Pseudo(m) => pseudo_card(ui, m, events),
            Page::Directive(d) => directive_card(ui, d),
            Page::Syscall(n) => syscall_card(ui, *n, events),
            Page::Topic(i) => topic_card(ui, *i, events),
            Page::Exception(code) => exception_card(ui, *code),
            Page::Register(_) | Page::Home => {}
        }
    });
}

fn instruction_card(ui: &mut Ui, op: Op, events: &mut Vec<Ev>) {
    let p = palette(ui);
    let doc = index::instr_doc(op);
    header(ui, op.mnemonic(), &instruction_meta(op));
    syntax_box(ui, &syntax_template(op));
    if let Some(d) = doc.filter(|d| !d.description.is_empty()) {
        para(ui, &[(d.description, fmt(ui, TypeRole::Body13, p.ink))]);
    }
    let fields = strip_fields(op);
    if !fields.is_empty() {
        let boxes: Vec<FieldBox> = fields
            .iter()
            .map(|(text, width, fixed)| FieldBox {
                bits: "",
                name: "",
                value: text,
                width_bits: *width,
                tone: if *fixed { FieldTone::Op } else { FieldTone::Plain },
                tooltip: None,
            })
            .collect();
        bit_fields(ui, &boxes, BitFieldsStyle { show_bits: false, show_ranges: false, compact: true });
    }
    if let Some((code, comment)) = doc.and_then(|d| example_parts(d.example, op.mnemonic())) {
        example(ui, &code, &comment);
    }
    if let Some(notes) = doc.map(|d| d.notes).filter(|n| !n.trim().is_empty()) {
        watch_out(ui, first_sentence(notes));
    }
    let also: Vec<(String, Ev)> =
        see_also(op).into_iter().map(|o| (o.mnemonic().to_string(), Ev::Pin(Page::Instruction(o)))).collect();
    see_also_line(ui, &also, Some(syntax_template(op)), events);
}

fn pseudo_card(ui: &mut Ui, mnemonic: &str, events: &mut Vec<Ev>) {
    let p = palette(ui);
    let forms = pseudo_forms(mnemonic);
    let summary = forms.first().map(|f| f.summary).filter(|s| !s.is_empty()).unwrap_or("Pseudo-instruction");
    header(ui, mnemonic, &format!("{summary} \u{b7} pseudo-instruction"));
    let syntax: Vec<&str> = forms.iter().take(3).map(|f| f.syntax).collect();
    if !syntax.is_empty() {
        syntax_box(ui, &syntax.join("\n"));
    }
    para(
        ui,
        &[(
            "The assembler replaces it with real instructions (using $at as a scratch register).",
            fmt(ui, TypeRole::Body13, p.ink),
        )],
    );
    if let Some(form) = forms.first() {
        let expansion: Vec<&str> = form.expansion.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if !expansion.is_empty() {
            let code = expansion.join("; ");
            let bold = sized(ui, false, Weight::SemiBold, 12.5);
            para(
                ui,
                &[
                    ("Expands to", with_font(fmt(ui, TypeRole::Body, p.body), bold)),
                    (" ", fmt(ui, TypeRole::Body, p.body)),
                    (&code, fmt(ui, TypeRole::Mono, p.body)),
                ],
            );
        }
        if let Some((code, comment)) = example_parts(form.example, mnemonic) {
            example(ui, &code, &comment);
        }
    }
    let also: Vec<(String, Ev)> =
        see_also_pseudo(mnemonic).into_iter().map(|m| (m.clone(), Ev::Pin(Page::Pseudo(m)))).collect();
    see_also_line(ui, &also, forms.first().map(|f| f.syntax.trim().to_string()), events);
}

fn directive_card(ui: &mut Ui, name: &str) {
    let p = palette(ui);
    let doc = docs::directive_doc(name);
    header(ui, name, "Directive \u{b7} no machine code");
    if let Some(doc) = doc {
        if !doc.syntax.is_empty() {
            syntax_box(ui, doc.syntax);
        }
        let text = if doc.description.is_empty() { doc.summary } else { doc.description };
        para(ui, &[(text, fmt(ui, TypeRole::Body13, p.ink))]);
    }
}

fn syscall_card(ui: &mut Ui, number: u32, events: &mut Vec<Ev>) {
    let p = palette(ui);
    let Some(doc) = docs::syscall_doc(number) else {
        header(ui, &format!("syscall {number}"), "not a service of this simulator");
        return;
    };
    header(ui, doc.name, &format!("syscall {number} \u{b7} {}", doc.summary));
    let template = format!("li $v0, {number}\nsyscall");
    syntax_box(ui, &template);
    let bold = sized(ui, false, Weight::SemiBold, 12.5);
    for (title, text) in [("Arguments", doc.arguments), ("Results", doc.results)] {
        if !text.trim().is_empty() {
            para(
                ui,
                &[
                    (title, with_font(fmt(ui, TypeRole::Body, p.body), bold.clone())),
                    (" ", fmt(ui, TypeRole::Body, p.body)),
                    (text, fmt(ui, TypeRole::Body, p.body)),
                ],
            );
        }
    }
    if !doc.notes.trim().is_empty() {
        watch_out(ui, first_sentence(doc.notes));
    }
    see_also_line(ui, &[], Some(template), events);
}

fn topic_card(ui: &mut Ui, i: usize, events: &mut Vec<Ev>) {
    let p = palette(ui);
    let Some(topic) = docs::topics().get(i) else { return };
    let title = text::layout_glyphs(
        ui.ctx(),
        &[(topic.title, fmt(ui, TypeRole::ReportTitle, p.ink)), ("   Topic", fmt(ui, TypeRole::Body13, p.muted))],
        TextWrapping::wrap_at_width(ui.available_width()),
    );
    paint(ui, &title, p.ink);
    if let Some(first) = topic_intro(topic.body) {
        para(ui, &[(&first, fmt(ui, TypeRole::Body13, p.ink))]);
    }
    if link(ui, "Open in the Reference window", TypeRole::Ui).clicked() {
        events.push(Ev::Window(RefTarget::Topic(topic.id.to_string())));
    }
}

/// The first prose paragraph of a topic's markdown, without markup.
pub fn topic_intro(body: &str) -> Option<String> {
    body.split("\n\n")
        .map(str::trim)
        .find(|para| !para.is_empty() && !para.starts_with('#') && !para.starts_with("```") && !para.starts_with("- "))
        .map(|para| para.split_whitespace().collect::<Vec<_>>().join(" ").replace("**", "").replace('`', ""))
}

fn exception_card(ui: &mut Ui, code: u32) {
    let p = palette(ui);
    let Some(cause) = ExceptionCause::from_code(code) else { return };
    header(ui, cause.mnemonic(), &format!("Exception \u{b7} cause {code}"));
    para(ui, &[(cause.description(), fmt(ui, TypeRole::Body13, p.ink))]);
    if let Some(doc) = index::exception_doc(cause) {
        for text in [doc.description, doc.advice] {
            if !text.trim().is_empty() {
                para(ui, &[(text, fmt(ui, TypeRole::Body, p.body))]);
            }
        }
    }
}

/// The register card: 1 px border, the name and number, the usage and the
/// KernelRegister warning.
fn register_card(ui: &mut Ui, reg: &index::RegEntry, doc: &Document) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let margin = Margin::symmetric((14.0 * s).round() as i8, (10.0 * s).round() as i8);
    let gpr = match reg_ref(reg) {
        RegRef::Gpr(n) => Some(n),
        _ => None,
    };
    let what = match reg.kind {
        RegKind::Gpr if gpr.is_some() => format!("register {}", reg.number),
        RegKind::Gpr => "special register".to_string(),
        RegKind::Fpr => format!("FPU register {}", reg.number),
        RegKind::Cp0 => format!("CP0 register {}", reg.number),
    };
    let verdict = match (gpr, reg.preserved) {
        (Some(26 | 27), _) => Some("reserved for the exception handler"),
        (_, Some(true)) => Some("preserved across calls"),
        (_, Some(false)) => Some("not preserved across calls"),
        _ => None,
    };
    let meta = match verdict {
        Some(v) => format!(" {what} \u{b7} {v}"),
        None => format!(" {what}"),
    };
    egui::Frame::new().stroke(Stroke::new(1.0, p.border)).inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(0.0, 4.0 * s);
        let name_font = sized(ui, true, Weight::SemiBold, 13.0);
        para(
            ui,
            &[
                (&reg.name, with_font(fmt(ui, TypeRole::Body13, p.ink), name_font)),
                (&meta, fmt(ui, TypeRole::Body13, p.muted)),
            ],
        );
        if !reg.usage.is_empty() {
            para(ui, &[(reg.usage, fmt(ui, TypeRole::Body13, p.body))]);
        }
        if let Some(n) = gpr.filter(|n| matches!(n, 26 | 27))
            && let Some(line) = kernel_write_line(doc, n)
        {
            para(ui, &[(&kernel_write_text(&reg.name, line), fmt(ui, TypeRole::Body13, p.warn))]);
        }
    });
}

/// The card's header row: the MnemonicXL name, then the Body13 meta in
/// `muted` 10 px to its right on the same baseline (below it when the dock is
/// too narrow).
fn header(ui: &mut Ui, name: &str, meta: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let gap = 10.0 * s;
    let name_g =
        text::layout_glyphs(ui.ctx(), &[(name, fmt(ui, TypeRole::MnemonicXL, p.ink))], TextWrapping::no_max_width());
    let meta_w = width - name_g.size().x - gap;
    if meta_w < 120.0 * s {
        paint(ui, &name_g, p.ink);
        para(ui, &[(meta, fmt(ui, TypeRole::Body13, p.muted))]);
        return;
    }
    let meta_g = text::layout_glyphs(
        ui.ctx(),
        &[(meta, fmt(ui, TypeRole::Body13, p.muted))],
        TextWrapping::wrap_at_width(meta_w),
    );
    let baseline = |g: &GlyphText| {
        g.galley.rows.first().map_or(g.size().y, |r| r.pos.y + r.glyphs.first().map_or(r.height(), |gl| gl.pos.y))
    };
    let (nb, mb) = (baseline(&name_g), baseline(&meta_g));
    let (name_top, meta_top) = ((mb - nb).max(0.0), (nb - mb).max(0.0));
    let h = (name_top + name_g.size().y).max(meta_top + meta_g.size().y);
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    name_g.paint(ui.painter(), pos2(rect.left(), rect.top() + name_top), p.ink);
    meta_g.paint(ui.painter(), pos2(rect.left() + name_g.size().x + gap, rect.top() + meta_top), p.muted);
}

/// The syntax box: Mono 13 on `raised`, padding 6 × 8, full width.
fn syntax_box(ui: &mut Ui, code: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = vec2(8.0, 6.0) * s;
    let width = ui.available_width();
    let laid = text::layout_glyphs(
        ui.ctx(),
        &[(code, fmt(ui, TypeRole::Input, p.ink))],
        TextWrapping::wrap_at_width((width - 2.0 * pad.x).max(20.0)),
    );
    let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * pad.y), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p.raised);
    laid.paint(ui.painter(), rect.min + pad, p.ink);
}

/// `Example` (bold) + the code + ` — {comment}`.
fn example(ui: &mut Ui, code: &str, comment: &str) {
    let p = palette(ui);
    let bold = sized(ui, false, Weight::SemiBold, 12.5);
    let tail = if comment.is_empty() { String::new() } else { format!(" \u{2014} {comment}") };
    para(
        ui,
        &[
            ("Example", with_font(fmt(ui, TypeRole::Body, p.body), bold)),
            (" ", fmt(ui, TypeRole::Body, p.body)),
            (code, fmt(ui, TypeRole::Mono, p.body)),
            (&tail, fmt(ui, TypeRole::Body, p.body)),
        ],
    );
}

/// `Watch out` (bold) + the note, in `warn`.
fn watch_out(ui: &mut Ui, note: &str) {
    let p = palette(ui);
    let bold = sized(ui, false, Weight::SemiBold, 12.5);
    para(
        ui,
        &[
            ("Watch out", with_font(fmt(ui, TypeRole::Body, p.warn), bold)),
            (" ", fmt(ui, TypeRole::Body, p.warn)),
            (note, fmt(ui, TypeRole::Body, p.warn)),
        ],
    );
}

/// `See also: a · b · c · Insert template` in 12 px accent links.
fn see_also_line(ui: &mut Ui, also: &[(String, Ev)], template: Option<String>, events: &mut Vec<Ev>) {
    if also.is_empty() && template.is_none() {
        return;
    }
    let p = palette(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        if !also.is_empty() {
            plain(ui, "See also: ", p.accent);
        }
        for (i, (name, ev)) in also.iter().enumerate() {
            if i > 0 {
                plain(ui, " \u{b7} ", p.accent);
            }
            if link(ui, name, TypeRole::Ui).clicked() {
                events.push(ev.clone());
            }
        }
        if let Some(t) = template {
            if !also.is_empty() {
                plain(ui, " \u{b7} ", p.accent);
            }
            if link(ui, INSERT, TypeRole::Ui)
                .on_hover_text(format!("Insert \u{201c}{t}\u{201d} at the caret"))
                .clicked()
            {
                events.push(Ev::Insert(t));
            }
        }
    });
}

/// The no-results box: title, text, did-you-mean chips and the foreign note.
/// With `elsewhere` (the query matches under another chip) it offers the All
/// chip instead.
fn no_results(ui: &mut Ui, query: &str, elsewhere: bool, events: &mut Vec<Ev>) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let margin = Margin::symmetric((14.0 * s).round() as i8, (12.0 * s).round() as i8);
    let suggestions = if elsewhere { Vec::new() } else { suggestions(query) };
    egui::Frame::new().stroke(Stroke::new(1.0, p.border)).inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(0.0, 6.0 * s);
        let bold = sized(ui, false, Weight::SemiBold, 13.0);
        let title = format!("No results for \u{201c}{query}\u{201d}");
        para(ui, &[(&title, with_font(fmt(ui, TypeRole::Body13, p.ink), bold))]);
        let text = if elsewhere {
            OTHER_CHIP
        } else if suggestions.is_empty() {
            NOT_FOUND
        } else {
            NOT_MIPS
        };
        para(ui, &[(text, fmt(ui, TypeRole::Body13, p.body))]);
        if elsewhere && chip(ui, Filter::All.label(), ChipKind::Outline).clicked() {
            events.push(Ev::Filter(Filter::All));
        }
        if !suggestions.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0 * s, 6.0 * s);
                for name in &suggestions {
                    if suggestion_chip(ui, name).clicked() {
                        events.push(Ev::Search(name.clone()));
                    }
                }
            });
        }
        if let Some(note) = foreign_note(query) {
            para(ui, &[(&note, fmt(ui, TypeRole::Ui, p.muted))]);
        }
    });
}

/// A did-you-mean chip: Mono 12.5, 1 px accent border, accent text, padding 1 × 8.
fn suggestion_chip(ui: &mut Ui, name: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let laid =
        text::layout_glyphs(ui.ctx(), &[(name, fmt(ui, TypeRole::Mono, p.accent))], TextWrapping::no_max_width());
    let pad = vec2(8.0, 1.0) * s;
    let (rect, response) = ui.allocate_exact_size(laid.size() + 2.0 * pad + vec2(2.0, 2.0), Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() { p.raised } else { p.panel };
        ui.painter().rect(rect, 0.0, fill, Stroke::new(1.0, p.accent), StrokeKind::Inside);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, p.accent);
        wb::focus::ring(ui, &response);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// The empty state: the dashed hint and the BROWSE list.
fn empty_state(ui: &mut Ui, index: &RefIndex, events: &mut Vec<Ev>) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let pad = 16.0 * s;
    let lines: Vec<GlyphText> = EMPTY_LINES
        .iter()
        .map(|l| {
            let mut format = fmt(ui, TypeRole::Body13, p.body);
            format.line_height = Some(20.0 * text::scale(ui.style(), false));
            text::layout_glyphs(ui.ctx(), &[(l, format)], TextWrapping::wrap_at_width((width - 2.0 * pad).max(20.0)))
        })
        .collect();
    let h: f32 = lines.iter().map(|l| l.size().y).sum::<f32>() + 2.0 * pad;
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    wb::table::dashed_rect(ui.painter(), rect.shrink(0.5), Stroke::new(1.0, p.border));
    let mut y = rect.top() + pad;
    for l in &lines {
        l.paint(ui.painter(), pos2(rect.center().x - l.size().x / 2.0, y), p.body);
        y += l.size().y;
    }
    eyebrow(ui, "BROWSE", None, p.muted);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for group in BrowseGroup::ALL {
            if browse_row(ui, group, index.browse_count(group), width).clicked() {
                events.push(Ev::Browse(group));
            }
        }
    });
}

/// A result row: op (Mono bold) | description | kind (11, muted, right), 6 px
/// padding, dashed top rule.
fn result_row(ui: &mut Ui, entry: &index::Entry, width: f32) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let op_w = wb::metrics::text_w(ui, 70.0, false);
    let kind_w = wb::metrics::text_w(ui, 60.0, false);
    let pad = 6.0 * s;
    let h = text::row_height(ui, TypeRole::Body).max(text::row_height(ui, TypeRole::Mono)) + 2.0 * pad;
    let (rect, response) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(rect, 0.0, p.raised);
        }
        wb::table::dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.dashed);
        let name_font = sized(ui, entry.code_title, Weight::SemiBold, 12.5);
        let title = entry.title.trim();
        let name =
            one_line(ui, title, TextFormat { font_id: name_font, color: p.ink, ..Default::default() }, op_w - 6.0 * s);
        let kind = one_line(ui, &entry_kind(entry), fmt(ui, TypeRole::Micro, p.muted), kind_w);
        let desc_w = (width - op_w - kind_w - 6.0 * s).max(10.0);
        let desc = one_line(ui, &row_summary(entry), fmt(ui, TypeRole::Body, p.body), desc_w);
        let mid = rect.center().y;
        name.paint(ui.painter(), pos2(rect.left(), mid - name.size().y / 2.0), p.ink);
        desc.paint(ui.painter(), pos2(rect.left() + op_w, mid - desc.size().y / 2.0), p.body);
        kind.paint(ui.painter(), pos2(rect.right() - kind.size().x, mid - kind.size().y / 2.0), p.muted);
    }
    wb::focus::ring(ui, &response);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A BROWSE row: **name** examples | count | ›.
fn browse_row(ui: &mut Ui, group: BrowseGroup, count: usize, width: f32) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let count_w = wb::metrics::text_w(ui, 60.0, false);
    let arrow_w = wb::metrics::text_w(ui, 16.0, false);
    let pad = 7.0 * s;
    let h = text::row_height(ui, TypeRole::Body13) + 2.0 * pad;
    let (rect, response) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(rect, 0.0, p.raised);
        }
        wb::table::dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.dashed);
        let bold = sized(ui, false, Weight::SemiBold, 13.0);
        let name_w = (width - count_w - arrow_w).max(10.0);
        let examples = format!(" {}", group.examples());
        let name = text::layout_glyphs(
            ui.ctx(),
            &[
                (group.label(), with_font(fmt(ui, TypeRole::Body13, p.ink), bold)),
                (&examples, fmt(ui, TypeRole::Ui, p.muted)),
            ],
            TextWrapping::truncate_at_width(name_w),
        );
        let n = one_line(ui, &group_thousands(count as u64), fmt(ui, TypeRole::Ui, p.muted), count_w);
        let arrow = one_line(ui, "\u{203a}", fmt(ui, TypeRole::Body13, p.muted), arrow_w);
        let mid = rect.center().y;
        name.paint(ui.painter(), pos2(rect.left(), mid - name.size().y / 2.0), p.ink);
        n.paint(ui.painter(), pos2(rect.right() - arrow_w - n.size().x, mid - n.size().y / 2.0), p.muted);
        arrow.paint(ui.painter(), pos2(rect.right() - arrow.size().x, mid - arrow.size().y / 2.0), p.muted);
    }
    wb::focus::ring(ui, &response);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// An eyebrow: the upper-case `caps` text, then `tail` as written (a quoted query).
fn eyebrow(ui: &mut Ui, caps: &str, tail: Option<&str>, color: Color32) -> Response {
    let caps = caps.to_uppercase();
    let format = fmt(ui, TypeRole::Eyebrow, color);
    let mut runs = vec![(caps.as_str(), format.clone())];
    let spaced;
    if let Some(tail) = tail {
        spaced = format!(" {tail}");
        runs.push((spaced.as_str(), format));
    }
    let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::truncate_at_width(ui.available_width().max(20.0)));
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    laid.paint(ui.painter(), rect.min, color);
    response
}

/// A text link in `role`, `accent`, underlined on hover.
fn link(ui: &mut Ui, label: &str, role: TypeRole) -> Response {
    let p = palette(ui);
    let laid = text::layout_glyphs(ui.ctx(), &[(label, fmt(ui, role, p.accent))], TextWrapping::no_max_width());
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::click());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, p.accent);
        if response.hovered() || response.has_focus() {
            ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, p.accent));
        }
        wb::focus::ring(ui, &response);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Plain text in the link role's size (the separators of See also).
fn plain(ui: &mut Ui, text: &str, color: Color32) {
    let laid = text::layout_glyphs(ui.ctx(), &[(text, fmt(ui, TypeRole::Ui, color))], TextWrapping::no_max_width());
    let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    laid.paint(ui.painter(), rect.min, color);
}

/// Runs wrapped at the available width, allocated and painted.
fn para(ui: &mut Ui, runs: &[(&str, TextFormat)]) {
    let laid = text::layout_glyphs(ui.ctx(), runs, TextWrapping::wrap_at_width(ui.available_width().max(20.0)));
    paint(ui, &laid, Color32::PLACEHOLDER);
}

/// Allocate and paint laid-out text.
fn paint(ui: &mut Ui, laid: &GlyphText, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        let color = if color == Color32::PLACEHOLDER { palette(ui).ink } else { color };
        laid.paint(ui.painter(), rect.min - laid.galley.rect.min.to_vec2(), color);
    }
}

/// One run on one line, cut with … at `width`.
fn one_line(ui: &Ui, text: &str, format: TextFormat, width: f32) -> GlyphText {
    text::layout_glyphs(ui.ctx(), &[(text, format)], TextWrapping::truncate_at_width(width.max(10.0)))
}

/// The format of a role in `color`.
fn fmt(ui: &Ui, role: TypeRole, color: Color32) -> TextFormat {
    text::format(ui, role, color)
}

/// `format` with another font (bold runs).
fn with_font(format: TextFormat, font: FontId) -> TextFormat {
    TextFormat { font_id: font, ..format }
}

/// A font of `px` board px in the sans or mono family of `weight`.
fn sized(ui: &Ui, mono: bool, weight: Weight, px: f32) -> FontId {
    FontId::new(px * text::scale(ui.style(), mono), text::family(ui.ctx(), mono, weight))
}
