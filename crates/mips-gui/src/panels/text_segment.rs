//! Assembled text segment table: breakpoint, address, machine code, basic instruction, source.
//!
//! Every instruction word of the loaded program is one row (user `.text`
//! first, then kernel `.ktext`, each under a section header). The table is
//! virtualised, so only the visible rows are laid out each frame.

pub mod data_model;
pub mod failure;
pub mod model;
#[cfg(test)]
pub mod test_support;

use self::model::{GotoTarget, Row, RowModel, Section, SourceKind};
use super::{Action, PanelCtx, RefTarget, Tab};
use crate::format::{bin32, hex32};
use crate::panels::TabBadge;
use crate::theme::{self, Palette};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Label, Layout, Painter, Rangef, Rect, RichText, Sense, Shape, Stroke,
    TextStyle, Vec2, pos2,
};
use egui_extras::{Column, TableBuilder, TableRow};
use mips_core::isa::{self, DisasmOptions, Instr, Op};
use mips_core::program::{Program, SourceLoc, TextEntry};
use mips_core::{Machine, Status, docs};
use std::sync::Arc;

/// Show a centred, de-emphasised hint that fills the remaining space
/// (used by panels when there is nothing to display yet).
pub fn empty_state(ui: &mut egui::Ui, text: &str) {
    ui.centered_and_justified(|ui| {
        ui.weak(text);
    });
}

/// Column explanations shown by the legend tooltip.
const LEGEND: &[(&str, &str)] = &[
    (
        "Bkpt",
        "Click the dot to set or clear a breakpoint (or select the row and press F9): running stops \
         before that instruction. The arrow marks the PC: the next instruction to execute, also highlighted.",
    ),
    ("Label", "Labels defined at this address."),
    ("Address", "Where the instruction word is stored in memory. Every instruction takes 4 bytes."),
    (
        "Code",
        "The 32-bit machine code in hexadecimal: what the CPU really fetches. \
         It is highlighted if the program overwrote it while running.",
    ),
    ("Binary", "The same word as 32 bits in groups of four; each group is one hex digit."),
    (
        "Basic",
        "The real hardware instruction decoded from the machine code, with label names for branch and jump targets.",
    ),
    (
        "Source",
        "Line number and the statement you wrote. When a pseudo-instruction expands to several words, \
         the extra words are shown indented and dimmed.",
    ),
];

/// Something the user did in the table, applied after drawing.
enum RowEvent {
    Select(u32),
    Inspect(u32),
    ToggleBreakpoint(u32),
    GotoSource(SourceLoc),
    RunTo(u32),
    ShowInMemory(u32),
    Reference(Op),
    Copy(String),
}

/// A request to scroll the table to a row this frame.
#[derive(Clone, Copy)]
struct ScrollRequest {
    row: usize,
    align: Option<Align>,
    animate: bool,
}

/// A one-line message under the toolbar (go-to results and failures).
struct Note {
    error: bool,
    text: String,
}

/// What the toolbar asked for this frame.
#[derive(Default)]
struct ToolbarRequest {
    goto: Option<u32>,
    jump_to_pc: bool,
}

/// How long a row shown by navigation from elsewhere stays tinted, in seconds.
const FLASH_SECONDS: f64 = 1.5;

/// Who asked to go to an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GoTo {
    /// The user picked it in this panel (the go-to box): select it, which
    /// also shows it in the Inspector.
    Select,
    /// The shell or another panel (`nav.text_addr`: assemble, reset, pause,
    /// breakpoints, "Show in Text Segment"): only scroll to it and tint it
    /// briefly. Selecting would pin the Inspector and stop it following the PC.
    Reveal,
}

/// The Text Segment panel.
pub struct TextSegmentPanel {
    /// Keep the PC row scrolled into view.
    follow_pc: bool,
    /// Show the binary machine-code column.
    show_binary: bool,
    /// Address of the selected row. Only the user selects rows (click, arrow
    /// keys, go-to box); each selection is sent to the Inspector.
    selected: Option<u32>,
    /// Row revealed by navigation from elsewhere, tinted until the time
    /// (`InputState::time`) given.
    flash: Option<(u32, f64)>,
    goto_input: String,
    note: Option<Note>,
    /// Row model of the program it was built for.
    cache: Option<(Arc<Program>, Arc<RowModel>)>,
    /// PC seen last frame (to detect when it moves).
    last_pc: Option<u32>,
    scroll: Option<ScrollRequest>,
}

impl Default for TextSegmentPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl TextSegmentPanel {
    pub fn new() -> Self {
        Self {
            follow_pc: true,
            show_binary: false,
            selected: None,
            flash: None,
            goto_input: String::new(),
            note: None,
            cache: None,
            last_pc: None,
            scroll: None,
        }
    }

    /// Address of the row the user selected (click, arrow keys, go-to box), if any.
    /// F9 toggles its breakpoint while this tab is in front.
    pub fn selected(&self) -> Option<u32> {
        self.selected
    }

    /// Select the row at `addr`, as a click does (for tests of the shell).
    #[cfg(test)]
    pub fn select(&mut self, addr: u32) {
        self.selected = Some(addr);
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let pal = theme::palette(ui);
        let program = cx.machine.program.clone();
        let model = program.as_ref().map(|p| self.model_for(p));
        let pc = match (&program, &cx.machine.status) {
            (Some(_), status) if *status != Status::Idle => Some(cx.machine.cpu.pc),
            _ => None,
        };

        let request = self.toolbar(ui, program.as_deref(), pc.is_some(), cx.doc.needs_assemble(), &pal);
        if let Some(note) = &self.note {
            let color = if note.error { pal.error } else { pal.info };
            ui.label(RichText::new(&note.text).color(color));
        }
        let nav_addr = cx.nav.text_addr.take();

        let (Some(program), Some(model)) = (program, model) else {
            empty_state(ui, "Assemble the program (F3) to see the text segment.");
            return;
        };
        if model.rows.is_empty() {
            empty_state(
                ui,
                "The program has no instructions yet. Write some code after a .text directive and assemble (F3).",
            );
            return;
        }

        let now = ui.input(|i| i.time);
        if let Some(addr) = nav_addr {
            self.go_to(addr, GoTo::Reveal, pc, now, &program, &model, cx);
        }
        if let Some(addr) = request.goto {
            self.go_to(addr, GoTo::Select, pc, now, &program, &model, cx);
        }
        let flash = match self.flash {
            Some((addr, until)) if until > now => {
                ui.ctx().request_repaint();
                Some((addr, ((until - now) / FLASH_SECONDS) as f32))
            }
            _ => {
                self.flash = None;
                None
            }
        };
        if request.jump_to_pc {
            match pc.and_then(|pc| model.row_of_addr(&program, pc)) {
                Some(row) => self.scroll = Some(ScrollRequest { row, align: Some(Align::Center), animate: true }),
                None => {
                    self.note = Some(Note {
                        error: true,
                        text: format!("The PC ({}) is not at an assembled instruction.", hex32(cx.machine.cpu.pc)),
                    })
                }
            }
        }
        if self.follow_pc
            && pc != self.last_pc
            && let Some(row) = pc.and_then(|pc| model.row_of_addr(&program, pc))
        {
            self.scroll.get_or_insert(ScrollRequest { row, align: None, animate: false });
        }
        self.last_pc = pc;
        self.keyboard_navigation(ui, &program, &model, cx);

        let view = TableView {
            program: &program,
            model: &model,
            machine: &*cx.machine,
            reg_names: cx.settings.reg_names,
            show_binary: self.show_binary,
            selected: self.selected,
            flash,
            pc,
            can_run: matches!(cx.machine.status, Status::Ready | Status::WaitingForInput(_)),
            pal,
        };
        let events = draw_table(ui, &view, self.scroll.take());
        if !events.is_empty() {
            // The new selection (and the Inspector, via `nav`) show on the next frame.
            ui.ctx().request_repaint();
        }
        for event in events {
            self.apply(event, ui, cx);
        }
    }

    /// The row model for `program`, rebuilt only when a new program is loaded.
    fn model_for(&mut self, program: &Arc<Program>) -> Arc<RowModel> {
        if let Some((cached, model)) = &self.cache
            && Arc::ptr_eq(cached, program)
        {
            return Arc::clone(model);
        }
        let model = Arc::new(RowModel::build(&program.text));
        self.cache = Some((Arc::clone(program), Arc::clone(&model)));
        // A new program: forget a selection that no longer exists and
        // re-follow the PC from its entry point.
        if self.selected.is_some_and(|a| program.text_index(a).is_none()) {
            self.selected = None;
        }
        self.last_pc = None;
        self.note = None;
        model
    }

    fn toolbar(
        &mut self,
        ui: &mut egui::Ui,
        program: Option<&Program>,
        pc_available: bool,
        source_changed: bool,
        pal: &Palette,
    ) -> ToolbarRequest {
        let mut request = ToolbarRequest::default();
        ui.horizontal(|ui| {
            let follow = ui.checkbox(&mut self.follow_pc, "Follow PC").on_hover_text(
                "Keep the next instruction to execute (the PC, marked with an arrow) \
                 scrolled into view while you step or run.",
            );
            if follow.changed() && self.follow_pc {
                self.last_pc = None;
            }
            ui.checkbox(&mut self.show_binary, "Binary").on_hover_text(
                "Add a column with each machine word written as 32 bits in groups of four. \
                 Each group of four bits is one hexadecimal digit.",
            );
            if ui
                .add_enabled(pc_available, egui::Button::new("Go to PC").small())
                .on_hover_text("Scroll to the next instruction to execute.")
                .on_disabled_hover_text("Assemble the program first: there is no PC yet.")
                .clicked()
            {
                request.jump_to_pc = true;
            }
            ui.separator();
            let edit = ui
                .add(
                    egui::TextEdit::singleline(&mut self.goto_input)
                        .id_salt("text_segment_goto")
                        .hint_text("address or label")
                        .desired_width(130.0),
                )
                .on_hover_text(
                    "Jump to an instruction: type an address such as 0x00400010 (or just 400010) \
                     or a label such as main, then press Enter.",
                );
            if edit.changed() {
                self.note = None;
            }
            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                match model::resolve_address(&self.goto_input, program) {
                    Ok(addr) => request.goto = Some(addr),
                    Err(message) => self.note = Some(Note { error: true, text: message }),
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.weak("ℹ Legend").on_hover_ui(legend_ui);
                if let Some(p) = program {
                    let user = p.text.partition_point(|e| e.addr < mips_core::layout::KTEXT_BASE);
                    let kernel = p.text.len() - user;
                    let count = if kernel > 0 {
                        format!("{user} user + {kernel} kernel words")
                    } else {
                        format!("{user} words")
                    };
                    ui.weak(count).on_hover_text("Number of 32-bit instruction words in the program.");
                    if source_changed {
                        ui.label(RichText::new("⚠ Source changed").color(pal.warning)).on_hover_text(
                            "The editor text changed since this program was assembled. \
                             Press F3 to assemble again so this table matches your code.",
                        );
                    }
                }
            });
        });
        request
    }

    /// Scroll to the instruction at (or just after) `addr`; select it if the
    /// user asked for it here, otherwise tint it briefly (unless it is the PC
    /// row, which is highlighted anyway).
    #[allow(clippy::too_many_arguments)]
    fn go_to(
        &mut self,
        addr: u32,
        how: GoTo,
        pc: Option<u32>,
        now: f64,
        program: &Program,
        model: &RowModel,
        cx: &mut PanelCtx,
    ) {
        match model::goto_target(&program.text, addr) {
            Some(target) => {
                let (GotoTarget::Exact(i) | GotoTarget::Following(i)) = target;
                let Some(entry) = program.text.get(i) else { return };
                match how {
                    GoTo::Select => {
                        self.selected = Some(entry.addr);
                        cx.nav.inspect_addr = Some(entry.addr);
                        self.flash = None;
                    }
                    GoTo::Reveal => {
                        self.flash = (pc != Some(entry.addr)).then_some((entry.addr, now + FLASH_SECONDS));
                    }
                }
                if let Some(row) = model.row_of_entry(i) {
                    self.scroll = Some(ScrollRequest { row, align: Some(Align::Center), animate: true });
                }
                self.note = matches!(target, GotoTarget::Following(_)).then(|| Note {
                    error: false,
                    text: format!(
                        "No instruction starts at {}; showing the next one at {}.",
                        hex32(addr),
                        hex32(entry.addr)
                    ),
                });
            }
            None => {
                self.note = Some(Note {
                    error: true,
                    text: format!(
                        "{} is not inside the assembled code. Use the Memory panel to look at data.",
                        hex32(addr)
                    ),
                });
            }
        }
    }

    /// Up/Down move the selection while the pointer is over the table and no
    /// text field has keyboard focus.
    fn keyboard_navigation(&mut self, ui: &egui::Ui, program: &Program, model: &RowModel, cx: &mut PanelCtx) {
        if !ui.rect_contains_pointer(ui.max_rect()) || ui.ctx().memory(|m| m.focused().is_some()) {
            return;
        }
        let (up, down) = ui.input(|i| (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown)));
        if !up && !down {
            return;
        }
        let next = match self.selected {
            Some(addr) => model::adjacent_entry(&program.text, addr, down),
            None => program.text.first().map(|e| e.addr),
        };
        if let Some(addr) = next {
            self.selected = Some(addr);
            cx.nav.inspect_addr = Some(addr);
            if let Some(row) = model.row_of_addr(program, addr) {
                self.scroll = Some(ScrollRequest { row, align: None, animate: false });
            }
        }
    }

    fn apply(&mut self, event: RowEvent, ui: &egui::Ui, cx: &mut PanelCtx) {
        match event {
            RowEvent::Select(addr) => {
                self.selected = Some(addr);
                cx.nav.inspect_addr = Some(addr);
            }
            RowEvent::Inspect(addr) => {
                self.selected = Some(addr);
                cx.nav.inspect_addr = Some(addr);
                cx.act(Action::Focus(Tab::Inspector));
            }
            RowEvent::ToggleBreakpoint(addr) => cx.act(Action::ToggleBreakpoint(addr)),
            RowEvent::GotoSource(loc) => cx.act(Action::GotoSource(loc)),
            RowEvent::RunTo(addr) => cx.act(Action::RunTo(addr)),
            RowEvent::ShowInMemory(addr) => cx.act(Action::ShowInMemory(addr)),
            RowEvent::Reference(op) => cx.act(Action::ShowReference(RefTarget::Instruction(op))),
            RowEvent::Copy(text) => ui.ctx().copy_text(text),
        }
    }
}

fn legend_ui(ui: &mut egui::Ui) {
    ui.strong("Text Segment columns");
    egui::Grid::new("text_segment_legend").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
        for (name, text) in LEGEND {
            ui.strong(*name);
            ui.label(*text);
            ui.end_row();
        }
    });
    ui.separator();
    ui.weak(
        "Click a row to inspect it, double-click to open its source line, right-click for more actions. \
         With the mouse over the table, the Up and Down arrow keys move the selection.",
    );
}

/// Everything the table needs to draw one frame.
struct TableView<'a> {
    program: &'a Program,
    model: &'a RowModel,
    machine: &'a Machine,
    reg_names: bool,
    show_binary: bool,
    selected: Option<u32>,
    /// Row revealed by navigation, with the remaining tint strength (1 → 0).
    flash: Option<(u32, f32)>,
    pc: Option<u32>,
    /// "Run to here" makes sense (program loaded and not halted).
    can_run: bool,
    pal: Palette,
}

/// Per-frame drawing values shared by all rows.
struct RowCtx {
    /// Visible part of the table body (for painting row backgrounds).
    clip: Rect,
    /// Horizontal extent of the table.
    x_range: Rangef,
    spacing: Vec2,
    mono: FontId,
    body: FontId,
    columns: usize,
}

fn draw_table(ui: &mut egui::Ui, v: &TableView, scroll: Option<ScrollRequest>) -> Vec<RowEvent> {
    let mut events = Vec::new();
    let mono = TextStyle::Monospace.resolve(ui.style());
    let body_font = TextStyle::Body.resolve(ui.style());
    let cw = ui.fonts_mut(|f| f.glyph_width(&mono, '0'));
    let row_h = (ui.text_style_height(&TextStyle::Monospace).max(ui.text_style_height(&TextStyle::Body)) + 4.0).ceil();
    let lookup = |a: u32| v.program.label_at(a).map(str::to_string);
    let opts = DisasmOptions { reg_names: v.reg_names, hex_imm: false, symbols: Some(&lookup) };

    ui.scope(|ui| {
        // Plain labels must not swallow clicks meant for the row.
        ui.style_mut().interaction.selectable_labels = false;

        let word_w = cw * 10.0 + 6.0;
        let mut table = TableBuilder::new(ui)
            .id_salt(("text_segment_table", v.show_binary))
            .striped(true)
            .sense(Sense::click())
            .auto_shrink([false, false])
            .cell_layout(Layout::left_to_right(Align::Center))
            .column(Column::exact((row_h * 1.7).max(cw * 4.0)).resizable(false))
            .column(Column::initial(cw * 10.0).at_least(cw * 3.0).resizable(true).clip(true))
            .column(Column::exact(word_w).resizable(false))
            .column(Column::exact(word_w).resizable(false));
        if v.show_binary {
            table = table.column(Column::exact(cw * 39.0 + 6.0).resizable(false));
        }
        table = table
            .column(Column::initial(cw * 26.0).at_least(cw * 8.0).resizable(true).clip(true))
            .column(Column::remainder().at_least(cw * 10.0).clip(true));
        let columns = if v.show_binary { 7 } else { 6 };
        if let Some(s) = scroll {
            table = table.scroll_to_row(s.row, s.align).animate_scrolling(s.animate);
        }

        table
            .header(row_h, |mut header| {
                for (name, tip) in LEGEND {
                    if *name == "Binary" && !v.show_binary {
                        continue;
                    }
                    header.col(|ui| {
                        ui.strong(*name).on_hover_text(*tip);
                    });
                }
            })
            .body(|mut body| {
                let rc = RowCtx {
                    clip: body.ui_mut().clip_rect(),
                    x_range: body.max_rect().x_range(),
                    spacing: body.ui_mut().spacing().item_spacing,
                    mono: mono.clone(),
                    body: body_font.clone(),
                    columns,
                };
                body.rows(row_h, v.model.rows.len(), |mut row| match v.model.rows.get(row.index()) {
                    Some(Row::Header(section)) => header_row(&mut row, v, &rc, *section),
                    Some(Row::Entry(i)) => entry_row(&mut row, v, &rc, &opts, *i, &mut events),
                    None => {}
                });
            });
    });
    events
}

/// Paint a row-background tint behind the current cell, without gaps between cells.
fn paint_cell_bg(ui: &egui::Ui, rc: &RowCtx, color: Option<Color32>) {
    let Some(color) = color else { return };
    if ui.is_sizing_pass() {
        return;
    }
    let rect = ui.max_rect().expand2(0.5 * rc.spacing);
    Painter::new(ui.ctx().clone(), ui.layer_id(), rc.clip).rect_filled(rect, 0.0, color);
}

fn header_row(row: &mut TableRow, v: &TableView, rc: &RowCtx, section: Section) {
    row.set_hovered(false);
    let text = v.model.header_text(section, &v.program.text);
    for col in 0..rc.columns {
        row.col(|ui| {
            if ui.is_sizing_pass() {
                return;
            }
            let cell = ui.max_rect();
            let painter = Painter::new(ui.ctx().clone(), ui.layer_id(), rc.clip);
            if col == 0 {
                let full = Rect::from_x_y_ranges(rc.x_range, cell.y_range()).expand2(0.5 * rc.spacing);
                painter.rect_filled(full, 0.0, v.pal.info.gamma_multiply(0.14));
            }
            // The title is painted from the last cell so that no later cell
            // background can cover it.
            if col + 1 == rc.columns {
                painter.text(
                    pos2(rc.x_range.min + 6.0, cell.center().y),
                    Align2::LEFT_CENTER,
                    &text,
                    rc.body.clone(),
                    v.pal.info,
                );
            }
        });
    }
}

fn entry_row(
    row: &mut TableRow,
    v: &TableView,
    rc: &RowCtx,
    opts: &DisasmOptions,
    index: usize,
    events: &mut Vec<RowEvent>,
) {
    let Some(entry) = v.program.text.get(index) else { return };
    let pal = &v.pal;
    let addr = entry.addr;
    let is_pc = v.pc == Some(addr);
    let has_bp = v.machine.breakpoints.contains(&addr);
    let word = v.machine.mem.peek_u32(addr);
    let modified = word != entry.word;
    let instr = isa::decode(word);
    let basic = instr.map(|ins| isa::disassemble(&ins, addr, opts));
    let bg = if is_pc {
        Some(pal.current_line_bg)
    } else {
        v.flash.filter(|(a, _)| *a == addr).map(|(_, strength)| pal.info.gamma_multiply(0.3 * strength.clamp(0.0, 1.0)))
    };
    let loc = model::loc_text(v.program, entry.loc);
    row.set_selected(v.selected == Some(addr));

    // Breakpoint dot and PC arrow.
    row.col(|ui| {
        paint_cell_bg(ui, rc, bg);
        let (rect, response) = ui.allocate_exact_size(ui.max_rect().size(), Sense::click());
        let r = (rect.height() * 0.26).clamp(3.0, 7.0);
        let dot = pos2(rect.left() + rect.height() * 0.45, rect.center().y);
        if has_bp {
            ui.painter().circle_filled(dot, r, pal.breakpoint);
        } else if response.hovered() {
            ui.painter().circle_stroke(dot, r, Stroke::new(1.5, pal.breakpoint.gamma_multiply(0.7)));
        }
        if is_pc {
            let x = rect.left() + rect.height() * 0.95;
            let y = rect.center().y;
            let pts = vec![pos2(x, y - r * 1.1), pos2(x + r * 1.7, y), pos2(x, y + r * 1.1)];
            ui.painter().add(Shape::convex_polygon(pts, pal.pc_marker, Stroke::NONE));
        }
        let mut tip = if has_bp {
            "Breakpoint set: running stops before this instruction. Click to clear it \
             (or select the row and press F9)."
                .to_string()
        } else {
            "Click to set a breakpoint here (or select the row and press F9): running will stop \
             before this instruction."
                .to_string()
        };
        if is_pc {
            tip.push_str("\nThe arrow marks the PC: this instruction executes next.");
        }
        if response.on_hover_text(tip).clicked() {
            events.push(RowEvent::ToggleBreakpoint(addr));
        }
    });

    // Label(s) at this address.
    row.col(|ui| {
        paint_cell_bg(ui, rc, bg);
        let names = model::label_names_at(&v.program.symbols, addr);
        if !names.is_empty() {
            ui.add(Label::new(RichText::new(names).monospace().color(pal.syn_label)).truncate());
        }
    });

    // Address.
    row.col(|ui| {
        paint_cell_bg(ui, rc, bg);
        let text = RichText::new(hex32(addr)).monospace();
        let response = ui.label(if is_pc { text.color(pal.pc_marker).strong() } else { text.color(pal.muted) });
        response.on_hover_ui(|ui| {
            let segment = mips_core::layout::Segment::of(addr).name();
            match model::label_offset_text(&v.program.symbols, addr) {
                Some(place) => ui.label(format!("{} = {place} (in {segment})", hex32(addr))),
                None => ui.label(format!("{} (in {segment})", hex32(addr))),
            };
            ui.weak("The memory address of this instruction word.");
        });
    });

    // Machine code (hex).
    row.col(|ui| {
        paint_cell_bg(ui, rc, bg);
        let text = RichText::new(hex32(word)).monospace();
        let text = if modified { text.color(pal.changed) } else { text };
        ui.label(text).on_hover_ui(|ui| code_tooltip(ui, word, entry.word, pal));
    });

    // Machine code (binary).
    if v.show_binary {
        row.col(|ui| {
            paint_cell_bg(ui, rc, bg);
            let text = RichText::new(bin32(word)).monospace();
            let text = if modified { text.color(pal.changed) } else { text };
            ui.label(text).on_hover_ui(|ui| code_tooltip(ui, word, entry.word, pal));
        });
    }

    // Basic (disassembly).
    row.col(|ui| {
        paint_cell_bg(ui, rc, bg);
        match (instr, &basic) {
            (Some(ins), Some(text)) => {
                let job = code_job(text, &rc.mono, pal.syn_instruction);
                ui.add(Label::new(job).truncate().show_tooltip_when_elided(false))
                    .on_hover_ui(|ui| basic_tooltip(ui, &ins, text));
            }
            _ => {
                ui.label(RichText::new(format!(".word {}", hex32(word))).monospace().color(pal.warning)).on_hover_text(
                    "This word is not a valid MIPS32 instruction. \
                     Executing it raises a Reserved Instruction exception.",
                );
            }
        }
    });

    // Source.
    row.col(|ui| {
        paint_cell_bg(ui, rc, bg);
        let kind = model::source_kind(entry, instr.map(|i| i.op));
        let job = source_job(entry, &loc, kind, &rc.mono, pal);
        ui.add(Label::new(job).truncate().show_tooltip_when_elided(false))
            .on_hover_ui(|ui| source_tooltip(ui, entry, &loc, kind));
    });

    let response = row.response();
    if response.clicked() {
        events.push(RowEvent::Select(addr));
    }
    if response.double_clicked() {
        events.push(RowEvent::GotoSource(entry.loc));
    }
    response.context_menu(|ui| {
        let title = format!("{}  {}", hex32(addr), basic.as_deref().unwrap_or("(not an instruction)"));
        ui.label(RichText::new(title).monospace().weak());
        ui.separator();
        if ui.button("Inspect this instruction").clicked() {
            events.push(RowEvent::Inspect(addr));
            ui.close();
        }
        let bp_label = if has_bp { "Clear breakpoint" } else { "Set breakpoint" };
        if ui.button(bp_label).clicked() {
            events.push(RowEvent::ToggleBreakpoint(addr));
            ui.close();
        }
        if ui
            .add_enabled(v.can_run, egui::Button::new("Run to here"))
            .on_hover_text("Run until the PC reaches this instruction, then pause.")
            .on_disabled_hover_text("The program is not runnable. Assemble or reset it (F12) first.")
            .clicked()
        {
            events.push(RowEvent::RunTo(addr));
            ui.close();
        }
        if ui.button(format!("Go to source line {loc}")).clicked() {
            events.push(RowEvent::GotoSource(entry.loc));
            ui.close();
        }
        if ui.button("Show in Memory").clicked() {
            events.push(RowEvent::ShowInMemory(addr));
            ui.close();
        }
        if let Some(ins) = instr
            && ui.button(format!("Reference: {}", ins.op.mnemonic())).clicked()
        {
            events.push(RowEvent::Reference(ins.op));
            ui.close();
        }
        ui.separator();
        if ui.button("Copy address").clicked() {
            events.push(RowEvent::Copy(hex32(addr)));
            ui.close();
        }
        if ui.button("Copy machine code").clicked() {
            events.push(RowEvent::Copy(hex32(word)));
            ui.close();
        }
        if let Some(text) = &basic
            && ui.button("Copy basic instruction").clicked()
        {
            events.push(RowEvent::Copy(text.clone()));
            ui.close();
        }
        if ui.button("Copy source").clicked() {
            events.push(RowEvent::Copy(entry.source.clone()));
            ui.close();
        }
    });
}

fn text_format(font: &FontId, color: Color32) -> TextFormat {
    TextFormat::simple(font.clone(), color)
}

/// Assembly text with its mnemonic coloured. Uncoloured parts use the
/// label's normal text colour (so selected rows stay readable).
fn code_job(text: &str, font: &FontId, mnemonic_color: Color32) -> LayoutJob {
    let (mnemonic, rest) = model::split_mnemonic(text);
    let mut job = LayoutJob::default();
    job.append(mnemonic, 0.0, text_format(font, mnemonic_color));
    job.append(rest, 0.0, text_format(font, Color32::PLACEHOLDER));
    job
}

fn source_job(entry: &TextEntry, loc: &str, kind: SourceKind, font: &FontId, pal: &Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    // Line numbers are right-aligned in at least 5 columns.
    let width = loc.chars().count().max(5);
    if entry.expansion_index == 0 {
        job.append(&format!("{loc:>width$}  "), 0.0, text_format(font, pal.muted));
        let color = match kind {
            SourceKind::Real => pal.syn_instruction,
            SourceKind::Pseudo => pal.syn_pseudo,
            SourceKind::Directive => pal.syn_directive,
        };
        let (mnemonic, rest) = model::split_mnemonic(&entry.source);
        job.append(mnemonic, 0.0, text_format(font, color));
        job.append(rest, 0.0, text_format(font, Color32::PLACEHOLDER));
    } else {
        // Continuation word of a multi-word expansion.
        job.append(&format!("{:width$}    ↳ ", ""), 0.0, text_format(font, pal.muted));
        job.append(&entry.source, 0.0, text_format(font, pal.muted));
        let part = format!("  [{}/{}]", u32::from(entry.expansion_index) + 1, entry.expansion_len);
        job.append(&part, 0.0, text_format(font, pal.muted));
    }
    job
}

fn code_tooltip(ui: &mut egui::Ui, word: u32, assembled: u32, pal: &Palette) {
    ui.label(RichText::new(format!("{}  =  {}", hex32(word), bin32(word))).monospace());
    ui.label(format!("As a number: {word} (unsigned), {} (signed)", word as i32));
    if word != assembled {
        ui.colored_label(
            pal.changed,
            format!("Overwritten while running (self-modifying code); it was assembled as {}.", hex32(assembled)),
        );
    }
    ui.weak("Machine code: the 32-bit word the CPU fetches from memory and decodes.");
}

fn basic_tooltip(ui: &mut egui::Ui, instr: &Instr, text: &str) {
    ui.label(RichText::new(text).monospace().strong());
    let doc = docs::instr_doc(instr.op);
    if doc.op == instr.op && !doc.summary.is_empty() {
        ui.label(doc.summary);
    }
    let info = instr.op.info();
    ui.weak(format!("{} · {}", info.format.label(), info.category.label()));
    ui.weak("Basic: the real hardware instruction decoded from the machine code. Click the row to inspect it.");
}

fn source_tooltip(ui: &mut egui::Ui, entry: &TextEntry, loc: &str, kind: SourceKind) {
    ui.label(RichText::new(format!("Line {loc}: {}", entry.source)).monospace());
    let len = entry.expansion_len;
    if entry.is_expanded() {
        ui.label(format!(
            "Pseudo-instruction: the assembler expanded it into {len} real instructions. \
             This row is word {} of {len}.",
            u32::from(entry.expansion_index) + 1
        ));
    } else if kind == SourceKind::Pseudo {
        ui.label("Pseudo-instruction: assembled as the single real instruction shown in the Basic column.");
    } else if kind == SourceKind::Directive {
        ui.label("A data directive that placed this word directly into the text segment.");
    }
    ui.weak("Double-click the row to open this line in the editor.");
}

/// Dock hooks (PLAN §3 C18): defaults until the owning package fills them.
impl TextSegmentPanel {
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
    use super::test_support::{Harness, loaded_machine, sample_program};
    use super::*;
    use mips_core::MachineConfig;
    use mips_core::layout::{DATA_BASE, TEXT_BASE};

    #[test]
    fn renders_without_a_program() {
        let mut h = Harness::new(Machine::new(MachineConfig::default()));
        let mut panel = TextSegmentPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Assemble the program (F3)"), "{text}");
        assert!(h.actions.is_empty());
        assert!(panel.cache.is_none());
    }

    #[test]
    fn shows_all_columns() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = TextSegmentPanel::new();
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        for expected in [
            "Bkpt",
            "Source",
            ".text — user code · 12 words",
            ".ktext — kernel code",
            "main",
            "0x00400014",
            "0x2108ffff",
            "addi $t0, $t0, -1",
            "bne $t0, $zero, loop",
            "jal func",
            "lui $at, 0x1001",
            "la $a0, msg",
            "↳ la $a0, msg  [2/2]",
            ".word 0xffffffff",
            "eret",
            "Source changed",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        assert!(!text.contains("0010 0001 0000 1000"), "binary column is off by default");
        panel.show_binary = true;
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("0010 0001 0000 1000 1111 1111 1111 1111"), "{text}");
    }

    #[test]
    fn renders_an_empty_program() {
        let mut h = Harness::new(loaded_machine(Program::default()));
        let mut panel = TextSegmentPanel::new();
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(panel.cache.as_ref().is_some_and(|(_, m)| m.rows.is_empty()));
    }

    #[test]
    fn renders_every_row_with_the_pc_anywhere() {
        let program = sample_program();
        let addrs: Vec<u32> = program.text.iter().map(|e| e.addr).collect();
        let mut h = Harness::new(loaded_machine(program));
        let mut panel = TextSegmentPanel::new();
        for (k, addr) in addrs.iter().enumerate() {
            h.machine.cpu.set_pc(*addr);
            panel.show_binary = k % 2 == 0;
            h.settings.reg_names = k % 3 != 0;
            h.frames(2, |ui, cx| panel.ui(ui, cx));
            assert_eq!(panel.last_pc, Some(*addr));
        }
        // A PC outside the program (e.g. after dropping off the end) is harmless.
        h.machine.cpu.set_pc(TEXT_BASE + 0x1000);
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(h.actions.is_empty());
    }

    #[test]
    fn mouse_clicks_select_toggle_and_open_source() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = TextSegmentPanel::new();
        h.frames(3, |ui, cx| panel.ui(ui, cx));

        // A click on a row selects it and tells the Inspector.
        h.click_text("0x00400014", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.selected, Some(TEXT_BASE + 20));
        assert_eq!(h.nav.inspect_addr, Some(TEXT_BASE + 20));
        assert!(h.actions.is_empty(), "{:?}", h.actions);

        // A double-click opens the source line.
        h.click_text("0x00400018", true, |ui, cx| panel.ui(ui, cx));
        assert!(h.actions.contains(&Action::GotoSource(SourceLoc::new(0, 10))), "{:?}", h.actions);
        assert_eq!(panel.selected, Some(TEXT_BASE + 24));
        h.actions.clear();

        // A click in the Bkpt column toggles a breakpoint without selecting.
        let row = h.text_rect("0x00400004").unwrap();
        let column = h.text_rect("Bkpt").unwrap();
        h.click_at(pos2(column.left() + 6.0, row.center().y), false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.actions, vec![Action::ToggleBreakpoint(TEXT_BASE + 4)]);
        assert_eq!(panel.selected, Some(TEXT_BASE + 24));

        // Arrow keys move the selection while the pointer is over the table.
        let over_table = h.text_rect("0x00400000").unwrap().center();
        h.press_key(egui::Key::ArrowDown, over_table, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.selected, Some(TEXT_BASE + 28));
        assert_eq!(h.nav.inspect_addr, Some(TEXT_BASE + 28));
        h.press_key(egui::Key::ArrowUp, over_table, |ui, cx| panel.ui(ui, cx));
        h.press_key(egui::Key::ArrowUp, over_table, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.selected, Some(TEXT_BASE + 20));
        // Not while typing in the go-to box.
        h.click_text("address or label", false, |ui, cx| panel.ui(ui, cx));
        h.press_key(egui::Key::ArrowUp, over_table, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.selected, Some(TEXT_BASE + 20));
    }

    #[test]
    fn navigation_reveals_without_selecting() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = TextSegmentPanel::new();
        h.nav.text_addr = Some(TEXT_BASE + 20);
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        // Programmatic navigation scrolls to the row and tints it, but does
        // not select it: that would pin the Inspector.
        assert_eq!(panel.selected, None);
        assert_eq!(h.nav.inspect_addr, None);
        assert_eq!(panel.flash.map(|(a, _)| a), Some(TEXT_BASE + 20));
        assert!(h.nav.text_addr.is_none());
        assert!(panel.note.is_none());

        // Between two words: the next word is shown, with an explanation.
        h.nav.text_addr = Some(TEXT_BASE + 22);
        h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.flash.map(|(a, _)| a), Some(TEXT_BASE + 24));
        assert!(panel.note.as_ref().is_some_and(|n| !n.error));

        // Outside the code: an error and nothing else changes.
        h.nav.text_addr = Some(DATA_BASE);
        h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert!(panel.note.as_ref().is_some_and(|n| n.error));
        assert_eq!(panel.selected, None);

        // The PC row (assemble, reset, pause) is highlighted anyway: no tint.
        h.nav.text_addr = Some(TEXT_BASE);
        h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.flash, None);
        assert_eq!(panel.selected, None);

        // The tint fades out.
        h.nav.text_addr = Some(TEXT_BASE + 8);
        h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert!(panel.flash.is_some());
        h.frames((FLASH_SECONDS * 60.0) as usize + 5, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.flash, None);
        assert!(h.actions.is_empty());
    }

    #[test]
    fn the_goto_box_selects_and_inspects() {
        let program = sample_program();
        let mut h = Harness::new(loaded_machine(program.clone()));
        let mut panel = TextSegmentPanel::new();
        h.frames(1, |ui, cx| panel.ui(ui, cx));
        let model = RowModel::build(&program.text);
        h.frames(1, |_, cx| panel.go_to(TEXT_BASE + 20, GoTo::Select, Some(TEXT_BASE), 0.0, &program, &model, cx));
        assert_eq!(panel.selected, Some(TEXT_BASE + 20));
        assert_eq!(h.nav.inspect_addr, Some(TEXT_BASE + 20));
        assert_eq!(panel.flash, None);
    }

    /// After Assemble the shell points the Text Segment at the PC, and after
    /// each pause at the new PC: the Inspector must keep following the PC.
    #[test]
    fn assembling_and_stepping_keep_the_inspector_following_the_pc() {
        use crate::panels::inspector::InspectorPanel;
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut text = TextSegmentPanel::new();
        let mut inspector = InspectorPanel::new();
        let mut both = |ui: &mut egui::Ui, cx: &mut PanelCtx| {
            ui.columns(2, |cols| {
                text.ui(&mut cols[0], cx);
                inspector.ui(&mut cols[1], cx);
            });
        };
        h.nav.text_addr = Some(h.machine.cpu.pc);
        let shown = h.frames(3, &mut both);
        assert!(shown.contains("next to execute"), "{shown}");
        for k in 1..=4 {
            let pc = TEXT_BASE + 4 * k;
            h.machine.cpu.set_pc(pc);
            h.nav.text_addr = Some(pc);
            let shown = h.frames(2, &mut both);
            assert!(shown.contains("next to execute"), "PC {pc:#x}: {shown}");
        }
        assert!(h.nav.inspect_addr.is_none());
        assert!(inspector.follows_pc(), "programmatic navigation must not pin the Inspector");
        assert_eq!(text.selected, None, "nothing is selected until the user clicks");

        // A click still pins it.
        let mut both = |ui: &mut egui::Ui, cx: &mut PanelCtx| {
            ui.columns(2, |cols| {
                text.ui(&mut cols[0], cx);
                inspector.ui(&mut cols[1], cx);
            });
        };
        h.click_text("0x00400018", false, &mut both);
        assert_eq!(text.selected, Some(TEXT_BASE + 24));
        assert!(!inspector.follows_pc());
    }

    #[test]
    fn row_events_become_actions() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = TextSegmentPanel::new();
        let loc = SourceLoc::new(0, 9);
        let mut pending = vec![
            RowEvent::ToggleBreakpoint(TEXT_BASE),
            RowEvent::RunTo(TEXT_BASE + 8),
            RowEvent::GotoSource(loc),
            RowEvent::ShowInMemory(TEXT_BASE),
            RowEvent::Reference(Op::Addi),
            RowEvent::Inspect(TEXT_BASE + 4),
            RowEvent::Copy("0x00400000".into()),
            RowEvent::Select(TEXT_BASE + 12),
        ];
        h.frames(1, |ui, cx| {
            for event in pending.drain(..) {
                panel.apply(event, ui, cx);
            }
        });
        assert_eq!(
            h.actions,
            vec![
                Action::ToggleBreakpoint(TEXT_BASE),
                Action::RunTo(TEXT_BASE + 8),
                Action::GotoSource(loc),
                Action::ShowInMemory(TEXT_BASE),
                Action::ShowReference(RefTarget::Instruction(Op::Addi)),
                Action::Focus(Tab::Inspector),
            ]
        );
        assert_eq!(panel.selected, Some(TEXT_BASE + 12));
        assert_eq!(h.nav.inspect_addr, Some(TEXT_BASE + 12));
    }

    #[test]
    fn a_new_program_rebuilds_the_rows() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = TextSegmentPanel::new();
        panel.selected = Some(TEXT_BASE + 40);
        h.frames(1, |ui, cx| panel.ui(ui, cx));
        let first = panel.cache.as_ref().map(|(_, m)| Arc::clone(m)).unwrap();
        h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert!(Arc::ptr_eq(&first, &panel.cache.as_ref().unwrap().1), "model is cached between frames");

        let mut smaller = sample_program();
        smaller.text.truncate(3);
        h.machine.program = Some(Arc::new(smaller));
        h.frames(1, |ui, cx| panel.ui(ui, cx));
        let rebuilt = &panel.cache.as_ref().unwrap().1;
        assert!(!Arc::ptr_eq(&first, rebuilt));
        assert_eq!(rebuilt.rows.len(), 4);
        // The selected word no longer exists.
        assert_eq!(panel.selected, None);
    }
}
