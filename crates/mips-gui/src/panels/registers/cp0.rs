//! The CP0 registers tab.
//!
//! Today's CP0 view, moved here unchanged (B-CP0 restyles it into the cards
//! of RB §5): BadVAddr, Status, Cause and EPC in a grid with a second-format
//! column, the Status and Cause bit fields as clickable chips, and whether
//! the program has an exception handler. Values edit in the shared popover
//! and bits toggle through `Machine::edit_registers`, so Back undoes both.

use super::model::{self, BitField};
use super::popover;
use super::{Editing, RegKey, RegTab, View, int_tooltip, value_menu};
use crate::format::{self, NumFormat};
use crate::panels::{Action, PanelCtx, RefTarget, TabBadge};
use crate::wb::menu;
use eframe::egui::{self, Rect, RichText, Sense, Ui};
use mips_core::RegTarget;
use mips_core::isa::registers::{CP0_BADVADDR, CP0_CAUSE, CP0_EPC, CP0_STATUS, CP0_VISIBLE, cp0_name};

/// The CP0 tab's badge (● error / ● handler / ◐ masked interrupt).
pub fn badge(cx: &PanelCtx) -> Option<TabBadge> {
    // stub → B-CP0
    let _ = cx;
    None
}

/// The format of the optional second value column: decimal next to hex or
/// binary, hex next to everything else.
pub fn secondary_format(primary: NumFormat) -> NumFormat {
    match primary {
        NumFormat::Hex | NumFormat::Binary => NumFormat::Signed,
        _ => NumFormat::Hex,
    }
}

/// Why the Cause.IP chips cannot be clicked.
pub const MIRRORED_IP_HINT: &str = "Read-only: the pending-interrupt bits mirror the interrupt lines. The simulator \
                                    sets them again before every instruction from the keyboard and display devices \
                                    and from what the program wrote with mtc0 (IP1 and IP0 only), so a click here \
                                    would be undone at once.";

/// Cause.IP7..IP0 are recomputed from the interrupt lines before every
/// instruction (`Machine::mirror_interrupt_lines`), so toggling them would
/// have no effect.
pub fn is_mirrored_bit(reg: usize, f: &BitField) -> bool {
    reg == CP0_CAUSE && f.is_flag() && (8..=15).contains(&f.lo)
}

/// The CP0 tab's view.
#[derive(Clone, Debug)]
pub struct Cp0Panel {
    /// Show a second value column in a complementary format.
    pub show_secondary: bool,
}

impl Default for Cp0Panel {
    fn default() -> Self {
        Self::new()
    }
}

impl Cp0Panel {
    pub fn new() -> Self {
        Self { show_secondary: true }
    }

    /// Toolbar, register grid, bit chips and the handler sentence.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing, bounds: Rect) {
        self.toolbar(ui, cx);
        editing.notice_ui(ui);
        if cx.machine.program.is_none() {
            ui.label(
                RichText::new("No program loaded - these are the reset values. Assemble (F3) to start.")
                    .small()
                    .color(view.pal.muted),
            );
        }
        egui::ScrollArea::both().id_salt("mips-cp0-scroll").auto_shrink([false, false]).show(ui, |ui| {
            self.body(ui, cx, view, editing);
        });
        editing.popover_ui(ui, cx, RegTab::Cp0, bounds);
    }

    fn toolbar(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        ui.horizontal_wrapped(|ui| {
            let fmt = &mut cx.settings.reg_format;
            let combo = egui::ComboBox::from_id_salt("register_format").selected_text(fmt.label()).width(84.0).show_ui(
                ui,
                |ui| {
                    for f in NumFormat::ALL {
                        ui.selectable_value(fmt, f, f.label());
                    }
                },
            );
            combo.response.on_hover_text(super::gpr::FORMAT_TIP);
            let second = secondary_format(cx.settings.reg_format);
            ui.checkbox(&mut self.show_secondary, second.label()).on_hover_text(format!(
                "Show a second column with every value in {} as well.",
                second.label().to_lowercase()
            ));
            ui.separator();
            ui.checkbox(&mut cx.settings.highlight_changes, "Highlight changes")
                .on_hover_text("Mark values that changed during the last step or run.");
        });
    }

    fn body(&mut self, ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing) {
        let cols = if self.show_secondary { 4 } else { 3 };
        let fmt2 = secondary_format(view.fmt);
        egui::Grid::new("cp0_grid").num_columns(cols).striped(true).spacing([14.0, 3.0]).show(ui, |ui| {
            header(ui, "Name", "Coprocessor 0 register. Hover for what it holds.");
            header(ui, "No.", "Register number used with mfc0 / mtc0, e.g. mfc0 $k0, $13 reads Cause.");
            header(ui, &format!("Value ({})", view.fmt.label()), "Double-click a value to change it while paused.");
            if self.show_secondary {
                header(ui, fmt2.label(), "The same value in a second format.");
            }
            ui.end_row();
            for n in CP0_VISIBLE {
                self.row(ui, cx, view, editing, n);
                ui.end_row();
            }
        });

        let status = view.cpu.cp0[CP0_STATUS];
        let cause = view.cpu.cp0[CP0_CAUSE];
        ui.add_space(8.0);
        ui.group(|ui| {
            ui.label(RichText::new("Status ($12)").strong());
            let fields = model::decode_status(status);
            let prev = model::decode_status(view.prev.cp0[CP0_STATUS]);
            bit_chips(ui, cx, view, CP0_STATUS, &fields, &prev);
            for f in fields.iter().filter(|f| !f.name.starts_with("IM")) {
                meaning_line(ui, view, f);
            }
            ui.label(format!("Unmasked interrupt lines (IM = 1): {}.", model::line_list(status)));
        });
        ui.add_space(4.0);
        ui.group(|ui| {
            ui.label(RichText::new("Cause ($13)").strong());
            let fields = model::decode_cause(cause);
            let prev = model::decode_cause(view.prev.cp0[CP0_CAUSE]);
            bit_chips(ui, cx, view, CP0_CAUSE, &fields, &prev);
            for f in fields.iter().filter(|f| !f.name.starts_with("IP")) {
                meaning_line(ui, view, f);
            }
            ui.label(format!("Pending interrupt lines (IP = 1): {}.", model::line_list(cause)));
            let exl = status & mips_core::cpu::status::EXL != 0;
            if !exl && cause & !mips_core::cpu::cause::IP_MASK == 0 && view.cpu.cp0[CP0_EPC] == 0 {
                ui.label(
                    RichText::new(
                        "No exception has been taken yet: ExcCode and BD only mean something after an \
                         exception or interrupt (when EXL becomes 1).",
                    )
                    .small()
                    .color(view.pal.muted),
                );
            }
        });
        ui.add_space(4.0);
        let handler = if view.handler {
            RichText::new(
                "This program has an exception handler at 0x80000180 (.ktext): exceptions and enabled \
                 interrupts jump there, and eret returns to EPC.",
            )
            .color(view.pal.info)
        } else {
            RichText::new(
                "No exception handler is assembled at 0x80000180 (.ktext): an exception stops the program \
                 with an error message, and interrupts are ignored.",
            )
            .color(view.pal.muted)
        };
        ui.label(handler.small());
    }

    fn row(&mut self, ui: &mut Ui, cx: &mut PanelCtx, view: &View, editing: &mut Editing, n: usize) {
        let role = model::cp0_role(n);
        let name = cp0_name(n);
        let resp = ui.add(
            egui::Label::new(RichText::new(name).monospace().color(view.pal.syn_register))
                .sense(Sense::click())
                .selectable(false),
        );
        let target = model::cp0_reference(n);
        let resp = resp.on_hover_ui(|ui| {
            ui.set_max_width(380.0);
            ui.label(RichText::new(name).strong());
            ui.label(&role.usage);
            let hint = match target {
                RefTarget::Register(_) => "Click to open its page in the Reference.",
                _ => "Click to read about exceptions and interrupts in the Reference.",
            };
            ui.label(RichText::new(hint).small().color(view.pal.muted));
        });
        if resp.clicked() {
            cx.act(Action::ShowReference(target));
        }
        ui.label(RichText::new(format!("${n}")).monospace().color(view.pal.muted));
        let value = view.cpu.cp0[n];
        let prev = view.prev.cp0[n];
        let changed = view.highlight && value != prev;
        let mut extra = Vec::new();
        match n {
            CP0_BADVADDR => {
                extra.push("Only address errors (AdEL / AdES) set it; otherwise it keeps its old value.".into())
            }
            CP0_EPC => {
                if let Some(e) = view.program.as_deref().and_then(|p| p.text_at(value)) {
                    extra.push(format!("Instruction there: line {}: {}", e.loc.line, e.source));
                }
            }
            CP0_CAUSE => {
                let code = (value & mips_core::cpu::cause::EXC_CODE_MASK) >> mips_core::cpu::cause::EXC_CODE_SHIFT;
                let (mn, desc) = model::exc_code_text(code);
                extra.push(format!("ExcCode {code} = {mn}: {desc}."));
                extra.push(
                    "Bits 15..8 (IP7..IP0) are set from the interrupt lines before every instruction, so \
                     editing them here does not last."
                        .into(),
                );
            }
            _ => {}
        }
        let formats: &[NumFormat] =
            if self.show_secondary { &[view.fmt, secondary_format(view.fmt)] } else { &[view.fmt] };
        let key = RegKey::Cp0(n);
        for &fmt in formats {
            let (fg, bg) = view.colors(changed, value == 0);
            let rich = RichText::new(format::fmt_word(value, fmt)).monospace().color(fg).background_color(bg);
            let resp = ui.add(egui::Label::new(rich).sense(Sense::click()).selectable(false));
            if editing.editing(key) {
                editing.anchor(key, resp.rect);
            }
            if resp.double_clicked() {
                editing.begin(ui, view, key, resp.rect, fmt);
            }
            let title = format!("{name}  (CP0 register ${n})");
            let resp = resp.on_hover_ui(|ui| {
                int_tooltip(ui, view, &title, &role, value, prev, changed, &extra);
                ui.label(RichText::new(view.edit_hint()).small().color(view.pal.muted));
            });
            let rect = resp.rect;
            menu::context_menu(&resp, 260.0, |ui| value_menu(ui, cx, view, editing, (key, name, rect)));
        }
    }
}

/// A row of named bit fields; single bits toggle on click while paused.
fn bit_chips(ui: &mut Ui, cx: &mut PanelCtx, view: &View, reg: usize, fields: &[BitField], prev: &[BitField]) {
    egui::Grid::new(("cp0_bits", reg)).num_columns(fields.len()).spacing([8.0, 1.0]).show(ui, |ui| {
        for f in fields {
            ui.label(RichText::new(&f.name).small().color(view.pal.muted)).on_hover_text(f.bits_text());
        }
        ui.end_row();
        for (f, p) in fields.iter().zip(prev) {
            let changed = view.highlight && f.value != p.value;
            let text = if f.is_flag() {
                f.value.to_string()
            } else {
                format!("{} {}", f.value, model::exc_code_text(f.value).0)
            };
            let (fg, bg) = view.colors(changed, f.value == 0);
            let rich = RichText::new(text).monospace().color(fg).background_color(bg);
            let resp = ui.add(egui::Label::new(rich).sense(Sense::click()).selectable(false));
            let mirrored = is_mirrored_bit(reg, f);
            let toggle = f.is_flag() && view.editable && !mirrored;
            let resp = resp.on_hover_ui(|ui| {
                ui.set_max_width(360.0);
                ui.label(RichText::new(format!("{} ({}) = {}", f.name, f.bits_text(), f.value)).strong());
                ui.label(&f.meaning);
                let hint = if mirrored {
                    Some(MIRRORED_IP_HINT)
                } else if toggle {
                    Some("Click to toggle this bit.")
                } else if f.is_flag() {
                    Some("Pause the program to toggle bits.")
                } else {
                    None
                };
                if let Some(hint) = hint {
                    ui.label(RichText::new(hint).small().color(view.pal.muted));
                }
            });
            if resp.clicked() && toggle {
                let value = cx.machine.cpu.cp0[reg] ^ f.mask();
                let msg = format!(
                    "{}.{} set to {} ({} = {}).",
                    cp0_name(reg),
                    f.name,
                    f.value ^ 1,
                    cp0_name(reg),
                    format::hex32(value)
                );
                popover::apply(cx, &[(RegTarget::Cp0(reg as u8), value)], msg);
            }
        }
        ui.end_row();
    });
}

/// A bold column header with an explanation.
fn header(ui: &mut Ui, text: &str, tip: &str) {
    ui.label(RichText::new(text).strong()).on_hover_text(tip);
}

/// `NAME: meaning` line under the bit chips.
fn meaning_line(ui: &mut Ui, view: &View, f: &BitField) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(format!("{} = {}", f.name, f.value)).monospace().color(view.pal.syn_register));
        ui.label(&f.meaning);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secondary_format_complements_primary() {
        assert_eq!(secondary_format(NumFormat::Hex), NumFormat::Signed);
        assert_eq!(secondary_format(NumFormat::Binary), NumFormat::Signed);
        for f in [NumFormat::Signed, NumFormat::Unsigned, NumFormat::Ascii, NumFormat::Float] {
            assert_eq!(secondary_format(f), NumFormat::Hex);
        }
    }

    #[test]
    fn only_the_cause_ip_bits_are_mirrored() {
        for f in model::decode_cause(u32::MAX) {
            assert_eq!(is_mirrored_bit(CP0_CAUSE, &f), f.name.starts_with("IP"), "{}", f.name);
        }
        assert!(model::decode_status(u32::MAX).iter().all(|f| !is_mirrored_bit(CP0_STATUS, f)), "IM bits toggle");
    }
}
