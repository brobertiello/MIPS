//! Shots of the Settings window (PLAN §0 rule 14), to `target/shots/settings/`,
//! over the boards' Run stage (factorial, 52 steps, paused):
//!
//! * `machine_{light,dark,phosphor}.png`: `5-windows/WinSettings.png`.
//! * `args.png`: `WinSettingsArgs.png` (an unclosed quote, a program loaded with data.txt).
//! * `assembler.png`: `WinSettingsAssembler.png` (pointer on the pseudo row).
//! * `editor.png`: `WinSettingsEditor.png`; `display.png`: `WinSettingsDisplay.png`.
//! * `machine_960.png`, `display_960.png`: the same window at 960 × 600.
//! * `focus_history.png`: opened at Step-back history from a code banner;
//!   `focus_history_flash.png`: the same with the row's flash held on.
//! * `focus_key_queue_960.png`: opened at the key-queue row at 960 × 600.
//!
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_settings_ --test-threads=1`.

use super::SettingsField;
use crate::panels::Action;
use crate::settings::{SettingsFocus, SettingsPage, ThemeChoice};
use crate::shots::{Shot, out_dir};
use eframe::egui::{self, pos2};

/// Close every toast (R45), so the shot shows the window only.
fn dismiss_toasts(shot: &mut Shot) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
}

/// The boards' state: factorial assembled and stepped 52 times, paused in Run.
fn run_paused(width: f32, height: f32, theme: ThemeChoice, args: &[&str]) -> Shot {
    let mut shot = Shot::new(width, height);
    let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.settings.machine.program_args = args;
    });
    shot.example("factorial.asm").key(egui::Key::F3, egui::Modifiers::NONE);
    for _ in 0..52 {
        shot.key(egui::Key::F7, egui::Modifiers::NONE);
    }
    dismiss_toasts(&mut shot);
    shot
}

/// Open the window on `page` and let it settle.
fn open(shot: &mut Shot, page: SettingsPage) {
    shot.app(|app| app.shell.windows.settings_ui.open(Some(page), None)).frames(3);
}

/// The rect of a row drawn last frame.
fn row_rect(shot: &mut Shot, field: SettingsField) -> egui::Rect {
    let mut rect = None;
    shot.app(|app| {
        rect = app.shell.windows.settings_ui.rows.rects.iter().find(|(f, _)| *f == field).map(|(_, r)| *r);
    });
    rect.unwrap_or_else(|| panic!("no row {field:?}"))
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_settings_ --test-threads=1`"]
fn shots_settings_pages() {
    let dir = out_dir("settings");
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = run_paused(1440.0, 900.0, theme, &[]);
        open(&mut shot, SettingsPage::Machine);
        shot.save(dir.join(format!("machine_{name}.png")));
    }
    let mut shot = run_paused(1440.0, 900.0, ThemeChoice::Light, &[]);
    for (page, name) in [(SettingsPage::Editor, "editor"), (SettingsPage::Display, "display")] {
        open(&mut shot, page);
        shot.save(dir.join(format!("{name}.png")));
    }
    open(&mut shot, SettingsPage::Assembler);
    let pseudo = row_rect(&mut shot, SettingsField::AllowPseudo);
    shot.hover(pos2(pseudo.left() + 200.0, pseudo.center().y));
    shot.save(dir.join("assembler.png"));
    shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Dark)).frames(2);
    open(&mut shot, SettingsPage::Display);
    shot.save(dir.join("display_dark.png"));
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_settings_ --test-threads=1`"]
fn shots_settings_args() {
    let dir = out_dir("settings");
    let mut shot = run_paused(1440.0, 900.0, ThemeChoice::Light, &["data.txt"]);
    shot.app(|app| app.settings.machine.program_args = vec!["input.txt".into(), "-v".into()]);
    open(&mut shot, SettingsPage::ProgramArguments);
    shot.app(|app| app.shell.windows.settings_ui.args_text = "input.txt -v \"hello world".into()).frames(2);
    shot.save(dir.join("args.png"));
    shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Phosphor)).frames(2);
    shot.save(dir.join("args_phosphor.png"));
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_settings_ --test-threads=1`"]
fn shots_settings_narrow_and_focus() {
    let dir = out_dir("settings");
    let mut shot = run_paused(960.0, 600.0, ThemeChoice::Light, &[]);
    open(&mut shot, SettingsPage::Machine);
    shot.save(dir.join("machine_960.png"));
    open(&mut shot, SettingsPage::Display);
    shot.save(dir.join("display_960.png"));
    // Opened from a banner's "Open Settings" at Step-back history: the row flashes.
    shot.app(|app| {
        app.shell.windows.settings_ui.open = false;
        app.actions.push(Action::OpenSettingsAt(SettingsFocus::KeyQueueCap));
    });
    shot.frames(3);
    shot.save(dir.join("focus_key_queue_960.png"));
    let mut shot = run_paused(1440.0, 900.0, ThemeChoice::Light, &[]);
    shot.app(|app| app.actions.push(Action::OpenSettingsAt(SettingsFocus::StepBackHistory))).frames(3);
    shot.save(dir.join("focus_history.png"));
    // The shot settles after the 1.5 s flash; hold it at full strength to show it.
    shot.app(|app| app.shell.windows.settings_ui.flash_until = f64::INFINITY);
    shot.save(dir.join("focus_history_flash.png"));
}
