//! Memory hex viewer with segment navigation, formats, ASCII and write highlighting.
//!
//! Three views share one toolbar:
//! * **Words** - rows of 16 bytes shown as four little-endian words in
//!   `settings.mem_format` (or, with the **Double** format, as two 8-byte
//!   doubles, low word first), plus an ASCII column and notes (labels, `$sp`, ...);
//! * **Bytes** - the same rows as 16 individual bytes;
//! * **Stack** - one word per row from `$sp` upward, with `$sp+N` offsets and
//!   the frame pointer marked.
//!
//! Rows are virtualised over a 1 MiB window of the address space; the window
//! moves automatically when jumping or paging, so every address is reachable.
//! All reads use the side-effect-free `Memory::peek_*` accessors.

pub mod binary;
pub mod edit;
pub mod grid;
pub mod model;
pub mod stack;
pub mod table;

use super::registers::edit::{EditEvent, InlineEdit};
use super::registers::values;
use super::{LogKind, PanelCtx};
use crate::format::{self, NumFormat};
use crate::panels::TabBadge;
use crate::theme;
use eframe::egui::{self, RichText};
use mips_core::isa::registers::{GP, SP};
use mips_core::layout::{DATA_BASE, EXTERN_BASE, HEAP_BASE, KDATA_BASE, KTEXT_BASE, MMIO_BASE, Segment, TEXT_BASE};
use model::{ROW_BYTES, resolve_target, row_address, row_in_window, window_base_for, window_rows};

/// Which memory view is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ViewMode {
    /// Four words per 16-byte row.
    #[default]
    Words,
    /// Sixteen bytes per row.
    Bytes,
    /// One word per row from `$sp` upward.
    Stack,
}

/// The value being edited in place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemKey {
    Word(u32),
    Byte(u32),
    /// The 8-byte double at this (8-aligned) address, in the Double format.
    Double(u32),
}

/// Formats offered by the memory format selector (besides **Double**, which
/// is the Float format shown 8 bytes at a time; see [`double_view`]).
pub const MEM_FORMATS: [NumFormat; 6] =
    [NumFormat::Hex, NumFormat::Signed, NumFormat::Unsigned, NumFormat::Binary, NumFormat::Float, NumFormat::Ascii];

/// Label of the Double choice in the format selector.
pub const DOUBLE_LABEL: &str = "Double";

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
        if f == NumFormat::Float
            && ui
                .selectable_label(double, DOUBLE_LABEL)
                .on_hover_text("IEEE-754 double precision: 8 bytes per value, low word first.")
                .clicked()
        {
            set_double_view(&ctx, mem_format, true);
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

/// How long a status message stays visible, in seconds.
const NOTICE_SECS: f64 = 8.0;

/// A short status message under the toolbar.
#[derive(Clone, Debug)]
struct Notice {
    text: String,
    error: bool,
    until: f64,
}

/// The Memory tab.
pub struct MemoryPanel {
    mode: ViewMode,
    /// First address of the scrollable window (multiple of 16).
    window_base: u32,
    /// Row (of the window or of the stack list) to scroll to the top next frame.
    scroll_to_row: Option<usize>,
    /// First visible row of the word/byte grid last time it was shown.
    grid_top_row: usize,
    /// First visible row of the stack list last time it was shown.
    stack_top_row: usize,
    /// Fully visible rows last frame.
    visible_rows: usize,
    /// Highlighted address (go-to / navigation target or last clicked cell).
    selected: Option<u32>,
    goto_text: String,
    goto_error: Option<String>,
    edit: Option<InlineEdit<MemKey>>,
    /// The editor was drawn this frame (it is cancelled when scrolled away).
    edit_drawn: bool,
    notice: Option<Notice>,
    /// Stack view: also list a few free words below `$sp`.
    stack_below: bool,
    /// The pointer was over the table last frame (for PageUp/PageDown keys).
    hovered: bool,
}

impl Default for MemoryPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryPanel {
    /// A panel showing the `.data` segment in the word view.
    pub fn new() -> Self {
        Self {
            mode: ViewMode::Words,
            window_base: window_base_for(DATA_BASE),
            scroll_to_row: Some(0),
            grid_top_row: 0,
            stack_top_row: 0,
            visible_rows: 16,
            selected: None,
            goto_text: String::new(),
            goto_error: None,
            edit: None,
            edit_drawn: false,
            notice: None,
            stack_below: false,
            hovered: false,
        }
    }

    /// Draw the panel.
    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        if let Some(addr) = cx.nav.memory_addr.take() {
            self.jump_to(addr, TARGET_CONTEXT_ROWS);
            self.selected = Some(addr);
        }
        if !cx.can_edit_state() {
            self.edit = None;
        }

        self.toolbar(ui, cx);
        self.notice_line(ui);

        if cx.machine.program.is_none() {
            ui.centered_and_justified(|ui| {
                ui.label(RichText::new("Assemble the program (F3) to load it into memory.").weak());
            });
            return;
        }

        let had_edit = self.edit.as_ref().map(|e| e.key);
        self.edit_drawn = false;
        match self.mode {
            ViewMode::Words | ViewMode::Bytes => grid::show(self, ui, cx),
            ViewMode::Stack => stack::show(self, ui, cx),
        }
        // An editor that scrolled out of view cannot keep focus; drop it.
        if had_edit.is_some() && had_edit == self.edit.as_ref().map(|e| e.key) && !self.edit_drawn {
            self.edit = None;
        }

        self.keyboard_paging(ui);
    }

    // ------------------------------------------------------------ toolbar

    fn toolbar(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        ui.horizontal_wrapped(|ui| {
            let modes = [
                (ViewMode::Words, "Words", "Rows of 16 bytes shown as four 32-bit words (little-endian), plus ASCII."),
                (ViewMode::Bytes, "Bytes", "Rows of 16 individual bytes, lowest address first, plus ASCII."),
                (
                    ViewMode::Stack,
                    "Stack",
                    "One word per row from $sp upward ($sp+0, $sp+4, ...), with $fp and saved return addresses marked.",
                ),
            ];
            for (mode, label, tip) in modes {
                if ui.selectable_label(self.mode == mode, label).on_hover_text(tip).clicked() && self.mode != mode {
                    self.set_mode(mode);
                }
            }
            ui.separator();

            let fmt = &mut cx.settings.mem_format;
            let selected = format_label(ui.ctx(), *fmt);
            let combo = egui::ComboBox::from_id_salt("memory_format")
                .selected_text(selected)
                .width(84.0)
                .show_ui(ui, |ui| format_choices(ui, fmt));
            combo.response.on_hover_text(
                "How values are shown. Hex: raw bits; Decimal: signed (two's complement); Unsigned; \
                 Binary: every bit (easiest to read in the Bytes view); Float: IEEE-754 single precision; \
                 Double: IEEE-754 double precision, two words per value (in the Words view); \
                 ASCII: the bytes as characters. Bytes cannot be floats, so the byte view shows hex for \
                 Float and Double.",
            );
            ui.separator();

            let edit = egui::TextEdit::singleline(&mut self.goto_text)
                .hint_text("address, label or $reg")
                .desired_width(150.0)
                .font(egui::TextStyle::Monospace);
            let resp = ui.add(edit).on_hover_text(
                "Go to an address (0x10010000 or 10010000 - bare digits are hex), a label (msg), \
                 a register ($sp, $t0, pc) or an offset from one (msg+8, $sp-16). Press Enter.",
            );
            if resp.changed() {
                self.goto_error = None;
            }
            let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.small_button("Go").on_hover_text("Jump to the address typed on the left.").clicked() || enter {
                self.goto(cx);
            }
            ui.separator();

            if ui.small_button("⏶").on_hover_text("Page up: show lower addresses (PageUp key).").clicked() {
                self.page(-1);
            }
            if ui.small_button("⏷").on_hover_text("Page down: show higher addresses (PageDown key).").clicked() {
                self.page(1);
            }
        });

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Jump to").weak());
            let cpu = &cx.machine.cpu;
            let heap_ptr = cx.machine.sys.heap_ptr;
            let current = self.current_segment();
            let jumps: [(&str, u32, String, Option<Segment>); 9] = [
                (
                    ".data",
                    DATA_BASE,
                    "Static data declared after .data (starts at 0x10010000).".into(),
                    Some(Segment::Data),
                ),
                (
                    ".extern",
                    EXTERN_BASE,
                    "The .extern area (0x10000000), reached quickly through $gp with 16-bit offsets.".into(),
                    Some(Segment::Extern),
                ),
                ("$gp", cpu.reg(GP), format!("Where $gp points: {}.", format::hex32(cpu.reg(GP))), None),
                (
                    "heap",
                    HEAP_BASE,
                    format!(
                        "Dynamic memory handed out by sbrk (syscall 9), from 0x10040000 upward. \
                         Next free heap address: {}.",
                        format::hex32(heap_ptr)
                    ),
                    Some(Segment::Heap),
                ),
                (
                    "$sp",
                    cpu.reg(SP),
                    format!(
                        "Top of the stack: where $sp points ({}). The stack grows toward lower addresses.",
                        format::hex32(cpu.reg(SP))
                    ),
                    None,
                ),
                (".text", TEXT_BASE, "Your program's machine code (starts at 0x00400000).".into(), Some(Segment::Text)),
                (
                    ".ktext",
                    KTEXT_BASE,
                    "Kernel code (0x80000000); the exception handler lives at 0x80000180.".into(),
                    Some(Segment::KText),
                ),
                (".kdata", KDATA_BASE, "Kernel data (0x90000000).".into(), Some(Segment::KData)),
                (
                    "MMIO",
                    MMIO_BASE,
                    "Memory-mapped I/O (0xffff0000): keyboard receiver control/data at 0xffff0000/4, \
                     display transmitter control/data at 0xffff0008/c."
                        .into(),
                    Some(Segment::Mmio),
                ),
            ];
            for (label, addr, tip, seg) in jumps {
                let selected = seg.is_some() && seg == current && self.mode != ViewMode::Stack;
                if ui.selectable_label(selected, label).on_hover_text(tip).clicked() {
                    if label == "$sp" && self.mode == ViewMode::Stack {
                        self.scroll_to_row = Some(0);
                    } else {
                        self.jump_to(addr, 0);
                        self.selected = (seg.is_none()).then_some(addr);
                    }
                }
            }
        });
    }

    fn notice_line(&mut self, ui: &mut egui::Ui) {
        let pal = theme::palette(ui);
        if let Some(err) = &self.goto_error {
            ui.label(RichText::new(err).color(pal.error));
            return;
        }
        let now = ui.input(|i| i.time);
        if let Some(n) = &self.notice {
            if now < n.until {
                let color = if n.error { pal.error } else { pal.success };
                ui.label(RichText::new(&n.text).color(color).small());
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64((n.until - now).max(0.05)));
            } else {
                self.notice = None;
            }
        }
    }

    fn set_notice(&mut self, ui: &egui::Ui, text: impl Into<String>, error: bool) {
        let until = ui.input(|i| i.time) + NOTICE_SECS;
        self.notice = Some(Notice { text: text.into(), error, until });
    }

    // ------------------------------------------------------------ navigation

    fn set_mode(&mut self, mode: ViewMode) {
        self.mode = mode;
        self.edit = None;
        // The grid and the stack list keep their own scroll positions; the
        // stack view always opens with $sp at the top.
        self.scroll_to_row = (mode == ViewMode::Stack).then_some(0);
    }

    /// Address of the first visible row in the word/byte views.
    fn top_address(&self) -> u32 {
        row_address(self.window_base, self.grid_top_row)
    }

    /// Segment of the first visible row (to highlight the matching jump button).
    fn current_segment(&self) -> Option<Segment> {
        Some(Segment::of(self.top_address()))
    }

    /// Show `addr` in the word/byte view with `context` rows above it,
    /// moving the window if needed. Leaves the stack view.
    pub fn jump_to(&mut self, addr: u32, context: usize) {
        if self.mode == ViewMode::Stack {
            self.mode = ViewMode::Words;
        }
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
    }

    /// Move one screen up (`-1`) or down (`1`).
    fn page(&mut self, pages: i64) {
        let rows = self.visible_rows.max(1);
        if self.mode == ViewMode::Stack {
            let target = self.stack_top_row as i64 + pages * rows as i64;
            self.scroll_to_row = Some(target.max(0) as usize);
            return;
        }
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
                self.selected = Some(addr);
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

    // ------------------------------------------------------------ editing

    /// Open the in-place editor for a word or byte.
    pub fn begin_edit(&mut self, ui: &egui::Ui, cx: &PanelCtx, key: MemKey) {
        if !cx.can_edit_state() {
            self.set_notice(ui, "Pause the program to edit memory.", true);
            return;
        }
        let fmt = cx.settings.mem_format;
        let mem = &cx.machine.mem;
        let text = match key {
            MemKey::Word(a) => values::edit_text(mem.peek_u32(a), fmt),
            MemKey::Byte(a) => values::byte_edit_text(mem.peek_u8(a), fmt),
            MemKey::Double(a) => values::double_edit_text(model::peek_u64(mem, a)),
        };
        self.edit = Some(InlineEdit::new(key, text));
    }

    /// React to the editor's event for this frame.
    pub fn handle_edit_event(&mut self, ui: &egui::Ui, cx: &mut PanelCtx, event: EditEvent) {
        match event {
            EditEvent::Pending => {}
            EditEvent::Cancel => self.edit = None,
            EditEvent::Commit { by_enter } => self.commit_edit(ui, cx, by_enter),
        }
    }

    /// Added to the log line when an edit lands on an assembled instruction.
    /// The Text Segment reads the live word, so its Code and Basic columns
    /// show the new instruction (highlighted as changed); only its Source
    /// column keeps the statement that was assembled there.
    const INSTRUCTION_EDIT_NOTE: &str = " The CPU will execute the new word; the Text Segment shows its machine code \
                                         and disassembly highlighted as changed (the Source column still shows the \
                                         original line).";

    fn commit_edit(&mut self, ui: &egui::Ui, cx: &mut PanelCtx, by_enter: bool) {
        let Some(edit) = self.edit.as_mut() else { return };
        let fmt = cx.settings.mem_format;
        let (addr, result) = match edit.key {
            MemKey::Word(a) => (
                a,
                values::parse_input(&edit.text, fmt).map(|v| {
                    cx.machine.mem.poke_u32(a, v);
                    format!("Memory word at {} set to {} ({}).", format::hex32(a), format::hex32(v), v as i32)
                }),
            ),
            MemKey::Byte(a) => (
                a,
                values::parse_byte_input(&edit.text, fmt).map(|b| {
                    cx.machine.mem.poke_u8(a, b);
                    format!("Memory byte at {} set to 0x{b:02x} ({b}).", format::hex32(a))
                }),
            ),
            MemKey::Double(a) => (
                a,
                values::parse_f64_input(&edit.text).map(|bits| {
                    cx.machine.mem.poke_u32(a, bits as u32);
                    cx.machine.mem.poke_u32(a.wrapping_add(4), (bits >> 32) as u32);
                    format!(
                        "Memory doubleword at {} set to {} (0x{bits:016x}; low word {}, high word {}).",
                        format::hex32(a),
                        format::double_text(f64::from_bits(bits)),
                        format::hex32(bits as u32),
                        format::hex32((bits >> 32) as u32)
                    )
                }),
            ),
        };
        match result {
            Ok(mut msg) => {
                let assembled = cx.machine.program.as_ref().is_some_and(|p| p.text_at(addr & !3).is_some());
                if assembled {
                    msg.push_str(Self::INSTRUCTION_EDIT_NOTE);
                }
                cx.log.push(LogKind::Info, msg.clone());
                self.set_notice(ui, msg, false);
                self.edit = None;
            }
            Err(e) if by_enter => edit.refocus(e),
            Err(e) => {
                self.set_notice(ui, format!("Edit cancelled: {e}"), true);
                self.edit = None;
            }
        }
    }
}

/// Dock hooks (PLAN §3 C18): defaults until the owning package fills them.
impl MemoryPanel {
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
    use super::*;
    use mips_core::layout::SP_INIT;
    use model::LEAD_BYTES;

    fn panel_with_page(rows: usize) -> MemoryPanel {
        let mut p = MemoryPanel::new();
        p.visible_rows = rows;
        p
    }

    /// Pretend the view was drawn with `scroll_to_row` applied.
    fn settle(p: &mut MemoryPanel) {
        if let Some(r) = p.scroll_to_row.take() {
            match p.mode {
                ViewMode::Stack => p.stack_top_row = r,
                _ => p.grid_top_row = r,
            }
        }
    }

    #[test]
    fn starts_at_data_segment() {
        let mut p = MemoryPanel::new();
        settle(&mut p);
        assert_eq!(p.mode, ViewMode::Words);
        assert_eq!(p.top_address(), DATA_BASE);
        assert_eq!(p.current_segment(), Some(Segment::Data));
    }

    #[test]
    fn jumps_within_and_across_windows() {
        let mut p = panel_with_page(10);
        settle(&mut p);
        p.jump_to(DATA_BASE + 0x100, 0);
        settle(&mut p);
        assert_eq!(p.window_base, DATA_BASE, "same window reused");
        assert_eq!(p.top_address(), DATA_BASE + 0x100);

        p.jump_to(SP_INIT, TARGET_CONTEXT_ROWS);
        settle(&mut p);
        assert_eq!(p.window_base, window_base_for(SP_INIT));
        assert_eq!(p.top_address(), (SP_INIT & !15) - TARGET_CONTEXT_ROWS as u32 * ROW_BYTES);

        p.jump_to(MMIO_BASE, 0);
        settle(&mut p);
        assert_eq!(p.top_address(), MMIO_BASE);
        assert_eq!(p.current_segment(), Some(Segment::Mmio));
    }

    #[test]
    fn jumping_leaves_the_stack_view() {
        let mut p = panel_with_page(10);
        p.set_mode(ViewMode::Stack);
        assert_eq!(p.scroll_to_row, Some(0));
        settle(&mut p);
        p.jump_to(TEXT_BASE, 0);
        assert_eq!(p.mode, ViewMode::Words);
        settle(&mut p);
        assert_eq!(p.top_address(), TEXT_BASE);
    }

    #[test]
    fn paging_moves_one_screen_and_crosses_window_edges() {
        let mut p = panel_with_page(10);
        settle(&mut p);
        p.page(1);
        settle(&mut p);
        assert_eq!(p.top_address(), DATA_BASE + 160);
        p.page(-1);
        settle(&mut p);
        assert_eq!(p.top_address(), DATA_BASE);
        // Above the start of .data the window moves into .extern.
        p.page(-1);
        settle(&mut p);
        assert_eq!(p.top_address(), DATA_BASE - 160);
        assert_eq!(p.window_base, EXTERN_BASE);
        // Going past the end of a window re-bases it.
        p.jump_to(DATA_BASE, 0);
        settle(&mut p);
        let end = DATA_BASE + model::WINDOW_BYTES as u32;
        p.jump_to(end - 16, 0);
        settle(&mut p);
        assert_eq!(p.top_address(), end - 16);
        assert!(p.window_base > DATA_BASE);
        assert!(p.window_base >= (end - 16) - LEAD_BYTES);
    }

    #[test]
    fn paging_is_clamped_at_the_ends_of_memory() {
        let mut p = panel_with_page(10);
        p.jump_to(0, 0);
        settle(&mut p);
        p.page(-1);
        settle(&mut p);
        assert_eq!(p.top_address(), 0);
        p.jump_to(0xffff_fff0, 0);
        settle(&mut p);
        assert_eq!(p.top_address(), 0xffff_fff0);
        p.page(1);
        settle(&mut p);
        assert_eq!(p.top_address(), 0xffff_fff0);
    }

    use crate::panels::registers::test_support::{Harness, press, type_text};

    #[test]
    fn every_mode_and_format_draws_and_hovers_without_panicking() {
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        for mode in [ViewMode::Words, ViewMode::Bytes, ViewMode::Stack] {
            panel.set_mode(mode);
            for fmt in NumFormat::ALL {
                h.settings.mem_format = fmt;
                h.frame(vec![], |ui, cx| panel.ui(ui, cx));
            }
            h.settings.mem_format = NumFormat::Hex;
            h.hover_sweep(|ui, cx| panel.ui(ui, cx));
        }
        panel.stack_below = true;
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        // Every segment, the very top of memory and the PC in .text.
        for addr in [TEXT_BASE, EXTERN_BASE, HEAP_BASE, KTEXT_BASE, KDATA_BASE, MMIO_BASE, 0, 0xffff_fffc] {
            panel.jump_to(addr, TARGET_CONTEXT_ROWS);
            h.frame(vec![], |ui, cx| panel.ui(ui, cx));
            h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        }
        h.frame(vec![press(egui::Key::PageDown)], |ui, cx| panel.ui(ui, cx));
        h.machine.program = None;
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    }

    /// Open the editor on `key`, type `text`, press Enter.
    fn edit(h: &mut Harness, panel: &mut MemoryPanel, key: MemKey, text: &str) {
        panel.edit = Some(InlineEdit::new(key, "0".to_string()));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![type_text(text), press(egui::Key::Enter)], |ui, cx| panel.ui(ui, cx));
    }

    #[test]
    fn editing_words_and_bytes_writes_memory() {
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));

        edit(&mut h, &mut panel, MemKey::Word(DATA_BASE + 4), "0x12345678");
        assert!(panel.edit.is_none(), "editor closes after a valid Enter");
        assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 4), 0x1234_5678);
        assert!(h.log.entries.last().unwrap().text.contains("0x10010004"));

        h.settings.mem_format = NumFormat::Ascii;
        edit(&mut h, &mut panel, MemKey::Word(DATA_BASE + 12), "'abcd'");
        assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 12), 0x6463_6261);

        panel.set_mode(ViewMode::Bytes);
        h.settings.mem_format = NumFormat::Signed;
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        edit(&mut h, &mut panel, MemKey::Byte(DATA_BASE + 1), "-2");
        assert_eq!(h.machine.mem.peek_u8(DATA_BASE + 1), 0xfe);

        // Invalid input keeps the editor open; Escape cancels.
        edit(&mut h, &mut panel, MemKey::Byte(DATA_BASE + 2), "300");
        assert!(panel.edit.as_ref().and_then(|e| e.error.as_deref()).unwrap().contains("byte"));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![press(egui::Key::Escape)], |ui, cx| panel.ui(ui, cx));
        assert!(panel.edit.is_none());
        assert_eq!(h.machine.mem.peek_u8(DATA_BASE + 2), b'l');
    }

    #[test]
    fn editing_an_instruction_says_what_the_text_segment_shows() {
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        panel.jump_to(TEXT_BASE, 0);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        edit(&mut h, &mut panel, MemKey::Word(TEXT_BASE), "0x20080063"); // addi $t0, $zero, 99
        let msg = h.log.entries.last().unwrap().text.clone();
        assert!(msg.ends_with(MemoryPanel::INSTRUCTION_EDIT_NOTE), "{msg}");
        assert!(!msg.contains("still lists the assembled instruction"), "{msg}");
        // That is what the Text Segment shows: the new word and its disassembly,
        // next to the statement that was assembled there.
        use crate::panels::text_segment::{TextSegmentPanel, test_support::Harness as PaintHarness};
        let fresh = mips_core::Machine::new(mips_core::MachineConfig::default());
        let mut machine = std::mem::replace(&mut h.machine, fresh);
        machine.status = mips_core::Status::Ready;
        let mut text = PaintHarness::new(machine);
        let mut segment = TextSegmentPanel::new();
        let shown = text.frames(3, |ui, cx| segment.ui(ui, cx));
        assert!(shown.contains("0x20080063"), "{shown}");
        assert!(shown.contains("addi $t0, $zero, 99"), "{shown}");
        assert!(shown.contains("statement 0"), "{shown}");
        // Data words get no such note.
        h.machine = text.t.machine;
        panel.jump_to(DATA_BASE, 0);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        edit(&mut h, &mut panel, MemKey::Word(DATA_BASE), "1");
        let msg = &h.log.entries.last().unwrap().text;
        assert!(msg.contains("0x10010000") && !msg.contains("Text Segment"), "{msg}");
    }

    #[test]
    fn the_format_list_matches_what_the_grid_can_show() {
        // Every register/settings format is offered here too (Binary included), plus Double.
        for f in NumFormat::ALL {
            assert!(MEM_FORMATS.contains(&f), "{f:?} missing from the Memory panel's format list");
        }
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        panel.set_mode(ViewMode::Bytes);
        h.settings.mem_format = NumFormat::Binary;
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert!(h.painted("01001000"), "'H' as bits: {:?}", h.texts);
    }

    #[test]
    fn the_rows_shown_are_published_for_the_memory_range_export() {
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        assert_eq!(h.nav.memory_view, None);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        let (start, end) = h.nav.memory_view.expect("written every frame");
        assert_eq!(start, DATA_BASE);
        assert_eq!(end - start, panel.visible_rows as u32 * ROW_BYTES, "whole rows");
        assert!(panel.visible_rows > 1);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.nav.memory_view, Some((start, end)), "not consumed");
        // The stack view publishes the words it lists, from $sp up.
        panel.set_mode(ViewMode::Stack);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        let (start, end) = h.nav.memory_view.unwrap();
        let sp = h.machine.cpu.reg(SP);
        assert!(start <= sp && sp < end, "{start:#x}..{end:#x} shows $sp = {sp:#x}");
        assert_eq!(view_range(0xffff_fff0, 64), (0xffff_fff0, u32::MAX), "clamped at the top");
    }

    #[test]
    fn the_settings_window_offers_the_same_formats() {
        // The selector's choices are shared (`format_choices`): every format
        // and Double, whose label shows when it is on.
        let mut h = Harness::new();
        h.frame(vec![], |ui, cx| format_choices(ui, &mut cx.settings.mem_format));
        for f in MEM_FORMATS {
            assert!(h.texts.iter().any(|t| t == f.label()), "{f:?}: {:?}", h.texts);
        }
        assert!(h.texts.iter().any(|t| t == DOUBLE_LABEL), "{:?}", h.texts);
        set_double_view(&h.ctx, &mut h.t.settings.mem_format, true);
        assert_eq!(format_label(&h.ctx, h.settings.mem_format), DOUBLE_LABEL);
        h.settings.mem_format = NumFormat::Binary;
        assert_eq!(format_label(&h.ctx, h.settings.mem_format), "Binary");
    }

    #[test]
    fn double_format_shows_and_edits_doubles() {
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        // `tenth: .double 0.1` at .data+16 (low word first).
        h.machine.mem.poke_u32(DATA_BASE + 16, 0x9999_999a);
        h.machine.mem.poke_u32(DATA_BASE + 20, 0x3fb9_9999);
        assert!(!double_view(&h.ctx, h.settings.mem_format));
        set_double_view(&h.ctx, &mut h.t.settings.mem_format, true);
        assert_eq!(h.settings.mem_format, NumFormat::Float, "Double is the Float format, 8 bytes wide");
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert!(h.painted("Double"), "the selector names it");
        assert!(h.painted("0.1"), "{:?}", h.texts);
        assert!(h.painted("+8"), "two doubles per row: {:?}", h.texts);
        h.hover_sweep(|ui, cx| panel.ui(ui, cx));

        edit(&mut h, &mut panel, MemKey::Double(DATA_BASE + 24), "-2.5");
        assert_eq!(model::peek_u64(&h.machine.mem, DATA_BASE + 24), (-2.5f64).to_bits());
        assert!(h.log.entries.last().unwrap().text.contains("doubleword at 0x10010018 set to -2.5"));
        edit(&mut h, &mut panel, MemKey::Double(DATA_BASE + 24), "0x3ff0000000000000");
        assert_eq!(model::peek_u64(&h.machine.mem, DATA_BASE + 24), 1.0f64.to_bits());
        // The editor starts with the current value, which round-trips.
        h.frame(vec![], |ui, cx| panel.begin_edit(ui, cx, MemKey::Double(DATA_BASE + 16)));
        assert_eq!(panel.edit.as_ref().map(|e| e.text.as_str()), Some("0.1"));
        panel.edit = None;

        // Choosing another format (here or in the Settings window) leaves Double.
        h.settings.mem_format = NumFormat::Hex;
        assert!(!double_view(&h.ctx, h.settings.mem_format));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert!(h.painted("9999999a"), "{:?}", h.texts);
        // ...and picking Float again does not bring Double back by itself.
        set_double_view(&h.ctx, &mut h.t.settings.mem_format, false);
        h.settings.mem_format = NumFormat::Float;
        assert!(!double_view(&h.ctx, h.settings.mem_format));
    }

    #[test]
    fn word_tooltips_offer_the_double_reading() {
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        h.machine.mem.poke_u32(DATA_BASE + 16, 0x9999_999a);
        h.machine.mem.poke_u32(DATA_BASE + 20, 0x3fb9_9999);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        // The high word of `.double 0.1` reads as 0.1 together with the word before it.
        h.frame(vec![], |ui, cx| {
            let fd = grid::FrameData::new(ui, cx);
            let pair = model::double_around(&cx.machine.mem, DATA_BASE + 20);
            grid::word_tooltip(ui, &fd, DATA_BASE + 20, 0x3fb9_9999, false, &[], pair);
        });
        assert!(h.painted("Double (with previous word)"), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "0.1"), "{:?}", h.texts);
        h.frame(vec![], |ui, cx| {
            let fd = grid::FrameData::new(ui, cx);
            let pair = model::double_around(&cx.machine.mem, DATA_BASE + 16);
            grid::word_tooltip(ui, &fd, DATA_BASE + 16, 0x9999_999a, false, &[], pair);
        });
        assert!(h.painted("Double (with next word)"), "{:?}", h.texts);
    }

    #[test]
    fn stack_view_edits_words() {
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        panel.set_mode(ViewMode::Stack);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        let sp = h.machine.cpu.reg(SP);
        edit(&mut h, &mut panel, MemKey::Word(sp), "77");
        assert_eq!(h.machine.mem.peek_u32(sp), 77);
    }

    #[test]
    fn editor_scrolled_out_of_view_is_dropped() {
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        panel.edit = Some(InlineEdit::new(MemKey::Word(DATA_BASE), "1".to_string()));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert!(panel.edit.is_some());
        panel.jump_to(KDATA_BASE, 0);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert!(panel.edit.is_none());
        assert_eq!(h.machine.mem.peek_u8(DATA_BASE), b'H', "nothing was written");
    }

    #[test]
    fn navigation_requests_and_goto_box() {
        let mut h = Harness::new();
        let mut panel = MemoryPanel::new();
        h.nav.memory_addr = Some(SP_INIT - 8);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.nav.memory_addr, None, "request consumed");
        assert_eq!(panel.selected, Some(SP_INIT - 8));
        assert!(row_in_window(panel.window_base, SP_INIT - 8).is_some());

        panel.goto_text = "arr+4".to_string();
        h.frame(vec![], |ui, cx| {
            panel.goto(cx);
            panel.ui(ui, cx);
        });
        assert_eq!(panel.selected, Some(DATA_BASE + 12));
        assert_eq!(panel.goto_error, None);

        panel.goto_text = "nolabel".to_string();
        h.frame(vec![], |ui, cx| {
            panel.goto(cx);
            panel.ui(ui, cx);
        });
        assert!(panel.goto_error.as_deref().unwrap().contains("no label"));
    }

    #[test]
    fn stack_paging_scrolls_the_list() {
        let mut p = panel_with_page(10);
        p.set_mode(ViewMode::Stack);
        settle(&mut p);
        p.page(1);
        settle(&mut p);
        assert_eq!(p.stack_top_row, 10);
        p.page(-1);
        p.page(-1);
        settle(&mut p);
        assert_eq!(p.stack_top_row, 0);
    }
}
