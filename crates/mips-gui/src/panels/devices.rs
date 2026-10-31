//! Run Devices tab (RC §7.3, RUN-12): the bitmap display and the keyboard &
//! display side by side, over the same [`BitmapPanel`] and [`KeyboardPanel`]
//! as their own (optional) tabs, so the texture and the `Sent:` history are
//! shared.
//!
//! Three layouts:
//! * **normal** (`200 | 1fr`): the display with its three note lines, and
//!   the screen, the key-capture box and the device chips;
//! * **settings** (`258 | 1fr`, from a `▾` note line or the title; the title
//!   or Esc returns): the unit / display / base boxes, Grid / Defaults, a
//!   preview and the range line;
//! * **keys** (`196 | 1fr`, while typing goes to the program or the custom
//!   base address has an error): a smaller display with the base row, and
//!   the toolbar, the focused capture area and the last-key line.
//!
//! When the display covers initialised `.data`, the display gets a 2 px
//! `error` frame and the notes become the overlap warning with a link that
//! moves the display to the heap.

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

use super::bitmap::BitmapPanel;
use super::bitmap::geometry::{Geometry, HEAP_PRESET, fit_size, overlapping_data};
use super::keyboard::{CAPTURE_LABEL, KeyboardPanel};
use super::layout_map::draws_on_bitmap;
use super::{Action, BadgeMark, PanelCtx, Tab, TabBadge};
use crate::theme::palette;
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{self, Color32, CursorIcon, Key, Margin, Modifiers, Popup, Rect, Response, Sense, Stroke, Ui, vec2};

/// Which tab draws a shared Bitmap or Keyboard panel: every egui id inside
/// those panels is salted with it, so both can be shown in one frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Host {
    /// The optional Bitmap Display / Keyboard & Display tab.
    Standalone,
    /// The Devices tab.
    Devices,
}

/// The tab-bar link (RC §6).
pub const POP_OUT: &str = "Pop out ⤢";
/// Left title in the normal and keys layouts.
pub const BITMAP_TITLE: &str = "BITMAP DISPLAY";
/// Left title in the settings layout.
pub const SETTINGS_TITLE: &str = "BITMAP DISPLAY · SETTINGS";
/// Right title.
pub const KEYBOARD_TITLE: &str = "KEYBOARD & DISPLAY · ffff0000";
/// The third note line while the pointer is not over the display.
pub const HOVER_HINT: &str = "hover a pixel to see its address";

/// The layout the tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Settings,
    Keys,
}

/// The Devices tab of the Run dock (Bitmap and Keyboard side by side).
#[derive(Debug, Default)]
pub struct DevicesPanel {
    /// The settings layout is open.
    settings: bool,
    /// The layout drawn last (tests).
    #[cfg(test)]
    drawn: Mode,
    /// Where the tab was drawn last (for the shots' crop).
    #[cfg(test)]
    shown: Option<Rect>,
    /// Where the display was drawn last (for hovering in shots).
    #[cfg(test)]
    display_rect: Option<Rect>,
}

/// Whether the display covers initialised data of the loaded program (RC §7.3).
pub fn overlaps_data(cx: &PanelCtx) -> bool {
    let Some(program) = &cx.machine.program else { return false };
    overlapping_data(&program.data_items, &Geometry::from_settings(&cx.settings.bitmap)).is_some()
}

/// The overlap warning (RC §7.3, verbatim), one entry per line; the last
/// line (the heap link) only when the display is not there already.
pub fn overlap_note(base: u32) -> Vec<String> {
    let mut lines = vec![
        format!("⚠ base 0x{base:08x} is also where"),
        "your .data lives — the noise on top".to_owned(),
        "is your strings drawn as pixels.".to_owned(),
    ];
    if base != HEAP_PRESET.addr {
        lines.push(format!("Move it to {} ▾", HEAP_PRESET.label));
    }
    lines
}

impl DevicesPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// The layout drawn in the last frame.
    #[cfg(test)]
    pub fn mode(&self) -> Mode {
        self.drawn
    }

    /// Draw the tab over the shared Bitmap and Keyboard panels.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx, bitmap: &mut BitmapPanel, keyboard: &mut KeyboardPanel) {
        #[cfg(test)]
        {
            self.shown = Some(ui.max_rect());
        }
        let ctx = ui.ctx().clone();
        if self.settings
            && !Popup::is_any_open(&ctx)
            && ctx.memory(|m| m.focused().is_none())
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.settings = false;
        }
        let mode = if self.settings {
            Mode::Settings
        } else if keyboard.has_capture_focus(&ctx, Host::Devices) || bitmap.custom_error().is_some() {
            Mode::Keys
        } else {
            Mode::Normal
        };
        #[cfg(test)]
        {
            self.drawn = mode;
        }
        let s = metrics(ui).s;
        let pad = vec2(14.0 * s, if mode == Mode::Normal { 12.0 } else { 10.0 } * s);
        let body_h = (ui.available_height() - 2.0 * pad.y).max(0.0);
        ui.push_id(Host::Devices, |ui| {
            egui::ScrollArea::vertical().id_salt("devices-body").auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::NONE
                    .inner_margin(Margin {
                        left: pad.x as i8,
                        right: pad.x as i8,
                        top: pad.y as i8,
                        bottom: pad.y as i8,
                    })
                    .show(ui, |ui| self.columns(ui, cx, bitmap, keyboard, mode, body_h));
            });
        });
    }

    /// The two columns side by side (stacked when the tab is too narrow).
    fn columns(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelCtx,
        bitmap: &mut BitmapPanel,
        keyboard: &mut KeyboardPanel,
        mode: Mode,
        body_h: f32,
    ) {
        let s = metrics(ui).s;
        let left_px = match mode {
            Mode::Normal => 200.0,
            Mode::Settings => 258.0,
            Mode::Keys => 196.0,
        };
        // The Normal column holds the 160 px display and wrapping notes: it
        // keeps the board's 200 px, so the four status chips fit on one row
        // beside it (DockRunTopDevices); the others hold text-width controls.
        let left_w = if mode == Mode::Normal { left_px * s } else { metrics::text_w(ui, left_px, false) };
        let gap = 14.0 * s;
        let gap_y = match mode {
            Mode::Normal => 6.0,
            Mode::Settings => 7.0,
            Mode::Keys => 5.0,
        } * s;
        let width = ui.available_width();
        let stacked = width - left_w - gap < 200.0 * s;
        let mut left = |ui: &mut Ui, cx: &mut PanelCtx, bitmap: &mut BitmapPanel| {
            ui.spacing_mut().item_spacing.y = gap_y;
            match mode {
                Mode::Normal => self.left_normal(ui, cx, bitmap, body_h, 160.0),
                Mode::Keys => self.left_keys(ui, cx, bitmap, body_h),
                Mode::Settings => self.left_settings(ui, cx, bitmap),
            }
        };
        let mut right = |ui: &mut Ui, cx: &mut PanelCtx, bitmap: &mut BitmapPanel| {
            ui.spacing_mut().item_spacing.y = if mode == Mode::Settings { 6.0 * s } else { gap_y };
            match mode {
                Mode::Normal => right_normal(ui, cx, keyboard),
                Mode::Keys => right_keys(ui, cx, keyboard),
                Mode::Settings => right_settings(ui, cx, bitmap, body_h),
            }
        };
        if stacked {
            ui.vertical(|ui| {
                ui.set_width(width);
                left(ui, cx, bitmap);
            });
            ui.add_space(gap);
            ui.vertical(|ui| {
                ui.set_width(width);
                right(ui, cx, bitmap);
            });
        } else {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.vertical(|ui| {
                    ui.set_width(left_w);
                    left(ui, cx, bitmap);
                });
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    right(ui, cx, bitmap);
                });
            });
        }
    }

    /// `BITMAP DISPLAY`, the display (2 px `error` frame over initialised
    /// data) and the notes: base ▾, size ▾ and the hovered pixel, or the
    /// overlap warning.
    fn left_normal(&mut self, ui: &mut Ui, cx: &mut PanelCtx, bitmap: &mut BitmapPanel, body_h: f32, max: f32) {
        let p = palette(ui);
        let s = metrics(ui).s;
        if title(ui, BITMAP_TITLE, Some("Show the display settings")).clicked() {
            self.settings = true;
        }
        let overlap = overlaps_data(cx);
        let bm = cx.settings.bitmap;
        // Four lines: the warning, or base, size and the hover line (which may wrap).
        let notes_h = 4.0 * note_height(ui);
        let title_h = text::row_height(ui, TypeRole::SectionSmall);
        let room = body_h - title_h - notes_h - 2.0 * ui.spacing().item_spacing.y - 4.0;
        let side = room.clamp(48.0 * s, max * s).min(ui.available_width());
        let frame = if overlap { Stroke::new(2.0, p.error) } else { Stroke::new(1.0, p.ink) };
        let (_shown, hover) = display(ui, cx, bitmap, side, frame);
        #[cfg(test)]
        {
            self.display_rect = Some(_shown);
        }
        // The note lines follow each other at their 16 px line height.
        ui.spacing_mut().item_spacing.y = 0.0;
        if overlap {
            let note = overlap_note(Geometry::from_settings(&bm).base);
            let last = note.len() - 1;
            for (i, line) in note.iter().enumerate() {
                let link = i == last && line.starts_with("Move it to");
                let tip = link.then_some("Show the display at the start of the heap, where no .data lives");
                if note_line(ui, line, p.error, tip).clicked() && link {
                    bitmap.choose_preset(&mut cx.settings.bitmap, HEAP_PRESET.addr);
                }
            }
        } else {
            let base = format!("base 0x{:08x} ▾", Geometry::from_settings(&bm).base);
            let size = format!(
                "unit {}×{} · display {}×{} ▾",
                bm.unit_width, bm.unit_height, bm.display_width, bm.display_height
            );
            for line in [base, size] {
                if note_line(ui, &line, p.muted, Some("Change the display settings")).clicked() {
                    self.settings = true;
                }
            }
            let hover_line = hover.map_or_else(|| HOVER_HINT.to_owned(), |h| h.note());
            note_line(ui, &hover_line, p.muted, None);
        }
    }

    /// The keys layout's left column: a 128 px display, then the base row
    /// with the custom address and its error, or the normal notes.
    fn left_keys(&mut self, ui: &mut Ui, cx: &mut PanelCtx, bitmap: &mut BitmapPanel, body_h: f32) {
        if !bitmap.editing_custom() {
            self.left_normal(ui, cx, bitmap, body_h, 128.0);
            return;
        }
        let p = palette(ui);
        let s = metrics(ui).s;
        if title(ui, BITMAP_TITLE, Some("Show the display settings")).clicked() {
            self.settings = true;
        }
        let frame = if overlaps_data(cx) { Stroke::new(2.0, p.error) } else { Stroke::new(1.0, p.ink) };
        let side = (128.0 * s).min(ui.available_width());
        display(ui, cx, bitmap, side, frame);
        let label_w = metrics::text_w(ui, 32.0, false);
        bitmap.base_row(ui, &mut cx.settings.bitmap, label_w, TypeRole::Micro);
    }

    /// `BITMAP DISPLAY · SETTINGS` (click or Esc: back) and the settings grid.
    fn left_settings(&mut self, ui: &mut Ui, cx: &mut PanelCtx, bitmap: &mut BitmapPanel) {
        if title(ui, SETTINGS_TITLE, Some("Back to the display (Esc)")).clicked() {
            self.settings = false;
        }
        bitmap.config_controls(ui, &mut cx.settings.bitmap);
    }

    /// The tab's badge: `Devices ▲` while the display draws over initialised
    /// data the program addresses (as the Memory layout's conflict row), or
    /// after the capped key queue lost keys (RC §6, §7.3, D31).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let overrun = cx.machine.mem.devices.dropped_keys() > 0;
        let conflict = overlaps_data(cx)
            && cx.machine.program.as_ref().is_some_and(|program| {
                let geo = Geometry::from_settings(&cx.settings.bitmap);
                draws_on_bitmap(program, geo.base, geo.byte_len())
            });
        (overrun || conflict).then_some(TabBadge { text: None, mark: Some(BadgeMark::WarnTriangle) })
    }

    /// `Pop out ⤢` at the right of the tab bar (RC §6).
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        if accent_link(ui, POP_OUT, "Show the Devices tab in its own window").clicked() {
            cx.act(Action::PopOut(Tab::Devices));
        }
    }
}

/// `KEYBOARD & DISPLAY · ffff0000`, the 76 px screen, `Type keys for the
/// program`, the capture box and the chips.
fn right_normal(ui: &mut Ui, cx: &mut PanelCtx, keyboard: &mut KeyboardPanel) {
    let p = palette(ui);
    title(ui, KEYBOARD_TITLE, None);
    screen(ui, cx, keyboard, 76.0);
    let font = text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold);
    plain(ui, CAPTURE_LABEL, TextFormat::simple(font, Color32::PLACEHOLDER), p.ink);
    keyboard.capture_area(ui, cx, true);
    keyboard.chips(ui, cx, true);
}

/// The keys layout's right column: title, toolbar, a 62 px screen,
/// `Keyboard`, the focused capture area, the last-key line and the chips.
fn right_keys(ui: &mut Ui, cx: &mut PanelCtx, keyboard: &mut KeyboardPanel) {
    let p = palette(ui);
    title(ui, KEYBOARD_TITLE, None);
    keyboard.toolbar_compact(ui, cx);
    screen(ui, cx, keyboard, 62.0);
    let font = text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold);
    plain(ui, "Keyboard", TextFormat::simple(font, Color32::PLACEHOLDER), p.ink);
    keyboard.capture_area(ui, cx, false);
    if let Some(line) = keyboard.last_key_line(&cx.machine.mem.devices) {
        let wrap = TextWrapping::truncate_at_width(ui.available_width().max(1.0));
        let laid = text::layout_glyphs(ui.ctx(), &[(&line, micro(ui, 15.0))], wrap);
        let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
        laid.paint(ui.painter(), rect.min, p.muted);
        if laid.galley.elided {
            response.on_hover_text(line);
        }
    }
    keyboard.chips(ui, cx, false);
}

/// The settings layout's right column: Grid / Defaults, the preview with
/// its unit lines, and the range line.
fn right_settings(ui: &mut Ui, cx: &mut PanelCtx, bitmap: &mut BitmapPanel, body_h: f32) {
    let p = palette(ui);
    let s = metrics(ui).s;
    bitmap.grid_and_defaults(ui, &mut cx.settings.bitmap);
    let geo = Geometry::from_settings(&cx.settings.bitmap);
    let info = super::bitmap::info_text(&geo);
    let wrap = TextWrapping::wrap_at_width(ui.available_width().max(1.0));
    let laid = text::layout_glyphs(ui.ctx(), &[(&info, micro(ui, 15.0))], wrap);
    let chip_h = text::row_height(ui, TypeRole::Caption) + 8.0 * s;
    let room = body_h - chip_h - laid.size().y - 2.0 * ui.spacing().item_spacing.y - 4.0;
    let side = room.clamp(48.0 * s, 160.0 * s).min(ui.available_width());
    let size = fit_size(vec2(side, side), geo.pixel_size().0, geo.pixel_size().1);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), size.y), Sense::hover());
    let rect = Rect::from_center_size(row.center(), size);
    bitmap.paint_display(ui, cx, rect, Stroke::new(1.0, p.ink));
    let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    laid.paint(ui.painter(), rect.min, p.muted);
}

/// The display scaled to fit a `side` square, at the left of the column.
fn display(
    ui: &mut Ui,
    cx: &PanelCtx,
    bitmap: &mut BitmapPanel,
    side: f32,
    frame: Stroke,
) -> (Rect, Option<super::bitmap::HoverPixel>) {
    let geo = Geometry::from_settings(&cx.settings.bitmap);
    let (pw, ph) = geo.pixel_size();
    let size = fit_size(vec2(side, side), pw, ph);
    // Room for the frame, which is drawn outside the image.
    let (outer, _) = ui.allocate_exact_size(size + vec2(2.0, 2.0) * frame.width, Sense::hover());
    let rect = Rect::from_min_size(outer.min + vec2(1.0, 1.0) * frame.width, size);
    (rect, bitmap.paint_display(ui, cx, rect, frame))
}

/// The device screen, `px` board px tall (Mono text scale).
fn screen(ui: &mut Ui, cx: &PanelCtx, keyboard: &mut KeyboardPanel, px: f32) {
    let height = px * text::scale(ui.style(), true);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    keyboard.screen(ui, cx, rect);
}

/// A section title (SectionSmall, given in capitals), clickable with a `tip`.
fn title(ui: &mut Ui, label: &str, tip: Option<&str>) -> Response {
    let p = palette(ui);
    let format = text::format(ui, TypeRole::SectionSmall, Color32::PLACEHOLDER);
    let wrap = TextWrapping::truncate_at_width(ui.available_width().max(1.0));
    let laid = text::layout_glyphs(ui.ctx(), &[(label, format)], wrap);
    let sense = if tip.is_some() { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(laid.size(), sense);
    laid.paint(ui.painter(), rect.min, p.ink);
    match tip {
        Some(tip) => response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip),
        None => response,
    }
}

/// Micro (Sans 11) text with a `line` px line height.
fn micro(ui: &Ui, line: f32) -> TextFormat {
    let format = text::format(ui, TypeRole::Micro, Color32::PLACEHOLDER);
    TextFormat { line_height: Some(line / 11.0 * format.font_id.size), ..format }
}

/// Height of one note line (Caption 11/16).
fn note_height(ui: &Ui) -> f32 {
    16.0 / 11.0 * text::font(ui, TypeRole::Micro).size
}

/// One note line under the display (Caption 11/16, wrapped); clickable,
/// underlined on hover, when it has a `tip`.
fn note_line(ui: &mut Ui, line: &str, color: Color32, tip: Option<&str>) -> Response {
    let wrap = TextWrapping::wrap_at_width(ui.available_width().max(1.0));
    let laid = text::layout_glyphs(ui.ctx(), &[(line, micro(ui, 16.0))], wrap);
    let sense = if tip.is_some() { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(laid.size(), sense);
    laid.paint(ui.painter(), rect.min, color);
    let Some(tip) = tip else { return response };
    if response.hovered() {
        underline(ui, &laid, rect, color);
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip)
}

/// Underline every row of `laid` painted at `rect`.
fn underline(ui: &Ui, laid: &GlyphText, rect: Rect, color: Color32) {
    for row in &laid.galley.rows {
        let r = row.rect().translate(rect.min.to_vec2());
        let y = r.center().y + text::font(ui, TypeRole::Micro).size * 0.55;
        ui.painter().hline(r.x_range(), y, Stroke::new(1.0, color));
    }
}

/// A one-line label in `format`.
fn plain(ui: &mut Ui, label: &str, format: TextFormat, color: Color32) {
    let laid = text::layout_glyphs(ui.ctx(), &[(label, format)], TextWrapping::no_max_width());
    let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    laid.paint(ui.painter(), rect.min, color);
}

/// An accent link in Sans 500 12 (the tab-bar accessory, RC §6).
fn accent_link(ui: &mut Ui, label: &str, tip: &str) -> Response {
    let p = palette(ui);
    let font = text::font_weighted(ui, TypeRole::Ui, Weight::Medium);
    let format = text::format_with(font, TypeRole::Ui, Color32::PLACEHOLDER);
    let laid = text::layout_glyphs(ui.ctx(), &[(label, format)], TextWrapping::no_max_width());
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::click());
    laid.paint(ui.painter(), rect.min, p.accent);
    if response.hovered() {
        ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, p.accent));
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip)
}
