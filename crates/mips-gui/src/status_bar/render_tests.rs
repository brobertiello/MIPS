//! Drawing the status bar (SS §8.1): colours and readability in the three
//! themes, clicks, spacing, truncation, glyphs, and the shots of every Run
//! board's status bar (PLAN §0 rule 14).

use super::run_tests::{Case, board_cases};
use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::{self, audit};
use crate::settings::ThemeChoice;
use crate::shots::out_dir;
use eframe::egui::epaint::{self, ClippedShape};
use eframe::egui::{Context, Event, FontFamily, Modifiers, PointerButton, Pos2, RawInput, Shape, Vec2};

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

fn screen(w: f32, h: f32) -> RawInput {
    RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))), ..Default::default() }
}

/// A context with the app's fonts and appearance in `theme` that has run one pass.
fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let mut out = ctx.run_ui(screen(1440.0, 200.0), |_| {});
    out.textures_delta.clear();
    ctx
}

/// One frame drawing `lines` stacked from the top; returns the output and the clicks.
fn frame(ctx: &Context, input: RawInput, lines: &[StatusLine]) -> (egui::FullOutput, Vec<StatusClick>) {
    let mut clicks = Vec::new();
    let mut out = ctx.run_ui(input, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        for line in lines {
            clicks.extend(show(ui, line));
        }
    });
    out.textures_delta.clear();
    (out, clicks)
}

/// Every text run painted: (the text it shows, rect, colour). A truncated
/// galley shows fewer glyphs than its job's text, so the glyphs are read.
fn texts(out: &egui::FullOutput) -> Vec<(String, Rect, Color32)> {
    let mut found = Vec::new();
    for ClippedShape { shape, .. } in &out.shapes {
        if let Shape::Text(t) = shape {
            let color =
                if t.galley.job.sections.is_empty() { t.fallback_color } else { t.galley.job.sections[0].format.color };
            let shown: String = t.galley.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|g| g.chr)).collect();
            found.push((shown, t.visual_bounding_rect(), color));
        }
    }
    found
}

/// Rest the pointer at `at` until tooltips show; returns the last frame.
fn hover(ctx: &Context, at: Pos2, size: Vec2, lines: &[StatusLine]) -> egui::FullOutput {
    let mut out = None;
    let start = ctx.input(|i| i.time);
    for i in 0..4 {
        let events = if i == 0 { vec![Event::PointerMoved(at)] } else { vec![] };
        let input = RawInput { events, time: Some(start + 1.0 + f64::from(i)), ..screen(size.x, size.y) };
        out = Some(frame(ctx, input, lines).0);
    }
    out.expect("frames ran")
}

fn find<'a>(texts: &'a [(String, Rect, Color32)], needle: &str) -> &'a (String, Rect, Color32) {
    texts.iter().find(|(t, ..)| t == needle).unwrap_or_else(|| {
        panic!("{needle:?} not painted; painted: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>())
    })
}

fn line_of(board: &str) -> StatusLine {
    board_cases().into_iter().find(|c| c.board == board).unwrap_or_else(|| panic!("{board}")).fx.line()
}

#[test]
fn the_bar_is_status_bg_with_role_coloured_leads_in_three_themes() {
    let cases = board_cases();
    let lines: Vec<StatusLine> = cases.iter().map(|c: &Case| c.fx.line()).collect();
    for theme in THEMES {
        let ctx = themed(theme);
        let p = crate::theme::palette_ctx(&ctx);
        let (out, _) = frame(&ctx, screen(1440.0, 34.0 * lines.len() as f32), &lines);
        audit::assert_readable(&ctx, &out);
        // One 34 px status_bg bar per line, edge to edge.
        let bars: Vec<Rect> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                Shape::Rect(r) if r.fill == p.status_bg => Some(r.rect),
                _ => None,
            })
            .collect();
        assert_eq!(bars.len(), lines.len(), "{theme:?}");
        for (i, bar) in bars.iter().enumerate() {
            assert_eq!(*bar, Rect::from_min_size(pos2(0.0, 34.0 * i as f32), vec2(1440.0, 34.0)), "{theme:?} bar {i}");
        }
        let painted = texts(&out);
        for (c, line) in cases.iter().zip(&lines) {
            let lead = line.lead.as_ref().unwrap();
            assert_eq!(find(&painted, &lead.text).2, role_color(&p, lead.role), "{theme:?} {} lead", c.board);
            for item in &line.items {
                assert_eq!(find(&painted, &item.text).2, p.status_fg, "{theme:?} {}: {}", c.board, item.text);
            }
            assert_eq!(find(&painted, &line.right).2, p.status_fg, "{theme:?} {} right", c.board);
        }
    }
}

#[test]
fn the_lead_icon_is_painted_in_the_lead_colour() {
    let ctx = themed(ThemeChoice::Light);
    let p = crate::theme::palette_ctx(&ctx);
    // ✕ STOPPED: the cross is two strokes in status_error left of the text.
    let line = line_of("WbRunException");
    let (out, _) = frame(&ctx, screen(1440.0, 34.0), std::slice::from_ref(&line));
    let lead = find(&texts(&out), "STOPPED · AdES (5)").1;
    let strokes: Vec<Rect> = out
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            Shape::Path(path) if path.stroke.color == epaint::ColorMode::Solid(p.status_error) => {
                Some(Rect::from_points(&path.points))
            }
            _ => None,
        })
        .collect();
    assert_eq!(strokes.len(), 2, "two strokes of the cross");
    for s in strokes {
        assert!(s.right() < lead.left() && s.left() >= 20.0 - 0.5, "{s:?} left of {lead:?}");
        assert!((s.center().y - lead.center().y).abs() < 3.0, "{s:?} beside {lead:?}");
    }
}

#[test]
fn padding_and_gaps_follow_the_layout_mode() {
    let line = line_of("WbRun");
    for (width, pad, gap) in [(1440.0, 20.0, 22.0), (1280.0, 16.0, 20.0), (1024.0, 16.0, 20.0)] {
        let ctx = themed(ThemeChoice::Light);
        let (out, _) = frame(&ctx, screen(width, 34.0), std::slice::from_ref(&line));
        let painted = texts(&out);
        let lead = find(&painted, "PAUSED").1;
        let pc = find(&painted, "PC 0x00400068").1;
        let step = find(&painted, "STEP 52").1;
        let right = find(&painted, "STEPPED OVER THE CALL (9 INSTRUCTIONS)").1;
        // Glyph bounds sit a little inside the layout boxes.
        assert!((pc.left() - lead.right() - gap).abs() < 2.5, "{width}: lead → PC {:.1}", pc.left() - lead.right());
        assert!((step.left() - pc.right() - gap).abs() < 2.5, "{width}: PC → STEP {:.1}", step.left() - pc.right());
        assert!((width - pad - right.right()).abs() < 2.5, "{width}: right edge {:.1}", right.right());
        // The bullet starts at the padding.
        let dot = out.shapes.iter().find_map(|c| match &c.shape {
            Shape::Circle(circle) => Some(circle.center.x - circle.radius),
            _ => None,
        });
        let dot = dot.expect("the bullet");
        assert!(dot >= pad - 0.5 && dot < pad + 5.0, "{width}: bullet at {dot}");
    }
}

#[test]
fn the_right_text_truncates_first_and_keeps_its_full_text_on_hover() {
    let ctx = themed(ThemeChoice::Light);
    let mut line = line_of("WbRunStress");
    line.right = "SORTING_LAB.ASM + MACROS.ASM + HANDLERS.ASM · 1,856 LINES · 298 LABELS · 14 BREAKPOINTS".into();
    let (out, _) = frame(&ctx, screen(1024.0, 34.0), std::slice::from_ref(&line));
    let painted = texts(&out);
    // The left side is whole.
    for item in &line.items {
        find(&painted, &item.text);
    }
    let history = find(&painted, "HISTORY FULL").1;
    let right = painted.iter().find(|(t, ..)| t.starts_with("SORTING_LAB")).expect("the right text");
    assert!(right.0.ends_with('…') && right.0.len() < line.right.len(), "{:?}", right.0);
    assert!(right.1.left() >= history.right() + 19.0, "the right text never overlaps the items");
    assert!(right.1.right() <= 1024.0 - 16.0 + 1.5, "{:?} ends past the padding", right.1);
    // Hovering the cut text shows all of it (the tooltip wraps it over rows).
    let out = hover(&ctx, right.1.center(), vec2(1024.0, 300.0), std::slice::from_ref(&line));
    let painted = texts(&out);
    let tip: Vec<_> =
        painted.iter().filter(|(t, r, _)| r.top() > 34.0 && !t.is_empty()).map(|(t, ..)| t.clone()).collect();
    let flat = |s: &str| s.split_whitespace().collect::<String>();
    assert_eq!(flat(&tip.concat()), flat(&line.right), "tooltip with the full text");
    // No room at all: nothing on the right, still no overlap.
    let (out, _) = frame(&ctx, screen(560.0, 34.0), std::slice::from_ref(&line));
    let painted = texts(&out);
    assert!(painted.iter().all(|(t, r, _)| !t.starts_with("SORT") || r.right() <= 560.0 - 16.0 + 0.5));
}

#[test]
fn step_opens_statistics_and_pc_focuses_machine() {
    let ctx = themed(ThemeChoice::Light);
    let line = line_of("WbRun");
    let (out, _) = frame(&ctx, screen(1440.0, 34.0), std::slice::from_ref(&line));
    let painted = texts(&out);
    let click_at = |pos: Pos2| {
        let mut clicks = Vec::new();
        let press =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        for events in [vec![Event::PointerMoved(pos)], vec![press(true)], vec![press(false)], vec![]] {
            clicks.extend(frame(&ctx, RawInput { events, ..screen(1440.0, 34.0) }, std::slice::from_ref(&line)).1);
        }
        clicks
    };
    assert_eq!(click_at(find(&painted, "STEP 52").1.center()), [StatusClick::Statistics]);
    assert_eq!(click_at(find(&painted, "PC 0x00400068").1.center()), [StatusClick::Machine]);
    assert_eq!(click_at(find(&painted, "DELAY SLOTS OFF").1.center()), []);
    assert_eq!(click_at(find(&painted, "PAUSED").1.center()), []);
    // The keyboard reaches them too: Tab focuses PC, Enter activates it.
    let key = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    let mut clicks = Vec::new();
    for events in [vec![key(egui::Key::Tab)], vec![key(egui::Key::Enter)], vec![]] {
        clicks.extend(frame(&ctx, RawInput { events, ..screen(1440.0, 34.0) }, std::slice::from_ref(&line)).1);
    }
    assert_eq!(clicks, [StatusClick::Machine]);
}

#[test]
fn hovering_shows_the_item_and_lead_tooltips() {
    let ctx = themed(ThemeChoice::Light);
    let line = line_of("WbRunHistStart");
    let (out, _) = frame(&ctx, screen(1440.0, 300.0), std::slice::from_ref(&line));
    let painted = texts(&out);
    for (needle, tip) in [
        ("HISTORY 0 / 50,000", "How many steps Step Back (F8) can undo (history limit: 50,000)."),
        ("STEP 0", "Instructions executed since the program was loaded or reset."),
        ("READY", "The program is assembled and loaded."),
        ("PC 0x00400000", "Program counter"),
    ] {
        let at = find(&painted, needle).1.center();
        let out = hover(&ctx, at, vec2(1440.0, 300.0), std::slice::from_ref(&line));
        let shown: String = texts(&out).into_iter().filter(|(_, r, _)| r.top() > 34.0).map(|(t, ..)| t).collect();
        let flat = |s: &str| s.split_whitespace().collect::<String>();
        assert!(flat(&shown).starts_with(&flat(tip)), "{needle}: no tooltip starting {tip:?}: {shown:?}");
    }
}

/// Every non-ASCII character the status texts and tooltips use renders in the
/// font that draws it (the status role's mono, or egui's proportional font for
/// the tooltips); the lead glyphs are painted icons.
#[test]
fn status_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let mut status_text = String::new();
    for c in board_cases() {
        let line = c.fx.line();
        status_text.push_str(&line.lead.unwrap().text);
        for item in line.items {
            status_text.push_str(&item.text);
        }
        status_text.push_str(&line.right);
    }
    status_text.push('…'); // the truncation mark
    let mono = wb_text::font_ctx(&ctx, TypeRole::Status).family;
    assert!(status_text.contains('·') && status_text.contains('’') && status_text.contains('“'));
    let missing = wb_text::missing_glyphs(&ctx, &mono, &status_text);
    // layout_glyphs sets what the mono font lacks in the proportional font: that one must have it.
    let fallback = wb_text::missing_glyphs(&ctx, &FontFamily::Proportional, &missing.iter().collect::<String>());
    assert!(fallback.is_empty(), "status glyphs nobody draws: {fallback:?} (mono lacks {missing:?})");
    let tips = format!("{EXECUTED_TOOLTIP}{}", run::lead_explanation(&line_of("WbRunStuck").lead.unwrap()).unwrap());
    assert!(wb_text::missing_glyphs(&ctx, &FontFamily::Proportional, &tips).is_empty());
}

// ---- Shots (PLAN §0 rule 14): every Run board's status bar.

/// The board order of the comparison sheet (`design/screens/*/WbRun*.png`).
const SHEET: [&str; 29] = [
    "WbRun",
    "WbRunRunning",
    "WbRunBreakpoint",
    "WbRunException",
    "WbRunExited",
    "WbRunRewound",
    "WbRunInput",
    "WbRunStress",
    "WbRunPaused6",
    "WbRunSleeping",
    "WbRunHandler",
    "WbRunInterrupt",
    "WbRunStuck",
    "WbRunExit2",
    "WbRunBadJump",
    "WbRunSyscallErr",
    "WbRunFallOff",
    "WbRunOverflow",
    "WbRunTrap",
    "WbRunBreak",
    "WbRunDivZero",
    "WbRunDivSilent",
    "WbRunTextStore",
    "WbRunHistStart",
    "WbRunHistOff",
    "WbRunStepOver",
    "WbRunStepOut",
    "WbRunStepOutMain",
    "idle (spec)",
];

fn sheet_lines() -> Vec<StatusLine> {
    let mut cases = board_cases();
    SHEET
        .iter()
        .map(|board| {
            let i = cases.iter().position(|c| c.board == *board).unwrap_or_else(|| panic!("{board}"));
            cases.remove(i).fx.line()
        })
        .collect()
}

/// Render `lines` stacked, `width` wide, in `theme` (Phosphor with its scanlines), to `name`.
fn shoot(theme: ThemeChoice, width: f32, lines: Vec<StatusLine>, name: &str) {
    let height = 34.0 * lines.len() as f32;
    let mut first = true;
    let mut harness = egui_kittest::Harness::builder()
        .with_size(vec2(width, height))
        .with_pixels_per_point(1.0)
        .with_max_steps(20)
        .wgpu()
        .build_ui(move |ui| {
            if first {
                first = false;
                crate::fonts::install(ui.ctx());
                appearance::apply(ui.ctx(), StyleKey { theme, body: 14.0, mono: 14.0 });
                ui.ctx().request_repaint();
            }
            // Edge to edge, as the shell's frameless bottom panel is.
            let screen = ui.ctx().content_rect();
            ui.scope_builder(egui::UiBuilder::new().max_rect(screen), |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                for line in &lines {
                    show(ui, line);
                }
            });
            crate::wb::canvas::scanlines(ui.ctx(), screen);
        });
    let _ = harness.try_run();
    harness.run_steps(2);
    let image = harness.render().unwrap_or_else(|e| panic!("shots: rendering failed: {e}"));
    let path = out_dir("shell-status").join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    image.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_shell_status_run_boards() {
    for (theme, name) in [
        (ThemeChoice::Light, "run_states_light.png"),
        (ThemeChoice::Dark, "run_states_dark.png"),
        (ThemeChoice::Phosphor, "run_states_phosphor.png"),
    ] {
        shoot(theme, 1440.0, sheet_lines(), name);
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_shell_status_narrow() {
    // SysNarrow1280 / SysNarrow1024: padding 16, gap 20; the right text gives way.
    let mut stress = line_of("WbRunStress");
    stress.right = "SORTING_LAB.ASM + MACROS.ASM + HANDLERS.ASM · 1,856 LINES · 298 LABELS · 14 BREAKPOINTS".into();
    let lines = || vec![line_of("WbRun"), line_of("WbRunBreakpoint"), stress.clone(), line_of("WbRunHistStart")];
    shoot(ThemeChoice::Light, 1280.0, lines(), "narrow_1280.png");
    shoot(ThemeChoice::Light, 1024.0, lines(), "narrow_1024.png");
}
