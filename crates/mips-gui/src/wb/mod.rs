//! The wb design-system kit: the widgets and text roles every surface is built from (SS §2–3).
//!
//! Every colour comes from `theme::palette(ui)`, every text size from a
//! [`TypeRole`] and every chrome size from [`Metrics`], so the kit follows the
//! theme (Light, Dark, Phosphor) and the user's text sizes. Glyphs that egui's
//! default fonts lack are painted ([`icons`], `text::label_with_glyphs`).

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
use eframe::egui::text::TextWrapping;
use eframe::egui::{self, Color32, CornerRadius, Margin, Rect, Response, Sense, Stroke, Ui, pos2};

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
    /// Tint, line and ink of the role (SS §3.7). The highlight line is `label`,
    /// or `hi_ink` where `label` would vanish into the tint.
    pub fn colors(self, p: &Palette) -> RoleColors {
        let (bg, line, ink) = match self {
            Role::Info => (p.info_bg, p.info_line, p.info_ink),
            Role::Hi => (p.hi_bg, if p.label == p.hi_bg { p.hi_ink } else { p.label }, p.hi_ink),
            Role::Warn => (p.warn_bg, p.warn, p.warn_ink),
            Role::Error => (p.error_bg, p.error, p.error_ink),
            Role::Ok => (p.ok_bg, p.ok, p.ok_ink),
            Role::Neutral => (p.raised, p.border, p.ink),
        };
        RoleColors { bg, line, ink }
    }
}

/// The painter of a kit control that picks its disabled colours from the
/// tokens: the ui's painter with a disabled ui's fade undone, so disabled text
/// is the `disabled` token (2.3–3.1 : 1, SS §1.2) and never faded again
/// below it. Other fades (an area fading in) stay.
pub fn token_painter(ui: &Ui) -> egui::Painter {
    let mut painter = ui.painter().clone();
    let alpha = ui.visuals().disabled_alpha();
    if !ui.is_enabled() && alpha > 0.0 {
        painter.set_opacity((painter.opacity() / alpha).min(1.0));
    }
    painter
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

/// Width of a card's accent bar (px, × chrome scale).
pub const CARD_BAR_W: f32 = 4.0;

/// A card: `panel` fill, 1 px `border`, and an optional 4 px accent bar on the
/// left edge; padding 10 × 12.
pub fn card<R>(ui: &mut Ui, accent: Option<Color32>, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R> {
    let p = palette(ui);
    let s = metrics(ui).s;
    let bar = if accent.is_some() { CARD_BAR_W * s } else { 0.0 };
    let margin = Margin {
        left: (12.0 * s + bar).round() as i8,
        right: (12.0 * s).round() as i8,
        top: (10.0 * s).round() as i8,
        bottom: (10.0 * s).round() as i8,
    };
    let inner = egui::Frame::new()
        .fill(p.panel)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(p.btn_radius)
        .inner_margin(margin)
        .show(ui, add);
    if let Some(color) = accent {
        let rect = inner.response.rect;
        let r = p.btn_radius;
        let bar_rect = Rect::from_min_max(rect.min, pos2(rect.left() + bar, rect.bottom()));
        let corners = CornerRadius { nw: r, sw: r, ne: 0, se: 0 };
        ui.painter().rect_filled(bar_rect, corners, color);
    }
    inner
}

/// One line of caps text in a role and colour (section labels, eyebrows).
fn caps_line(ui: &mut Ui, role: TypeRole, text: &str, color: Color32) -> Response {
    let laid = self::text::glyph_text(ui, role, text, color, TextWrapping::no_max_width());
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, color);
    }
    response
}

/// A section label: `Section` role, caps, +0.1 em, `ink` (CODE, LISTING, HISTORY).
pub fn section(ui: &mut Ui, text: &str) -> Response {
    let ink = palette(ui).ink;
    caps_line(ui, TypeRole::Section, text, ink)
}

/// An eyebrow label: `Eyebrow` role, caps, +0.08 em, in the tone's colour.
pub fn eyebrow(ui: &mut Ui, text: &str, tone: Tone) -> Response {
    let color = tone.color(&palette(ui));
    caps_line(ui, TypeRole::Eyebrow, text, color)
}

#[cfg(test)]
mod gallery;
#[cfg(test)]
mod tests;
