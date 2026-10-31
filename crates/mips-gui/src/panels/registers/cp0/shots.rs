//! See what B-CP0 builds (PLAN §0 rule 14): the CP0 tab in the real app,
//! in the states of its boards, each saved whole and with the bottom dock
//! cropped next to `design/screens/1-wb/DockRunBottomCp0.png`,
//! `3-states/EdgeRunBottomCp0.png` and the `WbRun*` boards.
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_b_cp0_ --test-threads=1`.

use super::super::cp0_notes::tests as states;
use crate::app::MipsApp;
use crate::document::Document;
use crate::panels::Tab;
use crate::run_state::ExceptionInfo;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers, Rect};
use mips_core::ExceptionCause;
use mips_core::cpu::cause;
use mips_core::isa::registers::{CP0_CAUSE, CP0_EPC, CP0_STATUS};
use mips_core::layout::{EXCEPTION_HANDLER, Segment};

/// Save the window (without toasts, R45) as `{name}.png` and the leaf holding the CP0 tab as `{name}_dock.png`.
fn save(shot: &mut Shot, name: &str) {
    // Full-app shots show no toasts (R45).
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
    let dir = out_dir("b_cp0");
    shot.save(dir.join(format!("{name}.png")));
    let mut leaf: Option<Rect> = None;
    shot.app(|app: &mut MipsApp| {
        leaf = app.workbench.dock().iter_leaves().find(|(_, l)| l.tabs.contains(&Tab::Cp0)).map(|(_, l)| l.rect);
    });
    let image = shot.image();
    if let Some(rect) = leaf {
        let (x, y) = (rect.left().max(0.0) as u32, rect.top().max(0.0) as u32);
        let (w, h) = (rect.width() as u32, rect.height() as u32);
        if w > 0 && h > 0 && x + w <= image.width() && y + h <= image.height() {
            let crop = image::imageops::crop_imm(&image, x, y, w, h).to_image();
            let path = dir.join(format!("{name}_dock.png"));
            crop.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
        }
    }
}

/// A 1440 × 900 app in `theme` editing `src` (or the factorial example), assembled.
fn app(theme: ThemeChoice, src: Option<&str>) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.settings.run_speed = 0;
    });
    match src {
        Some(src) => {
            shot.app(|app| {
                app.shell.example_name = None;
                app.doc = Document::new(src.to_string(), None);
            });
        }
        None => {
            shot.example("factorial.asm");
        }
    }
    shot.key(Key::F3, Modifiers::NONE);
    shot
}

/// Show the Run stage with the CP0 tab in front.
fn front(shot: &mut Shot) {
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Cp0);
    });
    shot.frames(3);
}

fn step(shot: &mut Shot, n: usize) {
    for _ in 0..n {
        shot.key(Key::F7, Modifiers::NONE);
    }
}

/// Step until the PC is in `.ktext`, then `inside` more steps.
fn step_into_handler(shot: &mut Shot, inside: usize) {
    for _ in 0..60 {
        let mut there = false;
        shot.app(|app| there = Segment::of(app.machine.cpu.pc) == Segment::KText);
        if there {
            break;
        }
        step(shot, 1);
    }
    step(shot, inside);
}

/// Board 1-wb/DockRunBottomCp0.png: no exception yet, in three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_cp0_dock() {
    for (theme, name) in
        [(ThemeChoice::Light, "cp0"), (ThemeChoice::Dark, "cp0_dark"), (ThemeChoice::Phosphor, "cp0_phosphor")]
    {
        let mut shot = app(theme, None);
        step(&mut shot, 3);
        front(&mut shot);
        save(&mut shot, name);
    }
}

/// Board 3-states/EdgeRunBottomCp0.png: a keyboard interrupt pending while IE = 0.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_cp0_edge() {
    for (theme, name) in [(ThemeChoice::Light, "edge"), (ThemeChoice::Phosphor, "edge_phosphor")] {
        let mut shot = app(theme, Some(states::MASKED));
        step(&mut shot, 2);
        shot.app(|app| {
            app.machine.cpu.cp0[CP0_CAUSE] |= cause::IP_KEYBOARD;
            app.run.prev_cpu = app.machine.cpu;
        });
        front(&mut shot);
        save(&mut shot, name);
    }
}

/// The stop boards: WbRunException, WbRunTextStore, WbRunBadJump, WbRunOverflow, WbRunTrap,
/// WbRunBreak and WbRunDivZero (stopped without a handler).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_cp0_stops() {
    let cases = [
        ("exception", states::MISALIGNED),
        ("textstore", states::TEXT_STORE),
        ("badjump", states::BAD_JUMP),
        ("overflow", states::OVERFLOW),
        ("trap", states::TRAP),
        ("brk", states::BREAK),
        ("divzero", states::DIV_ZERO),
    ];
    for (name, src) in cases {
        let mut shot = app(ThemeChoice::Light, Some(src));
        shot.key(Key::F5, Modifiers::NONE);
        shot.frames(10);
        front(&mut shot);
        save(&mut shot, name);
    }
    let mut shot = app(ThemeChoice::Dark, Some(states::MISALIGNED));
    shot.key(Key::F5, Modifiers::NONE);
    shot.frames(10);
    front(&mut shot);
    save(&mut shot, "exception_dark");
}

/// Boards WbRunHandler, WbRunInterrupt, WbRunStuck and WbRunDivSilent.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_cp0_handlers() {
    // The handler has moved EPC past the add.
    let mut shot = app(ThemeChoice::Light, Some(states::HANDLER));
    step_into_handler(&mut shot, 3);
    front(&mut shot);
    save(&mut shot, "handler");

    // A key arrived.
    let mut shot = app(ThemeChoice::Light, Some(states::HANDLER));
    step(&mut shot, 1);
    shot.app(|app| {
        let cpu = &mut app.machine.cpu;
        cpu.set_pc(EXCEPTION_HANDLER);
        cpu.cp0[CP0_STATUS] |= mips_core::cpu::status::EXL;
        cpu.cp0[CP0_CAUSE] = cause::IP_KEYBOARD;
        cpu.cp0[CP0_EPC] = states::ADD_PC;
        app.run.prev_cpu = *cpu;
    });
    front(&mut shot);
    save(&mut shot, "interrupt");

    // The handler forgot + 4.
    let mut shot = app(ThemeChoice::Light, Some(states::STUCK));
    step_into_handler(&mut shot, 2);
    shot.app(|app| {
        let last = ExceptionInfo { cause: ExceptionCause::Overflow, pc: states::ADD_PC, repeats: 1_000, handled: true };
        app.run_view.last_exception = Some(last);
    });
    front(&mut shot);
    save(&mut shot, "stuck");

    // div by zero without an exception.
    let src = "main: li $t0, 6\n mtlo $t0\n li $s0, 0\n div $t1, $s0\n mflo $s1\n j main\n";
    let mut shot = app(ThemeChoice::Light, Some(src));
    step(&mut shot, 4);
    front(&mut shot);
    save(&mut shot, "divsilent");
}

/// Boards 2-system/SysNarrow1024.png and SysNarrow1280.png with CP0 in front.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_cp0_narrow() {
    for (w, h, name) in [(1024.0, 768.0, "narrow1024"), (1280.0, 800.0, "narrow1280")] {
        let mut shot = Shot::new(w, h);
        shot.app(|app| app.settings.run_speed = 0);
        shot.app(|app| {
            app.shell.example_name = None;
            app.doc = Document::new(states::MISALIGNED.to_string(), None);
        });
        shot.key(Key::F3, Modifiers::NONE);
        shot.key(Key::F5, Modifiers::NONE);
        shot.frames(10);
        front(&mut shot);
        save(&mut shot, name);
    }
}
