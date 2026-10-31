//! Menu rows and frames: the app menu, More ▾, the Speed menu and context menus (SS §3.13, WN §3).
//!
//! A row is 28 px high (sub-rows 24, × chrome scale): left padding 14 (sub-rows
//! 36), a 14 px check column (painted ✓ or ☐ in `accent`), the label in the
//! MenuItem / MenuSubItem role, the shortcut right-aligned in the MenuKey role
//! (`faint`, `muted` on the hot fill), a painted ▸ for submenus, and 14 px
//! right padding. Hovered, focused and `hot` rows sit on `field`. Disabled
//! rows are greyed, not hidden, take the hot fill under the pointer too and
//! still explain themselves on hover. A rule
//! is a 1 px `cell_border` line on the row's top edge.

use super::button::allocate;
use super::text::{self, GlyphText};
use super::{Icon, TypeRole, icons, metrics};
use crate::theme::{Palette, palette, palette_ctx};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Color32, Margin, Popup, Rect, Response, Sense, Stroke, Ui, WidgetInfo, WidgetType, pos2, vec2,
};

/// The frame of a menu panel.
pub fn menu_frame(p: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.panel)
        .stroke(p.frame)
        .corner_radius(p.radius)
        .shadow(p.shadow_menu)
        .inner_margin(Margin::symmetric(0, 4))
}

/// The frame of a context menu.
pub fn context_frame(p: &Palette) -> egui::Frame {
    egui::Frame::new()
        .fill(p.panel)
        .stroke(p.frame)
        .corner_radius(p.radius)
        .shadow(p.shadow_context)
        .inner_margin(Margin::symmetric(0, 4))
}

/// One menu row, built with the setters below.
#[derive(Clone, Copy, Debug)]
pub struct MenuItem<'a> {
    pub label: &'a str,
    pub key: Option<&'a str>,
    pub check: Option<bool>,
    pub enabled: bool,
    pub sub: bool,
    pub submenu: bool,
    pub rule_above: bool,
    pub hot: bool,
    pub tooltip: Option<&'a str>,
    pub disabled_tooltip: Option<&'a str>,
}

impl<'a> MenuItem<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            key: None,
            check: None,
            enabled: true,
            sub: false,
            submenu: false,
            rule_above: false,
            hot: false,
            tooltip: None,
            disabled_tooltip: None,
        }
    }

    pub fn key(self, k: &'a str) -> Self {
        Self { key: Some(k), ..self }
    }

    pub fn check(self, c: bool) -> Self {
        Self { check: Some(c), ..self }
    }

    pub fn enabled(self, e: bool) -> Self {
        Self { enabled: e, ..self }
    }

    /// A sub-item row (indented, smaller). Named after the field, as every setter is.
    #[allow(clippy::should_implement_trait)]
    pub fn sub(self, s: bool) -> Self {
        Self { sub: s, ..self }
    }

    pub fn submenu(self, s: bool) -> Self {
        Self { submenu: s, ..self }
    }

    pub fn rule_above(self, r: bool) -> Self {
        Self { rule_above: r, ..self }
    }

    pub fn hot(self, h: bool) -> Self {
        Self { hot: h, ..self }
    }

    pub fn tooltip(self, t: &'a str) -> Self {
        Self { tooltip: Some(t), ..self }
    }

    pub fn disabled_tooltip(self, t: &'a str) -> Self {
        Self { disabled_tooltip: Some(t), ..self }
    }
}

/// The width of a full-width menu part whose content needs `natural`: the
/// ui's width, but never less than `natural`. In a sizing pass (a popup's
/// first frame, when egui measures it) only `natural`, so a menu is as wide as
/// its widest row or its minimum width (WN §3), not as wide as the room egui
/// offers while measuring.
pub fn fill_width(ui: &Ui, natural: f32) -> f32 {
    if ui.is_sizing_pass() { natural } else { ui.available_width().max(natural) }
}

/// Horizontal geometry of a row (px, × chrome scale).
struct RowGeometry {
    pad_left: f32,
    pad_right: f32,
    check_w: f32,
    gap: f32,
    key_gap: f32,
    arrow_w: f32,
}

fn geometry(s: f32, sub: bool) -> RowGeometry {
    RowGeometry {
        pad_left: if sub { 36.0 } else { 14.0 } * s,
        pad_right: 14.0 * s,
        check_w: 14.0 * s,
        gap: 8.0 * s,
        key_gap: 24.0 * s,
        arrow_w: 14.0 * s,
    }
}

/// The colours of a row's label and shortcut.
pub fn row_colors(p: &Palette, enabled: bool, hot: bool) -> (Color32, Color32) {
    if !enabled {
        (p.disabled, p.disabled)
    } else if hot {
        // faint lives on panel and canvas only; the hot fill takes muted.
        (p.ink, p.muted)
    } else {
        (p.ink, p.faint)
    }
}

/// Draw one menu row.
pub fn item(ui: &mut Ui, item: MenuItem<'_>) -> Response {
    let p = palette(ui);
    let m = metrics(ui);
    let g = geometry(m.s, item.sub);
    let height = if item.sub { m.menu_sub_row_h } else { m.menu_row_h };
    let role = if item.sub { TypeRole::MenuSubItem } else { TypeRole::MenuItem };
    let key = item
        .key
        .filter(|k| !k.is_empty())
        .map(|k| text::glyph_text(ui, TypeRole::MenuKey, k, Color32::PLACEHOLDER, TextWrapping::no_max_width()));
    let key_w = key.as_ref().map_or(0.0, |k| g.key_gap + k.size().x);
    let arrow_w = if item.submenu { g.arrow_w } else { 0.0 };
    let fixed = g.pad_left + g.check_w + g.gap + key_w + arrow_w + g.pad_right;
    let full = text::glyph_text(ui, role, item.label, Color32::PLACEHOLDER, TextWrapping::no_max_width());
    // A row is as wide as its ui (a menu column, or the popup egui measured in
    // its sizing pass from the rows' natural widths), and its label is cut
    // with "…" when that is too narrow (the full label is then its tooltip).
    let width = if ui.is_sizing_pass() { fixed + full.size().x } else { ui.available_width().max(fixed) };
    let room = (width - fixed).max(1.0);
    let cut = full.size().x > room + 0.5;
    let label: GlyphText = if cut {
        text::glyph_text(ui, role, item.label, Color32::PLACEHOLDER, TextWrapping::truncate_at_width(room))
    } else {
        full
    };

    let (rect, response) = allocate(ui, vec2(width, height), item.enabled, Sense::click());
    let label_text = item.label.to_owned();
    let (enabled, check) = (item.enabled, item.check);
    response.widget_info(|| match check {
        Some(on) => WidgetInfo::selected(WidgetType::Checkbox, enabled, on, &label_text),
        None => WidgetInfo::labeled(WidgetType::Button, enabled, &label_text),
    });
    if ui.is_rect_visible(rect) {
        // A greyed row under the pointer gets the hot fill too (R60): it still
        // explains itself on hover. Its text stays greyed.
        let hot = item.hot || response.contains_pointer() || (item.enabled && response.has_focus());
        let painter = ui.painter();
        if hot {
            painter.rect_filled(rect, 0.0, p.field);
        }
        if item.rule_above {
            painter.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, p.cell_border));
        }
        let (fg, key_color) = row_colors(&p, item.enabled, hot);
        let cy = rect.center().y;
        let check_rect =
            Rect::from_center_size(pos2(rect.left() + g.pad_left + g.check_w / 2.0, cy), vec2(10.0, 10.0) * m.s);
        let check_color = if item.enabled { p.accent } else { p.disabled };
        match item.check {
            Some(true) => icons::paint(painter, check_rect, Icon::Check, check_color),
            Some(false) => icons::paint(painter, check_rect, Icon::Box, check_color),
            None => {}
        }
        let x = rect.left() + g.pad_left + g.check_w + g.gap;
        label.paint(painter, pos2(x, cy - label.size().y / 2.0), fg);
        let mut right = rect.right() - g.pad_right;
        if item.submenu {
            let arrow = Rect::from_center_size(pos2(right - g.arrow_w / 2.0, cy), vec2(8.0, 8.0) * m.s);
            icons::paint(painter, arrow, Icon::CaretRight, key_color);
            right -= g.arrow_w;
        }
        if let Some(key) = &key {
            key.paint(painter, pos2(right - key.size().x, cy - key.size().y / 2.0), key_color);
        }
    }
    let mut response = response;
    let full_label = cut.then_some(item.label);
    if item.enabled {
        if let Some(tip) = item.tooltip.or(full_label) {
            response = response.on_hover_text(tip);
        }
    } else if let Some(tip) = item.disabled_tooltip.or(item.tooltip).or(full_label) {
        response = response.on_disabled_hover_text(tip);
    }
    response
}

/// A menu's title line: mono 12 `faint`, cut with "…", padding 4 12 6, and a
/// 1 px `cell_border` rule below.
pub fn title(ui: &mut Ui, text: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = Margin { left: (12.0 * s) as i8, right: (12.0 * s) as i8, top: (4.0 * s) as i8, bottom: (6.0 * s) as i8 };
    let pad_x = f32::from(pad.left) + f32::from(pad.right);
    // The title never widens the menu: it is cut to the rows' width.
    let width = fill_width(ui, pad_x);
    let room = (width - pad_x).max(1.0);
    let laid = text::glyph_text(ui, TypeRole::Key, text, Color32::PLACEHOLDER, TextWrapping::truncate_at_width(room));
    let height = laid.size().y + f32::from(pad.top) + f32::from(pad.bottom) + 1.0;
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), pos2(rect.left() + f32::from(pad.left), rect.top() + f32::from(pad.top)), p.faint);
        ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.cell_border));
    }
}

/// A group title inside a menu (`MenuGroup` role, `label` colour, padding 0 14 6).
pub fn group_title(ui: &mut Ui, text: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let laid = text::glyph_text(ui, TypeRole::MenuGroup, text, Color32::PLACEHOLDER, TextWrapping::no_max_width());
    let pad_x = 14.0 * s;
    let width = fill_width(ui, laid.size().x + 2.0 * pad_x);
    let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 6.0 * s), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), pos2(rect.left() + pad_x, rect.top()), p.label);
    }
}

/// A rule between menu groups: a 1 px `cell_border` line.
pub fn rule(ui: &mut Ui) {
    let p = palette(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(fill_width(ui, 0.0), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, p.cell_border));
}

/// A context menu on `response`, at least `min_width` wide, in the kit's
/// context frame with rows packed edge to edge.
pub fn context_menu(response: &Response, min_width: f32, add: impl FnOnce(&mut Ui)) {
    let p = palette_ctx(&response.ctx);
    Popup::context_menu(response).frame(context_frame(&p)).show(|ui| {
        ui.set_min_width(min_width);
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, PHOSPHOR};

    #[test]
    fn faint_keys_turn_muted_on_the_hot_fill() {
        for p in [LIGHT, DARK, PHOSPHOR] {
            assert_eq!(row_colors(&p, true, false), (p.ink, p.faint));
            assert_eq!(row_colors(&p, true, true), (p.ink, p.muted));
            assert_eq!(row_colors(&p, false, true), (p.disabled, p.disabled));
        }
    }

    #[test]
    fn rows_have_the_menu_heights_and_indents() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let _ = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.set_width(300.0);
            let row = item(ui, MenuItem::new("New").key("Ctrl+N"));
            let sub = item(ui, MenuItem::new("fact.asm").sub(true));
            let off = item(ui, MenuItem::new("Redo").key("Ctrl+Y").enabled(false).disabled_tooltip("Nothing to redo."));
            let m = metrics(ui);
            assert_eq!(row.rect.height(), m.menu_row_h);
            assert_eq!(sub.rect.height(), m.menu_sub_row_h);
            assert_eq!(row.rect.width(), 300.0);
            assert_eq!(sub.rect.top(), row.rect.bottom());
            assert!(!off.enabled());
            assert_eq!(geometry(1.0, false).pad_left + geometry(1.0, false).check_w + geometry(1.0, false).gap, 36.0);
            assert_eq!(geometry(1.0, true).pad_left + geometry(1.0, true).check_w + geometry(1.0, true).gap, 58.0);
        });
    }

    #[test]
    fn rows_in_a_narrow_column_cut_their_label_instead_of_overflowing() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let _ = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.allocate_ui_with_layout(vec2(160.0, 200.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(160.0);
                let long = item(ui, MenuItem::new("Listing (address, code, source)…").sub(true));
                let short = item(ui, MenuItem::new("New").key("Ctrl+N"));
                assert_eq!(long.rect.width(), 160.0, "the row keeps the column's width");
                assert_eq!(short.rect.width(), 160.0);
                assert!(ui.min_rect().width() <= 160.5, "nothing spills past the column: {:?}", ui.min_rect());
            });
        });
    }
}
