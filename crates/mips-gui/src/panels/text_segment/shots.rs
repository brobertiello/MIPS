//! Shots of the Listing boards (PLAN §0 rule 14), rendered from the real app
//! to `target/shots/a_listing/`:
//!
//! * `assemble_ok_*`: `1-wb/WbAssemble.png` (a selected row, a breakpoint).
//! * `assemble_failed_*`: `3-states/WbAssembleFailed.png` (the kept build, D18).
//! * `assemble_stale_*`: `3-states/WbAssembleStale.png`.
//! * `assemble_warnings_*`: `4-more/WbAssembleWarnings.png`.
//! * `assemble_includemissing_*`: `4-more/WbAssembleIncludeMissing.png`.
//! * `assemble_data_*`, `assemble_running_*` and `assemble_1024_*`: the .data
//!   view with Hex + binary, the running look (PC row, Follow PC, go-to box),
//!   and the narrow window.
//!
//! Run them one at a time (R24):
//! `cargo test -p mips-gui --lib -- --ignored shots_a_listing_ --test-threads=1`.

use crate::app::MipsApp;
use crate::panels::ListingSegment;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use eframe::egui::{Key, Modifiers};
use mips_core::SourceLoc;

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// The factorial example assembled (F3), in `theme`, at `width` × 900.
fn assembled(theme: ThemeChoice, width: f32) -> Shot {
    let mut shot = Shot::new(width, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").key(Key::F3, Modifiers::NONE);
    shot
}

/// The address of the first word of `line` of the loaded program.
fn line_addr(app: &MipsApp, line: u32) -> u32 {
    app.machine
        .program
        .as_ref()
        .and_then(|p| p.first_address_for_line(SourceLoc::new(0, line)))
        .expect("code on that line")
}

/// Replace `text` with the edited source and mark it edited.
fn edit(app: &mut MipsApp, f: impl FnOnce(&str) -> String) {
    app.doc.text = f(&app.doc.text);
    app.doc.mark_edited();
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_listing_ --test-threads=1`"]
fn shots_a_listing_ok() {
    for (theme, name) in THEMES {
        let mut shot = assembled(theme, 1440.0);
        shot.app(|app| {
            // A breakpoint and a selected row in view, as on the board.
            let syscall = line_addr(app, 53);
            app.machine.breakpoints.insert(syscall);
            let li = line_addr(app, 61);
            app.panels.text_segment.select(li);
        })
        .frames(3);
        shot.save(out_dir("a_listing").join(format!("assemble_ok_{name}.png")));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_listing_ --test-threads=1`"]
fn shots_a_listing_failed() {
    for (theme, name) in THEMES {
        let mut shot = assembled(theme, 1440.0);
        shot.app(|app| {
            edit(app, |t| {
                t.replacen("s_title: .asciiz", "buffer:  .space 64\ns_title: .asciiz", 1)
                    .replacen("jal     fact                # $v0 = n!", "jal     fac                 # $v0 = n!", 1)
                    .replacen(
                        "addi    $sp, $sp, 8         # pop the frame before",
                        "addi    $sp, 8              # pop the frame before",
                        1,
                    )
                    .replacen("lw      $ra, 4($sp)", "lw      $ra, 4($s9)", 1)
            })
        })
        .key(Key::F3, Modifiers::NONE)
        .frames(2);
        shot.save(out_dir("a_listing").join(format!("assemble_failed_{name}.png")));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_listing_ --test-threads=1`"]
fn shots_a_listing_stale() {
    for (theme, name) in THEMES {
        let mut shot = assembled(theme, 1440.0);
        shot.app(|app| {
            let syscall = line_addr(app, 53);
            app.machine.breakpoints.insert(syscall);
            edit(app, |t| {
                t.replacen("li      $s0, 0 ", "li      $s0, 1 ", 1).replacen(
                    "mul     $v0, $a0, $v0",
                    "mul     $v0, $v0, $a0",
                    1,
                )
            });
        })
        .frames(2);
        shot.save(out_dir("a_listing").join(format!("assemble_stale_{name}.png")));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_listing_ --test-threads=1`"]
fn shots_a_listing_warnings() {
    for (theme, name) in THEMES {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app| {
            edit(app, |t| {
                t.replacen(".globl  main", ".globl  main\n        .globl  mian", 1)
                    .replacen(
                        "        la      $a0, s_title\n        syscall",
                        "        la      $a0, s_title\n        syscall 4",
                        1,
                    )
                    .replacen("fact:\n", "fact:\n        .ent    fact\n", 1)
                    .replacen("        jr      $ra\n", "        jr      $ra\n        .end    fact\n", 1)
            })
        });
        shot.key(Key::F3, Modifiers::NONE).frames(2);
        shot.save(out_dir("a_listing").join(format!("assemble_warnings_{name}.png")));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_listing_ --test-threads=1`"]
fn shots_a_listing_includemissing() {
    let dir = std::env::temp_dir().join(format!("mips-listing-shots-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("a")).unwrap();
    std::fs::write(dir.join("a").join("util.asm"), "util:   jr $ra\n        mulx $t0, $t1, $t2\n").unwrap();
    for (theme, name) in THEMES {
        let mut shot = Shot::new(1440.0, 900.0);
        let path = dir.join("fact.asm");
        shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app| {
            app.doc.path = Some(path.clone());
            edit(app, |t| {
                t.replacen(
                    "        .data\n",
                    "        .include \"lib/print_macros.asm\"\n        .include \"a/util.asm\"\n        .data\n",
                    1,
                )
                .replacen(
                    "        move    $s1, $v0\n",
                    "        move    $s1, $v0\n        jal     print_int\n",
                    1,
                )
            });
        });
        shot.key(Key::F3, Modifiers::NONE).frames(2);
        shot.save(out_dir("a_listing").join(format!("assemble_includemissing_{name}.png")));
    }
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_listing_ --test-threads=1`"]
fn shots_a_listing_views() {
    for (theme, name) in THEMES {
        // The .data view with Hex + binary.
        let mut shot = assembled(theme, 1440.0);
        shot.app(|app| {
            app.nav.listing_segment = Some(ListingSegment::Data);
            app.panels.text_segment.show_binary = true;
        })
        .frames(2);
        shot.save(out_dir("a_listing").join(format!("assemble_data_{name}.png")));
        // Running: the PC row, Follow PC and the go-to box; a selected row.
        let mut shot = assembled(theme, 1440.0);
        for _ in 0..12 {
            shot.key(Key::F7, Modifiers::NONE);
        }
        shot.app(|app| {
            app.workbench.switch(crate::workbench::Stage::Assemble);
            let lw = line_addr(app, 46);
            app.panels.text_segment.select(lw);
        })
        .frames(3);
        shot.save(out_dir("a_listing").join(format!("assemble_running_{name}.png")));
    }
    // The narrow window (1024 px), before and while the program runs (the
    // strip's live controls must still fit).
    let mut shot = assembled(ThemeChoice::Light, 1024.0);
    shot.frames(2);
    shot.save(out_dir("a_listing").join("assemble_1024_light.png"));
    let mut shot = assembled(ThemeChoice::Light, 1024.0);
    for _ in 0..12 {
        shot.key(Key::F7, Modifiers::NONE);
    }
    shot.app(|app| app.workbench.switch(crate::workbench::Stage::Assemble)).frames(3);
    shot.save(out_dir("a_listing").join("assemble_running_1024_light.png"));
    // The 960 px minimum window, running.
    let mut shot = assembled(ThemeChoice::Light, 960.0);
    for _ in 0..12 {
        shot.key(Key::F7, Modifiers::NONE);
    }
    shot.app(|app| app.workbench.switch(crate::workbench::Stage::Assemble)).frames(3);
    shot.save(out_dir("a_listing").join("assemble_running_960_light.png"));
}
