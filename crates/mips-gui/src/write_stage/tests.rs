//! The Write header table (WA §3.2, SS §6.2) with hand-built inputs.

use super::*;
use crate::header::fixtures::{self, Fixture};

/// (label, icon, key, enabled) of every control and the primary.
fn rows(h: &StageHeader) -> Vec<(&str, Option<Icon>, Option<&str>, bool)> {
    h.controls.iter().chain([&h.primary]).map(|c| (c.label.as_str(), c.icon, c.key.as_deref(), c.enabled)).collect()
}

#[test]
fn editing_header_has_every_control() {
    let mut fx = Fixture::new(fixtures::FACT).edited();
    fx.ui.edit_can_undo = true;
    let h = header(&fx.inputs());
    assert_eq!(
        rows(&h),
        [
            ("New", None, None, true),
            ("Open…", None, None, true),
            ("Save", None, Some("Ctrl+S"), true),
            ("Undo", Some(Icon::Undo), None, true),
            ("Redo", Some(Icon::Redo), None, false),
            ("Find", None, Some("Ctrl+F"), true),
            ("Assemble", None, Some("F3"), true),
        ]
    );
    assert_eq!(h.primary.kind, ButtonKind::Primary);
    assert!(h.controls.iter().all(|c| c.kind == ButtonKind::Normal));
    assert_eq!(h.hint, None);
    let commands: Vec<&HeaderAction> = h.controls.iter().chain([&h.primary]).map(|c| &c.action).collect();
    assert_eq!(
        commands,
        [
            &HeaderAction::Cmd(Command::Act(Action::NewFile)),
            &HeaderAction::Cmd(Command::Act(Action::OpenFile)),
            &HeaderAction::Cmd(Command::Act(Action::Save)),
            &HeaderAction::Cmd(Command::Editor(EditorCommand::Undo)),
            &HeaderAction::Cmd(Command::Editor(EditorCommand::Redo)),
            &HeaderAction::Cmd(Command::Editor(EditorCommand::Find)),
            &HeaderAction::Cmd(Command::Act(Action::Assemble)),
        ]
    );
    // Every control explains itself; a disabled one says why.
    for c in h.controls.iter().chain([&h.primary]) {
        assert!(c.tooltip.is_some(), "{}", c.label);
        assert_eq!(c.disabled_reason.is_some(), !c.enabled, "{}", c.label);
    }
    assert_eq!(h.controls[4].disabled_reason.as_deref(), Some("Nothing to redo."));
}

#[test]
fn a_blank_document_turns_off_save_undo_find_and_assemble() {
    let mut fx = Fixture::empty();
    fx.ui.edit_can_undo = true;
    fx.ui.edit_can_redo = true;
    let h = header(&fx.inputs());
    let enabled: Vec<(&str, bool)> =
        h.controls.iter().chain([&h.primary]).map(|c| (c.label.as_str(), c.enabled)).collect();
    assert_eq!(
        enabled,
        [
            ("New", true),
            ("Open…", true),
            ("Save", false),
            ("Undo", false),
            ("Redo", true),
            ("Find", false),
            ("Assemble", false),
        ]
    );
    assert_eq!(h.hint, Some(("nothing to assemble yet".to_string(), Tone::Muted)));
    assert_eq!(h.controls[2].disabled_reason.as_deref(), Some(EMPTY_REASON));
    assert!(!assemble_available(&fx.doc));
    // Whitespace only is blank too.
    assert!(!assemble_available(&Fixture::new("  \n\t\n").doc));
    assert!(assemble_available(&Fixture::new("nop").doc));
}

#[test]
fn a_running_program_locks_undo_and_redo() {
    let mut fx = Fixture::new(fixtures::FACT).edited();
    fx.ui.running = true;
    fx.ui.edit_can_undo = true;
    fx.ui.edit_can_redo = true;
    let h = header(&fx.inputs());
    for i in [3, 4] {
        assert!(!h.controls[i].enabled, "{}", h.controls[i].label);
        assert_eq!(h.controls[i].disabled_reason.as_deref(), Some(LOCKED_REASON));
    }
    // Save, Find and Assemble stay available.
    assert!(h.controls[2].enabled && h.controls[5].enabled && h.primary.enabled);
}

#[test]
fn file_counts_and_fix_texts() {
    let mut fx = Fixture::new(fixtures::FACT);
    assert_eq!(file_count(&fx.doc), 1);
    fx.doc.includes.push(crate::document::IncludedFile { path: "a.asm".into(), modified: None });
    assert_eq!(file_count(&fx.doc), 2);
    assert_eq!(fix_errors_text(1, Some("LINE 4")), "FIX 1 ERROR TO ASSEMBLE (F3)");
    assert_eq!(fix_errors_text(9, Some("LINE 4")), "FIX 9 ERRORS TO ASSEMBLE (F3)");
    assert_eq!(fix_errors_text(1_283, Some("LINE 4")), "FIX 1,283 ERRORS TO ASSEMBLE — START WITH LINE 4");
    assert_eq!(fix_errors_text(12, None), "FIX 12 ERRORS TO ASSEMBLE (F3)");
    // An error only in an include names the file.
    let mut fx = Fixture::new(fixtures::FACT).edited();
    fx.doc.live.revision = 1;
    fx.doc.live.files = ["fact.asm", "io.asm"]
        .iter()
        .map(|n| mips_core::program::SourceFile { name: (*n).into(), path: None })
        .collect();
    fx.doc.live.diagnostics = vec![mips_core::Diagnostic::error(mips_core::SourceLoc::new(1, 7), "x")];
    fx.problem_counts = (10, 0);
    assert_eq!(status(&fx.inputs()).right, "FIX 10 ERRORS TO ASSEMBLE — START WITH IO.ASM:7");
    // With live checking off the last assembly's diagnostics count.
    fx.settings.live_check = false;
    fx.doc.diagnostics = vec![mips_core::Diagnostic::error(mips_core::SourceLoc::new(0, 33), "y")];
    assert_eq!(status(&fx.inputs()).right, "FIX 10 ERRORS TO ASSEMBLE — START WITH LINE 33");
}
