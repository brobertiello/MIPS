//! The CP0 tab as drawn: cards in board order, chips and toggles, the IM
//! popover, the value popover and the Reference link, banners, the badge,
//! three themes and glyphs.

use super::super::RegistersPanel;
use super::super::cp0_notes::tests as states;
use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::TestCtx;
use crate::panels::testing::audit::assert_readable;
use crate::panels::{BadgeMark, Tab};
use crate::run_state::RunView;
use crate::settings::ThemeChoice;
use eframe::egui::{Event, Modifiers, PointerButton, Pos2, UiBuilder, pos2};
use mips_core::Machine;
use mips_core::cpu::{cause, status};

/// A headless context with a [`TestCtx`], drawing the CP0 tab into a fixed rect.
struct Rig {
    ctx: egui::Context,
    t: TestCtx,
    time: f64,
    rect: Rect,
    texts: Vec<(String, Rect)>,
    panel: RegistersPanel,
}

impl Rig {
    fn new(machine: Machine, theme: ThemeChoice, width: f32) -> Self {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
        ctx.all_styles_mut(|s| {
            s.animation_time = 0.0;
            s.interaction.tooltip_delay = 0.0;
            s.interaction.show_tooltips_only_when_still = false;
        });
        let mut t = TestCtx::new();
        t.machine = machine;
        t.run.prev_cpu = t.machine.cpu;
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(width, 560.0));
        let mut rig = Self { ctx, t, time: 0.0, rect, texts: Vec::new(), panel: RegistersPanel::new() };
        rig.frames(2);
        rig
    }

    /// One frame of the CP0 tab with `events`.
    fn frame(&mut self, events: Vec<Event>) -> egui::FullOutput {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 800.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let rect = self.rect;
        let Self { ctx, t, panel, .. } = self;
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = t.cx();
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                ui.set_clip_rect(rect.expand(1.0));
                panel.cp0_ui(ui, &mut cx);
            });
        });
        output.textures_delta.clear();
        self.texts.clear();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut self.texts);
        }
        output
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            let _ = self.frame(Vec::new());
        }
    }

    fn click(&mut self, pos: Pos2, double: bool) {
        let press =
            |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.time += 1.0;
        let _ = self.frame(vec![Event::PointerMoved(pos)]);
        for _ in 0..if double { 2 } else { 1 } {
            let _ = self.frame(vec![press(true)]);
            let _ = self.frame(vec![press(false)]);
        }
        let _ = self.frame(Vec::new());
    }

    fn rect_of(&self, text: &str) -> Rect {
        self.texts
            .iter()
            .find(|(t, _)| t == text)
            .map(|(_, r)| *r)
            .unwrap_or_else(|| panic!("{text:?}: {:?}", self.texts))
    }

    fn click_text(&mut self, text: &str, double: bool) {
        let at = self.rect_of(text).center();
        self.click(at, double);
    }

    fn painted(&self, needle: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(needle))
    }

    /// Draw a few frames and audit the last one.
    fn audited(&mut self) -> egui::FullOutput {
        self.frames(2);
        let output = self.frame(Vec::new());
        assert_readable(&self.ctx, &output);
        output
    }

    fn badge(&mut self) -> Option<TabBadge> {
        badge(&self.t.cx())
    }
}

fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
        _ => {}
    }
}

/// Whether some shape of `output` is a rect filled with `fill`.
fn filled_with(output: &egui::FullOutput, fill: Color32) -> bool {
    fn walk(shape: &egui::Shape, fill: Color32) -> bool {
        match shape {
            egui::Shape::Rect(r) => r.fill == fill,
            egui::Shape::Vec(shapes) => shapes.iter().any(|s| walk(s, fill)),
            _ => false,
        }
    }
    output.shapes.iter().any(|c| walk(&c.shape, fill))
}

fn default_machine() -> Machine {
    states::machine_of("main: nop\n nop\n")
}

#[test]
fn four_cards_in_board_order_with_chips_and_notes() {
    let mut rig = Rig::new(default_machine(), ThemeChoice::Light, 560.0);
    rig.frames(2);
    let order: Vec<f32> = ["Status", "Cause", "EPC", "BadVAddr"].iter().map(|n| rig.rect_of(n).top()).collect();
    assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
    for text in [
        "$12",
        "$13",
        "$14",
        "$8",
        "0x0000ff11",
        "IE 1",
        "EXL 0",
        "UM 1",
        "IM7..0 = ff",
        "BD 0",
        "IP7..0 = 00",
        "ExcCode 0 · Int",
        cp0_notes::STATUS_DEFAULT,
        cp0_notes::CAUSE_DEFAULT,
        cp0_notes::EPC_DEFAULT,
        cp0_notes::BADVADDR_DEFAULT,
        cp0_notes::FOOTER_NO_HANDLER,
    ] {
        assert!(rig.painted(text), "{text:?} in {:?}", rig.texts);
    }
    // The value sits right of the name, on the right edge of the card.
    let (name, value) = (rig.rect_of("Status"), rig.rect_of("0x0000ff11"));
    assert!(value.right() > rig.rect.right() - 40.0 && (value.bottom() - name.bottom()).abs() < 4.0);
    // No banner, no old grid or toolbar.
    assert!(!rig.painted("No exception handler (.ktext)") && !rig.painted("Value (") && !rig.painted("Highlight"));
}

#[test]
fn chips_toggle_their_bit_and_ip_is_read_only() {
    let mut rig = Rig::new(default_machine(), ThemeChoice::Light, 560.0);
    // IP mirrors the lines: no effect, no log.
    rig.click_text("IP7..0 = 00", false);
    assert_eq!(rig.t.machine.cpu.cp0[CP0_CAUSE], 0);
    assert!(rig.t.log.entries.is_empty());
    // BD toggles, logs and can be undone.
    rig.click_text("BD 0", false);
    assert_eq!(rig.t.machine.cpu.cp0[CP0_CAUSE], cause::BD);
    assert_eq!(rig.t.log.entries.last().unwrap().text, "Cause.BD set to 1 (Cause = 0x80000000).");
    assert!(rig.t.chrome.state_edited, "a toggle is an undoable edit");
    assert!(rig.painted("BD 1"));
    assert!(rig.t.machine.step_back());
    assert_eq!(rig.t.machine.cpu.cp0[CP0_CAUSE], 0, "Back undoes it");
    // IE off.
    rig.frames(1);
    rig.click_text("IE 1", false);
    assert_eq!(rig.t.machine.cpu.cp0[CP0_STATUS], status::RESET & !status::IE);
    assert_eq!(rig.t.log.entries.last().unwrap().text, "Status.IE set to 0 (Status = 0x0000ff10).");
    // While running: nothing toggles, the notice says why.
    rig.t.run.running = true;
    rig.frames(1);
    rig.click_text("EXL 0", false);
    assert_eq!(rig.t.machine.cpu.cp0[CP0_STATUS] & status::EXL, 0);
    assert!(rig.painted(PAUSE_TO_EDIT), "{:?}", rig.texts);
}

#[test]
fn the_im_chip_opens_eight_toggles() {
    let mut rig = Rig::new(default_machine(), ThemeChoice::Light, 560.0);
    rig.click_text("IM7..0 = ff", false);
    for n in 0..8u8 {
        let label = format!("IM{n} · {}", model::interrupt_line_name(n));
        assert!(rig.painted(&label), "{label} in {:?}", rig.texts);
    }
    let output = rig.frame(Vec::new());
    assert_readable(&rig.ctx, &output);
    rig.click_text("IM0 · keyboard (MMIO receiver)", false);
    assert_eq!(rig.t.machine.cpu.cp0[CP0_STATUS], status::RESET & !(1 << 8));
    assert_eq!(rig.t.log.entries.last().unwrap().text, "Status.IM0 set to 0 (Status = 0x0000fe11).");
    assert!(rig.painted("IM7..0 = fe") && rig.painted("IM1 · display"), "the popover stays open: {:?}", rig.texts);
}

#[test]
fn values_edit_in_the_popover_and_names_open_the_reference() {
    let mut rig = Rig::new(default_machine(), ThemeChoice::Light, 560.0);
    rig.click_text("Status", false);
    assert_eq!(rig.t.actions, vec![Action::ShowReference(model::cp0_reference(CP0_STATUS))]);
    // Double-click EPC's value (the third 0x00000000: Cause, EPC, BadVAddr).
    let zeros: Vec<Rect> = rig.texts.iter().filter(|(t, _)| t == "0x00000000").map(|(_, r)| *r).collect();
    assert_eq!(zeros.len(), 3, "{:?}", rig.texts);
    rig.click(zeros[1].center(), true);
    let edit = rig.panel.editing.edit.as_ref().expect("the popover opened");
    assert_eq!((edit.key, edit.pop.text.as_str()), (RegKey::Cp0(CP0_EPC), "0x00000000"));
    assert!(rig.painted("EPC ="), "{:?}", rig.texts);
    let _ = rig.frame(vec![Event::Text("0x00400004".into())]);
    for pressed in [true, false] {
        let key = Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let _ = rig.frame(vec![key]);
    }
    assert_eq!(rig.t.machine.cpu.cp0[CP0_EPC], 0x0040_0004);
    assert!(rig.panel.editing.edit.is_none());
}

#[test]
fn stop_states_show_their_banner_and_hot_cards() {
    let mut rig = Rig::new(states::ran(states::MISALIGNED), ThemeChoice::Light, 560.0);
    let output = rig.frame(Vec::new());
    let p = crate::theme::palette_ctx(&rig.ctx);
    assert!(rig.painted("No exception handler (.ktext) in this program"), "{:?}", rig.texts);
    assert!(rig.painted("$sp + 4 = 0x7fffeff6 + 4"));
    assert!(filled_with(&output, p.bad_bg) && filled_with(&output, p.error_bg), "hot cards and the banner");
    assert!(!rig.painted(cp0_notes::FOOTER_NO_HANDLER), "the banner already says it");
    // The handler: info banner, the "was" chip once EPC moved.
    let mut rig = Rig::new(states::in_handler(3), ThemeChoice::Light, 560.0);
    rig.frames(1);
    assert!(rig.painted(cp0_notes::HANDLER_BANNER) && rig.painted("was 0x00400008"), "{:?}", rig.texts);
    // Stuck: "unchanged ✕" (the ✕ painted, the text keeps a space for it).
    let (m, view) = states::stuck(1_000);
    let mut rig = Rig::new(m, ThemeChoice::Light, 560.0);
    rig.t.run_view = view;
    rig.frames(2);
    assert!(rig.painted("unchanged ") && rig.painted("Same exception 1,000 times"), "{:?}", rig.texts);
    // Masked: hi banner.
    let mut rig = Rig::new(states::masked(), ThemeChoice::Light, 560.0);
    let output = rig.frame(Vec::new());
    assert!(rig.painted("IE = 0 — set by “mtc0 $t0, $12” on line 2."));
    assert!(filled_with(&output, p.hi_bg));
}

#[test]
fn the_badge_follows_the_state() {
    let mut rig = Rig::new(default_machine(), ThemeChoice::Light, 560.0);
    assert_eq!(rig.badge(), None);
    let mark = |m: BadgeMark| Some(TabBadge { text: None, mark: Some(m) });
    for (machine, expected) in [
        (states::ran(states::MISALIGNED), mark(BadgeMark::Error)),
        (states::ran(states::BAD_JUMP), mark(BadgeMark::Error)),
        (states::in_handler(0), mark(BadgeMark::Info)),
        (states::interrupt(), mark(BadgeMark::Info)),
        (states::masked(), mark(BadgeMark::Partial)),
        (states::silent_div(), None),
    ] {
        rig.t.machine = machine;
        assert_eq!(rig.badge(), expected);
        let cx = rig.t.cx();
        assert_eq!(rig.panel.badge(Tab::Cp0, &cx), expected, "RegistersPanel delegates to cp0::badge");
    }
    let (m, view) = states::stuck(1_000);
    rig.t.machine = m;
    rig.t.run_view = view;
    assert_eq!(rig.badge(), mark(BadgeMark::Error));
    rig.t.run_view = RunView::default();
    assert_eq!(rig.badge(), mark(BadgeMark::Info));
}

/// Every state the tab knows, in each theme, passes the readability audit.
#[test]
fn every_state_is_readable_in_three_themes() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let machines = [
            default_machine(),
            states::ran(states::MISALIGNED),
            states::ran(states::TEXT_STORE),
            states::ran(states::BAD_JUMP),
            states::ran(states::OVERFLOW),
            states::in_handler(3),
            states::interrupt(),
            states::masked(),
            states::silent_div(),
            Machine::new(mips_core::MachineConfig::default()),
        ];
        for machine in machines {
            let mut rig = Rig::new(machine, theme, 560.0);
            rig.audited();
        }
        let (m, view) = states::stuck(1_000);
        let mut rig = Rig::new(m, theme, 560.0);
        rig.t.run_view = view;
        rig.audited();
        // A changed value, and the running notice.
        let mut rig = Rig::new(default_machine(), theme, 560.0);
        rig.t.run.prev_cpu.cp0[CP0_EPC] = 4;
        let output = rig.audited();
        assert!(filled_with(&output, crate::theme::palette_ctx(&rig.ctx).chg_bg), "{theme:?}: changed EPC");
        rig.t.run.running = true;
        rig.click_text("BD 0", false);
        rig.audited();
    }
}

#[test]
fn narrow_docks_and_hovering_never_panic() {
    for width in [280.0, 380.0, 560.0] {
        let mut rig = Rig::new(states::ran(states::MISALIGNED), ThemeChoice::Light, width);
        let r = rig.rect;
        let mut y = r.top() + 4.0;
        while y < r.top() + 420.0 {
            let mut x = r.left() + 6.0;
            while x < r.right() {
                let _ = rig.frame(vec![Event::PointerMoved(pos2(x, y))]);
                x += 41.0;
            }
            y += 9.0;
        }
        // Cards never get wider than the dock.
        let _ = rig.frame(vec![Event::PointerGone]);
        let _ = rig.frame(Vec::new());
        assert!(rig.texts.iter().all(|(_, t)| t.right() <= r.right() + 1.0), "{width}: {:?}", rig.texts);
    }
}

#[test]
fn a_live_run_draws_the_snapshot_values() {
    let mut rig = Rig::new(default_machine(), ThemeChoice::Light, 560.0);
    rig.t.run.running = true;
    rig.t.run_view.live = true;
    rig.t.run_view.snapshot_gen = 1;
    rig.frames(2);
    rig.t.machine.cpu.cp0[CP0_EPC] = 0x0040_0010;
    rig.frames(2);
    assert!(!rig.painted("0x00400010"), "the snapshot is kept until the generation changes");
    rig.t.run_view.snapshot_gen = 2;
    rig.frames(2);
    assert!(rig.painted("0x00400010"));
}

#[test]
fn every_glyph_of_the_tab_renders() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    let mut sans: Vec<String> = vec![
        NO_PROGRAM.into(),
        CLICK_TO_TOGGLE.into(),
        PAUSE_TO_TOGGLE.into(),
        cp0_notes::NO_HANDLER_BANNER.into(),
        cp0_notes::HANDLER_BANNER.into(),
        cp0_notes::DIV_ZERO_BANNER.into(),
        cp0_notes::FOOTER_HANDLER.into(),
        cp0_notes::FOOTER_NO_HANDLER.into(),
    ];
    let (stuck, view) = states::stuck(1_000);
    let mut mono: Vec<String> = Vec::new();
    let mut add = |m: &Machine, view: &RunView| {
        let n = cp0_notes::notes(&cp0_notes::Inputs::of(m, view, true));
        sans.extend(n.banner.map(|b| b.text));
        for card in n.cards {
            sans.push(card.note);
            mono.extend(card.chips.into_iter().map(|c| c.label));
        }
    };
    for m in [
        states::ran(states::MISALIGNED),
        states::ran(states::TEXT_STORE),
        states::ran(states::BAD_JUMP),
        states::ran(states::OVERFLOW),
        states::ran(states::TRAP),
        states::ran(states::BREAK),
        states::ran(states::DIV_ZERO),
        states::in_handler(3),
        states::interrupt(),
        states::masked(),
    ] {
        add(&m, &RunView::default());
    }
    add(&stuck, &view);
    let check = |family: &egui::FontFamily, text: &str| {
        let missing: Vec<char> = crate::wb::text::missing_glyphs(&ctx, family, text)
            .into_iter()
            .filter(|c| crate::wb::icons::glyph_icon(*c).is_none())
            .collect();
        assert!(missing.is_empty(), "{text:?} needs {missing:?}");
    };
    for s in &sans {
        check(&egui::FontFamily::Proportional, s);
    }
    for s in &mono {
        check(&egui::FontFamily::Monospace, s);
    }
    // ◐ (the masked badge) and ✕ are painted, never typed.
    assert_eq!(crate::wb::icons::glyph_icon('◐'), Some(crate::wb::Icon::HalfDot));
    assert_eq!(crate::wb::icons::glyph_icon('✕'), Some(crate::wb::Icon::Cross));
    let p = crate::theme::palette_ctx(&ctx);
    assert_eq!(crate::workbench::viewer::mark_icon(BadgeMark::Partial, &p).0, crate::wb::Icon::HalfDot);
}

#[test]
fn only_the_cause_ip_bits_are_mirrored() {
    for f in model::decode_cause(u32::MAX) {
        assert_eq!(is_mirrored_bit(CP0_CAUSE, &f), f.name.starts_with("IP"), "{}", f.name);
    }
    assert!(model::decode_status(u32::MAX).iter().all(|f| !is_mirrored_bit(CP0_STATUS, f)), "IM bits toggle");
    assert_eq!(chip_bit(ChipKey::Ip), None);
    assert_eq!(chip_bit(ChipKey::Bd), Some((CP0_CAUSE, cause::BD, "BD")));
    assert_eq!(toggle_message(CP0_STATUS, "EXL", true, 0xff13), "Status.EXL set to 1 (Status = 0x0000ff13).");
}

#[test]
fn chip_tones_use_the_kit_lines() {
    for p in [crate::theme::LIGHT, crate::theme::DARK, crate::theme::PHOSPHOR] {
        assert_eq!(chip_colors(ChipTone::On, &p), (Stroke::new(2.0, p.accent), p.field, p.ink));
        assert_eq!(chip_colors(ChipTone::Off, &p), (Stroke::new(1.0, p.cell_border), p.panel, p.ink));
        assert_eq!(chip_colors(ChipTone::Alert, &p), (Stroke::new(2.0, p.error), p.error_bg, p.error));
    }
}
