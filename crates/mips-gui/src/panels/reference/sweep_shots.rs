//! SWEEP's shots (PLAN §0 rule 14): the Reference detail pages after their
//! text moved onto the `wb::text` roles (R90), the Assemble Listing without
//! its old Run-stage branches, and Phosphor's scanlines drawn by the kit
//! alone. Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_sweep_ --test-threads=1`.

use crate::panels::RefTarget;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers};
use mips_core::isa::Op;

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// Close every toast (R45).
fn quiet(shot: &mut Shot) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
    shot.frames(3);
}

/// Factorial in Write, in `theme`, at 1440 × 900.
fn factorial(theme: ThemeChoice) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme));
    shot.example("factorial.asm");
    quiet(&mut shot);
    shot
}

/// The Reference window on `target`.
fn page(shot: &mut Shot, target: RefTarget) {
    shot.app(|app| app.shell.windows.reference_window.open(Some(target))).frames(4);
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_sweep_ --test-threads=1`"]
fn shots_sweep_reference_pages() {
    let dir = out_dir("sweep");
    for (theme, name) in THEMES {
        let mut shot = factorial(theme);
        page(&mut shot, RefTarget::Instruction(Op::Addi));
        shot.save(dir.join(format!("ref_instruction_addi_{name}.png")));
        // The encoding diagram and field table further down.
        shot.app(|app| app.shell.windows.reference_window.browser.scroll_page_to(520.0)).frames(4);
        shot.save(dir.join(format!("ref_instruction_addi_encoding_{name}.png")));
    }
    let mut shot = factorial(ThemeChoice::Light);
    for (target, name) in [
        (RefTarget::Pseudo("blt".into()), "pseudo_blt"),
        (RefTarget::Directive(".word".into()), "directive_word"),
        (RefTarget::Syscall(4), "syscall_4"),
        (RefTarget::Register("$sp".into()), "register_sp"),
    ] {
        page(&mut shot, target);
        shot.save(dir.join(format!("ref_{name}.png")));
    }
    // The register page with a program loaded (its current value).
    shot.key(Key::F3, Modifiers::NONE);
    quiet(&mut shot);
    page(&mut shot, RefTarget::Register("$sp".into()));
    shot.save(dir.join("ref_register_sp_loaded.png"));
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_sweep_ --test-threads=1`"]
fn shots_sweep_listing_and_scanlines() {
    let dir = out_dir("sweep");
    // WbAssemble: the static build view, then the live view after a few steps.
    let mut shot = factorial(ThemeChoice::Light);
    shot.key(Key::F3, Modifiers::NONE);
    shot.app(|app| app.workbench.switch(Stage::Assemble));
    quiet(&mut shot);
    shot.save(dir.join("assemble_listing.png"));
    for _ in 0..3 {
        shot.key(Key::F7, Modifiers::NONE);
    }
    shot.app(|app| app.workbench.switch(Stage::Assemble));
    quiet(&mut shot);
    shot.save(dir.join("assemble_listing_live.png"));
    // Phosphor's scanlines and vignette over the Run stage and over a modal.
    let mut shot = factorial(ThemeChoice::Phosphor);
    shot.key(Key::F3, Modifiers::NONE);
    for _ in 0..12 {
        shot.key(Key::F7, Modifiers::NONE);
    }
    shot.app(|app| app.workbench.switch(Stage::Run));
    quiet(&mut shot);
    shot.save(dir.join("run_phosphor.png"));
    page(&mut shot, RefTarget::Topic("functions-and-the-stack".into()));
    shot.save(dir.join("run_phosphor_reference.png"));
}
