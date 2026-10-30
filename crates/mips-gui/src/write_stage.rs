//! The Write stage's header controls and status line (WA §3.2, SS §6.2, §8.3).
//!
//! Both models are pure functions of [`StageInputs`]: the header renders
//! [`header`], the status bar renders [`status`]. They read the document's
//! fields and the values the shell precomputed, never the `Document` methods.

use crate::assemble_stage::{self, BuildState};
use crate::commands::{Command, EditorCommand};
use crate::document::Document;
use crate::header::{self, HeaderAction, HeaderControl, StageHeader, StageInputs};
use crate::panels::Action;
use crate::run_loop::group_thousands;
use crate::status_bar::{StatusItem, StatusLine};
use crate::wb::button::ButtonKind;
use crate::wb::{Icon, Tone};
use mips_core::Diagnostic;
use mips_core::syscalls::TextEncoding;

/// The hint next to a disabled Assemble (WA §3.2, verbatim).
pub const NOTHING_TO_ASSEMBLE: &str = "nothing to assemble yet";
/// Why the controls that need text are off on a blank document.
pub const EMPTY_REASON: &str = "The document is empty: write some code first.";
/// Why editing controls are off while the program runs (WA §3.3.4 wording).
pub const LOCKED_REASON: &str = "The program is running, so the source is read-only. Pause (F6) to edit it.";
/// The Assemble button's tooltip (the old toolbar's text).
pub const ASSEMBLE_TIP: &str = "Assemble (F3): translate the editor's code into machine code and load it.";

/// Errors from this many on name the line to start with (SS §8.3 `large`).
pub const START_WITH_FROM: usize = 10;

fn control(
    label: &str,
    icon: Option<Icon>,
    key: Option<&str>,
    enabled: bool,
    tooltip: &str,
    disabled_reason: &str,
    command: Command,
) -> HeaderControl {
    HeaderControl {
        label: label.to_string(),
        icon,
        key: key.map(str::to_string),
        enabled,
        tooltip: Some(tooltip.to_string()),
        disabled_reason: (!enabled).then(|| disabled_reason.to_string()),
        action: HeaderAction::Cmd(command),
        kind: ButtonKind::Normal,
    }
}

/// The Write header (WA §3.2): New, Open…, Save, ↶ Undo, ↷ Redo, Find and the
/// Assemble primary. A blank document turns off Save, Undo, Find and
/// Assemble and shows the hint `nothing to assemble yet`.
pub fn header(inputs: &StageInputs) -> StageHeader {
    let blank = !assemble_available(inputs.doc);
    let ui = inputs.ui;
    let running = ui.running;
    let undo_reason = if blank {
        EMPTY_REASON
    } else if running {
        LOCKED_REASON
    } else {
        "Nothing to undo."
    };
    let redo_reason = if running { LOCKED_REASON } else { "Nothing to redo." };
    let controls = vec![
        control("New", None, None, true, "Start a new program (Ctrl+N).", "", Command::Act(Action::NewFile)),
        control("Open…", None, None, true, "Open an assembly file (Ctrl+O).", "", Command::Act(Action::OpenFile)),
        control(
            "Save",
            None,
            Some("Ctrl+S"),
            !blank,
            "Save the program (Ctrl+S).",
            EMPTY_REASON,
            Command::Act(Action::Save),
        ),
        control(
            "Undo",
            Some(Icon::Undo),
            None,
            !blank && !running && ui.edit_can_undo,
            "Undo the last edit in the editor (Ctrl+Z).",
            undo_reason,
            Command::Editor(EditorCommand::Undo),
        ),
        control(
            "Redo",
            Some(Icon::Redo),
            None,
            !running && ui.edit_can_redo,
            "Redo the last edit you undid in the editor (Ctrl+Y).",
            redo_reason,
            Command::Editor(EditorCommand::Redo),
        ),
        control(
            "Find",
            None,
            Some("Ctrl+F"),
            !blank,
            "Find text in the source (Ctrl+F).",
            EMPTY_REASON,
            Command::Editor(EditorCommand::Find),
        ),
    ];
    let mut primary = control(
        "Assemble",
        None,
        Some("F3"),
        !blank,
        ASSEMBLE_TIP,
        "Nothing to assemble yet: write some code first.",
        Command::Act(Action::Assemble),
    );
    primary.kind = ButtonKind::Primary;
    StageHeader { controls, primary, hint: blank.then(|| (NOTHING_TO_ASSEMBLE.to_string(), Tone::Muted)) }
}

/// Whether the converted-encoding notice is up (WA §3.3.4): the file was
/// stored in another encoding and will be saved as UTF-8.
pub fn encoding_notice(doc: &Document) -> bool {
    doc.encoding != TextEncoding::Utf8 && !doc.encoding_notice_dismissed
}

/// How many source files the program has (main + includes), from the live
/// check, else the last build, else the includes of the last assembly.
pub fn file_count(doc: &Document) -> usize {
    if !doc.live.files.is_empty() {
        doc.live.files.len()
    } else if let Some(build) = &doc.last_build
        && !build.files.is_empty()
    {
        build.files.len()
    } else {
        1 + doc.includes.len()
    }
}

/// The assembler diagnostics shown while writing (WA §2.4): the live check's
/// when it ran, else the last assembly's.
fn writing_diagnostics<'a>(inputs: &StageInputs<'a>) -> &'a [Diagnostic] {
    let doc = inputs.doc;
    if inputs.settings.live_check && doc.live.revision > 0 { &doc.live.diagnostics } else { &doc.diagnostics }
}

/// "LINE 1,186" for the first error of the main file, "{FILE}:12" for one in an include.
fn first_error_place(inputs: &StageInputs) -> Option<String> {
    let doc = inputs.doc;
    let errors = writing_diagnostics(inputs).iter().filter(|d| d.is_error());
    let first = errors.min_by_key(|d| (d.loc.file != 0, d.loc.file, d.loc.line))?;
    if first.loc.file == 0 {
        return Some(format!("LINE {}", group_thousands(u64::from(first.loc.line))));
    }
    let files = if doc.live.files.is_empty() {
        doc.last_build.as_ref().map(|b| b.files.as_slice()).unwrap_or_default()
    } else {
        doc.live.files.as_slice()
    };
    let name = files.get(usize::from(first.loc.file))?;
    Some(format!("{}:{}", name.name.to_uppercase(), group_thousands(u64::from(first.loc.line))))
}

/// The right text for `errors` errors: `FIX 1 ERROR TO ASSEMBLE (F3)`, or from
/// ten on `FIX 212 ERRORS TO ASSEMBLE — START WITH LINE 1,186`.
pub fn fix_errors_text(errors: usize, first: Option<&str>) -> String {
    let what = header::counted(errors, "ERROR", "ERRORS");
    match first {
        Some(place) if errors >= START_WITH_FROM => format!("FIX {what} TO ASSEMBLE — START WITH {place}"),
        _ => format!("FIX {what} TO ASSEMBLE (F3)"),
    }
}

/// The right text while the unsaved-changes prompt is open: `OPENING LAB2.ASM…`
/// from the prompt's verb ("opening lab2.asm"); quitting reads `CLOSING…`.
pub fn prompt_text(verb: &str) -> String {
    if verb.trim().eq_ignore_ascii_case("quitting") {
        return "CLOSING…".to_string();
    }
    format!("{}…", verb.trim().trim_end_matches('…').to_uppercase())
}

/// The Write status line (WA §3.2, precedence of SS §8.3). No lead; items
/// `EDITING` (or `EDITING LOCKED` while running), `{FILE}` (+ ` · UNSAVED`)
/// and the third item (EMPTY > encoding > `{k} FILES` > `NOT ASSEMBLED` /
/// `ASSEMBLED {hh:mm}` / `CHANGED SINCE {hh:mm}`); the right text by
/// precedence: pending prompt > live note > editing locked > editor hint >
/// encoding hint > errors > empty > default.
pub fn status(inputs: &StageInputs) -> StatusLine {
    let doc = inputs.doc;
    let blank = !assemble_available(doc);
    let locked = inputs.ui.running;
    let mut items = vec![header::status_item(if locked { "EDITING LOCKED" } else { "EDITING" })];
    let mut file = inputs.file_label.to_uppercase();
    if doc.dirty {
        file.push_str(" · UNSAVED");
    }
    items.push(StatusItem { tooltip: doc.path.as_ref().map(|p| p.display().to_string()), ..header::status_item(file) });
    let build = assemble_stage::build_state(doc, inputs.ui);
    let build_time = doc.last_build.as_ref().map(|b| b.when);
    let prompt = inputs.pending_prompt.as_deref().map(prompt_text);
    if prompt.is_none() {
        let third = if blank {
            "EMPTY".to_string()
        } else if encoding_notice(doc) {
            format!("CONVERTED FROM {}", doc.encoding.describe().to_uppercase())
        } else if file_count(doc) > 1 {
            format!("{} FILES", group_thousands(file_count(doc) as u64))
        } else {
            match build {
                BuildState::None | BuildState::Failed { .. } => "NOT ASSEMBLED".to_string(),
                BuildState::Ok { .. } => match build_time {
                    Some(t) => format!("ASSEMBLED {}", header::time_label(t, inputs.now).to_uppercase()),
                    None => "ASSEMBLED".to_string(),
                },
                // The time of the build the source changed since (PLAN §9.3 R27).
                BuildState::Stale => match build_time.or(inputs.dirty_since) {
                    Some(t) => format!("CHANGED SINCE {}", header::time_label(t, inputs.now).to_uppercase()),
                    None => "CHANGED SINCE ASSEMBLING".to_string(),
                },
            }
        };
        items.push(header::status_item(third));
    }
    let errors = inputs.problem_counts.0;
    let (right, right_is_note, right_tooltip) = if let Some(prompt) = prompt {
        (prompt, false, None)
    } else if let Some(note) = inputs.note {
        (crate::status_bar::status_caps(&note.text), true, Some(note.text.clone()))
    } else if locked {
        ("PAUSE (F6) TO EDIT".to_string(), false, None)
    } else if let Some(hint) = inputs.editor_hint.as_deref().filter(|h| !h.is_empty()) {
        (crate::status_bar::status_caps(hint), false, None)
    } else if !blank && encoding_notice(doc) {
        ("CTRL+S SAVES IT AS UTF-8".to_string(), false, None)
    } else if errors > 0 {
        (fix_errors_text(errors, first_error_place(inputs).as_deref()), false, None)
    } else if blank {
        ("WRITE SOME CODE, THEN ASSEMBLE (F3)".to_string(), false, None)
    } else {
        let text = match build {
            BuildState::None | BuildState::Failed { .. } => "PRESS F3 TO ASSEMBLE",
            BuildState::Ok { .. } => "F5 RUN · F7 STEP",
            BuildState::Stale => "F3 RE-ASSEMBLES",
        };
        (text.to_string(), false, None)
    };
    StatusLine { lead: None, items, right, right_tooltip, right_is_note }
}

/// Whether there is anything to assemble (the source is not blank).
pub fn assemble_available(doc: &Document) -> bool {
    !doc.text.trim().is_empty()
}

#[cfg(test)]
mod tests;
