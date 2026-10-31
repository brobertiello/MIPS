//! The 56 px header (SS §6): the logo that opens the app menu, the stage
//! tabs, a divider, the stage's controls, the hint (Write, Assemble), the
//! Speed button (Run) and the right group (Breakpoints in Run, Settings,
//! Help).
//!
//! What the controls show comes from the stage models: [`StageHeader`] from
//! `write_stage::header` / `assemble_stage::header`, and `RunControls` from
//! `run_controls`. The header only renders them with the `wb` kit.
//!
//! The header fits its width (SS §6.5). [`fit`] measures every part with the
//! active fonts and takes the first arrangement that fits, starting from the
//! layout mode's: Run shortens Speed and Breakpoints at Medium and moves Out,
//! Reset, Speed and Breakpoints into a `More ▾` menu at Compact; when even that
//! does not fit, Over, then Step move in too. Write and Assemble first hide the
//! hint, then move Find, Redo and Undo (Write) or Export dump… (Assemble) into
//! `More ▾`. `More ▾` always sits just before the primary, so the primary
//! (Continue) stays the last control; the logo, the stage tabs, the primary,
//! the gear and "?" never move. When even the most compact arrangement does
//! not fit (very large text in a narrow window), the header draws *tight*
//! from the next frame on: smaller gaps and padding, no logo caret and no key
//! on the primary, until the normal header fits again.
//!
//! The model helpers shared by the Write and Assemble status lines
//! ([`time_label`], [`counted`], [`status_item`]) live here too.

use crate::breakpoint_list::BreakpointBook;
use crate::clock;
use crate::commands::{Command, ShellWindow, UiState};
use crate::document::Document;
use crate::menus::{self, MenuCtx};
use crate::panels::Action;
use crate::run_controls::{Ctl, PrimaryKind, PrimaryStyle, RunControls};
use crate::run_loop::{SPEED_PRESETS, group_thousands, speed_label, speed_short};
use crate::run_state::RunView;
use crate::settings::Settings;
use crate::status_bar::{Note, StatusItem};
use crate::theme::palette;
use crate::toolbar;
use crate::wb::button::{ButtonKind, DisabledTip, WbButton, allocate};
use crate::wb::menu::{self as wbmenu, MenuItem};
use crate::wb::text::{self, GlyphText};
use crate::wb::{Icon, Tone, TypeRole, focus, icons, metrics, tabs};
use crate::workbench::{LayoutMode, Stage};
use crate::{assemble_stage, write_stage};
use eframe::egui::containers::menu::SubMenu;
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    Align, Color32, CornerRadius, Layout, Popup, Rect, Response, Sense, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
};
use mips_core::Machine;
use std::time::SystemTime;

/// The in-app brand (logo, About, Welcome, prompts, menu), PLAN D1. The window
/// title and the storage name stay "MIPS Assembly Simulator".
pub const APP_BRAND: &str = "MIPS/LAB";

/// What a header control does.
#[derive(Clone, Debug, PartialEq)]
pub enum HeaderAction {
    Cmd(Command),
    /// Open the Export menu under the control.
    ExportMenu,
}

/// One header button.
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderControl {
    pub label: String,
    pub icon: Option<Icon>,
    pub key: Option<String>,
    pub enabled: bool,
    pub tooltip: Option<String>,
    pub disabled_reason: Option<String>,
    pub action: HeaderAction,
    pub kind: ButtonKind,
}

/// The controls of the Write or Assemble stage.
#[derive(Clone, Debug, PartialEq)]
pub struct StageHeader {
    pub controls: Vec<HeaderControl>,
    pub primary: HeaderControl,
    pub hint: Option<(String, Tone)>,
}

/// What the header and status models read. The shell precomputes the
/// document values (`MipsApp::stage_inputs`), so header and status code and
/// tests never call `Document` methods.
pub struct StageInputs<'a> {
    pub doc: &'a Document,
    pub settings: &'a Settings,
    pub machine: &'a Machine,
    pub ui: &'a UiState,
    pub run_view: &'a RunView,
    pub breakpoints: &'a BreakpointBook,
    pub note: Option<&'a Note>,
    pub editor_hint: Option<String>,
    pub pending_prompt: Option<String>,
    pub file_label: String,
    pub now: SystemTime,
    /// "CHANGED SINCE {hh:mm}".
    pub dirty_since: Option<SystemTime>,
    /// "({k} edits)" = `doc.stale_hunks().len()` when stale.
    pub stale_edits: Option<usize>,
    /// (errors, warnings) from `doc.problems()`.
    pub problem_counts: (usize, usize),
    /// D18: a failed assembly kept this older build loaded.
    pub kept_build_at: Option<SystemTime>,
}

/// Everything the header draws from.
pub struct HeaderCtx<'a> {
    pub inputs: &'a StageInputs<'a>,
    pub stage: Stage,
    pub mode: LayoutMode,
    /// Stage tabs drawn greyed (nothing to show yet).
    pub greyed: [bool; 3],
    pub write: &'a StageHeader,
    pub assemble: &'a StageHeader,
    pub run: &'a RunControls,
    pub menu: &'a MenuCtx<'a>,
}

/// Where the header's right-group buttons are, for windows that anchor under them.
#[derive(Clone, Copy, Debug, Default)]
pub struct HeaderAnchors {
    pub breakpoints: Option<Rect>,
}

/// What the header returns: the logo's response and the anchors.
pub struct HeaderResponse {
    pub logo: Response,
    pub anchors: HeaderAnchors,
}

/// The stage tabs' tooltips.
pub const STAGE_TIPS: [&str; 3] = [
    "Write the program (Ctrl+1)",
    "See the machine code and memory layout (Ctrl+2)",
    "Run and inspect the program (Ctrl+3)",
];

/// Added to a greyed stage tab's tooltip when the document is blank (SS §6.6).
pub const GREYED_EMPTY: &str = "nothing assembled yet";
/// Added to the greyed Run tab's tooltip after a failed assembly.
pub const GREYED_FAILED: &str = "the last assembly failed";
/// The logo's tooltip (SS §6.1).
pub const LOGO_TIP: &str = "All commands and shortcuts";
/// The Speed button's tooltip at full width (the old toolbar's text).
pub const SPEED_TIP: &str = "How fast Run executes. Slow speeds let you watch each instruction in the Text Segment, \
                             Registers and Memory; Max runs as fast as possible.";
/// The gear's tooltip.
pub const SETTINGS_TIP: &str = "Settings";
/// The "?" button's tooltip.
pub const HELP_TIP: &str = "Help and reference";
/// The `More ▾` button's tooltip.
pub const MORE_TIP: &str = "More commands";

/// Gap between the controls of a group (px; gaps do not scale).
pub const CONTROL_GAP: f32 = 4.0;
/// Height of the logo box (px × chrome scale).
pub const LOGO_H: f32 = 40.0;
/// Height of the divider after the stage tabs (px × chrome scale).
pub const DIVIDER_H: f32 = 30.0;
/// The logo's caret and the gap before it (px × chrome scale).
pub const LOGO_CARET: f32 = 6.0;
/// The gap between groups and the padding when even the most compact
/// arrangement does not fit (very large text in a narrow window). Sized so
/// that the Write header fits a 960 px window at 24 pt with IBM Plex.
pub const TIGHT_GAP: f32 = 4.0;
/// See [`TIGHT_GAP`].
pub const TIGHT_PADDING: f32 = 6.0;
/// The logo's gap from the stage tabs when tight (R89): drawn tight, the
/// header has no divider after the stage tabs, and the logo keeps that room.
pub const TIGHT_LOGO_GAP: f32 = 10.0;
/// The widest divider of the three themes (Light's 2 px frame).
pub const DIVIDER_W_MAX: f32 = 2.0;
/// Width of the `More ▾` menu (px × chrome scale).
pub const MORE_W: f32 = 196.0;
/// Width of the Speed menu (px × chrome scale).
pub const SPEED_W: f32 = 170.0;

/// The gap between the header's groups: 14 (Wide), 12 (Medium, Compact).
pub fn group_gap(mode: LayoutMode) -> f32 {
    if mode == LayoutMode::Wide { 14.0 } else { 12.0 }
}

/// The header's left and right padding: 20 (Wide), 16 (Medium, Compact).
pub fn padding(mode: LayoutMode) -> f32 {
    if mode == LayoutMode::Wide { 20.0 } else { 16.0 }
}

// ---------------------------------------------------------------- model helpers

/// A time of day for the status texts: "10:42", or "2 min ago" when the
/// local offset is unknown (D2).
pub fn time_label(t: SystemTime, now: SystemTime) -> String {
    clock::hh_mm(t).unwrap_or_else(|| clock::ago(t, now))
}

/// "1 ERROR" / "1,204 ERRORS": a grouped count and the right noun.
pub fn counted(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", group_thousands(n as u64), if n == 1 { one } else { many })
}

/// A plain status item.
pub fn status_item(text: impl Into<String>) -> StatusItem {
    StatusItem { text: text.into(), tooltip: None, click: None }
}

/// Which stage tabs are greyed (SS §6.6): Assemble while the document is
/// blank, Run while it is blank or the last assembly failed.
pub fn stage_greying(doc: &Document) -> [bool; 3] {
    [false, !write_stage::assemble_available(doc), !assemble_stage::run_available(doc)]
}

/// The stage tabs' tooltips; a greyed tab says why ("— nothing assembled yet").
pub fn stage_tips(doc: &Document, greyed: [bool; 3]) -> [String; 3] {
    let why = if write_stage::assemble_available(doc) { GREYED_FAILED } else { GREYED_EMPTY };
    std::array::from_fn(|i| if greyed[i] { format!("{} — {why}", STAGE_TIPS[i]) } else { STAGE_TIPS[i].to_string() })
}

/// The tooltip of the Run primary.
pub fn primary_tip(kind: PrimaryKind) -> &'static str {
    match kind {
        PrimaryKind::Run => "Run (F5): execute the program until a breakpoint, input or the end.",
        PrimaryKind::Continue => {
            "Continue (F5): keep running from the current instruction until a breakpoint, input or the end."
        }
        PrimaryKind::Pause => "Pause (F6): stop after the current instruction so you can inspect the state.",
        PrimaryKind::RunAgain => "Run again (F5): reset the program and run it from the start.",
    }
}

/// The button kind of a primary style.
pub fn primary_kind(style: PrimaryStyle) -> ButtonKind {
    match style {
        PrimaryStyle::Primary => ButtonKind::Primary,
        PrimaryStyle::Pause => ButtonKind::Pause,
        PrimaryStyle::Ok => ButtonKind::SuccessPrimary,
    }
}

/// "Speed: 30 instructions per second" (the Medium Speed button's tooltip).
pub fn speed_words(speed: u32) -> String {
    match speed {
        0 => "Speed: maximum".to_string(),
        1 => "Speed: 1 instruction per second".to_string(),
        n => format!("Speed: {} instructions per second", group_thousands(u64::from(n))),
    }
}

/// The colour of a hint's tone. `Hi` (the stale hint) is `hi_ink`, except in
/// Phosphor, whose `hi_ink` is the dark ink of its inverted highlight fills:
/// there the hint takes `label`, the highlight's own colour.
pub fn hint_color(tone: Tone, p: &crate::theme::Palette) -> Color32 {
    if tone == Tone::Hi && p.is_phosphor() { p.label } else { tone.color(p) }
}

/// The names of the Run controls in `More ▾` (index = Back, Step, Over, Out,
/// Reset): the app menu's labels, so they read the same everywhere (R59).
pub const RUN_MENU_NAMES: [&str; 5] =
    [menus::BACK_LABEL, "Step", menus::STEP_OVER_LABEL, menus::STEP_OUT_LABEL, "Reset"];

// ---------------------------------------------------------------- fitting

/// A part of the header, for layout checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Logo,
    StageTabs,
    Divider,
    /// A stage control by index (Run: Back, Step, Over, Out, Reset).
    Control(usize),
    More,
    Primary,
    Hint,
    Speed,
    Breakpoints,
    Gear,
    Help,
}

/// How the header fits its width (SS §6.5).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderFit {
    /// Medium labels: Speed `30/s ▾`, Breakpoints `● 1`.
    pub short: bool,
    /// The stage controls in `More ▾` (indices, in order).
    pub more: Vec<usize>,
    /// Speed and Breakpoints are in `More ▾` (Run, Compact).
    pub extras_in_more: bool,
    /// The hint is shown (Write, Assemble).
    pub hint: bool,
}

impl HeaderFit {
    /// Whether the header shows a `More ▾` button.
    pub fn has_more(&self) -> bool {
        !self.more.is_empty() || self.extras_in_more
    }
}

/// The measured widths [`fit`] arranges (points).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FitWidths {
    /// From the first control to the right padding.
    pub available: f32,
    /// The gap between groups.
    pub gap: f32,
    /// Each stage control.
    pub controls: Vec<f32>,
    /// The controls in the order they move into `More ▾` (Write, Assemble).
    pub order: Vec<usize>,
    pub more: f32,
    pub primary: f32,
    pub hint: Option<f32>,
    /// Speed button (full, short); Run only.
    pub speed: Option<(f32, f32)>,
    /// Breakpoints button (full, short); Run only.
    pub breakpoints: Option<(f32, f32)>,
    /// The gear and "?" with their gap.
    pub right: f32,
}

impl FitWidths {
    /// The width an arrangement needs.
    pub fn needed(&self, f: &HeaderFit) -> f32 {
        let inline = self.controls.iter().enumerate().filter(|(i, _)| !f.more.contains(i)).map(|(_, w)| *w);
        let count = inline.clone().count() + usize::from(f.has_more()) + 1;
        let mut total = inline.sum::<f32>()
            + if f.has_more() { self.more } else { 0.0 }
            + self.primary
            + CONTROL_GAP * (count - 1) as f32;
        if f.hint
            && let Some(hint) = self.hint
        {
            total += self.gap + hint;
        }
        let pick = |(full, short): (f32, f32)| if f.short { short } else { full };
        let mut right = self.right;
        if !f.extras_in_more {
            if let Some(speed) = self.speed {
                total += self.gap + pick(speed);
            }
            if let Some(bp) = self.breakpoints {
                right += CONTROL_GAP + pick(bp);
            }
        }
        total + self.gap + right
    }
}

/// Every arrangement of a stage, from the fullest to the most compact.
fn candidates(stage: Stage, w: &FitWidths) -> Vec<HeaderFit> {
    let make = |short: bool, more: &[usize], extras: bool, hint: bool| {
        let mut more = more.to_vec();
        more.sort_unstable();
        HeaderFit { short, more, extras_in_more: extras, hint }
    };
    let mut out = Vec::new();
    if stage == Stage::Run {
        out.push(make(false, &[], false, false));
        out.push(make(true, &[], false, false));
        // Out and Reset go first, with Speed and Breakpoints; then Over, Step and Back.
        let n = w.controls.len();
        let mut more: Vec<usize> = (3.min(n)..n).collect();
        out.push(make(true, &more, true, false));
        for i in (0..3.min(n)).rev() {
            more.push(i);
            out.push(make(true, &more, true, false));
        }
    } else {
        if w.hint.is_some() {
            out.push(make(false, &[], false, true));
        }
        out.push(make(false, &[], false, false));
        let mut more = Vec::new();
        for &i in &w.order {
            more.push(i);
            out.push(make(false, &more, false, false));
        }
    }
    out
}

/// The arrangement of the header for its width (SS §6.5): from the layout
/// mode's arrangement on (Run: Wide full labels, Medium short labels,
/// Compact `More ▾`), the first one that fits; the most compact when none does.
pub fn fit(stage: Stage, mode: LayoutMode, w: &FitWidths) -> HeaderFit {
    let all = candidates(stage, w);
    let start = match (stage, mode) {
        (Stage::Run, LayoutMode::Medium) => 1,
        (Stage::Run, LayoutMode::Compact) => 2,
        _ => 0,
    }
    .min(all.len() - 1);
    all[start..].iter().find(|f| w.needed(f) <= w.available + 0.5).unwrap_or(&all[all.len() - 1]).clone()
}

// ---------------------------------------------------------------- drawing

/// The header as drawn: its response and, for the tests, where each part
/// went and the arrangement.
pub struct HeaderLayout {
    pub response: HeaderResponse,
    #[cfg(test)]
    pub parts: Vec<(Part, Rect)>,
    #[cfg(test)]
    pub fit: HeaderFit,
    /// Drawn tight: smaller gaps and padding, no logo caret and no key on the
    /// primary (see [`TIGHT_GAP`]).
    #[cfg(test)]
    pub tight: bool,
}

/// What drawing tight saves (points): the four group gaps of the most compact
/// arrangement and the divider (the logo keeps [`TIGHT_LOGO_GAP`], the stage
/// tabs [`TIGHT_GAP`] before the controls), the two paddings, the logo's caret
/// and the primary's key (`primary_key`: the primary's width with its key
/// minus without). The divider counts at its widest, so the header never
/// flips between the two looks.
pub fn tight_savings(mode: LayoutMode, s: f32, primary_key: f32) -> f32 {
    let gaps = 4.0 * group_gap(mode) + DIVIDER_W_MAX - TIGHT_LOGO_GAP - 2.0 * TIGHT_GAP;
    gaps + 2.0 * (padding(mode) - TIGHT_PADDING) + 2.0 * LOGO_CARET * s + primary_key
}

/// A button of the header, from a [`HeaderControl`] or a run [`Ctl`].
#[derive(Clone)]
struct Btn<'a> {
    label: &'a str,
    icon: Option<Icon>,
    key: Option<&'a str>,
    kind: ButtonKind,
    enabled: bool,
    tooltip: Option<&'a str>,
    disabled: Option<DisabledTip<'a>>,
    /// The command a click gives (None: the Export menu).
    command: Option<Command>,
    /// The name in `More ▾`.
    menu_label: &'a str,
}

impl<'a> Btn<'a> {
    fn of_control(c: &'a HeaderControl) -> Self {
        Self {
            label: &c.label,
            icon: c.icon,
            key: c.key.as_deref(),
            kind: c.kind,
            enabled: c.enabled,
            tooltip: c.tooltip.as_deref(),
            disabled: c.disabled_reason.as_deref().map(DisabledTip::Plain),
            command: match &c.action {
                HeaderAction::Cmd(cmd) => Some(cmd.clone()),
                HeaderAction::ExportMenu => None,
            },
            menu_label: &c.label,
        }
    }

    fn of_ctl(c: &'a Ctl, menu_label: &'a str) -> Self {
        let disabled = c.disabled_tip.as_ref().map(|(title, note)| {
            if note.is_empty() { DisabledTip::Plain(title) } else { DisabledTip::Dark { title, note } }
        });
        Self {
            label: c.label,
            icon: None,
            key: Some(c.key),
            kind: ButtonKind::Normal,
            enabled: c.enabled,
            tooltip: Some(&c.tip),
            disabled,
            command: Some(Command::Act(c.action.clone())),
            menu_label,
        }
    }

    fn wb(&self) -> WbButton<'a> {
        let mut b = WbButton::new(self.label).kind(self.kind).enabled(self.enabled);
        if let Some(icon) = self.icon {
            b = b.icon(icon);
        }
        if let Some(key) = self.key {
            b = b.key(key);
        }
        if let Some(tip) = self.tooltip {
            b = b.tooltip(tip);
        }
        if let Some(tip) = self.disabled {
            b = b.disabled_tip(tip);
        }
        b
    }

    /// The row of this button in `More ▾`; returns whether it was clicked.
    fn menu_row(&self, ui: &mut Ui, rule_above: bool) -> bool {
        let mut item = MenuItem::new(self.menu_label).enabled(self.enabled).rule_above(rule_above);
        if let Some(key) = self.key {
            item = item.key(key);
        }
        if let Some(tip) = self.tooltip {
            item = item.tooltip(tip);
        }
        if let Some(DisabledTip::Plain(tip) | DisabledTip::Dark { title: tip, .. }) = self.disabled {
            item = item.disabled_tooltip(tip);
        }
        wbmenu::item(ui, item).clicked()
    }
}

/// The logo laid out: the "MIPS/LAB" text.
fn logo_text(ui: &Ui) -> GlyphText {
    text::glyph_text(ui, TypeRole::Logo, APP_BRAND, Color32::PLACEHOLDER, TextWrapping::no_max_width())
}

/// The logo button (SS §6.1): no frame when closed (painted ▾ in `muted`
/// after the text), `raised` on hover, `primary_bg` with `primary_fg` while the
/// app menu is open. Its box reaches into the padding and the gap around it,
/// so the text lines up with the header's padding.
fn logo(
    ui: &mut Ui,
    (padding, gap): (f32, f32),
    with_caret: bool,
    menu: &MenuCtx,
    out: &mut Vec<Command>,
) -> (Response, Rect) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let laid = logo_text(ui);
    let (caret, pad) = (LOGO_CARET * s, 10.0 * s);
    let caret_room = if with_caret { 2.0 * caret } else { 0.0 };
    let (slot, _) = ui.allocate_exact_size(vec2(laid.size().x + caret_room, LOGO_H * s), Sense::hover());
    let boxed = Rect::from_min_max(
        pos2(slot.left() - pad.min(padding), slot.top()),
        pos2(slot.right() + pad.min((gap - CONTROL_GAP).max(0.0)), slot.bottom()),
    );
    let response = ui.interact(boxed, ui.id().with("wb-header-logo"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, APP_BRAND));
    menus::app_menu(ui, &response, menu, out);
    let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));
    if ui.is_rect_visible(boxed) {
        let hovered = response.hovered() || response.has_focus();
        let (fill, fg, caret_color) = if open {
            (Some(p.primary_bg), p.primary_fg, p.primary_fg)
        } else if hovered {
            (Some(p.raised), p.ink, p.muted)
        } else {
            (None, p.ink, p.muted)
        };
        let painter = ui.painter();
        if let Some(fill) = fill {
            painter.rect_filled(boxed, CornerRadius::same(p.btn_radius), fill);
        }
        laid.paint(painter, pos2(slot.left(), slot.center().y - laid.size().y / 2.0), fg);
        if with_caret {
            let caret_rect =
                Rect::from_center_size(pos2(slot.right() - caret / 2.0, slot.center().y), vec2(caret, caret));
            icons::paint(painter, caret_rect, Icon::CaretDown, caret_color);
        }
        focus::ring_part(ui, &response, boxed);
    }
    let response = if open { response } else { response.on_hover_text(LOGO_TIP) };
    (response, boxed)
}

/// Geometry of the Medium Breakpoints button: (padding, dot, gap) in points.
fn dot_geometry(ui: &Ui) -> (f32, f32, f32) {
    let s = metrics(ui).s;
    (10.0 * s, 9.0 * s, 6.0 * s)
}

fn dot_label(ui: &Ui, count: &str) -> GlyphText {
    text::glyph_text(ui, TypeRole::Button, count, Color32::PLACEHOLDER, TextWrapping::no_max_width())
}

/// The width of the Medium Breakpoints button.
fn breakpoints_dot_width(ui: &Ui, count: &str) -> f32 {
    let (pad, dot, gap) = dot_geometry(ui);
    2.0 * pad + dot + gap + dot_label(ui, count).size().x
}

/// The Medium Breakpoints button: a painted 9 px breakpoint dot and the count
/// (`● 1`), with the full name in its tooltip.
fn breakpoints_dot(ui: &mut Ui, count: &str) -> Response {
    let p = palette(ui);
    let (pad, dot, gap) = dot_geometry(ui);
    let laid = dot_label(ui, count);
    let size = vec2(breakpoints_dot_width(ui, count), metrics(ui).button_h);
    let (rect, response) = allocate(ui, size, true, Sense::click());
    let name = format!("Breakpoints ({count})");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
    if ui.is_rect_visible(rect) {
        let look = ButtonKind::Normal.look(&p, true, response.hovered() || response.has_focus());
        let painter = ui.painter();
        painter.rect(rect, CornerRadius::same(p.btn_radius), look.bg, look.border, StrokeKind::Inside);
        painter.circle_filled(pos2(rect.left() + pad + dot / 2.0, rect.center().y), dot / 2.0, p.bp);
        laid.paint(painter, pos2(rect.left() + pad + dot + gap, rect.center().y - laid.size().y / 2.0), look.fg);
        focus::ring(ui, &response);
    }
    response.on_hover_text(name)
}

/// The rows of the Speed menu: every preset, ✓ on the current one.
fn speed_rows(ui: &mut Ui, current: u32, out: &mut Vec<Command>) {
    let s = metrics(ui).s;
    ui.set_min_width(SPEED_W * s);
    ui.spacing_mut().item_spacing.y = 0.0;
    for preset in SPEED_PRESETS {
        let label = speed_label(preset);
        let mut item = MenuItem::new(&label);
        if preset == current {
            item = item.check(true);
        }
        if wbmenu::item(ui, item).clicked() && preset != current {
            out.push(Command::SetSpeed(preset));
        }
    }
}

/// The `More ▾` button and its menu (`wb::menu` rows, 196 px wide).
fn more_button(ui: &mut Ui, rows: impl FnOnce(&mut Ui)) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let response = ui.push_id("wb-header-more", |ui| WbButton::new("More ▾").tooltip(MORE_TIP).show(ui)).inner;
    Popup::menu(&response).frame(wbmenu::menu_frame(&p)).show(|ui| {
        ui.set_min_width(MORE_W * s);
        ui.spacing_mut().item_spacing.y = 0.0;
        rows(ui);
    });
    response
}

/// Draw the header; pushes the commands the user gave.
pub fn show(ui: &mut Ui, cx: &HeaderCtx, out: &mut Vec<Command>) -> HeaderResponse {
    show_layout(ui, cx, out).response
}

/// Draw the header into the ui's whole width (the shell's 56·s top panel)
/// and say where everything went. The header paints its own `panel` fill and
/// bottom `header_rule` over the whole panel, and measures its padding (20 /
/// 16) from the panel's outer edges, so a margin on the panel's frame does
/// not add to it.
pub fn show_layout(ui: &mut Ui, cx: &HeaderCtx, out: &mut Vec<Command>) -> HeaderLayout {
    let p = palette(ui);
    let m = metrics(ui);
    // Tight when last frame found that even the most compact arrangement does not fit.
    let tight_id = ui.id().with("wb-header-tight");
    let tight = ui.ctx().data(|d| d.get_temp::<bool>(tight_id)).unwrap_or(false);
    let gap = if tight { TIGHT_GAP } else { group_gap(cx.mode) };
    let max = ui.max_rect();
    let clip = ui.clip_rect();
    // The whole strip: the panel's frame margin (if any) belongs to the header too.
    let top = clip.top().min(max.top());
    let bar = Rect::from_min_max(
        pos2(clip.left().min(max.left()), top),
        pos2(clip.right().max(max.right()), top + m.header_h),
    );
    let rule = p.header_rule;
    ui.painter().rect_filled(bar, 0.0, p.panel);
    ui.painter().hline(bar.x_range(), bar.bottom() - rule.width / 2.0, rule);
    let pad = if tight { TIGHT_PADDING } else { padding(cx.mode) };
    let inner =
        Rect::from_min_max(pos2(bar.left() + pad, bar.top()), pos2(bar.right() - pad, bar.bottom() - rule.width));
    let mut parts = Vec::new();

    // Logo, stage tabs, divider.
    let mut left = ui.new_child(
        UiBuilder::new().id_salt("wb-header-left").max_rect(inner).layout(Layout::left_to_right(Align::Center)),
    );
    left.spacing_mut().item_spacing = Vec2::ZERO;
    let logo_gap = if tight { TIGHT_LOGO_GAP } else { gap };
    let (logo_response, logo_rect) = logo(&mut left, (pad, logo_gap), !tight, cx.menu, out);
    parts.push((Part::Logo, logo_rect));
    left.add_space(logo_gap);
    let tabs_left = left.cursor().min.x;
    let tips = stage_tips(cx.inputs.doc, cx.greyed);
    if let Some(stage) = tabs::stage_tabs(&mut left, cx.stage, cx.greyed, [&tips[0], &tips[1], &tips[2]])
        && stage != cx.stage
    {
        out.push(Command::Act(Action::SwitchStage(stage)));
    }
    let cy = inner.center().y;
    let band = |x0: f32, x1: f32, h: f32| Rect::from_x_y_ranges(x0..=x1, (cy - h / 2.0)..=(cy + h / 2.0));
    parts.push((Part::StageTabs, band(tabs_left, left.cursor().min.x, m.button_h)));
    left.add_space(gap);
    // Tight, the divider gives its room to the logo's gap (R89).
    if !tight {
        let (divider, _) = left.allocate_exact_size(vec2(p.frame.width, DIVIDER_H * m.s), Sense::hover());
        left.painter().rect_filled(divider, 0.0, p.frame.color);
        parts.push((Part::Divider, divider));
        left.add_space(gap);
    }
    let x0 = left.cursor().min.x;

    // The stage's buttons, measured.
    let run = cx.run;
    let (buttons, primary, hint): (Vec<Btn<'_>>, Btn<'_>, Option<&(String, Tone)>) = match cx.stage {
        Stage::Run => {
            let ctls = [&run.back, &run.step, &run.over, &run.out, &run.reset];
            let buttons = ctls.iter().zip(RUN_MENU_NAMES).map(|(c, name)| Btn::of_ctl(c, name)).collect();
            let primary = Btn {
                label: run.primary.label,
                icon: None,
                key: Some(run.primary.key),
                kind: primary_kind(run.primary.style),
                enabled: true,
                tooltip: Some(primary_tip(run.primary.kind)),
                disabled: None,
                command: Some(Command::Act(run.primary.action.clone())),
                menu_label: run.primary.label,
            };
            (buttons, primary, None)
        }
        Stage::Write | Stage::Assemble => {
            let model = if cx.stage == Stage::Write { cx.write } else { cx.assemble };
            let buttons = model.controls.iter().map(Btn::of_control).collect();
            (buttons, Btn::of_control(&model.primary), model.hint.as_ref())
        }
    };
    // Tight: the primary keeps its label (its tooltip names the key).
    let primary_key = {
        let bare = Btn { key: None, ..primary.clone() };
        primary.wb().measure(&left) - bare.wb().measure(&left)
    };
    let primary = if tight { Btn { key: None, ..primary } } else { primary };
    let hint_text = hint.map(|(text, _)| {
        text::glyph_text(&left, TypeRole::Ui, text, Color32::PLACEHOLDER, TextWrapping::no_max_width())
    });
    let speed_short_label = run.speed.strip_prefix("Speed ").unwrap_or(&run.speed).to_string();
    let bp_count = run.breakpoints.rsplit(' ').next().unwrap_or_default().to_string();
    let is_run = cx.stage == Stage::Run;
    // Export dump… moves first, then the controls from the right.
    let mut order: Vec<usize> = (0..buttons.len()).filter(|&i| buttons[i].command.is_none()).collect();
    order.extend((0..buttons.len()).rev().filter(|&i| buttons[i].command.is_some()));
    let widths = FitWidths {
        available: inner.right() - x0,
        gap,
        controls: buttons.iter().map(|b| b.wb().measure(&left)).collect(),
        order,
        more: WbButton::new("More ▾").measure(&left),
        primary: primary.wb().measure(&left),
        hint: hint_text.as_ref().map(|h| h.size().x),
        speed: is_run
            .then(|| (WbButton::new(&run.speed).measure(&left), WbButton::new(&speed_short_label).measure(&left))),
        breakpoints: is_run
            .then(|| (WbButton::new(&run.breakpoints).measure(&left), breakpoints_dot_width(&left, &bp_count))),
        right: WbButton::new(SETTINGS_TIP).icon(Icon::Gear).kind(ButtonKind::IconOnly).measure(&left)
            + CONTROL_GAP
            + WbButton::new("?").kind(ButtonKind::IconOnly).measure(&left),
    };
    let fit = fit(cx.stage, cx.mode, &widths);
    // Draw tight from the next frame on when even the most compact arrangement
    // overflows; back to normal once it would fit without the savings.
    let compact = candidates(cx.stage, &widths).pop().map_or(0.0, |f| widths.needed(&f));
    let slack = widths.available - compact;
    let next = if tight { slack < tight_savings(cx.mode, m.s, primary_key) } else { slack < 0.0 };
    if next != tight {
        ui.ctx().data_mut(|d| d.insert_temp(tight_id, next));
        ui.ctx().request_repaint();
    }

    // The right group, from the right edge.
    let mut right = ui.new_child(
        UiBuilder::new().id_salt("wb-header-right").max_rect(inner).layout(Layout::right_to_left(Align::Center)),
    );
    right.spacing_mut().item_spacing = vec2(CONTROL_GAP, 0.0);
    let help = WbButton::new("?").kind(ButtonKind::IconOnly).tooltip(HELP_TIP).show(&mut right);
    if help.clicked() {
        out.push(Command::OpenWindow(ShellWindow::Reference(None)));
    }
    parts.push((Part::Help, help.rect));
    let gear =
        WbButton::new(SETTINGS_TIP).icon(Icon::Gear).kind(ButtonKind::IconOnly).tooltip(SETTINGS_TIP).show(&mut right);
    if gear.clicked() {
        out.push(Command::OpenWindow(ShellWindow::Settings(None)));
    }
    parts.push((Part::Gear, gear.rect));
    let mut anchors = HeaderAnchors { breakpoints: None };
    if is_run && !fit.extras_in_more {
        let tip = toolbar::breakpoints_tooltip();
        let bp = if fit.short {
            breakpoints_dot(&mut right, &bp_count)
        } else {
            WbButton::new(&run.breakpoints).tooltip(&tip).show(&mut right)
        };
        if bp.clicked() {
            out.push(Command::Act(Action::ShowBreakpoints));
        }
        parts.push((Part::Breakpoints, bp.rect));
        anchors.breakpoints = Some(bp.rect);
    }
    let right_left = right.min_rect().left();

    // The stage's controls, More ▾, the primary, the hint and Speed; never past the right group.
    let limit = right_left - CONTROL_GAP;
    left.set_clip_rect(left.clip_rect().intersect(Rect::from_x_y_ranges(..=limit, bar.y_range())));
    let mut first = true;
    let mut space = |ui: &mut Ui| {
        if !std::mem::take(&mut first) {
            ui.add_space(CONTROL_GAP);
        }
    };
    for (i, b) in buttons.iter().enumerate() {
        if fit.more.contains(&i) {
            continue;
        }
        space(&mut left);
        let response = left.push_id(("wb-header-control", i), |ui| b.wb().show(ui)).inner;
        if response.clicked()
            && let Some(cmd) = &b.command
        {
            out.push(cmd.clone());
        }
        if b.command.is_none() {
            menus::export_menu(&mut left, &response, cx.menu, out);
        }
        parts.push((Part::Control(i), response.rect));
    }
    if fit.has_more() {
        space(&mut left);
        let speed = cx.inputs.ui.speed;
        let more = more_button(&mut left, |ui| {
            for &i in &fit.more {
                if buttons[i].menu_row(ui, false) {
                    match &buttons[i].command {
                        Some(cmd) => out.push(cmd.clone()),
                        None => out.push(Command::Act(Action::OpenExportSheet(None))),
                    }
                }
            }
            if fit.extras_in_more {
                let label = format!("Speed: {}", speed_short(speed));
                let row = wbmenu::item(
                    ui,
                    MenuItem::new(&label).submenu(true).rule_above(!fit.more.is_empty()).tooltip(SPEED_TIP),
                );
                SubMenu::new().show(ui, &row, |ui| speed_rows(ui, speed, out));
                let label = format!("Breakpoints… ({bp_count})");
                if wbmenu::item(ui, MenuItem::new(&label).tooltip(&toolbar::breakpoints_tooltip())).clicked() {
                    out.push(Command::Act(Action::ShowBreakpoints));
                }
            }
        });
        parts.push((Part::More, more.rect));
        if fit.extras_in_more {
            anchors.breakpoints = Some(more.rect);
        }
    }
    space(&mut left);
    let primary_response = left.push_id("wb-header-primary", |ui| primary.wb().show(ui)).inner;
    if primary_response.clicked()
        && let Some(cmd) = &primary.command
    {
        out.push(cmd.clone());
    }
    parts.push((Part::Primary, primary_response.rect));
    if fit.hint
        && let (Some(laid), Some((text, tone))) = (&hint_text, hint)
    {
        left.add_space(gap);
        let room = (limit - left.cursor().min.x).max(0.0);
        let laid = if laid.size().x <= room {
            laid.clone()
        } else {
            text::glyph_text(&left, TypeRole::Ui, text, Color32::PLACEHOLDER, TextWrapping::truncate_at_width(room))
        };
        let (rect, _) = left.allocate_exact_size(vec2(laid.size().x, laid.size().y), Sense::hover());
        laid.paint(left.painter(), rect.min, hint_color(*tone, &p));
        parts.push((Part::Hint, rect));
    }
    if is_run && !fit.extras_in_more {
        left.add_space(gap);
        let (label, tip) = if fit.short {
            (speed_short_label.clone(), speed_words(cx.inputs.ui.speed))
        } else {
            (run.speed.clone(), SPEED_TIP.to_string())
        };
        let speed = left.push_id("wb-header-speed", |ui| WbButton::new(&label).tooltip(&tip).show(ui)).inner;
        let current = cx.inputs.ui.speed;
        Popup::menu(&speed).frame(wbmenu::menu_frame(&p)).show(|ui| speed_rows(ui, current, out));
        parts.push((Part::Speed, speed.rect));
    }

    ui.advance_cursor_after_rect(Rect::from_min_max(max.min, pos2(max.right(), bar.bottom())));
    HeaderLayout {
        response: HeaderResponse { logo: logo_response, anchors },
        #[cfg(test)]
        parts,
        #[cfg(test)]
        fit,
        #[cfg(test)]
        tight,
    }
}

#[cfg(test)]
pub mod fixtures;
#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;
