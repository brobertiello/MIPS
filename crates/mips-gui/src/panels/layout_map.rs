//! Assemble dock Memory layout tab: where the program lands in the 32-bit
//! address space (WA §5.4.3, PLAN D28, D29).
//!
//! [`rows`] is pure: eight rows top-down (MMIO, .kdata, .ktext, stack, heap,
//! .data, $gp / .extern, .text), each with its address, name, use, note and
//! box style. Run-time facts (the heap after sbrk, the deepest recursion)
//! come in through [`LayoutInputs`]. [`LayoutMapPanel::ui`] draws them under
//! the dock-wide stale strip.

#[cfg(test)]
mod tests;

use super::bitmap::geometry::Geometry;
use super::report::empty_state;
use super::{Action, ListingSegment, PanelCtx, Tab, TabBadge};
use crate::assemble_stage;
use crate::build_report::Outcome;
use crate::run_loop::group_thousands;
use crate::run_state::Phase;
use crate::settings::BitmapSettings;
use crate::theme::{Palette, palette};
use crate::wb::table::dashed_rect;
use crate::wb::text::{self, Weight};
use crate::wb::{TypeRole, focus, metrics};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Layout, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, WidgetInfo,
    WidgetType, pos2, vec2,
};
use mips_core::DeepestCall;
use mips_core::isa::{Op, decode};
use mips_core::layout::{
    DATA_BASE, GP_INIT, HEAP_BASE, KDATA_BASE, KTEXT_BASE, MMIO_BASE, SP_INIT, Segment, TEXT_BASE,
};
use mips_core::program::{DataKind, Program};
use std::sync::Arc;

/// The intro line (verbatim).
pub const INTRO: &str = "Where everything lands in the 32-bit address space (not to scale)";
/// The footer (verbatim).
pub const FOOTER: &str = "Addresses follow the standard MARS layout \u{2014} the same jump buttons appear in the Run stage\u{2019}s Memory tab.";
/// The failed state (verbatim).
pub const FAILED: [&str; 2] =
    ["The memory layout appears once the program assembles.", "Fix the errors in the Report tab first."];
/// What the tab shows before the first assembly.
pub const NO_BUILD: &str = "Assemble the program (F3) to see where it lands in memory.";
/// The .ktext note when the program has no handler (D29, verbatim).
pub const NO_HANDLER: &str = "no handler \u{2014} exceptions stop the program";
/// From this size on, the .data note gives the size instead of the labels.
pub const LARGE_DATA: usize = 4096;

/// How a row's box is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxStyle {
    /// 1 px dashed `border`, `panel` fill.
    Unused,
    /// 2 px frame line and a fill.
    Used,
    /// 2 px `warn`, `warn_bg`.
    Conflict,
}

/// The fill of a used box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxFill {
    Field,
    Raised,
    Hi,
}

/// What clicking a box does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowClick {
    /// Show this segment in the Listing.
    Listing(ListingSegment),
    /// Show this address in the Memory tab (only once a program is loaded).
    Memory(u32),
}

/// One row of the map.
#[derive(Clone, Debug, PartialEq)]
pub struct LayoutRow {
    pub addr: u32,
    pub name: &'static str,
    /// Right of the name: `not used`, `144 B + .space 64`, `152 B · 38 instr`.
    pub use_text: String,
    pub note: String,
    /// Box height in board px.
    pub height: f32,
    pub style: BoxStyle,
    pub fill: BoxFill,
    pub click: Option<RowClick>,
}

/// What the rows need besides the program.
#[derive(Clone, Copy, Debug)]
pub struct LayoutInputs {
    pub bitmap: BitmapSettings,
    /// The program has run (some instructions executed since it was loaded).
    pub has_run: bool,
    /// `machine.sys.heap_ptr` (meaningful after a run).
    pub heap_ptr: u32,
    /// `machine.deepest_call()` (after a run).
    pub deepest: Option<DeepestCall>,
}

impl Default for LayoutInputs {
    fn default() -> Self {
        Self { bitmap: BitmapSettings::default(), has_run: false, heap_ptr: HEAP_BASE, deepest: None }
    }
}

fn g(n: usize) -> String {
    group_thousands(n as u64)
}

/// `208 B`, `32.1 KB`, `1.5 MB`, `0 B`.
pub fn bytes(n: usize) -> String {
    const KB: f64 = 1024.0;
    match n {
        0..1024 => format!("{n} B"),
        _ if (n as f64) < KB * KB => format!("{:.1} KB", n as f64 / KB),
        _ => format!("{:.1} MB", n as f64 / (KB * KB)),
    }
}

/// The numbers written in a source statement (`0x10010000`, `0x1001`, `512`).
fn literals(source: &str) -> impl Iterator<Item = u32> + '_ {
    source.split(|c: char| !c.is_ascii_alphanumeric()).filter_map(|t| {
        if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
            u32::from_str_radix(hex, 16).ok()
        } else if t.starts_with(|c: char| c.is_ascii_digit()) {
            t.parse::<u32>().ok()
        } else {
            None
        }
    })
}

/// Whether the program's code writes the bitmap display's address as a
/// number (`li $t0, 0x10010000`, `lui $t0, 0x1001`): the sign that it draws
/// on the display, rather than only having data where the display sits.
pub fn draws_on_bitmap(program: &Program, base: u32, len: u64) -> bool {
    let end = u64::from(base) + len.max(4);
    let inside = |a: u32| u64::from(a) >= u64::from(base) && u64::from(a) < end;
    let mut seen = std::collections::HashSet::new();
    program.text.iter().filter(|e| e.expansion_index == 0 && seen.insert(e.source.as_str())).any(|e| {
        let lui = e.source.trim_start().to_ascii_lowercase().starts_with("lui");
        literals(&e.source).any(|v| inside(v) || (lui && v <= 0xffff && inside(v << 16)))
    })
}

/// Whether the bitmap display overlaps declared (not `.space`) `.data` the
/// program draws over (PLAN R-DEVICES' overlap rule, limited to programs
/// that address the display, see [`draws_on_bitmap`]).
pub fn bitmap_conflict(program: &Program, bitmap: &BitmapSettings) -> bool {
    let geo = Geometry::from_settings(bitmap);
    let (base, len) = (geo.base, geo.byte_len());
    let end = u64::from(base) + len;
    let overlaps = program.data_items.iter().any(|d| {
        Segment::of(d.addr) == Segment::Data
            && d.kind != DataKind::Space
            && u64::from(d.addr) < end
            && u64::from(d.end()) > u64::from(base)
    });
    overlaps && draws_on_bitmap(program, base, len)
}

/// Whether the code loads `0xffff` into an upper half (`lui …, 0xffff`): it
/// talks to the keyboard and display registers.
fn uses_mmio(program: &Program) -> bool {
    program.text.iter().filter_map(|e| decode(e.word)).any(|i| i.op == Op::Lui && i.imm() == 0xffff)
}

/// Whether the code asks for heap memory (`li $v0, 9` before a `syscall`).
fn uses_sbrk(program: &Program) -> bool {
    program
        .text
        .iter()
        .filter_map(|e| decode(e.word))
        .any(|i| matches!(i.op, Op::Addiu | Op::Addi | Op::Ori) && i.rs() == 0 && i.rt() == 2 && i.imm() == 9)
}

/// The `.text` note: `your code: main, fact`, or `23 procedures in 3 files`.
fn text_note(program: &Program) -> String {
    let user = |a: u32| Segment::of(a) == Segment::Text;
    let mut names: Vec<(u32, &str)> = Vec::new();
    let entry = program.entry_point(true);
    if let Some(label) = program.label_at(entry) {
        names.push((entry, label));
    }
    let mut procedures = std::collections::BTreeSet::new();
    for e in program.text.iter().filter(|e| user(e.addr)) {
        let Some(i) = decode(e.word) else { continue };
        let next = e.addr.wrapping_add(4);
        let target = match i.op {
            Op::Jal => (next & 0xF000_0000) | (i.target() << 2),
            Op::Bgezal | Op::Bltzal => next.wrapping_add((i.simm() << 2) as u32),
            _ => continue,
        };
        if program.label_at(target).is_some() {
            procedures.insert(target);
        }
    }
    for &t in &procedures {
        if let Some(label) = program.label_at(t)
            && !names.iter().any(|(a, _)| *a == t)
        {
            names.push((t, label));
        }
    }
    if names.len() <= 3 {
        if names.is_empty() {
            return "your code".to_string();
        }
        let list: Vec<&str> = names.iter().map(|(_, n)| *n).collect();
        return format!("your code: {}", list.join(", "));
    }
    let files = program.files.len().max(1);
    let n = procedures.len().max(names.len());
    if files > 1 { format!("{} procedures in {} files", g(n), g(files)) } else { format!("{} procedures", g(n)) }
}

/// The eight rows of the map, top-down by address.
pub fn rows(program: &Program, inputs: &LayoutInputs) -> Vec<LayoutRow> {
    let in_seg = |a: u32, s: Segment| Segment::of(a) == s;
    let row = |addr, name, use_text: String, note: String, height, style, fill, click| LayoutRow {
        addr,
        name,
        use_text,
        note,
        height,
        style,
        fill,
        click,
    };
    let mut out = Vec::with_capacity(8);

    // MMIO: the bitmap conflict lives here (where the board puts it).
    let base = Geometry::from_settings(&inputs.bitmap).base;
    let mmio_click = Some(RowClick::Memory(MMIO_BASE));
    out.push(if bitmap_conflict(program, &inputs.bitmap) {
        row(
            MMIO_BASE,
            "MMIO",
            "conflict".into(),
            format!("bitmap display base 0x{base:08x} overlaps your .data!"),
            48.0,
            BoxStyle::Conflict,
            BoxFill::Field,
            mmio_click,
        )
    } else if uses_mmio(program) {
        let note = "keyboard & display registers".to_string();
        row(MMIO_BASE, "MMIO", "used".into(), note, 40.0, BoxStyle::Used, BoxFill::Field, mmio_click)
    } else {
        let note = "keyboard & display registers".to_string();
        row(MMIO_BASE, "MMIO", "not used".into(), note, 40.0, BoxStyle::Unused, BoxFill::Field, mmio_click)
    });

    // .kdata
    let kdata: usize =
        program.data_items.iter().filter(|d| in_seg(d.addr, Segment::KData)).map(|d| d.size as usize).sum();
    out.push(if kdata > 0 {
        row(KDATA_BASE, ".kdata", bytes(kdata), "handler save area".into(), 36.0, BoxStyle::Used, BoxFill::Raised, None)
    } else {
        row(KDATA_BASE, ".kdata", bytes(0), "kernel data".into(), 36.0, BoxStyle::Unused, BoxFill::Raised, None)
    });

    // .ktext
    let ktext: Vec<_> = program.text.iter().filter(|e| in_seg(e.addr, Segment::KText)).collect();
    out.push(match ktext.first() {
        Some(first) => {
            let file = program.text_at(mips_core::layout::EXCEPTION_HANDLER).map_or(first.loc.file, |e| e.loc.file);
            let note = match program.files.get(usize::from(file)) {
                Some(f) if file != 0 => format!("your custom handler ({})", f.name),
                _ => "exception handler code".to_string(),
            };
            let click = Some(RowClick::Listing(ListingSegment::KText));
            row(KTEXT_BASE, ".ktext", bytes(ktext.len() * 4), note, 40.0, BoxStyle::Used, BoxFill::Raised, click)
        }
        None => row(
            KTEXT_BASE,
            ".ktext",
            "not used".into(),
            NO_HANDLER.into(),
            40.0,
            BoxStyle::Unused,
            BoxFill::Raised,
            None,
        ),
    });

    // stack ↓
    let stack_note = match inputs.deepest.filter(|d| d.depth >= 2) {
        Some(d) => {
            let label = program.label_at(d.entry).map_or_else(|| format!("0x{:08x}", d.entry), str::to_string);
            format!("deepest recursion seen: {} frames ({label})", g(d.depth))
        }
        None => "grows down from $sp".to_string(),
    };
    out.push(row(
        SP_INIT,
        "stack \u{2193}",
        "at run time".into(),
        stack_note,
        52.0,
        BoxStyle::Used,
        BoxFill::Hi,
        Some(RowClick::Memory(Segment::Stack.view_base())),
    ));

    // heap ↑
    let heap_click = Some(RowClick::Memory(HEAP_BASE));
    let heap_used = inputs.heap_ptr.saturating_sub(HEAP_BASE) as usize;
    out.push(if inputs.has_run && heap_used > 0 {
        let note = "sbrk (syscall 9) grows up".to_string();
        row(HEAP_BASE, "heap \u{2191}", bytes(heap_used), note, 40.0, BoxStyle::Used, BoxFill::Field, heap_click)
    } else if !inputs.has_run && uses_sbrk(program) {
        let note = "sbrk requests are made at run time".to_string();
        row(HEAP_BASE, "heap \u{2191}", "run time".into(), note, 40.0, BoxStyle::Unused, BoxFill::Field, heap_click)
    } else {
        let note = "sbrk (syscall 9) grows up".to_string();
        row(HEAP_BASE, "heap \u{2191}", "not used".into(), note, 40.0, BoxStyle::Unused, BoxFill::Field, heap_click)
    });

    // .data
    let items: Vec<_> = program.data_items.iter().filter(|d| in_seg(d.addr, Segment::Data)).collect();
    let space: usize = items.iter().filter(|d| d.kind == DataKind::Space).map(|d| d.size as usize).sum();
    let init: usize = program.data.iter().filter(|c| in_seg(c.addr, Segment::Data)).map(|c| c.bytes.len()).sum();
    let total = init + space;
    out.push(if total > 0 {
        let large = total >= LARGE_DATA;
        let note = if large {
            let pct = (total as f64 * 100.0 / f64::from(HEAP_BASE - DATA_BASE)).round();
            format!("{} B \u{2014} {pct}% of the space before the heap", g(total))
        } else {
            let labels: Vec<&str> =
                program.symbols.iter().filter(|s| s.segment() == Segment::Data).map(|s| s.name.as_str()).collect();
            match labels.as_slice() {
                [] => "no labels".to_string(),
                [one] => format!("your labels: {one}"),
                [first, .., last] => format!("your labels: {first} \u{2026} {last}"),
            }
        };
        let use_text = if space > 0 && !large && init > 0 {
            format!("{} + .space {}", bytes(init), g(space))
        } else {
            bytes(total)
        };
        let click = Some(RowClick::Listing(ListingSegment::Data));
        row(DATA_BASE, ".data", use_text, note, 56.0, BoxStyle::Used, BoxFill::Field, click)
    } else {
        let note = "no .data in this program".to_string();
        row(DATA_BASE, ".data", bytes(0), note, 56.0, BoxStyle::Unused, BoxFill::Field, None)
    });

    // $gp / .extern
    let extern_bytes: usize = program
        .data_items
        .iter()
        .filter(|d| d.kind == DataKind::Extern || in_seg(d.addr, Segment::Extern))
        .map(|d| d.size as usize)
        .sum();
    let style = if extern_bytes > 0 { BoxStyle::Used } else { BoxStyle::Unused };
    out.push(row(
        GP_INIT,
        "$gp / .extern",
        bytes(extern_bytes),
        "global pointer region".into(),
        36.0,
        style,
        BoxFill::Field,
        None,
    ));

    // .text
    let words = program.text.iter().filter(|e| in_seg(e.addr, Segment::Text)).count();
    out.push(if words > 0 {
        let use_text = format!("{} \u{b7} {} instr", bytes(words * 4), g(words));
        let click = Some(RowClick::Listing(ListingSegment::Text));
        row(TEXT_BASE, ".text", use_text, text_note(program), 56.0, BoxStyle::Used, BoxFill::Field, click)
    } else {
        row(TEXT_BASE, ".text", "not used".into(), "no code".into(), 56.0, BoxStyle::Unused, BoxFill::Field, None)
    });
    out
}

/// The Memory layout tab of the Assemble dock.
#[derive(Debug, Default)]
pub struct LayoutMapPanel;

impl LayoutMapPanel {
    pub fn new() -> Self {
        Self
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        assemble_stage::stale_strip(ui, cx);
        let Some(build) = cx.doc.last_build.clone() else {
            empty_state(ui, NO_BUILD);
            return;
        };
        let program = match (&build.outcome, &build.program) {
            (Outcome::Ok, Some(program)) => Arc::clone(program),
            _ => {
                failed_state(ui);
                return;
            }
        };
        // Run-time facts only count when the machine runs this build.
        let running_this = cx.machine.program.as_ref().is_some_and(|p| Arc::ptr_eq(p, &program));
        let inputs = LayoutInputs {
            bitmap: cx.settings.bitmap,
            has_run: running_this && cx.machine.stats.instructions > 0,
            heap_ptr: cx.machine.sys.heap_ptr,
            deepest: if running_this { cx.machine.deepest_call() } else { None },
        };
        let rows = rows(&program, &inputs);
        let loaded = cx.run_view.situation.phase != Phase::Idle && cx.machine.program.is_some();
        match show(ui, &rows, loaded) {
            Some(RowClick::Listing(segment)) => {
                cx.nav.listing_segment = Some(segment);
                cx.act(Action::Focus(Tab::TextSegment));
            }
            Some(RowClick::Memory(addr)) => cx.act(Action::ShowInMemory(addr)),
            None => {}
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

/// The failed state: a dashed box with the two verbatim lines.
fn failed_state(ui: &mut Ui) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let rect = ui.available_rect_before_wrap();
    let margin = vec2(14.0, 12.0) * s;
    let pad = vec2(16.0, 24.0) * s;
    let width = (rect.width() - 2.0 * margin.x).max(1.0);
    let room = (width - 2.0 * pad.x).max(1.0);
    let first = text::glyph_text(ui, TypeRole::Body13, FAILED[0], p.body, TextWrapping::wrap_at_width(room));
    let second = text::glyph_text(ui, TypeRole::Body13, FAILED[1], p.muted, TextWrapping::wrap_at_width(room));
    let height = first.size().y + second.size().y + 2.0 * pad.y;
    let boxed = Rect::from_min_size(rect.min + margin, vec2(width, height));
    if ui.is_rect_visible(boxed) {
        dashed_rect(ui.painter(), boxed.shrink(0.5), Stroke::new(1.0, p.border));
        let top = boxed.top() + pad.y;
        first.paint(ui.painter(), pos2(boxed.center().x - first.size().x / 2.0, top), p.body);
        let y = top + first.size().y;
        second.paint(ui.painter(), pos2(boxed.center().x - second.size().x / 2.0, y), p.muted);
    }
    ui.advance_cursor_after_rect(rect);
}

/// The colours of a row's texts: (name, use, note).
fn row_colors(row: &LayoutRow, p: &Palette) -> (Color32, Color32, Color32) {
    // Phosphor's highlight fill is inverted: everything on it is hi_ink.
    if row.style == BoxStyle::Used && row.fill == BoxFill::Hi && p.is_phosphor() {
        return (p.hi_ink, p.hi_ink, p.hi_ink);
    }
    match row.style {
        BoxStyle::Unused => (p.ink, p.faint, p.muted),
        // Phosphor's hi_ink is the dark ink of its inverted fills: on its
        // field and raised the highlight text takes `label`.
        BoxStyle::Used => (p.ink, if p.is_phosphor() { p.label } else { p.hi_ink }, p.muted),
        BoxStyle::Conflict => (p.ink, p.warn, if p.is_phosphor() { p.warn_ink } else { p.hi_ink }),
    }
}

/// Draw the map; returns the box clicked. `loaded`: Memory boxes are links.
fn show(ui: &mut Ui, rows: &[LayoutRow], loaded: bool) -> Option<RowClick> {
    let p = palette(ui);
    let s = metrics(ui).s;
    let mut clicked = None;
    let rect = ui.available_rect_before_wrap();
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(rect).id_salt("layout-map").layout(Layout::top_down(Align::Min)));
    egui::ScrollArea::vertical().id_salt("layout-map-scroll").auto_shrink([false, false]).show(&mut child, |ui| {
        let margin = egui::Margin::symmetric((14.0 * s) as i8, (12.0 * s) as i8);
        egui::Frame::new().inner_margin(margin).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(0.0, 6.0 * s);
            let intro = text::glyph_text(ui, TypeRole::Body, INTRO, p.muted, text::ui_wrapping(ui));
            let (r, _) = ui.allocate_exact_size(intro.size() + vec2(0.0, 4.0 * s), Sense::hover());
            intro.paint(ui.painter(), r.min, p.muted);
            for (i, row) in rows.iter().enumerate() {
                if let Some(c) = row_ui(ui, row, i, loaded, &p) {
                    clicked = Some(c);
                }
            }
            ui.add_space(6.0 * s);
            text::label_with_glyphs(ui, TypeRole::Ui, FOOTER, p.muted);
        });
    });
    ui.advance_cursor_after_rect(rect);
    clicked
}

/// Room the hand-drawn ↓ / ↑ takes after a row title, gap included (em).
const ARROW_ADVANCE: f32 = 0.9;
/// Gap between the title and its arrow (em).
const ARROW_GAP: f32 = 0.42;

/// A row title without its trailing ↓ / ↑, and whether the arrow points down.
pub fn split_arrow(name: &str) -> (&str, Option<bool>) {
    if let Some(title) = name.strip_suffix(" \u{2193}") {
        (title, Some(true))
    } else if let Some(title) = name.strip_suffix(" \u{2191}") {
        (title, Some(false))
    } else {
        (name, None)
    }
}

/// A bold arrow as tall as the cap height of a `size` font, standing on
/// `baseline`, its head `left` + a head's width from the left.
fn paint_arrow(painter: &egui::Painter, left: f32, baseline: f32, size: f32, down: bool, color: Color32) {
    let stroke = Stroke::new((0.11 * size).max(1.2), color);
    let (top, bottom) = (baseline - 0.7 * size, baseline);
    let head = 0.25 * size;
    let x = left + head;
    painter.line_segment([pos2(x, top), pos2(x, bottom)], stroke);
    let (tip, dir) = if down { (bottom, -1.0) } else { (top, 1.0) };
    let wing = tip + dir * head * 1.15;
    painter.add(egui::Shape::line(vec![pos2(x - head, wing), pos2(x, tip), pos2(x + head, wing)], stroke));
}

/// One row: the address and the box. Returns the click when the box is a link.
fn row_ui(ui: &mut Ui, row: &LayoutRow, index: usize, loaded: bool, p: &Palette) -> Option<RowClick> {
    let s = metrics(ui).s;
    let width = ui.available_width();
    let addr_w = crate::wb::metrics::text_w(ui, 86.0, true);
    let gap = 10.0 * s;
    let pad = vec2(10.0, 4.0) * s;
    let box_w = (width - addr_w - gap).max(1.0);
    let room = (box_w - 2.0 * pad.x - 4.0).max(1.0);
    let (name_c, use_c, note_c) = row_colors(row, p);
    let name_font = text::font_weighted(ui, TypeRole::Body, Weight::Bold);
    let name_format =
        eframe::egui::text::TextFormat { line_height: None, ..text::format_with(name_font, TypeRole::Body, name_c) };
    // `stack ↓` / `heap ↑`: the arrow is drawn by hand, bold and cap-high as on the board (R61).
    let (title, arrow) = split_arrow(row.name);
    let font_size = name_format.font_id.size;
    let name = text::layout_glyphs(ui.ctx(), &[(title, name_format)], TextWrapping::no_max_width());
    let arrow_w = if arrow.is_some() { ARROW_ADVANCE * font_size } else { 0.0 };
    let use_room = (room - name.size().x - arrow_w - 8.0 * s).max(1.0);
    let use_text =
        text::glyph_text(ui, TypeRole::MonoSmall, &row.use_text, use_c, TextWrapping::truncate_at_width(use_room));
    let note = text::glyph_text(ui, TypeRole::Caption, &row.note, note_c, TextWrapping::truncate_at_width(room));
    let top_h = name.size().y.max(use_text.size().y);
    let content_h = top_h + note.size().y;
    let height = crate::wb::metrics::text_w(ui, row.height, false).max(content_h + 2.0 * pad.y + 4.0);
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let boxed = Rect::from_min_max(pos2(rect.left() + addr_w + gap, rect.top()), rect.max);
    let click = match row.click {
        Some(RowClick::Memory(_)) if !loaded => None,
        other => other,
    };
    let sense = if click.is_some() { Sense::click() } else { Sense::hover() };
    let response = ui.interact(boxed, ui.id().with(("layout-row", index)), sense);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let addr = text::glyph_text(
            ui,
            TypeRole::MonoSmall,
            &format!("{:08x}", row.addr),
            p.muted,
            TextWrapping::truncate_at_width(addr_w),
        );
        addr.paint(painter, pos2(rect.left(), rect.top() + 4.0 * s), p.muted);
        let fill = match row.fill {
            BoxFill::Field => p.field,
            BoxFill::Raised => p.raised,
            BoxFill::Hi => p.hi_bg,
        };
        let radius = CornerRadius::same(p.btn_radius);
        match row.style {
            BoxStyle::Unused => {
                painter.rect_filled(boxed, radius, p.panel);
                dashed_rect(painter, boxed.shrink(0.5), Stroke::new(1.0, p.border));
            }
            BoxStyle::Used => {
                painter.rect(boxed, radius, fill, Stroke::new(2.0, p.frame.color), StrokeKind::Inside);
            }
            BoxStyle::Conflict => {
                painter.rect(boxed, radius, p.warn_bg, Stroke::new(2.0, p.warn), StrokeKind::Inside);
            }
        }
        if click.is_some() && response.hovered() {
            painter.rect_stroke(boxed.shrink(2.0), radius, Stroke::new(1.0, p.accent), StrokeKind::Inside);
        }
        let x = boxed.left() + pad.x + 2.0;
        let y = boxed.center().y - content_h / 2.0;
        let clip = painter.with_clip_rect(boxed.shrink(1.0).intersect(painter.clip_rect()));
        let name_pos = pos2(x, y + (top_h - name.size().y) / 2.0);
        name.paint(&clip, name_pos, name_c);
        if let (Some(down), Some(first)) = (arrow, name.galley.rows.first()) {
            let baseline = name_pos.y + first.pos.y + first.row.glyphs.first().map_or(0.0, |g| g.pos.y);
            let left = name_pos.x + name.size().x + ARROW_GAP * font_size;
            paint_arrow(&clip, left, baseline, font_size, down, name_c);
        }
        let use_pos = pos2(boxed.right() - pad.x - 2.0 - use_text.size().x, y + (top_h - use_text.size().y) / 2.0);
        use_text.paint(&clip, use_pos, use_c);
        note.paint(&clip, pos2(x, y + top_h), note_c);
        focus::ring(ui, &response);
    }
    let label = format!("{} {} {}", row.name, row.use_text, row.note);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, click.is_some(), &label));
    let tip = match (row.click, loaded) {
        (Some(RowClick::Listing(_)), _) => Some("Show it in the listing"),
        (Some(RowClick::Memory(_)), true) => Some("Show it in the Memory tab"),
        (Some(RowClick::Memory(_)), false) => Some("Run or step the program first: memory is filled when it starts."),
        (None, _) => None,
    };
    let mut response = response;
    if let Some(tip) = tip {
        response = response.on_hover_text(tip);
    }
    if click.is_some() {
        response = response.on_hover_cursor(CursorIcon::PointingHand);
        if response.clicked() {
            return click;
        }
    }
    None
}

/// R61: the stack and heap rows draw their ↓ / ↑ by hand (bold, cap-high,
/// right after the title) instead of the small glyph icon.
#[cfg(test)]
mod arrow_tests {
    use super::*;
    use crate::panels::testing;
    use eframe::egui::{RawInput, Shape};

    #[test]
    fn the_stack_and_heap_arrows_are_drawn_after_their_titles() {
        assert_eq!(split_arrow("stack \u{2193}"), ("stack", Some(true)));
        assert_eq!(split_arrow("heap \u{2191}"), ("heap", Some(false)));
        assert_eq!(split_arrow(".data"), (".data", None));
        let ctx = egui::Context::default();
        testing::install(&ctx);
        let row = LayoutRow {
            addr: 0x7fff_effc,
            name: "stack \u{2193}",
            use_text: "at run time".into(),
            note: "grows down from $sp".into(),
            height: 46.0,
            style: BoxStyle::Used,
            fill: BoxFill::Hi,
            click: None,
        };
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let p = palette(ui);
            row_ui(ui, &row, 0, false, &p);
        });
        out.textures_delta.clear();
        let mut title = None;
        let mut strokes = Vec::new();
        for c in &out.shapes {
            match &c.shape {
                Shape::Text(t) if t.galley.text() == "stack" => title = Some(t.visual_bounding_rect()),
                Shape::Text(t) => assert!(!t.galley.text().contains('\u{2193}'), "no ↓ glyph: {:?}", t.galley.text()),
                Shape::LineSegment { points, stroke } => strokes.push((points[0], points[1], stroke.width)),
                Shape::Path(path) => strokes.extend(path.points.windows(2).map(|w| (w[0], w[1], path.stroke.width))),
                _ => {}
            }
        }
        let title = title.expect("the title without its arrow");
        let arrow: Vec<_> = strokes.iter().filter(|(a, b, _)| a.x.min(b.x) >= title.right() - 0.5).collect();
        assert!(arrow.len() >= 3, "a stem and two wings: {strokes:?}");
        let top = arrow.iter().map(|(a, b, _)| a.y.min(b.y)).fold(f32::INFINITY, f32::min);
        let bottom = arrow.iter().map(|(a, b, _)| a.y.max(b.y)).fold(f32::NEG_INFINITY, f32::max);
        assert!(bottom - top >= 0.6 * title.height(), "cap-high: {top}..{bottom} for {title:?}");
        assert!(arrow.iter().all(|(_, _, w)| *w >= 1.2), "bold: {arrow:?}");
    }
}
