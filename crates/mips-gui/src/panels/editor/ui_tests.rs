//! Frame-level tests of the editor panel: keyboard commands, navigation,
//! find/replace, undo and markers, run through a headless egui context.

use super::test_harness::{Harness, click, key};
use super::*;
use crate::panels::testing::TestCtx;
use crate::panels::testing::audit as readability;
use crate::theme;
use eframe::egui::Color32;
use mips_core::program::{SourceFile, TextEntry};
use mips_core::{Diagnostic, Machine, Status};

const SRC: &str = "main:\n    li $v0, 4\n    syscall\n";

/// Focus the editor with the caret at character `at`, then run two frames
/// (egui installs a widget's focus lock - Tab stays in the editor - one
/// frame after it gains focus).
fn focus_at(h: &mut Harness, panel: &mut EditorPanel, at: usize) {
    panel.pending_selection = Some(Selection::caret(at));
    panel.focus_editor = true;
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
}

fn draw(h: &mut Harness, panel: &mut EditorPanel, events: Vec<egui::Event>) {
    h.frame(events, |ui, cx| panel.ui(ui, cx));
}

#[test]
fn renders_without_a_program() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    for _ in 0..3 {
        draw(&mut h, &mut panel, vec![]);
    }
    assert!(h.actions.is_empty());
    assert_eq!(h.doc.text, SRC);
    assert!(!h.doc.dirty);
}

#[test]
fn enter_auto_indents_after_a_label() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 5); // end of "main:"
    let revision = h.doc.revision;
    draw(&mut h, &mut panel, vec![key(Key::Enter, Modifiers::NONE)]);
    assert_eq!(h.doc.text, "main:\n    \n    li $v0, 4\n    syscall\n");
    assert!(h.doc.revision > revision);
    // Typing continues at the indented caret.
    draw(&mut h, &mut panel, vec![egui::Event::Text("nop".into())]);
    assert!(h.doc.text.starts_with("main:\n    nop\n"), "{:?}", h.doc.text);
}

#[test]
fn typed_text_before_enter_keeps_its_order() {
    let mut h = Harness::new("x");
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 1);
    draw(
        &mut h,
        &mut panel,
        vec![egui::Event::Text("y".into()), key(Key::Enter, Modifiers::NONE), egui::Event::Text("z".into())],
    );
    assert_eq!(h.doc.text, "xy\nz");
}

#[test]
fn tab_shift_tab_and_comment_toggle() {
    let mut h = Harness::new("nop");
    let mut panel = EditorPanel::new();
    h.settings.tab_width = 4;
    focus_at(&mut h, &mut panel, 0);
    draw(&mut h, &mut panel, vec![key(Key::Tab, Modifiers::NONE)]);
    assert_eq!(h.doc.text, "    nop");
    draw(&mut h, &mut panel, vec![key(Key::Tab, Modifiers::SHIFT)]);
    assert_eq!(h.doc.text, "nop");
    draw(&mut h, &mut panel, vec![key(Key::Slash, Modifiers::COMMAND)]);
    assert_eq!(h.doc.text, "# nop");
    draw(&mut h, &mut panel, vec![key(Key::Slash, Modifiers::COMMAND)]);
    assert_eq!(h.doc.text, "nop");
}

#[test]
fn toolbar_comment_request_uses_the_selection() {
    let mut h = Harness::new("a\nb\nc");
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 0);
    panel.pending_selection = Some(Selection::new(0, 3));
    draw(&mut h, &mut panel, vec![]);
    panel.request(EditorRequest::ToggleComment);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(h.doc.text, "# a\n# b\nc");
    // One undo step restores it.
    panel.request(EditorRequest::Undo);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(h.doc.text, "a\nb\nc");
    panel.request(EditorRequest::Redo);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(h.doc.text, "# a\n# b\nc");
}

#[test]
fn navigation_request_moves_the_cursor() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    h.nav.editor_line = Some(SourceLoc::new(0, 3));
    draw(&mut h, &mut panel, vec![]);
    assert!(h.nav.editor_line.is_none(), "nav request consumed");
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.cursor_line_col(), Some((3, 5)), "caret at the first code character of line 3");
    // A location in an included file shows a notice instead.
    h.nav.editor_line = Some(SourceLoc::new(1, 2));
    draw(&mut h, &mut panel, vec![]);
    assert!(panel.notice.as_ref().is_some_and(|(n, _)| n.contains("line 2")));
}

#[test]
fn goto_line_bar() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 0);
    draw(&mut h, &mut panel, vec![key(Key::G, Modifiers::COMMAND)]);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.bar, Bar::GotoLine);
    // A number past the end: the live hint (deliberately added in W-CHROME) and the status hint.
    panel.goto_text = "99".into();
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    // Three lines, as people (and the Messages log) count them: the empty line
    // after the final newline does not count (changed in the W-CHROME review).
    let hint = "99 is past the end \u{2014} Go jumps to line 3";
    assert!(shown.iter().any(|t| t == hint), "{shown:?}");
    assert!(shown.iter().any(|t| t == "The file has 3 lines."), "{shown:?}");
    assert_eq!(panel.status_hint().as_deref(), Some("ENTER GOES TO LINE 3 \u{b7} ESC CLOSES"));
    panel.goto_text = "2".into();
    assert_eq!(panel.status_hint().as_deref(), Some("ENTER GOES TO LINE 2 \u{b7} ESC CLOSES"));
    panel.goto_text = "abc".into();
    draw(&mut h, &mut panel, vec![key(Key::Enter, Modifiers::NONE)]);
    assert!(panel.goto_error.is_some(), "invalid input keeps the bar open with an error");
    assert_eq!(panel.bar, Bar::GotoLine);
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    assert!(shown.iter().any(|t| t == "\"abc\" is not a line number."), "the error replaces the status: {shown:?}");
    panel.goto_text = "2".into();
    draw(&mut h, &mut panel, vec![key(Key::Enter, Modifiers::NONE)]);
    assert_eq!(panel.bar, Bar::Hidden);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.cursor_line_col(), Some((2, 5)));
}

#[test]
fn find_replace_and_undo() {
    let mut h = Harness::new("li $v0, 4\nli $v0, 10\nmove $a0, $v0\n");
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 0);
    draw(&mut h, &mut panel, vec![key(Key::F, Modifiers::COMMAND)]);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.bar, Bar::Find { replace: false });
    panel.find.query = "$v0".into();
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.find.matches.len(), 3);
    assert_eq!(panel.find.current, Some(0));
    panel.step_match(true);
    assert_eq!(panel.find.current, Some(1));
    panel.step_match(false);
    panel.step_match(false);
    assert_eq!(panel.find.current, Some(2), "previous wraps around");

    // Replace the current match (the third), then all remaining.
    panel.find.replacement = "$a1".into();
    h.frame(vec![], |ui, cx| {
        let ctx = ui.ctx().clone();
        panel.replace_current(&ctx, cx);
    });
    assert_eq!(h.doc.text, "li $v0, 4\nli $v0, 10\nmove $a0, $a1\n");
    assert_eq!(panel.find.matches.len(), 2);
    h.frame(vec![], |ui, cx| {
        let ctx = ui.ctx().clone();
        panel.replace_all(&ctx, cx, 0.0);
    });
    assert_eq!(h.doc.text, "li $a1, 4\nli $a1, 10\nmove $a0, $a1\n");
    assert!(panel.find.matches.is_empty());
    panel.request(EditorRequest::Undo);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(h.doc.text, "li $v0, 4\nli $v0, 10\nmove $a0, $a1\n", "replace all is one undo step");

    // Escape closes the bar.
    draw(&mut h, &mut panel, vec![key(Key::Escape, Modifiers::NONE)]);
    assert_eq!(panel.bar, Bar::Hidden);
}

#[test]
fn find_prefills_from_the_selection() {
    let mut h = Harness::new("add $t0, $t1, $t2\nsub $t0, $t0, $t1");
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 0);
    panel.pending_selection = Some(Selection::new(4, 7));
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![key(Key::H, Modifiers::COMMAND)]);
    assert_eq!(panel.find.query, "$t0");
    assert_eq!(panel.bar, Bar::Find { replace: true });
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.find.matches.len(), 3);
}

#[test]
fn running_program_locks_editing() {
    let mut h = Harness::new("nop");
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 3);
    h.run.running = true;
    draw(&mut h, &mut panel, vec![egui::Event::Text("x".into()), key(Key::Enter, Modifiers::NONE)]);
    assert_eq!(h.doc.text, "nop");
    assert!(!h.doc.dirty);
    panel.request(EditorRequest::ToggleComment);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(h.doc.text, "nop");
    // The lock notice strip (wording unchanged; deliberately checked since W-CHROME) and its Pause.
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    assert!(shown.iter().any(|t| t == chrome::RUNNING_NOTICE), "{shown:?}");
    assert!(shown.iter().any(|t| t == "Pause"), "{shown:?}");
}

fn program_for(src_lines: &[u32]) -> Program {
    let text = src_lines
        .iter()
        .enumerate()
        .map(|(i, &line)| TextEntry {
            addr: 0x0040_0000 + 4 * i as u32,
            word: 0,
            loc: SourceLoc::new(0, line),
            source: "nop".into(),
            expansion_index: 0,
            expansion_len: 1,
        })
        .collect();
    Program { files: vec![SourceFile { name: "untitled.asm".into(), path: None }], text, ..Default::default() }
}

#[test]
fn markers_follow_the_machine_and_diagnostics() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    let program = Arc::new(program_for(&[2, 3]));
    h.machine.program = Some(Arc::clone(&program));
    h.machine.status = Status::Ready;
    h.machine.cpu.pc = 0x0040_0004;
    h.machine.breakpoints.insert(0x0040_0000);
    h.doc.assembled_revision = Some(h.doc.revision);
    h.doc.diagnostics = vec![
        Diagnostic::warning(SourceLoc::new(0, 1), "label never used"),
        Diagnostic::error(SourceLoc::new(0, 2), "bad operand").at_column(8),
        Diagnostic::error(SourceLoc::new(1, 2), "in an included file"),
    ];
    for _ in 0..3 {
        draw(&mut h, &mut panel, vec![]);
    }
    let mut idle_state = TestCtx::new();
    let cx = idle_state.cx();
    // An idle machine has no markers.
    let idle = panel.collect_markers(&cx);
    assert!(idle.pc_line.is_none() && idle.breakpoints.is_empty() && idle.code_lines.is_none());

    let mut machine = Machine::new(Default::default());
    machine.program = Some(program);
    machine.status = Status::Ready;
    machine.cpu.pc = 0x0040_0004;
    machine.breakpoints.insert(0x0040_0000);
    let mut doc = Document::new(SRC.into(), None);
    doc.diagnostics = h.doc.diagnostics.clone();
    let mut state = TestCtx { machine, doc, ..TestCtx::new() };
    let cx = state.cx();
    let m = panel.collect_markers(&cx);
    assert_eq!(m.pc_line, Some(3));
    assert_eq!(m.breakpoints, HashSet::from([2]));
    assert!(m.code_lines.as_ref().is_some_and(|l| l.contains(&2) && l.contains(&3) && !l.contains(&1)));
    assert_eq!(m.worst(1), Some(Severity::Warning));
    assert_eq!(m.worst(2), Some(Severity::Error));
    assert_eq!(m.diags.len(), 2, "diagnostics of other files are not shown");
}

#[test]
fn stale_program_and_follow_pc() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    h.machine.program = Some(Arc::new(program_for(&[2, 3])));
    h.machine.status = Status::Ready;
    h.machine.cpu.pc = 0x0040_0004;
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.followed_pc_line, Some(3));
    // Loaded and not started: Follow PC in the footer (deliberately moved
    // there from the toolbar in W-CHROME), no stale strip yet.
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    assert!(shown.iter().any(|t| t == "Follow PC"), "{shown:?}");
    assert!(!shown.iter().any(|t| t == chrome::STALE_NOTICE), "{shown:?}");
    // Paused with a source that changed since: the stale strip offers to assemble.
    h.run_view.situation.phase = crate::run_state::Phase::Paused;
    assert!(h.doc.needs_assemble());
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    assert!(shown.iter().any(|t| t == chrome::STALE_NOTICE), "{shown:?}");
    assert!(shown.iter().any(|t| t == "Assemble (F3)"), "{shown:?}");
    // Following the PC is a footer checkbox: off, the view stays put.
    panel.follow_pc = false;
    h.machine.cpu.pc = 0x0040_0000;
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.followed_pc_line, Some(3), "not following");
    panel.follow_pc = true;
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.followed_pc_line, Some(2));
    // Without a program, no Follow PC.
    h.machine.program = None;
    h.machine.status = Status::Idle;
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    assert!(!shown.iter().any(|t| t == "Follow PC"), "{shown:?}");
    // Editing marks the document dirty.
    focus_at(&mut h, &mut panel, 0);
    draw(&mut h, &mut panel, vec![egui::Event::Text("#".into())]);
    assert!(h.doc.dirty);
    assert!(h.actions.is_empty());
}

#[test]
fn large_documents_stay_fast() {
    let line = "loop:   addi $t0, $t0, 1   # count\n        bne  $t0, $t1, loop\n";
    let src = line.repeat(10_000);
    let mut h = Harness::new(&src);
    let mut panel = EditorPanel::new();
    let start = std::time::Instant::now();
    draw(&mut h, &mut panel, vec![]);
    // Redraws hit the highlight cache.
    for _ in 0..10 {
        draw(&mut h, &mut panel, vec![]);
    }
    assert!(start.elapsed().as_secs_f64() < 20.0, "took {:?}", start.elapsed());
    h.nav.editor_line = Some(SourceLoc::new(0, 19_999));
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.cursor_line_col().map(|(l, _)| l), Some(19_999));
}

/// Typing in a 20,000-line file. Real typing almost always has an idle frame
/// between two keys (key release, caret blink), after which egui's text
/// layout cache has dropped everything not used that frame; a keystroke must
/// still cost about one line of work, not a re-layout of the whole file.
#[test]
#[ignore = "wall-clock: asserts a 100 ms limit (PLAN §0 rule 13); run with --ignored"]
fn typing_in_a_large_file_after_an_idle_frame_is_fast() {
    let src: String = (0..20_000).map(|i| format!("L{i}:  addi $t0, $t0, 1  # count {i}\n")).collect();
    let mut h = Harness::new(&src);
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    focus_at(&mut h, &mut panel, 4); // after "L0: "
    let mut worst = std::time::Duration::ZERO;
    for _ in 0..3 {
        draw(&mut h, &mut panel, vec![]); // idle frame
        let start = std::time::Instant::now();
        draw(&mut h, &mut panel, vec![egui::Event::Text("x".into())]);
        worst = worst.max(start.elapsed());
    }
    assert!(h.doc.text.starts_with("L0: xxx addi"), "{:?}", &h.doc.text[..20]);
    eprintln!("20k lines: slowest keystroke after an idle frame took {worst:?}");
    assert!(worst.as_secs_f64() < 0.1, "a keystroke took {worst:?}");
}

#[test]
fn opening_another_document_forgets_the_undo_history() {
    let mut h = Harness::new("first file");
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 10);
    draw(&mut h, &mut panel, vec![egui::Event::Text("!".into())]);
    assert_eq!(h.doc.text, "first file!");
    // The shell opens a different file.
    h.doc = Document::new("second file".into(), Some("b.asm".into()));
    draw(&mut h, &mut panel, vec![]);
    panel.request(EditorRequest::Undo);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(h.doc.text, "second file", "undo must not bring back the previous file");
    assert!(panel.notice.as_ref().is_some_and(|(n, _)| n.contains("Nothing to undo")));
    // Saving under a new name keeps the history.
    draw(&mut h, &mut panel, vec![egui::Event::Text("?".into())]);
    let edited = h.doc.text.clone();
    h.doc.path = Some("renamed.asm".into());
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(h.doc.text, edited);
    assert_eq!(panel.doc_id, Some(h.doc.id));
}

/// Save As of a file that was never edited (an example, a freshly opened
/// file) only changes its path: the caret and scroll position stay.
#[test]
fn save_as_of_an_unmodified_file_keeps_the_caret() {
    let mut h = Harness::new(&numbered_lines(200, "line"));
    h.doc.path = Some("hello.asm".into());
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    focus_at(&mut h, &mut panel, 1500);
    assert_eq!(h.doc.revision, 0, "not edited");
    let before = caret(&h);
    assert_eq!(before, Some(Selection::caret(1500)));
    h.doc.path = Some("copy of hello.asm".into()); // what Save As does
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(caret(&h), before, "the caret did not jump to the top");
    assert!(panel.cursor_line_col().is_some_and(|(line, _)| line > 100));
    // Opening a file, even one with the same name, is a new document.
    h.doc = Document::new(numbered_lines(200, "line"), Some("copy of hello.asm".into()));
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(caret(&h), Some(Selection::caret(0)));
}

/// `count` numbered comment lines.
fn numbered_lines(count: usize, word: &str) -> String {
    (1..=count).map(|i| format!("# {word} {i}\n")).collect()
}

/// The `Id` egui stores the code area's scroll state under (drawn once by a
/// throwaway panel: the code area sits in the pane's body, below the chrome).
fn code_scroll_id(h: &mut Harness) -> egui::Id {
    let mut probe = EditorPanel::new();
    h.frame(vec![], |ui, cx| probe.ui(ui, cx));
    let id = probe.code.view.expect("code drawn").scroll_id;
    // Nothing else of the probe's frame stays behind.
    egui::scroll_area::State::default().store(&h.ctx, id);
    id
}

fn code_scroll_offset(h: &Harness, id: egui::Id) -> egui::Vec2 {
    egui::scroll_area::State::load(&h.ctx, id).map_or(egui::Vec2::ZERO, |s| s.offset)
}

fn caret(h: &Harness) -> Option<Selection> {
    editor_selection(&h.ctx)
}

#[test]
fn starts_at_line_one_even_with_a_restored_scroll_offset() {
    // eframe restores egui's memory from the last session, including the
    // code area's scroll offset and the caret.
    let mut h = Harness::new(&numbered_lines(200, "line"));
    let id = code_scroll_id(&mut h);
    let mut restored = egui::scroll_area::State::default();
    restored.offset = vec2(0.0, 20.0);
    restored.store(&h.ctx, id);
    let mut state = TextEditState::default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(1500))));
    state.store(&h.ctx, text_id());

    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(code_scroll_offset(&h, id), egui::Vec2::ZERO, "line 1 must be at the top");
    assert_eq!(caret(&h), Some(Selection::caret(0)));
    // The text starts at the top edge of the code area (line 1 fully visible).
    draw(&mut h, &mut panel, vec![]);
    let text = h.ctx.read_response(text_id()).expect("editor drawn");
    assert_eq!(text.rect.top(), text.interact_rect.top(), "{:?} vs {:?}", text.rect, text.interact_rect);

    // Later frames keep the user's own scrolling.
    restored.offset = vec2(0.0, 300.0);
    restored.store(&h.ctx, id);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(code_scroll_offset(&h, id), vec2(0.0, 300.0));
}

#[test]
fn a_new_document_starts_at_line_one() {
    let mut h = Harness::new(&numbered_lines(300, "first"));
    let id = code_scroll_id(&mut h);
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    let wheel = egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(-50.0, -400.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
    };
    for _ in 0..5 {
        draw(&mut h, &mut panel, vec![egui::Event::PointerMoved(pos2(400.0, 300.0)), wheel.clone()]);
    }
    for _ in 0..30 {
        draw(&mut h, &mut panel, vec![]);
    }
    assert!(code_scroll_offset(&h, id).y > 100.0, "{:?}", code_scroll_offset(&h, id));
    focus_at(&mut h, &mut panel, 2000);

    // The shell opens another file (File > Open / New / an example).
    h.doc = Document::new(numbered_lines(250, "second"), Some("b.asm".into()));
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(code_scroll_offset(&h, id), egui::Vec2::ZERO, "no animation: line 1 shows at once");
    assert_eq!(caret(&h), Some(Selection::caret(0)));
    for _ in 0..30 {
        draw(&mut h, &mut panel, vec![]);
    }
    assert_eq!(code_scroll_offset(&h, id), egui::Vec2::ZERO);
}

/// Screen position of 1-based `line`, 0-based character `col`, where the
/// code was drawn last frame.
fn text_pos(panel: &EditorPanel, line: usize, col: usize) -> egui::Pos2 {
    let v = panel.code.view.expect("code drawn");
    pos2(v.galley_pos.x + (col as f32 + 0.5) * v.char_w, v.galley_pos.y + (line as f32 - 0.5) * v.row_h)
}

#[test]
fn clicking_the_margin_toggles_a_breakpoint() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    let gutter = h.ctx.read_response(gutter_id()).expect("gutter drawn").rect;
    let p = pos2(gutter.left() + 6.0, text_pos(&panel, 2, 0).y);
    click(&mut h, p, egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.actions, vec![Action::ToggleBreakpointAtLine(SourceLoc::new(0, 2))]);
    assert_eq!(h.doc.text, SRC, "clicking the margin does not edit");
}

#[test]
fn ctrl_click_goes_to_a_label_definition() {
    let src = "main:\n    nop\n    j main\n";
    let mut h = Harness::new(src);
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    let p = text_pos(&panel, 3, 7); // inside `main` of `j main`
    h.modifiers = Modifiers::COMMAND;
    click(&mut h, p, egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    h.modifiers = Modifiers::NONE;
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.cursor_line_col(), Some((1, 1)));
}

#[test]
fn f1_opens_the_reference_page_or_searches_for_the_word() {
    let src = "main:   li $v0, 4\n        frobnicate $t0   # print it\n";
    let mut h = Harness::new(src);
    let mut panel = EditorPanel::new();
    let mut f1_at = |h: &mut Harness, needle: &str| {
        h.actions.clear();
        focus_at(h, &mut panel, src.find(needle).unwrap() + 1);
        draw(h, &mut panel, vec![key(Key::F1, Modifiers::NONE)]);
        std::mem::take(&mut h.actions)
    };
    assert_eq!(f1_at(&mut h, "li "), vec![Action::ShowReference(RefTarget::Pseudo("li".into()))]);
    assert_eq!(f1_at(&mut h, "$v0"), vec![Action::ShowReference(RefTarget::Register("$v0".into()))]);
    // No page of its own: search the Reference for the word instead.
    assert_eq!(f1_at(&mut h, "frob"), vec![Action::ShowReference(RefTarget::Search("frobnicate".into()))]);
    assert_eq!(f1_at(&mut h, "print"), vec![Action::ShowReference(RefTarget::Search("print".into()))]);
    // On a label's own definition there is nothing to look up: a notice says what it is.
    assert_eq!(f1_at(&mut h, "main"), vec![]);
    assert!(panel.notice.as_ref().is_some_and(|(n, _)| n.contains("main is a label, defined on this line")));
}

#[test]
fn f1_on_a_name_the_program_defines_goes_to_its_definition() {
    let src = ".eqv N 4\n.macro done\n    li $v0, 10\n.end_macro\nmain:   li $t0, N\n        j main\n        done\n";
    let mut h = Harness::new(src);
    let mut panel = EditorPanel::new();
    let mut f1_at = |h: &mut Harness, needle: &str| {
        h.actions.clear();
        focus_at(h, &mut panel, src.rfind(needle).unwrap() + 1);
        draw(h, &mut panel, vec![key(Key::F1, Modifiers::NONE)]);
        std::mem::take(&mut h.actions)
    };
    // Not a fuzzy Reference search for "main" (which used to open the div page).
    assert_eq!(f1_at(&mut h, "main"), vec![Action::GotoSource(SourceLoc::new(0, 5))]);
    assert_eq!(f1_at(&mut h, "N\n"), vec![Action::GotoSource(SourceLoc::new(0, 1))]);
    assert_eq!(f1_at(&mut h, "done\n"), vec![Action::GotoSource(SourceLoc::new(0, 2))]);
    assert!(panel.notice.as_ref().is_some_and(|(n, _)| n.contains("done is a macro defined on line 2")));
}

#[test]
fn plain_click_places_the_caret_and_hover_is_safe() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    let p = text_pos(&panel, 2, 5); // on `li`
    click(&mut h, p, egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    // Rest the pointer long enough for the tooltip to appear.
    for _ in 0..40 {
        draw(&mut h, &mut panel, vec![]);
    }
    assert_eq!(panel.cursor_line_col().map(|(l, _)| l), Some(2));
    // Right-click records what the context menu is about.
    click(&mut h, p, egui::PointerButton::Secondary, |ui, cx| panel.ui(ui, cx));
    let info = panel.context.clone().expect("context menu info");
    assert_eq!(info.line, 2);
    assert_eq!(info.target, Some(HelpTarget::Pseudo("li".into())));
    assert!(h.actions.is_empty());
}

/// fact with a misspelt call on line 3 (the assembler's message and column).
fn misspelt() -> Harness {
    let mut h = Harness::new(
        "fact:   jr $ra
main:   nop
        jal fac
",
    );
    h.doc.diagnostics = vec![
        Diagnostic::error(SourceLoc::new(0, 3), "label 'fac' is not defined - did you mean 'fact'?").at_column(13),
    ];
    h
}

#[test]
fn the_error_popover_opens_after_a_pause_and_its_fix_is_one_undo_step() {
    let mut h = misspelt();
    let mut panel = EditorPanel::new();
    let caret_in_fac = h
        .doc
        .text
        .find(
            "fac
",
        )
        .unwrap()
        + 2;
    focus_at(&mut h, &mut panel, caret_in_fac);
    assert!(panel.popover.open().is_none(), "not before 400 ms");
    for _ in 0..30 {
        draw(&mut h, &mut panel, vec![]);
    }
    let target = panel.popover.open().cloned().expect("the popover is open");
    assert_eq!(target.message, "label 'fac' is not defined - did you mean 'fact'?");
    assert_eq!(target.loc, SourceLoc::new(0, 3));
    assert_eq!(target.defined_on, Some(1), "fact is the label on line 1");
    let fix = target.fix.clone().expect("a quick fix");
    assert_eq!(fix.replacement, "fact");
    // `Change to fact`.
    h.frame(vec![], |ui, cx| {
        let ctx = ui.ctx().clone();
        panel.popover_action(&ctx, cx, popover::PopoverAction::Change(fix.clone()));
    });
    assert_eq!(
        h.doc.text,
        "fact:   jr $ra
main:   nop
        jal fact
"
    );
    panel.request(EditorRequest::Undo);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(
        h.doc.text,
        "fact:   jr $ra
main:   nop
        jal fac
",
        "one undo step"
    );
    // `Show in Problems` focuses the tab on the line.
    h.frame(vec![], |ui, cx| {
        let ctx = ui.ctx().clone();
        panel.popover_action(&ctx, cx, popover::PopoverAction::ShowInProblems(target.loc));
    });
    assert_eq!(h.nav.problems_focus, Some(SourceLoc::new(0, 3)));
    assert_eq!(h.actions.last(), Some(&Action::Focus(crate::panels::Tab::Problems)));
}

#[test]
fn the_error_popover_closes_on_esc_and_typing() {
    let mut h = misspelt();
    let mut panel = EditorPanel::new();
    let caret_in_fac = h
        .doc
        .text
        .find(
            "fac
",
        )
        .unwrap()
        + 2;
    focus_at(&mut h, &mut panel, caret_in_fac);
    for _ in 0..30 {
        draw(&mut h, &mut panel, vec![]);
    }
    assert!(panel.popover.open().is_some());
    draw(&mut h, &mut panel, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(panel.popover.open().is_none(), "Esc closes it");
    for _ in 0..30 {
        draw(&mut h, &mut panel, vec![]);
    }
    assert!(panel.popover.open().is_none(), "and it stays closed while the caret is in the span");
    assert!(h.ctx.memory(|m| m.has_focus(text_id())), "Esc did not take the focus from the editor");
    // A caret outside an error span never opens it.
    focus_at(&mut h, &mut panel, 2);
    for _ in 0..30 {
        draw(&mut h, &mut panel, vec![]);
    }
    assert!(panel.popover.open().is_none());
}

/// Draw one frame of the panel by hand and return everything it painted
/// (the shared harness drops the frame's output).
fn painted(h: &mut Harness, panel: &mut EditorPanel, events: Vec<egui::Event>) -> egui::FullOutput {
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0))),
        events,
        // No time passes, so the harness's next frame is not earlier than this one.
        predicted_dt: 0.0,
        ..Default::default()
    };
    let Harness { ctx, t, .. } = h;
    let mut output = ctx.run_ui(input, |ui| {
        let mut cx = t.cx();
        panel.ui(ui, &mut cx);
    });
    output.textures_delta.clear();
    output
}

/// Every text a frame painted, in paint order.
fn texts(output: &egui::FullOutput) -> Vec<String> {
    fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &output.shapes {
        walk(&c.shape, &mut out);
    }
    out
}

/// Every filled rectangle a frame painted (rect, fill).
fn fills(output: &egui::FullOutput) -> Vec<(Rect, Color32)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(Rect, Color32)>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
            egui::Shape::Rect(r) if r.fill.a() > 0 => out.push((r.rect, r.fill)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for c in &output.shapes {
        walk(&c.shape, &mut out);
    }
    out
}

/// The text shape a frame painted for exactly `text`: its colour (of the
/// first glyph) and the font of its first section.
fn painted_text(output: &egui::FullOutput, text: &str) -> Option<(Color32, egui::FontId)> {
    fn walk(shape: &egui::Shape, text: &str, out: &mut Option<(Color32, egui::FontId)>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, text, out)),
            egui::Shape::Text(t) if out.is_none() && t.galley.text() == text => {
                let first = t.galley.rows.iter().find_map(|r| r.row.visuals.mesh.vertices.first().map(|v| v.color));
                let color = t.override_text_color.or(first).unwrap_or(t.fallback_color);
                let font = t.galley.job.sections.first().map(|s| s.format.font_id.clone()).unwrap_or_default();
                *out = Some((color, font));
            }
            _ => {}
        }
    }
    let mut out = None;
    for c in &output.shapes {
        walk(&c.shape, text, &mut out);
    }
    out
}

/// A blank document: one editable row with the hint, and the start chooser
/// (deliberately updated in W-EDITOR: it used to check typing only).
#[test]
fn renders_an_empty_document() {
    let mut h = Harness::new("");
    h.settings.recent_files = vec![std::env::temp_dir().join("mips_w_editor_no_such_file.asm")];
    let mut panel = EditorPanel::new();
    let out = painted(&mut h, &mut panel, vec![]);
    assert!(panel.start.visible());
    let shown = texts(&out);
    for text in [start::TITLE, "Blank program", "Open file…", "From an example", start::DROP_HINT] {
        assert!(shown.iter().any(|t| t == text), "{text:?} in {shown:?}");
    }
    assert!(shown.iter().any(|t| t == start::HINT), "the hint of the empty row");
    let p = theme::palette_ctx(&h.ctx);
    let (hint_color, hint_font) = painted_text(&out, start::HINT).expect("the hint is painted");
    assert_eq!(hint_color, p.disabled, "the hint is `disabled`, not egui's weak text colour");
    assert_eq!(hint_font, egui::TextStyle::Monospace.resolve(&h.ctx.global_style()), "in the code font");
    assert!(shown.iter().any(|t| t.starts_with("mips_w_editor_no_such_file.asm")), "{shown:?}");
    assert!(panel.start.rows()[0].missing, "a missing recent file");
    // The footer of a blank document (WbWriteEmpty): no shortcut hint, no counts.
    for text in ["Ln 1, Col 1", "MIPS32 assembly", "Tab = 4 spaces"] {
        assert!(shown.iter().any(|t| t == text), "{text:?} in {shown:?}");
    }
    assert!(!shown.iter().any(|t| t.starts_with("Ctrl+/ comment")), "{shown:?}");
    // The code area is one row tall: the chooser starts right below it.
    let v = panel.code.view.unwrap();
    assert!(v.viewport.height() < 2.0 * v.row_h + 12.0, "{:?}", v.viewport);
    // Typing still goes into the document, and the chooser goes away.
    focus_at(&mut h, &mut panel, 0);
    draw(&mut h, &mut panel, vec![egui::Event::Text("nop".into())]);
    assert_eq!(h.doc.text, "nop");
    draw(&mut h, &mut panel, vec![]);
    assert!(!panel.start.visible());
    // Not while a program runs (the text is read-only then).
    let mut h = Harness::new("");
    h.run.running = true;
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    assert!(!panel.start.visible());
}

#[test]
fn the_start_chooser_inserts_the_template_as_one_undo_step() {
    let mut h = Harness::new("");
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    let gone = std::env::temp_dir().join("gone.asm");
    h.settings.recent_files = vec![gone.clone(), "other.asm".into()];
    h.frame(vec![], |ui, cx| {
        let ctx = ui.ctx().clone();
        panel.start_action(&ctx, cx, start::StartAction::Blank);
        panel.start_action(&ctx, cx, start::StartAction::Open);
        panel.start_action(&ctx, cx, start::StartAction::Examples);
        panel.start_action(&ctx, cx, start::StartAction::OpenRecent("other.asm".into()));
        panel.start_action(&ctx, cx, start::StartAction::Remove(gone.clone()));
    });
    assert_eq!(h.doc.text, crate::files::NEW_FILE_TEMPLATE);
    assert_eq!(
        h.actions,
        vec![
            Action::OpenFile,
            Action::Focus(crate::panels::Tab::Examples),
            Action::OpenPath(std::path::PathBuf::from("other.asm"))
        ]
    );
    assert_eq!(h.settings.recent_files, vec![std::path::PathBuf::from("other.asm")], "remove? edits the list");
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.cursor_line_col().map(|(l, _)| l), Some(13), "the caret waits on the # Your code line");
    panel.request(EditorRequest::Undo);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(h.doc.text, "", "one undo step");
}

#[test]
fn clicking_a_start_card_acts() {
    let mut h = Harness::new("");
    let mut panel = EditorPanel::new();
    for _ in 0..3 {
        draw(&mut h, &mut panel, vec![]);
    }
    let out = painted(&mut h, &mut panel, vec![]);
    // The primary card is the one filled with primary_bg.
    let p = theme::palette_ctx(&h.ctx);
    let card = fills(&out).into_iter().find(|(_, c)| *c == p.primary_bg).expect("the Blank program card").0;
    click(&mut h, card.center(), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.doc.text, crate::files::NEW_FILE_TEMPLATE);
    // The other cards sit to its right.
    let mut h = Harness::new("");
    let mut panel = EditorPanel::new();
    for _ in 0..3 {
        draw(&mut h, &mut panel, vec![]);
    }
    let open = card.center() + vec2(card.width() + 12.0, 0.0);
    click(&mut h, open, egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.actions, vec![Action::OpenFile]);
}

#[test]
fn rows_are_tinted_and_comments_muted_on_tints() {
    let src = "main:   li $v0, 4   # one\n        jal fac   # two\n        nop       # three\n";
    let mut h = Harness::new(src);
    let program = Arc::new(program_for(&[1, 3]));
    h.machine.program = Some(Arc::clone(&program));
    h.machine.status = Status::Ready;
    h.machine.cpu.pc = 0x0040_0004; // line 3
    h.doc.diagnostics = vec![Diagnostic::error(SourceLoc::new(0, 2), "label 'fac' is not defined")];
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 2); // the caret on line 1
    let out = painted(&mut h, &mut panel, vec![]);
    let v = panel.code.view.unwrap();
    let p = theme::palette_ctx(&h.ctx);
    let fill_of_row = |line: usize| {
        let y = v.galley_pos.y + (line as f32 - 0.5) * v.row_h;
        fills(&out).into_iter().rev().find(|(r, _)| r.contains(pos2(v.viewport.center().x, y))).map(|(_, c)| c)
    };
    assert_eq!(fill_of_row(1), Some(p.hi_bg), "the caret line");
    assert_eq!(fill_of_row(2), Some(p.bad_bg), "the error line");
    assert_eq!(fill_of_row(3), Some(p.cur_bg), "the PC line");
    // The PC line's 4 px bar at the gutter's left edge.
    let y3 = v.galley_pos.y + 2.5 * v.row_h;
    assert!(fills(&out).iter().any(|(r, c)| *c == p.cur_bar && r.contains(pos2(v.gutter.left() + 1.0, y3))));
    // Rows are code size × 1.615 tall.
    let code = egui::TextStyle::Monospace.resolve(&h.ctx.global_style()).size;
    assert_eq!(v.row_h, (code * highlight::ROW_FACTOR).round());
    readability::assert_readable(&h.ctx, &out);
}

/// R61: the caret line keeps its tint while the find or go-to field has
/// the focus, and loses it when the focus leaves the editor altogether.
#[test]
fn the_caret_line_stays_tinted_while_the_find_or_goto_field_is_focused() {
    let src = "main:   li $v0, 4
        nop
        nop
";
    for request in [EditorRequest::Find, EditorRequest::GotoLine] {
        let mut h = Harness::new(src);
        let mut panel = EditorPanel::new();
        focus_at(&mut h, &mut panel, src.find("nop").unwrap()); // the caret on line 2
        panel.request(request);
        for _ in 0..3 {
            draw(&mut h, &mut panel, vec![]);
        }
        let focused = h.ctx.memory(|m| m.focused());
        assert!(focused.is_some() && focused != Some(text_id()), "{request:?}: the bar's field has the focus");
        let out = painted(&mut h, &mut panel, vec![]);
        let v = panel.code.view.unwrap();
        let p = theme::palette_ctx(&h.ctx);
        let y = v.galley_pos.y + 1.5 * v.row_h;
        let tinted = fills(&out).into_iter().any(|(r, c)| c == p.hi_bg && r.contains(pos2(v.viewport.center().x, y)));
        assert!(tinted, "{request:?}: the caret line keeps hi_bg");
        // Focus elsewhere: no caret tint.
        h.ctx.memory_mut(|m| m.request_focus(egui::Id::new("elsewhere")));
        draw(&mut h, &mut panel, vec![]);
        let out = painted(&mut h, &mut panel, vec![]);
        let v = panel.code.view.unwrap();
        let y = v.galley_pos.y + 1.5 * v.row_h;
        let tinted = fills(&out).into_iter().any(|(r, c)| c == p.hi_bg && r.contains(pos2(v.viewport.center().x, y)));
        assert!(!tinted, "{request:?}: no tint once the focus is elsewhere");
    }
}

#[test]
fn the_gutter_marks_one_thing_per_row() {
    let mut h = Harness::new(SRC);
    let program = Arc::new(program_for(&[2, 3]));
    h.machine.program = Some(Arc::clone(&program));
    h.machine.status = Status::Ready;
    h.machine.cpu.pc = 0x0040_0004; // line 3
    h.machine.breakpoints.insert(0x0040_0004); // a breakpoint on the PC line wins
    h.breakpoints.disabled_addrs.insert(0x0040_0000); // line 2: a disabled breakpoint
    h.doc.diagnostics = vec![
        Diagnostic::warning(SourceLoc::new(0, 1), "delay"),
        Diagnostic::warning(SourceLoc::new(0, 1), "delay"),
        Diagnostic::error(SourceLoc::new(0, 2), "bad"),
    ];
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    let cx_state = &mut h.t;
    let cx = cx_state.cx();
    let m = panel.collect_markers(&cx);
    assert_eq!(m.diags[&1].len(), 1, "a repeated warning is marked once");
    assert_eq!(gutter::mark_of(&m, 1, false), Some(gutter::Mark::Warning));
    assert_eq!(gutter::mark_of(&m, 2, false), Some(gutter::Mark::DisabledBreakpoint));
    assert_eq!(gutter::mark_of(&m, 3, false), Some(gutter::Mark::Breakpoint));
    assert_eq!(gutter::mark_of(&m, 4, true), None, "no ghost on a line without code");
    let ticks = m.ticks();
    assert_eq!(
        ticks.iter().map(|t| (t.line, t.severity)).collect::<Vec<_>>(),
        vec![(1, Severity::Warning), (2, Severity::Error)]
    );
}

#[test]
fn line_numbers_are_grouped_and_wider_from_1000_lines() {
    let gutter_width = |lines: usize| {
        let mut h = Harness::new(&numbered_lines(lines - 1, "x"));
        let mut panel = EditorPanel::new();
        let out = painted(&mut h, &mut panel, vec![]);
        (panel.code.view.unwrap().gutter.width(), texts(&out))
    };
    let (narrow, _) = gutter_width(999);
    let (wide, shown) = gutter_width(1_000);
    assert!(wide > narrow + 10.0, "{narrow} → {wide}");
    // Scrolled to the top: the first rows of a long file are plain numbers; the last line is grouped.
    assert!(shown.iter().any(|t| t == "1"), "{shown:?}");
    assert_eq!(gutter::number_text(1_000, 1_000), "1,000");
}

#[test]
fn the_ruler_scrolls_and_its_ticks_go_to_their_lines() {
    let mut src = numbered_lines(400, "line");
    src.push_str("bogus\n");
    let mut h = Harness::new(&src);
    h.doc.diagnostics = vec![Diagnostic::error(SourceLoc::new(0, 401), "unknown instruction 'bogus'")];
    let mut panel = EditorPanel::new();
    let id = code_scroll_id(&mut h);
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    let v = panel.code.view.unwrap();
    // The ruler is the strip right of the viewport.
    let ruler_x = v.viewport.right() + 4.0;
    let mid = pos2(ruler_x, v.viewport.center().y);
    click(&mut h, mid, egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    draw(&mut h, &mut panel, vec![]);
    let half = code_scroll_offset(&h, id).y;
    let max = 401.0 * v.row_h - v.viewport.height();
    assert!(half > 0.3 * max && half < 0.7 * max, "a click half way down scrolls half way: {half} of {max}");
    // The error's tick sits at the very end of the track: clicking it goes to line 401.
    let tick = pos2(ruler_x, v.viewport.top() + v.viewport.height() * 400.0 / 401.0 + 1.0);
    click(&mut h, tick, egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.cursor_line_col().map(|(l, _)| l), Some(401));
}

#[test]
fn the_context_menu_offers_the_quick_fix_and_problems() {
    let mut h = misspelt();
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    let m = {
        let cx = h.t.cx();
        panel.collect_markers(&cx)
    };
    assert_eq!(m.fix_on(3).map(|f| f.replacement.as_str()), Some("fact"));
    panel.context = Some(ContextInfo { line: 3, target: None, selection: None });
    let mut shown = Vec::new();
    let ctx = h.ctx.clone();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let mut cx = h.t.cx();
        panel.context_menu(ui, &mut cx, &m, true);
    });
    out.textures_delta.clear();
    shown.extend(texts(&out));
    for item in
        ["Toggle breakpoint on line 3", "Quick fix: change to fact", "Show in Problems", "Toggle comment", "Find…"]
    {
        assert!(shown.iter().any(|t| t == item), "{item:?} in {shown:?}");
    }
}

#[test]
fn the_code_area_is_readable_in_every_theme() {
    use crate::appearance::{self, StyleKey};
    use crate::settings::ThemeChoice;
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let src = "main:   li $v0, 4   # one\n        jal fac   # two\n        nop       # three\n        bne $t0, $t1, main # four\n";
        let mut h = Harness::new(src);
        let defaults = crate::settings::Settings::default();
        appearance::apply(&h.ctx, StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size });
        let program = Arc::new(program_for(&[1, 3, 4]));
        h.machine.program = Some(Arc::clone(&program));
        h.machine.status = Status::Ready;
        h.machine.cpu.pc = 0x0040_0004;
        h.machine.breakpoints.insert(0x0040_0008);
        h.breakpoints.disabled_addrs.insert(0x0040_0000);
        h.doc.diagnostics = vec![
            Diagnostic::error(SourceLoc::new(0, 2), "label 'fac' is not defined - did you mean 'main'?").at_column(13),
            Diagnostic::warning(SourceLoc::new(0, 4), "delay"),
        ];
        let mut panel = EditorPanel::new();
        // The caret in the error span, with the popover open, and the find bar's matches.
        let at = src.find("fac").unwrap() + 1;
        focus_at(&mut h, &mut panel, at);
        for _ in 0..30 {
            draw(&mut h, &mut panel, vec![]);
        }
        assert!(panel.popover.open().is_some(), "{theme:?}");
        let out = painted(&mut h, &mut panel, vec![]);
        readability::assert_readable(&h.ctx, &out);
        panel.request(EditorRequest::Find);
        draw(&mut h, &mut panel, vec![]);
        panel.find.query = "$t".into();
        let out = painted(&mut h, &mut panel, vec![]);
        readability::assert_readable(&h.ctx, &out);
        // The start chooser.
        let mut h = Harness::new("");
        appearance::apply(&h.ctx, StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size });
        h.settings.recent_files = vec![std::env::temp_dir().join("mips_w_editor_missing.asm")];
        let mut panel = EditorPanel::new();
        draw(&mut h, &mut panel, vec![]);
        let out = painted(&mut h, &mut panel, vec![]);
        readability::assert_readable(&h.ctx, &out);
        // Card titles are Sans 700, and Plex Mono in Phosphor like every other text role.
        let (_, font) = painted_text(&out, "Blank program").expect("the first card's title");
        let mono = theme == ThemeChoice::Phosphor;
        let family = crate::wb::text::family(&h.ctx, mono, crate::wb::text::Weight::Bold);
        assert_eq!(font.family, family, "{theme:?}");
    }
}

#[test]
fn the_editors_strings_have_their_glyphs() {
    let h = Harness::new("");
    // Glyph coverage is known once a frame has laid out text (R18).
    let mut out = h.ctx.run_ui(egui::RawInput::default(), |ui| {
        ui.label("x");
    });
    out.textures_delta.clear();
    let strings = [
        "Open file…",
        "Find…",
        "Replace…",
        "Go to line…",
        start::NOT_FOUND,
        &start::examples_line(),
        start::HINT,
        start::DROP_HINT,
        // W-CHROME's strings.
        chrome::FIND_TIP,
        chrome::REPLACE_HINT,
        chrome::LATIN1_TIP,
        chrome::RUNNING_NOTICE,
        chrome::STALE_NOTICE,
        chrome::INCLUDE_READ_ONLY,
        &chrome::include_label("macros.asm", 1),
        &chrome::include_label("macros.asm", 3),
        &chrome::include_notice("macros.asm", "fact.asm", Some(1)),
        &chrome::goto_hint("120", 54).unwrap(),
        &chrome::encoding_notice_text("fact.asm", mips_core::syscalls::TextEncoding::Utf16Le),
        &chrome::lossy_notice_text("notes.asm"),
        "+1 more include \u{25be}",
        "\u{2715} regex: unclosed \u{201c}(\u{201d}",
        "auto-saved draft 10:41 \u{b7} Ctrl+S to save",
        "opened 10:58 \u{b7} CRLF kept \u{b7} saves as UTF-8",
        "1,856 lines \u{b7} 61 KB",
        "Ctrl+/ comment \u{b7} F1 reference",
        "F1 on a label \u{2192} its definition",
        "F1 \u{2192} Reference",
        "\u{2716}",
        messages_popover::NOTE,
        messages_popover::OPEN_ALL,
        "3 | # r\u{FFFD}sum\u{FFFD} of lab 2",
    ];
    for s in strings {
        let missing: Vec<char> = crate::wb::text::missing_glyphs(&h.ctx, &egui::FontFamily::Proportional, s)
            .into_iter()
            .filter(|&c| crate::wb::icons::glyph_icon(c).is_none())
            .collect();
        assert!(missing.is_empty(), "{s:?} lacks {missing:?}");
    }
}

// ---------------------------------------------------------------- W-CHROME

/// Where a frame painted the text `text` (its first shape whose text
/// contains it), for clicks.
fn text_rect(output: &egui::FullOutput, text: &str) -> Option<Rect> {
    fn walk(shape: &egui::Shape, text: &str, out: &mut Option<Rect>) {
        match shape {
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, text, out)),
            egui::Shape::Text(t) if out.is_none() && t.galley.text().contains(text) => {
                *out = Some(t.galley.rect.translate(t.pos.to_vec2()));
            }
            _ => {}
        }
    }
    let mut out = None;
    for c in &output.shapes {
        walk(&c.shape, text, &mut out);
    }
    out
}

/// The include file `macros.asm` on disk, listed as the document's
/// included file 1 (as an as-you-type check reports it).
fn with_include(h: &mut Harness, name: &str, text: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("mips_w_chrome_tests").join(name.replace('.', "_"));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("macros.asm");
    std::fs::write(&path, text).unwrap();
    h.doc.live.files = vec![
        SourceFile { name: "main.asm".into(), path: Some(dir.join("main.asm")) },
        SourceFile { name: "macros.asm".into(), path: Some(path.clone()) },
    ];
    path
}

const INCLUDED: &str = ".macro print_int(%r)\n    move $a0, %r\n    li   $v0, 1\n    syscall\n.end_macro\n";

#[test]
fn file_tabs_list_the_includes_and_the_save_note() {
    let mut h = Harness::new(".include \"macros.asm\"\nmain: nop\n");
    with_include(&mut h, "tabs", INCLUDED);
    let mut panel = EditorPanel::new();
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    for text in ["main.asm", "macros.asm \u{b7} included, read-only", "not saved yet"] {
        assert!(shown.iter().any(|t| t == text), "{text:?} in {shown:?}");
    }
    // Labels: shortened from the third include on.
    assert_eq!(chrome::include_label("a.asm", 2), "a.asm \u{b7} included, read-only");
    assert_eq!(chrome::include_label("a.asm", 3), "a.asm \u{b7} read-only");
    // The tab of an example or a never-saved file is named after the build.
    let doc = Document::new("nop".into(), None);
    assert_eq!(chrome::main_name(&doc), "untitled.asm");
    assert_eq!(chrome::main_name(&h.doc), "main.asm");
    // Narrow panes put the includes that do not fit in a menu.
    let mut h = Harness::new("nop\n");
    let dir = std::env::temp_dir().join("mips_w_chrome_tests").join("many");
    std::fs::create_dir_all(&dir).unwrap();
    h.doc.live.files = std::iter::once(SourceFile { name: "main.asm".into(), path: None })
        .chain((1..=6).map(|i| SourceFile {
            name: format!("a_rather_long_include_name_{i}.asm"),
            path: Some(dir.join(format!("{i}.asm"))),
        }))
        .collect();
    let mut panel = EditorPanel::new();
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    assert!(shown.iter().any(|t| t.starts_with('+') && t.contains("more include")), "{shown:?}");
}

#[test]
fn save_note_variants() {
    let now = std::time::SystemTime::now();
    let mut doc = Document::new("a\nb\n".into(), None);
    assert_eq!(chrome::save_note(&doc, now), "not saved yet");
    doc.path = Some("fact.asm".into());
    doc.mark_saved(now);
    assert!(chrome::save_note(&doc, now).starts_with("saved "), "{}", chrome::save_note(&doc, now));
    doc.text = "a\nB\n".into();
    doc.mark_edited();
    assert_eq!(chrome::save_note(&doc, now), "1 unsaved edit");
    doc.text = "A\nb\nc\nd\nB\n".into();
    doc.mark_edited();
    assert!(chrome::save_note(&doc, now).ends_with(" unsaved edits"), "{}", chrome::save_note(&doc, now));
    doc.draft_saved_at = Some(now);
    let note = chrome::save_note(&doc, now);
    assert!(note.starts_with("auto-saved draft ") && note.ends_with(" \u{b7} Ctrl+S to save"), "{note}");
    // Opened from UTF-16 with CRLF, not edited since.
    let mut doc = Document::new("nop\n".into(), Some("fact.asm".into()));
    doc.encoding = mips_core::syscalls::TextEncoding::Utf16Le;
    doc.crlf = true;
    doc.opened_at = Some(now);
    doc.mark_saved(now);
    let note = chrome::save_note(&doc, now);
    assert!(note.starts_with("opened ") && note.ends_with(" \u{b7} CRLF kept \u{b7} saves as UTF-8"), "{note}");
    // A clean draft that only the session saved.
    let mut doc = Document::new("nop\n".into(), Some("fact.asm".into()));
    doc.draft_saved_at = Some(now);
    assert!(chrome::save_note(&doc, now).starts_with("auto-saved "));
}

#[test]
fn a_bad_regex_shows_its_reason_in_the_counter() {
    let mut h = Harness::new("msort:  addiu $sp, $sp, -16\n        jal msort\n");
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 0);
    draw(&mut h, &mut panel, vec![key(Key::F, Modifiers::COMMAND)]);
    panel.find.query = "msort(".into();
    panel.find.opts.regex = true;
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    assert_eq!(panel.find.error.as_deref(), Some("unclosed \u{201c}(\u{201d}"));
    assert!(panel.find.matches.is_empty());
    assert!(shown.iter().any(|t| t.ends_with("regex: unclosed \u{201c}(\u{201d}")), "{shown:?}");
    // A valid pattern finds both, case-insensitively unless Aa is on.
    panel.find.query = "MSORT\\b".into();
    draw(&mut h, &mut panel, vec![]);
    assert_eq!((panel.find.error.as_ref(), panel.find.matches.len()), (None, 2));
    panel.find.opts.match_case = true;
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    assert!(panel.find.matches.is_empty());
    assert!(shown.iter().any(|t| t == "No results"), "{shown:?}");
    // Replace all with a regex is one undo step, and the replacement is literal.
    panel.find.opts.match_case = false;
    panel.find.query = "\\$sp".into();
    panel.find.replacement = "$fp".into();
    draw(&mut h, &mut panel, vec![]);
    h.frame(vec![], |ui, cx| {
        let ctx = ui.ctx().clone();
        panel.replace_all(&ctx, cx, 0.0);
    });
    assert_eq!(h.doc.text, "msort:  addiu $fp, $fp, -16\n        jal msort\n");
    panel.request(EditorRequest::Undo);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(h.doc.text, "msort:  addiu $sp, $sp, -16\n        jal msort\n");
}

#[test]
fn the_replace_field_is_always_there_and_ctrl_h_focuses_it() {
    let mut h = Harness::new("li $v0, 4\nli $v0, 5\n");
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 0);
    draw(&mut h, &mut panel, vec![key(Key::F, Modifiers::COMMAND)]);
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    assert_eq!(h.ctx.memory(|m| m.focused()), Some(find_id()), "Ctrl+F focuses Find");
    // The tip shows when the bar is wide enough (1000 px here), the fields
    // shrinking a little for it if need be.
    for text in ["Find", "Replace", chrome::REPLACE_HINT, "All", chrome::FIND_TIP] {
        assert!(shown.iter().any(|t| t == text), "{text:?} in {shown:?}");
    }
    draw(&mut h, &mut panel, vec![key(Key::H, Modifiers::COMMAND)]);
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.bar, Bar::Find { replace: true });
    assert_eq!(h.ctx.memory(|m| m.focused()), Some(replace_id()), "Ctrl+H focuses Replace");
    // Typing goes into the replace field; Enter there replaces the current match.
    panel.find.query = "$v0".into();
    draw(&mut h, &mut panel, vec![egui::Event::Text("$a0".into())]);
    assert_eq!(panel.find.replacement, "$a0");
    draw(&mut h, &mut panel, vec![key(Key::Enter, Modifiers::NONE)]);
    assert_eq!(h.doc.text, "li $a0, 4\nli $v0, 5\n");
}

#[test]
fn an_include_tab_shows_the_file_read_only_and_switching_back_keeps_the_view() {
    let mut h = Harness::new(&format!(".include \"macros.asm\"\n{}", numbered_lines(200, "line")));
    with_include(&mut h, "view", INCLUDED);
    let mut panel = EditorPanel::new();
    // The document's caret and scroll position.
    focus_at(&mut h, &mut panel, 2000);
    panel.pending_scroll = Some(PendingScroll { line: 150, cols: None, center: true });
    // Let the scroll animation finish.
    for _ in 0..40 {
        draw(&mut h, &mut panel, vec![]);
    }
    let caret_before = caret(&h);
    let scroll_id = panel.code.view.unwrap().scroll_id;
    let offset_before = code_scroll_offset(&h, scroll_id);
    assert!(offset_before.y > 0.0, "scrolled to the caret");
    // Click the include tab.
    let out = painted(&mut h, &mut panel, vec![]);
    let tab = text_rect(&out, "macros.asm \u{b7} included").expect("the include tab");
    click(&mut h, tab.center(), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.chrome.view, chrome::View::Include("macros.asm".into()));
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    let notice = chrome::include_notice("macros.asm", "main.asm", Some(1));
    for text in [notice.as_str(), "Open macros.asm", "Back to main.asm", ".end_macro"] {
        assert!(shown.iter().any(|t| t.contains(text)), "{text:?} in {shown:?}");
    }
    // Read-only: typing changes nothing, and Replace is off.
    let text_before = h.doc.text.clone();
    draw(&mut h, &mut panel, vec![egui::Event::Text("x".into())]);
    assert_eq!(h.doc.text, text_before);
    // The find bar works over the included file.
    panel.request(EditorRequest::Find);
    draw(&mut h, &mut panel, vec![]);
    panel.find.query = "$a0".into();
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.find.matches.len(), 1, "one $a0 in macros.asm");
    panel.find.replacement = "$t0".into();
    h.frame(vec![], |ui, cx| {
        let ctx = ui.ctx().clone();
        panel.replace_all(&ctx, cx, 0.0);
    });
    assert_eq!(h.doc.text, text_before, "no replacing in an included file");
    panel.step_match(true);
    assert_eq!(panel.chrome.scrolls["macros.asm"].caret_line, Some(2), "the match's line");
    assert_eq!(panel.chrome.scroll_to, Some(2), "scrolled to it");
    draw(&mut h, &mut panel, vec![key(Key::Escape, Modifiers::NONE)]);
    // Back to the document: its caret and scroll offset are as they were.
    let out = painted(&mut h, &mut panel, vec![]);
    let main = text_rect(&out, "main.asm").expect("the main tab");
    click(&mut h, main.center(), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    for _ in 0..40 {
        draw(&mut h, &mut panel, vec![]);
    }
    assert_eq!(panel.chrome.view, chrome::View::Main);
    assert_eq!(caret(&h), caret_before);
    assert_eq!(code_scroll_offset(&h, scroll_id), offset_before);
    // GotoSource into the include (nav.editor_line, file 1) opens its tab at the line.
    h.nav.editor_line = Some(SourceLoc::new(1, 4));
    draw(&mut h, &mut panel, vec![]);
    assert_eq!(panel.chrome.view, chrome::View::Include("macros.asm".into()));
    assert_eq!(panel.chrome.scrolls["macros.asm"].caret_line, Some(4));
    let shown = texts(&painted(&mut h, &mut panel, vec![]));
    assert!(shown.iter().any(|t| t == "Ln 4, Col 1"), "the footer shows the include's line: {shown:?}");
    // `Back to main.asm` returns.
    let out = painted(&mut h, &mut panel, vec![]);
    let back = text_rect(&out, "Back to main.asm").expect("the notice's action");
    click(&mut h, back.center(), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.chrome.view, chrome::View::Main);
    assert_eq!(chrome::include_line(&h.doc.text, "macros.asm"), Some(1));
}

#[test]
fn the_footer_counts_problems_and_shows_file_facts() {
    let mut src = numbered_lines(1_200, "x");
    src.push_str("msg: .asciiz \"caf\u{e9}\"   # \u{e9} in a comment does not count\n");
    let mut h = Harness::new(&src);
    h.doc.path = Some("big.asm".into());
    h.doc.crlf = true;
    h.doc.diagnostics = vec![
        Diagnostic::error(SourceLoc::new(0, 2), "bad"),
        Diagnostic::warning(SourceLoc::new(0, 3), "meh"),
        Diagnostic::warning(SourceLoc::new(0, 4), "meh"),
    ];
    let mut panel = EditorPanel::new();
    let out = painted(&mut h, &mut panel, vec![]);
    let shown = texts(&out);
    for text in ["Ln 1, Col 1", "MIPS32 assembly", "Tab = 4 spaces", "CRLF line endings", chrome::LATIN1] {
        assert!(shown.iter().any(|t| t == text), "{text:?} in {shown:?}");
    }
    assert!(shown.iter().any(|t| t.starts_with("1,201 lines \u{b7} ") && t.ends_with(" KB")), "{shown:?}");
    assert!(shown.iter().any(|t| t == "1 error") && shown.iter().any(|t| t == "2 warnings"), "{shown:?}");
    let errors = text_rect(&out, "1 error").unwrap();
    click(&mut h, errors.center(), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.actions, vec![Action::Focus(Tab::Problems)]);
    assert!(chrome::has_latin1("s: .ascii \"na\u{ef}ve\""));
    assert!(!chrome::has_latin1("# caf\u{e9}\nli $t0, 1"));
    assert!(!chrome::has_latin1("s: .ascii \"plain\" # caf\u{e9}"));
}

#[test]
fn hovering_a_token_shows_the_card_and_the_hints() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    let li = text_pos(&panel, 2, 5);
    draw(&mut h, &mut panel, vec![egui::Event::PointerMoved(li)]);
    assert_eq!(panel.status_hint().as_deref(), Some("HOVER FOR HELP \u{b7} F1 OPENS THE REFERENCE"));
    assert!(h.ctx.memory(|m| m.area_rect(hover::card_id())).is_none(), "not before the tooltip delay");
    for _ in 0..40 {
        draw(&mut h, &mut panel, vec![]);
    }
    let out = painted(&mut h, &mut panel, vec![]);
    let shown = texts(&out);
    assert!(shown.iter().any(|t| t == "pointer on li"), "{shown:?}");
    assert!(shown.iter().any(|t| t == "F1 \u{2192} Reference" || t.starts_with("F1 ")), "{shown:?}");
    let card = h.ctx.memory(|m| m.area_rect(hover::card_id())).expect("the hover card");
    assert!(card.top() > li.y, "below the token: {card:?}");
    // Away from the code: no card, no hint.
    draw(&mut h, &mut panel, vec![egui::Event::PointerGone]);
    assert_eq!(panel.status_hint(), None);
}

/// A log with file entries and others, for the Messages popover.
fn popover_log(h: &mut Harness) {
    use crate::panels::log::{LogKind, LogSource};
    h.log.push(LogKind::Info, "Welcome! Press F3 to assemble.");
    for i in 1..=7 {
        h.log.push_from(
            LogSource::File,
            LogKind::Info,
            format!("Opened file{i}.asm ({i} lines). Press F3 to assemble it."),
        );
    }
    h.log.push_from(LogSource::Assemble, LogKind::Error, "Assembly failed with 1 error.");
    h.log.push_from(LogSource::File, LogKind::Warning, "notes.asm contains bytes that are not valid UTF-8 text.");
    h.log.push_at(LogKind::Error, "main.asm:2: unknown instruction", SourceLoc::new(0, 2));
    if let Some(last) = h.log.entries.last_mut() {
        last.source = LogSource::File;
    }
}

#[test]
fn the_messages_popover_opens_from_nav_shows_file_entries_and_closes_on_esc() {
    let mut h = Harness::new(SRC);
    popover_log(&mut h);
    let rows: Vec<&str> = messages_popover::entries(&h.log).iter().map(|e| e.text.as_str()).collect();
    assert_eq!(rows.len(), messages_popover::MAX_ROWS);
    assert_eq!(rows.first().copied(), Some("Opened file4.asm (4 lines). Press F3 to assemble it."), "{rows:?}");
    assert!(!rows.iter().any(|r| r.contains("Welcome") || r.contains("Assembly failed")), "File entries only");
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    assert!(!panel.messages.is_open());
    h.nav.open_messages_popover = true;
    let out = painted(&mut h, &mut panel, vec![]);
    assert!(!h.nav.open_messages_popover, "consumed");
    assert!(panel.messages.is_open());
    let shown = texts(&out);
    for text in
        [messages_popover::NOTE, messages_popover::OPEN_ALL, "Opened file7.asm (7 lines). Press F3 to assemble it."]
    {
        assert!(shown.iter().any(|t| t == text), "{text:?} in {shown:?}");
    }
    assert!(shown.iter().any(|t| t.contains("2 | ") && t.contains("li $v0, 4")), "the code line: {shown:?}");
    assert!(!shown.iter().any(|t| t.contains("Assembly failed")), "{shown:?}");
    // Esc closes it.
    draw(&mut h, &mut panel, vec![key(Key::Escape, Modifiers::NONE)]);
    assert!(!panel.messages.is_open());
    // `Open all messages` focuses the Messages tab; a click outside closes.
    h.nav.open_messages_popover = true;
    draw(&mut h, &mut panel, vec![]);
    let out = painted(&mut h, &mut panel, vec![]);
    let link = text_rect(&out, messages_popover::OPEN_ALL).expect("the link");
    click(&mut h, link.center(), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.actions, vec![Action::Focus(Tab::Messages)]);
    assert!(!panel.messages.is_open());
    h.nav.open_messages_popover = true;
    draw(&mut h, &mut panel, vec![]);
    click(&mut h, pos2(5.0, 5.0), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    assert!(!panel.messages.is_open(), "a click outside closes it");
    // Without file entries, the newest of any source.
    let mut log = crate::panels::log::MessageLog::default();
    log.push(crate::panels::log::LogKind::Info, "one");
    log.push(crate::panels::log::LogKind::Info, "two");
    assert_eq!(messages_popover::entries(&log).len(), 2);
}

#[test]
fn the_chrome_is_readable_in_every_theme() {
    use crate::appearance::{self, StyleKey};
    use crate::settings::ThemeChoice;
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = Harness::new(".include \"macros.asm\"\nmain:   li $v0, 4\n        jal fac\n");
        let defaults = crate::settings::Settings::default();
        appearance::apply(&h.ctx, StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size });
        with_include(&mut h, &format!("themes_{theme:?}"), INCLUDED);
        h.doc.path = Some("main.asm".into());
        h.doc.encoding = mips_core::syscalls::TextEncoding::Utf16Le;
        h.doc.crlf = true;
        h.doc.dirty = true;
        h.doc.diagnostics = vec![Diagnostic::error(SourceLoc::new(0, 3), "label 'fac' is not defined")];
        h.run.running = true;
        popover_log(&mut h);
        let mut panel = EditorPanel::new();
        panel.notice = Some(("fact is a label defined on line 30.".into(), 1.0e9));
        panel.request(EditorRequest::Find);
        draw(&mut h, &mut panel, vec![]);
        panel.find.query = "($".into();
        panel.find.opts.regex = true;
        h.nav.open_messages_popover = true;
        draw(&mut h, &mut panel, vec![]);
        let out = painted(&mut h, &mut panel, vec![]);
        let shown = texts(&out);
        assert!(shown.iter().any(|t| t == chrome::RUNNING_NOTICE), "{theme:?}: {shown:?}");
        assert!(shown.iter().any(|t| t == messages_popover::NOTE), "{theme:?}");
        readability::assert_readable(&h.ctx, &out);
        // The go-to bar with its hint, the include view.
        h.run.running = false;
        panel.messages.close();
        panel.request(EditorRequest::GotoLine);
        draw(&mut h, &mut panel, vec![]);
        panel.goto_text = "99".into();
        h.nav.editor_line = Some(SourceLoc::new(1, 2));
        draw(&mut h, &mut panel, vec![]);
        let out = painted(&mut h, &mut panel, vec![]);
        assert_eq!(panel.chrome.view, chrome::View::Include("macros.asm".into()), "{theme:?}");
        readability::assert_readable(&h.ctx, &out);
    }
}

/// Shots of the code area (PLAN §0 rule 14), written to `target/shots/w_editor/`:
/// `1-wb/WbWrite.png` (editing: error line, warning, caret line, error
/// popover; and with the find bar's matches), `3-states/WbWriteEmpty.png`
/// (start chooser), `3-states/WbWriteLarge.png` (1,856 lines: grouped
/// numbers, long-line arrows, overview ruler), `4-more/WbWriteNavigate.png`
/// (gutter ghost dot and tooltip) and `4-more/WbWriteHover.png` (hovered
/// token), in Light, and WbWrite / WbWriteEmpty in Dark and Phosphor too.
mod shots {
    use super::*;
    use crate::app::MipsApp;
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};

    /// fact.asm as the Write boards show it, in their columns (label 10,
    /// mnemonic 8, operands 33 characters), with the boards' two mistakes:
    /// `jal fac` (line 24) and the delay-slot warning of `beq` (line 34).
    pub(super) fn board_fact() -> String {
        let rows: [(&str, &str, &str, &str); 54] = [
            ("", "#", "fact.asm - recursive factorial", ""),
            ("", ".data", "", ""),
            ("s_title:", ".asciiz", "\"Recursive factorial\\n\"", ""),
            ("s_bang:", ".asciiz", "\"! = \"", ""),
            ("s_limit:", ".asciiz", "\"13! does not fit in 32 bits\\n\"", ""),
            ("results:", ".word", "1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0", "# 13 words"),
            ("pi:", ".float", "3.1415927", ""),
            ("buffer:", ".space", "64", ""),
            ("", "", "", ""),
            ("", ".text", "", ""),
            ("", ".globl", "main", ""),
            ("main:", "la", "$a0, s_title", "# print the title"),
            ("", "li", "$v0, 4", ""),
            ("", "syscall", "", ""),
            ("ask:", "li", "$v0, 5", "# read_int → $v0"),
            ("", "syscall", "", ""),
            ("", "move", "$s0, $v0", "# n"),
            ("", "slti", "$t1, $s0, 13", "# 13! overflows"),
            ("", "beq", "$t1, $zero, too_big", ""),
            ("", "move", "$a0, $s0", "# print n"),
            ("", "li", "$v0, 1", ""),
            ("", "syscall", "", ""),
            ("", "move", "$a0, $s0", "# argument"),
            ("", "jal", "fac", "# v0 = fact(n)"),
            ("", "move", "$s1, $v0", ""),
            ("", "j", "print", ""),
            ("", "", "", ""),
            ("", "", "", "# int fact(int n)"),
            ("", "", "", "#   returns n! in $v0"),
            ("fact:", "addi", "$sp, $sp, -8", "# push frame"),
            ("", "sw", "$ra, 4($sp)", ""),
            ("", "sw", "$a0, 0($sp)", ""),
            ("", "slti", "$t0, $a0, 2", "# n < 2 ?"),
            ("", "beq", "$t0, $zero, recurse", ""),
            ("", "li", "$v0, 1", "# base case"),
            ("", "addi", "$sp, $sp, 8", ""),
            ("", "jr", "$ra", ""),
            ("recurse:", "addi", "$a0, $a0, -1", ""),
            ("", "jal", "fact", "# fact(n-1)"),
            ("", "lw", "$a0, 0($sp)", "# restore n"),
            ("", "lw", "$ra, 4($sp)", ""),
            ("", "mul", "$v0, $a0, $v0", ""),
            ("", "addi", "$sp, $sp, 8", ""),
            ("", "jr", "$ra", ""),
            ("too_big:", "la", "$a0, s_limit", ""),
            ("", "li", "$v0, 4", ""),
            ("", "syscall", "", ""),
            ("", "j", "done", ""),
            ("print:", "li", "$v0, 1", ""),
            ("", "move", "$a0, $s1", ""),
            ("", "syscall", "", ""),
            ("", "j", "ask", ""),
            ("done:", "li", "$v0, 10", ""),
            ("", "syscall", "", ""),
        ];
        let mut out = String::new();
        for (label, mn, ops, comment) in rows {
            let line = if mn == "#" {
                format!("# {ops}")
            } else if mn.is_empty() && ops.is_empty() {
                if comment.is_empty() { String::new() } else { format!("{:51}{comment}", "") }
            } else if comment.is_empty() {
                format!("{label:10}{mn:8}{ops}")
            } else {
                format!("{label:10}{mn:8}{ops:33}{comment}")
            };
            out.push_str(line.trim_end());
            out.push('\n');
        }
        out
    }

    /// A long program like WbWriteLarge's: about 1,856 lines with a typo
    /// every few dozen lines, long names and long comments.
    fn large_program() -> String {
        let mut out = String::from(
            ".data\ninput_array_of_unsorted_student_scores_for_lab7: .space 400\n.text\n.globl main\nmain:\n",
        );
        let mut n = 0;
        while out.lines().count() < 1_850 {
            n += 1;
            let rule = "─".repeat(80);
            out.push_str(&format!("# {rule} block {n}\n"));
            out.push_str(&format!(
                "msort{n}:  addiu   $sp, $sp, -16                     # msort(lo = $a0, hi = $a1) - sorts input_array_of_unsorted_student_scores_for_lab7[lo..hi] in place\n"
            ));
            out.push_str("          sw      $ra, 12($sp)\n");
            out.push_str("          sw      $a0, 8($sp)\n");
            out.push_str(&format!(
                "          bge     $a0, $a1, done{n}                 # one element is already sorted\n"
            ));
            out.push_str("          lw      $t0, input_array_of_unsorted_student_scores_for_lab7($t1)   # a[i]\n");
            out.push_str("          slt     $t4, $t2, $t0                     # is a[j] < a[i]? if so take from the right half, otherwise from the left half\n");
            if n % 3 == 0 {
                out.push_str("          lwz     $t1, 4($a0)                       # PowerPC habit\n");
            }
            out.push_str(&format!("done{n}:   lw      $ra, 12($sp)\n"));
            out.push_str("          addiu   $sp, $sp, 16\n          jr      $ra\n\n");
        }
        out.push_str("          li      $v0, 10\n          syscall\n");
        out
    }

    /// Put `text` into the editor as an edit and wait for the live check of it.
    fn edit_and_check(shot: &mut Shot, text: &str) {
        let text = text.to_string();
        shot.app(move |app| {
            app.doc.text = text;
            app.doc.mark_edited();
        });
        for _ in 0..600 {
            let mut done = false;
            shot.app(|app| done = app.doc.live_checked_at().is_some() && app.doc.live.revision == app.doc.revision);
            if done {
                return;
            }
            shot.frames(1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the live check did not finish");
    }

    /// Put the caret at byte `at` of the text and give the editor the focus.
    fn caret(shot: &mut Shot, at: usize) {
        shot.app(|app| {
            let at = app.doc.text[..at].chars().count();
            app.panels.editor.pending_selection = Some(Selection::caret(at));
            app.panels.editor.reveal_caret(&app.doc.text.clone(), Selection::caret(at));
            app.panels.editor.focus_editor = true;
        });
        shot.frames(2);
    }

    fn view(shot: &mut Shot) -> super::super::code_area::ViewInfo {
        let mut v = None;
        shot.app(|app| v = app.panels.editor.code.view);
        v.expect("code drawn")
    }

    /// Scroll the code down just far enough that 1-based `line` is the last one shown.
    fn scroll_to(shot: &mut Shot, line: usize) {
        shot.app(|app| {
            app.panels.editor.pending_scroll = Some(PendingScroll { line: line - 1, cols: None, center: false });
        });
        shot.frames(6);
    }

    fn summary(app: &MipsApp) -> String {
        let p = app.doc.problems();
        let mut out = format!("{} errors, {} warnings\n", p.errors, p.warnings);
        for pr in p.problems.iter().take(12) {
            out += &format!("  {:?} line {}: {}\n", pr.severity, pr.loc.line, pr.text);
        }
        out
    }

    fn theme(shot: &mut Shot, t: ThemeChoice) {
        shot.app(|app| app.settings.set_theme_choice(t));
    }

    const THEMES: [(ThemeChoice, &str); 3] =
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_editor_ --test-threads=1`"]
    fn shots_w_editor_write() {
        let dir = out_dir("w_editor");
        let src = board_fact();
        for (t, name) in THEMES {
            let mut shot = Shot::new(1440.0, 900.0);
            theme(&mut shot, t);
            shot.example("factorial.asm");
            edit_and_check(&mut shot, &src);
            let mut text = String::new();
            shot.app(|app| text = summary(app));
            println!("WbWrite ({name}):\n{text}");
            // The caret inside `fac` on line 24, then 400 ms without keys: the error popover.
            let at = src.find("jal     fac").unwrap() + "jal     fa".len();
            caret(&mut shot, at);
            shot.frames(40);
            shot.app(|app| assert!(app.panels.editor.popover.open().is_some(), "the error popover is open"));
            shot.save(dir.join(format!("write_popover_{name}.png")));
            // The caret on line 40 (the board's caret line).
            let at = src.find("lw      $a0, 0($sp)").unwrap() + 11;
            caret(&mut shot, at);
            scroll_to(&mut shot, 40);
            shot.save(dir.join(format!("write_caret_{name}.png")));
        }
        // The find bar's matches (the bar itself is W-CHROME's).
        let mut shot = Shot::new(1440.0, 900.0);
        theme(&mut shot, ThemeChoice::Light);
        shot.example("factorial.asm");
        edit_and_check(&mut shot, &src);
        shot.app(|app| app.panels.editor.request(EditorRequest::Find));
        shot.frames(2);
        shot.app(|app| app.panels.editor.find.query = "$sp".into());
        shot.frames(3);
        // Scroll to the first match, so the matches are in view.
        shot.app(|app| app.panels.editor.reveal_match(0));
        shot.frames(3);
        shot.save(dir.join("write_find_light.png"));
    }

    /// The PC line in the editor (SysDesign* code line states): factorial,
    /// assembled and stepped, seen from the Write stage, with a breakpoint.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_editor_ --test-threads=1`"]
    fn shots_w_editor_pc_line() {
        let dir = out_dir("w_editor");
        for (t, name) in THEMES {
            let mut shot = Shot::new(1440.0, 900.0);
            theme(&mut shot, t);
            shot.example("factorial.asm").key(egui::Key::F3, Modifiers::NONE);
            for _ in 0..12 {
                shot.key(egui::Key::F7, Modifiers::NONE);
            }
            shot.app(|app| {
                app.workbench.switch(crate::workbench::Stage::Write);
                let pc_line = app.machine.source_loc_at_pc().map(|l| l.line);
                println!("PC line {pc_line:?}");
            });
            shot.frames(4);
            shot.save(dir.join(format!("pc_line_{name}.png")));
        }
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_editor_ --test-threads=1`"]
    fn shots_w_editor_empty() {
        let dir = out_dir("w_editor");
        let files = std::env::temp_dir().join("mips_w_editor_shots");
        std::fs::create_dir_all(&files).unwrap();
        for name in ["fact.asm", "sorting_lab.asm", "assignment_3_final_FINAL_v2 (1).asm"] {
            std::fs::write(files.join(name), "nop\n").unwrap();
        }
        let recent = vec![
            files.join("fact.asm"),
            files.join("sorting_lab.asm"),
            files.join("lab2.asm"),
            files.join("assignment_3_final_FINAL_v2 (1).asm"),
        ];
        for (t, name) in THEMES {
            let mut shot = Shot::new(1440.0, 900.0);
            theme(&mut shot, t);
            let recent = recent.clone();
            shot.app(move |app| app.settings.recent_files = recent);
            shot.app(|app| app.actions.push(Action::NewFile));
            shot.frames(3);
            shot.app(|app| assert!(app.doc.text.is_empty(), "File ▸ New is empty"));
            shot.save(dir.join(format!("empty_{name}.png")));
        }
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_editor_ --test-threads=1`"]
    fn shots_w_editor_large() {
        let dir = out_dir("w_editor");
        let src = large_program();
        let mut shot = Shot::new(1440.0, 900.0);
        theme(&mut shot, ThemeChoice::Light);
        shot.example("factorial.asm");
        edit_and_check(&mut shot, &src);
        shot.app(|app| {
            let first = summary(app).lines().next().unwrap_or("").to_string();
            println!("WbWriteLarge: {} lines, {first}", app.doc.text.lines().count());
            app.nav.editor_line = Some(SourceLoc::new(0, 1_213));
        });
        shot.frames(4);
        shot.save(dir.join("large_light.png"));
        theme(&mut shot, ThemeChoice::Dark);
        shot.frames(3);
        shot.save(dir.join("large_dark.png"));
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_editor_ --test-threads=1`"]
    fn shots_w_editor_navigate_and_hover() {
        let dir = out_dir("w_editor");
        let src = board_fact();
        let mut shot = Shot::new(1440.0, 900.0);
        theme(&mut shot, ThemeChoice::Light);
        shot.example("factorial.asm");
        edit_and_check(&mut shot, &src);
        // The caret on line 30, and lines up to 40 in view, as on the board.
        let at = src.find("fact:").unwrap();
        caret(&mut shot, at);
        scroll_to(&mut shot, 40);
        // The gutter ghost dot and tooltip on line 35.
        let v = view(&mut shot);
        let ghost = pos2(v.gutter.left() + 9.0, v.galley_pos.y + 34.5 * v.row_h);
        shot.hover(ghost).frames(30);
        shot.save(dir.join("navigate_light.png"));
        // The hovered `lw` of line 40 and its help.
        let lw = pos2(v.galley_pos.x + 11.0 * v.char_w, v.galley_pos.y + 39.5 * v.row_h);
        shot.hover(lw).frames(30);
        shot.save(dir.join("hover_light.png"));
        theme(&mut shot, ThemeChoice::Phosphor);
        shot.frames(3).hover(lw).frames(30);
        shot.save(dir.join("hover_phosphor.png"));
    }

    // ---------------------------------------------------------------- W-CHROME shots
    //
    // The editor chrome on the Write boards (PLAN §0 rule 14), written to
    // `target/shots/w_chrome/`: `1-wb/WbWrite.png` (file tabs with an
    // include, save note, find bar, footer; Light, Dark, Phosphor and at
    // 1024 px), `3-states/WbWriteLarge.png` (3 tabs + `+1 more include ▾`,
    // regex error, Latin-1), `4-more/WbWriteEncoding.png` (converted-encoding
    // notice, CRLF, the Messages popover), `4-more/WbWriteNavigate.png`
    // (go-to bar with the past-the-end hint, F1 notice), `4-more/WbWriteHover.png`
    // (the hover card in the real editor), `3-states/WbWriteEmpty.png`
    // (untitled tab, `not saved yet`) and an include tab shown read-only.
    // Toasts are dismissed before each capture (R45).

    /// A folder of its own for one shot's files.
    fn shot_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join("mips_w_chrome_shots").join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// fact.asm with `.include "macros.asm"` on line 1 (WbWriteEncoding's head).
    fn fact_with_include() -> String {
        let src = board_fact();
        let rest = src.split_once('\n').map_or("", |(_, rest)| rest);
        format!("{:10}{:9}{:32}# print_int, print_str\n{rest}", "", ".include", "\"macros.asm\"")
    }

    const MACROS: &str = ".macro print_int(%r)\n    move $a0, %r\n    li   $v0, 1\n    syscall\n.end_macro\n\n.macro print_str(%s)\n    la   $a0, %s\n    li   $v0, 4\n    syscall\n.end_macro\n";

    /// Open `path` the way File ▸ Open does.
    fn open(shot: &mut Shot, path: &std::path::Path) {
        let path = path.to_path_buf();
        shot.app(move |app| app.shell.commands.push(crate::commands::Command::Act(Action::OpenPath(path))));
        shot.frames(3);
    }

    /// Dismiss every toast (R45).
    fn no_toasts(shot: &mut Shot) {
        shot.app(|app| {
            let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|t| t.id).collect();
            for id in ids {
                app.shell.notifier.dismiss(id);
            }
        });
        shot.frames(2);
    }

    /// Wait for the as-you-type check of the current text.
    fn checked(shot: &mut Shot) {
        for _ in 0..600 {
            let mut done = false;
            shot.app(|app| done = app.doc.live_checked_at().is_some() && app.doc.live.revision == app.doc.revision);
            if done {
                return;
            }
            shot.frames(1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the live check did not finish");
    }

    /// fact.asm with an include, opened from disk, then edited with the
    /// boards' two mistakes, an auto-saved draft and the caret on line 40.
    fn write_scene(shot: &mut Shot, t: ThemeChoice) {
        theme(shot, t);
        let dir = shot_dir("write");
        std::fs::write(dir.join("macros.asm"), MACROS).unwrap();
        let src = fact_with_include();
        std::fs::write(dir.join("fact.asm"), src.replace("jal     fac ", "jal     fact")).unwrap();
        open(shot, &dir.join("fact.asm"));
        edit_and_check(shot, &src);
        shot.app(|app| app.doc.draft_saved_at = Some(std::time::SystemTime::now()));
        let at = src.find("lw      $a0, 0($sp)").unwrap() + 11;
        caret(shot, at);
        scroll_to(shot, 40);
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_chrome_ --test-threads=1`"]
    fn shots_w_chrome_write() {
        let out = out_dir("w_chrome");
        for (t, name) in THEMES {
            let mut shot = Shot::new(1440.0, 900.0);
            write_scene(&mut shot, t);
            shot.app(|app| app.panels.editor.request(EditorRequest::Find));
            shot.frames(2);
            shot.app(|app| app.panels.editor.find.query = "$sp".into());
            shot.frames(3);
            no_toasts(&mut shot);
            shot.save(out.join(format!("write_{name}.png")));
        }
        // The narrow layout (1024 × 700).
        let mut shot = Shot::new(1024.0, 700.0);
        write_scene(&mut shot, ThemeChoice::Light);
        shot.app(|app| app.panels.editor.request(EditorRequest::Find));
        shot.frames(2);
        shot.app(|app| app.panels.editor.find.query = "$sp".into());
        shot.frames(3);
        no_toasts(&mut shot);
        shot.save(out.join("write_1024_light.png"));
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_chrome_ --test-threads=1`"]
    fn shots_w_chrome_include_tab() {
        let out = out_dir("w_chrome");
        for (t, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
            let mut shot = Shot::new(1440.0, 900.0);
            write_scene(&mut shot, t);
            shot.app(|app| app.nav.editor_line = Some(SourceLoc::new(1, 8)));
            shot.frames(3);
            shot.app(|app| app.panels.editor.request(EditorRequest::Find));
            shot.frames(2);
            shot.app(|app| app.panels.editor.find.query = "$a0".into());
            shot.frames(3);
            no_toasts(&mut shot);
            shot.app(|app| assert_eq!(app.panels.editor.chrome.view, chrome::View::Include("macros.asm".into())));
            shot.save(out.join(format!("include_tab_{name}.png")));
        }
    }

    /// sorting_lab.asm with four includes, a regex error and Latin-1 text.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_chrome_ --test-threads=1`"]
    fn shots_w_chrome_large() {
        let out = out_dir("w_chrome");
        let dir = shot_dir("large");
        let includes = ["macros.asm", "handlers_for_lab7_keyboard_interrupts.asm", "strings.asm", "devices.asm"];
        for name in includes {
            std::fs::write(dir.join(name), "# included\n").unwrap();
        }
        let mut src: String = includes.iter().map(|n| format!("          .include \"{n}\"\n")).collect();
        src.push_str(&large_program());
        src.push_str("msg_done: .asciiz \"Sorted \u{2713} \u{2014} caf\u{e9} na\u{ef}ve\"\n");
        std::fs::write(dir.join("sorting_lab.asm"), &src).unwrap();
        for (t, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
            let mut shot = Shot::new(1440.0, 900.0);
            theme(&mut shot, t);
            open(&mut shot, &dir.join("sorting_lab.asm"));
            let edited = format!("{src}# edited\n");
            edit_and_check(&mut shot, &edited);
            shot.app(|app| {
                app.nav.editor_line = Some(SourceLoc::new(0, 1_213));
                app.panels.editor.request(EditorRequest::Find);
            });
            shot.frames(3);
            shot.app(|app| {
                app.panels.editor.find.query = "msort(".into();
                app.panels.editor.find.opts.regex = true;
            });
            shot.frames(3);
            no_toasts(&mut shot);
            shot.app(|app| assert!(app.panels.editor.find.error.is_some(), "a regex error"));
            shot.save(out.join(format!("large_{name}.png")));
        }
    }

    /// UTF-16 fact.asm with CRLF line endings, then the Messages popover.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_chrome_ --test-threads=1`"]
    fn shots_w_chrome_encoding() {
        let out = out_dir("w_chrome");
        let dir = shot_dir("encoding");
        std::fs::write(dir.join("macros.asm"), MACROS).unwrap();
        let utf16 = |text: &str| {
            let mut bytes = vec![0xFF, 0xFE];
            for unit in text.replace('\n', "\r\n").encode_utf16() {
                bytes.extend(unit.to_le_bytes());
            }
            bytes
        };
        let src = fact_with_include().replace("jal     fac ", "jal     fact");
        std::fs::write(dir.join("fact.asm"), utf16(&src)).unwrap();
        // hw4.asm: UTF-16 without a byte-order mark; notes.asm: Latin-1 bytes.
        let mut hw4 = Vec::new();
        for unit in "main: li $v0, 10\n".encode_utf16() {
            hw4.extend(unit.to_le_bytes());
        }
        std::fs::write(dir.join("hw4.asm"), hw4).unwrap();
        std::fs::write(dir.join("notes.asm"), b"# notes\n# r\xe9sum\xe9 of lab 2\nmain: nop\n").unwrap();
        for (t, name) in THEMES {
            let mut shot = Shot::new(1440.0, 900.0);
            theme(&mut shot, t);
            for file in ["hw4.asm", "notes.asm", "fact.asm"] {
                open(&mut shot, &dir.join(file));
            }
            checked(&mut shot);
            no_toasts(&mut shot);
            shot.save(out.join(format!("encoding_notice_{name}.png")));
            shot.app(|app| app.nav.open_messages_popover = true);
            shot.frames(3);
            shot.app(|app| assert!(app.panels.editor.messages.is_open()));
            shot.save(out.join(format!("encoding_{name}.png")));
        }
    }

    /// The go-to bar with 120 typed (past the end) and the F1-on-a-label notice.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_chrome_ --test-threads=1`"]
    fn shots_w_chrome_navigate() {
        let out = out_dir("w_chrome");
        let mut shot = Shot::new(1440.0, 900.0);
        write_scene(&mut shot, ThemeChoice::Light);
        let src = fact_with_include();
        caret(&mut shot, src.find("fact:").unwrap());
        scroll_to(&mut shot, 40);
        shot.app(|app| {
            app.panels.editor.notice = Some((
                "fact is a label defined on line 30: here is its definition. F1 on an instruction, directive or \
                 register opens its Reference page."
                    .into(),
                1.0e9,
            ));
            app.panels.editor.request(EditorRequest::GotoLine);
        });
        shot.frames(2);
        shot.app(|app| app.panels.editor.goto_text = "120".into());
        shot.frames(3);
        no_toasts(&mut shot);
        shot.app(|app| {
            let hint = app.panels.editor.status_hint();
            // 54 lines, as the Messages log counts them (the empty line after the last newline does not count).
            assert_eq!(hint.as_deref(), Some("ENTER GOES TO LINE 54 \u{b7} ESC CLOSES"));
        });
        shot.save(out.join("navigate_light.png"));
    }

    /// The hover card on `lw` (line 40) in the real editor.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_chrome_ --test-threads=1`"]
    fn shots_w_chrome_hover() {
        let out = out_dir("w_chrome");
        for (t, name) in THEMES {
            let mut shot = Shot::new(1440.0, 900.0);
            write_scene(&mut shot, t);
            no_toasts(&mut shot);
            let v = view(&mut shot);
            let lw = pos2(v.galley_pos.x + 11.0 * v.char_w, v.galley_pos.y + 39.5 * v.row_h);
            shot.hover(lw).frames(40);
            shot.app(|app| assert!(app.panels.editor.status_hint().is_some_and(|h| h.starts_with("HOVER FOR HELP"))));
            shot.save(out.join(format!("hover_{name}.png")));
        }
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_chrome_ --test-threads=1`"]
    fn shots_w_chrome_empty() {
        let out = out_dir("w_chrome");
        let mut shot = Shot::new(1440.0, 900.0);
        theme(&mut shot, ThemeChoice::Light);
        shot.app(|app| app.actions.push(Action::NewFile));
        shot.frames(3);
        no_toasts(&mut shot);
        shot.save(out.join("empty_light.png"));
        // The app menu over the file tab strip (it hides the active tab's bar).
        let mut logo = Rect::NOTHING;
        shot.app(|app| logo = app.shell.logo);
        shot.click(logo.center()).frames(3);
        shot.save(out.join("menu_over_tabs_light.png"));
    }
}
