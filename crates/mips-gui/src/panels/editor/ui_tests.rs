//! Frame-level tests of the editor panel: keyboard commands, navigation,
//! find/replace, undo and markers, run through a headless egui context.

use super::code_area::CODE_SCROLL_SALT;
use super::test_harness::{Harness, click, key};
use super::*;
use crate::panels::testing::TestCtx;
use crate::panels::testing::audit as readability;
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
    panel.goto_text = "abc".into();
    draw(&mut h, &mut panel, vec![key(Key::Enter, Modifiers::NONE)]);
    assert!(panel.goto_error.is_some(), "invalid input keeps the bar open with an error");
    assert_eq!(panel.bar, Bar::GotoLine);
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
    // The document was never assembled: the banner offers to assemble (no
    // pointer input here, so no action yet), and editing marks it dirty.
    assert!(h.doc.needs_assemble());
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

/// The `Id` egui stores the code area's scroll state under.
fn code_scroll_id(h: &mut Harness) -> egui::Id {
    let mut id = None;
    h.frame(vec![], |ui, _| id = Some(ui.make_persistent_id(egui::IdSalt::new(CODE_SCROLL_SALT))));
    id.unwrap()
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
    ];
    for s in strings {
        let missing: Vec<char> = crate::wb::text::missing_glyphs(&h.ctx, &egui::FontFamily::Proportional, s)
            .into_iter()
            .filter(|&c| crate::wb::icons::glyph_icon(c).is_none())
            .collect();
        assert!(missing.is_empty(), "{s:?} lacks {missing:?}");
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
}
