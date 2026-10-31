//! Narrow windows and large text on the Write and Assemble surfaces
//! (POLISH-WRITE): the whole stage at 1024 and 960 px wide and at 24 pt
//! text, every dock tab at 380 px and the editor at 540 px. Nothing painted
//! as text may be cut at the side of its clip (a cut label; text that ends
//! in "…" was shortened on purpose and fits) or overlap another text run.

use super::{SCENARIOS, in_theme, tabs_of};
use crate::panels::testing::scenarios::{Scenario, scenario};
use crate::panels::testing::{self, TestCtx};
use crate::panels::{Action, PanelCtx, Panels, Tab};
use crate::settings::ThemeChoice;
use crate::workbench::{LayoutMode, Stage};
use eframe::egui::{self, Pos2, Rect, Shape, Vec2, pos2, vec2};

/// A painted text run: its text, where it was painted and its clip rect.
struct Run {
    text: String,
    rect: Rect,
    clip: Rect,
}

fn runs(out: &egui::FullOutput) -> Vec<Run> {
    fn walk(shape: &Shape, clip: Rect, found: &mut Vec<Run>) {
        match shape {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, found)),
            Shape::Text(t) if !t.galley.text().trim().is_empty() => {
                found.push(Run { text: t.galley.text().to_string(), rect: t.visual_bounding_rect(), clip });
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for c in &out.shapes {
        walk(&c.shape, c.clip_rect, &mut found);
    }
    found
}

/// Text cut at the left or right side of its clip (by more than 2 px) while
/// it is vertically inside it, and text runs that overlap each other by more
/// than 3 px each way, among the runs whose centre lies in `region`.
///
/// The dock tab bars (the workbench chrome, POLISH-KIT) are left out: their
/// clip is one tab-bar high.
fn layout_problems(out: &egui::FullOutput, region: Rect, tab_bar_h: f32, what: &str) -> Vec<String> {
    let runs: Vec<Run> = runs(out)
        .into_iter()
        .filter(|r| region.contains(r.rect.center()) && r.clip.contains(r.rect.center()))
        .filter(|r| r.clip.height() > tab_bar_h + 2.0)
        .collect();
    let mut found = Vec::new();
    for r in &runs {
        let cut = r.rect.right() > r.clip.right() + 2.0 || r.rect.left() < r.clip.left() - 2.0;
        if cut {
            found.push(format!("{what}: {:?} is cut by its clip ({:?} in {:?})", r.text, r.rect, r.clip));
        }
    }
    for (i, a) in runs.iter().enumerate() {
        for b in &runs[i + 1..] {
            let both = a.rect.intersect(b.rect).intersect(a.clip).intersect(b.clip);
            if both.width() > 3.0 && both.height() > 3.0 {
                found.push(format!("{what}: {:?} overlaps {:?} ({:?} / {:?})", a.text, b.text, a.rect, b.rect));
            }
        }
    }
    found
}

/// The whole app in each Write and Assemble scenario, with each dock tab in
/// front, at `size` and `font` pt.
fn stage_problems(size: Vec2, font: f32) -> Vec<String> {
    let mut found = Vec::new();
    for s in SCENARIOS {
        let mut a = in_theme(s, ThemeChoice::Light);
        a.size = size;
        a.app.settings.font_size = font;
        a.app.settings.code_font_size = font;
        for _ in 0..3 {
            a.frame();
        }
        let m = crate::wb::metrics::metrics_ctx(&a.ctx);
        let workspace = Rect::from_min_max(pos2(0.0, m.header_h), pos2(size.x, size.y - m.status_h));
        for tab in tabs_of(s.stage()) {
            a.app.actions.push(Action::Focus(tab));
            a.frame();
            a.frame();
            let out = a.frame();
            let what = format!("{}x{} {font}pt {} {tab:?}", size.x, size.y, s.name());
            found.extend(layout_problems(&out, workspace, m.tab_bar_h, &what));
        }
    }
    found
}

#[test]
fn write_and_assemble_fit_at_1024_px() {
    let found = stage_problems(vec2(1024.0, 768.0), 14.0);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn write_and_assemble_fit_at_960_px() {
    let found = stage_problems(vec2(960.0, 600.0), 14.0);
    assert!(found.is_empty(), "{}", found.join("\n"));
}

#[test]
fn write_and_assemble_fit_at_24_pt() {
    let mut found = stage_problems(vec2(1440.0, 900.0), 24.0);
    found.extend(stage_problems(vec2(1024.0, 768.0), 24.0));
    assert!(found.is_empty(), "{}", found.join("\n"));
}

/// One tab of a scenario's state drawn alone in a `width` × 700 rect.
fn tab_problems(s: Scenario, tab: Tab, width: f32) -> Vec<String> {
    let mut t: TestCtx = scenario(s);
    let ctx = egui::Context::default();
    testing::install(&ctx);
    let mut panels = Panels::new();
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(width, 700.0));
    let mut last = None;
    for i in 0..4 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))),
            time: Some(f64::from(i) / 60.0),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let mut cx = PanelCtx {
                machine: &mut t.machine,
                doc: &mut t.doc,
                settings: &mut t.settings,
                log: &mut t.log,
                run: &t.run,
                nav: &mut t.nav,
                actions: &mut t.actions,
                stage: s.stage(),
                mode: LayoutMode::Medium,
                ui: &t.ui,
                run_view: &t.run_view,
                breakpoints: &t.breakpoints,
                chrome: &mut t.chrome,
            };
            ui.scope_builder(egui::UiBuilder::new().max_rect(rect).id_salt(tab), |ui| {
                ui.set_clip_rect(rect);
                panels.tab_ui(tab, ui, &mut cx);
            });
        });
        out.textures_delta.clear();
        last = Some(out);
    }
    let out = last.expect("frames ran");
    let mut found = layout_problems(&out, rect, 0.0, &format!("{} {tab:?} at {width} px", s.name()));
    // Nothing is painted outside the tab's rect.
    for r in runs(&out) {
        if r.clip.intersect(r.rect).width() > 0.0 && !rect.expand(1.0).contains_rect(r.clip.intersect(r.rect)) {
            found.push(format!("{} {tab:?} at {width} px: {:?} is painted outside the tab", s.name(), r.text));
        }
    }
    found
}

/// Every Write and Assemble dock tab at the 380 px minimum, the editor at 540 px.
#[test]
fn dock_tabs_fit_at_380_px_and_the_editor_at_540_px() {
    let mut found = Vec::new();
    for s in SCENARIOS {
        for tab in tabs_of(s.stage()) {
            let main = matches!(tab, Tab::Editor | Tab::TextSegment);
            let width = if tab == Tab::Editor { 540.0 } else { 380.0 };
            if main && s.stage() == Stage::Assemble {
                // The listing is the Assemble stage's main pane: checked at 540 px.
                found.extend(tab_problems(s, tab, 540.0));
            } else {
                found.extend(tab_problems(s, tab, width));
            }
        }
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
