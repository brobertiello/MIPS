//! Shots of Help ▸ Keyboard shortcuts and About (PLAN §0 rule 14), to
//! `target/shots/dialogs_b/`, over the boards' Run stage (factorial, 52
//! steps, paused; toasts dismissed, R45):
//!
//! * `shortcuts_{light,dark,phosphor}.png`: `5-windows/WinShortcuts.png`.
//! * `about_light.png`, `about_dark.png`: Help ▸ About MIPS/LAB.
//! * `shortcuts_960.png`, `about_960.png`: at 960 × 600.
//!
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_dialogs_b_ --test-threads=1`.

use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use eframe::egui;

/// The boards' state: factorial assembled and stepped 52 times, paused in Run, no toasts.
fn run_paused(width: f32, height: f32, theme: ThemeChoice) -> Shot {
    let mut shot = Shot::new(width, height);
    shot.app(|app| app.settings.set_theme_choice(theme));
    shot.example("factorial.asm").key(egui::Key::F3, egui::Modifiers::NONE);
    for _ in 0..52 {
        shot.key(egui::Key::F7, egui::Modifiers::NONE);
    }
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
    shot
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_dialogs_b_ --test-threads=1`"]
fn shots_dialogs_b_shortcuts() {
    let dir = out_dir("dialogs_b");
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = run_paused(1440.0, 900.0, theme);
        shot.app(|app| app.shell.windows.show_shortcuts = true).frames(3);
        shot.save(dir.join(format!("shortcuts_{name}.png")));
        if theme != ThemeChoice::Phosphor {
            shot.app(|app| {
                app.shell.windows.show_shortcuts = false;
                app.shell.windows.show_about = true;
            });
            shot.frames(3).save(dir.join(format!("about_{name}.png")));
        }
    }
    let mut shot = run_paused(960.0, 600.0, ThemeChoice::Light);
    shot.app(|app| app.shell.windows.show_shortcuts = true).frames(3);
    shot.save(dir.join("shortcuts_960.png"));
    shot.app(|app| {
        app.shell.windows.show_shortcuts = false;
        app.shell.windows.show_about = true;
    });
    shot.frames(3).save(dir.join("about_960.png"));
}
