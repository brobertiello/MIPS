//! Run Variables tab (RB §8): the program's data labels shown as they were
//! declared, with the values that are in memory now.
//!
//! The rows come from [`vars::variables`] (one per data label with a
//! declaration) and their values from [`vars::run_summary_as`]. Values are
//! recomputed once per live snapshot ([`LiveSnapshot`], keyed by
//! `run_view.snapshot_gen`) and, while paused, whenever memory changed.
//! Watching a variable and its "Show as" format are per label and last for
//! the session.

#[cfg(test)]
mod narrow_tests;
#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

use super::live::LiveSnapshot;
use super::memory::table::live_badge;
use super::symbols::COPY_VALUE_TIP;
use super::symbols::vars::{self, RunValue, ShowAs, Variable};
use super::{Action, PanelCtx, TabBadge};
use crate::run_loop::group_thousands;
use crate::theme::{Palette, palette};
use crate::wb::input::{Field, FieldState, text_field_h};
use crate::wb::menu::{self, MenuItem};
use crate::wb::metrics::text_w;
use crate::wb::table::{RowState, dashed_rule, row_ink};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{Icon, Tone, TypeRole, icons, metrics};
use eframe::egui::containers::menu::SubMenu;
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CursorIcon, FontId, Id, Key, Layout, Margin, Rect, Response, ScrollArea, Sense, Stroke, Ui,
    UiBuilder, pos2, vec2,
};
use mips_core::Machine;
use mips_core::program::{DataKind, Program, SourceLoc};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// No program is loaded.
pub const EMPTY: &str = "Assemble the program (F3) to see its variables.";
/// The program has no data labels.
pub const NO_LABELS: &str = "This program declares no data labels.";
/// The note next to the filter field.
pub const NOTE: &str = "data labels shown as declared \u{b7} values are live";
/// The footer line.
pub const FOOTER: &str = "click a row to open it in Memory \u{b7} arrays expand \u{25b8}";
/// The filter field's placeholder.
pub const FILTER_HINT: &str = "Filter labels\u{2026}";
/// The filter field's tooltip.
pub const FILTER_TIP: &str = "Show only labels whose name contains this text. Start with 0x to search by address, \
     or type a directive (.word, .asciiz, …) to list the variables it declared.";
/// Why "Show as" is greyed for a variable that holds no integers.
pub const SHOW_AS_DISABLED: &str = "Only integer variables (.word, .half, .byte) can be shown another way.";
/// Elements an expanded array lists before the "more" row.
pub const EXPAND_LIMIT: u32 = 256;
/// Elements a value's tooltip lists.
const TOOLTIP_ELEMENTS: usize = 64;
/// Characters of the whole value in a tooltip.
const TOOLTIP_CHARS: usize = 400;
/// Characters of the value Copy value puts on the clipboard (1 MiB).
const COPY_CHARS: usize = 1 << 20;
/// Board px of the columns: name, type, address (the value takes the rest).
const NAME_W: f32 = 100.0;
const TYPE_W: f32 = 88.0;
const ADDR_W: f32 = 68.0;
/// The value column never gets narrower than this (board px).
const VALUE_MIN_W: f32 = 80.0;
/// The value column keeps this width while name and type can still shrink (board px).
const VALUE_PREF_W: f32 = 160.0;
/// How far name and type shrink before the value gives way.
const NAME_TYPE_MIN: f32 = 0.6;
/// Seconds after the double-click delay a waiting click still opens Memory
/// (a click the tab could not act on in time, because it was hidden, is dropped).
const STALE_CLICK: f64 = 1.0;

/// "No labels match “{query}”."
pub fn no_match(query: &str) -> String {
    format!("No labels match \u{201c}{}\u{201d}.", query.trim())
}

/// "{total} labels · showing {n}" (while a filter is typed).
pub fn filtered_note(total: usize, shown: usize) -> String {
    format!("{} labels \u{b7} showing {}", group_thousands(total as u64), group_thousands(shown as u64))
}

/// "… {n} more — open in Memory" under the first [`EXPAND_LIMIT`] elements.
pub fn more_text(hidden: u32) -> String {
    format!("\u{2026} {} more \u{2014} open in Memory", group_thousands(u64::from(hidden)))
}

/// One data label of the program.
#[derive(Clone, Debug)]
struct Var {
    name: String,
    loc: SourceLoc,
    var: Variable,
    type_text: String,
}

/// The variables of one program.
#[derive(Clone, Debug)]
struct Model {
    program: Arc<Program>,
    vars: Vec<Var>,
}

impl Model {
    fn new(program: Arc<Program>) -> Self {
        let vars = program
            .symbols
            .iter()
            .zip(vars::variables(&program))
            .filter_map(|(sym, var)| {
                let var = var?;
                Some(Var { name: sym.name.clone(), loc: sym.loc, type_text: var.type_text(), var })
            })
            .collect();
        Self { program, vars }
    }
}

/// The listed elements of an expanded array.
#[derive(Clone, Debug)]
struct Elements {
    count: u32,
    /// Address and text of the first [`EXPAND_LIMIT`] elements.
    rows: Vec<(u32, String)>,
    /// Address of the first element not listed.
    next: u32,
}

/// Everything the rows show, computed once per snapshot.
#[derive(Clone, Debug, Default)]
struct Snapshot {
    values: Vec<RunValue>,
    changed: Vec<bool>,
    /// Integer arrays (and `.space` words) can be shown as hex or char.
    integers: Vec<bool>,
    elements: HashMap<usize, Elements>,
}

/// What a snapshot was computed from, besides the snapshot generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SnapKey {
    program: usize,
    /// While paused: memory generation and instruction count (so values follow edits at once).
    state: Option<(u64, u64)>,
    max_chars: usize,
    highlight: bool,
    /// Hash of the per-label formats and the expanded rows.
    view: u64,
}

/// One row of the table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Row {
    /// A variable (index into the model).
    Var(usize),
    /// Element `k` of an expanded variable.
    Elem(usize, u32),
    /// The "… n more — open in Memory" row of an expanded variable.
    More(usize),
}

/// What a frame's clicks and menus ask for, applied after drawing.
#[derive(Clone, Debug, PartialEq)]
enum Event {
    /// A click on a variable row: select it, then open it in Memory unless a double-click follows.
    Click(usize),
    Toggle(usize),
    GotoSource(SourceLoc),
    ShowInMemory(u32),
    Copy(String),
    Watch(String),
    ShowAs(String, ShowAs),
}

/// The Variables tab of the Run dock.
#[derive(Default)]
pub struct VariablesPanel {
    query: String,
    /// Name of the selected variable.
    selected: Option<String>,
    expanded: BTreeSet<String>,
    watched: BTreeSet<String>,
    show_as: BTreeMap<String, ShowAs>,
    model: Option<Model>,
    snapshot: LiveSnapshot<Snapshot>,
    snap_key: Option<SnapKey>,
    /// A click waiting to become "Show in Memory" (address, time) unless a double-click follows.
    pending: Option<(u32, f64)>,
    /// Where the tab was drawn in the last frame (shots crop to it).
    #[cfg(test)]
    shown: Option<Rect>,
}

impl std::fmt::Debug for VariablesPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VariablesPanel")
            .field("query", &self.query)
            .field("selected", &self.selected)
            .field("expanded", &self.expanded)
            .field("watched", &self.watched)
            .field("show_as", &self.show_as)
            .finish_non_exhaustive()
    }
}

/// Column edges: name, type, value, address, right end.
fn columns(ui: &Ui, rect: Rect) -> [f32; 5] {
    let s = metrics(ui).s;
    let w = |px| text_w(ui, px, true);
    let addr = w(ADDR_W);
    let (mut name, mut ty) = (w(NAME_W), w(TYPE_W));
    // Name and type give way first (down to NAME_TYPE_MIN of their width) so
    // the value keeps VALUE_PREF_W; then the value shrinks to VALUE_MIN_W,
    // and below that name and type shrink further (R67, RB §12).
    let room = (rect.width() - addr).max(0.0);
    let pref = VALUE_PREF_W * s;
    if name + ty + pref > room {
        let k = ((room - pref) / (name + ty)).clamp(NAME_TYPE_MIN, 1.0);
        name *= k;
        ty *= k;
    }
    let value_min = VALUE_MIN_W * s;
    if name + ty + value_min > room {
        let k = (room - value_min).max(0.0) / (name + ty);
        name *= k;
        ty *= k;
    }
    let l = rect.left();
    [l, l + name, l + name + ty, rect.right() - addr, rect.right()]
}

/// A filter matches a label's name (case-insensitive), its address (`0x…`)
/// or its directive (`.word`), as in Labels & Variables.
fn matches(var: &Var, addr: u32, query: &str) -> bool {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() || var.name.to_ascii_lowercase().contains(&q) {
        return true;
    }
    if q.starts_with('.') {
        return var.type_text.to_ascii_lowercase().starts_with(&q);
    }
    match q.strip_prefix("0x") {
        Some(digits) if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_hexdigit()) => {
            format!("{addr:08x}").contains(digits)
        }
        _ => false,
    }
}

/// The variables matching `query`, watched ones first (each group in address order).
fn order(model: &Model, watched: &BTreeSet<String>, query: &str) -> Vec<usize> {
    let (pinned, rest): (Vec<usize>, Vec<usize>) = (0..model.vars.len())
        .filter(|&i| matches(&model.vars[i], model.vars[i].var.addr, query))
        .partition(|&i| watched.contains(&model.vars[i].name));
    pinned.into_iter().chain(rest).collect()
}

/// The table's rows: [`order`], each variable followed by its elements when expanded.
fn rows_of(model: &Model, watched: &BTreeSet<String>, query: &str, snap: &Snapshot) -> Vec<Row> {
    let mut rows = Vec::new();
    for i in order(model, watched, query) {
        rows.push(Row::Var(i));
        if let Some(e) = snap.elements.get(&i) {
            rows.extend((0..e.rows.len() as u32).map(|k| Row::Elem(i, k)));
            if e.count > e.rows.len() as u32 {
                rows.push(Row::More(i));
            }
        }
    }
    rows
}

fn hash_of(value: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    value.hash(&mut h);
    h.finish()
}

impl VariablesPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the variable named `name` is watched (pinned at the top).
    #[cfg(test)]
    pub fn is_watched(&self, name: &str) -> bool {
        self.watched.contains(name)
    }

    /// How the variable named `name` shows its integers.
    #[cfg(test)]
    pub fn show_as(&self, name: &str) -> ShowAs {
        self.show_as.get(name).copied().unwrap_or_default()
    }

    /// Whether the variable named `name` lists its elements.
    #[cfg(test)]
    pub fn is_expanded(&self, name: &str) -> bool {
        self.expanded.contains(name)
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let s = metrics(ui).s;
        let outer = ui.available_rect_before_wrap();
        #[cfg(test)]
        {
            self.shown = Some(outer);
        }
        self.flush_pending(ui, cx);
        let inner = outer.shrink2(vec2(12.0 * s, 8.0 * s));
        let events = ui
            .scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)), |ui| {
                ui.spacing_mut().item_spacing = vec2(8.0 * s, 6.0 * s);
                ui.set_min_size(inner.size());
                let Some(program) = cx.machine.program.clone() else {
                    text::label_with_glyphs(ui, TypeRole::Ui, EMPTY, palette(ui).muted);
                    return Vec::new();
                };
                if !self.model.as_ref().is_some_and(|m| Arc::ptr_eq(&m.program, &program)) {
                    self.model = Some(Model::new(program));
                    self.snap_key = None;
                }
                ui.push_id("variables", |ui| self.body(ui, cx)).inner
            })
            .inner;
        for event in events {
            self.apply(event, ui, cx);
        }
        if ui.rect_contains_pointer(outer) && !ui.ctx().egui_wants_keyboard_input() {
            self.keys(ui, cx.machine);
        }
    }

    /// Send the "Show in Memory" of a single click once no double-click can follow.
    fn flush_pending(&mut self, ui: &Ui, cx: &mut PanelCtx) {
        let Some((addr, at)) = self.pending else { return };
        let delay = ui.ctx().options(|o| o.input_options.max_double_click_delay);
        let left = at + delay - ui.input(|i| i.time);
        if left <= -STALE_CLICK {
            // The tab was hidden before the click could act: drop it rather
            // than open Memory long after the click.
            self.pending = None;
        } else if left <= 0.0 {
            self.pending = None;
            cx.act(Action::ShowInMemory(addr));
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(left));
        }
    }

    /// Recompute the values when the snapshot (or, while paused, memory) changed.
    fn update_snapshot(&mut self, cx: &PanelCtx, max_chars: usize) {
        let Some(model) = &self.model else { return };
        let live = cx.run_view.live;
        let key = SnapKey {
            program: Arc::as_ptr(&model.program) as usize,
            state: (!live).then(|| (cx.machine.mem.generation(), cx.machine.stats.instructions)),
            max_chars,
            highlight: cx.settings.highlight_changes,
            view: hash_of((&self.show_as, &self.expanded)),
        };
        if self.snap_key != Some(key) {
            self.snapshot.invalidate();
            self.snap_key = Some(key);
        }
        let (show_as, expanded) = (&self.show_as, &self.expanded);
        let recent = &cx.run.recent_writes;
        self.snapshot.get_or_update(cx.run_view.snapshot_gen, || {
            compute(model, &*cx.machine, recent, key.highlight, max_chars, show_as, expanded)
        });
    }

    fn body(&mut self, ui: &mut Ui, cx: &mut PanelCtx) -> Vec<Event> {
        let p = palette(ui);
        let s = metrics(ui).s;
        if self.model.as_ref().is_none_or(|m| m.vars.is_empty()) {
            text::label_with_glyphs(ui, TypeRole::Ui, NO_LABELS, p.muted);
            return Vec::new();
        }
        let width = ui.available_width();
        let table = Rect::from_min_size(ui.cursor().min, vec2(width, 1.0));
        let edges = columns(ui, table);
        let mono = text::font(ui, TypeRole::Values);
        let char_w = ui.fonts_mut(|f| f.glyph_width(&mono, '0')).max(1.0);
        let max_chars = ((edges[3] - edges[2] - 6.0 * s) / char_w).floor().max(8.0) as usize;
        self.update_snapshot(cx, max_chars);
        let note = match &self.model {
            Some(model) if !self.query.trim().is_empty() => {
                filtered_note(model.vars.len(), order(model, &self.watched, &self.query).len())
            }
            _ => NOTE.to_string(),
        };
        self.filter_row(ui, &note);
        let snap: &Snapshot = self.snapshot.get_or_update(cx.run_view.snapshot_gen, Snapshot::default);
        let model = self.model.as_ref().expect("a model");
        let rows = rows_of(model, &self.watched, &self.query, snap);
        if rows.is_empty() {
            text::label_with_glyphs(ui, TypeRole::Ui, &no_match(&self.query), p.muted);
            return Vec::new();
        }
        let row_h = (24.0 * s).max(mono.size + 8.0).round();
        header(ui, &edges, row_h);

        let footer = text::glyph_text(
            ui,
            TypeRole::Caption,
            FOOTER,
            Color32::PLACEHOLDER,
            TextWrapping::truncate_at_width(width.max(1.0)),
        );
        let footer_h = footer.size().y;
        let bottom = ui.max_rect().bottom();
        let max_h = (bottom - footer_h - 6.0 * s - ui.cursor().top()).max(row_h);
        let dc = DrawCtx {
            model,
            snap,
            machine: &*cx.machine,
            selected: self.selected.as_deref(),
            watched: &self.watched,
            expanded: &self.expanded,
            show_as: &self.show_as,
            edges,
            pal: p,
            s,
        };
        let mut events = Vec::new();
        ScrollArea::vertical().id_salt("variables-rows").auto_shrink([false, true]).max_height(max_h).show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            let total_h = row_h * rows.len() as f32;
            let (all, _) = ui.allocate_exact_size(vec2(ui.available_width(), total_h), Sense::hover());
            let clip = ui.clip_rect();
            let first = (((clip.top() - all.top()) / row_h).floor().max(0.0) as usize).min(rows.len());
            let last = (((clip.bottom() - all.top()) / row_h).ceil().max(0.0) as usize + 1).min(rows.len());
            for (i, row) in rows.iter().enumerate().take(last).skip(first) {
                let rect =
                    Rect::from_min_size(pos2(all.left(), all.top() + row_h * i as f32), vec2(all.width(), row_h));
                draw_row(ui, &dc, *row, rect, &mut events);
            }
        });
        let y = (bottom - footer_h).max(ui.cursor().top());
        let rect = Rect::from_min_size(pos2(ui.max_rect().left(), y), vec2(width, footer_h));
        ui.allocate_rect(Rect::from_min_max(pos2(rect.left(), ui.cursor().top()), rect.max), Sense::hover());
        footer.paint(ui.painter(), rect.min, p.muted);
        if !events.is_empty() {
            ui.ctx().request_repaint();
        }
        events
    }

    /// The filter field (160 × 24) and the note to its right.
    fn filter_row(&mut self, ui: &mut Ui, note: &str) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let h = 24.0 * s;
        let width = ui.available_width();
        let (row, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
        let field_w = text_w(ui, 160.0, false).min(width * 0.6).max(40.0);
        let field_rect = Rect::from_min_size(row.min, vec2(field_w, h));
        let mut child = ui.new_child(UiBuilder::new().max_rect(field_rect).id_salt("variables-filter"));
        let field = Field {
            text: &mut self.query,
            id_salt: Id::new("variables-filter-field"),
            width: Some(field_w),
            hint: FILTER_HINT,
            state: FieldState::Normal,
            role: TypeRole::Ui,
        };
        text_field_h(&mut child, field, 24.0).on_hover_text(FILTER_TIP);
        let x = field_rect.right() + 8.0 * s;
        let room = row.right() - x;
        if room > 8.0 {
            let laid = text::glyph_text(ui, TypeRole::Ui, note, p.muted, TextWrapping::truncate_at_width(room));
            let pos = pos2(x, row.center().y - laid.size().y / 2.0);
            let rect = Rect::from_min_size(pos, laid.size());
            laid.paint(ui.painter(), pos, p.muted);
            if laid.galley.elided {
                ui.interact(rect, Id::new("variables-note"), Sense::hover()).on_hover_text(note);
            }
        }
    }

    fn apply(&mut self, event: Event, ui: &Ui, cx: &mut PanelCtx) {
        let Some(model) = &self.model else { return };
        match event {
            Event::Click(i) => {
                let v = &model.vars[i];
                self.selected = Some(v.name.clone());
                self.pending = Some((v.var.addr, ui.input(|i| i.time)));
                ui.ctx().request_repaint();
            }
            Event::Toggle(i) => {
                let name = model.vars[i].name.clone();
                self.selected = Some(name.clone());
                if !self.expanded.remove(&name) {
                    self.expanded.insert(name);
                }
            }
            Event::GotoSource(loc) => {
                self.pending = None;
                cx.act(Action::GotoSource(loc));
            }
            Event::ShowInMemory(addr) => {
                self.pending = None;
                cx.act(Action::ShowInMemory(addr));
            }
            Event::Copy(text) => ui.ctx().copy_text(text),
            Event::Watch(name) => {
                if !self.watched.remove(&name) {
                    self.watched.insert(name);
                }
            }
            Event::ShowAs(name, show) => {
                if show == ShowAs::Signed {
                    self.show_as.remove(&name);
                } else {
                    self.show_as.insert(name, show);
                }
            }
        }
    }

    /// Right expands the selected array, Left collapses it; Up and Down move the selection.
    fn keys(&mut self, ui: &Ui, machine: &Machine) {
        let Some(model) = &self.model else { return };
        let (right, left, up, down) = ui.input(|i| {
            (
                i.key_pressed(Key::ArrowRight),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowDown),
            )
        });
        if !(right || left || up || down) {
            return;
        }
        let Some(name) = self.selected.clone() else { return };
        let Some(i) = model.vars.iter().position(|v| v.name == name) else { return };
        if right {
            let peek = |a: u32| machine.mem.peek_u8(a);
            if vars::array_shape(&model.vars[i].var, &peek).is_some() {
                self.expanded.insert(name);
            }
        } else if left {
            self.expanded.remove(&name);
        } else {
            let order = order(model, &self.watched, &self.query);
            if let Some(at) = order.iter().position(|&k| k == i) {
                let next = if up { at.checked_sub(1) } else { Some(at + 1).filter(|&n| n < order.len()) };
                if let Some(n) = next {
                    self.selected = Some(model.vars[order[n]].name.clone());
                }
            }
        }
        ui.ctx().request_repaint();
    }

    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// "● live snapshot" in the tab bar while the program runs live (RB §2.3).
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        if cx.run_view.live {
            live_badge(ui);
        }
    }
}

/// Values, change marks and expanded elements of every variable.
fn compute(
    model: &Model,
    machine: &Machine,
    recent: &HashSet<u32>,
    highlight: bool,
    max_chars: usize,
    show_as: &BTreeMap<String, ShowAs>,
    expanded: &BTreeSet<String>,
) -> Snapshot {
    let peek = |a: u32| machine.mem.peek_u8(a);
    let symbols = &model.program.symbols;
    let last: HashSet<u32> = machine.last_writes.iter().copied().collect();
    let mut snap = Snapshot::default();
    for (i, v) in model.vars.iter().enumerate() {
        let show = show_as.get(&v.name).copied().unwrap_or_default();
        let (addr, size) = (v.var.addr, v.var.size);
        let value = vars::run_summary_as(&v.var, &peek, symbols, max_chars, show);
        // A `.space` area is an array (of words) exactly when its value reads as one.
        let space = matches!(v.var.kind, DataKind::Space | DataKind::Extern);
        snap.integers.push(vars::is_integer(v.var.kind) || (space && value.expandable));
        snap.changed.push(highlight && (vars::any_written(addr, size, recent) || vars::any_written(addr, size, &last)));
        let expand = expanded.contains(&v.name) && value.expandable;
        snap.values.push(value);
        if !expand {
            continue;
        }
        if let Some((kind, count)) = vars::array_shape(&v.var, &peek) {
            let size = kind.element_size();
            let shown = count.min(EXPAND_LIMIT);
            let rows = (0..shown)
                .map(|k| {
                    let a = addr.wrapping_add(size * k);
                    (a, vars::run_element_text(kind, a, &peek, symbols, show, false))
                })
                .collect();
            snap.elements.insert(i, Elements { count, rows, next: addr.wrapping_add(size * shown) });
        }
    }
    snap
}

/// Everything the rows of one frame need.
struct DrawCtx<'a> {
    model: &'a Model,
    snap: &'a Snapshot,
    machine: &'a Machine,
    selected: Option<&'a str>,
    watched: &'a BTreeSet<String>,
    expanded: &'a BTreeSet<String>,
    show_as: &'a BTreeMap<String, ShowAs>,
    edges: [f32; 5],
    pal: Palette,
    s: f32,
}

/// The header row: name, type, value, address (Sans 600, muted).
fn header(ui: &mut Ui, edges: &[f32; 5], row_h: f32) {
    let p = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
    let font = text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold);
    for (k, title) in ["name", "type", "value", "address"].into_iter().enumerate() {
        let room = (edges[k + 1] - edges[k]).max(1.0);
        let laid = cell(ui, &[(title, text::format_with(font.clone(), TypeRole::Ui, p.muted))], room);
        laid.paint(ui.painter(), pos2(edges[k], rect.center().y - laid.size().y / 2.0), p.muted);
    }
}

/// Text cut with "…" to `room`.
fn cell(ui: &Ui, runs: &[(&str, TextFormat)], room: f32) -> GlyphText {
    text::layout_glyphs(ui.ctx(), runs, TextWrapping::truncate_at_width(room.max(1.0)))
}

/// Mono text in the Values role.
fn mono(ui: &Ui, weight: Weight, color: Color32) -> TextFormat {
    text::format_with(text::font_weighted(ui, TypeRole::Values, weight), TypeRole::Mono, color)
}

/// Draw one row and collect what its clicks and menu ask for.
fn draw_row(ui: &mut Ui, dc: &DrawCtx, row: Row, rect: Rect, events: &mut Vec<Event>) {
    let p = &dc.pal;
    let painter = ui.painter().clone();
    dashed_rule(&painter, rect.top() + 0.5, rect.x_range(), p.dashed);
    match row {
        Row::Var(i) => var_row(ui, dc, i, rect, events),
        Row::Elem(i, k) => {
            let Some(e) = dc.snap.elements.get(&i) else { return };
            let Some((addr, value)) = e.rows.get(k as usize) else { return };
            let response = ui.interact(rect, Id::new(("variables-elem", i, k)), Sense::click());
            if response.hovered() {
                painter.rect_filled(rect.shrink2(vec2(0.0, 0.5)), 0.0, p.raised);
            }
            let cy = rect.center().y;
            let indent = 12.0 * dc.s;
            let index = format!("[{k}]");
            let laid = cell(ui, &[(&index, mono(ui, Weight::Regular, p.muted))], dc.edges[2] - dc.edges[0] - indent);
            laid.paint(&painter, pos2(dc.edges[0] + indent, cy - laid.size().y / 2.0), p.muted);
            let room = dc.edges[3] - dc.edges[2] - 6.0 * dc.s;
            let laid = cell(ui, &[(value, mono(ui, Weight::Regular, p.ink))], room);
            laid.paint(&painter, pos2(dc.edges[2], cy - laid.size().y / 2.0), p.ink);
            address_cell(ui, dc, *addr, rect, None);
            if response.double_clicked() {
                events.push(Event::GotoSource(dc.model.vars[i].loc));
            } else if response.clicked() {
                events.push(Event::ShowInMemory(*addr));
            }
            let response = response.on_hover_cursor(CursorIcon::PointingHand);
            if laid.galley.elided {
                response.on_hover_text(value.as_str());
            }
        }
        Row::More(i) => {
            let Some(e) = dc.snap.elements.get(&i) else { return };
            let response = ui.interact(rect, Id::new(("variables-more", i)), Sense::click());
            let text = more_text(e.count - e.rows.len() as u32);
            let indent = 12.0 * dc.s;
            let font = text::font(ui, TypeRole::Ui);
            let format = TextFormat {
                underline: if response.hovered() { Stroke::new(1.0, p.accent) } else { Stroke::NONE },
                ..text::format_with(font, TypeRole::Ui, p.accent)
            };
            let laid = cell(ui, &[(&text, format)], dc.edges[3] - dc.edges[0] - indent);
            laid.paint(&painter, pos2(dc.edges[0] + indent, rect.center().y - laid.size().y / 2.0), p.accent);
            if response.clicked() {
                events.push(Event::ShowInMemory(e.next));
            }
            response.on_hover_cursor(CursorIcon::PointingHand);
        }
    }
}

/// The address column: 8 hex digits, muted (or `ink` on a hot Phosphor fill).
fn address_cell(ui: &Ui, dc: &DrawCtx, addr: u32, rect: Rect, ink: Option<Color32>) {
    let p = &dc.pal;
    let text_ = format!("{addr:08x}");
    let color = ink.unwrap_or(p.muted);
    let room = dc.edges[4] - dc.edges[3];
    let laid = cell(ui, &[(&text_, mono(ui, Weight::Regular, color))], room);
    laid.paint(ui.painter(), pos2(dc.edges[3], rect.center().y - laid.size().y / 2.0), color);
}

/// A variable's row: name (★ when watched), type, value, address.
fn var_row(ui: &mut Ui, dc: &DrawCtx, i: usize, rect: Rect, events: &mut Vec<Event>) {
    let p = &dc.pal;
    let s = dc.s;
    let v = &dc.model.vars[i];
    let Some(value) = dc.snap.values.get(i) else { return };
    let response = ui.interact(rect, Id::new(("variables-row", &v.name)), Sense::click());
    let painter = ui.painter().clone();
    let selected = dc.selected == Some(v.name.as_str());
    if response.hovered() {
        painter.rect_filled(rect.shrink2(vec2(0.0, 0.5)), 0.0, p.raised);
    }
    let cy = rect.center().y;
    let hot = value.hot || dc.snap.changed.get(i).copied().unwrap_or(false);
    let value_rect = Rect::from_min_max(pos2(dc.edges[2], rect.top() + 1.0), pos2(dc.edges[3], rect.bottom()));
    if hot {
        painter.rect_filled(value_rect, 0.0, p.hi_bg);
    }
    // Name and type.
    let pad = 6.0 * s;
    let name = if dc.watched.contains(&v.name) { format!("\u{2605} {}", v.name) } else { v.name.clone() };
    let laid = cell(ui, &[(&name, mono(ui, Weight::SemiBold, p.label))], dc.edges[1] - dc.edges[0] - pad);
    laid.paint(&painter, pos2(dc.edges[0], cy - laid.size().y / 2.0), p.label);
    let ty = cell(ui, &[(&v.type_text, mono(ui, Weight::Regular, p.ink))], dc.edges[2] - dc.edges[1] - pad);
    ty.paint(&painter, pos2(dc.edges[1], cy - ty.size().y / 2.0), p.ink);
    // Value, with its ▸ / ▾ painted at the end.
    let ink = if hot { row_ink(RowState::Hot, p) } else { None };
    let color = ink.unwrap_or(if value.tone == Tone::Warn { p.warn } else { p.ink });
    let expanded = dc.expanded.contains(&v.name) && dc.snap.elements.contains_key(&i);
    let (body, caret) = split_caret(&value.text);
    let caret = match (expanded, caret) {
        (true, _) => Some(Icon::CaretDown),
        (false, true) => Some(Icon::CaretRight),
        _ => None,
    };
    let caret_w = if caret.is_some() { 14.0 * s } else { 0.0 };
    let room = dc.edges[3] - dc.edges[2] - pad - caret_w;
    let laid = value_text(ui, value, body, color, ink.unwrap_or(p.muted), room, s);
    let pos = pos2(dc.edges[2], cy - laid.text.size().y / 2.0);
    laid.paint(&painter, pos, color, ink.unwrap_or(p.border));
    let mut caret_hit = None;
    if let Some(icon) = caret {
        let x = pos.x + laid.text.size().x + 4.0 * s;
        let r = Rect::from_center_size(pos2(x + 4.0 * s, cy), vec2(8.0, 8.0) * s);
        icons::paint(&painter, r, icon, color);
        caret_hit = Some(r.expand(5.0 * s));
    }
    address_cell(ui, dc, v.var.addr, rect, None);
    if selected {
        painter.rect_stroke(rect.shrink(1.0), 0.0, Stroke::new(2.0, p.accent), egui::StrokeKind::Inside);
    }
    // Clicks.
    if response.double_clicked() {
        events.push(Event::GotoSource(v.loc));
    } else if response.clicked() {
        let on_caret = response.interact_pointer_pos().zip(caret_hit).is_some_and(|(at, hit)| hit.contains(at));
        events.push(if on_caret { Event::Toggle(i) } else { Event::Click(i) });
    }
    row_menu(&response, dc, i, events);
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    response.on_hover_ui(|ui| tooltip(ui, dc, i));
}

/// The value text without a trailing " ▸", and whether it had one.
fn split_caret(text_: &str) -> (&str, bool) {
    match text_.strip_suffix(" \u{25b8}") {
        Some(body) => (body, true),
        None => (text_, false),
    }
}

/// A value laid out with its control-byte tokens: each token is set smaller
/// with a little space around it, and boxed when painted.
struct ValueText {
    text: GlyphText,
    /// The token boxes, relative to the text's origin.
    boxes: Vec<Rect>,
}

impl ValueText {
    fn paint(&self, painter: &egui::Painter, pos: egui::Pos2, color: Color32, box_color: Color32) {
        self.text.paint(painter, pos, color);
        for b in &self.boxes {
            painter.rect_stroke(b.translate(pos.to_vec2()), 0.0, Stroke::new(1.0, box_color), egui::StrokeKind::Inside);
        }
    }
}

fn value_text(
    ui: &Ui,
    value: &RunValue,
    body: &str,
    color: Color32,
    token_color: Color32,
    room: f32,
    s: f32,
) -> ValueText {
    let main = mono(ui, Weight::Regular, color);
    let tokens: Vec<_> = value.tokens.iter().filter(|t| t.end <= body.len()).cloned().collect();
    if tokens.is_empty() {
        return ValueText { text: cell(ui, &[(body, main)], room), boxes: Vec::new() };
    }
    let size = main.font_id.size;
    let family = main.font_id.family.clone();
    let token_font = FontId::new(size * 10.5 / 12.0, family.clone());
    // A space this wide on each side: 1 px margin + 3 px padding.
    let unit = ui.fonts_mut(|f| f.glyph_width(&FontId::new(10.0, family.clone()), ' ')).max(0.1);
    let spacer = TextFormat { font_id: FontId::new(10.0 * 4.0 * s / unit, family), ..main.clone() };
    let token = TextFormat { font_id: token_font.clone(), color: token_color, ..main.clone() };
    let mut runs: Vec<(&str, TextFormat)> = Vec::new();
    // Char ranges of the token texts in the laid-out string.
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut chars = 0usize;
    let mut at = 0usize;
    for t in &tokens {
        if t.start > at {
            let plain = &body[at..t.start];
            chars += plain.chars().count();
            runs.push((plain, main.clone()));
        }
        runs.push((" ", spacer.clone()));
        let word = &body[t.clone()];
        spans.push((chars + 1, chars + 1 + word.chars().count()));
        chars += 2 + word.chars().count();
        runs.push((word, token.clone()));
        runs.push((" ", spacer.clone()));
        at = t.end;
    }
    if at < body.len() {
        runs.push((&body[at..], main.clone()));
    }
    let laid = cell(ui, &runs, room);
    let mut boxes = Vec::new();
    if let Some(row) = laid.galley.rows.first() {
        let glyphs = &row.row.glyphs;
        let h = token_font.size + 3.0 * s;
        // When the text is cut, its last glyph is the "…".
        let limit = glyphs.len().saturating_sub(usize::from(laid.galley.elided));
        for &(start, end) in &spans {
            if end > limit {
                break;
            }
            // Centre the box on the token's capitals (cap height ≈ 0.7 em
            // above its baseline), not on the taller row of the value text.
            let cy = row.pos.y + glyphs[start].pos.y - 0.35 * token_font.size;
            let left = row.pos.x + glyphs[start].pos.x - 3.0 * s;
            let right = row.pos.x + glyphs[end - 1].pos.x + glyphs[end - 1].advance_width + 3.0 * s;
            boxes.push(Rect::from_min_max(pos2(left, cy - h / 2.0), pos2(right, cy + h / 2.0)));
        }
    }
    ValueText { text: laid, boxes }
}

/// The row menu (WN §3 Variables row menu): Show in Memory, Go to
/// definition, the Copy items, Watch and Show as.
fn row_menu(response: &Response, dc: &DrawCtx, i: usize, events: &mut Vec<Event>) {
    let s = dc.s;
    let v = &dc.model.vars[i];
    let integers = dc.snap.integers.get(i).copied().unwrap_or(false);
    menu::context_menu(response, 292.0 * s, |ui| {
        menu::title(ui, &format!("{}  0x{:08x}", v.name, v.var.addr));
        if menu::item(ui, MenuItem::new("Show in Memory")).clicked() {
            events.push(Event::ShowInMemory(v.var.addr));
            ui.close();
        }
        let line = group_thousands(u64::from(v.loc.line));
        if menu::item(ui, MenuItem::new(&format!("Go to definition (line {line})"))).clicked() {
            events.push(Event::GotoSource(v.loc));
            ui.close();
        }
        if menu::item(ui, MenuItem::new("Copy name").rule_above(true)).clicked() {
            events.push(Event::Copy(v.name.clone()));
            ui.close();
        }
        if menu::item(ui, MenuItem::new("Copy address")).clicked() {
            events.push(Event::Copy(format!("0x{:08x}", v.var.addr)));
            ui.close();
        }
        if menu::item(ui, MenuItem::new("Copy value").tooltip(COPY_VALUE_TIP)).clicked() {
            let peek = |a: u32| dc.machine.mem.peek_u8(a);
            events.push(Event::Copy(vars::summary(&v.var, &peek, &dc.model.program.symbols, COPY_CHARS)));
            ui.close();
        }
        let watch = if dc.watched.contains(&v.name) { "Stop watching" } else { "Watch this variable" };
        if menu::item(ui, MenuItem::new(watch).rule_above(true)).clicked() {
            events.push(Event::Watch(v.name.clone()));
            ui.close();
        }
        let current = dc.show_as.get(&v.name).copied().unwrap_or_default();
        let item = MenuItem::new("Show as signed / hex / char")
            .submenu(true)
            .enabled(integers)
            .disabled_tooltip(SHOW_AS_DISABLED);
        let row = menu::item(ui, item);
        if integers {
            ui.scope(|ui| {
                ui.spacing_mut().menu_margin = Margin::symmetric(0, 4);
                SubMenu::new().show(ui, &row, |ui| {
                    ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                    ui.set_min_width(140.0 * s);
                    for show in ShowAs::ALL {
                        if menu::item(ui, MenuItem::new(show.label()).check(show == current)).clicked() {
                            events.push(Event::ShowAs(v.name.clone(), show));
                            ui.close();
                        }
                    }
                });
            });
        }
    });
}

/// The row's tooltip: the full name, type and address, the whole value,
/// the first elements, and what the declaration holds.
fn tooltip(ui: &mut Ui, dc: &DrawCtx, i: usize) {
    let p = &dc.pal;
    let v = &dc.model.vars[i];
    ui.set_max_width(440.0);
    let peek = |a: u32| dc.machine.mem.peek_u8(a);
    let symbols = &dc.model.program.symbols;
    let show = dc.show_as.get(&v.name).copied().unwrap_or_default();
    let name = text::layout_glyphs(
        ui.ctx(),
        &[(&v.name, mono(ui, Weight::SemiBold, p.label))],
        TextWrapping::wrap_at_width(440.0),
    );
    let (rect, _) = ui.allocate_exact_size(name.size(), Sense::hover());
    name.paint(ui.painter(), rect.min, p.label);
    ui.label(format!("{} at 0x{:08x}", v.type_text, v.var.addr));
    let whole = vars::run_summary_as(&v.var, &peek, symbols, TOOLTIP_CHARS, show);
    ui.label(egui::RichText::new(&whole.text).font(text::font(ui, TypeRole::Values)));
    if let Some((kind, count)) = vars::array_shape(&v.var, &peek) {
        let shown = (count as usize).min(TOOLTIP_ELEMENTS);
        let size = kind.element_size();
        let lines: Vec<String> = (0..shown as u32)
            .map(|k| {
                let a = v.var.addr.wrapping_add(size * k);
                format!("[{k}]  {}", vars::run_element_text(kind, a, &peek, symbols, show, true))
            })
            .collect();
        let mut listing = lines.join("\n");
        if count as usize > shown {
            listing.push_str(&format!("\n\u{2026} {} more", group_thousands(u64::from(count) - shown as u64)));
        }
        ui.label(egui::RichText::new(listing).font(text::font(ui, TypeRole::ValuesSmall)));
    }
    ui.label(v.var.description());
    ui.weak("Click to open it in Memory; double-click to open its definition.");
}
