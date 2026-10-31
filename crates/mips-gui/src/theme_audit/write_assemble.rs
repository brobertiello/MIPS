//! Readability audit of the Write and Assemble surfaces (POLISH-WRITE, PLAN
//! wave 10): every tab of both stages and the Included-file window, in Light,
//! Dark and Phosphor, in the busy states of `panels::testing::scenarios`
//! (editing, empty, large, encoding, clean, warnings, stale, failed, include
//! missing) plus the editor's hover card and its go-to ("navigate") state.
//!
//! The whole app is drawn (`scenario_app`), each tab of the stage is brought
//! to the front in turn, and `panels::testing::audit` checks the frame. Only
//! the stage's workspace is judged: the header and the status bar belong to
//! POLISH-SHELL (`theme_audit/windows.rs`).

use crate::appearance::{self, StyleKey};
use crate::panels::editor::{EditorPanel, EditorRequest, hover};
use crate::panels::testing::audit::{self as readability, AuditOptions, AuditProblem};
use crate::panels::testing::scenarios::{Scenario, ScenarioApp, scenario, scenario_app};
use crate::panels::testing::{self, TestCtx};
use crate::panels::{Action, Tab};
use crate::settings::ThemeChoice;
use crate::workbench::Stage;
use eframe::egui::{self, Pos2, Rect, vec2};
use mips_core::SourceLoc;

/// The Write and Assemble scenarios.
pub const SCENARIOS: [Scenario; 9] = [
    Scenario::WriteEditing,
    Scenario::WriteEmpty,
    Scenario::WriteLarge,
    Scenario::WriteEncoding,
    Scenario::AssembleOk,
    Scenario::AssembleWarnings,
    Scenario::AssembleStale,
    Scenario::AssembleFailed,
    Scenario::AssembleIncludeMissing,
];

/// The tabs of a stage's dock.
fn tabs_of(stage: Stage) -> Vec<Tab> {
    Tab::ALL.into_iter().filter(|t| t.stage() == stage).collect()
}

/// Scenario `s` in `theme`, without toasts (R45).
fn in_theme(s: Scenario, theme: ThemeChoice) -> ScenarioApp {
    let mut a = scenario_app(s);
    a.app.settings.set_theme_choice(theme);
    a.dismiss_toasts();
    a.frame();
    a.frame();
    a
}

/// Whether a problem lies in the stage's workspace (not the header or the
/// status bar, which POLISH-SHELL audits).
fn in_workspace(a: &ScenarioApp, p: &AuditProblem) -> bool {
    let m = crate::wb::metrics::metrics_ctx(&a.ctx);
    let (top, bottom) = (m.header_h, a.size.y - m.status_h);
    let c = p.rect.center();
    c.y > top && c.y < bottom
}

/// The problems of the next frame of `a`, labelled with `what`.
fn problems(a: &mut ScenarioApp, what: &str) -> Vec<String> {
    let out = a.frame();
    // The out-of-date listing is dimmed by design (WA §5.3.2).
    let opts = AuditOptions { dimmed: a.app.panels.text_segment.dimmed_rect().into_iter().collect() };
    readability::audit(&a.ctx, &out, &opts)
        .into_iter()
        .filter(|p| in_workspace(a, p))
        .map(|p| format!("{what}: {}", readability::describe(&p)))
        .collect()
}

/// Every tab of every Write and Assemble scenario in `theme`.
fn audit_stages(theme: ThemeChoice) -> Vec<String> {
    let mut found = Vec::new();
    for s in SCENARIOS {
        let mut a = in_theme(s, theme);
        assert_eq!(crate::theme::palette_ctx(&a.ctx).id, super::theme_id(theme), "{s:?} shows {theme:?}");
        for tab in tabs_of(s.stage()) {
            a.app.actions.push(Action::Focus(tab));
            a.frame();
            a.frame();
            found.extend(problems(&mut a, &format!("{theme:?} {} {tab:?}", s.name())));
        }
        // The editor's go-to bar on a line further down ("navigate").
        if s == Scenario::WriteEditing {
            a.app.actions.push(Action::Focus(Tab::Editor));
            a.app.panels.editor.request(EditorRequest::GotoLine);
            a.app.actions.push(Action::GotoSource(SourceLoc::new(0, 30)));
            a.frame();
            a.frame();
            found.extend(problems(&mut a, &format!("{theme:?} navigate")));
            a.app.panels.editor.request(EditorRequest::Find);
            a.frame();
            a.frame();
            found.extend(problems(&mut a, &format!("{theme:?} find")));
        }
    }
    found
}

/// The Included-file window over the Assemble stage, for a program whose
/// `.include`d file exists.
fn audit_include_window(theme: ThemeChoice) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("mips-gui-wa-audit-{theme:?}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("scratch folder");
    let macros =
        "# helpers\n.macro print_int(%r)\n        move $a0, %r\n        li   $v0, 1\n        syscall\n.end_macro\n";
    std::fs::write(dir.join("macros.asm"), macros).expect("macros.asm");
    let main = "        .include \"macros.asm\"\n        .text\nmain:   li $t0, 42\n        print_int($t0)\n        \
                li $v0, 10\n        syscall\n";
    let mut a = in_theme(Scenario::AssembleOk, theme);
    a.app.doc = crate::document::Document::new(main.to_string(), Some(dir.join("main.asm")));
    a.app.actions.push(Action::Assemble);
    a.frame();
    assert!(a.app.machine.program.is_some(), "{theme:?}: the program with its include assembled");
    a.app.shell.windows.include_viewer.open_at(SourceLoc::new(1, 3));
    // Past the window's fade-in.
    for _ in 0..30 {
        a.frame();
    }
    let found = problems(&mut a, &format!("{theme:?} included-file window"));
    let _ = std::fs::remove_dir_all(&dir);
    found
}

/// A panel-level rig over a scenario's state, for input the whole-app
/// scenarios cannot give (the pointer over a token).
struct Rig {
    ctx: egui::Context,
    t: TestCtx,
    time: f64,
}

impl Rig {
    fn new(s: Scenario, theme: ThemeChoice) -> Self {
        let ctx = egui::Context::default();
        testing::install(&ctx);
        let defaults = crate::settings::Settings::default();
        appearance::apply(&ctx, StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size });
        Self { ctx, t: scenario(s), time: 0.0 }
    }

    fn frame(&mut self, events: Vec<egui::Event>, panel: &mut EditorPanel) -> egui::FullOutput {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 760.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let Self { ctx, t, .. } = self;
        let mut out = ctx.run_ui(input, |ui| {
            egui::Frame::NONE.fill(crate::theme::palette(ui).panel).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                let mut cx = t.cx();
                panel.ui(ui, &mut cx);
            });
        });
        out.textures_delta.clear();
        out
    }
}

/// The editor of the editing scenario with the pointer resting on an `li`:
/// the hover card is open.
fn audit_hover(theme: ThemeChoice) -> Vec<String> {
    let mut rig = Rig::new(Scenario::WriteEditing, theme);
    let mut panel = EditorPanel::new();
    for _ in 0..3 {
        rig.frame(vec![], &mut panel);
    }
    // The first `li`, brought into view.
    let text = rig.t.doc.text.clone();
    let (line, col) = text
        .lines()
        .enumerate()
        .find_map(|(i, l)| l.find(" li ").map(|c| (i, c + 1)))
        .expect("factorial.asm has an li");
    rig.t.nav.editor_line = Some(SourceLoc::new(0, line as u32 + 1));
    // The scroll is animated.
    for _ in 0..60 {
        rig.frame(vec![], &mut panel);
    }
    let view = panel.drawn_view().expect("the code was drawn");
    let at = egui::pos2(
        view.galley_pos.x + (col as f32 + 0.5) * view.char_w,
        view.galley_pos.y + (line as f32 + 0.5) * view.row_h,
    );
    rig.frame(vec![egui::Event::PointerMoved(at)], &mut panel);
    for _ in 0..40 {
        rig.frame(vec![], &mut panel);
    }
    let out = rig.frame(vec![], &mut panel);
    assert!(
        rig.ctx.memory(|m| m.area_rect(hover::card_id())).is_some(),
        "{theme:?}: the hover card is open; {view:?} {at:?} line {line} col {col} hint {:?}",
        panel.status_hint()
    );
    readability::audit(&rig.ctx, &out, &AuditOptions::default())
        .into_iter()
        .map(|p| format!("{theme:?} hover: {}", readability::describe(&p)))
        .collect()
}

fn assert_write_assemble_readable(theme: ThemeChoice) {
    let mut found = audit_stages(theme);
    found.extend(audit_include_window(theme));
    found.extend(audit_hover(theme));
    assert!(found.is_empty(), "hard-to-read text on the Write and Assemble surfaces:\n{}", found.join("\n"));
}

#[test]
fn write_and_assemble_read_well_in_the_light_theme() {
    assert_write_assemble_readable(ThemeChoice::Light);
}

#[test]
fn write_and_assemble_read_well_in_the_dark_theme() {
    assert_write_assemble_readable(ThemeChoice::Dark);
}

#[test]
fn write_and_assemble_read_well_in_the_phosphor_theme() {
    assert_write_assemble_readable(ThemeChoice::Phosphor);
}

/// The audit really judges these frames: a foreign colour painted in the
/// workspace is reported, one in the header is left to POLISH-SHELL.
#[test]
fn the_stage_audit_reports_foreign_colours_in_the_workspace() {
    let mut a = in_theme(Scenario::AssembleOk, ThemeChoice::Light);
    let mut extra = a.frame();
    let ink = crate::theme::DARK.ink;
    let font = egui::FontId::proportional(14.0);
    for (y, text) in [(400.0, "in the workspace"), (20.0, "in the header")] {
        let galley = a.ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font.clone(), ink));
        extra.shapes.push(egui::epaint::ClippedShape {
            clip_rect: Rect::EVERYTHING,
            shape: egui::Shape::galley(egui::pos2(300.0, y), galley, ink),
        });
    }
    let found: Vec<AuditProblem> = readability::audit(&a.ctx, &extra, &AuditOptions::default())
        .into_iter()
        .filter(|p| in_workspace(&a, p))
        .collect();
    assert!(found.iter().any(|p| p.text.contains("in the workspace")), "{found:?}");
    assert!(!found.iter().any(|p| p.text.contains("in the header")), "{found:?}");
}

mod focus;
mod narrow;
mod shots;
