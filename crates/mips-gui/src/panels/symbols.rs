//! Labels & Variables: the symbol table of the loaded program.
//!
//! Lists every label with its address, what it names and its defining line.
//! Data labels are shown as *variables*: the directive that declared them
//! (`.word ×3`, `.asciiz`, `.double`, ...) and their **current** value read
//! from memory in that form (`[3, 1, 2]`, `"Hello\n"`, `0.1`), highlighted
//! when the last step / run changed them; the tooltip lists every element.
//! Code labels show their first instruction. The list can be filtered (by
//! name, `0x` address, or a directive such as `.word`) and sorted; clicking
//! a code label shows it in the Text Segment, clicking a data label shows it
//! in the Memory panel, and double-clicking opens its definition.

pub mod refs;
pub mod vars;
pub mod view;

use self::vars::Variable;
use self::view::{KindFilter, SortKey};
use super::text_segment::{empty_state, model};
use super::{Action, PanelCtx};
use crate::format::hex32;
use crate::panels::TabBadge;
use crate::theme::{self, Palette};
use eframe::egui::{self, Align, Label, Layout, RichText, Sense, TextStyle};
use egui_extras::{Column, TableBuilder};
use mips_core::isa::{self, DisasmOptions};
use mips_core::program::{Program, SourceLoc, Symbol};
use mips_core::{Machine, Status};
use std::collections::HashSet;
use std::sync::Arc;

/// Elements listed in a variable's tooltip.
const TOOLTIP_ELEMENTS: usize = 64;

/// Something the user did in the table, applied after drawing.
enum RowEvent {
    /// Click: select and show the label in the Text Segment / Memory.
    Open(usize),
    ShowInText(u32),
    ShowInMemory(u32),
    GotoSource(SourceLoc),
    Copy(String),
}

/// What each label names, worked out once per program.
struct ProgramInfo {
    program: Arc<Program>,
    /// The variable each symbol names (same order as `program.symbols`).
    vars: Arc<Vec<Option<Variable>>>,
    /// Type column text of each symbol.
    types: Arc<Vec<String>>,
}

/// The filtered and sorted rows for one program and set of view options.
struct ViewCache {
    program: Arc<Program>,
    query: String,
    kind: KindFilter,
    sort: SortKey,
    ascending: bool,
    rows: Arc<Vec<usize>>,
}

/// The Labels & Variables panel.
pub struct SymbolsPanel {
    query: String,
    kind: KindFilter,
    sort: SortKey,
    ascending: bool,
    /// Name of the selected label.
    selected: Option<String>,
    info: Option<ProgramInfo>,
    cache: Option<ViewCache>,
}

impl Default for SymbolsPanel {
    fn default() -> Self {
        Self::new()
    }
}

/// Type column text: `code`, the declaring directive, or `label` for a data
/// label with no declaration at its address.
fn type_text(sym: &Symbol, var: Option<&Variable>) -> String {
    match var {
        Some(v) => v.type_text(),
        None if view::is_code(sym) => "code".to_string(),
        None => "label".to_string(),
    }
}

impl SymbolsPanel {
    pub fn new() -> Self {
        Self {
            query: String::new(),
            kind: KindFilter::All,
            sort: SortKey::Address,
            ascending: true,
            selected: None,
            info: None,
            cache: None,
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let pal = theme::palette(ui);
        let program = cx.machine.program.clone();
        let mut rows = None;

        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .id_salt("labels_filter")
                    .hint_text("Filter labels…")
                    .desired_width(150.0),
            )
            .on_hover_text(
                "Show only labels whose name contains this text. Start with 0x to search by address, \
                 or type a directive (.word, .asciiz, ...) to list the variables it declared.",
            );
            if !self.query.is_empty() && ui.small_button("✖").on_hover_text("Clear the filter.").clicked() {
                self.query.clear();
            }
            egui::ComboBox::from_id_salt("labels_kind").selected_text(self.kind.label()).show_ui(ui, |ui| {
                for kind in KindFilter::ALL {
                    ui.selectable_value(&mut self.kind, kind, kind.label());
                }
            });
            if let Some(p) = &program {
                let r = self.rows_for(p);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let total = p.symbols.len();
                    let text = if r.len() == total {
                        format!("{total} labels")
                    } else {
                        format!("{} of {total} labels", r.len())
                    };
                    ui.weak(text);
                });
                rows = Some(r);
            }
        });

        let (Some(program), Some(rows)) = (program, rows) else {
            empty_state(ui, "Assemble the program (F3) to see its labels and variables.");
            return;
        };
        if program.symbols.is_empty() {
            empty_state(
                ui,
                "This program defines no labels. A label is a name followed by a colon, such as main: or loop:",
            );
            return;
        }
        if rows.is_empty() {
            empty_state(ui, &format!("No labels match \"{}\".", self.query.trim()));
            return;
        }

        let pc = (cx.machine.status != Status::Idle).then_some(cx.machine.cpu.pc);
        let vars = self.info.as_ref().map(|i| Arc::clone(&i.vars)).unwrap_or_default();
        let types = self.info.as_ref().map(|i| Arc::clone(&i.types)).unwrap_or_default();
        let table = LabelTable {
            program: &program,
            rows: &rows,
            vars: &vars,
            types: &types,
            machine: &*cx.machine,
            reg_names: cx.settings.reg_names,
            highlight: cx.settings.highlight_changes,
            recent: &cx.run.recent_writes,
            selected: self.selected.as_deref(),
            pc,
            pal,
        };
        let (events, sort_click) = table.show(ui, self.sort, self.ascending);
        if let Some(key) = sort_click {
            if self.sort == key {
                self.ascending = !self.ascending;
            } else {
                self.sort = key;
                self.ascending = true;
            }
        }
        if sort_click.is_some() || !events.is_empty() {
            // The new order / selection (and other panels' reactions) show on the next frame.
            ui.ctx().request_repaint();
        }
        for event in events {
            self.apply(event, &program, ui, cx);
        }
    }

    fn apply(&mut self, event: RowEvent, program: &Program, ui: &egui::Ui, cx: &mut PanelCtx) {
        match event {
            RowEvent::Open(i) => {
                if let Some(sym) = program.symbols.get(i) {
                    self.selected = Some(sym.name.clone());
                    // Code labels are shown as instructions, data labels as memory.
                    cx.act(if view::is_code(sym) {
                        Action::ShowInText(sym.addr)
                    } else {
                        Action::ShowInMemory(sym.addr)
                    });
                }
            }
            RowEvent::ShowInText(addr) => cx.act(Action::ShowInText(addr)),
            RowEvent::ShowInMemory(addr) => cx.act(Action::ShowInMemory(addr)),
            RowEvent::GotoSource(loc) => cx.act(Action::GotoSource(loc)),
            RowEvent::Copy(text) => ui.ctx().copy_text(text),
        }
    }

    /// What every label names, recomputed only for a new program.
    fn info_for(&mut self, program: &Arc<Program>) -> &ProgramInfo {
        if !self.info.as_ref().is_some_and(|i| Arc::ptr_eq(&i.program, program)) {
            let vars = vars::variables(program);
            let types = program.symbols.iter().zip(&vars).map(|(s, v)| type_text(s, v.as_ref())).collect();
            self.info =
                Some(ProgramInfo { program: Arc::clone(program), vars: Arc::new(vars), types: Arc::new(types) });
        }
        self.info.as_ref().expect("just set")
    }

    /// The rows to show, recomputed only when the program or a view option changes.
    fn rows_for(&mut self, program: &Arc<Program>) -> Arc<Vec<usize>> {
        if let Some(c) = &self.cache
            && Arc::ptr_eq(&c.program, program)
            && c.query == self.query
            && c.kind == self.kind
            && c.sort == self.sort
            && c.ascending == self.ascending
        {
            return Arc::clone(&c.rows);
        }
        let types = Arc::clone(&self.info_for(program).types);
        let rows =
            Arc::new(view::build_view(&program.symbols, &types, &self.query, self.kind, self.sort, self.ascending));
        self.cache = Some(ViewCache {
            program: Arc::clone(program),
            query: self.query.clone(),
            kind: self.kind,
            sort: self.sort,
            ascending: self.ascending,
            rows: Arc::clone(&rows),
        });
        rows
    }
}

/// Everything the table needs to draw one frame.
struct LabelTable<'a> {
    program: &'a Program,
    rows: &'a [usize],
    vars: &'a [Option<Variable>],
    types: &'a [String],
    machine: &'a Machine,
    reg_names: bool,
    /// Highlight values written by the last step / run.
    highlight: bool,
    recent: &'a HashSet<u32>,
    selected: Option<&'a str>,
    pc: Option<u32>,
    pal: Palette,
}

/// Columns of the table, in display order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Col {
    Sort(SortKey),
    Value,
}

const COLUMNS: [Col; 7] = [
    Col::Sort(SortKey::Name),
    Col::Sort(SortKey::Address),
    Col::Sort(SortKey::Type),
    Col::Value,
    Col::Sort(SortKey::Segment),
    Col::Sort(SortKey::Global),
    Col::Sort(SortKey::Line),
];

impl LabelTable<'_> {
    fn peek(&self) -> impl Fn(u32) -> u8 + '_ {
        |a| self.machine.mem.peek_u8(a)
    }

    /// Whether the last step / run wrote any byte of `v`.
    fn changed(&self, v: &Variable) -> bool {
        self.highlight
            && (vars::any_written(v.addr, v.size, self.recent)
                || self.machine.last_writes.iter().any(|&a| a >= v.addr && (a as u64) < v.addr as u64 + v.size as u64))
    }

    /// Whether element `[addr, addr + size)` was written by the last step / run.
    fn element_changed(&self, addr: u32, size: u32) -> bool {
        self.highlight
            && (0..size.max(1)).any(|i| {
                let a = addr.wrapping_add(i);
                self.recent.contains(&a) || self.machine.last_writes.contains(&a)
            })
    }

    /// Draw the table; returns the row events and a clicked sort column.
    fn show(&self, ui: &mut egui::Ui, sort: SortKey, ascending: bool) -> (Vec<RowEvent>, Option<SortKey>) {
        let mut events = Vec::new();
        let mut sort_click = None;
        let mono = TextStyle::Monospace.resolve(ui.style());
        let cw = ui.fonts_mut(|f| f.glyph_width(&mono, '0'));
        let row_h =
            (ui.text_style_height(&TextStyle::Monospace).max(ui.text_style_height(&TextStyle::Body)) + 4.0).ceil();
        let pal = &self.pal;

        ui.scope(|ui| {
            // Plain labels must not swallow clicks meant for the row.
            ui.style_mut().interaction.selectable_labels = false;
            TableBuilder::new(ui)
                .id_salt("labels_table")
                .striped(true)
                .sense(Sense::click())
                .auto_shrink([false, false])
                .cell_layout(Layout::left_to_right(Align::Center))
                .column(Column::initial(cw * 14.0).at_least(cw * 6.0).resizable(true).clip(true))
                .column(Column::exact(cw * 10.0 + 6.0).resizable(false))
                .column(Column::initial(cw * 11.0).at_least(cw * 5.0).resizable(true).clip(true))
                .column(Column::remainder().at_least(cw * 12.0).clip(true))
                .column(Column::exact(cw * 7.0 + 6.0).resizable(false))
                .column(Column::exact(cw * 6.0 + 6.0).resizable(false))
                .column(Column::exact(cw * 5.0 + 6.0).resizable(false).clip(true))
                .header(row_h, |mut header| {
                    for col in COLUMNS {
                        let (_, response) = header.col(|ui| match col {
                            Col::Sort(key) => {
                                ui.strong(key.title());
                                if key == sort {
                                    ui.label(RichText::new(if ascending { "▲" } else { "▼" }).monospace().small());
                                }
                            }
                            Col::Value => {
                                ui.strong("Value");
                            }
                        });
                        match col {
                            Col::Sort(key) => {
                                let tip =
                                    format!("{} Click to sort by this column; click again to reverse.", key.tooltip());
                                if response.on_hover_text(tip).clicked() {
                                    sort_click = Some(key);
                                }
                            }
                            Col::Value => {
                                response.on_hover_text(
                                    "The value in memory now, read the way it was declared (numbers, text, \
                                     floats). Highlighted when the last step or run changed it. \
                                     Code labels show their first instruction.",
                                );
                            }
                        }
                    }
                })
                .body(|body| {
                    body.rows(row_h, self.rows.len(), |mut row| {
                        let Some(&index) = self.rows.get(row.index()) else { return };
                        let Some(sym) = self.program.symbols.get(index) else { return };
                        let var = self.vars.get(index).and_then(Option::as_ref);
                        let is_code = view::is_code(sym);
                        let at_pc = is_code && self.pc == Some(sym.addr);
                        row.set_selected(self.selected == Some(sym.name.as_str()));

                        row.col(|ui| {
                            if at_pc {
                                ui.label(RichText::new("▶").monospace().color(pal.pc_marker))
                                    .on_hover_text("The PC is at this label: its first instruction runs next.");
                            }
                            ui.add(Label::new(RichText::new(&sym.name).monospace().color(pal.syn_label)).truncate());
                        });
                        row.col(|ui| {
                            ui.label(RichText::new(hex32(sym.addr)).monospace().color(pal.muted));
                        });
                        row.col(|ui| {
                            let text = self.types.get(index).cloned().unwrap_or_default();
                            let color = if var.is_some() { pal.syn_directive } else { pal.muted };
                            ui.add(Label::new(RichText::new(text).monospace().color(color)).truncate());
                        });
                        row.col(|ui| {
                            let max_chars = ((ui.available_width() / cw.max(1.0)) as usize).clamp(8, 400);
                            let (text, color) = self.value_cell(sym, var, is_code, max_chars);
                            ui.add(Label::new(RichText::new(text).monospace().color(color)).truncate());
                        });
                        row.col(|ui| {
                            ui.label(sym.segment().name());
                        });
                        row.col(|ui| {
                            if sym.global {
                                ui.label(RichText::new("global").color(pal.info))
                                    .on_hover_text("Declared with .globl: visible to other files.");
                            }
                        });
                        let loc = model::loc_text(self.program, sym.loc);
                        row.col(|ui| {
                            ui.label(RichText::new(&loc).monospace().color(pal.muted));
                        });

                        let response = row.response();
                        if response.clicked() {
                            events.push(RowEvent::Open(index));
                        }
                        if response.double_clicked() {
                            events.push(RowEvent::GotoSource(sym.loc));
                        }
                        response.context_menu(|ui| {
                            ui.label(RichText::new(format!("{}  {}", sym.name, hex32(sym.addr))).monospace().weak());
                            ui.separator();
                            if is_code && ui.button("Show in Text Segment").clicked() {
                                events.push(RowEvent::ShowInText(sym.addr));
                                ui.close();
                            }
                            if ui.button("Show in Memory").clicked() {
                                events.push(RowEvent::ShowInMemory(sym.addr));
                                ui.close();
                            }
                            if ui.button(format!("Go to definition (line {loc})")).clicked() {
                                events.push(RowEvent::GotoSource(sym.loc));
                                ui.close();
                            }
                            ui.separator();
                            if ui.button("Copy name").clicked() {
                                events.push(RowEvent::Copy(sym.name.clone()));
                                ui.close();
                            }
                            if ui.button("Copy address").clicked() {
                                events.push(RowEvent::Copy(hex32(sym.addr)));
                                ui.close();
                            }
                            if let Some(v) = var
                                && ui.button("Copy value").clicked()
                            {
                                let peek = self.peek();
                                events.push(RowEvent::Copy(vars::summary(v, &peek, &self.program.symbols, 1 << 20)));
                                ui.close();
                            }
                        });
                        response.on_hover_ui(|ui| self.tooltip(ui, sym, var, is_code));
                    });
                });
        });
        (events, sort_click)
    }

    /// Text and colour of the Value column.
    fn value_cell(
        &self,
        sym: &Symbol,
        var: Option<&Variable>,
        is_code: bool,
        max_chars: usize,
    ) -> (String, egui::Color32) {
        let pal = &self.pal;
        if is_code {
            let text = isa::decode(self.machine.mem.peek_u32(sym.addr))
                .map(|i| self.disassemble(&i, sym.addr))
                .unwrap_or_default();
            return (text, pal.muted);
        }
        match var {
            Some(v) => {
                let peek = self.peek();
                let text = vars::summary(v, &peek, &self.program.symbols, max_chars);
                let color = if self.changed(v) { pal.changed } else { egui::Color32::PLACEHOLDER };
                (text, color)
            }
            None => ("—".to_string(), pal.muted),
        }
    }

    fn disassemble(&self, instr: &isa::Instr, addr: u32) -> String {
        let lookup = |a: u32| self.program.label_at(a).map(str::to_string);
        let opts = DisasmOptions { reg_names: self.reg_names, hex_imm: false, symbols: Some(&lookup) };
        isa::disassemble(instr, addr, &opts)
    }

    /// A preview of what the label points at.
    fn tooltip(&self, ui: &mut egui::Ui, sym: &Symbol, var: Option<&Variable>, is_code: bool) {
        let pal = &self.pal;
        ui.set_max_width(460.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new(&sym.name).monospace().strong().color(pal.syn_label));
            if let Some(v) = var {
                ui.label(RichText::new(v.type_text()).monospace().color(pal.syn_directive));
            }
        });
        let global = if sym.global { " · global" } else { "" };
        ui.label(format!("{} in {}{global}", hex32(sym.addr), sym.segment().name()));
        let mem = &self.machine.mem;
        if is_code {
            if let Some(instr) = isa::decode(mem.peek_u32(sym.addr)) {
                ui.label(
                    RichText::new(format!("First instruction: {}", self.disassemble(&instr, sym.addr))).monospace(),
                );
            }
            ui.weak("Click to show it in the Text Segment; double-click to open its definition.");
            return;
        }
        match var {
            Some(v) => self.variable_details(ui, v),
            None => {
                let word = mem.peek_u32(sym.addr);
                ui.label("No data is declared at this label (it marks an address, e.g. the end of an area).");
                ui.label(RichText::new(format!("Word there: {} = {}", hex32(word), word as i32)).monospace());
                let bytes: Vec<u8> = (0..33).map(|i| mem.peek_u8(sym.addr.wrapping_add(i))).collect();
                if let Some(text) = view::text_preview(&bytes, 32) {
                    ui.label(RichText::new(format!("As text: {text}")).monospace());
                }
            }
        }
        ui.weak("Click to show it in the Memory panel; double-click to open its definition.");
    }

    /// Every element of a variable, with addresses and raw bits.
    fn variable_details(&self, ui: &mut egui::Ui, v: &Variable) {
        let pal = &self.pal;
        let peek = self.peek();
        let symbols = &self.program.symbols;
        ui.label(format!(
            "{} {} bytes, {} to {}.",
            v.description(),
            v.size,
            hex32(v.addr),
            hex32(v.end().wrapping_sub(1))
        ));
        let elements = vars::elements(v, &peek, symbols, TOOLTIP_ELEMENTS);
        let total = vars::element_count(v, &peek);
        egui::Grid::new("label_var_elements").num_columns(4).striped(true).spacing([12.0, 2.0]).show(ui, |ui| {
            for title in ["#", "Address", "Value", "Raw"] {
                ui.label(RichText::new(title).weak());
            }
            ui.end_row();
            for (i, e) in elements.iter().enumerate() {
                let changed = self.element_changed(e.addr, e.size);
                let color = if changed { pal.changed } else { egui::Color32::PLACEHOLDER };
                ui.label(RichText::new(format!("[{i}]")).monospace().color(pal.muted));
                ui.label(RichText::new(hex32(e.addr)).monospace().color(pal.muted));
                ui.label(RichText::new(&e.text).monospace().color(color));
                ui.label(RichText::new(&e.hex).monospace().color(pal.muted));
                ui.end_row();
            }
        });
        if total > elements.len() {
            ui.label(format!("… and {} more: see them all in the Memory panel.", total - elements.len()));
        }
        if self.changed(v) {
            ui.label(RichText::new("Changed by the last step / run.").color(pal.changed));
        }
        if elements.iter().any(|e| e.text.starts_with('→')) {
            ui.label(RichText::new("→name: the word holds the address of that label (a pointer).").small().weak());
        }
    }
}

/// Dock hooks (PLAN §3 C18): defaults until the owning package fills them.
impl SymbolsPanel {
    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::text_segment::test_support::{Harness, loaded_machine, sample_program};
    use mips_core::MachineConfig;
    use mips_core::layout::{DATA_BASE, TEXT_BASE};
    use mips_core::program::{DataItem, DataKind, Symbol};

    #[test]
    fn every_sort_key_has_a_column() {
        let sorted: Vec<SortKey> = COLUMNS
            .iter()
            .filter_map(|c| match c {
                Col::Sort(k) => Some(*k),
                Col::Value => None,
            })
            .collect();
        assert_eq!(sorted, SortKey::ALL);
    }

    #[test]
    fn empty_states() {
        let mut h = Harness::new(Machine::new(MachineConfig::default()));
        let mut panel = SymbolsPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Assemble the program (F3) to see its labels and variables."), "{text}");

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
        for expected in
            ["5 labels", "Name", "Type", "Value", "▲", "main", "0x0040002c", ".data", "global", "handler", ".ktext"]
        {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        // The PC is at main, which gets the PC marker.
        assert!(text.contains("▶"), "{text}");
        // msg is a variable: its directive and its text.
        assert!(text.contains(".asciiz") && text.contains("\"Hi!\\n\""), "{text}");
        // Code labels show their first instruction.
        assert!(text.contains("addiu $t0, $zero, 5") || text.contains("addiu $8, $0, 5"), "{text}");

        panel.kind = KindFilter::Data;
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("1 of 5 labels") && text.contains("msg") && !text.contains("loop"), "{text}");

        panel.kind = KindFilter::All;
        panel.query = "0x0040".into();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("3 of 5 labels"), "{text}");

        panel.query = ".asciiz".into();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("1 of 5 labels"), "{text}");

        panel.query.clear();
        panel.sort = SortKey::Name;
        panel.ascending = false;
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        let rows = panel.cache.as_ref().map(|c| Arc::clone(&c.rows)).unwrap();
        let program = h.machine.program.clone().unwrap();
        let names: Vec<&str> = rows.iter().map(|&i| program.symbols[i].name.as_str()).collect();
        assert_eq!(names, ["msg", "main", "loop", "handler", "func"]);
    }

    /// A program with variables of several kinds, laid out by hand as the
    /// assembler would.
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
        p.data_items.push(item(d + 16, DataKind::Double, 8, "tenth"));
        let mut d2 = p.data_items[2].clone();
        d2.addr = d + 12;
        d2.kind = DataKind::Space;
        d2.size = 4;
        d2.labels = vec!["pad".into()];
        p.data_items.insert(2, d2);
        let sym = |name: &str, addr| Symbol { name: name.into(), addr, global: false, loc: SourceLoc::new(0, 3) };
        p.symbols.push(sym("arr", d));
        p.symbols.push(sym("pad", d + 12));
        p.symbols.push(sym("tenth", d + 16));
        p.symbols.sort_by_key(|s| s.addr);
        p
    }

    #[test]
    fn variables_show_their_current_values() {
        let mut h = Harness::new(loaded_machine(variables_program()));
        let mut panel = SymbolsPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        for expected in [".word ×3", "[3, -1, 2]", ".double", "0.1", ".space 4", "all zero (4 bytes)"] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        // The program changes the array: the new value shows, highlighted.
        let arr = DATA_BASE + 8;
        h.machine.mem.poke_u32(arr + 4, 42);
        h.run.recent_writes.extend(arr + 4..arr + 8);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("[3, 42, 2]"), "{text}");
        let pal = theme::palette_ctx(&h.ctx);
        let changed = h.colored.iter().find(|(t, _)| t.contains("[3, 42, 2]")).map(|(_, c)| *c);
        assert_eq!(changed, Some(pal.changed), "{:?}", h.colored);
        // Without change highlighting the value is drawn normally.
        h.settings.highlight_changes = false;
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        let color = h.colored.iter().find(|(t, _)| t.contains("[3, 42, 2]")).map(|(_, c)| *c);
        assert_ne!(color, Some(pal.changed));
    }

    #[test]
    fn a_variables_tooltip_lists_every_element() {
        let mut h = Harness::new(loaded_machine(variables_program()));
        let program = h.machine.program.clone().unwrap();
        let vars = vars::variables(&program);
        let arr = program.symbols.iter().position(|s| s.name == "arr").unwrap();
        let v = vars[arr].clone().unwrap();
        h.run.recent_writes.extend(DATA_BASE + 12..DATA_BASE + 16);
        let text = h.frames(1, |ui, cx| {
            let table = LabelTable {
                program: &program,
                rows: &[],
                vars: &vars,
                types: &[],
                machine: &*cx.machine,
                reg_names: true,
                highlight: true,
                recent: &cx.run.recent_writes,
                selected: None,
                pc: None,
                pal: theme::palette(ui),
            };
            table.tooltip(ui, &program.symbols[arr], Some(&v), false);
        });
        for expected in
            [".word declares 3 words", "[0]", "[2]", "0x10010010", "0xffffffff", "-1", "Changed by the last"]
        {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        // The changed element (index 1, at 0x1001000c) is highlighted.
        let pal = theme::palette_ctx(&h.ctx);
        assert!(h.colored.iter().any(|(t, c)| t == "-1" && *c == pal.changed), "{:?}", h.colored);
        assert!(h.colored.iter().any(|(t, c)| t == "3" && *c != pal.changed), "{:?}", h.colored);
    }

    #[test]
    fn programs_without_declarations_still_list_labels() {
        let mut p = sample_program();
        p.data_items.clear();
        let mut h = Harness::new(loaded_machine(p));
        let mut panel = SymbolsPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("msg") && text.contains("label") && text.contains("—"), "{text}");
    }

    #[test]
    fn mouse_clicks_on_rows_and_headers() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = SymbolsPanel::new();
        h.frames(3, |ui, cx| panel.ui(ui, cx));

        // Data label: shown in Memory.
        h.click_text("msg", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.actions, vec![Action::ShowInMemory(DATA_BASE)]);
        assert_eq!(panel.selected.as_deref(), Some("msg"));
        h.actions.clear();

        // Code label, double-clicked: shown in the Text Segment, then its definition opened.
        h.click_text("loop", true, |ui, cx| panel.ui(ui, cx));
        assert_eq!(
            h.actions,
            vec![
                Action::ShowInText(TEXT_BASE + 20),
                Action::ShowInText(TEXT_BASE + 20),
                Action::GotoSource(SourceLoc::new(0, 9)),
            ]
        );

        // Header clicks sort, and a second click reverses.
        h.click_text("Name", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!((panel.sort, panel.ascending), (SortKey::Name, true));
        h.click_text("Name", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!((panel.sort, panel.ascending), (SortKey::Name, false));
        h.click_text("Type", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!((panel.sort, panel.ascending), (SortKey::Type, true));
    }

    #[test]
    fn clicks_route_by_segment() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = SymbolsPanel::new();
        let program = h.machine.program.clone().unwrap();
        let main = program.symbols.iter().position(|s| s.name == "main").unwrap();
        let msg = program.symbols.iter().position(|s| s.name == "msg").unwrap();
        let mut pending = vec![
            RowEvent::Open(main),
            RowEvent::Open(msg),
            RowEvent::GotoSource(SourceLoc::new(0, 2)),
            RowEvent::ShowInText(TEXT_BASE),
            RowEvent::ShowInMemory(DATA_BASE),
            RowEvent::Copy("msg".into()),
            RowEvent::Open(usize::MAX),
        ];
        h.frames(1, |ui, cx| {
            for event in pending.drain(..) {
                panel.apply(event, &program, ui, cx);
            }
        });
        assert_eq!(
            h.actions,
            vec![
                Action::ShowInText(TEXT_BASE),
                Action::ShowInMemory(DATA_BASE),
                Action::GotoSource(SourceLoc::new(0, 2)),
                Action::ShowInText(TEXT_BASE),
                Action::ShowInMemory(DATA_BASE),
            ]
        );
        assert_eq!(panel.selected.as_deref(), Some("msg"));
    }
}
