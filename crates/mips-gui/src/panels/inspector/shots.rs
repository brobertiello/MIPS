//! Shots of the Inspector tab in the real app (PLAN §0 rule 14), cropped to
//! the top dock so they sit next to the 560 × 330 boards
//! `1-wb/DockRunTopInspector.png`, `3-states/EdgeRunTopInspector.png`,
//! `4-more/DockRunTopDecoder.png` and `4-more/DockRunTopConverter.png`, plus
//! the running, exception and pinned card states of `DockRunTop.dc.html`.
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`.

use super::Mode;
use crate::app::MipsApp;
use crate::document::Document;
use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers, Rect};
use mips_core::Status;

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

/// A loop that never ends (the running board).
const SPIN: &str = "# fact.asm
        .text
main:   li   $a0, 7
loop:   slti $t0, $a0, 2
        j    loop
";

fn front(app: &mut MipsApp) {
    app.workbench.switch(Stage::Run);
    app.workbench.focus(Tab::Inspector);
}

/// The factorial example assembled, in the Run stage with the Inspector in front.
fn factorial(theme: ThemeChoice) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").key(Key::F3, Modifiers::NONE);
    shot.app(front);
    shot
}

/// An app with `src` assembled, in the Run stage with the Inspector in front.
fn with_source(theme: ThemeChoice, src: &str) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.doc = Document::new(src.to_string(), None);
    })
    .key(Key::F3, Modifiers::NONE);
    shot.app(front);
    shot
}

/// Stop at `lw $a0, 0($sp)` in fact(2), after fact(1) returned.
fn at_restore(app: &mut MipsApp) {
    let program = app.machine.program.clone().expect("assembled");
    let lw = program.symbol("fact_recurse").expect("fact_recurse").addr + 8;
    for _ in 0..5_000 {
        let calls = app.machine.call_stack();
        if app.machine.cpu.pc == lw && calls.len() == 1 && calls[0].args[0] == 2 {
            return;
        }
        app.machine.step();
    }
    panic!("fact(2) was not reached");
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
    let dir = out_dir("r_pipe_insp");
    shot.save(dir.join(format!("{name}_full.png")));
    let mut rect = Rect::NOTHING;
    shot.app(|app| rect = app.panels.inspector.shown.unwrap_or(Rect::NOTHING));
    assert!(rect.is_positive(), "the Inspector was drawn");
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

/// DockRunTopInspector: fact(2) at `lw $a0, 0($sp)`, Follow PC, three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`"]
fn shots_r_pipe_insp_inspector() {
    for (theme, name) in THEMES {
        let mut shot = factorial(theme);
        shot.app(at_restore);
        shot.frames(3);
        save(&mut shot, &format!("inspector_{name}"));
    }
}

/// DockRunTop (inspector, exception): the misaligned push, faulted card.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`"]
fn shots_r_pipe_insp_inspector_states() {
    let mut shot = with_source(ThemeChoice::Light, BAD_PUSH);
    shot.key(Key::F5, Modifiers::NONE);
    shot.app(|app| {
        assert!(matches!(app.machine.status, Status::Halted(_)), "{:?}", app.machine.status);
        front(app);
    });
    save(&mut shot, "inspector_exception");

    // Running at max speed: a snapshot.
    let mut shot = with_source(ThemeChoice::Light, SPIN);
    shot.app(|app| {
        app.settings.run_speed = 0;
        app.actions.push(crate::panels::Action::Run);
    });
    shot.frames(10);
    shot.app(front);
    shot.frames(10);
    save(&mut shot, "inspector_running");

    // Halted with the card pinned to the lw.
    let mut shot = factorial(ThemeChoice::Light);
    shot.app(|app| {
        at_restore(app);
        let lw = app.machine.cpu.pc;
        app.panels.inspector.pin(lw);
        while !matches!(app.machine.status, Status::Halted(_)) {
            app.machine.step();
        }
    });
    shot.frames(3);
    save(&mut shot, "inspector_pinned");
}

/// DockRunTopDecoder and EdgeRunTopInspector: the decoder playground with a
/// `jal`, a pseudo-instruction, and a word that is no instruction.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`"]
fn shots_r_pipe_insp_decoder() {
    for (theme, name) in THEMES {
        let mut shot = factorial(theme);
        shot.app(|app| {
            let insp = &mut app.panels.inspector;
            insp.mode = Mode::Playground;
            insp.playground.hex_input = "0x0c100010".into();
            insp.playground.addr_input = "0x00400034".into();
            insp.playground.asm_input = "blt $a0, $t0, main".into();
        });
        shot.frames(3);
        save(&mut shot, &format!("decoder_{name}"));
    }
    let mut shot = factorial(ThemeChoice::Light);
    shot.app(|app| {
        let insp = &mut app.panels.inspector;
        insp.mode = Mode::Playground;
        insp.playground.hex_input = "0xfc000000".into();
    });
    shot.frames(3);
    save(&mut shot, "decoder_edge");
}

/// DockRunTopConverter: 0.1 as an IEEE single.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`"]
fn shots_r_pipe_insp_converter() {
    for (theme, name) in THEMES {
        let mut shot = factorial(theme);
        shot.app(|app| app.panels.inspector.mode = Mode::Converter);
        shot.frames(3);
        save(&mut shot, &format!("converter_{name}"));
    }
}
