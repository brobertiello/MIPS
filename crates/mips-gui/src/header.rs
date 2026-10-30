//! The 56 px header: logo (app menu), stage tabs, the stage's controls and
//! the right group (SS §6).
//!
//! Transitional (CONTRACTS): a usable header made of a logo button opening the
//! app menu, the three stage tabs and today's toolbar row. SHELL-HEADER builds
//! the designed header (stub → SHELL-HEADER). The frame loop keeps today's
//! menu bar and toolbar until SHELL switches to it.

use crate::breakpoint_list::BreakpointBook;
use crate::commands::{Command, UiState};
use crate::document::Document;
use crate::menus::{self, MenuCtx};
use crate::panels::Action;
use crate::run_controls::RunControls;
use crate::run_state::RunView;
use crate::settings::Settings;
use crate::status_bar::Note;
use crate::toolbar;
use crate::wb::button::ButtonKind;
use crate::wb::{Icon, Tone};
use crate::workbench::{LayoutMode, Stage};
use eframe::egui::{Rect, Response, Ui};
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
    /// "{n} unsaved edits".
    pub unsaved_edits: Option<u64>,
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
    pub gear: Option<Rect>,
    pub help: Option<Rect>,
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

/// Draw the header; pushes the commands the user gave.
pub fn show(ui: &mut Ui, cx: &HeaderCtx, out: &mut Vec<Command>) -> HeaderResponse {
    // stub → SHELL-HEADER: logo button, stage tabs, today's toolbar.
    ui.horizontal(|ui| {
        let logo = ui.button(APP_BRAND).on_hover_text("Menu");
        menus::app_menu(ui, &logo, cx.menu, out);
        if let Some(stage) = crate::wb::tabs::stage_tabs(ui, cx.stage, cx.greyed, STAGE_TIPS) {
            out.push(Command::Act(Action::SwitchStage(stage)));
        }
        ui.separator();
        toolbar::toolbar(ui, cx.inputs.ui, out);
        HeaderResponse { logo, anchors: HeaderAnchors::default() }
    })
    .inner
}
