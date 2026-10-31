//! Tests of Help ▸ Keyboard shortcuts and About: both drawn and audited in
//! three themes, every shell shortcut listed once with its key chip, the
//! close routes, Licenses opening About over the shortcuts, the LICENSES
//! lines with and without the bundled fonts, the layer above the toasts, the
//! position below the header and the glyphs.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::{self, audit};
use crate::settings::{Settings, ThemeChoice};
use eframe::egui::{Event, FullOutput, PointerButton, RawInput};

const THREE: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

/// A context in `theme` at the default text sizes, after one pass.
fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    let d = Settings::default();
    appearance::apply(&ctx, StyleKey { theme, body: d.font_size, mono: d.code_font_size });
    ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
    ctx
}

/// One frame of `draw` in a 1440 × 900 window with `events`.
fn frame(ctx: &Context, events: Vec<Event>, draw: impl FnMut(&Context)) -> FullOutput {
    frame_in(ctx, vec2(1440.0, 900.0), events, draw)
}

fn frame_in(ctx: &Context, size: Vec2, events: Vec<Event>, mut draw: impl FnMut(&Context)) -> FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
        time: Some(ctx.input(|i| i.time) + 0.2),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| draw(ui.ctx()));
    out.textures_delta.clear();
    out
}

/// Every text drawn in `out`, one per line.
fn texts(out: &FullOutput) -> Vec<String> {
    out.shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some(t.galley.text().to_string()),
            _ => None,
        })
        .collect()
}

/// The rect of the first text shape that reads `text`.
fn text_rect(out: &FullOutput, text: &str) -> Option<Rect> {
    out.shapes.iter().find_map(|c| match &c.shape {
        egui::Shape::Text(t) if t.galley.text() == text => Some(t.galley.rect.translate(t.pos.to_vec2())),
        _ => None,
    })
}

fn esc() -> Event {
    Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

fn click(at: egui::Pos2) -> Vec<Event> {
    let button =
        |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    vec![Event::PointerMoved(at), button(true), button(false)]
}

/// Two frames (the modal measures itself in the first).
fn settle(ctx: &Context, mut draw: impl FnMut(&Context)) -> FullOutput {
    frame(ctx, vec![], &mut draw);
    frame(ctx, vec![], &mut draw)
}

#[test]
fn the_shortcuts_window_lists_every_row_in_three_themes() {
    for theme in THREE {
        let ctx = themed(theme);
        let mut open = true;
        let out = settle(&ctx, |ctx| {
            shortcuts_window(ctx, &mut open);
        });
        assert!(open);
        audit::assert_readable(&ctx, &out);
        let all = texts(&out);
        for title in ["RUN", "FILE & EDIT", "HELP", "STAGES", SHORTCUTS_TITLE, LICENSES_LINK] {
            assert!(all.iter().any(|t| t == title), "{theme:?}: {title} in {all:?}");
        }
        for row in shortcuts::HELP.iter().flat_map(|s| s.rows) {
            assert!(all.iter().any(|t| t.contains(row.label.trim_end_matches(" ▸ Larger / Smaller"))), "{}", row.label);
            let chip = shortcuts::keys_text(&ctx, row.keys);
            let chip = if chip.is_empty() { MENU_CHIP.to_string() } else { chip };
            // ⇧ is painted (Icon::Shift) over a space of the text (R89).
            let chip = chip.replace('\u{21e7}', " ");
            assert!(all.contains(&chip), "{theme:?}: chip {chip}");
        }
        assert!(all.iter().any(|t| t == "Ctrl+Z / Y"), "the combined undo row");
        assert!(all.iter().any(|t| t == "About MIPS/LAB"));
    }
}

/// The board's geometry: 860 wide, centred, 30 px rows in three columns, the
/// window below the header and above the toasts.
#[test]
fn the_shortcuts_window_follows_the_board() {
    let ctx = themed(ThemeChoice::Light);
    let mut open = true;
    let out = settle(&ctx, |ctx| {
        shortcuts_window(ctx, &mut open);
    });
    let window = ctx.memory(|m| m.area_rect(shortcuts_id())).expect("the modal area");
    assert!((window.width() - text_width(&ctx, SHORTCUTS_W)).abs() < 1.0, "{window:?}");
    assert!((window.center().x - 720.0).abs() < 1.0, "centred: {window:?}");
    let header = metrics_ctx(&ctx).header_h;
    assert!(window.top() >= header + 16.0, "below the header (R25): {window:?}");
    assert!(window.bottom() < 900.0);
    let assemble = text_rect(&out, "Assemble").expect("Assemble row");
    let pause = text_rect(&out, "Pause").expect("Pause row");
    let new = text_rect(&out, "New").expect("New row");
    let help = text_rect(&out, "Help for the word under the cursor").expect("F1 row");
    assert!((pause.center().y - assemble.center().y - 2.0 * SHORTCUT_ROW_H).abs() < 0.5, "30 px rows");
    assert!((new.center().y - assemble.center().y).abs() < 0.5, "columns start together");
    assert!(new.left() > assemble.right() && help.left() > new.right(), "three columns");
    let stages = text_rect(&out, "Switch to Write (stage 1)").expect("stages row");
    assert!(stages.left() == help.left() && stages.top() > help.bottom(), "STAGES under HELP");
    let layer = ctx.memory(|m| m.areas().visible_layer_ids().into_iter().find(|l| l.id == shortcuts_id()));
    assert_eq!(layer.map(|l| l.order), Some(MODAL_ORDER));
    assert!(MODAL_ORDER > Order::Foreground, "above the toast layer (R43)");
}

#[test]
fn the_shortcuts_window_closes_on_esc_cross_and_backdrop() {
    let ctx = themed(ThemeChoice::Light);
    let mut open = true;
    settle(&ctx, |ctx| {
        shortcuts_window(ctx, &mut open);
    });
    frame(&ctx, vec![esc()], |ctx| {
        shortcuts_window(ctx, &mut open);
    });
    assert!(!open, "Esc");
    let mut open = true;
    settle(&ctx, |ctx| {
        shortcuts_window(ctx, &mut open);
    });
    let window = ctx.memory(|m| m.area_rect(shortcuts_id())).unwrap();
    for events in click(egui::pos2(window.right() - 18.0 - 12.0, window.top() + 23.0)) {
        frame(&ctx, vec![events], |ctx| {
            shortcuts_window(ctx, &mut open);
        });
    }
    assert!(!open, "the ✕");
    let mut open = true;
    settle(&ctx, |ctx| {
        shortcuts_window(ctx, &mut open);
    });
    for events in click(egui::pos2(20.0, 880.0)) {
        frame(&ctx, vec![events], |ctx| {
            shortcuts_window(ctx, &mut open);
        });
    }
    assert!(!open, "a backdrop click");
}

/// The shell's handling of the two windows (app/windows.rs): a Licenses
/// click opens the one About modal (`show_about`) on top (R82).
fn shell(ctx: &Context, shortcuts: &mut bool, about: &mut bool) {
    about_window(ctx, about);
    if shortcuts_window(ctx, shortcuts) == Some(ShortcutsEvent::Licenses) {
        *about = true;
        ctx.move_to_top(about_layer());
    }
}

/// Licenses is reported; the About it opens shows over the shortcuts, and
/// closing About comes back.
#[test]
fn licenses_opens_about_over_the_shortcuts() {
    let ctx = themed(ThemeChoice::Light);
    let (mut open, mut about) = (true, false);
    let out = settle(&ctx, |ctx| shell(ctx, &mut open, &mut about));
    let link = text_rect(&out, LICENSES_LINK).expect("the link");
    let mut reported = Vec::new();
    for event in click(link.center()) {
        frame(&ctx, vec![event], |ctx| reported.extend(shortcuts_window(ctx, &mut open)));
    }
    assert_eq!(reported, [ShortcutsEvent::Licenses]);
    about = true;
    ctx.move_to_top(about_layer());
    let out = settle(&ctx, |ctx| shell(ctx, &mut open, &mut about));
    assert!(open && about);
    let all = texts(&out);
    assert!(all.iter().any(|t| t == "About MIPS/LAB") && all.iter().any(|t| t == ABOUT_WRITTEN_IN), "{all:?}");
    let top = ctx.layer_id_at(ctx.memory(|m| m.area_rect(about_id())).unwrap().center());
    assert_eq!(top, Some(about_layer()), "About is over the shortcuts");
    audit::assert_readable(&ctx, &out);
    frame(&ctx, vec![esc()], |ctx| shell(ctx, &mut open, &mut about));
    let out = settle(&ctx, |ctx| shell(ctx, &mut open, &mut about));
    assert!(open && !about, "Esc closes About first");
    assert!(!texts(&out).iter().any(|t| t == ABOUT_WRITTEN_IN));
    frame(&ctx, vec![esc()], |ctx| shell(ctx, &mut open, &mut about));
    assert!(!open);
}

#[test]
fn about_shows_the_version_paragraphs_and_licenses_in_three_themes() {
    for theme in THREE {
        let ctx = themed(theme);
        let mut open = true;
        let out = settle(&ctx, |ctx| about_window(ctx, &mut open));
        assert!(open);
        audit::assert_readable(&ctx, &out);
        let all = texts(&out).join("\n");
        assert!(all.contains("About MIPS/LAB") && all.contains("MIPS/LAB"));
        assert!(all.contains(&format!("Version {}", env!("CARGO_PKG_VERSION"))));
        for line in ABOUT_PARAGRAPHS.iter().chain([&ABOUT_WRITTEN_IN]) {
            assert!(all.replace('\n', " ").contains(line.split(' ').take(4).collect::<Vec<_>>().join(" ").as_str()));
        }
        assert!(all.contains("LICENSES"));
        for line in about_licenses(fonts::PLEX_BUNDLED) {
            assert!(all.contains(line), "{line}");
        }
        assert_eq!(all.contains(PLEX_LICENSE), fonts::PLEX_BUNDLED);
        let window = ctx.memory(|m| m.area_rect(about_id())).expect("the modal area");
        assert!((window.width() - text_width(&ctx, ABOUT_W)).abs() < 1.0, "{window:?}");
    }
}

#[test]
fn about_lists_plex_only_when_bundled() {
    assert_eq!(about_licenses(true)[0], PLEX_LICENSE);
    assert_eq!(about_licenses(true).len(), 3);
    assert!(!about_licenses(false).contains(&PLEX_LICENSE));
    assert_eq!(about_licenses(false), ["egui, eframe, egui_extras, egui_dock — MIT or Apache-2.0", "rfd — MIT"]);
}

#[test]
fn about_closes_with_its_button() {
    let ctx = themed(ThemeChoice::Dark);
    let mut open = true;
    let out = settle(&ctx, |ctx| about_window(ctx, &mut open));
    let close = text_rect(&out, "Close").expect("the Close button");
    for event in click(close.center()) {
        frame(&ctx, vec![event], |ctx| about_window(ctx, &mut open));
    }
    assert!(!open);
}

/// At 960 × 600 both windows fit below the header.
#[test]
fn the_windows_fit_the_smallest_window() {
    let ctx = themed(ThemeChoice::Light);
    let size = vec2(960.0, 600.0);
    let (mut shortcuts, mut about) = (true, true);
    for _ in 0..2 {
        frame_in(&ctx, size, vec![], |ctx| {
            shortcuts_window(ctx, &mut shortcuts);
            about_window(ctx, &mut about);
        });
    }
    let header = metrics_ctx(&ctx).header_h;
    for id in [shortcuts_id(), about_id()] {
        let r = ctx.memory(|m| m.area_rect(id)).expect("drawn");
        assert!(r.left() >= 0.0 && r.right() <= 960.0, "{r:?}");
        assert!(r.top() >= header && r.bottom() <= 600.0, "{r:?}");
    }
}

#[test]
fn modal_top_keeps_windows_below_the_header() {
    assert_eq!(modal_top(900.0, 420.0, 56.0, 1.0), 120.0);
    assert_eq!(modal_top(600.0, 500.0, 56.0, 1.0), 72.0, "never over the header");
    assert_eq!(modal_top(600.0, 480.0, 56.0, 1.0), 72.0);
    assert_eq!(modal_top(1200.0, 400.0, 56.0, 1.0), 200.0);
}

/// The literal non-ASCII characters of this module and the shortcut labels
/// render in Plex Sans or are painted (PLAN §0 rule 5).
#[test]
fn help_strings_have_their_glyphs() {
    let ctx = themed(ThemeChoice::Light);
    let family = egui::FontFamily::Proportional;
    let mut plain: Vec<&str> =
        vec![SHORTCUTS_ABOUT, PLEX_LICENSE, "egui, eframe, egui_extras, egui_dock — MIT or Apache-2.0"];
    plain.extend(shortcuts::HELP.iter().flat_map(|s| s.rows.iter().flat_map(|r| [r.label, r.hover])));
    for t in plain {
        let missing = text::missing_glyphs(&ctx, &family, t);
        assert!(missing.iter().all(|&c| crate::wb::icons::glyph_icon(c).is_some()), "{t}: {missing:?}");
    }
    assert!(text::missing_glyphs(&ctx, &family, SHORTCUTS_ABOUT).is_empty(), "· is a real glyph");
}

/// A row's hover text shows above the modal, also after a click inside the
/// window (a press moves the modal's layer to the top of its order).
#[test]
fn hover_text_stays_above_the_modal_after_a_click() {
    let ctx = themed(ThemeChoice::Light);
    let mut open = true;
    let out = settle(&ctx, |ctx| {
        shortcuts_window(ctx, &mut open);
    });
    let at = text_rect(&out, "Assemble").expect("Assemble row").center();
    let hover = "Assemble the program in the editor";
    let mut shown = |events: Vec<Event>| {
        let out = frame(&ctx, events, |ctx| {
            shortcuts_window(ctx, &mut open);
        });
        texts(&out).iter().any(|t| t == hover)
    };
    shown(vec![Event::PointerMoved(at)]);
    for _ in 0..5 {
        shown(vec![]);
    }
    assert!(shown(vec![]), "the hover text shows");
    let top = ctx.memory(|m| m.areas().top_layer_id(MODAL_ORDER)).unwrap();
    assert_ne!(top.id, shortcuts_id(), "the tooltip is above the modal");
    for events in click(at) {
        shown(vec![events]);
    }
    shown(vec![Event::PointerMoved(at + vec2(2.0, 0.0))]);
    for _ in 0..5 {
        shown(vec![]);
    }
    assert!(shown(vec![]), "the hover text shows again");
    let top = ctx.memory(|m| m.areas().top_layer_id(MODAL_ORDER)).unwrap();
    assert_ne!(top.id, shortcuts_id(), "the tooltip is still above the modal");
}

/// No row label is cut with "…" at 1440 px in any theme: the window widens
/// when Phosphor's monospaced labels need more than the board's 860 px.
#[test]
fn no_shortcut_label_is_cut_in_any_theme() {
    let labels: Vec<&str> = shortcuts::HELP.iter().flat_map(|s| s.rows).map(|r| r.label).collect();
    for theme in THREE {
        let ctx = themed(theme);
        let mut open = true;
        let out = settle(&ctx, |ctx| {
            shortcuts_window(ctx, &mut open);
        });
        let mut cut = Vec::new();
        let mut seen = 0;
        for clipped in &out.shapes {
            // A label with a painted glyph (View ▸ Larger) is laid out with the glyph's room.
            if let egui::Shape::Text(t) = &clipped.shape
                && !t.galley.text().trim().is_empty()
                && labels.iter().any(|l| l.contains(t.galley.text().trim()))
            {
                seen += 1;
                if t.galley.elided {
                    cut.push(t.galley.text().to_string());
                }
            }
        }
        let plain = labels.iter().filter(|l| l.is_ascii()).count();
        assert!(seen >= plain, "{theme:?}: every row is drawn ({seen} of {plain})");
        assert!(cut.is_empty(), "{theme:?}: cut labels {cut:?}");
    }
}
