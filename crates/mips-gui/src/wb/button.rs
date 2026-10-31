//! Buttons and small controls (SS §3.3, WN §1.4).
//!
//! A [`WbButton`] is painted from the tokens: a fill, a border of
//! `btn_border_w`, `btn_radius` corners, the label in the Button role and an
//! optional shortcut after it in the Key role. Heights come from
//! [`super::Metrics`] (36 / 32 / 26 / 22 × s). Every button is a click target
//! (so Tab reaches it) and shows the focus ring only for keyboard focus. A
//! disabled button keeps reporting hover, so its tooltip can say why.

use super::text::{self, GlyphText, Weight};
use super::{Icon, TypeRole, focus, icons, metrics, tooltip};
use crate::theme::{Palette, palette};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Painter, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
};

/// The look of a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Normal,
    Primary,
    Pause,
    SuccessPrimary,
    DangerPrimary,
    Accent,
    Secondary,
    Emphasis,
    DangerOutline,
    Link,
    IconOnly,
}

/// The height class of a button: 36 / 34 / 26 / 22 × s (footer 34 as on the
/// window boards, R73).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    Header,
    Footer,
    #[cfg(test)]
    Small,
    Mini,
}

/// Why a disabled button is disabled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisabledTip<'a> {
    Plain(&'a str),
    /// The dark two-line tip (title + note).
    Dark {
        title: &'a str,
        note: &'a str,
    },
}

/// A button of the kit, built with the setters below.
#[derive(Clone, Copy, Debug)]
pub struct WbButton<'a> {
    pub label: &'a str,
    pub icon: Option<Icon>,
    pub key: Option<&'a str>,
    pub kind: ButtonKind,
    pub size: ButtonSize,
    pub enabled: bool,
    pub tooltip: Option<&'a str>,
    pub disabled_tip: Option<DisabledTip<'a>>,
    pub min_width: Option<f32>,
}

/// Colours of a button in one state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonLook {
    pub bg: Color32,
    pub fg: Color32,
    pub key: Color32,
    pub border: Stroke,
}

impl ButtonKind {
    /// The window kinds (WN §1.4) are disabled as a raised box with a thin line;
    /// the header kinds keep their fill and lose their strong border.
    fn is_window_kind(self) -> bool {
        matches!(self, ButtonKind::Accent | ButtonKind::Secondary | ButtonKind::Emphasis | ButtonKind::DangerOutline)
    }

    /// The header kinds painted on a strong fill (primary, pause, success, danger).
    fn is_filled(self) -> bool {
        matches!(self, ButtonKind::Primary | ButtonKind::Pause | ButtonKind::SuccessPrimary | ButtonKind::DangerPrimary)
    }

    /// The colours of this kind (SS §3.3 table, WN §1.4).
    pub fn look(self, p: &Palette, enabled: bool, hovered: bool) -> ButtonLook {
        let w = p.btn_border_w;
        if !enabled {
            return match self {
                ButtonKind::Link => {
                    ButtonLook { bg: Color32::TRANSPARENT, fg: p.disabled, key: p.key_off, border: Stroke::NONE }
                }
                k if k.is_window_kind() => {
                    ButtonLook { bg: p.raised, fg: p.disabled, key: p.key_off, border: Stroke::new(1.0, p.cell_border) }
                }
                // A filled header kind loses its fill: a raised box with the
                // disabled border (SS §6.2 "Assemble" when empty, R32).
                k if k.is_filled() => ButtonLook {
                    bg: p.raised,
                    fg: p.disabled,
                    key: p.key_off,
                    border: Stroke::new(w, p.disabled_border),
                },
                _ => ButtonLook {
                    bg: p.btn_bg,
                    fg: p.disabled,
                    key: p.key_off,
                    border: Stroke::new(w, p.disabled_border),
                },
            };
        }
        let filled = |bg: Color32, fg: Color32| {
            let bg = if hovered { bg.lerp_to_gamma(fg, HOVER_TINT) } else { bg };
            ButtonLook { bg, fg, key: fg, border: Stroke::new(w, bg) }
        };
        match self {
            ButtonKind::Normal | ButtonKind::IconOnly => ButtonLook {
                bg: if hovered { p.btn_hover } else { p.btn_bg },
                fg: p.ink,
                key: p.key,
                border: Stroke::new(w, p.btn_border),
            },
            ButtonKind::Primary => filled(p.primary_bg, p.primary_fg),
            ButtonKind::Pause => filled(p.pause_bg, p.pause_fg),
            ButtonKind::SuccessPrimary => filled(p.ok, p.on_accent),
            ButtonKind::DangerPrimary => filled(p.error, p.on_error),
            ButtonKind::Accent => filled(p.accent, p.on_accent),
            ButtonKind::Secondary => ButtonLook {
                bg: if hovered { p.raised } else { p.panel },
                fg: p.ink,
                key: p.key,
                border: Stroke::new(1.0, p.border),
            },
            ButtonKind::Emphasis => ButtonLook {
                bg: if hovered { p.raised } else { p.panel },
                fg: p.ink,
                key: p.key,
                border: p.control_border,
            },
            ButtonKind::DangerOutline => ButtonLook {
                bg: if hovered { p.error_bg } else { p.panel },
                fg: p.error,
                key: p.key,
                border: Stroke::new(1.0, p.error),
            },
            ButtonKind::Link => ButtonLook { bg: Color32::TRANSPARENT, fg: p.accent, key: p.key, border: Stroke::NONE },
        }
    }
}

/// How far a hovered filled button's fill moves towards its text colour.
pub const HOVER_TINT: f32 = 0.12;

/// The laid-out parts of a button.
struct Parts {
    label: Option<GlyphText>,
    key: Option<GlyphText>,
    icon: Option<(Icon, f32)>,
    pad_x: f32,
    gap: f32,
    height: f32,
}

impl Parts {
    fn content_w(&self) -> f32 {
        let mut items = Vec::new();
        if let Some((_, side)) = self.icon {
            items.push(side);
        }
        if let Some(label) = &self.label {
            items.push(label.size().x);
        }
        if let Some(key) = &self.key {
            items.push(key.size().x);
        }
        let n = items.len();
        items.into_iter().sum::<f32>() + self.gap * n.saturating_sub(1) as f32
    }
}

impl<'a> WbButton<'a> {
    pub fn new(label: &'a str) -> Self {
        Self {
            label,
            icon: None,
            key: None,
            kind: ButtonKind::Normal,
            size: ButtonSize::Header,
            enabled: true,
            tooltip: None,
            disabled_tip: None,
            min_width: None,
        }
    }

    pub fn icon(self, i: Icon) -> Self {
        Self { icon: Some(i), ..self }
    }

    pub fn key(self, k: &'a str) -> Self {
        Self { key: Some(k), ..self }
    }

    pub fn kind(self, k: ButtonKind) -> Self {
        Self { kind: k, ..self }
    }

    pub fn size(self, s: ButtonSize) -> Self {
        Self { size: s, ..self }
    }

    pub fn enabled(self, e: bool) -> Self {
        Self { enabled: e, ..self }
    }

    pub fn tooltip(self, t: &'a str) -> Self {
        Self { tooltip: Some(t), ..self }
    }

    pub fn disabled_tip(self, t: DisabledTip<'a>) -> Self {
        Self { disabled_tip: Some(t), ..self }
    }

    pub fn min_width(self, w: f32) -> Self {
        Self { min_width: Some(w), ..self }
    }

    /// The label's role and weight for this kind and size.
    fn label_font(&self, ui: &Ui) -> (egui::FontId, TypeRole) {
        let role = match (self.kind, self.size) {
            (ButtonKind::IconOnly, _) => TypeRole::ReportTitle,
            (ButtonKind::Link | ButtonKind::DangerOutline, _) => TypeRole::Ui,
            (_, ButtonSize::Mini) => TypeRole::SmallButton,
            (ButtonKind::Secondary | ButtonKind::Emphasis | ButtonKind::Accent, _) => TypeRole::Body13,
            _ => TypeRole::Button,
        };
        let weight = match (self.kind, self.size) {
            // Mini buttons (popover Save / Cancel, tab-bar actions) stay 400 (R40).
            (_, ButtonSize::Mini) => Weight::Regular,
            (ButtonKind::Emphasis | ButtonKind::Accent, _) => Weight::SemiBold,
            // Window footers set their Secondary buttons in 600 too (WN §8, R73).
            (ButtonKind::Secondary, ButtonSize::Footer) => Weight::SemiBold,
            _ => text::spec(role).weight,
        };
        (text::font_weighted(ui, role, weight), role)
    }

    fn parts(&self, ui: &Ui) -> Parts {
        let m = metrics(ui);
        let s = m.s;
        let height = match self.size {
            ButtonSize::Header => m.button_h,
            ButtonSize::Footer => m.footer_button_h,
            #[cfg(test)]
            ButtonSize::Small => m.small_button_h,
            ButtonSize::Mini => 22.0 * s,
        };
        let one_line = TextWrapping::no_max_width();
        let label =
            (!self.label.is_empty() && !(self.kind == ButtonKind::IconOnly && self.icon.is_some())).then(|| {
                let (font, role) = self.label_font(ui);
                // One line, with no extra line height: the button centres it.
                let format =
                    egui::text::TextFormat { line_height: None, ..text::format_with(font, role, Color32::PLACEHOLDER) };
                text::layout_glyphs(ui.ctx(), &[(self.label, format)], one_line.clone())
            });
        let key = self.key.filter(|k| !k.is_empty()).map(|k| {
            let role = if self.size == ButtonSize::Mini { TypeRole::MonoSmall } else { TypeRole::Key };
            text::layout_glyphs(ui.ctx(), &[(k, text::format(ui, role, Color32::PLACEHOLDER))], one_line.clone())
        });
        let icon = self.icon.map(|icon| {
            let side = match (self.kind, icon) {
                (ButtonKind::IconOnly, Icon::Gear) => 16.0 * s,
                (ButtonKind::IconOnly, _) => 13.0 * s,
                _ => 10.0 * s,
            };
            (icon, side)
        });
        let pad_x = match (self.kind, self.size) {
            (ButtonKind::Link, _) | (ButtonKind::IconOnly, _) => 0.0,
            (_, ButtonSize::Mini) => 8.0 * s,
            (ButtonKind::DangerOutline, _) => 10.0 * s,
            (ButtonKind::Primary | ButtonKind::Pause | ButtonKind::SuccessPrimary, _)
            | (ButtonKind::DangerPrimary | ButtonKind::Accent, _) => 14.0 * s,
            _ => 10.0 * s,
        };
        Parts { label, key, icon, pad_x, gap: 5.0 * s, height }
    }

    fn width_of(&self, parts: &Parts) -> f32 {
        let natural = if self.kind == ButtonKind::IconOnly {
            parts.height.max(parts.content_w() + 12.0)
        } else {
            parts.content_w() + 2.0 * parts.pad_x
        };
        self.min_width.map_or(natural, |min| natural.max(min))
    }

    /// The width the button takes.
    pub fn measure(&self, ui: &Ui) -> f32 {
        self.width_of(&self.parts(ui))
    }

    /// Draw the button (focusable; a disabled one still shows its tooltip).
    pub fn show(self, ui: &mut Ui) -> Response {
        let parts = self.parts(ui);
        let size = vec2(self.width_of(&parts), parts.height);
        let (rect, response) = allocate(ui, size, self.enabled, Sense::click());
        // A button in a disabled ui looks disabled too (egui's sizing pass is
        // a disabled ui as well, so the allocation keeps `self.enabled`: a
        // focus requested on the first frame sticks).
        let enabled = self.enabled && ui.is_enabled();
        let label = self.label.to_owned();
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, &label));
        if ui.is_rect_visible(rect) {
            let p = palette(ui);
            let painter = super::token_painter(ui);
            let hovered = enabled && (response.hovered() || response.has_focus());
            let look = self.kind.look(&p, enabled, hovered);
            paint_box(&painter, rect, &look, CornerRadius::same(p.btn_radius));
            paint_parts(&painter, rect, &parts, &look);
            if self.kind == ButtonKind::Link
                && hovered
                && let Some(label) = &parts.label
            {
                let x0 = rect.center().x - parts.content_w() / 2.0;
                let y = rect.center().y + label.size().y / 2.0 - 1.0;
                painter.hline(x0..=x0 + parts.content_w(), y, Stroke::new(1.0, look.fg));
            }
            focus::ring(ui, &response);
        }
        let mut response = response;
        if self.kind == ButtonKind::Link && enabled {
            response = response.on_hover_cursor(CursorIcon::PointingHand);
        }
        if enabled {
            if let Some(tip) = self.tooltip {
                response = response.on_hover_text(tip);
            }
        } else {
            match self.disabled_tip {
                Some(DisabledTip::Plain(tip)) => response = response.on_disabled_hover_text(tip),
                Some(DisabledTip::Dark { title, note }) => tooltip::dark(&response, title, note),
                None => {
                    if let Some(tip) = self.tooltip {
                        response = response.on_disabled_hover_text(tip);
                    }
                }
            }
        }
        response
    }
}

/// Allocate a control: a disabled one still senses hover (for its tooltip)
/// but never clicks or takes focus.
pub fn allocate(ui: &mut Ui, size: Vec2, enabled: bool, sense: Sense) -> (Rect, Response) {
    if enabled {
        ui.allocate_exact_size(size, sense)
    } else {
        ui.scope(|ui| {
            ui.disable();
            ui.allocate_exact_size(size, sense)
        })
        .inner
    }
}

fn paint_box(painter: &Painter, rect: Rect, look: &ButtonLook, radius: CornerRadius) {
    painter.rect(rect, radius, look.bg, look.border, StrokeKind::Inside);
}

fn paint_parts(painter: &Painter, rect: Rect, parts: &Parts, look: &ButtonLook) {
    let mut x = rect.center().x - parts.content_w() / 2.0;
    let cy = rect.center().y;
    if let Some((icon, side)) = parts.icon {
        icons::paint(painter, Rect::from_min_size(pos2(x, cy - side / 2.0), vec2(side, side)), icon, look.fg);
        x += side + parts.gap;
    }
    if let Some(label) = &parts.label {
        label.paint(painter, pos2(x, cy - label.size().y / 2.0), look.fg);
        x += label.size().x + parts.gap;
    }
    if let Some(key) = &parts.key {
        key.paint(painter, pos2(x, cy - key.size().y / 2.0), look.key);
    }
}

/// A 16 px checkbox with a label.
pub fn checkbox16(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let side = 16.0 * s;
    let gap = 8.0 * s;
    let enabled = ui.is_enabled();
    let laid = (!label.is_empty())
        .then(|| text::glyph_text(ui, TypeRole::Body, label, Color32::PLACEHOLDER, TextWrapping::no_max_width()));
    let text_w = laid.as_ref().map_or(0.0, |l| gap + l.size().x);
    let height = laid.as_ref().map_or(side, |l| l.size().y.max(side));
    let (rect, mut response) = ui.allocate_exact_size(vec2(side + text_w, height), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let checked = *value;
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, checked, label));
    if ui.is_rect_visible(rect) {
        let boxed = Rect::from_min_size(pos2(rect.left(), rect.center().y - side / 2.0), vec2(side, side));
        paint_checkbox(ui, boxed, checked, enabled, &p);
        if let Some(laid) = &laid {
            let color = if enabled { p.ink } else { p.disabled };
            let at = pos2(boxed.right() + gap, rect.center().y - laid.size().y / 2.0);
            laid.paint(&super::token_painter(ui), at, color);
        }
        focus::ring_part(ui, &response, boxed);
    }
    response
}

/// The 16 px box of [`checkbox16`]: `control_border`, checked = accent fill
/// with a painted ✓ in `on_accent`.
pub fn paint_checkbox(ui: &Ui, boxed: Rect, checked: bool, enabled: bool, p: &Palette) {
    let painter = &super::token_painter(ui);
    let radius = CornerRadius::same(p.btn_radius.min(3));
    if !enabled {
        painter.rect(boxed, radius, p.raised, Stroke::new(1.0, p.cell_border), StrokeKind::Inside);
        if checked {
            icons::paint(painter, boxed.shrink(boxed.width() * 0.2), Icon::Check, p.disabled);
        }
    } else if checked {
        painter.rect(boxed, radius, p.accent, Stroke::new(p.control_border.width, p.accent), StrokeKind::Inside);
        icons::paint(painter, boxed.shrink(boxed.width() * 0.2), Icon::Check, p.on_accent);
    } else {
        painter.rect(boxed, radius, p.input_bg, p.control_border, StrokeKind::Inside);
    }
}

/// A 14 px radio button with a label.
#[cfg(test)]
pub fn radio14(ui: &mut Ui, selected: bool, label: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let side = 14.0 * s;
    let gap = 8.0 * s;
    let enabled = ui.is_enabled();
    let laid = (!label.is_empty())
        .then(|| text::glyph_text(ui, TypeRole::Body, label, Color32::PLACEHOLDER, TextWrapping::no_max_width()));
    let text_w = laid.as_ref().map_or(0.0, |l| gap + l.size().x);
    let height = laid.as_ref().map_or(side, |l| l.size().y.max(side));
    let (rect, response) = ui.allocate_exact_size(vec2(side + text_w, height), Sense::click());
    response.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, enabled, selected, label));
    if ui.is_rect_visible(rect) {
        let center = pos2(rect.left() + side / 2.0, rect.center().y);
        paint_radio(ui, center, side / 2.0, selected, enabled, &p);
        if let Some(laid) = &laid {
            let color = if enabled { p.ink } else { p.disabled };
            let at = pos2(rect.left() + side + gap, rect.center().y - laid.size().y / 2.0);
            laid.paint(&super::token_painter(ui), at, color);
        }
        focus::ring_part(ui, &response, Rect::from_center_size(center, vec2(side, side)));
    }
    response
}

/// The circle of [`radio14`]: `control_border`; selected = accent fill with a
/// 2 px `panel` ring inset.
pub fn paint_radio(ui: &Ui, center: egui::Pos2, radius: f32, selected: bool, enabled: bool, p: &Palette) {
    let painter = &super::token_painter(ui);
    if !enabled {
        painter.circle(center, radius - 0.5, p.raised, Stroke::new(1.0, p.cell_border));
        if selected {
            painter.circle_filled(center, radius * 0.4, p.disabled);
        }
    } else if selected {
        painter.circle_filled(center, radius, p.accent);
        painter.circle_stroke(center, radius - p.control_border.width - 1.0, Stroke::new(2.0, p.panel));
    } else {
        let w = p.control_border.width;
        painter.circle(center, radius - w / 2.0, p.input_bg, p.control_border);
    }
}

/// A keyboard-shortcut chip ("F5", "Ctrl+S"): mono 12, padding 1 × 6, 1 px
/// `border`, `canvas` fill.
#[cfg(test)]
pub fn key_chip(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let laid = text::glyph_text(ui, TypeRole::Key, text, Color32::PLACEHOLDER, TextWrapping::no_max_width());
    let pad = vec2(6.0, 1.0) * s;
    let size = laid.size() + 2.0 * pad + vec2(2.0, 2.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        let radius = CornerRadius::same(p.btn_radius.min(4));
        ui.painter().rect(rect, radius, p.canvas, Stroke::new(1.0, p.border), StrokeKind::Inside);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, p.ink);
    }
    response
}

/// A text link: `accent`, underlined on hover, pointing-hand cursor.
pub fn link(ui: &mut Ui, text: &str) -> Response {
    let p = palette(ui);
    let enabled = ui.is_enabled();
    let laid = text::glyph_text(ui, TypeRole::Body, text, Color32::PLACEHOLDER, TextWrapping::no_max_width());
    let size = vec2(laid.size().x, laid.size().y);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Link, enabled, text));
    if ui.is_rect_visible(rect) {
        let color = if enabled { p.accent } else { p.disabled };
        laid.paint(&super::token_painter(ui), rect.min, color);
        if enabled && (response.hovered() || response.has_focus()) {
            let font = text::font(ui, TypeRole::Body);
            let row = ui.ctx().fonts_mut(|f| f.row_height(&font));
            let y = rect.center().y + row / 2.0 - 1.0;
            ui.painter().hline(rect.x_range(), y, Stroke::new(1.0, color));
        }
        focus::ring(ui, &response);
    }
    if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

/// A small button (tab-bar actions, dock rows): padding 2 × 8, 1 px `border`,
/// `ink` text in the SmallButton role, hover fill `raised`; disabled =
/// `disabled` text on a `cell_border` line.
pub fn small_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    WbButton::new(text).kind(ButtonKind::Secondary).size(ButtonSize::Mini).enabled(enabled).show(ui)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, PHOSPHOR};

    #[test]
    fn buttons_use_tokens() {
        for p in [LIGHT, DARK, PHOSPHOR] {
            let normal = ButtonKind::Normal.look(&p, true, false);
            assert_eq!(
                normal,
                ButtonLook { bg: p.btn_bg, fg: p.ink, key: p.key, border: Stroke::new(p.btn_border_w, p.btn_border) }
            );
            assert_eq!(ButtonKind::Normal.look(&p, true, true).bg, p.btn_hover);
            let disabled = ButtonKind::Normal.look(&p, false, true);
            assert_eq!(
                disabled,
                ButtonLook {
                    bg: p.btn_bg,
                    fg: p.disabled,
                    key: p.key_off,
                    border: Stroke::new(p.btn_border_w, p.disabled_border)
                }
            );
            let primary = ButtonKind::Primary.look(&p, true, false);
            assert_eq!(
                (primary.bg, primary.fg, primary.key, primary.border.color),
                (p.primary_bg, p.primary_fg, p.primary_fg, p.primary_bg)
            );
            let pause = ButtonKind::Pause.look(&p, true, false);
            assert_eq!((pause.bg, pause.fg), (p.pause_bg, p.pause_fg));
            let success = ButtonKind::SuccessPrimary.look(&p, true, false);
            assert_eq!((success.bg, success.fg), (p.ok, p.on_accent));
            let danger = ButtonKind::DangerPrimary.look(&p, true, false);
            assert_eq!((danger.bg, danger.fg), (p.error, p.on_error));
            let accent = ButtonKind::Accent.look(&p, true, false);
            assert_eq!((accent.bg, accent.fg), (p.accent, p.on_accent));
            let secondary = ButtonKind::Secondary.look(&p, true, false);
            assert_eq!(
                secondary,
                ButtonLook { bg: p.panel, fg: p.ink, key: p.key, border: Stroke::new(1.0, p.border) }
            );
            assert_eq!(ButtonKind::Emphasis.look(&p, true, false).border, p.control_border);
            let outline = ButtonKind::DangerOutline.look(&p, true, false);
            assert_eq!((outline.fg, outline.border), (p.error, Stroke::new(1.0, p.error)));
            let window_disabled = ButtonKind::Secondary.look(&p, false, false);
            assert_eq!(
                window_disabled,
                ButtonLook { bg: p.raised, fg: p.disabled, key: p.key_off, border: Stroke::new(1.0, p.cell_border) }
            );
            assert_eq!(ButtonKind::Link.look(&p, true, false).fg, p.accent);
            assert_eq!(ButtonKind::Link.look(&p, true, false).border, Stroke::NONE);
        }
    }

    #[test]
    fn hovering_a_filled_button_tints_it_towards_its_text() {
        for p in [LIGHT, DARK, PHOSPHOR] {
            let hovered = ButtonKind::Primary.look(&p, true, true);
            assert_eq!(hovered.bg, p.primary_bg.lerp_to_gamma(p.primary_fg, HOVER_TINT));
            assert_eq!(hovered.border.color, hovered.bg);
        }
    }
}
