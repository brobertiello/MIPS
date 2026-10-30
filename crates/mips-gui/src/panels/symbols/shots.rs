//! Shots of the Assemble dock's Labels & Variables and Encoding tabs in the
//! real app (PLAN §0 rule 14), to `target/shots/a_labels_enc/`: the window
//! and the dock alone, to compare with `1-wb/DockAssembleLabels.png`,
//! `DockAssembleEncoding.png`, `3-states/EdgeAssembleLabels.png`,
//! `FailedAssembleLabels.png` and `EdgeAssembleEncoding.png`. Toasts are
//! dismissed before each capture (R45). Run them one at a time (R24):
//! `cargo test -p mips-gui --lib -- --ignored shots_a_labels_enc_ --test-threads=1`.

use crate::app::MipsApp;
use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use eframe::egui::{Key, Modifiers};
use mips_core::SourceLoc;

pub const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// factorial.asm with the data of the boards' fact.asm (an array, a float, a buffer).
pub fn board_source(original: &str) -> String {
    original.replacen(
        "        .text\n",
        "results: .word 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0\npi:      .float 3.1415927\nbuffer:  .space 64\n\n        .text\n",
        1,
    )
}

/// The factorial example with the board's data, assembled (F3), in `theme`.
pub fn assembled(theme: ThemeChoice, edit: impl FnOnce(&str) -> String) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app: &mut MipsApp| {
        app.doc.text = edit(&board_source(&app.doc.text));
        app.doc.mark_edited();
    });
    shot.key(Key::F3, Modifiers::NONE);
    shot
}

/// Dismiss every toast (R45).
pub fn dismiss_toasts(shot: &mut Shot) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|t| t.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
}

/// The Assemble side dock in the 1440 × 900 window (the board crop is 500 × 778).
const DOCK: (u32, u32, u32, u32) = (920, 72, 500, 778);

/// Focus `tab`, dismiss the toasts, and save the window and the dock.
pub fn save(shot: &mut Shot, tab: Tab, name: &str) {
    shot.app(|app| app.workbench.focus(tab)).frames(3);
    dismiss_toasts(shot);
    shot.frames(3);
    let dir = out_dir("a_labels_enc");
    shot.save(dir.join(format!("{name}.png")));
    let image = shot.image();
    let (x, y, w, h) = DOCK;
    let w = w.min(image.width() - x);
    let h = h.min(image.height() - y);
    image::imageops::crop_imm(&image, x, y, w, h)
        .to_image()
        .save(dir.join(format!("{name}_dock.png")))
        .expect("dock crop");
}

/// The address of the first word of `line` of the loaded program.
pub fn line_addr(app: &MipsApp, line: u32) -> u32 {
    app.machine
        .program
        .as_ref()
        .and_then(|p| p.first_address_for_line(SourceLoc::new(0, line)))
        .expect("code on that line")
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_labels_enc_ --test-threads=1`"]
fn shots_a_labels_enc_labels() {
    for (theme, name) in THEMES {
        let mut shot = assembled(theme, str::to_string);
        save(&mut shot, Tab::Symbols, &format!("labels_{name}"));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_labels_enc_ --test-threads=1`"]
fn shots_a_labels_enc_labels_failed() {
    for (theme, name) in THEMES {
        let mut shot = assembled(theme, str::to_string);
        shot.app(|app| {
            app.doc.text = app.doc.text.replacen(
                "jal     fact                # $v0 = n!",
                "jal     fac                 # $v0 = n!",
                1,
            );
            app.doc.mark_edited();
        });
        shot.key(Key::F3, Modifiers::NONE);
        save(&mut shot, Tab::Symbols, &format!("labels_failed_{name}"));
    }
}

/// The edge board: long names, many symbols, a NaN and a huge double.
pub fn edge_source(original: &str) -> String {
    let mut data = String::from(
        "input_array_of_unsorted_student_scores_for_lab7: .word 87, 92, -1, 100, 64, 71, 55, 99\n        .word 0:4088\n",
    );
    data += "tmp: .space 16384\n";
    data += "msg_prompt: .asciiz \"Enter the number of scores you want to sort (max 4096), then press Enter: \"\n";
    data += "nan_marker: .word 0x7fc00000\nbig: .double 1.7976931348623157e308\n";
    for i in 0..56 {
        data += &format!("score_{i}: .word {i}\n");
    }
    let mut text = String::from(
        "msort:\n    jal msort\n    jal msort\n    jr $ra\nmerge_sorted_halves_into_buffer:\n    blt $t0, 0x12345678, merge_sorted_halves_into_buffer\n    jr $ra\n",
    );
    for i in 0..230 {
        text += &format!("L{i}:\n    addi $t0, $t0, 1\n    bnez $t0, L{i}\n");
    }
    original
        .replacen("        .data\n", &format!("        .data\n{data}"), 1)
        .replacen("        jal     fact                # $v0 = n!\n", "        jal     fact                # $v0 = n!\n        jal     msort\n        jal     merge_sorted_halves_into_buffer\n", 1)
        + &text
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_labels_enc_ --test-threads=1`"]
fn shots_a_labels_enc_labels_edge() {
    for (theme, name) in THEMES {
        let mut shot = assembled(theme, edge_source);
        save(&mut shot, Tab::Symbols, &format!("labels_edge_{name}"));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_labels_enc_ --test-threads=1`"]
fn shots_a_labels_enc_encoding() {
    for (theme, name) in THEMES {
        let mut shot = assembled(theme, str::to_string);
        // `lw $a0, 0($sp)` (factorial.asm line 90, 4 lines lower with the board's data).
        shot.app(|app| {
            let lw = line_addr(app, 94);
            app.panels.text_segment.select(lw);
        });
        save(&mut shot, Tab::Encoding, &format!("encoding_{name}"));
        // A word of `la $a0, s_title`: the expansion box.
        shot.app(|app| {
            let la = line_addr(app, 43) + 4;
            app.panels.text_segment.select(la);
        });
        save(&mut shot, Tab::Encoding, &format!("encoding_pseudo_{name}"));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_labels_enc_ --test-threads=1`"]
fn shots_a_labels_enc_encoding_edge() {
    for (theme, name) in THEMES {
        let mut shot = assembled(theme, edge_source);
        // The listing's .data view, its third row (0x10010008, `.word -1`) clicked.
        shot.app(|app| app.nav.listing_segment = Some(crate::panels::ListingSegment::Data));
        shot.frames(3);
        shot.click(eframe::egui::pos2(300.0, 189.0));
        save(&mut shot, Tab::Encoding, &format!("encoding_edge_{name}"));
    }
    // The failed state.
    let mut shot =
        assembled(ThemeChoice::Light, |t| t.replacen("jal     fact                # $v0 = n!", "jal     fac", 1));
    save(&mut shot, Tab::Encoding, "encoding_failed_light");
}
