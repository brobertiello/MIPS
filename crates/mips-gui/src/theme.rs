//! Semantic colours shared by every panel, for dark and light themes.
//!
//! Every colour used for text has a contrast of at least 4.5:1 (WCAG AA for
//! body text) against the theme's panel, window and text-field backgrounds;
//! `theme_audit` checks it.

use eframe::egui::{Color32, Context, Ui};

/// Colours with a meaning. Use these instead of hard-coded colours so both
/// themes stay readable.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// Background tint for the row/line of the instruction about to execute.
    pub current_line_bg: Color32,
    /// Accent for the current-PC arrow/marker.
    pub pc_marker: Color32,
    /// Text colour for values that changed in the last step / run.
    pub changed: Color32,
    /// Background tint for changed values / recently written memory.
    pub changed_bg: Color32,
    /// Breakpoint dot.
    pub breakpoint: Color32,
    pub error: Color32,
    pub warning: Color32,
    pub success: Color32,
    pub info: Color32,
    /// De-emphasised text (addresses, zero bytes, hints).
    pub muted: Color32,
    // Syntax highlighting.
    pub syn_instruction: Color32,
    pub syn_pseudo: Color32,
    pub syn_directive: Color32,
    pub syn_register: Color32,
    pub syn_number: Color32,
    pub syn_string: Color32,
    pub syn_comment: Color32,
    pub syn_label: Color32,
    pub syn_macro: Color32,
    /// Distinct colours for instruction bit-fields (op, rs, rt, rd, shamt, funct / imm ...).
    pub fields: [Color32; 8],
}

pub const DARK: Palette = Palette {
    current_line_bg: Color32::from_rgba_premultiplied(70, 70, 20, 90),
    pc_marker: Color32::from_rgb(255, 214, 10),
    changed: Color32::from_rgb(255, 140, 90),
    changed_bg: Color32::from_rgba_premultiplied(110, 50, 20, 110),
    breakpoint: Color32::from_rgb(233, 83, 83),
    error: Color32::from_rgb(255, 95, 95),
    warning: Color32::from_rgb(240, 190, 70),
    success: Color32::from_rgb(110, 210, 120),
    info: Color32::from_rgb(120, 180, 255),
    muted: Color32::from_rgb(132, 132, 142),
    syn_instruction: Color32::from_rgb(86, 156, 214),
    syn_pseudo: Color32::from_rgb(78, 201, 176),
    syn_directive: Color32::from_rgb(197, 134, 192),
    syn_register: Color32::from_rgb(220, 220, 170),
    syn_number: Color32::from_rgb(181, 206, 168),
    syn_string: Color32::from_rgb(206, 145, 120),
    syn_comment: Color32::from_rgb(106, 153, 85),
    syn_label: Color32::from_rgb(255, 198, 109),
    syn_macro: Color32::from_rgb(200, 120, 230),
    fields: [
        Color32::from_rgb(230, 110, 110),
        Color32::from_rgb(110, 180, 240),
        Color32::from_rgb(120, 210, 130),
        Color32::from_rgb(235, 190, 80),
        Color32::from_rgb(190, 140, 235),
        Color32::from_rgb(90, 210, 210),
        Color32::from_rgb(240, 150, 200),
        Color32::from_rgb(170, 170, 170),
    ],
};

pub const LIGHT: Palette = Palette {
    current_line_bg: Color32::from_rgba_unmultiplied_const(250, 235, 120, 150),
    pc_marker: Color32::from_rgb(155, 97, 0),
    changed: Color32::from_rgb(200, 60, 0),
    changed_bg: Color32::from_rgba_unmultiplied_const(255, 200, 160, 160),
    breakpoint: Color32::from_rgb(210, 30, 30),
    error: Color32::from_rgb(200, 30, 30),
    warning: Color32::from_rgb(150, 95, 0),
    success: Color32::from_rgb(15, 120, 35),
    info: Color32::from_rgb(20, 90, 200),
    muted: Color32::from_rgb(105, 105, 115),
    syn_instruction: Color32::from_rgb(0, 70, 190),
    syn_pseudo: Color32::from_rgb(0, 122, 112),
    syn_directive: Color32::from_rgb(140, 40, 150),
    syn_register: Color32::from_rgb(130, 90, 0),
    syn_number: Color32::from_rgb(20, 120, 60),
    syn_string: Color32::from_rgb(170, 60, 20),
    syn_comment: Color32::from_rgb(75, 115, 60),
    syn_label: Color32::from_rgb(170, 85, 0),
    syn_macro: Color32::from_rgb(130, 40, 190),
    fields: [
        Color32::from_rgb(190, 40, 40),
        Color32::from_rgb(20, 100, 200),
        Color32::from_rgb(18, 125, 45),
        Color32::from_rgb(145, 102, 0),
        Color32::from_rgb(130, 60, 190),
        Color32::from_rgb(0, 122, 122),
        Color32::from_rgb(190, 50, 130),
        Color32::from_rgb(100, 100, 100),
    ],
};

/// Palette matching the context's current visuals.
pub fn palette_ctx(ctx: &Context) -> Palette {
    if ctx.global_style().visuals.dark_mode { DARK } else { LIGHT }
}

/// Palette matching the ui's current visuals.
pub fn palette(ui: &Ui) -> Palette {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}
