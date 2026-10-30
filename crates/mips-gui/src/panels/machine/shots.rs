//! Shots of the Machine tab in the real app (PLAN §0 rule 14), cropped to the
//! top dock so they sit next to the 560 × 330 boards `1-wb/DockRunTop.png`
//! and `3-states/EdgeRunTopMachine.png`, plus the whole window for the
//! WbRun boards (exception, running, bad jump, handler) and the 1280 / 1024
//! windows. The narrow Machine strip (RC §7.6) is drawn on its own, since the
//! Compact layout that hosts it lands with WORKBENCH. Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_r_machine_ --test-threads=1`.

use super::MachinePanel;
use crate::app::MipsApp;
use crate::document::Document;
use crate::panels::Tab;
use crate::panels::testing::TestCtx;
use crate::run_loop::RunLoop;
use crate::run_state::{RunView, classify};
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{self, Key, Modifiers, Rect};
use mips_core::{AsmOptions, Machine, MachineConfig, Status};
use std::sync::Arc;
use std::time::Instant;

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// fact.asm of the exception board: the push subtracts 6 instead of 8.
const BAD_PUSH: &str = "# fact.asm
        .text
main:   li   $a0, 3
        jal  fact
        li   $v0, 10
        syscall
# int fact(int n)
fact:   addi $sp, $sp, -6       # push frame
        sw   $ra, 4($sp)
        sw   $a0, 0($sp)
        jr   $ra
";

/// main ends with `jr $ra`, but nothing called main.
const BAD_JUMP: &str = "# fact.asm
        .data
s_bye:  .asciiz \"bye\"
        .text
main:   li   $a0, 3
        la   $a0, s_bye
        li   $v0, 4
        syscall
        # main is finished, so…
        jr   $ra                 # nothing called main
";

/// A jump into `.data`: `$ra` holds a data address.
const INTO_DATA: &str = "# edge.asm
        .data
table:  .word 0, -1
        .text
main:   la    $ra, table
        addiu $ra, $ra, 4
        jr    $ra
";

/// A loop that never ends (the running board).
const SPIN: &str = "# fact.asm
        .text
main:   li   $a0, 7
loop:   slti $t0, $a0, 2
        j    loop
";

/// An app with `src` assembled, in the Run stage with the Machine tab in front.
fn with_source(theme: ThemeChoice, width: f32, height: f32, src: &str) -> Shot {
    let mut shot = Shot::new(width, height);
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.doc = Document::new(src.to_string(), None);
    })
    .key(Key::F3, Modifiers::NONE);
    shot.app(front);
    shot
}

/// The factorial example in the Run stage with the Machine tab in front.
fn factorial(theme: ThemeChoice, width: f32, height: f32) -> Shot {
    let mut shot = Shot::new(width, height);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").key(Key::F3, Modifiers::NONE);
    shot.app(front);
    shot
}

fn front(app: &mut MipsApp) {
    app.workbench.switch(Stage::Run);
    app.workbench.focus(Tab::Machine);
}

/// Step the machine until `done` holds (at most `limit` steps).
fn step_until(app: &mut MipsApp, limit: usize, done: impl Fn(&MipsApp) -> bool) {
    for _ in 0..limit {
        if done(app) {
            return;
        }
        app.machine.step();
    }
    assert!(done(app), "the state was not reached; pc = {:#x}", app.machine.cpu.pc);
}

/// Stop at `lw $a0, 0($sp)` in fact(2), after fact(1) returned.
fn at_restore(app: &mut MipsApp) {
    let program = app.machine.program.clone().expect("assembled");
    let lw = program.symbol("fact_recurse").expect("fact_recurse").addr + 8;
    step_until(app, 5_000, |app| {
        let calls = app.machine.call_stack();
        app.machine.cpu.pc == lw && calls.len() == 1 && calls[0].args[0] == 2
    });
}

/// Dismiss the toast cards (R45), then let the app settle.
fn quiet(shot: &mut Shot) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
    shot.frames(3);
}

/// Save the whole window and the top dock cropped from it.
fn save(shot: &mut Shot, name: &str) {
    quiet(shot);
    let dir = out_dir("r_machine");
    shot.save(dir.join(format!("{name}_full.png")));
    let mut rect = Rect::NOTHING;
    shot.app(|app| rect = app.panels.machine.shown.unwrap_or(Rect::NOTHING));
    assert!(rect.is_positive(), "the Machine tab was drawn");
    let image = shot.image();
    let left = (rect.left() - 2.0).max(0.0) as u32;
    let top = (rect.top() - 39.0).max(0.0) as u32;
    let right = ((rect.right() + 2.0) as u32).min(image.width());
    let bottom = ((rect.bottom() + 2.0) as u32).min(image.height());
    let crop = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
    let path = dir.join(format!("{name}.png"));
    crop.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
    println!("{name}: dock {}x{} at ({left}, {top})", right - left, bottom - top);
}

/// DockRunTop (machine, normal): fact(2) at `lw $a0, 0($sp)` with the
/// write-back loop, in the three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_machine_ --test-threads=1`"]
fn shots_r_machine_normal() {
    for (theme, name) in THEMES {
        let mut shot = factorial(theme, 1440.0, 900.0);
        shot.app(at_restore);
        shot.frames(3);
        save(&mut shot, &format!("machine_normal_{name}"));
    }
}

/// WbRunException: the misaligned push stops with AdES, no handler.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_machine_ --test-threads=1`"]
fn shots_r_machine_exception() {
    for (theme, name) in THEMES {
        let mut shot = with_source(theme, 1440.0, 900.0, BAD_PUSH);
        shot.key(Key::F5, Modifiers::NONE);
        shot.app(|app| {
            assert!(matches!(app.machine.status, Status::Halted(_)), "{:?}", app.machine.status);
            front(app);
        });
        save(&mut shot, &format!("machine_exception_{name}"));
    }
}

/// EdgeRunTopMachine: `jr $ra` jumped into `.data` (self-modifying code on,
/// so the word would run and raise RI).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_machine_ --test-threads=1`"]
fn shots_r_machine_edge() {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| {
        app.settings.set_theme_choice(ThemeChoice::Light);
        app.settings.machine.self_modifying_code = true;
        app.doc = Document::new(INTO_DATA.to_string(), None);
    })
    .key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        front(app);
        step_until(app, 10, |app| app.machine.cpu.pc == mips_core::layout::DATA_BASE + 4);
    });
    shot.frames(3);
    save(&mut shot, "machine_edge");
}

/// WbRunBadJump: main ends with `jr $ra` and `$ra` = 0.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_machine_ --test-threads=1`"]
fn shots_r_machine_badjump() {
    let mut shot = with_source(ThemeChoice::Light, 1440.0, 900.0, BAD_JUMP);
    shot.key(Key::F5, Modifiers::NONE);
    shot.app(front);
    save(&mut shot, "machine_badjump");
}

/// WbRunHandler: the exception handler example at its `eret`.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_machine_ --test-threads=1`"]
fn shots_r_machine_handler() {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light))
        .example("exception_handler.asm")
        .key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        front(app);
        step_until(app, 2_000, |app| {
            app.machine.cpu.pc >= mips_core::layout::KTEXT_BASE
                && app.machine.current_instruction().is_some_and(|i| i.op == mips_core::isa::Op::Eret)
        });
    });
    shot.frames(3);
    save(&mut shot, "machine_handler");
}

/// WbRunRunning: a loop at max speed shows a snapshot.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_machine_ --test-threads=1`"]
fn shots_r_machine_running() {
    let mut shot = with_source(ThemeChoice::Light, 1440.0, 900.0, SPIN);
    shot.app(|app| {
        app.settings.run_speed = 0;
        app.actions.push(crate::panels::Action::Run);
    });
    shot.frames(10);
    shot.app(|app| {
        assert!(app.run.running, "the loop keeps running");
        front(app);
    });
    shot.frames(10);
    shot.app(|app| assert!(app.run_view.live, "max speed shows a live snapshot"));
    save(&mut shot, "machine_running");
}

/// SysNarrow1280: the 1280 × 800 window (a shorter top dock).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_machine_ --test-threads=1`"]
fn shots_r_machine_1280() {
    let mut shot = factorial(ThemeChoice::Light, 1280.0, 800.0);
    shot.app(at_restore);
    shot.frames(3);
    save(&mut shot, "machine_1280");
}

/// Draw `draw` alone in a `width` × `height` window with a test context
/// holding `machine`, and save it.
fn standalone(
    name: &str,
    theme: ThemeChoice,
    width: f32,
    height: f32,
    machine: Machine,
    mut draw: impl FnMut(&mut MachinePanel, &mut egui::Ui, &mut crate::panels::PanelCtx) + 'static,
) {
    let mut t = TestCtx::new();
    t.machine = machine;
    t.run_view.situation = classify(&t.machine, &RunView::default(), &RunLoop::default(), Instant::now());
    let mut panel = MachinePanel::new();
    let mut harness = egui_kittest::Harness::builder()
        .with_size(egui::vec2(width, height))
        .with_pixels_per_point(1.0)
        .wgpu()
        .build_ui(move |ui| {
            let mut cx = t.cx();
            draw(&mut panel, ui, &mut cx);
        });
    let defaults = crate::settings::Settings::default();
    crate::panels::testing::install(&harness.ctx);
    crate::appearance::apply(
        &harness.ctx,
        crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
    );
    harness.run_steps(4);
    let image = harness.render().unwrap_or_else(|e| panic!("shots: rendering failed: {e}"));
    let path = out_dir("r_machine").join(format!("{name}.png"));
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("the shots folder");
    image.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
}

/// fact(2) at `lw $a0, 0($sp)` in a bare machine.
fn fact_machine() -> Machine {
    let src = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/factorial.asm"))
        .expect("the factorial example");
    let program = mips_core::assemble(&src, &AsmOptions::default()).expect("assembles");
    let mut m = Machine::new(MachineConfig::default());
    m.load(Arc::new(program));
    let lw = m.program.clone().expect("loaded").symbol("fact_recurse").expect("fact_recurse").addr + 8;
    for _ in 0..5_000 {
        let calls = m.call_stack();
        if m.cpu.pc == lw && calls.len() == 1 && calls[0].args[0] == 2 {
            break;
        }
        m.step();
    }
    m
}

/// SysNarrow1024: the Machine strip over the merged 400 px dock, and the
/// SysNarrow1280 machine dock body (480 × 220) with the compact alert chip.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_machine_ --test-threads=1`"]
fn shots_r_machine_strip() {
    for (theme, name) in THEMES {
        standalone(&format!("strip_{name}"), theme, 384.0, 90.0, fact_machine(), |panel, ui, cx| panel.strip(ui, cx));
    }
    standalone("compact_normal", ThemeChoice::Light, 476.0, 218.0, fact_machine(), |panel, ui, cx| panel.ui(ui, cx));
    let bad = {
        let program = mips_core::assemble(BAD_JUMP, &AsmOptions::default()).expect("assembles");
        let mut m = Machine::new(MachineConfig::default());
        m.load(Arc::new(program));
        while !matches!(m.status, Status::Halted(_)) {
            m.step();
        }
        m
    };
    standalone("compact_badjump", ThemeChoice::Light, 476.0, 218.0, bad, |panel, ui, cx| panel.ui(ui, cx));
}
