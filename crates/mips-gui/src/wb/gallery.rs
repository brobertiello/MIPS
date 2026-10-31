//! Shots of the kit (PLAN §0 rule 14).
//!
//! The kit has no screen of its own in the app yet (the shell adopts it in
//! wave 3), so these `#[ignore]` tests rebuild the kit parts of its boards
//! with the real widgets and render them with wgpu to `target/shots/kit/`:
//!
//! * `components_{light,dark,phosphor}.png`: the COMPONENTS block of
//!   `2-system/SysDesign{Light,Dark,Phosphor}.png`.
//! * `modal_settings_{theme}.png`: the modal chrome of `5-windows/WinSettings.png`.
//! * `menu_panel_{theme}.png`: the menu rows and frame of `5-windows/WbWindow.png`.
//! * `tool_window_tip_{theme}.png`: a tool window, cards with icon discs (as the
//!   toasts of `5-windows/WinToasts.png`) and the dark disabled-button tip.
//!
//! The window galleries render in Light, Dark and Phosphor (the boards are Light).

use super::banner::{banner, notice};
use super::bitfields::{BitFieldsStyle, FieldBox, FieldTone, bit_fields};
use super::button::{ButtonKind, ButtonSize, DisabledTip, WbButton, checkbox16, key_chip, link, small_button};
use super::chip::{ChipKind, chip, chip_row};
use super::input::{Field, FieldState, text_field};
use super::menu::{self, MenuItem};
use super::table::{self, RowState};
use super::text::{self, Weight};
use super::window::{self, ModalSpec, Scrim, ToolAnchor, ToolSpec};
use super::{Icon, Role, Tone, TypeRole, canvas, focus, icons, metrics, tabs};
use crate::appearance::{self, StyleKey};
use crate::settings::ThemeChoice;
use crate::shots::out_dir;
use crate::theme::{ThemeId, palette};
use crate::workbench::Stage;
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, Layout, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};
use egui_kittest::Harness;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// Named rects a gallery records while drawing (to hover or focus them).
type Marks = Rc<RefCell<HashMap<&'static str, Rect>>>;

/// A kit gallery rendered by the real wgpu renderer.
struct Gallery {
    harness: Harness<'static>,
    marks: Marks,
}

impl Gallery {
    fn new(size: Vec2, theme: ThemeChoice, mut draw: impl FnMut(&mut Ui, &Marks) + 'static) -> Self {
        let marks: Marks = Rc::default();
        let recorded = marks.clone();
        let mut first = true;
        let harness = Harness::builder().with_size(size).with_pixels_per_point(1.0).with_max_steps(60).wgpu().build_ui(
            move |ui| {
                if first {
                    first = false;
                    crate::fonts::install(ui.ctx());
                    appearance::apply(ui.ctx(), StyleKey { theme, body: 14.0, mono: 14.0 });
                    ui.ctx().request_repaint();
                }
                focus::track(ui.ctx());
                draw(ui, &recorded);
                let screen = ui.ctx().content_rect();
                canvas::scanlines(ui.ctx(), screen);
            },
        );
        let mut gallery = Self { harness, marks };
        gallery.settle();
        gallery
    }

    fn settle(&mut self) {
        let _ = self.harness.try_run();
        self.harness.run_steps(2);
    }

    fn mark(&self, name: &str) -> Rect {
        *self.marks.borrow().get(name).unwrap_or_else(|| panic!("gallery: nothing marked {name}"))
    }

    fn hover(&mut self, name: &str) {
        let at = self.mark(name).center();
        self.harness.hover_at(at);
        self.settle();
        self.harness.run_steps(4);
    }

    fn key(&mut self, key: egui::Key) {
        self.harness.key_press(key);
        self.settle();
    }

    fn save(&mut self, name: &str) {
        self.save_to("kit", name);
    }

    /// Save to `target/shots/{package}/{name}`.
    fn save_to(&mut self, package: &str, name: &str) {
        let image = self.harness.render().unwrap_or_else(|e| panic!("gallery: rendering failed: {e}"));
        let path = out_dir(package).join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        image.save(&path).unwrap_or_else(|e| panic!("gallery: could not write {}: {e}", path.display()));
    }
}

fn mark(marks: &Marks, name: &'static str, rect: Rect) {
    marks.borrow_mut().insert(name, rect);
}

/// One line of text in a role (and optional weight) at the cursor.
fn line(ui: &mut Ui, role: TypeRole, weight: Option<Weight>, text: &str, color: Color32) -> Rect {
    let font = match weight {
        Some(w) => text::font_weighted(ui, role, w),
        None => text::font(ui, role),
    };
    let format = TextFormat { font_id: font, color, ..Default::default() };
    let laid = text::layout_glyphs(ui.ctx(), &[(text, format)], TextWrapping::wrap_at_width(ui.available_width()));
    let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    laid.paint(ui.painter(), rect.min, color);
    rect
}

/// The boards' small muted heading ("Header buttons": 11.5 px 700 muted).
fn heading(ui: &mut Ui, text: &str) {
    let muted = palette(ui).muted;
    line(ui, TypeRole::Caption, Some(Weight::Bold), text, muted);
}

/// The boards' 10.5 px muted caption under a sample.
fn caption(ui: &mut Ui, text: &str) {
    let muted = palette(ui).muted;
    line(ui, TypeRole::Micro, None, text, muted);
}

/// The canvas behind a gallery.
fn backdrop(ui: &mut Ui) {
    let p = palette(ui);
    canvas::grid(ui.painter(), ui.ctx().content_rect(), &p);
}

/// A board panel: `panel` fill and `frame` stroke over `rect`; returns a ui inside it.
fn board_panel(ui: &mut Ui, rect: Rect, pad: Vec2) -> Ui {
    let p = palette(ui);
    ui.painter().rect(rect, CornerRadius::same(p.radius), p.panel, p.frame, StrokeKind::Inside);
    ui.new_child(UiBuilder::new().max_rect(rect.shrink2(pad)).layout(Layout::top_down(Align::Min)))
}

// ---------------------------------------------------------------- components

fn header_buttons(ui: &mut Ui, marks: &Marks) {
    heading(ui, "Header buttons");
    ui.add_space(10.0);
    let cells: [(WbButton<'_>, &str, Option<&'static str>); 6] = [
        (WbButton::new("Step").key("F7"), "normal", None),
        (WbButton::new("Step").key("F7"), "hover", Some("hover")),
        (
            WbButton::new("Over").key("F10").enabled(false).disabled_tip(DisabledTip::Plain("Nothing to step over.")),
            "disabled",
            None,
        ),
        (WbButton::new("Continue").key("F5").kind(ButtonKind::Primary), "primary", None),
        (WbButton::new("Pause").icon(Icon::Pause).key("F6").kind(ButtonKind::Pause), "pause (while running)", None),
        (WbButton::new("Step").key("F7"), "keyboard focus", Some("focus")),
    ];
    let mut cells = cells.into_iter();
    for _ in 0..2 {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            for (button, label, name) in cells.by_ref().take(3) {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    let response = button.show(ui);
                    if let Some(name) = name {
                        mark(marks, name, response.rect);
                        if name == "focus" {
                            response.request_focus();
                        }
                    }
                    caption(ui, label);
                });
            }
        });
        ui.add_space(10.0);
    }
}

fn dock_tabs(ui: &mut Ui) {
    let p = palette(ui);
    let m = metrics(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), m.tab_bar_h), Sense::hover());
    ui.painter().rect(rect, CornerRadius::same(p.radius), p.panel, p.frame, StrokeKind::Inside);
    let mut x = rect.left() + 6.0;
    for (label, active, color) in [
        ("Registers", true, p.ink),
        ("FPU", false, p.muted),
        ("CP0 ●", false, p.error),
        ("Memory", false, p.muted),
        ("Stack ▲", false, p.label),
        ("Variables", false, p.muted),
    ] {
        let laid = text::glyph_text(ui, TypeRole::DockTab, label, color, TextWrapping::no_max_width());
        let w = laid.size().x + 16.0;
        laid.paint(ui.painter(), pos2(x + 8.0, rect.center().y - laid.size().y / 2.0), color);
        if active {
            let bar = Rect::from_min_max(
                pos2(x, rect.bottom() - super::metrics::TAB_BAR_W - p.frame.width),
                pos2(x + w, rect.bottom() - p.frame.width),
            );
            ui.painter().rect_filled(bar, 0.0, p.tab_bar);
        }
        x += w;
    }
}

fn left_column(ui: &mut Ui, marks: &Marks) {
    header_buttons(ui, marks);
    heading(ui, "Stage tabs");
    ui.add_space(8.0);
    tabs::stage_tabs(ui, Stage::Run, [false; 3], crate::header::STAGE_TIPS);
    ui.add_space(14.0);
    heading(ui, "Dock tabs");
    ui.add_space(8.0);
    dock_tabs(ui);
    ui.add_space(6.0);
    caption(ui, "active = ink + 3 px accent bar · ● error needs a look · ▲ warning");
    ui.add_space(14.0);
    heading(ui, "Chips");
    ui.add_space(8.0);
    chip_row(ui, |ui| {
        chip(ui, "TX ready", ChipKind::Neutral);
        chip(ui, "RX ready", ChipKind::Ok);
        chip(ui, "RX overrun · 3 keys lost", ChipKind::Bad);
        chip(ui, "Hex", ChipKind::Dropdown);
        chip(ui, "16 / 16 queued", ChipKind::Neutral);
        chip(ui, "Clear display", ChipKind::Link);
    });
}

fn middle_column(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 8.0;
    heading(ui, "Banners");
    banner(
        ui,
        Role::Info,
        "Exception handler",
        "your .ktext code is handling an overflow from line 18",
        &["Show line 18"],
    );
    banner(ui, Role::Hi, "Waiting for input", "type a whole number in the console and press Enter", &["Focus console"]);
    banner(
        ui,
        Role::Warn,
        "Exited with code 3",
        "syscall 17 (exit2) · a non-zero code usually means “something went wrong”",
        &["Back to review"],
    );
    banner(ui, Role::Error, "Address error (store)", "sw needs a multiple of 4 — $sp + 4 = 0x7fffeffa", &["Explain"]);
    banner(ui, Role::Ok, "Program exited", "exit code 0 · 1,204 steps · fact ran 78×", &["Statistics"]);
    caption(
        ui,
        "Code-panel strip: full width, 2 px bottom rule in the role colour · info · highlight · warn · error · ok · title bold, one line, ends in …, 1 – 3 actions",
    );
    ui.add_space(6.0);
    heading(ui, "Notice (inside docks and dialogs)");
    notice(
        ui,
        Role::Hi,
        Some("Delay slots turned on."),
        "The program was re-assembled and reset so it runs under the new rule.",
    );
    notice(
        ui,
        Role::Error,
        Some("From the failed attempt —"),
        "addresses are provisional and may change once it assembles.",
    );
    caption(ui, "4 px left bar, role tint, may wrap · Settings, CP0, Memory, Stack and Assemble notices");
}

fn table_sample(ui: &mut Ui) {
    let p = palette(ui);
    let w = ui.available_width();
    let tw = |px: f32| super::metrics::text_w(ui, px, true);
    let cols = [tw(74.0), tw(70.0), w - tw(74.0) - tw(70.0) - tw(70.0), tw(70.0)];
    let lefts: Vec<f32> = cols
        .iter()
        .scan(0.0, |x, c| {
            let left = *x;
            *x += c;
            Some(left)
        })
        .collect();
    let (head, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
    for (i, name) in ["name", "type", "value", "address"].into_iter().enumerate() {
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(pos2(head.left() + lefts[i], head.top() + 4.0), vec2(cols[i], 20.0))),
        );
        table::header_cell(&mut child, name);
    }
    let rows = [
        ("s_title", ".asciiz", "\"Recursive factorial\\n\"", "10010000", RowState::Normal),
        ("results", ".word ×13", "[1, 1, 0, 0, 0, …]", "10010058", RowState::Hot),
        ("pi", ".float", "3.1415927", "1001008c", RowState::Normal),
    ];
    for (name, ty, value, addr, state) in rows {
        let (row, _) = ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        table::row_bg(ui.painter(), row, state, &p);
        table::dashed_rule(ui.painter(), row.top(), row.x_range(), p.dashed);
        let ink = table::row_ink(state, &p);
        let cells = [
            (name, ink.unwrap_or(p.syn_label), Some(Weight::SemiBold), 0),
            (ty, ink.unwrap_or(p.ink), None, 1),
            (value, ink.unwrap_or(p.ink), None, 2),
            (addr, ink.unwrap_or(p.muted), None, 3),
        ];
        for (text_value, color, weight, i) in cells {
            let font = weight
                .map_or_else(|| text::font(ui, TypeRole::Values), |w| text::font_weighted(ui, TypeRole::Values, w));
            let format = TextFormat { font_id: font, color, ..Default::default() };
            let laid =
                text::layout_glyphs(ui.ctx(), &[(text_value, format)], TextWrapping::truncate_at_width(cols[i] - 6.0));
            laid.paint(ui.painter(), pos2(row.left() + lefts[i], row.center().y - laid.size().y / 2.0), color);
        }
    }
}

fn inputs_sample(ui: &mut Ui, marks: &Marks) {
    let p = palette(ui);
    let mut texts = ["$sp".to_owned(), "0x10010000".to_owned(), "0x1g".to_owned(), "Program finished".to_owned()];
    let rows = [
        ("normal", FieldState::Normal, "Memory ▸ Go to: an address, label or $register", p.muted),
        ("focus", FieldState::Focus, "2 px accent border plus the focus ring", p.muted),
        ("error", FieldState::Error, "\"0x1g\" is not a hexadecimal number. (Number converter)", p.error),
        ("disabled", FieldState::Disabled, "raised fill, no strong border, disabled text", p.muted),
    ];
    for ((label, state, note, note_color), text_value) in rows.into_iter().zip(texts.iter_mut()) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (r, _) = ui.allocate_exact_size(vec2(62.0, 26.0), Sense::hover());
            let laid = text::glyph_text(ui, TypeRole::Ui, label, p.muted, TextWrapping::no_max_width());
            laid.paint(ui.painter(), pos2(r.left(), r.center().y - laid.size().y / 2.0), p.muted);
            let id = egui::Id::new(("gallery-field", label));
            let response = text_field(
                ui,
                Field { text: text_value, id_salt: id, width: Some(150.0), hint: "", state, role: TypeRole::Mono },
            );
            if state == FieldState::Focus {
                // The board shows the ring as a keyboard user would see it.
                let field = response.rect.expand2(vec2(8.0, (26.0 - response.rect.height()) / 2.0));
                focus::ring_rect(ui.painter(), field, &p);
                mark(marks, "focused-field", field);
            }
            let laid = text::glyph_text(
                ui,
                TypeRole::Caption,
                note,
                note_color,
                TextWrapping::wrap_at_width(ui.available_width()),
            );
            let (r, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
            laid.paint(ui.painter(), r.min, note_color);
        });
    }
}

fn focus_sample(ui: &mut Ui) {
    let w = (ui.available_width() - 20.0) / 3.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        for id in [ThemeId::Light, ThemeId::Dark, ThemeId::Phosphor] {
            ui.scope(|ui| {
                // Only this scope: `ui.set_visuals` would change the context's style.
                *ui.visuals_mut() = appearance::visuals(id);
                let p = palette(ui);
                let (rect, _) = ui.allocate_exact_size(vec2(w, 84.0), Sense::hover());
                ui.painter().rect_filled(rect, CornerRadius::same(p.radius), p.panel);
                let mut inner = ui.new_child(
                    UiBuilder::new().max_rect(rect.shrink2(vec2(8.0, 12.0))).layout(Layout::top_down(Align::Center)),
                );
                inner.spacing_mut().item_spacing.y = 8.0;
                let button = WbButton::new("Step").key("F7").size(ButtonSize::Footer).show(&mut inner);
                focus::ring_rect(inner.painter(), button.rect, &p);
                let name = match p.id {
                    ThemeId::Light => "Light",
                    ThemeId::Dark => "Dark",
                    ThemeId::Phosphor => "Phosphor",
                };
                caption(&mut inner, &format!("{name} · focus"));
            });
        }
    });
}

fn right_column(ui: &mut Ui, marks: &Marks) {
    ui.spacing_mut().item_spacing.y = 8.0;
    heading(ui, "Table");
    table_sample(ui);
    caption(ui, "header muted 600 · dashed row rules · hot row = highlight · values never wrap");
    ui.add_space(6.0);
    heading(ui, "Inputs");
    inputs_sample(ui, marks);
    ui.add_space(6.0);
    heading(ui, "Focus ring");
    focus_sample(ui);
    let body = palette(ui).body;
    line(
        ui,
        TypeRole::Caption,
        None,
        "2 px outline, 2 px gap, focus colour (dashed in Phosphor). Every control that takes Tab focus shows it: buttons, stage and dock tabs, gutter, table rows, inputs. Inside a frame it insets 2 px so the edge never clips it.",
        body,
    );
}

/// One row of the code-line strip: state, line, label, mnemonic, operands,
/// comment, hint, row state and breakpoint dot (on / off).
type CodeRow<'a> = (&'a str, u32, &'a str, &'a str, &'a str, &'a str, &'a str, RowState, Option<bool>);

/// The code-line states strip: state fills, bars and syntax colours.
fn code_states(ui: &mut Ui) {
    let p = palette(ui);
    let w = ui.available_width();
    let rows: [CodeRow<'_>; 7] = [
        ("normal", 33, "", "slti", "$t0, $a0, 2", "# n < 2 ?", "$t0 = 0", RowState::Normal, None),
        ("breakpoint", 34, "", "beq", "$t0, $zero, recurse", "", "taken", RowState::Normal, Some(true)),
        ("breakpoint off", 42, "", "mul", "$v0, $a0, $v0", "", "disabled", RowState::Normal, Some(false)),
        ("current · next", 40, "", "lw", "$a0, 0($sp)", "# restore n", "next → $a0 = 2", RowState::Current, None),
        ("running", 33, "", "slti", "$t0, $a0, 2", "# n < 2 ?", "▶ running", RowState::Running, None),
        ("warning", 30, "fact:", "addi", "$sp, $sp, -6", "# push frame", "⚠ was -6, not -8", RowState::Warning, None),
        ("error", 31, "", "sw", "$ra, 4($sp)", "", "✕ 7fffeffa not a multiple of 4", RowState::Error, None),
    ];
    let row_h = text::row_height(ui, TypeRole::Code);
    let (frame, _) = ui.allocate_exact_size(vec2(w, row_h * 7.0 + 8.0 + 2.0 * p.frame.width), Sense::hover());
    ui.painter().rect(frame, CornerRadius::same(p.radius), p.panel, p.frame, StrokeKind::Inside);
    let inner = frame.shrink(p.frame.width);
    let painter = ui.painter().with_clip_rect(inner);
    for (i, (state, n, label, mn, ops, comment, hint, row_state, dot)) in rows.into_iter().enumerate() {
        let row =
            Rect::from_min_size(pos2(inner.left(), inner.top() + 4.0 + row_h * i as f32), vec2(inner.width(), row_h));
        table::row_bg(&painter, row, row_state, &p);
        let ink = table::row_ink(row_state, &p);
        let tinted = !table::row_allows_faint(row_state);
        let cy = row.center().y;
        let put = |x: f32, text_value: &str, role: TypeRole, weight: Option<Weight>, color: Color32| {
            if text_value.is_empty() {
                return;
            }
            let font = weight.map_or_else(|| text::font(ui, role), |w| text::font_weighted(ui, role, w));
            let format = TextFormat { font_id: font, color, ..Default::default() };
            let laid = text::layout_glyphs(ui.ctx(), &[(text_value, format)], TextWrapping::no_max_width());
            laid.paint(&painter, pos2(x, cy - laid.size().y / 2.0), color);
        };
        // The board's columns (132, 26, 32, 86, 54, 230 px), widened like text (§0 rule 7).
        let x0 = row.left();
        let col = |px: f32| x0 + super::metrics::text_w(ui, px, true);
        put(x0 + 14.0, state, TypeRole::Caption, Some(Weight::SemiBold), ink.unwrap_or(p.muted));
        if let Some(on) = dot {
            let color = if on { p.bp } else { p.bp_off };
            painter.circle_filled(pos2(col(132.0 + 13.0), cy), 5.0, color);
        }
        let num = format!("{n:>3}");
        put(col(158.0), &num, TypeRole::Code, None, ink.unwrap_or(if tinted { p.muted } else { p.faint }));
        put(col(190.0), label, TypeRole::Code, Some(Weight::SemiBold), ink.unwrap_or(p.syn_label));
        put(col(276.0), mn, TypeRole::Code, Some(Weight::SemiBold), ink.unwrap_or(p.syn_instruction));
        put(col(330.0), ops, TypeRole::Code, None, ink.unwrap_or(p.syn_register));
        put(col(560.0), comment, TypeRole::Code, None, ink.unwrap_or(if tinted { p.muted } else { p.syn_comment }));
        let (hint_color, hint_weight) = match row_state {
            RowState::Current => (ink.unwrap_or(p.hi_ink), Weight::Bold),
            RowState::Running => (p.run_bar, Weight::Bold),
            RowState::Warning => (p.warn, Weight::SemiBold),
            RowState::Error => (p.error, Weight::Bold),
            _ => (p.faint, Weight::Regular),
        };
        let hint_font = text::font_weighted(ui, TypeRole::CodeHint, hint_weight);
        let format = TextFormat { font_id: hint_font, color: hint_color, ..Default::default() };
        let laid = text::layout_glyphs(ui.ctx(), &[(hint, format)], TextWrapping::no_max_width());
        laid.paint(&painter, pos2(row.right() - 360.0 - laid.size().x, cy - laid.size().y / 2.0), hint_color);
    }
}

fn components(ui: &mut Ui, marks: &Marks) {
    backdrop(ui);
    let screen = ui.ctx().content_rect();
    let panel = Rect::from_min_max(pos2(24.0, 16.0), pos2(screen.right() - 24.0, screen.bottom() - 16.0));
    let mut inner = board_panel(ui, panel, vec2(16.0, 14.0));
    let ui = &mut inner;
    ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
    let p = palette(ui);
    ui.horizontal(|ui| {
        let laid = text::glyph_text(ui, TypeRole::MenuGroup, "components", p.label, TextWrapping::no_max_width());
        let (r, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
        laid.paint(ui.painter(), r.min, p.label);
        let name = match p.id {
            ThemeId::Light => "Light · Blueprint",
            ThemeId::Dark => "Dark · warm graphite",
            ThemeId::Phosphor => "Phosphor",
        };
        line(ui, TypeRole::Ui, None, &format!("rendered with {name} tokens"), p.muted);
    });
    ui.add_space(8.0);
    let col_w = (ui.available_width() - 2.0 * 24.0) / 3.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 24.0;
        let column = |ui: &mut Ui, f: &mut dyn FnMut(&mut Ui)| {
            ui.allocate_ui_with_layout(vec2(col_w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(col_w);
                f(ui);
            });
        };
        column(ui, &mut |ui| left_column(ui, marks));
        column(ui, &mut middle_column);
        column(ui, &mut |ui| right_column(ui, marks));
    });
    ui.add_space(14.0);
    heading(ui, "Code line states · Mono 13 / 25 · state colours fill the row, a 4 px bar marks the left edge");
    code_states(ui);
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_kit_components() {
    // Phosphor sets every role in mono, which runs longer: its board is taller too.
    for (theme, name, height) in [
        (ThemeChoice::Light, "light", 900.0),
        (ThemeChoice::Dark, "dark", 900.0),
        (ThemeChoice::Phosphor, "phosphor", 1000.0),
    ] {
        let mut gallery = Gallery::new(vec2(1440.0, height), theme, components);
        gallery.key(egui::Key::Tab);
        gallery.hover("hover");
        gallery.save(&format!("components_{name}.png"));
    }
}

// ---------------------------------------------------------------- windows

fn settings_rows(ui: &mut Ui, rows: &[(bool, &str, &str, Option<&str>)], toggles: &mut [bool]) {
    let p = palette(ui);
    for (i, &(boxed, label, help, control)) in rows.iter().enumerate() {
        ui.add_space(7.0);
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (cell, _) = ui.allocate_exact_size(vec2(26.0, 16.0), Sense::hover());
            ui.allocate_ui_with_layout(vec2(ui.available_width() - 210.0, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                line(ui, TypeRole::MenuItem, Some(Weight::SemiBold), label, p.ink);
                if !help.is_empty() {
                    line(ui, TypeRole::Ui, None, help, p.muted);
                }
            });
            if let Some(control) = control {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut value = control.to_owned();
                    let width = super::metrics::text_w(ui, 12.5 * control.len() as f32 * 0.62 + 18.0, true);
                    text_field(
                        ui,
                        Field {
                            text: &mut value,
                            id_salt: egui::Id::new(("gallery-setting", label)),
                            width: Some(width),
                            hint: "",
                            state: FieldState::Normal,
                            role: TypeRole::Mono,
                        },
                    );
                });
            }
            cell
        });
        if boxed {
            // The box sits centred on the row's text block, as on the board.
            let at = Rect::from_min_size(pos2(row.inner.left(), row.response.rect.center().y - 8.0), vec2(16.0, 16.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(at));
            super::button::checkbox16(&mut child, &mut toggles[i], "");
        }
        ui.add_space(7.0);
        let bottom = ui.cursor().top();
        table::dashed_rule(ui.painter(), bottom - 0.5, ui.max_rect().x_range(), p.cell_border);
    }
}

fn settings_modal(ui: &mut Ui, _marks: &Marks) {
    backdrop(ui);
    let spec = ModalSpec {
        id: egui::Id::new("gallery-settings"),
        title: "Settings",
        subtitle: Some("changes apply immediately and are remembered"),
        size: vec2(900.0, 700.0),
        scrim: Scrim::Normal,
        caption_above: None,
        close_on_backdrop: false,
        title_h: 48.0,
        order: window::MODAL_ORDER,
        close_button: true,
        auto_height: false,
    };
    let mut toggles = [false, true, false, false];
    let mut io = [true, true, false];
    let _ = window::modal(
        ui.ctx(),
        spec,
        |_| {},
        |ui| {
            let p = palette(ui);
            let full = ui.max_rect();
            let nav = Rect::from_min_max(full.min, pos2(full.left() + 190.0, full.bottom()));
            ui.painter().vline(nav.right() - 0.5, nav.y_range(), Stroke::new(1.0, p.cell_border));
            let mut nav_ui = ui.new_child(
                UiBuilder::new().max_rect(nav.shrink2(vec2(0.0, 10.0))).layout(Layout::top_down(Align::Min)),
            );
            nav_ui.spacing_mut().item_spacing.y = 0.0;
            for (i, label) in ["Machine", "Program arguments", "Assembler", "Editor", "Display"].into_iter().enumerate()
            {
                let (r, _) = nav_ui.allocate_exact_size(vec2(nav.width() - 1.0, 36.0), Sense::hover());
                if i == 0 {
                    nav_ui.painter().rect_filled(r, 0.0, p.field);
                    nav_ui.painter().rect_filled(
                        Rect::from_min_max(r.min, pos2(r.left() + 4.0, r.bottom())),
                        0.0,
                        p.accent,
                    );
                }
                let weight = if i == 0 { Some(Weight::SemiBold) } else { None };
                let font = weight.map_or_else(
                    || text::font(&nav_ui, TypeRole::MenuItem),
                    |w| text::font_weighted(&nav_ui, TypeRole::MenuItem, w),
                );
                let laid = text::layout_glyphs(
                    nav_ui.ctx(),
                    &[(label, TextFormat { font_id: font, color: p.ink, ..Default::default() })],
                    TextWrapping::no_max_width(),
                );
                laid.paint(nav_ui.painter(), pos2(r.left() + 18.0, r.center().y - laid.size().y / 2.0), p.ink);
            }
            let mut foot = ui.new_child(
                UiBuilder::new().max_rect(Rect::from_min_max(pos2(nav.left() + 18.0, nav.bottom() - 34.0), nav.max)),
            );
            link(&mut foot, "Restore defaults");

            let body = Rect::from_min_max(
                pos2(nav.right() + 22.0, full.top() + 16.0),
                pos2(full.right() - 22.0, full.bottom() - 16.0),
            );
            let mut b = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
            b.spacing_mut().item_spacing.y = 0.0;
            window::section_title(&mut b, "Execution", Tone::Muted);
            settings_rows(
                &mut b,
                &[
                    (
                        true,
                        "Branch delay slots",
                        "The instruction after a branch or jump always runs, like real MIPS. Off by default, as in MARS. Changing it reassembles the program.",
                        None,
                    ),
                    (true, "Start at main", "Begin at the main label instead of the first line of .text.", None),
                    (
                        true,
                        "Self-modifying code",
                        "Allow stores into the text segment (otherwise that’s an address error, AdES).",
                        None,
                    ),
                    (true, "Fixed random seed", "Random syscalls give the same numbers every run.", Some("seed 42")),
                ],
                &mut toggles,
            );
            b.add_space(14.0);
            window::section_title(&mut b, "History", Tone::Muted);
            settings_rows(
                &mut b,
                &[
                    (
                        false,
                        "Step-back history",
                        "0 turns Back off. About 0.75 KB per step — ≈ 38 MB at this size.",
                        Some("50,000 steps"),
                    ),
                    (false, "Pipeline trace", "Executed instructions the Pipeline tab keeps (0–100,000).", Some("512")),
                ],
                &mut [false, false],
            );
            b.add_space(14.0);
            window::section_title(&mut b, "Input & output", Tone::Muted);
            settings_rows(
                &mut b,
                &[
                    (true, "File syscalls (13–16)", "Let programs open, read and write files on this computer.", None),
                    (true, "Echo input in the console", "Show what you type for read syscalls in the output.", None),
                    (true, "Clear the console on Reset", "", None),
                ],
                &mut io,
            );
        },
    );
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_kit_modal() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut gallery = Gallery::new(vec2(1440.0, 900.0), theme, settings_modal);
        gallery.save(&format!("modal_settings_{name}.png"));
    }
}

// ---------------------------------------------------------------- menus

type Row<'a> = (&'a str, Option<&'a str>, Option<bool>, bool, bool, bool, bool);

fn menu_column(ui: &mut Ui, title: &str, rows: &[Row<'_>]) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(10.0);
    menu::group_title(ui, title);
    for &(label, key, check, enabled, sub, submenu, rule) in rows {
        let mut item = MenuItem::new(label).enabled(enabled).sub(sub).submenu(submenu).rule_above(rule);
        if let Some(key) = key {
            item = item.key(key);
        }
        if let Some(check) = check {
            item = item.check(check);
        }
        if label == "Export" {
            item = item.hot(true);
        }
        menu::item(ui, item);
    }
}

fn menu_panel(ui: &mut Ui, marks: &Marks) {
    backdrop(ui);
    let p = palette(ui);
    // The logo button in its open state.
    let logo = Rect::from_min_size(pos2(12.0, 8.0), vec2(118.0, 40.0));
    ui.painter().rect_filled(logo, CornerRadius::same(p.btn_radius), p.primary_bg);
    let laid = text::glyph_text(ui, TypeRole::Logo, "MIPS/LAB ▾", p.primary_fg, TextWrapping::no_max_width());
    laid.paint(ui.painter(), pos2(logo.left() + 10.0, logo.center().y - laid.size().y / 2.0), p.primary_fg);

    let frame_rect = Rect::from_min_size(pos2(12.0, 52.0), vec2(1180.0, 488.0));
    ui.painter().add(p.shadow_menu.as_shape(frame_rect, CornerRadius::same(p.radius)));
    ui.painter().rect(frame_rect, CornerRadius::same(p.radius), p.panel, p.frame, StrokeKind::Inside);
    let inner = frame_rect.shrink(p.frame.width);
    let unit = inner.width() / 5.5;
    let widths = [1.5 * unit, unit, unit, unit, unit];
    let file: &[Row<'_>] = &[
        ("New", Some("Ctrl+N"), None, true, false, false, false),
        ("Open…", Some("Ctrl+O"), None, true, false, false, false),
        ("Open Recent", None, None, true, false, true, false),
        ("fact.asm", None, None, true, true, false, false),
        ("sorting_lab.asm", None, None, true, true, false, false),
        ("Examples", None, None, true, false, true, false),
        ("Save", Some("Ctrl+S"), None, true, false, false, true),
        ("Save As…", Some("Ctrl+\u{21e7}+S"), None, true, false, false, false),
        ("Export", None, None, true, false, true, true),
        ("Text segment as hex words…", None, None, true, true, false, false),
        ("Data segment dump…", None, None, true, true, false, true),
        ("Exit", Some("Alt+F4"), None, true, false, false, true),
    ];
    let edit: &[Row<'_>] = &[
        ("Undo", Some("Ctrl+Z"), None, true, false, false, false),
        ("Redo", Some("Ctrl+Y"), None, false, false, false, false),
        ("Cut", Some("Ctrl+X"), None, true, false, false, true),
        ("Copy", Some("Ctrl+C"), None, true, false, false, false),
        ("Paste", Some("Ctrl+V"), None, true, false, false, false),
        ("Find", Some("Ctrl+F"), None, true, false, false, true),
        ("Go to line…", Some("Ctrl+G"), None, true, false, false, false),
    ];
    let run_rows: &[Row<'_>] = &[
        ("Assemble", Some("F3"), None, true, false, false, false),
        ("Continue", Some("F5"), None, true, false, false, false),
        ("Pause", Some("F6"), None, false, false, false, false),
        ("Step", Some("F7"), None, true, false, false, false),
        ("Run to cursor", None, None, true, false, false, true),
        ("Toggle breakpoint", Some("F9"), None, true, false, false, false),
        ("Program arguments…", None, None, true, false, false, true),
        ("Branch delay slots", None, Some(false), true, false, false, false),
    ];
    let view: &[Row<'_>] = &[
        ("Console", None, Some(true), true, false, false, false),
        ("Machine dock", None, Some(true), true, false, false, false),
        ("Registers dock", None, Some(true), true, false, false, false),
        ("Statistics…", None, None, true, false, false, true),
        ("Reset layout", None, None, true, false, false, false),
        ("Theme", None, None, true, false, true, true),
        ("Light", None, Some(true), true, true, false, false),
        ("Dark", None, None, true, true, false, false),
        ("Phosphor", None, None, true, true, false, false),
    ];
    let help: &[Row<'_>] = &[
        ("Getting started", None, None, true, false, false, false),
        ("Reference", None, None, true, false, false, false),
        ("Keyboard shortcuts", None, None, true, false, false, false),
        ("About MIPS/LAB", None, None, true, false, false, true),
    ];
    let mut x = inner.left();
    for (i, (title, rows)) in
        [("file", file), ("edit", edit), ("run", run_rows), ("view", view), ("help", help)].into_iter().enumerate()
    {
        let col = Rect::from_min_max(pos2(x, inner.top()), pos2(x + widths[i], inner.bottom()));
        if i < 4 {
            ui.painter().vline(col.right() - 0.5, col.y_range(), Stroke::new(1.0, p.cell_border));
        }
        let mut child =
            ui.new_child(UiBuilder::new().max_rect(col.shrink2(vec2(0.5, 0.0))).layout(Layout::top_down(Align::Min)));
        menu_column(&mut child, title, rows);
        x += widths[i];
    }

    // A context menu in the kit frame (WinContextMenus), drawn in place.
    let at = pos2(1210.0, 120.0);
    let area = egui::Area::new(egui::Id::new("gallery-context")).fixed_pos(at).order(egui::Order::Foreground);
    area.show(ui.ctx(), |ui| {
        menu::context_frame(&p).show(ui, |ui| {
            ui.set_width(210.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            menu::title(ui, "0x00400050  beq $t0, $zero, recurse");
            menu::item(ui, MenuItem::new("Inspect this instruction"));
            let bp = menu::item(ui, MenuItem::new("Set breakpoint").key("F9"));
            mark(marks, "context-row", bp.rect);
            menu::item(
                ui,
                MenuItem::new("Run to here").enabled(false).disabled_tooltip("The program is not runnable."),
            );
            menu::item(ui, MenuItem::new("Copy address").rule_above(true));
            menu::item(ui, MenuItem::new("Show in Pipeline").rule_above(true));
        });
    });
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_kit_menu() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut gallery = Gallery::new(vec2(1440.0, 900.0), theme, menu_panel);
        gallery.hover("context-row");
        gallery.save(&format!("menu_panel_{name}.png"));
    }
}

// ---------------------------------------------------------------- tool window, cards, dark tip

fn toast_card(ui: &mut Ui, icon: Icon, accent: Color32, title: &str, text_value: &str) {
    let p = palette(ui);
    super::card(ui, None, |ui| {
        ui.set_width(380.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let (r, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
            icons::disc(ui.painter(), r.center(), 10.0, accent, icon, p.on_accent);
            let bold = text::format_with(text::font_weighted(ui, TypeRole::Body, Weight::Bold), TypeRole::Body, p.ink);
            let body = text::format(ui, TypeRole::Body, p.ink);
            let laid = text::layout_glyphs(
                ui.ctx(),
                &[(title, bold), (" ", body.clone()), (text_value, body)],
                TextWrapping::wrap_at_width(300.0),
            );
            let (r, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
            laid.paint(ui.painter(), r.min, p.ink);
        });
    });
}

fn tool_and_tip(ui: &mut Ui, marks: &Marks) {
    backdrop(ui);
    let p = palette(ui);
    // Header-like row with a disabled button that explains itself with the dark tip.
    let mut row = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(pos2(24.0, 10.0), vec2(1000.0, 40.0)))
            .layout(Layout::left_to_right(Align::Center)),
    );
    row.spacing_mut().item_spacing.x = 6.0;
    let back = WbButton::new("Back")
        .icon(Icon::Back)
        .key("F8")
        .enabled(false)
        .disabled_tip(DisabledTip::Dark {
            title: "Nothing to undo yet",
            note: "Back (F8) steps backwards through the history once the program has run.",
        })
        .show(&mut row);
    mark(marks, "back", back.rect);
    WbButton::new("Step").key("F7").show(&mut row);
    WbButton::new("Continue").key("F5").kind(ButtonKind::Primary).show(&mut row);
    WbButton::new("Run again").icon(Icon::Refresh).key("F5").kind(ButtonKind::SuccessPrimary).show(&mut row);
    WbButton::new("Go to first error in Write").kind(ButtonKind::DangerPrimary).show(&mut row);
    WbButton::new("Settings").icon(Icon::Gear).kind(ButtonKind::IconOnly).show(&mut row);
    WbButton::new("?").kind(ButtonKind::IconOnly).show(&mut row);
    key_chip(&mut row, "Ctrl+\u{21e7}+S");

    let spec = ToolSpec {
        id: egui::Id::new("gallery-breakpoints"),
        title: "Breakpoints · 2",
        subtitle: None,
        width: 760.0,
        anchor: ToolAnchor::At(pos2(600.0, 90.0)),
        resizable: false,
        title_h: 44.0,
    };
    let mut open = true;
    window::tool_window(
        ui.ctx(),
        &mut open,
        spec,
        |ui| {
            WbButton::new("Clear all").kind(ButtonKind::DangerOutline).size(ButtonSize::Mini).show(ui);
            small_button(ui, "Disable all", true);
        },
        |ui| {
            let p = palette(ui);
            ui.spacing_mut().item_spacing.y = 0.0;
            let w = ui.available_width();
            let (head, _) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
            for (x, name) in [
                (14.0, "on"),
                (48.0, "address"),
                (134.0, "where"),
                (238.0, "file : line"),
                (398.0, "statement"),
                (690.0, "hits"),
            ] {
                let mut c = ui.new_child(
                    UiBuilder::new()
                        .max_rect(Rect::from_min_size(pos2(head.left() + x, head.top() + 6.0), vec2(100.0, 20.0))),
                );
                table::header_cell(&mut c, &name.to_uppercase());
            }
            table::dashed_rule(ui.painter(), head.bottom(), head.x_range(), p.dashed);
            for (i, (addr, at, loc, stmt, hits)) in [
                ("0x00400030", "fact+8", "fact.asm : 34", "beq $t0, $zero, recurse", "3"),
                ("0x0040005c", "recurse+12", "fact.asm : 42", "mul $v0, $a0, $v0", "0"),
            ]
            .into_iter()
            .enumerate()
            {
                let (r, _) = ui.allocate_exact_size(vec2(w, 34.0), Sense::hover());
                let state = if i == 0 { RowState::Hot } else { RowState::Normal };
                table::row_bg(ui.painter(), r, state, &p);
                // Phosphor's inverted highlight takes one ink for everything on it.
                let ink = table::row_ink(state, &p);
                ui.painter().circle_filled(pos2(r.left() + 20.0, r.center().y), 6.0, p.bp);
                let cells = [
                    (48.0, addr, TypeRole::Values, ink.unwrap_or(p.muted)),
                    (134.0, at, TypeRole::Values, ink.unwrap_or(p.syn_label)),
                    (398.0, stmt, TypeRole::Values, ink.unwrap_or(p.ink)),
                    (690.0, hits, TypeRole::Values, ink.unwrap_or(p.ink)),
                ];
                for (x, t, role, c) in cells {
                    let laid = text::glyph_text(ui, role, t, c, TextWrapping::no_max_width());
                    laid.paint(ui.painter(), pos2(r.left() + x, r.center().y - laid.size().y / 2.0), c);
                }
                let at = Rect::from_min_size(pos2(r.left() + 238.0, r.top() + 8.0), vec2(150.0, 20.0));
                if let Some(ink) = ink {
                    let laid = text::glyph_text(ui, TypeRole::Body, loc, ink, TextWrapping::no_max_width());
                    laid.paint(ui.painter(), at.min, ink);
                } else {
                    link(&mut ui.new_child(UiBuilder::new().max_rect(at)), loc);
                }
                table::dashed_rule(ui.painter(), r.bottom(), r.x_range(), p.cell_border);
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.add_space(14.0);
                let mut on = true;
                checkbox16(ui, &mut on, "Stop at breakpoints");
                super::button::radio14(ui, true, "Light");
                super::button::radio14(ui, false, "Dark");
            });
            ui.add_space(8.0);
            window::footer(ui, |ui| {
                WbButton::new("Close").kind(ButtonKind::Accent).size(ButtonSize::Footer).show(ui);
                WbButton::new("Don’t save").kind(ButtonKind::Emphasis).size(ButtonSize::Footer).show(ui);
                WbButton::new("Cancel").kind(ButtonKind::Secondary).size(ButtonSize::Footer).show(ui);
            });
        },
    );

    // Toast-like cards with icon discs (the cards themselves are NOTIFY's).
    let mut cards = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(pos2(40.0, 140.0), vec2(420.0, 600.0)))
            .layout(Layout::top_down(Align::Min)),
    );
    cards.spacing_mut().item_spacing.y = 12.0;
    toast_card(&mut cards, Icon::Info, p.accent, "Paused at breakpoint", "fact.asm line 34 · hit 3 times");
    toast_card(&mut cards, Icon::Check, p.ok, "Exported fact_text.hex", "342 bytes");
    toast_card(&mut cards, Icon::Warn, p.warn, "Nothing to export yet:", "assemble (F3) and run the program first.");
    toast_card(&mut cards, Icon::Cross, p.error, "Assembly failed: 3 errors", "(see Messages)");
    notice(
        &mut cards,
        Role::Info,
        Some("Info"),
        "Something you asked for happened. Neutral, so it reads as background.",
    );
    super::banner::notice_strip(
        &mut cards,
        Role::Warn,
        Some(Icon::Warn),
        "Source changed since last assemble: the simulator is still running the previous version.",
        &["Assemble (F3)"],
    );
    super::banner::notice_tail(&mut cards, Role::Warn, "Pause the program to edit", "F6 pauses");

    // Field boxes as the Encoding tab (wide) and the Inspector card (compact) use them.
    let mut fields = ui.new_child(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(pos2(600.0, 380.0), vec2(520.0, 300.0)))
            .layout(Layout::top_down(Align::Min)),
    );
    fields.spacing_mut().item_spacing.y = 16.0;
    let f = |bits, name, value, width_bits, tone| FieldBox { bits, name, value, width_bits, tone, tooltip: None };
    let boxes = [
        f("100011", "op", "lw", 6, FieldTone::Op),
        f("11101", "rs", "$sp", 5, FieldTone::Plain),
        f("00100", "rt", "$a0", 5, FieldTone::Dest),
        f("0000000000000000", "offset (signed 16)", "0", 16, FieldTone::Plain),
    ];
    bit_fields(&mut fields, &boxes, BitFieldsStyle { show_bits: true, show_ranges: true, compact: false });
    let bad = [
        f("111111", "op", "?", 6, FieldTone::Bad),
        f("", "fields can’t be named without a valid opcode", "", 26, FieldTone::Plain),
    ];
    bit_fields(&mut fields, &bad, BitFieldsStyle { show_bits: false, show_ranges: false, compact: true });
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_kit_tool_window() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut gallery = Gallery::new(vec2(1440.0, 900.0), theme, tool_and_tip);
        gallery.hover("back");
        gallery.save(&format!("tool_window_tip_{name}.png"));
    }
}

/// Every kit gallery after POLISH-KIT (R32, R40, R49, R60, R66, R73), in the
/// three themes, to `target/shots/polish_kit/` (PLAN §0 rule 14): next to
/// `2-system/SysDesign*.png`, `5-windows/WinSettings.png`, `WbWindow.png` and
/// `WinToasts.png`.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_kit_ --test-threads=1`"]
fn shots_polish_kit_gallery() {
    for (theme, name, height) in [
        (ThemeChoice::Light, "light", 900.0),
        (ThemeChoice::Dark, "dark", 900.0),
        (ThemeChoice::Phosphor, "phosphor", 1000.0),
    ] {
        let mut gallery = Gallery::new(vec2(1440.0, height), theme, components);
        gallery.key(egui::Key::Tab);
        gallery.hover("hover");
        gallery.save_to("polish_kit", &format!("components_{name}.png"));
        let mut gallery = Gallery::new(vec2(1440.0, 900.0), theme, settings_modal);
        gallery.save_to("polish_kit", &format!("modal_settings_{name}.png"));
        let mut gallery = Gallery::new(vec2(1440.0, 900.0), theme, menu_panel);
        gallery.hover("context-row");
        gallery.save_to("polish_kit", &format!("menu_panel_{name}.png"));
        let mut gallery = Gallery::new(vec2(1440.0, 900.0), theme, tool_and_tip);
        gallery.hover("back");
        gallery.save_to("polish_kit", &format!("tool_window_tip_{name}.png"));
    }
}
