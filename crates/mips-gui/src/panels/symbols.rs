//! Label / symbol table.
//!
//! Lists every label of the loaded program with its address, segment,
//! `.globl` flag and defining line. The list can be filtered and sorted;
//! clicking a code label shows it in the Text Segment, clicking a data label
//! shows it in the Memory panel, and double-clicking opens its definition.

mod view;

use self::view::{KindFilter, SortKey};
use super::text_segment::{empty_state, model};
use super::{Action, PanelCtx};
use crate::format::hex32;
use crate::theme::{self, Palette};
use eframe::egui::{self, Align, Label, Layout, RichText, Sense, TextStyle};
use egui_extras::{Column, TableBuilder};
use mips_core::isa::{self, DisasmOptions};
use mips_core::program::{Program, SourceLoc, Symbol};
use mips_core::{Machine, Status};
use std::sync::Arc;

/// Something the user did in the table, applied after drawing.
enum RowEvent {
    /// Click: select and show the label in the Text Segment / Memory.
    Open(usize),
    ShowInText(u32),
    ShowInMemory(u32),
    GotoSource(SourceLoc),
    Copy(String),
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

/// The Labels panel.
pub struct SymbolsPanel {
    query: String,
    kind: KindFilter,
    sort: SortKey,
    ascending: bool,
    /// Name of the selected label.
    selected: Option<String>,
    cache: Option<ViewCache>,
}

impl Default for SymbolsPanel {
    fn default() -> Self {
        Self::new()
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
            .on_hover_text("Show only labels whose name contains this text. Start with 0x to search by address.");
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
            empty_state(ui, "Assemble the program (F3) to see its labels.");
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
        let table = LabelTable {
            program: &program,
            rows: &rows,
            machine: &*cx.machine,
            reg_names: cx.settings.reg_names,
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
        let rows = Arc::new(view::build_view(&program.symbols, &self.query, self.kind, self.sort, self.ascending));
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
    machine: &'a Machine,
    reg_names: bool,
    selected: Option<&'a str>,
    pc: Option<u32>,
    pal: Palette,
}

impl LabelTable<'_> {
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
                .column(Column::initial(cw * 18.0).at_least(cw * 6.0).resizable(true).clip(true))
                .column(Column::exact(cw * 10.0 + 6.0).resizable(false))
                .column(Column::exact(cw * 8.0 + 6.0).resizable(false))
                .column(Column::exact(cw * 7.0 + 6.0).resizable(false))
                .column(Column::remainder().at_least(cw * 5.0).clip(true))
                .header(row_h, |mut header| {
                    for key in SortKey::ALL {
                        let (_, response) = header.col(|ui| {
                            ui.strong(key.title());
                            if key == sort {
                                ui.label(RichText::new(if ascending { "▲" } else { "▼" }).monospace().small());
                            }
                        });
                        let tip = format!("{} Click to sort by this column; click again to reverse.", key.tooltip());
                        if response.on_hover_text(tip).clicked() {
                            sort_click = Some(key);
                        }
                    }
                })
                .body(|body| {
                    body.rows(row_h, self.rows.len(), |mut row| {
                        let Some(&index) = self.rows.get(row.index()) else { return };
                        let Some(sym) = self.program.symbols.get(index) else { return };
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
                        });
                        response.on_hover_ui(|ui| self.tooltip(ui, sym, is_code));
                    });
                });
        });
        (events, sort_click)
    }

    /// A preview of what the label points at.
    fn tooltip(&self, ui: &mut egui::Ui, sym: &Symbol, is_code: bool) {
        let pal = &self.pal;
        ui.label(RichText::new(&sym.name).monospace().strong().color(pal.syn_label));
        let global = if sym.global { " · global" } else { "" };
        ui.label(format!("{} in {}{global}", hex32(sym.addr), sym.segment().name()));
        let mem = &self.machine.mem;
        let word = mem.peek_u32(sym.addr);
        if is_code {
            if let Some(instr) = isa::decode(word) {
                let lookup = |a: u32| self.program.label_at(a).map(str::to_string);
                let opts = DisasmOptions { reg_names: self.reg_names, hex_imm: false, symbols: Some(&lookup) };
                ui.label(
                    RichText::new(format!("First instruction: {}", isa::disassemble(&instr, sym.addr, &opts)))
                        .monospace(),
                );
            }
            ui.weak("Click to show it in the Text Segment; double-click to open its definition.");
        } else {
            ui.label(RichText::new(format!("Word there: {} = {}", hex32(word), word as i32)).monospace());
            let bytes: Vec<u8> = (0..33).map(|i| mem.peek_u8(sym.addr.wrapping_add(i))).collect();
            if let Some(text) = view::text_preview(&bytes, 32) {
                ui.label(RichText::new(format!("As text: {text}")).monospace());
            }
            ui.weak("Click to show it in the Memory panel; double-click to open its definition.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::text_segment::test_support::{Harness, loaded_machine, sample_program};
    use mips_core::MachineConfig;
    use mips_core::layout::{DATA_BASE, TEXT_BASE};

    #[test]
    fn empty_states() {
        let mut h = Harness::new(Machine::new(MachineConfig::default()));
        let mut panel = SymbolsPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Assemble the program (F3) to see its labels."), "{text}");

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
        for expected in ["5 labels", "Name", "▲", "main", "0x0040002c", ".data", "global", "handler", ".ktext"] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        // The PC is at main, which gets the PC marker.
        assert!(text.contains("▶"), "{text}");

        panel.kind = KindFilter::Data;
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("1 of 5 labels") && text.contains("msg") && !text.contains("loop"), "{text}");

        panel.kind = KindFilter::All;
        panel.query = "0x0040".into();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("3 of 5 labels"), "{text}");

        panel.query.clear();
        panel.sort = SortKey::Name;
        panel.ascending = false;
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        let rows = panel.cache.as_ref().map(|c| Arc::clone(&c.rows)).unwrap();
        let program = h.machine.program.clone().unwrap();
        let names: Vec<&str> = rows.iter().map(|&i| program.symbols[i].name.as_str()).collect();
        assert_eq!(names, ["msg", "main", "loop", "handler", "func"]);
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
