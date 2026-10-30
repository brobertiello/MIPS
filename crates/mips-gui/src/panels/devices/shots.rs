//! Shots of the HOOKS surfaces in the real app (PLAN §0 rule 14): the
//! transitional Code, Stack, Variables, Encoding and Devices tabs and the
//! Registers / FPU / CP0 tabs without the inner switch. Run with
//! `cargo test -p mips-gui -- --ignored shots_hooks_`.

use super::Device;
use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use eframe::egui::{Key, Modifiers};

/// The factorial example, assembled and stepped `steps` times, in `theme`,
/// with `tabs` brought to the front.
fn shot(theme: ThemeChoice, steps: usize, tabs: &[Tab], keyboard: bool) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").key(Key::F3, Modifiers::NONE);
    for _ in 0..steps {
        shot.key(Key::F7, Modifiers::NONE);
    }
    shot.app(|app| {
        assert_eq!(app.machine.stats.instructions, steps as u64, "{steps} instructions stepped");
        for &tab in tabs {
            app.workbench.focus(tab);
        }
        if keyboard {
            app.panels.devices.shown = Device::Keyboard;
        }
    });
    shot
}

fn save(shot: &mut Shot, name: &str) {
    shot.save(out_dir("hooks").join(format!("{name}.png")));
}

/// Code (wraps a Listing), Stack (the stack view), Devices (Bitmap) and FPU.
/// Boards: 1-wb/WbRun.png, DockRunBottomStack.png, DockRunTopDevices.png, DockRunBottomFpu.png.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_hooks_run_tabs_light() {
    let mut s = shot(ThemeChoice::Light, 52, &[Tab::Code, Tab::Stack, Tab::Devices, Tab::Fpu], false);
    save(&mut s, "run_code_stack_devices_fpu_light");
}

/// Code, Variables (wraps Labels & Variables), Encoding (wraps the Inspector) and CP0, in Dark.
/// Boards: 2-system/SysRunDark.png, DockRunBottomVariables.png, DockAssembleEncoding.png, DockRunBottomCp0.png.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_hooks_run_tabs_dark() {
    let mut s = shot(ThemeChoice::Dark, 52, &[Tab::Code, Tab::Variables, Tab::Encoding, Tab::Cp0], false);
    save(&mut s, "run_code_variables_encoding_cp0_dark");
}

/// The Registers tab without its old Integer / Float / CP0 switch, and Devices
/// showing the keyboard, in Phosphor. Boards: DockRunBottom.png, DockRunTopDevices.png.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_hooks_registers_keyboard_phosphor() {
    let mut s = shot(ThemeChoice::Phosphor, 20, &[Tab::Registers, Tab::Devices], true);
    save(&mut s, "registers_keyboard_phosphor");
}

/// The 1024 px layout of the same Run tabs (board 2-system/SysNarrow1024.png).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_hooks_run_tabs_1024() {
    let mut shot = Shot::new(1024.0, 768.0);
    shot.example("factorial.asm").key(Key::F3, Modifiers::NONE);
    for _ in 0..10 {
        shot.key(Key::F7, Modifiers::NONE);
    }
    shot.app(|app| {
        for tab in [Tab::Code, Tab::Stack, Tab::Devices, Tab::Registers] {
            app.workbench.focus(tab);
        }
    });
    save(&mut shot, "run_tabs_1024");
}
