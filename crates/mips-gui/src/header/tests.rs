//! Header tests: fitting and overlap at every width and at 24 pt, the
//! primary staying last, More ▾ below 1100, stage-tab greying, commands,
//! anchors, readability in three themes, glyphs, and the Write / Assemble
//! status lines of SS §8.3.

use super::fixtures::{self, Fixture, click_at, context, frame};
use super::*;
use crate::assemble_stage;
use crate::build_report::{Lint, LintKind};
use crate::commands::{EditorCommand, ShellWindow};
use crate::panels::testing::audit::assert_readable;
use crate::run_controls::PrimaryKind;
use crate::settings::ThemeChoice;
use crate::status_bar::{NoteKind, StatusLine, StatusRole};
use crate::write_stage;
use eframe::egui::{self, FontFamily};
use mips_core::syscalls::TextEncoding;
use mips_core::{Diagnostic, SourceLoc};
use std::time::Duration;

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

/// The fixture and Run controls of each stage's board state.
fn board(stage: Stage) -> (Fixture, RunControls) {
    let fx = match stage {
        Stage::Write => Fixture::new(fixtures::FACT).edited(),
        Stage::Assemble | Stage::Run => Fixture::new(fixtures::FACT).assembled(&["fact.asm", "macros.asm"], 0),
    };
    let mut fx = fx;
    fx.ui.edit_can_undo = true;
    (fx, fixtures::paused())
}

fn rect_of(layout: &HeaderLayout, part: Part) -> Option<Rect> {
    layout.parts.iter().find(|(p, _)| *p == part).map(|(_, r)| *r)
}

/// No two parts overlap, everything stays on screen, and the primary is the
/// last control (only the hint and Speed follow it).
fn assert_tidy(layout: &HeaderLayout, width: f32, what: &str) {
    for (i, (a, ra)) in layout.parts.iter().enumerate() {
        assert!(ra.left() >= -0.5 && ra.right() <= width + 0.5, "{what}: {a:?} {ra:?} leaves the {width} px header");
        for (b, rb) in &layout.parts[i + 1..] {
            let overlap = ra.intersect(*rb);
            assert!(overlap.width() <= 0.5 || overlap.height() <= 0.5, "{what}: {a:?} {ra:?} overlaps {b:?} {rb:?}");
        }
    }
    let primary = rect_of(layout, Part::Primary).expect("a primary");
    for (part, r) in &layout.parts {
        if matches!(part, Part::Control(_) | Part::More) {
            assert!(r.right() <= primary.left() + 0.5, "{what}: {part:?} {r:?} is after the primary {primary:?}");
        }
        if matches!(part, Part::Breakpoints | Part::Gear | Part::Help) {
            assert!(r.left() >= primary.right(), "{what}: {part:?} is before the primary");
        }
    }
}

#[test]
fn fit_picks_the_first_arrangement_that_fits() {
    let w = FitWidths {
        available: 1000.0,
        gap: 14.0,
        controls: vec![80.0, 60.0, 70.0, 60.0, 70.0],
        order: Vec::new(),
        more: 70.0,
        primary: 100.0,
        hint: None,
        speed: Some((110.0, 70.0)),
        breakpoints: Some((120.0, 50.0)),
        right: 76.0,
    };
    let full = fit(Stage::Run, LayoutMode::Wide, &w);
    assert_eq!(full, HeaderFit { short: false, more: vec![], extras_in_more: false, hint: false });
    assert!(w.needed(&full) <= 1000.0);
    // Medium starts with the short labels; Compact with More ▾ (Out, Reset, Speed, Breakpoints).
    assert!(fit(Stage::Run, LayoutMode::Medium, &w).short);
    let compact = fit(Stage::Run, LayoutMode::Compact, &w);
    assert_eq!((compact.more.clone(), compact.extras_in_more), (vec![3, 4], true));
    // Too narrow: Over, then Step move in too.
    let narrow = FitWidths { available: w.needed(&compact) - 1.0, ..w.clone() };
    assert_eq!(fit(Stage::Run, LayoutMode::Compact, &narrow).more, vec![2, 3, 4]);
    let narrower = FitWidths { available: 360.0, ..w.clone() };
    assert_eq!(fit(Stage::Run, LayoutMode::Compact, &narrower).more, vec![1, 2, 3, 4]);
    // Nothing fits: the most compact arrangement.
    let tiny = FitWidths { available: 10.0, ..w.clone() };
    assert_eq!(fit(Stage::Run, LayoutMode::Wide, &tiny).more, vec![0, 1, 2, 3, 4]);

    // Write: the hint goes first, then Find, Redo, Undo.
    let write = FitWidths {
        available: 900.0,
        controls: vec![50.0, 60.0, 90.0, 70.0, 70.0, 90.0],
        order: vec![5, 4, 3, 2, 1, 0],
        hint: Some(150.0),
        speed: None,
        breakpoints: None,
        ..w.clone()
    };
    let all = fit(Stage::Write, LayoutMode::Wide, &write);
    assert!(all.hint && all.more.is_empty(), "{all:?}");
    let no_hint =
        fit(Stage::Write, LayoutMode::Compact, &FitWidths { available: write.needed(&all) - 1.0, ..write.clone() });
    assert!(!no_hint.hint && no_hint.more.is_empty(), "{no_hint:?}");
    let find =
        fit(Stage::Write, LayoutMode::Compact, &FitWidths { available: write.needed(&no_hint) - 1.0, ..write.clone() });
    assert_eq!(find.more, vec![5]);
}

#[test]
fn header_controls_fit_and_never_overlap() {
    for (body, widths) in [(14.0, &[1440.0, 1280.0, 1024.0, 960.0][..]), (24.0, &[1440.0, 1280.0, 1024.0, 960.0][..])] {
        let ctx = context(ThemeChoice::Light, body);
        for stage in Stage::ALL {
            let (fx, run) = board(stage);
            for &width in widths {
                let _ = frame(&ctx, &fx, stage, &run, width, Vec::new());
                let (layout, _, _) = frame(&ctx, &fx, stage, &run, width, Vec::new());
                assert_tidy(&layout, width, &format!("{stage:?} at {width} px, {body} pt"));
                let primary = rect_of(&layout, Part::Primary).unwrap();
                assert!(primary.width() > 40.0, "{stage:?} {width} {body}: the primary is drawn");
            }
        }
    }
}

#[test]
fn continue_is_always_last() {
    let states = [fixtures::paused(), fixtures::ready_histstart(), fixtures::running(), fixtures::paused_histoff()];
    for body in [14.0, 20.0, 24.0] {
        let ctx = context(ThemeChoice::Light, body);
        let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
        for run in &states {
            for width in [1440.0, 1360.0, 1280.0, 1100.0, 1024.0, 960.0] {
                let _ = frame(&ctx, &fx, Stage::Run, run, width, Vec::new());
                let (layout, _, _) = frame(&ctx, &fx, Stage::Run, run, width, Vec::new());
                let primary = rect_of(&layout, Part::Primary).unwrap();
                let last = layout
                    .parts
                    .iter()
                    .filter(|(p, _)| matches!(p, Part::Control(_) | Part::More | Part::Primary))
                    .max_by(|a, b| a.1.right().total_cmp(&b.1.right()))
                    .unwrap();
                assert_eq!(last.0, Part::Primary, "{} at {width} px, {body} pt", run.primary.label);
                assert!(primary.right() < width, "on screen");
            }
        }
    }
}

#[test]
fn more_menu_below_1100() {
    let ctx = context(ThemeChoice::Light, 14.0);
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    let run = fixtures::paused();
    let layout_at = |width: f32| {
        let _ = frame(&ctx, &fx, Stage::Run, &run, width, Vec::new());
        frame(&ctx, &fx, Stage::Run, &run, width, Vec::new()).0
    };
    // Wide: every control, full labels.
    let wide = layout_at(1440.0);
    assert!(!wide.fit.short && !wide.fit.has_more());
    assert!(rect_of(&wide, Part::Speed).is_some() && rect_of(&wide, Part::Breakpoints).is_some());
    // Medium: short Speed and Breakpoints, no More ▾.
    let medium = layout_at(1280.0);
    assert!(medium.fit.short && !medium.fit.has_more(), "{:?}", medium.fit);
    let medium_bp = rect_of(&medium, Part::Breakpoints).unwrap();
    assert!(medium_bp.width() < rect_of(&wide, Part::Breakpoints).unwrap().width());
    // Compact: Out, Reset, Speed and Breakpoints are in More ▾, which sits before the primary.
    for width in [1099.0, 1024.0] {
        let compact = layout_at(width);
        assert!(compact.fit.extras_in_more, "{width}: {:?}", compact.fit);
        assert!(compact.fit.more.contains(&3) && compact.fit.more.contains(&4));
        let more = rect_of(&compact, Part::More).expect("More ▾");
        assert!(more.right() <= rect_of(&compact, Part::Primary).unwrap().left());
        for gone in [Part::Control(3), Part::Control(4), Part::Speed, Part::Breakpoints] {
            assert!(rect_of(&compact, gone).is_none(), "{width}: {gone:?} is in More ▾");
        }
        // The Breakpoints window anchors under More ▾.
        assert_eq!(compact.response.anchors.breakpoints, Some(more));
    }
    // At 1024 (board SysNarrow1024) Back, Step and Over stay.
    let narrow = layout_at(1024.0);
    for kept in [Part::Control(0), Part::Control(1), Part::Control(2)] {
        assert!(rect_of(&narrow, kept).is_some(), "{kept:?}");
    }
}

#[test]
fn the_more_menu_runs_its_rows() {
    let ctx = context(ThemeChoice::Light, 14.0);
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    let run = fixtures::paused();
    let (layout, _, _) = frame(&ctx, &fx, Stage::Run, &run, 1024.0, Vec::new());
    let more = rect_of(&layout, Part::More).unwrap();
    let _ = frame(&ctx, &fx, Stage::Run, &run, 1024.0, click_at(more.center()));
    // The popup measures itself, then shows.
    for _ in 0..2 {
        let _ = frame(&ctx, &fx, Stage::Run, &run, 1024.0, Vec::new());
    }
    let (_, _, output) = frame(&ctx, &fx, Stage::Run, &run, 1024.0, Vec::new());
    let painted = painted_text(&output);
    for row in [menus::STEP_OUT_LABEL, "F11", "Reset", "F12", "Speed: 30/s", "Breakpoints… (1)"] {
        assert!(painted.contains(row), "{row:?} in the More menu: {painted}");
    }
    // Click "Step out" (the app menu's label, R59).
    let row = text_center(&output, menus::STEP_OUT_LABEL).expect("the Step out row");
    let (_, commands, _) = frame(&ctx, &fx, Stage::Run, &run, 1024.0, click_at(row));
    assert_eq!(commands, vec![Command::Act(Action::StepOut)]);
}

/// Open More ▾ in `stage` at `width` and click its row `row`; returns the
/// painted menu text and the commands of the click.
fn more_row(ctx: &egui::Context, fx: &Fixture, stage: Stage, width: f32, row: &str) -> (String, Vec<Command>) {
    let run = fixtures::paused();
    let _ = frame(ctx, fx, stage, &run, width, Vec::new());
    let (layout, _, _) = frame(ctx, fx, stage, &run, width, Vec::new());
    let more =
        rect_of(&layout, Part::More).unwrap_or_else(|| panic!("{stage:?} at {width}: More ▾ ({:?})", layout.fit));
    let _ = frame(ctx, fx, stage, &run, width, click_at(more.center()));
    for _ in 0..2 {
        let _ = frame(ctx, fx, stage, &run, width, Vec::new());
    }
    let (_, _, output) = frame(ctx, fx, stage, &run, width, Vec::new());
    let at = text_center(&output, row).unwrap_or_else(|| panic!("{row:?} in the More menu"));
    let (_, commands, _) = frame(ctx, fx, stage, &run, width, click_at(at));
    (painted_text(&output), commands)
}

#[test]
fn write_and_assemble_move_controls_into_more() {
    // Write at 1024: the hint goes, then Find and Redo move into More ▾.
    let ctx = context(ThemeChoice::Light, 14.0);
    let mut fx = Fixture::new(fixtures::FACT).edited();
    fx.ui.edit_can_undo = true;
    let (painted, commands) = more_row(&ctx, &fx, Stage::Write, 1024.0, "Find");
    assert!(painted.contains("Ctrl+F"), "{painted}");
    assert_eq!(commands, vec![Command::Editor(EditorCommand::Find)]);
    // Assemble at 24 pt: Export dump… in More ▾ opens the Export sheet.
    let ctx = context(ThemeChoice::Light, 24.0);
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    let (_, commands) = more_row(&ctx, &fx, Stage::Assemble, 1440.0, "Export dump…");
    assert_eq!(commands, vec![Command::Act(Action::OpenExportSheet(None))]);
}

#[test]
fn very_large_text_draws_tight_until_it_fits_again() {
    let ctx = context(ThemeChoice::Light, 24.0);
    let fx = Fixture::new(fixtures::FACT).edited();
    let run = fixtures::paused();
    let layout = |width: f32| {
        let _ = frame(&ctx, &fx, Stage::Write, &run, width, Vec::new());
        frame(&ctx, &fx, Stage::Write, &run, width, Vec::new()).0
    };
    assert!(!layout(1440.0).tight);
    let narrow = layout(960.0);
    assert!(narrow.tight, "960 px at 24 pt is tight");
    assert_tidy(&narrow, 960.0, "tight");
    // R89: tight, the divider gives its room to the logo, which keeps its gap
    // from the stage tabs (in every stage).
    assert!(rect_of(&narrow, Part::Divider).is_none(), "no divider when tight");
    for stage in [Stage::Write, Stage::Assemble, Stage::Run] {
        let _ = frame(&ctx, &fx, stage, &run, 960.0, Vec::new());
        let (layout, _, output) = frame(&ctx, &fx, stage, &run, 960.0, Vec::new());
        assert!(layout.tight, "{stage:?}");
        assert_tidy(&layout, 960.0, "tight");
        let logo_right = text_rect(&output, APP_BRAND).expect("the logo").right();
        let tabs = rect_of(&layout, Part::StageTabs).expect("the stage tabs");
        assert!(tabs.left() - logo_right >= TIGHT_LOGO_GAP - 1.0, "{stage:?}: {logo_right} → {tabs:?}");
    }
    // Back at full width: normal again (and stays so).
    assert!(!layout(1440.0).tight);
    assert!(!layout(1440.0).tight);
}

/// The rect of the painted text `needle` (a whole galley), if painted.
fn text_rect(output: &egui::FullOutput, needle: &str) -> Option<egui::Rect> {
    fn find(shape: &egui::Shape, needle: &str) -> Option<egui::Rect> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == needle => Some(t.galley.rect.translate(t.pos.to_vec2())),
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, needle)),
            _ => None,
        }
    }
    output.shapes.iter().find_map(|c| find(&c.shape, needle))
}

/// The centre of the painted text `needle` (a whole galley), if painted.
fn text_center(output: &egui::FullOutput, needle: &str) -> Option<egui::Pos2> {
    fn find(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
        match shape {
            egui::Shape::Text(t) if t.galley.text() == needle => Some(t.pos + t.galley.rect.center().to_vec2()),
            egui::Shape::Vec(shapes) => shapes.iter().find_map(|s| find(s, needle)),
            _ => None,
        }
    }
    output.shapes.iter().find_map(|c| find(&c.shape, needle))
}

/// Every text painted in a frame, joined.
fn painted_text(output: &egui::FullOutput) -> String {
    let mut out = String::new();
    for clipped in &output.shapes {
        collect_text(&clipped.shape, &mut out);
    }
    out
}

fn collect_text(shape: &egui::Shape, out: &mut String) {
    match shape {
        egui::Shape::Text(t) => {
            out.push_str(t.galley.text());
            out.push('\n');
        }
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_text(s, out)),
        _ => {}
    }
}

#[test]
fn stage_tab_greying() {
    // Blank: Assemble and Run greyed, "— nothing assembled yet".
    let blank = Fixture::empty();
    assert_eq!(stage_greying(&blank.doc), [false, true, true]);
    let tips = stage_tips(&blank.doc, stage_greying(&blank.doc));
    assert_eq!(tips[0], "Write the program (Ctrl+1)");
    assert_eq!(tips[1], "See the machine code and memory layout (Ctrl+2) — nothing assembled yet");
    assert_eq!(tips[2], "Run and inspect the program (Ctrl+3) — nothing assembled yet");
    // Failed: only Run greyed.
    let failed = Fixture::new(fixtures::FACT).failed(&["fact.asm"], 3, 1, &[]);
    assert_eq!(stage_greying(&failed.doc), [false, false, true]);
    assert_eq!(
        stage_tips(&failed.doc, stage_greying(&failed.doc))[2],
        "Run and inspect the program (Ctrl+3) — the last assembly failed"
    );
    // Never assembled and assembled: nothing greyed (F5 assembles first).
    assert_eq!(stage_greying(&Fixture::new(fixtures::FACT).doc), [false; 3]);
    assert_eq!(stage_greying(&Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).doc), [false; 3]);

    // A greyed tab is still clickable.
    let ctx = context(ThemeChoice::Light, 14.0);
    let run = fixtures::paused();
    let (layout, _, _) = frame(&ctx, &blank, Stage::Write, &run, 1440.0, Vec::new());
    let tabs = rect_of(&layout, Part::StageTabs).unwrap();
    let (_, commands, _) =
        frame(&ctx, &blank, Stage::Write, &run, 1440.0, click_at(egui::pos2(tabs.right() - 10.0, tabs.center().y)));
    assert_eq!(commands, vec![Command::Act(Action::SwitchStage(Stage::Run))]);
    // Clicking the shown stage does nothing.
    let (_, commands, _) =
        frame(&ctx, &blank, Stage::Write, &run, 1440.0, click_at(egui::pos2(tabs.left() + 10.0, tabs.center().y)));
    assert!(commands.is_empty(), "{commands:?}");
}

/// Click the centre of `part` in a fresh frame and return the commands.
fn click_part(ctx: &egui::Context, fx: &Fixture, stage: Stage, run: &RunControls, part: Part) -> Vec<Command> {
    let (layout, _, _) = frame(ctx, fx, stage, run, 1440.0, Vec::new());
    let (layout2, _, _) = frame(ctx, fx, stage, run, 1440.0, Vec::new());
    assert_eq!(rect_of(&layout, part), rect_of(&layout2, part), "{part:?} is stable");
    let at = rect_of(&layout2, part).unwrap_or_else(|| panic!("{part:?} drawn")).center();
    let (_, commands, _) = frame(ctx, fx, stage, run, 1440.0, click_at(at));
    // Close whatever the click opened.
    let _ = frame(
        ctx,
        fx,
        stage,
        run,
        1440.0,
        vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
    );
    commands
}

#[test]
fn buttons_give_their_commands() {
    let ctx = context(ThemeChoice::Light, 14.0);
    let run = fixtures::paused();
    let mut write = Fixture::new(fixtures::FACT).edited();
    write.ui.edit_can_undo = true;
    let cases = [
        (Part::Control(0), Command::Act(Action::NewFile)),
        (Part::Control(1), Command::Act(Action::OpenFile)),
        (Part::Control(2), Command::Act(Action::Save)),
        (Part::Control(3), Command::Editor(EditorCommand::Undo)),
        (Part::Control(5), Command::Editor(EditorCommand::Find)),
        (Part::Primary, Command::Act(Action::Assemble)),
        (Part::Gear, Command::OpenWindow(ShellWindow::Settings(None))),
        (Part::Help, Command::OpenWindow(ShellWindow::Reference(None))),
    ];
    for (part, command) in cases {
        assert_eq!(click_part(&ctx, &write, Stage::Write, &run, part), vec![command], "Write {part:?}");
    }
    // Redo is off (nothing to redo): no command.
    assert!(click_part(&ctx, &write, Stage::Write, &run, Part::Control(4)).is_empty());

    let asm = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    for (part, command) in [
        (Part::Control(0), Command::Act(Action::Assemble)),
        (Part::Control(2), Command::Act(Action::SwitchStage(Stage::Write))),
        (Part::Primary, Command::Act(Action::Run)),
    ] {
        assert_eq!(click_part(&ctx, &asm, Stage::Assemble, &run, part), vec![command], "Assemble {part:?}");
    }
    // Export dump… opens the Export menu (no command of its own).
    assert!(click_part(&ctx, &asm, Stage::Assemble, &run, Part::Control(1)).is_empty());

    for (part, command) in [
        (Part::Control(0), Command::Act(Action::StepBack)),
        (Part::Control(1), Command::Act(Action::Step)),
        (Part::Control(2), Command::Act(Action::StepOver)),
        (Part::Control(3), Command::Act(Action::StepOut)),
        (Part::Control(4), Command::Act(Action::Reset)),
        (Part::Primary, Command::Act(Action::Run)),
        (Part::Breakpoints, Command::Act(Action::ShowBreakpoints)),
    ] {
        assert_eq!(click_part(&ctx, &asm, Stage::Run, &run, part), vec![command], "Run {part:?}");
    }
    let running = fixtures::running();
    assert_eq!(click_part(&ctx, &asm, Stage::Run, &running, Part::Primary), vec![Command::Act(Action::Pause)]);
    // Back is off while running.
    assert!(click_part(&ctx, &asm, Stage::Run, &running, Part::Control(0)).is_empty());
}

#[test]
fn the_speed_menu_sets_the_speed() {
    let ctx = context(ThemeChoice::Light, 14.0);
    let mut fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    fx.ui.speed = 30;
    let run = fixtures::paused();
    let (layout, _, _) = frame(&ctx, &fx, Stage::Run, &run, 1440.0, Vec::new());
    let speed = rect_of(&layout, Part::Speed).unwrap();
    let (_, commands, _) = frame(&ctx, &fx, Stage::Run, &run, 1440.0, click_at(speed.center()));
    assert!(commands.is_empty());
    for _ in 0..2 {
        let _ = frame(&ctx, &fx, Stage::Run, &run, 1440.0, Vec::new());
    }
    let (_, _, output) = frame(&ctx, &fx, Stage::Run, &run, 1440.0, Vec::new());
    let painted = painted_text(&output);
    for preset in ["1 instr/s", "30 instr/s", "1,000 instr/s", "Max"] {
        assert!(painted.contains(preset), "{preset}: {painted}");
    }
    let at = text_center(&output, "1,000 instr/s").expect("the 1,000 row");
    let (_, commands, _) = frame(&ctx, &fx, Stage::Run, &run, 1440.0, click_at(at));
    assert_eq!(commands, vec![Command::SetSpeed(1_000)]);
}

#[test]
fn the_logo_opens_the_app_menu() {
    let ctx = context(ThemeChoice::Light, 14.0);
    let fx = Fixture::new(fixtures::FACT);
    let run = fixtures::paused();
    let (layout, _, _) = frame(&ctx, &fx, Stage::Write, &run, 1440.0, Vec::new());
    let logo = rect_of(&layout, Part::Logo).unwrap();
    assert!(logo.height() >= 39.0, "40 px box: {logo:?}");
    let popup = Popup::default_response_id(&layout.response.logo);
    assert!(!Popup::is_id_open(&ctx, popup));
    let _ = frame(&ctx, &fx, Stage::Write, &run, 1440.0, click_at(logo.center()));
    assert!(Popup::is_id_open(&ctx, popup), "the app menu is open");
    // Open: the logo box is filled with primary_bg.
    let (_, _, output) = frame(&ctx, &fx, Stage::Write, &run, 1440.0, Vec::new());
    let p = crate::theme::LIGHT;
    let filled = output.shapes.iter().any(|c| match &c.shape {
        egui::Shape::Rect(r) => r.fill == p.primary_bg && (r.rect.center() - logo.center()).length() < 1.0,
        _ => false,
    });
    assert!(filled, "the open logo is filled with primary_bg");
}

#[test]
fn anchors_are_filled() {
    let ctx = context(ThemeChoice::Light, 14.0);
    let run = fixtures::paused();
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    for stage in Stage::ALL {
        let (layout, _, _) = frame(&ctx, &fx, stage, &run, 1440.0, Vec::new());
        let anchors = layout.response.anchors;
        assert_eq!(anchors.gear, rect_of(&layout, Part::Gear));
        assert_eq!(anchors.help, rect_of(&layout, Part::Help));
        assert!(anchors.gear.unwrap().right() <= anchors.help.unwrap().left(), "gear, then ?");
        if stage == Stage::Run {
            assert_eq!(anchors.breakpoints, rect_of(&layout, Part::Breakpoints));
            assert!(anchors.breakpoints.is_some());
        } else {
            assert_eq!(anchors.breakpoints, None);
        }
    }
}

#[test]
fn back_explains_itself_with_the_dark_tip() {
    let ctx = context(ThemeChoice::Light, 14.0);
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    let run = fixtures::ready_histstart();
    let (layout, _, _) = frame(&ctx, &fx, Stage::Run, &run, 1440.0, Vec::new());
    let back = rect_of(&layout, Part::Control(0)).unwrap();
    let hover = vec![egui::Event::PointerMoved(back.center())];
    let _ = frame(&ctx, &fx, Stage::Run, &run, 1440.0, hover.clone());
    let (_, _, output) = frame(&ctx, &fx, Stage::Run, &run, 1440.0, Vec::new());
    let painted = painted_text(&output);
    assert!(painted.contains("Nothing to undo yet"), "{painted}");
    assert!(painted.contains("Back is disabled until something has run"), "{painted}");
}

#[test]
fn the_header_is_readable_in_three_themes() {
    for theme in THEMES {
        let ctx = context(theme, 14.0);
        let p = crate::theme::ThemeId::from_visuals(&ctx.global_style().visuals).palette();
        for stage in Stage::ALL {
            for (fx, run) in [board(stage), (Fixture::empty(), fixtures::ready_histstart())] {
                for width in [1440.0, 1280.0, 1024.0] {
                    let _ = frame(&ctx, &fx, stage, &run, width, Vec::new());
                    let (_, _, output) = frame(&ctx, &fx, stage, &run, width, Vec::new());
                    assert_readable(&ctx, &output);
                    // The header's own fill and rule come from the tokens.
                    let fill = output.shapes.iter().any(|c| match &c.shape {
                        egui::Shape::Rect(r) => r.fill == p.panel && r.rect.width() >= width - 1.0,
                        _ => false,
                    });
                    assert!(fill, "{theme:?} {stage:?}: panel fill");
                }
            }
        }
        // The failed and stale Assemble headers (error and hi_ink hints).
        for fx in [
            Fixture::new(fixtures::FACT).failed(&["fact.asm"], 3, 1, &[]),
            Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).stale(2),
            Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 5),
        ] {
            let run = fixtures::paused();
            let _ = frame(&ctx, &fx, Stage::Assemble, &run, 1440.0, Vec::new());
            let (_, _, output) = frame(&ctx, &fx, Stage::Assemble, &run, 1440.0, Vec::new());
            assert_readable(&ctx, &output);
        }
    }
}

/// Every non-ASCII char of the header and status strings renders: egui's
/// fonts have it, or `wb::icons` paints it.
#[test]
fn header_glyphs_render() {
    let ctx = context(ThemeChoice::Light, 14.0);
    let mut strings: Vec<String> = vec![
        APP_BRAND.into(),
        SPEED_TIP.into(),
        "More ▾".into(),
        "Speed 30/s ▾".into(),
        "30/s ▾".into(),
        "Breakpoints… (1)".into(),
        "Speed: 30/s".into(),
    ];
    strings.extend(STAGE_TIPS.iter().map(|s| s.to_string()));
    strings.extend(RUN_MENU_NAMES.iter().map(|s| s.to_string()));
    for run in [fixtures::paused(), fixtures::running(), fixtures::ready_histstart()] {
        for ctl in [&run.back, &run.step, &run.over, &run.out, &run.reset] {
            strings.push(ctl.label.to_string());
        }
        strings.push(run.primary.label.to_string());
    }
    strings.push(fixtures::primary(PrimaryKind::RunAgain).label.to_string());
    let fixtures = [
        Fixture::new(fixtures::FACT).edited(),
        Fixture::empty(),
        Fixture::new(fixtures::FACT).assembled(&["fact.asm", "macros.asm"], 5),
        Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).stale(2),
        Fixture::new(fixtures::FACT).failed(&["fact.asm", "a.asm"], 3, 1, &["b.asm"]),
    ];
    let mut status = Vec::new();
    for fx in &fixtures {
        let inputs = fx.inputs();
        for model in [write_stage::header(&inputs), assemble_stage::header(&inputs)] {
            for c in model.controls.iter().chain([&model.primary]) {
                strings.extend([c.label.clone()]);
                strings.extend(c.tooltip.clone());
                strings.extend(c.disabled_reason.clone());
            }
            strings.extend(model.hint.map(|h| h.0));
        }
        for line in [write_stage::status(&inputs), assemble_stage::status(&inputs)] {
            status.extend(line.lead.map(|l| l.text));
            status.extend(line.items.into_iter().map(|i| i.text));
            status.push(line.right);
        }
    }
    status.push(write_stage::fix_errors_text(212, Some("LINE 1,186")));
    status.push(write_stage::prompt_text("opening lab2.asm"));
    strings.push(assemble_stage::stale_strip_text(None, Some("10:42"), Some(2)));
    let check = |family: &FontFamily, text: &str| {
        let missing: Vec<char> = crate::wb::text::missing_glyphs(&ctx, family, text)
            .into_iter()
            .filter(|c| crate::wb::icons::glyph_icon(*c).is_none())
            .collect();
        assert!(missing.is_empty(), "{text:?} needs {missing:?}");
    };
    for s in &strings {
        check(&FontFamily::Proportional, s);
    }
    // The status bar sets its text in mono.
    for s in &status {
        check(&FontFamily::Monospace, s);
    }
}

// ---------------------------------------------------------------- SS §8.3 status lines

fn texts(line: &StatusLine) -> Vec<&str> {
    line.items.iter().map(|i| i.text.as_str()).collect()
}

fn lead(line: &StatusLine) -> Option<(Icon, &str, StatusRole)> {
    line.lead.as_ref().map(|l| (l.icon, l.text.as_str(), l.role))
}

fn hhmm(t: std::time::SystemTime) -> String {
    time_label(t, fixtures::now()).to_uppercase()
}

/// Every row of SS §8.3 (and the WA §3.2 / §5.2 rows), through
/// `write_stage::status` and `assemble_stage::status`.
#[test]
fn write_and_assemble_lines() {
    // ---- Write
    // editing: unsaved, one error.
    let mut fx = Fixture::new(fixtures::FACT).edited();
    fx.problem_counts = (1, 0);
    let line = write_stage::status(&fx.inputs());
    assert_eq!(lead(&line), None, "Write has no lead");
    assert_eq!(texts(&line), ["EDITING", "FACT.ASM · UNSAVED", "NOT ASSEMBLED"]);
    assert_eq!(line.right, "FIX 1 ERROR TO ASSEMBLE (F3)");
    assert!(!line.right_is_note);

    // empty
    let line = write_stage::status(&Fixture::empty().inputs());
    assert_eq!(texts(&line), ["EDITING", "UNTITLED.ASM", "EMPTY"]);
    assert_eq!(line.right, "WRITE SOME CODE, THEN ASSEMBLE (F3)");

    // large: 3 files, 212 errors, the first on line 1,186.
    let mut fx = Fixture::new(fixtures::FACT).edited();
    fx.file_label = "sorting_lab.asm".into();
    fx.doc.live.revision = fx.doc.revision;
    fx.doc.live.files = ["sorting_lab.asm", "io.asm", "macros.asm"]
        .iter()
        .map(|n| mips_core::program::SourceFile { name: (*n).into(), path: None })
        .collect();
    fx.doc.live.diagnostics =
        vec![Diagnostic::error(SourceLoc::new(1, 3), "x"), Diagnostic::error(SourceLoc::new(0, 1186), "y")];
    fx.problem_counts = (212, 4);
    let line = write_stage::status(&fx.inputs());
    assert_eq!(texts(&line), ["EDITING", "SORTING_LAB.ASM · UNSAVED", "3 FILES"]);
    assert_eq!(line.right, "FIX 212 ERRORS TO ASSEMBLE — START WITH LINE 1,186");

    // hover / navigate: the editor's hint.
    let mut fx = Fixture::new(fixtures::FACT).edited();
    fx.editor_hint = Some("Hover for help · F1 opens the Reference".into());
    let line = write_stage::status(&fx.inputs());
    assert_eq!(texts(&line), ["EDITING", "FACT.ASM · UNSAVED", "NOT ASSEMBLED"]);
    assert_eq!(line.right, "HOVER FOR HELP · F1 OPENS THE REFERENCE");
    fx.editor_hint = Some("ENTER GOES TO LINE 54 · ESC CLOSES".into());
    assert_eq!(write_stage::status(&fx.inputs()).right, "ENTER GOES TO LINE 54 · ESC CLOSES");

    // encoding
    let mut fx = Fixture::new(fixtures::FACT);
    fx.doc.encoding = TextEncoding::Utf16Le;
    let line = write_stage::status(&fx.inputs());
    assert_eq!(texts(&line), ["EDITING", "FACT.ASM", "CONVERTED FROM UTF-16 (LITTLE-ENDIAN)"]);
    assert_eq!(line.right, "CTRL+S SAVES IT AS UTF-8");
    fx.doc.encoding_notice_dismissed = true;
    assert_eq!(texts(&write_stage::status(&fx.inputs()))[2], "NOT ASSEMBLED");

    // unsaved prompt open: no third item.
    let mut fx = Fixture::new(fixtures::FACT).edited();
    fx.pending_prompt = Some("opening lab2.asm".into());
    let line = write_stage::status(&fx.inputs());
    assert_eq!(texts(&line), ["EDITING", "FACT.ASM · UNSAVED"]);
    assert_eq!(line.right, "OPENING LAB2.ASM…");
    assert_eq!(write_stage::prompt_text("creating a new file"), "CREATING A NEW FILE…");
    assert_eq!(write_stage::prompt_text("opening the example"), "OPENING THE EXAMPLE…");
    assert_eq!(write_stage::prompt_text("quitting"), "CLOSING…");

    // assembled and up to date
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    let line = write_stage::status(&fx.inputs());
    assert_eq!(texts(&line), ["EDITING", "FACT.ASM", &format!("ASSEMBLED {}", hhmm(fixtures::built_at()))]);
    assert_eq!(line.right, "F5 RUN · F7 STEP");

    // assembled, then edited: changed since the build (R27), not since the first edit.
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).stale(2);
    let line = write_stage::status(&fx.inputs());
    let since = hhmm(fixtures::built_at());
    assert_eq!(texts(&line), ["EDITING", "FACT.ASM · UNSAVED", &format!("CHANGED SINCE {since}")]);
    assert_eq!(line.right, "F3 RE-ASSEMBLES");

    // default: not assembled, no errors
    let line = write_stage::status(&Fixture::new(fixtures::FACT).inputs());
    assert_eq!(texts(&line), ["EDITING", "FACT.ASM", "NOT ASSEMBLED"]);
    assert_eq!(line.right, "PRESS F3 TO ASSEMBLE");

    // program running: editing locked
    let mut fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    fx.ui.running = true;
    let line = write_stage::status(&fx.inputs());
    assert_eq!(texts(&line)[0], "EDITING LOCKED");
    assert_eq!(line.right, "PAUSE (F6) TO EDIT");

    // a live note replaces the right text (caps, mnemonics kept)
    let mut fx = Fixture::new(fixtures::FACT);
    fx.note = Some(Note { text: "Breakpoint set at line 4 (AdEL)".into(), kind: NoteKind::Info, until: 9.0 });
    let line = write_stage::status(&fx.inputs());
    assert_eq!(line.right, "BREAKPOINT SET AT LINE 4 (AdEL)");
    assert!(line.right_is_note);
    // … but not the pending prompt.
    fx.pending_prompt = Some("quitting".into());
    assert_eq!(write_stage::status(&fx.inputs()).right, "CLOSING…");

    // ---- Assemble
    // ok: one unused-label lint counts as a warning, the look stays ok.
    let mut fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm", "macros.asm"], 0);
    fx.doc.live.revision = fx.doc.revision;
    fx.doc.live.lints =
        vec![Lint { kind: LintKind::UnusedLabel, loc: SourceLoc::new(0, 2), text: "unused".into(), fix: None }];
    let line = assemble_stage::status(&fx.inputs());
    assert_eq!(lead(&line), Some((Icon::Dot, "ASSEMBLED", StatusRole::Ok)));
    assert_eq!(texts(&line), ["FACT.ASM + MACROS.ASM", "0 ERRORS · 1 WARNING", "ENTRY main @ 0x00400000"]);
    assert_eq!(line.right, "READY · F5 RUN · F7 STEP");

    // warnings
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm", "macros.asm"], 5);
    let line = assemble_stage::status(&fx.inputs());
    assert_eq!(lead(&line), Some((Icon::Triangle, "ASSEMBLED · 5 WARNINGS", StatusRole::Warn)));
    assert_eq!(texts(&line), ["FACT.ASM + MACROS.ASM", "0 ERRORS · 5 WARNINGS", "ENTRY main @ 0x00400000"]);
    assert_eq!(line.right, "READY · F5 RUN · F7 STEP");

    // failed
    let fx = Fixture::new(fixtures::FACT).failed(&["fact.asm"], 3, 1, &[]);
    let line = assemble_stage::status(&fx.inputs());
    assert_eq!(lead(&line), Some((Icon::Cross, "ASSEMBLY FAILED", StatusRole::Error)));
    assert_eq!(texts(&line), ["FACT.ASM", "3 ERRORS · 1 WARNING"]);
    assert_eq!(line.right, "FIX IN WRITE, THEN F3");

    // include missing: one include read, one missing
    let fx = Fixture::new(fixtures::FACT).failed(&["fact.asm", "io.asm"], 3, 0, &["lib/macros.asm"]);
    let line = assemble_stage::status(&fx.inputs());
    assert_eq!(lead(&line), Some((Icon::Cross, "ASSEMBLY FAILED", StatusRole::Error)));
    assert_eq!(texts(&line), ["FACT.ASM + 2 INCLUDES", "MISSING FILE"]);
    assert_eq!(line.right, "LOCATE THE FILE OR FIX THE PATH, THEN F3");

    // stale (auto-assemble on, then off)
    let mut fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).stale(2);
    let line = assemble_stage::status(&fx.inputs());
    assert_eq!(lead(&line), Some((Icon::Refresh, "OUT OF DATE", StatusRole::Warn)));
    assert_eq!(texts(&line), ["FACT.ASM CHANGED (2 EDITS)", &format!("BUILD FROM {}", hhmm(fixtures::built_at()))]);
    assert_eq!(line.right, "F3 RE-ASSEMBLES · F5 RE-ASSEMBLES AND RUNS");
    fx.stale_edits = Some(1);
    fx.settings.auto_assemble = false;
    let line = assemble_stage::status(&fx.inputs());
    assert_eq!(texts(&line)[0], "FACT.ASM CHANGED (1 EDIT)");
    assert_eq!(line.right, "F3 RE-ASSEMBLES");

    // stale: an include changed on disk
    let mut fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm", "macros.asm"], 0);
    fx.doc.includes_changed = true;
    let line = assemble_stage::status(&fx.inputs());
    assert_eq!(texts(&line)[0], "MACROS.ASM CHANGED ON DISK");

    // never assembled
    let line = assemble_stage::status(&Fixture::new(fixtures::FACT).inputs());
    assert_eq!(lead(&line), Some((Icon::Dot, "NOT ASSEMBLED", StatusRole::Fg)));
    assert_eq!(texts(&line), ["FACT.ASM"]);
    assert_eq!(line.right, "PRESS F3 TO ASSEMBLE");

    // a live note replaces the right text
    let mut fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    fx.note = Some(Note { text: "Assembled successfully".into(), kind: NoteKind::Success, until: 1.0 });
    let line = assemble_stage::status(&fx.inputs());
    assert_eq!((line.right.as_str(), line.right_is_note), ("ASSEMBLED SUCCESSFULLY", true));
}

#[test]
fn model_helpers() {
    assert_eq!(counted(1, "ERROR", "ERRORS"), "1 ERROR");
    assert_eq!(counted(0, "ERROR", "ERRORS"), "0 ERRORS");
    assert_eq!(counted(1_204, "STEP", "STEPS"), "1,204 STEPS");
    let now = fixtures::now();
    let t = now - Duration::from_secs(90);
    assert_eq!(time_label(t, now), crate::clock::hh_mm(t).unwrap_or_else(|| crate::clock::ago(t, now)));
    assert_eq!(speed_words(30), "Speed: 30 instructions per second");
    assert_eq!(speed_words(1), "Speed: 1 instruction per second");
    assert_eq!(speed_words(0), "Speed: maximum");
    assert_eq!(primary_kind(crate::run_controls::PrimaryStyle::Ok), ButtonKind::SuccessPrimary);
    assert_eq!(primary_kind(crate::run_controls::PrimaryStyle::Pause), ButtonKind::Pause);
    assert_eq!((group_gap(LayoutMode::Wide), group_gap(LayoutMode::Compact)), (14.0, 12.0));
    assert_eq!((padding(LayoutMode::Wide), padding(LayoutMode::Medium)), (20.0, 16.0));
}
