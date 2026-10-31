//! Readability audit of the wb kit (POLISH-KIT, SYSTEM-20): every widget in
//! every state — normal, hovered, keyboard-focused, disabled, selected — in
//! Light, Dark and Phosphor, with the real visuals and fonts, through
//! `panels::testing::audit`. No exceptions are tolerated.

use crate::appearance::{self, StyleKey};
use crate::panels::testing::audit::{self as readability, AuditOptions};
use crate::settings::ThemeChoice;
use crate::theme::palette;
use crate::wb::banner::{banner, notice, notice_strip, notice_tail};
use crate::wb::bitfields::{BitFieldsStyle, FieldBox, FieldTone, bit_fields};
use crate::wb::button::{ButtonKind, ButtonSize, WbButton, checkbox16, key_chip, link, radio14, small_button};
use crate::wb::chip::{ChipKind, chip_with, toggle_chip};
use crate::wb::input::{DIALOG_FIELD_H, Field, FieldState, text_field, text_field_h};
use crate::wb::menu::{self, MenuItem};
use crate::wb::table::{self, RowState};
use crate::wb::tabs::{SegStyle, segmented, stage_tabs};
use crate::wb::window::{self, ModalSpec, Scrim, ToolAnchor, ToolSpec};
use crate::wb::{self, Icon, Role, Tone, TypeRole, focus, icons, tooltip};
use crate::workbench::Stage;
use eframe::egui::{self, Context, Event, Key, Modifiers, Pos2, RawInput, Rect, Sense, Ui, pos2, vec2};

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];
const SCREEN: egui::Vec2 = vec2(1400.0, 1000.0);

/// One kit widget in one of its states, drawn at the cursor.
type Widget = (&'static str, Box<dyn Fn(&mut Ui)>);

fn w(name: &'static str, draw: impl Fn(&mut Ui) + 'static) -> Widget {
    (name, Box::new(draw))
}

/// Every kit widget, each enabled and disabled where it can be.
fn widgets() -> Vec<Widget> {
    let mut list: Vec<Widget> = Vec::new();
    for kind in [
        ButtonKind::Normal,
        ButtonKind::Primary,
        ButtonKind::Pause,
        ButtonKind::SuccessPrimary,
        ButtonKind::DangerPrimary,
        ButtonKind::Accent,
        ButtonKind::Secondary,
        ButtonKind::Emphasis,
        ButtonKind::DangerOutline,
        ButtonKind::Link,
    ] {
        for size in [ButtonSize::Header, ButtonSize::Footer, ButtonSize::Small, ButtonSize::Mini] {
            for enabled in [true, false] {
                list.push(w("button", move |ui| {
                    WbButton::new("Run ▸").key("F5").kind(kind).size(size).enabled(enabled).show(ui);
                }));
            }
        }
        list.push(w("button with icon", move |ui| {
            WbButton::new("Back").icon(Icon::Back).key("F8").kind(kind).show(ui);
        }));
    }
    for enabled in [true, false] {
        list.push(w("icon button", move |ui| {
            WbButton::new("Settings").icon(Icon::Gear).kind(ButtonKind::IconOnly).enabled(enabled).show(ui);
        }));
        list.push(w("small button", move |ui| {
            small_button(ui, "Copy", enabled);
        }));
        list.push(w("checkbox", move |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                let mut on = true;
                checkbox16(ui, &mut on, "Branch delay slots");
                let mut off = false;
                checkbox16(ui, &mut off, "Pseudo-instructions");
            });
        }));
        list.push(w("radio", move |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                radio14(ui, true, "Light");
                radio14(ui, false, "Dark");
            });
        }));
        list.push(w("link", move |ui| {
            ui.add_enabled_ui(enabled, |ui| link(ui, "Save output…"));
        }));
        for kind in [
            ChipKind::Neutral,
            ChipKind::Ok,
            ChipKind::Bad,
            ChipKind::Warn,
            ChipKind::Selected,
            ChipKind::Dropdown,
            ChipKind::Link,
            ChipKind::On,
            ChipKind::Off,
            ChipKind::Alert,
            ChipKind::Outline,
        ] {
            list.push(w("chip", move |ui| {
                chip_with(ui, "RX overrun · 3 keys lost", kind, enabled);
            }));
        }
        list.push(w("toggle chip", move |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                let mut on = enabled;
                toggle_chip(ui, &mut on, "IE");
            });
        }));
        list.push(w("segmented", move |ui| {
            ui.add_enabled_ui(enabled, |ui| {
                for style in [SegStyle::Ink, SegStyle::Primary, SegStyle::Chip] {
                    let mut v = 1;
                    segmented(ui, &mut v, &[(0, "Hex", None), (1, "Dec", None), (2, "Bin", Some("Not here."))], style);
                }
            });
        }));
    }
    list.push(w("key chip", |ui| {
        key_chip(ui, "Ctrl+S");
    }));
    list.push(w("stage tabs", |ui| {
        stage_tabs(ui, Stage::Assemble, [false, false, true], ["Write", "Assemble", "Run"]);
    }));
    list.push(w("section and eyebrow", |ui| {
        wb::section(ui, "code · history");
        for tone in
            [Tone::Normal, Tone::Muted, Tone::Faint, Tone::Accent, Tone::Label, Tone::Ok, Tone::Warn, Tone::Error]
        {
            wb::eyebrow(ui, "recent files", tone);
        }
    }));
    list.push(w("card", |ui| {
        let accent = palette(ui).accent;
        wb::card(ui, Some(accent), |ui| ui.label("A card with an accent bar"));
        wb::card(ui, None, |ui| ui.label("A plain card"));
    }));
    for role in [Role::Info, Role::Hi, Role::Warn, Role::Error, Role::Ok, Role::Neutral] {
        list.push(w("banner", move |ui| {
            ui.set_width(700.0);
            banner(ui, role, "Exception handler", "your .ktext code is handling an overflow", &["Show line 18"]);
        }));
        list.push(w("notice", move |ui| {
            ui.set_width(500.0);
            notice(ui, role, Some("Delay slots turned on."), "The program was re-assembled and reset.");
            notice_strip(ui, role, Some(Icon::Warn), "Source changed since last assemble.", &["Assemble (F3)"]);
            notice_tail(ui, role, "Pause the program to edit", "F6 pauses");
        }));
    }
    for state in [
        FieldState::Normal,
        FieldState::Focus,
        FieldState::Error,
        FieldState::Warn,
        FieldState::Waiting,
        FieldState::Disabled,
    ] {
        list.push(w("field", move |ui| {
            let mut text = String::from("0x10010000");
            let mut empty = String::new();
            let id = egui::Id::new(("audit-field", state as u8));
            let field = |text, salt: u8| Field {
                text,
                id_salt: id.with(salt),
                width: Some(180.0),
                hint: "address, label or $register",
                state,
                role: TypeRole::Mono,
            };
            text_field(ui, field(&mut text, 0));
            text_field_h(ui, field(&mut empty, 1), DIALOG_FIELD_H);
        }));
    }
    list.push(w("menu", |ui| {
        let p = palette(ui);
        menu::menu_frame(&p).show(ui, |ui| {
            ui.set_width(320.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            menu::title(ui, "0x00400050  beq $t0, $zero, recurse");
            menu::group_title(ui, "file");
            menu::item(ui, MenuItem::new("Open Recent").submenu(true));
            menu::item(ui, MenuItem::new("Console").check(true).key("Ctrl+1"));
            menu::item(ui, MenuItem::new("Machine dock").check(false).key("Ctrl+2").rule_above(true));
            menu::item(ui, MenuItem::new("Paste").key("Ctrl+V").hot(true));
            menu::item(ui, MenuItem::new("fact.asm").sub(true));
            menu::item(ui, MenuItem::new("Redo").key("Ctrl+Y").enabled(false).disabled_tooltip("Nothing to redo."));
            menu::rule(ui);
            menu::item(ui, MenuItem::new("Pause").key("F6").enabled(false).check(true));
        });
    }));
    list.push(w("table", |ui| {
        let p = palette(ui);
        table::header_cell(ui, "address");
        for state in [
            RowState::Normal,
            RowState::Hot,
            RowState::Selected,
            RowState::Current,
            RowState::Running,
            RowState::Warning,
            RowState::Error,
            RowState::Expansion,
        ] {
            let (rect, _) = ui.allocate_exact_size(vec2(400.0, 24.0), Sense::hover());
            table::row_bg(ui.painter(), rect, state, &p);
            let ink = table::row_ink(state, &p).unwrap_or(p.ink);
            let note =
                if table::row_allows_faint(state) { p.faint } else { table::row_ink(state, &p).unwrap_or(p.muted) };
            let font = wb::text::font(ui, TypeRole::Code);
            ui.painter().text(
                rect.left_center() + vec2(12.0, 0.0),
                egui::Align2::LEFT_CENTER,
                "lw $a0, 0($sp)",
                font.clone(),
                ink,
            );
            ui.painter().text(rect.right_center() - vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, "# n", font, note);
            table::dashed_rule(ui.painter(), rect.bottom(), rect.x_range(), p.dashed);
        }
    }));
    list.push(w("bit fields", |ui| {
        let f = |bits, name, value, width_bits, tone| FieldBox { bits, name, value, width_bits, tone, tooltip: None };
        for compact in [false, true] {
            bit_fields(
                ui,
                &[
                    f("100011", "op", "lw", 6, FieldTone::Op),
                    f("11101", "rs", "$sp", 5, FieldTone::Plain),
                    f("00100", "rt", "$a0", 5, FieldTone::Dest),
                    f("0000000000000000", "imm", "0", 16, FieldTone::Hot),
                ],
                BitFieldsStyle { show_bits: true, show_ranges: true, compact },
            );
            bit_fields(
                ui,
                &[f("000000", "op", "?", 6, FieldTone::Bad), f("1", "x", "", 26, FieldTone::Plain)],
                BitFieldsStyle { show_bits: true, show_ranges: false, compact },
            );
        }
    }));
    list.push(w("glyph labels", |ui| {
        let p = palette(ui);
        for color in [p.ink, p.body, p.muted, p.faint, p.accent, p.label, p.ok, p.warn, p.error] {
            wb::text::label_with_glyphs(ui, TypeRole::Body, "Run ▸ (F5) · ✔ program finished · ⚠ was −6", color);
        }
        icons::icon_label(ui, Icon::Warn, "was -6, not -8", TypeRole::CodeHint, p.warn);
    }));
    list
}

/// A context with the app's fonts and appearance in `theme`, no animation and
/// instant tooltips, after one pass.
fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    crate::fonts::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    ctx.all_styles_mut(|s| {
        s.animation_time = 0.0;
        s.interaction.tooltip_delay = 0.0;
        s.interaction.show_tooltips_only_when_still = false;
    });
    let _ = run(&ctx, Vec::new(), |_| {});
    ctx
}

fn run(ctx: &Context, events: Vec<Event>, mut f: impl FnMut(&mut Ui)) -> egui::FullOutput {
    let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| {
        focus::track(ui.ctx());
        egui::CentralPanel::default().show(ui, |ui| f(ui));
    });
    out.textures_delta.clear();
    out
}

fn problems(ctx: &Context, out: &egui::FullOutput, what: &str) -> Vec<String> {
    readability::audit(ctx, out, &AuditOptions::default())
        .iter()
        .map(|p| format!("{what}: {}", readability::describe(p)))
        .collect()
}

/// Draw `widget` alone at the top left; returns its rect.
fn draw_one(ui: &mut Ui, widget: &Widget) -> Rect {
    ui.add_space(20.0);
    ui.horizontal_top(|ui| {
        ui.add_space(20.0);
        ui.vertical(|ui| (widget.1)(ui)).response.rect
    })
    .inner
}

fn key(k: Key) -> Event {
    Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
}

/// Every problem of every widget in `theme`: drawn plain, under the pointer
/// (with its tooltip), and with each of its parts focused by Tab.
fn audit_kit(theme: ThemeChoice) -> Vec<String> {
    let mut found = Vec::new();
    for widget in widgets() {
        // A fresh context per widget, so focus and hover start clean.
        let ctx = themed(theme);
        let mut rect = Rect::NOTHING;
        let out = run(&ctx, Vec::new(), |ui| rect = draw_one(ui, &widget));
        found.extend(problems(&ctx, &out, widget.0));
        // Hover a few points of it (every segment, row and action is under one of them).
        let points: Vec<Pos2> = (0..5)
            .flat_map(|i| {
                let x = rect.left() + rect.width() * (0.1 + 0.2 * i as f32);
                [0.2, 0.5, 0.8].map(|k| pos2(x, rect.top() + rect.height() * k))
            })
            .collect();
        for at in points {
            run(&ctx, vec![Event::PointerMoved(at)], |ui| {
                draw_one(ui, &widget);
            });
            let out = run(&ctx, Vec::new(), |ui| {
                draw_one(ui, &widget);
            });
            found.extend(problems(&ctx, &out, &format!("{} (hovered at {at:?})", widget.0)));
        }
        run(&ctx, vec![Event::PointerGone], |ui| {
            draw_one(ui, &widget);
        });
        // Keyboard focus on each focusable part in turn.
        for i in 0..6 {
            run(&ctx, vec![key(Key::Tab)], |ui| {
                draw_one(ui, &widget);
            });
            let out = run(&ctx, Vec::new(), |ui| {
                draw_one(ui, &widget);
            });
            found.extend(problems(&ctx, &out, &format!("{} (Tab {i})", widget.0)));
        }
    }
    found.extend(audit_windows(theme));
    found.dedup();
    found
}

/// The window chrome (a modal on its scrim, a tool window), the dark tip and
/// a context menu, each with its parts hovered.
fn audit_windows(theme: ThemeChoice) -> Vec<String> {
    let mut found = Vec::new();
    let ctx = themed(theme);
    let modal = ModalSpec {
        id: egui::Id::new("audit-modal"),
        title: "Settings",
        subtitle: Some("changes apply immediately and are remembered"),
        size: vec2(600.0, 360.0),
        // The caption goes with the strong scrim, as on the syscall dialogs.
        scrim: Scrim::Strong,
        caption_above: Some("Press Esc to close"),
        close_on_backdrop: true,
        title_h: 0.0,
        order: window::MODAL_ORDER,
        close_button: true,
        auto_height: false,
    };
    let draw_modal = |ui: &mut Ui| {
        ui.label("Behind the modal");
        let (_, _) = window::modal(
            ui.ctx(),
            modal,
            |ui| {
                small_button(ui, "Restore defaults", true);
            },
            |ui| {
                window::section_title(ui, "History", Tone::Muted);
                window::section_title(ui, "Shortcuts", Tone::Label);
                ui.label("0 turns Back off. About 0.75 KB per step.");
                window::footer(ui, |ui| {
                    WbButton::new("Done").kind(ButtonKind::Accent).size(ButtonSize::Footer).show(ui);
                    WbButton::new("Cancel").kind(ButtonKind::Secondary).size(ButtonSize::Footer).show(ui);
                    WbButton::new("Don’t save").kind(ButtonKind::Emphasis).size(ButtonSize::Footer).show(ui);
                    WbButton::new("Apply").kind(ButtonKind::Secondary).size(ButtonSize::Footer).enabled(false).show(ui);
                });
            },
        );
    };
    for at in [None, Some(pos2(700.0, 350.0)), Some(pos2(980.0, 315.0)), Some(pos2(960.0, 640.0))] {
        let events = at.map(|p| vec![Event::PointerMoved(p)]).unwrap_or_default();
        run(&ctx, events, draw_modal);
        let out = run(&ctx, Vec::new(), draw_modal);
        found.extend(problems(&ctx, &out, &format!("modal (pointer {at:?})")));
    }
    let ctx = themed(theme);
    let mut open = true;
    let spec = ToolSpec {
        id: egui::Id::new("audit-tool"),
        title: "Breakpoints · 2",
        subtitle: Some("hits since the last reset"),
        width: 520.0,
        anchor: ToolAnchor::At(pos2(300.0, 100.0)),
        resizable: false,
        title_h: 0.0,
    };
    let mut draw_tool = |ui: &mut Ui| {
        window::tool_window(
            ui.ctx(),
            &mut open,
            spec,
            |ui| {
                small_button(ui, "Disable all", true);
            },
            |ui| {
                notice(ui, Role::Info, None, "No breakpoints yet.");
                WbButton::new("Clear all").kind(ButtonKind::DangerOutline).size(ButtonSize::Small).show(ui);
            },
        );
        tooltip::show_dark(
            ui.ctx(),
            egui::Id::new("audit-tip"),
            Rect::from_min_size(pos2(60.0, 600.0), vec2(80.0, 36.0)),
            "Nothing to undo yet: no instruction has been executed.",
            "Back is disabled until something has run.",
        );
    };
    run(&ctx, Vec::new(), &mut draw_tool);
    let out = run(&ctx, Vec::new(), &mut draw_tool);
    found.extend(problems(&ctx, &out, "tool window and dark tip"));
    found
}

fn assert_kit_readable(theme: ThemeChoice) {
    let found = audit_kit(theme);
    assert!(found.is_empty(), "hard-to-read kit text in {theme:?}:\n{}", found.join("\n"));
}

#[test]
fn the_kit_is_readable_in_the_light_theme() {
    assert_kit_readable(THEMES[0]);
}

#[test]
fn the_kit_is_readable_in_the_dark_theme() {
    assert_kit_readable(THEMES[1]);
}

#[test]
fn the_kit_is_readable_in_the_phosphor_theme() {
    assert_kit_readable(THEMES[2]);
}

/// The kit audit sees the states it claims to: a hovered menu row is on the
/// hot fill, and a greyed row under the pointer is too (R60).
#[test]
fn hovered_menu_rows_take_the_hot_fill_greyed_or_not() {
    for theme in THEMES {
        let ctx = themed(theme);
        let p = crate::theme::palette_ctx(&ctx);
        let rows = |ui: &mut Ui| {
            ui.set_width(300.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let on = menu::item(ui, MenuItem::new("Paste").key("Ctrl+V")).rect;
            let off = menu::item(ui, MenuItem::new("Redo").key("Ctrl+Y").enabled(false)).rect;
            (on, off)
        };
        let mut rects = (Rect::NOTHING, Rect::NOTHING);
        run(&ctx, Vec::new(), |ui| rects = rows(ui));
        for target in [rects.0, rects.1] {
            run(&ctx, vec![Event::PointerMoved(target.center())], |ui| {
                rows(ui);
            });
            let out = run(&ctx, Vec::new(), |ui| {
                rows(ui);
            });
            let hot = out.shapes.iter().any(|c| match &c.shape {
                egui::Shape::Rect(r) => r.fill == p.field && r.rect == target,
                _ => false,
            });
            assert!(hot, "{theme:?}: the row at {target:?} takes the field fill under the pointer");
        }
    }
}

/// A banner cut with "…" shows its whole text as a tooltip (R49).
#[test]
fn a_cut_banner_shows_its_whole_text_on_hover() {
    let ctx = themed(ThemeChoice::Light);
    let long = "your .ktext code is handling an overflow from line 18 of fact.asm, and it keeps going";
    let draw = |ui: &mut Ui| {
        ui.set_width(360.0);
        banner(ui, Role::Info, "Exception handler", long, &["Show line 18"]);
    };
    let mut rect = Rect::NOTHING;
    run(&ctx, Vec::new(), |ui| {
        draw(ui);
        rect = ui.min_rect();
    });
    let at = pos2(rect.left() + 60.0, rect.center().y);
    run(&ctx, vec![Event::PointerMoved(at)], draw);
    let mut seen = false;
    for _ in 0..4 {
        let out = run(&ctx, Vec::new(), draw);
        seen |= texts(&out).iter().any(|t| t.contains("and it keeps going"));
    }
    assert!(seen, "the full text appears in a tooltip");
    // A banner that fits has no tooltip.
    let short = |ui: &mut Ui| {
        ui.set_width(900.0);
        banner(ui, Role::Info, "Paused", "at line 12", &[]);
    };
    let ctx = themed(ThemeChoice::Light);
    run(&ctx, Vec::new(), short);
    run(&ctx, vec![Event::PointerMoved(pos2(80.0, 30.0))], short);
    let out = run(&ctx, Vec::new(), short);
    assert_eq!(texts(&out).iter().filter(|t| t.contains("at line 12")).count(), 1);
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

/// R32: a disabled filled header button is a raised box with the disabled
/// border, never its strong fill.
#[test]
fn disabled_filled_buttons_lose_their_fill() {
    for p in [crate::theme::LIGHT, crate::theme::DARK, crate::theme::PHOSPHOR] {
        for kind in [ButtonKind::Primary, ButtonKind::Pause, ButtonKind::SuccessPrimary, ButtonKind::DangerPrimary] {
            let look = kind.look(&p, false, false);
            assert_eq!(
                (look.bg, look.fg, look.border),
                (p.raised, p.disabled, egui::Stroke::new(p.btn_border_w, p.disabled_border)),
                "{:?} {kind:?}",
                p.id
            );
        }
    }
}

/// The audit's widget list covers every kit family.
#[test]
fn the_kit_audit_covers_every_chip_and_button_kind() {
    let names: Vec<&str> = widgets().iter().map(|(n, _)| *n).collect();
    for name in ["button", "chip", "banner", "notice", "field", "menu", "table", "bit fields", "stage tabs"] {
        assert!(names.contains(&name), "{name}");
    }
    assert_eq!(names.iter().filter(|n| **n == "chip").count(), 22, "11 chip kinds, enabled and disabled");
}

/// No hard-coded colour in the shared layers outside `theme.rs` (PLAN §0
/// rule 5): the kit, the workbench, the appearance and the panel registry
/// take every colour from the tokens. Test modules may use literal colours.
#[test]
fn the_shared_layers_take_every_colour_from_the_tokens() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = vec![root.join("appearance.rs"), root.join("docking.rs"), root.join("panels/mod.rs")];
    files.push(root.join("panels/live.rs"));
    for dir in ["wb", "workbench"] {
        for entry in std::fs::read_dir(root.join(dir)).expect("source folder") {
            let path = entry.expect("dir entry").path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            // Test-only files (`#[cfg(test)] mod …` in their parent).
            if !["gallery.rs", "tests.rs", "shots.rs", "polish_shots.rs", "narrow_tests.rs"].contains(&name) {
                files.push(path);
            }
        }
    }
    let literal = ["Color32::from_", "Color32::WHITE", "Color32::BLACK", "Color32::GRAY", "Color32::RED"];
    let mut found = Vec::new();
    for file in &files {
        let src = std::fs::read_to_string(file).expect("source");
        // Code before the file's test module.
        let code = src.split("#[cfg(test)]\nmod tests").next().unwrap_or_default();
        for (n, line) in code.lines().enumerate() {
            if literal.iter().any(|l| line.contains(l)) && !line.trim_start().starts_with("//") {
                found.push(format!("{}:{}: {}", file.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(files.len() > 20, "{} files", files.len());
    assert!(found.is_empty(), "colour literals outside theme.rs:\n{}", found.join("\n"));
}

/// Shapes stroked in the focus ring's colour and width (solid rects, or the
/// dashes of Phosphor's ring).
fn ring_shapes(out: &egui::FullOutput, focus: egui::Color32) -> usize {
    fn visit(shape: &egui::Shape, focus: egui::Color32, n: &mut usize) {
        match shape {
            egui::Shape::Rect(r) if r.stroke.color == focus && r.stroke.width == focus::RING_W => *n += 1,
            egui::Shape::LineSegment { stroke, .. } if stroke.color == focus && stroke.width == focus::RING_W => {
                *n += 1
            }
            egui::Shape::Vec(v) => v.iter().for_each(|s| visit(s, focus, n)),
            _ => {}
        }
    }
    let mut n = 0;
    out.shapes.iter().for_each(|c| visit(&c.shape, focus, &mut n));
    n
}

/// Consistency (POLISH-KIT brief): every kit control that takes Tab focus
/// shows the keyboard focus ring, in every theme, except menu rows, which
/// show keyboard focus with the hot fill.
#[test]
fn every_focusable_kit_control_shows_the_focus_ring() {
    for theme in THEMES {
        let mut focusable = 0;
        let mut missing = Vec::new();
        for widget in widgets().iter().filter(|(name, _)| *name != "menu") {
            let ctx = themed(theme);
            let p = crate::theme::palette_ctx(&ctx);
            for i in 0..4 {
                run(&ctx, vec![key(Key::Tab)], |ui| {
                    draw_one(ui, widget);
                });
                let out = run(&ctx, Vec::new(), |ui| {
                    draw_one(ui, widget);
                });
                if ctx.memory(|m| m.focused()).is_none() {
                    continue;
                }
                focusable += 1;
                if ring_shapes(&out, p.focus) == 0 {
                    missing.push(format!("{} (Tab {i})", widget.0));
                }
            }
        }
        assert!(focusable > 100, "{theme:?}: the Tab key reached the kit's controls ({focusable} times)");
        missing.dedup();
        assert!(missing.is_empty(), "{theme:?}: focused without a ring:\n{}", missing.join("\n"));
    }
}
