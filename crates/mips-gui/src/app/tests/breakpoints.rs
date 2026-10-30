//! Breakpoint tests: line breakpoints, F9, and breakpoints kept through assemblies, restarts and
//! file switches.

use super::*;

#[test]
fn f9_toggles_the_editor_line_or_the_pc() {
    let mut h = Harness::with_source(PROGRAM);
    h.put_cursor_on_line(3);
    h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
    // Assembled automatically, then the breakpoint goes on line 3's instruction.
    let program = h.app.machine.program.clone().expect("assembled for the breakpoint");
    let line3 = program.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
    assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![line3]);
    // Again: removed.
    h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
    assert!(h.app.machine.breakpoints.is_empty());
    // With the Text Segment in front, F9 toggles the current instruction.
    h.app.workbench.focus(Tab::TextSegment);
    h.frame();
    h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
    let pc = h.app.machine.cpu.pc;
    assert_ne!(pc, line3);
    assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![pc]);
    h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
    assert!(h.app.machine.breakpoints.is_empty());
    // ... or the row selected there, as its tooltips say.
    let line5 = program.first_address_for_line(SourceLoc::new(0, 5)).unwrap();
    h.app.panels.text_segment.select(line5);
    h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
    assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![line5]);
    // Back in the editor, F9 uses its cursor line again.
    h.put_cursor_on_line(3);
    h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
    let mut set: Vec<u32> = h.app.machine.breakpoints.iter().copied().collect();
    set.sort_unstable();
    assert_eq!(set, vec![line3, line5]);
}

/// The find, replace and go-to fields are not the code: while one of them
/// has the focus, the cursor line (status bar, F9, Run to cursor) is still
/// the code's caret.
#[test]
fn f9_with_the_find_field_focused_uses_the_code_caret() {
    let mut h = Harness::with_source(PROGRAM);
    h.put_cursor_on_line(3);
    h.frame_with(vec![key(egui::Key::F, egui::Modifiers::COMMAND)], |_| {});
    h.frames(2);
    h.frame_with(vec![egui::Event::Text("zzz".into())], |_| {});
    h.frame();
    let focused = h.ctx.memory(|m| m.focused());
    assert!(focused.is_some() && focused != Some(editor::text_id()), "typing in the find field");
    assert_eq!(h.app.editor_cursor().map(|(line, _)| line), Some(3));
    h.frame_with(vec![key(egui::Key::F9, egui::Modifiers::NONE)], |_| {});
    let program = h.app.machine.program.clone().expect("assembled for the breakpoint");
    let line3 = program.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
    assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![line3]);
}

#[test]
fn line_breakpoints_assemble_first_and_explain_empty_lines() {
    let mut h = Harness::with_source(PROGRAM);
    assert!(h.app.machine.program.is_none());
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 3)));
    let program = h.app.machine.program.clone().expect("assembled automatically");
    assert_eq!(h.app.doc.assembled_revision, Some(h.app.doc.revision));
    let line3 = program.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
    assert!(h.app.machine.breakpoints.contains(&line3));
    // A comment line has no instruction: a friendly message, no breakpoint.
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 4)));
    assert_eq!(h.app.machine.breakpoints.len(), 1);
    let msg = "Line 4 has no instruction - breakpoints go on instructions, not labels, comments or directives.";
    let entry = h.app.log.entries.iter().find(|e| e.text == msg).expect("explained in Messages");
    assert_eq!(entry.kind, LogKind::Info);
    assert_eq!(entry.loc, Some(SourceLoc::new(0, 4)));
    // After an edit the program is reassembled first, so the new line numbers count.
    h.app.doc.text.insert_str(0, "# header\n");
    h.app.doc.mark_edited();
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 6)));
    assert_eq!(h.app.doc.assembled_revision, Some(h.app.doc.revision));
    let program = h.app.machine.program.clone().unwrap();
    let line6 = program.first_address_for_line(SourceLoc::new(0, 6)).unwrap();
    assert_eq!(program.text_at(line6).map(|e| e.source.as_str()), Some("li $v0, 10"));
    assert!(h.app.machine.breakpoints.contains(&line6));
    // Without auto-assemble and without a program, it only explains.
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.auto_assemble = false;
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 3)));
    assert!(h.app.machine.program.is_none() && h.app.machine.breakpoints.is_empty());
    assert!(h.app.log.entries.iter().any(|e| e.kind == LogKind::Info && e.text.contains("assemble the program")));
}

#[test]
fn breakpoints_stay_on_their_lines_through_failed_assemblies_and_restarts() {
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 3)));
    let line3 =
        |h: &Harness| h.app.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(0, 3)).unwrap();
    let first = line3(&h);
    assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![first]);
    // A typo that does not assemble keeps the loaded build (D18), and the
    // breakpoint keeps resolving against it...
    h.app.doc.text = h.app.doc.text.replacen("addi $t0, $t0, 1", "addx $t0, $t0, 1", 1);
    h.app.doc.mark_edited();
    h.act(Action::Assemble);
    assert!(h.app.machine.program.is_some(), "the last good build stays loaded");
    assert!(h.app.doc.kept_build_at.is_some());
    assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![first]);
    assert_eq!(h.app.shell.breakpoints.lines, vec![SavedBreakpoint { file: None, line: 3, word: 0 }]);
    // ... fixed, and lines added further down: the breakpoint is on its line in the new build.
    h.app.doc.text = h.app.doc.text.replacen("addx", "addi", 1) + "        nop\n";
    h.app.doc.mark_edited();
    h.act(Action::Assemble);
    assert_eq!(h.app.doc.kept_build_at, None, "a successful assembly replaces the kept build");
    let program = h.app.machine.program.clone().unwrap();
    let addi = line3(&h);
    assert_eq!(program.text_at(addi).unwrap().source, "addi $t0, $t0, 1");
    assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![addi]);
    // The Breakpoints window lists it.
    h.act(Action::ShowBreakpoints);
    assert!(h.app.shell.windows.breakpoints.open);
    // Saved with the session and restored after a restart: set again on the same line.
    let mut storage = MemStorage::default();
    eframe::App::save(&mut h.app, &mut storage);
    let session: Session = persist::load(Some(&storage), KEY_SESSION).unwrap();
    assert_eq!(session.breakpoints, vec![SavedBreakpoint { file: None, line: 3, word: 0 }]);
    let mut h2 = Harness::new();
    h2.app.restore_session(Some(session));
    h2.act(Action::Assemble);
    assert_eq!(h2.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![addi]);
    assert!(h2.app.log.entries.iter().any(|e| e.text.starts_with("1 breakpoint set again")));
    // Clear All forgets them for good.
    h2.act(Action::ClearBreakpoints);
    h2.act(Action::Assemble);
    assert!(h2.app.machine.breakpoints.is_empty());
}

#[test]
fn breakpoints_are_remembered_per_file() {
    let dir = std::env::temp_dir().join(format!("mips-gui-bp-files-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (a, b) = (dir.join("a.asm"), dir.join("b.asm"));
    std::fs::write(&a, PROGRAM).unwrap();
    std::fs::write(&b, "main: nop\n      nop\n").unwrap();
    let mut h = Harness::new();
    h.app.shell.windows.show_welcome = false;
    let ctx = h.ctx.clone();
    h.app.open_path(&ctx, a.clone());
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 5)));
    assert_eq!(h.app.machine.breakpoints.len(), 1);
    h.app.open_path(&ctx, b.clone());
    h.act(Action::Assemble);
    assert!(h.app.machine.breakpoints.is_empty(), "b.asm has none");
    h.app.open_path(&ctx, a.clone());
    h.act(Action::Assemble);
    let line5 = h.app.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(0, 5)).unwrap();
    assert_eq!(h.app.machine.breakpoints.iter().copied().collect::<Vec<_>>(), vec![line5], "back on line 5");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[derive(Default)]
struct MemStorage(std::collections::HashMap<String, String>);

impl eframe::Storage for MemStorage {
    fn get_string(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned()
    }
    fn set_string(&mut self, key: &str, value: String) {
        self.0.insert(key.to_string(), value);
    }
    fn remove_string(&mut self, key: &str) {
        self.0.remove(key);
    }
    fn flush(&mut self) {}
}

/// Breakpoint stops are counted in the breakpoint book (D12): not rewound by
/// Back, cleared by Reset and by assembling.
#[test]
fn breakpoint_hits_are_counted_until_reset_or_assemble() {
    let src = "        .text\nmain:   li $t0, 3\nloop:   addi $t0, $t0, -1\n        bnez $t0, loop\n        li $v0, 10\n        syscall\n";
    let mut h = Harness::with_source(src);
    h.app.settings.run_speed = 0;
    h.act(Action::Assemble);
    let addr = h.app.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(0, 3)).unwrap();
    h.act(Action::ToggleBreakpoint(addr));
    let hits = |h: &Harness| h.app.shell.breakpoints.hits(addr);
    assert_eq!(hits(&h), 0);
    h.act(Action::Run);
    h.frames(2);
    assert_eq!(h.app.machine.cpu.pc, addr, "stopped at the breakpoint");
    assert_eq!(hits(&h), 1);
    h.act(Action::Run);
    h.frames(2);
    assert_eq!(hits(&h), 2);
    h.act(Action::StepBack);
    assert_eq!(hits(&h), 2, "Back does not rewind the count");
    h.act(Action::Reset);
    assert_eq!(hits(&h), 0, "Reset clears it");
    h.act(Action::Run);
    h.frames(2);
    assert_eq!(hits(&h), 1);
    h.act(Action::Assemble);
    assert_eq!(hits(&h), 0, "assembling clears it");
    assert_eq!(h.app.shell.breakpoints.total(), 1, "the breakpoint itself stays");
}
