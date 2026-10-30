//! See what B-REGS builds (PLAN §0 rule 14): the Registers, FPU and CP0 tabs
//! in the real app, in the states of their boards, each saved whole and with
//! the bottom dock cropped next to `design/screens/1-wb/DockRunBottom*.png`.
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_b_regs_ --test-threads=1`.

use super::popover::EditPopover;
use super::{RegEdit, RegKey};
use crate::app::MipsApp;
use crate::document::Document;
use crate::format::NumFormat;
use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers, Rect};
use mips_core::RegTarget;
use mips_core::layout::KTEXT_BASE;

/// Save the window as `{name}.png` and the leaf holding the Registers tab as `{name}_dock.png`.
fn save(shot: &mut Shot, name: &str) {
    let dir = out_dir("b_regs");
    shot.save(dir.join(format!("{name}.png")));
    let mut leaf: Option<Rect> = None;
    shot.app(|app: &mut MipsApp| {
        leaf = app.workbench.dock().iter_leaves().find(|(_, l)| l.tabs.contains(&Tab::Registers)).map(|(_, l)| l.rect);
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

/// A `width` × `height` app in `theme` editing `src` (or the factorial example), assembled.
fn app(theme: ThemeChoice, width: f32, height: f32, src: Option<&str>) -> Shot {
    let mut shot = Shot::new(width, height);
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

/// Step `n` times, then show the Run stage with `tab` in front.
fn step(shot: &mut Shot, n: usize, tab: Tab) {
    for _ in 0..n {
        shot.key(Key::F7, Modifiers::NONE);
    }
    front(shot, tab);
}

fn front(shot: &mut Shot, tab: Tab) {
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.workbench.focus(tab);
    });
    shot.frames(3);
}

/// Run to the end (or the exception) at full speed.
fn run(shot: &mut Shot, tab: Tab) {
    shot.key(Key::F5, Modifiers::NONE);
    shot.frames(10);
    front(shot, tab);
}

/// Board 1-wb/DockRunBottom.png: paused after a few steps, `$v0` / `$ra` outlined.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_regs_dock_registers() {
    for (theme, name) in [
        (ThemeChoice::Light, "registers"),
        (ThemeChoice::Dark, "registers_dark"),
        (ThemeChoice::Phosphor, "registers_phosphor"),
    ] {
        // After `jal fact`: $ra outlined as changed.
        let mut shot = app(theme, 1440.0, 900.0, None);
        step(&mut shot, 7, Tab::Registers);
        save(&mut shot, name);
    }
}

/// Board 3-states/EdgeRunBottomRegisters.png: Decimal (signed) extremes and an invalid edit.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_regs_edge_registers() {
    for (theme, name) in [(ThemeChoice::Light, "edge_registers"), (ThemeChoice::Phosphor, "edge_registers_phosphor")] {
        edge_registers(theme, name);
    }
}

fn edge_registers(theme: ThemeChoice, name: &str) {
    let mut shot = app(theme, 1440.0, 900.0, None);
    step(&mut shot, 3, Tab::Registers);
    shot.app(|app| {
        app.settings.reg_format = NumFormat::Signed;
        let cpu = &mut app.machine.cpu;
        app.run.prev_cpu = *cpu;
        for (r, v) in [
            (2, 0x8000_0000u32),
            (3, 0x7fff_ffff),
            (4, u32::MAX),
            (5, -32768i32 as u32),
            (8, 1_000_000_000),
            (9, 0xdead_beef),
            (10, 42),
            (16, 0x8000_0001),
            (23, 99),
            (26, u32::MAX),
        ] {
            cpu.set_reg(r, v);
        }
        cpu.hi = u32::MAX;
        cpu.lo = -2i32 as u32;
        let mut pop = EditPopover::new(RegTarget::Gpr(9), "$t1", 0, Rect::NOTHING);
        pop.text = "0x1g".into();
        app.panels.registers.editing.edit = Some(RegEdit {
            key: RegKey::Gpr(9),
            kind: super::popover::EditKind::Int(NumFormat::Signed),
            pop,
            pass: u64::MAX / 2,
        });
    });
    shot.frames(4);
    save(&mut shot, name);
}

/// Boards 1-wb/DockRunBottomFpu.png and 3-states/EdgeRunBottomFpu.png.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_regs_fpu() {
    let mut shot =
        app(ThemeChoice::Light, 1440.0, 900.0, Some(include_str!("../../../../../examples/floating_point.asm")));
    step(&mut shot, 14, Tab::Fpu);
    save(&mut shot, "fpu");
    shot.app(|app| {
        let cpu = &mut app.machine.cpu;
        app.run.prev_cpu = *cpu;
        for (r, v) in [
            (0, 0x7fc0_0000u32),
            (1, 0x7f80_0000),
            (2, 0xff80_0000),
            (3, 0x8000_0000),
            (4, 0x0000_0001),
            (5, 0x7f7f_ffff),
            (6, 0x3dcc_cccd),
            (7, 0xc049_0fdb),
            (12, 0x5444_2d18),
            (13, 0x4009_21fb),
        ] {
            cpu.fpr[r] = v;
        }
        for cc in 0..8 {
            cpu.set_fcc(cc, cc % 3 == 0);
        }
        app.run.prev_cpu = *cpu;
    });
    shot.frames(3);
    save(&mut shot, "edge_fpu");
    // Double (pairs).
    shot.app(|app| app.panels.registers.fpu.set_double = Some(true));
    shot.frames(3);
    save(&mut shot, "edge_fpu_double");
}

/// The register notes and outlines of the stop states (boards 4-more/WbRun*.png).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_regs_states() {
    let cases: [(&str, &str); 7] = [
        ("overflow", "main: li $s0, 12\n li $s2, 0x7233f000\n li $v0, 0x1c8cfc00\n add $s2, $s2, $v0\n"),
        ("trap", "main: li $s0, 13\n slti $t1, $s0, 13\n teq $t1, $zero\n"),
        ("brk", "main: li $s0, 13\n break 1\n"),
        ("divzero", "main: li $s0, 0\n li $v0, 1\n div $s1, $v0, $s0\n"),
        ("textstore", "main: la $t0, fact\n li $t1, 0x24020001\n sw $t1, 0($t0)\nfact: li $v0, 1\n jr $ra\n"),
        ("badjump", "main: li $v0, 4\n li $ra, 0\n jr $ra\n"),
        ("histstart", "main: li $v0, 4\n li $a0, 1\n syscall\n"),
    ];
    for (name, src) in cases {
        let mut shot = app(ThemeChoice::Light, 1440.0, 900.0, Some(src));
        if name == "histstart" {
            front(&mut shot, Tab::Registers);
        } else {
            run(&mut shot, Tab::Registers);
        }
        save(&mut shot, name);
    }
    // A silent division by zero, paused after mflo read the old LO.
    let src = "main: li $t0, 6\n mtlo $t0\n li $s0, 0\n div $t1, $s0\n mflo $s1\n j main\n";
    let mut shot = app(ThemeChoice::Light, 1440.0, 900.0, Some(src));
    step(&mut shot, 5, Tab::Registers);
    save(&mut shot, "divsilent");
    // The handler of exception_handler.asm: pc in .ktext.
    let mut shot =
        app(ThemeChoice::Light, 1440.0, 900.0, Some(include_str!("../../../../../examples/exception_handler.asm")));
    for _ in 0..60 {
        let mut inside = false;
        shot.app(|app| inside = app.machine.cpu.pc >= KTEXT_BASE);
        if inside {
            break;
        }
        shot.key(Key::F7, Modifiers::NONE);
    }
    shot.key(Key::F7, Modifiers::NONE);
    front(&mut shot, Tab::Registers);
    save(&mut shot, "handler");
}

/// Boards 2-system/SysNarrow1024.png and SysNarrow1280.png.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_regs_narrow() {
    for (w, h, name) in [(1024.0, 768.0, "narrow1024"), (1280.0, 800.0, "narrow1280")] {
        let mut shot = app(ThemeChoice::Light, w, h, None);
        step(&mut shot, 9, Tab::Registers);
        save(&mut shot, name);
        front(&mut shot, Tab::Fpu);
        save(&mut shot, &format!("{name}_fpu"));
    }
}

/// The CP0 tab (moved unchanged; B-CP0 restyles it) in Dark.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_regs_cp0() {
    let mut shot = app(ThemeChoice::Dark, 1440.0, 900.0, None);
    step(&mut shot, 9, Tab::Cp0);
    save(&mut shot, "cp0_dark");
}
