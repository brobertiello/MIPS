//! Keyboard & display MMIO simulator (like the MARS tool of the same name).
//!
//! * The **display** shows every character the program wrote to the
//!   transmitter data register (`0xffff000c`).
//! * The **keyboard** area captures keys while focused and queues them with
//!   `devices.push_key`; the device delivers them one at a time through the
//!   receiver registers (`0xffff0000` / `0xffff0004`).
//! * The live control registers show the ready and interrupt-enable bits.

pub mod keys;

use super::PanelCtx;
use super::console::lines::{LineIndex, display_row};
use super::reference::widgets::{code_block, copy_button, empty_state};
use crate::panels::TabBadge;
use crate::theme::{Palette, palette};
use eframe::egui::{self, RichText, Sense, TextStyle, TextWrapMode, Ui};
use keys::{ControlBits, key_description, key_label};
use mips_core::layout::{RECEIVER_CONTROL, RECEIVER_DATA, TRANSMITTER_CONTROL, TRANSMITTER_DATA};
use mips_core::machine::Status;
use std::collections::VecDeque;

/// How many recently typed keys are shown as feedback.
const RECENT_KEYS: usize = 24;

/// Polling example shown in the help section.
const ECHO_EXAMPLE: &str = "\
        lui  $t0, 0xffff         # $t0 = 0xffff0000 (device base)
wait:   lw   $t1, 0($t0)         # receiver control
        andi $t1, $t1, 1         # bit 0: is a key ready?
        beqz $t1, wait
        lw   $a0, 4($t0)         # receiver data: the key (clears ready)
tx:     lw   $t1, 8($t0)         # transmitter control
        andi $t1, $t1, 1         # bit 0: can the display take a char?
        beqz $t1, tx
        sw   $a0, 12($t0)        # transmitter data: show the key
        j    wait";

/// The keyboard & display tab.
pub struct KeyboardPanel {
    /// Display rows of the device's display text.
    lines: LineIndex,
    /// The most recently typed keys (newest last).
    recent: VecDeque<u8>,
}

impl Default for KeyboardPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyboardPanel {
    /// A keyboard & display view with nothing typed yet.
    pub fn new() -> Self {
        Self { lines: LineIndex::default(), recent: VecDeque::new() }
    }

    /// Widget id of the key-capture area; focusing it (e.g. with
    /// `ctx.memory_mut(|m| m.request_focus(KeyboardPanel::capture_id()))`)
    /// sends typing to the program.
    pub fn capture_id() -> egui::Id {
        egui::Id::new("keyboard_key_capture")
    }

    /// Draw the display output, the key-capture area, the registers and help.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let pal = palette(ui);
        self.lines.update(cx.machine.mem.devices.display_text());
        self.toolbar(ui, cx, &pal);

        egui::Panel::bottom("keyboard_controls")
            .resizable(true)
            .default_size(250.0)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 4)))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("keyboard_controls_scroll").auto_shrink([false, false]).show(
                    ui,
                    |ui| {
                        self.key_capture(ui, cx, &pal);
                        ui.add_space(6.0);
                        registers(ui, cx, &pal);
                        ui.add_space(4.0);
                        egui::CollapsingHeader::new("How the keyboard & display work")
                            .id_salt("keyboard_help")
                            .show(ui, help);
                    },
                );
            });

        egui::CentralPanel::no_frame().show(ui, |ui| self.display(ui, cx));
    }

    fn toolbar(&mut self, ui: &mut Ui, cx: &mut PanelCtx, pal: &Palette) {
        ui.horizontal(|ui| {
            let empty = cx.machine.mem.devices.display_text().is_empty();
            ui.add_enabled_ui(!empty, |ui| {
                copy_button(ui, cx.machine.mem.devices.display_text(), "Copy the display text to the clipboard");
                if ui.small_button("Clear display").on_hover_text("Erase the display output").clicked() {
                    cx.machine.mem.devices.clear_display();
                }
            });
            ui.separator();
            let pending = cx.machine.mem.devices.pending_keys();
            let color = if pending > 0 { pal.info } else { pal.muted };
            ui.label(RichText::new(format!("Pending keys: {pending}")).color(color)).on_hover_text(
                "Keys typed but not yet read by the program (including the one waiting in the receiver).",
            );
        });
        ui.separator();
    }

    /// The display output (characters written to 0xffff000c).
    fn display(&mut self, ui: &mut Ui, cx: &PanelCtx) {
        let text = cx.machine.mem.devices.display_text();
        if text.is_empty() {
            empty_state(
                ui,
                "The display shows characters the program writes to the transmitter data register (0xffff000c).",
            );
            return;
        }
        let row_height = ui.text_style_height(&TextStyle::Monospace);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::both()
            .id_salt("keyboard_display")
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_rows(ui, row_height, self.lines.row_count(), |ui, range| {
                for i in range {
                    let row = display_row(self.lines.row(text, i));
                    if row.is_empty() {
                        ui.allocate_exact_size(egui::vec2(1.0, row_height), Sense::hover());
                    } else {
                        ui.add(egui::Label::new(RichText::new(row).monospace()).wrap_mode(TextWrapMode::Extend));
                    }
                }
            });
    }

    /// The focusable area that turns typing into key presses for the program.
    fn key_capture(&mut self, ui: &mut Ui, cx: &mut PanelCtx, pal: &Palette) {
        ui.label(RichText::new("Keyboard").strong());
        let loaded = cx.machine.status != Status::Idle;
        let height = ui.text_style_height(&TextStyle::Body) * 2.0 + 16.0;
        let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), Sense::hover());
        let resp = ui.interact(rect, Self::capture_id(), Sense::click());
        let resp = resp.on_hover_text(
            "Click here and type: every key is queued for the receiver data register (0xffff0004). \
             Enter sends 10 (newline), Backspace 8, Tab 9. Press Esc or click elsewhere to stop.",
        );
        if loaded && resp.clicked() {
            resp.request_focus();
        }
        let focused = loaded && resp.has_focus();
        if focused {
            // Keep Tab and the arrow keys from moving focus away while typing.
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    resp.id,
                    egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: false },
                )
            });
            let bytes = ui.input(|i| keys::event_bytes(&i.events));
            for b in bytes {
                cx.machine.mem.devices.push_key(b);
                self.recent.push_back(b);
                while self.recent.len() > RECENT_KEYS {
                    self.recent.pop_front();
                }
            }
        }

        let visuals = ui.visuals();
        let stroke = if focused {
            egui::Stroke::new(2.0, pal.info)
        } else if resp.hovered() && loaded {
            visuals.widgets.hovered.bg_stroke
        } else {
            visuals.widgets.noninteractive.bg_stroke
        };
        let painter = ui.painter_at(rect.expand(2.0));
        painter.rect(rect, 4.0, visuals.extreme_bg_color, stroke, egui::StrokeKind::Inside);
        let (msg, color) = if !loaded {
            ("Assemble a program (F3) first: typed keys go to the running program.", pal.muted)
        } else if focused {
            ("Typing goes to the program — press Esc or click elsewhere to stop.", pal.info)
        } else {
            ("Click here, then type to send keys to the program.", visuals.text_color())
        };
        let body = TextStyle::Body.resolve(ui.style());
        painter.text(rect.left_top() + egui::vec2(8.0, 6.0), egui::Align2::LEFT_TOP, msg, body, color);
        if !self.recent.is_empty() {
            let mono = TextStyle::Monospace.resolve(ui.style());
            let recent: Vec<String> = self.recent.iter().map(|&b| key_label(b)).collect();
            painter.text(
                rect.left_bottom() + egui::vec2(8.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                format!("Sent: {}", recent.join(" ")),
                mono,
                pal.muted,
            );
        }
        if let Some(&last) = self.recent.back() {
            ui.label(RichText::new(format!("Last key: {}", key_description(last))).small().color(pal.muted));
        }
    }
}

/// The four device registers with their decoded bits.
fn registers(ui: &mut Ui, cx: &PanelCtx, pal: &Palette) {
    let mem = &cx.machine.mem;
    let rx_ctl = mem.peek_u32(RECEIVER_CONTROL);
    let rx_data = mem.peek_u32(RECEIVER_DATA);
    let tx_ctl = mem.peek_u32(TRANSMITTER_CONTROL);
    let tx_data = mem.peek_u32(TRANSMITTER_DATA);
    let rx = ControlBits::from_word(rx_ctl);
    let tx = ControlBits::from_word(tx_ctl);

    ui.label(RichText::new("Device registers").strong());
    let bit = |ui: &mut Ui, on: bool, name: &str, tip: &str| {
        let (text, color) = if on { (format!("● {name}"), pal.success) } else { (format!("○ {name}"), pal.muted) };
        ui.label(RichText::new(text).monospace().color(color)).on_hover_text(tip);
    };
    egui::Grid::new("mmio_registers").num_columns(4).striped(true).spacing([12.0, 4.0]).show(ui, |ui| {
        ui.label(RichText::new("Address").small().color(pal.muted));
        ui.label(RichText::new("Register").small().color(pal.muted));
        ui.label(RichText::new("Value").small().color(pal.muted));
        ui.label(RichText::new("Meaning").small().color(pal.muted));
        ui.end_row();

        ui.monospace("0xffff0000");
        ui.label("Receiver control");
        ui.monospace(format!("0x{rx_ctl:08x}"));
        ui.horizontal(|ui| {
            bit(ui, rx.ready, "ready", "Bit 0 (read-only): 1 when a key is waiting in the receiver data register.");
            bit(
                ui,
                rx.interrupt_enable,
                "IE",
                "Bit 1 (writable): 1 = raise a keyboard interrupt (Cause bit 8) when a key arrives.",
            );
        });
        ui.end_row();

        ui.monospace("0xffff0004");
        ui.label("Receiver data");
        ui.monospace(format!("0x{rx_data:08x}"));
        let key = (rx_data & 0xff) as u8;
        if rx.ready {
            ui.label(format!("key {}", key_description(key)))
        } else {
            ui.label(RichText::new("no key waiting").color(pal.muted))
        }
        .on_hover_text("Low byte = the key's ASCII code. Reading this register (lw) takes the key and clears ready.");
        ui.end_row();

        ui.monospace("0xffff0008");
        ui.label("Transmitter control");
        ui.monospace(format!("0x{tx_ctl:08x}"));
        ui.horizontal(|ui| {
            bit(ui, tx.ready, "ready", "Bit 0 (read-only): 1 when the display can accept the next character.");
            bit(
                ui,
                tx.interrupt_enable,
                "IE",
                "Bit 1 (writable): 1 = raise a display interrupt (Cause bit 9) when it becomes ready.",
            );
        });
        ui.end_row();

        ui.monospace("0xffff000c");
        ui.label("Transmitter data");
        ui.monospace(format!("0x{tx_data:08x}"));
        ui.label(RichText::new("write a byte here to show it").color(pal.muted))
            .on_hover_text("Storing a word here prints its low byte on the display (12 = form feed clears it).");
        ui.end_row();
    });
}

/// Explanation of the four addresses and a polling example.
fn help(ui: &mut Ui) {
    ui.label(
        "The program talks to these devices with ordinary loads and stores to four memory-mapped \
         addresses (no syscalls):",
    );
    for (addr, text) in [
        ("0xffff0000", "receiver control: bit 0 = a key is ready, bit 1 = interrupt enable"),
        ("0xffff0004", "receiver data: the key's ASCII code; reading it clears the ready bit"),
        ("0xffff0008", "transmitter control: bit 0 = display ready, bit 1 = interrupt enable"),
        ("0xffff000c", "transmitter data: write a character to show it on the display"),
    ] {
        ui.horizontal_wrapped(|ui| {
            ui.monospace(addr);
            ui.label(text);
        });
    }
    ui.add_space(4.0);
    ui.label(
        "After each character the display is busy for a few instructions, so wait for the \
         transmitter's ready bit before writing the next one. A typical polling loop that \
         echoes every key:",
    );
    code_block(ui, ECHO_EXAMPLE, true);
    ui.label(
        RichText::new(
            "With interrupt enable set (and a kernel handler at 0x80000180), keys arrive as \
             interrupts instead of being polled.",
        )
        .small(),
    );
}

/// Dock hooks (PLAN §3 C18): defaults until the owning package fills them.
impl KeyboardPanel {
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
    use crate::panels::reference::test_support::{Harness, key, text};

    fn draw(p: &mut KeyboardPanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
        move |ui, cx| p.ui(ui, cx)
    }

    #[test]
    fn renders_without_a_program() {
        let mut h = Harness::new();
        let mut p = KeyboardPanel::new();
        h.frames(2, draw(&mut p));
        // Keys are ignored until a program is loaded, even when focused.
        h.ctx.memory_mut(|m| m.request_focus(KeyboardPanel::capture_id()));
        h.frame(vec![text("x")], draw(&mut p));
        assert!(p.recent.is_empty());
    }

    #[test]
    fn focused_capture_area_sends_keys() {
        let mut h = Harness::new();
        let mut p = KeyboardPanel::new();
        h.machine.status = Status::Ready;
        h.frames(1, draw(&mut p));
        h.ctx.memory_mut(|m| m.request_focus(KeyboardPanel::capture_id()));
        h.frame(Vec::new(), draw(&mut p));
        h.frame(vec![text("hi"), key(egui::Key::Enter), key(egui::Key::Backspace)], draw(&mut p));
        assert_eq!(p.recent.iter().copied().collect::<Vec<u8>>(), vec![b'h', b'i', 10, 8]);
        // Tab is captured too instead of moving the focus away.
        h.frame(vec![key(egui::Key::Tab)], draw(&mut p));
        assert_eq!(p.recent.back(), Some(&9));
        assert!(h.ctx.memory(|m| m.has_focus(KeyboardPanel::capture_id())));
        // Only the most recent keys are remembered for display.
        h.frame(vec![text(&"z".repeat(100))], draw(&mut p));
        assert_eq!(p.recent.len(), RECENT_KEYS);
    }

    #[test]
    fn narrow_and_short_layouts_do_not_panic() {
        let mut h = Harness::new();
        let mut p = KeyboardPanel::new();
        h.machine.status = Status::Ready;
        for size in [egui::vec2(160.0, 120.0), egui::vec2(40.0, 30.0), egui::vec2(1600.0, 1000.0)] {
            h.screen = size;
            h.frames(2, draw(&mut p));
        }
    }
}
