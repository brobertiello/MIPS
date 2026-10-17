//! Frame-level tests of the editor panel: keyboard commands, navigation,
//! find/replace, undo and markers, run through a headless egui context.

use super::test_harness::{Harness, click, key};
use super::*;
use crate::panels::{MessageLog, Nav};
use crate::settings::Settings;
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
fn renders_an_empty_document() {
    let mut h = Harness::new("");
    let mut panel = EditorPanel::new();
    focus_at(&mut h, &mut panel, 0);
    draw(&mut h, &mut panel, vec![egui::Event::Text("nop".into())]);
    assert_eq!(h.doc.text, "nop");
    assert!(h.doc.dirty);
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
    let cx = PanelCtx {
        machine: &mut Machine::new(Default::default()),
        doc: &mut Document::default(),
        settings: &mut Settings::default(),
        log: &mut MessageLog::default(),
        run: &h.run,
        nav: &mut Nav::default(),
        actions: &mut Vec::new(),
    };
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
    let cx = PanelCtx {
        machine: &mut machine,
        doc: &mut doc,
        settings: &mut Settings::default(),
        log: &mut MessageLog::default(),
        run: &h.run,
        nav: &mut Nav::default(),
        actions: &mut Vec::new(),
    };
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

/// Screen position of 1-based `line`, 0-based character `col` (unscrolled view).
fn text_pos(h: &Harness, line: usize, col: usize) -> egui::Pos2 {
    let gutter = h.ctx.read_response(gutter_id()).expect("gutter drawn").rect;
    let font = egui::TextStyle::Monospace.resolve(&h.ctx.global_style());
    let (row_h, char_w) = h.ctx.fonts_mut(|f| (f.row_height(&font), f.glyph_width(&font, '0')));
    pos2(gutter.right() + 6.0 + (col as f32 + 0.5) * char_w, gutter.top() + 2.0 + (line as f32 - 0.5) * row_h)
}

#[test]
fn clicking_the_margin_toggles_a_breakpoint() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel, vec![]);
    draw(&mut h, &mut panel, vec![]);
    let gutter = h.ctx.read_response(gutter_id()).expect("gutter drawn").rect;
    let p = pos2(gutter.left() + 6.0, text_pos(&h, 2, 0).y);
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
    let p = text_pos(&h, 3, 7); // inside `main` of `j main`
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
    let p = text_pos(&h, 2, 5); // on `li`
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
