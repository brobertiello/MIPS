//! The Memory tab's Binary layout (RB §6.2 "Words, Binary", board
//! `EdgeRunBottomMemory`): 32 bits do not fit four across, so the Words view
//! drops to one word per row (`address | byte-grouped bits | as int`), and
//! long empty stretches collapse into one **gap row**: a run of at least
//! [`ZERO_RUN_MIN`] zero words ("⋯ 16,380 words of zeros (0x1001000c –
//! 0x10019ffc)") or memory that was never written ("⋯ 1.75 GB not in use
//! (heap end → stack)"), each with a "skip ▸" link that scrolls past it.
//!
//! The row model ([`BinaryModel`]) starts at the Memory panel's window base
//! and lists [`WINDOW_BYTES`] of written pages; unwritten pages cost nothing
//! (they become one gap row), so a model from `.data` reaches the stack. It
//! is rebuilt only when the window base or the memory generation (the live
//! snapshot while running) changes.

use super::model::{WINDOW_BYTES, segment_start};
use super::table::{
    FrameData, MenuExtras, RowGeometry, WordCell, paint_cell, paint_cell_text, paint_glyph_text, virtual_table_rows,
    word_cell_interact,
};
use super::{MemoryPanel, view_range};
use crate::panels::PanelCtx;
use crate::panels::memory::edit::MemEditKey;
use crate::panels::memory::model::labels_in_range;
use crate::run_loop::group_thousands;
use crate::wb::metrics::text_w;
use crate::wb::text;
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::TextWrapping;
use eframe::egui::{self, CursorIcon, Rect, Sense, Stroke, pos2, vec2};
use mips_core::layout::{MMIO_BASE, Segment};
use mips_core::memory::{Memory, PAGE_SIZE};

/// Zero words in a row that collapse into one gap row.
pub const ZERO_RUN_MIN: u64 = 16;

/// The Binary footer (RB §6.5, verbatim).
pub const BINARY_FOOTER: &str =
    "Binary doesn’t fit 4 across, so it drops to one word per row. Long empty stretches collapse into one row.";

/// Unwritten stretches at least this long are "not in use" even inside one
/// segment (shorter ones read as words of zeros).
pub const NOT_IN_USE_BYTES: u64 = 1 << 20;

/// End of the 32-bit address space.
const TOP: u64 = 1 << 32;

/// A stretch of memory shown as one row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gap {
    /// First address of the stretch.
    pub start: u32,
    /// One past its last byte (may be 2^32).
    pub end: u64,
    /// It includes memory that was never written (else: written zeros).
    pub unmapped: bool,
}

impl Gap {
    /// Number of words in the stretch.
    pub fn words(&self) -> u64 {
        (self.end - u64::from(self.start)) / 4
    }

    /// The row's text (without the leading "⋯ "): "16,380 words of zeros
    /// (0x1001000c – 0x10019ffc)" or "1.75 GB not in use (heap end → stack)".
    pub fn text(&self) -> String {
        if self.unmapped {
            let bytes = self.end - u64::from(self.start);
            format!("{} not in use ({})", size_text(bytes), place(self.start, self.end))
        } else {
            let last = (self.end - 4) as u32;
            format!("{} words of zeros (0x{:08x} – 0x{last:08x})", group_thousands(self.words()), self.start)
        }
    }
}

/// A size in words people read: "1.75 GB", "0.5 MB", "12 KB", "640 bytes"
/// (megabytes from 100 KB on, one decimal; gigabytes with two).
pub fn size_text(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    let trimmed = |v: f64, decimals: usize| {
        let s = format!("{v:.decimals$}");
        if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
    };
    if b >= KB * KB * KB {
        format!("{} GB", trimmed(b / (KB * KB * KB), 2))
    } else if b >= 100.0 * KB {
        format!("{} MB", trimmed(b / (KB * KB), 1))
    } else if b >= KB {
        format!("{} KB", (b / KB).round() as u64)
    } else {
        format!("{} bytes", group_thousands(bytes))
    }
}

/// Where an unused stretch lies: "heap end → stack", "heap → stack", ".data".
fn place(start: u32, end: u64) -> String {
    let from = Segment::of(start);
    let from_name = if start == segment_start(from) { from.name().to_string() } else { format!("{} end", from.name()) };
    if end >= TOP {
        return format!("{from_name} → end of memory");
    }
    let to = Segment::of(end as u32);
    if to == from { from.name().to_string() } else { format!("{from_name} → {}", to.name()) }
}

/// One row of the Binary layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinRow {
    /// The word at this address.
    Word(u32),
    /// A collapsed stretch.
    Gap(Gap),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpanKind {
    /// `count` consecutive words from `addr`.
    Words {
        addr: u32,
        count: u32,
    },
    Gap(Gap),
}

impl SpanKind {
    fn start(&self) -> u64 {
        match *self {
            SpanKind::Words { addr, .. } => u64::from(addr),
            SpanKind::Gap(g) => u64::from(g.start),
        }
    }

    fn end(&self) -> u64 {
        match *self {
            SpanKind::Words { addr, count } => u64::from(addr) + 4 * u64::from(count),
            SpanKind::Gap(g) => g.end,
        }
    }

    fn rows(&self) -> usize {
        match *self {
            SpanKind::Words { count, .. } => count as usize,
            SpanKind::Gap(_) => 1,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Span {
    first_row: usize,
    /// Gap rows before this span.
    gaps_before: usize,
    kind: SpanKind,
}

/// The rows of the Binary layout from a window base: runs of words and gaps,
/// in address order.
#[derive(Clone, Debug)]
pub struct BinaryModel {
    /// First address listed.
    pub base: u32,
    /// One past the last address listed (may be 2^32).
    pub end: u64,
    spans: Vec<Span>,
    rows: usize,
    gaps: usize,
}

/// Collects rows while scanning memory.
#[derive(Default)]
struct Builder {
    spans: Vec<Span>,
    rows: usize,
    gaps: usize,
    /// Start of the zero words (or unwritten memory) not placed yet.
    pending: Option<u64>,
    pending_unmapped: bool,
}

impl Builder {
    fn push(&mut self, kind: SpanKind) {
        if let (SpanKind::Words { addr, .. }, Some(last)) = (kind, self.spans.last_mut())
            && let SpanKind::Words { addr: a, count } = &mut last.kind
            && u64::from(*a) + 4 * u64::from(*count) == u64::from(addr)
        {
            *count += 1;
            self.rows += 1;
            return;
        }
        let rows = kind.rows();
        self.spans.push(Span { first_row: self.rows, gaps_before: self.gaps, kind });
        self.rows += rows;
        if matches!(kind, SpanKind::Gap(_)) {
            self.gaps += 1;
        }
    }

    /// Place the pending zero words, ending at `end`: one gap row when they
    /// are many or include unwritten memory, else word rows.
    fn flush(&mut self, end: u64) {
        let Some(start) = self.pending.take() else { return };
        let unmapped = std::mem::take(&mut self.pending_unmapped);
        if end <= start {
            return;
        }
        if unmapped || (end - start) / 4 >= ZERO_RUN_MIN {
            // Unwritten pages inside a segment's used part read as zeros;
            // a stretch is "not in use" when it leaves the segment or is long.
            let crosses = Segment::of(start as u32) != Segment::of((end - 1) as u32);
            let unmapped = unmapped && (crosses || end - start >= NOT_IN_USE_BYTES);
            self.push(SpanKind::Gap(Gap { start: start as u32, end, unmapped }));
        } else {
            let mut a = start;
            while a < end {
                self.push(SpanKind::Words { addr: a as u32, count: 1 });
                a += 4;
            }
        }
    }

    fn word(&mut self, addr: u32, value: u32) {
        if value == 0 {
            self.pending.get_or_insert(u64::from(addr));
        } else {
            self.flush(u64::from(addr));
            self.push(SpanKind::Words { addr, count: 1 });
        }
    }

    fn unmapped(&mut self, start: u64) {
        self.pending.get_or_insert(start);
        self.pending_unmapped = true;
    }
}

/// The page holding the MMIO device registers (read through the devices,
/// so it is listed even though nothing writes it).
const MMIO_PAGE: u64 = MMIO_BASE as u64;

impl BinaryModel {
    /// The rows from `base` (rounded down to a word) on, until
    /// [`WINDOW_BYTES`] of written memory have been listed or memory ends.
    pub fn build(mem: &Memory, base: u32) -> Self {
        let base = base & !3;
        let pages = mem.page_bases();
        let page_size = PAGE_SIZE as u64;
        let mut b = Builder::default();
        let mut buf = vec![0u32; PAGE_SIZE / 4];
        let mut a = u64::from(base);
        let mut budget = WINDOW_BYTES;
        while a < TOP && budget > 0 {
            let page = a & !(page_size - 1);
            if mem.is_mapped(page as u32) || page == MMIO_PAGE {
                let page_end = page + page_size;
                let n = ((page_end - a) / 4) as usize;
                mem.peek_words(a as u32, &mut buf[..n]);
                for (i, &w) in buf[..n].iter().enumerate() {
                    b.word(a as u32 + 4 * i as u32, w);
                }
                budget = budget.saturating_sub(page_end - a);
                a = page_end;
            } else {
                let i = pages.partition_point(|&p| u64::from(p) <= a);
                let mut next = pages.get(i).map_or(TOP, |&p| u64::from(p));
                if a < MMIO_PAGE && MMIO_PAGE < next {
                    next = MMIO_PAGE;
                }
                b.unmapped(a);
                a = next;
            }
        }
        b.flush(a);
        Self { base, end: a, spans: b.spans, rows: b.rows, gaps: b.gaps }
    }

    /// Number of rows.
    pub fn rows(&self) -> usize {
        self.rows
    }

    fn span_of_row(&self, row: usize) -> Option<&Span> {
        let i = self.spans.partition_point(|s| s.first_row <= row).checked_sub(1)?;
        self.spans.get(i).filter(|s| row < s.first_row + s.kind.rows())
    }

    /// Row `row`, if there is one.
    pub fn row(&self, row: usize) -> Option<BinRow> {
        let s = self.span_of_row(row)?;
        Some(match s.kind {
            SpanKind::Words { addr, .. } => BinRow::Word(addr.wrapping_add(4 * (row - s.first_row) as u32)),
            SpanKind::Gap(g) => BinRow::Gap(g),
        })
    }

    /// First address of row `row` (the model's end past the last row).
    pub fn addr_of(&self, row: usize) -> u64 {
        match self.row(row) {
            Some(BinRow::Word(a)) => u64::from(a),
            Some(BinRow::Gap(g)) => u64::from(g.start),
            None => self.end,
        }
    }

    /// The row showing `addr` (the gap row when it lies in a gap).
    pub fn row_of(&self, addr: u32) -> Option<usize> {
        let a = u64::from(addr);
        let i = self.spans.partition_point(|s| s.kind.start() <= a).checked_sub(1)?;
        let s = self.spans[i];
        (a < s.kind.end()).then(|| match s.kind {
            SpanKind::Words { addr: first, .. } => s.first_row + ((addr - first) / 4) as usize,
            SpanKind::Gap(_) => s.first_row,
        })
    }

    /// Where rows `word_h` and gap rows `gap_h` high sit.
    pub fn geometry(&self, word_h: f32, gap_h: f32) -> BinaryGeometry<'_> {
        BinaryGeometry { model: self, word_h, gap_h }
    }
}

/// Row positions of a [`BinaryModel`]: word rows and taller gap rows.
pub struct BinaryGeometry<'a> {
    model: &'a BinaryModel,
    word_h: f32,
    gap_h: f32,
}

impl BinaryGeometry<'_> {
    fn span_top(&self, s: &Span) -> f32 {
        let words = s.first_row - s.gaps_before;
        words as f32 * self.word_h + s.gaps_before as f32 * self.gap_h
    }
}

impl RowGeometry for BinaryGeometry<'_> {
    fn count(&self) -> usize {
        self.model.rows
    }

    fn top(&self, row: usize) -> f32 {
        let m = self.model;
        if row >= m.rows {
            return (m.rows - m.gaps) as f32 * self.word_h + m.gaps as f32 * self.gap_h;
        }
        match m.span_of_row(row) {
            Some(s) => self.span_top(s) + (row - s.first_row) as f32 * self.word_h,
            None => 0.0,
        }
    }

    fn row_at(&self, y: f32) -> usize {
        let m = self.model;
        if m.rows == 0 {
            return 0;
        }
        let i = m.spans.partition_point(|s| self.span_top(s) <= y).saturating_sub(1);
        let s = &m.spans[i];
        let within = match s.kind {
            SpanKind::Words { count, .. } => {
                (((y - self.span_top(s)) / self.word_h).floor().max(0.0) as usize).min(count as usize - 1)
            }
            SpanKind::Gap(_) => 0,
        };
        (s.first_row + within).min(m.rows - 1)
    }
}

/// The Binary layout's state in the Memory panel: the cached row model and
/// the scroll position.
#[derive(Clone, Debug, Default)]
pub struct BinaryView {
    model: Option<BinaryModel>,
    /// (window base, memory generation or live snapshot, live).
    key: Option<(u32, u64, bool)>,
    /// The layout was drawn last frame.
    pub shown: bool,
    /// First visible row and fully visible rows last frame.
    pub top_row: usize,
    pub visible_rows: usize,
    /// Address of the first visible row last frame.
    pub top_addr: u32,
    /// Row to scroll to the top next frame.
    pub scroll_row: Option<usize>,
}

impl BinaryView {
    /// The row model of the last frame.
    #[cfg(test)]
    pub(crate) fn model(&self) -> Option<&BinaryModel> {
        self.model.as_ref()
    }

    /// The model for `base`, rebuilt when the base or `generation` changed.
    pub fn update(&mut self, mem: &Memory, base: u32, generation: u64, live: bool) -> &BinaryModel {
        let key = (base, generation, live);
        if self.key != Some(key) || self.model.is_none() {
            self.model = Some(BinaryModel::build(mem, base));
            self.key = Some(key);
        }
        self.model.as_ref().expect("built above")
    }

    /// Page down (`1`) or up (`-1`) by a screenful. Returns an address to
    /// jump to when the page leaves the model.
    pub fn page(&mut self, pages: i64) -> Option<(u32, usize)> {
        let model = self.model.as_ref()?;
        let rows = self.visible_rows.max(1) as i64;
        let target = self.top_row as i64 + pages * rows;
        if target < 0 {
            return (model.base > 0).then(|| (model.base - 4, self.visible_rows.saturating_sub(1)));
        }
        if target as usize >= model.rows() {
            return (model.end < TOP).then_some((model.end as u32, 0));
        }
        self.scroll_row = Some(target as usize);
        None
    }
}

/// The 32 bits of `v`, most significant first, in bytes: "01110101 01100011 …".
pub fn bits_text(v: u32) -> String {
    let b = v.to_be_bytes();
    format!("{:08b} {:08b} {:08b} {:08b}", b[0], b[1], b[2], b[3])
}

/// Column positions (x offset, width) of the Binary table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BinaryCols {
    pub addr: (f32, f32),
    pub bits: (f32, f32),
    pub int: (f32, f32),
    pub width: f32,
}

/// `82 px address | 1fr bits | 90 px as int` in `avail` points; the bits
/// never get narrower than their text (the table scrolls sideways instead).
pub fn binary_cols(addr_w: f32, int_w: f32, cw: f32, avail: f32) -> BinaryCols {
    let bits_min = 36.0 * cw;
    let width = avail.max(addr_w + bits_min + int_w);
    BinaryCols { addr: (0.0, addr_w), bits: (addr_w, width - addr_w - int_w), int: (width - int_w, int_w), width }
}

fn sub_rect(row: Rect, (x, w): (f32, f32)) -> Rect {
    Rect::from_min_size(pos2(row.left() + x, row.top()), vec2(w, row.height()))
}

/// Draw the Binary table (one word per row, collapsed gaps).
pub fn show(panel: &mut MemoryPanel, ui: &mut egui::Ui, cx: &mut PanelCtx) {
    let fd = FrameData::new(ui, cx);
    let s = metrics(ui).s;
    let live = cx.run_view.live;
    let generation = if live { cx.run_view.snapshot_gen } else { cx.machine.mem.generation() };
    let base = panel.window_base;
    panel.binary.update(&cx.machine.mem, base, generation, live);
    let mut view = std::mem::take(&mut panel.binary);
    let model = view.model.take().expect("updated above");

    // Scroll requests: a jump (address, rows of context) or a row.
    let scroll = match (panel.scroll_to_addr.take(), panel.scroll_to_row.take(), view.scroll_row.take()) {
        (Some((addr, context)), _, _) => model.row_of(addr).map(|r| r.saturating_sub(context)),
        (None, _, Some(row)) => Some(row),
        (None, Some(row), None) => Some(model.row_of(super::model::row_address(base, row)).unwrap_or(0)),
        (None, None, None) => None,
    };

    let geometry = model.geometry(fd.m.row_h, fd.m.row_h + 4.0 * s);
    let cols = binary_cols(text_w(ui, 82.0, true), text_w(ui, 90.0, true), fd.m.cw, ui.available_width());
    let font = fd.m.font.clone();
    let muted = fd.pal.muted;
    let mut skip_to = None;
    let out = virtual_table_rows(
        ui,
        "memory_binary",
        &geometry,
        fd.m.row_h,
        cols.width,
        scroll,
        |ui, r, rect| match model.row(r) {
            Some(BinRow::Word(addr)) => draw_word_row(panel, ui, cx, &fd, &cols, addr, rect),
            Some(BinRow::Gap(gap)) if draw_gap_row(ui, &fd, rect, &gap, s) => skip_to = Some(r + 1),
            Some(BinRow::Gap(_)) | None => {}
        },
        |painter, rect| {
            paint_cell_text(painter, sub_rect(rect, cols.addr), "address", &font, muted, false);
            paint_cell_text(painter, sub_rect(rect, cols.bits), "binary · one word per row", &font, muted, false);
            paint_cell_text(painter, sub_rect(rect, cols.int), "as int", &font, muted, true);
        },
    );
    view.top_row = out.top_row;
    view.visible_rows = out.visible_rows;
    view.top_addr = model.addr_of(out.top_row).min(u64::from(u32::MAX)) as u32;
    view.scroll_row = skip_to.map(|r| r.min(model.rows().saturating_sub(1)));
    view.shown = true;
    let end = model.addr_of(out.top_row + out.visible_rows);
    let start = view.top_addr;
    view.model = Some(model);
    panel.binary = view;
    panel.hovered = out.hovered;
    if skip_to.is_some() {
        ui.ctx().request_repaint();
    }
    let range = view_range(start, end.saturating_sub(u64::from(start)));
    panel.view = range;
    cx.nav.memory_view = Some(range);
}

/// One word: address, bits (the cell that selects, edits and has the word's
/// menu and tooltip) and its signed value.
fn draw_word_row(
    panel: &mut MemoryPanel,
    ui: &mut egui::Ui,
    cx: &mut PanelCtx,
    fd: &FrameData,
    cols: &BinaryCols,
    addr: u32,
    rect: Rect,
) {
    let row = panel.read_row(cx, fd, addr & !15);
    let i = ((addr >> 2) & 3) as usize;
    let (value, written) = (row.word(i), row.word_written(i));
    let painter = ui.painter().clone();
    let p = &fd.pal;
    if written {
        painter.rect_filled(rect, 0.0, p.hi_bg);
    }
    let ink = if written { p.chg_value } else { p.ink };
    let addr_color = if written && p.is_phosphor() { p.hi_ink } else { p.muted };
    paint_cell_text(&painter, sub_rect(rect, cols.addr), &format!("{addr:08x}"), &fd.m.font, addr_color, false);
    paint_cell_text(&painter, sub_rect(rect, cols.int), &(value as i32).to_string(), &fd.m.font, ink, true);

    let cell = sub_rect(rect, cols.bits);
    let key = MemEditKey::Word(addr);
    let outline = Rect::from_min_size(
        pos2(cell.left() - fd.m.cw * 0.4, cell.top()),
        vec2(36.0 * fd.m.cw + fd.m.cw * 0.4, cell.height()),
    );
    if panel.cells.edit.as_ref().is_some_and(|e| e.key == key) {
        panel.cells.show_field(ui, outline);
        return;
    }
    let st = super::table::CellState {
        written,
        pc: addr == fd.cpu.pc && Segment::of(addr).is_code(),
        selected: panel.cells.selected.is_some_and(|s| s & !3 == addr),
        bad: fd.is_bad(addr, 4),
        blocked: panel.cells.blocked_key(fd.now) == Some(key),
        label: !labels_in_range(fd.symbols(), addr, u64::from(addr) + 4).is_empty(),
        zero: value == 0,
    };
    let look = paint_cell(&painter, fd, outline, &st);
    paint_cell_text(&painter, cell, &bits_text(value), &look.font, look.text, false);
    let w = WordCell { addr, value, written, right: false };
    word_cell_interact(&mut panel.cells, ui, cx, fd, &painter, outline, w, &[], MenuExtras::default());
}

/// A gap row: dashed outline on `canvas`, "⋯ {text}" and "skip ▸" on the
/// right. Returns whether "skip ▸" was clicked.
fn draw_gap_row(ui: &mut egui::Ui, fd: &FrameData, rect: Rect, gap: &Gap, s: f32) -> bool {
    let p = &fd.pal;
    let painter = ui.painter().clone();
    let boxed = rect.shrink2(vec2(0.0, 2.0 * s));
    painter.rect_filled(boxed, 0.0, p.canvas);
    crate::wb::table::dashed_rect(&painter, boxed.shrink(0.5), Stroke::new(1.0, p.border));
    let inner = boxed.shrink2(vec2(8.0 * s, 0.0));
    let font = text::font(ui, TypeRole::Caption);
    let skip = text::glyph_text(ui, TypeRole::Caption, "skip ▸", p.accent, TextWrapping::no_max_width());
    let skip_rect =
        Rect::from_min_size(pos2(inner.right() - skip.size().x, inner.center().y - skip.size().y / 2.0), skip.size());
    let label = format!("⋯ {}", gap.text());
    let text_rect = Rect::from_min_max(inner.min, pos2(skip_rect.left() - 8.0 * s, inner.bottom()));
    paint_glyph_text(ui, &painter, text_rect, &label, &font, p.muted);
    let resp = ui.interact(skip_rect.expand(2.0), ui.id().with(("binary_skip", gap.start)), Sense::click());
    let color = if resp.hovered() { p.ink } else { p.accent };
    skip.paint(&painter, skip_rect.min, color);
    let what =
        if gap.unmapped { "Nothing was ever written here: it reads as zeros." } else { "These words all hold zero." };
    let tip = format!(
        "{label}\n{what} Click skip ▸ to scroll past it, or type an address inside it into Go to.",
        label = gap.text()
    );
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::layout::{DATA_BASE, HEAP_BASE, SP_INIT, STACK_REGION};

    fn mem_with(words: &[(u32, u32)]) -> Memory {
        let mut m = Memory::new();
        for &(a, v) in words {
            m.poke_u32(a, v);
        }
        m
    }

    #[test]
    fn bits_are_byte_grouped_most_significant_first() {
        assert_eq!(bits_text(0x7563_6552), "01110101 01100011 01100101 01010010");
        assert_eq!(bits_text(u32::MAX), "11111111 11111111 11111111 11111111");
        assert_eq!(bits_text(0x8000_0000), "10000000 00000000 00000000 00000000");
    }

    #[test]
    fn long_zero_runs_and_unwritten_memory_collapse() {
        let mem = mem_with(&[
            (DATA_BASE, 0x7563_6552),
            (DATA_BASE + 4, u32::MAX),
            (DATA_BASE + 8, 0x8000_0000),
            (DATA_BASE + 0xa000, 42),
            (SP_INIT - 8, 2),
            (SP_INIT - 4, 0x0040_0038),
        ]);
        let m = BinaryModel::build(&mem, DATA_BASE);
        assert_eq!(m.row(0), Some(BinRow::Word(DATA_BASE)));
        assert_eq!(m.row(2), Some(BinRow::Word(DATA_BASE + 8)));
        let Some(BinRow::Gap(zeros)) = m.row(3) else { panic!("{:?}", m.row(3)) };
        assert!(!zeros.unmapped, "the zeros are in written pages: {zeros:?}");
        assert_eq!((zeros.start, zeros.end), (DATA_BASE + 12, u64::from(DATA_BASE) + 0xa000));
        assert_eq!(zeros.text(), "10,237 words of zeros (0x1001000c – 0x10019ffc)");
        assert_eq!(m.row(4), Some(BinRow::Word(DATA_BASE + 0xa000)));
        let Some(BinRow::Gap(unused)) = m.row(5) else { panic!("{:?}", m.row(5)) };
        assert!(unused.unmapped);
        assert_eq!(unused.text(), "1.75 GB not in use (.data end → stack)");
        // The stack page's words up to $sp are zeros, then the two stack words.
        assert_eq!(m.row_of(SP_INIT - 8).and_then(|r| m.row(r)), Some(BinRow::Word(SP_INIT - 8)));
        assert_eq!(m.row_of(SP_INIT), m.row_of(SP_INIT - 4).map(|r| r + 1), "the last word follows");
        // Inside a gap: its row.
        assert_eq!(m.row_of(DATA_BASE + 0x100), Some(3));
        assert_eq!(m.row_of(HEAP_BASE + 0x10_0000), Some(5));
        assert!(m.row_of(STACK_REGION) == Some(5) || m.row(m.row_of(STACK_REGION).unwrap()).is_some());
    }

    #[test]
    fn short_zero_runs_stay_words() {
        let mut words = vec![(DATA_BASE, 1)];
        words.push((DATA_BASE + 4 * 15, 2)); // 14 zero words between
        let mem = mem_with(&words);
        let m = BinaryModel::build(&mem, DATA_BASE);
        for i in 0..16 {
            assert_eq!(m.row(i), Some(BinRow::Word(DATA_BASE + 4 * i as u32)), "row {i}");
        }
    }

    #[test]
    fn rows_have_their_heights_and_skip_maps_past_a_gap() {
        let mem = mem_with(&[(DATA_BASE, 1), (DATA_BASE + 0x1000, 2)]);
        let m = BinaryModel::build(&mem, DATA_BASE);
        let g = m.geometry(21.0, 25.0);
        assert_eq!(g.top(0), 0.0);
        assert_eq!(g.top(1), 21.0, "a word row");
        assert!(matches!(m.row(1), Some(BinRow::Gap(_))));
        assert_eq!(g.top(2), 46.0, "a gap row is taller");
        assert_eq!(g.row_at(30.0), 1);
        assert_eq!(g.row_at(46.0), 2);
        assert_eq!(g.row_at(-5.0), 0);
        assert_eq!(g.row_at(1e9), m.rows() - 1);
        assert_eq!(g.total(), g.top(m.rows()));
        // "skip ▸" on the gap scrolls to the row after it: the next word.
        assert_eq!(m.row(2), Some(BinRow::Word(DATA_BASE + 0x1000)));
        for r in 0..m.rows() {
            assert!(g.top(r + 1) > g.top(r), "rows grow downward ({r})");
            assert_eq!(g.row_at(g.top(r) + 0.5), r, "row {r}");
        }
    }

    #[test]
    fn the_model_lists_a_window_of_written_memory_and_stops() {
        let mut mem = Memory::new();
        // 2 MiB of non-zero words: the model stops after the 1 MiB window.
        for i in 0..(2 << 20) / 4u32 {
            mem.poke_u32(HEAP_BASE + 4 * i, i | 1);
        }
        let m = BinaryModel::build(&mem, HEAP_BASE);
        assert_eq!(m.rows(), (WINDOW_BYTES / 4) as usize);
        assert_eq!(m.end, u64::from(HEAP_BASE) + WINDOW_BYTES);
        let top_row = m.rows() - 5;
        let mut view = BinaryView { model: Some(m), top_row, visible_rows: 10, ..Default::default() };
        assert_eq!(view.page(1), Some((HEAP_BASE + WINDOW_BYTES as u32, 0)), "paging on leaves the model");
        view.top_row = 0;
        assert_eq!(view.page(1), None);
        assert_eq!(view.scroll_row, Some(10));
    }

    #[test]
    fn sizes_read_as_people_say_them() {
        assert_eq!(size_text(0x6FFB_D000), "1.75 GB");
        assert_eq!(size_text(499_184), "0.5 MB");
        assert_eq!(size_text(3 << 20), "3 MB");
        assert_eq!(size_text(12 * 1024), "12 KB");
        assert_eq!(size_text(640), "640 bytes");
    }

    /// The Memory panel in Words + Binary: one word per row, gap rows, the
    /// Binary footer; "skip ▸" scrolls past a gap; leaving Binary keeps the place.
    #[test]
    fn the_memory_panel_draws_binary_rows_and_skips_gaps() {
        use crate::panels::memory::{MemoryPanel, ViewMode};
        use crate::panels::registers::test_support::Harness;
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        h.settings.mem_format = crate::format::NumFormat::Binary;
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert!(h.painted("binary · one word per row") && h.painted("as int"), "{:?}", h.texts);
        assert!(h.painted(BINARY_FOOTER) || h.texts.iter().any(|t| t.starts_with("Binary doesn")), "{:?}", h.texts);
        // "Hell" of "Hello" at .data, most significant byte first.
        assert!(h.painted(&bits_text(u32::from_le_bytes(*b"Hell"))), "{:?}", h.texts);
        assert!(h.painted("1819043144"), "as int: {:?}", h.texts);
        assert!(h.painted("not in use"), "a gap row: {:?}", h.texts);
        assert!(panel.binary.shown);
        let (start, end) = h.nav.memory_view.expect("published");
        assert_eq!(start, DATA_BASE);
        assert!(end > start);

        // skip ▸ on the first gap: the row after it comes to the top (with
        // enough words after it to fill the table).
        for i in 0..400 {
            h.machine.mem.poke_u32(DATA_BASE + 0x40 + 4 * i, i + 1);
            h.machine.mem.poke_u32(HEAP_BASE + 4 * i, i + 1);
        }
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        let model = panel.binary.model().unwrap().clone();
        let gap = (0..model.rows()).find(|&r| matches!(model.row(r), Some(BinRow::Gap(_)))).unwrap();
        panel.binary.scroll_row = Some(gap + 1);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.binary.top_row, gap + 1);
        let top = panel.binary.top_addr;
        assert_eq!(u64::from(top), model.addr_of(gap + 1));

        // Back to the grid: the same place, in 16-byte rows.
        panel.set_mode(ViewMode::Bytes);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert!(!panel.binary.shown);
        assert_eq!(panel.top_address(), top & !15);
    }

    #[test]
    fn clicking_skip_scrolls_past_the_gap() {
        use crate::panels::memory::MemoryPanel;
        use crate::panels::testing::paint::{Harness, loaded_machine, sample_program};
        let mut machine = loaded_machine(sample_program());
        for i in 0..400 {
            machine.mem.poke_u32(HEAP_BASE + 4 * i, i + 1);
        }
        let mut h = Harness::new(machine).with_screen_size(600.0, 500.0);
        h.settings.mem_format = crate::format::NumFormat::Binary;
        let mut panel = MemoryPanel::new();
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        let model = panel.binary.model().unwrap().clone();
        let gap = (0..model.rows()).find(|&r| matches!(model.row(r), Some(BinRow::Gap(_)))).unwrap();
        let skip = h.text_rect("skip").expect("skip is painted");
        h.click_at(skip.center(), false, |ui, cx| panel.ui(ui, cx));
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.binary.top_row, gap + 1, "the row after the gap is at the top");
        assert_eq!(u64::from(panel.binary.top_addr), model.addr_of(gap + 1));
    }

    #[test]
    fn paging_binary_rows_moves_by_a_screen_and_rebases_past_the_model() {
        let mem = mem_with(&[(DATA_BASE, 1), (DATA_BASE + 4, 2)]);
        let m = BinaryModel::build(&mem, DATA_BASE);
        let rows = m.rows();
        let mut view = BinaryView { model: Some(m), top_row: 0, visible_rows: 1, ..Default::default() };
        assert_eq!(view.page(1), None);
        assert_eq!(view.scroll_row, Some(1));
        view.top_row = rows - 1;
        let end = view.model().unwrap().end;
        assert_eq!(view.page(1), (end < TOP).then_some((end as u32, 0)));
        view.top_row = 0;
        assert_eq!(view.page(-1), Some((DATA_BASE - 4, 0)), "before the model: the address before its base");
    }

    #[test]
    fn places_name_the_segments() {
        assert_eq!(place(HEAP_BASE + 0x1000, 0x7fff_e000), "heap end → stack");
        assert_eq!(place(HEAP_BASE, 0x7fff_e000), "heap → stack");
        assert_eq!(place(DATA_BASE + 0x1000, u64::from(DATA_BASE) + 0x5000), ".data");
        assert_eq!(place(0xffff_1000, TOP), "MMIO end → end of memory");
    }
}

/// Shots of the Binary layout in the real app (PLAN §0 rule 14), cropped to
/// the bottom dock next to `3-states/EdgeRunBottomMemory.png`. Run with
/// `cargo test -p mips-gui --lib -- --ignored shots_b_stack_ --test-threads=1`.
#[cfg(test)]
mod shots {
    use super::super::model::resolve_target;
    use crate::format::NumFormat;
    use crate::panels::Tab;
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};
    use crate::workbench::Stage;
    use eframe::egui::{Key, Modifiers, Rect};
    use mips_core::layout::DATA_BASE;

    fn save(shot: &mut Shot, name: &str) {
        let dir = out_dir("b_stack");
        shot.save(dir.join(format!("{name}_full.png")));
        let mut rect = Rect::NOTHING;
        shot.app(|app| rect = app.panels.memory.shown);
        assert!(rect.is_positive(), "the Memory tab was drawn");
        let image = shot.image();
        let left = (rect.left() - 2.0).max(0.0) as u32;
        let top = (rect.top() - 39.0).max(0.0) as u32;
        let right = ((rect.right() + 2.0) as u32).min(image.width());
        let bottom = ((rect.bottom() + 2.0) as u32).min(image.height());
        let crop = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
        let path = dir.join(format!("{name}.png"));
        crop.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
    }

    /// EdgeRunBottomMemory: Words + Binary from `.data`, a go-to error, in the three themes.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_stack_ --test-threads=1`"]
    fn shots_b_stack_memory_binary() {
        for (theme, name) in
            [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
        {
            let mut shot = Shot::new(1440.0, 900.0);
            shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").key(Key::F3, Modifiers::NONE);
            for _ in 0..12 {
                shot.key(Key::F7, Modifiers::NONE);
            }
            shot.app(|app| {
                app.workbench.switch(Stage::Run);
                app.workbench.focus(Tab::Memory);
                app.settings.mem_format = NumFormat::Binary;
                let m = &mut app.panels.memory;
                m.jump_to(DATA_BASE, 0);
                m.goto_text = "0x1234567890".into();
                m.goto_error = resolve_target(&m.goto_text, None, &app.machine.cpu).err();
            });
            shot.frames(3);
            save(&mut shot, &format!("memory_binary_{name}"));
            // Scrolled to the end of the strings: the gap rows.
            shot.app(|app| app.panels.memory.jump_to(DATA_BASE + 0x58, 0));
            shot.frames(3);
            save(&mut shot, &format!("memory_binary_gaps_{name}"));
        }
    }
}
