//! Shell tests: stage routing and auto-switching (SS §5.7), commands, shortcuts (SS §10), the
//! modal rule (D61), the frame chrome and the window title.

use super::*;
use crate::notify::{NoticeAction, NoticeBuilder, NoticeKind, Surface, UndoToken};
use crate::workbench::Stage;

/// Bring Labels & Variables to the front of Assemble's side dock (the Report
/// is its first tab), then go back to Write.
fn report_behind(h: &mut Harness) {
    h.app.workbench.focus(Tab::Symbols);
    h.app.workbench.switch(Stage::Write);
}

/// The actions of the notices shown now, read by pressing every one of them
/// (which closes them; the actions are taken here, so none runs). Notice ids
/// only grow, so a probe notice bounds them.
fn press_every_notice(h: &mut Harness) -> Vec<NoticeAction> {
    let notifier = &mut h.app.shell.notifier;
    let probe = notifier.push(h.time, NoticeBuilder::new(NoticeKind::Info, "probe"));
    for id in 0..probe {
        notifier.trigger(id);
    }
    notifier.dismiss(probe);
    notifier.take_triggered()
}

fn offers_show_run(actions: &[NoticeAction]) -> bool {
    actions.iter().any(|a| matches!(a, NoticeAction::ShowStage(Stage::Run)))
}

#[test]
fn title_format() {
    assert_eq!(window_title("hello.asm •"), "hello.asm • - MIPS Assembly Simulator");
}

#[test]
fn panels_construct() {
    let _ = Panels::new();
}

/// The app starts in Write with the Welcome window open (D11).
#[test]
fn starts_with_an_example_and_sets_the_title() {
    let mut h = Harness::with_welcome();
    assert!(!h.app.doc.text.is_empty());
    assert!(!h.app.doc.dirty);
    assert!(h.app.shell.windows.show_welcome, "welcome window on first run");
    assert!(!Harness::new().app.shell.windows.show_welcome, "the test harness closes it");
    let out = h.frame();
    let title = out.commands.iter().find_map(|c| match c {
        egui::ViewportCommand::Title(t) => Some(t.clone()),
        _ => None,
    });
    assert_eq!(title, Some(window_title(&h.app.display_title())));
    assert!(h.app.shell.style_key.is_some());
    h.frames(2);
    assert_eq!(h.app.machine.status, Status::Idle, "nothing runs until the user asks");
    assert_eq!(h.app.workbench.stage, Stage::Write, "always Write at startup");
}

/// F3 shows the Assemble stage; a failure shows its Report there (deliberately
/// updated in SHELL: a failure used to bring Messages to the front).
#[test]
fn f3_assembles_and_reports() {
    let mut h = Harness::new();
    h.frame_with(vec![key(egui::Key::F3, egui::Modifiers::NONE)], |_| {});
    h.frame();
    assert!(!h.app.log.entries.is_empty());
    assert!(h.app.doc.assembled_revision.is_some(), "the example assembles");
    assert_eq!(h.app.workbench.stage, Stage::Assemble, "the Listing is shown after assembling");
    // A failure: the Assemble stage with the Report in front; the errors are still logged.
    let mut h = Harness::with_source("main:   addi $t0, $t0\n");
    report_behind(&mut h);
    h.frame_with(vec![key(egui::Key::F3, egui::Modifiers::NONE)], |_| {});
    h.frame();
    assert!(h.app.doc.assembled_revision.is_none() && !h.app.doc.diagnostics.is_empty());
    assert!(h.app.log.entries.iter().any(|e| e.kind == LogKind::Error && e.loc.is_some()));
    assert_eq!(h.app.workbench.stage, Stage::Assemble);
    assert!(h.app.workbench.is_active(Tab::Report) && h.app.workbench.is_active(Tab::TextSegment));
}

/// Deliberately extended in SHELL: Phosphor is a theme choice of its own.
#[test]
fn settings_commands() {
    let mut h = Harness::new();
    let size = h.app.settings.font_size;
    h.app.shell.commands.push(Command::FontSize(FontChange::Larger));
    h.app.shell.commands.push(Command::SetTheme(crate::settings::ThemeChoice::Light));
    h.app.shell.commands.push(Command::SetSpeed(10));
    let delay_slots = h.app.settings.machine.delay_slots;
    h.app.shell.commands.push(Command::Toggle(SettingToggle::DelaySlots));
    h.frames(2);
    assert_eq!(h.app.settings.font_size, size + 1.0);
    assert_eq!(h.app.settings.run_speed, 10);
    assert_eq!(h.app.settings.machine.delay_slots, !delay_slots);
    assert!(!h.ctx.global_style().visuals.dark_mode, "light theme applied");
    let body = h.ctx.global_style().text_styles[&egui::TextStyle::Body].size;
    assert_eq!(body, size + 1.0);
    h.app.shell.commands.push(Command::SetTheme(crate::settings::ThemeChoice::Phosphor));
    h.frames(2);
    assert_eq!(h.app.settings.theme_choice(), crate::settings::ThemeChoice::Phosphor);
    assert!(crate::theme::palette_ctx(&h.ctx).is_phosphor(), "Phosphor applied");
}

/// Edit commands act on the editor from every stage, switching to Write
/// first (deliberately updated in SHELL, D58: they used to stay in the stage).
#[test]
fn edit_menu_commands_are_editor_requests() {
    let mut h = Harness::with_source("nop\nnop\n");
    h.act(Action::SwitchStage(Stage::Run));
    h.app.shell.commands.push(Command::Editor(EditorCommand::ToggleComment));
    h.frame();
    assert_eq!(h.app.workbench.stage, Stage::Write, "switched to Write first");
    assert!(h.app.workbench.is_active(Tab::Editor));
    h.frame();
    assert_eq!(h.app.doc.text, "# nop\nnop\n", "carried out by the editor, without key injection");
    assert!(h.app.doc.dirty);
    h.app.shell.commands.push(Command::Editor(EditorCommand::Undo));
    h.frames(2);
    assert_eq!(h.app.doc.text, "nop\nnop\n");
    h.app.shell.commands.push(Command::Editor(EditorCommand::Redo));
    h.frames(2);
    assert_eq!(h.app.doc.text, "# nop\nnop\n");
    // Find / Go to line open the editor's bars, whose field takes the keyboard focus.
    for (cmd, from) in [
        (EditorCommand::Find, Stage::Assemble),
        (EditorCommand::Replace, Stage::Run),
        (EditorCommand::GotoLine, Stage::Assemble),
    ] {
        h.ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        h.app.workbench.switch(from);
        h.frame();
        h.app.shell.commands.push(Command::Editor(cmd));
        h.frames(3);
        assert_eq!(h.app.workbench.stage, Stage::Write, "{cmd:?} from {from:?}");
        assert!(h.app.workbench.is_active(Tab::Editor), "{cmd:?}");
        assert!(h.ctx.memory(|m| m.focused()).is_some(), "{cmd:?} focuses its bar");
    }
}

#[test]
fn editor_shortcuts_are_left_for_the_editor() {
    let mut h = Harness::with_source(PROGRAM);
    h.put_cursor_on_line(3);
    let editor_text = h.ctx.memory(|m| m.focused());
    assert!(editor_text.is_some(), "the editor has the keyboard focus");
    // Ctrl+F is not swallowed by the shell: the editor opens its find bar.
    h.frame_with(vec![key(egui::Key::F, egui::Modifiers::COMMAND)], |_| {});
    h.frames(2);
    let focused = h.ctx.memory(|m| m.focused());
    assert!(focused.is_some() && focused != editor_text, "the find field took the focus");
    // Ctrl+/ toggles the comment on the cursor line.
    h.put_cursor_on_line(3);
    h.frame_with(vec![key(egui::Key::Slash, egui::Modifiers::COMMAND)], |_| {});
    assert_eq!(h.app.doc.text.lines().nth(2).map(str::trim_start), Some("# addi $t0, $t0, 1"));
}

/// Ctrl+F, Ctrl+H, Ctrl+G and Ctrl+/ work from Assemble and Run too: the
/// shell switches to Write and hands them to the editor (D62).
#[test]
fn editor_shortcuts_work_from_every_stage() {
    let ctrl = egui::Modifiers::COMMAND;
    for stage in [Stage::Assemble, Stage::Run] {
        let mut h = Harness::with_source(PROGRAM);
        h.put_cursor_on_line(3);
        h.act(Action::SwitchStage(stage));
        assert_eq!(h.app.workbench.stage, stage);
        h.frame_with(vec![key(egui::Key::Slash, ctrl)], |_| {});
        h.frames(2);
        assert_eq!(h.app.workbench.stage, Stage::Write, "Ctrl+/ from {stage:?}");
        assert_eq!(h.app.doc.text.lines().nth(2).map(str::trim_start), Some("# addi $t0, $t0, 1"), "{stage:?}");
        for k in [egui::Key::F, egui::Key::H, egui::Key::G] {
            h.ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
            h.act(Action::SwitchStage(stage));
            h.frame_with(vec![key(k, ctrl)], |_| {});
            h.frames(3);
            assert_eq!(h.app.workbench.stage, Stage::Write, "Ctrl+{k:?} from {stage:?}");
            let focused = h.ctx.memory(|m| m.focused());
            assert!(focused.is_some() && focused != Some(editor::text_id()), "Ctrl+{k:?} opens its bar");
        }
        // F1 outside Write: the Reference window, in place (D10).
        h.act(Action::SwitchStage(stage));
        h.frame_with(vec![key(egui::Key::F1, egui::Modifiers::NONE)], |_| {});
        assert!(h.app.shell.windows.reference_window.open, "F1 in {stage:?}");
        assert_eq!(h.app.workbench.stage, stage);
    }
}

/// Ctrl+1 / Ctrl+2 / Ctrl+3 show the stages; other modifiers do not (D8).
#[test]
fn ctrl_digits_switch_stages() {
    let mut h = Harness::with_source(PROGRAM);
    let ctrl = egui::Modifiers::COMMAND;
    for (k, stage) in [
        (egui::Key::Num3, Stage::Run),
        (egui::Key::Num1, Stage::Write),
        (egui::Key::Num2, Stage::Assemble),
        (egui::Key::Num1, Stage::Write),
    ] {
        h.frame_with(vec![key(k, ctrl)], |_| {});
        assert_eq!(h.app.workbench.stage, stage, "{k:?}");
        h.frame();
        assert_eq!(h.app.shell.frame_ui.stage, stage, "the next frame's UiState");
    }
    for mods in [egui::Modifiers { shift: true, ..ctrl }, egui::Modifiers { alt: true, ..ctrl }, egui::Modifiers::NONE]
    {
        h.frame_with(vec![key(egui::Key::Num3, mods)], |_| {});
        assert_eq!(h.app.workbench.stage, Stage::Write, "{mods:?}+3 is not a stage key");
    }
    assert_eq!(crate::shortcuts::SHELL.len(), 16);
}

/// The modal windows (D61) block every shell shortcut; the Reference window
/// and the tool windows keep F-keys and Ctrl+1/2/3 live.
#[test]
fn modal_windows_block_shortcuts_but_reference_does_not() {
    type Open = fn(&mut Harness);
    let f3 = || vec![key(egui::Key::F3, egui::Modifiers::NONE), key(egui::Key::Num3, egui::Modifiers::COMMAND)];
    let modals: [(&str, Open); 7] = [
        ("unsaved prompt", |h| h.app.shell.windows.pending = Some(PendingOp::New)),
        ("settings", |h| h.app.shell.windows.settings_ui.open(None, None)),
        ("welcome", |h| h.app.shell.windows.show_welcome = true),
        ("shortcuts", |h| h.app.shell.windows.show_shortcuts = true),
        ("about", |h| h.app.shell.windows.show_about = true),
        // The transitional sheet closes when drawn; the shortcuts are read before that.
        ("export sheet", |h| h.app.shell.windows.export_sheet.open(None)),
        ("welcome at startup", |h| *h = Harness::with_welcome()),
    ];
    for (name, open) in modals {
        let mut h = Harness::with_source(PROGRAM);
        open(&mut h);
        assert!(h.app.modal_open(), "{name}");
        h.frame_with(f3(), |_| {});
        assert!(h.app.machine.program.is_none(), "{name}: F3 blocked");
        assert_ne!(h.app.workbench.stage, Stage::Run, "{name}: Ctrl+3 blocked");
    }
    let tools: [(&str, Open); 5] = [
        ("reference window", |h| h.app.shell.windows.reference_window.open(None)),
        ("breakpoints", |h| h.app.shell.windows.breakpoints.open = true),
        ("statistics", |h| h.app.shell.windows.statistics.open = true),
        ("included file", |h| h.app.shell.windows.include_viewer.open_at(SourceLoc::new(1, 1))),
        ("memory range", |h| {
            h.app.shell.windows.range_dialog.open_with(None, None);
        }),
    ];
    for (name, open) in tools {
        let mut h = Harness::with_source(PROGRAM);
        open(&mut h);
        assert!(!h.app.modal_open(), "{name}");
        h.frame_with(f3(), |_| {});
        assert!(h.app.machine.program.is_some(), "{name}: F3 assembled");
        assert_eq!(h.app.workbench.stage, Stage::Run, "{name}: Ctrl+3 switched");
    }
    // A dialog syscall waiting for its answer is modal too.
    let mut h = Harness::with_source(
        "main:   li $v0, 50\n        la $a0, q\n        syscall\n        .data\nq: .asciiz \"?\"\n",
    );
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    h.frames(2);
    assert!(h.app.machine.pending_request().is_some_and(|r| !r.is_console()), "the dialog waits");
    assert!(h.app.modal_open());
}

/// The SS §5.7 navigation rows in all three stages (deliberately updated in
/// SHELL: the actions are now stage-aware).
#[test]
fn navigation_actions_focus_the_right_tab_and_fill_nav() {
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
    let act = |h: &mut Harness, from: Stage, action: Action| {
        h.app.workbench.switch(from);
        h.app.handle_action(&ctx, &frame, action);
    };
    for from in Stage::ALL {
        // Focus: an alias in place, else the tab's home stage.
        act(&mut h, from, Action::Focus(Tab::Inspector));
        let (stage, shown) = if from == Stage::Assemble { (from, Tab::Encoding) } else { (Stage::Run, Tab::Inspector) };
        assert_eq!(h.app.workbench.stage, stage, "Focus(Inspector) from {from:?}");
        assert!(h.app.workbench.is_active(shown));
        // GotoSource in the main file: the editor line in Write.
        act(&mut h, from, Action::GotoSource(SourceLoc::new(0, 3)));
        assert_eq!(h.app.workbench.stage, Stage::Write, "GotoSource from {from:?}");
        assert!(h.app.workbench.is_active(Tab::Editor));
        assert_eq!(h.app.nav.editor_line.take(), Some(SourceLoc::new(0, 3)));
        // ShowInText: Write → Assemble's Listing; Assemble stays; Run stays on the Code view.
        act(&mut h, from, Action::ShowInText(0x0040_0004));
        let (stage, shown) =
            if from == Stage::Run { (Stage::Run, Tab::Code) } else { (Stage::Assemble, Tab::TextSegment) };
        assert_eq!(h.app.workbench.stage, stage, "ShowInText from {from:?}");
        assert!(h.app.workbench.is_active(shown));
        assert_eq!(h.app.nav.text_addr.take(), Some(0x0040_0004));
        // ShowInMemory: Run's Memory tab.
        act(&mut h, from, Action::ShowInMemory(0x1001_0000));
        assert_eq!(h.app.workbench.stage, Stage::Run);
        assert!(h.app.workbench.is_active(Tab::Memory));
        assert_eq!(h.app.nav.memory_addr.take(), Some(0x1001_0000));
        // ShowReference (D10): the Write dock's card in Write, the Reference window elsewhere.
        h.app.shell.windows.reference_window.open = false;
        let target = RefTarget::Topic("getting-started".into());
        act(&mut h, from, Action::ShowReference(target.clone()));
        assert_eq!(h.app.workbench.stage, from, "ShowReference stays in {from:?}");
        if from == Stage::Write {
            assert!(h.app.workbench.is_active(Tab::Reference));
            assert_eq!(h.app.nav.reference.take(), Some(target));
            assert!(!h.app.shell.windows.reference_window.open);
        } else {
            assert!(h.app.shell.windows.reference_window.open, "{from:?}: the Reference window");
            assert_eq!(h.app.nav.reference, None);
        }
        // Show in Pipeline / Stack: the Run tab, with the address for it.
        act(&mut h, from, Action::ShowInPipeline(0x0040_0008));
        assert!(h.app.workbench.stage == Stage::Run && h.app.workbench.is_active(Tab::Pipeline));
        assert_eq!(h.app.nav.pipeline_select.take(), Some(0x0040_0008));
        act(&mut h, from, Action::ShowInStack(SP_INIT));
        assert!(h.app.workbench.stage == Stage::Run && h.app.workbench.is_active(Tab::Stack));
        assert_eq!(h.app.nav.stack_addr.take(), Some(SP_INIT));
    }
    // The shell never pins the Inspector: it keeps following the PC.
    for action in [Action::Step, Action::Step, Action::Reset, Action::StepBack] {
        h.act(action);
    }
    assert!(h.app.machine.program.is_some());
    assert_eq!(h.app.nav.inspect_addr, None);
}

/// The other SS §5.7 rows: stage switches (with D14 on entering Assemble),
/// Settings at an option, the console input, notes, Run again, pop-outs,
/// the export sheet, the Reference window, and the RUN-owned forwards.
#[test]
fn stage_routing_follows_the_table() {
    let mut h = Harness::with_source(PROGRAM);
    let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
    let act = |h: &mut Harness, action: Action| h.app.handle_action(&ctx, &frame, action);
    // Entering Assemble with a missing build assembles it, like F3 (D14) ...
    act(&mut h, Action::SwitchStage(Stage::Assemble));
    assert_eq!(h.app.workbench.stage, Stage::Assemble);
    assert!(h.app.machine.program.is_some(), "assembled on entry");
    let assembled = h.app.log.entries.len();
    // ... but not when the build is current, ...
    act(&mut h, Action::SwitchStage(Stage::Write));
    act(&mut h, Action::SwitchStage(Stage::Assemble));
    assert_eq!(h.app.log.entries.len(), assembled, "nothing assembled again");
    // ... again once the source changed (also through Focus), ...
    act(&mut h, Action::SwitchStage(Stage::Write));
    h.app.doc.text.push_str("        nop\n");
    h.app.doc.mark_edited();
    act(&mut h, Action::Focus(Tab::MemoryLayout));
    assert!(h.app.workbench.stage == Stage::Assemble && h.app.workbench.is_active(Tab::MemoryLayout));
    assert!(!h.app.doc.needs_assemble(), "the edit was assembled on entry");
    // ... and never with auto-assemble off (the stale state shows instead) ...
    act(&mut h, Action::SwitchStage(Stage::Write));
    h.app.doc.text.push_str("        nop\n");
    h.app.doc.mark_edited();
    h.app.settings.auto_assemble = false;
    act(&mut h, Action::SwitchStage(Stage::Assemble));
    assert!(h.app.doc.needs_assemble());
    h.app.settings.auto_assemble = true;
    act(&mut h, Action::Assemble);
    // ... or for a blank document (its empty state shows).
    let mut blank = Harness::with_source("  \n");
    blank.act(Action::SwitchStage(Stage::Assemble));
    assert_eq!(blank.app.workbench.stage, Stage::Assemble);
    assert!(blank.app.doc.last_build.is_none() && blank.app.machine.program.is_none(), "nothing assembled");

    // View ▸ Console / Machine dock / Registers dock change the Run stage and show it (SS §7.2).
    act(&mut h, Action::SwitchStage(Stage::Write));
    h.app.shell.commands.push(Command::ToggleGroup(crate::workbench::DockGroup::RunConsole));
    h.frame();
    assert_eq!(h.app.workbench.stage, Stage::Run, "hiding the console shows Run");
    assert!(!h.app.workbench.is_open(Tab::Console));
    act(&mut h, Action::SwitchStage(Stage::Assemble));
    h.app.shell.commands.push(Command::ToggleGroup(crate::workbench::DockGroup::RunConsole));
    h.frame();
    assert_eq!(h.app.workbench.stage, Stage::Run, "showing it again too");
    assert!(h.app.workbench.is_open(Tab::Console));

    for from in Stage::ALL {
        act(&mut h, Action::SwitchStage(from));
        assert_eq!(h.app.workbench.stage, from);
        // Settings at an option: the window on that option's page; the stage stays.
        h.app.shell.windows.settings_ui.open = false;
        act(&mut h, Action::OpenSettingsAt(crate::settings::SettingsFocus::DelaySlots));
        assert!(h.app.shell.windows.settings_ui.open);
        assert_eq!(h.app.shell.windows.settings_ui.page, Some(crate::settings::SettingsPage::Machine));
        assert_eq!(h.app.workbench.stage, from);
        // Notes go to the notifier.
        h.app.shell.notifier = Notifier::default();
        act(&mut h, Action::Note(NoteKind::Warning, "Look here".into()));
        assert!(h.status_note().is_some_and(|n| n.text.contains("Look here")));
        // The export sheet and the Reference window open over any stage.
        act(&mut h, Action::OpenReferenceWindow(None));
        assert!(h.app.shell.windows.reference_window.open);
        h.app.shell.windows.reference_window.open = false;
        act(&mut h, Action::OpenExportSheet(None));
        assert!(h.app.shell.windows.export_sheet.open);
        h.app.shell.windows.export_sheet.open = false;
        // The RUN- and BREAKPOINTS-owned actions are forwarded to their hooks.
        for action in [Action::JumpToLatest, Action::RewindTo(0), Action::SetBreakpointEnabled(0x0040_0000, true)] {
            act(&mut h, action);
        }
        act(&mut h, Action::SwitchStage(from));
        // The console input: Run's Console tab with the keyboard focus in its line.
        act(&mut h, Action::FocusConsoleInput);
        assert!(h.app.workbench.stage == Stage::Run && h.app.workbench.is_active(Tab::Console));
        assert_eq!(h.ctx.memory(|m| m.focused()), Some(console::ConsolePanel::input_id()));
        // Run again from any stage: Reset + Run, shown in Run.
        act(&mut h, Action::SwitchStage(from));
        act(&mut h, Action::RunAgain);
        assert_eq!(h.app.workbench.stage, Stage::Run, "Run again from {from:?}");
        assert!(h.app.run.running || h.app.machine.is_halted());
        act(&mut h, Action::Pause);
    }
    // Pop out: the tab floats in its stage's dock.
    act(&mut h, Action::SwitchStage(Stage::Write));
    act(&mut h, Action::PopOut(Tab::Machine));
    assert_eq!(h.app.workbench.stage, Stage::Run);
    assert!(!h.app.workbench.dock().find_tab(&Tab::Machine).unwrap().surface.is_main());
}

/// The assembly rows of the SS §5.7 auto-switch table, and run commands
/// given in Write or Assemble showing Run.
#[test]
fn auto_switch_rules() {
    // Explicit success: Assemble when "show the Listing" is on; the Report in front with warnings.
    let mut h = Harness::with_source(PROGRAM);
    report_behind(&mut h);
    h.act(Action::Assemble);
    assert_eq!(h.app.workbench.stage, Stage::Assemble);
    assert!(h.app.workbench.is_active(Tab::Symbols), "no warnings: the side dock is left alone");
    let mut h = Harness::with_source(&format!("        .ent main\n{PROGRAM}"));
    report_behind(&mut h);
    h.act(Action::Assemble);
    assert!(!h.app.doc.diagnostics.is_empty(), "a warning");
    assert_eq!(h.app.workbench.stage, Stage::Assemble);
    assert!(h.app.workbench.is_active(Tab::Report), "warnings: the Report in front");
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.show_text_after_assemble = false;
    h.act(Action::Assemble);
    assert_eq!(h.app.workbench.stage, Stage::Write, "the setting is off: stay");
    // Automatic failure (Step in Write): stay, with an Error notice pointing at Messages.
    let mut h = Harness::with_source("main:   addi $t0, $t0\n");
    h.act(Action::Step);
    assert_eq!(h.app.workbench.stage, Stage::Write);
    let note = h.status_note().expect("a notice");
    assert!(note.kind == NoteKind::Error && note.text.starts_with("Assembly failed: 1 error"), "{note:?}");
    let actions = press_every_notice(&mut h);
    assert!(actions.iter().any(|a| matches!(a, NoticeAction::OpenMessages)), "the notice opens Messages");
    // Run commands from Write and Assemble show Run once they did something.
    for (from, action) in [
        (Stage::Write, Action::Step),
        (Stage::Assemble, Action::Step),
        (Stage::Write, Action::Run),
        (Stage::Assemble, Action::Reset),
        (Stage::Write, Action::StepOver),
        (Stage::Assemble, Action::StepOut),
        (Stage::Write, Action::RunTo(0x0040_0008)),
    ] {
        let mut h = Harness::with_source(PROGRAM);
        h.act(Action::Assemble);
        h.act(Action::SwitchStage(from));
        h.act(action.clone());
        assert_eq!(h.app.workbench.stage, Stage::Run, "{action:?} from {from:?}");
    }
    // Back, once there is a step to undo.
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    h.act(Action::SwitchStage(Stage::Run));
    h.act(Action::Step);
    h.act(Action::SwitchStage(Stage::Write));
    h.act(Action::StepBack);
    assert_eq!(h.app.workbench.stage, Stage::Run, "Back from Write");
    assert_eq!(h.app.machine.stats.instructions, 0);
    // Run ▸ Run to cursor from Write (assembling first).
    let mut h = Harness::with_source(PROGRAM);
    h.put_cursor_on_line(5);
    h.app.shell.commands.push(Command::RunToCursor);
    h.frame();
    assert_eq!(h.app.workbench.stage, Stage::Run, "Run to cursor from Write");
    assert!(h.app.run.running && h.app.shell.runner.run_to.is_some());
    // ... also when they assembled first (F7 in Write stops at the entry point), but not when
    // nothing happened.
    let mut h = Harness::with_source(PROGRAM);
    h.frame_with(vec![key(egui::Key::F7, egui::Modifiers::NONE)], |_| {});
    assert_eq!(h.app.workbench.stage, Stage::Run, "F7 in Write");
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.auto_assemble = false;
    h.act(Action::Step);
    assert_eq!(h.app.workbench.stage, Stage::Write, "nothing to step: stay");
    // F9 and Pause are not run commands.
    let mut h = Harness::with_source(PROGRAM);
    h.put_cursor_on_line(3);
    h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
    assert!(!h.app.machine.breakpoints.is_empty());
    assert_eq!(h.app.workbench.stage, Stage::Write, "F9 stays");
}

/// A program with a breakpoint on line 5, assembled, run at full speed from
/// Run, with `stage` shown by the time it reaches the breakpoint.
fn running_into_a_breakpoint(stage: Stage) -> Harness {
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.run_speed = 0;
    h.act(Action::Assemble);
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 5)));
    h.act(Action::SwitchStage(Stage::Run));
    h.app.actions.push(Action::Run);
    h.app.actions.push(Action::SwitchStage(stage));
    // The run starts at the end of this frame, after the stage switch; the
    // breakpoint stops it on the next pass (egui may run a second pass at once).
    h.frames(3);
    assert!(!h.app.run.running && h.app.shell.runner.paused_at_breakpoint.is_some(), "paused at the breakpoint");
    h
}

/// D66: a breakpoint stop shows the Code view only while Run is shown;
/// Assemble switches to Run; Write is never left. The Listing never comes
/// to the front on a stop.
#[test]
fn breakpoint_stop_focuses_code_only_in_run() {
    let h = running_into_a_breakpoint(Stage::Run);
    assert_eq!(h.app.workbench.stage, Stage::Run);
    assert!(h.app.workbench.is_active(Tab::Code));
    let h = running_into_a_breakpoint(Stage::Assemble);
    assert_eq!(h.app.workbench.stage, Stage::Run, "Assemble: shown in Run");
    assert!(h.app.workbench.is_active(Tab::Code));
    let mut h = running_into_a_breakpoint(Stage::Write);
    assert_eq!(h.app.workbench.stage, Stage::Write, "Write: never yanked");
    assert!(h.app.workbench.is_active(Tab::Editor));
    assert_eq!(h.status_note().map(|n| n.kind), Some(NoteKind::Info));
    assert!(offers_show_run(&press_every_notice(&mut h)), "a notice offers Show (Run)");
}

/// Stops while the user is in Write leave the stage alone and offer a way
/// over: Show (Run) for a breakpoint, halt or runtime error, Go to console for
/// an input wait. In Assemble the same stops switch to Run.
#[test]
fn stops_in_write_notify_instead_of_switching() {
    let ctx = egui::Context::default();
    let shows_run = |n: &NoticeBuilder| matches!(n.action, Some(NoticeAction::ShowStage(Stage::Run)));
    // A runtime error, a halt and an input wait in Write.
    const CRASH: &str = "main:   lw $t0, 1($zero)\n";
    const READ: &str = "main:   li $v0, 5\n        syscall\n        li $v0, 10\n        syscall\n";
    for (src, event) in [(CRASH, StopEvent::RuntimeError), (PROGRAM, StopEvent::Halted), (READ, StopEvent::InputWait)] {
        let mut h = Harness::with_source(src);
        h.app.settings.run_speed = 0;
        h.act(Action::Assemble);
        h.act(Action::SwitchStage(Stage::Run));
        h.app.actions.push(Action::Run);
        h.app.actions.push(Action::SwitchStage(Stage::Write));
        h.frames(3);
        assert_eq!(h.app.workbench.stage, Stage::Write, "{event:?}: still in Write");
        assert!(!h.app.run.running || event == StopEvent::InputWait, "{event:?}");
        match event {
            StopEvent::RuntimeError => {
                assert!(h.app.machine.is_halted());
                let n = h.app.stop_notice(event).expect("a notice");
                assert_eq!(
                    (n.kind, n.title.as_str(), n.detail.as_str()),
                    (NoticeKind::Error, "Runtime error", "(see Messages)")
                );
                assert!(shows_run(&n) && n.surface == Surface::Toast);
            }
            StopEvent::Halted => {
                let n = h.app.stop_notice(event).expect("a notice");
                assert_eq!(
                    (n.kind, n.title.as_str()),
                    (NoticeKind::Success, "Program finished normally (exit code 0).")
                );
                assert!(shows_run(&n));
            }
            _ => {
                assert!(h.app.machine.pending_request().is_some());
                assert!(h.status_note().is_some_and(|n| n.kind == NoteKind::Warning));
                // Once per wait: the card was given when the wait began; stepping
                // again while it waits says it in the status bar only.
                let again = h.app.stop_notice(event).expect("a status note");
                assert!(again.surface == Surface::StatusOnly && again.action.is_none());
                h.app.shell.was_waiting = false;
                let n = h.app.stop_notice(event).expect("a notice");
                assert!(matches!(n.action, Some(NoticeAction::GoToConsole)));
            }
        }
        // The notice the stop really pushed: Show (Run), or Go to console for an input wait.
        let pushed = press_every_notice(&mut h);
        if event == StopEvent::InputWait {
            assert!(pushed.iter().any(|a| matches!(a, NoticeAction::GoToConsole)), "{event:?}: Go to console");
        } else {
            assert!(offers_show_run(&pushed), "{event:?}: Show");
        }
        // The same stop in Assemble shows Run.
        h.app.workbench.switch(Stage::Assemble);
        h.app.shell.was_waiting = false;
        h.app.after_stop(&ctx, event);
        assert_eq!(h.app.workbench.stage, Stage::Run, "{event:?} from Assemble");
        let front = match event {
            StopEvent::RuntimeError => Tab::Messages,
            StopEvent::InputWait => Tab::Console,
            _ => Tab::Code,
        };
        assert!(h.app.workbench.is_active(front), "{event:?}: {front:?}");
    }
    let h = Harness::with_source(PROGRAM);
    let n = h.app.stop_notice(StopEvent::Breakpoint { addr: 0x0040_0000 }).expect("a notice");
    assert_eq!((n.kind, n.title.as_str()), (NoticeKind::Info, "Paused at breakpoint"));
    assert!(shows_run(&n));
}

/// D4: F5 on a finished program runs it again (Reset + Run).
#[test]
fn f5_when_halted_runs_again() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.run_speed = 0;
    let f5 = || vec![key(egui::Key::F5, egui::Modifiers::NONE)];
    h.frame_with(f5(), |_| {});
    h.frames(3);
    assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
    assert_eq!(h.app.workbench.stage, Stage::Run, "F5 in Write shows Run");
    let state = h.app.shell.frame_ui.clone();
    assert!(state.can_run() && state.run_label() == "Run again");
    assert_eq!(crate::menus::run_action(&state), Action::RunAgain);
    let finished = |h: &Harness| h.app.log.entries.iter().filter(|e| e.text.starts_with("Program finished")).count();
    assert_eq!(finished(&h), 1);
    h.frame_with(f5(), |_| {});
    h.frames(3);
    assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
    assert_eq!(finished(&h), 2, "ran again from the start");
    // The Run action itself does the same (header, Assemble's Start run, menus).
    h.act(Action::Run);
    h.frames(3);
    assert_eq!(finished(&h), 3);
}

/// Deliberately updated in SHELL: F5 when halted runs again (D4); the rest
/// of the idle commands still explain why nothing happened.
#[test]
fn idle_execution_commands_explain_themselves() {
    let mut h = Harness::new();
    h.app.settings.auto_assemble = false;
    for action in [Action::Run, Action::Step, Action::Reset, Action::StepBack, Action::SubmitInput("5".into())] {
        h.app.shell.notifier = Notifier::default();
        h.app.actions.push(action.clone());
        h.frame();
        assert!(h.status_note().is_some(), "{action:?} should explain why nothing happened");
        assert_eq!(h.app.machine.status, Status::Idle);
        assert!(!h.app.run.running);
        assert_eq!(h.app.workbench.stage, Stage::Write, "{action:?}: nothing ran, so no stage switch");
    }
    // Finished: Step still explains itself, Run runs again.
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    h.frames(3);
    assert!(h.app.machine.is_halted());
    h.app.shell.notifier = Notifier::default();
    h.act(Action::Step);
    assert!(h.status_note().is_some_and(|n| n.text.contains("finished")));
    h.act(Action::Run);
    h.frames(3);
    let finished = h.app.log.entries.iter().filter(|e| e.text.starts_with("Program finished")).count();
    assert_eq!(finished, 2, "ran again");
}

/// The editor's cursor is shown by the editor itself; the shell only reads
/// it for Run to cursor (deliberately updated in SHELL: the status bar no
/// longer shows it).
#[test]
fn status_bar_shows_the_editor_cursor() {
    let mut h = Harness::with_source(PROGRAM);
    let (ctx, now) = (h.ctx.clone(), Instant::now());
    let state = h.app.ui_state(&ctx, now);
    assert!(!state.cursor_known);
    assert_eq!(h.app.editor_cursor(), None);
    h.put_cursor_on_line(5);
    let state = h.app.ui_state(&ctx, now);
    assert!(state.cursor_known, "Run to cursor becomes available");
    let (line, col) = h.app.editor_cursor().expect("cursor known");
    assert_eq!(line, 5);
    assert_eq!(Some((line as usize, col as usize)), h.app.panels.editor.cursor_line_col());
}

/// Deliberately updated in SHELL: the PC item's instruction comes from
/// `status_bar::pc_instruction` (the old status-bar info struct is gone).
#[test]
fn status_bar_says_when_the_program_has_ended() {
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.run_speed = 0;
    h.act(Action::Assemble);
    let instruction = |h: &Harness| status_bar::pc_instruction(&h.app.machine, h.app.settings.reg_names);
    assert!(matches!(&instruction(&h), Some(status_bar::PcInstruction::Code(t)) if t.starts_with("addiu")));
    h.act(Action::Run);
    h.frames(2);
    assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
    assert_eq!(instruction(&h), Some(status_bar::PcInstruction::EndOfProgram));
}

/// Toast actions run through the shell: Show switches the stage, Open
/// Messages focuses Messages (in Write: the editor's Messages popover, D25),
/// Go to console the console input, Assemble assembles. Deliberately
/// updated in INTEGRATION: Open Messages in Write used to leave Write.
#[test]
fn notice_actions_are_routed() {
    let mut h = Harness::with_source(PROGRAM);
    let press = |h: &mut Harness, action: NoticeAction| {
        let id = h.app.shell.notifier.push(h.time, NoticeBuilder::new(NoticeKind::Info, "x").toast().action(action));
        h.app.shell.notifier.trigger(id);
        h.frame();
    };
    press(&mut h, NoticeAction::Assemble);
    assert!(h.app.machine.program.is_some());
    press(&mut h, NoticeAction::ShowStage(Stage::Write));
    assert_eq!(h.app.workbench.stage, Stage::Write);
    press(&mut h, NoticeAction::OpenMessages);
    assert_eq!(h.app.workbench.stage, Stage::Write, "Open Messages in Write stays in Write");
    assert!(h.app.workbench.is_active(Tab::Editor));
    h.frame();
    let popover = crate::panels::editor::messages_popover::MessagesPopover::id();
    assert!(!h.app.nav.open_messages_popover, "the editor took the request");
    assert!(h.ctx.memory(|m| m.areas().visible_layer_ids()).iter().any(|l| l.id == popover), "the popover is open");
    h.app.workbench.switch(Stage::Run);
    press(&mut h, NoticeAction::OpenMessages);
    assert!(h.app.workbench.is_active(Tab::Messages), "elsewhere the Messages tab");
    h.app.workbench.switch(Stage::Write);
    press(&mut h, NoticeAction::GoToConsole);
    assert!(h.app.workbench.is_active(Tab::Console));
    press(&mut h, NoticeAction::Dismiss);
    assert!(h.app.workbench.is_active(Tab::Console));
}

/// The Undo dispatcher puts back a layout, the breakpoints or the settings.
#[test]
fn undo_tokens_restore_what_they_captured() {
    let mut h = Harness::with_source(PROGRAM);
    let ctx = h.ctx.clone();
    // View ▸ Reset layout says so and can be undone.
    h.app.workbench.toggle_tab(Tab::Pipeline);
    h.frame();
    let before = h.app.workbench.snapshot();
    h.app.shell.commands.push(Command::ResetLayout);
    h.frame();
    assert!(h.app.workbench.is_open(Tab::Pipeline));
    assert!(h.status_note().is_some_and(|n| n.text.starts_with("Layout reset")));
    h.app.undo(&ctx, UndoToken::Layout(Box::new(before)));
    assert!(!h.app.workbench.is_open(Tab::Pipeline), "the layout from before the reset");
    // Breakpoints.
    h.act(Action::Assemble);
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 3)));
    let book = h.app.shell.breakpoints.clone();
    h.act(Action::ClearBreakpoints);
    assert!(h.app.machine.breakpoints.is_empty());
    h.app.undo(&ctx, UndoToken::Breakpoints(Box::new(book)));
    h.frame();
    assert_eq!(h.app.machine.breakpoints.len(), 1, "the breakpoint is back");
    // Settings: replaced and applied at once (the machine gets the old configuration).
    let old = h.app.settings.clone();
    h.app.shell.commands.push(Command::Toggle(SettingToggle::DelaySlots));
    h.frame();
    assert_eq!(h.app.machine.config.delay_slots, !old.machine.delay_slots);
    h.app.undo(&ctx, UndoToken::Settings(Box::new(old.clone())));
    assert_eq!(h.app.settings.machine.delay_slots, old.machine.delay_slots);
    assert_eq!(h.app.machine.config.delay_slots, old.machine.delay_slots, "applied");
    let entries = h.app.log.entries.len();
    h.frame();
    assert_eq!(h.app.log.entries.len(), entries, "applied once, not again at the end of the frame");
}

/// Greyed stage tabs (SS §6.6) and the header's chrome: one header, one
/// status bar, the history bar only in Run. Deliberately updated in
/// INTEGRATION: the shell greys the tabs with the header's document model
/// (`header::stage_greying`) instead of its own copy.
#[test]
fn stage_tabs_grey_and_the_frame_has_its_bands() {
    let greyed = |src: &str, assemble: bool| {
        let mut h = Harness::with_source(src);
        if assemble {
            h.act(Action::Assemble);
        }
        header::stage_greying(&h.app.doc)
    };
    assert_eq!(greyed(PROGRAM, true), [false, false, false]);
    assert_eq!(greyed("  \n", false), [false, true, true], "blank document");
    assert_eq!(greyed("main:   bogus\n", true), [false, false, true], "failed assembly");

    let mut h = Harness::with_source(PROGRAM);
    let m = crate::wb::metrics::metrics_ctx(&h.ctx);
    for stage in Stage::ALL {
        h.act(Action::SwitchStage(stage));
        h.frame();
        let ws = h.app.shell.workspace;
        let bottom = m.status_h + if stage == Stage::Run { m.history_h } else { 0.0 };
        assert!((ws.top() - m.header_h).abs() < 0.5, "{stage:?}: the workspace starts under the header");
        assert!((900.0 - ws.bottom() - bottom).abs() < 0.5, "{stage:?}: and ends over the bottom chrome");
        assert!(h.app.shell.logo.is_positive(), "the logo is drawn");
        // Toasts: over the workspace, 12 px above the history bar in Run, 16 px above the status bar elsewhere.
        let anchor = h.app.toast_anchor(&m);
        let lift = if stage == Stage::Run { 12.0 } else { 16.0 };
        assert_eq!((anchor.workspace, anchor.bottom_chrome, anchor.gap), (ws, bottom, lift * m.s), "{stage:?}");
    }
    // The dock sits 20 / 16 px in from the sides and 16 / 12 px from the bands (boards WbRun, SysNarrow1280).
    let ws = egui::Rect::from_min_max(egui::pos2(0.0, 56.0), egui::pos2(1440.0, 836.0));
    let body = MipsApp::dock_body(ws, crate::workbench::LayoutMode::Wide);
    assert_eq!((body.left(), body.top(), body.right(), body.bottom()), (20.0, 72.0, 1420.0, 820.0));
    let ws = egui::Rect::from_min_max(egui::pos2(0.0, 56.0), egui::pos2(1280.0, 736.0));
    let body = MipsApp::dock_body(ws, crate::workbench::LayoutMode::Medium);
    assert_eq!((body.left(), body.top(), body.right(), body.bottom()), (16.0, 68.0, 1264.0, 724.0));
}

/// The literal non-ASCII characters of SHELL's own strings (PLAN §0 rule 5):
/// menu labels, the window title's `•` and the notes render with egui's
/// fonts; the `▸` of the legacy-layout note is one `wb::icons` paints.
#[test]
fn shell_strings_have_their_glyphs() {
    use crate::wb::{icons, text};
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    let family = egui::FontFamily::Proportional;
    let mut plain: Vec<&str> = vec!["hello.asm •", "Open…", "Save As…", "All settings…", "Write · Assemble · Run"];
    plain.extend(crate::menus::THEME_ROWS.iter().map(|r| r.1));
    plain.extend(EditorCommand::ALL.iter().map(|c| c.label()));
    plain.extend(crate::shortcuts::HELP.iter().flat_map(|s| s.rows.iter().map(|r| r.hover)));
    for t in plain {
        assert!(text::missing_glyphs(&ctx, &family, t).is_empty(), "{t}");
    }
    let missing = text::missing_glyphs(&ctx, &family, LEGACY_LAYOUT_NOTE);
    assert!(missing.iter().all(|&c| icons::glyph_icon(c).is_some()), "painted glyphs only: {missing:?}");
}
