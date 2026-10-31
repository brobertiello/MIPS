//! POLISH-SHELL shots (PLAN §0 rule 14), to `target/shots/polish_shell/`,
//! over the boards' Run stage (factorial, 52 steps, paused; toasts
//! dismissed, R45) unless named otherwise:
//!
//! * `{write,assemble,run}_{light,dark,phosphor}.png`: 1-wb/WbWrite,
//!   WbAssemble, WbRun; 2-system/SysRunDark, SysRunPhosphor.
//! * `run_1280.png`, `run_1024.png`: 2-system/SysNarrow1280, SysNarrow1024.
//! * `{write,assemble,run}_960_24pt.png`: the header at 960 px and 24 pt.
//! * `app_menu.png`, `app_menu_1024.png`, `app_menu_960.png`: 5-windows/WbWindow,
//!   and the narrow menu wrapped into fewer columns (R59).
//! * `statistics_{light,phosphor}.png`: 5-windows/WinStatistics, wider with
//!   the text so both footer captions fit (R74).
//! * `licenses_about_phosphor.png`: Licenses opens About over the shortcuts,
//!   with the scanlines over both modals (R74, R82).
//! * `{window}_960.png`: every window at 960 × 600.
//!
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_polish_shell_ --test-threads=1`.

use crate::commands::{Command, ShellWindow};
use crate::dialogs::PendingOp;
use crate::panels::Action;
use crate::settings::{SettingsPage, ThemeChoice};
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui;
use mips_core::{IoRequest, Status};

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

fn dismiss_toasts(shot: &mut Shot) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
}

/// Factorial in Write (edited), then optionally assembled and stepped `steps` times.
fn factorial(width: f32, height: f32, theme: ThemeChoice, stage: Stage) -> Shot {
    let mut shot = Shot::new(width, height);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm");
    if stage != Stage::Write {
        shot.key(egui::Key::F3, egui::Modifiers::NONE);
    }
    if stage == Stage::Run {
        for _ in 0..52 {
            shot.key(egui::Key::F7, egui::Modifiers::NONE);
        }
    }
    shot.app(|app| assert_eq!(app.workbench.stage, stage));
    dismiss_toasts(&mut shot);
    shot.frames(2);
    shot
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_shell_ --test-threads=1`"]
fn shots_polish_shell_stages() {
    let dir = out_dir("polish_shell");
    for (theme, name) in THEMES {
        for (stage, s) in [(Stage::Write, "write"), (Stage::Assemble, "assemble"), (Stage::Run, "run")] {
            factorial(1440.0, 900.0, theme, stage).save(dir.join(format!("{s}_{name}.png")));
        }
    }
    factorial(1280.0, 800.0, ThemeChoice::Light, Stage::Run).save(dir.join("run_1280.png"));
    factorial(1024.0, 768.0, ThemeChoice::Light, Stage::Run).save(dir.join("run_1024.png"));
    for (stage, s) in [(Stage::Write, "write"), (Stage::Assemble, "assemble"), (Stage::Run, "run")] {
        let mut shot = factorial(960.0, 600.0, ThemeChoice::Light, stage);
        shot.app(|app| {
            app.settings.font_size = 24.0;
            app.settings.code_font_size = 24.0;
        });
        shot.frames(3).save(dir.join(format!("{s}_960_24pt.png")));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_shell_ --test-threads=1`"]
fn shots_polish_shell_menus() {
    let dir = out_dir("polish_shell");
    for (w, h, name) in [(1440.0, 900.0, "app_menu"), (1024.0, 768.0, "app_menu_1024"), (960.0, 600.0, "app_menu_960")]
    {
        let mut shot = factorial(w, h, ThemeChoice::Light, Stage::Run);
        let mut logo = egui::Pos2::ZERO;
        shot.app(|app| logo = app.shell.logo.center());
        shot.click(logo).frames(3);
        shot.save(dir.join(format!("{name}.png")));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_shell_ --test-threads=1`"]
fn shots_polish_shell_windows() {
    let dir = out_dir("polish_shell");
    for (theme, name) in [THEMES[0], THEMES[2]] {
        let mut shot = factorial(1440.0, 900.0, theme, Stage::Run);
        shot.app(|app| app.actions.push(Action::ShowStatistics)).frames(4);
        shot.save(dir.join(format!("statistics_{name}.png")));
    }
    // Licenses opens About over the shortcuts (R82), the scanlines over both (R74).
    let mut shot = factorial(1440.0, 900.0, ThemeChoice::Phosphor, Stage::Run);
    shot.app(|app| app.shell.commands.push(Command::OpenWindow(ShellWindow::Shortcuts))).frames(4);
    shot.app(|app| {
        app.shell.windows.show_about = true;
        app.shell.commands.push(Command::OpenWindow(ShellWindow::About));
    });
    shot.frames(4).save(dir.join("licenses_about_phosphor.png"));

    type Open = fn(&mut crate::app::MipsApp);
    let windows: [(&str, Open); 12] = [
        ("settings", |a| a.shell.windows.settings_ui.open(Some(SettingsPage::Machine), None)),
        ("welcome", |a| a.shell.windows.show_welcome = true),
        ("shortcuts", |a| a.shell.windows.show_shortcuts = true),
        ("about", |a| a.shell.windows.show_about = true),
        ("unsaved", |a| a.shell.windows.pending = Some(PendingOp::Exit)),
        ("breakpoints", |a| a.actions.push(Action::ShowBreakpoints)),
        ("statistics", |a| a.actions.push(Action::ShowStatistics)),
        ("range", |a| {
            a.shell.windows.range_dialog.open_with(None, None);
        }),
        ("export_sheet", |a| a.actions.push(Action::OpenExportSheet(None))),
        ("reference", |a| a.shell.commands.push(Command::OpenWindow(ShellWindow::Reference(None)))),
        ("confirm", |a| a.machine.status = Status::WaitingForInput(IoRequest::Confirm { message: "Again?".into() })),
        ("input", |a| {
            a.machine.status = Status::WaitingForInput(IoRequest::InputInt { message: "How many numbers?".into() })
        }),
    ];
    for (name, open) in windows {
        let mut shot = factorial(960.0, 600.0, ThemeChoice::Light, Stage::Run);
        shot.app(open).frames(6);
        shot.save(dir.join(format!("{name}_960.png")));
    }
}
