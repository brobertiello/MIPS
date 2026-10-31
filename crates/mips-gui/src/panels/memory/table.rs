//! The memory table shared by the Memory and Stack tabs (RB §6.2, §6.3, §6.7):
//! the virtual table, its metrics and per-frame data, the cell states and
//! their painter, the word cell with its tooltip and context menu, and the
//! selection / edit / blocked-edit state of a table ([`Cells`]).
//!
//! The table is drawn by hand inside a `ScrollArea::show_viewport`: only the
//! visible rows are read from memory and painted, so a 1 MiB window (65 536
//! rows) costs the same as a screenful. The column header is painted last at
//! the top of the viewport so it stays visible ("sticky") while scrolling
//! vertically, yet scrolls horizontally with the columns.

use super::edit::{self, EditCardOutcome, MemEdit, MemEditKey, PAUSE_TO_EDIT};
use super::model::{BadAccess, describe_pointer, label_with_offset, labels_in_range, nearest_label};
use crate::format::{self, NumFormat};
use crate::panels::registers::values;
use crate::panels::{Action, PanelCtx};
use crate::status_bar::NoteKind;
use crate::theme::{self, Palette};
use crate::wb::TypeRole;
use crate::wb::menu::{self, MenuItem};
use crate::wb::text::{self, Weight};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, pos2, vec2,
};
use mips_core::cpu::CpuState;
use mips_core::isa::registers::{FP, GP, SP};
use mips_core::isa::{DisasmOptions, decode, disassemble};
use mips_core::layout::Segment;
use mips_core::program::{Program, Symbol};
use std::collections::HashSet;
use std::sync::Arc;

/// Seconds the "Pause the program to edit memory." notice (and the dashed
/// outline on the cell that was double-clicked) stays after a refused edit.
pub const BLOCKED_SECS: f64 = 6.0;

/// The tooltip of the "● live snapshot" note (RB §2.3).
pub const LIVE_TIP: &str = "Values refresh 4× a second while running at max speed. Pause (F6) to edit.";

/// Font measurements for laying out monospace columns.
pub struct Metrics {
    /// The table's font (regular).
    pub font: FontId,
    /// The same font at weight 700 (written-recently and BadVAddr values).
    pub bold: FontId,
    /// Width of one monospace character.
    pub cw: f32,
    /// Height of one table row.
    pub row_h: f32,
}

impl Metrics {
    /// The Memory table's metrics: the ValuesSmall role (Mono 11.5 / 21).
    pub fn new(ui: &egui::Ui) -> Self {
        Self::of(ui, TypeRole::ValuesSmall)
    }

    /// The metrics of a mono role (the Stack table uses Values, Mono 12 / 22).
    pub fn of(ui: &egui::Ui, role: TypeRole) -> Self {
        let font = text::font(ui, role);
        let bold = text::font_weighted(ui, role, Weight::Bold);
        let cw = ui.fonts_mut(|f| f.glyph_width(&font, '0')).max(1.0);
        Self { font, bold, cw, row_h: text::row_height(ui, role).round().max(1.0) }
    }
}

/// Everything the row painters need, captured once per frame.
pub struct FrameData<'a> {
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
    /// The access that halted the program with an address error (BadVAddr cells).
    pub bad: Option<BadAccess>,
    /// The frame's time (for the blocked-edit outline).
    pub now: f64,
    /// Registers named in tooltips and the Notes column: name and value.
    pub pointers: [(&'static str, u32); 3],
}

impl<'a> FrameData<'a> {
    /// The Memory table's frame data (ValuesSmall metrics).
    pub fn new(ui: &egui::Ui, cx: &PanelCtx<'a>) -> Self {
        Self::with_metrics(ui, cx, Metrics::new(ui))
    }

    /// Frame data with the table's own metrics.
    pub fn with_metrics(ui: &egui::Ui, cx: &PanelCtx<'a>, m: Metrics) -> Self {
        let pal = theme::palette(ui);
        let cpu = cx.machine.cpu;
        Self {
            pal,
            m,
            fmt: cx.settings.mem_format,
            double: super::double_view(ui.ctx(), cx.settings.mem_format),
            cpu,
            program: cx.machine.program.clone(),
            heap_ptr: cx.machine.sys.heap_ptr,
            editable: cx.can_edit_state(),
            highlight: cx.settings.highlight_changes,
            reg_names: cx.settings.reg_names,
            recent: &cx.run.recent_writes,
            last: cx.machine.last_writes.iter().copied().collect(),
            bad: BadAccess::from_machine(cx.machine),
            now: ui.input(|i| i.time),
            pointers: [("$sp", cpu.reg(SP)), ("$fp", cpu.reg(FP)), ("$gp", cpu.reg(GP))],
        }
    }

    /// Whether byte `a` should be highlighted as recently written.
    pub fn written(&self, a: u32) -> bool {
        self.highlight && (self.recent.contains(&a) || self.last.contains(&a))
    }

    pub fn symbols(&self) -> &[Symbol] {
        self.program.as_deref().map(|p| p.symbols.as_slice()).unwrap_or(&[])
    }

    /// Colour of a plain value: zero (muted) or normal (ink). Written values
    /// sit on `hi_bg` and use [`CellLook::text`].
    pub fn value_color(&self, zero: bool) -> Color32 {
        if zero { self.pal.muted } else { self.pal.ink }
    }

    /// Whether the `len` bytes from `start` hold BadVAddr's access.
    pub fn is_bad(&self, start: u32, len: u32) -> bool {
        self.bad.is_some_and(|b| b.overlaps(start, len))
    }
}

/// Result of drawing a virtual table.
pub struct TableOut {
    /// First row under the header.
    pub top_row: usize,
    /// Rows that fit below the header.
    pub visible_rows: usize,
    /// Pointer is over the table.
    pub hovered: bool,
}

/// Where the rows of a virtual table sit: their count, tops and heights.
/// Positions are relative to the first row (below the header).
pub trait RowGeometry {
    /// Number of rows.
    fn count(&self) -> usize;
    /// Top of `row` (`row == count()` gives the total height).
    fn top(&self, row: usize) -> f32;
    /// The row containing `y` (clamped to the rows; 0 when there are none).
    fn row_at(&self, y: f32) -> usize;

    /// Height of `row`.
    fn height(&self, row: usize) -> f32 {
        self.top(row + 1) - self.top(row)
    }

    /// Height of all rows.
    fn total(&self) -> f32 {
        self.top(self.count())
    }
}

/// `rows` rows of the same height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UniformRows {
    pub rows: usize,
    pub h: f32,
}

impl RowGeometry for UniformRows {
    fn count(&self) -> usize {
        self.rows
    }

    fn top(&self, row: usize) -> f32 {
        row.min(self.rows) as f32 * self.h
    }

    fn row_at(&self, y: f32) -> usize {
        ((y / self.h).floor().max(0.0) as usize).min(self.rows.saturating_sub(1))
    }
}

/// Rows of any height, from their heights (prefix sums; the Memory tab's
/// Binary layout mixes word rows and taller gap rows).
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg(test)]
pub struct VariableRows {
    /// `tops[i]` = top of row `i`; one more entry than rows (the total height).
    tops: Vec<f32>,
}

#[cfg(test)]
impl VariableRows {
    /// Rows with these heights, top to bottom.
    #[cfg(test)]
    pub fn new(heights: impl IntoIterator<Item = f32>) -> Self {
        let mut tops = vec![0.0];
        let mut y = 0.0;
        for h in heights {
            y += h;
            tops.push(y);
        }
        Self { tops }
    }
}

#[cfg(test)]
impl RowGeometry for VariableRows {
    fn count(&self) -> usize {
        self.tops.len() - 1
    }

    fn top(&self, row: usize) -> f32 {
        self.tops[row.min(self.count())]
    }

    fn row_at(&self, y: f32) -> usize {
        // The last top at or above y.
        self.tops.partition_point(|&t| t <= y).saturating_sub(1).min(self.count().saturating_sub(1))
    }
}

/// Draw `rows` rows of height `m.row_h`, calling `draw_row(ui, index, rect)`
/// only for visible rows, then the sticky header on `panel` via
/// `draw_header(painter, rect)`. `min_width` is the narrowest the content may
/// get before a horizontal scroll bar appears; rows are stretched to fill
/// wider panels (so the last column can use the extra space).
#[allow(clippy::too_many_arguments)]
pub fn virtual_table(
    ui: &mut egui::Ui,
    id_salt: &str,
    rows: usize,
    m: &Metrics,
    min_width: f32,
    scroll_to_row: Option<usize>,
    draw_row: impl FnMut(&mut egui::Ui, usize, Rect),
    draw_header: impl FnOnce(&egui::Painter, Rect),
) -> TableOut {
    let geometry = UniformRows { rows, h: m.row_h };
    virtual_table_rows(ui, id_salt, &geometry, m.row_h, min_width, scroll_to_row, draw_row, draw_header)
}

/// [`virtual_table`] over rows of any height (`geometry`), with a sticky
/// header `header_h` high (0 = no header).
#[allow(clippy::too_many_arguments)]
pub fn virtual_table_rows(
    ui: &mut egui::Ui,
    id_salt: &str,
    geometry: &impl RowGeometry,
    header_h: f32,
    min_width: f32,
    scroll_to_row: Option<usize>,
    mut draw_row: impl FnMut(&mut egui::Ui, usize, Rect),
    draw_header: impl FnOnce(&egui::Painter, Rect),
) -> TableOut {
    let header_bg = theme::palette(ui).panel;
    let rows = geometry.count();
    let mut area = egui::ScrollArea::both().id_salt(id_salt).auto_shrink([false, false]);
    if let Some(r) = scroll_to_row {
        area = area.vertical_scroll_offset(geometry.top(r.min(rows.saturating_sub(1))));
    }
    let out = area.show_viewport(ui, |ui, viewport| {
        let origin = ui.max_rect().min;
        let width = min_width.max(viewport.width());
        let total_h = header_h + geometry.total();
        if rows > 0 {
            let first = geometry.row_at(viewport.min.y - header_h);
            let last = (geometry.row_at(viewport.max.y - header_h) + 2).min(rows);
            for r in first..last {
                let (top, h) = (geometry.top(r), geometry.height(r));
                let rect = Rect::from_min_size(pos2(origin.x, origin.y + header_h + top), vec2(width, h));
                draw_row(ui, r, rect);
            }
        }
        if header_h > 0.0 {
            // Sticky header on top of the rows.
            let header = Rect::from_min_size(pos2(origin.x, origin.y + viewport.min.y), vec2(width, header_h));
            ui.painter().rect_filled(header, 0.0, header_bg);
            draw_header(ui.painter(), header);
            // Block hovering/clicking the rows hidden behind the header.
            let _ = ui.interact(header, ui.id().with("sticky_header"), Sense::click());
        }
        ui.set_min_width(min_width);
        ui.set_min_height(total_h);
    });
    let offset = out.state.offset.y.max(0.0);
    let visible_h = (out.inner_rect.height() - header_h).max(1.0);
    let top_row = if rows == 0 {
        0
    } else {
        // The row whose top is nearest the top edge (a row scrolled more than
        // half out of view counts as gone).
        let r = geometry.row_at(offset);
        if offset - geometry.top(r) > geometry.height(r) / 2.0 { (r + 1).min(rows - 1) } else { r }
    };
    let bottom = offset + visible_h;
    let mut visible = 0;
    while top_row + visible < rows && geometry.top(top_row + visible + 1) <= bottom + 0.5 {
        visible += 1;
    }
    if top_row + visible >= rows && rows > 0 {
        // Past the last row: count the empty room in rows of the last height.
        let room = bottom - geometry.total();
        visible += (room.max(0.0) / geometry.height(rows - 1).max(1.0)).floor() as usize;
    }
    TableOut { top_row, visible_rows: visible.max(1), hovered: ui.rect_contains_pointer(out.inner_rect) }
}

/// Paint `text` inside `cell`, left- or right-aligned, clipped to the cell.
pub fn paint_cell_text(painter: &egui::Painter, cell: Rect, text: &str, font: &FontId, color: Color32, right: bool) {
    let painter = painter.with_clip_rect(cell.intersect(painter.clip_rect()));
    let (pos, align) = if right {
        (pos2(cell.right(), cell.center().y), Align2::RIGHT_CENTER)
    } else {
        (pos2(cell.left(), cell.center().y), Align2::LEFT_CENTER)
    };
    painter.text(pos, align, text, font.clone(), color);
}

/// Paint `text` left-aligned in `cell`, cut with "…" when it does not fit.
pub fn paint_cell_text_elided(painter: &egui::Painter, cell: Rect, text: &str, font: &FontId, color: Color32) {
    let job = egui::text::LayoutJob {
        wrap: TextWrapping::truncate_at_width(cell.width().max(1.0)),
        ..egui::text::LayoutJob::simple_singleline(text.to_owned(), font.clone(), color)
    };
    let galley = painter.layout_job(job);
    let pos = pos2(cell.left(), cell.center().y - galley.size().y / 2.0);
    painter.with_clip_rect(cell.intersect(painter.clip_rect())).galley(pos, galley, color);
}

/// Paint `text` (which may hold glyphs the kit paints, such as ▸ and ◀) in
/// `font` from the left of `cell`, vertically centred, clipped to the cell.
pub fn paint_glyph_text(ui: &egui::Ui, painter: &egui::Painter, cell: Rect, text: &str, font: &FontId, color: Color32) {
    let format = egui::TextFormat { font_id: font.clone(), color: Color32::PLACEHOLDER, ..Default::default() };
    let laid = text::layout_glyphs(ui.ctx(), &[(text, format)], TextWrapping::no_max_width());
    let painter = painter.with_clip_rect(cell.intersect(painter.clip_rect()));
    laid.paint(&painter, pos2(cell.left(), cell.center().y - laid.size().y / 2.0), color);
}

/// Paint coloured runs left to right from `pos` (glyphs painted by the kit),
/// clipped to `clip`.
pub fn paint_runs(
    ui: &egui::Ui,
    painter: &egui::Painter,
    clip: Rect,
    mut pos: Pos2,
    runs: &[(String, Color32)],
    font: &FontId,
    cw: f32,
) {
    let painter = painter.with_clip_rect(clip.intersect(painter.clip_rect()));
    for (text, color) in runs {
        let format = egui::TextFormat { font_id: font.clone(), color: Color32::PLACEHOLDER, ..Default::default() };
        let laid = text::layout_glyphs(ui.ctx(), &[(text, format)], TextWrapping::no_max_width());
        laid.paint(&painter, pos2(pos.x, pos.y - laid.size().y / 2.0), *color);
        pos.x += laid.size().x + cw;
    }
}

/// Small triangle in the top-left corner of a cell: "a label starts here".
pub fn paint_label_mark(painter: &egui::Painter, cell: Rect, color: Color32) {
    let s = (cell.height() * 0.35).clamp(4.0, 8.0);
    let p = cell.left_top();
    painter.add(egui::Shape::convex_polygon(vec![p, p + vec2(s, 0.0), p + vec2(0.0, s)], color, Stroke::NONE));
}

/// The states of one value cell (RB §6.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CellState {
    /// Written during the last step / run.
    pub written: bool,
    /// The PC's word in a code segment.
    pub pc: bool,
    /// The go-to target or the last cell clicked.
    pub selected: bool,
    /// Holds BadVAddr's access (the program halted with AdEL / AdES).
    pub bad: bool,
    /// Double-clicked while the program runs (the notice above is showing).
    pub blocked: bool,
    /// A label starts here.
    pub label: bool,
    /// The zero value (muted).
    pub zero: bool,
}

/// How a cell is painted: its text colour and font.
#[derive(Clone, Debug, PartialEq)]
pub struct CellLook {
    pub text: Color32,
    pub font: FontId,
}

/// Fill and text of a cell state, without painting: BadVAddr (`error` text,
/// weight 700, no fill) > written (`hi_bg`, `chg_value`, weight 700) > the
/// PC's word (`field`) > zero (`muted`) > normal (`ink`).
pub fn cell_colors(st: &CellState, p: &Palette) -> (Option<Color32>, Color32, bool) {
    if st.bad {
        (None, p.error, true)
    } else if st.written {
        (Some(p.hi_bg), p.chg_value, true)
    } else if st.pc {
        (Some(p.field), if st.zero { p.muted } else { p.ink }, false)
    } else {
        (None, if st.zero { p.muted } else { p.ink }, false)
    }
}

/// Paint a cell's fill and outlines (RB §6.3) and return how its text is set:
/// written = `hi_bg` + 1 px `label` inner outline; BadVAddr = 2 px `error`
/// outline; selected = 2 px `accent` outer outline; blocked = 2 px dashed
/// `error`; a label start = a small `label` triangle.
pub fn paint_cell(painter: &egui::Painter, fd: &FrameData, outline: Rect, st: &CellState) -> CellLook {
    let p = &fd.pal;
    let (fill, text, bold) = cell_colors(st, p);
    if let Some(fill) = fill {
        painter.rect_filled(outline, 0.0, fill);
    }
    if st.written && !st.bad {
        painter.rect_stroke(outline, 0.0, Stroke::new(1.0, p.label), StrokeKind::Inside);
    }
    if st.label {
        paint_label_mark(painter, outline, p.label);
    }
    if st.bad {
        painter.rect_stroke(outline, 0.0, Stroke::new(2.0, p.error), StrokeKind::Inside);
    }
    if st.selected && !st.blocked {
        painter.rect_stroke(outline, 0.0, Stroke::new(2.0, p.accent), StrokeKind::Outside);
    }
    if st.blocked {
        crate::wb::table::dashed_rect(painter, outline.shrink(1.0), Stroke::new(2.0, p.error));
    }
    CellLook { text, font: if bold { fd.m.bold.clone() } else { fd.m.font.clone() } }
}

/// The hover outline of a cell (1 px `muted`, inside).
pub fn paint_hover(painter: &egui::Painter, fd: &FrameData, outline: Rect) {
    painter.rect_stroke(outline, 0.0, Stroke::new(1.0, fd.pal.muted), StrokeKind::Inside);
}

/// Selection, editing and refused-edit state of a table of memory cells
/// (Memory and Stack tabs).
#[derive(Clone, Debug, Default)]
pub struct Cells {
    /// Highlighted address (go-to / navigation target or last clicked cell).
    pub selected: Option<u32>,
    /// The edit in progress.
    pub edit: Option<MemEdit>,
    /// The edit's field was drawn this frame (it is cancelled when scrolled away).
    pub edit_drawn: bool,
    /// The cell double-clicked while the program ran, and until when its
    /// notice shows.
    pub blocked: Option<(MemEditKey, f64)>,
    /// "Follow pointer" was chosen in a word menu: the host shows this address.
    pub follow: Option<u32>,
}

impl Cells {
    /// Open the editor on `key`, or, while the program runs, show the
    /// "Pause the program to edit memory." notice and outline the cell.
    pub fn begin_edit(&mut self, ui: &egui::Ui, cx: &PanelCtx, key: MemEditKey) {
        if !cx.can_edit_state() {
            self.blocked = Some((key, ui.input(|i| i.time) + BLOCKED_SECS));
            self.edit = None;
            return;
        }
        self.blocked = None;
        self.edit = Some(MemEdit::with_format(key, cx.machine, cx.settings.mem_format));
        // The field takes the focus when it is drawn, in the next frame.
        ui.ctx().request_repaint();
    }

    /// The cell whose edit was refused, while its notice shows.
    pub fn blocked_key(&self, now: f64) -> Option<MemEditKey> {
        self.blocked.filter(|&(_, until)| now < until).map(|(k, _)| k)
    }

    /// Whether the refused-edit notice shows; asks for a repaint when it ends.
    pub fn notice_showing(&mut self, ui: &egui::Ui) -> bool {
        let now = ui.input(|i| i.time);
        match self.blocked {
            Some((_, until)) if now < until => {
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((until - now).max(0.05)));
                true
            }
            Some(_) => {
                self.blocked = None;
                false
            }
            None => false,
        }
    }

    /// Before drawing the table: no editor stays open while the program runs.
    /// Returns the edited cell, for [`Cells::end_table`].
    pub fn begin_table(&mut self, cx: &PanelCtx) -> Option<MemEditKey> {
        if !cx.can_edit_state() {
            self.edit = None;
        }
        self.edit_drawn = false;
        self.edit.as_ref().map(|e| e.key)
    }

    /// After drawing the table: an editor that scrolled out of view cannot
    /// keep focus; drop it (nothing is written).
    pub fn end_table(&mut self, had: Option<MemEditKey>) {
        if had.is_some() && had == self.edit.as_ref().map(|e| e.key) && !self.edit_drawn {
            self.edit = None;
        }
    }

    /// Draw the field of the edit over `rect` (the cell being edited).
    pub fn show_field(&mut self, ui: &mut egui::Ui, rect: Rect) {
        if let Some(edit) = self.edit.as_mut() {
            edit::cell_field(ui, rect, edit);
            self.edit_drawn = true;
        }
    }

    /// Draw the edit card below the table (while editing) and apply what the
    /// field did: Saved commits (an invalid value cancels with "Edit
    /// cancelled: …"), Cancelled drops the edit. Returns the card's height.
    pub fn card(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, where_text: &str) -> Option<f32> {
        let edit = self.edit.as_mut()?;
        let top = ui.min_rect().bottom();
        let outcome = edit::edit_card(ui, edit, where_text);
        let height = (ui.min_rect().bottom() - top - ui.spacing().item_spacing.y).max(0.0);
        match outcome {
            EditCardOutcome::Open => {}
            EditCardOutcome::Cancelled => self.edit = None,
            EditCardOutcome::Saved => {
                if let Some(edit) = self.edit.take()
                    && let Err(e) = edit.commit(cx)
                {
                    cx.note(NoteKind::Warning, format!("Edit cancelled: {e}"));
                }
                ui.ctx().request_repaint();
            }
        }
        Some(height)
    }
}

/// One word cell to draw.
#[derive(Clone, Copy, Debug)]
pub struct WordCell {
    pub addr: u32,
    pub value: u32,
    pub written: bool,
    /// Numbers right-aligned in their cell (Decimal, Unsigned, Float).
    pub right: bool,
}

/// What the word menu offers besides the Memory panel's items.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuExtras {
    /// "Show in Memory" (the Stack tab).
    pub show_in_memory: bool,
}

/// Draw one word cell: its states, text, tooltip (`extra` lines added),
/// click to select, double-click to edit and the word menu. Returns where to
/// put the editor when this word is being edited.
#[allow(clippy::too_many_arguments)]
pub fn draw_word_cell(
    cells: &mut Cells,
    ui: &mut egui::Ui,
    cx: &mut PanelCtx,
    fd: &FrameData,
    painter: &egui::Painter,
    cell: Rect,
    w: WordCell,
    extra: &[String],
    extras: MenuExtras,
) -> Option<Rect> {
    let key = MemEditKey::Word(w.addr);
    let outline = cell.expand2(vec2(fd.m.cw * 0.4, 0.0));
    if cells.edit.as_ref().is_some_and(|e| e.key == key) {
        // Room for "0x12345678" when the cell is narrower.
        let width = outline.width().max(fd.m.cw * 10.0);
        return Some(Rect::from_min_size(outline.min, vec2(width, outline.height())));
    }
    let st = CellState {
        written: w.written,
        pc: w.addr == fd.cpu.pc && Segment::of(w.addr).is_code(),
        selected: cells.selected.is_some_and(|s| s & !3 == w.addr),
        bad: fd.is_bad(w.addr, 4),
        blocked: cells.blocked_key(fd.now) == Some(key),
        label: !labels_in_range(fd.symbols(), w.addr, w.addr as u64 + 4).is_empty(),
        zero: w.value == 0,
    };
    let look = paint_cell(painter, fd, outline, &st);
    let text = super::model::word_cell_text(w.value, fd.fmt);
    paint_cell_text(painter, cell, &text, &look.font, look.text, w.right);
    word_cell_interact(cells, ui, cx, fd, painter, outline, w, extra, extras);
    None
}

/// What a word cell does over `outline`: the hover outline and tooltip
/// (`extra` lines added), click to select, double-click to edit and the word
/// menu (shared by the Words, Binary and Stack tables).
#[allow(clippy::too_many_arguments)]
pub fn word_cell_interact(
    cells: &mut Cells,
    ui: &mut egui::Ui,
    cx: &mut PanelCtx,
    fd: &FrameData,
    painter: &egui::Painter,
    outline: Rect,
    w: WordCell,
    extra: &[String],
    extras: MenuExtras,
) -> Response {
    let key = MemEditKey::Word(w.addr);
    let resp = ui.interact(outline, ui.id().with(("mem_word", w.addr)), Sense::click());
    if resp.hovered() {
        paint_hover(painter, fd, outline);
    }
    let pair = super::model::double_around(&cx.machine.mem, w.addr);
    let resp = resp.on_hover_ui(|ui| word_tooltip(ui, fd, w.addr, w.value, w.written, extra, pair));
    if resp.clicked() {
        cells.selected = Some(w.addr);
    }
    if resp.double_clicked() {
        cells.begin_edit(ui, cx, key);
    }
    menu::context_menu(&resp, 220.0, |ui| word_menu(cells, ui, cx, fd, w.addr, w.value, extras));
    resp
}

/// Context menu of a word cell (Memory and Stack tabs).
pub fn word_menu(
    cells: &mut Cells,
    ui: &mut egui::Ui,
    cx: &mut PanelCtx,
    fd: &FrameData,
    addr: u32,
    value: u32,
    extras: MenuExtras,
) {
    let edit = menu::item(ui, MenuItem::new("Edit word").enabled(fd.editable).disabled_tooltip(PAUSE_TO_EDIT));
    if edit.clicked() {
        cells.begin_edit(ui, cx, MemEditKey::Word(addr));
        ui.close();
    }
    let copy_addr = format!("Copy address ({})", format::hex32(addr));
    if menu::item(ui, MenuItem::new(&copy_addr).rule_above(true)).clicked() {
        ui.ctx().copy_text(format::hex32(addr));
        ui.close();
    }
    let copy_value = format!("Copy value ({})", format::hex32(value));
    if menu::item(ui, MenuItem::new(&copy_value)).clicked() {
        ui.ctx().copy_text(format::hex32(value));
        ui.close();
    }
    if extras.show_in_memory {
        let item = MenuItem::new("Show in Memory").rule_above(true).tooltip("See this word in the Memory tab.");
        if menu::item(ui, item).clicked() {
            cx.act(Action::ShowInMemory(addr));
            ui.close();
        }
    }
    let program = fd.program.as_deref();
    if describe_pointer(program, value, fd.heap_ptr).is_some() {
        let label = format!("Follow pointer to {}", format::hex32(value));
        let item = MenuItem::new(&label)
            .rule_above(!extras.show_in_memory)
            .tooltip("Treat this word as an address and jump there.");
        if menu::item(ui, item).clicked() {
            cells.follow = Some(value);
            ui.close();
        }
    }
    let has_text = |a: u32| program.is_some_and(|p| p.text_at(a).is_some());
    if has_text(addr) && menu::item(ui, MenuItem::new("Show this instruction in the Text Segment")).clicked() {
        cx.act(Action::ShowInText(addr));
        ui.close();
    }
    if value != addr
        && has_text(value)
        && menu::item(ui, MenuItem::new("Show the code it points to in the Text Segment")).clicked()
    {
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

/// The "Written during the last step / run." line of a tooltip.
fn written_line(ui: &mut egui::Ui, fd: &FrameData) {
    ui.label(RichText::new("Written during the last step / run.").color(fd.pal.label));
}

/// Tooltip lines naming BadVAddr when the cell holds it.
fn bad_line(ui: &mut egui::Ui, fd: &FrameData, start: u32, len: u32) {
    if let Some(bad) = fd.bad.filter(|b| b.overlaps(start, len)) {
        let what = if bad.store { "store" } else { "load" };
        ui.label(
            RichText::new(format!("BadVAddr {}: the {what} that stopped the program.", format::hex32(bad.addr)))
                .color(fd.pal.error),
        );
    }
}

/// Tooltip for a memory word: every format, bytes, instruction, pointer, markers.
pub fn word_tooltip(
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
            Some(text) => ui.label(RichText::new(text).monospace().color(fd.pal.syn.ins)),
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
    for &(name, v) in &fd.pointers {
        if v.wrapping_sub(addr) < 4 {
            ui.label(RichText::new(format!("{name} points here ({}).", format::hex32(v))).color(fd.pal.accent));
        }
    }
    bad_line(ui, fd, addr, 4);
    if written {
        written_line(ui, fd);
    }
    tooltip_footer(ui, fd, "word");
}

/// Tooltip for a double: value, both words, bytes and the IEEE-754 fields.
pub fn double_tooltip(ui: &mut egui::Ui, fd: &FrameData, addr: u32, bits: u64, written: bool) {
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
    bad_line(ui, fd, addr, 8);
    if written {
        written_line(ui, fd);
    }
    tooltip_footer(ui, fd, "double");
}

/// Tooltip for a byte: every format and the word it belongs to.
pub fn byte_tooltip(ui: &mut egui::Ui, fd: &FrameData, addr: u32, b: u8, written: bool, word_addr: u32, word: u32) {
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
    bad_line(ui, fd, addr, 1);
    if written {
        written_line(ui, fd);
    }
    tooltip_footer(ui, fd, "byte");
}

fn tooltip_footer(ui: &mut egui::Ui, fd: &FrameData, what: &str) {
    let hint = if fd.editable {
        format!("Double-click to edit this {what}; right-click for more.")
    } else {
        PAUSE_TO_EDIT.to_string()
    };
    ui.label(RichText::new(hint).small().weak());
}

/// "● live snapshot" in `ok`, 11 px semi-bold, with its tooltip (RB §2.3):
/// the tab-bar accessory of the bottom-dock tabs while the program runs live.
pub fn live_badge(ui: &mut egui::Ui) -> Response {
    let p = theme::palette(ui);
    let font = text::font_weighted(ui, TypeRole::Micro, Weight::SemiBold);
    let format = text::format_with(font, TypeRole::Micro, p.ok);
    let laid = text::layout_glyphs(ui.ctx(), &[("● live snapshot", format)], TextWrapping::no_max_width());
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, p.ok);
    }
    response.on_hover_text(LIVE_TIP)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, PHOSPHOR};

    #[test]
    fn row_geometries_find_their_rows() {
        let u = UniformRows { rows: 10, h: 20.0 };
        assert_eq!((u.top(3), u.height(3), u.total()), (60.0, 20.0, 200.0));
        assert_eq!((u.row_at(59.9), u.row_at(60.0), u.row_at(-1.0), u.row_at(1e6)), (2, 3, 0, 9));
        let v = VariableRows::new([20.0, 30.0, 20.0]);
        assert_eq!((v.count(), v.top(1), v.top(2), v.total()), (3, 20.0, 50.0, 70.0));
        assert_eq!((v.height(1), v.row_at(19.0), v.row_at(20.0), v.row_at(49.0), v.row_at(500.0)), (30.0, 0, 1, 1, 2));
        let empty = VariableRows::new([]);
        assert_eq!((empty.count(), empty.row_at(5.0), empty.total()), (0, 0, 0.0));
    }

    #[test]
    fn cell_states_use_their_tokens() {
        for p in [LIGHT, DARK, PHOSPHOR] {
            let written = CellState { written: true, ..Default::default() };
            assert_eq!(cell_colors(&written, &p), (Some(p.hi_bg), p.chg_value, true));
            let pc = CellState { pc: true, ..Default::default() };
            assert_eq!(cell_colors(&pc, &p), (Some(p.field), p.ink, false));
            let bad = CellState { bad: true, written: true, ..Default::default() };
            assert_eq!(cell_colors(&bad, &p), (None, p.error, true), "BadVAddr wins and is never on hi_bg");
            let zero = CellState { zero: true, ..Default::default() };
            assert_eq!(cell_colors(&zero, &p), (None, p.muted, false));
            assert_eq!(cell_colors(&CellState::default(), &p), (None, p.ink, false));
        }
        // Phosphor's inverted highlight carries only its dark ink.
        let written = CellState { written: true, ..Default::default() };
        assert_eq!(cell_colors(&written, &PHOSPHOR).1, PHOSPHOR.hi_ink);
    }
}
