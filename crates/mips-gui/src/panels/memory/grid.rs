//! Drawing of the word and byte views (and the shared virtual-table
//! machinery the stack view uses too).
//!
//! The table is drawn by hand inside a `ScrollArea::show_viewport`: only the
//! visible rows are read from memory and painted, so a 1 MiB window (65 536
//! rows) costs the same as a screenful. The column header is painted last at
//! the top of the viewport so it stays visible ("sticky") while scrolling
//! vertically, yet scrolls horizontally with the columns.

use super::model::{
    DOUBLE_CELL_CHARS, ROW_BYTES, RowData, byte_cell_chars, byte_cell_text, describe_pointer, double_around,
    double_cell_text, label_with_offset, labels_in_range, nearest_label, right_aligned, row_address, window_rows,
    word_cell_chars, word_cell_text,
};
use super::{MemKey, MemoryPanel, ViewMode};
use crate::format::{self, NumFormat};
use crate::panels::registers::edit::show_inline_editor;
use crate::panels::registers::values;
use crate::panels::{Action, PanelCtx};
use crate::theme::{self, Palette};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, pos2, vec2};
use mips_core::cpu::CpuState;
use mips_core::isa::registers::{FP, GP, SP};
use mips_core::isa::{DisasmOptions, decode, disassemble};
use mips_core::layout::Segment;
use mips_core::program::{Program, Symbol};
use std::collections::HashSet;
use std::sync::Arc;

/// Font measurements for laying out monospace columns.
pub(super) struct Metrics {
    pub font: FontId,
    /// Width of one monospace character.
    pub cw: f32,
    /// Height of one table row.
    pub row_h: f32,
}

impl Metrics {
    pub fn new(ui: &egui::Ui) -> Self {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let cw = ui.fonts_mut(|f| f.glyph_width(&font, '0')).max(1.0);
        let text_h = ui.text_style_height(&egui::TextStyle::Monospace);
        Self { font, cw, row_h: (text_h + 4.0).round() }
    }
}

/// Everything the row painters need, captured once per frame.
pub(super) struct FrameData<'a> {
    pub pal: Palette,
    pub m: Metrics,
    pub fmt: NumFormat,
    /// The word view shows 8-byte doubles (the Double format).
    pub double: bool,
    pub cpu: CpuState,
    pub program: Option<Arc<Program>>,
    pub heap_ptr: u32,
    pub editable: bool,
    pub highlight: bool,
    pub reg_names: bool,
    pub recent: &'a HashSet<u32>,
    pub last: HashSet<u32>,
    pub text: Color32,
    pub stripe: Color32,
    pub header_bg: Color32,
    /// Registers marked in the views: name, value, colour.
    pub pointers: [(&'static str, u32, Color32); 3],
}

impl<'a> FrameData<'a> {
    pub fn new(ui: &egui::Ui, cx: &PanelCtx<'a>) -> Self {
        let pal = theme::palette(ui);
        let cpu = cx.machine.cpu;
        let run = cx.run;
        Self {
            pal,
            m: Metrics::new(ui),
            fmt: cx.settings.mem_format,
            double: super::double_view(ui.ctx(), cx.settings.mem_format),
            cpu,
            program: cx.machine.program.clone(),
            heap_ptr: cx.machine.sys.heap_ptr,
            editable: cx.can_edit_state(),
            highlight: cx.settings.highlight_changes,
            reg_names: cx.settings.reg_names,
            recent: &run.recent_writes,
            last: cx.machine.last_writes.iter().copied().collect(),
            text: ui.visuals().text_color(),
            stripe: ui.visuals().faint_bg_color,
            header_bg: ui.visuals().panel_fill,
            pointers: [
                ("$sp", cpu.reg(SP), pal.fields[1]),
                ("$fp", cpu.reg(FP), pal.fields[4]),
                ("$gp", cpu.reg(GP), pal.fields[2]),
            ],
        }
    }

    /// Whether byte `a` should be highlighted as recently written.
    pub fn written(&self, a: u32) -> bool {
        self.highlight && (self.recent.contains(&a) || self.last.contains(&a))
    }

    pub fn symbols(&self) -> &[Symbol] {
        self.program.as_deref().map(|p| p.symbols.as_slice()).unwrap_or(&[])
    }

    /// Colour of a value: changed > zero (muted) > normal.
    pub fn value_color(&self, written: bool, zero: bool) -> Color32 {
        if written {
            self.pal.changed
        } else if zero {
            self.pal.muted
        } else {
            self.text
        }
    }
}

/// Result of drawing a virtual table.
pub(super) struct TableOut {
    /// First row under the header.
    pub top_row: usize,
    /// Rows that fit below the header.
    pub visible_rows: usize,
    /// Pointer is over the table.
    pub hovered: bool,
}

/// Draw `rows` rows of height `m.row_h`, calling `draw_row(ui, index, rect)`
/// only for visible rows, then the sticky header via
/// `draw_header(painter, rect)`. `min_width` is the narrowest the content may
/// get before a horizontal scroll bar appears; rows are stretched to fill
/// wider panels (so the last column can use the extra space).
#[allow(clippy::too_many_arguments)]
pub(super) fn virtual_table(
    ui: &mut egui::Ui,
    id_salt: &str,
    rows: usize,
    m: &Metrics,
    min_width: f32,
    header_bg: Color32,
    scroll_to_row: Option<usize>,
    mut draw_row: impl FnMut(&mut egui::Ui, usize, Rect),
    draw_header: impl FnOnce(&egui::Painter, Rect),
) -> TableOut {
    let header_h = m.row_h;
    let row_h = m.row_h;
    let mut area = egui::ScrollArea::both().id_salt(id_salt).auto_shrink([false, false]);
    if let Some(r) = scroll_to_row {
        area = area.vertical_scroll_offset(r.min(rows.saturating_sub(1)) as f32 * row_h);
    }
    let out = area.show_viewport(ui, |ui, viewport| {
        let origin = ui.max_rect().min;
        let width = min_width.max(viewport.width());
        let total_h = header_h + rows as f32 * row_h;
        let first = (((viewport.min.y - header_h) / row_h).floor().max(0.0) as usize).min(rows);
        let last = ((((viewport.max.y - header_h) / row_h).ceil().max(0.0) as usize) + 1).min(rows);
        for r in first..last {
            let rect = Rect::from_min_size(pos2(origin.x, origin.y + header_h + r as f32 * row_h), vec2(width, row_h));
            draw_row(ui, r, rect);
        }
        // Sticky header on top of the rows.
        let header = Rect::from_min_size(pos2(origin.x, origin.y + viewport.min.y), vec2(width, header_h));
        ui.painter().rect_filled(header, 0.0, header_bg);
        draw_header(ui.painter(), header);
        // Block hovering/clicking the rows hidden behind the header.
        let _ = ui.interact(header, ui.id().with("sticky_header"), Sense::click());
        ui.set_min_width(min_width);
        ui.set_min_height(total_h);
    });
    let offset = out.state.offset.y.max(0.0);
    let visible_h = (out.inner_rect.height() - header_h).max(row_h);
    TableOut {
        top_row: ((offset / row_h).round() as usize).min(rows.saturating_sub(1)),
        visible_rows: ((visible_h / row_h).floor() as usize).max(1),
        hovered: ui.rect_contains_pointer(out.inner_rect),
    }
}

/// Paint `text` inside `cell`, left- or right-aligned, clipped to the cell.
pub(super) fn paint_cell_text(
    painter: &egui::Painter,
    cell: Rect,
    text: &str,
    font: &FontId,
    color: Color32,
    right: bool,
) {
    let painter = painter.with_clip_rect(cell.intersect(painter.clip_rect()));
    let (pos, align) = if right {
        (pos2(cell.right(), cell.center().y), Align2::RIGHT_CENTER)
    } else {
        (pos2(cell.left(), cell.center().y), Align2::LEFT_CENTER)
    };
    painter.text(pos, align, text, font.clone(), color);
}

/// Paint coloured text runs left to right from `pos`, clipped to `clip`.
pub(super) fn paint_runs(
    painter: &egui::Painter,
    clip: Rect,
    mut pos: Pos2,
    runs: &[(String, Color32)],
    font: &FontId,
    cw: f32,
) {
    let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
    for (text, color) in runs {
        let r = painter.text(pos, Align2::LEFT_CENTER, text, font.clone(), *color);
        pos.x = r.right() + cw;
    }
}

/// Small triangle in the top-left corner of a cell: "a label starts here".
pub(super) fn paint_label_mark(painter: &egui::Painter, cell: Rect, color: Color32) {
    let s = (cell.height() * 0.35).clamp(4.0, 8.0);
    let p = cell.left_top();
    painter.add(egui::Shape::convex_polygon(vec![p, p + vec2(s, 0.0), p + vec2(0.0, s)], color, Stroke::NONE));
}

/// Column positions (x offsets from the row's left edge) of the word/byte grid.
struct GridCols {
    addr: (f32, f32),
    cells: Vec<(f32, f32)>,
    ascii: (f32, f32),
    notes: f32,
    width: f32,
}

fn grid_cols(mode: ViewMode, fmt: NumFormat, double: bool, cw: f32) -> GridCols {
    let pad = cw * 0.5;
    let mut x = pad;
    let addr = (x, 10.0 * cw);
    x += addr.1 + 1.5 * cw;
    let mut cells = Vec::new();
    if mode == ViewMode::Bytes {
        let w = byte_cell_chars(fmt) as f32 * cw;
        let gap = if byte_cell_chars(fmt) <= 2 { 0.7 * cw } else { cw };
        for i in 0..16 {
            cells.push((x, w));
            x += w + gap;
            if i == 7 {
                x += 0.8 * cw;
            }
        }
    } else if double {
        let w = DOUBLE_CELL_CHARS as f32 * cw;
        for _ in 0..2 {
            cells.push((x, w));
            x += w + 1.2 * cw;
        }
    } else {
        let w = word_cell_chars(fmt) as f32 * cw;
        for _ in 0..4 {
            cells.push((x, w));
            x += w + 1.2 * cw;
        }
    }
    x += cw;
    let ascii = (x, 16.0 * cw);
    x += ascii.1 + 1.5 * cw;
    let notes = x;
    // Room for a register tag and a short label before scrolling sideways.
    GridCols { addr, cells, ascii, notes, width: notes + 10.0 * cw }
}

fn sub_rect(row: Rect, (x, w): (f32, f32)) -> Rect {
    Rect::from_min_size(pos2(row.left() + x, row.top()), vec2(w, row.height()))
}

/// Draw the word or byte view.
pub(super) fn show(panel: &mut MemoryPanel, ui: &mut egui::Ui, cx: &mut PanelCtx) {
    let fd = FrameData::new(ui, cx);
    let mode = panel.mode;
    let cols = grid_cols(mode, fd.fmt, fd.double, fd.m.cw);
    let rows = window_rows(panel.window_base);
    let scroll = panel.scroll_to_row.take();
    let header_font = fd.m.font.clone();
    let header_cw = fd.m.cw;
    let muted = fd.pal.muted;
    let header_bg = fd.header_bg;
    let fmt = fd.fmt;
    // Doubles are numbers: right-aligned like floats.
    let right = right_aligned(fmt) || (fd.double && mode == ViewMode::Words);
    let out = virtual_table(
        ui,
        "memory_grid",
        rows,
        &fd.m,
        cols.width,
        header_bg,
        scroll,
        |ui, r, rect| draw_row(panel, ui, cx, &fd, &cols, r, rect),
        |painter, rect| {
            let cell = |c: (f32, f32)| sub_rect(rect, c);
            paint_cell_text(painter, cell(cols.addr), "Address", &header_font, muted, false);
            let step = 16 / cols.cells.len();
            for (i, &c) in cols.cells.iter().enumerate() {
                // Wide enough for "+c" even in the narrow ASCII byte view.
                let c = (c.0, c.1.max(2.0 * header_cw));
                paint_cell_text(painter, cell(c), &format!("+{:x}", i * step), &header_font, muted, right);
            }
            paint_cell_text(painter, cell(cols.ascii), "ASCII", &header_font, muted, false);
            paint_cell_text(
                painter,
                cell((cols.notes, rect.width() - cols.notes)),
                "Notes",
                &header_font,
                muted,
                false,
            );
        },
    );
    panel.grid_top_row = out.top_row;
    panel.visible_rows = out.visible_rows;
    panel.hovered = out.hovered;
    let shown = out.visible_rows.min(rows.saturating_sub(out.top_row));
    let start = row_address(panel.window_base, out.top_row);
    cx.nav.memory_view = Some(super::view_range(start, shown as u64 * u64::from(ROW_BYTES)));
}

#[allow(clippy::too_many_arguments)]
fn draw_row(
    panel: &mut MemoryPanel,
    ui: &mut egui::Ui,
    cx: &mut PanelCtx,
    fd: &FrameData,
    cols: &GridCols,
    r: usize,
    rect: Rect,
) {
    let addr = row_address(panel.window_base, r);
    let row = RowData::read(&cx.machine.mem, addr, |a| fd.written(a));
    let painter = ui.painter().clone();
    if r % 2 == 1 {
        painter.rect_filled(rect, 0.0, fd.stripe);
    }

    // Address.
    let addr_rect = sub_rect(rect, cols.addr);
    paint_cell_text(&painter, addr_rect, &format::hex32(addr), &fd.m.font, fd.pal.muted, false);
    ui.interact(addr_rect, ui.id().with(("mem_addr", addr)), Sense::hover()).on_hover_ui(|ui| {
        ui.label(format!(
            "Row address {} ({} segment). Each row holds the 16 bytes {} .. {}.",
            format::hex32(addr),
            Segment::of(addr).name(),
            format::hex32(addr),
            format::hex32(addr.wrapping_add(15))
        ));
    });

    // Value cells. An open editor is drawn last so it covers its neighbours.
    let mut editor: Option<(Rect, f32)> = None;
    match panel.mode {
        ViewMode::Bytes => {
            for (i, &col) in cols.cells.iter().enumerate() {
                let cell = sub_rect(rect, col);
                editor = editor.or(draw_byte_cell(panel, ui, cx, fd, &painter, cell, &row, i));
            }
        }
        _ if fd.double => {
            for (i, &col) in cols.cells.iter().enumerate() {
                let cell = sub_rect(rect, col);
                editor = editor.or(draw_double_cell(panel, ui, cx, fd, &painter, cell, &row, i));
            }
        }
        _ => {
            for (i, &col) in cols.cells.iter().enumerate() {
                let cell = sub_rect(rect, col);
                let (a, v, w) = (row.word_addr(i), row.word(i), row.word_written(i));
                editor = editor.or(draw_word_cell(panel, ui, cx, fd, &painter, cell, a, v, w, &[]));
            }
        }
    }

    // ASCII column.
    let ascii_rect = sub_rect(rect, cols.ascii);
    for (k, &b) in row.bytes.iter().enumerate() {
        let x = ascii_rect.left() + k as f32 * fd.m.cw;
        let color = fd.value_color(row.byte_written(k), !(0x20..0x7f).contains(&b));
        painter.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, format::printable(b), fd.m.font.clone(), color);
    }
    ui.interact(ascii_rect, ui.id().with(("mem_ascii", addr)), Sense::hover()).on_hover_ui(|ui| {
        ui.label(RichText::new(format!("\"{}\"", row.ascii())).monospace());
        ui.label("The same 16 bytes as ASCII characters, lowest address first ('.' = not printable).");
    });

    // Notes: registers pointing into the row, then labels.
    let mut runs: Vec<(String, Color32)> = Vec::new();
    for &(name, value, color) in &fd.pointers {
        if value.wrapping_sub(addr) < ROW_BYTES {
            runs.push((format!("◀{name}"), color));
        }
    }
    let labels = labels_in_range(fd.symbols(), addr, addr as u64 + ROW_BYTES as u64);
    for s in labels {
        runs.push((s.name.clone(), fd.pal.syn_label));
    }
    if !runs.is_empty() {
        let notes_rect = Rect::from_min_max(pos2(rect.left() + cols.notes, rect.top()), rect.right_bottom());
        paint_runs(&painter, notes_rect, pos2(notes_rect.left(), rect.center().y), &runs, &fd.m.font, fd.m.cw);
        ui.interact(notes_rect, ui.id().with(("mem_notes", addr)), Sense::hover()).on_hover_ui(|ui| {
            for &(name, value, color) in &fd.pointers {
                if value.wrapping_sub(addr) < ROW_BYTES {
                    let text =
                        format!("{name} = {} points into this row (byte +{:x}).", format::hex32(value), value - addr);
                    ui.label(RichText::new(text).color(color));
                }
            }
            for s in labels {
                ui.label(format!("Label {} = {} (defined on line {}).", s.name, format::hex32(s.addr), s.loc.line));
            }
        });
    }

    if let Some((edit_rect, width)) = editor
        && let Some(edit) = panel.edit.as_mut()
    {
        let event = show_inline_editor(ui, Some(edit_rect), width, edit);
        panel.edit_drawn = true;
        panel.handle_edit_event(ui, cx, event);
    }
}

/// Outline the cell for every marked register pointing into `[start, start+len)`.
fn paint_pointer_outlines(painter: &egui::Painter, fd: &FrameData, cell: Rect, start: u32, len: u32) {
    let mut inset = 0.0;
    for &(_, value, color) in &fd.pointers {
        if value.wrapping_sub(start) < len {
            painter.rect_stroke(cell.shrink(inset), 2.0, Stroke::new(1.5, color), StrokeKind::Inside);
            inset += 2.0;
        }
    }
}

/// Draw one word cell (word and stack views). `extra` lines are added to its
/// tooltip. Returns where to put the editor if this word is being edited.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_word_cell(
    panel: &mut MemoryPanel,
    ui: &mut egui::Ui,
    cx: &mut PanelCtx,
    fd: &FrameData,
    painter: &egui::Painter,
    cell: Rect,
    addr: u32,
    value: u32,
    written: bool,
    extra: &[String],
) -> Option<(Rect, f32)> {
    let key = MemKey::Word(addr);
    let outline = cell.expand2(vec2(fd.m.cw * 0.3, 0.0));
    if panel.edit.as_ref().is_some_and(|e| e.key == key) {
        let width = outline.width().max(fd.m.cw * 13.0);
        return Some((Rect::from_min_size(outline.min, vec2(width, outline.height())), width));
    }

    let is_pc = addr == fd.cpu.pc && Segment::of(addr).is_code();
    if written {
        painter.rect_filled(outline, 2.0, fd.pal.changed_bg);
    } else if is_pc {
        painter.rect_filled(outline, 2.0, fd.pal.current_line_bg);
    }
    let text = word_cell_text(value, fd.fmt);
    paint_cell_text(painter, cell, &text, &fd.m.font, fd.value_color(written, value == 0), right_aligned(fd.fmt));
    if !labels_in_range(fd.symbols(), addr, addr as u64 + 4).is_empty() {
        paint_label_mark(painter, outline, fd.pal.syn_label);
    }
    paint_pointer_outlines(painter, fd, outline, addr, 4);
    if panel.selected.is_some_and(|s| s & !3 == addr) {
        painter.rect_stroke(outline.expand(1.0), 2.0, Stroke::new(2.0, fd.pal.pc_marker), StrokeKind::Outside);
    }

    let resp = ui.interact(outline, ui.id().with(("mem_word", addr)), Sense::click());
    if resp.hovered() {
        painter.rect_stroke(outline, 2.0, Stroke::new(1.0, fd.pal.muted), StrokeKind::Inside);
    }
    let pair = double_around(&cx.machine.mem, addr);
    let resp = resp.on_hover_ui(|ui| word_tooltip(ui, fd, addr, value, written, extra, pair));
    if resp.clicked() {
        panel.selected = Some(addr);
    }
    if resp.double_clicked() {
        panel.begin_edit(ui, cx, key);
    }
    resp.context_menu(|ui| word_menu(panel, ui, cx, fd, addr, value));
    None
}

/// Draw one double cell (word view in the Double format): the 8 bytes at
/// `row.double_addr(i)`, low word first. Returns where to put the editor if
/// this double is being edited.
#[allow(clippy::too_many_arguments)]
fn draw_double_cell(
    panel: &mut MemoryPanel,
    ui: &mut egui::Ui,
    cx: &mut PanelCtx,
    fd: &FrameData,
    painter: &egui::Painter,
    cell: Rect,
    row: &RowData,
    i: usize,
) -> Option<(Rect, f32)> {
    let addr = row.double_addr(i);
    let bits = row.double(i);
    let written = row.double_written(i);
    let key = MemKey::Double(addr);
    let outline = cell.expand2(vec2(fd.m.cw * 0.3, 0.0));
    if panel.edit.as_ref().is_some_and(|e| e.key == key) {
        let width = outline.width().max(fd.m.cw * 26.0);
        return Some((Rect::from_min_size(outline.min, vec2(width, outline.height())), width));
    }
    if written {
        painter.rect_filled(outline, 2.0, fd.pal.changed_bg);
    }
    let text = double_cell_text(bits);
    paint_cell_text(painter, cell, &text, &fd.m.font, fd.value_color(written, bits == 0), true);
    if !labels_in_range(fd.symbols(), addr, addr as u64 + 8).is_empty() {
        paint_label_mark(painter, outline, fd.pal.syn_label);
    }
    paint_pointer_outlines(painter, fd, outline, addr, 8);
    if panel.selected.is_some_and(|s| s & !7 == addr) {
        painter.rect_stroke(outline.expand(1.0), 2.0, Stroke::new(2.0, fd.pal.pc_marker), StrokeKind::Outside);
    }

    let resp = ui.interact(outline, ui.id().with(("mem_double", addr)), Sense::click());
    if resp.hovered() {
        painter.rect_stroke(outline, 2.0, Stroke::new(1.0, fd.pal.muted), StrokeKind::Inside);
    }
    let resp = resp.on_hover_ui(|ui| double_tooltip(ui, fd, addr, bits, written));
    if resp.clicked() {
        panel.selected = Some(addr);
    }
    if resp.double_clicked() {
        panel.begin_edit(ui, cx, key);
    }
    resp.context_menu(|ui| {
        if ui
            .add_enabled(fd.editable, egui::Button::new("Edit double"))
            .on_disabled_hover_text("Pause the program to edit memory.")
            .clicked()
        {
            panel.begin_edit(ui, cx, key);
            ui.close();
        }
        ui.separator();
        if ui.button(format!("Copy address ({})", format::hex32(addr))).clicked() {
            ui.ctx().copy_text(format::hex32(addr));
            ui.close();
        }
        if ui.button(format!("Copy value ({text})")).clicked() {
            ui.ctx().copy_text(text.clone());
            ui.close();
        }
        if ui.button(format!("Copy bits (0x{bits:016x})")).clicked() {
            ui.ctx().copy_text(format!("0x{bits:016x}"));
            ui.close();
        }
    });
    None
}

/// Tooltip for a double: value, both words, bytes and the IEEE-754 fields.
fn double_tooltip(ui: &mut egui::Ui, fd: &FrameData, addr: u32, bits: u64, written: bool) {
    ui.set_max_width(460.0);
    let mut title = format!("Double at {}  ({})", format::hex32(addr), Segment::of(addr).name());
    if let Some((name, off)) = nearest_label(fd.symbols(), addr, 4096) {
        title.push_str(&format!("  -  {}", label_with_offset(name, off)));
    }
    ui.label(RichText::new(title).strong());
    let (lo, hi) = (bits as u32, (bits >> 32) as u32);
    egui::Grid::new("mem_double_tip").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
        let rows = [
            ("Double", format::double_text(f64::from_bits(bits))),
            ("Bits", format!("0x{bits:016x}")),
            ("Low word", format!("{} at {}", format::hex32(lo), format::hex32(addr))),
            ("High word", format!("{} at {}", format::hex32(hi), format::hex32(addr.wrapping_add(4)))),
            ("Bytes", format!("{}  {}", values::le_bytes_text(lo), values::le_bytes_text(hi))),
        ];
        for (label, text) in rows {
            ui.label(RichText::new(label).weak());
            ui.label(RichText::new(text).monospace());
            ui.end_row();
        }
    });
    ui.label(RichText::new(values::explain_f64(bits)).monospace().small());
    ui.label(
        RichText::new(
            "A double takes 8 bytes: the low word comes first in memory, as .double and sdc1 store it \
             (ldc1 $f0 loads the low word into $f0 and the high word into $f1).",
        )
        .small()
        .weak(),
    );
    if written {
        ui.label(RichText::new("Written during the last step / run.").color(fd.pal.changed));
    }
    tooltip_footer(ui, fd, "double");
}

/// Draw one byte cell. Returns where to put the editor if this byte is being edited.
#[allow(clippy::too_many_arguments)]
fn draw_byte_cell(
    panel: &mut MemoryPanel,
    ui: &mut egui::Ui,
    cx: &mut PanelCtx,
    fd: &FrameData,
    painter: &egui::Painter,
    cell: Rect,
    row: &RowData,
    i: usize,
) -> Option<(Rect, f32)> {
    let addr = row.addr.wrapping_add(i as u32);
    let b = row.bytes[i];
    let written = row.byte_written(i);
    let key = MemKey::Byte(addr);
    let outline = cell.expand2(vec2(fd.m.cw * 0.25, 0.0));
    if panel.edit.as_ref().is_some_and(|e| e.key == key) {
        let width = fd.m.cw * 8.0;
        return Some((Rect::from_min_size(outline.min, vec2(width, outline.height())), width));
    }
    if written {
        painter.rect_filled(outline, 2.0, fd.pal.changed_bg);
    }
    let text = byte_cell_text(b, fd.fmt);
    let zero = if fd.fmt == NumFormat::Ascii { !(0x20..0x7f).contains(&b) } else { b == 0 };
    paint_cell_text(painter, cell, &text, &fd.m.font, fd.value_color(written, zero), right_aligned(fd.fmt));
    if !labels_in_range(fd.symbols(), addr, addr as u64 + 1).is_empty() {
        paint_label_mark(painter, outline, fd.pal.syn_label);
    }
    paint_pointer_outlines(painter, fd, outline, addr, 1);
    if panel.selected == Some(addr) {
        painter.rect_stroke(outline.expand(1.0), 2.0, Stroke::new(2.0, fd.pal.pc_marker), StrokeKind::Outside);
    }

    let resp = ui.interact(outline, ui.id().with(("mem_byte", addr)), Sense::click());
    if resp.hovered() {
        painter.rect_stroke(outline, 2.0, Stroke::new(1.0, fd.pal.muted), StrokeKind::Inside);
    }
    let word_addr = addr & !3;
    let word = row.word(i / 4);
    let resp = resp.on_hover_ui(|ui| byte_tooltip(ui, fd, addr, b, written, word_addr, word));
    if resp.clicked() {
        panel.selected = Some(addr);
    }
    if resp.double_clicked() {
        panel.begin_edit(ui, cx, key);
    }
    resp.context_menu(|ui| {
        if ui.add_enabled(fd.editable, egui::Button::new("Edit byte")).clicked() {
            panel.begin_edit(ui, cx, key);
            ui.close();
        }
        if ui.button("Copy address").clicked() {
            ui.ctx().copy_text(format::hex32(addr));
            ui.close();
        }
        if ui.button("Copy value").clicked() {
            ui.ctx().copy_text(format!("0x{b:02x}"));
            ui.close();
        }
    });
    None
}

/// Context menu of a word cell (word and stack views).
pub(super) fn word_menu(
    panel: &mut MemoryPanel,
    ui: &mut egui::Ui,
    cx: &mut PanelCtx,
    fd: &FrameData,
    addr: u32,
    value: u32,
) {
    if ui
        .add_enabled(fd.editable, egui::Button::new("Edit word"))
        .on_disabled_hover_text("Pause the program to edit memory.")
        .clicked()
    {
        panel.begin_edit(ui, cx, MemKey::Word(addr));
        ui.close();
    }
    ui.separator();
    if ui.button(format!("Copy address ({})", format::hex32(addr))).clicked() {
        ui.ctx().copy_text(format::hex32(addr));
        ui.close();
    }
    if ui.button(format!("Copy value ({})", format::hex32(value))).clicked() {
        ui.ctx().copy_text(format::hex32(value));
        ui.close();
    }
    let program = fd.program.as_deref();
    if describe_pointer(program, value, fd.heap_ptr).is_some() {
        ui.separator();
        if ui
            .button(format!("Follow pointer to {}", format::hex32(value)))
            .on_hover_text("Treat this word as an address and jump there.")
            .clicked()
        {
            panel.jump_to(value, super::TARGET_CONTEXT_ROWS);
            panel.selected = Some(value);
            ui.close();
        }
    }
    let has_text = |a: u32| program.is_some_and(|p| p.text_at(a).is_some());
    if has_text(addr) && ui.button("Show this instruction in the Text Segment").clicked() {
        cx.act(Action::ShowInText(addr));
        ui.close();
    }
    if value != addr && has_text(value) && ui.button("Show the code it points to in the Text Segment").clicked() {
        cx.act(Action::ShowInText(value));
        ui.close();
    }
}

/// Disassembly of `word` as if it were an instruction at `addr`.
fn as_instruction(fd: &FrameData, addr: u32, word: u32) -> Option<String> {
    let instr = decode(word)?;
    let program = fd.program.clone();
    let lookup = move |a: u32| program.as_deref().and_then(|p| p.label_at(a)).map(str::to_string);
    let opts = DisasmOptions { reg_names: fd.reg_names, hex_imm: false, symbols: Some(&lookup) };
    Some(disassemble(&instr, addr, &opts))
}

/// Tooltip for a memory word: every format, bytes, instruction, pointer, markers.
pub(super) fn word_tooltip(
    ui: &mut egui::Ui,
    fd: &FrameData,
    addr: u32,
    value: u32,
    written: bool,
    extra: &[String],
    (pair_addr, pair_bits): (u32, u64),
) {
    ui.set_max_width(420.0);
    let seg = Segment::of(addr);
    let mut title = format!("Word at {}  ({})", format::hex32(addr), seg.name());
    if let Some((name, off)) = nearest_label(fd.symbols(), addr, 4096) {
        title.push_str(&format!("  -  {}", label_with_offset(name, off)));
    }
    ui.label(RichText::new(title).strong());
    for l in labels_in_range(fd.symbols(), addr.wrapping_add(1), addr as u64 + 4) {
        ui.label(format!("Label {} starts inside this word, at {}.", l.name, format::hex32(l.addr)));
    }
    for line in extra {
        ui.label(line);
    }
    egui::Grid::new("mem_word_tip").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
        for (label, text) in values::value_details(value) {
            ui.label(RichText::new(label).weak());
            ui.label(RichText::new(text).monospace());
            ui.end_row();
        }
        ui.label(RichText::new("Bytes").weak());
        ui.label(RichText::new(values::le_bytes_text(value)).monospace())
            .on_hover_text("As stored in memory, lowest address first (MIPS here is little-endian).");
        ui.end_row();
        let with = if pair_addr == addr { "with next word" } else { "with previous word" };
        ui.label(RichText::new(format!("Double ({with})")).weak()).on_hover_text(format!(
            "The 8 bytes {} .. {} read as an IEEE-754 double (low word first), as .double and ldc1 use them.",
            format::hex32(pair_addr),
            format::hex32(pair_addr.wrapping_add(7))
        ));
        ui.label(RichText::new(format::double_text(f64::from_bits(pair_bits))).monospace());
        ui.end_row();
        ui.label(RichText::new("Instruction").weak());
        match as_instruction(fd, addr, value) {
            Some(text) => ui.label(RichText::new(text).monospace().color(fd.pal.syn_instruction)),
            None => ui.label(RichText::new("(not a valid instruction)").weak()),
        };
        ui.end_row();
    });
    if !seg.is_code() {
        ui.label(RichText::new("The instruction line only matters if this word is executed as code.").small().weak());
    }
    if let Some(desc) = describe_pointer(fd.program.as_deref(), value, fd.heap_ptr) {
        ui.label(format!("As an address it points to {desc}."));
    }
    for &(name, v, color) in &fd.pointers {
        if v.wrapping_sub(addr) < 4 {
            ui.label(RichText::new(format!("{name} points here ({}).", format::hex32(v))).color(color));
        }
    }
    if written {
        ui.label(RichText::new("Written during the last step / run.").color(fd.pal.changed));
    }
    tooltip_footer(ui, fd, "word");
}

fn tooltip_footer(ui: &mut egui::Ui, fd: &FrameData, what: &str) {
    let hint = if fd.editable {
        format!("Double-click to edit this {what}; right-click for more.")
    } else {
        "Pause the program to edit memory.".to_string()
    };
    ui.label(RichText::new(hint).small().weak());
}

fn byte_tooltip(ui: &mut egui::Ui, fd: &FrameData, addr: u32, b: u8, written: bool, word_addr: u32, word: u32) {
    ui.set_max_width(380.0);
    let mut title = format!("Byte at {}  ({})", format::hex32(addr), Segment::of(addr).name());
    if let Some(l) = labels_in_range(fd.symbols(), addr, addr as u64 + 1).first() {
        title.push_str(&format!("  -  label {}", l.name));
    }
    ui.label(RichText::new(title).strong());
    egui::Grid::new("mem_byte_tip").num_columns(2).spacing([12.0, 2.0]).show(ui, |ui| {
        let rows = [
            ("Hex", format!("0x{b:02x}")),
            ("Signed", (b as i8).to_string()),
            ("Unsigned", b.to_string()),
            ("Binary", format!("{b:08b}")),
            (
                "Char",
                if (0x20..0x7f).contains(&b) { format!("'{}'", b as char) } else { "(not printable)".to_string() },
            ),
        ];
        for (label, text) in rows {
            ui.label(RichText::new(label).weak());
            ui.label(RichText::new(text).monospace());
            ui.end_row();
        }
    });
    ui.label(format!(
        "Byte {} of the word at {} = {}.",
        addr - word_addr,
        format::hex32(word_addr),
        format::hex32(word)
    ));
    if written {
        ui.label(RichText::new("Written during the last step / run.").color(fd.pal.changed));
    }
    tooltip_footer(ui, fd, "byte");
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Vec2;

    #[test]
    fn grid_columns_do_not_overlap() {
        for mode in [ViewMode::Words, ViewMode::Bytes] {
            for (fmt, double) in NumFormat::ALL.into_iter().flat_map(|f| [(f, false), (f, true)]) {
                let c = grid_cols(mode, fmt, double, 8.0);
                let cells = match (mode, double) {
                    (ViewMode::Bytes, _) => 16,
                    (_, true) => 2,
                    _ => 4,
                };
                assert_eq!(c.cells.len(), cells);
                let mut end = c.addr.0 + c.addr.1;
                for &(x, w) in &c.cells {
                    assert!(x >= end, "{mode:?} {fmt:?}");
                    end = x + w;
                }
                assert!(c.ascii.0 >= end);
                assert!(c.notes >= c.ascii.0 + c.ascii.1);
                assert!(c.width > c.notes);
            }
        }
    }

    #[test]
    fn hex_word_view_fits_a_typical_panel() {
        // 14 pt Hack is ~8.4 px per character; the default right dock is ~600 px.
        let c = grid_cols(ViewMode::Words, NumFormat::Hex, false, 8.4);
        assert!(c.notes < 600.0, "notes start at {}", c.notes);
        // Two doubles per row take less room than four floats.
        let double = grid_cols(ViewMode::Words, NumFormat::Float, true, 8.4);
        let float = grid_cols(ViewMode::Words, NumFormat::Float, false, 8.4);
        assert!(double.notes <= float.notes, "{} > {}", double.notes, float.notes);
    }

    #[test]
    fn sub_rect_positions() {
        let row = Rect::from_min_size(pos2(10.0, 20.0), Vec2::new(500.0, 18.0));
        let r = sub_rect(row, (5.0, 40.0));
        assert_eq!(r.min, pos2(15.0, 20.0));
        assert_eq!(r.size(), Vec2::new(40.0, 18.0));
    }
}
