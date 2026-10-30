//! Banners (code-panel strips) and notices (SS §3.7, WA §3.3.4, RB §1.3).
//!
//! Stub → KIT: labels in a tinted frame.

use super::{Icon, Role};
use crate::theme::palette;
use eframe::egui::{self, Margin, Response, RichText, Ui};

fn strip<R>(ui: &mut Ui, role: Role, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let c = role.colors(&palette(ui));
    egui::Frame::new().fill(c.bg).inner_margin(Margin::symmetric(10, 4)).show(ui, add)
}

fn action_buttons(ui: &mut Ui, actions: &[&str]) -> Option<usize> {
    let mut clicked = None;
    for (i, action) in actions.iter().enumerate() {
        if ui.small_button(*action).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// A full-width banner with a bold title, a line of text and action buttons
/// (2 px bottom rule). Returns the index of the action clicked.
pub fn banner(ui: &mut Ui, role: Role, title: &str, text: &str, actions: &[&str]) -> Option<usize> {
    // stub → KIT
    let ink = role.colors(&palette(ui)).ink;
    strip(ui, role, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(title).strong().color(ink));
            ui.label(RichText::new(text).color(ink));
            action_buttons(ui, actions)
        })
        .inner
    })
    .inner
}

/// A notice inside docks and dialogs (4 px left bar, wraps).
pub fn notice(ui: &mut Ui, role: Role, title: Option<&str>, text: &str) -> Response {
    // stub → KIT
    let ink = role.colors(&palette(ui)).ink;
    strip(ui, role, |ui| {
        ui.horizontal_wrapped(|ui| {
            if let Some(title) = title {
                ui.label(RichText::new(title).strong().color(ink));
            }
            ui.label(RichText::new(text).color(ink));
        })
    })
    .response
}

/// A one-line notice with an 18 px icon square and action buttons.
pub fn notice_strip(ui: &mut Ui, role: Role, icon: Option<Icon>, text: &str, actions: &[&str]) -> Option<usize> {
    // stub → KIT
    let ink = role.colors(&palette(ui)).ink;
    strip(ui, role, |ui| {
        ui.horizontal(|ui| {
            if let Some(icon) = icon {
                super::icons::inline(ui, icon, 14.0, ink);
            }
            ui.label(RichText::new(text).color(ink));
            action_buttons(ui, actions)
        })
        .inner
    })
    .inner
}

/// A notice with a muted tail ("Pause the program…  F6 pauses").
pub fn notice_tail(ui: &mut Ui, role: Role, text: &str, tail: &str) -> Response {
    // stub → KIT
    let ink = role.colors(&palette(ui)).ink;
    strip(ui, role, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(text).color(ink));
            ui.label(RichText::new(tail).weak());
        })
    })
    .response
}
