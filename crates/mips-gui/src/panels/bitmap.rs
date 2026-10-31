//! Bitmap display: shows a region of memory as a grid of coloured units,
//! like the MARS "Bitmap Display" tool. Each unit is one word `0x00RRGGBB`;
//! unit (x, y) is the word at `base + 4 * (y * columns + x)`.
//!
//! The image is uploaded as a texture with one texel per unit and scaled up
//! with nearest-neighbour filtering. It is rebuilt only when memory changes
//! (`Memory::generation`) or the configuration changes, and at most ~20 times
//! a second while the program runs.

pub mod geometry;

use super::PanelCtx;
use super::devices::Host;
use super::reference::markdown::inline_job;
use super::reference::widgets::code_block;
use crate::panels::TabBadge;
use crate::settings::BitmapSettings;
use crate::theme::{Palette, palette};
use crate::wb::button::small_button;
use crate::wb::chip::{ChipKind, chip_row, chip_with, dropdown_chip, toggle_chip};
use crate::wb::input::{Field, FieldState, text_field_h};
use crate::wb::menu::{self, MenuItem};
use crate::wb::{Icon, TypeRole, focus, icons, metrics, text};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, ColorImage, CornerRadius, Popup, RichText, Sense, TextureHandle, TextureOptions, Ui,
};
use geometry::{BASE_PRESETS, DISPLAY_SIZES, Geometry, UNIT_SIZES, fit_size, parse_base_address, preset_for};
use mips_core::layout::{RECEIVER_CONTROL, RECEIVER_DATA, Segment, TRANSMITTER_CONTROL, TRANSMITTER_DATA};
use mips_core::machine::Status;
use mips_core::memory::Memory;

/// Minimum seconds between texture rebuilds while the program runs.
const RUNNING_REFRESH_SECS: f64 = 0.05;

/// Example shown in the help section.
const EXAMPLE: &str = "\
        li   $t0, 0x10010000   # base address (static data)
        li   $t1, 0x00ff0000   # red   = 0x00RRGGBB
        sw   $t1, 0($t0)       # unit (0, 0)
        li   $t1, 0x0000ff00   # green
        sw   $t1, 4($t0)       # unit (1, 0): the next word
        li   $t1, 0x000000ff   # blue
        sw   $t1, 128($t0)     # unit (0, 1) when a row has 32 units";

/// Everything the displayed image depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TextureKey {
    /// `Memory::generation`, bumped by every store.
    generation: u64,
    geometry: Geometry,
    /// The keyboard & display registers when the display covers them: they
    /// change on device ticks and register reads, which do not bump the
    /// memory generation.
    devices: Option<[u32; 4]>,
}

impl TextureKey {
    fn new(mem: &Memory, geometry: &Geometry) -> Self {
        let regs = [RECEIVER_CONTROL, RECEIVER_DATA, TRANSMITTER_CONTROL, TRANSMITTER_DATA];
        let devices = regs.iter().any(|&a| geometry.covers(a)).then(|| regs.map(|a| mem.peek_u32(a)));
        Self { generation: mem.generation(), geometry: *geometry, devices }
    }
}

/// The bitmap display tab.
pub struct BitmapPanel {
    texture: Option<TextureHandle>,
    /// What the texture currently shows (rebuilt when this changes).
    shown: Option<TextureKey>,
    /// `ui.input().time` of the last rebuild.
    last_build: f64,
    /// `cumulative_frame_nr` of the last refresh: when the Devices tab and
    /// the Bitmap tab are both shown, the second one reuses the texture.
    refreshed_frame: Option<u64>,
    /// Text of the custom base-address box.
    custom_base: String,
    /// The custom base-address box is open.
    editing_custom: bool,
    custom_error: Option<String>,
    show_grid: bool,
    /// Where the Devices tab's base combo was drawn last (for shots).
    #[cfg(test)]
    pub base_face: Option<egui::Rect>,
}

impl Default for BitmapPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl BitmapPanel {
    /// A display with no texture yet (it is created on first draw).
    pub fn new() -> Self {
        Self {
            texture: None,
            shown: None,
            last_build: 0.0,
            refreshed_frame: None,
            custom_base: String::new(),
            editing_custom: false,
            custom_error: None,
            show_grid: false,
            #[cfg(test)]
            base_face: None,
        }
    }

    /// Draw the configuration bar, the display and the help section.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        // Salted by the host, so these ids never meet the Devices tab's; the
        // dock body's 12/8 padding, as every Run tab.
        let s = metrics(ui).s;
        let margin = egui::Margin::symmetric((12.0 * s).round() as i8, (8.0 * s).round() as i8);
        egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
            ui.push_id(Host::Standalone, |ui| self.standalone(ui, cx));
        });
    }

    fn standalone(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let pal = palette(ui);
        self.config_bar(ui, &mut cx.settings.bitmap, &pal);
        let geo = Geometry::from_settings(&cx.settings.bitmap);
        self.info_line(ui, &geo, &pal);
        ui.separator();

        egui::Panel::bottom("bitmap_help").frame(egui::Frame::NONE).show(ui, |ui| {
            egui::CollapsingHeader::new("How the bitmap display works").id_salt("bitmap_help_header").show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                    help(ui, &geo);
                });
            });
        });

        egui::CentralPanel::no_frame().show(ui, |ui| {
            self.refresh_texture(ui, cx, &geo);
            self.display(ui, cx, &geo, &pal);
        });
    }

    /// Unit size, display size and base address controls (written straight
    /// into the persisted settings), from the kit: dropdown chips, a toggle
    /// chip, small buttons and a text field.
    fn config_bar(&mut self, ui: &mut Ui, bm: &mut BitmapSettings, pal: &Palette) {
        let s = metrics(ui).s;
        chip_row(ui, |ui| {
            text::label_with_glyphs(ui, TypeRole::Ui, "Unit", pal.muted)
                .on_hover_text("Size of one unit (one memory word) in screen pixels: width × height.");
            size_menu(ui, "bm_unit_w", &mut bm.unit_width, &UNIT_SIZES, "Unit width in pixels");
            text::label_with_glyphs(ui, TypeRole::Ui, "×", pal.muted);
            size_menu(ui, "bm_unit_h", &mut bm.unit_height, &UNIT_SIZES, "Unit height in pixels");
            ui.add_space(6.0 * s);
            text::label_with_glyphs(ui, TypeRole::Ui, "Display", pal.muted)
                .on_hover_text("Size of the whole display in pixels. Units per row = display width ÷ unit width.");
            size_menu(ui, "bm_disp_w", &mut bm.display_width, &DISPLAY_SIZES, "Display width in pixels");
            text::label_with_glyphs(ui, TypeRole::Ui, "×", pal.muted);
            size_menu(ui, "bm_disp_h", &mut bm.display_height, &DISPLAY_SIZES, "Display height in pixels");
            ui.add_space(6.0 * s);
            text::label_with_glyphs(ui, TypeRole::Ui, "Base", pal.muted)
                .on_hover_text("Address of the top-left unit (0, 0).");
            // A custom address from the saved settings: show it in the box.
            self.sync_custom(bm);
            let label = self.base_label(bm);
            let editing = self.editing_custom;
            let (r, picked) = dropdown_chip(ui, "bm_base", &label, |ui| {
                let mut picked = None;
                for p in &BASE_PRESETS {
                    let is = bm.base_address == p.addr && !editing;
                    if menu::item(ui, MenuItem::new(p.label).check(is).tooltip(p.help)).clicked() {
                        picked = Some(Some(p.addr));
                    }
                }
                let custom = MenuItem::new("Custom address…").check(editing).tooltip("Type any word-aligned address");
                if menu::item(ui, custom).clicked() {
                    picked = Some(None);
                }
                if picked.is_some() {
                    ui.close();
                }
                picked
            });
            r.on_hover_text("Where in memory the display starts");
            match picked.flatten() {
                Some(Some(addr)) => self.choose_preset(bm, addr),
                Some(None) => self.choose_custom(bm),
                None => {}
            }
            if self.editing_custom {
                let state = if self.custom_error.is_some() { FieldState::Error } else { FieldState::Normal };
                let field = Field {
                    text: &mut self.custom_base,
                    id_salt: egui::Id::new("bm_custom_base"),
                    width: Some(metrics::text_w(ui, 96.0, true)),
                    hint: "0x10010000",
                    state,
                    role: TypeRole::Values,
                };
                let resp = text_field_h(ui, field, 24.0);
                if resp.changed() {
                    self.custom_error = None;
                }
                let entered = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let set =
                    small_button(ui, "Set", true).on_hover_text("Use this base address (or press Enter)").clicked();
                if entered || set {
                    self.submit_custom(bm);
                }
            }
            ui.add_space(6.0 * s);
            toggle_chip(ui, &mut self.show_grid, "Grid")
                .on_hover_text("Draw lines between units (when they are at least 4 pixels on screen)");
            if small_button(ui, "Defaults", true)
                .on_hover_text("Reset to MARS defaults: 8×8 units, 256×256 display, base 0x10010000")
                .clicked()
            {
                self.reset_defaults(bm);
            }
        });
        if let Some(err) = &self.custom_error {
            text::label_with_glyphs(ui, TypeRole::Ui, &format!("⚠ {err}"), pal.error);
        }
    }

    fn info_line(&self, ui: &mut Ui, geo: &Geometry, pal: &Palette) {
        ui.label(RichText::new(info_text(geo)).small().color(pal.muted))
            .on_hover_text("The memory range shown. Each unit is one 32-bit word, left to right, top to bottom.");
    }

    /// Rebuild the texture if memory or the layout changed.
    fn refresh_texture(&mut self, ui: &Ui, cx: &PanelCtx, geo: &Geometry) {
        let frame = ui.ctx().cumulative_frame_nr();
        if self.refreshed_frame == Some(frame) && self.texture.is_some() {
            return; // The other host refreshed it this frame.
        }
        self.refreshed_frame = Some(frame);
        let key = TextureKey::new(&cx.machine.mem, geo);
        if self.shown == Some(key) && self.texture.is_some() {
            return;
        }
        let now = ui.input(|i| i.time);
        let layout_changed = self.shown.map(|k| k.geometry) != Some(*geo);
        if cx.run.running && !layout_changed && self.texture.is_some() && now - self.last_build < RUNNING_REFRESH_SECS {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(RUNNING_REFRESH_SECS));
            return;
        }
        let max_side = ui.input(|i| i.max_texture_side).max(1);
        let size = [geo.cols as usize, geo.rows as usize];
        let image = if size[0] <= max_side && size[1] <= max_side {
            ColorImage::new(size, geometry::render_pixels(&cx.machine.mem, geo))
        } else {
            // Cannot happen with the offered sizes; show black rather than crash.
            ColorImage::filled([1, 1], Color32::BLACK)
        };
        match &mut self.texture {
            Some(t) => t.set(image, TextureOptions::NEAREST),
            None => self.texture = Some(ui.ctx().load_texture("bitmap-display", image, TextureOptions::NEAREST)),
        }
        self.shown = Some(key);
        self.last_build = now;
    }

    fn display(&self, ui: &mut Ui, cx: &PanelCtx, geo: &Geometry, pal: &Palette) {
        let (area, response) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let (pw, ph) = geo.pixel_size();
        let size = fit_size(area.size() - egui::vec2(8.0, 8.0), pw, ph);
        let rect = egui::Rect::from_center_size(area.center(), size);
        let painter = ui.painter_at(area);
        let border = ui.visuals().widgets.noninteractive.bg_stroke;
        if let Some(tex) = &self.texture {
            painter.image(
                tex.id(),
                rect,
                egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        painter.rect_stroke(rect.expand(1.0), 0.0, border, egui::StrokeKind::Outside);

        let unit_px = egui::vec2(rect.width() / geo.cols as f32, rect.height() / geo.rows as f32);
        if self.show_grid && unit_px.x >= 4.0 && unit_px.y >= 4.0 {
            let stroke = egui::Stroke::new(1.0, border.color.gamma_multiply(0.6));
            for c in 1..geo.cols {
                let x = rect.left() + c as f32 * unit_px.x;
                painter.vline(x, rect.y_range(), stroke);
            }
            for r in 1..geo.rows {
                let y = rect.top() + r as f32 * unit_px.y;
                painter.hline(rect.x_range(), y, stroke);
            }
        }

        if cx.machine.status == Status::Idle {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                IDLE_NOTE,
                egui::TextStyle::Small.resolve(ui.style()),
                pal.muted,
            );
        }

        let Some(pos) = response.hover_pos() else { return };
        let Some(hp) = hover_info(&cx.machine.mem, geo, rect, pos) else { return };
        hover_marks(ui, response, rect, geo, hp, pal.cur_bar);
    }
}

/// The unit under the pointer: the live hover line of the Devices tab and
/// the hover tooltip of both hosts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoverPixel {
    pub x: u32,
    pub y: u32,
    pub addr: u32,
    pub word: u32,
}

impl HoverPixel {
    /// The unit's colour (`0x00RRGGBB`).
    pub fn color(&self) -> Color32 {
        geometry::word_to_color(self.word)
    }

    /// `hover a pixel: (5,3) · 0x100100d4 · #F59E0B`.
    pub fn note(&self) -> String {
        let c = self.color();
        format!(
            "hover a pixel: ({},{}) · 0x{:08x} · #{:02X}{:02X}{:02X}",
            self.x,
            self.y,
            self.addr,
            c.r(),
            c.g(),
            c.b()
        )
    }
}

/// The unit shown at `pos` when the display of `geo` is painted in `rect`.
pub fn hover_info(mem: &Memory, geo: &Geometry, rect: egui::Rect, pos: egui::Pos2) -> Option<HoverPixel> {
    if !rect.contains(pos) || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return None;
    }
    let fx = (pos.x - rect.left()) / rect.width();
    let fy = (pos.y - rect.top()) / rect.height();
    let (x, y) = geo.unit_at_fraction(fx, fy)?;
    let addr = geo.unit_address(x, y);
    Some(HoverPixel { x, y, addr, word: mem.peek_u32(addr) })
}

/// The range line: `16 × 16 units = 256 words (1 KiB) · 0x10010000 – 0x100103ff (.data)`.
pub fn info_text(geo: &Geometry) -> String {
    let bytes = geo.byte_len();
    let size = if bytes >= 1024 { format!("{} KiB", bytes / 1024) } else { format!("{bytes} bytes") };
    format!(
        "{} × {} units = {} words ({size}) · 0x{:08x} – 0x{:08x} ({})",
        geo.cols,
        geo.rows,
        geo.unit_count(),
        geo.base,
        geo.last_address(),
        Segment::of(geo.base).name(),
    )
}

/// Outline the hovered unit and show its tooltip (unit, address, word, colour).
fn hover_marks(ui: &Ui, response: egui::Response, rect: egui::Rect, geo: &Geometry, hp: HoverPixel, mark: Color32) {
    let unit_px = egui::vec2(rect.width() / geo.cols as f32, rect.height() / geo.rows as f32);
    let cell = egui::Rect::from_min_size(
        egui::pos2(rect.left() + hp.x as f32 * unit_px.x, rect.top() + hp.y as f32 * unit_px.y),
        unit_px,
    );
    ui.painter().rect_stroke(cell, 0.0, egui::Stroke::new(1.5, mark), egui::StrokeKind::Outside);
    let border = ui.visuals().widgets.noninteractive.bg_stroke;
    let color = hp.color();
    response.on_hover_ui_at_pointer(|ui| {
        egui::Grid::new("bitmap_hover").num_columns(2).show(ui, |ui| {
            ui.label("Unit");
            ui.monospace(format!("({}, {})", hp.x, hp.y));
            ui.end_row();
            ui.label("Address");
            ui.monospace(format!("0x{:08x}", hp.addr));
            ui.end_row();
            ui.label("Word");
            ui.horizontal(|ui| {
                let (swatch, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
                ui.painter().rect_filled(swatch, 2.0, color);
                ui.painter().rect_stroke(swatch, 2.0, border, egui::StrokeKind::Outside);
                ui.monospace(format!("0x{:08x}", hp.word));
            });
            ui.end_row();
            ui.label("Colour");
            ui.monospace(format!("R {}  G {}  B {}", color.r(), color.g(), color.b()));
            ui.end_row();
        });
    });
}

/// The pieces the Devices tab draws (RC §7.3): the display in a given
/// rectangle, the settings grid, the base-address row and the Grid /
/// Defaults pair. They share the texture, the custom-address box and the
/// grid switch with the Bitmap tab.
impl BitmapPanel {
    /// The custom-address error (`0x10010002 is not word-aligned: …`), if any.
    pub fn custom_error(&self) -> Option<&str> {
        self.custom_error.as_deref()
    }

    /// Whether the custom-address box is open.
    pub fn editing_custom(&self) -> bool {
        self.editing_custom
    }

    /// Paint the display into `rect` (nearest filter, `frame` around it, the
    /// unit grid when on) and handle hovering: the hovered unit is outlined,
    /// gets the tooltip and is returned. The texture is refreshed at most
    /// once per frame, whichever host draws first.
    pub fn paint_display(
        &mut self,
        ui: &mut Ui,
        cx: &PanelCtx,
        rect: egui::Rect,
        frame: egui::Stroke,
    ) -> Option<HoverPixel> {
        let p = palette(ui);
        let geo = Geometry::from_settings(&cx.settings.bitmap);
        self.refresh_texture(ui, cx, &geo);
        let response = ui.interact(rect, ui.id().with("bitmap-display"), Sense::hover());
        let idle = cx.machine.status == Status::Idle;
        let painter = ui.painter();
        if idle {
            painter.rect_filled(rect, 0.0, p.raised);
        } else if let Some(tex) = &self.texture {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(tex.id(), rect, uv, Color32::WHITE);
        }
        let unit_px = egui::vec2(rect.width() / geo.cols as f32, rect.height() / geo.rows as f32);
        if self.show_grid && unit_px.x >= 4.0 && unit_px.y >= 4.0 {
            // `inset -1 -1 0 rgba(ink, .18)` (board DockRunTopDevicesConfig): a
            // see-through ink line shows on light and dark pixels alike.
            let stroke = egui::Stroke::new(1.0, p.ink.gamma_multiply(0.18));
            for c in 1..geo.cols {
                painter.vline(rect.left() + c as f32 * unit_px.x, rect.y_range(), stroke);
            }
            for r in 1..geo.rows {
                painter.hline(rect.x_range(), rect.top() + r as f32 * unit_px.y, stroke);
            }
        }
        painter.rect_stroke(rect, 0.0, frame, egui::StrokeKind::Outside);
        if idle {
            let format = text::format(ui, TypeRole::Micro, Color32::PLACEHOLDER);
            let wrap = TextWrapping::wrap_at_width((rect.width() - 16.0).max(1.0));
            let laid = text::layout_glyphs(ui.ctx(), &[(IDLE_NOTE, format)], wrap);
            let pos = rect.center() - laid.size() / 2.0;
            laid.paint(&ui.painter_at(rect), pos, p.muted);
            return None;
        }
        let hp = hover_info(&cx.machine.mem, &geo, rect, response.hover_pos()?)?;
        hover_marks(ui, response, rect, &geo, hp, p.label);
        Some(hp)
    }

    /// The settings grid of the Devices tab (RC §7.3 settings mode): `Unit`
    /// and `Display` size boxes, then the `Base` row. Values go straight into
    /// the persisted settings.
    pub fn config_controls(&mut self, ui: &mut Ui, bm: &mut BitmapSettings) {
        let s = metrics(ui).s;
        // The label column, wide enough for its labels in every theme (Phosphor sets them in Mono).
        let widest = ["Unit", "Display", "Base"].map(|l| {
            text::glyph_text(ui, TypeRole::Ui, l, Color32::PLACEHOLDER, TextWrapping::no_max_width()).size().x
        });
        let label_w = metrics::text_w(ui, 52.0, false).max(widest.into_iter().fold(0.0, f32::max) + 6.0 * s);
        let combo_w = metrics::text_w(ui, 62.0, true);
        let widths = (label_w, combo_w);
        size_row(
            ui,
            ("Unit", "Size of one unit (one memory word) in screen pixels: width × height."),
            [("bm_unit_w", "Unit width in pixels"), ("bm_unit_h", "Unit height in pixels")],
            [&mut bm.unit_width, &mut bm.unit_height],
            &UNIT_SIZES,
            widths,
        );
        size_row(
            ui,
            ("Display", "Size of the whole display in pixels. Units per row = display width ÷ unit width."),
            [("bm_disp_w", "Display width in pixels"), ("bm_disp_h", "Display height in pixels")],
            [&mut bm.display_width, &mut bm.display_height],
            &DISPLAY_SIZES,
            widths,
        );
        self.base_row(ui, bm, label_w, TypeRole::MonoSmall);
    }

    /// `Base [preset ▾]`, and while a custom address is edited the address
    /// box with `Set` and its error (the Bitmap tab's texts).
    pub fn base_row(&mut self, ui: &mut Ui, bm: &mut BitmapSettings, label_w: f32, role: TypeRole) {
        let p = palette(ui);
        let s = metrics(ui).s;
        self.sync_custom(bm);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            cell_label(ui, "Base", label_w, TypeRole::Ui).on_hover_text("Address of the top-left unit (0, 0).");
            let width = ui.available_width().max(40.0);
            let label = self.base_label(bm);
            let face =
                combo_face(ui, "bm_base", &label, width, role).on_hover_text("Where in memory the display starts");
            #[cfg(test)]
            {
                self.base_face = Some(face.rect);
            }
            self.base_menu(ui, &face, bm, width);
        });
        if self.editing_custom {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0 * s;
                ui.add_space((label_w - 4.0 * s).max(0.0));
                let state = if self.custom_error.is_some() { FieldState::Error } else { FieldState::Normal };
                let field = Field {
                    text: &mut self.custom_base,
                    id_salt: egui::Id::new("bm_custom_base"),
                    width: Some(metrics::text_w(ui, 96.0, true)),
                    hint: "0x10010000",
                    state,
                    role: TypeRole::MonoSmall,
                };
                let resp = text_field_h(ui, field, 22.0);
                if resp.changed() {
                    self.custom_error = None;
                }
                let entered = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let set = chip_with(ui, "Set", ChipKind::Outline, true)
                    .on_hover_text("Use this base address (or press Enter)")
                    .clicked();
                if entered || set {
                    self.submit_custom(bm);
                }
            });
        }
        if let Some(err) = &self.custom_error {
            let wrap = TextWrapping::wrap_at_width(ui.available_width().max(1.0));
            let laid = text::layout_glyphs(ui.ctx(), &[(&format!("⚠ {err}"), micro(ui, 15.0))], wrap);
            let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
            laid.paint(ui.painter(), rect.min, p.error);
        }
    }

    /// The base-address menu under `face`: the presets with ✓ on the
    /// current one and `Custom address…`; the hovered preset's help shows in
    /// a card under the menu.
    fn base_menu(&mut self, ui: &Ui, face: &egui::Response, bm: &mut BitmapSettings, width: f32) {
        let p = palette(ui);
        let current = (!self.editing_custom).then_some(bm.base_address);
        let mut hovered_help: Option<&'static str> = None;
        let mut picked: Option<Option<u32>> = None;
        let shown = Popup::menu(face)
            .frame(menu::menu_frame(&p).inner_margin(egui::Margin::symmetric(0, 2)))
            .width(width)
            .show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.set_min_width(width - 4.0);
                for preset in &BASE_PRESETS {
                    let on = current == Some(preset.addr);
                    let row = preset_row(ui, preset.label, on, TypeRole::MonoSmall);
                    if row.hovered() {
                        hovered_help = Some(preset.help);
                    }
                    if row.clicked() {
                        picked = Some(Some(preset.addr));
                    }
                }
                let row = preset_row(ui, "Custom address…", self.editing_custom, TypeRole::SmallButton)
                    .on_hover_text("Type any word-aligned address");
                if row.clicked() {
                    picked = Some(None);
                }
            });
        match picked {
            Some(Some(addr)) => self.choose_preset(bm, addr),
            Some(None) => self.choose_custom(bm),
            None => {}
        }
        let (Some(shown), Some(help)) = (shown, hovered_help) else { return };
        let at = shown.response.rect.left_bottom() + egui::vec2(0.0, 4.0);
        egui::Area::new(face.id.with("bm_base_help"))
            .order(egui::Order::Tooltip)
            .fixed_pos(at)
            .interactable(false)
            .show(ui.ctx(), |ui| {
                let s = metrics(ui).s;
                egui::Frame::new()
                    .fill(p.screen)
                    .inner_margin(egui::Margin::symmetric((8.0 * s) as i8, (4.0 * s) as i8))
                    .show(ui, |ui| {
                        ui.set_max_width(width - 16.0 * s);
                        let wrap = TextWrapping::wrap_at_width(width - 16.0 * s);
                        let laid = text::layout_glyphs(ui.ctx(), &[(help, micro(ui, 15.0))], wrap);
                        let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
                        laid.paint(ui.painter(), rect.min, p.screen_fg);
                    });
            });
    }

    /// `Grid` (on: ink fill) and `Defaults` (RC §7.3 settings mode).
    pub fn grid_and_defaults(&mut self, ui: &mut Ui, bm: &mut BitmapSettings) {
        let s = metrics(ui).s;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * s;
            let kind = if self.show_grid { ChipKind::Selected } else { ChipKind::Outline };
            if chip_with(ui, "Grid", kind, true)
                .on_hover_text("Draw lines between units (when they are at least 4 pixels on screen)")
                .clicked()
            {
                self.show_grid = !self.show_grid;
            }
            if chip_with(ui, "Defaults", ChipKind::Outline, true)
                .on_hover_text("Reset to MARS defaults: 8×8 units, 256×256 display, base 0x10010000")
                .clicked()
            {
                self.reset_defaults(bm);
            }
        });
    }

    /// Open the custom-address box for a saved address that is no preset.
    fn sync_custom(&mut self, bm: &BitmapSettings) {
        if preset_for(bm.base_address).is_none() && !self.editing_custom {
            self.editing_custom = true;
            self.custom_base = format!("0x{:08x}", bm.base_address);
        }
    }

    /// The base combo's text: the preset's label or `Custom 0x…`.
    fn base_label(&self, bm: &BitmapSettings) -> String {
        match preset_for(bm.base_address) {
            Some(p) if !self.editing_custom => p.label.to_string(),
            _ => format!("Custom 0x{:08x}", bm.base_address),
        }
    }

    /// Move the display to a preset address.
    pub fn choose_preset(&mut self, bm: &mut BitmapSettings, addr: u32) {
        bm.base_address = addr;
        self.editing_custom = false;
        self.custom_error = None;
    }

    /// Open the custom-address box with the current address.
    fn choose_custom(&mut self, bm: &BitmapSettings) {
        self.editing_custom = true;
        self.custom_base = format!("0x{:08x}", bm.base_address);
    }

    /// Use the typed custom address, or show why it cannot be used.
    fn submit_custom(&mut self, bm: &mut BitmapSettings) {
        match parse_base_address(&self.custom_base) {
            Ok(addr) => {
                bm.base_address = addr;
                self.custom_error = None;
                self.custom_base = format!("0x{addr:08x}");
            }
            Err(e) => self.custom_error = Some(e),
        }
    }

    /// Switch the unit grid (tests and shots).
    #[cfg(test)]
    pub fn set_grid(&mut self, on: bool) {
        self.show_grid = on;
    }

    /// Type `typed` into the custom-address box and press Set (tests and shots).
    #[cfg(test)]
    pub fn submit_custom_text(&mut self, bm: &mut BitmapSettings, typed: &str) {
        self.choose_custom(bm);
        self.custom_base = typed.to_owned();
        self.submit_custom(bm);
    }

    /// The MARS defaults (8×8 units, 256×256 display, base 0x10010000).
    fn reset_defaults(&mut self, bm: &mut BitmapSettings) {
        *bm = BitmapSettings::default();
        self.editing_custom = false;
        self.custom_error = None;
    }
}

/// The note of an idle display.
const IDLE_NOTE: &str = "Assemble and run a program that stores colours here";

/// Micro (Sans 11) text with a `line` px line height.
fn micro(ui: &Ui, line: f32) -> TextFormat {
    let format = text::format(ui, TypeRole::Micro, Color32::PLACEHOLDER);
    TextFormat { line_height: Some(line / 11.0 * format.font_id.size), ..format }
}

/// A label in a fixed-width cell, vertically centred in the row.
fn cell_label(ui: &mut Ui, label: &str, width: f32, role: TypeRole) -> egui::Response {
    let p = palette(ui);
    let laid = text::glyph_text(ui, role, label, Color32::PLACEHOLDER, TextWrapping::truncate_at_width(width));
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, laid.size().y), Sense::hover());
    laid.paint(ui.painter(), rect.min, p.ink);
    response
}

/// A combo box face (RC §7.3): Mono text and a caret in a 1 px `ink` box
/// (`field` fill, 2 px `accent` and ▴ while its menu is open), `width` wide.
fn combo_face(ui: &mut Ui, id_salt: &str, label: &str, width: f32, role: TypeRole) -> egui::Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    ui.push_id(id_salt, |ui| {
        let pad = egui::vec2(6.0 * s, 2.0 * s);
        let format = text::format(ui, role, Color32::PLACEHOLDER);
        let shown = format!("{label} ▾");
        let room = (width - 2.0 * pad.x).max(1.0);
        let mut laid = text::layout_glyphs(ui.ctx(), &[(&shown, format)], TextWrapping::truncate_at_width(room));
        let height = laid.size().y + 2.0 * pad.y + 2.0;
        let (rect, response) = ui.allocate_exact_size(egui::vec2(width, height), Sense::click());
        let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));
        if ui.is_rect_visible(rect) {
            let (fill, stroke) = if open {
                (p.field, egui::Stroke::new(2.0, p.accent))
            } else if response.hovered() {
                (p.btn_hover, egui::Stroke::new(1.0, p.ink))
            } else {
                (p.panel, egui::Stroke::new(1.0, p.ink))
            };
            ui.painter().rect(rect, CornerRadius::same(p.btn_radius), fill, stroke, egui::StrokeKind::Inside);
            if open {
                for icon in &mut laid.icons {
                    if icon.1 == Icon::CaretDown {
                        icon.1 = Icon::CaretUp;
                    }
                }
            }
            let pos = egui::pos2(rect.left() + pad.x, rect.center().y - laid.size().y / 2.0);
            laid.paint(&ui.painter_at(rect), pos, p.ink);
            focus::ring(ui, &response);
        }
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    })
    .inner
}

/// One row of the settings grid: `label`, a width box, `×`, a height box
/// (`widths` = the label and box widths).
fn size_row(
    ui: &mut Ui,
    (label, tip): (&str, &str),
    boxes: [(&str, &str); 2],
    [w, h]: [&mut u32; 2],
    options: &[u32],
    (label_w, combo_w): (f32, f32),
) {
    let s = metrics(ui).s;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        cell_label(ui, label, label_w, TypeRole::Ui).on_hover_text(tip);
        size_box(ui, boxes[0].0, w, options, combo_w, boxes[0].1);
        let p = palette(ui);
        let font = text::font(ui, TypeRole::Ui);
        let row = ui.ctx().fonts_mut(|f| f.row_height(&font));
        let (x_rect, _) = ui.allocate_exact_size(egui::vec2(12.0 * s, row), Sense::hover());
        ui.painter().text(x_rect.center(), egui::Align2::CENTER_CENTER, "×", font, p.muted);
        size_box(ui, boxes[1].0, h, options, combo_w, boxes[1].1);
    });
}

/// A size box: `16 ▾` opening a menu of `options` (pixels). Values not in
/// the list (e.g. from an old settings file) are shown as-is until changed.
fn size_box(ui: &mut Ui, id: &str, value: &mut u32, options: &[u32], width: f32, tooltip: &str) {
    let face = combo_face(ui, id, &value.to_string(), width, TypeRole::CodeHint).on_hover_text(tooltip);
    let p = palette(ui);
    Popup::menu(&face).frame(menu::menu_frame(&p)).width(width).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for &o in options {
            let label = o.to_string();
            if menu::item(ui, MenuItem::new(&label).check(*value == o).sub(true)).clicked() {
                *value = o;
            }
        }
    });
}

/// One row of the base menu: ✓ on the current entry (`field` fill), the
/// hovered row in `accent` with `on_accent` text; Mono for addresses.
fn preset_row(ui: &mut Ui, label: &str, on: bool, role: TypeRole) -> egui::Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let format = text::format(ui, role, Color32::PLACEHOLDER);
    let row_h = 19.0 / 11.5 * format.font_id.size;
    let mark_w = ui.ctx().fonts_mut(|f| f.glyph_width(&format.font_id, '0')) * 2.0;
    let width = ui.available_width().max(1.0);
    let room = (width - 16.0 * s - mark_w).max(1.0);
    let laid = text::layout_glyphs(ui.ctx(), &[(label, format)], TextWrapping::truncate_at_width(room));
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, row_h.max(laid.size().y)), Sense::click());
    if ui.is_rect_visible(rect) {
        let hot = response.hovered() || response.has_focus();
        let (fill, ink) = if hot {
            (p.accent, p.on_accent)
        } else if on {
            (p.field, p.ink)
        } else {
            (Color32::TRANSPARENT, p.ink)
        };
        ui.painter().rect_filled(rect, 0.0, fill);
        let left = rect.left() + 8.0 * s;
        if on {
            let side = 0.8 * laid.size().y.min(row_h);
            let mark =
                egui::Rect::from_center_size(egui::pos2(left + side / 2.0, rect.center().y), egui::vec2(side, side));
            icons::paint(ui.painter(), mark, Icon::Check, ink);
        }
        laid.paint(ui.painter(), egui::pos2(left + mark_w, rect.center().y - laid.size().y / 2.0), ink);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A dropdown chip choosing one of `options` (pixels). Values not in the
/// list (e.g. from an old settings file) are shown as-is until changed.
fn size_menu(ui: &mut Ui, id: &str, value: &mut u32, options: &[u32], tooltip: &str) {
    let current = *value;
    let (r, picked) = dropdown_chip(ui, id, &current.to_string(), |ui| {
        let mut picked = None;
        for &o in options {
            if menu::item(ui, MenuItem::new(&o.to_string()).check(o == current)).clicked() {
                picked = Some(o);
                ui.close();
            }
        }
        picked
    });
    r.on_hover_text(tooltip);
    if let Some(Some(o)) = picked {
        *value = o;
    }
}

/// The collapsible explanation under the display.
fn help(ui: &mut Ui, geo: &Geometry) {
    let intro = format!(
        "Every unit is one 32-bit word of memory holding a colour `0x00RRGGBB` (red, green, blue: \
         0–255 each; the top byte is ignored). Units are laid out left to right, then top to \
         bottom, so unit (x, y) is the word at **base + 4 × (y × {} + x)**. Store a word with `sw` \
         and the display updates.",
        geo.cols
    );
    ui.label(inline_job(ui, &intro, egui::TextStyle::Body));
    ui.add_space(4.0);
    ui.label("Example (default settings: 32 units per row):");
    code_block(ui, EXAMPLE, true);
    let tip = "Tip: reserve the pixels first in .data, e.g. `display: .space 4096` for 32 × 32 units, \
               so nothing else is stored there. Hover over a unit to see its address and value.";
    ui.label(inline_job(ui, tip, egui::TextStyle::Small));
}

/// Dock hooks (PLAN §3 C18): defaults until the owning package fills them.
impl BitmapPanel {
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
    use crate::panels::reference::test_support::Harness;
    use mips_core::layout::{DATA_BASE, MMIO_BASE};

    fn draw(p: &mut BitmapPanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
        move |ui, cx| p.ui(ui, cx)
    }

    #[test]
    fn texture_is_rebuilt_only_when_memory_or_layout_changes() {
        let mut h = Harness::new();
        let mut p = BitmapPanel::new();
        h.frames(1, draw(&mut p));
        assert_eq!(p.texture.as_ref().map(|t| t.size()), Some([32, 32]));
        let built = p.last_build;
        h.frames(2, draw(&mut p));
        assert_eq!(p.last_build, built, "nothing changed, so no rebuild");
        h.machine.mem.poke_u32(DATA_BASE, 0x00ff_0000);
        h.frames(1, draw(&mut p));
        assert!(p.last_build > built, "a store must refresh the image");
        h.settings.bitmap = BitmapSettings {
            unit_width: 1,
            unit_height: 2,
            display_width: 1024,
            display_height: 512,
            base_address: DATA_BASE,
        };
        h.frames(1, draw(&mut p));
        assert_eq!(p.texture.as_ref().map(|t| t.size()), Some([1024, 256]));
    }

    #[test]
    fn running_programs_refresh_at_a_limited_rate() {
        let mut h = Harness::new();
        let mut p = BitmapPanel::new();
        h.run.running = true;
        h.frames(1, draw(&mut p));
        let built = p.last_build;
        h.machine.mem.poke_u32(DATA_BASE, 1);
        h.frames(1, draw(&mut p)); // 1/60 s later: too soon
        assert_eq!(p.last_build, built);
        h.frames(3, draw(&mut p));
        assert!(p.last_build > built);
    }

    #[test]
    fn custom_base_from_settings_opens_the_address_box() {
        let mut h = Harness::new();
        let mut p = BitmapPanel::new();
        h.settings.bitmap.base_address = 0x1001_0400;
        h.frames(1, draw(&mut p));
        assert!(p.editing_custom);
        assert_eq!(p.custom_base, "0x10010400");
        assert_eq!(p.shown.map(|k| k.geometry.base), Some(0x1001_0400));
    }

    #[test]
    fn device_registers_are_watched_when_displayed() {
        let mut h = Harness::new();
        let mut p = BitmapPanel::new();
        h.settings.bitmap.base_address = MMIO_BASE;
        h.frames(1, draw(&mut p));
        assert!(p.shown.is_some_and(|k| k.devices.is_some()));
        h.settings.bitmap.base_address = DATA_BASE;
        h.frames(1, draw(&mut p));
        assert!(p.shown.is_some_and(|k| k.devices.is_none()));
    }

    #[test]
    fn hover_grid_and_tiny_layouts_do_not_panic() {
        let mut h = Harness::new();
        let mut p = BitmapPanel::new();
        p.show_grid = true;
        h.machine.status = Status::Ready;
        h.machine.mem.poke_u32(DATA_BASE + 4 * 33, 0x0012_3456);
        for size in [egui::vec2(1000.0, 700.0), egui::vec2(120.0, 90.0), egui::vec2(10.0, 10.0)] {
            h.screen = size;
            let center = egui::pos2(size.x / 2.0, size.y / 2.0);
            h.frame(vec![egui::Event::PointerMoved(center)], draw(&mut p));
            h.frames(2, draw(&mut p));
        }
    }
}
