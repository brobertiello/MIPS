//! Shots of the Reference window (PLAN §0 rule 14): the WinReference board
//! (Functions and the Stack over Write) in three themes, the "Who saves
//! what" table, a search, the Instructions tab and the 960 × 600 window.
//!
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_refwin_ --test-threads=1`.

use crate::panels::RefTarget;
use crate::panels::reference::RefTab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use eframe::egui;

/// Close every toast (R45), so the shot shows the window only.
fn dismiss_toasts(shot: &mut Shot) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
}

/// The board's state: factorial open in Write, the window on `topic`.
fn board(width: f32, height: f32, theme: ThemeChoice, topic: &str) -> Shot {
    let mut shot = Shot::new(width, height);
    shot.app(|app| app.settings.set_theme_choice(theme));
    shot.example("factorial.asm");
    dismiss_toasts(&mut shot);
    let target = RefTarget::Topic(topic.to_string());
    shot.app(|app| app.shell.windows.reference_window.open(Some(target))).frames(4);
    shot
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_refwin_ --test-threads=1`"]
fn shots_refwin_board() {
    let dir = out_dir("refwin");
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = board(1440.0, 900.0, theme, "functions-and-the-stack");
        shot.save(dir.join(format!("win_reference_{name}.png")));
        // The end of the page: the board's action row.
        shot.app(|app| app.shell.windows.reference_window.browser.scroll_page_to(100_000.0)).frames(4);
        shot.save(dir.join(format!("win_reference_actions_{name}.png")));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_refwin_ --test-threads=1`"]
fn shots_refwin_table() {
    let dir = out_dir("refwin");
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = board(1440.0, 900.0, theme, "registers-and-conventions");
        // Scroll the page down to the "Who saves what" section.
        shot.app(|app| app.shell.windows.reference_window.browser.scroll_page_to(1080.0)).frames(4);
        shot.save(dir.join(format!("who_saves_what_{name}.png")));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_refwin_ --test-threads=1`"]
fn shots_refwin_search_tabs_and_narrow() {
    let dir = out_dir("refwin");
    let mut shot = board(1440.0, 900.0, ThemeChoice::Light, "functions-and-the-stack");
    shot.app(|app| app.shell.windows.reference_window.open(Some(RefTarget::Search("print".into())))).frames(4);
    shot.save(dir.join("search_print.png"));
    shot.key(egui::Key::Escape, egui::Modifiers::NONE).frames(2);
    shot.app(|app| app.shell.windows.reference_window.browser.set_tab(RefTab::Instructions)).frames(2);
    shot.app(|app| app.shell.windows.reference_window.open(Some(RefTarget::Instruction(mips_core::isa::Op::Lw))));
    shot.frames(4);
    shot.save(dir.join("instruction_lw.png"));

    let mut shot = board(960.0, 600.0, ThemeChoice::Light, "functions-and-the-stack");
    shot.save(dir.join("win_reference_960.png"));
    let mut shot = board(1440.0, 900.0, ThemeChoice::Dark, "functions-and-the-stack");
    shot.app(|app| app.shell.windows.reference_window.browser.set_tab(RefTab::Syscalls)).frames(3);
    shot.save(dir.join("syscalls_dark.png"));
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_refwin_ --test-threads=1`"]
fn shots_refwin_header_help() {
    let dir = out_dir("refwin");
    let mut shot = Shot::new(1440.0, 900.0);
    shot.example("factorial.asm");
    dismiss_toasts(&mut shot);
    // The header's "?" (right end of the header) opens the window.
    shot.click(egui::pos2(1402.0, 27.0)).frames(4);
    shot.app(|app| assert!(app.shell.windows.reference_window.open, "the header ? opens the Reference window"));
    shot.save(dir.join("header_help.png"));
}
