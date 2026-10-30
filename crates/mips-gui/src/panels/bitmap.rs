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
use super::reference::markdown::inline_job;
use super::reference::widgets::code_block;
use crate::panels::TabBadge;
use crate::settings::BitmapSettings;
use crate::theme::{Palette, palette};
use eframe::egui::{self, Color32, ColorImage, RichText, Sense, TextureHandle, TextureOptions, Ui};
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
    /// Text of the custom base-address box.
    custom_base: String,
    /// The custom base-address box is open.
    editing_custom: bool,
    custom_error: Option<String>,
    show_grid: bool,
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
            custom_base: String::new(),
            editing_custom: false,
            custom_error: None,
            show_grid: false,
        }
    }

    /// Draw the configuration bar, the display and the help section.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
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
    /// into the persisted settings).
    fn config_bar(&mut self, ui: &mut Ui, bm: &mut BitmapSettings, pal: &Palette) {
        ui.horizontal_wrapped(|ui| {
            ui.label("Unit").on_hover_text("Size of one unit (one memory word) in screen pixels: width × height.");
            size_combo(ui, "bm_unit_w", &mut bm.unit_width, &UNIT_SIZES, "Unit width in pixels");
            ui.label("×");
            size_combo(ui, "bm_unit_h", &mut bm.unit_height, &UNIT_SIZES, "Unit height in pixels");
            ui.separator();
            ui.label("Display")
                .on_hover_text("Size of the whole display in pixels. Units per row = display width ÷ unit width.");
            size_combo(ui, "bm_disp_w", &mut bm.display_width, &DISPLAY_SIZES, "Display width in pixels");
            ui.label("×");
            size_combo(ui, "bm_disp_h", &mut bm.display_height, &DISPLAY_SIZES, "Display height in pixels");
            ui.separator();
            ui.label("Base").on_hover_text("Address of the top-left unit (0, 0).");
            if preset_for(bm.base_address).is_none() && !self.editing_custom {
                // A custom address from the saved settings: show it in the box.
                self.editing_custom = true;
                self.custom_base = format!("0x{:08x}", bm.base_address);
            }
            let selected = match preset_for(bm.base_address) {
                Some(p) if !self.editing_custom => p.label.to_string(),
                _ => format!("Custom 0x{:08x}", bm.base_address),
            };
            egui::ComboBox::from_id_salt("bm_base")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for p in &BASE_PRESETS {
                        let is = bm.base_address == p.addr && !self.editing_custom;
                        if ui.selectable_label(is, p.label).on_hover_text(p.help).clicked() {
                            bm.base_address = p.addr;
                            self.editing_custom = false;
                            self.custom_error = None;
                        }
                    }
                    if ui
                        .selectable_label(self.editing_custom, "Custom address…")
                        .on_hover_text("Type any word-aligned address")
                        .clicked()
                    {
                        self.editing_custom = true;
                        self.custom_base = format!("0x{:08x}", bm.base_address);
                    }
                })
                .response
                .on_hover_text("Where in memory the display starts");
            if self.editing_custom {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.custom_base)
                        .font(egui::TextStyle::Monospace)
                        .desired_width(96.0)
                        .hint_text("0x10010000"),
                );
                if resp.changed() {
                    self.custom_error = None;
                }
                let entered = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let set = ui.small_button("Set").on_hover_text("Use this base address (or press Enter)").clicked();
                if entered || set {
                    match parse_base_address(&self.custom_base) {
                        Ok(addr) => {
                            bm.base_address = addr;
                            self.custom_error = None;
                            self.custom_base = format!("0x{addr:08x}");
                        }
                        Err(e) => self.custom_error = Some(e),
                    }
                }
            }
            ui.separator();
            ui.toggle_value(&mut self.show_grid, "Grid")
                .on_hover_text("Draw lines between units (when they are at least 4 pixels on screen)");
            if ui
                .small_button("Defaults")
                .on_hover_text("Reset to MARS defaults: 8×8 units, 256×256 display, base 0x10010000")
                .clicked()
            {
                *bm = BitmapSettings::default();
                self.editing_custom = false;
                self.custom_error = None;
            }
        });
        if let Some(err) = &self.custom_error {
            ui.label(RichText::new(format!("⚠ {err}")).color(pal.error));
        }
    }

    fn info_line(&self, ui: &mut Ui, geo: &Geometry, pal: &Palette) {
        let bytes = geo.byte_len();
        let size = if bytes >= 1024 { format!("{} KiB", bytes / 1024) } else { format!("{bytes} bytes") };
        ui.label(
            RichText::new(format!(
                "{} × {} units = {} words ({size}) · 0x{:08x} – 0x{:08x} ({})",
                geo.cols,
                geo.rows,
                geo.unit_count(),
                geo.base,
                geo.last_address(),
                Segment::of(geo.base).name(),
            ))
            .small()
            .color(pal.muted),
        )
        .on_hover_text("The memory range shown. Each unit is one 32-bit word, left to right, top to bottom.");
    }

    /// Rebuild the texture if memory or the layout changed.
    fn refresh_texture(&mut self, ui: &Ui, cx: &PanelCtx, geo: &Geometry) {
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
                "Assemble and run a program that stores colours here",
                egui::TextStyle::Small.resolve(ui.style()),
                pal.muted,
            );
        }

        let Some(pos) = response.hover_pos() else { return };
        if !rect.contains(pos) || size.x <= 0.0 || size.y <= 0.0 {
            return;
        }
        let fx = (pos.x - rect.left()) / rect.width();
        let fy = (pos.y - rect.top()) / rect.height();
        let Some((x, y)) = geo.unit_at_fraction(fx, fy) else { return };
        let addr = geo.unit_address(x, y);
        let word = cx.machine.mem.peek_u32(addr);
        let color = geometry::word_to_color(word);
        let cell = egui::Rect::from_min_size(
            egui::pos2(rect.left() + x as f32 * unit_px.x, rect.top() + y as f32 * unit_px.y),
            unit_px,
        );
        painter.rect_stroke(cell, 0.0, egui::Stroke::new(1.5, pal.pc_marker), egui::StrokeKind::Outside);
        response.on_hover_ui_at_pointer(|ui| {
            egui::Grid::new("bitmap_hover").num_columns(2).show(ui, |ui| {
                ui.label("Unit");
                ui.monospace(format!("({x}, {y})"));
                ui.end_row();
                ui.label("Address");
                ui.monospace(format!("0x{addr:08x}"));
                ui.end_row();
                ui.label("Word");
                ui.horizontal(|ui| {
                    let (swatch, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), Sense::hover());
                    ui.painter().rect_filled(swatch, 2.0, color);
                    ui.painter().rect_stroke(swatch, 2.0, border, egui::StrokeKind::Outside);
                    ui.monospace(format!("0x{word:08x}"));
                });
                ui.end_row();
                ui.label("Colour");
                ui.monospace(format!("R {}  G {}  B {}", color.r(), color.g(), color.b()));
                ui.end_row();
            });
        });
    }
}

/// A combo box choosing one of `options` (pixels). Values not in the list
/// (e.g. from an old settings file) are shown as-is until changed.
fn size_combo(ui: &mut Ui, id: &str, value: &mut u32, options: &[u32], tooltip: &str) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.to_string())
        .width(56.0)
        .show_ui(ui, |ui| {
            for &o in options {
                ui.selectable_value(value, o, o.to_string());
            }
        })
        .response
        .on_hover_text(tooltip);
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
