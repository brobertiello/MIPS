//! The Memory tab's table (RB §6.2): the Words, Double and Bytes variants,
//! their columns, rows and cells. The virtual table, the word cell, the cell
//! states and the tooltips are shared with the Stack tab (`table.rs`).

use super::model::{
    ROW_BYTES, RowData, byte_cell_chars, byte_cell_text, double_cell_text, labels_in_range, right_aligned, row_address,
    window_rows, word_cell_chars,
};
use super::table::{
    CellState, FrameData, MenuExtras, WordCell, byte_tooltip, double_tooltip, draw_word_cell, paint_cell,
    paint_cell_text, paint_cell_text_elided, paint_glyph_text, paint_hover, paint_runs, virtual_table,
};
use super::{MemoryPanel, ViewMode};
use crate::format::{self, NumFormat};
use crate::panels::PanelCtx;
use crate::panels::memory::edit::{MemEditKey, PAUSE_TO_EDIT};
use crate::wb::menu::{self, MenuItem};
use crate::wb::metrics::text_w;
use eframe::egui::{self, Align2, Color32, Rect, RichText, Sense, pos2, vec2};
use mips_core::isa::registers::SP;
use mips_core::layout::Segment;

/// Fewest characters a double cell shows before it is cut with "…" (the
/// full value is in its tooltip).
pub const DOUBLE_MIN_CHARS: usize = 12;

/// The board widths of the table, in points at the current text size
/// (`wb::metrics::text_w`, mono): the address and ascii columns, the content
/// width of the 560 px dock the base layout is drawn for, and the width from
/// which the Notes column is shown (a 640 px dock).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Board {
    pub addr: f32,
    pub ascii: f32,
    pub base: f32,
    pub wide: f32,
}

impl Board {
    /// The board widths at `ui`'s code size.
    pub fn of(ui: &egui::Ui) -> Self {
        // A dock's content is its width less the 2 × 12 px padding and the frame.
        Self {
            addr: text_w(ui, 76.0, true),
            ascii: text_w(ui, 112.0, true),
            base: text_w(ui, 532.0, true),
            wide: text_w(ui, 612.0, true),
        }
    }
}

/// Column positions (x offsets from the row's left edge, width) of the table.
#[derive(Clone, Debug, PartialEq)]
pub struct GridCols {
    pub addr: (f32, f32),
    pub cells: Vec<(f32, f32)>,
    /// Hidden first when the cells do not fit at their format's width.
    pub ascii: Option<(f32, f32)>,
    /// Only on docks wider than the base layout needs (≥ 640 px at 100 %).
    pub notes: Option<(f32, f32)>,
    pub width: f32,
}

/// Lay out the columns for `avail` points: `address | n × 1fr | ascii`
/// (+ notes when wide). When the cells do not fit at their format's width the
/// ascii column goes first (its text stays in the tooltips), then the table
/// scrolls sideways.
pub fn grid_cols(mode: ViewMode, fmt: NumFormat, double: bool, cw: f32, b: &Board, avail: f32) -> GridCols {
    let bytes = mode == ViewMode::Bytes;
    let (n, natural, gap) = if bytes {
        let chars = byte_cell_chars(fmt);
        (16, chars as f32 * cw, if chars <= 2 { 0.7 * cw } else { cw })
    } else if double {
        (2, DOUBLE_MIN_CHARS as f32 * cw, 1.2 * cw)
    } else {
        (4, word_cell_chars(fmt) as f32 * cw, cw)
    };
    let mid = if bytes { 0.8 * cw } else { 0.0 };
    let need = n as f32 * (natural + gap) + mid;
    let notes_on = avail >= b.wide;
    let base = if notes_on { b.base } else { avail };
    let ascii_w = b.ascii.max(16.0 * cw + cw);
    let ascii = (base - b.addr - ascii_w >= need).then_some(ascii_w);
    let room = (base - b.addr - ascii.unwrap_or(0.0)).max(need);
    let slot = (room - mid) / n as f32;
    let mut x = b.addr;
    let mut cells = Vec::with_capacity(n);
    for i in 0..n {
        cells.push((x, slot - gap));
        x += slot;
        if bytes && i == 7 {
            x += mid;
        }
    }
    let ascii = ascii.map(|w| {
        let c = (x, w - cw);
        x += w;
        c
    });
    let notes = (notes_on && avail - x >= 4.0 * cw).then_some((x, avail - x));
    GridCols { addr: (0.0, b.addr), cells, ascii, notes, width: x.max(avail) }
}

fn sub_rect(row: Rect, (x, w): (f32, f32)) -> Rect {
    Rect::from_min_size(pos2(row.left() + x, row.top()), vec2(w, row.height()))
}

/// The header texts of the value columns (lowercase, RB §6.2).
pub fn cell_headers(mode: ViewMode, double: bool) -> Vec<String> {
    match (mode, double) {
        (ViewMode::Bytes, _) => (0..16).map(|i| format!("+{i:x}")).collect(),
        (_, true) => vec!["+0 (double)".into(), "+8 (double)".into()],
        _ => ["+0", "+4", "+8", "+c"].map(String::from).to_vec(),
    }
}

/// Draw the Memory table.
pub fn show(panel: &mut MemoryPanel, ui: &mut egui::Ui, cx: &mut PanelCtx) {
    let fd = FrameData::new(ui, cx);
    let mode = panel.mode;
    let cols = grid_cols(mode, fd.fmt, fd.double, fd.m.cw, &Board::of(ui), ui.available_width());
    let rows = window_rows(panel.window_base);
    let scroll = panel.scroll_to_row.take();
    let font = fd.m.font.clone();
    let muted = fd.pal.muted;
    // Decimals and floats read best right-aligned; doubles are cut on the right instead.
    let right = right_aligned(fd.fmt) && !(fd.double && mode == ViewMode::Words);
    let headers = cell_headers(mode, fd.double);
    panel.hovered_double = None;
    let out = virtual_table(
        ui,
        "memory_grid",
        rows,
        &fd.m,
        cols.width,
        scroll,
        |ui, r, rect| draw_row(panel, ui, cx, &fd, &cols, r, rect),
        |painter, rect| {
            let cell = |c: (f32, f32)| sub_rect(rect, c);
            paint_cell_text(painter, cell(cols.addr), "address", &font, muted, false);
            for (&c, h) in cols.cells.iter().zip(&headers) {
                paint_cell_text(painter, cell(c), h, &font, muted, right);
            }
            if let Some(a) = cols.ascii {
                paint_cell_text(painter, cell(a), "ascii", &font, muted, false);
            }
            if let Some(n) = cols.notes {
                paint_cell_text(painter, cell(n), "notes", &font, muted, false);
            }
        },
    );
    panel.grid_top_row = out.top_row;
    panel.visible_rows = out.visible_rows;
    panel.hovered = out.hovered;
    let shown = out.visible_rows.min(rows.saturating_sub(out.top_row));
    let start = row_address(panel.window_base, out.top_row);
    let range = super::view_range(start, shown as u64 * u64::from(ROW_BYTES));
    panel.view = range;
    cx.nav.memory_view = Some(range);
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
    let row = panel.read_row(cx, fd, addr);
    let painter = ui.painter().clone();
    // The row holding $sp: raised, its address marked ▸. The row being
    // edited is raised too.
    let sp_row = fd.cpu.reg(SP).wrapping_sub(addr) < ROW_BYTES;
    let edit_row = panel.cells.edit.as_ref().is_some_and(|e| e.key.addr().wrapping_sub(addr) < ROW_BYTES);
    if sp_row || edit_row {
        painter.rect_filled(rect, 0.0, fd.pal.raised);
    }

    let addr_rect = sub_rect(rect, cols.addr);
    if sp_row {
        paint_glyph_text(ui, &painter, addr_rect, &format!("▸{addr:08x}"), &fd.m.font, fd.pal.muted);
    } else {
        paint_cell_text(&painter, addr_rect, &format!("{addr:08x}"), &fd.m.font, fd.pal.muted, false);
    }
    let ascii_hidden = cols.ascii.is_none();
    ui.interact(addr_rect, ui.id().with(("mem_addr", addr)), Sense::hover()).on_hover_ui(|ui| {
        ui.label(format!(
            "Row address {} ({} segment). Each row holds the 16 bytes {} .. {}.",
            format::hex32(addr),
            Segment::of(addr).name(),
            format::hex32(addr),
            format::hex32(addr.wrapping_add(15))
        ));
        if sp_row {
            // Plain text: the tooltip's font has no ▸ (the kit paints it in the row).
            ui.label(format!("$sp ({}) points into this row.", format::hex32(fd.cpu.reg(SP))));
        }
        if ascii_hidden {
            ui.label(RichText::new(format!("\"{}\"", row.ascii())).monospace());
        }
    });

    // Value cells. An open editor is drawn last so it covers its neighbours.
    let mut editor: Option<Rect> = None;
    let right = right_aligned(fd.fmt);
    match panel.mode {
        ViewMode::Bytes => {
            for (i, &col) in cols.cells.iter().enumerate() {
                editor = editor.or(draw_byte_cell(panel, ui, cx, fd, &painter, sub_rect(rect, col), &row, i));
            }
        }
        ViewMode::Words if fd.double => {
            for (i, &col) in cols.cells.iter().enumerate() {
                editor = editor.or(draw_double_cell(panel, ui, cx, fd, &painter, sub_rect(rect, col), &row, i));
            }
        }
        ViewMode::Words => {
            for (i, &col) in cols.cells.iter().enumerate() {
                let w = WordCell { addr: row.word_addr(i), value: row.word(i), written: row.word_written(i), right };
                let cell = sub_rect(rect, col);
                let at = draw_word_cell(&mut panel.cells, ui, cx, fd, &painter, cell, w, &[], MenuExtras::default());
                editor = editor.or(at);
            }
        }
    }

    // ASCII column: written bytes on hi_bg.
    if let Some(col) = cols.ascii {
        let ascii_rect = sub_rect(rect, col);
        let clip = painter.with_clip_rect(ascii_rect.intersect(painter.clip_rect()));
        for (k, &b) in row.bytes.iter().enumerate() {
            let x = ascii_rect.left() + k as f32 * fd.m.cw;
            let color = if row.byte_written(k) {
                let cell = Rect::from_min_size(pos2(x, rect.top() + 1.0), vec2(fd.m.cw, rect.height() - 2.0));
                clip.rect_filled(cell, 0.0, fd.pal.hi_bg);
                fd.pal.chg_value
            } else {
                fd.value_color(!(0x20..0x7f).contains(&b))
            };
            clip.text(pos2(x, rect.center().y), Align2::LEFT_CENTER, format::printable(b), fd.m.font.clone(), color);
        }
        ui.interact(ascii_rect, ui.id().with(("mem_ascii", addr)), Sense::hover()).on_hover_ui(|ui| {
            ui.label(RichText::new(format!("\"{}\"", row.ascii())).monospace());
            ui.label("The same 16 bytes as ASCII characters, lowest address first ('.' = not printable).");
        });
    }

    // Notes (wide docks only): registers pointing into the row, then labels.
    if let Some(col) = cols.notes {
        let mut runs: Vec<(String, Color32)> = Vec::new();
        for &(name, value) in &fd.pointers {
            if value.wrapping_sub(addr) < ROW_BYTES {
                runs.push((format!("◀{name}"), fd.pal.accent));
            }
        }
        let labels = labels_in_range(fd.symbols(), addr, addr as u64 + ROW_BYTES as u64);
        for s in labels {
            runs.push((s.name.clone(), fd.pal.label));
        }
        if !runs.is_empty() {
            let notes_rect = sub_rect(rect, col);
            paint_runs(ui, &painter, notes_rect, pos2(notes_rect.left(), rect.center().y), &runs, &fd.m.font, fd.m.cw);
            ui.interact(notes_rect, ui.id().with(("mem_notes", addr)), Sense::hover()).on_hover_ui(|ui| {
                for &(name, value) in &fd.pointers {
                    if value.wrapping_sub(addr) < ROW_BYTES {
                        let text = format!(
                            "{name} = {} points into this row (byte +{:x}).",
                            format::hex32(value),
                            value - addr
                        );
                        ui.label(RichText::new(text).color(fd.pal.accent));
                    }
                }
                for s in labels {
                    ui.label(format!("Label {} = {} (defined on line {}).", s.name, format::hex32(s.addr), s.loc.line));
                }
            });
        }
    }

    if let Some(edit_rect) = editor {
        panel.cells.show_field(ui, edit_rect);
    }
}

/// Draw one double cell (the Double format): the 8 bytes at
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
) -> Option<Rect> {
    let addr = row.double_addr(i);
    let bits = row.double(i);
    let written = row.double_written(i);
    let key = MemEditKey::Double(addr);
    let outline = cell.expand2(vec2(fd.m.cw * 0.4, 0.0));
    if panel.cells.edit.as_ref().is_some_and(|e| e.key == key) {
        // The field stays inside its cell (board MemDouble), so the double
        // beside it stays readable; long texts scroll inside the field.
        let width = outline.width().max(fd.m.cw * DOUBLE_MIN_CHARS as f32);
        return Some(Rect::from_min_size(outline.min, vec2(width, outline.height())));
    }
    let st = CellState {
        written,
        pc: false,
        selected: panel.cells.selected.is_some_and(|s| s & !7 == addr),
        bad: fd.is_bad(addr, 8),
        blocked: panel.cells.blocked_key(fd.now) == Some(key),
        label: !labels_in_range(fd.symbols(), addr, addr as u64 + 8).is_empty(),
        zero: bits == 0,
    };
    let look = paint_cell(painter, fd, outline, &st);
    let text = double_cell_text(bits);
    paint_cell_text_elided(painter, cell.shrink2(vec2(fd.m.cw * 0.2, 0.0)), &text, &look.font, look.text);

    let resp = ui.interact(outline, ui.id().with(("mem_double", addr)), Sense::click());
    if resp.hovered() {
        paint_hover(painter, fd, outline);
        panel.hovered_double = Some((addr, bits));
    }
    let resp = resp.on_hover_ui(|ui| double_tooltip(ui, fd, addr, bits, written));
    if resp.clicked() {
        panel.cells.selected = Some(addr);
    }
    if resp.double_clicked() {
        panel.cells.begin_edit(ui, cx, key);
    }
    let cells = &mut panel.cells;
    menu::context_menu(&resp, 220.0, |ui| {
        let edit = menu::item(ui, MenuItem::new("Edit double").enabled(fd.editable).disabled_tooltip(PAUSE_TO_EDIT));
        if edit.clicked() {
            cells.begin_edit(ui, cx, key);
            ui.close();
        }
        let copy_addr = format!("Copy address ({})", format::hex32(addr));
        if menu::item(ui, MenuItem::new(&copy_addr).rule_above(true)).clicked() {
            ui.ctx().copy_text(format::hex32(addr));
            ui.close();
        }
        let copy_value = format!("Copy value ({text})");
        if menu::item(ui, MenuItem::new(&copy_value)).clicked() {
            ui.ctx().copy_text(text.clone());
            ui.close();
        }
        let copy_bits = format!("Copy bits (0x{bits:016x})");
        if menu::item(ui, MenuItem::new(&copy_bits)).clicked() {
            ui.ctx().copy_text(format!("0x{bits:016x}"));
            ui.close();
        }
    });
    None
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
) -> Option<Rect> {
    let addr = row.addr.wrapping_add(i as u32);
    let b = row.bytes[i];
    let written = row.byte_written(i);
    let key = MemEditKey::Byte(addr);
    let outline = cell.expand2(vec2(fd.m.cw * 0.3, 0.0));
    if panel.cells.edit.as_ref().is_some_and(|e| e.key == key) {
        let width = outline.width().max(fd.m.cw * 8.0);
        return Some(Rect::from_min_size(outline.min, vec2(width, outline.height())));
    }
    let zero = if fd.fmt == NumFormat::Ascii { !(0x20..0x7f).contains(&b) } else { b == 0 };
    let st = CellState {
        written,
        pc: false,
        selected: panel.cells.selected == Some(addr),
        bad: fd.is_bad(addr, 1),
        blocked: panel.cells.blocked_key(fd.now) == Some(key),
        label: !labels_in_range(fd.symbols(), addr, addr as u64 + 1).is_empty(),
        zero,
    };
    let look = paint_cell(painter, fd, outline, &st);
    let text = byte_cell_text(b, fd.fmt);
    paint_cell_text(painter, cell, &text, &look.font, look.text, right_aligned(fd.fmt));

    let resp = ui.interact(outline, ui.id().with(("mem_byte", addr)), Sense::click());
    if resp.hovered() {
        paint_hover(painter, fd, outline);
    }
    let word_addr = addr & !3;
    let word = row.word(i / 4);
    let resp = resp.on_hover_ui(|ui| byte_tooltip(ui, fd, addr, b, written, word_addr, word));
    if resp.clicked() {
        panel.cells.selected = Some(addr);
    }
    if resp.double_clicked() {
        panel.cells.begin_edit(ui, cx, key);
    }
    let cells = &mut panel.cells;
    menu::context_menu(&resp, 200.0, |ui| {
        let edit = menu::item(ui, MenuItem::new("Edit byte").enabled(fd.editable).disabled_tooltip(PAUSE_TO_EDIT));
        if edit.clicked() {
            cells.begin_edit(ui, cx, key);
            ui.close();
        }
        let copy_addr = format!("Copy address ({})", format::hex32(addr));
        if menu::item(ui, MenuItem::new(&copy_addr).rule_above(true)).clicked() {
            ui.ctx().copy_text(format::hex32(addr));
            ui.close();
        }
        let copy_value = format!("Copy value (0x{b:02x})");
        if menu::item(ui, MenuItem::new(&copy_value)).clicked() {
            ui.ctx().copy_text(format!("0x{b:02x}"));
            ui.close();
        }
    });
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Vec2;

    /// The board widths at the default sizes (code 14 pt: 14 / 13 points per px).
    fn board() -> Board {
        let k = 14.0 / 13.0;
        Board { addr: 76.0 * k, ascii: 112.0 * k, base: 532.0 * k, wide: 612.0 * k }
    }

    #[test]
    fn grid_columns_do_not_overlap() {
        for avail in [380.0, 560.0, 640.0, 900.0] {
            for mode in [ViewMode::Words, ViewMode::Bytes] {
                for (fmt, double) in NumFormat::ALL.into_iter().flat_map(|f| [(f, false), (f, true)]) {
                    let c = grid_cols(mode, fmt, double, 7.4, &board(), avail);
                    let cells = match (mode, double) {
                        (ViewMode::Bytes, _) => 16,
                        (_, true) => 2,
                        _ => 4,
                    };
                    assert_eq!(c.cells.len(), cells);
                    let mut end = c.addr.0 + c.addr.1;
                    for &(x, w) in &c.cells {
                        assert!(x >= end - 0.01 && w > 0.0, "{mode:?} {fmt:?} {avail}");
                        end = x + w;
                    }
                    if let Some(a) = c.ascii {
                        assert!(a.0 >= end);
                        end = a.0 + a.1;
                    }
                    if let Some(n) = c.notes {
                        assert!(n.0 >= end);
                    }
                    assert!(c.width >= avail);
                }
            }
        }
    }

    #[test]
    fn hex_words_fit_the_560_dock_with_ascii_and_notes_come_at_640() {
        let b = board();
        // The 560 px dock: 532 px of content at 100 % (× 14/13 at the default code size).
        let base = grid_cols(ViewMode::Words, NumFormat::Hex, false, 7.4, &b, b.base);
        assert!(base.ascii.is_some() && base.notes.is_none(), "{base:?}");
        assert_eq!(base.width, b.base, "no sideways scrolling");
        let wide = grid_cols(ViewMode::Words, NumFormat::Hex, false, 7.4, &b, 640.0 * 14.0 / 13.0);
        assert!(wide.notes.is_some(), "{wide:?}");
        assert_eq!(wide.cells, base.cells, "the cells keep the base layout; notes take the rest");
        // Floats are wider: the ascii column goes first, then the table scrolls sideways.
        let float = grid_cols(ViewMode::Words, NumFormat::Float, false, 7.4, &b, b.base);
        assert!(float.ascii.is_none() && float.width == b.base, "{float:?}");
        let binary = grid_cols(ViewMode::Words, NumFormat::Binary, false, 7.4, &b, b.base);
        assert!(binary.ascii.is_none() && binary.width > b.base, "{binary:?}");
        // Narrow docks (380 px) drop the ascii column of hex words.
        let narrow = grid_cols(ViewMode::Words, NumFormat::Hex, false, 7.4, &b, 356.0);
        assert!(narrow.ascii.is_none(), "{narrow:?}");
    }

    #[test]
    fn headers_are_lowercase_offsets() {
        assert_eq!(cell_headers(ViewMode::Words, false), ["+0", "+4", "+8", "+c"]);
        assert_eq!(cell_headers(ViewMode::Words, true), ["+0 (double)", "+8 (double)"]);
        let bytes = cell_headers(ViewMode::Bytes, false);
        assert_eq!((bytes[0].as_str(), bytes[15].as_str()), ("+0", "+f"));
    }

    #[test]
    fn sub_rect_positions() {
        let row = Rect::from_min_size(pos2(10.0, 20.0), Vec2::new(500.0, 18.0));
        let r = sub_rect(row, (5.0, 40.0));
        assert_eq!(r.min, pos2(15.0, 20.0));
        assert_eq!(r.size(), Vec2::new(40.0, 18.0));
    }
}
