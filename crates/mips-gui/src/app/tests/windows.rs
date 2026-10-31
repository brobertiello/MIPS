//! Window tests: every window renders, the unsaved-changes prompt, the close request and the
//! Included file window.

use super::*;
use crate::notify::{NoticeAction, NoticeBuilder, NoticeKind};
use crate::panels::testing::audit::{AuditOptions, audit};
use crate::settings::ThemeChoice;
use crate::workbench::Stage;

/// Run one frame like `Harness::frame_with` and keep its output (for the readability audit).
fn frame_output(h: &mut Harness, events: Vec<egui::Event>) -> egui::FullOutput {
    h.time += 1.0 / 60.0;
    let mut input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1440.0, 900.0))),
        time: Some(h.time),
        events,
        ..Default::default()
    };
    let (app, frame) = (&mut h.app, &mut h.frame);
    eframe::App::raw_input_hook(app, &h.ctx, &mut input);
    h.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, frame))
}

/// A click at `pos` (move, press and release in one frame).
fn click_at(pos: Pos2) -> Vec<egui::Event> {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![egui::Event::PointerMoved(pos), button(true), button(false)]
}

/// Open the app menu by clicking the header's logo; returns the menu's rect
/// (every foreground area shown: the menu is the only one).
fn open_app_menu(h: &mut Harness) -> Rect {
    let logo = h.app.shell.logo;
    assert!(logo.is_positive(), "the header drew its logo");
    h.frame_with(click_at(logo.center()), |_| {});
    h.frame();
    let menu = h.ctx.memory(|m| {
        let areas = m.areas();
        let layers = areas.visible_layer_ids();
        layers
            .into_iter()
            .filter(|l| l.order == egui::Order::Foreground)
            .filter_map(|l| m.area_rect(l.id))
            .fold(Rect::NOTHING, |a, b| a.union(b))
    });
    assert!(menu.is_positive(), "the app menu is open");
    menu
}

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
    // The export sheet stays open until Cancel or Save (EXPORT, wave 8).
    h.app.actions.push(Action::OpenExportSheet(None));
    h.frames(2);
    assert!(h.app.shell.windows.export_sheet.open);
    h.app.shell.windows.export_sheet.close();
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
    // Deliberately extended in SHELL: the Reference window, the toast layer and the app menu.
    h.app.shell.windows.reference_window.open(None);
    let error = NoticeBuilder::new(NoticeKind::Error, "Assembly failed: 1 error")
        .detail("(see Messages)")
        .toast()
        .action(NoticeAction::OpenMessages);
    h.app.shell.notifier.push(h.time, error);
    h.frames(2);
    assert!(h.app.shell.windows.reference_window.open);
    assert!(h.status_note().is_some_and(|n| n.text.starts_with("Assembly failed")));
    let windows = &mut h.app.shell.windows;
    windows.settings_ui.open = false;
    (windows.show_about, windows.show_shortcuts, windows.show_welcome) = (false, false, false);
    windows.reference_window.open = false;
    // The tool windows open at the top left, over the header's logo (the range dialog covers it).
    (windows.statistics.open, windows.breakpoints.open, windows.range_dialog.open) = (false, false, false);
    h.frame();
    let menu = open_app_menu(&mut h);
    assert!(menu.is_positive() && menu.top() >= h.app.shell.logo.top(), "under the logo: {menu:?}");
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
    // Deliberately extended in INTEGRATION (WN §16): the export sheet for
    // each kind, Breakpoints with a disabled row, and a toast of each kind.
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    for kind in ExportKind::ALL {
        h.app.shell.windows.export_sheet.open(Some(kind));
        h.frames(2);
        assert!(h.app.shell.windows.export_sheet.open, "{kind:?}");
        h.app.shell.windows.export_sheet.close();
    }
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 3)));
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 5)));
    let addr = *h.app.machine.breakpoints.iter().next().unwrap();
    h.act(Action::SetBreakpointEnabled(addr, false));
    h.act(Action::ShowBreakpoints);
    h.frames(2);
    assert!(h.app.shell.windows.breakpoints.open);
    assert_eq!(h.app.shell.breakpoints.disabled_count(), 1, "a disabled row");
    h.app.shell.windows.breakpoints.open = false;
    let undo = NoticeAction::Undo(crate::notify::UndoToken::Breakpoints(Box::default()));
    let all = [
        NoticeBuilder::new(NoticeKind::Info, "Paused at breakpoint").detail("untitled.asm line 5 · hit 3 times"),
        NoticeBuilder::new(NoticeKind::Success, "Exported fact_text.hex").detail("342 bytes"),
        NoticeBuilder::new(NoticeKind::Warning, "Nothing to export yet:")
            .detail("assemble (F3) and run the program first."),
        NoticeBuilder::new(NoticeKind::Error, "Assembly failed: 3 errors")
            .detail("(see Messages)")
            .action(NoticeAction::OpenMessages),
        NoticeBuilder::new(NoticeKind::Info, "Removed 4 breakpoints").action(undo),
        crate::dialogs::restored_draft_notice("fact.asm", Some("10:41".into())),
        crate::dialogs::reopen_failed_notice(r"D:\USB\old_labs\lab2.asm", None),
    ];
    for notice in all {
        h.app.shell.notifier.push(h.time, notice.toast());
        h.frames(2);
    }
    assert_eq!(h.app.shell.notifier.toasts().len(), crate::notify::MAX_CARDS);
}

/// R43, R72: every modal window draws above the toast layer, so the cards
/// never cover a modal (and wait under it, `toasts_covered`).
#[test]
fn every_modal_draws_above_the_toasts() {
    type Open = fn(&mut Harness);
    const DIALOG: &str = "main:   li $v0, 50\n        la $a0, q\n        syscall\n        .data\nq: .asciiz \"?\"\n";
    let modals: [(&str, Open); 8] = [
        ("welcome", |h| h.app.shell.windows.show_welcome = true),
        ("unsaved prompt", |h| h.app.shell.windows.pending = Some(PendingOp::New)),
        ("settings", |h| h.app.shell.windows.settings_ui.open(None, None)),
        ("shortcuts", |h| h.app.shell.windows.show_shortcuts = true),
        ("about", |h| h.app.shell.windows.show_about = true),
        ("export sheet", |h| h.app.shell.windows.export_sheet.open(None)),
        ("reference window", |h| h.app.shell.windows.reference_window.open(None)),
        ("syscall dialog", |h| {
            *h = Harness::with_source(DIALOG);
            h.app.settings.run_speed = 0;
            h.act(Action::Run);
        }),
    ];
    for (name, open) in modals {
        let mut h = Harness::with_source(PROGRAM);
        open(&mut h);
        let error = NoticeBuilder::new(NoticeKind::Error, "Assembly failed: 1 error").detail("(see Messages)");
        h.app.shell.notifier.push(h.time, error.toast());
        h.frames(3);
        assert!(h.app.toasts_covered(), "{name}");
        let cards = h.ctx.memory(|m| m.area_rect(crate::toasts::layer_id())).expect("the cards are drawn");
        let top = h.ctx.layer_id_at(cards.center()).expect("a layer over the cards");
        assert_ne!(top.id, crate::toasts::layer_id(), "{name}: the modal covers the cards");
        assert!(top.order > crate::toasts::LAYER_ORDER, "{name}: {top:?}");
    }
    // Without a modal the cards are on top of the workspace and the tool windows.
    let mut h = Harness::with_source(PROGRAM);
    h.app.shell.windows.statistics.open = true;
    h.app.shell.notifier.push(h.time, NoticeBuilder::new(NoticeKind::Info, "Reset").toast());
    h.frames(3);
    assert!(!h.app.toasts_covered());
    let cards = h.ctx.memory(|m| m.area_rect(crate::toasts::layer_id())).expect("the cards are drawn");
    assert_eq!(h.ctx.layer_id_at(cards.center()).map(|l| l.id), Some(crate::toasts::layer_id()));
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

/// GotoSource in an `.include`d file: in Write the editor's include tab at
/// that line (WA §7.1, R57), in Assemble and Run the Included file window in
/// place (SS §5.7); the program stays loaded. Deliberately updated in
/// INTEGRATION: Write used to open the window too.
#[test]
fn goto_source_in_an_included_file_opens_its_window() {
    let (dir, mut h) = include_project("goto");
    for stage in [Stage::Assemble, Stage::Run] {
        h.app.shell.windows.include_viewer.open = false;
        h.act(Action::SwitchStage(stage));
        h.act(Action::GotoSource(SourceLoc::new(1, 3)));
        assert!(h.app.shell.windows.include_viewer.open, "{stage:?}");
        assert_eq!(h.app.shell.windows.include_viewer.file, 1);
        assert_eq!(h.app.workbench.stage, stage, "the stage stays");
        assert!(h.app.machine.program.is_some());
    }
    h.app.shell.windows.include_viewer.open = false;
    h.act(Action::SwitchStage(Stage::Write));
    h.app.handle_action(&h.ctx.clone(), &eframe::Frame::_new_kittest(), Action::GotoSource(SourceLoc::new(1, 3)));
    assert_eq!(h.app.nav.editor_line, Some(SourceLoc::new(1, 3)), "for the editor's include tab");
    assert!(!h.app.shell.windows.include_viewer.open, "no window in Write");
    h.frames(2);
    assert_eq!(h.app.nav.editor_line, None, "the editor opened its include tab");
    assert_eq!(h.app.workbench.stage, Stage::Write);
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
    assert_eq!(h.app.doc.text, "");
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

/// The app menu (menus.rs, transitional until MENU) is readable in Light,
/// Dark and Phosphor (PLAN §0 rule 12). Only the menu's own region is
/// audited: the stage surfaces belong to their packages.
#[test]
fn app_menu_is_readable_in_every_theme() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = Harness::with_source(PROGRAM);
        h.app.shell.commands.push(Command::SetTheme(theme));
        h.frames(3);
        let menu = open_app_menu(&mut h);
        h.frames(12);
        let out = frame_output(&mut h, Vec::new());
        let problems: Vec<String> = audit(&h.ctx, &out, &AuditOptions::default())
            .into_iter()
            .filter(|p| menu.contains_rect(p.rect))
            .map(|p| format!("{:?} {:?} on {:?}: {:?}", p.rule, p.text, p.fill, p.contrast))
            .collect();
        assert!(problems.is_empty(), "{theme:?}:\n{}", problems.join("\n"));
    }
}

/// SHELL's frame (PLAN §0 rule 14): the header, status bar, history bar,
/// canvas grid and gutters around each stage's dock, at the board sizes,
/// in Light, Dark and Phosphor; the app menu under Phosphor's scanlines.
/// Boards: 1-wb/WbWrite, WbAssemble, WbRun; 2-system/SysRunDark,
/// SysRunPhosphor, SysNarrow1280, SysNarrow1024; 5-windows/WbWindow.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_shell_frame() {
    use crate::shots::{Shot, out_dir};
    let dir = out_dir("shell");
    let step = |shot: &mut Shot, n: usize| {
        for _ in 0..n {
            shot.key(egui::Key::F7, egui::Modifiers::NONE);
        }
    };
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm");
        shot.save(dir.join(format!("write_{name}.png")));
        shot.key(egui::Key::F3, egui::Modifiers::NONE);
        shot.app(|app| assert_eq!(app.workbench.stage, Stage::Assemble));
        shot.save(dir.join(format!("assemble_{name}.png")));
        step(&mut shot, 52);
        shot.app(|app| {
            assert_eq!(app.workbench.stage, Stage::Run, "F7 in Assemble shows Run");
            assert_eq!(app.machine.stats.instructions, 52);
        });
        shot.save(dir.join(format!("run_{name}.png")));
    }
    for (w, h, name) in [(1280.0, 800.0, "narrow1280"), (1024.0, 768.0, "narrow1024")] {
        let mut shot = Shot::new(w, h);
        shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light));
        shot.example("factorial.asm").key(egui::Key::F3, egui::Modifiers::NONE);
        step(&mut shot, 52);
        shot.save(dir.join(format!("run_{name}.png")));
    }
    // The app menu under the logo, with Phosphor's scanlines over it.
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Phosphor)).example("factorial.asm");
    let mut logo = Pos2::ZERO;
    shot.app(|app| logo = app.shell.logo.center());
    shot.click(logo).frames(2);
    shot.save(dir.join("app_menu_phosphor.png"));
    shot.hover(logo + Vec2::new(10.0, 90.0)).frames(2);
    shot.save(dir.join("app_menu_view_phosphor.png"));
}
