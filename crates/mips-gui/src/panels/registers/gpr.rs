//! The general-purpose register grid (RB §3.1–3.4, boards DockRunBottom and
//! EdgeRunBottomRegisters).
//!
//! A header row (the format dropdown chip, which also holds "Highlight
//! changes", and the note of [`super::explain::header_note`]) above a grid
//! of 35 custom-painted cells: `$zero`…`$ra`, then `pc`, `hi`, `lo`, row
//! major. The grid has `clamp(floor((w + 4) / (min + 4)), 1, 4)` columns,
//! `min` being the widest name plus the widest value of the format at the
//! 10 px font; the cells use 12 px, or 11 or 10 px when the widest
//! name + value would not fit, so values never wrap or get cut.

use super::explain::RegId;
use super::model::{self, Special};
use super::{
    Editing, RegKey, RegTab, View, display_name, int_tooltip, name_tooltip, note_line, reference_of, value_menu,
};
use crate::format::{self, NumFormat};
use crate::panels::{Action, PanelCtx};
use crate::theme::Palette;
use crate::wb::chip::dropdown_chip;
use crate::wb::menu::{self, MenuItem};
use crate::wb::{TypeRole, metrics, text};
use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};

/// The format dropdown's tooltip.
pub const FORMAT_TIP: &str = "How register values are shown. Hex: raw bits; Decimal: signed (two's complement); \
                              Unsigned; Binary: all 32 bits; ASCII: the 4 bytes as characters (lowest first); \
                              Float: the bits read as an IEEE-754 single.";

/// Font sizes tried for the cells, in board px (RB §3.1 font rule).
pub const FONT_STEPS: [f32; 3] = [12.0, 11.0, 10.0];
/// Gap between cells (board px).
pub const CELL_GAP: f32 = 4.0;
/// Horizontal / vertical padding inside a cell (board px).
pub const CELL_PAD: (f32, f32) = (6.0, 3.0);
/// Gap between a cell's name and value (board px).
pub const NAME_GAP: f32 = 4.0;

/// The 35 cells in grid order.
pub fn cells() -> impl Iterator<Item = RegKey> {
    (0..32).map(RegKey::Gpr).chain([Special::Pc, Special::Hi, Special::Lo].map(RegKey::Special))
}

/// The register a cell shows, as the exception context names it.
pub fn reg_id(key: RegKey) -> Option<RegId> {
    match key {
        RegKey::Gpr(i) => Some(RegId::Gpr(i as u8)),
        RegKey::Special(Special::Pc) => Some(RegId::Pc),
        RegKey::Special(Special::Hi) => Some(RegId::Hi),
        RegKey::Special(Special::Lo) => Some(RegId::Lo),
        _ => None,
    }
}

/// The dropdown's label of a format (display only; `NumFormat::label` is unchanged).
pub fn format_label(fmt: NumFormat) -> &'static str {
    match fmt {
        NumFormat::Hex => "Hex",
        NumFormat::Signed => "Decimal (signed)",
        NumFormat::Unsigned => "Decimal (unsigned)",
        NumFormat::Binary => "Binary",
        NumFormat::Ascii => "ASCII",
        NumFormat::Float => "Float",
    }
}

/// A value as a cell shows it: compact, like Memory (`00400068`, no `0x`;
/// ASCII without quotes; binary nibble-grouped).
pub fn cell_text(v: u32, fmt: NumFormat) -> String {
    match fmt {
        NumFormat::Hex => format!("{v:08x}"),
        NumFormat::Signed => (v as i32).to_string(),
        NumFormat::Unsigned => v.to_string(),
        NumFormat::Binary => format::bin32(v),
        NumFormat::Ascii => format::ascii4(v),
        NumFormat::Float => format::float_text(f32::from_bits(v)),
    }
}

/// The widest value text of a format, in characters (floats: a long one).
pub fn nominal_chars(fmt: NumFormat) -> usize {
    match fmt {
        NumFormat::Hex => 8,
        NumFormat::Signed => 11,
        NumFormat::Unsigned => 10,
        NumFormat::Binary => 39,
        NumFormat::Ascii => 4,
        NumFormat::Float => 13,
    }
}

/// `clamp(floor((avail + gap) / (min_cell + gap)), 1, 4)`.
pub fn columns(avail: f32, min_cell: f32, gap: f32) -> usize {
    (((avail + gap) / (min_cell + gap).max(1.0)).floor() as usize).clamp(1, 4)
}

/// A cell's state, highest precedence first: bad > warn > changed > zero >
/// normal. `pc` is never "changed" (it moves with every step).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellState {
    Normal,
    /// `$zero` (its value is `disabled`).
    Zero,
    Changed,
    Warn,
    Bad,
}

/// The state of `key`'s cell.
pub fn cell_state(key: RegKey, view: &View) -> CellState {
    let id = reg_id(key);
    if id.is_some_and(|r| view.context.is_bad(r)) {
        CellState::Bad
    } else if id.is_some_and(|r| view.context.is_warn(r)) {
        CellState::Warn
    } else if view.highlight && key != RegKey::Special(Special::Pc) && key.value(&view.cpu) != key.value(&view.prev) {
        // `pc` changes with every step, so the boards never outline it as changed.
        CellState::Changed
    } else if key == RegKey::Gpr(0) {
        CellState::Zero
    } else {
        CellState::Normal
    }
}

/// Border, fill, name and value colours of a cell (RB §3.2).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellLook {
    pub border: Stroke,
    pub fill: Color32,
    pub name: Color32,
    pub value: Color32,
}

/// The look of a state.
pub fn cell_look(state: CellState, p: &Palette) -> CellLook {
    let w = p.chg_stroke.width;
    match state {
        CellState::Normal => {
            CellLook { border: Stroke::new(1.0, p.cell_border), fill: p.panel, name: p.muted, value: p.ink }
        }
        CellState::Zero => {
            CellLook { border: Stroke::new(1.0, p.cell_border), fill: p.panel, name: p.muted, value: p.disabled }
        }
        CellState::Changed => CellLook { border: p.chg_stroke, fill: p.chg_bg, name: p.chg_name, value: p.chg_value },
        CellState::Warn => {
            CellLook { border: Stroke::new(w, p.warn), fill: p.warn_line_bg, name: p.warn, value: p.ink }
        }
        CellState::Bad => CellLook { border: Stroke::new(w, p.error), fill: p.bad_bg, name: p.error, value: p.ink },
    }
}

/// The grid's geometry for a width.
#[derive(Clone, Debug, PartialEq)]
pub struct GridLayout {
    pub cols: usize,
    pub cell_w: f32,
    pub row_h: f32,
    pub gap: f32,
    /// The cells' font (12, 11 or 10 board px).
    pub font: FontId,
    /// Its size in board px.
    pub font_px: f32,
}

impl GridLayout {
    /// The geometry for `avail` points of width with these names and values.
    pub fn new(ui: &Ui, avail: f32, fmt: NumFormat, names: &[String], values: &[String]) -> Self {
        let s = metrics(ui).s;
        let gap = CELL_GAP * s;
        let base = text::font(ui, TypeRole::Values);
        let at = |px: f32| FontId::new(base.size * px / 12.0, base.family.clone());
        let char_w = |font: &FontId| ui.fonts_mut(|f| f.glyph_width(font, '0'));
        let chrome = (NAME_GAP + 2.0 * CELL_PAD.0) * s + 2.0;
        let widest_name = names.iter().map(|n| n.chars().count()).max().unwrap_or(0);
        let min_cell = (widest_name + nominal_chars(fmt)) as f32 * char_w(&at(10.0)) + chrome;
        let cols = columns(avail, min_cell, gap);
        let cell_w = ((avail - gap * (cols - 1) as f32) / cols as f32).max(1.0);
        let widest = names.iter().zip(values).map(|(n, v)| n.chars().count() + v.chars().count()).max().unwrap_or(0);
        let font_px = FONT_STEPS
            .into_iter()
            .find(|&px| widest as f32 * char_w(&at(px)) + chrome <= cell_w + 0.5)
            .unwrap_or(FONT_STEPS[2]);
        let row_h = ui.fonts_mut(|f| f.row_height(&at(12.0))) + 2.0 * CELL_PAD.1 * s + 2.0;
        Self { cols, cell_w, row_h, gap, font: at(font_px), font_px }
    }

    /// Rows needed for `n` cells.
    pub fn rows(&self, n: usize) -> usize {
        n.div_ceil(self.cols)
    }

    /// The rectangle of cell `i` in a grid starting at `origin`.
    pub fn cell_rect(&self, origin: egui::Pos2, i: usize) -> Rect {
        let (row, col) = (i / self.cols, i % self.cols);
        let min = origin + vec2(col as f32 * (self.cell_w + self.gap), row as f32 * (self.row_h + self.gap));
        Rect::from_min_size(min, vec2(self.cell_w, self.row_h))
    }
}

/// The Registers tab's view.
#[derive(Clone, Debug, Default)]
pub struct GprPanel {
    /// The grid's geometry in the last frame drawn.
    pub layout: Option<GridLayout>,
}

impl GprPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Header row, notice and grid; the edit popover when it edits a register here.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing, bounds: Rect) {
        let s = metrics(ui).s;
        ui.spacing_mut().item_spacing.y = 8.0 * s;
        header(ui, cx, view);
        editing.notice_ui(ui);
        egui::ScrollArea::vertical().id_salt("mips-gpr-grid").auto_shrink([false, false]).show(ui, |ui| {
            self.grid(ui, cx, view, editing);
        });
        editing.popover_ui(ui, cx, RegTab::Integer, bounds);
    }

    fn grid(&mut self, ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing) {
        let keys: Vec<RegKey> = cells().collect();
        let names: Vec<String> = keys.iter().map(|&k| display_name(k, view.names)).collect();
        let values: Vec<String> = keys.iter().map(|&k| cell_text(k.value(&view.cpu), view.fmt)).collect();
        let layout = GridLayout::new(ui, ui.available_width(), view.fmt, &names, &values);
        let rows = layout.rows(keys.len());
        let height = rows as f32 * layout.row_h + rows.saturating_sub(1) as f32 * layout.gap;
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        for (i, &key) in keys.iter().enumerate() {
            let rect = layout.cell_rect(area.min, i);
            if ui.is_rect_visible(rect) || editing.editing(key) {
                self.cell(ui, cx, view, editing, (key, &names[i], &values[i]), rect, &layout);
            }
        }
        self.layout = Some(layout);
    }

    #[allow(clippy::too_many_arguments)]
    fn cell(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelCtx,
        view: &View,
        editing: &mut Editing,
        (key, name, value): (RegKey, &str, &str),
        rect: Rect,
        layout: &GridLayout,
    ) {
        let p = &view.pal;
        let s = metrics(ui).s;
        let pad = CELL_PAD.0 * s + 1.0;
        let char_w = ui.fonts_mut(|f| f.glyph_width(&layout.font, '0'));
        let name_w = name.chars().count() as f32 * char_w;
        let split = (rect.left() + pad + name_w + NAME_GAP * s / 2.0).min(rect.right());
        let name_rect = Rect::from_min_max(rect.min, pos2(split, rect.bottom()));
        let value_rect = Rect::from_min_max(pos2(split, rect.top()), rect.max);
        let id = ui.id().with(("mips-gpr-cell", name_index(key)));
        let name_resp = ui.interact(name_rect, id.with("name"), Sense::click());
        let value_resp = ui.interact(value_rect, id.with("value"), Sense::click());
        let hovered = name_resp.hovered() || value_resp.hovered();
        let editing_this = editing.editing(key);
        if editing_this {
            editing.anchor(key, rect);
        }

        let state = cell_state(key, view);
        let mut look = cell_look(state, p);
        if key == RegKey::Gpr(0) {
            // Hard-wired to 0: its value is always `disabled`, outlined or not.
            look.value = p.disabled;
        }
        let radius = CornerRadius::same(p.btn_radius.min(4));
        let painter = ui.painter();
        painter.rect(rect, radius, look.fill, look.border, StrokeKind::Inside);
        if hovered {
            let inner = rect.shrink(look.border.width);
            painter.rect_stroke(inner, radius, Stroke::new(1.0, p.muted), StrokeKind::Inside);
        }
        if editing_this {
            painter.rect_stroke(rect, radius, Stroke::new(2.0, p.accent), StrokeKind::Inside);
        }
        let cy = rect.center().y;
        painter.text(pos2(rect.left() + pad, cy), Align2::LEFT_CENTER, name, layout.font.clone(), look.name);
        painter.text(pos2(rect.right() - pad, cy), Align2::RIGHT_CENTER, value, layout.font.clone(), look.value);

        // Name: what the register is for, and a click opens its Reference page.
        let role = role_of(key);
        let name_resp = name_resp.on_hover_ui(|ui| {
            name_tooltip(ui, view, name, &role, "Click to open its page in the Reference.");
        });
        if name_resp.clicked() {
            cx.act(Action::ShowReference(reference_of(key)));
        }
        // Value: every format, a double-click edits it.
        let v = key.value(&view.cpu);
        let prev = key.value(&view.prev);
        let changed = view.highlight && v != prev;
        let title = match key {
            RegKey::Gpr(i) => format!("{name}  (register {i})"),
            _ => name.to_uppercase(),
        };
        let extra = extra_lines(view, key);
        let value_resp = value_resp.on_hover_ui(|ui| {
            int_tooltip(ui, view, &title, &role, v, prev, changed, &extra);
            if matches!(state, CellState::Bad | CellState::Warn)
                && let Some(note) = &view.context.note
            {
                let color = if state == CellState::Bad { p.error } else { p.warn };
                ui.label(RichText::new(note).color(color));
            }
            let hint = if key == RegKey::Gpr(0) { "Hard-wired to 0: it cannot be edited." } else { view.edit_hint() };
            ui.label(RichText::new(hint).small().color(p.muted));
        });
        if value_resp.double_clicked() {
            editing.begin(ui, view, key, rect, view.fmt);
        }
        let min_w = 260.0 * s;
        for resp in [&name_resp, &value_resp] {
            menu::context_menu(resp, min_w, |ui| value_menu(ui, cx, view, editing, (key, name, rect)));
        }
    }
}

/// A stable index of a cell (for ids).
fn name_index(key: RegKey) -> usize {
    match key {
        RegKey::Gpr(i) => i,
        RegKey::Special(Special::Pc) => 32,
        RegKey::Special(Special::Hi) => 33,
        RegKey::Special(Special::Lo) => 34,
        _ => 35,
    }
}

/// What a register is for.
fn role_of(key: RegKey) -> model::RegRole {
    match key {
        RegKey::Special(s) => model::special_role(s),
        RegKey::Gpr(i) => model::gpr_role(i),
        _ => model::gpr_role(0),
    }
}

/// The tooltip lines only `pc` and `hi` / `lo` have.
fn extra_lines(view: &View, key: RegKey) -> Vec<String> {
    let mut extra = Vec::new();
    match key {
        RegKey::Special(Special::Pc) => {
            match &view.pc_instr {
                Some(text) => extra.push(format!("Next instruction: {text}")),
                None if view.program.is_some() => extra.push(
                    "No assembled instruction at this address: stepping from here stops the program.".to_string(),
                ),
                None => {}
            }
            if let Some(src) = &view.pc_source {
                extra.push(format!("Source {src}"));
            }
            if view.cpu.in_delay_slot {
                extra.push(format!(
                    "In a branch delay slot: afterwards execution continues at {}.",
                    format::hex32(view.cpu.npc)
                ));
            }
        }
        RegKey::Special(Special::Hi | Special::Lo) => {
            let wide = (u64::from(view.cpu.hi) << 32) | u64::from(view.cpu.lo);
            extra.push(format!("HI:LO as one 64-bit value: {} (unsigned {}).", wide as i64, wide));
        }
        _ => {}
    }
    extra
}

/// The format dropdown (with Highlight changes) and the note.
fn header(ui: &mut Ui, cx: &mut PanelCtx, view: &View) {
    let s = metrics(ui).s;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0 * s;
        let fmt = view.fmt;
        let (chip, _) = dropdown_chip(ui, "mips-reg-format", format_label(fmt), |ui| {
            for f in NumFormat::ALL {
                let item = MenuItem::new(format_label(f));
                let item = if f == fmt { item.check(true) } else { item };
                if menu::item(ui, item).clicked() {
                    cx.settings.reg_format = f;
                }
            }
            let on = cx.settings.highlight_changes;
            let item = MenuItem::new("Highlight changes")
                .check(on)
                .rule_above(true)
                .tooltip("Outline values that changed during the last step or run.");
            if menu::item(ui, item).clicked() {
                cx.settings.highlight_changes = !on;
            }
        });
        chip.on_hover_text(FORMAT_TIP);
        let width = ui.available_width();
        note_line(ui, &view.note, view.pal.muted, width);
    });
}
