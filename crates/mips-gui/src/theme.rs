//! Design tokens: the semantic colours, strokes, shadows and geometry shared
//! by every surface, for the Light (Blueprint), Dark (warm graphite) and
//! Phosphor themes (PLAN §3 C1, SS §1.1, WA §1.1 derived tokens, WN §1.1).
//!
//! Every text token reaches 4.5 : 1 against the theme's panel, canvas and
//! field (`faint` against panel and canvas, the only surfaces it may sit on),
//! except the six pairs SS §1.2 documents. The placement rules keep those
//! pairs off screen (`faint` only on panel and canvas, Light
//! `label` / `ok` / `warn` never on field, Dark `error` never on field), and
//! `panels::testing::audit` checks them on painted frames.
//!
//! The canonical token names (`panel`, `ink`, `accent`, `cur_bg`, …) are the
//! design system's. The legacy names (`current_line_bg`, `pc_marker`,
//! `changed`, …) hold identical values, so code that still uses them restyles
//! for free; new code uses the canonical names.
//!
//! Colour values exist only in this file.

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
        } else if v.panel_fill == PHOSPHOR.panel {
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
    /// Window background behind the panes.
    pub canvas: Color32,
    /// The 1 px canvas grid every 24 px (Phosphor has scanlines instead, so its grid is the canvas colour).
    pub grid: Color32,
    /// Docks, header, dialogs, cards.
    pub panel: Color32,
    /// Tab strips, hover, bar tracks.
    pub raised: Color32,
    /// Tinted wells, the running line.
    pub field: Color32,
    /// Text inputs.
    pub input_bg: Color32,
    // text
    /// Primary text.
    pub ink: Color32,
    /// Paragraphs, notes.
    pub body: Color32,
    /// Captions, inactive tabs, de-emphasised text (addresses, zero bytes, hints).
    pub muted: Color32,
    /// Line numbers, comments: on panel and canvas only.
    pub faint: Color32,
    /// Disabled controls (exempt from the contrast rules).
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
    /// Checkbox and radio outline (≥ 3 : 1 non-text contrast).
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
    /// Breakpoint preview while hovering the gutter: `bp` at 40 % over panel.
    pub bp_ghost: Color32,
    pub focus: Color32,
    pub focus_dashed: bool,
    // buttons and tabs
    pub primary_bg: Color32,
    pub primary_fg: Color32,
    /// Secondary text on primary fills.
    pub on_primary_muted: Color32,
    pub pause_bg: Color32,
    pub pause_fg: Color32,
    pub tab_on_bg: Color32,
    pub tab_on_fg: Color32,
    /// The active dock tab's underline (width `wb::metrics::TAB_BAR_W`).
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
    /// Phosphor only: the ink of every glyph on the inverted current line (syntax colours off).
    pub cur_ink: Option<Color32>,
    pub run_bg: Color32,
    pub run_bar: Color32,
    pub bad_bg: Color32,
    pub warn_line_bg: Color32,
    /// Background of the hovered code token (and the pipeline `ID` chip).
    pub token_hover_bg: Color32,
    /// Listing rows of a multi-word pseudo-instruction (raised 50 % over panel).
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
    /// = `syn.ins`.
    pub syn_instruction: Color32,
    /// = `syn.pseudo`.
    pub syn_pseudo: Color32,
    /// = `syn.dir`.
    pub syn_directive: Color32,
    /// = `syn.reg`.
    pub syn_register: Color32,
    /// = `syn.num`.
    pub syn_number: Color32,
    /// = `syn.string`.
    pub syn_string: Color32,
    /// = `syn.com`.
    pub syn_comment: Color32,
    /// = `syn.lab` (= `label`).
    pub syn_label: Color32,
    /// = `syn.mac`.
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

/// `#RRGGBB` as an opaque colour.
const fn hex(rgb: u32) -> Color32 {
    Color32::from_rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// `rgba(r, g, b, alpha)` with a CSS alpha in percent (premultiplied for egui).
const fn rgba(rgb: u32, percent: u32) -> Color32 {
    let a = (percent * 255 + 50) / 100;
    Color32::from_rgba_unmultiplied_const((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, a as u8)
}

/// `fg` at `percent` over the opaque `bg`, as an opaque colour.
const fn mix(fg: u32, bg: u32, percent: u32) -> Color32 {
    const fn ch(fg: u32, bg: u32, shift: u32, percent: u32) -> u8 {
        let f = (fg >> shift) & 0xFF;
        let b = (bg >> shift) & 0xFF;
        ((f * percent + b * (100 - percent) + 50) / 100) as u8
    }
    Color32::from_rgb(ch(fg, bg, 16, percent), ch(fg, bg, 8, percent), ch(fg, bg, 0, percent))
}

const fn stroke(width: f32, rgb: u32) -> Stroke {
    Stroke { width, color: hex(rgb) }
}

/// A CSS `box-shadow: x y blur rgba(…)` (no spread).
const fn shadow(offset: [i8; 2], blur: u8, color: Color32) -> Shadow {
    Shadow { offset, blur, spread: 0, color }
}

// ---------------------------------------------------------------------------
// Light · Blueprint

const L_INK: u32 = 0x10233F;
const L_PANEL: u32 = 0xFFFFFF;
const L_ACCENT: u32 = 0x1F5FD1;
const L_LABEL: u32 = 0xC2410C;
const L_HI_BG: u32 = 0xFFF1D6;
const L_HI_INK: u32 = 0x9A3412;
const L_ERROR: u32 = 0xB91C1C;
const L_OK: u32 = 0x15803D;
const L_WARN: u32 = 0xB45309;
const L_FAINT: u32 = 0x5F7088;
const L_SYN: Syn = Syn {
    ins: hex(L_ACCENT),
    pseudo: hex(0x0E7490),
    dir: hex(0x7E22CE),
    reg: hex(L_INK),
    num: hex(L_OK),
    string: hex(L_HI_INK),
    com: hex(L_FAINT),
    lab: hex(L_LABEL),
    mac: hex(0xA21CAF),
};

pub const LIGHT: Palette = Palette {
    id: ThemeId::Light,
    canvas: hex(0xF3F6FA),
    grid: hex(0xDCE5F0),
    panel: hex(L_PANEL),
    raised: hex(0xEEF2F8),
    field: hex(0xE8EEF8),
    input_bg: hex(0xFFFFFF),
    ink: hex(L_INK),
    body: hex(0x2C3E58),
    muted: hex(0x4A5B74),
    faint: hex(L_FAINT),
    disabled: hex(0x9AABC2),
    accent: hex(L_ACCENT),
    on_accent: hex(0xFFFFFF),
    label: hex(L_LABEL),
    hi_bg: hex(L_HI_BG),
    hi_ink: hex(L_HI_INK),
    border: hex(0x9AABC2),
    dashed: hex(0xB7C4D6),
    cell_border: hex(0xDCE5F0),
    disabled_border: hex(0xDCE5F0),
    frame: stroke(2.0, L_INK),
    rule: stroke(1.0, L_INK),
    header_rule: stroke(2.0, L_INK),
    control_border: stroke(2.0, L_INK),
    error: hex(L_ERROR),
    error_bg: hex(0xFDECEC),
    error_ink: hex(0x7F1D1D),
    on_error: hex(0xFFFFFF),
    ok: hex(L_OK),
    ok_bg: hex(0xECFDF3),
    ok_ink: hex(0x14532D),
    warn: hex(L_WARN),
    warn_bg: hex(0xFFF6E5),
    warn_ink: hex(0x7C2D12),
    info_bg: hex(0xE8EEF8),
    info_line: hex(L_ACCENT),
    info_ink: hex(L_INK),
    status_bg: hex(L_INK),
    status_fg: hex(0xE8EEF8),
    status_ok: hex(0x7FD8A0),
    status_warn: hex(0xF0B232),
    status_error: hex(0xF87171),
    status_info: hex(0x93C5FD),
    bp: hex(L_ERROR),
    bp_off: hex(0x9AABC2),
    // WA §1.1 gives this value for "bp @ 40 % over panel".
    bp_ghost: hex(0xE8A9A9),
    focus: hex(L_ACCENT),
    focus_dashed: false,
    primary_bg: hex(L_INK),
    primary_fg: hex(0xFFFFFF),
    on_primary_muted: hex(0xC9D6EA),
    pause_bg: hex(L_LABEL),
    pause_fg: hex(0xFFFFFF),
    tab_on_bg: hex(L_ACCENT),
    tab_on_fg: hex(0xFFFFFF),
    tab_bar: hex(L_ACCENT),
    btn_bg: hex(0xFFFFFF),
    btn_hover: hex(0xEEF2F8),
    btn_border: hex(L_INK),
    btn_border_w: 2.0,
    key: hex(0x4A5B74),
    key_off: hex(0xB7C4D6),
    cur_bg: hex(L_HI_BG),
    cur_bar: hex(L_LABEL),
    cur_ink: None,
    run_bg: hex(0xE8EEF8),
    run_bar: hex(L_ACCENT),
    bad_bg: hex(0xFDECEC),
    warn_line_bg: hex(0xFFF6E5),
    token_hover_bg: hex(0xD5E1F5),
    expansion_bg: hex(0xF7F9FC),
    chg_stroke: stroke(2.0, L_LABEL),
    chg_bg: hex(L_HI_BG),
    chg_name: hex(L_HI_INK),
    chg_value: hex(L_INK),
    cpu_border: hex(L_ACCENT),
    cpu_bg: hex(0xE8EEF8),
    cpu_fg: hex(L_INK),
    mem_border: hex(L_LABEL),
    mem_bg: hex(L_HI_BG),
    mem_fg: hex(L_INK),
    off_border: hex(0xDCE5F0),
    off_fg: hex(0x9AABC2),
    screen: hex(L_INK),
    screen_fg: hex(0xE8EEF8),
    radius: 0,
    btn_radius: 0,
    shadow: shadow([8, 8], 0, rgba(L_INK, 25)),
    shadow_menu: shadow([8, 8], 0, rgba(L_INK, 18)),
    shadow_pop: shadow([4, 4], 0, rgba(L_INK, 15)),
    shadow_context: shadow([6, 6], 0, rgba(L_INK, 22)),
    scrim_soft: rgba(L_INK, 20),
    scrim: rgba(L_INK, 35),
    scrim_strong: rgba(L_INK, 45),
    on_scrim: hex(0xFFFFFF),
    syn: L_SYN,
    syn_strong_weight: 600,
    stage: [
        (hex(0xE8EEF8), hex(L_INK)),
        (hex(0xD5E1F5), hex(L_INK)),
        (hex(L_ACCENT), hex(0xFFFFFF)),
        (hex(L_LABEL), hex(0xFFFFFF)),
        (hex(L_INK), hex(0xFFFFFF)),
        (hex(L_HI_BG), hex(L_HI_INK)),
        (hex(0xF3F6FA), hex(0x9AABC2)),
    ],
    fields: [
        hex(0xB91C1C),
        hex(0x1F5FD1),
        hex(0x15803D),
        hex(0xB45309),
        hex(0x7E22CE),
        hex(0x0E7490),
        hex(0xA21CAF),
        hex(0x4A5B74),
    ],
    current_line_bg: hex(L_HI_BG),
    pc_marker: hex(L_LABEL),
    changed: hex(L_HI_INK),
    changed_bg: hex(L_HI_BG),
    breakpoint: hex(L_ERROR),
    warning: hex(L_WARN),
    success: hex(L_OK),
    info: hex(L_ACCENT),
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

// ---------------------------------------------------------------------------
// Dark · warm graphite

const D_CANVAS: u32 = 0x1E1F22;
const D_PANEL: u32 = 0x2B2D31;
const D_RAISED: u32 = 0x35373C;
const D_FIELD: u32 = 0x383A40;
const D_INK: u32 = 0xF2F3F5;
const D_BODY: u32 = 0xDBDEE1;
const D_MUTED: u32 = 0xB5BAC1;
const D_DISABLED: u32 = 0x6D6F78;
const D_ACCENT: u32 = 0xE8915A;
const D_AMBER: u32 = 0xF0B232;
const D_HI_BG: u32 = 0x3A3226;
const D_BORDER: u32 = 0x4E5058;
const D_RULE: u32 = 0x3F4147;
const D_ERROR: u32 = 0xF2777A;
const D_OK: u32 = 0x6FCF97;
const D_FAINT: u32 = 0x949BA4;
const D_STATUS_BG: u32 = 0x111214;
const D_SYN: Syn = Syn {
    ins: hex(D_ACCENT),
    pseudo: hex(0xF2B48A),
    dir: hex(0xC8A2E0),
    reg: hex(D_INK),
    num: hex(0x8FD19E),
    string: hex(0xE3C08D),
    com: hex(D_FAINT),
    lab: hex(D_AMBER),
    mac: hex(0xE39BD0),
};
const D_SHADOW_MENU: Shadow = shadow([0, 8], 16, Color32::from_black_alpha(102));

pub const DARK: Palette = Palette {
    id: ThemeId::Dark,
    canvas: hex(D_CANVAS),
    grid: hex(0x25272B),
    panel: hex(D_PANEL),
    raised: hex(D_RAISED),
    field: hex(D_FIELD),
    input_bg: hex(D_CANVAS),
    ink: hex(D_INK),
    body: hex(D_BODY),
    muted: hex(D_MUTED),
    faint: hex(D_FAINT),
    disabled: hex(D_DISABLED),
    accent: hex(D_ACCENT),
    on_accent: hex(D_CANVAS),
    label: hex(D_AMBER),
    hi_bg: hex(D_HI_BG),
    hi_ink: hex(D_AMBER),
    border: hex(D_BORDER),
    dashed: hex(D_RULE),
    cell_border: hex(D_RULE),
    disabled_border: hex(D_RULE),
    frame: stroke(1.0, D_BORDER),
    rule: stroke(1.0, D_RULE),
    header_rule: stroke(1.0, D_RULE),
    control_border: stroke(1.5, D_MUTED),
    error: hex(D_ERROR),
    error_bg: hex(0x3D2526),
    error_ink: hex(0xFBD0D1),
    on_error: hex(D_CANVAS),
    ok: hex(D_OK),
    ok_bg: hex(0x22332A),
    ok_ink: hex(0xBFEFD2),
    warn: hex(D_AMBER),
    warn_bg: hex(0x352C1A),
    warn_ink: hex(0xF7D58A),
    info_bg: hex(D_RAISED),
    info_line: hex(D_ACCENT),
    info_ink: hex(D_INK),
    status_bg: hex(D_STATUS_BG),
    status_fg: hex(D_BODY),
    status_ok: hex(D_OK),
    status_warn: hex(D_AMBER),
    status_error: hex(D_ERROR),
    status_info: hex(D_ACCENT),
    bp: hex(D_ERROR),
    bp_off: hex(D_DISABLED),
    bp_ghost: mix(D_ERROR, D_PANEL, 40),
    focus: hex(D_AMBER),
    focus_dashed: false,
    primary_bg: hex(D_INK),
    primary_fg: hex(D_CANVAS),
    on_primary_muted: hex(D_BORDER),
    pause_bg: hex(D_AMBER),
    pause_fg: hex(D_CANVAS),
    tab_on_bg: hex(D_ACCENT),
    tab_on_fg: hex(D_CANVAS),
    tab_bar: hex(D_ACCENT),
    btn_bg: hex(D_FIELD),
    btn_hover: hex(0x404249),
    btn_border: hex(D_BORDER),
    btn_border_w: 1.0,
    key: hex(D_MUTED),
    key_off: hex(0x5C5E66),
    cur_bg: hex(D_HI_BG),
    cur_bar: hex(D_AMBER),
    cur_ink: None,
    run_bg: hex(D_RAISED),
    run_bar: hex(D_ACCENT),
    bad_bg: hex(0x3D2526),
    warn_line_bg: hex(0x352C1A),
    token_hover_bg: hex(D_BORDER),
    expansion_bg: hex(0x303236),
    chg_stroke: stroke(1.0, D_AMBER),
    chg_bg: hex(D_HI_BG),
    chg_name: hex(D_AMBER),
    chg_value: hex(D_INK),
    cpu_border: hex(D_ACCENT),
    cpu_bg: hex(D_RAISED),
    cpu_fg: hex(D_INK),
    mem_border: hex(D_AMBER),
    mem_bg: hex(D_HI_BG),
    mem_fg: hex(D_INK),
    off_border: hex(D_RULE),
    off_fg: hex(D_DISABLED),
    screen: hex(D_STATUS_BG),
    screen_fg: hex(D_BODY),
    radius: 8,
    btn_radius: 6,
    shadow: shadow([0, 8], 24, Color32::from_black_alpha(115)),
    shadow_menu: D_SHADOW_MENU,
    shadow_pop: shadow([0, 4], 12, Color32::from_black_alpha(89)),
    shadow_context: D_SHADOW_MENU,
    scrim_soft: Color32::from_black_alpha(77),
    scrim: Color32::from_black_alpha(115),
    scrim_strong: Color32::from_black_alpha(140),
    on_scrim: hex(D_INK),
    syn: D_SYN,
    syn_strong_weight: 600,
    stage: [
        (hex(D_RAISED), hex(D_INK)),
        (hex(D_BORDER), hex(D_INK)),
        (hex(D_ACCENT), hex(D_CANVAS)),
        (hex(D_AMBER), hex(D_CANVAS)),
        (hex(D_INK), hex(D_CANVAS)),
        (hex(D_HI_BG), hex(D_AMBER)),
        (hex(0x25272B), hex(D_DISABLED)),
    ],
    fields: [
        hex(0xF2777A),
        hex(0xE8915A),
        hex(0x6FCF97),
        hex(0xF0B232),
        hex(0xC8A2E0),
        hex(0x8FD19E),
        hex(0xE39BD0),
        hex(0xB5BAC1),
    ],
    current_line_bg: hex(D_HI_BG),
    pc_marker: hex(D_AMBER),
    changed: hex(D_AMBER),
    changed_bg: hex(D_HI_BG),
    breakpoint: hex(D_ERROR),
    warning: hex(D_AMBER),
    success: hex(D_OK),
    info: hex(D_ACCENT),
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

// ---------------------------------------------------------------------------
// Phosphor: one green ramp with an inverted highlight

const P_BLACK: u32 = 0x050805;
const P_PANEL: u32 = 0x070B07;
const P_RAISED: u32 = 0x0E1A0E;
const P_GREEN: u32 = 0x7CFC9A;
const P_MINT: u32 = 0xC8FFD4;
const P_WHITE: u32 = 0xE6FFEC;
const P_MUTED: u32 = 0x5ED27E;
const P_FAINT: u32 = 0x3FA35A;
const P_DIM: u32 = 0x2E6B3D;
const P_RULE: u32 = 0x1F4A2A;
const P_ERROR: u32 = 0xFF6B6B;
const P_WARN: u32 = 0xFFC857;
const P_SYN: Syn = Syn {
    ins: hex(P_MINT),
    pseudo: hex(0xA8F5BC),
    dir: hex(P_WHITE),
    reg: hex(P_GREEN),
    num: hex(P_GREEN),
    string: hex(0xB8F7C6),
    com: hex(P_FAINT),
    lab: hex(P_WHITE),
    mac: hex(0xA8F5BC),
};
const P_SHADOW_MENU: Shadow = shadow([0, 0], 14, rgba(P_GREEN, 25));

/// The Phosphor (green-screen) theme.
pub const PHOSPHOR: Palette = Palette {
    id: ThemeId::Phosphor,
    canvas: hex(P_BLACK),
    grid: hex(P_BLACK),
    panel: hex(P_PANEL),
    raised: hex(P_RAISED),
    field: hex(0x13240F),
    input_bg: hex(P_BLACK),
    ink: hex(P_GREEN),
    body: hex(0x6EE88B),
    muted: hex(P_MUTED),
    faint: hex(P_FAINT),
    disabled: hex(P_DIM),
    accent: hex(P_MINT),
    on_accent: hex(P_BLACK),
    label: hex(P_WHITE),
    hi_bg: hex(P_GREEN),
    hi_ink: hex(P_BLACK),
    border: hex(P_DIM),
    dashed: hex(P_RULE),
    cell_border: hex(P_RULE),
    disabled_border: hex(P_RULE),
    frame: stroke(1.0, P_GREEN),
    rule: stroke(1.0, P_DIM),
    header_rule: stroke(1.0, P_GREEN),
    control_border: stroke(1.0, P_GREEN),
    error: hex(P_ERROR),
    error_bg: hex(0x2A0E0E),
    error_ink: hex(0xFF9B9B),
    on_error: hex(P_BLACK),
    ok: hex(P_GREEN),
    ok_bg: hex(P_RAISED),
    ok_ink: hex(P_GREEN),
    warn: hex(P_WARN),
    warn_bg: hex(0x211A08),
    warn_ink: hex(0xFFD98A),
    info_bg: hex(P_RAISED),
    info_line: hex(P_MINT),
    info_ink: hex(P_GREEN),
    status_bg: hex(P_GREEN),
    status_fg: hex(P_BLACK),
    status_ok: hex(P_BLACK),
    status_warn: hex(P_BLACK),
    status_error: hex(P_BLACK),
    status_info: hex(P_BLACK),
    bp: hex(P_ERROR),
    bp_off: hex(P_DIM),
    bp_ghost: mix(P_ERROR, P_PANEL, 40),
    focus: hex(P_WHITE),
    focus_dashed: true,
    primary_bg: hex(P_GREEN),
    primary_fg: hex(P_BLACK),
    on_primary_muted: hex(P_RAISED),
    pause_bg: hex(P_WARN),
    pause_fg: hex(P_BLACK),
    tab_on_bg: hex(P_MINT),
    tab_on_fg: hex(P_BLACK),
    tab_bar: hex(P_GREEN),
    btn_bg: hex(P_BLACK),
    btn_hover: hex(P_RAISED),
    btn_border: hex(P_GREEN),
    btn_border_w: 1.0,
    key: hex(P_MUTED),
    key_off: hex(P_DIM),
    cur_bg: hex(P_GREEN),
    cur_bar: hex(P_WHITE),
    cur_ink: Some(hex(P_BLACK)),
    run_bg: hex(P_RAISED),
    run_bar: hex(P_MINT),
    bad_bg: hex(0x2A0E0E),
    warn_line_bg: hex(0x211A08),
    token_hover_bg: hex(P_RULE),
    expansion_bg: hex(0x0B130B),
    chg_stroke: stroke(1.0, P_GREEN),
    chg_bg: hex(P_GREEN),
    chg_name: hex(P_BLACK),
    chg_value: hex(P_BLACK),
    cpu_border: hex(P_GREEN),
    cpu_bg: hex(P_RAISED),
    cpu_fg: hex(P_GREEN),
    mem_border: hex(P_GREEN),
    mem_bg: hex(P_GREEN),
    mem_fg: hex(P_BLACK),
    off_border: hex(P_RULE),
    off_fg: hex(P_DIM),
    screen: hex(P_RAISED),
    screen_fg: hex(P_GREEN),
    radius: 0,
    btn_radius: 0,
    // The 1 px ring of the CSS shadow is the window frame (`frame`); the glow is this shadow.
    shadow: shadow([0, 0], 18, rgba(P_GREEN, 25)),
    shadow_menu: P_SHADOW_MENU,
    shadow_pop: shadow([0, 0], 10, rgba(P_GREEN, 20)),
    shadow_context: P_SHADOW_MENU,
    scrim_soft: rgba(P_BLACK, 45),
    scrim: rgba(P_BLACK, 60),
    scrim_strong: rgba(P_BLACK, 70),
    on_scrim: hex(P_GREEN),
    syn: P_SYN,
    syn_strong_weight: 700,
    stage: [
        (hex(P_RAISED), hex(P_GREEN)),
        (hex(P_RULE), hex(P_MINT)),
        (hex(P_GREEN), hex(P_BLACK)),
        (hex(P_MINT), hex(P_BLACK)),
        (hex(P_WHITE), hex(P_BLACK)),
        (hex(0x211A08), hex(P_WARN)),
        (hex(P_BLACK), hex(P_DIM)),
    ],
    fields: [
        hex(0xC8FFD4),
        hex(0x7CFC9A),
        hex(0xE6FFEC),
        hex(0xA8F5BC),
        hex(0xFFC857),
        hex(0xB8F7C6),
        hex(0xFF9B9B),
        hex(0x5ED27E),
    ],
    current_line_bg: hex(P_GREEN),
    pc_marker: hex(P_WHITE),
    changed: hex(P_BLACK),
    changed_bg: hex(P_GREEN),
    breakpoint: hex(P_ERROR),
    warning: hex(P_WARN),
    success: hex(P_GREEN),
    info: hex(P_MINT),
    syn_instruction: P_SYN.ins,
    syn_pseudo: P_SYN.pseudo,
    syn_directive: P_SYN.dir,
    syn_register: P_SYN.reg,
    syn_number: P_SYN.num,
    syn_string: P_SYN.string,
    syn_comment: P_SYN.com,
    syn_label: P_SYN.lab,
    syn_macro: P_SYN.mac,
};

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

/// WCAG relative luminance of an opaque colour.
pub fn luminance(c: Color32) -> f32 {
    fn linear(c: u8) -> f32 {
        let c = f32::from(c) / 255.0;
        if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    }
    0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
}

/// WCAG contrast ratio of two opaque colours (1 … 21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    const THEMES: [&Palette; 3] = [&LIGHT, &DARK, &PHOSPHOR];

    #[test]
    fn legacy_aliases_equal_their_canonical_tokens() {
        for p in THEMES {
            assert_eq!(p.current_line_bg, p.cur_bg);
            assert_eq!(p.pc_marker, p.cur_bar);
            assert_eq!(p.changed, p.hi_ink);
            assert_eq!(p.changed_bg, p.hi_bg);
            assert_eq!(p.breakpoint, p.bp);
            assert_eq!(p.warning, p.warn);
            assert_eq!(p.success, p.ok);
            assert_eq!(p.info, p.accent);
            assert_eq!(p.syn_instruction, p.syn.ins);
            assert_eq!(p.syn_pseudo, p.syn.pseudo);
            assert_eq!(p.syn_directive, p.syn.dir);
            assert_eq!(p.syn_register, p.syn.reg);
            assert_eq!(p.syn_number, p.syn.num);
            assert_eq!(p.syn_string, p.syn.string);
            assert_eq!(p.syn_comment, p.syn.com);
            assert_eq!(p.syn_label, p.syn.lab);
            assert_eq!(p.syn_macro, p.syn.mac);
            // SS §1.1: syn_label = label, info = accent; WA §1.1: comments are faint.
            assert_eq!(p.syn.lab, p.label);
            assert_eq!(p.syn.com, p.faint);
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

    #[test]
    fn palette_resolves_from_visuals() {
        for id in [ThemeId::Light, ThemeId::Dark, ThemeId::Phosphor] {
            assert_eq!(id.palette().id, id);
            assert_eq!(ThemeId::from_visuals(&crate::appearance::visuals(id)), id, "{id:?}");
        }
        // A plain dark style (as `ctx.set_theme(Theme::Dark)` gives a fresh context) is Dark.
        let mut v = egui::Visuals::dark();
        assert_eq!(ThemeId::from_visuals(&v), ThemeId::Dark);
        v.panel_fill = PHOSPHOR.panel;
        assert_eq!(ThemeId::from_visuals(&v), ThemeId::Phosphor);
        v.dark_mode = false;
        assert_eq!(ThemeId::from_visuals(&v), ThemeId::Light);
        // Phosphor has its own panel colour, so Dark never reads as Phosphor.
        assert_ne!(DARK.panel, PHOSPHOR.panel);
        let ctx = Context::default();
        ctx.set_visuals_of(egui::Theme::Dark, crate::appearance::visuals(ThemeId::Phosphor));
        ctx.set_theme(egui::Theme::Dark);
        assert_eq!(palette_ctx(&ctx).id, ThemeId::Phosphor);
    }

    /// Spot checks of SS §1.1 (one row per group) so a slipped digit shows up.
    #[test]
    fn token_values_match_the_design_system() {
        assert_eq!((LIGHT.canvas, DARK.canvas, PHOSPHOR.canvas), (hex(0xF3F6FA), hex(0x1E1F22), hex(0x050805)));
        assert_eq!((LIGHT.panel, DARK.panel, PHOSPHOR.panel), (hex(0xFFFFFF), hex(0x2B2D31), hex(0x070B07)));
        assert_eq!((LIGHT.ink, DARK.ink, PHOSPHOR.ink), (hex(0x10233F), hex(0xF2F3F5), hex(0x7CFC9A)));
        assert_eq!((LIGHT.faint, DARK.faint, PHOSPHOR.faint), (hex(0x5F7088), hex(0x949BA4), hex(0x3FA35A)));
        assert_eq!((LIGHT.accent, DARK.accent, PHOSPHOR.accent), (hex(0x1F5FD1), hex(0xE8915A), hex(0xC8FFD4)));
        assert_eq!((LIGHT.frame.width, DARK.frame.width, PHOSPHOR.frame.width), (2.0, 1.0, 1.0));
        assert_eq!((LIGHT.control_border.width, DARK.control_border.width), (2.0, 1.5));
        assert_eq!((LIGHT.radius, DARK.radius, DARK.btn_radius, PHOSPHOR.radius), (0, 8, 6, 0));
        assert_eq!(
            (LIGHT.status_bg, DARK.status_bg, PHOSPHOR.status_bg),
            (hex(0x10233F), hex(0x111214), hex(0x7CFC9A))
        );
        assert_eq!(LIGHT.stage(PipeStage::Id), (hex(0xD5E1F5), hex(0x10233F)));
        assert_eq!(DARK.stage(PipeStage::Mem), (hex(0xF0B232), hex(0x1E1F22)));
        assert_eq!(PHOSPHOR.stage(PipeStage::Stall), (hex(0x211A08), hex(0xFFC857)));
        assert_eq!(
            (LIGHT.syn.pseudo, DARK.syn.string, PHOSPHOR.syn.string),
            (hex(0x0E7490), hex(0xE3C08D), hex(0xB8F7C6))
        );
        assert_eq!((LIGHT.syn_strong_weight, DARK.syn_strong_weight, PHOSPHOR.syn_strong_weight), (600, 600, 700));
        let dashed: Vec<bool> = THEMES.iter().map(|p| p.focus_dashed).collect();
        assert_eq!(dashed, [false, false, true]);
        // Shadows: Blueprint hard offsets, Dark blurred, Phosphor a glow.
        assert_eq!((LIGHT.shadow.offset, LIGHT.shadow.blur), ([8, 8], 0));
        assert_eq!((DARK.shadow.offset, DARK.shadow.blur), ([0, 8], 24));
        assert_eq!((PHOSPHOR.shadow.offset, PHOSPHOR.shadow.blur), ([0, 0], 18));
        assert_eq!(LIGHT.shadow.color, Color32::from_rgba_unmultiplied(16, 35, 63, 64));
        assert_eq!(DARK.shadow.color, Color32::from_black_alpha(115));
        assert_eq!(LIGHT.scrim, Color32::from_rgba_unmultiplied(16, 35, 63, 89));
        assert_eq!(PHOSPHOR.scrim_strong, Color32::from_rgba_unmultiplied(5, 8, 5, 179));
    }

    /// Every colour of SS §1.1 (token, code-line state, pipeline and syntax
    /// tables) and WN §1.1, pinned for Light, Dark and Phosphor.
    #[test]
    fn every_token_matches_the_ss_table() {
        macro_rules! colors {
            ($($($f:ident).+ : $l:literal $d:literal $p:literal;)*) => {$(
                assert_eq!(
                    [LIGHT.$($f).+, DARK.$($f).+, PHOSPHOR.$($f).+],
                    [hex($l), hex($d), hex($p)],
                    stringify!($($f).+)
                );
            )*};
        }
        colors! {
            canvas: 0xF3F6FA 0x1E1F22 0x050805;
            grid: 0xDCE5F0 0x25272B 0x050805;
            panel: 0xFFFFFF 0x2B2D31 0x070B07;
            raised: 0xEEF2F8 0x35373C 0x0E1A0E;
            field: 0xE8EEF8 0x383A40 0x13240F;
            input_bg: 0xFFFFFF 0x1E1F22 0x050805;
            ink: 0x10233F 0xF2F3F5 0x7CFC9A;
            body: 0x2C3E58 0xDBDEE1 0x6EE88B;
            muted: 0x4A5B74 0xB5BAC1 0x5ED27E;
            faint: 0x5F7088 0x949BA4 0x3FA35A;
            disabled: 0x9AABC2 0x6D6F78 0x2E6B3D;
            accent: 0x1F5FD1 0xE8915A 0xC8FFD4;
            on_accent: 0xFFFFFF 0x1E1F22 0x050805;
            label: 0xC2410C 0xF0B232 0xE6FFEC;
            hi_ink: 0x9A3412 0xF0B232 0x050805;
            hi_bg: 0xFFF1D6 0x3A3226 0x7CFC9A;
            border: 0x9AABC2 0x4E5058 0x2E6B3D;
            dashed: 0xB7C4D6 0x3F4147 0x1F4A2A;
            cell_border: 0xDCE5F0 0x3F4147 0x1F4A2A;
            error: 0xB91C1C 0xF2777A 0xFF6B6B;
            error_bg: 0xFDECEC 0x3D2526 0x2A0E0E;
            error_ink: 0x7F1D1D 0xFBD0D1 0xFF9B9B;
            ok: 0x15803D 0x6FCF97 0x7CFC9A;
            ok_bg: 0xECFDF3 0x22332A 0x0E1A0E;
            ok_ink: 0x14532D 0xBFEFD2 0x7CFC9A;
            warn: 0xB45309 0xF0B232 0xFFC857;
            warn_bg: 0xFFF6E5 0x352C1A 0x211A08;
            warn_ink: 0x7C2D12 0xF7D58A 0xFFD98A;
            info_line: 0x1F5FD1 0xE8915A 0xC8FFD4;
            info_bg: 0xE8EEF8 0x35373C 0x0E1A0E;
            info_ink: 0x10233F 0xF2F3F5 0x7CFC9A;
            status_fg: 0xE8EEF8 0xDBDEE1 0x050805;
            status_bg: 0x10233F 0x111214 0x7CFC9A;
            status_ok: 0x7FD8A0 0x6FCF97 0x050805;
            status_warn: 0xF0B232 0xF0B232 0x050805;
            status_error: 0xF87171 0xF2777A 0x050805;
            status_info: 0x93C5FD 0xE8915A 0x050805;
            bp: 0xB91C1C 0xF2777A 0xFF6B6B;
            bp_off: 0x9AABC2 0x6D6F78 0x2E6B3D;
            focus: 0x1F5FD1 0xF0B232 0xE6FFEC;
            primary_fg: 0xFFFFFF 0x1E1F22 0x050805;
            primary_bg: 0x10233F 0xF2F3F5 0x7CFC9A;
            pause_fg: 0xFFFFFF 0x1E1F22 0x050805;
            pause_bg: 0xC2410C 0xF0B232 0xFFC857;
            tab_on_fg: 0xFFFFFF 0x1E1F22 0x050805;
            tab_on_bg: 0x1F5FD1 0xE8915A 0xC8FFD4;
            tab_bar: 0x1F5FD1 0xE8915A 0x7CFC9A;
            btn_bg: 0xFFFFFF 0x383A40 0x050805;
            btn_hover: 0xEEF2F8 0x404249 0x0E1A0E;
            btn_border: 0x10233F 0x4E5058 0x7CFC9A;
            disabled_border: 0xDCE5F0 0x3F4147 0x1F4A2A;
            key: 0x4A5B74 0xB5BAC1 0x5ED27E;
            key_off: 0xB7C4D6 0x5C5E66 0x2E6B3D;
            on_scrim: 0xFFFFFF 0xF2F3F5 0x7CFC9A;
            cur_bg: 0xFFF1D6 0x3A3226 0x7CFC9A;
            cur_bar: 0xC2410C 0xF0B232 0xE6FFEC;
            run_bg: 0xE8EEF8 0x35373C 0x0E1A0E;
            run_bar: 0x1F5FD1 0xE8915A 0xC8FFD4;
            bad_bg: 0xFDECEC 0x3D2526 0x2A0E0E;
            warn_line_bg: 0xFFF6E5 0x352C1A 0x211A08;
            chg_bg: 0xFFF1D6 0x3A3226 0x7CFC9A;
            chg_name: 0x9A3412 0xF0B232 0x050805;
            chg_value: 0x10233F 0xF2F3F5 0x050805;
            cpu_border: 0x1F5FD1 0xE8915A 0x7CFC9A;
            cpu_bg: 0xE8EEF8 0x35373C 0x0E1A0E;
            cpu_fg: 0x10233F 0xF2F3F5 0x7CFC9A;
            mem_border: 0xC2410C 0xF0B232 0x7CFC9A;
            mem_bg: 0xFFF1D6 0x3A3226 0x7CFC9A;
            mem_fg: 0x10233F 0xF2F3F5 0x050805;
            off_border: 0xDCE5F0 0x3F4147 0x1F4A2A;
            off_fg: 0x9AABC2 0x6D6F78 0x2E6B3D;
            screen: 0x10233F 0x111214 0x0E1A0E;
            screen_fg: 0xE8EEF8 0xDBDEE1 0x7CFC9A;
            syn.ins: 0x1F5FD1 0xE8915A 0xC8FFD4;
            syn.pseudo: 0x0E7490 0xF2B48A 0xA8F5BC;
            syn.dir: 0x7E22CE 0xC8A2E0 0xE6FFEC;
            syn.reg: 0x10233F 0xF2F3F5 0x7CFC9A;
            syn.num: 0x15803D 0x8FD19E 0x7CFC9A;
            syn.string: 0x9A3412 0xE3C08D 0xB8F7C6;
            syn.com: 0x5F7088 0x949BA4 0x3FA35A;
            syn.lab: 0xC2410C 0xF0B232 0xE6FFEC;
            syn.mac: 0xA21CAF 0xE39BD0 0xA8F5BC;
        }
        // Strokes (width, colour) and the button border width.
        let strokes =
            |p: &Palette| [p.frame, p.rule, p.header_rule, p.control_border, p.chg_stroke].map(|s| (s.width, s.color));
        assert_eq!(
            strokes(&LIGHT),
            [
                (2.0, hex(0x10233F)),
                (1.0, hex(0x10233F)),
                (2.0, hex(0x10233F)),
                (2.0, hex(0x10233F)),
                (2.0, hex(0xC2410C))
            ]
        );
        assert_eq!(
            strokes(&DARK),
            [
                (1.0, hex(0x4E5058)),
                (1.0, hex(0x3F4147)),
                (1.0, hex(0x3F4147)),
                (1.5, hex(0xB5BAC1)),
                (1.0, hex(0xF0B232))
            ]
        );
        assert_eq!(
            strokes(&PHOSPHOR),
            [
                (1.0, hex(0x7CFC9A)),
                (1.0, hex(0x2E6B3D)),
                (1.0, hex(0x7CFC9A)),
                (1.0, hex(0x7CFC9A)),
                (1.0, hex(0x7CFC9A))
            ]
        );
        assert_eq!([LIGHT.btn_border_w, DARK.btn_border_w, PHOSPHOR.btn_border_w], [2.0, 1.0, 1.0]);
        assert_eq!([LIGHT.btn_radius, DARK.btn_radius, PHOSPHOR.btn_radius], [0, 6, 0]);
        // Pipeline chips (bg, fg) in the order IF, ID, EX, MEM, WB, stall, flushed.
        let chips = |pairs: [(u32, u32); 7]| pairs.map(|(bg, fg)| (hex(bg), hex(fg)));
        assert_eq!(
            LIGHT.stage,
            chips([
                (0xE8EEF8, 0x10233F),
                (0xD5E1F5, 0x10233F),
                (0x1F5FD1, 0xFFFFFF),
                (0xC2410C, 0xFFFFFF),
                (0x10233F, 0xFFFFFF),
                (0xFFF1D6, 0x9A3412),
                (0xF3F6FA, 0x9AABC2),
            ])
        );
        assert_eq!(
            DARK.stage,
            chips([
                (0x35373C, 0xF2F3F5),
                (0x4E5058, 0xF2F3F5),
                (0xE8915A, 0x1E1F22),
                (0xF0B232, 0x1E1F22),
                (0xF2F3F5, 0x1E1F22),
                (0x3A3226, 0xF0B232),
                (0x25272B, 0x6D6F78),
            ])
        );
        assert_eq!(
            PHOSPHOR.stage,
            chips([
                (0x0E1A0E, 0x7CFC9A),
                (0x1F4A2A, 0xC8FFD4),
                (0x7CFC9A, 0x050805),
                (0xC8FFD4, 0x050805),
                (0xE6FFEC, 0x050805),
                (0x211A08, 0xFFC857),
                (0x050805, 0x2E6B3D),
            ])
        );
        // Instruction bit-field colours.
        let fields = |rgb: [u32; 8]| rgb.map(hex);
        assert_eq!(
            LIGHT.fields,
            fields([0xB91C1C, 0x1F5FD1, 0x15803D, 0xB45309, 0x7E22CE, 0x0E7490, 0xA21CAF, 0x4A5B74])
        );
        assert_eq!(
            DARK.fields,
            fields([0xF2777A, 0xE8915A, 0x6FCF97, 0xF0B232, 0xC8A2E0, 0x8FD19E, 0xE39BD0, 0xB5BAC1])
        );
        assert_eq!(
            PHOSPHOR.fields,
            fields([0xC8FFD4, 0x7CFC9A, 0xE6FFEC, 0xA8F5BC, 0xFFC857, 0xB8F7C6, 0xFF9B9B, 0x5ED27E])
        );
        // Shadows (offset, blur, colour) and scrims: CSS alphas rounded to 0–255.
        let ink = |a: u8| Color32::from_rgba_unmultiplied(16, 35, 63, a);
        let glow = |a: u8| Color32::from_rgba_unmultiplied(124, 252, 154, a);
        let depth = |p: &Palette| {
            [p.shadow, p.shadow_menu, p.shadow_pop, p.shadow_context].map(|s| (s.offset, s.blur, s.spread, s.color))
        };
        assert_eq!(
            depth(&LIGHT),
            [([8, 8], 0, 0, ink(64)), ([8, 8], 0, 0, ink(46)), ([4, 4], 0, 0, ink(38)), ([6, 6], 0, 0, ink(56))]
        );
        let black = Color32::from_black_alpha;
        assert_eq!(
            depth(&DARK),
            [
                ([0, 8], 24, 0, black(115)),
                ([0, 8], 16, 0, black(102)),
                ([0, 4], 12, 0, black(89)),
                ([0, 8], 16, 0, black(102))
            ]
        );
        assert_eq!(
            depth(&PHOSPHOR),
            [
                ([0, 0], 18, 0, glow(64)),
                ([0, 0], 14, 0, glow(64)),
                ([0, 0], 10, 0, glow(51)),
                ([0, 0], 14, 0, glow(64))
            ]
        );
        let scrims = |p: &Palette| [p.scrim_soft, p.scrim, p.scrim_strong];
        assert_eq!(scrims(&LIGHT), [ink(51), ink(89), ink(115)]);
        assert_eq!(scrims(&DARK), [black(77), black(115), black(140)]);
        let night = |a: u8| Color32::from_rgba_unmultiplied(5, 8, 5, a);
        assert_eq!(scrims(&PHOSPHOR), [night(115), night(153), night(179)]);
    }

    /// WA §1.1 derived tokens.
    #[test]
    fn derived_tokens_follow_their_rules() {
        assert_eq!(
            (LIGHT.token_hover_bg, DARK.token_hover_bg, PHOSPHOR.token_hover_bg),
            (hex(0xD5E1F5), hex(0x4E5058), hex(0x1F4A2A))
        );
        assert_eq!(
            (LIGHT.expansion_bg, DARK.expansion_bg, PHOSPHOR.expansion_bg),
            (hex(0xF7F9FC), hex(0x303236), hex(0x0B130B))
        );
        assert_eq!((LIGHT.on_error, DARK.on_error, PHOSPHOR.on_error), (hex(0xFFFFFF), hex(0x1E1F22), hex(0x050805)));
        assert_eq!(
            (LIGHT.on_primary_muted, DARK.on_primary_muted, PHOSPHOR.on_primary_muted),
            (hex(0xC9D6EA), hex(0x4E5058), hex(0x0E1A0E))
        );
        // bp_ghost: bp at 40 % over panel (Light uses the value WA §1.1 lists).
        assert_eq!(LIGHT.bp_ghost, hex(0xE8A9A9));
        for p in [&DARK, &PHOSPHOR] {
            let expect = |bp: u8, panel: u8| ((u32::from(bp) * 40 + u32::from(panel) * 60 + 50) / 100) as u8;
            let g = p.bp_ghost;
            assert_eq!(
                (g.r(), g.g(), g.b()),
                (expect(p.bp.r(), p.panel.r()), expect(p.bp.g(), p.panel.g()), expect(p.bp.b(), p.panel.b())),
                "{:?}",
                p.id
            );
        }
        // Phosphor's mid-shade: the 50 % blend of raised over panel.
        for p in THEMES {
            let mid = |a: u8, b: u8| (i32::from(a) + i32::from(b)) / 2;
            let e = p.expansion_bg;
            for (x, (r, pa)) in [(e.r(), (p.raised.r(), p.panel.r())), (e.g(), (p.raised.g(), p.panel.g()))] {
                assert!((i32::from(x) - mid(r, pa)).abs() <= 1, "{:?} expansion_bg", p.id);
            }
        }
    }

    /// The colours that are used as text on the theme's surfaces, by token
    /// name. Syntax colours that equal a role token are that token.
    fn text_tokens(p: &Palette) -> Vec<(&'static str, Color32)> {
        let mut tokens = vec![
            ("ink", p.ink),
            ("body", p.body),
            ("muted", p.muted),
            ("faint", p.faint),
            ("accent", p.accent),
            ("label", p.label),
            ("error", p.error),
            ("ok", p.ok),
            ("warn", p.warn),
            ("key", p.key),
            ("bp", p.bp),
            ("cur_bar", p.cur_bar),
        ];
        let syn = [
            ("syn.ins", p.syn.ins),
            ("syn.pseudo", p.syn.pseudo),
            ("syn.dir", p.syn.dir),
            ("syn.reg", p.syn.reg),
            ("syn.num", p.syn.num),
            ("syn.string", p.syn.string),
            ("syn.com", p.syn.com),
            ("syn.lab", p.syn.lab),
            ("syn.mac", p.syn.mac),
        ];
        for (name, c) in syn.into_iter().chain(p.fields.iter().map(|&c| ("fields[]", c))) {
            if !tokens.iter().any(|&(_, t)| t == c) {
                tokens.push((name, c));
            }
        }
        tokens
    }

    /// The six pairs of SS §1.2 that miss 4.5 : 1 (as (theme, text, background)).
    /// Nothing else may fail; the placement rules keep these pairs off screen.
    const DOCUMENTED_EXCEPTIONS: [(ThemeId, &str, &str); 8] = [
        (ThemeId::Light, "faint", "raised"),
        (ThemeId::Dark, "faint", "raised"),
        (ThemeId::Light, "faint", "run_bg"),
        (ThemeId::Dark, "faint", "run_bg"),
        (ThemeId::Light, "label", "field"),
        (ThemeId::Light, "ok", "field"),
        (ThemeId::Light, "warn", "field"),
        (ThemeId::Dark, "error", "field"),
    ];

    fn surface(p: &Palette, name: &str) -> Color32 {
        match name {
            "panel" => p.panel,
            "canvas" => p.canvas,
            "field" => p.field,
            "raised" => p.raised,
            "run_bg" => p.run_bg,
            _ => unreachable!("{name}"),
        }
    }

    #[test]
    fn tokens_meet_contrast() {
        let mut failures = Vec::new();
        for p in THEMES {
            for (name, color) in text_tokens(p) {
                // `faint` (and comments, which are faint) only ever sit on panel and canvas (SS §1.2).
                let surfaces: &[&str] =
                    if color == p.faint { &["panel", "canvas"] } else { &["panel", "canvas", "field"] };
                for &bg in surfaces {
                    let ratio = contrast(color, surface(p, bg));
                    let documented = DOCUMENTED_EXCEPTIONS
                        .iter()
                        .any(|&(id, t, b)| id == p.id && b == bg && (t == name || p_token(p, t) == color));
                    if ratio < 4.5 && !documented {
                        failures.push(format!("{:?} {name} {color:?} on {bg}: {ratio:.2}", p.id));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "text tokens below 4.5 : 1:\n{}", failures.join("\n"));
        // The documented exceptions really are below 4.5 (so the list stays honest) and close to it.
        for (id, text, bg) in DOCUMENTED_EXCEPTIONS {
            let p = id.palette();
            let ratio = contrast(p_token(p, text), surface(p, bg));
            assert!((4.0..4.5).contains(&ratio), "{id:?} {text} on {bg}: {ratio:.2}");
        }
        // Disabled text is exempt but stays legible (SS §1.1: 2.34 / 2.76 / 3.10).
        for p in THEMES {
            let ratio = contrast(p.disabled, p.panel);
            assert!((2.2..3.2).contains(&ratio), "{:?} disabled {ratio:.2}", p.id);
        }
    }

    fn p_token(p: &Palette, name: &str) -> Color32 {
        match name {
            "faint" => p.faint,
            "label" => p.label,
            "ok" => p.ok,
            "warn" => p.warn,
            "error" => p.error,
            _ => Color32::TRANSPARENT,
        }
    }

    #[test]
    fn status_tokens_on_status_bg() {
        for p in THEMES {
            for (name, c) in [
                ("status_fg", p.status_fg),
                ("status_ok", p.status_ok),
                ("status_warn", p.status_warn),
                ("status_error", p.status_error),
                ("status_info", p.status_info),
            ] {
                let ratio = contrast(c, p.status_bg);
                assert!(ratio >= 4.5, "{:?} {name} on status_bg: {ratio:.2}", p.id);
            }
        }
    }

    #[test]
    fn ink_tokens_on_tints() {
        for p in THEMES {
            let mut pairs = vec![
                ("hi_ink / hi_bg", p.hi_ink, p.hi_bg),
                ("error_ink / error_bg", p.error_ink, p.error_bg),
                ("ok_ink / ok_bg", p.ok_ink, p.ok_bg),
                ("warn_ink / warn_bg", p.warn_ink, p.warn_bg),
                ("info_ink / info_bg", p.info_ink, p.info_bg),
                ("on_accent / accent", p.on_accent, p.accent),
                ("on_error / error", p.on_error, p.error),
                ("primary_fg / primary_bg", p.primary_fg, p.primary_bg),
                ("on_primary_muted / primary_bg", p.on_primary_muted, p.primary_bg),
                ("pause_fg / pause_bg", p.pause_fg, p.pause_bg),
                ("tab_on_fg / tab_on_bg", p.tab_on_fg, p.tab_on_bg),
                ("chg_name / chg_bg", p.chg_name, p.chg_bg),
                ("chg_value / chg_bg", p.chg_value, p.chg_bg),
                ("cpu_fg / cpu_bg", p.cpu_fg, p.cpu_bg),
                ("mem_fg / mem_bg", p.mem_fg, p.mem_bg),
                ("screen_fg / screen", p.screen_fg, p.screen),
                ("ink / btn_bg", p.ink, p.btn_bg),
                ("ink / btn_hover", p.ink, p.btn_hover),
                ("key / btn_bg", p.key, p.btn_bg),
                // On raised, field and the tinted rows, faint text switches to muted (SS §1.2).
                ("muted / raised", p.muted, p.raised),
                ("muted / field", p.muted, p.field),
                ("muted / run_bg", p.muted, p.run_bg),
                ("muted / bad_bg", p.muted, p.bad_bg),
                ("muted / warn_line_bg", p.muted, p.warn_line_bg),
                ("error / bad_bg", p.error, p.bad_bg),
                ("warn / warn_line_bg", p.warn, p.warn_line_bg),
            ];
            match p.cur_ink {
                // Light and Dark keep syntax colours on the current line.
                None => pairs.extend([
                    ("syn.ins / cur_bg", p.syn.ins, p.cur_bg),
                    ("syn.lab / cur_bg", p.syn.lab, p.cur_bg),
                    ("muted / cur_bg", p.muted, p.cur_bg),
                    ("hi_ink / cur_bg", p.hi_ink, p.cur_bg),
                ]),
                Some(ink) => pairs.push(("cur_ink / cur_bg", ink, p.cur_bg)),
            }
            // Every pipeline chip but "flushed", which is drawn in the disabled colour.
            for s in [PipeStage::If, PipeStage::Id, PipeStage::Ex, PipeStage::Mem, PipeStage::Wb, PipeStage::Stall] {
                let (bg, fg) = p.stage(s);
                pairs.push(("stage chip", fg, bg));
            }
            for (name, fg, bg) in pairs {
                let ratio = contrast(fg, bg);
                assert!(ratio >= 4.5, "{:?} {name}: {ratio:.2}", p.id);
            }
            assert_eq!(p.stage(PipeStage::Flushed).1, p.disabled);
        }
    }

    #[test]
    fn phosphor_highlight_inverts() {
        let p = &PHOSPHOR;
        let black = hex(0x050805);
        assert_eq!(p.cur_ink, Some(black));
        assert_eq!((p.hi_ink, p.chg_name, p.chg_value, p.mem_fg), (black, black, black, black));
        assert_eq!((p.hi_bg, p.cur_bg, p.chg_bg, p.mem_bg), (p.ink, p.ink, p.ink, p.ink));
        // On the inverted fill syntax colours are unreadable, which is why they switch off.
        for c in [p.syn.ins, p.syn.lab, p.syn.reg, p.syn.dir, p.syn.num] {
            assert!(contrast(c, p.cur_bg) < 2.2, "{c:?}");
        }
        assert!(contrast(black, p.cur_bg) > 15.0);
        assert_eq!((LIGHT.cur_ink, DARK.cur_ink), (None, None));
        // The status bar is inverted too: every lead is #050805 on the green bar.
        for c in [p.status_fg, p.status_ok, p.status_warn, p.status_error, p.status_info] {
            assert_eq!(c, black);
        }
    }
}
