//! The keyboard focus ring on the Write and Assemble surfaces (POLISH-WRITE
//! consistency sweep, SS §3.10): Tab through every dock tab of every Write
//! and Assemble scenario; whenever a control (not a text field, which shows
//! its own focused border) holds the keyboard focus and is in view, a focus
//! ring is painted around it.

use super::{SCENARIOS, tabs_of};
use crate::panels::editor::EditorRequest;
use crate::panels::testing::scenarios::{Scenario, scenario};
use crate::panels::testing::{self, TestCtx};
use crate::panels::{PanelCtx, Panels, Tab};
use crate::theme::palette_ctx;
use crate::wb::focus;
use crate::workbench::LayoutMode;
use eframe::egui::{self, Event, Key, Modifiers, Pos2, Rect, Shape, text_edit::TextEditState, vec2};

fn tab_key() -> Event {
    Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// Whether `c` is the focus colour, at any opacity (the out-of-date listing
/// is drawn faded, its ring too).
fn is_focus(c: egui::Color32, focus: egui::Color32) -> bool {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let [fr, fg, fb, _] = focus.to_srgba_unmultiplied();
    a > 0 && [(r, fr), (g, fg), (b, fb)].iter().all(|&(x, y)| x.abs_diff(y) <= 4)
}

/// The rects of every focus-ring stroke a frame painted.
fn rings(out: &egui::FullOutput, color: egui::Color32) -> Vec<Rect> {
    fn walk(shape: &Shape, color: egui::Color32, found: &mut Vec<Rect>) {
        match shape {
            Shape::Vec(v) => v.iter().for_each(|s| walk(s, color, found)),
            Shape::Rect(r) if is_focus(r.stroke.color, color) && r.stroke.width == focus::RING_W => found.push(r.rect),
            Shape::LineSegment { points, stroke } if is_focus(stroke.color, color) && stroke.width == focus::RING_W => {
                found.push(Rect::from_two_pos(points[0], points[1]));
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for c in &out.shapes {
        walk(&c.shape, color, &mut found);
    }
    found
}

/// Tab through `tab` of scenario `s` drawn alone in a 480 × 700 rect.
/// Returns the problems and how many focused controls were judged.
fn missing_rings(s: Scenario, tab: Tab, find_bar: bool) -> (Vec<String>, usize) {
    let mut t: TestCtx = scenario(s);
    let ctx = egui::Context::default();
    testing::install(&ctx);
    let mut panels = Panels::new();
    if find_bar {
        // The find bar open on a query: its toggles, links and icon buttons.
        panels.editor.request(EditorRequest::Find);
    }
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(480.0, 700.0));
    let mut found = Vec::new();
    let mut seen = Vec::new();
    for i in 0..80 {
        let events = match i {
            // A query in the focused find field, so Replace and All are live.
            2 if find_bar => vec![Event::Text("$sp".into())],
            4.. if i % 2 == 0 => vec![tab_key()],
            _ => vec![],
        };
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1200.0, 800.0))),
            time: Some(f64::from(i) / 60.0),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            focus::track(ui.ctx());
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
        // Judge the frame after a Tab (the focus moved in it).
        if i < 5 || i % 2 == 0 || !focus::keyboard_nav(&ctx) {
            continue;
        }
        let Some(id) = ctx.memory(|m| m.focused()) else { continue };
        if TextEditState::load(&ctx, id).is_some() {
            continue;
        }
        let Some(response) = ctx.read_response(id) else { continue };
        let shown = response.rect.intersect(rect);
        if shown.width() < 4.0 || shown.height() < 4.0 || !response.sense.is_focusable() {
            continue;
        }
        if seen.contains(&id) {
            break;
        }
        seen.push(id);
        let p = palette_ctx(&ctx);
        let ringed = rings(&out, p.focus).iter().any(|r| r.expand(1.0).intersects(shown));
        if !ringed {
            found.push(format!(
                "{} {tab:?} (find bar {find_bar}): no focus ring around the focused control at {:?}",
                s.name(),
                response.rect
            ));
        }
    }
    (found, seen.len())
}

#[test]
fn every_focused_control_shows_the_ring() {
    let mut found = Vec::new();
    let mut controls = 0;
    for s in SCENARIOS {
        for tab in tabs_of(s.stage()) {
            let (missing, judged) = missing_rings(s, tab, false);
            found.extend(missing);
            controls += judged;
            if tab == Tab::Editor {
                let (missing, judged) = missing_rings(s, tab, true);
                found.extend(missing);
                controls += judged;
            }
        }
    }
    assert!(controls > 40, "Tab reached only {controls} controls");
    assert!(found.is_empty(), "{}", found.join("\n"));
}
