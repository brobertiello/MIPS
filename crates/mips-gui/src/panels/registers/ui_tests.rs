//! Tests of the Registers, FPU and CP0 views as drawn: layout, states,
//! editing through the popover, the live snapshot, three themes and glyphs.

use super::explain::{NOTE_DEFAULT, NOTE_FRESH, NOTE_NO_PROGRAM, NOTE_RUNNING};
use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::TestCtx;
use crate::panels::testing::audit::assert_readable;
use crate::settings::ThemeChoice;
use eframe::egui::{Event, Key, Modifiers, PointerButton, Pos2, UiBuilder, pos2, vec2};
use mips_core::layout::SP_INIT;
use mips_core::{AsmOptions, MachineConfig, Status};

/// A headless context with a [`TestCtx`], drawing a view into a fixed rect.
struct Rig {
    ctx: egui::Context,
    t: TestCtx,
    time: f64,
    /// Where the view is drawn (a dock body).
    rect: Rect,
    /// Every text painted in the last frame and its rect.
    texts: Vec<(String, Rect)>,
}

impl std::ops::Deref for Rig {
    type Target = TestCtx;
    fn deref(&self) -> &TestCtx {
        &self.t
    }
}

impl std::ops::DerefMut for Rig {
    fn deref_mut(&mut self) -> &mut TestCtx {
        &mut self.t
    }
}

/// Assemble `src` and load it (step 0).
fn machine_of(src: &str) -> Machine {
    let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
    let mut machine = Machine::new(MachineConfig::default());
    machine.load(Arc::new(program));
    machine
}

/// Step the busy program until it reaches `f` (every value set, `jal` taken).
const DONE: usize = usize::MAX;

/// A program that sets a few registers, FPU values and flags.
const BUSY: &str = "main: li $v0, 1\n li $a0, 1\n li $s0, 2\n li $t1, 0x10010000\n li $t2, -5\n \
                    li $t3, 0x7f800000\n mtc1 $t3, $f1\n li $t3, 1\n mtc1 $t3, $f4\n \
                    li $t3, 0x40490fdb\n mtc1 $t3, $f0\n mtc1 $t3, $f12\n c.eq.s $f0, $f12\n \
                    li $t3, 7\n mtlo $t3\n jal f\n nop\nf: jr $ra\n";

impl Rig {
    /// `machine` in `theme`, the view drawn in a `width` × `height` body.
    fn new(machine: Machine, theme: ThemeChoice, width: f32, height: f32) -> Self {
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
        let rect = Rect::from_min_size(pos2(10.0, 10.0), vec2(width, height));
        let mut rig = Self { ctx, t, time: 0.0, rect, texts: Vec::new() };
        let _ = rig.frame(Vec::new(), |_, _| {});
        rig
    }

    /// The busy program stepped `steps` times (at most until `f`, [`DONE`]),
    /// the last step outlined as changed.
    fn busy(theme: ThemeChoice, width: f32, steps: usize) -> Self {
        let mut machine = machine_of(BUSY);
        let f = machine.program.as_ref().and_then(|p| p.symbol("f")).map(|s| s.addr).expect("f");
        let mut prev = machine.cpu;
        for _ in 0..steps {
            if machine.cpu.pc == f {
                break;
            }
            prev = machine.cpu;
            machine.step();
        }
        let mut rig = Self::new(machine, theme, width, 400.0);
        rig.t.run.prev_cpu = prev;
        rig
    }

    /// One frame with `events`; returns its output.
    fn frame(&mut self, events: Vec<Event>, mut draw: impl FnMut(&mut Ui, &mut PanelCtx)) -> egui::FullOutput {
        self.time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 800.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let rect = self.rect;
        let Self { ctx, t, .. } = self;
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = t.cx();
            ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
                ui.set_clip_rect(rect.expand(1.0));
                draw(ui, &mut cx);
            });
        });
        output.textures_delta.clear();
        self.texts.clear();
        for clipped in &output.shapes {
            collect(&clipped.shape, &mut self.texts);
        }
        output
    }

    fn frames(&mut self, n: usize, mut draw: impl FnMut(&mut Ui, &mut PanelCtx)) {
        for _ in 0..n {
            let _ = self.frame(Vec::new(), &mut draw);
        }
    }

    /// Click (or double-click) at `pos`.
    fn click(&mut self, pos: Pos2, double: bool, mut draw: impl FnMut(&mut Ui, &mut PanelCtx)) {
        self.click_with(pos, double, PointerButton::Primary, &mut draw);
    }

    fn click_with(
        &mut self,
        pos: Pos2,
        double: bool,
        button: PointerButton,
        mut draw: impl FnMut(&mut Ui, &mut PanelCtx),
    ) {
        let press = |pressed| Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        self.time += 1.0;
        let _ = self.frame(vec![Event::PointerMoved(pos)], &mut draw);
        for _ in 0..if double { 2 } else { 1 } {
            let _ = self.frame(vec![press(true)], &mut draw);
            let _ = self.frame(vec![press(false)], &mut draw);
        }
        let _ = self.frame(Vec::new(), &mut draw);
    }

    /// Type `text` into the focused field.
    fn type_text(&mut self, text: &str, draw: impl FnMut(&mut Ui, &mut PanelCtx)) {
        let _ = self.frame(vec![Event::Text(text.into())], draw);
    }

    /// Press and release `key`.
    fn key(&mut self, key: Key, mut draw: impl FnMut(&mut Ui, &mut PanelCtx)) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        let _ = self.frame(vec![ev(true)], &mut draw);
        let _ = self.frame(vec![ev(false)], &mut draw);
    }

    /// The rect of the first painted text that is exactly `text`.
    fn exact(&self, text: &str) -> Option<Rect> {
        self.texts.iter().find(|(t, _)| t == text).map(|(_, r)| *r)
    }

    /// Whether some painted text contains `needle`.
    fn painted(&self, needle: &str) -> bool {
        self.texts.iter().any(|(t, _)| t.contains(needle))
    }

    /// Move the pointer over the view in steps, two frames each.
    fn hover_sweep(&mut self, mut draw: impl FnMut(&mut Ui, &mut PanelCtx)) {
        let r = self.rect;
        let mut y = r.top() + 4.0;
        while y < r.bottom() {
            let mut x = r.left() + 8.0;
            while x < r.right() {
                let _ = self.frame(vec![Event::PointerMoved(pos2(x, y))], &mut draw);
                let _ = self.frame(Vec::new(), &mut draw);
                x += 37.0;
            }
            y += 11.0;
        }
        let _ = self.frame(vec![Event::PointerGone], &mut draw);
    }
}

fn collect(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
    match shape {
        egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, out)),
        _ => {}
    }
}

fn gpr(panel: &mut RegistersPanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
    |ui, cx| panel.gpr_ui(ui, cx)
}

fn fpu(panel: &mut RegistersPanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
    |ui, cx| panel.fpu_ui(ui, cx)
}

fn cp0v(panel: &mut RegistersPanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
    |ui, cx| panel.cp0_ui(ui, cx)
}

/// The centre of the value part of a register's cell (right of its name).
fn value_of(rig: &Rig, name: &str) -> Pos2 {
    let r = rig.exact(name).unwrap_or_else(|| panic!("{name} painted: {:?}", rig.texts));
    pos2(r.right() + 30.0, r.center().y)
}

// ---------------------------------------------------------------- drawing

/// Draw `draw` in every format at the narrow widths (380, 480) and the dock's 560, then sweep the pointer over it.
fn draws_and_hovers(mut draw: impl FnMut(&mut RegistersPanel, &mut Ui, &mut PanelCtx)) {
    for width in [380.0, 480.0, 560.0] {
        let mut rig = Rig::busy(ThemeChoice::Light, width, DONE);
        let mut panel = RegistersPanel::new();
        for fmt in NumFormat::ALL {
            rig.settings.reg_format = fmt;
            rig.frames(2, |ui, cx| draw(&mut panel, ui, cx));
        }
        rig.settings.reg_format = NumFormat::Hex;
        rig.hover_sweep(|ui, cx| draw(&mut panel, ui, cx));
    }
    // No program, nothing highlighted.
    let mut rig = Rig::new(Machine::new(MachineConfig::default()), ThemeChoice::Dark, 480.0, 400.0);
    rig.settings.highlight_changes = false;
    let mut panel = RegistersPanel::new();
    rig.frames(2, |ui, cx| draw(&mut panel, ui, cx));
}

#[test]
fn the_registers_tab_draws_and_hovers_in_every_format_and_width() {
    draws_and_hovers(|panel, ui, cx| panel.gpr_ui(ui, cx));
    let mut rig = Rig::new(Machine::new(MachineConfig::default()), ThemeChoice::Light, 480.0, 400.0);
    let mut panel = RegistersPanel::new();
    rig.frames(2, gpr(&mut panel));
    assert!(rig.painted("no program loaded"), "{:?}", rig.texts);
}

#[test]
fn the_fpu_tab_draws_and_hovers_in_both_modes_and_every_width() {
    for double in [false, true] {
        draws_and_hovers(|panel, ui, cx| {
            panel.fpu.set_double = Some(double);
            panel.fpu_ui(ui, cx);
        });
    }
}

#[test]
fn the_cp0_tab_draws_and_hovers_in_every_format_and_width() {
    draws_and_hovers(|panel, ui, cx| panel.cp0_ui(ui, cx));
}

#[test]
fn key_values_read_the_right_register() {
    let mut cpu = mips_core::CpuState::reset(TEXT_BASE);
    cpu.set_reg(8, 42);
    cpu.hi = 7;
    cpu.lo = 9;
    cpu.fpr[3] = 0x3fc0_0000;
    cpu.set_f64(8, 2.5);
    cpu.cp0[14] = 0x0040_0010;
    assert_eq!(RegKey::Gpr(8).value(&cpu), 42);
    assert_eq!(RegKey::Special(Special::Pc).value(&cpu), TEXT_BASE);
    assert_eq!(RegKey::Special(Special::Hi).value(&cpu), 7);
    assert_eq!(RegKey::Special(Special::Lo).value(&cpu), 9);
    assert_eq!(RegKey::FprSingle(3).value(&cpu), 0x3fc0_0000);
    assert_eq!(RegKey::FprDouble(8).value(&cpu), cpu.fpr[8]);
    assert_eq!(RegKey::Cp0(14).value(&cpu), 0x0040_0010);
    assert_eq!(RegKey::FprDouble(9).target(), RegTarget::Fpr(8), "a double edits its even register");
    assert_eq!(RegKey::Special(Special::Lo).target(), RegTarget::Lo);
    assert_eq!(
        (RegKey::Gpr(3).tab(), RegKey::FprBits(3).tab(), RegKey::Cp0(12).tab()),
        (RegTab::Integer, RegTab::Float, RegTab::Cp0)
    );
}

#[test]
fn the_grid_has_four_columns_at_560_three_at_400_and_one_in_binary() {
    // A dock's body is its width less the 2 px frame; the view pads 12 px a side.
    let cols = |dock: f32, fmt: NumFormat| {
        let mut rig = Rig::busy(ThemeChoice::Light, dock - 4.0, DONE);
        rig.settings.reg_format = fmt;
        let mut panel = RegistersPanel::new();
        rig.frames(2, gpr(&mut panel));
        let layout = panel.gpr.layout.clone().expect("drawn");
        // No value is cut: every cell paints its name, then its whole value to the right.
        for key in gpr::cells() {
            let name = display_name(key, true);
            // Rows scrolled out of the 400 px body are not painted.
            let Some(i) = rig.texts.iter().position(|(t, _)| *t == name) else { continue };
            let (r, (painted, v)) = (rig.texts[i].1, rig.texts[i + 1].clone());
            let value = gpr::cell_text(key.value(&rig.machine.cpu), fmt);
            assert_eq!(painted, value, "{name}");
            assert!(v.left() > r.right(), "{name} {value}: {r:?} {v:?}");
            assert!(v.width() <= layout.cell_w, "{value} wider than its cell");
        }
        (layout.cols, layout.font_px)
    };
    assert_eq!(cols(560.0, NumFormat::Hex), (4, 12.0));
    assert_eq!(cols(400.0, NumFormat::Hex), (3, 12.0));
    assert_eq!(cols(480.0, NumFormat::Hex).0, 4, "SysNarrow1280");
    assert_eq!(cols(560.0, NumFormat::Binary).0, 1);
    assert_eq!(cols(560.0, NumFormat::Signed).0, 4, "EdgeRunBottomRegisters");
}

#[test]
fn columns_and_font_steps_follow_the_rule() {
    assert_eq!(gpr::columns(532.0, 102.0, 4.0), 4, "capped at 4");
    assert_eq!(gpr::columns(372.0, 102.0, 4.0), 3);
    assert_eq!(gpr::columns(100.0, 300.0, 4.0), 1, "at least 1");
    assert_eq!(gpr::cell_text(0x0040_0068, NumFormat::Hex), "00400068");
    assert_eq!(gpr::cell_text(0x8000_0000, NumFormat::Signed), "-2147483648");
    assert_eq!(gpr::cell_text(0x6463_6261, NumFormat::Ascii), "abcd");
    assert_eq!(gpr::cell_text(5, NumFormat::Binary).len(), gpr::nominal_chars(NumFormat::Binary));
    assert_eq!(gpr::format_label(NumFormat::Signed), "Decimal (signed)");
    assert_eq!(gpr::format_label(NumFormat::Unsigned), "Decimal (unsigned)");
}

#[test]
fn cell_states_have_their_precedence_and_tokens() {
    // add $s2, $v0, $t0 overflows: pc, $s2, $v0, $t0 are bad; $t0 also changed.
    let mut machine = machine_of("main: li $v0, 0x7fffffff\n li $t0, 1\n add $s2, $v0, $t0\n");
    machine.step();
    machine.step();
    let prev = machine.cpu;
    machine.run(100);
    let mut t = TestCtx::new();
    t.machine = machine;
    t.run.prev_cpu = prev;
    t.run.prev_cpu.set_reg(8, 0);
    t.run.prev_cpu.set_reg(9, 5);
    let mut panel = RegistersPanel::new();
    let view = panel.view(crate::theme::LIGHT, &t.cx());
    use gpr::{CellState, cell_state};
    assert_eq!(cell_state(RegKey::Special(Special::Pc), &view), CellState::Bad);
    assert_eq!(cell_state(RegKey::Gpr(8), &view), CellState::Bad, "bad wins over changed");
    assert_eq!(cell_state(RegKey::Gpr(18), &view), CellState::Bad);
    assert_eq!(cell_state(RegKey::Gpr(9), &view), CellState::Changed);
    assert_eq!(cell_state(RegKey::Gpr(0), &view), CellState::Zero);
    assert_eq!(cell_state(RegKey::Gpr(10), &view), CellState::Normal);
    assert!(view.note.starts_with("$s2 kept 0x00000000 (0): an add"), "{}", view.note);
    for p in [crate::theme::LIGHT, crate::theme::DARK, crate::theme::PHOSPHOR] {
        let look = gpr::cell_look(CellState::Changed, &p);
        assert_eq!((look.border, look.fill, look.name, look.value), (p.chg_stroke, p.chg_bg, p.chg_name, p.chg_value));
        let bad = gpr::cell_look(CellState::Bad, &p);
        assert_eq!(
            (bad.border.color, bad.border.width, bad.fill, bad.name),
            (p.error, p.chg_stroke.width, p.bad_bg, p.error)
        );
        let warn = gpr::cell_look(CellState::Warn, &p);
        assert_eq!((warn.border.color, warn.fill, warn.name), (p.warn, p.warn_line_bg, p.warn));
        assert_eq!(gpr::cell_look(CellState::Zero, &p).value, p.disabled);
    }
    // A silent division by zero: HI and LO (and what mflo read) are warnings.
    let mut machine = machine_of("main: li $s0, 0\n div $t1, $s0\n mflo $s1\n nop\n");
    for _ in 0..3 {
        machine.step();
    }
    let mut t = TestCtx::new();
    t.machine = machine;
    let view = panel.view(crate::theme::LIGHT, &t.cx());
    for key in [RegKey::Special(Special::Hi), RegKey::Special(Special::Lo), RegKey::Gpr(17)] {
        assert_eq!(cell_state(key, &view), CellState::Warn, "{key:?}");
    }
}

#[test]
fn the_header_note_follows_the_state() {
    let mut panel = RegistersPanel::new();
    let mut rig = Rig::new(Machine::new(MachineConfig::default()), ThemeChoice::Light, 1000.0, 400.0);
    rig.frames(2, gpr(&mut panel));
    assert!(rig.painted(NOTE_NO_PROGRAM), "{:?}", rig.texts);
    let mut rig = Rig::busy(ThemeChoice::Light, 1000.0, 0);
    rig.frames(2, gpr(&mut panel));
    assert!(rig.painted(NOTE_FRESH));
    rig.machine.step();
    rig.frames(2, gpr(&mut panel));
    assert!(rig.painted(NOTE_DEFAULT));
    rig.t.run.running = true;
    rig.frames(2, gpr(&mut panel));
    assert!(rig.painted(NOTE_RUNNING));
    // A narrow dock drops the last clause instead of cutting a word.
    let mut rig = Rig::busy(ThemeChoice::Light, 396.0, 2);
    rig.frames(2, gpr(&mut panel));
    assert!(rig.painted("changed last step are outlined") && !rig.painted("double-click"), "{:?}", rig.texts);
}

// ---------------------------------------------------------------- editing

#[test]
fn a_double_click_opens_the_popover_and_enter_saves_an_undoable_edit() {
    let mut rig = Rig::busy(ThemeChoice::Light, 556.0, DONE);
    let mut panel = RegistersPanel::new();
    rig.frames(2, gpr(&mut panel));
    let before = rig.machine.cpu.reg(9);
    let at = value_of(&rig, "$t1");
    rig.click(at, true, gpr(&mut panel));
    assert!(panel.editing.editing(RegKey::Gpr(9)), "the popover is open");
    assert!(rig.painted("$t1 ="), "{:?}", rig.texts);
    assert!(rig.painted("= 0x10010000 · signed 268500992 · unsigned 268500992"), "{:?}", rig.texts);
    assert!(rig.painted("Enter saves · Esc cancels · Back undoes the change"));
    rig.type_text("123", gpr(&mut panel));
    assert!(rig.painted("= 0x0000007b · signed 123 · unsigned 123"), "{:?}", rig.texts);
    rig.key(Key::Enter, gpr(&mut panel));
    assert!(!panel.editing.editing(RegKey::Gpr(9)), "Enter closes it");
    assert_eq!(rig.machine.cpu.reg(9), 123);
    assert_eq!(rig.log.entries.last().unwrap().text, "$t1 set to 0x0000007b (123).");
    assert!(rig.chrome.state_edited, "the recorded future is dropped");
    assert!(rig.actions.iter().any(|a| matches!(a, Action::Note(_, t) if t.contains("$t1"))));
    // Back undoes the edit before any instruction.
    let count = rig.machine.stats.instructions;
    assert!(rig.machine.step_back());
    assert_eq!((rig.machine.cpu.reg(9), rig.machine.stats.instructions), (before, count));
}

#[test]
fn an_invalid_value_keeps_the_popover_open_until_escape() {
    let mut rig = Rig::busy(ThemeChoice::Light, 556.0, DONE);
    let mut panel = RegistersPanel::new();
    rig.frames(2, gpr(&mut panel));
    let before = rig.machine.cpu.reg(9);
    rig.click(value_of(&rig, "$t1"), true, gpr(&mut panel));
    rig.type_text("0x1g", gpr(&mut panel));
    assert!(rig.painted("'0x1g' is not a valid hexadecimal number."), "{:?}", rig.texts);
    rig.key(Key::Enter, gpr(&mut panel));
    assert!(panel.editing.editing(RegKey::Gpr(9)), "still open");
    rig.frames(2, gpr(&mut panel));
    rig.key(Key::Escape, gpr(&mut panel));
    assert!(panel.editing.edit.is_none(), "Esc cancels");
    assert_eq!(rig.machine.cpu.reg(9), before);
    assert!(!rig.chrome.state_edited);
}

#[test]
fn clicking_away_saves_a_valid_value_or_cancels_an_invalid_one() {
    let mut rig = Rig::busy(ThemeChoice::Light, 556.0, DONE);
    let mut panel = RegistersPanel::new();
    rig.frames(2, gpr(&mut panel));
    rig.click(value_of(&rig, "$t2"), true, gpr(&mut panel));
    rig.type_text("42", gpr(&mut panel));
    let away = pos2(rig.rect.right() - 20.0, rig.rect.bottom() - 10.0);
    rig.click(away, false, gpr(&mut panel));
    assert_eq!(rig.machine.cpu.reg(10), 42);
    rig.click(value_of(&rig, "$t2"), true, gpr(&mut panel));
    rig.type_text("banana", gpr(&mut panel));
    rig.click(away, false, gpr(&mut panel));
    assert!(panel.editing.edit.is_none());
    assert_eq!(rig.machine.cpu.reg(10), 42);
    assert!(rig.painted("Edit cancelled: Could not understand 'banana'."), "{:?}", rig.texts);
}

#[test]
fn zero_and_a_running_program_cannot_be_edited() {
    let mut rig = Rig::busy(ThemeChoice::Light, 556.0, DONE);
    let mut panel = RegistersPanel::new();
    rig.frames(2, gpr(&mut panel));
    rig.click(value_of(&rig, "$zero"), true, gpr(&mut panel));
    assert!(panel.editing.edit.is_none());
    assert!(rig.painted(ZERO_IS_FIXED));
    // Running: the popover closes and a double-click says why.
    rig.click(value_of(&rig, "$t1"), true, gpr(&mut panel));
    assert!(panel.editing.edit.is_some());
    rig.t.run.running = true;
    rig.frames(1, gpr(&mut panel));
    assert!(panel.editing.edit.is_none(), "running closes the popover");
    rig.click(value_of(&rig, "$t1"), true, gpr(&mut panel));
    assert!(panel.editing.edit.is_none());
    assert!(rig.painted(PAUSE_TO_EDIT) && rig.painted(F6_PAUSES), "{:?}", rig.texts);
    // The notice goes after 6 s.
    rig.time += NOTICE_SECS + 1.0;
    rig.frames(2, gpr(&mut panel));
    assert!(!rig.painted(PAUSE_TO_EDIT));
}

/// Draw the view of `key`'s register file.
fn draw_for(panel: &mut RegistersPanel, key: RegKey) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
    move |ui, cx| match key.tab() {
        RegTab::Integer => panel.gpr_ui(ui, cx),
        RegTab::Float => panel.fpu_ui(ui, cx),
        RegTab::Cp0 => panel.cp0_ui(ui, cx),
    }
}

#[test]
fn every_kind_of_value_edits_and_steps_back() {
    let mut rig = Rig::busy(ThemeChoice::Light, 556.0, DONE);
    let mut panel = RegistersPanel::new();
    let cpu = rig.machine.cpu;
    let cases: [(RegKey, &str); 7] = [
        (RegKey::Special(Special::Lo), "0x10"),
        (RegKey::Special(Special::Pc), "0x00400008"),
        (RegKey::FprSingle(5), "2.5"),
        (RegKey::FprBits(6), "0x3f800000"),
        (RegKey::FprDouble(8), "-0.125"),
        (RegKey::Cp0(14), "0x00400004"),
        (RegKey::Gpr(9), "-1"),
    ];
    for (key, text) in cases {
        let _ = rig.frame(Vec::new(), draw_for(&mut panel, key));
        let _ = rig.frame(Vec::new(), |ui, cx| {
            let view = panel.view(crate::theme::palette(ui), cx);
            let anchor = Rect::from_min_size(pos2(40.0, 60.0), vec2(80.0, 20.0));
            panel.editing.begin(ui, &view, key, anchor, view.fmt);
            panel.editing.popover_ui(ui, cx, key.tab(), ui.max_rect());
        });
        let _ = rig.frame(vec![Event::Text(text.into())], draw_for(&mut panel, key));
        rig.key(Key::Enter, draw_for(&mut panel, key));
        assert!(panel.editing.edit.is_none(), "{key:?} saved");
    }
    let m = &rig.machine.cpu;
    assert_eq!((m.lo, m.pc, m.npc), (16, TEXT_BASE + 8, TEXT_BASE + 12));
    assert_eq!((m.f32(5), m.f32(6), m.f64(8)), (2.5, 1.0, -0.125));
    assert_eq!((m.cp0[14], m.reg(9)), (TEXT_BASE + 4, u32::MAX));
    // Seven edits, seven steps back.
    for _ in 0..7 {
        assert!(rig.machine.step_back());
    }
    let m = &rig.machine.cpu;
    assert_eq!((m.lo, m.pc, m.fpr[5], m.fpr[6]), (cpu.lo, cpu.pc, cpu.fpr[5], cpu.fpr[6]));
    assert_eq!((m.fpr[8], m.fpr[9], m.cp0[14], m.reg(9)), (cpu.fpr[8], cpu.fpr[9], cpu.cp0[14], cpu.reg(9)));
}

#[test]
fn the_keys_line_leaves_out_back_without_history() {
    let mut machine = machine_of(BUSY);
    machine.set_config(MachineConfig { history_limit: 0, ..MachineConfig::default() });
    let mut rig = Rig::new(machine, ThemeChoice::Light, 556.0, 400.0);
    let mut panel = RegistersPanel::new();
    rig.frames(2, gpr(&mut panel));
    rig.click(value_of(&rig, "$t1"), true, gpr(&mut panel));
    assert!(rig.painted("Enter saves · Esc cancels") && !rig.painted("Back undoes"), "{:?}", rig.texts);
}

#[test]
fn names_open_the_reference_and_the_menu_shows_the_stack() {
    let mut rig = Rig::busy(ThemeChoice::Light, 556.0, DONE);
    let mut panel = RegistersPanel::new();
    rig.frames(2, gpr(&mut panel));
    let name = rig.exact("$sp").unwrap().center();
    rig.click(name, false, gpr(&mut panel));
    assert!(rig.actions.contains(&Action::ShowReference(RefTarget::Register("$sp".into()))), "{:?}", rig.actions);
    rig.click_with(value_of(&rig, "$sp"), false, PointerButton::Secondary, gpr(&mut panel));
    assert!(rig.painted("Show in Stack") && rig.painted("Copy 0x"), "{:?}", rig.texts);
    let item = rig.exact("Show in Stack").unwrap().center();
    rig.click(item, false, gpr(&mut panel));
    assert!(rig.actions.contains(&Action::ShowInStack(SP_INIT)), "{:?}", rig.actions);
}

#[test]
fn the_format_dropdown_holds_the_formats_and_highlight_changes() {
    let mut rig = Rig::busy(ThemeChoice::Light, 556.0, DONE);
    let mut panel = RegistersPanel::new();
    rig.frames(2, gpr(&mut panel));
    let chip = rig.texts.iter().find(|(t, _)| t.starts_with("Hex")).map(|(_, r)| r.center());
    let chip = chip.unwrap_or_else(|| panic!("{:?}", rig.texts));
    rig.click(chip, false, gpr(&mut panel));
    assert!(rig.painted("Decimal (unsigned)") && rig.painted("Highlight changes"), "{:?}", rig.texts);
    let signed = rig.exact("Decimal (signed)").unwrap().center();
    rig.click(signed, false, gpr(&mut panel));
    assert_eq!(rig.settings.reg_format, NumFormat::Signed);
    let chip = rig.texts.iter().find(|(t, _)| t.starts_with("Decimal (signed)")).map(|(_, r)| r.center()).unwrap();
    rig.click(chip, false, gpr(&mut panel));
    let hl = rig.exact("Highlight changes").unwrap().center();
    rig.click(hl, false, gpr(&mut panel));
    assert!(!rig.settings.highlight_changes);
}

// ---------------------------------------------------------------- FPU and CP0

#[test]
fn the_fpu_toggles_pairs_stacks_when_narrow_and_flips_flags() {
    let mut rig = Rig::busy(ThemeChoice::Light, 556.0, DONE);
    let mut panel = RegistersPanel::new();
    rig.frames(2, fpu(&mut panel));
    assert_eq!(panel.fpu.columns, 2);
    assert!(rig.painted("3.1415927") && rig.painted("+Infinity") && rig.painted("(denormal)"), "{:?}", rig.texts);
    let double = rig.exact("Double (pairs)").unwrap().center();
    rig.click(double, false, fpu(&mut panel));
    assert!(rig.painted("high half of $f0"), "{:?}", rig.texts);
    assert_eq!(rig.ctx.data_mut(|d| d.get_persisted::<bool>(egui::Id::new(fpu::DOUBLE_ID))), Some(true));
    // Flags: flag 0 is set by c.eq.s; flag 1 toggles on a click while paused.
    let one = rig.exact("1").unwrap_or_else(|| panic!("{:?}", rig.texts)).center();
    rig.click(one, false, fpu(&mut panel));
    assert!(rig.machine.cpu.fcc(1));
    assert_eq!(rig.log.entries.last().unwrap().text, "FPU condition flag 1 set to 1.");
    assert!(rig.machine.step_back() && !rig.machine.cpu.fcc(1), "Back undoes a flag");
    rig.t.run.running = true;
    rig.frames(1, fpu(&mut panel));
    let two = rig.exact("2").unwrap().center();
    rig.click(two, false, fpu(&mut panel));
    assert!(!rig.machine.cpu.fcc(2), "no toggles while running");
    // One column below 420 px.
    let mut rig = Rig::busy(ThemeChoice::Light, 380.0, DONE);
    rig.frames(2, fpu(&mut panel));
    assert_eq!(panel.fpu.columns, 1);
}

#[test]
fn cause_ip_bits_are_read_only() {
    // Clicking the chips: IP0 stays as the hardware lines say, BD still toggles.
    use crate::panels::testing::paint::{Harness as PaintHarness, loaded_machine, sample_program};
    let mut h = PaintHarness::new(loaded_machine(sample_program())).with_screen_size(1000.0, 1600.0);
    h.machine.cpu.cp0[13] = 0;
    let mut panel = RegistersPanel::new();
    h.frames(3, |ui, cx| panel.cp0_ui(ui, cx));
    let chip_below = |h: &PaintHarness, name: &str| {
        let label = h.text_rect(name).unwrap_or_else(|| panic!("{name} chip shown"));
        egui::pos2(label.center().x, label.bottom() + label.height() * 0.6)
    };
    let ip0 = chip_below(&h, "IP0");
    h.click_at(ip0, false, |ui, cx| panel.cp0_ui(ui, cx));
    assert_eq!(h.machine.cpu.cp0[13], 0, "a click on IP0 has no (short-lived) effect");
    assert!(h.log.entries.is_empty());
    let bd = chip_below(&h, "BD");
    h.click_at(bd, false, |ui, cx| panel.cp0_ui(ui, cx));
    assert_eq!(h.machine.cpu.cp0[13], mips_core::cpu::cause::BD, "other bits still toggle");
    assert!(h.chrome.state_edited, "a toggle is an undoable edit");
    assert!(h.machine.step_back());
    assert_eq!(h.machine.cpu.cp0[13], 0, "Back undoes it");
}

// ---------------------------------------------------------------- hooks

#[test]
fn each_tab_shows_its_register_file_and_the_switched_view_has_the_switch() {
    let switch = ["Integer", "Floating point", "Coprocessor 0"];
    let shows_switch = |rig: &Rig| switch.iter().any(|label| rig.exact(label).is_some());
    let mut rig = Rig::busy(ThemeChoice::Light, 900.0, DONE);
    let mut panel = RegistersPanel::new();
    rig.frames(2, gpr(&mut panel));
    assert!(rig.exact("$t0").is_some() && rig.texts.iter().any(|(t, _)| t.starts_with("Hex")) && !rig.painted("$f0"));
    assert!(!shows_switch(&rig), "{:?}", rig.texts);
    rig.frames(2, fpu(&mut panel));
    assert!(rig.painted("$f0") && rig.exact("$t0").is_none(), "{:?}", rig.texts);
    assert!(!shows_switch(&rig) && !rig.painted("Decimal"), "no format choice for the FPU: {:?}", rig.texts);
    rig.frames(2, cp0v(&mut panel));
    assert!(rig.painted("Status") && rig.painted("Cause") && !rig.painted("$f0"), "{:?}", rig.texts);
    assert!(!shows_switch(&rig));
    // The tabs leave the switched view (`ui`) where it was.
    assert_eq!(panel.tab, RegTab::Integer);
    rig.frames(2, |ui, cx| panel.ui(ui, cx));
    assert!(shows_switch(&rig), "{:?}", rig.texts);
    let float = rig.exact("Floating point").unwrap().center();
    rig.click(float, false, |ui, cx| panel.ui(ui, cx));
    assert!(rig.painted("$f0") && rig.painted("Condition flags"), "{:?}", rig.texts);
    let cx = rig.t.cx();
    assert_eq!(panel.badge(Tab::Registers, &cx), None);
    assert_eq!(panel.badge(Tab::Fpu, &cx), None);
    assert_eq!(panel.badge(Tab::Cp0, &cx), cp0::badge(&cx), "CP0 delegates to cp0::badge");
}

#[test]
fn a_live_run_shows_a_snapshot_and_the_badge() {
    let mut rig = Rig::busy(ThemeChoice::Light, 556.0, DONE);
    let mut panel = RegistersPanel::new();
    rig.t.run.running = true;
    rig.t.run_view.live = true;
    rig.t.run_view.snapshot_gen = 1;
    rig.frames(2, gpr(&mut panel));
    assert!(rig.painted("10010000"));
    // The machine runs on; the view keeps the snapshot until the generation changes.
    rig.machine.cpu.set_reg(9, 0x1234_5678);
    rig.frames(2, gpr(&mut panel));
    assert!(!rig.painted("12345678") && rig.painted("10010000"));
    rig.t.run_view.snapshot_gen = 2;
    rig.frames(2, gpr(&mut panel));
    assert!(rig.painted("12345678"));
    // The tab bar says so.
    rig.frames(1, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(rig.painted("live snapshot"), "{:?}", rig.texts);
    rig.t.run_view.live = false;
    rig.frames(1, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(!rig.painted("live snapshot"));
}

// ---------------------------------------------------------------- themes and glyphs

/// Draw `draw` a few frames and audit the last one.
fn audited(rig: &mut Rig, mut draw: impl FnMut(&mut Ui, &mut PanelCtx)) -> egui::FullOutput {
    rig.frames(2, &mut draw);
    let output = rig.frame(Vec::new(), &mut draw);
    assert_readable(&rig.ctx, &output);
    output
}

/// Whether some shape of `output` is a rect filled with `fill`.
fn filled_with(output: &egui::FullOutput, fill: egui::Color32) -> bool {
    fn walk(shape: &egui::Shape, fill: egui::Color32) -> bool {
        match shape {
            egui::Shape::Rect(r) => r.fill == fill,
            egui::Shape::Vec(shapes) => shapes.iter().any(|s| walk(s, fill)),
            _ => false,
        }
    }
    output.shapes.iter().any(|c| walk(&c.shape, fill))
}

#[test]
fn every_view_is_readable_in_three_themes() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        // Changed cells, FPU specials, changed FPU rows, both modes, CP0.
        let mut rig = Rig::busy(theme, 556.0, DONE);
        let mut panel = RegistersPanel::new();
        audited(&mut rig, gpr(&mut panel));
        // $f0 (a plain value), $f1 (+Infinity, `warn`) and $f4 (a denormal)
        // changed in the last step: hi_bg rows, in both modes.
        let hi_bg = crate::theme::palette_ctx(&rig.ctx).hi_bg;
        for r in [0, 1, 4] {
            rig.t.run.prev_cpu.fpr[r] ^= 0x10;
        }
        let output = audited(&mut rig, fpu(&mut panel));
        assert!(filled_with(&output, hi_bg), "{theme:?}: changed FPU rows are drawn on hi_bg");
        rig.ctx.data_mut(|d| d.insert_persisted(egui::Id::new(fpu::DOUBLE_ID), true));
        let output = audited(&mut rig, fpu(&mut panel));
        assert!(filled_with(&output, hi_bg), "{theme:?}: changed pairs are drawn on hi_bg");
        audited(&mut rig, cp0v(&mut panel));
        // The popover, valid and invalid.
        rig.frames(2, gpr(&mut panel));
        rig.click(value_of(&rig, "$t1"), true, gpr(&mut panel));
        audited(&mut rig, gpr(&mut panel));
        rig.type_text("0x1g", gpr(&mut panel));
        audited(&mut rig, gpr(&mut panel));
        rig.key(Key::Escape, gpr(&mut panel));
        // The running notice and the live badge.
        rig.t.run.running = true;
        rig.t.run_view.live = true;
        rig.click(value_of(&rig, "$t1"), true, gpr(&mut panel));
        audited(&mut rig, gpr(&mut panel));
        audited(&mut rig, |ui, cx| panel.tab_bar_accessory(ui, cx));
        // Bad cells after an overflow, warn cells after a silent division by zero.
        let mut m = machine_of("main: li $v0, 0x7fffffff\n li $t0, 1\n add $s2, $v0, $t0\n");
        m.run(100);
        let mut rig = Rig::new(m, theme, 556.0, 400.0);
        audited(&mut rig, gpr(&mut panel));
        let mut m = machine_of("main: li $s0, 0\n div $t1, $s0\n mflo $s1\n nop\n");
        for _ in 0..3 {
            m.step();
        }
        let mut rig = Rig::new(m, theme, 556.0, 400.0);
        audited(&mut rig, gpr(&mut panel));
        assert!(rig.painted("div by $s0 = 0 left HI and LO as they were"), "{:?}", rig.texts);
    }
}

#[test]
fn every_glyph_of_the_views_renders() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    let mut sans: Vec<String> = [
        NOTE_NO_PROGRAM,
        explain::NOTE_STEPPING_OVER,
        NOTE_RUNNING,
        explain::NOTE_IN_HANDLER,
        NOTE_FRESH,
        NOTE_DEFAULT,
        fpu::FPU_NOTE,
        LIVE_SNAPSHOT,
        LIVE_SNAPSHOT_TIP,
        PAUSE_TO_EDIT,
        ZERO_IS_FIXED,
        popover::keys_hint(true),
        "Condition flags",
        "Double (pairs)",
        "0 ✓",
        "$s0 = 0 is the divisor · the break ran before div, so HI/LO are untouched",
        "Edit cancelled: x",
    ]
    .map(String::from)
    .to_vec();
    sans.extend(NumFormat::ALL.map(|f| gpr::format_label(f).to_string()));
    let k = popover::EditKind::Int(NumFormat::Hex);
    sans.push(popover::preview(k, 42));
    sans.push(popover::preview(popover::EditKind::Double, 2.5f64.to_bits()));
    let mono = [fpu::high_half_text(13), fpu::single_text(0x7fc0_0000).text, "$t1 =".to_string()];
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
}

#[test]
fn an_exit_has_no_register_context() {
    let mut m = machine_of("main: li $v0, 10\n syscall\n");
    m.run(100);
    assert!(matches!(m.status, Status::Halted(_)));
    assert_eq!(explain::reg_context(&m, true), RegContext::default());
}
