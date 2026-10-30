//! Tests of the editor's shell hooks (PLAN §3 C18): undo / redo / selection
//! queries, `caret_target`, and the Cut / Copy / Paste requests.

use super::test_harness::Harness;
use super::*;
use eframe::egui::{OutputCommand, ViewportCommand};

/// Put the caret (or a selection) in the editor and give it the keyboard
/// focus, as a click would; two frames, as the editor's own tests do.
fn select(h: &mut Harness, panel: &mut EditorPanel, sel: Selection) {
    panel.pending_selection = Some(sel);
    panel.focus_editor = true;
    draw(h, panel, Vec::new());
    draw(h, panel, Vec::new());
}

fn draw(h: &mut Harness, panel: &mut EditorPanel, events: Vec<egui::Event>) {
    h.frame(events, |ui, cx| panel.ui(ui, cx));
}

#[test]
fn undo_redo_and_selection_follow_the_text_edit() {
    let mut h = Harness::new("nop\n");
    let mut panel = EditorPanel::new();
    let ctx = h.ctx.clone();
    assert!(!panel.can_undo(&ctx) && !panel.can_redo(&ctx), "nothing drawn yet");
    select(&mut h, &mut panel, Selection::caret(0));
    assert!(!panel.can_undo(&ctx) && !panel.can_redo(&ctx), "nothing edited yet");
    assert!(!panel.has_selection(&ctx));

    draw(&mut h, &mut panel, vec![egui::Event::Text("x".into())]);
    assert_eq!(h.doc.text, "xnop\n");
    assert!(panel.can_undo(&ctx) && !panel.can_redo(&ctx), "typed: undo only");

    panel.request(EditorRequest::Undo);
    draw(&mut h, &mut panel, Vec::new());
    assert_eq!(h.doc.text, "nop\n");
    assert!(!panel.can_undo(&ctx) && panel.can_redo(&ctx), "undone: redo only");

    panel.request(EditorRequest::Redo);
    draw(&mut h, &mut panel, Vec::new());
    assert_eq!(h.doc.text, "xnop\n");
    assert!(panel.can_undo(&ctx) && !panel.can_redo(&ctx), "redone: undo only");

    select(&mut h, &mut panel, Selection::new(1, 4));
    assert!(panel.has_selection(&ctx));
    select(&mut h, &mut panel, Selection::caret(2));
    assert!(!panel.has_selection(&ctx));
}

#[test]
fn another_document_has_nothing_to_undo() {
    let mut h = Harness::new("first");
    let mut panel = EditorPanel::new();
    let ctx = h.ctx.clone();
    select(&mut h, &mut panel, Selection::caret(5));
    draw(&mut h, &mut panel, vec![egui::Event::Text("!".into())]);
    assert!(panel.can_undo(&ctx));
    h.doc = Document::new("second".into(), None);
    draw(&mut h, &mut panel, Vec::new());
    assert!(!panel.can_undo(&ctx) && !panel.can_redo(&ctx));
}

#[test]
fn caret_target_names_what_f1_would_open_without_opening_it() {
    let src = ".eqv N 4\nmain:   li $t0, N   # load\n        frobnicate\n";
    let mut h = Harness::new(src);
    let mut panel = EditorPanel::new();
    let mut at = |h: &mut Harness, needle: &str| {
        select(h, &mut panel, Selection::caret(src.find(needle).unwrap() + 1));
        caret_target(&h.ctx, &h.doc)
    };
    assert_eq!(at(&mut h, "li "), Some((HelpTarget::Pseudo("li".into()), 2)));
    assert_eq!(at(&mut h, "$t0"), Some((HelpTarget::Gpr(8), 2)));
    // A name the program defines resolves to its definition.
    let eqv = HelpTarget::Eqv { name: "N".into(), line: 1, value: "4".into() };
    assert_eq!(at(&mut h, "N   #"), Some((eqv, 2)));
    let main = HelpTarget::Label { name: "main".into(), line: 2 };
    assert_eq!(at(&mut h, "main"), Some((main.clone(), 2)));
    // Words without a target (a comment, an unknown mnemonic).
    assert_eq!(at(&mut h, "load"), None);
    assert_eq!(at(&mut h, "frob"), None);
    // The program's names are those of the revision the editor drew last.
    select(&mut h, &mut panel, Selection::caret(src.find("main").unwrap() + 1));
    h.doc.mark_edited();
    assert_eq!(caret_target(&h.ctx, &h.doc), None, "not drawn since the edit");
    draw(&mut h, &mut panel, Vec::new());
    assert_eq!(caret_target(&h.ctx, &h.doc), Some((main, 2)));
    // No side effects: nothing opened, no notice.
    assert!(h.actions.is_empty(), "{:?}", h.actions);
    assert!(panel.notice.is_none());
    assert_eq!(caret_target(&egui::Context::default(), &h.doc), None, "no caret yet");
}

/// Frames driven by hand, to read the viewport and platform commands the
/// editor sends (the shared harness drops them).
struct Frames {
    time: f64,
}

impl Frames {
    fn run(
        &mut self,
        h: &mut Harness,
        panel: &mut EditorPanel,
        events: Vec<egui::Event>,
    ) -> (Vec<ViewportCommand>, Vec<OutputCommand>) {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(1000.0, 700.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let Harness { ctx, t, .. } = h;
        let mut out = ctx.run_ui(input, |ui| {
            let mut cx = t.cx();
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        let viewport = out.viewport_output.values().flat_map(|v| v.commands.iter().cloned()).collect();
        (viewport, out.platform_output.commands)
    }
}

#[test]
fn cut_copy_and_paste_requests_reach_the_text_edit() {
    let mut h = Harness::new("add $t0, $t1, $t2");
    let mut panel = EditorPanel::new();
    let mut f = Frames { time: 0.0 };
    panel.pending_selection = Some(Selection::new(0, 3));
    panel.focus_editor = true;
    f.run(&mut h, &mut panel, Vec::new());
    f.run(&mut h, &mut panel, Vec::new());
    let focused = |h: &Harness| h.ctx.memory(|m| m.has_focus(text_id()));
    assert!(focused(&h));

    // A menu click took the focus; Copy gives it back and asks the platform to copy.
    h.ctx.memory_mut(|m| m.surrender_focus(text_id()));
    panel.request(EditorRequest::Copy);
    let (viewport, _) = f.run(&mut h, &mut panel, Vec::new());
    assert!(viewport.contains(&ViewportCommand::RequestCopy), "{viewport:?}");
    assert!(focused(&h), "the TextEdit has the focus again");
    // The platform answers with a copy event, which the TextEdit handles.
    let (_, platform) = f.run(&mut h, &mut panel, vec![egui::Event::Copy]);
    assert!(platform.contains(&OutputCommand::CopyText("add".into())), "{platform:?}");

    panel.request(EditorRequest::Cut);
    let (viewport, _) = f.run(&mut h, &mut panel, Vec::new());
    assert!(viewport.contains(&ViewportCommand::RequestCut), "{viewport:?}");
    let (_, platform) = f.run(&mut h, &mut panel, vec![egui::Event::Cut]);
    assert!(platform.contains(&OutputCommand::CopyText("add".into())), "{platform:?}");
    assert_eq!(h.doc.text, " $t0, $t1, $t2");
    assert!(h.doc.dirty);

    panel.request(EditorRequest::Paste);
    let (viewport, _) = f.run(&mut h, &mut panel, Vec::new());
    assert!(viewport.contains(&ViewportCommand::RequestPaste), "{viewport:?}");
    f.run(&mut h, &mut panel, vec![egui::Event::Paste("sub".into())]);
    assert_eq!(h.doc.text, "sub $t0, $t1, $t2");
}

#[test]
fn cut_and_paste_are_refused_while_the_program_runs() {
    let mut h = Harness::new("add $t0, $t1, $t2");
    let mut panel = EditorPanel::new();
    let mut f = Frames { time: 0.0 };
    f.run(&mut h, &mut panel, Vec::new());
    h.run.running = true;
    for req in [EditorRequest::Cut, EditorRequest::Paste] {
        panel.request(req);
        let (viewport, _) = f.run(&mut h, &mut panel, Vec::new());
        assert!(viewport.is_empty(), "{req:?}: {viewport:?}");
        assert!(panel.notice.as_ref().is_some_and(|(n, _)| n == LOCKED_HINT), "{req:?}");
    }
    // Copying changes nothing, so it still works.
    panel.request(EditorRequest::Copy);
    let (viewport, _) = f.run(&mut h, &mut panel, Vec::new());
    assert!(viewport.contains(&ViewportCommand::RequestCopy));
}
