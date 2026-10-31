//! Shots of the Stack tab in the real app (PLAN §0 rule 14), cropped to the
//! bottom dock so they sit next to the 560 × 402 boards
//! `1-wb/DockRunBottomStack.png` and `3-states/EdgeRunBottomStack.png`, plus
//! the whole window for `3-states/WbRunStress.png` and the misaligned `$sp`
//! of `3-states/WbRunException.png`. Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_b_stack_ --test-threads=1`.

use crate::app::MipsApp;
use crate::document::Document;
use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers, Rect};

/// A runaway merge sort: `msort(lo, hi)` returns only when `lo > hi`, so
/// `msort(0, 0)` calls itself forever.
pub const RUNAWAY_SORT: &str = "# sorting_lab.asm - merge sort with a base-case bug
        .data
input_array_of_unsorted_values: .word 87, 92, 3, 14
        .text
main:   li   $a0, 0
        li   $a1, 4095
        jal  msort
        li   $v0, 10
        syscall

# msort(lo $a0, hi $a1)
msort:  addiu $sp, $sp, -16
        sw   $ra, 12($sp)
        sw   $a0, 8($sp)
        sw   $a1, 4($sp)
        bgt  $a0, $a1, done      # bug: should stop when lo >= hi
        addu $t0, $a0, $a1
        srl  $a1, $t0, 1         # hi = mid
        jal  msort
done:   lw   $ra, 12($sp)
        addiu $sp, $sp, 16
        jr   $ra
";

/// fact.asm of the exception board: the push subtracts 6 instead of 8.
pub const BAD_PUSH: &str = "# fact.asm
        .text
main:   li   $a0, 3
        jal  fact
        li   $v0, 10
        syscall
# int fact(int n)
# returns n! in $v0
fact:   addi $sp, $sp, -6       # push frame
        sw   $ra, 4($sp)
        sw   $a0, 0($sp)
        slti $t0, $a0, 2        # n < 2 ?
        beq  $t0, $zero, recurse
        li   $v0, 1             # base case
        addi $sp, $sp, 8
        jr   $ra
recurse:
        addi $a0, $a0, -1
        jal  fact               # fact(n-1)
        lw   $a0, 0($sp)        # restore n
        lw   $ra, 4($sp)
        mul  $v0, $a0, $v0
        addi $sp, $sp, 8        # pop frame
        jr   $ra
";

/// An app with `src` assembled, in the Run stage with the Stack tab in front.
fn with_source(theme: ThemeChoice, src: &str) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.doc = Document::new(src.to_string(), None);
    })
    .key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Stack);
    });
    shot
}

/// The factorial example in the Run stage with the Stack tab in front.
fn factorial(theme: ThemeChoice) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Stack);
    });
    shot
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

/// Save the whole window (without toasts, R45) and the bottom dock cropped from it.
fn save(shot: &mut Shot, name: &str) {
    // Full-app shots show no toasts (R45).
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
    let dir = out_dir("b_stack");
    shot.save(dir.join(format!("{name}_full.png")));
    let mut rect = Rect::NOTHING;
    shot.app(|app| rect = app.panels.stack.shown.unwrap_or(Rect::NOTHING));
    assert!(rect.is_positive(), "the Stack tab was drawn");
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

/// DockRunBottomStack: fact(2) after fact(1) returned, at `lw $a0, 0($sp)`,
/// in the three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_stack_ --test-threads=1`"]
fn shots_b_stack_factorial() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = factorial(theme);
        shot.app(|app| {
            let program = app.machine.program.clone().expect("assembled");
            let lw = program.symbol("fact_recurse").expect("fact_recurse").addr + 8;
            step_until(app, 5_000, |app| {
                let calls = app.machine.call_stack();
                app.machine.cpu.pc == lw && calls.len() == 1 && calls[0].args[0] == 2
            });
        });
        shot.frames(3);
        save(&mut shot, &format!("stack_factorial_{name}"));
    }
}

/// EdgeRunBottomStack and WbRunStress: 31,201 msort frames, the runaway
/// banner, the fold row and the deep-stack footer.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_stack_ --test-threads=1`"]
fn shots_b_stack_runaway() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = with_source(theme, RUNAWAY_SORT);
        shot.app(|app| {
            let mut config = app.machine.config.clone();
            config.history_limit = 0;
            app.machine.set_config(config);
            let msort = app.machine.program.clone().expect("assembled").symbol("msort").expect("msort").addr;
            step_until(app, 1_000_000, |app| {
                app.machine.call_stack().len() >= 31_201 && app.machine.cpu.pc == msort + 16
            });
        });
        shot.frames(3);
        save(&mut shot, &format!("stack_runaway_{name}"));
    }
}

/// WbRunException (Stack tab): `$sp` misaligned by the push of fact.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_stack_ --test-threads=1`"]
fn shots_b_stack_misaligned() {
    let mut shot = with_source(ThemeChoice::Light, BAD_PUSH);
    shot.app(|app| {
        step_until(app, 1_000, |app| matches!(app.machine.status, mips_core::Status::Halted(_)));
        app.workbench.focus(Tab::Stack);
    });
    shot.frames(3);
    save(&mut shot, "stack_misaligned");
}

/// The Stack tab in the 1024 px window (board 2-system/SysNarrow1024.png's dock width).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_stack_ --test-threads=1`"]
fn shots_b_stack_1024() {
    let mut shot = Shot::new(1024.0, 768.0);
    shot.example("factorial.asm").key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Stack);
        let program = app.machine.program.clone().expect("assembled");
        let fact = program.symbol("fact").expect("fact").addr;
        step_until(app, 5_000, |app| app.machine.call_stack().len() == 3 && app.machine.cpu.pc == fact + 12);
    });
    shot.frames(3);
    save(&mut shot, "stack_1024");
}
