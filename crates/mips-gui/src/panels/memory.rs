//! The Run stage's Memory tab (RB §6): jump chips, a Go to row with the unit
//! and format dropdowns, the virtual table, the edit card and a footer.
//!
//! Two views share one table:
//! * **Words** - rows of 16 bytes shown as four little-endian words in
//!   `settings.mem_format` (or, with the **Double** format, as two 8-byte
//!   doubles, low word first), plus an ascii column and, on wide docks, notes
//!   (labels, `$sp`, ...);
//! * **Bytes** - the same rows as 16 individual bytes;
//! * **Words + Binary** - one word per row, long empty stretches collapsed
//!   into gap rows (`memory/binary.rs`).
//!
//! The words from `$sp` upward are the Stack tab's (`panels/stack.rs`); the
//! `$sp` chip here just jumps. Rows are virtualised over a 1 MiB window of
//! the address space; the window moves automatically when jumping or paging,
//! so every address is reachable. All reads use the side-effect-free
//! `Memory::peek_*` accessors; while the program runs live, the rows shown
//! are a snapshot refreshed when `RunView::snapshot_gen` changes.

pub mod binary;
pub mod edit;
pub mod grid;
pub mod model;
pub mod table;

use super::live::LiveSnapshot;
use super::{PanelCtx, TabBadge};
use crate::format::NumFormat;
use crate::theme;
use crate::wb::banner::notice_tail;
use crate::wb::chip::{ChipKind, chip, dropdown_chip};
use crate::wb::input::{Field, FieldState, text_field_h};
use crate::wb::menu::{self, MenuItem};
use crate::wb::metrics::text_w;
use crate::wb::text::{self, Weight};
use crate::wb::{Icon, Role, TypeRole, icons, metrics};
use edit::{PAUSE_TO_EDIT, where_text};
use eframe::egui::text::TextWrapping;
use eframe::egui::{self, Align, Layout, Rect, Sense, UiBuilder, pos2, vec2};
use mips_core::isa::registers::{GP, SP};
use mips_core::layout::{DATA_BASE, HEAP_BASE, KDATA_BASE, KTEXT_BASE, MMIO_BASE, Segment, TEXT_BASE};
use model::{
    BadAccess, GotoError, ROW_BYTES, RowData, resolve_target, row_address, row_in_window, window_base_for, window_rows,
};
use std::cell::RefCell;
use std::collections::HashMap;
use table::{Cells, FrameData, LIVE_TIP};

/// Which memory view is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// Four words per 16-byte row.
    #[default]
    Words,
    /// Sixteen bytes per row.
    Bytes,
}

/// Formats offered by the memory format selector (besides **Double**, which
/// is the Float format shown 8 bytes at a time; see [`double_view`]).
pub const MEM_FORMATS: [NumFormat; 6] =
    [NumFormat::Hex, NumFormat::Signed, NumFormat::Unsigned, NumFormat::Binary, NumFormat::Float, NumFormat::Ascii];

/// Label of the Double choice in the format selector.
pub const DOUBLE_LABEL: &str = "Double";

/// What the Double choice means (its tooltip).
const DOUBLE_TIP: &str = "IEEE-754 double precision: 8 bytes per value, low word first.";

/// Where the Double choice is remembered (in egui's persisted memory, so it
/// survives restarts like `settings.mem_format` does).
fn double_id() -> egui::Id {
    egui::Id::new("memory_double_format")
}

/// Whether the Memory panel shows doubles: the Double choice is on and the
/// memory format is still Float (choosing any other format, here or in the
/// Settings window, turns it off).
pub fn double_view(ctx: &egui::Context, mem_format: NumFormat) -> bool {
    mem_format == NumFormat::Float && ctx.data_mut(|d| d.get_persisted::<bool>(double_id())).unwrap_or(false)
}

/// Turn the Double format on (which also selects Float) or off.
pub fn set_double_view(ctx: &egui::Context, mem_format: &mut NumFormat, on: bool) {
    if on {
        *mem_format = NumFormat::Float;
    }
    ctx.data_mut(|d| d.insert_persisted(double_id(), on));
}

/// The name of the memory format shown: [`DOUBLE_LABEL`] in the Double
/// format, else the format's own label.
pub fn format_label(ctx: &egui::Context, mem_format: NumFormat) -> &'static str {
    if double_view(ctx, mem_format) { DOUBLE_LABEL } else { mem_format.label() }
}

/// The choices of a memory-format selector: [`MEM_FORMATS`] with **Double**
/// after Float. Shared by the Memory panel and the Settings window, so both
/// offer the same formats.
pub fn format_choices(ui: &mut egui::Ui, mem_format: &mut NumFormat) {
    let ctx = ui.ctx().clone();
    let double = double_view(&ctx, *mem_format);
    for f in MEM_FORMATS {
        if ui.selectable_label(!double && *mem_format == f, f.label()).clicked() {
            *mem_format = f;
            set_double_view(&ctx, mem_format, false);
        }
        if f == NumFormat::Float && ui.selectable_label(double, DOUBLE_LABEL).on_hover_text(DOUBLE_TIP).clicked() {
            set_double_view(&ctx, mem_format, true);
        }
    }
}

/// The format dropdown's menu: the same choices as [`format_choices`], as
/// kit menu rows with a check on the format shown.
fn format_menu(ui: &mut egui::Ui, mem_format: &mut NumFormat) {
    let ctx = ui.ctx().clone();
    let double = double_view(&ctx, *mem_format);
    for f in MEM_FORMATS {
        if menu::item(ui, MenuItem::new(f.label()).check(!double && *mem_format == f)).clicked() {
            *mem_format = f;
            set_double_view(&ctx, mem_format, false);
            ui.close();
        }
        if f == NumFormat::Float
            && menu::item(ui, MenuItem::new(DOUBLE_LABEL).check(double).tooltip(DOUBLE_TIP)).clicked()
        {
            set_double_view(&ctx, mem_format, true);
            ui.close();
        }
    }
}

/// `[start, start + bytes)` for `Nav::memory_view`, the end clamped to the
/// top of the address space.
pub fn view_range(start: u32, bytes: u64) -> (u32, u32) {
    (start, (u64::from(start) + bytes).min(u64::from(u32::MAX)) as u32)
}

/// Rows of context kept above a go-to / navigation target.
pub const TARGET_CONTEXT_ROWS: usize = 3;

/// Rows of context kept above a register a jump chip shows.
const REGISTER_CONTEXT_ROWS: usize = 1;

/// The footer of each state (RB §6.5, verbatim).
pub const WORDS_FOOTER: &str = "outlined = written recently · ▸ marks $sp · hover a word for int / float / ASCII / instruction · double-click to edit";
pub const BYTES_FOOTER: &str =
    "outlined = written recently · ▸ marks $sp · hover a byte for its values · double-click to edit";
pub const DOUBLE_FOOTER: &str =
    "8 bytes per value, low word first · hover a value for its two words · double-click to edit";
pub const EDITING_FOOTER: &str = "double-click a word to edit · Enter applies · Esc cancels";
pub const RUNNING_FOOTER: &str = "running: a live snapshot · double-click shows the notice above, not an editor";

/// The Go to field's tooltip.
const GOTO_TIP: &str = "Go to an address (0x10010000 or 10010000 - bare digits are hex), a label (msg), \
                        a segment (.data, .text, heap, mmio), a register ($sp, $t0, pc) or an offset from one \
                        (msg+8, $sp-16). Press Enter.";

/// The format dropdown's tooltip.
const FORMAT_TIP: &str = "How values are shown. Hex: raw bits; Decimal: signed (two's complement); Unsigned; \
                          Binary: every bit (easiest to read in the Bytes view); Float: IEEE-754 single precision; \
                          Double: IEEE-754 double precision, two words per value (in the Words view); \
                          ASCII: the bytes as characters. Bytes cannot be floats, so the byte view shows hex for \
                          Float and Double.";

/// The two ints a tiny denormal double is made of ("holds two ints (1, 1)"):
/// both words small, so the high word's exponent bits are zero.
pub fn two_small_ints(bits: u64) -> Option<(i32, i32)> {
    let (lo, hi) = (bits as u32, (bits >> 32) as u32);
    (bits != 0 && lo <= 0xffff && hi <= 0xffff).then_some((lo as i32, hi as i32))
}

/// A register a jump chip follows: its chip stays selected while the
/// register's value is on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follow {
    Sp,
    Gp,
}

/// One jump chip.
struct Jump {
    label: &'static str,
    /// Written into the Go to field when the chip is clicked.
    field: &'static str,
    addr: u32,
    tip: String,
    seg: Option<Segment>,
    follow: Option<Follow>,
}

/// The Memory tab.
pub struct MemoryPanel {
    mode: ViewMode,
    /// First address of the scrollable window (multiple of 16).
    window_base: u32,
    /// Row of the window to scroll to the top next frame.
    scroll_to_row: Option<usize>,
    /// Address to show next frame with rows of context above it (the
    /// Binary layout, whose rows are not the window's 16-byte rows).
    scroll_to_addr: Option<(u32, usize)>,
    /// The Binary layout (Words + Binary format).
    binary: binary::BinaryView,
    /// Addresses shown last frame, `[start, end)`.
    view: (u32, u32),
    /// First visible row of the table last time it was shown.
    grid_top_row: usize,
    /// Fully visible rows last frame.
    visible_rows: usize,
    /// Selection, edit and refused edit.
    cells: Cells,
    goto_text: String,
    goto_error: Option<GotoError>,
    follow: Option<Follow>,
    /// The pointer was over the table last frame (for PageUp/PageDown keys).
    hovered: bool,
    /// The double under the pointer (the denormal footer).
    hovered_double: Option<(u32, u64)>,
    /// Height of the edit card last frame (the table leaves room for it).
    card_h: f32,
    /// Rows read during this live snapshot (while the program runs live).
    live_rows: LiveSnapshot<RefCell<HashMap<u32, RowData>>>,
    /// Where the tab was drawn last (the shots crop the dock from the app).
    #[cfg(test)]
    shown: Rect,
    /// The shots turn the Double format on or off through this (it lives in
    /// the egui context, which they cannot reach).
    #[cfg(test)]
    double_request: Option<bool>,
}

impl Default for MemoryPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for MemoryPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryPanel").field("mode", &self.mode).field("window_base", &self.window_base).finish()
    }
}

impl MemoryPanel {
    /// A panel showing the `.data` segment in the word view.
    pub fn new() -> Self {
        Self {
            mode: ViewMode::Words,
            window_base: window_base_for(DATA_BASE),
            scroll_to_row: Some(0),
            scroll_to_addr: None,
            binary: binary::BinaryView::default(),
            view: (DATA_BASE, DATA_BASE),
            grid_top_row: 0,
            visible_rows: 16,
            cells: Cells::default(),
            goto_text: String::new(),
            goto_error: None,
            follow: None,
            hovered: false,
            hovered_double: None,
            card_h: 0.0,
            live_rows: LiveSnapshot::new(),
            #[cfg(test)]
            shown: Rect::NOTHING,
            #[cfg(test)]
            double_request: None,
        }
    }

    /// The view shown.
    pub fn mode(&self) -> ViewMode {
        self.mode
    }

    /// Draw the panel.
    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        if let Some(addr) = cx.nav.memory_addr.take() {
            self.jump_to(addr, TARGET_CONTEXT_ROWS);
            self.cells.selected = Some(addr);
        }
        if !cx.run_view.live {
            self.live_rows.invalidate();
        }
        let s = metrics(ui).s;
        // Padding 8 × 12, gap 6 (RB §6.1).
        let outer = ui.available_rect_before_wrap();
        #[cfg(test)]
        {
            self.shown = outer;
            if let Some(on) = self.double_request.take() {
                set_double_view(ui.ctx(), &mut cx.settings.mem_format, on);
            }
        }
        let inner = outer.shrink2(vec2(12.0 * s, 8.0 * s));
        ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)), |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0 * s, 6.0 * s);
            self.body(ui, cx, s);
        });
        self.keyboard_paging(ui);
    }

    fn body(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, s: f32) {
        self.jump_chips(ui, cx, s);
        self.goto_row(ui, cx, s);
        if self.cells.notice_showing(ui) {
            notice_tail(ui, Role::Error, PAUSE_TO_EDIT, "F6 pauses");
        }
        if cx.machine.program.is_none() {
            let muted = theme::palette(ui).muted;
            ui.add_space(8.0 * s);
            text::label_with_glyphs(ui, TypeRole::Ui, "Assemble the program (F3) to load it into memory.", muted);
            return;
        }

        let had = self.cells.begin_table(cx);
        let gap = ui.spacing().item_spacing.y;
        let footer_h = text::row_height(ui, TypeRole::Caption);
        let card = if self.cells.edit.is_some() { self.card_h + gap } else { 0.0 };
        let min_h = table::Metrics::new(ui).row_h * 4.0;
        // Four rows at least (beside an edit card), but never under the footer
        // (24 pt text in a short dock).
        let above_footer = (ui.available_height() - footer_h - gap).max(1.0);
        let table_h = (above_footer - card).max(min_h.min(above_footer));
        let width = ui.available_width();
        let binary = self.binary_layout(ui.ctx(), cx.settings.mem_format);
        if binary != self.binary.shown {
            // Keep the top address when switching between the layouts.
            let (top, follow) = (self.top_address(), self.follow);
            self.jump_to(top, 0);
            self.follow = follow;
        }
        ui.allocate_ui_with_layout(vec2(width, table_h), Layout::top_down(Align::Min), |ui| {
            ui.set_min_size(vec2(width, table_h));
            if binary {
                binary::show(self, ui, cx);
            } else {
                self.binary.shown = false;
                self.scroll_to_addr = None;
                grid::show(self, ui, cx);
            }
        });
        self.cells.end_table(had);
        if let Some(addr) = self.cells.follow.take() {
            self.jump_to(addr, TARGET_CONTEXT_ROWS);
            self.cells.selected = Some(addr);
        }

        let symbols = cx.machine.program.clone();
        let label = format_label(ui.ctx(), cx.settings.mem_format);
        let place = self.cells.edit.as_ref().map(|e| {
            let symbols = symbols.as_deref().map(|p| p.symbols.as_slice()).unwrap_or(&[]);
            where_text(symbols, e.key, label)
        });
        if let Some(place) = place
            && let Some(h) = self.cells.card(ui, cx, &place)
            && (h - self.card_h).abs() > 0.5
        {
            self.card_h = h;
            ui.ctx().request_repaint();
        }
        self.footer(ui, cx, footer_h);
    }

    // ------------------------------------------------------------ jump chips

    fn jumps(cx: &PanelCtx) -> Vec<Jump> {
        let cpu = &cx.machine.cpu;
        let hex = crate::format::hex32;
        let (sp, gp) = (cpu.reg(SP), cpu.reg(GP));
        let has_ktext = cx
            .machine
            .program
            .as_ref()
            .is_some_and(|p| p.text.iter().rev().any(|e| Segment::of(e.addr) == Segment::KText));
        let mut jumps = vec![
            Jump {
                label: ".data",
                field: ".data",
                addr: DATA_BASE,
                tip: "Static data declared after .data (starts at 0x10010000).".into(),
                seg: Some(Segment::Data),
                follow: None,
            },
            Jump {
                label: ".extern/$gp",
                field: "$gp",
                addr: gp,
                tip: format!("The .extern area (0x10000000), reached through $gp = {} with 16-bit offsets.", hex(gp)),
                seg: Some(Segment::Extern),
                follow: Some(Follow::Gp),
            },
            Jump {
                label: "heap",
                field: "heap",
                addr: HEAP_BASE,
                tip: format!(
                    "Dynamic memory handed out by sbrk (syscall 9), from 0x10040000 upward. Next free heap \
                     address: {}.",
                    hex(cx.machine.sys.heap_ptr)
                ),
                seg: Some(Segment::Heap),
                follow: None,
            },
            Jump {
                label: "$sp",
                field: "$sp",
                addr: sp,
                tip: format!(
                    "Top of the stack: where $sp points ({}). The stack grows toward lower addresses; the Stack \
                     tab lists its words with their offsets.",
                    hex(sp)
                ),
                seg: None,
                follow: Some(Follow::Sp),
            },
            Jump {
                label: ".text",
                field: ".text",
                addr: TEXT_BASE,
                tip: "Your program's machine code (starts at 0x00400000).".into(),
                seg: Some(Segment::Text),
                follow: None,
            },
        ];
        if has_ktext {
            jumps.push(Jump {
                label: ".ktext",
                field: ".ktext",
                addr: KTEXT_BASE,
                tip: "Kernel code (0x80000000); the exception handler lives at 0x80000180.".into(),
                seg: Some(Segment::KText),
                follow: None,
            });
        }
        jumps.push(Jump {
            label: ".kdata",
            field: ".kdata",
            addr: KDATA_BASE,
            tip: "Kernel data (0x90000000).".into(),
            seg: Some(Segment::KData),
            follow: None,
        });
        jumps.push(Jump {
            label: "MMIO",
            field: "mmio",
            addr: MMIO_BASE,
            tip: "Memory-mapped I/O (0xffff0000): keyboard receiver control/data at 0xffff0000/4, display \
                  transmitter control/data at 0xffff0008/c."
                .into(),
            seg: Some(Segment::Mmio),
            follow: None,
        });
        jumps
    }

    /// Whether `addr` is in the rows shown last frame.
    fn shows(&self, addr: u32) -> bool {
        (self.view.0..self.view.1).contains(&addr)
    }

    /// Whether the table shows one word per row: the Words view in the
    /// Binary format (RB §6.2).
    pub fn binary_layout(&self, ctx: &egui::Context, mem_format: NumFormat) -> bool {
        self.mode == ViewMode::Words && mem_format == NumFormat::Binary && !double_view(ctx, mem_format)
    }

    /// The register chip that is selected: the one followed, while its value is on screen.
    fn followed(&self, cx: &PanelCtx) -> Option<Follow> {
        let value = |f: Follow| cx.machine.cpu.reg(if f == Follow::Sp { SP } else { GP });
        self.follow.filter(|&f| self.shows(value(f)))
    }

    fn jump_chips(&mut self, ui: &mut egui::Ui, cx: &PanelCtx, s: f32) {
        let current = self.current_segment();
        let followed = self.followed(cx);
        let jumps = Self::jumps(cx);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0 * s, 4.0 * s);
            for j in jumps {
                let selected = match (followed, j.follow) {
                    (Some(f), Some(g)) => f == g,
                    (Some(_), None) => false,
                    (None, _) => j.seg.is_some() && j.seg == current,
                };
                let label = if selected { format!("{} ✓", j.label) } else { j.label.to_string() };
                let kind = if selected { ChipKind::Selected } else { ChipKind::Outline };
                if chip(ui, &label, kind).on_hover_text(&j.tip).clicked() {
                    self.goto_text = j.field.to_string();
                    self.goto_error = None;
                    let context = if j.follow.is_some() { REGISTER_CONTEXT_ROWS } else { 0 };
                    self.jump_to(j.addr, context);
                    self.cells.selected = j.follow.is_some().then_some(j.addr);
                    self.follow = j.follow;
                }
            }
        });
    }

    // ------------------------------------------------------------ go to row

    fn goto_row(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, s: f32) {
        let p = theme::palette(ui);
        let height = text::row_height(ui, TypeRole::Ui).max(24.0 * s);
        let mut wrapped = false;
        ui.allocate_ui_with_layout(vec2(ui.available_width(), height), Layout::left_to_right(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;
            let bold = text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold);
            ui.label(text::rich(ui, TypeRole::Ui, "Go to").font(bold).color(p.ink));
            let state = if self.goto_error.is_some() { FieldState::Error } else { FieldState::Normal };
            let field = Field {
                text: &mut self.goto_text,
                id_salt: egui::Id::new("memory_goto"),
                width: Some(text_w(ui, 120.0, true)),
                hint: "address, label or $reg",
                state,
                role: TypeRole::Values,
            };
            let placed = ui.scope(|ui| text_field_h(ui, field, 24.0));
            let resp = placed.inner.on_hover_text(GOTO_TIP);
            if cx.run_view.live && self.goto_error.is_none() && !resp.has_focus() {
                // While the values are a live snapshot the field steps back:
                // its border becomes 1 px `cell_border` (RB §6.1).
                let radius = egui::CornerRadius::same(p.btn_radius);
                let stroke = egui::Stroke::new(1.0, p.cell_border);
                ui.painter().rect_stroke(placed.response.rect, radius, stroke, egui::StrokeKind::Inside);
            }
            if resp.changed() {
                self.goto_error = None;
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.goto(cx);
            }

            let unit = match self.mode {
                ViewMode::Words => "Words",
                ViewMode::Bytes => "Bytes",
            };
            let mode = self.mode;
            let (r, picked) = dropdown_chip(ui, "memory_unit", unit, |ui| {
                let mut picked = None;
                let words = MenuItem::new("Words")
                    .check(mode == ViewMode::Words)
                    .tooltip("Rows of 16 bytes shown as four 32-bit words (little-endian), plus ascii.");
                if menu::item(ui, words).clicked() {
                    picked = Some(ViewMode::Words);
                }
                let bytes = MenuItem::new("Bytes")
                    .check(mode == ViewMode::Bytes)
                    .tooltip("Rows of 16 individual bytes, lowest address first, plus ascii.");
                if menu::item(ui, bytes).clicked() {
                    picked = Some(ViewMode::Bytes);
                }
                if picked.is_some() {
                    ui.close();
                }
                picked
            });
            r.on_hover_text("Show each row of 16 bytes as four words or as sixteen bytes.");
            if let Some(Some(m)) = picked
                && m != self.mode
            {
                self.set_mode(m);
            }

            let label = format_label(ui.ctx(), cx.settings.mem_format);
            let fmt = &mut cx.settings.mem_format;
            let (r, _) = dropdown_chip(ui, "memory_format", label, |ui| format_menu(ui, fmt));
            r.on_hover_text(FORMAT_TIP);

            // ◀ page ▶ cannot be cut: it goes to a row of its own when the
            // dropdowns leave too little room (24 pt text in a narrow dock).
            if self.pager_shown(ui, cx) && ui.available_width() < pager_width(ui, s) + 6.0 * s {
                wrapped = true;
                return;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| self.note(ui, cx, s));
        });
        if wrapped {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), height),
                Layout::right_to_left(Align::Center),
                |ui| {
                    self.note(ui, cx, s);
                },
            );
        }
    }

    /// Whether the Go to row's note is the ◀ page ▶ pager.
    fn pager_shown(&self, ui: &egui::Ui, cx: &PanelCtx) -> bool {
        self.goto_error.is_none()
            && !cx.run_view.live
            && !(double_view(ui.ctx(), cx.settings.mem_format) && self.mode == ViewMode::Words)
    }

    /// The Go to row's right note: the go-to error, "● live snapshot", the
    /// Double note, or the ◀ page ▶ buttons.
    fn note(&mut self, ui: &mut egui::Ui, cx: &PanelCtx, s: f32) {
        let p = theme::palette(ui);
        if let Some(e) = &self.goto_error {
            // Cut with "…" when the dropdowns leave too little room (the
            // whole message is in the tooltip).
            let room = ui.available_width().max(1.0);
            let short = format!("✕ {}", e.short);
            let laid = text::glyph_text(ui, TypeRole::Ui, &short, p.error, TextWrapping::truncate_at_width(room));
            let (rect, resp) = ui.allocate_exact_size(laid.size(), Sense::hover());
            laid.paint(ui.painter(), rect.min, p.error);
            resp.on_hover_text(e.long.clone());
            return;
        }
        if cx.run_view.live {
            text::label_with_glyphs(ui, TypeRole::Ui, "● live snapshot", p.ok).on_hover_text(LIVE_TIP);
            return;
        }
        if double_view(ui.ctx(), cx.settings.mem_format) && self.mode == ViewMode::Words {
            text::label_with_glyphs(ui, TypeRole::Ui, "8 bytes per value · low word first", p.muted);
            return;
        }
        ui.spacing_mut().item_spacing.x = 3.0 * s;
        if page_button(ui, Icon::Play, "Page down: show higher addresses (PageDown key).").clicked() {
            self.page(1);
        }
        text::label_with_glyphs(ui, TypeRole::Ui, "page", p.muted);
        if page_button(ui, Icon::Back, "Page up: show lower addresses (PageUp key).").clicked() {
            self.page(-1);
        }
    }

    // ------------------------------------------------------------ footer

    /// The footer of the state shown (RB §6.5).
    fn footer_text(&self, ui: &egui::Ui, cx: &PanelCtx) -> String {
        if !cx.can_edit_state() {
            return RUNNING_FOOTER.to_string();
        }
        if self.cells.edit.is_some() {
            return EDITING_FOOTER.to_string();
        }
        let shown = |a: u32| cx.nav.memory_view.is_some_and(|(s, e)| s <= a && a < e);
        if let Some(bad) = BadAccess::from_machine(cx.machine).filter(|b| shown(b.addr)) {
            return bad.footer();
        }
        if self.binary_layout(ui.ctx(), cx.settings.mem_format) {
            return binary::BINARY_FOOTER.to_string();
        }
        match self.mode {
            ViewMode::Bytes => BYTES_FOOTER.to_string(),
            ViewMode::Words if double_view(ui.ctx(), cx.settings.mem_format) => {
                match self.hovered_double.and_then(|(addr, bits)| two_small_ints(bits).map(|ints| (addr, ints))) {
                    Some((addr, (lo, hi))) => {
                        format!("{addr:08x} holds two ints ({lo}, {hi}) — read as one double they make a tiny denormal")
                    }
                    None => DOUBLE_FOOTER.to_string(),
                }
            }
            ViewMode::Words => WORDS_FOOTER.to_string(),
        }
    }

    /// One line at the bottom of the tab, Caption `muted`, cut with "…".
    fn footer(&self, ui: &mut egui::Ui, cx: &PanelCtx, height: f32) {
        let p = theme::palette(ui);
        let text = self.footer_text(ui, cx);
        let area = ui.max_rect();
        let rect = Rect::from_min_max(pos2(area.left(), area.bottom() - height), area.max);
        let full = text::glyph_text(ui, TypeRole::Caption, &text, p.muted, TextWrapping::no_max_width());
        let cut = full.size().x > rect.width();
        let laid = if cut {
            text::glyph_text(ui, TypeRole::Caption, &text, p.muted, TextWrapping::truncate_at_width(rect.width()))
        } else {
            full
        };
        laid.paint(ui.painter(), pos2(rect.left(), rect.center().y - laid.size().y / 2.0), p.muted);
        let resp = ui.interact(rect, ui.id().with("memory_footer"), Sense::hover());
        if cut {
            resp.on_hover_text(text);
        }
    }

    // ------------------------------------------------------------ navigation

    /// Show the word view or the byte view.
    pub fn set_mode(&mut self, mode: ViewMode) {
        self.mode = mode;
        self.cells.edit = None;
    }

    /// Address of the first visible row.
    fn top_address(&self) -> u32 {
        if self.binary.shown { self.binary.top_addr } else { row_address(self.window_base, self.grid_top_row) }
    }

    /// Segment of the first visible row (to select the matching jump chip).
    fn current_segment(&self) -> Option<Segment> {
        Some(Segment::of(self.top_address()))
    }

    /// Show `addr` with `context` rows above it, moving the window if needed.
    pub fn jump_to(&mut self, addr: u32, context: usize) {
        self.follow = None;
        let page = self.visible_rows.max(1);
        let fits = row_in_window(self.window_base, addr).filter(|&row| {
            let rows = window_rows(self.window_base);
            let reaches_end = self.window_base as u64 + (rows as u64) * ROW_BYTES as u64 == 1 << 32;
            row >= context && (row + page <= rows || reaches_end)
        });
        let row = match fits {
            Some(row) => row,
            None => {
                self.window_base = window_base_for(addr);
                row_in_window(self.window_base, addr).unwrap_or(0)
            }
        };
        self.scroll_to_row = Some(row.saturating_sub(context));
        self.scroll_to_addr = Some((addr, context));
    }

    /// Move one screen up (`-1`) or down (`1`).
    fn page(&mut self, pages: i64) {
        if self.binary.shown {
            if let Some((addr, context)) = self.binary.page(pages) {
                self.jump_to(addr, context);
            }
            return;
        }
        let rows = self.visible_rows.max(1);
        let top = self.top_address() as i64 + pages * rows as i64 * ROW_BYTES as i64;
        let max_top = !(ROW_BYTES - 1) as i64;
        self.jump_to(top.clamp(0, max_top) as u32, 0);
    }

    fn goto(&mut self, cx: &PanelCtx) {
        let program = cx.machine.program.as_deref();
        match resolve_target(&self.goto_text, program, &cx.machine.cpu) {
            Ok(addr) => {
                self.goto_error = None;
                self.jump_to(addr, TARGET_CONTEXT_ROWS);
                self.cells.selected = Some(addr);
                self.follow = match self.goto_text.trim() {
                    "$sp" => Some(Follow::Sp),
                    "$gp" => Some(Follow::Gp),
                    _ => None,
                };
            }
            Err(e) => self.goto_error = Some(e),
        }
    }

    fn keyboard_paging(&mut self, ui: &mut egui::Ui) {
        // Leave the keys alone while the user types in a text field.
        if !self.hovered || ui.ctx().text_edit_focused() {
            return;
        }
        let (up, down) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::PageUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::PageDown),
            )
        });
        if up {
            self.page(-1);
        }
        if down {
            self.page(1);
        }
    }

    /// A row of the table: read from memory, or, while the program runs
    /// live, from this snapshot's copy.
    fn read_row(&mut self, cx: &PanelCtx, fd: &FrameData, addr: u32) -> RowData {
        let read = || RowData::read(&cx.machine.mem, addr, |a| fd.written(a));
        if !cx.run_view.live {
            return read();
        }
        let rows = self.live_rows.get_or_update(cx.run_view.snapshot_gen, Default::default);
        *rows.borrow_mut().entry(addr).or_insert_with(read)
    }
}

/// The width of ◀ page ▶ (two [`page_button`]s, the label and 3 px gaps).
fn pager_width(ui: &egui::Ui, s: f32) -> f32 {
    let button = text::font(ui, TypeRole::Ui).size * 0.9;
    let label = text::glyph_text(ui, TypeRole::Ui, "page", egui::Color32::PLACEHOLDER, TextWrapping::no_max_width());
    2.0 * button + label.size().x + 2.0 * 3.0 * s
}

/// A ◀ / ▶ paging button: a painted triangle, `ink`, `accent` on hover.
fn page_button(ui: &mut egui::Ui, icon: Icon, tip: &str) -> egui::Response {
    let p = theme::palette(ui);
    let size = text::font(ui, TypeRole::Ui).size * 0.9;
    let (rect, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    if ui.is_rect_visible(rect) {
        let color = if resp.hovered() { p.accent } else { p.ink };
        icons::paint(ui.painter(), rect, icon, color);
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
}

/// Dock hooks (PLAN §3 C18).
impl MemoryPanel {
    /// The tab's badge (title suffix and mark): none.
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// "● live snapshot" in the tab bar while the program runs live (RB §2.3).
    pub fn tab_bar_accessory(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        if cx.run_view.live {
            table::live_badge(ui);
        }
    }
}

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;
