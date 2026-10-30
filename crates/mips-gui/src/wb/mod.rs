//! The wb design-system kit: the widgets and text roles every surface is built from (SS §2–3).
//!
//! CONTRACTS declares every item with its frozen signature and the simplest
//! egui body; KIT (wave 2) gives them the designed look (stub → KIT).

pub mod banner;
pub mod bitfields;
pub mod button;
pub mod canvas;
pub mod chip;
pub mod focus;
pub mod icons;
pub mod input;
pub mod menu;
pub mod metrics;
pub mod space;
pub mod table;
pub mod tabs;
pub mod text;
pub mod tooltip;
pub mod window;

pub use icons::Icon;
pub use metrics::{Metrics, metrics};
pub use text::TypeRole;

use crate::theme::{Palette, palette};
use eframe::egui::{self, Color32, Margin, Response, Ui};

/// A text colour by meaning.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tone {
    Normal,
    Body,
    Muted,
    Faint,
    Disabled,
    Accent,
    Label,
    Ok,
    Warn,
    Error,
    Hi,
}

impl Tone {
    /// The token of this tone (`Normal` = ink, `Hi` = hi_ink).
    pub fn color(self, p: &Palette) -> Color32 {
        match self {
            Tone::Normal => p.ink,
            Tone::Body => p.body,
            Tone::Muted => p.muted,
            Tone::Faint => p.faint,
            Tone::Disabled => p.disabled,
            Tone::Accent => p.accent,
            Tone::Label => p.label,
            Tone::Ok => p.ok,
            Tone::Warn => p.warn,
            Tone::Error => p.error,
            Tone::Hi => p.hi_ink,
        }
    }
}

/// The role of a tinted strip (banners, notices; SS §3.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role {
    Info,
    Hi,
    Warn,
    Error,
    Ok,
    Neutral,
}

/// Background, line and text colour of a [`Role`].
pub struct RoleColors {
    pub bg: Color32,
    pub line: Color32,
    pub ink: Color32,
}

impl Role {
    pub fn colors(self, p: &Palette) -> RoleColors {
        let (bg, line, ink) = match self {
            Role::Info => (p.info_bg, p.info_line, p.info_ink),
            Role::Hi => (p.hi_bg, p.label, p.hi_ink),
            Role::Warn => (p.warn_bg, p.warn, p.warn_ink),
            Role::Error => (p.error_bg, p.error, p.error_ink),
            Role::Ok => (p.ok_bg, p.ok, p.ok_ink),
            Role::Neutral => (p.raised, p.border, p.ink),
        };
        RoleColors { bg, line, ink }
    }
}

/// Panel fill, frame stroke, radius.
pub fn panel_frame(p: &Palette) -> egui::Frame {
    egui::Frame::new().fill(p.panel).stroke(p.frame).corner_radius(p.radius)
}

/// Panel fill, 2 px stroke, `shadow_pop`.
pub fn popover_frame(p: &Palette, stroke: Color32) -> egui::Frame {
    egui::Frame::new()
        .fill(p.panel)
        .stroke(egui::Stroke::new(2.0, stroke))
        .corner_radius(p.radius)
        .shadow(p.shadow_pop)
        .inner_margin(Margin::same(8))
}

/// A card: 1 px border and a 4 px left accent bar.
pub fn card<R>(ui: &mut Ui, accent: Option<Color32>, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    // stub → KIT: the accent bar is not painted yet.
    let _ = accent;
    let p = palette(ui);
    egui::Frame::new()
        .fill(p.panel)
        .stroke(egui::Stroke::new(1.0, p.border))
        .corner_radius(p.radius)
        .inner_margin(Margin::same(8))
        .show(ui, add)
}

/// A section label: `Section` role, caps.
pub fn section(ui: &mut Ui, text: &str) -> Response {
    // stub → KIT
    let rich = self::text::rich(ui, TypeRole::Section, text.to_uppercase()).strong();
    ui.label(rich)
}

/// An eyebrow label: `Eyebrow` role, caps, in the tone's colour.
pub fn eyebrow(ui: &mut Ui, text: &str, tone: Tone) -> Response {
    // stub → KIT
    let color = tone.color(&palette(ui));
    let rich = self::text::rich(ui, TypeRole::Eyebrow, text.to_uppercase()).color(color);
    ui.label(rich)
}
