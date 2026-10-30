//! Painted icons for the glyphs egui's default fonts lack (SS §3.2, WN §1.3).
//!
//! Stub → KIT: [`paint`] draws nothing yet; KIT adds the vector painters.

use super::TypeRole;
use eframe::egui::{Color32, Painter, Pos2, Rect, Response, Sense, Ui, vec2};

/// Every painted icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    CaretDown,
    CaretUp,
    CaretRight,
    CaretLeft,
    ChevronLeft,
    ChevronRight,
    Back,
    Play,
    Pause,
    Stop,
    Dot,
    Ring,
    HalfDot,
    QuarterDot,
    Triangle,
    TriangleDown,
    Cross,
    Check,
    CheckRound,
    Box,
    BoxChecked,
    Bolt,
    StepOver,
    StepOut,
    Refresh,
    Undo,
    Redo,
    Expand,
    ArrowRight,
    ArrowLeft,
    ArrowUp,
    ArrowDown,
    Return,
    Gear,
    Info,
    Warn,
    Question,
    Hourglass,
    Pencil,
    Diamond,
    DiamondOutline,
    Square,
    Function,
    Search,
    Ellipsis,
}

/// Paint `icon` sized to `rect`.
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32) {
    // stub → KIT: the vector painters.
    let _ = (painter, rect, icon, color);
}

/// A filled disc with an icon on it.
pub fn disc(painter: &Painter, center: Pos2, radius: f32, bg: Color32, icon: Icon, fg: Color32) {
    painter.circle_filled(center, radius, bg);
    let r = radius * 0.6;
    paint(painter, Rect::from_center_size(center, vec2(2.0 * r, 2.0 * r)), icon, fg);
}

/// An icon of `size` points placed like a glyph in the layout.
pub fn inline(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    paint(ui.painter(), rect, icon, color);
    response
}

/// An icon followed by a label in a role's font.
pub fn icon_label(ui: &mut Ui, icon: Icon, text: &str, role: TypeRole, color: Color32) -> Response {
    let size = super::text::font(ui, role).size * 0.8;
    ui.horizontal(|ui| {
        inline(ui, icon, size, color);
        let rich = super::text::rich(ui, role, text).color(color);
        ui.label(rich)
    })
    .inner
}

/// The icon painted in place of a glyph inside running text.
pub fn glyph_icon(ch: char) -> Option<Icon> {
    // stub → KIT: the list may grow (★ has no icon yet).
    Some(match ch {
        '▾' => Icon::CaretDown,
        '▸' => Icon::CaretRight,
        '◂' => Icon::CaretLeft,
        '●' => Icon::Dot,
        '○' => Icon::Ring,
        '◐' => Icon::HalfDot,
        '◔' => Icon::QuarterDot,
        '▲' => Icon::Triangle,
        '▼' => Icon::TriangleDown,
        '✕' | '✖' => Icon::Cross,
        '✓' => Icon::Check,
        '✔' => Icon::CheckRound,
        '◀' => Icon::Back,
        '▶' => Icon::Play,
        '❚' => Icon::Pause,
        '⤢' => Icon::Expand,
        '→' => Icon::ArrowRight,
        '←' => Icon::ArrowLeft,
        '↑' => Icon::ArrowUp,
        '↓' => Icon::ArrowDown,
        '⮩' => Icon::StepOver,
        '↺' | '↶' => Icon::Undo,
        '↻' => Icon::Refresh,
        '↷' => Icon::Redo,
        '⚙' => Icon::Gear,
        '⚠' => Icon::Warn,
        '⏳' => Icon::Hourglass,
        '✎' => Icon::Pencil,
        '◆' => Icon::Diamond,
        '◇' => Icon::DiamondOutline,
        '■' => Icon::Square,
        'ƒ' => Icon::Function,
        '⌕' => Icon::Search,
        '⋯' => Icon::Ellipsis,
        _ => return None,
    })
}
