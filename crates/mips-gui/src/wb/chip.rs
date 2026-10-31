//! Chips: small tinted labels, toggles and dropdowns (SS §3.6, RB §1.3).
//!
//! Padding 2 × 7, `btn_radius` corners, 11 px text (the boards' chips, R40).
//! Each kind has a border, fill, text colour and weight ([`chip_look`]);
//! glyphs in the text (the ▾ of a dropdown) are painted.

use super::button::allocate;
use super::text::{self, Weight};
use super::{TypeRole, focus, menu, metrics};
use crate::theme::{Palette, palette};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    Color32, CornerRadius, CursorIcon, Popup, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, vec2,
};

/// The look of a chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    Neutral,
    Ok,
    Bad,
    #[cfg(test)]
    Warn,
    Selected,
    Dropdown,
    Link,
    On,
    Off,
    Alert,
    Outline,
}

/// Border, fill, text colour and weight of a chip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChipLook {
    pub border: Stroke,
    pub bg: Color32,
    pub fg: Color32,
    pub weight: Weight,
}

/// The text role of every chip: 11 board px (R40).
pub const CHIP_ROLE: TypeRole = TypeRole::Micro;

/// The look of a chip kind (SS §3.6 table, RB §1.3 tones); disabled chips are
/// `disabled` text on a `cell_border` line.
pub fn chip_look(kind: ChipKind, p: &Palette, enabled: bool) -> ChipLook {
    use Weight::{Regular, SemiBold};
    let look = |w: f32, line: Color32, bg: Color32, fg: Color32, weight: Weight| ChipLook {
        border: if w > 0.0 { Stroke::new(w, line) } else { Stroke::NONE },
        bg,
        fg,
        weight,
    };
    if !enabled {
        return look(1.0, p.cell_border, p.panel, p.disabled, Regular);
    }
    match kind {
        ChipKind::Neutral => look(1.0, p.border, p.panel, p.ink, Regular),
        ChipKind::Ok => look(2.0, p.ok, p.panel, p.ok, SemiBold),
        ChipKind::Bad => look(2.0, p.error, p.panel, p.error, SemiBold),
        #[cfg(test)]
        ChipKind::Warn => look(2.0, p.warn, p.panel, p.warn, SemiBold),
        ChipKind::Selected => look(1.0, p.primary_bg, p.primary_bg, p.primary_fg, SemiBold),
        // "Hex ▾" on the Memory and Console boards: panel, a 1 px ink line, 400 (R40).
        ChipKind::Dropdown => look(1.0, p.ink, p.panel, p.ink, Regular),
        ChipKind::Link => look(0.0, Color32::TRANSPARENT, Color32::TRANSPARENT, p.accent, Regular),
        ChipKind::On => look(2.0, p.accent, p.field, p.ink, SemiBold),
        // The CP0 bit chips (DockRunBottomCp0): an off bit is ink on panel,
        // an alerting bit is error on its tint (R49).
        ChipKind::Off => look(1.0, p.cell_border, p.panel, p.ink, Regular),
        ChipKind::Alert => look(2.0, p.error, p.error_bg, p.error, SemiBold),
        ChipKind::Outline => look(1.0, p.ink, p.panel, p.ink, Regular),
    }
}

/// Paint a chip of `kind` (disabled chips do not click); the one painter of
/// every chip-shaped control.
pub fn chip_with(ui: &mut Ui, text: &str, kind: ChipKind, enabled: bool) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let look = chip_look(kind, &p, enabled);
    let font = text::font_weighted(ui, CHIP_ROLE, look.weight);
    let format = TextFormat { font_id: font, color: Color32::PLACEHOLDER, ..Default::default() };
    let shown =
        if kind == ChipKind::Dropdown && !text.contains('▾') { format!("{text} ▾") } else { text.to_owned() };
    let laid = text::layout_glyphs(ui.ctx(), &[(&shown, format)], TextWrapping::no_max_width());
    let pad = vec2(7.0 * s, 2.0 * s);
    // Room for the widest (2 px) border, so every kind has the same height.
    let size = laid.size() + 2.0 * pad + vec2(4.0, 4.0);
    let (rect, response) = allocate(ui, size, enabled, Sense::click());
    // A chip in a disabled ui looks disabled too.
    let enabled = enabled && ui.is_enabled();
    let look = chip_look(kind, &p, enabled);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, text));
    if ui.is_rect_visible(rect) {
        let hovered = enabled && response.hovered();
        let bg = match kind {
            ChipKind::Dropdown | ChipKind::Neutral | ChipKind::Off | ChipKind::Outline if hovered => p.btn_hover,
            _ => look.bg,
        };
        let painter = super::token_painter(ui);
        painter.rect(rect, CornerRadius::same(p.btn_radius), bg, look.border, StrokeKind::Inside);
        let pos = rect.center() - laid.size() / 2.0;
        laid.paint(&painter, pos, look.fg);
        if kind == ChipKind::Link && hovered {
            let y = pos.y + laid.size().y - 1.0;
            painter.hline(pos.x..=pos.x + laid.size().x, y, Stroke::new(1.0, look.fg));
        }
        focus::ring(ui, &response);
    }
    if kind == ChipKind::Link && enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

/// A chip showing `text`.
pub fn chip(ui: &mut Ui, text: &str, kind: ChipKind) -> Response {
    chip_with(ui, text, kind, true)
}

/// A chip that switches `on` (On: 2 px accent on `field`; Off: `cell_border`).
pub fn toggle_chip(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    let enabled = ui.is_enabled();
    let mut response = chip_with(ui, text, if *on { ChipKind::On } else { ChipKind::Off }, enabled);
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let state = *on;
    response.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, state, text));
    response
}

/// A chip that opens a dropdown with `add`; returns what `add` returned while open.
pub fn dropdown_chip<R>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    text: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> (Response, Option<R>) {
    use std::hash::Hasher;
    let mut hasher = std::hash::DefaultHasher::new();
    id_salt.hash(&mut hasher);
    let response = ui.push_id(hasher.finish(), |ui| chip_with(ui, text, ChipKind::Dropdown, true)).inner;
    let p = palette(ui);
    let inner = Popup::menu(&response).frame(menu::menu_frame(&p)).gap(2.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui)
    });
    (response, inner.map(|r| r.inner))
}

/// Lay chips out in a wrapping row with the kit's 6 px gap.
pub fn chip_row(ui: &mut Ui, add: impl FnOnce(&mut Ui)) -> Response {
    let s = metrics(ui).s;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0 * s, 6.0 * s);
        add(ui);
    })
    .response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, PHOSPHOR};
    use eframe::egui::{self, pos2};

    #[test]
    fn chip_kinds_use_their_tokens() {
        for p in [LIGHT, DARK, PHOSPHOR] {
            let neutral = chip_look(ChipKind::Neutral, &p, true);
            assert_eq!((neutral.border, neutral.bg, neutral.fg), (Stroke::new(1.0, p.border), p.panel, p.ink));
            let ok = chip_look(ChipKind::Ok, &p, true);
            assert_eq!((ok.border, ok.fg, ok.weight), (Stroke::new(2.0, p.ok), p.ok, Weight::SemiBold));
            assert_eq!(chip_look(ChipKind::Bad, &p, true).border, Stroke::new(2.0, p.error));
            // R40: the dropdown chip is panel with an ink line, in regular weight.
            let dropdown = chip_look(ChipKind::Dropdown, &p, true);
            assert_eq!(
                (dropdown.border, dropdown.bg, dropdown.weight),
                (Stroke::new(1.0, p.ink), p.panel, Weight::Regular)
            );
            // R66: link chips are regular weight.
            let link = chip_look(ChipKind::Link, &p, true);
            assert_eq!((link.border, link.fg, link.weight), (Stroke::NONE, p.accent, Weight::Regular));
            // R49: CP0 bit chips as on the boards.
            assert_eq!(chip_look(ChipKind::Off, &p, true).fg, p.ink);
            assert_eq!(chip_look(ChipKind::On, &p, true).border, Stroke::new(2.0, p.accent));
            assert_eq!(chip_look(ChipKind::Off, &p, true).border, Stroke::new(1.0, p.cell_border));
            let alert = chip_look(ChipKind::Alert, &p, true);
            assert_eq!((alert.bg, alert.border.color, alert.fg), (p.error_bg, p.error, p.error));
            let selected = chip_look(ChipKind::Selected, &p, true);
            assert_eq!((selected.bg, selected.fg), (p.primary_bg, p.primary_fg));
            assert_eq!(chip_look(ChipKind::Ok, &p, false).fg, p.disabled);
        }
        // R40: chip text is 11 board px.
        assert_eq!(crate::wb::text::spec(CHIP_ROLE).mock_px, 11.0);
    }

    #[test]
    fn toggle_chips_switch_on_click() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let mut on = false;
        let frame = |ctx: &egui::Context, on: &mut bool, events: Vec<egui::Event>| {
            let mut rect = egui::Rect::NOTHING;
            let input = egui::RawInput { events, ..Default::default() };
            let _ = crate::wb::tests::run(ctx, input, |ui| {
                rect = toggle_chip(ui, on, "Hex").rect;
            });
            rect
        };
        let rect = frame(&ctx, &mut on, vec![]);
        let at = rect.center();
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&ctx, &mut on, vec![egui::Event::PointerMoved(at)]);
        frame(&ctx, &mut on, vec![click(true)]);
        frame(&ctx, &mut on, vec![click(false)]);
        assert!(on, "a click switches the chip on");
        assert!(rect.contains(pos2(at.x, at.y)));
    }
}
