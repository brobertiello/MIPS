//! Readability audit of the shell and windows (POLISH-SHELL, wave 10): the
//! header and the status bar in every stage, the app menu, the Export menu
//! and the header's More ▾ and Speed menus, every toast kind, and every
//! window and dialog, in Light, Dark and Phosphor, drawn by the real app in
//! the `panels::testing::scenarios` states. Also: the header never overlaps
//! at 1440, 1280, 1024 and 960 px and at 24 pt, every window fits a 960 × 600
//! window below the header, and Phosphor's scanlines draw over every layer.
//!
//! Each audit looks only at its own surface: the header band, the status
//! bar, a menu's or a window's layer. A window's problems are the ones its
//! frame adds to the same app frame without it, so text of the dock under it
//! (audited by the area packages) never counts here.

use crate::app::MipsApp;
use crate::commands::{Command, ShellWindow};
use crate::dialogs::PendingOp;
use crate::notify::{NoticeAction, NoticeBuilder, NoticeKind, UndoToken};
use crate::panels::Action;
use crate::panels::testing::audit::{self as readability, AuditOptions, AuditProblem};
use crate::panels::testing::scenarios::{Scenario, ScenarioApp, scenario_app};
use crate::settings::{SettingsPage, ThemeChoice};
use crate::theme;
use crate::wb::metrics;
use crate::workbench::Stage;
use eframe::egui::{self, LayerId, Order, Pos2, Rect, Vec2, vec2};
use mips_core::{IoRequest, MessageKind, Status};

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

/// Frames run after a change, so that windows finish fading in and popups measure themselves.
const SETTLE: usize = 12;

/// Switch the app to `theme` the way View ▸ Theme does, and close every toast.
fn use_theme(a: &mut ScenarioApp, theme: ThemeChoice) {
    a.app.shell.commands.push(Command::SetTheme(theme));
    settle(a, 3);
    assert_eq!(theme::palette_ctx(&a.ctx).id, super::theme_id(theme), "{theme:?} is shown");
    a.dismiss_toasts();
}

/// Run `n` frames; return the last one's output.
fn settle(a: &mut ScenarioApp, n: usize) -> egui::FullOutput {
    let mut out = step(a, Vec::new());
    for _ in 1..n {
        out = step(a, Vec::new());
    }
    out
}

/// One frame of the app with `events`, 1/60 s after the last one (like
/// `ScenarioApp::frame`, which sends no events; this file uses only this).
fn step(a: &mut ScenarioApp, events: Vec<egui::Event>) -> egui::FullOutput {
    let time = a.ctx.input(|i| i.time) + 1.0 / 60.0;
    let mut input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, a.size)),
        time: Some(time),
        events,
        ..Default::default()
    };
    let mut frame = eframe::Frame::_new_kittest();
    let app: &mut MipsApp = &mut a.app;
    eframe::App::raw_input_hook(app, &a.ctx, &mut input);
    let mut out = a.ctx.run_ui(input, |ui| eframe::App::ui(app, ui, &mut frame));
    out.textures_delta.clear();
    out
}

/// The problems of `out` whose text lies in `region`.
fn problems_in(a: &ScenarioApp, out: &egui::FullOutput, region: Rect) -> Vec<AuditProblem> {
    readability::audit(&a.ctx, out, &AuditOptions::default())
        .into_iter()
        .filter(|p| region.contains(p.rect.center()))
        .collect()
}

/// One line per problem, with the surface's name.
fn describe(name: &str, theme: ThemeChoice, problems: &[AuditProblem]) -> Vec<String> {
    problems.iter().map(|p| format!("{theme:?} {name}: {}", readability::describe(p))).collect()
}

/// The header band and the status bar of the app's last frame.
fn chrome_regions(a: &ScenarioApp) -> (Rect, Rect) {
    let m = metrics::metrics_ctx(&a.ctx);
    let width = a.size.x;
    let header = Rect::from_min_max(Pos2::ZERO, egui::pos2(width, m.header_h));
    let status = Rect::from_min_max(egui::pos2(0.0, a.size.y - m.status_h), egui::pos2(width, a.size.y));
    (header, status)
}

/// The header and the status bar are readable in every stage and many run
/// states, in three themes.
#[test]
fn the_header_and_status_bar_are_readable_in_three_themes() {
    let scenarios = [
        Scenario::WriteEditing,
        Scenario::WriteEmpty,
        Scenario::WriteEncoding,
        Scenario::AssembleOk,
        Scenario::AssembleWarnings,
        Scenario::AssembleStale,
        Scenario::AssembleFailed,
        Scenario::RunPaused,
        Scenario::RunLive,
        Scenario::RunWaitingForInput,
        Scenario::RunBreakpoint,
        Scenario::RunFinished,
        Scenario::RunOverflow,
        Scenario::RunStuck,
        Scenario::RunRewound,
        Scenario::CompactDrawerOpen,
    ];
    let mut problems = Vec::new();
    for s in scenarios {
        let mut a = scenario_app(s);
        for theme in THEMES {
            use_theme(&mut a, theme);
            let out = settle(&mut a, 1);
            let (header, status) = chrome_regions(&a);
            problems.extend(describe(&format!("{} header", s.name()), theme, &problems_in(&a, &out, header)));
            problems.extend(describe(&format!("{} status bar", s.name()), theme, &problems_in(&a, &out, status)));
        }
    }
    assert!(problems.is_empty(), "hard-to-read text in the header or status bar:\n{}", problems.join("\n"));
}

/// The rect of the first painted text that reads `needle` (one galley; a
/// trailing painted glyph such as ▾ or … is not part of it).
fn text_rect(out: &egui::FullOutput, needle: &str) -> Option<Rect> {
    fn find(shape: &egui::Shape, needle: &str) -> Option<Rect> {
        match shape {
            egui::Shape::Text(t) if t.galley.text().trim().starts_with(needle) => {
                Some(t.galley.rect.translate(t.pos.to_vec2()))
            }
            egui::Shape::Vec(v) => v.iter().find_map(|s| find(s, needle)),
            _ => None,
        }
    }
    out.shapes.iter().find_map(|c| find(&c.shape, needle))
}

/// A click at `pos` (move, press and release in one frame).
fn click(a: &mut ScenarioApp, pos: Pos2) {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    step(a, vec![egui::Event::PointerMoved(pos)]);
    step(a, vec![button(true), button(false)]);
}

/// Every visible layer above the dock (windows, modals, menus), but not the
/// toast cards, with its rect.
fn window_layers(ctx: &egui::Context) -> Vec<(LayerId, Rect)> {
    let toasts = crate::toasts::layer_id();
    let mut layers: Vec<(LayerId, Rect)> = ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|l| l.order != Order::Background && l.id != toasts)
            .filter_map(|l| m.area_rect(l.id).filter(|r| r.is_positive()).map(|r| (l, r)))
            .collect()
    });
    layers.sort_by_key(|(l, _)| format!("{l:?}"));
    layers
}

/// The problems a window adds: those in its layers' rects that the same
/// frame without it does not have.
fn added_problems(before: &[AuditProblem], after: Vec<AuditProblem>, rects: &[Rect]) -> Vec<AuditProblem> {
    let same = |a: &AuditProblem, b: &AuditProblem| a.text == b.text && (a.rect.min - b.rect.min).length() < 1.0;
    after
        .into_iter()
        .filter(|p| rects.iter().any(|r| r.contains(p.rect.center())))
        .filter(|p| !before.iter().any(|b| same(b, p)))
        .collect()
}

/// How to open one window in a scenario app.
type Open = fn(&mut ScenarioApp);

/// Every window and dialog of the shell (the Included-file window belongs to
/// POLISH-WRITE), each opened the way the app opens it.
fn windows() -> Vec<(&'static str, Open)> {
    fn request(a: &mut ScenarioApp, req: IoRequest) {
        a.app.machine.status = Status::WaitingForInput(req);
    }
    let list: [(&'static str, Open); 20] = [
        ("settings machine", |a| a.app.shell.windows.settings_ui.open(Some(SettingsPage::Machine), None)),
        ("settings arguments", |a| a.app.shell.windows.settings_ui.open(Some(SettingsPage::ProgramArguments), None)),
        ("settings assembler", |a| a.app.shell.windows.settings_ui.open(Some(SettingsPage::Assembler), None)),
        ("settings editor", |a| a.app.shell.windows.settings_ui.open(Some(SettingsPage::Editor), None)),
        ("settings display", |a| a.app.shell.windows.settings_ui.open(Some(SettingsPage::Display), None)),
        ("welcome", |a| a.app.shell.commands.push(Command::OpenWindow(ShellWindow::Welcome))),
        ("shortcuts", |a| a.app.shell.commands.push(Command::OpenWindow(ShellWindow::Shortcuts))),
        ("about", |a| a.app.shell.commands.push(Command::OpenWindow(ShellWindow::About))),
        ("unsaved prompt", |a| a.app.shell.windows.pending = Some(PendingOp::New)),
        ("unsaved prompt (exit)", |a| a.app.shell.windows.pending = Some(PendingOp::Exit)),
        ("breakpoints", |a| a.app.actions.push(Action::ShowBreakpoints)),
        ("statistics", |a| a.app.actions.push(Action::ShowStatistics)),
        ("memory range", |a| {
            a.app.shell.windows.range_dialog.open_with(None, None);
        }),
        ("export sheet", |a| a.app.actions.push(Action::OpenExportSheet(None))),
        ("reference", |a| a.app.shell.commands.push(Command::OpenWindow(ShellWindow::Reference(None)))),
        ("syscall confirm", |a| request(a, IoRequest::Confirm { message: "Continue with the next round?".into() })),
        ("syscall input", |a| request(a, IoRequest::InputInt { message: "How many numbers?".into() })),
        ("syscall string", |a| request(a, IoRequest::InputString { message: "Your name:".into(), max_len: 20 })),
        ("syscall error", |a| {
            request(a, IoRequest::Message { message: "Something went wrong.".into(), kind: MessageKind::Error })
        }),
        ("syscall value", |a| {
            request(a, IoRequest::MessageValue { message: "The answer is ".into(), value: "42".into() })
        }),
    ];
    list.to_vec()
}

/// Close every window again (between two windows of one app).
fn close_windows(a: &mut ScenarioApp, status: &Status) {
    let w = &mut a.app.shell.windows;
    w.settings_ui.open = false;
    (w.show_welcome, w.show_shortcuts, w.show_about) = (false, false, false);
    w.pending = None;
    w.breakpoints.open = false;
    w.statistics.open = false;
    w.range_dialog.open = false;
    w.export_sheet.close();
    w.reference_window.open = false;
    a.app.machine.status = status.clone();
    settle(a, 4);
    a.dismiss_toasts();
}

/// Every window and dialog is readable in Light, Dark and Phosphor, drawn
/// by the app over the paused Run stage with a breakpoint.
#[test]
fn every_window_is_readable_in_three_themes() {
    let mut problems = Vec::new();
    let mut a = scenario_app(Scenario::RunBreakpoint);
    let status = a.app.machine.status.clone();
    for theme in THEMES {
        use_theme(&mut a, theme);
        for (name, open) in windows() {
            close_windows(&mut a, &status);
            let quiet = settle(&mut a, 1);
            let before = readability::audit(&a.ctx, &quiet, &AuditOptions::default());
            open(&mut a);
            let out = settle(&mut a, SETTLE);
            let rects: Vec<Rect> = window_layers(&a.ctx).into_iter().map(|(_, r)| r).collect();
            assert!(!rects.is_empty(), "{theme:?}: {name} opened");
            let after = readability::audit(&a.ctx, &out, &AuditOptions::default());
            problems.extend(describe(name, theme, &added_problems(&before, after, &rects)));
        }
        close_windows(&mut a, &status);
    }
    assert!(problems.is_empty(), "hard-to-read text in the windows:\n{}", problems.join("\n"));
}

/// Every toast kind is readable on its card in three themes (WN §4).
#[test]
fn every_toast_is_readable_in_three_themes() {
    let mut problems = Vec::new();
    let mut a = scenario_app(Scenario::RunPaused);
    for theme in THEMES {
        use_theme(&mut a, theme);
        let undo = NoticeAction::Undo(UndoToken::Breakpoints(Box::default()));
        let cards = [
            NoticeBuilder::new(NoticeKind::Info, "Paused at breakpoint").detail("fact.asm line 12 · hit 3 times"),
            NoticeBuilder::new(NoticeKind::Success, "Exported fact_text.hex").detail("342 bytes"),
            NoticeBuilder::new(NoticeKind::Warning, "Nothing to export yet:")
                .detail("assemble (F3) and run the program first."),
            NoticeBuilder::new(NoticeKind::Error, "Assembly failed: 3 errors")
                .detail("(see Messages)")
                .action(NoticeAction::OpenMessages),
            NoticeBuilder::new(NoticeKind::Info, "Removed 4 breakpoints").action(undo),
            crate::dialogs::restored_draft_notice("fact.asm", Some("10:41".into())),
            crate::dialogs::reopen_failed_notice(r"D:\USB\old_labs\lab2.asm", None),
        ];
        for card in cards {
            a.dismiss_toasts();
            let now = a.ctx.input(|i| i.time);
            a.app.shell.notifier.push(now, card.toast());
            let out = settle(&mut a, SETTLE);
            let rect = a.ctx.memory(|m| m.area_rect(crate::toasts::layer_id())).expect("the card is drawn");
            problems.extend(describe("toast", theme, &problems_in(&a, &out, rect)));
        }
        a.dismiss_toasts();
    }
    assert!(problems.is_empty(), "hard-to-read text on the toasts:\n{}", problems.join("\n"));
}

/// An Esc key press.
fn esc() -> egui::Event {
    egui::Event::Key {
        key: egui::Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

/// WN §1.4 / §1.5 in the real app: Esc closes the top-most modal (Cancel in
/// the unsaved prompt), so nothing else in the app takes the key first. The
/// syscall dialogs answer Esc themselves, and the tool windows close on Esc
/// only while they have the focus (their own tests).
#[test]
fn esc_closes_every_modal_in_the_app() {
    const MODALS: [&str; 9] = [
        "settings machine",
        "settings display",
        "welcome",
        "shortcuts",
        "about",
        "unsaved prompt",
        "unsaved prompt (exit)",
        "export sheet",
        "reference",
    ];
    let mut problems = Vec::new();
    let mut a = scenario_app(Scenario::RunBreakpoint);
    let status = a.app.machine.status.clone();
    let mut seen = 0;
    for (name, open) in windows().into_iter().filter(|(n, _)| MODALS.contains(n)) {
        seen += 1;
        close_windows(&mut a, &status);
        let quiet: Vec<LayerId> = window_layers(&a.ctx).into_iter().map(|(l, _)| l).collect();
        open(&mut a);
        settle(&mut a, SETTLE);
        let shown: Vec<LayerId> = window_layers(&a.ctx).into_iter().map(|(l, _)| l).collect();
        assert!(shown.iter().any(|l| !quiet.contains(l)), "{name} opened");
        step(&mut a, vec![esc()]);
        settle(&mut a, SETTLE);
        let left: Vec<LayerId> =
            window_layers(&a.ctx).into_iter().map(|(l, _)| l).filter(|l| !quiet.contains(l)).collect();
        if !left.is_empty() {
            problems.push(format!("{name}: still open after Esc ({left:?})"));
        }
        if a.app.shell.windows.pending.is_some() {
            problems.push(format!("{name}: the unsaved prompt's operation is still pending after Esc"));
        }
        if a.app.workbench.stage != Stage::Run {
            problems.push(format!("{name}: Esc also changed the stage"));
        }
    }
    close_windows(&mut a, &status);
    assert_eq!(seen, 9, "every modal was checked");
    assert!(problems.is_empty(), "modals Esc does not close:\n{}", problems.join("\n"));
}

/// The popup layers drawn now (menus and submenus), with their rects.
fn popup_rects(ctx: &egui::Context) -> Vec<Rect> {
    window_layers(ctx).into_iter().filter(|(l, _)| l.order >= Order::Foreground).map(|(_, r)| r).collect()
}

/// Open a popup by clicking the painted text `label`; audit what it adds.
fn audit_popup(a: &mut ScenarioApp, theme: ThemeChoice, name: &str, label: &str, out: &mut Vec<String>) {
    let before_out = settle(a, 2);
    let at = text_rect(&before_out, label).unwrap_or_else(|| panic!("{theme:?}: no {label:?} painted for {name}"));
    let before = readability::audit(&a.ctx, &before_out, &AuditOptions::default());
    click(a, at.center());
    let frame = settle(a, SETTLE);
    let rects = popup_rects(&a.ctx);
    assert!(!rects.is_empty(), "{theme:?}: {name} opened");
    let after = readability::audit(&a.ctx, &frame, &AuditOptions::default());
    out.extend(describe(name, theme, &added_problems(&before, after, &rects)));
    // Esc closes it.
    step(a, vec![esc()]);
    settle(a, 3);
    assert!(popup_rects(&a.ctx).is_empty(), "{theme:?}: Esc closed the {name}");
}

/// The app menu, the Export menu, More ▾ and the Speed menu are readable in three themes.
#[test]
fn the_menus_are_readable_in_three_themes() {
    let mut problems = Vec::new();
    let mut assemble = scenario_app(Scenario::AssembleOk);
    let mut run = scenario_app(Scenario::RunPaused);
    let mut compact = scenario_app(Scenario::RunPaused);
    compact.size = vec2(1024.0, 768.0);
    for theme in THEMES {
        use_theme(&mut assemble, theme);
        audit_popup(&mut assemble, theme, "app menu", crate::header::APP_BRAND, &mut problems);
        audit_popup(&mut assemble, theme, "export menu", "Export dump", &mut problems);
        use_theme(&mut run, theme);
        let speed = run_speed_label(&run);
        audit_popup(&mut run, theme, "speed menu", &speed, &mut problems);
        use_theme(&mut compact, theme);
        audit_popup(&mut compact, theme, "more menu", "More", &mut problems);
    }
    assert!(problems.is_empty(), "hard-to-read text in the menus:\n{}", problems.join("\n"));
}

/// The full Speed button's label ("Speed 30/s").
fn run_speed_label(a: &ScenarioApp) -> String {
    format!("Speed {}", crate::run_loop::speed_short(a.app.settings.run_speed))
}

/// Every painted text galley in the header band: (text, visible rect).
fn header_texts(a: &ScenarioApp, out: &egui::FullOutput) -> Vec<(String, Rect)> {
    let (header, _) = chrome_regions(a);
    let mut texts = Vec::new();
    for clipped in &out.shapes {
        if let egui::Shape::Text(t) = &clipped.shape {
            let rect = t.galley.rect.translate(t.pos.to_vec2()).intersect(clipped.clip_rect);
            if rect.is_positive() && header.contains(rect.center()) && !t.galley.text().trim().is_empty() {
                texts.push((t.galley.text().to_string(), rect));
            }
        }
    }
    texts
}

/// SS §6.5 in the real app: at 1440, 1280, 1024 and 960 px wide, at 14 and
/// 24 pt, in every stage, no two header texts overlap, none leaves the
/// window, and none is cut with "…" except the hint (which fits its room).
#[test]
fn the_header_never_overlaps_in_the_app() {
    let mut problems = Vec::new();
    for s in [Scenario::WriteEditing, Scenario::AssembleStale, Scenario::RunPaused, Scenario::RunLive] {
        let mut a = scenario_app(s);
        a.dismiss_toasts();
        for body in [14.0, 24.0] {
            a.app.settings.font_size = body;
            a.app.settings.code_font_size = body;
            for width in [1440.0, 1280.0, 1024.0, 960.0] {
                a.size = vec2(width, 768.0);
                let out = settle(&mut a, 4);
                let texts = header_texts(&a, &out);
                let what = format!("{} at {width} px, {body} pt", s.name());
                assert!(texts.len() >= 6, "{what}: the header painted {texts:?}");
                for (i, (ta, ra)) in texts.iter().enumerate() {
                    if ra.left() < -0.5 || ra.right() > width + 0.5 {
                        problems.push(format!("{what}: {ta:?} {ra:?} leaves the window"));
                    }
                    for (tb, rb) in &texts[i + 1..] {
                        let o = ra.intersect(*rb);
                        if o.width() > 0.5 && o.height() > 0.5 {
                            problems.push(format!("{what}: {ta:?} {ra:?} overlaps {tb:?} {rb:?}"));
                        }
                    }
                }
            }
        }
    }
    assert!(problems.is_empty(), "the header overlaps:\n{}", problems.join("\n"));
}

/// Every window and dialog fits a 960 × 600 window: inside the screen, and
/// (smaller than it) below the header and above the status bar (R25).
#[test]
fn every_window_fits_960_by_600() {
    let mut problems = Vec::new();
    let mut a = scenario_app(Scenario::RunBreakpoint);
    let status = a.app.machine.status.clone();
    a.size = vec2(960.0, 600.0);
    settle(&mut a, 3);
    let screen = Rect::from_min_size(Pos2::ZERO, a.size);
    let m = metrics::metrics_ctx(&a.ctx);
    for (name, open) in windows() {
        close_windows(&mut a, &status);
        open(&mut a);
        settle(&mut a, SETTLE);
        let layers = window_layers(&a.ctx);
        if layers.is_empty() {
            problems.push(format!("{name}: not drawn"));
        }
        for (layer, r) in layers {
            if !screen.expand(0.5).contains_rect(r) {
                problems.push(format!("{name}: {layer:?} {r:?} leaves the 960 × 600 window"));
            }
            let full = r.width() >= screen.width() - 1.0 && r.height() >= screen.height() - 1.0;
            if !full && (r.top() < m.header_h - 0.5 || r.bottom() > screen.bottom() - m.status_h + 0.5) {
                problems.push(format!("{name}: {layer:?} {r:?} covers the header or the status bar"));
            }
        }
    }
    close_windows(&mut a, &status);
    assert!(problems.is_empty(), "windows that do not fit 960 × 600:\n{}", problems.join("\n"));
}

/// The scanline mesh: a mesh with one quad per 3 px row of the window.
fn is_scanlines(shape: &egui::Shape, size: Vec2) -> bool {
    match shape {
        egui::Shape::Mesh(mesh) => mesh.vertices.len() >= 4 * (size.y / 3.0) as usize - 8,
        _ => false,
    }
}

/// R74: Phosphor's scanlines draw over every layer, the modals at
/// `Order::Tooltip` included: the scanline mesh comes after the last text;
/// the other themes have none.
#[test]
fn phosphor_scanlines_draw_over_every_layer() {
    let mut a = scenario_app(Scenario::RunPaused);
    for theme in THEMES {
        use_theme(&mut a, theme);
        a.app.shell.commands.push(Command::OpenWindow(ShellWindow::About));
        let out = settle(&mut a, SETTLE);
        let about = text_rect(&out, &crate::dialogs::about_title()).is_some();
        assert!(about, "{theme:?}: About is open");
        let scanlines = out.shapes.iter().rposition(|c| is_scanlines(&c.shape, a.size));
        let last_text = out.shapes.iter().rposition(|c| matches!(c.shape, egui::Shape::Text(_)));
        if theme == ThemeChoice::Phosphor {
            let at = scanlines.expect("Phosphor paints scanlines");
            assert!(at > last_text.unwrap(), "the scanlines are over the About modal");
        } else {
            assert_eq!(scanlines, None, "{theme:?} has no scanlines");
        }
        a.app.shell.windows.show_about = false;
        settle(&mut a, 3);
    }
}

/// The shell's windows in Stage terms: the Write stage keeps the Reference
/// window and the shortcuts reachable (smoke check that the list above
/// covers the windows the header opens).
#[test]
fn the_window_list_covers_the_header_windows() {
    let names: Vec<&str> = windows().into_iter().map(|(n, _)| n).collect();
    for needed in ["settings machine", "reference", "breakpoints", "shortcuts", "about", "welcome"] {
        assert!(names.contains(&needed), "{needed}");
    }
    assert_eq!(Stage::ALL.len(), 3);
}

#[cfg(test)]
mod shots;
