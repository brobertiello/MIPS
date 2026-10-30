//! The editor's programmatic edits (WA-MODEL): `nav.editor_insert`,
//! `nav.editor_select`, and replace in the find bar through `edits::apply_edits`.

use super::test_harness::{Harness, key};
use super::*;
use eframe::egui::{Key, Modifiers};

const SRC: &str = "main:\n    li $v0, 4\n    syscall\n";

fn draw(h: &mut Harness, panel: &mut EditorPanel) {
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
}

fn caret_at(h: &mut Harness, panel: &mut EditorPanel, at: usize) {
    panel.pending_selection = Some(Selection::caret(at));
    panel.focus_editor = true;
    draw(h, panel);
    draw(h, panel);
}

#[test]
fn insert_goes_to_the_caret_as_one_undo_step() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    caret_at(&mut h, &mut panel, 20); // start of line 3 ("    syscall")
    h.nav.editor_insert = Some("    lw $t0, 0($sp)\n".into());
    draw(&mut h, &mut panel);
    assert!(h.nav.editor_insert.is_none(), "consumed");
    assert_eq!(h.doc.text, "main:\n    li $v0, 4\n    lw $t0, 0($sp)\n    syscall\n");
    draw(&mut h, &mut panel);
    assert_eq!(panel.cursor_line_col(), Some((4, 1)), "the caret follows the inserted text");
    panel.request(EditorRequest::Undo);
    draw(&mut h, &mut panel);
    assert_eq!(h.doc.text, SRC, "one undo step");
}

#[test]
fn insert_replaces_the_selection_and_is_locked_while_running() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    panel.pending_selection = Some(Selection::new(14, 16)); // "v0" of "$v0"
    panel.focus_editor = true;
    draw(&mut h, &mut panel);
    draw(&mut h, &mut panel);
    h.nav.editor_insert = Some("a0".into());
    draw(&mut h, &mut panel);
    assert_eq!(h.doc.text, "main:\n    li $a0, 4\n    syscall\n");
    // While the program runs, editing is locked: nothing is inserted.
    h.run.running = true;
    h.nav.editor_insert = Some("nop\n".into());
    draw(&mut h, &mut panel);
    assert!(h.nav.editor_insert.is_none());
    assert_eq!(h.doc.text, "main:\n    li $a0, 4\n    syscall\n");
    assert!(panel.notice.as_ref().is_some_and(|(n, _)| n == LOCKED_HINT));
}

#[test]
fn select_goes_to_the_line_and_selects_the_span() {
    let mut h = Harness::new(SRC);
    let mut panel = EditorPanel::new();
    draw(&mut h, &mut panel);
    h.nav.editor_select = Some(EditorSelect { loc: SourceLoc::new(0, 2), column: 8, len: 3 });
    draw(&mut h, &mut panel);
    assert!(h.nav.editor_select.is_none(), "consumed");
    draw(&mut h, &mut panel);
    let sel = editor_selection(&h.ctx).unwrap();
    assert_eq!((sel.start(), sel.end()), (13, 16), "\"$v0\" on line 2");
    assert_eq!(panel.cursor_line_col(), Some((2, 11)));
    // Column 0: from the first code character; spans are clamped to the line.
    h.nav.editor_select = Some(EditorSelect { loc: SourceLoc::new(0, 3), column: 0, len: 99 });
    draw(&mut h, &mut panel);
    draw(&mut h, &mut panel);
    let sel = editor_selection(&h.ctx).unwrap();
    assert_eq!((sel.start(), sel.end()), (24, 31), "\"syscall\"");
    // A location in an included file only explains.
    h.nav.editor_select = Some(EditorSelect { loc: SourceLoc::new(1, 2), column: 1, len: 1 });
    draw(&mut h, &mut panel);
    assert!(panel.notice.as_ref().is_some_and(|(n, _)| n.contains("line 2")));
}

#[test]
fn replace_all_is_one_undo_step_through_apply_edits() {
    let mut h = Harness::new("li $v0, 4\nli $v0, 10\n");
    let mut panel = EditorPanel::new();
    caret_at(&mut h, &mut panel, 0);
    h.frame(vec![key(Key::H, Modifiers::COMMAND)], |ui, cx| panel.ui(ui, cx));
    panel.find.query = "$v0".into();
    panel.find.replacement = "$a0".into();
    draw(&mut h, &mut panel);
    h.frame(vec![], |ui, cx| {
        let ctx = ui.ctx().clone();
        panel.replace_all(&ctx, cx, 0.0);
    });
    assert_eq!(h.doc.text, "li $a0, 4\nli $a0, 10\n");
    assert_eq!(h.doc.revision, 1, "one edit");
    panel.request(EditorRequest::Undo);
    draw(&mut h, &mut panel);
    assert_eq!(h.doc.text, "li $v0, 4\nli $v0, 10\n");
}
