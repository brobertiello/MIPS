//! Shots of the HOOKS surfaces in the real app (PLAN §0 rule 14): the
//! transitional Code, Stack, Variables, Encoding and Devices tabs and the
//! Registers / FPU / CP0 tabs without the inner switch. Run with
//! `cargo test -p mips-gui -- --ignored shots_hooks_`.

use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use eframe::egui::{Key, Modifiers};

/// The factorial example, assembled and stepped `steps` times, in `theme`,
/// with `tabs` brought to the front.
fn shot(theme: ThemeChoice, steps: usize, tabs: &[Tab]) -> Shot {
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
    let mut s = shot(ThemeChoice::Light, 52, &[Tab::Code, Tab::Stack, Tab::Devices, Tab::Fpu]);
    save(&mut s, "run_code_stack_devices_fpu_light");
}

/// Code, Variables (wraps Labels & Variables), Encoding (wraps the Inspector) and CP0, in Dark.
/// Boards: 2-system/SysRunDark.png, DockRunBottomVariables.png, DockAssembleEncoding.png, DockRunBottomCp0.png.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_hooks_run_tabs_dark() {
    let mut s = shot(ThemeChoice::Dark, 52, &[Tab::Code, Tab::Variables, Tab::Encoding, Tab::Cp0]);
    save(&mut s, "run_code_variables_encoding_cp0_dark");
}

/// The Registers tab without its old Integer / Float / CP0 switch, and
/// Devices, in Phosphor. Boards: DockRunBottom.png, DockRunTopDevices.png.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_hooks_registers_keyboard_phosphor() {
    let mut s = shot(ThemeChoice::Phosphor, 20, &[Tab::Registers, Tab::Devices]);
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

// ---- R-DEVICES (wave 7): the Devices tab next to its four boards. Run with
// `cargo test -p mips-gui --lib -- --ignored shots_r_devices_ --test-threads=1`.

mod r_devices {
    use crate::app::MipsApp;
    use crate::document::Document;
    use crate::panels::Tab;
    use crate::panels::devices::Mode;
    use crate::settings::{BitmapSettings, ThemeChoice};
    use crate::shots::{Shot, out_dir};
    use crate::workbench::Stage;
    use eframe::egui::{Key, Modifiers, Rect, pos2, vec2};
    use mips_core::layout::{DATA_BASE, RECEIVER_CONTROL, RECEIVER_DATA, TRANSMITTER_DATA};

    const THEMES: [(ThemeChoice, &str); 3] =
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

    /// A program that reserves the display with `.space` (the MARS pattern).
    const SUN: &str = "# sun.asm
        .data
frame:  .space 1024              # the 16 x 16 display
        .text
main:   li   $t0, 0x10010000
        li   $t1, 0x00f59e0b
        sw   $t1, 0($t0)
        li   $v0, 10
        syscall
";

    /// Strings where the display starts (the overlap edge).
    const STRINGS: &str = "# echo.asm
        .data
intro:  .asciiz \"The quick brown fox jumps over the lazy dog. \"
again:  .asciiz \"The quick brown fox jumps over the lazy dog again.\"
        .text
main:   li   $t0, 0x10010000
        li   $t1, 0x00c2410c
        sw   $t1, 512($t0)
        li   $v0, 10
        syscall
";

    /// `src` assembled in `theme`, the Run stage with Devices in front, and
    /// the 16 x 16-unit display of the boards.
    fn devices(theme: ThemeChoice, width: f32, height: f32, src: &str) -> Shot {
        let mut shot = Shot::new(width, height);
        shot.app(|app| {
            app.settings.set_theme_choice(theme);
            app.settings.bitmap = BitmapSettings {
                unit_width: 16,
                unit_height: 16,
                display_width: 256,
                display_height: 256,
                ..Default::default()
            };
            app.doc = Document::new(src.to_string(), None);
        })
        .key(Key::F3, Modifiers::NONE);
        shot.app(|app| {
            app.workbench.switch(Stage::Run);
            app.workbench.focus(Tab::Devices);
        });
        shot
    }

    /// Show `text` on the device's display, as the program would.
    fn print(app: &mut MipsApp, text: &str) {
        for b in text.bytes() {
            app.machine.mem.devices.write(TRANSMITTER_DATA, u32::from(b));
        }
    }

    /// Let the transmitter become ready again.
    fn settle_tx(app: &mut MipsApp) {
        for _ in 0..8 {
            app.machine.mem.devices.tick();
        }
    }

    /// The sunflower of the boards, drawn into the display's memory.
    fn sunflower(app: &mut MipsApp) {
        for y in 0..16u32 {
            for x in 0..16u32 {
                let d = ((x as f32 - 7.5).powi(2) + (y as f32 - 7.5).powi(2)).sqrt();
                let color = if d < 3.5 {
                    0x00c2_410c
                } else if d < 5.5 {
                    0x00f5_9e0b
                } else if y > 12 {
                    0x0015_803d
                } else {
                    0x00dc_e5f0
                };
                app.machine.mem.poke_u32(DATA_BASE + 4 * (y * 16 + x), color);
            }
        }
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
        let dir = out_dir("r_devices");
        shot.save(dir.join(format!("{name}_full.png")));
        let mut rect = Rect::NOTHING;
        shot.app(|app| rect = app.panels.devices.shown.unwrap_or(Rect::NOTHING));
        assert!(rect.is_positive(), "the Devices tab was drawn");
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

    /// The normal board's state: the sunflower, `> hello mips`, one key in
    /// the receiver and two queued.
    fn normal_state(app: &mut MipsApp) {
        sunflower(app);
        print(app, "> hello mips");
        settle_tx(app);
        for b in *b"abc" {
            app.machine.mem.devices.push_key(b);
        }
        app.machine.mem.devices.tick();
    }

    /// Hover the unit (5, 3) of the display.
    fn hover_unit(shot: &mut Shot) {
        let mut display = Rect::NOTHING;
        shot.app(|app| display = app.panels.devices.display_rect.unwrap_or(Rect::NOTHING));
        assert!(display.is_positive(), "the display was drawn");
        let unit = display.width() / 16.0;
        shot.hover(display.min + vec2(5.5 * unit, 3.5 * unit));
    }

    /// DockRunTopDevices (normal), in the three themes.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_devices_ --test-threads=1`"]
    fn shots_r_devices_normal() {
        for (theme, name) in THEMES {
            let mut shot = devices(theme, 1440.0, 900.0, SUN);
            shot.app(normal_state);
            quiet(&mut shot);
            hover_unit(&mut shot);
            save(&mut shot, &format!("devices_normal_{name}"));
        }
    }

    /// SysNarrow1280: the shorter top dock of the 1280 x 800 window.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_devices_ --test-threads=1`"]
    fn shots_r_devices_1280() {
        let mut shot = devices(ThemeChoice::Light, 1280.0, 800.0, SUN);
        shot.app(normal_state);
        quiet(&mut shot);
        save(&mut shot, "devices_1280");
    }

    /// EdgeRunTopDevices: strings under the display, a capped queue that
    /// lost three keys, RX interrupts on and the transmitter busy.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_devices_ --test-threads=1`"]
    fn shots_r_devices_edge() {
        for (theme, name) in [THEMES[0], THEMES[1]] {
            let mut shot = devices(theme, 1440.0, 900.0, STRINGS);
            shot.app(|app| {
                print(
                    app,
                    "The quick brown fox jumps over the lazy dog. The quick brown fox jumps over the lazy dog \
                     again, and long output wraps here instead of running off the edge...",
                );
                let devices = &mut app.machine.mem.devices;
                devices.write(RECEIVER_CONTROL, 2);
                devices.set_key_queue_cap(Some(16));
                for b in 0..19u8 {
                    devices.push_key(b'a' + b);
                }
            });
            quiet(&mut shot);
            save(&mut shot, &format!("devices_edge_{name}"));
        }
    }

    /// DockRunTopDevicesConfig: settings mode with the base menu open and
    /// the heap preset hovered.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_devices_ --test-threads=1`"]
    fn shots_r_devices_config() {
        for (theme, name) in THEMES {
            let mut shot = devices(theme, 1440.0, 900.0, SUN);
            shot.app(|app| {
                normal_state(app);
                app.panels.devices.settings = true;
                app.panels.bitmap.set_grid(true);
            });
            quiet(&mut shot);
            let mut face = Rect::NOTHING;
            shot.app(|app| face = app.panels.bitmap.base_face.unwrap_or(Rect::NOTHING));
            assert!(face.is_positive(), "the base combo was drawn");
            shot.click(face.center());
            // The heap row is the third row of the menu under the combo.
            let row = face.height() * 0.97;
            shot.hover(pos2(face.center().x, face.bottom() + 4.0 + 2.5 * row));
            save(&mut shot, &format!("devices_config_{name}"));
        }
    }

    /// DockRunTopDevicesKeys: typing goes to the program (two keys still
    /// waiting) and the custom base address is not word-aligned.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_devices_ --test-threads=1`"]
    fn shots_r_devices_keys() {
        for (theme, name) in THEMES {
            let mut shot = devices(theme, 1440.0, 900.0, SUN);
            shot.app(|app| {
                sunflower(app);
                print(app, "n? 12\n12! = 479001600\nn? 4");
                settle_tx(app);
                let bm = &mut app.settings.bitmap;
                app.panels.bitmap.submit_custom_text(bm, "0x10010002");
            });
            quiet(&mut shot);
            let mut capture = Rect::NOTHING;
            shot.app(|app| capture = app.panels.keyboard.capture_rect.unwrap_or(Rect::NOTHING));
            assert!(capture.is_positive(), "the capture area was drawn");
            shot.click(capture.center());
            for key in ["1", "2", "\n", "4", "5", "\n"] {
                if key == "\n" {
                    shot.key(Key::Enter, Modifiers::NONE);
                } else {
                    shot.type_text(key);
                }
            }
            shot.app(|app| {
                // The program read `1 2 Enter 4`.
                for _ in 0..4 {
                    app.machine.mem.devices.tick();
                    app.machine.mem.devices.read(RECEIVER_DATA);
                }
                // `5` moves into the receiver: RX ready, `5 ↵` still waiting.
                app.machine.mem.devices.tick();
            });
            shot.frames(3);
            shot.app(|app| assert_eq!(app.panels.devices.mode(), Mode::Keys));
            save(&mut shot, &format!("devices_keys_{name}"));
        }
    }
}
