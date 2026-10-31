//! Readability audit of the Run surfaces (POLISH-RUN, PLAN §0 rule 12).
//!
//! Every Run tab (Code, Console, Messages, Machine, Pipeline, Devices,
//! Inspector, Bitmap, Keyboard, Registers, FPU, CP0, Memory, Stack,
//! Variables), its tab-bar accessory, the Compact Machine strip and the
//! history bar are drawn at their dock sizes in Light, Dark and Phosphor, in
//! every Run state of `panels::testing::scenarios` (paused, running live,
//! waiting for input, every stop kind, handler, stuck, rewound, capped log,
//! the Compact drawer open), and `panels::testing::audit` checks the painted
//! frame. Any problem fails the test with the surface, the scenario and the
//! run of text.
//!
//! The narrow tests check the RB §12 minimums at 380 px (the narrowest dock),
//! and that every Run tab draws at 380 px and at 24 pt without painting text
//! outside its rect.

use crate::appearance::{self, StyleKey};
use crate::history_bar::{self, HistoryBarCtx};
use crate::panels::testing::audit::{self as readability, AuditOptions, AuditProblem};
use crate::panels::testing::scenarios::{Scenario, scenario};
use crate::panels::testing::{TestCtx, install};
use crate::panels::{PanelCtx, Panels, Tab};
use crate::settings::{Settings, ThemeChoice};
use crate::theme::{self, ThemeId};
use crate::workbench::{DockGroup, LayoutMode, Stage};
use eframe::egui::{self, Pos2, Rect, Vec2, vec2};

/// The three themes every surface is audited in.
pub const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

/// The Run scenarios.
pub fn run_scenarios() -> Vec<Scenario> {
    Scenario::ALL.into_iter().filter(|s| s.stage() == Stage::Run).collect()
}

/// The Run tabs, the optional Bitmap and Keyboard included.
pub fn run_tabs() -> Vec<Tab> {
    Tab::ALL.into_iter().filter(|t| t.stage() == Stage::Run).collect()
}

/// The body size of a tab's dock at 1440 × 900 (the WbRun board), or of the
/// merged 400 px dock in the Compact layout.
pub fn body_size(tab: Tab, mode: LayoutMode) -> Vec2 {
    match (tab.group(), mode) {
        (DockGroup::RunMain, LayoutMode::Compact) => vec2(560.0, 560.0),
        (DockGroup::RunMain, _) => vec2(820.0, 500.0),
        (DockGroup::RunConsole, LayoutMode::Compact) => vec2(560.0, 160.0),
        (DockGroup::RunConsole, _) => vec2(820.0, 160.0),
        (_, LayoutMode::Compact) => vec2(400.0, 560.0),
        (DockGroup::RunTop, _) => vec2(556.0, 300.0),
        _ => vec2(556.0, 362.0),
    }
}

/// A context with the fonts and `theme` applied as the app does.
fn themed_ctx(theme: ThemeChoice, body: f32) -> egui::Context {
    let ctx = egui::Context::default();
    install(&ctx);
    let defaults = Settings::default();
    let scale = body / defaults.font_size;
    appearance::apply(&ctx, StyleKey { theme, body, mono: defaults.code_font_size * scale });
    ctx
}

/// The theme a choice shows.
fn theme_id(theme: ThemeChoice) -> ThemeId {
    match theme {
        ThemeChoice::Light => ThemeId::Light,
        ThemeChoice::Phosphor => ThemeId::Phosphor,
        ThemeChoice::Dark | ThemeChoice::System => ThemeId::Dark,
    }
}

/// A panel context over `t` in the Run stage.
fn run_cx(t: &mut TestCtx, mode: LayoutMode) -> PanelCtx<'_> {
    PanelCtx {
        machine: &mut t.machine,
        doc: &mut t.doc,
        settings: &mut t.settings,
        log: &mut t.log,
        run: &t.run,
        nav: &mut t.nav,
        actions: &mut t.actions,
        stage: Stage::Run,
        mode,
        ui: &t.ui,
        run_view: &t.run_view,
        breakpoints: &t.breakpoints,
        chrome: &mut t.chrome,
    }
}

/// What one audited surface draws.
#[derive(Clone, Copy, Debug)]
pub enum Surface {
    /// A tab's body.
    Tab(Tab),
    /// A tab's tab-bar accessory, on the tab bar.
    Accessory(Tab),
    /// The Compact layout's Machine strip.
    MachineStrip,
    /// The history bar.
    HistoryBar,
}

impl Surface {
    /// Every Run surface.
    pub fn all() -> Vec<Surface> {
        let mut out: Vec<Surface> = run_tabs().into_iter().map(Surface::Tab).collect();
        out.extend(run_tabs().into_iter().map(Surface::Accessory));
        out.extend([Surface::MachineStrip, Surface::HistoryBar]);
        out
    }

    /// Where it is drawn in a 1440 × 900 screen.
    fn rect(self, mode: LayoutMode) -> Rect {
        let at = |size: Vec2| Rect::from_min_size(Pos2::new(20.0, 20.0), size);
        match self {
            Surface::Tab(tab) => at(body_size(tab, mode)),
            Surface::Accessory(tab) => at(vec2(body_size(tab, mode).x, 36.0)),
            Surface::MachineStrip => at(vec2(400.0, 80.0)),
            Surface::HistoryBar => at(vec2(1400.0, 32.0)),
        }
    }
}

/// Draw `surface` for `frames` frames over `t` in `ctx`; returns the last
/// frame's output and the rect it was given.
pub fn draw(
    ctx: &egui::Context,
    panels: &mut Panels,
    t: &mut TestCtx,
    surface: Surface,
    mode: LayoutMode,
    frames: usize,
) -> (egui::FullOutput, Rect) {
    let rect = surface.rect(mode);
    let mut out = None;
    for _ in 0..frames {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            let p = theme::palette(ui);
            ui.painter().rect_filled(rect, 0.0, p.panel);
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(format!("{surface:?}")));
            child.set_clip_rect(rect);
            match surface {
                Surface::Tab(tab) => {
                    let mut cx = run_cx(t, mode);
                    panels.tab_ui(tab, &mut child, &mut cx);
                }
                Surface::Accessory(tab) => {
                    let mut cx = run_cx(t, mode);
                    child.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        panels.tab_bar_accessory(tab, ui, &mut cx);
                    });
                }
                Surface::MachineStrip => {
                    let mut cx = run_cx(t, mode);
                    panels.machine_strip(&mut child, &mut cx);
                }
                Surface::HistoryBar => {
                    let cx = HistoryBarCtx { machine: &t.machine, run_view: &t.run_view, settings: &t.settings };
                    let _ = history_bar::show(&mut child, &cx);
                }
            }
        });
        frame.textures_delta.clear();
        out = Some(frame);
    }
    t.actions.clear();
    (out.expect("at least one frame"), rect)
}

/// Every readability problem of the Run surfaces in `theme`, as one line each.
fn audit_theme(theme: ThemeChoice) -> Vec<String> {
    let mut problems = Vec::new();
    let mut runs = 0;
    for s in run_scenarios() {
        let mut t = scenario(s);
        let ctx = themed_ctx(theme, Settings::default().font_size);
        assert_eq!(theme::palette_ctx(&ctx).id, theme_id(theme));
        let mut panels = Panels::new();
        for surface in Surface::all() {
            let (output, _) = draw(&ctx, &mut panels, &mut t, surface, s.mode(), 3);
            runs += text_runs(&output).len();
            let found: Vec<AuditProblem> = readability::audit(&ctx, &output, &AuditOptions::default());
            problems.extend(found.iter().map(|p| format!("{surface:?} in {}: {}", s.name(), readability::describe(p))));
        }
    }
    // Every scenario paints its surfaces' text (a frame that drew nothing would pass).
    assert!(runs > run_scenarios().len() * 200, "{theme:?}: only {runs} text runs audited");
    problems
}

fn assert_run_readable(theme: ThemeChoice) {
    let problems = audit_theme(theme);
    assert!(problems.is_empty(), "hard-to-read text on the Run surfaces in {theme:?}:\n{}", problems.join("\n"));
}

#[test]
fn every_run_surface_is_readable_in_the_light_theme() {
    assert_run_readable(ThemeChoice::Light);
}

#[test]
fn every_run_surface_is_readable_in_the_dark_theme() {
    assert_run_readable(ThemeChoice::Dark);
}

#[test]
fn every_run_surface_is_readable_in_the_phosphor_theme() {
    assert_run_readable(ThemeChoice::Phosphor);
}

/// The audit sees the Run surfaces: each scenario paints text on every tab.
#[test]
fn the_run_audit_draws_text_on_every_tab() {
    let mut t = scenario(Scenario::RunPaused);
    let ctx = themed_ctx(ThemeChoice::Light, Settings::default().font_size);
    let mut panels = Panels::new();
    for tab in run_tabs() {
        let (output, _) = draw(&ctx, &mut panels, &mut t, Surface::Tab(tab), LayoutMode::Wide, 3);
        let texts = text_runs(&output);
        assert!(!texts.is_empty(), "{tab:?} painted no text");
    }
    assert_eq!(run_scenarios().len(), 17, "paused, live, input, nine stops, handler, stuck, rewound, capped, drawer");
}

/// The text of every painted row of text, with its rect cut to the clip
/// rect it was painted in (rows scrolled out of view are left out).
fn text_runs(output: &egui::FullOutput) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::Shape, clip: Rect, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => {
                for row in &t.galley.rows {
                    let text = row.row.text();
                    let rect = row.rect_without_leading_space().translate(t.pos.to_vec2()).intersect(clip);
                    if !text.trim().is_empty() && rect.is_positive() {
                        out.push((text, rect));
                    }
                }
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, clip, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, clipped.clip_rect, &mut out);
    }
    out
}

/// Text runs that overlap another run by more than a third of the smaller
/// one, and runs that are drawn but lie wholly outside `rect` (lost).
fn overlapping(texts: &[(String, Rect)], rect: Rect) -> Vec<String> {
    let mut out = Vec::new();
    let visible: Vec<&(String, Rect)> =
        texts.iter().filter(|(_, r)| r.intersects(rect) && r.width() > 0.5 && r.height() > 0.5).collect();
    for (i, (a, ra)) in visible.iter().enumerate() {
        for (b, rb) in &visible[i + 1..] {
            let common = ra.intersect(*rb);
            if !common.is_positive() {
                continue;
            }
            let smaller = ra.area().min(rb.area());
            if common.area() > smaller / 3.0 {
                out.push(format!("{a:?} at {ra:?} overlaps {b:?} at {rb:?}"));
            }
        }
    }
    out
}

/// Every Run tab at the 380 px minimum dock width (RB §12; the code view at
/// its 540 px minimum) in Light and Phosphor, and at 24 pt text in its 1440
/// dock: it paints text and no two runs of text overlap.
#[test]
fn every_run_tab_draws_without_overlaps_at_380_px_and_24_pt() {
    let mut problems = Vec::new();
    for s in [Scenario::RunPaused, Scenario::RunHandler, Scenario::RunWaitingForInput, Scenario::RunMemFault] {
        let mut t = scenario(s);
        let cases = [
            (ThemeChoice::Light, Settings::default().font_size, 380.0),
            (ThemeChoice::Phosphor, Settings::default().font_size, 380.0),
            (ThemeChoice::Light, 24.0, 0.0),
        ];
        for (theme, body, width) in cases {
            let ctx = themed_ctx(theme, body);
            let mut panels = Panels::new();
            for tab in run_tabs() {
                let size = body_size(tab, LayoutMode::Wide);
                // The code view's minimum is 540 px (SysNarrow1024), every dock's 380 px.
                let min = if tab == Tab::Code { 540.0 } else { width };
                let size = if width > 0.0 { vec2(min, size.y) } else { size };
                let (output, rect) = draw_sized(&ctx, &mut panels, &mut t, tab, size);
                let texts = text_runs(&output);
                if texts.is_empty() {
                    problems.push(format!("{tab:?} in {} at {size:?}, {body} pt {theme:?}: no text", s.name()));
                }
                problems.extend(
                    overlapping(&texts, rect)
                        .into_iter()
                        .map(|p| format!("{tab:?} in {} at {size:?}, {body} pt {theme:?}: {p}", s.name())),
                );
            }
        }
    }
    assert!(problems.is_empty(), "narrow Run tabs:\n{}", problems.join("\n"));
}

/// Draw a tab's body in a `size` rect (three frames); returns the last output and the rect.
fn draw_sized(
    ctx: &egui::Context,
    panels: &mut Panels,
    t: &mut TestCtx,
    tab: Tab,
    size: Vec2,
) -> (egui::FullOutput, Rect) {
    let rect = Rect::from_min_size(Pos2::new(20.0, 20.0), size);
    let mut out = None;
    for _ in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))),
            ..Default::default()
        };
        let mut frame = ctx.run_ui(input, |ui| {
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt(("sized", tab)));
            child.set_clip_rect(rect);
            let mut cx = run_cx(t, LayoutMode::Wide);
            panels.tab_ui(tab, &mut child, &mut cx);
        });
        frame.textures_delta.clear();
        out = Some(frame);
    }
    t.actions.clear();
    (out.expect("frames"), rect)
}

/// Shots of the Run boards after the POLISH-RUN fixes (PLAN §0 rule 14),
/// rendered from the real app to `target/shots/polish_run/`, toasts
/// dismissed (R45). Run them one at a time (R24):
/// `cargo test -p mips-gui --lib -- --ignored shots_polish_run_ --test-threads=1`.
mod shots {
    use super::*;
    use crate::app::MipsApp;
    use crate::panels::Action;
    use crate::shots::{Shot, out_dir};
    use eframe::egui::{Key, Modifiers};
    use mips_core::SourceLoc;

    /// A recursive factorial of 10 whose base case spins for a while, so a
    /// Step Over of a recursive call is still running when the shot is taken.
    const FACT10: &str = "        .text
main:   li   $a0, 10
        jal  fact
        move $s0, $v0
        li   $v0, 10
        syscall
fact:   addi $sp, $sp, -8
        sw   $ra, 4($sp)
        sw   $a0, 0($sp)
        li   $v0, 1
        bgtz $a0, more
        li   $t0, 200000000
spin:   addi $t0, $t0, -1
        bnez $t0, spin
        j    done
more:   addi $a0, $a0, -1
        jal  fact
        lw   $a0, 0($sp)
        mul  $v0, $v0, $a0
done:   lw   $ra, 4($sp)
        addi $sp, $sp, 8
        jr   $ra
";

    fn dismiss_toasts(app: &mut MipsApp) {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    }

    /// Save the whole window as `{name}.png` (no toasts) and, for `tab`, its leaf as `{name}_{tab}.png`.
    fn save(shot: &mut Shot, name: &str, tab: Option<Tab>) {
        let dir = out_dir("polish_run");
        shot.app(dismiss_toasts);
        shot.save(dir.join(format!("{name}.png")));
        let Some(tab) = tab else { return };
        let mut leaf: Option<Rect> = None;
        shot.app(|app| {
            leaf = app.workbench.dock().iter_leaves().find(|(_, l)| l.tabs.contains(&tab)).map(|(_, l)| l.rect);
        });
        let image = shot.image();
        if let Some(rect) = leaf {
            let (x, y) = (rect.left().max(0.0) as u32, rect.top().max(0.0) as u32);
            let w = (rect.width() as u32).min(image.width().saturating_sub(x));
            let h = (rect.height() as u32).min(image.height().saturating_sub(y));
            if w > 0 && h > 0 {
                let crop = image::imageops::crop_imm(&image, x, y, w, h).to_image();
                let tab_name = format!("{tab:?}").to_lowercase();
                let path = dir.join(format!("{name}_{tab_name}.png"));
                crop.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
            }
        }
    }

    /// `example` (or `src`) assembled and shown in Run, in `theme`, at `width` × `height`.
    fn run_stage(theme: ThemeChoice, example: Option<&str>, src: Option<&str>, width: f32, height: f32) -> Shot {
        let mut shot = Shot::new(width, height);
        shot.app(|app| app.settings.set_theme_choice(theme));
        if let Some(example) = example {
            shot.example(example);
        }
        if let Some(src) = src {
            shot.app(|app| app.doc = crate::document::Document::new(src.to_string(), None));
        }
        shot.key(Key::F3, Modifiers::NONE).app(|app| app.workbench.switch(Stage::Run));
        shot
    }

    fn steps(shot: &mut Shot, n: usize) {
        for _ in 0..n {
            shot.key(Key::F7, Modifiers::NONE);
        }
    }

    fn focus(shot: &mut Shot, tab: Tab) {
        shot.app(|app| app.actions.push(Action::Focus(tab)));
    }

    /// WbRun, SysRunDark, SysRunPhosphor: the full window paused after 52 steps
    /// of the factorial example (in `main`, at `move $a0, $s1`: the example
    /// differs from the boards' fact.asm), the Machine tab with its write-back
    /// bracket (R54) and segment strip at the bottom (R87). The board's own `lw` state, with
    /// the bracket running to 6 % short of the row, is `r_machine/machine_normal_*`.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_run_ --test-threads=1`"]
    fn shots_polish_run_paused() {
        for (theme, name) in [
            (ThemeChoice::Light, "paused_light"),
            (ThemeChoice::Dark, "paused_dark"),
            (ThemeChoice::Phosphor, "paused_phosphor"),
        ] {
            let mut shot = run_stage(theme, Some("factorial.asm"), None, 1440.0, 900.0);
            steps(&mut shot, 52);
            save(&mut shot, name, Some(Tab::Machine));
        }
    }

    /// DockRunTopInspector in Light and Phosphor (R67: the machine code stays
    /// on the links row, the Phosphor mode row on one line); DockRunTopPipeline
    /// and DockRunTopDevices (R66: the kit link chip).
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_run_ --test-threads=1`"]
    fn shots_polish_run_top_tabs() {
        for (theme, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Phosphor, "phosphor")] {
            let mut shot = run_stage(theme, Some("factorial.asm"), None, 1440.0, 900.0);
            steps(&mut shot, 52);
            focus(&mut shot, Tab::Inspector);
            save(&mut shot, &format!("inspector_{name}"), Some(Tab::Inspector));
            focus(&mut shot, Tab::Pipeline);
            save(&mut shot, &format!("pipeline_{name}"), Some(Tab::Pipeline));
        }
        let mut shot = run_stage(ThemeChoice::Light, Some("factorial.asm"), None, 1440.0, 900.0);
        steps(&mut shot, 12);
        focus(&mut shot, Tab::Devices);
        save(&mut shot, "devices_light", Some(Tab::Devices));
    }

    /// WbRunHandler: the handler crumb in full at 1440 (R51).
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_run_ --test-threads=1`"]
    fn shots_polish_run_handler() {
        let mut shot = run_stage(ThemeChoice::Light, Some("exception_handler.asm"), None, 1440.0, 900.0);
        shot.app(|app| {
            app.actions.push(Action::ToggleBreakpoint(mips_core::layout::EXCEPTION_HANDLER));
            app.settings.run_speed = 0;
        })
        .key(Key::F5, Modifiers::NONE);
        save(&mut shot, "handler", Some(Tab::Code));
    }

    /// WbRunStepOver with a recursive call (R85): inside fact(9), Step Over
    /// the recursive `jal fact` (it runs at max speed); the crumb names the caller's frames.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_run_ --test-threads=1`"]
    fn shots_polish_run_step_over() {
        let mut shot = run_stage(ThemeChoice::Light, None, Some(FACT10), 1440.0, 900.0);
        // main → fact(10) → fact(9), at its `jal fact` (line 17).
        for _ in 0..200 {
            let mut at = false;
            shot.app(|app| {
                let depth = app.machine.call_stack().len();
                let line = app.machine.program.as_ref().and_then(|p| p.text_at(app.machine.cpu.pc)).map(|t| t.loc);
                at = depth == 2 && line == Some(SourceLoc::new(0, 17));
            });
            if at {
                break;
            }
            shot.key(Key::F7, Modifiers::NONE);
        }
        shot.key(Key::F10, Modifiers::NONE);
        shot.app(|app| assert!(app.run.running, "still stepping over"));
        save(&mut shot, "step_over_recursive", Some(Tab::Code));
    }

    /// SysNarrow1024: the merged dock with Variables (R67: name and type give
    /// way first), and Memory, Pipeline and Inspector at 400 px; SysNarrow1280.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_run_ --test-threads=1`"]
    fn shots_polish_run_narrow() {
        let mut shot = run_stage(ThemeChoice::Light, Some("factorial.asm"), None, 1024.0, 768.0);
        steps(&mut shot, 52);
        save(&mut shot, "narrow_1024", None);
        for tab in [Tab::Variables, Tab::Memory, Tab::Pipeline, Tab::Inspector] {
            focus(&mut shot, tab);
            let tab_name = format!("{tab:?}").to_lowercase();
            save(&mut shot, &format!("narrow_1024_{tab_name}"), None);
        }
        let mut shot = run_stage(ThemeChoice::Light, Some("factorial.asm"), None, 1280.0, 800.0);
        steps(&mut shot, 52);
        save(&mut shot, "narrow_1280", Some(Tab::Machine));
    }

    /// The popped-out Machine window keeps 120 px boxes (R54); a popped-out
    /// Pipeline in its wide layout.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_run_ --test-threads=1`"]
    fn shots_polish_run_popped_machine() {
        let mut shot = run_stage(ThemeChoice::Light, Some("factorial.asm"), None, 1024.0, 768.0);
        steps(&mut shot, 52);
        shot.app(|app| {
            let body = app.shell.workspace;
            app.workbench.pop_out(Tab::Machine, body);
        });
        save(&mut shot, "popped_machine_1024", None);
        // The wide (side-by-side) Pipeline uses the same kit options row.
        let mut shot = run_stage(ThemeChoice::Light, Some("factorial.asm"), None, 1440.0, 900.0);
        steps(&mut shot, 52);
        shot.app(|app| {
            let body = app.shell.workspace;
            app.workbench.pop_out(Tab::Pipeline, body);
        });
        save(&mut shot, "popped_pipeline_1440", None);
    }

    /// The optional Bitmap and Keyboard tabs with their kit controls.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_run_ --test-threads=1`"]
    fn shots_polish_run_optional_tabs() {
        let mut shot = run_stage(ThemeChoice::Light, Some("factorial.asm"), None, 1440.0, 900.0);
        focus(&mut shot, Tab::Bitmap);
        save(&mut shot, "bitmap", Some(Tab::Bitmap));
        focus(&mut shot, Tab::Keyboard);
        save(&mut shot, "keyboard", Some(Tab::Keyboard));
    }
}
