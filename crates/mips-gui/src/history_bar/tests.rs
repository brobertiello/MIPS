//! Tests of the history bar (RC §5): the step ↔ x mapping, rewinding by
//! press and drag, what is painted in the three themes, and the shots of the
//! Run boards' history bars (PLAN §0 rule 14).

use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::{self, audit};
use crate::run_loop::RunLoop;
use crate::run_state::{LastStop, classify};
use crate::settings::ThemeChoice;
use eframe::egui::epaint::ClippedShape;
use eframe::egui::{Context, Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Shape};
use mips_core::MachineConfig;
use std::time::Instant;

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];
const WIDTH: f32 = 1440.0;

/// A counting loop stepped `steps` times, with a history of `limit` steps.
fn machine(limit: usize, steps: usize) -> Machine {
    let src = "main: addi $t0, $t0, 1\nj main\n";
    let program = mips_core::assemble(src, &mips_core::AsmOptions::default()).expect("assembles");
    let mut machine = Machine::new(MachineConfig { history_limit: limit, ..MachineConfig::default() });
    machine.load(Arc::new(program));
    for _ in 0..steps {
        machine.step();
    }
    machine
}

/// The run view of a paused machine (or a running one), newest step `newest`.
fn view(machine: &Machine, newest: u64, running: bool) -> RunView {
    let mut runner = RunLoop::default();
    if running {
        runner.start(Instant::now());
    }
    let mut view = RunView { newest_step: newest.max(machine.stats.instructions), ..RunView::default() };
    view.situation = classify(machine, &view, &runner, Instant::now());
    view
}

fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let mut out = ctx.run_ui(screen(Vec::new()), |_| {});
    out.textures_delta.clear();
    ctx
}

fn screen(events: Vec<Event>) -> RawInput {
    RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, 60.0))), events, ..Default::default() }
}

/// One frame of the bar at the top of the screen.
fn frame(ctx: &Context, events: Vec<Event>, machine: &Machine, view: &RunView) -> (FullOutput, Option<Action>) {
    let settings = Settings::default();
    let mut action = None;
    let mut out = ctx.run_ui(screen(events), |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
        action = show(ui, &HistoryBarCtx { machine, run_view: view, settings: &settings });
    });
    out.textures_delta.clear();
    (out, action)
}

fn rects(out: &FullOutput, fill: Color32) -> Vec<Rect> {
    out.shapes
        .iter()
        .filter_map(|ClippedShape { shape, .. }| match shape {
            Shape::Rect(r) if r.fill == fill => Some(r.rect),
            _ => None,
        })
        .collect()
}

fn segments(out: &FullOutput, color: Color32) -> usize {
    out.shapes
        .iter()
        .filter(
            |ClippedShape { shape, .. }| matches!(shape, Shape::LineSegment { stroke, .. } if stroke.color == color),
        )
        .count()
}

fn texts(out: &FullOutput) -> Vec<String> {
    out.shapes
        .iter()
        .filter_map(
            |ClippedShape { shape, .. }| {
                if let Shape::Text(t) = shape { Some(t.galley.text().to_string()) } else { None }
            },
        )
        .collect()
}

/// The track: the widest `raised` rect.
fn track(out: &FullOutput, p: &Palette) -> Rect {
    rects(out, p.raised).into_iter().max_by(|a, b| a.width().total_cmp(&b.width())).expect("a track")
}

fn press(pos: Pos2) -> Vec<Event> {
    vec![
        Event::PointerMoved(pos),
        Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE },
    ]
}

#[test]
fn steps_map_to_x_and_back() {
    let track = Rect::from_min_size(pos2(100.0, 0.0), vec2(200.0, 12.0));
    assert_eq!(x_of(0, track, 0, 52), 100.0);
    assert_eq!(x_of(52, track, 0, 52), 300.0);
    assert_eq!(x_of(26, track, 0, 52), 200.0);
    assert_eq!(x_of(80, track, 0, 52), 300.0, "clamped to the newest step");
    assert_eq!(step_at(200.0, track, 0, 52), 26);
    assert_eq!(step_at(0.0, track, 0, 52), 0, "left of the track: the oldest step");
    assert_eq!(step_at(999.0, track, 0, 52), 52, "right of the track: the newest");
    for step in 0..=52 {
        assert_eq!(step_at(x_of(step, track, 0, 52), track, 0, 52), step, "round trip at {step}");
    }
    // History full: the track starts at the oldest step kept.
    let full = machine(10, 1_204);
    let (first, end) = story::history_range(&full, &view(&full, 0, false));
    assert_eq!((first, end), (1_194, 1_204));
    assert_eq!(step_at(track.left(), track, first, end), 1_194);
    assert_eq!(step_at(track.center().x, track, first, end), 1_199);
    // History off: one step wide, at the current step.
    let off = machine(0, 52);
    assert_eq!(story::history_range(&off, &view(&off, 0, false)), (52, 53));
    // Nothing recorded yet.
    assert_eq!(step_at(250.0, track, 0, 1), 1);
    assert_eq!(x_of(0, track, 0, 1), 100.0);
}

#[test]
fn draws_the_title_the_label_the_track_and_the_knob() {
    let ctx = themed(ThemeChoice::Light);
    let p = crate::theme::palette_ctx(&ctx);
    let m = machine(50_000, 7);
    let v = view(&m, 7, false);
    let (out, action) = frame(&ctx, Vec::new(), &m, &v);
    assert_eq!(action, None);
    let texts = texts(&out);
    assert!(texts.iter().any(|t| t == "HISTORY"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "step 7 · drag to rewind"), "{texts:?}");
    let track = track(&out, &p);
    let knob = rects(&out, p.label);
    assert_eq!(knob.len(), 1, "one knob");
    assert!((knob[0].right() - track.right()).abs() < 0.5, "at the newest step: {knob:?} on {track:?}");
    assert!(knob[0].height() > track.height(), "it reaches above and below the track");
    assert_eq!(segments(&out, p.cell_border), 0, "no recorded future, no hatch");
    // Nothing recorded yet: a disabled knob just left of the track.
    let fresh = machine(50_000, 0);
    let (out, _) = frame(&ctx, Vec::new(), &fresh, &view(&fresh, 0, false));
    assert_eq!(rects(&out, p.label).len(), 0);
    let knob = rects(&out, p.disabled);
    assert_eq!(knob.len(), 1, "a disabled knob");
    assert!((knob[0].right() - self::track(&out, &p).left()).abs() < 0.5, "{knob:?}");
    // Rewound all the way to step 0: the recorded future keeps the knob live.
    let mut back = machine(50_000, 5);
    for _ in 0..5 {
        assert!(back.step_back());
    }
    assert!(back.history.is_empty());
    let (out, _) = frame(&ctx, Vec::new(), &back, &view(&back, 5, false));
    assert_eq!(rects(&out, p.label).len(), 1, "a live knob at step 0");
}

#[test]
fn rewound_bars_hatch_the_future_and_paint_the_ticks_in_three_themes() {
    let mut m = machine(50_000, 52);
    for _ in 0..12 {
        assert!(m.step_back());
    }
    let mut v = view(&m, 52, false);
    v.last = LastStop::Seek;
    for step in [16, 30, 46] {
        v.record_hit(step, 0x0040_0000);
    }
    v.situation = classify(&m, &v, &RunLoop::default(), Instant::now());
    for theme in THEMES {
        let ctx = themed(theme);
        let p = crate::theme::palette_ctx(&ctx);
        let (out, _) = frame(&ctx, Vec::new(), &m, &v);
        audit::assert_readable(&ctx, &out);
        let track = track(&out, &p);
        let ticks = rects(&out, p.accent);
        assert_eq!(ticks.len(), 3, "{theme:?}: a tick per breakpoint hit");
        let expected = x_of(30, track, 0, 52);
        assert!(ticks.iter().any(|t| (t.center().x - expected).abs() < 0.5), "{theme:?}: {ticks:?}");
        assert!(segments(&out, p.cell_border) > 3, "{theme:?}: the recorded future is hatched");
        let knob = rects(&out, p.label);
        assert!((knob[0].right() - x_of(40, track, 0, 52)).abs() < 0.5, "{theme:?}: the knob at step 40");
        let texts = texts(&out);
        assert!(texts.iter().any(|t| t == "step 40 / 52 · "), "{theme:?}: {texts:?}");
        assert!(texts.iter().any(|t| t == " = recorded future"), "{theme:?}: the ▓ is painted: {texts:?}");
    }
}

#[test]
fn history_off_hatches_the_whole_track_with_a_disabled_knob() {
    for theme in THEMES {
        let ctx = themed(theme);
        let p = crate::theme::palette_ctx(&ctx);
        let m = machine(0, 52);
        let v = view(&m, 52, false);
        let (out, _) = frame(&ctx, Vec::new(), &m, &v);
        audit::assert_readable(&ctx, &out);
        assert!(texts(&out).iter().any(|t| t == "not recording · limit 0 steps"));
        assert!(segments(&out, p.cell_border) > 10, "{theme:?}: hatched all along");
        assert_eq!(rects(&out, p.label).len(), 0, "{theme:?}: no live knob");
        assert_eq!(rects(&out, p.disabled).len(), 1, "{theme:?}: a disabled knob");
        // Pressing does nothing.
        let track = track(&out, &p);
        let (_, action) = frame(&ctx, press(track.center()), &m, &v);
        assert_eq!(action, None);
    }
}

#[test]
fn pressing_and_dragging_the_track_rewinds_once_per_frame() {
    let ctx = themed(ThemeChoice::Light);
    let p = crate::theme::palette_ctx(&ctx);
    let m = machine(50_000, 52);
    let v = view(&m, 52, false);
    let (out, _) = frame(&ctx, Vec::new(), &m, &v);
    let track = track(&out, &p);
    let at = |step: u64| pos2(x_of(step, track, 0, 52), track.center().y);
    let (_, action) = frame(&ctx, press(at(26)), &m, &v);
    assert_eq!(action, Some(Action::RewindTo(26)), "the press seeks");
    let (_, action) = frame(&ctx, vec![Event::PointerMoved(at(13))], &m, &v);
    assert_eq!(action, Some(Action::RewindTo(13)), "the drag seeks");
    // Dragging past the newest step stops at it.
    let (_, action) = frame(&ctx, vec![Event::PointerMoved(pos2(track.right() + 50.0, track.center().y))], &m, &v);
    assert_eq!(action, None, "already at the newest step (52)");
    let release = Event::PointerButton {
        pos: at(13),
        button: PointerButton::Primary,
        pressed: false,
        modifiers: Modifiers::NONE,
    };
    let _ = frame(&ctx, vec![release], &m, &v);
    let (_, action) = frame(&ctx, vec![Event::PointerMoved(at(5))], &m, &v);
    assert_eq!(action, None, "hovering does not seek");
}

#[test]
fn the_track_is_inert_while_running() {
    let ctx = themed(ThemeChoice::Light);
    let p = crate::theme::palette_ctx(&ctx);
    let m = machine(50_000, 52);
    let v = view(&m, 52, true);
    assert!(matches!(v.situation.phase, Phase::Running { .. }));
    let (out, _) = frame(&ctx, Vec::new(), &m, &v);
    assert!(texts(&out).iter().any(|t| t == "recording · 52 steps"));
    let track = track(&out, &p);
    let (_, action) = frame(&ctx, press(track.center()), &m, &v);
    assert_eq!(action, None);
}

#[test]
fn labels_follow_the_story() {
    let label = |m: &Machine, v: &RunView| {
        let book = BreakpointBook::default();
        let settings = Settings::default();
        story::history_label(&StoryCtx {
            machine: m,
            situation: &v.situation,
            run_view: v,
            breakpoints: &book,
            settings: &settings,
        })
    };
    let m = machine(50_000, 0);
    assert_eq!(label(&m, &view(&m, 0, false)), "step 0 · nothing recorded yet · keeps up to 50,000");
    let m = machine(50_000, 52);
    assert_eq!(label(&m, &view(&m, 52, false)), "step 52 · drag to rewind");
    assert_eq!(label(&m, &view(&m, 52, true)), "recording · 52 steps");
    let full = machine(10, 1_204);
    assert_eq!(label(&full, &view(&full, 0, false)), "step 1,204 · history full, oldest dropped");
    assert_eq!(label(&full, &view(&full, 0, true)), "recording · 1,204 steps (Back keeps the newest 10)");
    let off = machine(0, 52);
    assert_eq!(label(&off, &view(&off, 0, false)), "not recording · limit 0 steps");
}

/// The labels' middle dot is in the fonts or painted (PLAN §0 rule 5).
#[test]
fn label_glyphs_are_drawable() {
    let ctx = eframe::egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(eframe::egui::RawInput::default(), |_| {}).textures_delta.clear();
    let text = "step 40 / 52 · = recorded future · drag to rewind · Pause (F6) to rewind";
    let missing = wb::text::missing_glyphs(&ctx, &eframe::egui::FontFamily::Monospace, text);
    assert!(missing.iter().all(|&ch| wb::icons::glyph_icon(ch).is_some()), "{missing:?}");
}

/// The Run stage's history bar in the board states (PLAN §0 rule 14), to compare with
/// `design/screens/1-wb/WbRun.png`, `3-states/WbRunRewound.png`, `WbRunStress.png`,
/// `4-more/WbRunHistOff.png` and `WbRunHistStart.png`.
mod shots {
    use super::*;
    use crate::panels::Action;
    use crate::shots::{Shot, out_dir};
    use crate::workbench::Stage;
    use eframe::egui::Key;

    /// The factorial example assembled (with `limit` steps of history) and shown in Run.
    fn factorial(theme: ThemeChoice, limit: usize) -> Shot {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| {
            app.settings.set_theme_choice(theme);
            app.settings.machine.history_limit = limit;
        })
        .example("factorial.asm")
        .key(Key::F3, Modifiers::NONE);
        shot.app(|app| {
            app.machine.set_config(app.settings.machine.clone());
            app.workbench.switch(Stage::Run);
        });
        shot
    }

    fn steps(shot: &mut Shot, n: usize) {
        for _ in 0..n {
            shot.key(Key::F7, Modifiers::NONE);
        }
    }

    fn name(theme: ThemeChoice) -> &'static str {
        match theme {
            ThemeChoice::Light => "light",
            ThemeChoice::Dark => "dark",
            ThemeChoice::Phosphor => "phosphor",
            ThemeChoice::System => "system",
        }
    }

    /// WbRun: paused after breakpoint hits (ticks), then a step.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_story_ --test-threads=1`"]
    fn shots_r_story_paused_with_ticks() {
        for theme in THEMES {
            let mut shot = factorial(theme, 50_000);
            shot.app(|app| {
                let program = app.machine.program.clone().expect("assembled");
                let fact = program.symbol("fact").map(|s| s.addr).expect("fact");
                app.actions.push(Action::ToggleBreakpoint(fact));
            });
            for _ in 0..3 {
                shot.key(Key::F5, Modifiers::NONE);
            }
            steps(&mut shot, 2);
            shot.app(|app| assert_eq!(app.run_view.hit_steps.len(), 3, "three hits"));
            shot.save(out_dir("r_story").join(format!("paused_ticks_{}.png", name(theme))));
        }
    }

    /// WbRunRewound: 52 steps, rewound to 40.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_story_ --test-threads=1`"]
    fn shots_r_story_rewound() {
        for theme in THEMES {
            let mut shot = factorial(theme, 50_000);
            steps(&mut shot, 52);
            shot.app(|app| app.actions.push(Action::RewindTo(40)));
            shot.app(|app| assert_eq!(app.run_view.situation.overlays.rewound, Some((40, 52))));
            shot.save(out_dir("r_story").join(format!("rewound_{}.png", name(theme))));
        }
    }

    /// WbRunHistOff, WbRunHistStart and WbRunStress (history full).
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_story_ --test-threads=1`"]
    fn shots_r_story_history_limits() {
        let mut off = factorial(ThemeChoice::Light, 0);
        steps(&mut off, 52);
        off.save(out_dir("r_story").join("history_off_light.png"));
        let mut start = factorial(ThemeChoice::Light, 50_000);
        start.key(Key::F8, Modifiers::NONE);
        start.save(out_dir("r_story").join("history_start_light.png"));
        let mut full = factorial(ThemeChoice::Light, 40);
        steps(&mut full, 60);
        full.app(|app| assert!(app.run_view.situation.overlays.history_full));
        full.save(out_dir("r_story").join("history_full_light.png"));
    }

    /// The bar at the 1024 px layout (SysNarrow1024).
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_story_ --test-threads=1`"]
    fn shots_r_story_narrow() {
        let mut shot = Shot::new(1024.0, 768.0);
        shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light))
            .example("factorial.asm")
            .key(Key::F3, Modifiers::NONE);
        shot.app(|app| app.workbench.switch(Stage::Run));
        steps(&mut shot, 52);
        shot.app(|app| app.actions.push(Action::RewindTo(40)));
        shot.save(out_dir("r_story").join("narrow_1024_rewound.png"));
    }
}
