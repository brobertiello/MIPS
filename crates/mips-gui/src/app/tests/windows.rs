//! Window tests: every window renders, the unsaved-changes prompt, the close request and the
//! Included file window.

use super::*;
use crate::files;

/// The transitional contract surfaces draw without panicking: the Reference
/// window, the export sheet, every new tab (placeholders) and the stages.
#[test]
fn contract_windows_tabs_and_stages_render() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.shell.commands.push(Command::OpenWindow(crate::commands::ShellWindow::Reference(None)));
    h.app.actions.push(Action::OpenSettingsAt(crate::settings::SettingsFocus::Theme));
    h.frames(3);
    assert!(h.app.shell.windows.reference_window.open);
    assert!(h.app.shell.windows.settings_ui.open);
    assert_eq!(h.app.shell.windows.settings_ui.page, Some(crate::settings::SettingsPage::Display));
    // A sheet without a format closes again (the stub has nothing to export).
    h.app.actions.push(Action::OpenExportSheet(None));
    h.frames(2);
    assert!(!h.app.shell.windows.export_sheet.open);
    for &tab in &Tab::ALL[12..] {
        h.app.actions.push(Action::SwitchStage(tab.stage()));
        h.app.actions.push(Action::Focus(tab));
        h.frames(2);
        assert!(h.app.workbench.is_active(tab), "{tab:?}");
    }
    for stage in crate::workbench::Stage::ALL {
        h.act(Action::SwitchStage(stage));
        assert_eq!(h.app.workbench.stage, stage);
        h.frame();
        assert_eq!(h.app.shell.frame_ui.stage, stage, "the next frame's UiState");
    }
}

#[test]
fn every_window_renders() {
    let mut h = Harness::new();
    h.app.shell.windows.settings_ui.open = true;
    h.app.shell.windows.show_about = true;
    h.app.shell.windows.show_shortcuts = true;
    h.app.shell.windows.show_welcome = true;
    h.app.actions.push(Action::ShowStatistics);
    h.app.actions.push(Action::ShowBreakpoints);
    h.app.shell.windows.range_dialog.open_with(None, None);
    h.frames(3);
    assert!(
        h.app.shell.windows.settings_ui.open && h.app.shell.windows.show_about && h.app.shell.windows.show_shortcuts
    );
    assert!(
        h.app.shell.windows.statistics.open
            && h.app.shell.windows.breakpoints.open
            && h.app.shell.windows.range_dialog.open
    );
    // The syscall dialog renders every kind of request.
    for req in [
        mips_core::IoRequest::Confirm { message: "Continue?".into() },
        mips_core::IoRequest::InputInt { message: "n =".into() },
        mips_core::IoRequest::InputString { message: "name".into(), max_len: 8 },
        mips_core::IoRequest::Message { message: "hi".into(), kind: mips_core::MessageKind::Warning },
        mips_core::IoRequest::MessageValue { message: "x = ".into(), value: "42".into() },
    ] {
        let mut dialog = SyscallDialog::default();
        let ctx = h.ctx.clone();
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {
            assert_eq!(dialog.show_request(&ctx, &req), None);
        });
        out.textures_delta.clear();
    }
}

/// A main file that calls a helper in an `.include`d file.
fn include_project(tag: &str) -> (PathBuf, Harness) {
    let dir = std::env::temp_dir().join(format!("mips-gui-include-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.asm"), "# helpers\nhelper: li $v0, 1\n        jr $ra\n").unwrap();
    let main = dir.join("main.asm");
    let src = "        .text\nmain:   jal helper\n        move $s0, $v0\n        li $v0, 10\n        syscall\n        \
               .include \"lib.asm\"\n";
    std::fs::write(&main, src).unwrap();
    let mut h = Harness::new();
    h.app.shell.windows.show_welcome = false;
    h.app.doc = Document::new(src.into(), Some(main));
    h.act(Action::Assemble);
    assert!(h.app.machine.program.is_some());
    (dir, h)
}

/// Included files can be looked at (and stepped through) without
/// unloading the program, and editing one on disk makes it stale.
#[test]
fn included_files_are_shown_and_their_changes_noticed() {
    let (dir, mut h) = include_project("viewer");
    let lib = dir.join("lib.asm");
    h.act(Action::Step); // jal helper: into lib.asm
    assert_eq!(h.app.machine.source_loc_at_pc(), Some(SourceLoc::new(1, 2)));
    assert!(h.app.shell.windows.include_viewer.open, "stepping into an included file shows it");
    assert_eq!(h.app.shell.windows.include_viewer.file, 1);
    h.frame();
    // A breakpoint set from the viewer's gutter goes on that file's line.
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(1, 3)));
    let jr = h.app.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(1, 3)).unwrap();
    assert!(h.app.machine.breakpoints.contains(&jr));
    assert_eq!(h.app.machine.stats.instructions, 1, "the paused run goes on");
    // Edit lib.asm in "another editor": the program is now out of date.
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(10);
    std::fs::write(&lib, "# helpers\nhelper: li $v0, 7\n        jr $ra\n").unwrap();
    std::fs::File::options().write(true).open(&lib).unwrap().set_modified(later).unwrap();
    h.app.shell.includes_checked_at = -10.0;
    h.frame();
    assert!(h.app.doc.needs_assemble(), "noticed without any action");
    assert!(h.app.log.entries.iter().any(|e| e.kind == LogKind::Warning && e.text.contains("lib.asm (an .include'd")));
    // Run reassembles (auto-assemble) and runs the new helper; the breakpoint stays on its line.
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    h.frames(3);
    assert!(!h.app.doc.needs_assemble());
    assert!(!h.app.run.running);
    assert_eq!(h.app.machine.source_loc_at_pc(), Some(SourceLoc::new(1, 3)), "stopped at the kept breakpoint");
    assert_eq!(h.app.machine.cpu.reg(2), 7, "the edited helper ran");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unsaved_changes_prompt_before_new_file() {
    let mut h = Harness::new();
    h.app.doc.text.push_str("\n# edited\n");
    h.app.doc.mark_edited();
    h.app.actions.push(Action::NewFile);
    h.frame();
    assert_eq!(h.app.shell.windows.pending, Some(PendingOp::New));
    assert!(h.app.doc.text.contains("# edited"), "nothing replaced before the user answers");
    h.frame();
    let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
    h.app.resolve_prompt(&ctx, &frame, PromptChoice::Cancel);
    assert!(h.app.doc.text.contains("# edited"));
    h.app.shell.windows.pending = Some(PendingOp::New);
    h.app.resolve_prompt(&ctx, &frame, PromptChoice::Discard);
    assert_eq!(h.app.doc.text, files::NEW_FILE_TEMPLATE);
    assert!(!h.app.doc.dirty);
    assert_eq!(h.app.shell.windows.pending, None);
}

#[test]
fn close_request_with_unsaved_changes_is_intercepted() {
    let mut h = Harness::new();
    h.app.doc.mark_edited();
    let request_close = |input: &mut egui::RawInput| {
        let info = egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() };
        input.viewports.insert(egui::ViewportId::ROOT, info);
    };
    let out = h.frame_with(Vec::new(), request_close);
    assert!(out.commands.contains(&egui::ViewportCommand::CancelClose));
    assert_eq!(h.app.shell.windows.pending, Some(PendingOp::Exit));
    // "Don't save" lets the window close and drops the draft.
    let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
    h.app.resolve_prompt(&ctx, &frame, PromptChoice::Discard);
    assert!(h.app.shell.allow_close && h.app.shell.discard_draft);
    let out = h.frame_with(Vec::new(), request_close);
    assert!(!out.commands.contains(&egui::ViewportCommand::CancelClose));
}

#[test]
fn exit_without_changes_closes_immediately() {
    let mut h = Harness::new();
    h.app.shell.commands.push(Command::Exit);
    let first = h.frame();
    assert!(h.app.shell.allow_close);
    let second = h.frame();
    let sent = |out: &FrameOut| out.commands.contains(&egui::ViewportCommand::Close);
    assert!(sent(&first) || sent(&second));
}

/// The transitional surfaces CONTRACTS adds, rendered for a look: the
/// Reference window over today's layout with the Code placeholder in front,
/// and the View menu's Stage rows.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_contracts_transitional() {
    use crate::shots::{Shot, out_dir};
    let mut shot = Shot::new(1440.0, 900.0);
    shot.example("factorial.asm").key(egui::Key::F3, egui::Modifiers::NONE);
    shot.app(|app| {
        app.actions.push(Action::Focus(Tab::Code));
        app.actions.push(Action::OpenReferenceWindow(None));
    });
    shot.frames(3).save(out_dir("contracts").join("reference_window_and_placeholder.png"));
    shot.app(|app| app.shell.windows.reference_window.open = false);
    shot.click(egui::pos2(132.0, 11.0)).frames(2).hover(egui::pos2(160.0, 36.0)).frames(2);
    shot.save(out_dir("contracts").join("view_menu_stage_rows.png"));
}
