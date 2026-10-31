//! Readability audit of the workbench chrome (POLISH-KIT, SYSTEM-20): the
//! dock tab bars with their badges and accessories, the Compact console
//! drawer, More ▾ with its menu, the merged-dock caption and floating dock
//! windows, in every `panels::testing::scenarios` state, in Light, Dark and
//! Phosphor, on the real app's frames.
//!
//! Only text inside the chrome counts here; the panel bodies are audited by
//! their areas (`write_assemble`, `run`, `windows`). [`body_problems`] lists
//! what the full frames show elsewhere, for the area owners.

use crate::panels::Tab;
use crate::panels::testing::audit::{self as readability, AuditOptions, AuditProblem};
use crate::panels::testing::scenarios::{Scenario, ScenarioApp, scenario_app};
use crate::settings::ThemeChoice;
use crate::theme::palette_ctx;
use crate::wb::metrics::metrics_ctx;
use crate::workbench::{Stage, drawer};
use eframe::egui::{FontFamily, FullOutput, Pos2, Rect, Shape, pos2, vec2};

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

/// Height of the merged-dock caption strip audited at the merged leaf's bottom (px).
const CAPTION_H: f32 = 56.0;

/// The rects of the workbench chrome in the app's last frame.
pub fn chrome_rects(a: &ScenarioApp) -> Vec<Rect> {
    let p = palette_ctx(&a.ctx);
    let m = metrics_ctx(&a.ctx);
    let bar_h = m.tab_bar_h + p.frame.width.round() + 1.0;
    let wb = &a.app.workbench;
    let dock = wb.dock();
    let mut rects = Vec::new();
    for (_, leaf) in dock.iter_leaves() {
        if !leaf.rect.is_positive() {
            continue;
        }
        if !leaf.tab_bar_hidden {
            rects.push(Rect::from_min_size(leaf.rect.min, vec2(leaf.rect.width(), bar_h)));
        }
        let merged = wb.active_kind().compact && leaf.tabs.contains(&Tab::Registers);
        if merged {
            rects.push(Rect::from_min_max(pos2(leaf.rect.left(), leaf.rect.bottom() - CAPTION_H), leaf.rect.max));
        }
    }
    if wb.has_drawer()
        && let Some(path) = dock.find_tab(&Tab::Code)
        && let Ok(leaf) = dock.leaf(path.node_path())
    {
        let (bar, open) = drawer::rects(leaf.rect, m.drawer_h, m.s);
        rects.push(bar);
        if wb.drawer_open {
            rects.push(Rect::from_min_size(open.min, vec2(open.width(), bar_h)));
        }
    }
    rects
}

/// Whether a problem's text lies in one of `rects`.
fn inside(p: &AuditProblem, rects: &[Rect]) -> bool {
    rects.iter().any(|r| r.contains(p.rect.center()))
}

/// Switch the app to `theme` and let it settle.
fn use_theme(a: &mut ScenarioApp, theme: ThemeChoice) {
    a.app.settings.set_theme_choice(theme);
    for _ in 0..3 {
        frame_with(a, Vec::new());
    }
}

/// Audit one frame: (chrome problems, other problems), each described.
fn audit_frame(a: &mut ScenarioApp, what: &str, extra: &[Rect]) -> (Vec<String>, Vec<String>) {
    a.dismiss_toasts();
    frame_with(a, Vec::new());
    let out = frame_with(a, Vec::new());
    let mut rects = chrome_rects(a);
    assert!(!rects.is_empty(), "{what}: the frame has workbench chrome");
    rects.extend_from_slice(extra);
    let (mut chrome, mut body) = (Vec::new(), Vec::new());
    for p in readability::audit(&a.ctx, &out, &AuditOptions::default()) {
        let line = format!("{what}: {}", readability::describe(&p));
        if inside(&p, &rects) { chrome.push(line) } else { body.push(line) }
    }
    // Phosphor sets every text role in IBM Plex Mono (SS §2.2).
    let shown = chrome_texts(&out, &rects);
    assert!(!shown.is_empty(), "{what}: the chrome shows text");
    if palette_ctx(&a.ctx).is_phosphor() {
        for (text, family) in shown.iter().filter(|(_, f)| !is_mono(f)) {
            chrome.push(format!("{what}: {text:?} is set in {family:?}, not mono"));
        }
    }
    (chrome, body)
}

/// Whether a family is the monospace one (egui's or a named Plex Mono weight).
fn is_mono(family: &FontFamily) -> bool {
    match family {
        FontFamily::Monospace => true,
        FontFamily::Name(name) => name.starts_with("mono"),
        FontFamily::Proportional => false,
    }
}

/// Each text run painted inside `rects`, with its font family.
fn chrome_texts(out: &FullOutput, rects: &[Rect]) -> Vec<(String, FontFamily)> {
    fn visit(shape: &Shape, rects: &[Rect], acc: &mut Vec<(String, FontFamily)>) {
        match shape {
            Shape::Text(t) => {
                let at = t.visual_bounding_rect().center();
                if rects.iter().any(|r| r.contains(at)) {
                    for section in &t.galley.job.sections {
                        let range = usize::from(section.byte_range.start)..usize::from(section.byte_range.end);
                        let text = t.galley.job.text.get(range).unwrap_or_default().trim().to_owned();
                        if !text.is_empty() {
                            acc.push((text, section.format.font_id.family.clone()));
                        }
                    }
                }
            }
            Shape::Vec(v) => v.iter().for_each(|s| visit(s, rects, acc)),
            _ => {}
        }
    }
    let mut acc = Vec::new();
    out.shapes.iter().for_each(|c| visit(&c.shape, rects, &mut acc));
    acc
}

/// Every chrome problem of `s` in every theme, and the other problems seen.
fn audit_scenario(s: Scenario) -> (Vec<String>, Vec<String>) {
    let mut a = scenario_app(s);
    let (mut chrome, mut body) = (Vec::new(), Vec::new());
    for theme in THEMES {
        use_theme(&mut a, theme);
        let what = format!("{} {theme:?}", s.name());
        let (c, b) = audit_frame(&mut a, &what, &[]);
        chrome.extend(c);
        body.extend(b);
        if s == Scenario::CompactDrawerOpen {
            // The drawer closed, then More ▾ open over the merged leaf.
            a.app.workbench.drawer_open = false;
            let (c, b) = audit_frame(&mut a, &format!("{what} drawer closed"), &[]);
            chrome.extend(c);
            body.extend(b);
            let menu = open_more(&mut a);
            assert!(!menu.is_empty(), "{what}: More ▾ opens its menu");
            let (c, b) = audit_frame(&mut a, &format!("{what} More menu"), &menu);
            chrome.extend(c);
            body.extend(b);
            close_popups(&mut a);
        }
    }
    (chrome, body)
}

/// Click More ▾ in the merged leaf; returns the rects of the open menu.
fn open_more(a: &mut ScenarioApp) -> Vec<Rect> {
    let Some(leaf) = leaf_of(a, Tab::Registers) else { return Vec::new() };
    let m = metrics_ctx(&a.ctx);
    // More ▾ sits at the right end of the bar's tabs; click along the bar until a popup opens.
    let y = leaf.top() + m.tab_bar_h / 2.0;
    let mut x = leaf.right() - 20.0;
    while x > leaf.left() + 100.0 {
        click(a, pos2(x, y));
        let popups = popup_rects(a);
        if !popups.is_empty() {
            return popups;
        }
        x -= 30.0;
    }
    Vec::new()
}

fn leaf_of(a: &ScenarioApp, tab: Tab) -> Option<Rect> {
    let dock = a.app.workbench.dock();
    let path = dock.find_tab(&tab)?;
    dock.leaf(path.node_path()).ok().map(|l| l.rect)
}

fn click(a: &mut ScenarioApp, at: Pos2) {
    use eframe::egui::{Event, Modifiers, PointerButton};
    let press =
        |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    for events in [vec![Event::PointerMoved(at)], vec![press(true)], vec![press(false)], vec![], vec![]] {
        frame_with(a, events);
    }
}

fn close_popups(a: &mut ScenarioApp) {
    use eframe::egui::{Event, Key, Modifiers};
    let esc =
        Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    frame_with(a, vec![esc]);
    frame_with(a, vec![]);
}

/// One frame of the app with input `events` (as `ScenarioApp::frame`, whose
/// input has none). The clock moves on by the predicted frame time, so once
/// this runs, `ScenarioApp::frame` (its own clock) must not run again.
pub fn frame_with(a: &mut ScenarioApp, events: Vec<eframe::egui::Event>) -> eframe::egui::FullOutput {
    let mut input = eframe::egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, a.size)),
        events,
        ..Default::default()
    };
    let mut frame = eframe::Frame::_new_kittest();
    eframe::App::raw_input_hook(&mut a.app, &a.ctx, &mut input);
    let app = &mut a.app;
    let mut out = a.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut frame));
    out.textures_delta.clear();
    out
}

/// The rects of the visible popups (above the background and panel layers).
fn popup_rects(a: &ScenarioApp) -> Vec<Rect> {
    a.ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|l| l.order == eframe::egui::Order::Foreground)
            .filter_map(|l| m.area_rect(l.id))
            .collect()
    })
}

/// Every chrome problem of every scenario (floating dock windows are
/// audited by `floating_dock_windows_are_readable_in_every_theme`).
fn chrome_problems(scenarios: &[Scenario]) -> (Vec<String>, Vec<String>) {
    let (mut chrome, mut body) = (Vec::new(), Vec::new());
    for &s in scenarios {
        let (c, b) = audit_scenario(s);
        chrome.extend(c);
        body.extend(b);
    }
    (chrome, body)
}

fn assert_chrome_readable(scenarios: &[Scenario]) {
    let (chrome, body) = chrome_problems(scenarios);
    if !body.is_empty() {
        eprintln!("problems outside the workbench chrome (for their areas):\n{}", body.join("\n"));
    }
    assert!(chrome.is_empty(), "hard-to-read workbench chrome:\n{}", chrome.join("\n"));
}

/// The text of the full frames outside the chrome, for the area owners
/// (`cargo test -p mips-gui --lib body_problems -- --ignored --nocapture`).
#[test]
#[ignore = "a report for the other areas, not a gate"]
fn body_problems() {
    let (_, body) = chrome_problems(&Scenario::ALL);
    println!("{}", body.join("\n"));
}

#[test]
fn the_write_and_assemble_chrome_is_readable_in_every_theme() {
    let list: Vec<Scenario> = Scenario::ALL.iter().copied().filter(|s| s.stage() != Stage::Run).collect();
    assert_chrome_readable(&list);
}

#[test]
fn the_run_chrome_is_readable_in_every_theme() {
    let list: Vec<Scenario> = Scenario::ALL.iter().copied().filter(|s| s.stage() == Stage::Run).collect();
    assert_chrome_readable(&list);
}

/// A tab popped out into a floating window: its window's tab bar is chrome too.
#[test]
fn floating_dock_windows_are_readable_in_every_theme() {
    let mut a = scenario_app(Scenario::RunPaused);
    let mut found = Vec::new();
    let body = a.app.shell.workspace;
    a.app.workbench.pop_out(Tab::Pipeline, body);
    for theme in THEMES {
        use_theme(&mut a, theme);
        let window = leaf_of(&a, Tab::Pipeline).expect("the floating Pipeline");
        assert!(!a.app.workbench.dock().find_tab(&Tab::Pipeline).unwrap().surface.is_main());
        let (c, _) = audit_frame(&mut a, &format!("pop-out {theme:?}"), &[window]);
        found.extend(c);
    }
    assert!(found.is_empty(), "{}", found.join("\n"));
}
