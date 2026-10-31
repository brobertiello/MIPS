//! The README screenshots (DOCS, wave 11): the real app rendered headlessly
//! through [`crate::shots`], to `target/shots/docs/`. The PNGs are copied by
//! hand into `docs/screenshots/`.
//!
//! `factorial.asm` in Write (the editor at `fact`), Assemble (after F3, with a
//! breakpoint on the recursive `jal fact`, its row selected) and Run (paused at that breakpoint
//! after six F5 presses, three calls deep in fact(4)), at 1440 × 900 in Light,
//! Dark and Phosphor, plus Run at 1024 × 768 (the Compact layout). Toasts are
//! dismissed before each capture (R45). Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_docs_ --test-threads=1`.

use crate::commands::Command;
use crate::panels::Action;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers};
use mips_core::SourceLoc;

/// `fact:` in `examples/factorial.asm`.
const FACT_LINE: u32 = 76;
/// The recursive `jal fact` inside `fact`.
const RECURSIVE_JAL_LINE: u32 = 89;

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// Dismiss every toast card (R45), let the app settle, and save `name`.png.
fn save(shot: &mut Shot, name: &str) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
    shot.frames(3);
    shot.save(out_dir("docs").join(format!("{name}.png")));
}

/// `factorial.asm` through the three stages in a `width` × `height` window:
/// the editor at `fact` (Write), the build with a breakpoint on the recursive
/// call (F3, Assemble) and six breakpoint stops (F5, Run, paused).
fn stages(theme: ThemeChoice, width: f32, height: f32, tag: &str, write_and_assemble: bool) {
    let mut shot = Shot::new(width, height);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm");
    shot.app(|app| {
        assert_eq!(app.workbench.stage, Stage::Write);
        assert!(app.doc.text.lines().nth(FACT_LINE as usize - 1).is_some_and(|l| l.starts_with("fact:")));
        app.nav.editor_line = Some(SourceLoc { file: 0, line: FACT_LINE });
    });
    if write_and_assemble {
        save(&mut shot, &format!("write_{tag}"));
    }
    shot.key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        assert_eq!(app.workbench.stage, Stage::Assemble);
        let loc = SourceLoc { file: 0, line: RECURSIVE_JAL_LINE };
        app.shell.commands.push(Command::Act(Action::ToggleBreakpointAtLine(loc)));
    });
    shot.frames(2);
    shot.app(|app| {
        assert_eq!(app.machine.breakpoints.len(), 1, "one breakpoint on the recursive jal");
        // Select the breakpoint's row, as a click does, and scroll the Listing to it, so the
        // capture shows the breakpoint dot (WbAssemble shows a selected row too).
        let bp = *app.machine.breakpoints.iter().next().expect("one breakpoint");
        app.panels.text_segment.select(bp);
        app.nav.text_addr = Some(bp);
    });
    if write_and_assemble {
        save(&mut shot, &format!("assemble_{tag}"));
    }
    // fact(2) stops once, fact(3) twice, fact(4) three times: the sixth stop is in fact(2), called
    // from fact(3) and fact(4), about to call fact(1).
    for _ in 0..6 {
        shot.key(Key::F5, Modifiers::NONE);
    }
    shot.app(|app| {
        assert_eq!(app.workbench.stage, Stage::Run);
        assert!(!app.run.running, "paused at the breakpoint");
        assert_eq!(app.machine.call_stack().len(), 3, "three calls deep: main → fact(4) → fact(3) → fact(2)");
    });
    save(&mut shot, &format!("run_{tag}"));
}

/// Write, Assemble and Run at 1440 × 900 in every theme.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_docs_ --test-threads=1`"]
fn shots_docs_stages_1440() {
    for (theme, name) in THEMES {
        stages(theme, 1440.0, 900.0, name, true);
    }
}

/// Run at 1024 × 768 (Compact: merged dock, console drawer), in Light.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_docs_ --test-threads=1`"]
fn shots_docs_run_1024() {
    stages(ThemeChoice::Light, 1024.0, 768.0, "light_1024", false);
}
