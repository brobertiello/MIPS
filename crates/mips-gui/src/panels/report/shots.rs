//! Shots of the Assemble dock's Report and Memory layout tabs in the real app
//! (PLAN §0 rule 14), to `target/shots/a_report/`. Each saves the window and
//! the dock alone (500 × 778, the board crop):
//!
//! * `report_ok_*`, `layout_ok_*`: `1-wb/DockAssemble.png`, `DockAssembleLayout.png`.
//! * `report_warnings_*`: `4-more/DockAssembleWarnings.png`.
//! * `report_stale_*`: `3-states/WbAssembleStale.png`.
//! * `report_failed_*`, `layout_failed_*`: `3-states/WbAssembleFailed.png`.
//! * `report_includemissing_*`: `4-more/WbAssembleIncludeMissing.png`.
//! * `report_edge_*`, `layout_edge_*`: `3-states/EdgeAssembleReport.png`, `EdgeAssembleLayout.png`.
//! * `report_1024_light`: the narrow window.
//!
//! Toasts are dismissed before each capture (R45). Run them one at a time (R24):
//! `cargo test -p mips-gui --lib -- --ignored shots_a_report_ --test-threads=1`.

use super::tests::{fact_failed, fact_with_buffer};
use crate::app::MipsApp;
use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers};

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// The dock's rect in the 1440 × 900 Assemble stage (the board crop, 500 × 778).
const DOCK: (u32, u32, u32, u32) = (920, 72, 500, 778);

/// Replace the document's text and mark it edited.
fn set_text(app: &mut MipsApp, text: &str) {
    app.doc.text = text.to_string();
    app.doc.mark_edited();
}

/// The factorial example in `theme` at `width` × 900, with `text` as the source.
fn with_text(theme: ThemeChoice, width: f32, text: &str) -> Shot {
    let mut shot = Shot::new(width, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app| set_text(app, text));
    shot
}

/// Assemble (F3), show `tab` in front, dismiss the toasts.
fn assemble_and_show(shot: &mut Shot, tab: Tab) {
    shot.key(Key::F3, Modifiers::NONE);
    show(shot, tab);
}

/// Show the Assemble stage with `tab` in front, with no toasts.
fn show(shot: &mut Shot, tab: Tab) {
    shot.app(|app| {
        app.workbench.switch(Stage::Assemble);
        app.workbench.focus(tab);
    })
    .frames(2);
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    })
    .frames(3);
}

/// Save the window and, at 1440 px, the dock.
fn save(shot: &mut Shot, name: &str) {
    let dir = out_dir("a_report");
    shot.save(dir.join(format!("{name}.png")));
    let image = shot.image();
    if image.width() == 1440 {
        let (x, y, w, h) = DOCK;
        let dock = image::imageops::crop_imm(&image, x, y, w, h).to_image();
        dock.save(dir.join(format!("{name}_dock.png"))).expect("dock crop saved");
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_report_ --test-threads=1`"]
fn shots_a_report_ok() {
    for (theme, name) in THEMES {
        let mut shot = with_text(theme, 1440.0, &fact_with_buffer());
        assemble_and_show(&mut shot, Tab::Report);
        save(&mut shot, &format!("report_ok_{name}"));
        show(&mut shot, Tab::MemoryLayout);
        save(&mut shot, &format!("layout_ok_{name}"));
    }
    let mut shot = with_text(ThemeChoice::Light, 1024.0, &fact_with_buffer());
    assemble_and_show(&mut shot, Tab::Report);
    save(&mut shot, "report_1024_light");
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_report_ --test-threads=1`"]
fn shots_a_report_warnings() {
    for (theme, name) in THEMES {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app| {
            let text = app
                .doc
                .text
                .replacen(".globl  main", ".globl  main\n        .globl  mian", 1)
                .replacen(
                    "        la      $a0, s_title\n        syscall",
                    "        la      $a0, s_title\n        syscall 4",
                    1,
                )
                .replacen("fact:\n", "fact:\n        .ent    fact\n", 1)
                .replacen("        jr      $ra\n", "        jr      $ra\n        .end    fact\n", 1);
            set_text(app, &text);
        });
        assemble_and_show(&mut shot, Tab::Report);
        save(&mut shot, &format!("report_warnings_{name}"));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_report_ --test-threads=1`"]
fn shots_a_report_stale() {
    for (theme, name) in THEMES {
        let mut shot = with_text(theme, 1440.0, &fact_with_buffer());
        assemble_and_show(&mut shot, Tab::Report);
        shot.app(|app| {
            let text = app.doc.text.replacen("li      $s0, 0 ", "li      $s0, 1 ", 1).replacen(
                "mul     $v0, $a0, $v0",
                "mul     $v0, $v0, $a0",
                1,
            );
            set_text(app, &text);
        });
        show(&mut shot, Tab::Report);
        save(&mut shot, &format!("report_stale_{name}"));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_report_ --test-threads=1`"]
fn shots_a_report_failed() {
    for (theme, name) in THEMES {
        let mut shot = with_text(theme, 1440.0, &fact_with_buffer());
        // A good build first, so the failure keeps it (D18).
        shot.key(Key::F3, Modifiers::NONE);
        let failed = fact_failed().replacen("s_bang:  .asciiz", "buffer:  .space  64\ns_bang:  .asciiz", 1);
        shot.app(|app| set_text(app, &failed));
        assemble_and_show(&mut shot, Tab::Report);
        save(&mut shot, &format!("report_failed_{name}"));
        show(&mut shot, Tab::MemoryLayout);
        save(&mut shot, &format!("layout_failed_{name}"));
    }
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_report_ --test-threads=1`"]
fn shots_a_report_includemissing() {
    let dir = std::env::temp_dir().join(format!("mips-report-shots-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("a")).unwrap();
    std::fs::write(dir.join("a").join("util.asm"), "util:   jr $ra\n        mulx $t0, $t1, $t2\n").unwrap();
    for (theme, name) in THEMES {
        let mut shot = Shot::new(1440.0, 900.0);
        let path = dir.join("fact.asm");
        shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app| {
            app.doc.path = Some(path.clone());
            let text = app
                .doc
                .text
                .replacen(
                    "        .data\n",
                    "        .include \"lib/print_macros.asm\"\n        .include \"a/util.asm\"\n        .data\n",
                    1,
                )
                .replacen("        move    $s1, $v0\n", "        move    $s1, $v0\n        jal     print_int\n", 1);
            set_text(app, &text);
        });
        assemble_and_show(&mut shot, Tab::Report);
        save(&mut shot, &format!("report_includemissing_{name}"));
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// A large program: 2,000 data words under a bitmap display it draws on, a
/// kernel handler, recursion, and 30 identical warnings.
fn edge_source() -> String {
    let mut s = String::from(
        "        .data\nscores: .word 0:8000\nmsg_prompt: .asciiz \"Enter the number of scores you want to sort\"\n\
         nan_marker: .float 1.5\n        .text\n        .globl main\nmain:   li $t0, 0x10010000\n        sw $zero, 0($t0)\n\
         li $a0, 13\n        jal msort\n",
    );
    for i in 0..1200 {
        s.push_str(&format!("        addu $t{}, $t{}, $t{}\n", i % 8, (i + 1) % 8, (i + 2) % 8));
        if i % 40 == 0 {
            s.push_str("        la $a1, msg_prompt\n        lw $t9, 0($a1)\n");
        }
    }
    s.push_str("        li $v0, 10\n        syscall\n");
    s.push_str(
        "msort:  addi $sp, $sp, -8\n        sw $ra, 4($sp)\n        ble $a0, 1, msort_done\n        addi $a0, $a0, -1\n\
         jal msort\nmsort_done:\n        lw $ra, 4($sp)\n        addi $sp, $sp, 8\n        jr $ra\n",
    );
    for _ in 0..30 {
        s.push_str("        .ent msort\n");
    }
    s.push_str("        .kdata\nsave_area: .word 0:16\n        .ktext 0x80000180\n        mfc0 $k0, $14\n        addiu $k0, $k0, 4\n        mtc0 $k0, $14\n        eret\n");
    s
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_a_report_ --test-threads=1`"]
fn shots_a_report_edge() {
    for (theme, name) in THEMES {
        let mut shot = with_text(theme, 1440.0, &edge_source());
        assemble_and_show(&mut shot, Tab::Report);
        save(&mut shot, &format!("report_edge_{name}"));
        // Run it, so the stack row reports the deepest recursion.
        shot.key(Key::F5, Modifiers::NONE).frames(10);
        show(&mut shot, Tab::MemoryLayout);
        save(&mut shot, &format!("layout_edge_{name}"));
    }
}
