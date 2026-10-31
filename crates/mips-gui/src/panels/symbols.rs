//! Labels & Variables: the static build view of the Assemble dock (WA §5.4.2).
//!
//! Two sections list the labels of the last build: DATA (name, the directive
//! that declared it, its *initial* value read from the assembled data, and
//! its address) and CODE (name, `◆` for `.globl`, where it is referenced, and
//! its address). A failed build lists the failed attempt's labels under a
//! notice, plus the labels it used but never defined. The filter matches
//! names, `0x` addresses and directives (`.word`); the Sort chip orders both
//! sections. Up to 200 rows a section shows its first 6 and a `… n more` row;
//! longer sections are virtualised. Clicking a label shows it in the listing,
//! Shift+click opens it in Memory once the program runs, double-click opens
//! its definition, and the row menu copies its name, address or value.
//!
//! Live values are the Run stage's Variables tab; without a build the panel
//! falls back to the loaded program (tests and the Variables fallback).

pub mod refs;
pub mod vars;
pub mod view;

#[cfg(test)]
mod shots;

use self::refs::{RefMap, RefText};
use self::vars::Variable;
use self::view::{KindFilter, SortKey};
use super::text_segment::empty_state;
use super::{Action, ListingSegment, PanelCtx, TabBadge};
use crate::build_report::{BuildReport, ErrorKind, Outcome};
use crate::run_loop::group_thousands;
use crate::status_bar::NoteKind;
use crate::theme::{Palette, palette};
use crate::wb::input::{Field, FieldState, text_field_h};
use crate::wb::menu::{self, MenuItem};
use crate::wb::table::{RowState, dashed_rule, row_ink};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{self, Role, TypeRole, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CursorIcon, Id, Margin, Rect, Response, ScrollArea, Sense, Ui, UiBuilder, pos2, vec2,
};
use mips_core::Status;
use mips_core::layout::{DATA_BASE, TEXT_BASE};
use mips_core::program::{DataChunk, DataKind, Program, SourceLoc, Symbol};
use std::sync::Arc;

/// Rows a section shows before `… n more` (WA §5.4.2).
pub const FIRST_ROWS: usize = 6;
/// Sections longer than this are virtualised instead of cut.
pub const VIRTUAL_ROWS_ABOVE: usize = 200;
/// Above this many symbols the eyebrow counts them.
pub const COUNT_ABOVE: usize = 20;

/// The empty state without a build (verbatim).
pub const EMPTY_TEXT: &str = "Assemble the program (F3) to see its labels.";
/// The failed-attempt notice (verbatim).
pub const FAILED_NOTICE: &str =
    "From the failed attempt \u{2014} addresses are provisional and may change once it assembles.";
/// The footer (verbatim).
pub const FOOTER: &str = "Click a symbol to highlight it in the listing \u{b7} \u{21e7}-click to open it in Memory when running \u{b7} .globl symbols marked \u{25c6}";
/// The footer when names are cut or a list is virtualised (verbatim).
pub const FOOTER_TRUNCATED: &str = "Names longer than the column are cut with \u{2026} and shown in full on hover. Lists over 200 symbols are virtualised.";
/// The note when Shift+click cannot open Memory yet (verbatim).
pub const SHIFT_IDLE_NOTE: &str = "Run or step the program first: memory is filled when it starts.";
/// The Copy value tooltip (verbatim, WN §3).
pub const COPY_VALUE_TIP: &str = "Copy value: the whole array as text, e.g. [1, 1, 0, 0, 0, \u{2026}].";

/// Characters of an initial value worked out once (the cell cuts it to fit).
const VALUE_CHARS: usize = 160;

/// Which section a row is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sec {
    Data,
    Code,
}

/// A label the failed build used but never defined.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Undefined {
    pub name: String,
    pub loc: SourceLoc,
    /// Only missing because an include could not be read.
    pub follow_on: bool,
}

/// What the panel shows: the last build, or the loaded program without one.
#[derive(Clone)]
enum Source {
    Build { build: Arc<BuildReport>, kept: Option<Arc<Program>> },
    Loaded(Arc<Program>),
}

impl Source {
    fn same(&self, other: &Source) -> bool {
        match (self, other) {
            (Source::Build { build: a, kept: ka }, Source::Build { build: b, kept: kb }) => {
                Arc::ptr_eq(a, b)
                    && match (ka, kb) {
                        (Some(x), Some(y)) => Arc::ptr_eq(x, y),
                        (None, None) => true,
                        _ => false,
                    }
            }
            (Source::Loaded(a), Source::Loaded(b)) => Arc::ptr_eq(a, b),
            _ => false,
        }
    }
}

/// Everything the rows show, worked out once per build.
struct Model {
    source: Source,
    start_at_main: bool,
    generation: u64,
    failed: bool,
    /// The build's program, or the failed attempt's symbols and declarations.
    program: Arc<Program>,
    vars: Vec<Option<Variable>>,
    /// Type column text of each symbol (also matched by the filter).
    types: Vec<String>,
    /// Initial value of each data symbol (`None`: not known).
    values: Vec<Option<String>>,
    /// References of each code symbol.
    refs: Vec<Option<RefText>>,
    undefined: Vec<Undefined>,
}

/// Indices of the rows of one section (into the symbols or the undefined labels).
type Rows = Arc<Vec<usize>>;

/// The filtered and sorted rows of one model and set of view options.
struct ViewCache {
    generation: u64,
    query: String,
    sort: SortKey,
    ascending: bool,
    data: Arc<Vec<usize>>,
    code: Arc<Vec<usize>>,
    undefined: Arc<Vec<usize>>,
}

/// One drawn row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Row {
    Sym(usize),
    Undefined(usize),
    More(usize),
}

/// Something the user did, applied after drawing.
enum RowEvent {
    Click { sym: usize, shift: bool },
    ShowInText(u32),
    ShowInMemory(u32),
    GotoSource(SourceLoc),
    Copy(String),
    Expand(Sec),
}

/// The Labels & Variables panel.
pub struct SymbolsPanel {
    query: String,
    sort: SortKey,
    ascending: bool,
    /// Name of the selected label.
    selected: Option<String>,
    /// Sections whose `… n more` row was clicked (data, code).
    expanded: [bool; 2],
    model: Option<Model>,
    cache: Option<ViewCache>,
    generation: u64,
    /// A name was cut or a list virtualised in the last frame (the footer says so).
    truncated: bool,
}

impl Default for SymbolsPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// Type column text: the declaring directive, or `label` for a data label
/// with no declaration at its address.
fn type_text(sym: &Symbol, var: Option<&Variable>) -> String {
    match var {
        Some(v) => v.type_text(),
        None if view::is_code(sym) => "code".to_string(),
        None => "label".to_string(),
    }
}

/// The initial data bytes, looked up by address.
struct Initial<'a> {
    chunks: Vec<&'a DataChunk>,
}

impl<'a> Initial<'a> {
    fn new(chunks: &'a [DataChunk]) -> Self {
        let mut chunks: Vec<&DataChunk> = chunks.iter().collect();
        chunks.sort_by_key(|c| c.addr);
        Self { chunks }
    }

    fn byte(&self, addr: u32) -> u8 {
        let i = self.chunks.partition_point(|c| c.addr <= addr);
        let Some(chunk) = i.checked_sub(1).map(|i| self.chunks[i]) else { return 0 };
        chunk.bytes.get(addr.wrapping_sub(chunk.addr) as usize).copied().unwrap_or(0)
    }
}

/// The initial value of a variable: `.space` reads `(zeros)`, everything else
/// as declared (`"Hi\n"`, `[3, 1, 2]`, `0.1`).
pub fn initial_value(v: &Variable, program: &Program, max_chars: usize) -> String {
    if matches!(v.kind, DataKind::Space | DataKind::Extern) {
        return "(zeros)".to_string();
    }
    let initial = Initial::new(&program.data);
    let peek = |a: u32| initial.byte(a);
    vars::summary(v, &peek, &program.symbols, max_chars)
}

/// The labels a failed build used but never defined, each once (first use).
pub fn undefined_labels(build: &BuildReport) -> Vec<Undefined> {
    let mut out: Vec<Undefined> = Vec::new();
    for (i, d) in build.diagnostics.iter().enumerate() {
        if !d.is_error() {
            continue;
        }
        let Some(name) = d.message.strip_prefix("label '").and_then(|r| r.split_once("' is not defined")) else {
            continue;
        };
        let name = name.0.to_string();
        if out.iter().any(|u| u.name == name) {
            continue;
        }
        let follow_on = build.errors.iter().any(|e| e.diag_index == i && e.kind == ErrorKind::FollowOn);
        out.push(Undefined { name, loc: d.loc, follow_on });
    }
    out
}

/// The references text of an undefined label (WA §5.4.2).
pub fn undefined_text(u: &Undefined) -> String {
    let line = group_thousands(u64::from(u.loc.line));
    if u.follow_on {
        format!("used on line {line} \u{b7} its include is missing")
    } else {
        format!("used on line {line} \u{b7} never defined")
    }
}

/// `DATA · .data at 0x10010000`, with the count after DATA above 20 symbols.
pub fn section_head(kind: &str, count: usize, segment: &str, base: u32) -> String {
    if count > COUNT_ABOVE {
        format!("{kind} \u{b7} {} symbols \u{b7} {segment} at 0x{base:08x}", group_thousands(count as u64))
    } else {
        format!("{kind} \u{b7} {segment} at 0x{base:08x}")
    }
}

/// The text of the Sort chip: `Sort: address ▾`.
pub fn sort_chip_text(key: SortKey) -> String {
    format!("Sort: {} \u{25be}", key.title().to_lowercase())
}

/// The rows a section shows: everything when filtered, expanded or virtualised;
/// else the first 6 and a `… n more` row.
fn visible_rows(all: &[Row], filtered: bool, expanded: bool) -> Vec<Row> {
    if filtered || expanded || all.len() <= FIRST_ROWS || all.len() > VIRTUAL_ROWS_ABOVE {
        return all.to_vec();
    }
    let mut rows = all[..FIRST_ROWS].to_vec();
    rows.push(Row::More(all.len() - FIRST_ROWS));
    rows
}

impl SymbolsPanel {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            sort: SortKey::Address,
            ascending: true,
            selected: None,
            expanded: [false; 2],
            model: None,
            cache: None,
            generation: 0,
            truncated: false,
        }
    }

    /// The source of this frame: the last build, else the loaded program.
    fn source(cx: &PanelCtx) -> Option<Source> {
        match &cx.doc.last_build {
            Some(build) => Some(Source::Build { build: Arc::clone(build), kept: cx.machine.program.clone() }),
            None => cx.machine.program.clone().map(Source::Loaded),
        }
    }

    /// The model of `source`, rebuilt only for a new build.
    fn model_for(&mut self, source: Source, start_at_main: bool) -> &Model {
        let fresh = self.model.as_ref().is_some_and(|m| m.source.same(&source) && m.start_at_main == start_at_main);
        if !fresh {
            self.generation += 1;
            self.model = Some(build_model(source, start_at_main, self.generation));
            self.expanded = [false; 2];
        }
        self.model.as_ref().expect("just set")
    }

    /// The rows of both sections, recomputed only when the model or a view option changes.
    fn rows_for(&mut self) -> (Rows, Rows, Rows) {
        let model = self.model.as_ref().expect("a model");
        if let Some(c) = &self.cache
            && c.generation == model.generation
            && c.query == self.query
            && c.sort == self.sort
            && c.ascending == self.ascending
        {
            return (Arc::clone(&c.data), Arc::clone(&c.code), Arc::clone(&c.undefined));
        }
        let syms = &model.program.symbols;
        let view = |kind| Arc::new(view::build_view(syms, &model.types, &self.query, kind, self.sort, self.ascending));
        let data = view(KindFilter::Data);
        let code = view(KindFilter::Code);
        let q = self.query.trim().to_ascii_lowercase();
        let undefined: Arc<Vec<usize>> = Arc::new(
            (0..model.undefined.len())
                .filter(|&i| q.is_empty() || model.undefined[i].name.to_ascii_lowercase().contains(&q))
                .collect(),
        );
        self.cache = Some(ViewCache {
            generation: model.generation,
            query: self.query.clone(),
            sort: self.sort,
            ascending: self.ascending,
            data: Arc::clone(&data),
            code: Arc::clone(&code),
            undefined: Arc::clone(&undefined),
        });
        (data, code, undefined)
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        crate::assemble_stage::stale_strip(ui, cx);
        let s = metrics(ui).s;
        let margin = Margin::symmetric((14.0 * s).round() as i8, (12.0 * s).round() as i8);
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing = vec2(0.0, 10.0 * s);
            let Some(source) = Self::source(cx) else {
                empty_state(ui, EMPTY_TEXT);
                return;
            };
            let failed = self.model_for(source, cx.settings.machine.start_at_main).failed;
            self.filter_row(ui);
            let model = self.model.as_ref().expect("a model");
            if failed && !(model.program.symbols.is_empty() && model.undefined.is_empty()) {
                wb::banner::notice(ui, Role::Error, None, FAILED_NOTICE);
            }
            if model.program.symbols.is_empty() && model.undefined.is_empty() {
                empty_state(
                    ui,
                    "This program defines no labels. A label is a name followed by a colon, such as main: or loop:",
                );
                return;
            }
            let (data, code, undefined) = self.rows_for();
            if data.is_empty() && code.is_empty() && undefined.is_empty() {
                empty_state(ui, &format!("No labels match \"{}\".", self.query.trim()));
                return;
            }
            let events = self.sections(ui, cx, &data, &code, &undefined);
            if !events.is_empty() {
                ui.ctx().request_repaint();
            }
            for event in events {
                self.apply(event, ui, cx);
            }
        });
    }

    /// The filter field and the Sort chip.
    fn filter_row(&mut self, ui: &mut Ui) {
        let s = metrics(ui).s;
        let width = ui.available_width();
        let h = 28.0 * s;
        let (row, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
        let chip_text = sort_chip_text(self.sort);
        let mut right = ui.new_child(
            UiBuilder::new()
                .max_rect(row)
                .id_salt("labels-sort")
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let (sort, ascending) = (self.sort, self.ascending);
        let (chip, picked) = wb::chip::dropdown_chip(&mut right, "labels-sort-menu", &chip_text, |ui| {
            let mut picked = None;
            for key in SortKey::ALL {
                let item = MenuItem::new(key.title()).check(key == sort).tooltip(key.tooltip());
                if menu::item(ui, item).clicked() {
                    picked = Some((key, ascending));
                    ui.close();
                }
            }
            let reverse = MenuItem::new("Descending").check(!ascending).rule_above(true);
            if menu::item(ui, reverse).clicked() {
                picked = Some((sort, !ascending));
                ui.close();
            }
            picked
        });
        chip.on_hover_text("Order both lists by name, address, type, segment, .globl or line.");
        if let Some(Some((key, asc))) = picked {
            self.sort = key;
            self.ascending = asc;
        }
        let field_w = (right.min_rect().left() - 8.0 * s - row.left()).max(40.0);
        let field_rect = Rect::from_min_size(row.min, vec2(field_w, h));
        let mut child = ui.new_child(UiBuilder::new().max_rect(field_rect).id_salt("labels-filter"));
        let field = Field {
            text: &mut self.query,
            id_salt: Id::new("labels-filter-field"),
            width: Some(field_w),
            hint: "Filter symbols\u{2026}",
            state: FieldState::Normal,
            role: TypeRole::Body,
        };
        text_field_h(&mut child, field, 28.0).on_hover_text(
            "Show only symbols whose name contains this text. Start with 0x to search by address, \
             or type a directive (.word, .asciiz, …) to list the variables it declared.",
        );
    }

    /// Both sections in a scroll area, and the footer under them.
    fn sections(
        &mut self,
        ui: &mut Ui,
        cx: &PanelCtx,
        data: &[usize],
        code: &[usize],
        undefined: &[usize],
    ) -> Vec<RowEvent> {
        let p = palette(ui);
        let s = metrics(ui).s;
        let model = self.model.as_ref().expect("a model");
        let filtered = !self.query.trim().is_empty();
        let data_all: Vec<Row> = data.iter().map(|&i| Row::Sym(i)).collect();
        let mut code_all: Vec<Row> = code.iter().map(|&i| Row::Sym(i)).collect();
        code_all.extend(undefined.iter().map(|&i| Row::Undefined(i)));
        let data_rows = visible_rows(&data_all, filtered, self.expanded[0]);
        let code_rows = visible_rows(&code_all, filtered, self.expanded[1]);
        let virtualised = data_all.len() > VIRTUAL_ROWS_ABOVE || code_all.len() > VIRTUAL_ROWS_ABOVE;

        let width = ui.available_width();
        let footer_text = if self.truncated || virtualised { FOOTER_TRUNCATED } else { FOOTER };
        let (footer, shift_at) = footer_layout(ui, footer_text, p.muted, width);
        let footer_h = footer.size().y;
        let max_h = (ui.available_height() - footer_h - 10.0 * s).max(40.0);
        let row_h = (25.0 * s).max(text::row_height(ui, TypeRole::Values) + 3.0 * s).round();
        let count = |sec: Sec| model.program.symbols.iter().filter(|x| view::is_code(x) == (sec == Sec::Code)).count();
        let data_head = section_head("DATA", count(Sec::Data), ".data", DATA_BASE);
        let code_head = section_head("CODE", count(Sec::Code) + model.undefined.len(), ".text", TEXT_BASE);
        let ctx = RowCtx {
            model,
            selected: self.selected.as_deref(),
            row_h,
            idle: cx.machine.status == Status::Idle,
            pal: p,
        };
        let mut events = Vec::new();
        let mut truncated = false;
        let top = ui.cursor().top();
        ScrollArea::vertical().id_salt("labels-rows").auto_shrink([false, true]).max_height(max_h).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let mut first = true;
            for (sec, head, rows) in [(Sec::Data, &data_head, &data_rows), (Sec::Code, &code_head, &code_rows)] {
                if rows.is_empty() {
                    continue;
                }
                if !first {
                    ui.add_space(10.0 * s);
                }
                first = false;
                eyebrow_line(ui, head, p.label);
                ui.add_space(10.0 * s);
                truncated |= section_rows(ui, &ctx, sec, rows, &mut events);
            }
        });
        // The footer at the bottom of the panel (margin-top auto).
        let bottom = ui.max_rect().bottom();
        let y = (bottom - footer_h).max(ui.cursor().top().max(top));
        let rect = Rect::from_min_size(pos2(ui.max_rect().left(), y), vec2(width, footer_h));
        ui.allocate_rect(Rect::from_min_max(pos2(rect.left(), ui.cursor().top()), rect.max), Sense::hover());
        footer.paint(ui.painter(), rect.min, p.muted);
        if let Some(at) = shift_at {
            paint_shift(ui.painter(), at.translate(rect.min.to_vec2()), p.muted);
        }
        self.truncated = truncated;
        events
    }

    fn apply(&mut self, event: RowEvent, ui: &Ui, cx: &mut PanelCtx) {
        let program = self.model.as_ref().map(|m| Arc::clone(&m.program));
        match event {
            RowEvent::Click { sym, shift } => {
                let Some(sym) = program.as_ref().and_then(|p| p.symbols.get(sym)) else { return };
                self.selected = Some(sym.name.clone());
                if shift {
                    if cx.machine.status == Status::Idle {
                        cx.note(NoteKind::Info, SHIFT_IDLE_NOTE);
                    } else {
                        cx.act(Action::ShowInMemory(sym.addr));
                    }
                } else {
                    if !view::is_code(sym) {
                        cx.nav.listing_segment = Some(ListingSegment::Data);
                    }
                    cx.act(Action::ShowInText(sym.addr));
                }
            }
            RowEvent::ShowInText(addr) => cx.act(Action::ShowInText(addr)),
            RowEvent::ShowInMemory(addr) => cx.act(Action::ShowInMemory(addr)),
            RowEvent::GotoSource(loc) => cx.act(Action::GotoSource(loc)),
            RowEvent::Copy(text) => ui.ctx().copy_text(text),
            RowEvent::Expand(sec) => self.expanded[sec as usize] = true,
        }
    }

    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

/// Work out everything the rows show for one build.
fn build_model(source: Source, start_at_main: bool, generation: u64) -> Model {
    let (program, failed, undefined, has_bytes, typos) = match &source {
        Source::Loaded(program) => (Arc::clone(program), false, Vec::new(), true, Default::default()),
        Source::Build { build, kept } => match (&build.outcome, &build.program) {
            (Outcome::Ok, Some(program)) => {
                let typos = refs::globl_typos(&build.diagnostics, &program.symbols);
                (Arc::clone(program), false, Vec::new(), true, typos)
            }
            _ => {
                // The failed attempt: its labels and declarations; the bytes of
                // the kept build when it declared exactly the same data.
                let same_data = kept.as_ref().filter(|k| k.data_items == build.data_items);
                let program = Program {
                    files: build.files.clone(),
                    symbols: build.symbols.clone(),
                    data_items: build.data_items.clone(),
                    data: same_data.map(|k| k.data.clone()).unwrap_or_default(),
                    ..Program::default()
                };
                let failed = build.outcome == Outcome::Failed;
                (Arc::new(program), failed, undefined_labels(build), same_data.is_some(), Default::default())
            }
        },
    };
    let vars = vars::variables(&program);
    let types: Vec<String> = program.symbols.iter().zip(&vars).map(|(s, v)| type_text(s, v.as_ref())).collect();
    let values = program
        .symbols
        .iter()
        .zip(&vars)
        .map(|(sym, var)| {
            if view::is_code(sym) {
                return None;
            }
            let v = var.as_ref()?;
            let space = matches!(v.kind, DataKind::Space | DataKind::Extern);
            (has_bytes || space).then(|| initial_value(v, &program, VALUE_CHARS))
        })
        .collect();
    // A failed attempt has no code: its labels borrow the references of the
    // kept build's label of the same name.
    let kept = match &source {
        Source::Build { kept: Some(kept), .. } if failed => Some(Arc::clone(kept)),
        _ => None,
    };
    let analysed = kept.as_ref().unwrap_or(&program);
    let has_code = !failed || kept.is_some();
    let map: RefMap = refs::analyze(analysed, has_code.then(|| analysed.entry_point(start_at_main)));
    let refs_text = program
        .symbols
        .iter()
        .map(|sym| {
            if !view::is_code(sym) {
                return None;
            }
            let addr = match &kept {
                Some(k) => k.symbol(&sym.name).map(|s| s.addr),
                None => Some(sym.addr),
            };
            let mut t = match addr {
                Some(addr) => map.text(analysed, addr),
                None => RefText { text: "not referenced".to_string(), muted: true },
            };
            if let Some((line, typo)) = typos.get(&sym.name) {
                t.text.push_str(&refs::globl_note(*line, typo));
            }
            Some(t)
        })
        .collect();
    Model { source, start_at_main, generation, failed, program, vars, types, values, refs: refs_text, undefined }
}

/// Spaces that stand in for the ⇧ glyph, which neither Plex nor egui's fonts
/// have: about 0.6 em of them (three in Plex Sans, one in a mono UI font).
fn shift_slot(ui: &Ui) -> String {
    let font = text::font(ui, TypeRole::Ui);
    let space = ui.fonts_mut(|f| f.glyph_width(&font, ' ')).max(1.0);
    let n = ((0.6 * font.size) / space).ceil().clamp(1.0, 4.0) as usize;
    " ".repeat(n)
}

/// The footer laid out to `width`, with the rect (relative to the galley) of
/// the slot where ⇧ is painted.
fn footer_layout(ui: &Ui, footer: &str, color: Color32, width: f32) -> (GlyphText, Option<Rect>) {
    let slot_text = shift_slot(ui);
    // The trailing ◆ keeps to its word: a no-break space before it (R61).
    let shown = footer.replacen('\u{21e7}', &slot_text, 1).replace(" \u{25c6}", "\u{a0}\u{25c6}");
    let laid = text::glyph_text(ui, TypeRole::Ui, &shown, color, TextWrapping::wrap_at_width(width.max(1.0)));
    let slot = footer.find('\u{21e7}').map(|byte| {
        let index = footer[..byte].chars().count();
        let first = laid.galley.pos_from_cursor(egui::text::CCursor::new(index));
        let last = laid.galley.pos_from_cursor(egui::text::CCursor::new(index + slot_text.len()));
        Rect::from_min_max(first.min, pos2(last.min.x.max(first.min.x + 1.0), first.max.y))
    });
    (laid, slot)
}

/// A hollow upward arrow (⇧) in `rect`.
fn paint_shift(painter: &egui::Painter, rect: Rect, color: Color32) {
    let h = (rect.height() * 0.62).min(rect.width() * 1.1);
    let w = h * 0.86;
    let c = rect.center();
    let (top, bottom) = (c.y - h / 2.0, c.y + h / 2.0);
    let mid = top + h * 0.5;
    let stem = w * 0.22;
    let points = vec![
        pos2(c.x, top),
        pos2(c.x + w / 2.0, mid),
        pos2(c.x + stem, mid),
        pos2(c.x + stem, bottom),
        pos2(c.x - stem, bottom),
        pos2(c.x - stem, mid),
        pos2(c.x - w / 2.0, mid),
    ];
    painter.add(egui::Shape::closed_line(points, egui::Stroke::new(1.0, color)));
}

/// What every row of a frame needs.
struct RowCtx<'a> {
    model: &'a Model,
    selected: Option<&'a str>,
    row_h: f32,
    idle: bool,
    pal: Palette,
}

/// One eyebrow line (Eyebrow role, not upper-cased: `.data at 0x…` stays as written).
fn eyebrow_line(ui: &mut Ui, text_: &str, color: Color32) {
    let laid = text::layout_glyphs(
        ui.ctx(),
        &[(text_, text::format(ui, TypeRole::Eyebrow, color))],
        TextWrapping::truncate_at_width(ui.available_width().max(1.0)),
    );
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), laid.size().y), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, color);
    }
}

/// The column edges of a section (left edges of each column, then the right edge).
fn columns(ui: &Ui, sec: Sec, rect: Rect) -> Vec<f32> {
    let w = |px| wb::metrics::text_w(ui, px, true);
    let addr_w = w(72.0);
    let right = rect.right();
    match sec {
        Sec::Data => {
            let name = w(138.0).min(rect.width() * 0.34);
            let ty = w(96.0).min(rect.width() * 0.22);
            vec![rect.left(), rect.left() + name, rect.left() + name + ty, right - addr_w, right]
        }
        Sec::Code => {
            let name = w(170.0).min(rect.width() * 0.4);
            vec![rect.left(), rect.left() + name, right - addr_w, right]
        }
    }
}

/// The rows of one section (virtualised above 200); returns whether a name was cut.
fn section_rows(ui: &mut Ui, cx: &RowCtx, sec: Sec, rows: &[Row], events: &mut Vec<RowEvent>) -> bool {
    let width = ui.available_width();
    let total = cx.row_h * rows.len() as f32;
    let (all, _) = ui.allocate_exact_size(vec2(width, total), Sense::hover());
    let clip = ui.clip_rect();
    let first = (((clip.top() - all.top()) / cx.row_h).floor().max(0.0) as usize).min(rows.len());
    let last = (((clip.bottom() - all.top()) / cx.row_h).ceil().max(0.0) as usize + 1).min(rows.len());
    let mut truncated = false;
    for (i, row) in rows.iter().enumerate().take(last).skip(first) {
        let rect = Rect::from_min_size(pos2(all.left(), all.top() + cx.row_h * i as f32), vec2(width, cx.row_h));
        truncated |= draw_row(ui, cx, sec, *row, rect, events);
    }
    truncated
}

/// One cell's text, cut with "…" to `room`.
fn cell(ui: &Ui, runs: &[(&str, TextFormat)], room: f32) -> GlyphText {
    text::layout_glyphs(ui.ctx(), runs, TextWrapping::truncate_at_width(room.max(1.0)))
}

/// Draw one row; returns whether its name was cut.
fn draw_row(ui: &mut Ui, cx: &RowCtx, sec: Sec, row: Row, rect: Rect, events: &mut Vec<RowEvent>) -> bool {
    let p = &cx.pal;
    let s = metrics(ui).s;
    let model = cx.model;
    let id = Id::new(("labels-row", sec as u8, row));
    let clickable = !matches!(row, Row::Undefined(_));
    let response = ui.interact(rect, id, if clickable { Sense::click() } else { Sense::hover() });
    let sym = match row {
        Row::Sym(i) => model.program.symbols.get(i),
        _ => None,
    };
    let selected = sym.is_some_and(|x| cx.selected == Some(x.name.as_str()));
    let state = if selected { RowState::Hot } else { RowState::Normal };
    let painter = ui.painter().clone();
    if selected {
        painter.rect_filled(rect, 0.0, p.hi_bg);
    } else if clickable && response.hovered() {
        painter.rect_filled(rect, 0.0, p.raised);
    }
    dashed_rule(&painter, rect.top() + 1.0, rect.x_range(), p.dashed);
    if clickable {
        wb::focus::ring(ui, &response);
    }
    let ink = row_ink(state, p);
    let edges = columns(ui, sec, rect);
    let mono = text::font(ui, TypeRole::Values);
    let mono_bold = text::font_weighted(ui, TypeRole::Values, Weight::SemiBold);
    let fmt =
        |font: &egui::FontId, color: Color32| text::format_with(font.clone(), TypeRole::Mono, ink.unwrap_or(color));
    let sans = |color: Color32| text::format_with(text::font(ui, TypeRole::Ui), TypeRole::Ui, ink.unwrap_or(color));
    let pad = 6.0 * s;
    let cy = rect.center().y + 0.5;
    let put = |laid: &GlyphText, x: f32, right: bool, room: f32| {
        let x = if right { x + room - laid.size().x } else { x };
        laid.paint(&painter, pos2(x, cy - laid.size().y / 2.0), p.ink);
    };
    let mut name_cut = false;
    let mut name_full = String::new();
    match row {
        Row::More(hidden) => {
            let more = format!("\u{2026} {} more", group_thousands(hidden as u64));
            let name = cell(ui, &[(&more, fmt(&mono_bold, p.ink))], edges[1] - edges[0] - pad);
            put(&name, edges[0], false, 0.0);
            let hint = cell(ui, &[("type to filter", sans(p.muted))], edges[edges.len() - 2] - edges[1]);
            put(&hint, edges[1], false, 0.0);
            if response.clicked() {
                events.push(RowEvent::Expand(sec));
            }
        }
        Row::Undefined(i) => {
            let u = &model.undefined[i];
            let name_text = format!("{} ?", u.name);
            let name = cell(ui, &[(&name_text, fmt(&mono_bold, p.error))], edges[1] - edges[0] - pad);
            put(&name, edges[0], false, 0.0);
            let refs = undefined_text(u);
            let refs_cell = cell(ui, &[(&refs, sans(p.error))], edges[2] - edges[1] - pad);
            put(&refs_cell, edges[1], false, 0.0);
            let room = edges[3] - edges[2];
            let addr = cell(ui, &[("\u{2014}\u{2014}\u{2014}", fmt(&mono, p.error))], room);
            put(&addr, edges[2], true, room);
            name_cut = name.galley.elided;
            name_full = name_text;
        }
        Row::Sym(i) => {
            let Some(sym) = sym else { return false };
            let addr_text = format!("{:08x}", sym.addr);
            let room = edges[edges.len() - 1] - edges[edges.len() - 2];
            let addr = cell(ui, &[(&addr_text, fmt(&mono, p.muted))], room);
            put(&addr, edges[edges.len() - 2], true, room);
            match sec {
                Sec::Data => {
                    let name = cell(ui, &[(&sym.name, fmt(&mono_bold, p.label))], edges[1] - edges[0] - pad);
                    put(&name, edges[0], false, 0.0);
                    name_cut = name.galley.elided;
                    let ty = cell(ui, &[(&model.types[i], fmt(&mono, p.ink))], edges[2] - edges[1] - pad);
                    put(&ty, edges[1], false, 0.0);
                    let (value, color) = match &model.values[i] {
                        Some(v) => (v.as_str(), p.ink),
                        None => ("\u{2014}", p.muted),
                    };
                    let value = cell(ui, &[(value, fmt(&mono, color))], edges[3] - edges[2] - pad);
                    put(&value, edges[2], false, 0.0);
                }
                Sec::Code => {
                    let shown = if sym.global { format!("\u{25c6} {}", sym.name) } else { sym.name.clone() };
                    let name = cell(ui, &[(&shown, fmt(&mono_bold, p.ink))], edges[1] - edges[0] - pad);
                    put(&name, edges[0], false, 0.0);
                    name_cut = name.galley.elided;
                    if let Some(r) = &model.refs[i] {
                        let color = if r.muted { p.muted } else { p.body };
                        let refs = cell(ui, &[(&r.text, sans(color))], edges[2] - edges[1] - pad);
                        put(&refs, edges[1], false, 0.0);
                    }
                }
            }
            name_full = sym.name.clone();
            if response.double_clicked() {
                events.push(RowEvent::GotoSource(sym.loc));
            } else if response.clicked() {
                let shift = ui.input(|i| i.modifiers.shift);
                events.push(RowEvent::Click { sym: i, shift });
            }
            row_menu(&response, cx, sec, i, sym, events);
        }
    }
    let response = if clickable { response.on_hover_cursor(CursorIcon::PointingHand) } else { response };
    if let Some(sym) = sym {
        response.on_hover_ui(|ui| tooltip(ui, cx, sym, matches!(row, Row::Sym(i) if model.vars[i].is_some()), row));
    } else if name_cut {
        response.on_hover_text(name_full);
    }
    name_cut
}

/// The row menu (WN §3 Variables row menu, kit styling).
fn row_menu(response: &Response, cx: &RowCtx, sec: Sec, i: usize, sym: &Symbol, events: &mut Vec<RowEvent>) {
    let model = cx.model;
    menu::context_menu(response, super::text_segment::menu_w(&response.ctx, 292.0), |ui| {
        menu::title(ui, &format!("{}  0x{:08x}", sym.name, sym.addr));
        if sec == Sec::Code && menu::item(ui, MenuItem::new("Show in Text Segment")).clicked() {
            events.push(RowEvent::ShowInText(sym.addr));
            ui.close();
        }
        let memory = MenuItem::new("Show in Memory").enabled(!cx.idle).disabled_tooltip(SHIFT_IDLE_NOTE);
        if menu::item(ui, memory).clicked() {
            events.push(RowEvent::ShowInMemory(sym.addr));
            ui.close();
        }
        let line = group_thousands(u64::from(sym.loc.line));
        if menu::item(ui, MenuItem::new(&format!("Go to definition (line {line})"))).clicked() {
            events.push(RowEvent::GotoSource(sym.loc));
            ui.close();
        }
        if menu::item(ui, MenuItem::new("Copy name").rule_above(true)).clicked() {
            events.push(RowEvent::Copy(sym.name.clone()));
            ui.close();
        }
        if menu::item(ui, MenuItem::new("Copy address")).clicked() {
            events.push(RowEvent::Copy(format!("0x{:08x}", sym.addr)));
            ui.close();
        }
        if let (Some(v), true) = (model.vars[i].as_ref(), model.values[i].is_some())
            && menu::item(ui, MenuItem::new("Copy value").tooltip(COPY_VALUE_TIP)).clicked()
        {
            events.push(RowEvent::Copy(initial_value(v, &model.program, 1 << 20)));
            ui.close();
        }
    });
}

/// The tooltip of a row: the full name, what it is, where, and how to use it.
fn tooltip(ui: &mut Ui, cx: &RowCtx, sym: &Symbol, is_var: bool, row: Row) {
    let p = &cx.pal;
    let model = cx.model;
    ui.set_max_width(420.0);
    let Row::Sym(i) = row else { return };
    let mono_bold = text::font_weighted(ui, TypeRole::Values, Weight::SemiBold);
    let name_color = if view::is_code(sym) { p.ink } else { p.label };
    let name = text::layout_glyphs(
        ui.ctx(),
        &[(&sym.name, text::format_with(mono_bold, TypeRole::Mono, name_color))],
        TextWrapping::wrap_at_width(420.0),
    );
    let (rect, _) = ui.allocate_exact_size(name.size(), Sense::hover());
    name.paint(ui.painter(), rect.min, name_color);
    let global = if sym.global { " \u{b7} .globl" } else { "" };
    ui.label(format!("0x{:08x} in {}{global}", sym.addr, sym.segment().name()));
    if is_var {
        if let Some(v) = &model.vars[i] {
            ui.label(v.description());
        }
        if let Some(value) = &model.values[i] {
            ui.label(egui::RichText::new(format!("Initial value: {value}")).monospace());
        }
        ui.weak("Click to show it in the listing's .data view; double-click to open its definition.");
    } else {
        ui.weak("Click to show it in the listing; double-click to open its definition.");
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::build_report::BuildReport;
    use crate::panels::testing::paint::{Harness, loaded_machine, sample_program};
    use crate::settings::ThemeChoice;
    use crate::theme::{self, ThemeId};
    use mips_core::MachineConfig;
    use mips_core::assembler::{AsmOptions, assemble_report};
    use mips_core::layout::{DATA_BASE, TEXT_BASE};
    use mips_core::program::{DataItem, DataKind, Symbol};
    use mips_core::{Machine, SourceLoc};
    use std::time::{Duration, SystemTime};

    /// The build of `src` as the shell stores it, and a machine with it loaded when it assembled.
    fn built(src: &str) -> (Arc<BuildReport>, Machine) {
        let report = assemble_report(src, &AsmOptions::default());
        let program = report.program.clone().map(Arc::new);
        let build =
            BuildReport::build(&report, program.clone(), Duration::from_millis(3), 0, "t.asm", SystemTime::now(), None);
        let machine = match program {
            Some(p) => loaded_machine(Arc::unwrap_or_clone(p)),
            None => Machine::new(MachineConfig::default()),
        };
        (Arc::new(build), machine)
    }

    fn harness_for(src: &str) -> Harness {
        let (build, machine) = built(src);
        let mut h = Harness::new(machine).with_screen_size(500.0, 900.0);
        h.doc.last_build = Some(build);
        h
    }

    const FACT: &str = "\
.data
s_title: .asciiz \"Recursive factorial\\n\"
results: .word 1, 1, 0
pi:      .float 3.1415927
buffer:  .space 64
.text
.globl main
main:
    jal  fact
ask:
    li   $v0, 5
    syscall
    j    ask
fact:
    beq  $a0, $zero, done
    jal  fact
done:
    jr   $ra
";

    #[test]
    fn empty_states() {
        let mut h = Harness::new(Machine::new(MachineConfig::default()));
        let mut panel = SymbolsPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains(EMPTY_TEXT), "{text}");

        let mut h = Harness::new(loaded_machine(Program::default()));
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("defines no labels"), "{text}");

        let mut h = Harness::new(loaded_machine(sample_program()));
        panel.query = "nothing-like-this".into();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("No labels match \"nothing-like-this\"."), "{text}");
    }

    #[test]
    fn lists_filters_and_sorts() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = SymbolsPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        // Two sections, each with its base address; no live columns.
        for expected in [
            "DATA \u{b7} .data at 0x10010000",
            "CODE \u{b7} .text at 0x00400000",
            "Sort: address",
            "main",
            "0040002c",
            "msg",
            ".asciiz",
            "\"Hi!\\n\"",
            "10010000",
            "handler",
            "80000180",
            "entry point",
            "exception handler",
            "branch target \u{d7}1",
            "called from main",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        assert!(!text.contains("Value") && !text.contains("Segment"), "{text}");

        // The filter: names, 0x addresses and directives, in both sections.
        panel.query = "0x0040".into();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("CODE") && !text.contains("DATA") && text.contains("loop"), "{text}");
        assert!(!text.contains("msg"), "{text}");
        panel.query = ".asciiz".into();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("msg") && !text.contains("CODE"), "{text}");

        // Sorting applies inside each section.
        panel.query.clear();
        panel.sort = SortKey::Name;
        panel.ascending = false;
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        let cache = panel.cache.as_ref().unwrap();
        let program = h.machine.program.clone().unwrap();
        let names = |rows: &[usize]| rows.iter().map(|&i| program.symbols[i].name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&cache.code), ["main", "loop", "handler", "func"]);
        assert_eq!(names(&cache.data), ["msg"]);
    }

    #[test]
    fn the_sort_chip_opens_its_menu() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = SymbolsPanel::new();
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        h.click_text("Sort: address", false, |ui, cx| panel.ui(ui, cx));
        let text = h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Descending") && text.contains("Segment"), "{text}");
        h.click_text("Name", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!((panel.sort, panel.ascending), (SortKey::Name, true));
        let text = h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Sort: name"), "{text}");
    }

    #[test]
    fn a_real_build_shows_initial_values_and_references() {
        let mut h = harness_for(FACT);
        let mut panel = SymbolsPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        for expected in [
            "s_title",
            "\"Recursive factorial\\n\"",
            ".word \u{d7}3",
            "1, 1, 0",
            ".float",
            "3.1415927",
            ".space 64",
            "(zeros)",
            "entry point",
            "jump target \u{d7}1",
            "called from main, fact",
            "branch target \u{d7}1",
            FOOTER.split(" \u{b7} ").next().unwrap(),
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        // Values are the initial ones: the program writing memory changes nothing here.
        let results = DATA_BASE + 24;
        h.machine.mem.poke_u32(results, 42);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("1, 1, 0") && !text.contains("42"), "{text}");
    }

    #[test]
    fn failed_attempts_list_provisional_and_undefined_labels() {
        let src = FACT.replace("    jal  fact\nask:", "    jal  fac\nask:");
        let mut h = harness_for(&src);
        let mut panel = SymbolsPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        for expected in ["From the failed attempt", "s_title", "fact", "fac ?", "used on line 9", "never defined"] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        // Without the bytes of a kept build, the values are unknown.
        assert!(text.contains("\u{2014}\u{2014}\u{2014}"), "{text}");
        let pal = theme::palette_ctx(&h.ctx);
        assert!(h.colored.iter().any(|(t, c)| t.contains("fac ?") && *c == pal.error), "{:?}", h.colored);

        // A kept build that declared the same data lends its bytes.
        let (good, kept) = built(FACT);
        let (bad, _) = built(&src);
        let mut h = Harness::new(kept).with_screen_size(500.0, 900.0);
        h.doc.last_build = Some(bad);
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("\"Recursive factorial\\n\""), "{text}");
        drop(good);
    }

    #[test]
    fn both_tabs_show_the_stale_strip() {
        let mut h = harness_for(FACT);
        let mut panel = SymbolsPanel::new();
        let mut encoding = crate::panels::encoding::EncodingPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(!text.contains("Out of date"), "{text}");
        h.doc.revision += 1;
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Out of date") && text.contains("s_title"), "{text}");
        let text = h.frames(2, |ui, cx| encoding.ui(ui, cx));
        assert!(text.contains("Out of date"), "{text}");
    }

    #[test]
    fn undefined_labels_come_from_the_messages() {
        let (build, _) = built("main:\n    j nowhere\n    j nowhere\n    beq $t0, $t1, gone\n");
        let undefined = undefined_labels(&build);
        assert_eq!(undefined.iter().map(|u| u.name.as_str()).collect::<Vec<_>>(), ["nowhere", "gone"]);
        assert_eq!(undefined[0].loc, SourceLoc::new(0, 2));
        assert_eq!(undefined_text(&undefined[0]), "used on line 2 \u{b7} never defined");
        let follow = Undefined { name: "print_int".into(), loc: SourceLoc::new(0, 31), follow_on: true };
        assert_eq!(undefined_text(&follow), "used on line 31 \u{b7} its include is missing");
    }

    #[test]
    fn long_sections_are_cut_then_virtualised() {
        let mut src = String::from(".data\n");
        for i in 0..30 {
            src += &format!("v{i}: .word {i}\n");
        }
        src += ".text\nmain:\n";
        for i in 0..240 {
            src += &format!("L{i}:\n    nop\n");
        }
        let mut h = harness_for(&src);
        let mut panel = SymbolsPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("DATA \u{b7} 30 symbols \u{b7} .data at 0x10010000"), "{text}");
        assert!(text.contains("CODE \u{b7} 241 symbols \u{b7} .text at 0x00400000"), "{text}");
        assert!(text.contains("\u{2026} 24 more") && text.contains("type to filter"), "{text}");
        assert!(text.contains("v5") && !text.contains("v6\n"), "{text}");
        assert!(text.contains("Lists over 200 symbols are virtualised."), "{text}");
        // Only the visible code rows are drawn.
        assert!(!text.contains("L200"), "{text}");
        // The more row expands.
        h.click_text("24 more", false, |ui, cx| panel.ui(ui, cx));
        let text = h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("v6") && !text.contains("24 more"), "{text}");
        assert_eq!(visible_rows(&[Row::Sym(0); 7], true, false).len(), 7, "a filter shows every match");
    }

    #[test]
    fn globl_typos_add_a_note() {
        let mut h = harness_for(".globl mian\n.text\nmain:\n    li $v0, 10\n    syscall\n");
        let mut panel = SymbolsPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("entry point \u{b7} not .globl (line 1 says mian)"), "{text}");
    }

    #[test]
    fn clicks_route_by_segment() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = SymbolsPanel::new();
        h.frames(3, |ui, cx| panel.ui(ui, cx));

        // Data label: the listing's .data view.
        h.click_text("msg", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.actions, vec![Action::ShowInText(DATA_BASE)]);
        assert_eq!(h.nav.listing_segment, Some(ListingSegment::Data));
        assert_eq!(panel.selected.as_deref(), Some("msg"));
        h.actions.clear();
        h.nav.listing_segment = None;

        // Code label, double-clicked: shown in the listing, then its definition opened.
        h.click_text("loop", true, |ui, cx| panel.ui(ui, cx));
        assert_eq!(
            h.actions,
            vec![Action::ShowInText(TEXT_BASE + 20), Action::GotoSource(SourceLoc::new(0, 9))],
            "{:?}",
            h.actions
        );
        assert_eq!(h.nav.listing_segment, None);
        h.actions.clear();

        // Shift+click: Memory once running, else the note.
        let program = h.machine.program.clone().unwrap();
        let main = program.symbols.iter().position(|s| s.name == "main").unwrap();
        let mut pending = vec![RowEvent::Click { sym: main, shift: true }];
        h.frames(1, |ui, cx| {
            for event in pending.drain(..) {
                panel.apply(event, ui, cx);
            }
        });
        assert_eq!(h.actions, vec![Action::ShowInMemory(TEXT_BASE)]);
        h.actions.clear();
        h.machine.status = Status::Idle;
        let mut pending = vec![
            RowEvent::Click { sym: main, shift: true },
            RowEvent::Click { sym: usize::MAX, shift: false },
            RowEvent::ShowInMemory(DATA_BASE),
            RowEvent::GotoSource(SourceLoc::new(0, 2)),
            RowEvent::Copy("msg".into()),
        ];
        h.frames(1, |ui, cx| {
            for event in pending.drain(..) {
                panel.apply(event, ui, cx);
            }
        });
        assert_eq!(
            h.actions,
            vec![
                Action::Note(NoteKind::Info, SHIFT_IDLE_NOTE.to_string()),
                Action::ShowInMemory(DATA_BASE),
                Action::GotoSource(SourceLoc::new(0, 2)),
            ]
        );
    }

    /// Right-click the first painted text containing `needle` (the shared
    /// harness only clicks with the primary button), at the harness's 500 × 900.
    fn right_click(h: &mut Harness, needle: &str, mut draw: impl FnMut(&mut Ui, &mut PanelCtx)) {
        let pos = h.text_rect(needle).unwrap_or_else(|| panic!("no painted text contains {needle:?}")).center();
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let ctx = h.ctx.clone();
        for events in [vec![egui::Event::PointerMoved(pos)], vec![button(true)], vec![button(false)], vec![]] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 900.0))),
                events,
                // egui's clock stays where the harness left it (it must not run ahead of it).
                predicted_dt: 0.0,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let mut cx = h.t.cx();
                draw(ui, &mut cx);
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn the_row_menu_offers_the_variables_items() {
        let mut h = Harness::new(loaded_machine(sample_program())).with_screen_size(500.0, 900.0);
        let mut panel = SymbolsPanel::new();
        h.frames(3, |ui, cx| panel.ui(ui, cx));

        // A data label: no Show in Text Segment; Copy value since it has an initial value.
        right_click(&mut h, "msg", |ui, cx| panel.ui(ui, cx));
        let text = h.frames(1, |ui, cx| panel.ui(ui, cx));
        for expected in [
            "msg  0x10010000",
            "Show in Memory",
            "Go to definition (line 2)",
            "Copy name",
            "Copy address",
            "Copy value",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        assert!(!text.contains("Show in Text Segment"), "{text}");
        h.click_text("Go to definition", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.actions, vec![Action::GotoSource(SourceLoc::new(0, 2))]);
        h.actions.clear();

        // A code label: Show in Text Segment, no Copy value.
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        right_click(&mut h, "handler", |ui, cx| panel.ui(ui, cx));
        let text = h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("handler  0x80000180") && text.contains("Show in Text Segment"), "{text}");
        assert!(!text.contains("Copy value"), "{text}");
        h.click_text("Show in Text Segment", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.actions, vec![Action::ShowInText(0x8000_0180)]);
        h.actions.clear();

        // Show in Memory is greyed (not hidden) while the program is idle.
        h.machine.status = Status::Idle;
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        right_click(&mut h, "msg", |ui, cx| panel.ui(ui, cx));
        h.frames(1, |ui, cx| panel.ui(ui, cx));
        h.click_text("Show in Memory", false, |ui, cx| panel.ui(ui, cx));
        assert!(h.actions.is_empty(), "{:?}", h.actions);
    }

    /// A program with variables of several kinds, laid out by hand as the assembler would.
    fn variables_program() -> Program {
        let mut p = sample_program();
        let d = DATA_BASE + 8;
        let item = |addr, kind, size, label: &str| DataItem {
            addr,
            kind,
            size,
            labels: vec![label.to_string()],
            loc: SourceLoc::new(0, 3),
        };
        let mut bytes = Vec::new();
        for v in [3i32, -1, 2, 0] {
            bytes.extend(v.to_le_bytes());
        }
        bytes.extend(0.1f64.to_le_bytes());
        p.data.push(mips_core::program::DataChunk { addr: d, bytes });
        p.data_items.push(item(d, DataKind::Word, 12, "arr"));
        p.data_items.push(item(d + 12, DataKind::Space, 4, "pad"));
        p.data_items.push(item(d + 16, DataKind::Double, 8, "tenth"));
        let sym = |name: &str, addr| Symbol { name: name.into(), addr, global: false, loc: SourceLoc::new(0, 3) };
        p.symbols.push(sym("arr", d));
        p.symbols.push(sym("pad", d + 12));
        p.symbols.push(sym("tenth", d + 16));
        p.symbols.sort_by_key(|s| s.addr);
        p
    }

    #[test]
    fn variables_show_their_initial_values() {
        let mut h = Harness::new(loaded_machine(variables_program()));
        let mut panel = SymbolsPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        for expected in [".word \u{d7}3", "3, -1, 2", ".double", "0.1", ".space 4", "(zeros)"] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        // A data label with no declaration has no value.
        let mut p = sample_program();
        p.data_items.clear();
        let mut h = Harness::new(loaded_machine(p));
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("msg") && text.contains("label") && text.contains("\u{2014}"), "{text}");
    }

    #[test]
    fn the_selected_row_is_hot_and_names_are_cut() {
        let mut p = sample_program();
        p.symbols[3].name = "input_array_of_unsorted_student_scores_for_lab7".into();
        p.data_items[0].labels = vec![p.symbols[3].name.clone()];
        let mut h = Harness::new(loaded_machine(p)).with_screen_size(500.0, 700.0);
        let mut panel = SymbolsPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("input_array"), "{text}");
        let text = h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains(FOOTER_TRUNCATED), "{text}");
        h.click_text("input_array", false, |ui, cx| panel.ui(ui, cx));
        assert!(panel.selected.as_deref().is_some_and(|n| n.starts_with("input_array")));
    }

    /// Apply `theme` to the harness's context.
    pub(crate) fn use_theme(h: &Harness, theme: ThemeChoice) {
        let d = crate::settings::Settings::default();
        crate::appearance::apply(
            &h.ctx,
            crate::appearance::StyleKey { theme, body: d.font_size, mono: d.code_font_size },
        );
    }

    /// One more frame of `draw` at 500 × 900, audited for readability.
    pub(crate) fn assert_frame_readable(h: &mut Harness, mut draw: impl FnMut(&mut Ui, &mut PanelCtx)) {
        let ctx = h.ctx.clone();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 900.0))),
            predicted_dt: 0.0,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = h.t.cx();
            draw(ui, &mut cx);
        });
        output.textures_delta.clear();
        crate::panels::testing::audit::assert_readable(&ctx, &output);
    }

    pub(crate) const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

    #[test]
    fn readable_in_three_themes() {
        for theme in THEMES {
            for src in [
                FACT.to_string(),
                FACT.replace(
                    "    jal  fact
ask:",
                    "    jal  fac
ask:",
                ),
            ] {
                let mut h = harness_for(&src);
                use_theme(&h, theme);
                let mut panel = SymbolsPanel::new();
                h.frames(3, |ui, cx| panel.ui(ui, cx));
                h.click_text("s_title", false, |ui, cx| panel.ui(ui, cx));
                assert_eq!(theme::palette_ctx(&h.ctx).id, theme_id(theme));
                assert_frame_readable(&mut h, |ui, cx| panel.ui(ui, cx));
            }
        }
    }

    fn theme_id(t: ThemeChoice) -> ThemeId {
        match t {
            ThemeChoice::Phosphor => ThemeId::Phosphor,
            ThemeChoice::Dark | ThemeChoice::System => ThemeId::Dark,
            ThemeChoice::Light => ThemeId::Light,
        }
    }

    /// R61: at no width does the footer's trailing ◆ wrap onto a line of its own.
    #[test]
    fn the_footer_diamond_never_wraps_alone() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            for width in (180..760).step_by(3) {
                let (laid, _) = footer_layout(ui, FOOTER, Color32::GRAY, width as f32);
                let (rect, _, _) = *laid.icons.last().expect("the ◆ is painted");
                let row = laid.galley.rows.iter().find(|r| r.rect().y_range().contains(rect.center().y));
                let words: String = row.expect("the ◆'s row").row.glyphs.iter().map(|g| g.chr).collect();
                assert!(words.contains("marked"), "width {width}: the ◆ row is {words:?}");
            }
        });
        out.textures_delta.clear();
    }

    #[test]
    fn every_glyph_renders() {
        let h = Harness::new(Machine::new(MachineConfig::default()));
        let ctx = h.ctx.clone();
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        let strings = [
            FOOTER,
            FOOTER_TRUNCATED,
            FAILED_NOTICE,
            COPY_VALUE_TIP,
            "Filter symbols\u{2026}",
            &sort_chip_text(SortKey::Address),
            &section_head("DATA", 61, ".data", DATA_BASE),
            "\u{2026} 294 more \u{2014}\u{2014}\u{2014} .word \u{d7}13 called \u{d7}3 (recursive) \u{25c6} main",
            &refs::globl_note(11, "mian"),
        ]
        .concat();
        // ⇧ is painted by the footer itself (paint_shift).
        let painted_here = |c: char| wb::icons::glyph_icon(c).is_some() || c == '\u{21e7}';
        let missing = text::missing_glyphs(&ctx, &egui::FontFamily::Proportional, &strings);
        let painted: Vec<char> = missing.iter().copied().filter(|&c| painted_here(c)).collect();
        assert_eq!(missing, painted, "glyphs neither in the font nor painted");
        let mono = text::missing_glyphs(&ctx, &egui::FontFamily::Monospace, &strings);
        for c in mono {
            assert!(painted_here(c) || !missing.contains(&c), "{c:?} is in neither font");
        }
    }
}
