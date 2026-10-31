//! File ▸ Export ▸ Memory range…: a small window to choose what part of
//! memory to save. Start and end may be addresses (`0x10010000`, or bare hex
//! digits as in the Memory panel), labels (`array`), registers (`$sp`, `$gp`,
//! `$pc`) or any of those plus or minus an offset (`array+40`, `$sp-16`);
//! the end may also be a length (`+256`).
//!
//! The window (WN §14.3, board 5-windows/WinExportRange) notes what each
//! field resolves to, says where the range was filled in from, offers quick
//! picks and the formats as a radio list, shows the range or the error (on
//! the offending field), and previews the first lines of the file.

use crate::export::{self, RangeFormat};
use crate::format::{parse_address, parse_value};
use crate::run_loop::group_thousands;
use crate::theme::palette;
use crate::wb::banner;
use crate::wb::button::{self, ButtonKind, ButtonSize, DisabledTip, WbButton};
use crate::wb::input::{Field, FieldState, text_field_h};
use crate::wb::table::dashed_rule;
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::window::{self, ToolAnchor, ToolSpec};
use crate::wb::{Role, Tone, TypeRole, focus, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Id, Layout, Margin, Pos2, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use mips_core::CpuState;
use mips_core::isa::registers;
use mips_core::layout::{DATA_BASE, HEAP_BASE, SP_INIT};
use mips_core::program::Program;

#[cfg(test)]
mod tests;

/// What to export, once the user confirmed it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangeRequest {
    pub start: u32,
    /// Exclusive.
    pub end: u32,
    pub format: RangeFormat,
}

/// The value of one address operand: a register, a label or a number.
fn base_value(text: &str, program: Option<&Program>, cpu: &CpuState) -> Result<u32, String> {
    let t = text.trim();
    if t.is_empty() {
        return Err("Enter an address, a label or a register.".to_string());
    }
    if t.eq_ignore_ascii_case("$pc") || t.eq_ignore_ascii_case("pc") {
        return Ok(cpu.pc);
    }
    if t.starts_with('$') {
        return registers::parse_gpr(t).map(|r| cpu.gpr[r]).ok_or_else(|| format!("'{t}' is not a register."));
    }
    if let Some(sym) = program.and_then(|p| p.symbol(t)) {
        return Ok(sym.addr);
    }
    parse_address(t).ok_or_else(|| format!("'{t}' is not a label, register or address."))
}

/// The operator of an address expression: the last + or - that is not the
/// first character.
fn operator(t: &str) -> Option<(usize, char)> {
    t.char_indices().skip(1).filter(|(_, c)| matches!(c, '+' | '-')).last()
}

/// Resolve an address expression: `base`, `base+offset` or `base-offset`
/// (offsets are decimal unless written `0x…`).
pub fn resolve(text: &str, program: Option<&Program>, cpu: &CpuState) -> Result<u32, String> {
    let t = text.trim();
    match operator(t) {
        Some((i, op)) => {
            let base = base_value(&t[..i], program, cpu)?;
            let off_text = t[i + 1..].trim();
            let off = parse_value(off_text).ok_or_else(|| format!("'{off_text}' is not a number."))?;
            Ok(if op == '+' { base.wrapping_add(off) } else { base.wrapping_sub(off) })
        }
        None => base_value(t, program, cpu),
    }
}

/// Resolve the start and end fields into `[start, end)`; an end written as
/// `+n` is a length.
pub fn resolve_range(start: &str, end: &str, program: Option<&Program>, cpu: &CpuState) -> Result<(u32, u32), String> {
    let s = resolve(start, program, cpu).map_err(|e| format!("Start: {e}"))?;
    let e = match end.trim().strip_prefix('+') {
        Some(len) => {
            let n = parse_value(len).ok_or_else(|| format!("End: '{}' is not a length.", len.trim()))?;
            s.checked_add(n).ok_or_else(|| "End: past the end of memory.".to_string())?
        }
        None => resolve(end, program, cpu).map_err(|e| format!("End: {e}"))?,
    };
    export::check_range(s, e)?;
    Ok((s, e))
}

/// The field an error message is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RangeField {
    Start,
    End,
}

/// Which field gets the error border for `message` (WN §14.3): messages
/// starting "Start:" mark Start; "End:" and the range and span errors mark End.
pub fn error_field(message: &str) -> RangeField {
    if message.starts_with("Start:") { RangeField::Start } else { RangeField::End }
}

/// What a field resolves to, shown to the right of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolutionNote {
    /// A number at a label: "= s_title".
    Label(String),
    /// A label, register or expression: "= 0x10010058".
    Address(u32),
    /// A plain end address: "exclusive".
    Exclusive,
    /// An end written as a length: "256 bytes".
    Bytes(u32),
}

impl ResolutionNote {
    /// The note's text.
    pub fn text(&self) -> String {
        match self {
            ResolutionNote::Label(l) => format!("= {l}"),
            ResolutionNote::Address(a) => format!("= 0x{a:08x}"),
            ResolutionNote::Exclusive => "exclusive".to_string(),
            ResolutionNote::Bytes(1) => "1 byte".to_string(),
            ResolutionNote::Bytes(n) => format!("{} bytes", group_thousands(u64::from(*n))),
        }
    }

    /// Addresses are set in mono, the other notes in sans.
    pub fn is_mono(&self) -> bool {
        matches!(self, ResolutionNote::Address(_))
    }
}

/// The field holds a plain number (no label, register or offset).
fn is_plain_number(text: &str, program: Option<&Program>) -> bool {
    let t = text.trim();
    operator(t).is_none()
        && !t.starts_with('$')
        && !t.eq_ignore_ascii_case("pc")
        && program.and_then(|p| p.symbol(t)).is_none()
        && parse_address(t).is_some()
}

/// The note next to Start: the label at a plain number, or the address a
/// label, register or expression resolves to.
pub fn start_note(text: &str, program: Option<&Program>, cpu: &CpuState) -> Option<ResolutionNote> {
    let addr = resolve(text, program, cpu).ok()?;
    if is_plain_number(text, program) {
        program.and_then(|p| p.label_at(addr)).map(|l| ResolutionNote::Label(l.to_string()))
    } else {
        Some(ResolutionNote::Address(addr))
    }
}

/// The note next to End: "exclusive" for a plain address, "{n} bytes" for a
/// length, or the address an expression resolves to.
pub fn end_note(text: &str, program: Option<&Program>, cpu: &CpuState) -> Option<ResolutionNote> {
    if let Some(len) = text.trim().strip_prefix('+') {
        return parse_value(len).map(ResolutionNote::Bytes);
    }
    let addr = resolve(text, program, cpu).ok()?;
    Some(if is_plain_number(text, program) { ResolutionNote::Exclusive } else { ResolutionNote::Address(addr) })
}

/// Where the window's range was filled in from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrefillSource {
    /// The rows the Memory tab shows.
    MemoryTab,
    /// The program's first data area.
    ProgramData,
    /// The start of `.data`.
    Default,
    /// What was chosen last time.
    Kept,
}

/// The info notice for a prefill source (`area`: the program's first data
/// area, as filled in).
pub fn prefill_text(source: PrefillSource, area: &str) -> String {
    match source {
        PrefillSource::MemoryTab => "Filled in from the rows the Memory tab was showing.".to_string(),
        PrefillSource::ProgramData => format!("Filled in with the program’s first data area ({area})."),
        PrefillSource::Default => format!("Filled in with 0x{DATA_BASE:08x} +256."),
        PrefillSource::Kept => "Your last range is kept.".to_string(),
    }
}

/// How many bytes the preview computes at most.
pub const PREVIEW_BYTES: u32 = 64;
/// Lines in the preview box.
pub const PREVIEW_LINES: usize = 4;

/// The first lines of the file a valid range exports: the header and the
/// first 3 lines of [`export::memory_range`] (computed over at most
/// [`PREVIEW_BYTES`]); for raw bytes, the byte count and the first 16 bytes.
pub fn preview_lines(start: u32, end: u32, format: RangeFormat, read: &dyn Fn(u32) -> u8) -> Vec<String> {
    let span = end.saturating_sub(start);
    if format == RangeFormat::Raw {
        let shown: Vec<String> = (0..span.min(16)).map(|i| format!("{:02x}", read(start.wrapping_add(i)))).collect();
        let mut bytes = shown.join(" ");
        if span > 16 {
            bytes.push_str(" …");
        }
        return vec![
            format!("(binary file: the {} bytes exactly as in memory)", group_thousands(u64::from(span))),
            bytes,
        ];
    }
    let capped = start.saturating_add(span.min(PREVIEW_BYTES));
    let Ok(export::ExportData::Text(text)) = export::memory_range(start, capped, format, read) else {
        return Vec::new();
    };
    // The capped computation's header names the capped range: name the whole one.
    let header = format!("# Memory 0x{start:08x} - 0x{:08x} ({span} bytes, current contents)", end.wrapping_sub(1));
    std::iter::once(header).chain(text.lines().skip(1).map(str::to_string)).take(PREVIEW_LINES).collect()
}

/// The file name the save dialog suggests ("fact_memory_10010000.txt").
pub fn preview_file_name(file_label: &str, start: u32, format: RangeFormat) -> String {
    format!("{}_memory_{start:08x}.{}", crate::files::stem(file_label), format.extension())
}

/// The window's title, subtitle and intro.
pub const TITLE: &str = "Export memory range";
pub const SUBTITLE: &str = "File ▸ Export ▸ Memory range…";
/// The intro, in plain and mono (`true`) runs.
pub const INTRO: [(&str, bool); 9] = [
    (
        "Save part of memory as it is now. Use addresses (bare digits are hexadecimal), labels or registers, \
         optionally plus or minus an offset: ",
        false,
    ),
    ("0x10010000", true),
    (", ", false),
    ("array+40", true),
    (", ", false),
    ("$sp-16", true),
    (". The end is exclusive, or a length such as ", false),
    ("+256", true),
    (".", false),
];

/// Width, title height and first position (relative to the workspace; x 240
/// / y 96 on the 1440 board, below the 56 px header).
const WIDTH_PX: f32 = 600.0;
const TITLE_H_PX: f32 = 44.0;
const OFFSET_PX: Vec2 = vec2(240.0, 40.0);
/// Height of the Start and End fields (px).
const FIELD_H_PX: f32 = 30.0;

/// The window's first position: [`OFFSET_PX`] into the workspace, kept inside it.
pub fn first_position(workspace: Rect, s: f32) -> Pos2 {
    let pos = workspace.left_top() + OFFSET_PX * s;
    let x = pos.x.min(workspace.right() - WIDTH_PX * s).max(workspace.left());
    let y = pos.y.min(workspace.bottom() - 200.0 * s).max(workspace.top());
    pos2(x, y)
}

/// The quick picks: label and tooltip.
const PICKS: [(&str, &str); 3] = [
    (".data", "The start of the data segment."),
    ("heap", "Everything sbrk has allocated so far."),
    ("stack", "From $sp to the top of the stack."),
];

/// What one frame of the window reads.
pub struct RangeView<'a> {
    pub program: Option<&'a Program>,
    pub cpu: &'a CpuState,
    /// The end of the heap (`sbrk`'s break).
    pub heap_end: u32,
    /// Current memory, for the preview.
    pub read: &'a dyn Fn(u32) -> u8,
    /// The document's display name ("fact.asm").
    pub file_label: &'a str,
    /// The area between the header and the status bar.
    pub workspace: Rect,
}

/// The Memory range window.
#[derive(Debug)]
pub struct RangeDialog {
    pub open: bool,
    pub start: String,
    pub end: String,
    pub format: RangeFormat,
    /// Where the range was filled in from (shown until the fields change).
    pub prefill: Option<PrefillSource>,
    /// The fields as filled in.
    prefilled: (String, String),
}

impl Default for RangeDialog {
    fn default() -> Self {
        Self {
            open: false,
            start: String::new(),
            end: String::new(),
            format: RangeFormat::HexDump,
            prefill: None,
            prefilled: (String::new(), String::new()),
        }
    }
}

impl RangeDialog {
    /// Open the window, filled in with the rows the Memory panel shows
    /// (`view`), or else the program's first data area; returns where the
    /// range came from.
    pub fn open_with(&mut self, view: Option<(u32, u32)>, program: Option<&Program>) -> PrefillSource {
        self.open = true;
        let source = self.prefill_from(view, program);
        self.prefill = Some(source);
        self.prefilled = (self.start.clone(), self.end.clone());
        source
    }

    fn prefill_from(&mut self, view: Option<(u32, u32)>, program: Option<&Program>) -> PrefillSource {
        if let Some((s, e)) = view.filter(|(s, e)| e > s) {
            self.start = format!("0x{s:08x}");
            self.end = format!("0x{e:08x}");
            return PrefillSource::MemoryTab;
        }
        if !self.start.is_empty() {
            return PrefillSource::Kept; // keep what was chosen last time
        }
        match program.and_then(|p| p.data_ranges().first().copied().map(|r| (p, r))) {
            Some((p, (s, e))) => {
                self.start = p.label_at(s).map_or_else(|| format!("0x{s:08x}"), str::to_string);
                self.end = format!("+{}", (e - s).clamp(16, 4096));
                PrefillSource::ProgramData
            }
            None => {
                self.start = format!("0x{DATA_BASE:08x}");
                self.end = "+256".to_string();
                PrefillSource::Default
            }
        }
    }

    /// The prefill notice while the fields still hold what was filled in.
    pub fn prefill_notice(&self) -> Option<String> {
        let source = self.prefill?;
        ((self.start.as_str(), self.end.as_str()) == (self.prefilled.0.as_str(), self.prefilled.1.as_str()))
            .then(|| prefill_text(source, &self.prefilled.0))
    }

    /// Draw the window while open; returns the request when the user presses Export.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut crate::dialogs::WindowCtx) -> Option<RangeRequest> {
        let machine = &*wcx.machine;
        let program = machine.program.clone();
        let mem = &machine.mem;
        let read = |addr: u32| mem.peek_u8(addr);
        let view = RangeView {
            program: program.as_deref(),
            cpu: &machine.cpu,
            heap_end: machine.sys.heap_ptr,
            read: &read,
            file_label: wcx.file_label,
            workspace: wcx.workspace,
        };
        self.draw(ctx, &view)
    }

    /// Draw the window; returns the request when the user presses Export.
    pub fn draw(&mut self, ctx: &egui::Context, view: &RangeView<'_>) -> Option<RangeRequest> {
        if !self.open {
            return None;
        }
        let s = metrics::metrics_ctx(ctx).s;
        let spec = ToolSpec {
            id: Id::new("mips-export-range"),
            title: TITLE,
            subtitle: Some(SUBTITLE),
            width: WIDTH_PX,
            anchor: ToolAnchor::At(first_position(view.workspace, s)),
            resizable: false,
            title_h: TITLE_H_PX,
        };
        let mut open = true;
        let mut request = None;
        let mut close = false;
        // The body scrolls when the workspace is too short (960 × 600); the footer stays.
        let footer_h = metrics::metrics_ctx(ctx).footer_button_h + 20.0 * s;
        // From where the window is (it may have been moved) to 8 px above the workspace's bottom.
        let top = ctx.memory(|m| m.area_rect(spec.id)).map_or(first_position(view.workspace, s).y, |r| r.top());
        let max_h = (view.workspace.bottom() - 8.0 * s - top - TITLE_H_PX * s - 4.0 - footer_h).max(120.0 * s);
        window::tool_window(
            ctx,
            &mut open,
            spec,
            |_| {},
            |ui| {
                let resolved = resolve_range(&self.start, &self.end, view.program, view.cpu);
                egui::ScrollArea::vertical()
                    .id_salt("mips-export-range-scroll")
                    .max_height(max_h)
                    .min_scrolled_height(max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| self.body(ui, view, &resolved));
                // The body may have changed the fields (quick picks).
                let resolved = resolve_range(&self.start, &self.end, view.program, view.cpu);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                window::footer(ui, |ui| {
                    let mut export = WbButton::new("Export…")
                        .kind(ButtonKind::Accent)
                        .size(ButtonSize::Footer)
                        .enabled(resolved.is_ok());
                    if let Err(msg) = &resolved {
                        export = export.disabled_tip(DisabledTip::Plain(msg));
                    }
                    if export.show(ui).clicked()
                        && let Ok((start, end)) = resolved
                    {
                        request = Some(RangeRequest { start, end, format: self.format });
                        close = true;
                    }
                    if WbButton::new("Cancel").kind(ButtonKind::Secondary).size(ButtonSize::Footer).show(ui).clicked() {
                        close = true;
                    }
                });
            },
        );
        self.open = open && !close;
        request
    }

    /// Everything above the footer, 14 × 16 px in, 12 px apart.
    fn body(&mut self, ui: &mut Ui, view: &RangeView<'_>, resolved: &Result<(u32, u32), String>) {
        let s = metrics::metrics(ui).s;
        egui::Frame::NONE.inner_margin(Margin::symmetric((16.0 * s).round() as i8, (14.0 * s).round() as i8)).show(
            ui,
            |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 12.0 * s);
                intro(ui);
                let bad = resolved.as_ref().err().map(|m| error_field(m));
                self.fields(ui, view, bad);
                if let Some(notice) = self.prefill_notice() {
                    banner::notice(ui, Role::Info, None, &notice);
                }
                self.quick_picks(ui, view);
                self.formats(ui);
                match resolved {
                    Ok((start, end)) => {
                        result_line(ui, *start, *end);
                        preview(ui, view, *start, *end, self.format);
                    }
                    Err(msg) => {
                        let shown = format!("✕ {msg}");
                        banner::notice(ui, Role::Error, None, &shown);
                    }
                }
            },
        );
    }

    /// The Start and End rows: label, field, resolution note.
    fn fields(&mut self, ui: &mut Ui, view: &RangeView<'_>, bad: Option<RangeField>) {
        let s = metrics::metrics(ui).s;
        let label_w = metrics::text_w(ui, 70.0, false);
        let field_w = metrics::text_w(ui, 260.0, false);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(12.0 * s, 8.0 * s);
            for field in [RangeField::Start, RangeField::End] {
                ui.horizontal(|ui| {
                    let (name, text) = match field {
                        RangeField::Start => ("Start", &mut self.start),
                        RangeField::End => ("End", &mut self.end),
                    };
                    field_label(ui, name, label_w, FIELD_H_PX * s);
                    let state = if bad == Some(field) { FieldState::Error } else { FieldState::Normal };
                    let f = Field {
                        text,
                        id_salt: Id::new("mips-export-range").with(name),
                        width: Some(field_w),
                        hint: "",
                        state,
                        role: TypeRole::Input,
                    };
                    text_field_h(ui, f, FIELD_H_PX)
                        .widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, name));
                    let note = match field {
                        RangeField::Start => start_note(&self.start, view.program, view.cpu),
                        RangeField::End => end_note(&self.end, view.program, view.cpu),
                    };
                    if let Some(note) = note {
                        note_label(ui, &note);
                    }
                });
            }
        });
    }

    /// "Quick picks:" and the .data, heap and stack chips.
    fn quick_picks(&mut self, ui: &mut Ui, view: &RangeView<'_>) {
        let s = metrics::metrics(ui).s;
        let p = palette(ui);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;
            text::label_with_glyphs(ui, TypeRole::Ui, "Quick picks:", p.muted);
            for (i, (label, tip)) in PICKS.iter().enumerate() {
                if !pick_chip(ui, label).on_hover_text(*tip).clicked() {
                    continue;
                }
                match i {
                    0 => {
                        self.start = format!("0x{DATA_BASE:08x}");
                        self.end = "+256".to_string();
                    }
                    1 => {
                        self.start = format!("0x{HEAP_BASE:08x}");
                        self.end =
                            if view.heap_end > HEAP_BASE { format!("0x{:08x}", view.heap_end) } else { "+256".into() };
                    }
                    _ => {
                        self.start = "$sp".to_string();
                        self.end = format!("0x{:08x}", SP_INIT + 4);
                    }
                }
            }
        });
    }

    /// FORMAT: one radio row per format (label, extension on the right).
    fn formats(&mut self, ui: &mut Ui) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            window::section_title(ui, "Format", Tone::Muted);
            for f in RangeFormat::ALL {
                if format_row(ui, f, self.format == f).clicked() {
                    self.format = f;
                }
            }
        });
    }
}

// ---------------------------------------------------------------- drawing

/// The font of `role` in `weight`, at `px` board px instead of the role's size.
fn font_px(ui: &Ui, role: TypeRole, weight: Weight, px: f32) -> FontId {
    let mut font = text::font_weighted(ui, role, weight);
    font.size *= px / text::spec(role).mock_px;
    font
}

/// Show a laid-out text as the next item.
fn show_text(ui: &mut Ui, laid: &GlyphText, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, color);
    }
    response
}

/// The intro: 13/19 `body`, the examples in mono.
fn intro(ui: &mut Ui) {
    let p = palette(ui);
    let k = text::scale(ui.style(), false);
    let line = Some(19.0 * k);
    let sans = TextFormat { line_height: line, ..text::format(ui, TypeRole::Body13, p.body) };
    let mono = TextFormat { line_height: line, ..text::format(ui, TypeRole::Input, p.body) };
    let runs: Vec<(&str, TextFormat)> =
        INTRO.iter().map(|&(t, is_mono)| (t, if is_mono { mono.clone() } else { sans.clone() })).collect();
    let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::wrap_at_width(ui.available_width().max(1.0)));
    show_text(ui, &laid, p.body);
}

/// "Start" / "End" (13, 600) in a `width` × `height` cell.
fn field_label(ui: &mut Ui, name: &str, width: f32, height: f32) {
    let p = palette(ui);
    let format =
        text::format_with(text::font_weighted(ui, TypeRole::Body13, Weight::SemiBold), TypeRole::Body13, p.ink);
    let laid = text::layout_glyphs(ui.ctx(), &[(name, format)], TextWrapping::no_max_width());
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    laid.paint(ui.painter(), pos2(rect.left(), rect.center().y - laid.size().y / 2.0), p.ink);
}

/// A resolution note (12 `muted`; addresses in mono).
fn note_label(ui: &mut Ui, note: &ResolutionNote) {
    let p = palette(ui);
    let role = if note.is_mono() { TypeRole::CodeHint } else { TypeRole::Ui };
    text::label_with_glyphs(ui, role, &note.text(), p.muted);
}

/// A quick-pick chip: mono 12, padding 2 × 9, 1 px `ink` border.
fn pick_chip(ui: &mut Ui, label: &str) -> Response {
    let p = palette(ui);
    let s = metrics::metrics(ui).s;
    let laid = text::glyph_text(ui, TypeRole::CodeHint, label, Color32::PLACEHOLDER, TextWrapping::no_max_width());
    let size = laid.size() + 2.0 * vec2(9.0, 2.0) * s;
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if ui.is_rect_visible(rect) {
        let fill = if response.hovered() { p.btn_hover } else { p.panel };
        ui.painter().rect(rect, CornerRadius::same(p.btn_radius), fill, Stroke::new(1.0, p.ink), StrokeKind::Inside);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, p.ink);
        focus::ring(ui, &response);
    }
    response
}

/// One FORMAT row: 32 px, radio, label (600 when selected), extension.
fn format_row(ui: &mut Ui, format: RangeFormat, selected: bool) -> Response {
    let p = palette(ui);
    let s = metrics::metrics(ui).s;
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0 * s), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, selected, format.label()));
    if ui.is_rect_visible(rect) {
        dashed_rule(ui.painter(), rect.bottom() - 0.5, rect.x_range(), p.cell_border);
        let side = 14.0 * s;
        let center = pos2(rect.left() + side / 2.0, rect.center().y);
        button::paint_radio(ui, center, side / 2.0, selected, true, &p);
        focus::ring_part(ui, &response, Rect::from_center_size(center, vec2(side, side)));
        let weight = if selected { Weight::SemiBold } else { Weight::Regular };
        let label_fmt = text::format_with(text::font_weighted(ui, TypeRole::Body13, weight), TypeRole::Body13, p.ink);
        let ext = text::glyph_text(
            ui,
            TypeRole::CodeHint,
            &format!(".{}", format.extension()),
            p.muted,
            TextWrapping::no_max_width(),
        );
        let label_x = rect.left() + side + 10.0 * s;
        let room = rect.right() - label_x - ext.size().x - 12.0 * s;
        let label = text::layout_glyphs(
            ui.ctx(),
            &[(format.label(), label_fmt)],
            TextWrapping::truncate_at_width(room.max(1.0)),
        );
        label.paint(ui.painter(), pos2(label_x, rect.center().y - label.size().y / 2.0), p.ink);
        ext.paint(ui.painter(), pos2(rect.right() - ext.size().x, rect.center().y - ext.size().y / 2.0), p.muted);
    }
    response
}

/// "✓ 0x10010000 - 0x100100ff (256 bytes)" (mono 13, 600, `accent`).
fn result_line(ui: &mut Ui, start: u32, end: u32) {
    let p = palette(ui);
    let format =
        text::format_with(text::font_weighted(ui, TypeRole::Input, Weight::SemiBold), TypeRole::Input, p.accent);
    let line = format!("✓ 0x{start:08x} - 0x{:08x} ({} bytes)", end - 1, group_thousands(u64::from(end - start)));
    let laid = text::layout_glyphs(ui.ctx(), &[(&line, format)], TextWrapping::wrap_at_width(ui.available_width()));
    show_text(ui, &laid, p.accent);
}

/// FIRST LINES OF {file} and the preview box.
fn preview(ui: &mut Ui, view: &RangeView<'_>, start: u32, end: u32, format: RangeFormat) {
    let p = palette(ui);
    let s = metrics::metrics(ui).s;
    let lines = preview_lines(start, end, format, view.read);
    let name = preview_file_name(view.file_label, start, format);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0 * s, 4.0 * s);
        ui.horizontal(|ui| {
            let title =
                text::glyph_text(ui, TypeRole::MenuGroup, "First lines of", p.muted, TextWrapping::no_max_width());
            show_text(ui, &title, p.muted);
            let file_fmt = text::format_with(
                text::font_weighted(ui, TypeRole::MonoSmall, Weight::SemiBold),
                TypeRole::MonoSmall,
                p.ink,
            );
            let room = ui.available_width();
            let file =
                text::layout_glyphs(ui.ctx(), &[(&name, file_fmt)], TextWrapping::truncate_at_width(room.max(1.0)));
            show_text(ui, &file, p.ink);
        });
        let font = font_px(ui, TypeRole::MonoSmall, Weight::Regular, 11.0);
        let line_h = 17.0 * text::scale(ui.style(), true);
        let pad = vec2(10.0, 8.0) * s;
        let height = PREVIEW_LINES as f32 * line_h + 2.0 * pad.y + 2.0;
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        if !ui.is_rect_visible(rect) {
            return;
        }
        ui.painter().rect(
            rect,
            CornerRadius::same(p.btn_radius),
            p.canvas,
            Stroke::new(1.0, p.border),
            StrokeKind::Inside,
        );
        // Mono text is 1.12 × the board's, so the dump's ASCII column can be
        // wider than the box: it scrolls sideways instead of being cut off.
        let inner = rect.shrink2(pad + Vec2::splat(1.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
        egui::ScrollArea::horizontal()
            .id_salt("mips-export-range-preview")
            .auto_shrink([false, true])
            .max_height(inner.height())
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for line in &lines {
                    let format = TextFormat { font_id: font.clone(), color: p.ink, ..Default::default() };
                    let laid = text::layout_glyphs(ui.ctx(), &[(line, format)], TextWrapping::no_max_width());
                    let (row, _) = ui.allocate_exact_size(vec2(laid.size().x, line_h), Sense::hover());
                    laid.paint(ui.painter(), pos2(row.left(), row.center().y - laid.size().y / 2.0), p.ink);
                }
            });
    });
}
