//! Chips: small tinted labels, toggles and dropdowns (SS §3.6, RB §1.3).
//!
//! Stub → KIT: plain egui widgets.

use crate::theme::palette;
use eframe::egui::{self, Margin, Response, RichText, Ui};

/// The look of a chip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChipKind {
    Neutral,
    Ok,
    Bad,
    Warn,
    Selected,
    Dropdown,
    Link,
    On,
    Off,
    Alert,
    Outline,
}

/// A chip showing `text`.
pub fn chip(ui: &mut Ui, text: &str, kind: ChipKind) -> Response {
    // stub → KIT
    let p = palette(ui);
    let color = match kind {
        ChipKind::Ok | ChipKind::On => p.ok,
        ChipKind::Bad | ChipKind::Alert => p.error,
        ChipKind::Warn => p.warn,
        ChipKind::Link => p.accent,
        ChipKind::Off => p.muted,
        ChipKind::Neutral | ChipKind::Selected | ChipKind::Dropdown | ChipKind::Outline => p.ink,
    };
    egui::Frame::new()
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(p.btn_radius)
        .inner_margin(Margin::symmetric(6, 1))
        .show(ui, |ui| ui.label(RichText::new(text).color(color)))
        .inner
}

/// A chip that switches `on`.
pub fn toggle_chip(ui: &mut Ui, on: &mut bool, text: &str) -> Response {
    // stub → KIT
    ui.toggle_value(on, text)
}

/// A chip that opens a dropdown with `add`; returns what `add` returned while open.
pub fn dropdown_chip<R>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    text: &str,
    add: impl FnOnce(&mut Ui) -> R,
) -> (Response, Option<R>) {
    // stub → KIT
    use std::hash::Hasher;
    let mut hasher = std::hash::DefaultHasher::new();
    id_salt.hash(&mut hasher);
    ui.push_id(hasher.finish(), |ui| {
        let inner = ui.menu_button(text, add);
        (inner.response, inner.inner)
    })
    .inner
}
