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
use super::devices::Host;
use super::reference::widgets::{code_block, copy_button, empty_state};
use crate::panels::TabBadge;
use crate::run_loop::group_thousands;
use crate::theme::{Palette, palette};
use crate::wb::chip::{ChipKind, chip_with};
use crate::wb::text::{self, Weight};
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextStyle,
    TextWrapMode, Ui, vec2,
};
use keys::{ControlBits, key_description, key_label};
use mips_core::layout::{RECEIVER_CONTROL, RECEIVER_DATA, TRANSMITTER_CONTROL, TRANSMITTER_DATA};
use mips_core::machine::Status;
use mips_core::memory::Memory;
use mips_core::mmio::Devices;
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

/// Placeholder of the Devices tab's key-capture box (RC §7.3).
pub const CAPTURE_PLACEHOLDER: &str = "keys go to 0xffff0004 one at a time";
/// The Devices tab's label above the key-capture box.
pub const CAPTURE_LABEL: &str = "Type keys for the program";
/// Message of the capture area before a program is loaded.
const IDLE_MESSAGE: &str = "Assemble a program (F3) first: typed keys go to the running program.";
/// Message of the focused capture area.
pub const FOCUSED_MESSAGE: &str = "Typing goes to the program — press Esc or click elsewhere to stop.";
/// Message of the capture area while it waits for a click.
const CLICK_MESSAGE: &str = "Click here, then type to send keys to the program.";
/// Tooltip of the capture area.
const CAPTURE_TIP: &str = "Click here and type: every key is queued for the receiver data register (0xffff0004). \
                           Enter sends 10 (newline), Backspace 8, Tab 9. Press Esc or click elsewhere to stop.";
/// Most queued keys quoted in the last-key line.
const WAITING_SHOWN: usize = 12;

/// The keyboard & display tab.
pub struct KeyboardPanel {
    /// Display rows of the device's display text.
    lines: LineIndex,
    /// The most recently typed keys (newest last).
    recent: VecDeque<u8>,
    /// `cumulative_pass_nr` of the last pass the Devices tab drew its
    /// capture area in (it has priority for [`KeyboardPanel::capture_id`]).
    devices_pass: Option<u64>,
    /// The same for the standalone tab.
    standalone_pass: Option<u64>,
    /// Where the Devices tab's capture area was drawn last (for shots).
    #[cfg(test)]
    pub capture_rect: Option<Rect>,
}

impl Default for KeyboardPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyboardPanel {
    /// A keyboard & display view with nothing typed yet.
    pub fn new() -> Self {
        Self {
            lines: LineIndex::default(),
            recent: VecDeque::new(),
            devices_pass: None,
            standalone_pass: None,
            #[cfg(test)]
            capture_rect: None,
        }
    }

    /// Widget id of the key-capture area; focusing it (e.g. with
    /// `ctx.memory_mut(|m| m.request_focus(KeyboardPanel::capture_id()))`)
    /// sends typing to the program.
    pub fn capture_id() -> egui::Id {
        egui::Id::new("keyboard_key_capture")
    }

    /// Draw the display output, the key-capture area, the registers and help.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        // Salted by the host, so these ids never meet the Devices tab's.
        ui.push_id(Host::Standalone, |ui| self.standalone(ui, cx));
    }

    fn standalone(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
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
                        registers(ui, &cx.machine.mem, &pal);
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
        let id = self.claim_capture_id(ui.ctx(), Host::Standalone);
        let resp = ui.interact(rect, id, Sense::click());
        let resp = resp.on_hover_text(CAPTURE_TIP);
        let focused = self.capture_keys(ui, cx, &resp, loaded);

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
            (IDLE_MESSAGE, pal.muted)
        } else if focused {
            (FOCUSED_MESSAGE, pal.info)
        } else {
            (CLICK_MESSAGE, visuals.text_color())
        };
        let body = TextStyle::Body.resolve(ui.style());
        painter.text(rect.left_top() + egui::vec2(8.0, 6.0), egui::Align2::LEFT_TOP, msg, body, color);
        if !self.recent.is_empty() {
            let mono = TextStyle::Monospace.resolve(ui.style());
            painter.text(
                rect.left_bottom() + egui::vec2(8.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                self.sent_text(),
                mono,
                pal.muted,
            );
        }
        if let Some(&last) = self.recent.back() {
            ui.label(RichText::new(format!("Last key: {}", key_description(last))).small().color(pal.muted));
        }
    }

    /// `Sent: 1 2 ↵ 4 5 ↵`: the most recently typed keys.
    fn sent_text(&self) -> String {
        let recent: Vec<String> = self.recent.iter().map(|&b| key_label(b)).collect();
        format!("Sent: {}", recent.join(" "))
    }

    /// The id `host` gives its capture area in this pass: [`Self::capture_id`]
    /// for the host that owns the keyboard (Devices first), a salted id for
    /// the other one, so both can be drawn in one frame without a clash.
    fn capture_id_for(&self, ctx: &egui::Context, host: Host) -> egui::Id {
        // Passes, not frames: egui may run a frame twice (a discarded pass),
        // and each pass must draw the shared id once.
        let pass = ctx.cumulative_pass_nr();
        let owns = match host {
            Host::Devices => self.standalone_pass != Some(pass),
            // Devices drawn in this pass or the last one keeps the shared id.
            Host::Standalone => !self.devices_pass.is_some_and(|f| f.saturating_add(1) >= pass),
        };
        if owns { Self::capture_id() } else { Self::capture_id().with(host) }
    }

    /// [`Self::capture_id_for`], recording that `host` drew its capture area:
    /// a drawn Devices tab takes the shared id back from the standalone tab
    /// from the next pass on (Devices first); the standalone tab is recorded
    /// only while it holds the shared id.
    fn claim_capture_id(&mut self, ctx: &egui::Context, host: Host) -> egui::Id {
        let id = self.capture_id_for(ctx, host);
        let pass = Some(ctx.cumulative_pass_nr());
        match host {
            Host::Devices => self.devices_pass = pass,
            Host::Standalone if id == Self::capture_id() => self.standalone_pass = pass,
            Host::Standalone => {}
        }
        id
    }

    /// Whether `host`'s capture area has the keyboard focus (typing goes to the program).
    pub fn has_capture_focus(&self, ctx: &egui::Context, host: Host) -> bool {
        let id = self.capture_id_for(ctx, host);
        ctx.memory(|m| m.has_focus(id))
    }

    /// Focus the capture area on a click, and while it is focused send the
    /// frame's keys to the device. Returns whether it is focused.
    fn capture_keys(&mut self, ui: &mut Ui, cx: &mut PanelCtx, resp: &Response, loaded: bool) -> bool {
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
        focused
    }

    /// The key-capture area of the Devices tab (RC §7.3), with the same
    /// capture logic as the Keyboard tab. `compact`: a 28 px box styled as an
    /// input with the placeholder `keys go to 0xffff0004 one at a time`;
    /// otherwise the two-line area (message and `Sent: …`), 2 px `accent` on
    /// `canvas` while focused.
    pub fn capture_area(&mut self, ui: &mut Ui, cx: &mut PanelCtx, compact: bool) -> Response {
        let p = palette(ui);
        let s = metrics(ui).s;
        let loaded = cx.machine.status != Status::Idle;
        let width = ui.available_width();
        let pad = vec2(8.0 * s, 5.0 * s);
        let message = text::format(ui, TypeRole::SmallButton, Color32::PLACEHOLDER);
        let message = TextFormat { line_height: Some(15.0 / 11.5 * message.font_id.size), ..message };
        let mono_small = text::format(ui, TypeRole::MonoSmall, Color32::PLACEHOLDER);
        let (msg, msg_color) = if !loaded {
            (IDLE_MESSAGE, p.muted)
        } else if self.has_capture_focus(ui.ctx(), Host::Devices) {
            (FOCUSED_MESSAGE, p.accent)
        } else {
            (CLICK_MESSAGE, p.ink)
        };
        let wrap = TextWrapping::wrap_at_width((width - 2.0 * pad.x).max(1.0));
        let laid_msg = text::layout_glyphs(ui.ctx(), &[(msg, message)], wrap);
        let height = if compact {
            28.0 * text::scale(ui.style(), true)
        } else {
            let row = ui.ctx().fonts_mut(|f| f.row_height(&mono_small.font_id));
            2.0 * pad.y + laid_msg.size().y + 3.0 * s + row + 4.0
        };
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        #[cfg(test)]
        {
            self.capture_rect = Some(rect);
        }
        let id = self.claim_capture_id(ui.ctx(), Host::Devices);
        let resp = ui.interact(rect, id, Sense::click()).on_hover_text(CAPTURE_TIP);
        let resp = if loaded { resp.on_hover_cursor(CursorIcon::Text) } else { resp };
        let focused = self.capture_keys(ui, cx, &resp, loaded);
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let (fill, stroke) = if focused {
            (p.canvas, Stroke::new(2.0, p.accent))
        } else if resp.hovered() && loaded {
            (p.input_bg, Stroke::new(1.0, p.ink))
        } else {
            (p.input_bg, Stroke::new(1.0, p.border))
        };
        let painter = ui.painter_at(rect);
        painter.rect(rect, CornerRadius::same(p.btn_radius), fill, stroke, StrokeKind::Inside);
        let inner = rect.shrink2(pad);
        if compact {
            let (shown, color) = if !loaded {
                (IDLE_MESSAGE.to_owned(), p.muted)
            } else if self.recent.is_empty() {
                (CAPTURE_PLACEHOLDER.to_owned(), p.faint)
            } else {
                (self.sent_text(), p.muted)
            };
            let format = text::format(ui, TypeRole::CodeHint, Color32::PLACEHOLDER);
            let wrap = TextWrapping::truncate_at_width(inner.width().max(1.0));
            let laid = text::layout_glyphs(ui.ctx(), &[(&shown, format)], wrap);
            let pos = egui::pos2(inner.left(), rect.center().y - laid.size().y / 2.0);
            laid.paint(&painter, pos, color);
        } else {
            laid_msg.paint(&painter, inner.left_top(), msg_color);
            if !self.recent.is_empty() {
                let wrap = TextWrapping::truncate_at_width(inner.width().max(1.0));
                let sent = text::layout_glyphs(ui.ctx(), &[(&self.sent_text(), mono_small)], wrap);
                let y = inner.top() + laid_msg.size().y + 3.0 * s;
                sent.paint(&painter, egui::pos2(inner.left(), y), p.muted);
            }
        }
        resp
    }

    /// The display output (characters written to 0xffff000c) painted into
    /// `rect` on the `screen` fill: Mono 12/18, wrapped anywhere, the last
    /// lines, so the newest output is always in view.
    pub fn screen(&mut self, ui: &Ui, cx: &PanelCtx, rect: Rect) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let text = cx.machine.mem.devices.display_text();
        self.lines.update(text);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(p.btn_radius), p.screen);
        let inner = rect.shrink2(vec2(8.0 * s, 6.0 * s));
        if inner.width() <= 1.0 || inner.height() <= 1.0 {
            return;
        }
        let font = text::font(ui, TypeRole::CodeHint);
        let row_h = 18.0 / 12.0 * font.size;
        let format =
            TextFormat { line_height: Some(row_h), font_id: font.clone(), color: p.screen_fg, ..Default::default() };
        let char_w = ui.ctx().fonts_mut(|f| f.glyph_width(&font, '0')).max(1.0);
        let rows_fit = (inner.height() / row_h).ceil() as usize + 1;
        let cols_fit = (inner.width() / char_w).ceil() as usize + 1;
        let shown = tail_rows(&self.lines, text, rows_fit, rows_fit * cols_fit);
        let mut job = LayoutJob::single_section(shown, format);
        job.wrap = TextWrapping { max_width: inner.width(), break_anywhere: true, ..Default::default() };
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        // Bottom-aligned once it is full: the newest line sits on the last row.
        let top = (inner.bottom() - galley.size().y).min(inner.top());
        painter.with_clip_rect(inner).galley(egui::pos2(inner.left(), top), galley, p.screen_fg);
    }

    /// The status chips of the Devices tab (RC §7.3, D31): `RX ready` /
    /// `RX empty` (or `RX overrun · n keys lost` once the capped queue
    /// dropped keys), `RX IE on/off`, `TX ready/busy`; with `extras` also the
    /// queue size and the `Clear display` link. Each status chip's tooltip is
    /// the register table of the Keyboard tab.
    pub fn chips(&mut self, ui: &mut Ui, cx: &mut PanelCtx, extras: bool) {
        let s = metrics(ui).s;
        let devices = &cx.machine.mem.devices;
        let labels = chip_labels(devices, cx.settings.machine.key_queue_cap);
        let empty = devices.display_text().is_empty();
        let mut clear = false;
        let mem = &cx.machine.mem;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0 * s, 6.0 * s);
            for (label, kind) in &labels.status {
                chip_with(ui, label, *kind, true).on_hover_ui(|ui| {
                    let pal = palette(ui);
                    registers(ui, mem, &pal);
                });
            }
            if extras {
                chip_with(ui, &labels.queued, ChipKind::Neutral, true)
                    .on_hover_text("Keys typed but not yet in the receiver: the device hands them over one at a time.");
                clear = link_chip(ui, "Clear display", !empty).on_hover_text("Erase the display output").clicked();
            }
        });
        if clear {
            cx.machine.mem.devices.clear_display();
        }
    }

    /// The Devices tab's toolbar while typing (RC §7.3 keys mode): `Copy` ·
    /// `Clear display` · `|` · `Pending keys: n` (accent bold when > 0).
    pub fn toolbar_compact(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let devices = &cx.machine.mem.devices;
        let empty = devices.display_text().is_empty();
        let pending = devices.pending_keys();
        let (mut copy, mut clear) = (false, false);
        // Wraps in a narrow column (Phosphor sets it all in Mono).
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0 * s, 4.0 * s);
            copy = chip_with(ui, "Copy", ChipKind::Outline, !empty)
                .on_hover_text("Copy the display text to the clipboard")
                .clicked();
            clear = chip_with(ui, "Clear display", ChipKind::Outline, !empty)
                .on_hover_text("Erase the display output")
                .clicked();
            let (weight, color) = if pending > 0 { (Weight::Bold, p.accent) } else { (Weight::Regular, p.muted) };
            let font = text::font_weighted(ui, TypeRole::SmallButton, weight);
            let label = format!("Pending keys: {pending}");
            let bar = text::glyph_text(ui, TypeRole::SmallButton, "|", p.disabled, TextWrapping::no_max_width());
            let label_w = ui.ctx().fonts_mut(|f| f.layout_no_wrap(label.clone(), font.clone(), color)).size().x;
            let spacing = ui.spacing().item_spacing.x;
            // The `|` only separates items on one row: when the count wraps
            // onto its own row, it is left out rather than dangling at the end.
            if ui.available_size_before_wrap().x >= bar.size().x + 2.0 * spacing + label_w {
                text::label_with_glyphs(ui, TypeRole::SmallButton, "|", p.disabled);
            }
            ui.add(egui::Label::new(RichText::new(label).font(font).color(color)).wrap_mode(TextWrapMode::Extend))
                .on_hover_text(
                    "Keys typed but not yet read by the program (including the one waiting in the receiver).",
                );
        });
        if copy {
            ui.ctx().copy_text(cx.machine.mem.devices.display_text().to_owned());
        }
        if clear {
            cx.machine.mem.devices.clear_display();
        }
    }

    /// `Last key: Enter (newline) = 10 = 0x0a · “5 ↵” still waiting` (the
    /// tail only while keys are queued); `None` before the first key.
    pub fn last_key_line(&self, devices: &Devices) -> Option<String> {
        let last = *self.recent.back()?;
        let mut line = format!("Last key: {}", key_description(last));
        // The key in the receiver is still waiting too until the program reads it
        // (the `Pending keys` count of the toolbar, board DockRunTopDevicesKeys).
        let mut waiting: Vec<u8> = devices.receiver_ready().then(|| devices.receiver_data()).into_iter().collect();
        waiting.extend_from_slice(devices.queued_keys());
        if !waiting.is_empty() {
            let skip = waiting.len().saturating_sub(WAITING_SHOWN);
            let labels: Vec<String> = waiting[skip..].iter().map(|&b| key_label(b)).collect();
            let more = if skip > 0 { "… " } else { "" };
            line.push_str(&format!(" · “{more}{}” still waiting", labels.join(" ")));
        }
        Some(line)
    }
}

/// The chip texts of the device state (RC §7.3, D31, R16).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChipLabels {
    /// RX, RX IE and TX chips with their kinds.
    pub status: Vec<(String, ChipKind)>,
    /// `{n} keys queued`, or `{n} / {cap} queued` with the queue cap on.
    pub queued: String,
}

/// The chip texts for `devices`. `setting` is the Settings ▸ Machine cap,
/// used while the machine has not applied one yet (before the next load).
pub fn chip_labels(devices: &Devices, setting: Option<usize>) -> ChipLabels {
    let lost = devices.dropped_keys();
    let rx = if lost > 0 {
        let keys = if lost == 1 { "key" } else { "keys" };
        (format!("RX overrun · {} {keys} lost", group_thousands(lost)), ChipKind::Bad)
    } else if devices.receiver_ready() {
        ("RX ready".to_owned(), ChipKind::Ok)
    } else {
        ("RX empty".to_owned(), ChipKind::Neutral)
    };
    let ie = if devices.receiver_interrupt_enabled() { "RX IE on" } else { "RX IE off" };
    let tx = if devices.transmitter_ready() { "TX ready" } else { "TX busy" };
    let n = devices.queued_keys().len();
    let queued = match devices.key_queue_cap().or(setting) {
        Some(cap) => format!("{} / {cap} queued", group_thousands(n as u64)),
        None if n == 1 => "1 key queued".to_owned(),
        None => format!("{} keys queued", group_thousands(n as u64)),
    };
    ChipLabels { status: vec![rx, (ie.to_owned(), ChipKind::Neutral), (tx.to_owned(), ChipKind::Neutral)], queued }
}

/// The `Clear display` link chip: `accent`, regular weight and no border
/// (RC §7.3, board DockRunTopDevices), the height of the other chips.
fn link_chip(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let font = text::font_weighted(ui, TypeRole::Caption, Weight::Regular);
    let format = TextFormat { font_id: font, color: Color32::PLACEHOLDER, ..Default::default() };
    let laid = text::layout_glyphs(ui.ctx(), &[(label, format)], TextWrapping::no_max_width());
    let size = laid.size() + 2.0 * vec2(7.0 * s, 2.0 * s) + vec2(4.0, 4.0);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let color = if enabled { p.accent } else { p.disabled };
    let pos = rect.center() - laid.size() / 2.0;
    laid.paint(ui.painter(), pos, color);
    if enabled && response.hovered() {
        let y = pos.y + laid.size().y - 1.0;
        ui.painter().hline(pos.x..=pos.x + laid.size().x, y, Stroke::new(1.0, color));
    }
    crate::wb::focus::ring(ui, &response);
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

/// The last `rows` display rows of `text` (at most about `max_chars`
/// characters from the end), joined with newlines, control characters removed.
fn tail_rows(lines: &LineIndex, text: &str, rows: usize, max_chars: usize) -> String {
    let count = lines.row_count();
    let mut picked: Vec<String> = Vec::new();
    let mut chars = 0usize;
    for i in (count.saturating_sub(rows)..count).rev() {
        let row = display_row(lines.row(text, i));
        let n = row.chars().count();
        let keep = n.min(max_chars.saturating_sub(chars).max(1));
        let start = row.char_indices().nth(n - keep).map_or(row.len(), |(b, _)| b);
        picked.push(row[start..].to_owned());
        chars += keep + 1;
        if chars >= max_chars {
            break;
        }
    }
    picked.reverse();
    picked.join("\n")
}

/// The four device registers with their decoded bits.
fn registers(ui: &mut Ui, mem: &Memory, pal: &Palette) {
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
