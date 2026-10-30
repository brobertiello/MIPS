//! Render tests of the Write dock tabs (Problems, Outline, Examples): the
//! three themes with the readability audit (PLAN §0 rule 12), the 380 px
//! narrow dock, clicks, keyboard, flashes and the glyphs their strings use.

use super::model::tests::FACT;
use super::{FOOTER, OutlinePanel};
use crate::appearance::{self, StyleKey};
use crate::document::Document;
use crate::live_check::LiveChecker;
use crate::panels::example_list::{ExampleListPanel, TOP_LINE};
use crate::panels::problems::{self, ProblemsPanel};
use crate::panels::testing::{self, TestCtx, audit};
use crate::panels::{Action, BadgeMark, PanelCtx, Tab};
use crate::settings::ThemeChoice;
use crate::theme::palette_ctx;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, Color32, Context, Event, FontFamily, Key, Modifiers, Pos2, RawInput, Rect, Shape, vec2};
use mips_core::{AsmOptions, Severity, SourceLoc};

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

/// The board's fact.asm with the WbWrite mistakes: `jal fac`, an unused
/// `buffer` and branches without a `nop` after them.
pub const BOARD_PROBLEMS: &str = "\
.data
s_title: .asciiz \"Factorial\\n\"
buffer:  .space 64
.text
main:
    la   $a0, s_title
    li   $v0, 4
    syscall
    li   $v0, 5
    syscall
    move $a0, $v0
    jal  fac
    move $a0, $v0
    li   $v0, 1
    syscall
    li   $v0, 10
    syscall
fact:
    addi $sp, $sp, -8
    sw   $ra, 4($sp)
    sw   $a0, 0($sp)
    slti $t0, $a0, 2
    beq  $t0, $zero, recurse
    li   $v0, 1
    addi $sp, $sp, 8
    jr   $ra
recurse:
    addi $a0, $a0, -1
    jal  fact
    lw   $a0, 0($sp)
    lw   $ra, 4($sp)
    mul  $v0, $a0, $v0
    addi $sp, $sp, 8
    jr   $ra
";

/// A document checked as you type (synchronously).
pub fn checked(text: &str) -> Document {
    let mut doc = Document::new(text.to_string(), None);
    doc.set_live_checker(LiveChecker::new_inline());
    let opts = AsmOptions::default();
    for now in [0.0, 1.0, 2.0] {
        let _ = doc.tick_live_check(&opts, true, now);
    }
    assert!(doc.problems().from_live, "the live check ran");
    doc
}

/// A context with the app's fonts and appearance in `theme` that has run one pass.
pub fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    ctx.all_styles_mut(|s| {
        s.animation_time = 0.0;
        s.scroll_animation = egui::style::ScrollAnimation::none();
    });
    let mut out = ctx.run_ui(RawInput::default(), |_| {});
    out.textures_delta.clear();
    ctx
}

/// One frame of `w` × `h` points on a panel fill, drawing with `draw`.
pub fn frame(
    ctx: &Context,
    tcx: &mut TestCtx,
    (w, h): (f32, f32),
    events: Vec<Event>,
    time: f64,
    mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx),
) -> egui::FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))),
        time: Some(time),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        ui.painter().rect_filled(ui.max_rect(), 0.0, palette_ctx(ui.ctx()).panel);
        let mut cx = tcx.cx();
        draw(ui, &mut cx);
    });
    out.textures_delta.clear();
    out
}

/// Every text run painted: (the text it shows, rect, colour of its first section).
pub fn texts(out: &egui::FullOutput) -> Vec<(String, Rect, Color32)> {
    let mut found = Vec::new();
    for c in &out.shapes {
        if let Shape::Text(t) = &c.shape {
            let color = t.galley.job.sections.first().map_or(t.fallback_color, |s| s.format.color);
            let shown: String = t.galley.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|g| g.chr)).collect();
            found.push((shown, t.visual_bounding_rect(), color));
        }
    }
    found
}

fn find<'a>(texts: &'a [(String, Rect, Color32)], needle: &str) -> &'a (String, Rect, Color32) {
    texts.iter().find(|(t, ..)| t.contains(needle)).unwrap_or_else(|| {
        panic!("{needle:?} not painted; painted: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>())
    })
}

/// Nothing painted past the right edge.
fn fits(out: &egui::FullOutput, width: f32, what: &str) {
    for (text, rect, _) in texts(out) {
        assert!(rect.right() <= width + 0.5, "{what}: {text:?} ends at {} past {width}", rect.right());
    }
}

fn click_events(at: Pos2) -> [Vec<Event>; 3] {
    let button = |pressed| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    [vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)]]
}

fn key(k: Key) -> Event {
    Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// Put the editor's caret at the start of `line` (1-based).
fn caret_at(ctx: &Context, text: &str, line: u32) {
    let index: usize = text.split('\n').take(line as usize - 1).map(|l| l.chars().count() + 1).sum();
    let mut state = TextEditState::default();
    state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(index))));
    state.store(ctx, crate::panels::editor::text_id());
}

// ------------------------------------------------------------------ Problems

#[test]
fn problems_tab_reads_well_in_three_themes_and_at_380_px() {
    for theme in THEMES {
        for (w, h) in [(480.0, 778.0), (380.0, 700.0)] {
            let ctx = themed(theme);
            let p = palette_ctx(&ctx);
            let mut tcx = TestCtx { doc: checked(BOARD_PROBLEMS), ..TestCtx::new() };
            let mut panel = ProblemsPanel::new();
            let mut out = None;
            for i in 0..2 {
                out = Some(frame(&ctx, &mut tcx, (w, h), Vec::new(), f64::from(i), |ui, cx| panel.ui(ui, cx)));
            }
            let out = out.unwrap();
            audit::assert_readable(&ctx, &out);
            fits(&out, w, &format!("{theme:?} {w}"));
            let painted = texts(&out);
            assert_eq!(find(&painted, "1 error").2, p.error, "{theme:?}");
            assert_eq!(find(&painted, "2 warnings").2, p.warn, "{theme:?}");
            find(&painted, "checked as you type");
            assert_eq!(find(&painted, "Quick fix: change to fact").2, p.body);
            find(&painted, "Remove it, or ignore this warning");
            find(&painted, "Add a nop after it");
            find(&painted, &problems::FOOTER[..30]);
            // Every card has the 4 px bar of its kind.
            let bars = |c: Color32| {
                out.shapes
                    .iter()
                    .filter(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == c && r.rect.width() == 4.0))
                    .count()
            };
            assert_eq!((bars(p.error), bars(p.warn)), (1, 2), "{theme:?}");
        }
    }
}

#[test]
fn problems_badge_counts_errors_and_warnings() {
    let mut tcx = TestCtx { doc: checked(BOARD_PROBLEMS), ..TestCtx::new() };
    let panel = ProblemsPanel::new();
    let badge = panel.badge(&tcx.cx()).expect("a badge");
    assert_eq!(badge.text.as_deref(), Some("3"));
    assert_eq!(badge.mark, Some(BadgeMark::Error));
    assert_eq!(crate::workbench::viewer::title_text(Tab::Problems, &badge), "Problems \u{b7} 3  ");
    let mut clean = TestCtx { doc: checked("main: nop\n  nop\n"), ..TestCtx::new() };
    assert_eq!(panel.badge(&clean.cx()), None);
}

/// The rect of the first text run containing `needle`.
fn rect_of(out: &egui::FullOutput, needle: &str) -> Rect {
    find(&texts(out), needle).1
}

#[test]
fn problem_cards_jump_fix_and_filter() {
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: checked(BOARD_PROBLEMS), ..TestCtx::new() };
    let mut panel = ProblemsPanel::new();
    let mut time = 0.0;
    let mut run = |tcx: &mut TestCtx, panel: &mut ProblemsPanel, events: Vec<Event>| {
        time += 0.1;
        frame(&ctx, tcx, (480.0, 778.0), events, time, |ui, cx| panel.ui(ui, cx))
    };
    let out = run(&mut tcx, &mut panel, Vec::new());
    // The error's location link selects the token in the editor.
    let link = rect_of(&out, "line 12").center();
    for events in click_events(link) {
        run(&mut tcx, &mut panel, events);
    }
    let select = tcx.nav.editor_select.take().expect("editor_select");
    assert_eq!((select.loc, select.column, select.len), (SourceLoc::new(0, 12), 10, 3));
    assert!(tcx.actions.contains(&Action::Focus(Tab::Editor)));
    tcx.actions.clear();
    // The quick fix edits the document as one undo step.
    let out = run(&mut tcx, &mut panel, Vec::new());
    let fix = rect_of(&out, "Quick fix: change to fact").center();
    for events in click_events(fix) {
        run(&mut tcx, &mut panel, events);
    }
    assert!(tcx.doc.text.contains("    jal  fact\n    move $a0, $v0\n    li   $v0, 1"), "fixed:\n{}", tcx.doc.text);
    assert_eq!(tcx.doc.revision, 1, "one edit");
    let state = TextEditState::load(&ctx, crate::panels::editor::text_id()).expect("undo history");
    let range = state.cursor.char_range().unwrap();
    let undone = state.undoer().undo(&(range, tcx.doc.text.clone())).cloned().expect("an undo step");
    assert_eq!(undone.1, BOARD_PROBLEMS, "one undo step restores the text");
    // The error chip shows the errors alone.
    let mut tcx = TestCtx { doc: checked(BOARD_PROBLEMS), ..TestCtx::new() };
    let out = run(&mut tcx, &mut panel, Vec::new());
    let chip = rect_of(&out, "1 error").center();
    for events in click_events(chip) {
        run(&mut tcx, &mut panel, events);
    }
    assert_eq!(panel.filter(), Some(Severity::Error));
    let out = run(&mut tcx, &mut panel, Vec::new());
    let painted = texts(&out);
    assert!(painted.iter().any(|(t, ..)| t == "Error"));
    assert!(!painted.iter().any(|(t, ..)| t == "Warning"), "warnings hidden");
}

#[test]
fn fixes_wait_while_the_program_runs() {
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: checked(BOARD_PROBLEMS), ..TestCtx::new() };
    tcx.run.running = true;
    let mut panel = ProblemsPanel::new();
    let mut time = 0.0;
    let mut run = |tcx: &mut TestCtx, panel: &mut ProblemsPanel, events: Vec<Event>| {
        time += 0.1;
        frame(&ctx, tcx, (480.0, 778.0), events, time, |ui, cx| panel.ui(ui, cx))
    };
    let out = run(&mut tcx, &mut panel, Vec::new());
    let fix = rect_of(&out, "Quick fix: change to fact").center();
    for events in click_events(fix) {
        run(&mut tcx, &mut panel, events);
    }
    assert_eq!(tcx.doc.text, BOARD_PROBLEMS, "the editor is locked while running");
    assert_eq!(tcx.doc.revision, 0);
    // Paused: the same click fixes it.
    tcx.run.running = false;
    tcx.actions.clear();
    let out = run(&mut tcx, &mut panel, Vec::new());
    let fix = rect_of(&out, "Quick fix: change to fact").center();
    for events in click_events(fix) {
        run(&mut tcx, &mut panel, events);
    }
    assert!(tcx.doc.text.contains("    jal  fact\n    move $a0, $v0\n    li   $v0, 1"), "fixed:\n{}", tcx.doc.text);
}

#[test]
fn a_chip_filter_lets_go_once_its_kind_is_gone() {
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: checked(BOARD_PROBLEMS), ..TestCtx::new() };
    let mut panel = ProblemsPanel::new();
    let out = frame(&ctx, &mut tcx, (480.0, 778.0), Vec::new(), 0.1, |ui, cx| panel.ui(ui, cx));
    let chip = rect_of(&out, "1 error").center();
    for (i, events) in click_events(chip).into_iter().enumerate() {
        frame(&ctx, &mut tcx, (480.0, 778.0), events, 0.2 + 0.1 * i as f64, |ui, cx| panel.ui(ui, cx));
    }
    assert_eq!(panel.filter(), Some(Severity::Error));
    // The error is fixed: only warnings are left, and they show.
    tcx.doc = checked(&BOARD_PROBLEMS.replace("jal  fac\n", "jal  fact\n"));
    assert_eq!(tcx.doc.problems().errors, 0);
    let out = frame(&ctx, &mut tcx, (480.0, 778.0), Vec::new(), 1.0, |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.filter(), None);
    assert!(texts(&out).iter().any(|(t, ..)| t == "Warning"), "warnings shown again");
}

#[test]
fn grouped_cards_list_their_lines_and_the_menu_picks_source_order() {
    let mut text = String::from(".text\nmain:\n");
    for _ in 0..60 {
        text += "    lwz $t1, 4($a0)\n";
    }
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: checked(&text), ..TestCtx::new() };
    let mut panel = ProblemsPanel::new();
    let mut time = 0.0;
    let mut run = |tcx: &mut TestCtx, panel: &mut ProblemsPanel, events: Vec<Event>| {
        time += 0.1;
        frame(&ctx, tcx, (480.0, 900.0), events, time, |ui, cx| panel.ui(ui, cx))
    };
    let out = run(&mut tcx, &mut panel, Vec::new());
    find(&texts(&out), "Fix all 60 at once");
    // The count opens the group: its first 50 lines, and how many more.
    let count = rect_of(&out, "\u{d7}60").center();
    for events in click_events(count) {
        run(&mut tcx, &mut panel, events);
    }
    let out = run(&mut tcx, &mut panel, Vec::new());
    let painted = texts(&out);
    let listed = painted.iter().filter(|(t, ..)| t.starts_with("line ")).count();
    assert_eq!(listed, problems::GROUP_LIST_MAX, "50 locations");
    find(&painted, "+10 more");
    // A listed line jumps to its problem.
    let line_40 = rect_of(&out, "line 40").center();
    for events in click_events(line_40) {
        run(&mut tcx, &mut panel, events);
    }
    let select = tcx.nav.editor_select.take().expect("editor_select");
    assert_eq!(select.loc, SourceLoc::new(0, 40));
    // The menu: Source order lists one card per problem, with the normal footer.
    let out = run(&mut tcx, &mut panel, Vec::new());
    let menu = rect_of(&out, "grouped by message").center();
    for events in click_events(menu) {
        run(&mut tcx, &mut panel, events);
    }
    let out = run(&mut tcx, &mut panel, Vec::new());
    let item = rect_of(&out, "Source order").center();
    for events in click_events(item) {
        run(&mut tcx, &mut panel, events);
    }
    let out = run(&mut tcx, &mut panel, Vec::new());
    let painted = texts(&out);
    find(&painted, "source order");
    assert!(!painted.iter().any(|(t, ..)| t == "\u{d7}60"), "one card per problem");
    assert!(painted.iter().filter(|(t, ..)| t == "Error").count() > 10, "a card per problem");
    audit::assert_readable(&ctx, &out);
    // Scrolled to the end: the normal footer, not the grouped one.
    let end = Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta: vec2(0.0, -100_000.0),
        modifiers: Modifiers::NONE,
        phase: egui::TouchPhase::Move,
    };
    run(&mut tcx, &mut panel, vec![Event::PointerMoved(Pos2::new(240.0, 500.0)), end]);
    for _ in 0..5 {
        run(&mut tcx, &mut panel, Vec::new());
    }
    let out = run(&mut tcx, &mut panel, Vec::new());
    let painted = texts(&out);
    find(&painted, &problems::FOOTER[..30]);
    assert!(!painted.iter().any(|(t, ..)| t.starts_with("Showing ")), "no grouped footer");
}

#[test]
fn problems_focus_flashes_the_card() {
    let ctx = themed(ThemeChoice::Light);
    let p = palette_ctx(&ctx);
    let mut tcx = TestCtx { doc: checked(BOARD_PROBLEMS), ..TestCtx::new() };
    let mut panel = ProblemsPanel::new();
    let _ = frame(&ctx, &mut tcx, (480.0, 778.0), Vec::new(), 1.0, |ui, cx| panel.ui(ui, cx));
    tcx.nav.problems_focus = Some(SourceLoc::new(0, 3));
    let out = frame(&ctx, &mut tcx, (480.0, 778.0), Vec::new(), 1.1, |ui, cx| panel.ui(ui, cx));
    assert!(tcx.nav.problems_focus.is_none(), "consumed");
    assert!(
        out.shapes.iter().any(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == p.hi_bg && r.rect.width() > 300.0)),
        "the card flashes hi_bg"
    );
    audit::assert_readable(&ctx, &out);
    // 1.5 s later the flash is gone.
    let out = frame(&ctx, &mut tcx, (480.0, 778.0), Vec::new(), 2.8, |ui, cx| panel.ui(ui, cx));
    let tinted = out.shapes.iter().any(|s| match &s.shape {
        Shape::Rect(r) => {
            r.rect.width() > 300.0 && r.fill != p.panel && r.fill != Color32::TRANSPARENT && r.fill != p.raised
        }
        _ => false,
    });
    assert!(!tinted, "no tint after the fade");
}

#[test]
fn many_problems_group_with_the_tip_and_the_grouped_footer() {
    let mut text = String::from(".text\nmain:\n    foo $t0\n");
    for _ in 0..30 {
        text += "    lwz $t1, 4($a0)\n";
    }
    for _ in 0..30 {
        text += "    j nowhere\n";
    }
    for theme in THEMES {
        let ctx = themed(theme);
        let mut tcx = TestCtx { doc: checked(&text), ..TestCtx::new() };
        let view = tcx.doc.problems();
        assert!(
            view.problems.len() > problems::GROUP_ABOVE && view.errors >= problems::TIP_ERRORS,
            "{}",
            view.problems.len()
        );
        let mut panel = ProblemsPanel::new();
        let mut out = None;
        for i in 0..2 {
            out = Some(frame(&ctx, &mut tcx, (480.0, 778.0), Vec::new(), f64::from(i), |ui, cx| panel.ui(ui, cx)));
        }
        let out = out.unwrap();
        audit::assert_readable(&ctx, &out);
        let painted = texts(&out);
        find(&painted, "grouped by message");
        find(&painted, "Start with the");
        find(&painted, "Showing ");
        find(&painted, "\u{d7}30");
        find(&painted, "(first)");
    }
}

#[test]
fn no_problems_is_a_green_box() {
    for theme in THEMES {
        let ctx = themed(theme);
        let p = palette_ctx(&ctx);
        let mut tcx = TestCtx { doc: checked("main: nop\n  nop\n"), ..TestCtx::new() };
        let mut panel = ProblemsPanel::new();
        let out = frame(&ctx, &mut tcx, (380.0, 600.0), Vec::new(), 0.0, |ui, cx| panel.ui(ui, cx));
        audit::assert_readable(&ctx, &out);
        let painted = texts(&out);
        assert_eq!(find(&painted, problems::EMPTY_TITLE).2, p.ink);
        find(&painted, "Checked as you type.");
        let ok_box = out
            .shapes
            .iter()
            .any(|s| matches!(&s.shape, Shape::Rect(r) if r.stroke.color == p.ok && r.stroke.width == 2.0));
        assert!(ok_box, "{theme:?}: 2 px ok border");
    }
}

// ------------------------------------------------------------------ Outline

#[test]
fn outline_tab_reads_well_in_three_themes_and_at_380_px() {
    for theme in THEMES {
        for (w, h) in [(480.0, 778.0), (380.0, 700.0)] {
            let ctx = themed(theme);
            let p = palette_ctx(&ctx);
            let mut tcx = TestCtx { doc: Document::new(FACT.to_string(), None), ..TestCtx::new() };
            caret_at(&ctx, FACT, 30);
            let mut panel = OutlinePanel::new();
            let mut out = None;
            for i in 0..2 {
                out = Some(frame(&ctx, &mut tcx, (w, h), Vec::new(), f64::from(i), |ui, cx| panel.ui(ui, cx)));
            }
            let out = out.unwrap();
            audit::assert_readable(&ctx, &out);
            fits(&out, w, &format!("{theme:?} {w}"));
            let painted = texts(&out);
            find(&painted, "Sections, labels and proc");
            find(&painted, ".data");
            find(&painted, "results .word \u{d7}13");
            find(&painted, "main entry");
            find(&painted, "no handler exceptions");
            find(&painted, &FOOTER[..20]);
            // The procedure holding the caret is hot: hi_bg, its name in label (Phosphor: hi_ink).
            let fact = find(&painted, "fact recursive");
            let name = if p.is_phosphor() { p.hi_ink } else { p.label };
            assert_eq!(fact.2, name, "{theme:?}");
            let hot = out
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Rect(r) if r.fill == p.hi_bg && r.rect.contains(fact.1.center())));
            assert!(hot, "{theme:?}: hot row");
        }
    }
}

#[test]
fn outline_rows_jump_select_and_unfold() {
    let ctx = themed(ThemeChoice::Light);
    let mut text = String::from(FACT);
    for i in 0..25 {
        text += &format!("L{i}: nop\n");
    }
    let mut tcx = TestCtx { doc: Document::new(text, None), ..TestCtx::new() };
    let mut panel = OutlinePanel::new();
    let mut time = 0.0;
    let mut run = |tcx: &mut TestCtx, panel: &mut OutlinePanel, events: Vec<Event>| {
        time += 0.1;
        frame(&ctx, tcx, (480.0, 900.0), events, time, |ui, cx| panel.ui(ui, cx))
    };
    let out = run(&mut tcx, &mut panel, Vec::new());
    // A click jumps to the definition.
    let fact = rect_of(&out, "fact recursive").center();
    for events in click_events(fact) {
        run(&mut tcx, &mut panel, events);
    }
    assert_eq!(tcx.actions, vec![Action::GotoSource(SourceLoc::new(0, 23))]);
    tcx.actions.clear();
    // Down moves the keyboard focus to the next row, the folded local labels
    // (ask, recurse and the 25 more); Enter opens the group.
    run(&mut tcx, &mut panel, vec![key(Key::ArrowDown)]);
    let out = run(&mut tcx, &mut panel, vec![key(Key::Enter)]);
    assert!(tcx.actions.is_empty(), "a group does not jump");
    assert!(!texts(&out).iter().any(|(t, ..)| t.starts_with("L7 ")));
    let out = run(&mut tcx, &mut panel, Vec::new());
    find(&texts(&out), "L7 local label");
    // Down again: its first row; Enter jumps there.
    run(&mut tcx, &mut panel, vec![key(Key::ArrowDown)]);
    run(&mut tcx, &mut panel, vec![key(Key::Enter)]);
    assert_eq!(tcx.actions, vec![Action::GotoSource(SourceLoc::new(0, 13))], "ask");
    tcx.actions.clear();
    // A click on the group closes it.
    let out = run(&mut tcx, &mut panel, Vec::new());
    let group = rect_of(&out, "27 local labels (").center();
    for events in click_events(group) {
        run(&mut tcx, &mut panel, events);
    }
    let out = run(&mut tcx, &mut panel, Vec::new());
    assert!(!texts(&out).iter().any(|(t, ..)| t.starts_with("L7 ")));
    assert!(tcx.actions.is_empty());
    // A double-click on a procedure also selects its label.
    let out = run(&mut tcx, &mut panel, Vec::new());
    let fact = rect_of(&out, "fact recursive").center();
    let [hover, press, release] = click_events(fact);
    run(&mut tcx, &mut panel, hover);
    run(&mut tcx, &mut panel, press.clone());
    run(&mut tcx, &mut panel, release.clone());
    run(&mut tcx, &mut panel, press);
    run(&mut tcx, &mut panel, release);
    let select = tcx.nav.editor_select.take().expect("label selected");
    assert_eq!((select.loc, select.column, select.len), (SourceLoc::new(0, 23), 1, 4));
}

#[test]
fn long_outlines_filter_and_virtualise() {
    let mut text = String::from(".data\n");
    for i in 0..300 {
        text += &format!("value_{i}: .word {i}\n");
    }
    text += ".text\nmain:\n";
    for i in 0..250 {
        text += &format!("    jal proc_{i}\n");
    }
    for i in 0..250 {
        text += &format!("proc_{i}:\n    jr $ra\n");
    }
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx { doc: Document::new(text, None), ..TestCtx::new() };
    let mut panel = OutlinePanel::new();
    let out = frame(&ctx, &mut tcx, (480.0, 778.0), Vec::new(), 0.0, |ui, cx| panel.ui(ui, cx));
    audit::assert_readable(&ctx, &out);
    let painted = texts(&out);
    find(&painted, "untitled.asm \u{b7} 1,054 lines \u{b7} 551 labels");
    find(&painted, "Filter\u{2026}");
    find(&painted, "297 more data labels");
    find(&painted, "248 more procedures");
    find(&painted, "Long names are cut");
    // Typing in the filter lists the matches (every one, folded or not): more than 200 rows virtualise.
    let filter_at = rect_of(&out, "Filter\u{2026}").center();
    for events in click_events(filter_at) {
        frame(&ctx, &mut tcx, (480.0, 778.0), events, 0.5, |ui, cx| panel.ui(ui, cx));
    }
    let typed = vec![Event::Text("_".into())];
    let _ = frame(&ctx, &mut tcx, (480.0, 778.0), typed, 1.0, |ui, cx| panel.ui(ui, cx));
    let out = frame(&ctx, &mut tcx, (480.0, 778.0), Vec::new(), 1.5, |ui, cx| panel.ui(ui, cx));
    let painted = texts(&out);
    assert!(painted.iter().any(|(t, ..)| t.starts_with("value_0 ")), "matches listed");
    assert!(!painted.iter().any(|(t, ..)| t.contains("more data labels")), "no folding while filtering");
    assert!(painted.len() < 120, "only the visible rows are drawn: {}", painted.len());
}

#[test]
fn an_empty_document_explains_the_outline() {
    for theme in THEMES {
        let ctx = themed(theme);
        let mut tcx = TestCtx::new();
        let mut panel = OutlinePanel::new();
        let out = frame(&ctx, &mut tcx, (380.0, 600.0), Vec::new(), 0.0, |ui, cx| panel.ui(ui, cx));
        audit::assert_readable(&ctx, &out);
        let painted = texts(&out);
        find(&painted, super::EMPTY_TITLE);
        find(&painted, "listed here.");
    }
}

// ------------------------------------------------------------------ Examples

#[test]
fn examples_tab_reads_well_and_opens_an_example() {
    for theme in THEMES {
        for (w, h) in [(480.0, 778.0), (380.0, 700.0)] {
            let ctx = themed(theme);
            let p = palette_ctx(&ctx);
            let mut tcx = TestCtx::new();
            let mut panel = ExampleListPanel::new();
            let out = frame(&ctx, &mut tcx, (w, h), Vec::new(), 0.0, |ui, cx| panel.ui(ui, cx));
            audit::assert_readable(&ctx, &out);
            fits(&out, w, &format!("{theme:?} {w}"));
            let painted = texts(&out);
            find(&painted, &TOP_LINE[..20]);
            assert_eq!(find(&painted, "BASICS").2, p.label, "{theme:?}");
            find(&painted, "Hello, World print a string");
            assert_eq!(find(&painted, "syscall").2, p.muted);
        }
    }
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx::new();
    let mut panel = ExampleListPanel::new();
    let out = frame(&ctx, &mut tcx, (480.0, 778.0), Vec::new(), 0.0, |ui, cx| panel.ui(ui, cx));
    let row = rect_of(&out, "Loops").center();
    for events in click_events(row) {
        frame(&ctx, &mut tcx, (480.0, 778.0), events, 0.5, |ui, cx| panel.ui(ui, cx));
    }
    let loops = crate::examples::EXAMPLES.iter().position(|e| e.title == "Loops").unwrap();
    assert_eq!(tcx.actions, vec![Action::OpenExample(loops)]);
}

// ------------------------------------------------------------------ glyphs

/// Every non-ASCII character the three tabs put on screen either exists in
/// the fonts or is painted (`wb::icons`); in mono runs a missing one may come
/// from the proportional font (`wb::text::layout_glyphs`).
#[test]
fn every_glyph_the_tabs_use_renders() {
    let ctx = themed(ThemeChoice::Light);
    let strings = [
        problems::FOOTER,
        problems::TIP.concat().as_str(),
        problems::EMPTY_TEXT,
        "grouped by message \u{25be} source order \u{25be} lines 1 \u{2013} 2 \u{d7}38 \u{2026} and 3 more",
        &problems::grouped_footer(4, 1283),
        "macros.asm:88 \u{b7} used on 173 lines",
        super::FOOTER,
        super::FOOTER_FOLDED,
        super::EMPTY_TITLE,
        " and they\u{2019}ll be listed here.",
        "Filter\u{2026}",
        "results .word \u{d7}13 duplicate \u{2014} already defined \u{2014} 214 local labels (loop, done, L1\u{2026})",
        "entry \u{b7} calls fact \u{b7} syscalls 4/5/1/10 \u{b7} 144 bytes",
        TOP_LINE,
    ]
    .concat();
    let missing = crate::wb::text::missing_glyphs(&ctx, &FontFamily::Proportional, &strings);
    let painted: Vec<char> = missing.iter().copied().filter(|&c| crate::wb::icons::glyph_icon(c).is_some()).collect();
    assert_eq!(missing, painted, "glyphs neither in the font nor painted");
    let mono = crate::wb::text::missing_glyphs(&ctx, &FontFamily::Monospace, &strings);
    for c in mono {
        assert!(
            crate::wb::icons::glyph_icon(c).is_some() || !missing.contains(&c),
            "{c:?} is in neither font and not painted"
        );
    }
}
