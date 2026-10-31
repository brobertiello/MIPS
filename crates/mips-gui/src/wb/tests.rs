//! Kit tests that span several wb modules: glyph coverage, icon painting,
//! the keyboard-only focus ring, and window chrome in the three themes.

use super::button::{ButtonKind, WbButton};
use super::icons::{self, Icon, glyph_icon};
use super::window::{self, CloseReason, ModalSpec, Scrim, ToolAnchor, ToolSpec};
use super::{Role, focus};
use crate::appearance::{self, StyleKey};
use crate::settings::ThemeChoice;
use crate::theme::palette_ctx;
use eframe::egui::{
    self, Color32, Context, Event, FontFamily, FontId, Key, Modifiers, RawInput, Rect, Shape, pos2, vec2,
};

/// Run one pass of `ctx` and return its output with the texture deltas
/// handled (egui panics when unapplied deltas are dropped).
pub fn run(ctx: &Context, input: RawInput, f: impl FnMut(&mut egui::Ui)) -> egui::FullOutput {
    let mut out = ctx.run_ui(input, f);
    out.textures_delta.clear();
    out
}

/// A context with the app's fonts and appearance in `theme` that has run one pass.
fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    crate::fonts::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    // No fade-in, so windows paint their exact colours on their second frame.
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let _ = run(&ctx, screen(1280.0, 800.0), |_| {});
    ctx
}

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

fn screen(w: f32, h: f32) -> RawInput {
    RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(w, h))), ..Default::default() }
}

fn with_events(events: Vec<Event>) -> RawInput {
    RawInput { events, ..screen(1280.0, 800.0) }
}

fn key(k: Key) -> Event {
    Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// The glyphs C5 says `glyph_icon` covers.
const SPEC_GLYPHS: &str = "▾▸◂●○◐◔▲▼✕✖✓✔◀▶❚⤢→←↑↓⮩↺↻↶↷⚙⚠⏳✎◆◇■ƒ⌕⋯★";

#[test]
fn glyph_icon_covers_the_spec_glyphs() {
    for c in SPEC_GLYPHS.chars() {
        assert!(glyph_icon(c).is_some(), "no icon for {c:?} (U+{:04X})", c as u32);
    }
    // Text that egui draws itself is left alone.
    for c in "aZ09 ·…—–“”‘’×÷≤≥≈²³°±".chars() {
        assert_eq!(glyph_icon(c), None, "{c:?}");
    }
}

/// Every non-ASCII character the shell, kit and spec strings put on screen
/// either exists in egui's fonts or is painted by `wb::icons` (SS §2.1, WN §1.3,
/// RC §1). Extends `toolbar::tests::ui_glyphs_render` (SHELL-HEADER removes
/// that one in wave 3).
#[test]
fn every_text_glyph_renders() {
    let ctx = themed(ThemeChoice::Light);
    use crate::toolbar::icons as tb;
    // The toolbar's own glyphs are typed (egui's fonts have them).
    let typed = [
        tb::ASSEMBLE,
        tb::RUN,
        tb::PAUSE,
        tb::STEP,
        tb::STEP_OVER,
        tb::STEP_OUT,
        tb::STEP_BACK,
        tb::RESET,
        tb::SPEED,
        tb::SETTINGS,
        tb::BREAKPOINT,
        tb::REMOVE,
        "•",
        "›",
        "…",
        "«»",
    ];
    for s in typed {
        for c in s.chars() {
            let ok = ctx.fonts_mut(|f| f.has_glyph(&FontId::proportional(14.0), c));
            assert!(ok, "glyph {c:?} (U+{:04X}) missing from the default fonts", c as u32);
        }
    }
    // Text runs: free punctuation (SS §2.1) and the glyphs of SS, WN, RC and RB.
    let text = "· … — – “ ” ‘ ’ × ÷ ≤ ≥ ≈ ² ³ ° ± − ¹ • › « » ▾ ▸ ▴ ◂ ◀ ▶ ❚ ● ○ ▲ ▼ ✕ ✖ ✓ ✔ ⇧ ⤢ → ← ↑ ↓ ↶ ↷ ↺ ↻ \
                ⚡ ◐ ◔ ⏳ ⮩ ⮪ ↵ ⚙ ⚠ ✎ ◆ ◇ ■ ƒ ⌕ ⋯ ★ ☐ ⓘ";
    // Kit text sets a char its mono font lacks in the proportional font
    // (`text::layout_glyphs`), so a char renders when it is painted or when
    // the proportional font has it.
    let sans_missing = super::text::missing_glyphs(&ctx, &FontFamily::Proportional, text);
    let unpainted: Vec<char> = sans_missing.into_iter().filter(|&c| glyph_icon(c).is_none() && c != '⇧').collect();
    assert!(unpainted.is_empty(), "the kit can neither draw nor paint {unpainted:?}");
    // ⇧ is never typed: shortcut text comes from shortcuts::text() (WN §1.3).
}

#[test]
fn icons_paint_shapes() {
    let ctx = themed(ThemeChoice::Light);
    let color = palette_ctx(&ctx).ink;
    for icon in Icon::ALL {
        let rect = Rect::from_min_size(pos2(20.0, 20.0), vec2(16.0, 16.0));
        let out = run(&ctx, screen(200.0, 200.0), |ui| icons::paint(ui.painter(), rect, icon, color));
        assert!(!out.shapes.is_empty(), "{icon:?} paints nothing");
        for clipped in &out.shapes {
            let bounds = clipped.shape.visual_bounding_rect();
            assert!(rect.expand(2.5).contains_rect(bounds), "{icon:?} spills out of its rect: {bounds:?}");
        }
        // Nothing for an empty rect.
        let out = run(&ctx, screen(200.0, 200.0), |ui| icons::paint(ui.painter(), Rect::NOTHING, icon, color));
        assert!(out.shapes.is_empty(), "{icon:?}");
    }
    // A disc paints its fill and the mark, not the outline of the round icons.
    let on = palette_ctx(&ctx).on_accent;
    let out = run(&ctx, screen(200.0, 200.0), |ui| {
        icons::disc(ui.painter(), pos2(50.0, 50.0), 9.0, color, Icon::Info, on);
    });
    let circles = out.shapes.iter().filter(|c| matches!(c.shape, Shape::Circle(_))).count();
    assert_eq!(circles, 2, "the disc and the dot of the i");
}

#[test]
fn every_glyph_icon_round_trips_to_a_painted_icon() {
    let icons: std::collections::HashSet<Icon> = SPEC_GLYPHS.chars().filter_map(glyph_icon).collect();
    assert!(icons.len() >= 30, "{} distinct icons", icons.len());
    assert!(Icon::ALL.contains(&Icon::Star));
}

/// Every rect fill in a frame's output, nested shapes included (a frame
/// paints its background as a `Shape::Vec`).
pub fn rect_fills(out: &egui::FullOutput) -> Vec<Color32> {
    fn visit(shape: &Shape, fills: &mut Vec<Color32>) {
        match shape {
            Shape::Rect(r) => fills.push(r.fill),
            Shape::Vec(shapes) => shapes.iter().for_each(|s| visit(s, fills)),
            _ => {}
        }
    }
    let mut fills = Vec::new();
    out.shapes.iter().for_each(|c| visit(&c.shape, &mut fills));
    fills
}

/// Shapes in the focus ring's colour and width in one frame's output.
fn ring_strokes(out: &egui::FullOutput, focus: Color32) -> usize {
    out.shapes
        .iter()
        .filter(|c| match &c.shape {
            Shape::Rect(r) => r.stroke.color == focus && r.stroke.width == focus::RING_W,
            Shape::LineSegment { stroke, .. } => stroke.color == focus && stroke.width == focus::RING_W,
            _ => false,
        })
        .count()
}

#[test]
fn focus_ring_only_for_keyboard() {
    for theme in THEMES {
        let ctx = themed(theme);
        let p = palette_ctx(&ctx);
        let frame = |events: Vec<Event>, focus_it: bool| {
            run(&ctx, with_events(events), |ui| {
                focus::track(ui.ctx());
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    ui.add_space(20.0);
                    let response = WbButton::new("Step").key("F7").show(ui);
                    if focus_it {
                        response.request_focus();
                    }
                });
            })
        };
        frame(vec![], true);
        let pointer = frame(vec![], true);
        assert!(!focus::keyboard_nav(&ctx));
        assert_eq!(ring_strokes(&pointer, p.focus), 0, "{theme:?}: no ring for a focus the pointer gave");
        frame(vec![key(Key::Tab)], true);
        assert!(focus::keyboard_nav(&ctx), "Tab turns keyboard navigation on");
        let keyboard = frame(vec![], true);
        assert!(ring_strokes(&keyboard, p.focus) > 0, "{theme:?}: the ring shows for keyboard focus");
        // A pointer press turns it off again.
        frame(
            vec![Event::PointerButton {
                pos: pos2(1.0, 1.0),
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Modifiers::NONE,
            }],
            true,
        );
        assert!(!focus::keyboard_nav(&ctx));
        let after = frame(vec![], true);
        assert_eq!(ring_strokes(&after, p.focus), 0, "{theme:?}: the ring goes with the pointer press");
    }
}

#[test]
fn disabled_buttons_do_not_click_but_still_hover() {
    let ctx = themed(ThemeChoice::Light);
    let frame = |events: Vec<Event>| {
        let mut seen = (Rect::NOTHING, false, false);
        let _ = run(&ctx, with_events(events), |ui| {
            let r = WbButton::new("Over").key("F10").enabled(false).tooltip("Nothing to step over.").show(ui);
            assert!(!r.enabled());
            seen = (r.rect, r.clicked(), r.contains_pointer());
        });
        seen
    };
    let (rect, _, _) = frame(vec![]);
    let at = rect.center();
    let press = |pressed| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let (_, _, hovered) = frame(vec![Event::PointerMoved(at)]);
    assert!(hovered, "a disabled button still reports the pointer (for its tooltip)");
    frame(vec![press(true)]);
    let (_, clicked, _) = frame(vec![press(false)]);
    assert!(!clicked);
}

#[test]
fn button_measure_matches_its_rect_and_kinds_change_padding() {
    let ctx = themed(ThemeChoice::Light);
    let _ = run(&ctx, screen(1280.0, 800.0), |ui| {
        ui.horizontal(|ui| {
            let step = WbButton::new("Step").key("F7");
            let measured = step.measure(ui);
            let shown = step.show(ui);
            assert!((shown.rect.width() - measured).abs() < 0.5);
            assert_eq!(shown.rect.height(), super::metrics(ui).button_h);
            let primary = WbButton::new("Step").key("F7").kind(ButtonKind::Primary).measure(ui);
            assert!(primary > measured, "primary buttons have 14 px padding");
            let wide = WbButton::new("Run").min_width(200.0).show(ui);
            assert_eq!(wide.rect.width(), 200.0);
            let gear = WbButton::new("Settings").icon(Icon::Gear).kind(ButtonKind::IconOnly).show(ui);
            assert_eq!(gear.rect.width(), gear.rect.height(), "icon-only buttons are square");
        });
    });
}

#[test]
fn window_clamp_keeps_a_margin() {
    let ctx = Context::default();
    let _ = run(&ctx, screen(960.0, 600.0), |_| {});
    assert_eq!(window::clamp_window(&ctx, vec2(900.0, 700.0)), vec2(900.0, 552.0));
    assert_eq!(window::clamp_window(&ctx, vec2(400.0, 300.0)), vec2(400.0, 300.0));
    let _ = run(&ctx, screen(100.0, 100.0), |_| {});
    assert_eq!(window::clamp_window(&ctx, vec2(900.0, 700.0)), vec2(200.0, 150.0));
}

fn settings_spec() -> ModalSpec<'static> {
    ModalSpec {
        id: egui::Id::new("wb-test-modal"),
        title: "Settings",
        subtitle: Some("changes apply immediately and are remembered"),
        size: vec2(600.0, 400.0),
        scrim: Scrim::Normal,
        caption_above: Some("Press Esc to close"),
        close_on_backdrop: true,
        title_h: 0.0,
        order: window::MODAL_ORDER,
        close_button: true,
        auto_height: false,
    }
}

#[test]
fn window_modal_renders_and_closes_in_three_themes() {
    for theme in THEMES {
        let ctx = themed(theme);
        let p = palette_ctx(&ctx);
        let frame = |events: Vec<Event>| {
            let mut reason = CloseReason::None;
            let mut size = vec2(0.0, 0.0);
            let out = run(&ctx, with_events(events), |ui| {
                let (inner, why) = window::modal(
                    ui.ctx(),
                    settings_spec(),
                    |_| {},
                    |ui| {
                        size = ui.max_rect().size();
                        ui.label("body");
                        7
                    },
                );
                assert_eq!(inner, Some(7));
                reason = why;
            });
            (out, reason, size)
        };
        frame(vec![]);
        let (out, reason, size) = frame(vec![]);
        assert_eq!(reason, CloseReason::None);
        // The body gets the window minus its title bar and frame.
        let frame_w = p.frame.width;
        assert!((size.x - (600.0 - 2.0 * frame_w)).abs() < 1.0, "{size:?}");
        assert!((size.y - (400.0 - 2.0 * frame_w - window::MODAL_TITLE_H)).abs() < 1.0, "{size:?}");
        let fills = rect_fills(&out);
        assert!(fills.contains(&p.scrim), "{theme:?}: the scrim");
        assert!(fills.contains(&p.panel), "{theme:?}: the window");
        let (_, reason, _) = frame(vec![key(Key::Escape)]);
        assert_eq!(reason, CloseReason::Esc, "{theme:?}");
        // A click on the backdrop closes it where the spec allows.
        let at = pos2(5.0, 5.0);
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(at)]);
        frame(vec![press(true)]);
        let (_, reason, _) = frame(vec![press(false)]);
        assert_eq!(reason, CloseReason::Backdrop, "{theme:?}");
    }
}

#[test]
fn window_sizes_scale_with_the_text_size() {
    let ctx = Context::default();
    appearance::apply(&ctx, StyleKey { theme: ThemeChoice::Light, body: 21.0, mono: 21.0 });
    let mut size = vec2(0.0, 0.0);
    for _ in 0..2 {
        let _ = run(&ctx, screen(1600.0, 1000.0), |ui| {
            let (_, _) = window::modal(
                ui.ctx(),
                ModalSpec { caption_above: None, ..settings_spec() },
                |_| {},
                |ui| {
                    size = ui.max_rect().size();
                },
            );
        });
    }
    // 600 × 400 board px at chrome scale 1.5, minus the frame and the 48 × 1.5 title bar.
    let frame_w = palette_ctx(&ctx).frame.width;
    assert!((size.x - (900.0 - 2.0 * frame_w)).abs() < 1.0, "{size:?}");
    assert!((size.y - (600.0 - 2.0 * frame_w - 72.0)).abs() < 1.0, "{size:?}");
}

#[test]
fn window_tool_shows_while_open_in_three_themes() {
    for theme in THEMES {
        let ctx = themed(theme);
        let spec = ToolSpec {
            id: egui::Id::new("wb-test-tool"),
            title: "Breakpoints · 2",
            subtitle: None,
            width: 520.0,
            anchor: ToolAnchor::BelowRightOf(Rect::from_min_size(pos2(900.0, 10.0), vec2(120.0, 36.0)), vec2(0.0, 8.0)),
            resizable: false,
            title_h: 0.0,
        };
        let mut open = true;
        let mut shown = None;
        for _ in 0..2 {
            let _ = run(&ctx, screen(1280.0, 800.0), |ui| {
                shown = window::tool_window(
                    ui.ctx(),
                    &mut open,
                    spec,
                    |ui| {
                        super::button::small_button(ui, "Disable all", true);
                    },
                    |ui| {
                        super::banner::notice(ui, Role::Info, None, "No breakpoints yet.");
                        3
                    },
                );
            });
        }
        assert_eq!(shown, Some(3), "{theme:?}");
        open = false;
        let _ = run(&ctx, screen(1280.0, 800.0), |ui| {
            shown = window::tool_window(ui.ctx(), &mut open, spec, |_| {}, |_| 4);
        });
        assert_eq!(shown, None);
    }
    // The window opens under the right end of its anchor, inside the screen.
    let screen_rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 800.0));
    let at = window::tool_position(
        ToolAnchor::BelowRightOf(Rect::from_min_size(pos2(900.0, 10.0), vec2(120.0, 36.0)), vec2(0.0, 8.0)),
        520.0,
        screen_rect,
    );
    assert_eq!(at, pos2(500.0, 54.0));
    let centred = window::tool_position(ToolAnchor::Center, 520.0, screen_rect);
    assert_eq!(centred.x, 380.0);
    let clamped = window::tool_position(ToolAnchor::At(pos2(1200.0, 10.0)), 520.0, screen_rect);
    assert_eq!(clamped.x, 760.0);
}

#[test]
fn kit_widgets_render_in_three_themes() {
    use super::banner::{banner, notice, notice_strip, notice_tail};
    use super::bitfields::{BitFieldsStyle, FieldBox, FieldTone, bit_fields};
    use super::button::{checkbox16, key_chip, link, radio14, small_button};
    use super::chip::{ChipKind, chip, dropdown_chip, toggle_chip};
    use super::input::{Field, FieldState, text_field};
    use super::menu::{self, MenuItem};
    use super::table::{self, RowState};
    use super::tabs::{SegStyle, segmented, stage_tabs};
    use crate::workbench::Stage;
    for theme in THEMES {
        let ctx = themed(theme);
        let mut checked = true;
        let mut on = false;
        let mut seg = 1;
        let mut text = String::from("0x10010000");
        let out = run(&ctx, screen(1280.0, 1200.0), |ui| {
            let p = crate::theme::palette(ui);
            super::canvas::grid(ui.painter(), ui.max_rect(), &p);
            super::section(ui, "code · history");
            super::eyebrow(ui, "recent files", super::Tone::Label);
            super::card(ui, Some(p.accent), |ui| ui.label("card"));
            stage_tabs(ui, Stage::Assemble, [false, false, true], ["a", "b", "c"]);
            segmented(ui, &mut seg, &[(0, "Single", None), (1, "Double", Some("no"))], SegStyle::Ink);
            segmented(ui, &mut seg, &[(0, "Light", None), (1, "Dark", None)], SegStyle::Primary);
            segmented(ui, &mut seg, &[(0, "Hex", None), (1, "Dec", None)], SegStyle::Chip);
            ui.horizontal(|ui| {
                for kind in [
                    ButtonKind::Normal,
                    ButtonKind::Primary,
                    ButtonKind::Pause,
                    ButtonKind::SuccessPrimary,
                    ButtonKind::DangerPrimary,
                ] {
                    WbButton::new("Run ▸").key("F5").kind(kind).show(ui);
                }
                for kind in [
                    ButtonKind::Accent,
                    ButtonKind::Secondary,
                    ButtonKind::Emphasis,
                    ButtonKind::DangerOutline,
                    ButtonKind::Link,
                ] {
                    WbButton::new("Save").kind(kind).size(super::button::ButtonSize::Footer).show(ui);
                }
                WbButton::new("?").kind(ButtonKind::IconOnly).show(ui);
                small_button(ui, "Copy", false);
                key_chip(ui, "Ctrl+S");
                link(ui, "Save output…");
            });
            ui.horizontal(|ui| {
                checkbox16(ui, &mut checked, "Branch delay slots");
                radio14(ui, true, "Light");
                for kind in [
                    ChipKind::Neutral,
                    ChipKind::Ok,
                    ChipKind::Bad,
                    ChipKind::Warn,
                    ChipKind::Selected,
                    ChipKind::Link,
                    ChipKind::Off,
                    ChipKind::Alert,
                    ChipKind::Outline,
                ] {
                    chip(ui, "chip", kind);
                }
                toggle_chip(ui, &mut on, "IE");
                dropdown_chip(ui, "fmt", "Hex", |ui| menu::item(ui, MenuItem::new("Decimal")));
            });
            for role in [Role::Info, Role::Hi, Role::Warn, Role::Error, Role::Ok, Role::Neutral] {
                banner(
                    ui,
                    role,
                    "Exception handler",
                    "your .ktext code is handling an overflow from line 18",
                    &["Show line 18"],
                );
            }
            notice(ui, Role::Error, Some("From the failed attempt —"), "addresses are provisional.");
            notice_strip(
                ui,
                Role::Info,
                Some(Icon::Info),
                "The program is running, so the source is read-only.",
                &["Pause"],
            );
            notice_tail(ui, Role::Warn, "Pause the program to edit", "F6 pauses");
            for state in
                [FieldState::Normal, FieldState::Error, FieldState::Warn, FieldState::Waiting, FieldState::Disabled]
            {
                text_field(
                    ui,
                    Field {
                        text: &mut text,
                        id_salt: egui::Id::new(("f", state as u8)),
                        width: Some(150.0),
                        hint: "address",
                        state,
                        role: super::TypeRole::Mono,
                    },
                );
            }
            let row = ui.allocate_exact_size(vec2(400.0, 24.0), egui::Sense::hover()).0;
            for state in [RowState::Hot, RowState::Current, RowState::Running, RowState::Warning, RowState::Error] {
                table::row_bg(ui.painter(), row, state, &p);
            }
            table::header_cell(ui, "address");
            ui.set_width(400.0);
            menu::title(ui, "0x00400050  beq $t0, $zero, recurse");
            menu::group_title(ui, "file");
            menu::item(ui, MenuItem::new("Open Recent").submenu(true).rule_above(true));
            menu::item(ui, MenuItem::new("Console").check(true).key("Ctrl+1"));
            menu::rule(ui);
            let f =
                |bits, name, value, width_bits, tone| FieldBox { bits, name, value, width_bits, tone, tooltip: None };
            bit_fields(
                ui,
                &[f("100011", "op", "lw", 6, FieldTone::Op), f("1", "x", "", 26, FieldTone::Bad)],
                BitFieldsStyle { show_bits: true, show_ranges: true, compact: false },
            );
            super::text::label_with_glyphs(ui, super::TypeRole::Body, "Run ▸ (F5) · ✔ program finished", p.ink);
            icons::icon_label(ui, Icon::Warn, "was -6, not -8", super::TypeRole::CodeHint, p.warn);
        });
        assert!(out.shapes.len() > 100, "{theme:?}: {} shapes", out.shapes.len());
    }
}

/// The rect of every visible area other than the background layer.
fn popup_rects(ctx: &Context) -> Vec<Rect> {
    ctx.memory(|m| {
        m.areas()
            .visible_layer_ids()
            .into_iter()
            .filter(|l| l.order != egui::Order::Background)
            .filter_map(|l| m.area_rect(l.id))
            .collect()
    })
}

/// WN §3: a context menu is as wide as its widest row, never less than its
/// minimum width, and never as wide as the room egui offers while measuring
/// a popup on its first frame (its sizing pass).
#[test]
fn context_menus_fit_their_widest_row() {
    use super::menu::{self, MenuItem};
    let ctx = themed(ThemeChoice::Light);
    let frame = |events: Vec<Event>, long: bool| {
        let mut target = Rect::NOTHING;
        let mut rows = Vec::new();
        let _ = run(&ctx, with_events(events), |ui| {
            let response = ui.add(egui::Label::new("row").sense(egui::Sense::click()));
            target = response.rect;
            menu::context_menu(&response, 260.0, |ui| {
                menu::title(ui, "0x00400050  beq $t0, $zero, recurse, and a title much longer than any row");
                rows.push(menu::item(ui, MenuItem::new("Inspect this instruction")).rect);
                rows.push(menu::item(ui, MenuItem::new("Set breakpoint").key("F9")).rect);
                menu::rule(ui);
                let label = if long { "Copy basic instruction and its source line, all of it" } else { "Copy address" };
                rows.push(menu::item(ui, MenuItem::new(label)).rect);
            });
        });
        (target, rows)
    };
    let at = frame(vec![], false).0.center();
    let press = |pressed| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    frame(vec![Event::PointerMoved(at)], false);
    frame(vec![press(true)], false);
    frame(vec![press(false)], false);
    let mut rows = Vec::new();
    for _ in 0..3 {
        rows = frame(vec![], false).1;
    }
    let menus = popup_rects(&ctx);
    assert_eq!(menus.len(), 1, "the context menu is open: {menus:?}");
    let width = menus[0].width();
    assert!((260.0..300.0).contains(&width), "the minimum width, not the sizing room: {width}");
    assert!(rows.iter().all(|r| (r.width() - rows[0].width()).abs() < 0.5), "rows fill the menu: {rows:?}");

    // A wider row widens the menu (closed and opened again, so it is measured again).
    let close =
        Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    frame(vec![close], true);
    frame(vec![], true);
    frame(vec![press(true)], true);
    frame(vec![press(false)], true);
    for _ in 0..3 {
        rows = frame(vec![], true).1;
    }
    let menus = popup_rects(&ctx);
    assert_eq!(menus.len(), 1, "{menus:?}");
    let widest = rows[2].width();
    assert!(menus[0].width() > 300.0 && menus[0].width() < 600.0, "{menus:?}");
    assert!((menus[0].width() - widest).abs() < 12.0, "the widest row sets the width: {menus:?} {rows:?}");
}

/// R49: a tool window carries the boards' hard 8/8 px shadow in ink at 22 %
/// in Light; Dark and Phosphor keep their soft shadow.
#[test]
fn tool_windows_cast_the_boards_hard_shadow() {
    use crate::theme::{DARK, LIGHT, PHOSPHOR};
    let light = window::tool_shadow(&LIGHT);
    assert_eq!((light.offset, light.blur, light.spread), ([8, 8], 0, 0));
    assert_eq!(light.color, LIGHT.ink.gamma_multiply(0.22));
    assert_eq!(window::tool_shadow(&DARK), DARK.shadow);
    assert_eq!(window::tool_shadow(&PHOSPHOR), PHOSPHOR.shadow);
}

/// R73: a tool window that resizes downwards only keeps its width.
#[test]
fn a_tool_window_can_resize_in_one_direction_only() {
    let ctx = themed(ThemeChoice::Light);
    let spec = ToolSpec {
        id: egui::Id::new("wb-test-tall-tool"),
        title: "Breakpoints · 2",
        subtitle: None,
        width: 520.0,
        anchor: ToolAnchor::At(pos2(100.0, 100.0)),
        resizable: true,
        title_h: 0.0,
    };
    let mut open = true;
    let mut width = 0.0;
    for _ in 0..3 {
        let _ = run(&ctx, screen(1280.0, 800.0), |ui| {
            window::tool_window_resizing(
                ui.ctx(),
                &mut open,
                spec,
                egui::Vec2b::new(false, true),
                |_| {},
                |ui| {
                    width = ui.available_width();
                    ui.label("No breakpoints yet.");
                },
            );
        });
    }
    let frame_w = palette_ctx(&ctx).frame.width;
    assert!((width - (520.0 - 2.0 * frame_w)).abs() < 1.0, "the spec's width, not egui's: {width}");
}
