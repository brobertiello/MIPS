//! File › Export › Memory range…: a small window to choose what part of
//! memory to save. Start and end may be addresses (`0x10010000`, or bare hex
//! digits as in the Memory panel), labels (`array`), registers (`$sp`, `$gp`,
//! `$pc`) or any of those plus or minus an offset (`array+40`, `$sp-16`);
//! the end may also be a length (`+256`).

use crate::export::{self, RangeFormat};
use crate::format::{parse_address, parse_value};
use crate::theme::palette;
use eframe::egui::{self, Id, RichText};
use mips_core::CpuState;
use mips_core::isa::registers;
use mips_core::layout::{DATA_BASE, HEAP_BASE, SP_INIT};
use mips_core::program::Program;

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

/// Resolve an address expression: `base`, `base+offset` or `base-offset`
/// (offsets are decimal unless written `0x…`).
pub fn resolve(text: &str, program: Option<&Program>, cpu: &CpuState) -> Result<u32, String> {
    let t = text.trim();
    // The operator: the last + or - that is not the first character.
    let split = t.char_indices().skip(1).filter(|(_, c)| matches!(c, '+' | '-')).last();
    match split {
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

/// The Memory range window.
#[derive(Debug)]
pub struct RangeDialog {
    pub open: bool,
    pub start: String,
    pub end: String,
    pub format: RangeFormat,
}

impl Default for RangeDialog {
    fn default() -> Self {
        Self { open: false, start: String::new(), end: String::new(), format: RangeFormat::HexDump }
    }
}

impl RangeDialog {
    /// Open the window, filled in with the rows the Memory panel shows
    /// (`view`), or else the program's first data area; returns where the
    /// range came from.
    pub fn open_with(&mut self, view: Option<(u32, u32)>, program: Option<&Program>) -> PrefillSource {
        self.open = true;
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

    /// Draw the window while open; returns the request when the user presses Export.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut crate::dialogs::WindowCtx) -> Option<RangeRequest> {
        let program = wcx.machine.program.clone();
        self.draw(ctx, program.as_deref(), &wcx.machine.cpu, wcx.machine.sys.heap_ptr)
    }

    /// Draw the window; returns the request when the user presses Export.
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        program: Option<&Program>,
        cpu: &CpuState,
        heap_end: u32,
    ) -> Option<RangeRequest> {
        if !self.open {
            return None;
        }
        let mut request = None;
        let mut open = self.open;
        let mut close = false;
        egui::Window::new("Export memory range")
            .id(Id::new("mips-export-range"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(440.0)
            .show(ctx, |ui| {
                let p = palette(ui);
                ui.label(
                    "Save part of memory as it is now. Use addresses (bare digits are hexadecimal), labels or \
                     registers, optionally plus or minus an offset: 0x10010000, array+40, $sp-16. The end is \
                     exclusive, or a length such as +256.",
                );
                ui.add_space(4.0);
                egui::Grid::new("mips-export-range-grid").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    ui.label("Start");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.start)
                            .desired_width(220.0)
                            .font(egui::TextStyle::Monospace),
                    );
                    ui.end_row();
                    ui.label("End");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.end).desired_width(220.0).font(egui::TextStyle::Monospace),
                    );
                    ui.end_row();
                    ui.label("Format");
                    egui::ComboBox::from_id_salt("mips-export-range-format")
                        .selected_text(self.format.label())
                        .show_ui(ui, |ui| {
                            for f in RangeFormat::ALL {
                                ui.selectable_value(&mut self.format, f, f.label());
                            }
                        });
                    ui.end_row();
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Quick picks:").weak());
                    if ui.small_button(".data").on_hover_text("The start of the data segment.").clicked() {
                        self.start = format!("0x{DATA_BASE:08x}");
                        self.end = "+256".to_string();
                    }
                    let heap = ui.small_button("heap").on_hover_text("Everything sbrk has allocated so far.");
                    if heap.clicked() {
                        self.start = format!("0x{HEAP_BASE:08x}");
                        self.end = if heap_end > HEAP_BASE { format!("0x{heap_end:08x}") } else { "+256".into() };
                    }
                    if ui.small_button("stack").on_hover_text("From $sp to the top of the stack.").clicked() {
                        self.start = "$sp".to_string();
                        self.end = format!("0x{:08x}", SP_INIT + 4);
                    }
                });
                ui.add_space(4.0);
                let resolved = resolve_range(&self.start, &self.end, program, cpu);
                match &resolved {
                    Ok((s, e)) => ui.label(
                        RichText::new(format!("0x{s:08x} - 0x{:08x} ({} bytes)", e - 1, e - s))
                            .monospace()
                            .color(p.info),
                    ),
                    Err(msg) => ui.label(RichText::new(msg).color(p.error)),
                };
                ui.separator();
                ui.horizontal(|ui| {
                    if ui.add_enabled(resolved.is_ok(), egui::Button::new("Export…")).clicked()
                        && let Ok((start, end)) = resolved
                    {
                        request = Some(RangeRequest { start, end, format: self.format });
                        close = true;
                    }
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
        self.open = open && !close;
        request
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::layout::TEXT_BASE;

    fn program() -> Program {
        mips_core::assemble(
            ".data\narray: .word 1, 2, 3\nbuf: .space 64\n.text\nmain: nop\n",
            &mips_core::AsmOptions::default(),
        )
        .unwrap()
    }

    #[test]
    fn addresses_labels_registers_and_offsets() {
        let p = program();
        let cpu = CpuState::reset(TEXT_BASE);
        let r = |t: &str| resolve(t, Some(&p), &cpu);
        assert_eq!(r("0x10010000"), Ok(DATA_BASE));
        assert_eq!(r("10010004"), Ok(DATA_BASE + 4), "bare digits are hex, as in the Memory panel");
        assert_eq!(r("array"), Ok(DATA_BASE));
        assert_eq!(r("buf"), Ok(DATA_BASE + 12));
        assert_eq!(r("array+8"), Ok(DATA_BASE + 8));
        assert_eq!(r(" buf - 0x4 "), Ok(DATA_BASE + 8));
        assert_eq!(r("$sp"), Ok(SP_INIT));
        assert_eq!(r("$29-16"), Ok(SP_INIT - 16));
        assert_eq!(r("$pc"), Ok(TEXT_BASE));
        assert!(r("nowhere").unwrap_err().contains("not a label, register or address"));
        assert!(r("$t99").unwrap_err().contains("not a register"));
        assert!(r("array+x").unwrap_err().contains("not a number"));
        assert!(r("").unwrap_err().contains("Enter"));
    }

    #[test]
    fn ranges_take_an_end_or_a_length() {
        let p = program();
        let cpu = CpuState::reset(TEXT_BASE);
        assert_eq!(resolve_range("array", "+12", Some(&p), &cpu), Ok((DATA_BASE, DATA_BASE + 12)));
        assert_eq!(resolve_range("array", "buf+64", Some(&p), &cpu), Ok((DATA_BASE, DATA_BASE + 76)));
        assert!(resolve_range("buf", "array", Some(&p), &cpu).unwrap_err().contains("must be after"));
        assert!(resolve_range("x", "+1", None, &cpu).unwrap_err().starts_with("Start:"));
        assert!(resolve_range("0", "+y", None, &cpu).unwrap_err().starts_with("End:"));
    }

    #[test]
    fn opening_prefills_from_the_memory_view_or_the_data() {
        let p = program();
        let mut d = RangeDialog::default();
        d.open_with(None, Some(&p));
        assert!(d.open);
        let (s, e) = p.data_ranges()[0];
        assert_eq!(s, DATA_BASE);
        assert_eq!((d.start.as_str(), d.end.clone()), ("array", format!("+{}", (e - s).clamp(16, 4096))));
        d.open_with(Some((0x1004_0000, 0x1004_0100)), Some(&p));
        assert_eq!((d.start.as_str(), d.end.as_str()), ("0x10040000", "0x10040100"));
        let mut fresh = RangeDialog::default();
        fresh.open_with(None, None);
        assert_eq!(fresh.end, "+256");
    }

    #[test]
    fn the_window_renders() {
        let p = program();
        let cpu = CpuState::reset(TEXT_BASE);
        let ctx = egui::Context::default();
        let mut d = RangeDialog::default();
        d.open_with(None, Some(&p));
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {
            assert_eq!(d.draw(&ctx, Some(&p), &cpu, HEAP_BASE), None);
        });
        out.textures_delta.clear();
        assert!(d.open);
    }
}
