//! The Assemble stage's header controls, status line and the dock-wide stale
//! strip (WA §5.2, §5.4).
//!
//! Transitional (CONTRACTS): minimal models; SHELL-HEADER writes the WA §5.2
//! tables and the strip (stub → SHELL-HEADER).

use crate::commands::Command;
use crate::document::Document;
use crate::header::{HeaderAction, HeaderControl, StageHeader, StageInputs};
use crate::panels::{Action, PanelCtx};
use crate::status_bar::{self, StatusLine};
use crate::wb::button::ButtonKind;
use eframe::egui::Ui;

fn control(label: &str, key: Option<&str>, enabled: bool, action: HeaderAction) -> HeaderControl {
    HeaderControl {
        label: label.to_string(),
        icon: None,
        key: key.map(str::to_string),
        enabled,
        tooltip: None,
        disabled_reason: None,
        action,
        kind: ButtonKind::Normal,
    }
}

/// The Assemble header: Re-assemble, Export dump… and the Start run primary.
pub fn header(inputs: &StageInputs) -> StageHeader {
    // stub → SHELL-HEADER
    let can_run = run_available(inputs.doc);
    let mut primary = control("Start run", Some("F5"), can_run, HeaderAction::Cmd(Command::Act(Action::Run)));
    primary.kind = ButtonKind::Primary;
    if !can_run {
        primary.disabled_reason = Some("Assemble the program first (F3).".to_string());
    }
    StageHeader {
        controls: vec![
            control("Re-assemble", Some("F3"), true, HeaderAction::Cmd(Command::Act(Action::Assemble))),
            control("Export dump…", None, true, HeaderAction::ExportMenu),
        ],
        primary,
        hint: None,
    }
}

/// The Assemble status line.
pub fn status(inputs: &StageInputs) -> StatusLine {
    // stub → SHELL-HEADER
    status_bar::transitional_line(inputs)
}

/// Whether a build exists to run.
pub fn run_available(doc: &Document) -> bool {
    // stub → SHELL-HEADER
    doc.assembled_revision.is_some()
}

/// The dock-wide "Out of date" strip of the Assemble dock (WA §5.4); returns
/// whether it was drawn.
pub fn stale_strip(ui: &mut Ui, cx: &mut PanelCtx) -> bool {
    // stub → SHELL-HEADER
    let _ = (ui, cx);
    false
}
