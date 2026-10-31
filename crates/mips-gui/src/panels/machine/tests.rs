//! Machine tab tests: the panel drawn headless (lead, boxes, write-back,
//! alert, segments, bus, top strip), clicks on parts and links, the narrow
//! strip, the compact height, three themes with the readability audit, and
//! the glyphs of its strings.

use super::*;
use crate::panels::testing::audit;
use crate::panels::testing::paint::Harness;
use crate::run_loop::RunLoop;
use crate::run_state::{Phase, RunView, classify};
use crate::settings::{Settings, ThemeChoice};
use mips_core::{AsmOptions, MachineConfig, Status};
use std::sync::Arc;
use std::time::Instant;

const PUSH_LOAD: &str = "main:   addiu $sp, $sp, -8
        li    $t0, 2
        sw    $t0, 0($sp)
        lw    $a0, 0($sp)
        li    $v0, 10
        syscall
";

const BAD_PUSH: &str = "main:   addi $sp, $sp, -6
        sw   $ra, 4($sp)
        li   $v0, 10
        syscall
";

/// A machine with `src` loaded and stepped until `done`.
fn machine(src: &str, done: impl Fn(&Machine) -> bool) -> Machine {
    let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
    let mut m = Machine::new(MachineConfig::default());
    m.load(Arc::new(program));
    for _ in 0..1_000 {
        if done(&m) {
            break;
        }
        m.step();
    }
    assert!(done(&m), "state not reached");
    m
}

/// The load of PUSH_LOAD is next.
fn at_load() -> Machine {
    machine(PUSH_LOAD, |m| m.stats.instructions == 3)
}

/// BAD_PUSH stopped by its misaligned store.
fn faulted() -> Machine {
    machine(BAD_PUSH, |m| matches!(m.status, Status::Halted(_)))
}

/// `jr $ra` with `$ra` = 0.
fn bad_jump() -> Machine {
    machine("main: jr $ra\n", |m| matches!(m.status, Status::Halted(_)))
}

/// A harness of `width` × `height` with the situation classified as the shell does.
fn harness(m: Machine, width: f32, height: f32) -> Harness {
    let mut h = Harness::new(m).with_screen_size(width, height);
    h.t.run_view.situation = classify(&h.t.machine, &RunView::default(), &RunLoop::default(), Instant::now());
    h
}

fn draw(h: &mut Harness, panel: &mut MachinePanel) -> String {
    h.frames(2, |ui, cx| panel.ui(ui, cx))
}

#[test]
fn the_next_load_draws_its_path_loop_segments_and_bus() {
    let mut h = harness(at_load(), 560.0, 294.0);
    let mut panel = MachinePanel::new();
    let text = draw(&mut h, &mut panel);
    for needle in ["Next: ", "lw $a0, 0($sp)", "the parts it uses light up", "PC", "…000c", "Instr", "8fa40000"] {
        assert!(text.contains(needle), "{needle:?} in {text}");
    }
    for needle in ["Regs", "$sp", "ALU", "+0", "Data mem", "write back $a0", ".text", "free", "MMIO"] {
        assert!(text.contains(needle), "{needle:?} in {text}");
    }
    assert!(text.contains("Bus: address 7fffeff4 (stack)") && text.contains(model::HOVER_HINT), "{text}");
    assert!(!text.contains("Store blocked"), "no alert: {text}");
    // The lead's instruction is mono, in ink; the rest of the lead is muted.
    let p = crate::theme::palette_ctx(&h.ctx);
    assert!(h.colored.iter().any(|(t, c)| t.contains("lw $a0") && *c == p.ink), "{:?}", h.colored);
}

#[test]
fn clicking_a_part_opens_its_reference_topic() {
    let mut h = harness(at_load(), 560.0, 294.0);
    let mut panel = MachinePanel::new();
    draw(&mut h, &mut panel);
    for (needle, topic) in
        [("8fa40000", "instruction-formats"), ("Regs", "registers-and-conventions"), ("free", "memory-layout")]
    {
        h.actions.clear();
        h.click_text(needle, false, |ui, cx| panel.ui(ui, cx));
        assert!(
            h.actions.contains(&Action::ShowReference(RefTarget::Topic(topic.to_string()))),
            "{needle}: {:?}",
            h.actions
        );
    }
}

#[test]
fn a_fault_shows_the_strip_the_alert_and_the_blocked_bus() {
    let mut h = harness(faulted(), 560.0, 294.0);
    let mut panel = MachinePanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains(story::MEM_FAULT_STRIP), "the strip under the tabs: {text}");
    assert!(text.contains("Faulted: ") && text.contains("sw $ra, 4($sp)"), "{text}");
    assert!(text.contains("Store blocked: 0x7fffeffa is not word-aligned."), "{text}");
    assert!(text.contains(model::BUS_BLOCKED), "{text}");
    let p = crate::theme::palette_ctx(&h.ctx);
    assert!(h.colored.iter().any(|(t, c)| t.contains("sw $ra") && *c == p.error), "the faulting instruction is red");
}

#[test]
fn below_280_px_the_alert_is_a_chip_and_the_hint_goes() {
    // The 1280 board: a 256 px dock, 36 px of it the tab bar.
    let mut h = harness(bad_jump(), 480.0, 220.0);
    let mut panel = MachinePanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("Fetching from address 0 raised AdEL"), "the chip: {text}");
    assert!(!text.contains("End with li $v0, 10"), "the full alert is the chip's tooltip: {text}");
    assert!(!text.contains(model::HOVER_HINT), "{text}");
    assert!(text.contains("Last jump: jr $ra at 0x00400000"), "{text}");
    // At the 330 px board the alert is in full.
    let mut h = harness(bad_jump(), 560.0, 294.0);
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("End with li $v0, 10 / syscall."), "{text}");
    assert!(text.contains(model::HOVER_HINT), "{text}");
}

#[test]
fn a_narrow_dock_keeps_the_bus_and_drops_the_hint() {
    let mut h = harness(at_load(), 380.0, 294.0);
    let mut panel = MachinePanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("Bus: address 7fffeff4 (stack)") && text.contains("data 2"), "the bus in full: {text}");
    assert!(!text.contains(model::HOVER_HINT), "{text}");
}

#[test]
fn the_chip_title_is_the_first_clause() {
    assert_eq!(alert_title("Store blocked: 0x7fffeffa is not word-aligned. Nothing was written."), "Store blocked");
    assert_eq!(
        alert_title("jr $ra jumped to 0x10010004 — $ra held a data address. Running it fails."),
        "jr $ra jumped to 0x10010004"
    );
    assert_eq!(
        alert_title("Fetching from address 0 raised AdEL — it’s below .text."),
        "Fetching from address 0 raised AdEL"
    );
}

#[test]
fn the_tab_bar_link_pops_the_tab_out() {
    let mut h = harness(at_load(), 300.0, 40.0);
    let mut panel = MachinePanel::new();
    let text = h.frames(2, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(text.contains("Machine stage"), "{text}");
    h.click_text("Machine stage", false, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(h.actions.contains(&Action::PopOut(Tab::Machine)), "{:?}", h.actions);
}

#[test]
fn the_narrow_strip_shows_the_next_instruction_and_a_mini_path() {
    let mut h = harness(at_load(), 400.0, 120.0);
    let mut panel = MachinePanel::new();
    let text = h.frames(2, |ui, cx| panel.strip(ui, cx));
    for needle in ["Next: ", "lw $a0, 0($sp)", "Machine", "PC", "Instr", "Regs", "ALU", "Mem", "2"] {
        assert!(text.contains(needle), "{needle:?} in {text}");
    }
    assert!(!text.contains("the parts it uses light up"), "one line, no tail: {text}");
    h.click_text("Machine", false, |ui, cx| panel.strip(ui, cx));
    assert!(h.actions.contains(&Action::Focus(Tab::Machine)), "{:?}", h.actions);
}

#[test]
fn the_model_is_cached_per_snapshot_while_live() {
    let mut h = harness(at_load(), 560.0, 294.0);
    let mut panel = MachinePanel::new();
    h.t.run_view.live = true;
    h.t.run_view.situation.phase = Phase::Running { goal: None, sleeping: None };
    draw(&mut h, &mut panel);
    let first = panel.cache.as_ref().map(|(_, m)| m.inst.clone());
    assert_eq!(first.as_deref(), Some("lw $a0, 0($sp)"));
    // The machine moves on, but the snapshot generation did not change.
    h.t.machine.step();
    draw(&mut h, &mut panel);
    assert_eq!(panel.cache.as_ref().map(|(_, m)| m.inst.clone()), first, "same snapshot");
    h.t.run_view.snapshot_gen += 1;
    draw(&mut h, &mut panel);
    assert_eq!(panel.cache.as_ref().map(|(_, m)| m.inst.as_str()), Some("li $v0, 10"), "new snapshot");
    // While paused, every step shows at once.
    h.t.run_view.live = false;
    h.t.run_view.situation.phase = Phase::Paused;
    h.t.machine.step();
    draw(&mut h, &mut panel);
    assert_eq!(panel.cache.as_ref().map(|(_, m)| m.inst.as_str()), Some("syscall"));
}

#[test]
fn without_a_program_it_says_how_to_get_one() {
    let mut h = harness(Machine::new(MachineConfig::default()), 560.0, 294.0);
    let mut panel = MachinePanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains(model::IDLE_LEAD), "{text}");
}

/// Draw `machine` at `width` × `height` in each theme and audit the last frame.
fn audit_three_themes(machine: impl Fn() -> Machine, width: f32, height: f32, strip: bool) {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = harness(machine(), width, height);
        let defaults = Settings::default();
        crate::appearance::apply(
            &h.ctx,
            crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
        );
        let mut panel = MachinePanel::new();
        let mut paint = |ui: &mut Ui, cx: &mut PanelCtx| {
            if strip {
                panel.strip(ui, cx);
            } else {
                panel.ui(ui, cx);
            }
        };
        h.frames(2, &mut paint);
        let ctx = h.ctx.clone();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height))),
                ..Default::default()
            },
            |ui| {
                let mut cx = h.t.cx();
                paint(ui, &mut cx);
            },
        );
        out.textures_delta.clear();
        audit::assert_readable(&h.ctx, &out);
    }
}

#[test]
fn every_presentation_reads_in_three_themes_at_both_heights() {
    let into_data = || {
        machine(".data\nx: .word 0, -1\n.text\nmain: la $ra, x\naddiu $ra, $ra, 4\njr $ra\n", |m| {
            m.cpu.pc == mips_core::layout::DATA_BASE + 4
        })
    };
    let halted = || machine("main: li $v0, 10\nsyscall\n", |m| matches!(m.status, Status::Halted(_)));
    let cases: [&dyn Fn() -> Machine; 5] = [&at_load, &faulted, &bad_jump, &into_data, &halted];
    for case in cases {
        audit_three_themes(case, 560.0, 294.0, false);
        audit_three_themes(case, 480.0, 220.0, false);
    }
    audit_three_themes(at_load, 400.0, 100.0, true);
    audit_three_themes(faulted, 400.0, 100.0, true);
}

/// The running snapshot (the strip under the tabs) reads in three themes.
#[test]
fn the_running_snapshot_reads_in_three_themes() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = harness(at_load(), 560.0, 294.0);
        let defaults = Settings::default();
        crate::appearance::apply(
            &h.ctx,
            crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
        );
        h.t.run_view.live = true;
        h.t.run_view.situation.phase = Phase::Running { goal: None, sleeping: None };
        let mut panel = MachinePanel::new();
        let text = draw(&mut h, &mut panel);
        assert!(text.contains("Snapshot: ") && text.contains("this is a snapshot"), "{text}");
        let ctx = h.ctx.clone();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(560.0, 294.0))),
                ..Default::default()
            },
            |ui| {
                let mut cx = h.t.cx();
                panel.ui(ui, &mut cx);
            },
        );
        out.textures_delta.clear();
        audit::assert_readable(&h.ctx, &out);
    }
}

#[test]
fn the_painted_glyphs_are_in_the_fonts() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    // Every literal non-ASCII character of this package's strings, minus the
    // ones `wb::icons` paints (→ ← ✕ ↺ ⤢ ▸ ⚠).
    let typed = "… — · ’ – − × ÷";
    for (mono, weight) in [
        (false, Weight::Regular),
        (false, Weight::Medium),
        (false, Weight::SemiBold),
        (false, Weight::Bold),
        (true, Weight::Regular),
        (true, Weight::SemiBold),
    ] {
        let family = text::family(&ctx, mono, weight);
        let missing = text::missing_glyphs(&ctx, &family, typed);
        assert!(missing.is_empty(), "{family:?} lacks {missing:?}");
    }
    for c in ['→', '←', '✕', '↺', '⤢', '▸', '⚠'] {
        assert!(icons::glyph_icon(c).is_some(), "{c} is painted");
    }
}

/// R54: the bracket starts at 30 % of the path row (the boards' `margin: 0 6% 0 30%`),
/// ends 6 % short of the row when the last box is active, else at the centre of
/// the last active box; a `jal` (last active box left of Regs) joins the centres.
#[test]
fn the_write_back_bracket_follows_the_board_margins() {
    let row = Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 40.0));
    let rects: Vec<Rect> = (0..5).map(|i| Rect::from_min_size(pos2(i as f32 * 104.0, 0.0), vec2(84.0, 40.0))).collect();
    let (l, r) = write_back_span(row, &rects, 2, 4);
    assert_eq!((l, r), (150.0, 470.0), "lw: 30 % to 94 %");
    let (l, r) = write_back_span(row, &rects, 2, 3);
    assert_eq!((l, r), (150.0, rects[3].center().x), "addi: to the ALU's centre");
    let (l, r) = write_back_span(row, &rects, 2, 0);
    assert_eq!((l, r), (rects[0].center().x, rects[2].center().x), "jal: PC to Regs");
}

/// R54: popped out (a floating window), the boxes keep 120 px and the view
/// scrolls sideways; docked, the same width shrinks the boxes.
#[test]
fn the_popped_out_view_keeps_its_boxes_at_120_px() {
    let mut h = harness(at_load(), 900.0, 600.0);
    let mut panel = MachinePanel::new();
    let ctx = h.ctx.clone();
    let mut min_w = 0.0;
    for floating in [true, false] {
        for _ in 0..2 {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 600.0))),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let mut cx = h.t.cx();
                min_w = popped_min_width(ui);
                if floating {
                    egui::Window::new("machine").fixed_size(vec2(400.0, 300.0)).show(ui.ctx(), |ui| {
                        panel.ui(ui, &mut cx);
                    });
                } else {
                    ui.scope_builder(
                        UiBuilder::new().max_rect(Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 300.0))),
                        |ui| {
                            panel.ui(ui, &mut cx);
                        },
                    );
                }
            });
            out.textures_delta.clear();
        }
        let shown = panel.shown.expect("drawn").width();
        if floating {
            assert!(shown >= min_w - 0.5, "popped: {shown} ≥ {min_w}");
            assert!(min_w > 600.0, "five 120 px boxes: {min_w}");
        } else {
            assert!(shown <= 400.0, "docked: {shown}");
        }
    }
}

/// R87 (replaces R67's band test): the segment strip sits at the bottom of
/// the tab, just over the bus line (RC §7.1 item 5, the boards'
/// `margin-top: auto`); in a tall dock the free room is between the path and
/// its write-back loop and the strip.
#[test]
fn the_segments_sit_at_the_bottom_of_the_tab() {
    let mut bands = Vec::new();
    for height in [300.0, 520.0] {
        let mut h = harness(at_load(), 556.0, height);
        let mut panel = MachinePanel::new();
        draw(&mut h, &mut panel);
        let caption = h.text_rect("write back").expect("the write-back caption");
        let seg = h.exact_text_rect(".text").expect("the .text segment");
        let bus = h.text_rect("Bus:").expect("the bus line");
        assert!(bus.top() > seg.bottom(), "the bus line stays under the segments");
        assert!(bus.top() - seg.bottom() < 30.0, "{height}: the segments sit right over the bus line");
        assert!(height - bus.bottom() < 40.0, "{height}: the bus line is at the bottom ({})", bus.bottom());
        bands.push(seg.top() - caption.bottom());
    }
    assert!(bands[1] > bands[0] + 200.0, "the taller dock's free room is above the strip: {bands:?}");
}
