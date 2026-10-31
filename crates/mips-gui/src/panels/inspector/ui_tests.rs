//! Inspector tests for the RC §7.4 layout: the strip under the tab bar in
//! every mode, the card in its normal, running, faulted and pinned states,
//! the playground's decimal words, 33-bit message, RI box and interpretation
//! grid, the converter, the tab-bar link, three themes with the readability
//! audit, and the glyphs of its strings.

use super::*;
use crate::panels::testing::audit;
use crate::panels::testing::paint::Harness;
use crate::run_loop::RunLoop;
use crate::run_state::{RunView, classify};
use crate::settings::{Settings, ThemeChoice};
use crate::wb::text::{self as wtext};
use eframe::egui::{Rect, vec2};
use mips_core::{AsmOptions, MachineConfig};
use std::sync::Arc;
use std::time::Instant;

const PUSH_LOAD: &str = "main:   addiu $sp, $sp, -8
        li    $t0, 2
        sw    $t0, 0($sp)
        lw    $a0, 0($sp)
        slti  $t0, $a0, 2
        li    $v0, 10
        syscall
";

const BAD_PUSH: &str = "main:   addi $sp, $sp, -6
        sw   $ra, 4($sp)
        li   $v0, 10
        syscall
";

/// `src` loaded and stepped until `done`.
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

fn at_load() -> Machine {
    machine(PUSH_LOAD, |m| m.stats.instructions == 3)
}

fn faulted() -> Machine {
    machine(BAD_PUSH, |m| matches!(m.status, Status::Halted(_)))
}

/// A harness of `width` × `height` with the situation classified as the shell does.
fn harness(m: Machine, width: f32, height: f32) -> Harness {
    let mut h = Harness::new(m).with_screen_size(width, height);
    h.t.run_view.situation = classify(&h.t.machine, &RunView::default(), &RunLoop::default(), Instant::now());
    h
}

fn draw(h: &mut Harness, panel: &mut InspectorPanel) -> String {
    h.frames(3, |ui, cx| panel.ui(ui, cx))
}

#[test]
fn the_card_of_the_next_load() {
    let mut h = harness(at_load(), 560.0, 294.0);
    let mut panel = InspectorPanel::new();
    let text = draw(&mut h, &mut panel);
    for needle in [
        "Instruction",
        "Decoder playground",
        "Number converter",
        "Follow PC",
        "lw $a0, 0($sp)",
        "0x0040000c · main+12 · I-type · Load",
        "100011",
        "op lw",
        "rs $sp",
        "rt $a0",
        "offset 0",
        "memory[$sp + 0] = memory[0x7fffeff4] = 2",
        "Load word. Address must be a multiple of 4, or the CPU raises AdEL.",
        "Go to source",
        "Show in memory",
        "Reference: lw",
        "Show in listing",
        "0x8fa40000",
    ] {
        assert!(text.contains(needle), "{needle:?} in {text}");
    }
    // R67: the word stays on the links row (only the word when `machine code` would wrap it).
    let word = h.text_rect("0x8fa40000").expect("the machine code");
    let link = h.exact_text_rect("Show in listing").expect("the last link");
    assert!((word.center().y - link.center().y).abs() < 4.0, "{word:?} beside {link:?}");
    assert!(word.right() <= 560.0, "{word:?}");
    // Docked: the sections below start closed.
    assert!(text.contains("Encoding") && !text.contains("How the 32 bits are split"), "{text}");
    let p = crate::theme::palette_ctx(&h.ctx);
    assert!(h.colored.iter().any(|(t, c)| t == "lw $a0, 0($sp)" && *c == p.accent), "{:?}", h.colored);
}

#[test]
fn running_faulted_and_pinned_cards() {
    // Running at max speed: a snapshot.
    let mut h = harness(at_load(), 560.0, 294.0);
    h.t.run_view.live = true;
    h.t.run_view.situation.phase = Phase::Running { goal: None, sleeping: None };
    let mut panel = InspectorPanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("I-type · Load · snapshot"), "{text}");
    assert!(text.contains("Following the PC while running at max speed shows a snapshot 4× a second."), "{text}");
    assert!(text.contains("this is a snapshot"), "the strip under the tab bar: {text}");

    // Stopped by a misaligned store.
    let mut h = harness(faulted(), 560.0, 294.0);
    let mut panel = InspectorPanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("I-type · Store · faulted"), "{text}");
    assert!(text.contains("memory[0x7fffeff6 + 4] = memory[0x7fffeffa]"), "{text}");
    assert!(
        text.contains("Store word needs an aligned address, so the CPU raised AdES (ExcCode 5) and wrote nothing."),
        "{text}"
    );
    let p = crate::theme::palette_ctx(&h.ctx);
    assert!(h.colored.iter().any(|(t, c)| t == "sw $ra, 4($sp)" && *c == p.error), "{:?}", h.colored);

    // Pinned to another instruction.
    let mut h = harness(at_load(), 560.0, 294.0);
    let first = h.machine.program.clone().unwrap().text[0].addr;
    h.nav.inspect_addr = Some(first);
    let mut panel = InspectorPanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains(" · pinned"), "{text}");
    assert!(text.contains("Follow PC is off, so this keeps showing the addiu you picked."), "{text}");
}

#[test]
fn the_strip_under_the_tabs_shows_in_every_mode() {
    let mut h = harness(faulted(), 560.0, 294.0);
    let mut panel = InspectorPanel::new();
    for mode in [Mode::Instruction, Mode::Playground, Mode::Converter] {
        panel.mode = mode;
        let text = draw(&mut h, &mut panel);
        assert!(text.contains(story::MEM_FAULT_STRIP), "{mode:?}: {text}");
    }
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("works without a program"), "{text}");
}

#[test]
fn the_playground_reads_decimal_and_explains_invalid_words() {
    let mut h = harness(Machine::new(MachineConfig::default()), 560.0, 600.0);
    let mut panel = InspectorPanel::new();
    panel.mode = Mode::Playground;
    let text = draw(&mut h, &mut panel);
    for needle in ["DECODE", "Word", "at address", "targets use this address", "ASSEMBLE", "main = 0x00400000"] {
        assert!(text.contains(needle), "{needle:?} in {text}");
    }
    assert!(text.contains("Decode this word above") && text.contains("addi $t0, $t0, 1"), "{text}");
    // A decimal word.
    panel.playground.hex_input = "12".into();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("0x0000000c  =  0000 0000 0000 0000 0000 0000 0000 1100"), "{text}");
    // One bit too many.
    panel.playground.hex_input = "0x1fc000000".into();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("Only 32 bits fit — that’s 33. Did you mean 0xfc000000?"), "{text}");
    // Not an instruction: the RI box, the opcode box and the interpretation grid.
    panel.playground.hex_input = "0xfc000000".into();
    let text = draw(&mut h, &mut panel);
    for needle in [
        "Not a MIPS32 instruction. Opcode 111111 is unused",
        "hex, decimal or binary",
        "op ?",
        "fields can’t be named without a valid opcode",
        "signed int",
        "-67,108,864",
        "4,227,858,432",
        "-2.658456e36",
        "ü NUL NUL NUL",
    ] {
        assert!(text.contains(needle), "{needle:?} in {text}");
    }
    // Decode this word above copies an assembled word into the decoder.
    panel.playground.hex_input = "0".into();
    draw(&mut h, &mut panel);
    h.click_text("Decode this word above", false, |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.playground.hex_input, "0x21080001");
}

#[test]
fn the_converter_shows_the_single_precision_fields() {
    let mut h = harness(Machine::new(MachineConfig::default()), 560.0, 900.0);
    let mut panel = InspectorPanel::new();
    panel.mode = Mode::Converter;
    let text = draw(&mut h, &mut panel);
    for needle in [
        "Value",
        "read as",
        "Auto: a point or e",
        "IEEE-754 single precision (32 bits) · .float, lwc1, add.s · bias 127",
        "exponent",
        "fraction",
        "01111011 = 123",
        "123 - 127 = -4",
        "Stored value, exactly: 0.100000001490116119384765625",
        "0.1 cannot be stored exactly as a float",
        "IEEE-754 double precision (64 bits) · 0x3fb999999999999a · scroll",
    ] {
        assert!(text.contains(needle), "{needle:?} in {text}");
    }
}

#[test]
fn the_find_button_opens_the_address_box() {
    let mut h = harness(at_load(), 560.0, 294.0);
    let mut panel = InspectorPanel::new();
    draw(&mut h, &mut panel);
    let find = panel.nav_rects[2].center();
    h.click_at(find, false, |ui, cx| panel.ui(ui, cx));
    assert!(panel.addr_open);
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("Address or label, then Enter"), "{text}");
}

#[test]
fn the_tab_bar_link_pops_the_tab_out() {
    let mut h = harness(at_load(), 300.0, 40.0);
    let mut panel = InspectorPanel::new();
    let text = h.frames(2, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(text.contains("Pop out"), "{text}");
    h.click_text("Pop out", false, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(h.actions.contains(&Action::PopOut(Tab::Inspector)), "{:?}", h.actions);
}

/// Draw `machine` in `mode` at `width` × `height` in each theme and audit the last frame.
fn audit_three_themes(machine: impl Fn() -> Machine, mode: Mode, word: &str, width: f32, height: f32) {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = harness(machine(), width, height);
        let defaults = Settings::default();
        crate::appearance::apply(
            &h.ctx,
            crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
        );
        let mut panel = InspectorPanel::new();
        panel.mode = mode;
        panel.playground.hex_input = word.to_string();
        h.frames(3, |ui, cx| panel.ui(ui, cx));
        let ctx = h.ctx.clone();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height))),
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

/// In Phosphor (monospace everywhere) the docked mode row is too narrow for
/// the full segment labels and ◀ ▶ ⌕ + Follow PC: the labels shorten
/// (`Decoder`, `Converter`) so the row stays one line, and nothing covers them (R67).
#[test]
fn the_mode_row_never_overlaps_in_phosphor() {
    for theme in [ThemeChoice::Light, ThemeChoice::Phosphor] {
        let mut h = harness(at_load(), 560.0, 294.0);
        let defaults = Settings::default();
        crate::appearance::apply(
            &h.ctx,
            crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
        );
        let mut panel = InspectorPanel::new();
        draw(&mut h, &mut panel);
        // Phosphor's wider text shortens the labels so the row stays one line (R67).
        let seg = h
            .exact_text_rect("Number converter")
            .or_else(|| h.exact_text_rect("Converter"))
            .expect("the converter segment");
        let follow = h.exact_text_rect("Follow PC").expect("Follow PC");
        for r in panel.nav_rects.iter().chain([&follow]) {
            assert!(!r.intersects(seg), "{theme:?}: {r:?} covers the segment {seg:?}");
            assert!(r.right() <= 560.0 + 0.5, "{theme:?}: {r:?} past the edge");
        }
        assert!((follow.center().y - seg.center().y).abs() < 4.0, "{theme:?}: one line");
        assert_eq!(
            h.exact_text_rect("Number converter").is_some(),
            theme == ThemeChoice::Light,
            "full labels in Light"
        );
        // Playground: the caption is cut, never drawn over the segments.
        panel.mode = Mode::Playground;
        panel.playground.asm_input = "blt $a0, $t0, main".to_string();
        h = h.with_screen_size(560.0, 600.0);
        draw(&mut h, &mut panel);
        let seg = h
            .exact_text_rect("Number converter")
            .or_else(|| h.exact_text_rect("Converter"))
            .expect("the converter segment");
        if let Some(r) = h.text_rect("works without") {
            assert!(!r.intersects(seg), "{theme:?}: caption {r:?} covers {seg:?}");
        }
        // The assembled word's text stops before its Decode button.
        let slt = h.text_rect("slt $at").expect("the first expanded word");
        let button = h.text_rect("Decode this word above").expect("its button");
        assert!(slt.right() <= button.left(), "{theme:?}: {slt:?} runs into {button:?}");
    }
}

#[test]
fn every_mode_reads_in_three_themes() {
    let invalid = || {
        let mut m = at_load();
        let pc = m.cpu.pc;
        m.mem.poke_u32(pc, 0xfc00_0000);
        m
    };
    let none = || Machine::new(MachineConfig::default());
    audit_three_themes(at_load, Mode::Instruction, "", 560.0, 294.0);
    audit_three_themes(at_load, Mode::Instruction, "", 900.0, 1400.0);
    audit_three_themes(faulted, Mode::Instruction, "", 560.0, 294.0);
    audit_three_themes(invalid, Mode::Instruction, "", 560.0, 400.0);
    audit_three_themes(none, Mode::Playground, "0x0c100010", 560.0, 400.0);
    audit_three_themes(none, Mode::Playground, "0xfc000000", 560.0, 400.0);
    audit_three_themes(none, Mode::Converter, "", 560.0, 900.0);
}

#[test]
fn the_painted_glyphs_are_in_the_fonts() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    // Every literal non-ASCII character of the Inspector's strings, minus the
    // ones `wb::icons` paints (← → ✕ ↓ ◀ ▶ ⌕ ⤢ ▸ ▾).
    let typed = "· — ’ … × ü";
    for (mono, weight) in [
        (false, Weight::Regular),
        (false, Weight::SemiBold),
        (false, Weight::Bold),
        (true, Weight::Regular),
        (true, Weight::SemiBold),
    ] {
        let family = wtext::family(&ctx, mono, weight);
        let missing = wtext::missing_glyphs(&ctx, &family, typed);
        assert!(missing.is_empty(), "{family:?} lacks {missing:?}");
    }
    for c in ['←', '→', '✕', '↓', '◀', '▶', '⌕', '⤢', '▸', '▾'] {
        assert!(crate::wb::icons::glyph_icon(c).is_some(), "{c} is painted");
    }
}

/// The 1024 merged dock (400 px): the open Encoding section wraps its
/// values inside the tab instead of running past its right edge.
#[test]
fn the_open_sections_fit_a_400_px_dock() {
    let mut h = harness(at_load(), 400.0, 560.0);
    let mut panel = InspectorPanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("Binary") && text.contains("As a number"), "the sections are open: {text}");
    for needle in ["1000 1111 1010", "where the PC points", "unsigned"] {
        let r = h.text_rect(needle).unwrap_or_else(|| panic!("{needle:?} in {text}"));
        assert!(r.right() <= 400.5, "{needle:?} runs past the edge: {r:?}");
    }
}

/// The mode labels shorten only when that keeps the row on one line: in the
/// 400 px merged dock (Light) the controls go to their own line anyway, so
/// the full labels stay; in Phosphor at 560 the short labels stay in every
/// mode, so switching modes never relabels the segments (R67).
#[test]
fn the_mode_labels_shorten_only_when_it_helps() {
    let mut h = harness(at_load(), 400.0, 560.0);
    let mut panel = InspectorPanel::new();
    draw(&mut h, &mut panel);
    let seg = h.exact_text_rect("Decoder playground").expect("the full label at 400 px");
    let follow = h.exact_text_rect("Follow PC").expect("Follow PC");
    assert!(follow.top() > seg.bottom(), "the controls on their own line: {follow:?} under {seg:?}");

    let mut h = harness(at_load(), 560.0, 294.0);
    let defaults = Settings::default();
    crate::appearance::apply(
        &h.ctx,
        crate::appearance::StyleKey {
            theme: ThemeChoice::Phosphor,
            body: defaults.font_size,
            mono: defaults.code_font_size,
        },
    );
    let mut panel = InspectorPanel::new();
    for mode in [Mode::Instruction, Mode::Playground, Mode::Converter] {
        panel.mode = mode;
        draw(&mut h, &mut panel);
        assert!(h.exact_text_rect("Converter").is_some(), "{mode:?}: the short labels");
        assert!(h.exact_text_rect("Number converter").is_none(), "{mode:?}");
    }
}
