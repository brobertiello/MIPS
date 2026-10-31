//! Shots of the polished Write and Assemble surfaces (PLAN §0 rule 14), to
//! `target/shots/polish_write/`:
//!
//! * `write_*`: `1-wb/WbWrite.png` (find bar focused, the caret line tinted,
//!   results for “l” in the Reference dock), in three themes.
//! * `navigate_light`: `4-more/WbWriteNavigate.png` (the go-to bar).
//! * `assemble_{report,labels,layout,encoding}_*`: `1-wb/WbAssemble.png` and
//!   the `DockAssemble*` boards.
//! * `assemble_{warnings,stale,failed}_light`: `4-more/WbAssembleWarnings.png`,
//!   `3-states/WbAssembleStale.png`, `3-states/WbAssembleFailed.png`.
//! * `{write,assemble}_{1024,960}_light`, `assemble_1024_24pt_light`: narrow
//!   windows and large text (`2-system/SysNarrow1024.png`).
//!
//! Toasts are dismissed before each capture (R45). Run them one at a time (R24):
//! `cargo test -p mips-gui --lib -- --ignored shots_polish_write_ --test-threads=1`.

use crate::app::MipsApp;
use crate::commands::Command;
use crate::panels::editor::EditorRequest;
use crate::panels::reference::dock::shots::FACT;
use crate::panels::{Action, Tab};
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers};
use mips_core::SourceLoc;

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// Close every toast (R45).
fn dismiss_toasts(app: &mut MipsApp) {
    let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
    for id in ids {
        app.shell.notifier.dismiss(id);
    }
}

/// The board's fact.asm, edited, in `theme` at `w` × `h`.
fn fact(theme: ThemeChoice, w: f32, h: f32, text: &str) -> Shot {
    let mut shot = Shot::new(w, h);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app| {
        app.doc.text = text.to_string();
        app.doc.path = None;
        app.doc.mark_edited();
    });
    shot.frames(3);
    shot
}

fn save(shot: &mut Shot, name: &str) {
    shot.app(dismiss_toasts).frames(3);
    shot.save(out_dir("polish_write").join(format!("{name}.png")));
}

/// The caret on line 40, the Reference dock searching “l”, the find bar open on `$sp`.
fn write_board(shot: &mut Shot) {
    shot.app(|app| {
        app.shell.commands.push(Command::Act(Action::GotoSource(SourceLoc::new(0, 40))));
        app.workbench.focus(Tab::Reference);
        app.panels.reference.query = "l".into();
    });
    shot.frames(4);
    shot.app(|app| app.panels.editor.request(EditorRequest::Find)).frames(2).type_text("$sp").frames(30);
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_write_ --test-threads=1`"]
fn shots_polish_write_write() {
    for (theme, name) in THEMES {
        let mut shot = fact(theme, 1440.0, 900.0, FACT);
        write_board(&mut shot);
        save(&mut shot, &format!("write_{name}"));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_write_ --test-threads=1`"]
fn shots_polish_write_navigate() {
    let mut shot = fact(ThemeChoice::Light, 1440.0, 900.0, FACT);
    shot.app(|app| {
        app.shell.commands.push(Command::Act(Action::GotoSource(SourceLoc::new(0, 30))));
        app.workbench.focus(Tab::Outline);
    });
    shot.frames(30);
    shot.app(|app| app.panels.editor.request(EditorRequest::GotoLine)).frames(2).type_text("120").frames(4);
    save(&mut shot, "navigate_light");
}

/// Assemble (F3), then show the Assemble stage with `tab` in front.
fn assemble_and_show(shot: &mut Shot, tab: Tab) {
    shot.key(Key::F3, Modifiers::NONE);
    show(shot, tab);
}

fn show(shot: &mut Shot, tab: Tab) {
    shot.app(|app| {
        app.workbench.switch(Stage::Assemble);
        app.workbench.focus(tab);
    })
    .frames(3);
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_write_ --test-threads=1`"]
fn shots_polish_write_assemble() {
    for (theme, name) in THEMES {
        let mut shot = fact(theme, 1440.0, 900.0, FACT);
        assemble_and_show(&mut shot, Tab::Report);
        save(&mut shot, &format!("assemble_report_{name}"));
        for (tab, tab_name) in [(Tab::Symbols, "labels"), (Tab::MemoryLayout, "layout"), (Tab::Encoding, "encoding")] {
            if theme != ThemeChoice::Light && tab != Tab::Symbols {
                continue;
            }
            show(&mut shot, tab);
            save(&mut shot, &format!("assemble_{tab_name}_{name}"));
        }
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_write_ --test-threads=1`"]
fn shots_polish_write_assemble_states() {
    // Warnings: `.ent` is accepted and ignored with a warning.
    let mut shot = fact(ThemeChoice::Light, 1440.0, 900.0, &format!("        .ent main\n{FACT}"));
    assemble_and_show(&mut shot, Tab::Report);
    save(&mut shot, "assemble_warnings_light");
    // Stale: edited after assembling.
    let mut shot = fact(ThemeChoice::Light, 1440.0, 900.0, FACT);
    shot.key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        app.doc.text =
            FACT.replace("li      $v0, 1                # base case", "li      $v0, 2                # base case");
        app.doc.mark_edited();
    });
    show(&mut shot, Tab::Report);
    save(&mut shot, "assemble_stale_light");
    // Failed: an unknown label.
    let mut shot = fact(
        ThemeChoice::Light,
        1440.0,
        900.0,
        &FACT.replace("jal     fact                  # v0", "jal     fac                   # v0"),
    );
    assemble_and_show(&mut shot, Tab::Report);
    save(&mut shot, "assemble_failed_light");
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_write_ --test-threads=1`"]
fn shots_polish_write_narrow() {
    for (w, h) in [(1024.0, 768.0), (960.0, 600.0)] {
        let mut shot = fact(ThemeChoice::Light, w, h, FACT);
        write_board(&mut shot);
        save(&mut shot, &format!("write_{w}_light"));
        shot.key(Key::Escape, Modifiers::NONE);
        assemble_and_show(&mut shot, Tab::Report);
        save(&mut shot, &format!("assemble_{w}_light"));
    }
    for (w, h) in [(1024.0, 768.0), (1440.0, 900.0)] {
        let mut shot = fact(ThemeChoice::Light, w, h, &format!("        .ent main\n{FACT}"));
        shot.app(|app| {
            app.settings.font_size = 24.0;
            app.settings.code_font_size = 24.0;
        });
        assemble_and_show(&mut shot, Tab::Report);
        save(&mut shot, &format!("assemble_{w}_24pt_light"));
        shot.app(|app| app.workbench.switch(Stage::Write)).frames(3);
        save(&mut shot, &format!("write_{w}_24pt_light"));
    }
}
