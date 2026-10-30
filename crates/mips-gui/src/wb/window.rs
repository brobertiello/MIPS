//! Window chrome: modals and tool windows (WN §1.4).
//!
//! Stub → KIT: both are plain `egui::Window`s (no scrim, no in-frame title bar).

use super::Tone;
use crate::theme::palette;
use eframe::egui::{self, Context, Key, Modifiers, Pos2, Rect, RichText, Ui, Vec2, vec2};

/// How dark the backdrop behind a modal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scrim {
    Soft,
    Normal,
    Strong,
}

/// Why a modal closed this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    None,
    Esc,
    Backdrop,
    CloseButton,
}

/// A modal window.
#[derive(Clone, Copy, Debug)]
pub struct ModalSpec<'a> {
    pub id: egui::Id,
    pub title: &'a str,
    pub subtitle: Option<&'a str>,
    pub size: Vec2,
    pub scrim: Scrim,
    pub caption_above: Option<&'a str>,
    pub close_on_backdrop: bool,
    pub title_h: f32,
}

/// Draw a modal; returns the body's result and why it closed (if it did).
pub fn modal<R>(
    ctx: &Context,
    spec: ModalSpec<'_>,
    title_extras: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui) -> R,
) -> (Option<R>, CloseReason) {
    // stub → KIT: scrim, caption above, backdrop clicks.
    let mut open = true;
    let size = clamp_window(ctx, spec.size);
    let inner = egui::Window::new(spec.title)
        .id(spec.id)
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .default_size(size)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            if let Some(subtitle) = spec.subtitle {
                ui.label(RichText::new(subtitle).weak());
            }
            ui.horizontal(title_extras);
            body(ui)
        });
    let mut reason = if open { CloseReason::None } else { CloseReason::CloseButton };
    if reason == CloseReason::None && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        reason = CloseReason::Esc;
    }
    (inner.and_then(|r| r.inner), reason)
}

/// Where a tool window first appears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolAnchor {
    Center,
    At(Pos2),
    /// Below the right edge of a rect (e.g. its header button), offset by the vector.
    BelowRightOf(Rect, Vec2),
}

/// A non-modal tool window.
#[derive(Clone, Copy, Debug)]
pub struct ToolSpec<'a> {
    pub id: egui::Id,
    pub title: &'a str,
    pub subtitle: Option<&'a str>,
    pub width: f32,
    pub anchor: ToolAnchor,
    pub resizable: bool,
    pub title_h: f32,
}

/// Draw a tool window while `open`; returns the body's result.
pub fn tool_window<R>(
    ctx: &Context,
    open: &mut bool,
    spec: ToolSpec<'_>,
    title_extras: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    // stub → KIT: the in-frame title bar.
    let mut window = egui::Window::new(spec.title)
        .id(spec.id)
        .open(open)
        .collapsible(false)
        .resizable(spec.resizable)
        .default_width(spec.width);
    window = match spec.anchor {
        ToolAnchor::Center => window.default_pos(ctx.content_rect().center() - vec2(spec.width / 2.0, 120.0)),
        ToolAnchor::At(pos) => window.default_pos(pos),
        ToolAnchor::BelowRightOf(rect, offset) => window.default_pos(rect.right_bottom() + offset),
    };
    window
        .show(ctx, |ui| {
            if let Some(subtitle) = spec.subtitle {
                ui.label(RichText::new(subtitle).weak());
            }
            ui.horizontal(title_extras);
            body(ui)
        })
        .and_then(|r| r.inner)
}

/// A section title inside a window.
pub fn section_title(ui: &mut Ui, text: &str, tone: Tone) {
    // stub → KIT
    let color = tone.color(&palette(ui));
    ui.label(RichText::new(text).strong().color(color));
}

/// A window's footer row.
pub fn footer(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    // stub → KIT
    ui.separator();
    ui.horizontal(add);
}

/// `size`, shrunk to fit the window with a margin.
pub fn clamp_window(ctx: &Context, size: Vec2) -> Vec2 {
    let avail = ctx.content_rect().size() - vec2(32.0, 32.0);
    size.min(avail.max(vec2(200.0, 150.0)))
}
