//! Shots of the syscall dialogs and the unsaved-changes prompt (PLAN §0 rule
//! 14), to `target/shots/dialogs_a/`:
//!
//! * `confirm_{light,dark,phosphor}.png`: `5-windows/WinConfirm.png` (syscall 50 over the Run stage).
//! * `input_{light,dark,phosphor}.png`: `WinInputDialog.png` (syscall 54, the board's 21-character
//!   name in a 20-byte buffer); `input_ok_light.png`: a short valid name.
//! * `message_light.png`: `WinMessage.png` (syscall 56); `message_{error,info,warning,question,plain}.png`:
//!   the icon kinds of syscall 55.
//! * `confirm_960.png`, `unsaved_960.png`: both at 960 × 600 (inside the workspace, R25).
//! * `unsaved_exit_{light,dark,phosphor}.png`: `WinUnsavedExit.png`; `unsaved_open.png`:
//!   `3-states/WbWriteUnsaved.png`; `unsaved_new.png`, `unsaved_example.png`, `unsaved_untitled.png`:
//!   the board's other variants.
//!
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_dialogs_a_ --test-threads=1`.

use crate::dialogs::PendingOp;
use crate::document::Document;
use crate::examples::EXAMPLES;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use eframe::egui;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

/// Close every toast (R45), so the shot shows the dialog only.
fn dismiss_toasts(shot: &mut Shot) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
}

/// A fact.asm-like program that prints its title, then asks with syscall
/// `service` (its arguments set up by `args`).
fn program(service: u32, args: &str) -> String {
    format!(
        "# fact.asm: recursive factorial with a dialog\n        .data\ns_title: .asciiz \"Recursive factorial\\n\"\n\
         q:      .asciiz \"Save your high score?\"\nnm:     .asciiz \"Enter your name:\"\n\
         sc:     .asciiz \"Your score: \"\ndone:   .asciiz \"Done.\"\nbuf:    .space 20\n\n        .text\n\
         \x20       .globl main\nmain:   la    $a0, s_title\n        li    $v0, 4\n        syscall\n\
         ask:    li    $v0, {service}\n{args}        syscall\n        move  $s0, $v0\n        li    $v0, 10\n\
         \x20       syscall\n"
    )
}

/// The program assembled and run until its dialog waits, in `theme`.
fn waiting(theme: ThemeChoice, size: egui::Vec2, service: u32, args: &str) -> Shot {
    let mut shot = Shot::new(size.x, size.y);
    let src = program(service, args);
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.settings.run_speed = 0;
        app.shell.example_name = None;
        app.doc = Document::new(src, None);
    });
    shot.key(egui::Key::F3, egui::Modifiers::NONE).key(egui::Key::F5, egui::Modifiers::NONE);
    let mut waits = false;
    shot.app(|app| waits = app.machine.pending_request().is_some_and(|r| !r.is_console()));
    assert!(waits, "the dialog waits");
    dismiss_toasts(&mut shot);
    shot.frames(3);
    shot
}

const CONFIRM: &str = "        la    $a0, q\n";
const INPUT: &str = "        la    $a0, nm\n        la    $a1, buf\n        li    $a2, 20\n";
const VALUE: &str = "        la    $a0, sc\n        li    $a1, 42\n";

fn themes() -> [(ThemeChoice, &'static str); 3] {
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
}

const BOARD: egui::Vec2 = egui::vec2(1440.0, 900.0);
const SMALL: egui::Vec2 = egui::vec2(960.0, 600.0);

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_dialogs_a_ --test-threads=1`"]
fn shots_dialogs_a_syscall() {
    let dir = out_dir("dialogs_a");
    for (theme, name) in themes() {
        waiting(theme, BOARD, 50, CONFIRM).save(dir.join(format!("confirm_{name}.png")));
        let mut shot = waiting(theme, BOARD, 54, INPUT);
        shot.type_text("Ana María Gómez-López").frames(2);
        shot.save(dir.join(format!("input_{name}.png")));
    }
    let mut shot = waiting(ThemeChoice::Light, BOARD, 54, INPUT);
    shot.type_text("Ana").frames(2);
    shot.save(dir.join("input_ok_light.png"));
    waiting(ThemeChoice::Light, BOARD, 56, VALUE).save(dir.join("message_light.png"));
    for (kind, name) in [(0, "error"), (1, "info"), (2, "warning"), (3, "question"), (9, "plain")] {
        let args = format!("        la    $a0, done\n        li    $a1, {kind}\n");
        waiting(ThemeChoice::Light, BOARD, 55, &args).save(dir.join(format!("message_{name}.png")));
    }
    waiting(ThemeChoice::Light, SMALL, 50, CONFIRM).save(dir.join("confirm_960.png"));
}

/// The board's fact.asm: factorial saved to a temporary file at `saved_at`,
/// then edited in six places.
fn edited(theme: ThemeChoice, size: egui::Vec2, path: Option<PathBuf>) -> Shot {
    let example = EXAMPLES.iter().find(|e| e.file_name == "factorial.asm").expect("factorial example");
    let mut shot = Shot::new(size.x, size.y);
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.shell.example_name = None;
        let mut doc = Document::new(example.source.to_string(), path.clone());
        if path.is_some() {
            doc.mark_saved(SystemTime::now() - Duration::from_secs(25 * 60));
        }
        let lines: Vec<String> = doc
            .text
            .lines()
            .enumerate()
            .map(|(i, l)| if i % 4 == 2 && i < 24 { format!("{l}  # edited") } else { l.to_string() })
            .collect();
        doc.text = lines.join("\n") + "\n";
        doc.mark_edited();
        app.doc = doc;
    });
    dismiss_toasts(&mut shot);
    shot
}

fn prompt(shot: &mut Shot, op: PendingOp) {
    shot.app(|app| app.shell.windows.pending = Some(op)).frames(3);
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_dialogs_a_ --test-threads=1`"]
fn shots_dialogs_a_unsaved() {
    let dir = out_dir("dialogs_a");
    let tmp = std::env::temp_dir().join(format!("mips-gui-dialogs-a-{}", std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let fact = tmp.join("fact.asm");
    let example = EXAMPLES.iter().position(|e| e.file_name == "factorial.asm").unwrap();
    std::fs::write(&fact, EXAMPLES[example].source).unwrap();
    for (theme, name) in themes() {
        let mut shot = edited(theme, BOARD, Some(fact.clone()));
        prompt(&mut shot, PendingOp::Exit);
        shot.save(dir.join(format!("unsaved_exit_{name}.png")));
    }
    let mut shot = edited(ThemeChoice::Light, BOARD, Some(fact.clone()));
    prompt(&mut shot, PendingOp::OpenPath(tmp.join("lab2.asm")));
    shot.save(dir.join("unsaved_open.png"));
    prompt(&mut shot, PendingOp::New);
    shot.save(dir.join("unsaved_new.png"));
    prompt(&mut shot, PendingOp::OpenExample(example));
    shot.save(dir.join("unsaved_example.png"));
    let mut shot = edited(ThemeChoice::Light, BOARD, None);
    prompt(&mut shot, PendingOp::Exit);
    shot.save(dir.join("unsaved_untitled.png"));
    let mut shot = edited(ThemeChoice::Light, SMALL, Some(fact.clone()));
    prompt(&mut shot, PendingOp::Exit);
    shot.save(dir.join("unsaved_960.png"));
    std::fs::remove_dir_all(&tmp).unwrap();
}
