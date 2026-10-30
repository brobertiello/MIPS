//! Menu rows and frames: the app menu, More ▾, the Speed menu and context menus (SS §3.13, WN §3).
//!
//! Stub → KIT: plain egui menu buttons.

use crate::theme::Palette;
use eframe::egui::{self, Margin, Response, RichText, Ui};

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

/// Draw one menu row.
pub fn item(ui: &mut Ui, item: MenuItem<'_>) -> Response {
    // stub → KIT: check column, painted arrows, hot fill.
    if item.rule_above {
        ui.separator();
    }
    let mut button = egui::Button::new(item.label).selected(item.check == Some(true) || item.hot);
    if let Some(key) = item.key {
        button = button.shortcut_text(key);
    }
    let mut response = ui.add_enabled(item.enabled, button);
    if let Some(tip) = item.tooltip {
        response = response.on_hover_text(tip);
    }
    if let Some(tip) = item.disabled_tooltip {
        response = response.on_disabled_hover_text(tip);
    }
    response
}

/// A menu's title line (mono, faint, with a rule below).
pub fn title(ui: &mut Ui, text: &str) {
    // stub → KIT
    ui.label(RichText::new(text).monospace().weak());
    ui.separator();
}

/// A group title inside a menu (`MenuGroup` role, label colour).
pub fn group_title(ui: &mut Ui, text: &str) {
    // stub → KIT
    ui.label(RichText::new(text.to_uppercase()).small().strong());
}

/// A rule between menu groups.
pub fn rule(ui: &mut Ui) {
    ui.separator();
}

/// A context menu on `response`, at least `min_width` wide.
pub fn context_menu(response: &Response, min_width: f32, add: impl FnOnce(&mut Ui)) {
    // stub → KIT: the kit frame.
    response.context_menu(|ui| {
        ui.set_min_width(min_width);
        add(ui);
    });
}
