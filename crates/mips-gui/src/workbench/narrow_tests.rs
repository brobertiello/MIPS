//! The workbench in narrow windows and at large text (POLISH-KIT, SS §11,
//! RB §12): the real app at 1440, 1280, 1024 and 960 px wide, at the default
//! 14 pt and at 24 pt text. Write and Assemble side docks stay at least
//! 380 px wide, the Compact Run dock is the 400 px merged dock (380 at the
//! 960 px minimum, where the code view gives way) with More ▾ and the Machine
//! strip, the header never overlaps the body, and the leaves never overlap
//! each other or leave the body.

use super::layout::{PRIMARY_MIN, PxTargets, SIDE_MIN};
use super::{LayoutMode, Stage};
use crate::panels::Tab;
use crate::panels::testing::scenarios::{Scenario, ScenarioApp, scenario_app};
use crate::theme_audit::workbench::frame_with;
use crate::wb::metrics::metrics_ctx;
use eframe::egui::{self, Rect, Vec2, vec2};

/// The window sizes of the narrow check (the boards' three and the minimum).
const SIZES: [Vec2; 4] = [vec2(1440.0, 900.0), vec2(1280.0, 800.0), vec2(1024.0, 768.0), vec2(960.0, 600.0)];
/// The default text size and the large one.
const TEXT_SIZES: [f32; 2] = [14.0, 24.0];

/// Resize the app, set its text size and let the layout settle.
fn resize(a: &mut ScenarioApp, size: Vec2, text: f32) -> egui::FullOutput {
    a.size = size;
    a.app.settings.font_size = text;
    a.app.settings.code_font_size = text;
    for _ in 0..4 {
        frame_with(a, Vec::new());
    }
    frame_with(a, Vec::new())
}

/// The main-surface leaf holding `tab`.
fn leaf(a: &ScenarioApp, tab: Tab) -> Rect {
    let dock = a.app.workbench.dock();
    let path = dock.find_tab(&tab).unwrap_or_else(|| panic!("{tab:?} is open"));
    dock.leaf(path.node_path()).expect("leaf").rect
}

/// Every text painted in a frame.
fn texts(out: &egui::FullOutput) -> Vec<String> {
    fn visit(shape: &egui::Shape, acc: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => acc.push(t.galley.text().to_owned()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, acc)),
            _ => {}
        }
    }
    let mut acc = Vec::new();
    out.shapes.iter().for_each(|c| visit(&c.shape, &mut acc));
    acc
}

/// The checks every stage shares: the body sits below the header and inside
/// the window, and the main-surface leaves stay in the body without overlapping.
fn check_body(a: &ScenarioApp, what: &str) {
    let m = metrics_ctx(&a.ctx);
    let body = a.app.shell.workspace;
    assert!(body.top() >= m.header_h - 0.5, "{what}: the body starts below the header: {body:?}");
    assert!(body.right() <= a.size.x + 0.5 && body.bottom() <= a.size.y + 0.5, "{what}: {body:?}");
    let leaves: Vec<Rect> = a
        .app
        .workbench
        .dock()
        .iter_leaves()
        .filter(|(p, l)| p.surface.is_main() && l.rect.is_positive())
        .map(|(_, l)| l.rect)
        .collect();
    for (i, r) in leaves.iter().enumerate() {
        assert!(body.expand(1.0).contains_rect(*r), "{what}: leaf {r:?} leaves the body {body:?}");
        for other in &leaves[i + 1..] {
            let overlap = r.intersect(*other);
            assert!(!overlap.is_positive() || overlap.area() < 2.0, "{what}: leaves overlap: {r:?} {other:?}");
        }
    }
}

/// Write and Assemble: the side dock keeps its 380 px minimum next to the
/// main view at every width and text size.
#[test]
fn write_and_assemble_docks_keep_their_minimum_width() {
    for (scenario, side_tab, main_tab) in
        [(Scenario::WriteEditing, Tab::Reference, Tab::Editor), (Scenario::AssembleOk, Tab::Report, Tab::TextSegment)]
    {
        let mut a = scenario_app(scenario);
        for size in SIZES {
            for text in TEXT_SIZES {
                let out = resize(&mut a, size, text);
                let what = format!("{} at {}×{} and {text} pt", scenario.name(), size.x, size.y);
                check_body(&a, &what);
                let (side, main) = (leaf(&a, side_tab), leaf(&a, main_tab));
                assert!(side.width() >= SIDE_MIN - 0.5, "{what}: the side dock is {} wide", side.width());
                assert!(main.width() > 0.0 && main.right() <= side.left(), "{what}: {main:?} beside {side:?}");
                titles_inside(&a, &out, side, &what);
            }
        }
    }
}

/// Run: Wide and Medium keep the side column at its px target; Compact (1024
/// and 960) shows the 400 px merged dock with More ▾, the Machine strip and
/// the console drawer.
#[test]
fn the_run_stage_fits_every_width() {
    let mut a = scenario_app(Scenario::RunPaused);
    for size in SIZES {
        for text in TEXT_SIZES {
            let out = resize(&mut a, size, text);
            let what = format!("run at {}×{} and {text} pt", size.x, size.y);
            check_body(&a, &what);
            let wb = &a.app.workbench;
            let mode = LayoutMode::of(size.x);
            assert_eq!(wb.mode, mode, "{what}");
            assert_eq!(wb.stage, Stage::Run);
            let code = leaf(&a, Tab::Code);
            let side = leaf(&a, Tab::Registers);
            assert!(code.right() <= side.left(), "{what}: the code view beside the side column");
            assert!(code.width() > 0.0, "{what}");
            if mode == LayoutMode::Compact {
                assert!(wb.active_kind().compact, "{what}: the merged dock");
                // 400 px wherever the code view keeps its 540; at the 960 px
                // minimum the merged dock keeps at least the 380 every dock keeps.
                let target = PxTargets::of(mode).run_side;
                let body = side.right() - code.left();
                let expected = if body - mode.gap() - target >= PRIMARY_MIN { target } else { SIDE_MIN };
                assert!((side.width() - expected).abs() <= 1.0, "{what}: the merged dock is {} wide", side.width());
                let shown = texts(&out);
                assert!(shown.iter().any(|t| t == "More"), "{what}: More ▾ in the merged tab bar");
                assert!(wb.has_drawer(), "{what}: the console drawer");
                assert!(shown.iter().any(|t| t.contains("Console")), "{what}: the drawer bar");
            } else {
                assert!(!wb.active_kind().compact, "{what}");
                assert!(side.width() >= SIDE_MIN - 0.5, "{what}: the side column is {} wide", side.width());
            }
        }
    }
}

/// The Compact merged dock shows the Machine strip over every tab but Machine.
#[test]
fn the_compact_dock_shows_the_machine_strip() {
    let mut a = scenario_app(Scenario::RunPaused);
    let with_strip = resize(&mut a, vec2(1024.0, 768.0), 14.0);
    let strip = |out: &egui::FullOutput| texts(out).iter().any(|t| t.contains("Next:"));
    assert!(strip(&with_strip), "the strip over Registers: {:?}", texts(&with_strip));
}

/// At large text in the smallest window the merged dock's caption gives way
/// to the panel, and the closed drawer drops the last console line instead of
/// showing a lone "…" (regressions found in the 960 × 600, 24 pt shots).
#[test]
fn large_text_keeps_the_merged_panel_and_a_clean_drawer_bar() {
    let mut a = scenario_app(Scenario::RunPaused);
    a.app.machine.console.print(
        "Recursive factorial
0! = 1
1! = ",
    );
    let roomy = resize(&mut a, vec2(1024.0, 768.0), 14.0);
    assert!(texts(&roomy).iter().any(|t| t.starts_with("last line")), "the last line at 1024");
    assert!(texts(&roomy).iter().any(|t| t.contains("Tabs can still be dragged")), "the caption at 1024");
    let tight = resize(&mut a, vec2(960.0, 600.0), 24.0);
    let shown = texts(&tight);
    assert!(!shown.iter().any(|t| t.contains("Tabs can still be dragged")), "no caption at 960 and 24 pt");
    assert!(shown.iter().any(|t| t.contains("$zero")), "the Registers panel shows");
    let m = metrics_ctx(&a.ctx);
    let code = leaf(&a, Tab::Code);
    let (bar, _) = super::drawer::rects(code, m.drawer_h, m.s);
    // A last line cut down to its ellipsis is a sliver of a text shape.
    let slivers: Vec<(String, Rect)> = text_rects(&tight)
        .into_iter()
        .filter(|(t, r)| t.starts_with("last line") && bar.contains(r.center()) && r.width() < 40.0)
        .collect();
    assert!(slivers.is_empty(), "no lone ellipsis in the drawer bar: {slivers:?}");
}

/// Every tab title in the bar of the leaf `leaf` ends inside the leaf: a
/// leaf too narrow for its titles cuts the tabs behind with "…" instead of
/// letting the last one run past the dock's border.
fn titles_inside(a: &ScenarioApp, out: &egui::FullOutput, leaf: Rect, what: &str) {
    let m = metrics_ctx(&a.ctx);
    let bar = Rect::from_min_size(leaf.min, vec2(leaf.width(), m.tab_bar_h));
    let titles: Vec<(String, Rect)> =
        text_rects(out).into_iter().filter(|(t, r)| !t.trim().is_empty() && bar.contains(r.center())).collect();
    assert!(titles.len() >= 2, "{what}: the side leaf's tabs: {titles:?}");
    for (t, r) in &titles {
        assert!(
            r.right() <= leaf.right() - 2.0,
            "{what}: the tab {t:?} runs past the dock's border: {r:?} in {leaf:?}"
        );
    }
}

/// Every text painted in a frame, with its rect.
fn text_rects(out: &egui::FullOutput) -> Vec<(String, Rect)> {
    fn visit(shape: &egui::Shape, acc: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => acc.push((t.galley.text().to_owned(), t.visual_bounding_rect())),
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, acc)),
            _ => {}
        }
    }
    let mut acc = Vec::new();
    out.shapes.iter().for_each(|c| visit(&c.shape, &mut acc));
    acc
}
