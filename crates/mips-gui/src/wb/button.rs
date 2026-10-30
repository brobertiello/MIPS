//! Buttons and small controls (SS §3.3, WN §1.4).
//!
//! Stub → KIT: the bodies are plain egui widgets; KIT draws every kind and
//! size from the tokens.

use super::Icon;
use eframe::egui::{self, Response, RichText, Ui};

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

/// The height class of a button: 36 / 32 / 26 / 22 × s.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonSize {
    Header,
    Footer,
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

    fn text(&self) -> String {
        match self.key {
            Some(key) => format!("{}  {key}", self.label),
            None => self.label.to_string(),
        }
    }

    /// The width the button takes.
    pub fn measure(&self, ui: &Ui) -> f32 {
        // stub → KIT: measured with the button roles.
        let font = egui::TextStyle::Button.resolve(ui.style());
        let text = self.text();
        let color = ui.visuals().text_color();
        let width = ui.ctx().fonts_mut(|f| f.layout_no_wrap(text, font, color).size().x);
        let width = width + 2.0 * ui.spacing().button_padding.x;
        self.min_width.map_or(width, |min| width.max(min))
    }

    /// Draw the button (focusable; a disabled one still shows its tooltip).
    pub fn show(self, ui: &mut Ui) -> Response {
        // stub → KIT: kinds, sizes, icons and the focus ring.
        let mut button = egui::Button::new(self.text());
        if let Some(w) = self.min_width {
            button = button.min_size(egui::vec2(w, 0.0));
        }
        let mut response = ui.add_enabled(self.enabled, button);
        if let Some(tip) = self.tooltip {
            response = response.on_hover_text(tip);
        }
        match self.disabled_tip {
            Some(DisabledTip::Plain(tip)) => response.on_disabled_hover_text(tip),
            Some(DisabledTip::Dark { title, note }) => response.on_disabled_hover_text(format!("{title}\n{note}")),
            None => response,
        }
    }
}

/// A 16 px checkbox with a label.
pub fn checkbox16(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    // stub → KIT
    ui.checkbox(value, label)
}

/// A 14 px radio button with a label.
pub fn radio14(ui: &mut Ui, selected: bool, label: &str) -> Response {
    // stub → KIT
    ui.radio(selected, label)
}

/// A keyboard-shortcut chip ("F5", "Ctrl+S").
pub fn key_chip(ui: &mut Ui, text: &str) -> Response {
    // stub → KIT
    ui.label(RichText::new(text).monospace().weak())
}

/// A text link.
pub fn link(ui: &mut Ui, text: &str) -> Response {
    ui.link(text)
}

/// A small button (26 px rows in docks and dialogs).
pub fn small_button(ui: &mut Ui, text: &str, enabled: bool) -> Response {
    // stub → KIT
    ui.add_enabled(enabled, egui::Button::new(text).small())
}
