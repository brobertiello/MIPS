//! The Settings window's building blocks (WN §5): the nav column, the
//! three-column rows (checkbox | label + help | control), the control chips
//! (value field, slider, dropdown, link) and the tinted notices.
//!
//! Sizes are board px × chrome scale; text uses the `wb::text` roles, so it
//! is 1.12 × the board at the default 14 pt (PLAN §0 rule 7).

use super::SettingsField;
use crate::settings::{SettingsFocus, SettingsPage};
use crate::theme::palette;
use crate::wb::text::{self, Weight};
use crate::wb::{Role, TypeRole, button, focus, metrics, table};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, DragValue, EventFilter, Frame, Id, Key, Layout, Margin, Modifiers,
    Rect, Response, Sense, Stroke, StrokeKind, TextStyle, Ui, UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};

/// Width of the nav column (board px).
pub const NAV_W: f32 = 190.0;
/// Height of one nav item: 9 px padding above and below a 13.5 px line.
pub const NAV_ITEM_H: f32 = 36.0;
/// Left padding of the nav items and the Restore defaults link.
pub const NAV_PAD_X: f32 = 18.0;
/// Width of the accent bar of the active nav item.
pub const NAV_BAR_W: f32 = 4.0;
/// Content padding: 22 px left and right, 16 px top and bottom.
pub const CONTENT_PAD: [f32; 2] = [22.0, 16.0];
/// Space between two groups of rows.
pub const GROUP_GAP: f32 = 14.0;
/// Row columns: 26 | flexible | 200, 8 px apart, 7 px above and below.
pub const COL_CHECK: f32 = 26.0;
pub const COL_CONTROL: f32 = 200.0;
pub const COL_GAP: f32 = 8.0;
pub const ROW_PAD: f32 = 7.0;
/// Height of the control chips (value fields, sliders, dropdowns).
pub const CONTROL_H: f32 = 26.0;
/// How long a row opened at (`SettingsUi::open` with a focus) flashes (s).
pub const FLASH_SECONDS: f64 = 1.5;

/// What the rows of one frame share: the row to reveal, its flash, the rect
/// of every row drawn and the row under the pointer.
#[derive(Clone, Debug, Default)]
pub struct RowCx {
    /// The option the window was opened at.
    pub focus: Option<SettingsFocus>,
    /// Frames left to scroll the focused row into view (0: done).
    pub scroll: u8,
    /// The flash's strength this frame, 1 → 0 (0: no flash).
    pub flash: f32,
    /// Every row drawn this frame, with its rect.
    pub rects: Vec<(SettingsField, Rect)>,
    /// The row whose label area the pointer is over.
    pub hovered: Option<SettingsField>,
    /// [`RowCx::hovered`] of the frame before.
    pub prev_hovered: Option<SettingsField>,
}

impl RowCx {
    /// Scroll to and flash `rect` when it shows `field`, the option the
    /// window was opened at.
    pub fn reveal(&mut self, ui: &Ui, field: SettingsField, rect: Rect) {
        self.rects.push((field, rect));
        if field.focus().is_none() || field.focus() != self.focus {
            return;
        }
        if self.scroll > 0 {
            // The modal's first frame is a sizing pass, so keep asking until the row shows.
            if ui.clip_rect().contains_rect(rect) {
                self.scroll = 0;
            } else {
                ui.scroll_to_rect(rect, Some(Align::Center));
                self.scroll -= 1;
            }
        }
        if self.flash > 0.0 {
            let p = palette(ui);
            let fill = p.field.gamma_multiply(self.flash);
            ui.painter().rect_filled(rect, 0.0, fill);
            let bar = Rect::from_min_max(rect.min, pos2(rect.left() + 3.0 * metrics(ui).s, rect.bottom()));
            ui.painter().rect_filled(bar, 0.0, p.accent.gamma_multiply(self.flash));
        }
    }
}

/// What a row reports: its checkbox was toggled, the pointer is over it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowOut {
    pub toggled: bool,
    pub hovered: bool,
}

/// The text format of a row's help line: Ui role (12) on a 17 px line, `muted`.
fn help_format(ui: &Ui) -> TextFormat {
    let mut format = text::format(ui, TypeRole::Ui, Color32::PLACEHOLDER);
    format.line_height = Some(17.0 / 12.0 * format.font_id.size);
    format
}

/// The text format of a row's label: 13.5 semibold.
fn label_format(ui: &Ui) -> TextFormat {
    let font = text::font_weighted(ui, TypeRole::MenuItem, Weight::SemiBold);
    TextFormat { font_id: font, color: Color32::PLACEHOLDER, ..Default::default() }
}

/// One row: a 16 px checkbox (`checked`, or no box), the label and its help,
/// and `control` right-aligned in the 200 px column; a dashed `cell_border`
/// rule below. The whole label area toggles the checkbox and shows `hover`.
#[allow(clippy::too_many_arguments)]
pub fn row(
    ui: &mut Ui,
    rc: &mut RowCx,
    field: SettingsField,
    label: &str,
    help: &str,
    hover: &str,
    checked: Option<bool>,
    control: impl FnOnce(&mut Ui),
) -> RowOut {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let (col1, gap, pad) = (COL_CHECK * s, COL_GAP * s, ROW_PAD * s);
    let col3 = (COL_CONTROL * s).min(width * 0.4);
    let text_w = (width - col1 - col3 - 2.0 * gap).max(40.0);
    let label_laid = text::layout_glyphs(ui.ctx(), &[(label, label_format(ui))], TextWrapping::wrap_at_width(text_w));
    let help_laid = (!help.is_empty())
        .then(|| text::layout_glyphs(ui.ctx(), &[(help, help_format(ui))], TextWrapping::wrap_at_width(text_w)));
    let text_h = label_laid.size().y + help_laid.as_ref().map_or(0.0, |h| h.size().y + 1.0 * s);
    let inner_h = text_h.max(CONTROL_H * s);
    let (rect, _) = ui.allocate_exact_size(vec2(width, inner_h + 2.0 * pad), Sense::hover());
    rc.reveal(ui, field, rect);

    let text_left = rect.left() + col1 + gap;
    let area = Rect::from_min_max(rect.min, pos2(text_left + text_w, rect.bottom()));
    let id = ui.id().with(("mips-settings-row", field));
    let sense = if checked.is_some() { Sense::click() } else { Sense::hover() };
    let mut response = ui.interact(area, id, sense);
    let mut out = RowOut { toggled: false, hovered: response.hovered() };
    if let Some(on) = checked {
        if response.clicked() {
            out.toggled = true;
            response.mark_changed();
        }
        let shown = on != out.toggled;
        response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, shown, label));
        let side = 16.0 * s;
        let boxed = Rect::from_min_size(pos2(rect.left(), rect.center().y - side / 2.0), vec2(side, side));
        button::paint_checkbox(ui, boxed, shown, true, &p);
        focus::ring_part(ui, &response, boxed);
        response = response.on_hover_cursor(CursorIcon::PointingHand);
    }
    if out.hovered {
        rc.hovered = Some(field);
    }
    let top = rect.top() + pad + (inner_h - text_h) / 2.0;
    label_laid.paint(ui.painter(), pos2(text_left, top), p.ink);
    if let Some(help) = &help_laid {
        help.paint(ui.painter(), pos2(text_left, top + label_laid.size().y + 1.0 * s), p.muted);
    }
    let cell = Rect::from_min_max(pos2(rect.right() - col3, rect.top() + pad), pos2(rect.right(), rect.bottom() - pad));
    let mut child = ui.new_child(UiBuilder::new().max_rect(cell).layout(Layout::right_to_left(Align::Center)));
    child.spacing_mut().item_spacing.x = 6.0 * s;
    control(&mut child);
    table::dashed_rule(ui.painter(), rect.bottom() - 0.5, rect.x_range(), p.cell_border);
    if !hover.is_empty() {
        response.on_hover_text(hover);
    }
    out
}

/// A group title (`section` role in `muted` over a `header_rule`), `GROUP_GAP`
/// below the previous group unless it is the first.
pub fn group(ui: &mut Ui, title: &str, first: bool) {
    if !first {
        ui.add_space(GROUP_GAP * metrics(ui).s);
    }
    crate::wb::window::section_title(ui, title, crate::wb::Tone::Muted);
}

/// A section title without the underline (the argv table's caption).
pub fn caps_caption(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    crate::wb::text::label_with_glyphs(ui, TypeRole::MenuGroup, text, p.muted)
}

/// Restyle `ui` so a `DragValue` looks like a value chip: mono 12.5, padding
/// 3 × 8, 1 px `border` on `input_bg`, `ink` text (accent border on hover).
fn chip_style(ui: &mut Ui) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let font = text::font(ui, TypeRole::Mono);
    let style = ui.style_mut();
    style.text_styles.insert(TextStyle::Button, font);
    style.drag_value_text_style = TextStyle::Button;
    style.spacing.button_padding = vec2(8.0, 3.0) * s;
    style.spacing.interact_size.y = CONTROL_H * s - 2.0;
    let mut visuals = style.visuals.clone();
    let radius = CornerRadius::same(p.btn_radius.min(4));
    for (w, stroke) in [
        (&mut visuals.widgets.inactive, Stroke::new(1.0, p.border)),
        (&mut visuals.widgets.hovered, Stroke::new(1.0, p.accent)),
        (&mut visuals.widgets.active, Stroke::new(2.0, p.accent)),
        (&mut visuals.widgets.noninteractive, Stroke::new(1.0, p.border)),
    ] {
        w.bg_fill = p.input_bg;
        w.weak_bg_fill = p.input_bg;
        w.bg_stroke = stroke;
        w.fg_stroke = Stroke::new(1.0, p.ink);
        w.corner_radius = radius;
        w.expansion = 0.0;
    }
    visuals.text_edit_bg_color = Some(p.input_bg);
    visuals.extreme_bg_color = p.input_bg;
    visuals.selection.stroke = Stroke::new(2.0, p.accent);
    *ui.visuals_mut() = visuals;
}

/// A `DragValue` styled as a value chip.
pub fn value_chip(ui: &mut Ui, drag: DragValue<'_>) -> Response {
    ui.scope(|ui| {
        chip_style(ui);
        ui.add(drag)
    })
    .inner
}

/// A read-only value chip in `color` (the seed while Fixed random seed is
/// off: `disabled` text, not editable).
pub fn static_chip(ui: &mut Ui, text: &str, color: Color32) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let laid = text::glyph_text(ui, TypeRole::Mono, text, Color32::PLACEHOLDER, TextWrapping::no_max_width());
    let pad = vec2(8.0, 3.0) * s;
    let size = vec2(laid.size().x + 2.0 * pad.x, (CONTROL_H * s - 2.0).max(laid.size().y + 2.0 * pad.y));
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(p.btn_radius.min(4));
        ui.painter().rect(rect, radius, p.input_bg, Stroke::new(1.0, p.border), StrokeKind::Inside);
        laid.paint(ui.painter(), pos2(rect.left() + pad.x, rect.center().y - laid.size().y / 2.0), color);
    }
    response
}

/// A slider chip: an 80 px rail (2 px `ink`) with an 8 px knob and the value
/// "{n} pt" in mono, inside a 1 px `border` frame.
///
/// While the pointer holds the knob, the chip shows the new size but `value`
/// keeps the old one; the size is applied on release. The sliders set the
/// text sizes, and applying a size rescales the whole window, which would move
/// the rail out from under the pointer on every frame of the drag.
/// `id_salt` names the setting, so each chip keeps its own pending size.
pub fn slider_chip(ui: &mut Ui, id_salt: &str, value: &mut f32, range: std::ops::RangeInclusive<f32>) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let mut changed = false;
    let pending_id = ui.make_persistent_id(("slider-chip-pending", id_salt));
    let mut shown_value = ui.data(|d| d.get_temp::<f32>(pending_id)).unwrap_or(*value);
    let inner = Frame::NONE
        .fill(p.input_bg)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(p.btn_radius.min(4)))
        .inner_margin(Margin::symmetric((8.0 * s).round() as i8, (2.0 * s).round() as i8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0 * s;
                ui.spacing_mut().slider_width = 80.0 * s;
                ui.spacing_mut().slider_rail_height = 2.0 * s;
                ui.spacing_mut().interact_size.y = 10.0 * s;
                let mut visuals = ui.visuals().clone();
                for w in [
                    &mut visuals.widgets.inactive,
                    &mut visuals.widgets.hovered,
                    &mut visuals.widgets.active,
                    &mut visuals.widgets.noninteractive,
                ] {
                    w.bg_fill = p.ink;
                    w.weak_bg_fill = p.ink;
                    // No outline on the knob: an outline would make it 9–10 px, not 8.
                    w.fg_stroke = Stroke::NONE;
                    w.bg_stroke = Stroke::NONE;
                    w.corner_radius = CornerRadius::ZERO;
                }
                visuals.widgets.hovered.expansion = 1.0;
                visuals.widgets.active.expansion = 1.5;
                visuals.handle_shape = egui::style::HandleShape::Circle;
                *ui.visuals_mut() = visuals;
                // The parent lays out right to left: the value first puts it on the right.
                let shown = format!("{shown_value:.0} pt");
                let laid = text::glyph_text(ui, TypeRole::Mono, &shown, p.ink, TextWrapping::no_max_width());
                let (rect, _) = ui.allocate_exact_size(vec2(laid.size().x, (CONTROL_H - 6.0) * s), Sense::hover());
                laid.paint(ui.painter(), pos2(rect.left(), rect.center().y - laid.size().y / 2.0), p.ink);
                // The knob is the slider's height / 2.5 across: 8 px from a 10 px tall slider.
                ui.style_mut().text_styles.insert(TextStyle::Body, egui::FontId::proportional(6.0 * s));
                let response = ui.add(egui::Slider::new(&mut shown_value, range).step_by(1.0).show_value(false));
                if response.is_pointer_button_down_on() || response.dragged() {
                    ui.data_mut(|d| d.insert_temp(pending_id, shown_value));
                    ui.ctx().request_repaint();
                } else {
                    ui.data_mut(|d| d.remove::<f32>(pending_id));
                    if shown_value != *value {
                        *value = shown_value;
                        changed = true;
                    }
                }
                response
            })
            .inner
        });
    let mut response = inner.inner;
    if changed {
        response.mark_changed();
    }
    response
}

/// A link in the control column ("Machine ›"): mono 12.5 in `accent`, no
/// border, underlined on hover.
pub fn link_chip(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let laid = text::glyph_text(ui, TypeRole::Mono, text, Color32::PLACEHOLDER, TextWrapping::no_max_width());
    let pad = vec2(8.0, 3.0) * s;
    let (rect, response) = ui.allocate_exact_size(laid.size() + 2.0 * pad, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, text));
    if ui.is_rect_visible(rect) {
        let at = rect.min + pad;
        laid.paint(ui.painter(), at, p.accent);
        if response.hovered() || response.has_focus() {
            let y = at.y + laid.size().y - 1.0;
            ui.painter().hline(at.x..=at.x + laid.size().x, y, Stroke::new(1.0, p.accent));
        }
        focus::ring(ui, &response);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A tinted notice inside a page: 4 px left bar, padding 8 × 12, Body13 text
/// (13/19) in the role's ink, with an optional bold lead.
pub fn notice(ui: &mut Ui, role: Role, bold: Option<&str>, text: &str) -> Response {
    let p = palette(ui);
    let c = role.colors(&p);
    let s = metrics(ui).s;
    let pad = vec2(12.0, 8.0) * s;
    let bar = 4.0 * s;
    let width = ui.available_width();
    let body = text::format(ui, TypeRole::Body13, Color32::PLACEHOLDER);
    let strong =
        text::format_with(text::font_weighted(ui, TypeRole::Body13, Weight::Bold), TypeRole::Body13, body.color);
    let mut runs: Vec<(&str, TextFormat)> = Vec::new();
    let joined;
    if let Some(bold) = bold {
        runs.push((bold, strong));
        joined = format!(" {text}");
        runs.push((&joined, body));
    } else {
        runs.push((text, body));
    }
    let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::wrap_at_width((width - bar - 2.0 * pad.x).max(1.0)));
    let (rect, response) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * pad.y), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 0.0, c.bg);
        ui.painter().rect_filled(Rect::from_min_max(rect.min, pos2(rect.left() + bar, rect.bottom())), 0.0, c.line);
        laid.paint(ui.painter(), pos2(rect.left() + bar + pad.x, rect.top() + pad.y), c.ink);
    }
    response
}

/// A notice with a bold title line above its text (the pseudo-off preview).
pub fn titled_notice(ui: &mut Ui, role: Role, title: &str, text: &str) -> Response {
    let p = palette(ui);
    let c = role.colors(&p);
    let s = metrics(ui).s;
    let pad = vec2(12.0, 8.0) * s;
    let bar = 4.0 * s;
    let width = ui.available_width();
    let room = TextWrapping::wrap_at_width((width - bar - 2.0 * pad.x).max(1.0));
    let body = text::format(ui, TypeRole::Body13, Color32::PLACEHOLDER);
    let strong =
        text::format_with(text::font_weighted(ui, TypeRole::Body13, Weight::Bold), TypeRole::Body13, body.color);
    let title_laid = text::layout_glyphs(ui.ctx(), &[(title, strong)], room.clone());
    let text_laid = text::layout_glyphs(ui.ctx(), &[(text, body)], room);
    let gap = 4.0 * s;
    let h = title_laid.size().y + gap + text_laid.size().y + 2.0 * pad.y;
    let (rect, response) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 0.0, c.bg);
        ui.painter().rect_filled(Rect::from_min_max(rect.min, pos2(rect.left() + bar, rect.bottom())), 0.0, c.line);
        let x = rect.left() + bar + pad.x;
        title_laid.paint(ui.painter(), pos2(x, rect.top() + pad.y), c.ink);
        text_laid.paint(ui.painter(), pos2(x, rect.top() + pad.y + title_laid.size().y + gap), c.ink);
    }
    response
}

/// The nav column's width: 190 px, or wider when a bold label would not fit
/// between the 18 px paddings (Phosphor sets the sans roles in mono).
pub fn nav_width(ui: &Ui, pages: &[(SettingsPage, &str)]) -> f32 {
    let s = metrics(ui).s;
    let font = text::font_weighted(ui, TypeRole::MenuItem, Weight::Bold);
    let widest = pages
        .iter()
        .map(|(_, label)| {
            ui.ctx().fonts_mut(|f| f.layout_no_wrap(label.to_string(), font.clone(), Color32::PLACEHOLDER)).size().x
        })
        .fold(0.0, f32::max);
    (NAV_W * s).max(widest + 2.0 * NAV_PAD_X * s + 2.0)
}

/// The id of nav item `i`.
pub fn nav_id(i: usize) -> Id {
    Id::new(("mips-settings-nav", i))
}

/// The nav column's items in `rect`: the active one has the `field` fill, a
/// 4 px `accent` bar and bold text. Clicks pick a page; while an item has the
/// keyboard focus, Up / Down move to the previous / next page. Returns the
/// page picked this frame.
pub fn nav_items(
    ui: &mut Ui,
    rect: Rect,
    pages: &[(SettingsPage, &str)],
    active: SettingsPage,
) -> Option<SettingsPage> {
    let p = palette(ui);
    let s = metrics(ui).s;
    let item_h = NAV_ITEM_H * s;
    let top = rect.top() + 10.0 * s;
    let mut picked = None;
    let mut shown = active;
    for (i, &(page, label)) in pages.iter().enumerate() {
        let r = Rect::from_min_size(pos2(rect.left(), top + i as f32 * item_h), vec2(rect.width(), item_h));
        let id = nav_id(i);
        let response = ui.interact(r, id, Sense::click());
        let is_active = page == shown;
        response.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, true, is_active, label));
        if response.clicked() {
            // The clicked item takes the keyboard focus, so Up / Down go on from it.
            response.request_focus();
            if !is_active {
                picked = Some(page);
                shown = page;
            }
        }
        if response.has_focus() {
            ui.memory_mut(|m| m.set_focus_lock_filter(id, EventFilter { vertical_arrows: true, ..Default::default() }));
            let (up, down) = ui.input_mut(|input| {
                (input.consume_key(Modifiers::NONE, Key::ArrowUp), input.consume_key(Modifiers::NONE, Key::ArrowDown))
            });
            let target = if up && i > 0 {
                Some(i - 1)
            } else if down && i + 1 < pages.len() {
                Some(i + 1)
            } else {
                None
            };
            if let Some(j) = target {
                picked = Some(pages[j].0);
                shown = pages[j].0;
                ui.memory_mut(|m| m.request_focus(nav_id(j)));
            }
        }
        let is_active = page == shown;
        if is_active {
            ui.painter().rect_filled(r, 0.0, p.field);
            let bar = Rect::from_min_max(r.min, pos2(r.left() + NAV_BAR_W * s, r.bottom()));
            ui.painter().rect_filled(bar, 0.0, p.accent);
        } else if response.hovered() {
            ui.painter().rect_filled(r, 0.0, p.raised);
        }
        let weight = if is_active { Weight::Bold } else { Weight::Regular };
        let font = text::font_weighted(ui, TypeRole::MenuItem, weight);
        let format = TextFormat { font_id: font, color: Color32::PLACEHOLDER, ..Default::default() };
        let room = TextWrapping::truncate_at_width((r.width() - NAV_PAD_X * s * 2.0).max(1.0));
        let laid = text::layout_glyphs(ui.ctx(), &[(label, format)], room);
        laid.paint(ui.painter(), pos2(r.left() + NAV_PAD_X * s, r.center().y - laid.size().y / 2.0), p.ink);
        focus::ring(ui, &response);
        let _ = response.on_hover_cursor(CursorIcon::PointingHand);
    }
    picked
}
