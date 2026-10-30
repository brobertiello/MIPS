//! Shell tests: navigation, commands, shortcuts, the status bar and the window title.

use super::*;

#[test]
fn title_format() {
    assert_eq!(window_title("hello.asm •"), "hello.asm • - MIPS Assembly Simulator");
}

#[test]
fn panels_construct() {
    let _ = Panels::new();
}

#[test]
fn starts_with_an_example_and_sets_the_title() {
    let mut h = Harness::new();
    assert!(!h.app.doc.text.is_empty());
    assert!(!h.app.doc.dirty);
    assert!(h.app.shell.windows.show_welcome, "welcome window on first run");
    let out = h.frame();
    let title = out.commands.iter().find_map(|c| match c {
        egui::ViewportCommand::Title(t) => Some(t.clone()),
        _ => None,
    });
    assert_eq!(title, Some(window_title(&h.app.display_title())));
    assert!(h.app.shell.style_key.is_some());
    h.frames(2);
    assert_eq!(h.app.machine.status, Status::Idle, "nothing runs until the user asks");
}

#[test]
fn f3_assembles_and_reports() {
    let mut h = Harness::new();
    h.frame_with(vec![key(egui::Key::F3, egui::Modifiers::NONE)], |_| {});
    h.frame();
    assert!(!h.app.log.entries.is_empty());
    let assembled = h.app.doc.assembled_revision.is_some();
    assert!(assembled || !h.app.doc.diagnostics.is_empty(), "either a program or diagnostics");
    if !assembled {
        assert!(h.app.log.entries.iter().any(|e| e.kind == LogKind::Error && e.loc.is_some()));
        assert!(docking::is_open(&h.app.dock, Tab::Messages));
    }
}

#[test]
fn settings_commands() {
    let mut h = Harness::new();
    let size = h.app.settings.font_size;
    h.app.shell.commands.push(Command::FontSize(FontChange::Larger));
    h.app.shell.commands.push(Command::SetTheme(crate::settings::ThemeChoice::Light));
    h.app.shell.commands.push(Command::SetSpeed(10));
    h.app.shell.commands.push(Command::Toggle(SettingToggle::RegNames));
    h.frames(2);
    assert_eq!(h.app.settings.font_size, size + 1.0);
    assert_eq!(h.app.settings.run_speed, 10);
    assert!(!h.app.settings.reg_names);
    assert!(!h.ctx.global_style().visuals.dark_mode, "light theme applied");
    let body = h.ctx.global_style().text_styles[&egui::TextStyle::Body].size;
    assert_eq!(body, size + 1.0);
}

#[test]
fn edit_menu_commands_are_editor_requests() {
    let mut h = Harness::with_source("nop\nnop\n");
    // Behind the Text Segment the editor is not drawn: the command brings it to the front.
    docking::focus(&mut h.app.dock, Tab::TextSegment);
    h.frame();
    h.app.shell.commands.push(Command::Editor(EditorCommand::ToggleComment));
    h.frame();
    assert!(docking::is_active(&h.app.dock, Tab::Editor));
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
    for cmd in [EditorCommand::Find, EditorCommand::Replace, EditorCommand::GotoLine] {
        h.ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        docking::focus(&mut h.app.dock, Tab::TextSegment);
        h.frame();
        h.app.shell.commands.push(Command::Editor(cmd));
        h.frames(3);
        assert!(docking::is_active(&h.app.dock, Tab::Editor), "{cmd:?}");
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

#[test]
fn status_bar_shows_the_editor_cursor() {
    let mut h = Harness::with_source(PROGRAM);
    let (ctx, now) = (h.ctx.clone(), Instant::now());
    let state = h.app.ui_state(now);
    assert!(!state.cursor_known);
    assert_eq!(h.app.status_info(&ctx, &state).cursor, None);
    h.put_cursor_on_line(5);
    let state = h.app.ui_state(now);
    assert!(state.cursor_known, "Run to cursor becomes available");
    let (line, col) = h.app.status_info(&ctx, &state).cursor.expect("cursor shown");
    assert_eq!(line, 5);
    assert_eq!(Some((line as usize, col as usize)), h.app.panels.editor.cursor_line_col());
}

#[test]
fn status_bar_says_when_the_program_has_ended() {
    let mut h = Harness::with_source(PROGRAM);
    let ctx = h.ctx.clone();
    h.app.settings.run_speed = 0;
    h.act(Action::Assemble);
    let state = h.app.ui_state(Instant::now());
    let info = h.app.status_info(&ctx, &state);
    assert!(matches!(&info.instruction, Some(status_bar::PcInstruction::Code(t)) if t.starts_with("addiu")));
    h.act(Action::Run);
    h.frames(2);
    assert_eq!(h.app.machine.status, Status::Halted(Halt::Exited { code: 0 }));
    let state = h.app.ui_state(Instant::now());
    let info = h.app.status_info(&ctx, &state);
    assert_eq!(info.instruction, Some(status_bar::PcInstruction::EndOfProgram));
}

#[test]
fn navigation_actions_focus_the_right_tab_and_fill_nav() {
    let mut h = Harness::with_source(PROGRAM);
    let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
    let act = |h: &mut Harness, action: Action| h.app.handle_action(&ctx, &frame, action);
    act(&mut h, Action::Focus(Tab::Inspector));
    assert!(docking::is_active(&h.app.dock, Tab::Inspector));
    act(&mut h, Action::ShowInText(0x0040_0004));
    assert!(docking::is_active(&h.app.dock, Tab::TextSegment));
    assert_eq!(h.app.nav.text_addr, Some(0x0040_0004));
    act(&mut h, Action::ShowInMemory(0x1001_0000));
    assert!(docking::is_active(&h.app.dock, Tab::Memory));
    assert_eq!(h.app.nav.memory_addr, Some(0x1001_0000));
    let target = RefTarget::Topic("getting-started".into());
    act(&mut h, Action::ShowReference(target.clone()));
    assert!(docking::is_active(&h.app.dock, Tab::Reference));
    assert_eq!(h.app.nav.reference, Some(target));
    act(&mut h, Action::GotoSource(SourceLoc::new(0, 3)));
    assert!(docking::is_active(&h.app.dock, Tab::Editor));
    assert_eq!(h.app.nav.editor_line, Some(SourceLoc::new(0, 3)));
    // The shell never pins the Inspector: it keeps following the PC.
    for action in [Action::Assemble, Action::Step, Action::Step, Action::Reset, Action::StepBack] {
        act(&mut h, action);
    }
    assert!(h.app.machine.program.is_some());
    assert_eq!(h.app.nav.inspect_addr, None);
}

#[test]
fn idle_execution_commands_explain_themselves() {
    let mut h = Harness::new();
    h.app.settings.auto_assemble = false;
    for action in [Action::Run, Action::Step, Action::Reset, Action::StepBack, Action::SubmitInput("5".into())] {
        h.app.shell.note = None;
        h.app.actions.push(action.clone());
        h.frame();
        assert!(h.app.shell.note.is_some(), "{action:?} should explain why nothing happened");
        assert_eq!(h.app.machine.status, Status::Idle);
        assert!(!h.app.run.running);
    }
}
