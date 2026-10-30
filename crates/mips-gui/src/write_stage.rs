//! The Write stage's header controls and status line (WA §3.2).
//!
//! Transitional (CONTRACTS): minimal models; SHELL-HEADER writes the WA §3.2
//! tables (stub → SHELL-HEADER).

use crate::commands::Command;
use crate::document::Document;
use crate::header::{HeaderAction, HeaderControl, StageHeader, StageInputs};
use crate::panels::Action;
use crate::status_bar::{self, StatusLine};
use crate::wb::button::ButtonKind;

fn control(label: &str, key: Option<&str>, enabled: bool, action: Action) -> HeaderControl {
    HeaderControl {
        label: label.to_string(),
        icon: None,
        key: key.map(str::to_string),
        enabled,
        tooltip: None,
        disabled_reason: None,
        action: HeaderAction::Cmd(Command::Act(action)),
        kind: ButtonKind::Normal,
    }
}

/// The Write header: New, Open, Save and the Assemble primary.
pub fn header(inputs: &StageInputs) -> StageHeader {
    // stub → SHELL-HEADER
    let can_assemble = assemble_available(inputs.doc);
    let mut primary = control("Assemble", Some("F3"), can_assemble, Action::Assemble);
    primary.kind = ButtonKind::Primary;
    if !can_assemble {
        primary.disabled_reason = Some("Write a program first.".to_string());
    }
    StageHeader {
        controls: vec![
            control("New", None, true, Action::NewFile),
            control("Open", None, true, Action::OpenFile),
            control("Save", Some("Ctrl+S"), true, Action::Save),
        ],
        primary,
        hint: None,
    }
}

/// The Write status line.
pub fn status(inputs: &StageInputs) -> StatusLine {
    // stub → SHELL-HEADER
    status_bar::transitional_line(inputs)
}

/// Whether there is anything to assemble (the source is not blank).
pub fn assemble_available(doc: &Document) -> bool {
    !doc.text.trim().is_empty()
}
