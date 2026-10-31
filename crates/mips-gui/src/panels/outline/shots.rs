//! Shots of the Write dock tabs in the real app (PLAN §0 rule 14): Outline,
//! Problems and Examples in their board states, in Light, Dark and Phosphor,
//! plus the edge states. Each shot saves the whole window and the dock alone
//! (compare with `design/screens/1-wb/DockWrite*.png`, `3-states/EdgeWrite*.png`
//! and `4-more/WbWriteNavigate.png`). Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_w_dock_ --test-threads=1`.

use super::dock_tests::BOARD_PROBLEMS;
use super::model::tests::FACT;
use crate::app::MipsApp;
use crate::commands::Command;
use crate::panels::{Action, Tab};
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use mips_core::SourceLoc;
use std::path::PathBuf;

/// Run frames until the live check of the current revision has landed.
fn wait_for_live_check(shot: &mut Shot) {
    for _ in 0..400 {
        let mut done = false;
        shot.app(|app| done = app.doc.live_checked_at().is_some() && app.doc.live.revision == app.doc.revision);
        if done {
            return;
        }
        shot.frames(1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("the live check did not finish");
}

/// The app at 1440 × 900 in `theme` with `text` (saved as `path` when given)
/// checked as you type, `tab` in front and the caret on `caret`.
fn write_shot(theme: ThemeChoice, text: &str, path: Option<PathBuf>, tab: Tab, caret: Option<u32>) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app: &mut MipsApp| {
        app.doc.text = text.to_string();
        app.doc.path = path;
        app.doc.mark_edited();
    });
    wait_for_live_check(&mut shot);
    shot.app(|app| {
        if let Some(line) = caret {
            app.shell.commands.push(Command::Act(Action::GotoSource(SourceLoc::new(0, line))));
        }
    });
    shot.frames(2);
    shot.app(|app| app.workbench.focus(tab));
    shot.frames(3);
    shot
}

/// The dock's rect in the 1440 × 900 Write stage (the board crop, 480 × 778).
const DOCK: (u32, u32, u32, u32) = (940, 72, 480, 778);

/// Save the window and the dock, without toasts (R45).
fn save(shot: &mut Shot, name: &str) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    })
    .frames(2);
    let dir = out_dir("w_dock");
    shot.save(dir.join(format!("{name}.png")));
    let image = shot.image();
    let (x, y, w, h) = DOCK;
    let dock = image::imageops::crop_imm(&image, x, y, w, h).to_image();
    dock.save(dir.join(format!("{name}_dock.png"))).expect("dock crop saved");
}

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// DockWriteOutline / WbWriteNavigate: fact.asm with the caret in `fact`.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_dock_ --test-threads=1`"]
fn shots_w_dock_outline() {
    for (theme, name) in THEMES {
        let mut shot = write_shot(theme, FACT, None, Tab::Outline, Some(25));
        save(&mut shot, &format!("outline_{name}"));
    }
}

/// DockWriteProblems: 1 error, 2 warnings, checked as you type.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_dock_ --test-threads=1`"]
fn shots_w_dock_problems() {
    for (theme, name) in THEMES {
        let mut shot = write_shot(theme, BOARD_PROBLEMS, None, Tab::Problems, None);
        save(&mut shot, &format!("problems_{name}"));
    }
}

/// DockWriteExamples.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_dock_ --test-threads=1`"]
fn shots_w_dock_examples() {
    for (theme, name) in THEMES {
        let mut shot = write_shot(theme, FACT, None, Tab::Examples, None);
        save(&mut shot, &format!("examples_{name}"));
    }
}

/// Empty states: an empty document's Outline and a clean program's Problems.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_dock_ --test-threads=1`"]
fn shots_w_dock_empty() {
    let mut shot = write_shot(ThemeChoice::Light, "", None, Tab::Outline, None);
    save(&mut shot, "outline_empty_light");
    let clean = "main:\n    li   $v0, 10\n    syscall\n";
    let mut shot = write_shot(ThemeChoice::Dark, clean, None, Tab::Problems, None);
    save(&mut shot, "problems_clean_dark");
}

/// sorting_lab.asm of EdgeWriteOutline: 1,856 lines, long names, a
/// duplicate, many data labels, procedures and local labels, and macros.asm.
fn sorting_lab() -> (String, String) {
    let mut s = String::from("# sorting_lab.asm\n.include \"macros.asm\"\n.data\n");
    s += "input_array_of_unsorted_student_scores_for_lab7: .word 0:4096\ntmp: .space 16384\n";
    for i in 0..58 {
        s += &format!("score_{i}: .word {i}\n");
    }
    s += "tmp: .word 0\n.text\nmain:\n    jal msort\n    jal merge_sorted_halves_into_buffer\n";
    for i in 0..20 {
        s += &format!("    jal helper_{i}\n");
    }
    s += "    li $v0, 10\n    syscall\nmsort:\n    sw $ra, 0($sp)\n    jal msort\n";
    for i in 0..214 {
        s += &format!("L{i}:\n    addi $t0, $t0, 1\n    nop\n");
    }
    s += "    jr $ra\nmerge_sorted_halves_into_buffer:\n    jr $ra\n";
    for i in 0..20 {
        s += &format!("helper_{i}:\n    print_int($t0)\n    jr $ra\n");
    }
    while s.lines().count() < 1855 {
        s += "    nop\n";
    }
    let mut macros = String::from(
        "# macros.asm\n\n\n.macro print_int (%n)\n    move $a0, %n\n    li $v0, 1\n    syscall\n.end_macro\n",
    );
    for i in 0..7 {
        macros += &format!(".macro m{i}\n    nop\n.end_macro\n");
    }
    while macros.lines().count() < 21 {
        macros += "\n";
    }
    macros += ".macro push_ra_and_saved_registers_s0_through_s7\n    sw $ra, 0($sp)\n.end_macro\n";
    (s, macros)
}

/// EdgeWriteOutline, with the caret in msort.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_dock_ --test-threads=1`"]
fn shots_w_dock_edge_outline() {
    let dir = out_dir("w_dock").join("edge");
    std::fs::create_dir_all(&dir).expect("edge folder");
    let (main, macros) = sorting_lab();
    std::fs::write(dir.join("macros.asm"), macros).expect("macros.asm written");
    let path = dir.join("sorting_lab.asm");
    std::fs::write(&path, &main).expect("sorting_lab.asm written");
    let caret = main.lines().position(|l| l == "msort:").expect("msort") as u32 + 3;
    for (theme, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        let mut shot = write_shot(theme, &main, Some(path.clone()), Tab::Outline, Some(caret));
        save(&mut shot, &format!("edge_outline_{name}"));
    }
}

/// EdgeWriteProblems: over a thousand problems, grouped by message, with the tip.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_dock_ --test-threads=1`"]
fn shots_w_dock_edge_problems() {
    let mut s = String::from(".text\nmain:\n");
    for _ in 0..11 {
        s += "    li $v0, 1\n    syscall 1\n";
    }
    s += "    lw   $t0, 0($sp\n";
    for _ in 0..38 {
        s += "    lwz $t1, 4($a0)\n";
    }
    for i in 0..173 {
        s += &format!("    j nowhere_{}\n", i % 3);
    }
    for _ in 0..1060 {
        s += "    syscall 1\n";
    }
    for (theme, name) in THEMES {
        let mut shot = write_shot(theme, &s, None, Tab::Problems, None);
        save(&mut shot, &format!("edge_problems_{name}"));
    }
}
