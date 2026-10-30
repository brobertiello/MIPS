//! Design tokens: the semantic colours, strokes, shadows and geometry shared
//! by every surface, for the Light, Dark and Phosphor themes (PLAN §3 C1).
//!
//! Every colour used for text has a contrast of at least 4.5:1 (WCAG AA for
//! body text) against the theme's panel, window and text-field backgrounds;
//! `theme_audit` checks it.
//!
//! The canonical token names (`panel`, `ink`, `accent`, `cur_bg`, …) are the
//! design system's. The legacy names (`current_line_bg`, `pc_marker`,
//! `changed`, …) hold identical values, so code that still uses them restyles
//! for free; new code uses the canonical names.
//!
//! Transitional values (CONTRACTS): the legacy tokens keep their values, and
//! every new token takes the nearest existing token or egui's default visuals.
//! PHOSPHOR is DARK with its own id. TOKENS sets the exact values of every
//! theme (stub → TOKENS).

use eframe::egui::{self, Color32, Context, Shadow, Stroke, Ui};

/// Which palette a style uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeId {
    Light,
    Dark,
    Phosphor,
}

impl ThemeId {
    /// The palette of this theme.
    pub fn palette(self) -> &'static Palette {
        match self {
            ThemeId::Light => &LIGHT,
            ThemeId::Dark => &DARK,
            ThemeId::Phosphor => &PHOSPHOR,
        }
    }

    /// The theme a style's visuals were built from: `!dark_mode` is Light; a
    /// dark style whose panel fill is Phosphor's panel is Phosphor; else Dark.
    pub fn from_visuals(v: &egui::Visuals) -> ThemeId {
        if !v.dark_mode {
            ThemeId::Light
        } else if v.panel_fill == PHOSPHOR.panel && PHOSPHOR.panel != DARK.panel {
            // stub → TOKENS: the guard goes once PHOSPHOR has its own panel colour.
            ThemeId::Phosphor
        } else {
            ThemeId::Dark
        }
    }
}

/// The stages of the pipeline diagram (index into [`Palette::stage`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipeStage {
    If,
    Id,
    Ex,
    Mem,
    Wb,
    Stall,
    Flushed,
}

/// Syntax-highlighting colours.
#[derive(Clone, Copy, Debug)]
pub struct Syn {
    pub ins: Color32,
    pub pseudo: Color32,
    pub dir: Color32,
    pub reg: Color32,
    pub num: Color32,
    pub string: Color32,
    pub com: Color32,
    pub lab: Color32,
    pub mac: Color32,
}

/// Every design token of one theme. Use these instead of hard-coded colours
/// so all themes stay readable.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub id: ThemeId,
    // surfaces
    pub canvas: Color32,
    pub grid: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub field: Color32,
    pub input_bg: Color32,
    // text
    pub ink: Color32,
    pub body: Color32,
    /// De-emphasised text (addresses, zero bytes, hints).
    pub muted: Color32,
    pub faint: Color32,
    pub disabled: Color32,
    // accent and highlight
    pub accent: Color32,
    pub on_accent: Color32,
    pub label: Color32,
    pub hi_bg: Color32,
    pub hi_ink: Color32,
    // lines
    pub border: Color32,
    pub dashed: Color32,
    pub cell_border: Color32,
    pub disabled_border: Color32,
    pub frame: Stroke,
    pub rule: Stroke,
    pub header_rule: Stroke,
    pub control_border: Stroke,
    // roles
    pub error: Color32,
    pub error_bg: Color32,
    pub error_ink: Color32,
    pub on_error: Color32,
    pub ok: Color32,
    pub ok_bg: Color32,
    pub ok_ink: Color32,
    pub warn: Color32,
    pub warn_bg: Color32,
    pub warn_ink: Color32,
    pub info_bg: Color32,
    pub info_line: Color32,
    pub info_ink: Color32,
    // status bar
    pub status_bg: Color32,
    pub status_fg: Color32,
    pub status_ok: Color32,
    pub status_warn: Color32,
    pub status_error: Color32,
    pub status_info: Color32,
    // breakpoints and focus
    pub bp: Color32,
    pub bp_off: Color32,
    pub bp_ghost: Color32,
    pub focus: Color32,
    pub focus_dashed: bool,
    // buttons and tabs
    pub primary_bg: Color32,
    pub primary_fg: Color32,
    pub on_primary_muted: Color32,
    pub pause_bg: Color32,
    pub pause_fg: Color32,
    pub tab_on_bg: Color32,
    pub tab_on_fg: Color32,
    pub tab_bar: Color32,
    pub btn_bg: Color32,
    pub btn_hover: Color32,
    pub btn_border: Color32,
    pub btn_border_w: f32,
    pub key: Color32,
    pub key_off: Color32,
    // code-line states
    pub cur_bg: Color32,
    pub cur_bar: Color32,
    pub cur_ink: Option<Color32>,
    pub run_bg: Color32,
    pub run_bar: Color32,
    pub bad_bg: Color32,
    pub warn_line_bg: Color32,
    pub token_hover_bg: Color32,
    pub expansion_bg: Color32,
    // changed values
    pub chg_stroke: Stroke,
    pub chg_bg: Color32,
    pub chg_name: Color32,
    pub chg_value: Color32,
    // datapath
    pub cpu_border: Color32,
    pub cpu_bg: Color32,
    pub cpu_fg: Color32,
    pub mem_border: Color32,
    pub mem_bg: Color32,
    pub mem_fg: Color32,
    pub off_border: Color32,
    pub off_fg: Color32,
    // device screen
    pub screen: Color32,
    pub screen_fg: Color32,
    // geometry and depth
    pub radius: u8,
    pub btn_radius: u8,
    pub shadow: Shadow,
    pub shadow_menu: Shadow,
    pub shadow_pop: Shadow,
    pub shadow_context: Shadow,
    pub scrim_soft: Color32,
    pub scrim: Color32,
    pub scrim_strong: Color32,
    pub on_scrim: Color32,
    // syntax and data colours
    pub syn: Syn,
    /// 600 Light/Dark, 700 Phosphor (instructions and labels).
    pub syn_strong_weight: u16,
    /// Index = `PipeStage as usize`, (bg, fg).
    pub stage: [(Color32, Color32); 7],
    /// Distinct colours for instruction bit-fields (op, rs, rt, rd, shamt, funct / imm ...).
    pub fields: [Color32; 8],
    // legacy aliases: identical values, kept so untouched code restyles for free
    /// = `cur_bg`: background tint for the row/line of the instruction about to execute.
    pub current_line_bg: Color32,
    /// = `cur_bar`: accent for the current-PC arrow/marker.
    pub pc_marker: Color32,
    /// = `hi_ink`: text colour for values that changed in the last step / run.
    pub changed: Color32,
    /// = `hi_bg`: background tint for changed values / recently written memory.
    pub changed_bg: Color32,
    /// = `bp`: breakpoint dot.
    pub breakpoint: Color32,
    /// = `warn`.
    pub warning: Color32,
    /// = `ok`.
    pub success: Color32,
    /// = `accent`.
    pub info: Color32,
    pub syn_instruction: Color32,
    pub syn_pseudo: Color32,
    pub syn_directive: Color32,
    pub syn_register: Color32,
    pub syn_number: Color32,
    pub syn_string: Color32,
    pub syn_comment: Color32,
    pub syn_label: Color32,
    pub syn_macro: Color32,
}

impl Palette {
    /// `(bg, fg)` of a pipeline stage chip.
    pub fn stage(&self, s: PipeStage) -> (Color32, Color32) {
        self.stage[s as usize]
    }

    pub fn is_phosphor(&self) -> bool {
        self.id == ThemeId::Phosphor
    }
}

/// The design system's name for the palette (sibling specs say `Tokens`).
pub type Tokens = Palette;

const fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke { width, color }
}

const fn shadow(offset: [i8; 2], blur: u8, alpha: u8) -> Shadow {
    Shadow { offset, blur, spread: 0, color: Color32::from_black_alpha(alpha) }
}

const fn tint(r: u8, g: u8, b: u8, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied_const(r, g, b, a)
}

// Dark values (legacy tokens unchanged; new tokens from egui's dark visuals).
const D_ERROR: Color32 = Color32::from_rgb(255, 95, 95);
const D_WARNING: Color32 = Color32::from_rgb(240, 190, 70);
const D_SUCCESS: Color32 = Color32::from_rgb(110, 210, 120);
const D_INFO: Color32 = Color32::from_rgb(120, 180, 255);
const D_MUTED: Color32 = Color32::from_rgb(132, 132, 142);
const D_CHANGED: Color32 = Color32::from_rgb(255, 140, 90);
const D_CHANGED_BG: Color32 = Color32::from_rgba_premultiplied(110, 50, 20, 110);
const D_BREAKPOINT: Color32 = Color32::from_rgb(233, 83, 83);
const D_CUR_BG: Color32 = Color32::from_rgba_premultiplied(70, 70, 20, 90);
const D_PC: Color32 = Color32::from_rgb(255, 214, 10);
const D_SYN: Syn = Syn {
    ins: Color32::from_rgb(86, 156, 214),
    pseudo: Color32::from_rgb(78, 201, 176),
    dir: Color32::from_rgb(197, 134, 192),
    reg: Color32::from_rgb(220, 220, 170),
    num: Color32::from_rgb(181, 206, 168),
    string: Color32::from_rgb(206, 145, 120),
    com: Color32::from_rgb(106, 153, 85),
    lab: Color32::from_rgb(255, 198, 109),
    mac: Color32::from_rgb(200, 120, 230),
};
const D_PANEL: Color32 = Color32::from_gray(27);
const D_INK: Color32 = Color32::from_gray(230);

pub const DARK: Palette = Palette {
    id: ThemeId::Dark,
    canvas: Color32::from_gray(20),
    grid: Color32::from_gray(35),
    panel: D_PANEL,
    raised: Color32::from_gray(35),
    field: Color32::from_gray(10),
    input_bg: Color32::from_gray(10),
    ink: D_INK,
    body: Color32::from_gray(190),
    muted: D_MUTED,
    faint: Color32::from_gray(115),
    disabled: Color32::from_gray(95),
    accent: D_INFO,
    on_accent: Color32::from_gray(10),
    label: D_SYN.lab,
    hi_bg: D_CHANGED_BG,
    hi_ink: D_CHANGED,
    border: Color32::from_gray(60),
    dashed: Color32::from_gray(60),
    cell_border: Color32::from_gray(45),
    disabled_border: Color32::from_gray(50),
    frame: stroke(1.0, Color32::from_gray(60)),
    rule: stroke(1.0, Color32::from_gray(50)),
    header_rule: stroke(1.0, Color32::from_gray(60)),
    control_border: stroke(1.0, Color32::from_gray(80)),
    error: D_ERROR,
    error_bg: tint(255, 95, 95, 40),
    error_ink: D_ERROR,
    on_error: Color32::from_gray(10),
    ok: D_SUCCESS,
    ok_bg: tint(110, 210, 120, 36),
    ok_ink: D_SUCCESS,
    warn: D_WARNING,
    warn_bg: tint(240, 190, 70, 36),
    warn_ink: D_WARNING,
    info_bg: tint(120, 180, 255, 36),
    info_line: D_INFO,
    info_ink: D_INFO,
    status_bg: Color32::from_gray(20),
    status_fg: Color32::from_gray(200),
    status_ok: D_SUCCESS,
    status_warn: D_WARNING,
    status_error: D_ERROR,
    status_info: D_INFO,
    bp: D_BREAKPOINT,
    bp_off: D_MUTED,
    bp_ghost: tint(233, 83, 83, 90),
    focus: D_INFO,
    focus_dashed: false,
    primary_bg: D_INFO,
    primary_fg: Color32::from_gray(10),
    on_primary_muted: Color32::from_gray(45),
    pause_bg: D_WARNING,
    pause_fg: Color32::from_gray(10),
    tab_on_bg: D_PANEL,
    tab_on_fg: D_INK,
    tab_bar: Color32::from_gray(22),
    btn_bg: Color32::from_gray(60),
    btn_hover: Color32::from_gray(70),
    btn_border: Color32::from_gray(80),
    btn_border_w: 1.0,
    key: D_MUTED,
    key_off: Color32::from_gray(95),
    cur_bg: D_CUR_BG,
    cur_bar: D_PC,
    cur_ink: None,
    run_bg: tint(110, 210, 120, 30),
    run_bar: D_SUCCESS,
    bad_bg: tint(255, 95, 95, 36),
    warn_line_bg: tint(240, 190, 70, 30),
    token_hover_bg: Color32::from_gray(50),
    expansion_bg: Color32::from_gray(32),
    chg_stroke: stroke(1.0, D_CHANGED),
    chg_bg: D_CHANGED_BG,
    chg_name: D_CHANGED,
    chg_value: D_CHANGED,
    cpu_border: D_INFO,
    cpu_bg: tint(120, 180, 255, 24),
    cpu_fg: D_INK,
    mem_border: D_SYN.pseudo,
    mem_bg: tint(78, 201, 176, 24),
    mem_fg: D_INK,
    off_border: Color32::from_gray(60),
    off_fg: D_MUTED,
    screen: Color32::BLACK,
    screen_fg: D_SUCCESS,
    radius: 2,
    btn_radius: 2,
    shadow: shadow([10, 20], 15, 96),
    shadow_menu: shadow([6, 10], 8, 96),
    shadow_pop: shadow([6, 10], 8, 96),
    shadow_context: shadow([6, 10], 8, 96),
    scrim_soft: Color32::from_black_alpha(60),
    scrim: Color32::from_black_alpha(110),
    scrim_strong: Color32::from_black_alpha(160),
    on_scrim: Color32::WHITE,
    syn: D_SYN,
    syn_strong_weight: 600,
    stage: [
        (tint(120, 180, 255, 40), D_INFO),
        (tint(78, 201, 176, 40), D_SYN.pseudo),
        (tint(240, 190, 70, 40), D_WARNING),
        (tint(197, 134, 192, 40), D_SYN.dir),
        (tint(110, 210, 120, 40), D_SUCCESS),
        (Color32::from_gray(45), D_MUTED),
        (tint(255, 95, 95, 40), D_ERROR),
    ],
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
    current_line_bg: D_CUR_BG,
    pc_marker: D_PC,
    changed: D_CHANGED,
    changed_bg: D_CHANGED_BG,
    breakpoint: D_BREAKPOINT,
    warning: D_WARNING,
    success: D_SUCCESS,
    info: D_INFO,
    syn_instruction: D_SYN.ins,
    syn_pseudo: D_SYN.pseudo,
    syn_directive: D_SYN.dir,
    syn_register: D_SYN.reg,
    syn_number: D_SYN.num,
    syn_string: D_SYN.string,
    syn_comment: D_SYN.com,
    syn_label: D_SYN.lab,
    syn_macro: D_SYN.mac,
};

// Light values (legacy tokens unchanged; new tokens from egui's light visuals).
const L_ERROR: Color32 = Color32::from_rgb(200, 30, 30);
const L_WARNING: Color32 = Color32::from_rgb(150, 95, 0);
const L_SUCCESS: Color32 = Color32::from_rgb(15, 120, 35);
const L_INFO: Color32 = Color32::from_rgb(20, 90, 200);
const L_MUTED: Color32 = Color32::from_rgb(105, 105, 115);
const L_CHANGED: Color32 = Color32::from_rgb(200, 60, 0);
const L_CHANGED_BG: Color32 = Color32::from_rgba_unmultiplied_const(255, 200, 160, 160);
const L_BREAKPOINT: Color32 = Color32::from_rgb(210, 30, 30);
const L_CUR_BG: Color32 = Color32::from_rgba_unmultiplied_const(250, 235, 120, 150);
const L_PC: Color32 = Color32::from_rgb(155, 97, 0);
const L_SYN: Syn = Syn {
    ins: Color32::from_rgb(0, 70, 190),
    pseudo: Color32::from_rgb(0, 122, 112),
    dir: Color32::from_rgb(140, 40, 150),
    reg: Color32::from_rgb(130, 90, 0),
    num: Color32::from_rgb(20, 120, 60),
    string: Color32::from_rgb(170, 60, 20),
    com: Color32::from_rgb(75, 115, 60),
    lab: Color32::from_rgb(170, 85, 0),
    mac: Color32::from_rgb(130, 40, 190),
};
const L_PANEL: Color32 = Color32::from_gray(248);
const L_INK: Color32 = Color32::from_gray(20);

pub const LIGHT: Palette = Palette {
    id: ThemeId::Light,
    canvas: Color32::from_gray(238),
    grid: Color32::from_gray(225),
    panel: L_PANEL,
    raised: Color32::from_gray(240),
    field: Color32::WHITE,
    input_bg: Color32::WHITE,
    ink: L_INK,
    body: Color32::from_gray(60),
    muted: L_MUTED,
    faint: Color32::from_gray(130),
    disabled: Color32::from_gray(150),
    accent: L_INFO,
    on_accent: Color32::WHITE,
    label: L_SYN.lab,
    hi_bg: L_CHANGED_BG,
    hi_ink: L_CHANGED,
    border: Color32::from_gray(190),
    dashed: Color32::from_gray(190),
    cell_border: Color32::from_gray(215),
    disabled_border: Color32::from_gray(210),
    frame: stroke(1.0, Color32::from_gray(190)),
    rule: stroke(1.0, Color32::from_gray(210)),
    header_rule: stroke(1.0, Color32::from_gray(190)),
    control_border: stroke(1.0, Color32::from_gray(160)),
    error: L_ERROR,
    error_bg: tint(200, 30, 30, 28),
    error_ink: L_ERROR,
    on_error: Color32::WHITE,
    ok: L_SUCCESS,
    ok_bg: tint(15, 120, 35, 28),
    ok_ink: L_SUCCESS,
    warn: L_WARNING,
    warn_bg: tint(150, 95, 0, 28),
    warn_ink: L_WARNING,
    info_bg: tint(20, 90, 200, 24),
    info_line: L_INFO,
    info_ink: L_INFO,
    status_bg: Color32::from_gray(235),
    status_fg: Color32::from_gray(40),
    status_ok: L_SUCCESS,
    status_warn: L_WARNING,
    status_error: L_ERROR,
    status_info: L_INFO,
    bp: L_BREAKPOINT,
    bp_off: L_MUTED,
    bp_ghost: tint(210, 30, 30, 80),
    focus: L_INFO,
    focus_dashed: false,
    primary_bg: L_INFO,
    primary_fg: Color32::WHITE,
    on_primary_muted: Color32::from_gray(220),
    pause_bg: L_WARNING,
    pause_fg: Color32::WHITE,
    tab_on_bg: L_PANEL,
    tab_on_fg: L_INK,
    tab_bar: Color32::from_gray(235),
    btn_bg: Color32::from_gray(230),
    btn_hover: Color32::from_gray(220),
    btn_border: Color32::from_gray(190),
    btn_border_w: 1.0,
    key: L_MUTED,
    key_off: Color32::from_gray(150),
    cur_bg: L_CUR_BG,
    cur_bar: L_PC,
    cur_ink: None,
    run_bg: tint(15, 120, 35, 24),
    run_bar: L_SUCCESS,
    bad_bg: tint(200, 30, 30, 28),
    warn_line_bg: tint(150, 95, 0, 24),
    token_hover_bg: Color32::from_gray(225),
    expansion_bg: Color32::from_gray(242),
    chg_stroke: stroke(1.0, L_CHANGED),
    chg_bg: L_CHANGED_BG,
    chg_name: L_CHANGED,
    chg_value: L_CHANGED,
    cpu_border: L_INFO,
    cpu_bg: tint(20, 90, 200, 20),
    cpu_fg: L_INK,
    mem_border: L_SYN.pseudo,
    mem_bg: tint(0, 122, 112, 20),
    mem_fg: L_INK,
    off_border: Color32::from_gray(190),
    off_fg: L_MUTED,
    screen: Color32::BLACK,
    screen_fg: Color32::from_rgb(110, 210, 120),
    radius: 2,
    btn_radius: 2,
    shadow: shadow([10, 20], 15, 25),
    shadow_menu: shadow([6, 10], 8, 25),
    shadow_pop: shadow([6, 10], 8, 25),
    shadow_context: shadow([6, 10], 8, 25),
    scrim_soft: Color32::from_black_alpha(40),
    scrim: Color32::from_black_alpha(80),
    scrim_strong: Color32::from_black_alpha(130),
    on_scrim: Color32::WHITE,
    syn: L_SYN,
    syn_strong_weight: 600,
    stage: [
        (tint(20, 90, 200, 30), L_INFO),
        (tint(0, 122, 112, 30), L_SYN.pseudo),
        (tint(150, 95, 0, 30), L_WARNING),
        (tint(140, 40, 150, 30), L_SYN.dir),
        (tint(15, 120, 35, 30), L_SUCCESS),
        (Color32::from_gray(230), L_MUTED),
        (tint(200, 30, 30, 30), L_ERROR),
    ],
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
    current_line_bg: L_CUR_BG,
    pc_marker: L_PC,
    changed: L_CHANGED,
    changed_bg: L_CHANGED_BG,
    breakpoint: L_BREAKPOINT,
    warning: L_WARNING,
    success: L_SUCCESS,
    info: L_INFO,
    syn_instruction: L_SYN.ins,
    syn_pseudo: L_SYN.pseudo,
    syn_directive: L_SYN.dir,
    syn_register: L_SYN.reg,
    syn_number: L_SYN.num,
    syn_string: L_SYN.string,
    syn_comment: L_SYN.com,
    syn_label: L_SYN.lab,
    syn_macro: L_SYN.mac,
};

/// The Phosphor (green-screen) theme. Stub → TOKENS: DARK with its own id
/// until the exact values land.
pub const PHOSPHOR: Palette = Palette { id: ThemeId::Phosphor, syn_strong_weight: 700, ..DARK };

/// Palette matching the context's current visuals.
pub fn palette_ctx(ctx: &Context) -> Palette {
    *ThemeId::from_visuals(&ctx.global_style().visuals).palette()
}

/// Palette matching the ui's current visuals.
pub fn palette(ui: &Ui) -> Palette {
    *ThemeId::from_visuals(ui.visuals()).palette()
}

/// The design-system name of [`palette`].
pub fn tokens(ui: &Ui) -> Palette {
    palette(ui)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_aliases_equal_their_canonical_tokens() {
        for p in [LIGHT, DARK, PHOSPHOR] {
            assert_eq!(p.current_line_bg, p.cur_bg);
            assert_eq!(p.pc_marker, p.cur_bar);
            assert_eq!(p.changed, p.hi_ink);
            assert_eq!(p.changed_bg, p.hi_bg);
            assert_eq!(p.breakpoint, p.bp);
            assert_eq!(p.warning, p.warn);
            assert_eq!(p.success, p.ok);
            assert_eq!(p.info, p.accent);
            assert_eq!(p.syn_instruction, p.syn.ins);
            assert_eq!(p.syn_label, p.syn.lab);
        }
    }

    #[test]
    fn palette_follows_the_visuals() {
        assert_eq!(ThemeId::from_visuals(&egui::Visuals::light()), ThemeId::Light);
        assert_eq!(ThemeId::from_visuals(&egui::Visuals::dark()), ThemeId::Dark);
        assert_eq!(ThemeId::Phosphor.palette().id, ThemeId::Phosphor);
        assert!(PHOSPHOR.is_phosphor() && !DARK.is_phosphor());
        assert_eq!(DARK.stage(PipeStage::Flushed), DARK.stage[6]);
    }
}
