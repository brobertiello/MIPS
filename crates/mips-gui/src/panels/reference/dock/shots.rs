//! Shots of the Reference dock in the real app (PLAN §0 rule 14): the board
//! states of `design/screens/1-wb/DockWrite.png` (the `lw` card with results
//! for “l”), `3-states/EdgeWriteReference.png` (no results for “lwz”, the
//! `.align` card, the `$k0` register card) and the empty BROWSE state, in
//! Light, Dark and Phosphor. Each shot saves the window and the dock crop.
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_w_help_ --test-threads=1`.

use crate::app::MipsApp;
use crate::commands::Command;
use crate::panels::{Action, Tab};
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use mips_core::SourceLoc;

/// The board's fact.asm: `lw` on line 40, `.align` on line 9, `$k0` written on line 42.
pub const FACT: &str = "\
# fact.asm \u{2014} recursive factorial
        .data
s_title: .asciiz \"Factorial\\n\"
s_ask:   .asciiz \"n = \"
results: .word 0:13
pi:      .float 3.14159
buffer:  .space 64
flag:    .byte 1
        .align 2
        .text
        .globl  main
main:   la      $a0, s_title          # print the title
        li      $v0, 4
        syscall
ask:    li      $v0, 5                # read_int \u{2192} $v0
        syscall
        move    $s0, $v0              # n
        slti    $t1, $s0, 13          # 13! overflows
        beq     $t1, $zero, too_big
        move    $a0, $s0              # print n
        li      $v0, 1
        syscall
        move    $a0, $s0              # argument
        jal     fact                  # v0 = fact(n)
        move    $s1, $v0
        j       print

                                      # int fact(int n)
                                      # returns n! in $v0
fact:   addi    $sp, $sp, -8          # push frame
        sw      $ra, 4($sp)
        sw      $a0, 0($sp)
        slti    $t0, $a0, 2           # n < 2 ?
        beq     $t0, $zero, recurse
        li      $v0, 1                # base case
        addi    $sp, $sp, 8
        jr      $ra
recurse: addi   $a0, $a0, -1
        jal     fact                  # fact(n-1)
        lw      $a0, 0($sp)           # restore n
        lw      $ra, 4($sp)
        move    $k0, $v0
        mul     $v0, $v0, $a0
        addi    $sp, $sp, 8
        jr      $ra
too_big:
print:  li      $v0, 10
        syscall
";

/// The dock's rect in the 1440 × 900 Write stage (the board crop, 480 × 778).
const DOCK: (u32, u32, u32, u32) = (940, 72, 480, 778);

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// The app at 1440 × 900 in `theme` with FACT, the caret on `line` (at its
/// first code character), the Reference tab in front and `query` searched.
fn reference_shot(theme: ThemeChoice, line: u32, query: &str) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app: &mut MipsApp| {
        app.doc.text = FACT.to_string();
        app.doc.path = None;
        app.doc.mark_edited();
    });
    shot.frames(3);
    shot.app(|app| {
        app.shell.commands.push(Command::Act(Action::GotoSource(SourceLoc::new(0, line))));
        app.workbench.focus(Tab::Reference);
        app.panels.reference.query = query.to_string();
    });
    shot.frames(4);
    shot
}

/// Close every toast before a capture (R45: full-app shots show no toasts).
fn dismiss_toasts(app: &mut MipsApp) {
    let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
    for id in ids {
        app.shell.notifier.dismiss(id);
    }
}

/// Save the window and the dock (without toasts).
fn save(shot: &mut Shot, name: &str) {
    shot.app(dismiss_toasts).frames(2);
    let dir = out_dir("w_help");
    shot.save(dir.join(format!("{name}.png")));
    let image = shot.image();
    let (x, y, w, h) = DOCK;
    let dock = image::imageops::crop_imm(&image, x, y, w, h).to_image();
    dock.save(dir.join(format!("{name}_dock.png"))).expect("dock crop saved");
}

/// DockWrite: the `lw` card under the caret (line 40) and RESULTS FOR “l”.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_help_ --test-threads=1`"]
fn shots_w_help_dock_card() {
    for (theme, name) in THEMES {
        let mut shot = reference_shot(theme, 40, "l");
        save(&mut shot, &format!("dock_card_{name}"));
    }
}

/// EdgeWriteReference: no results for “lwz” over the `.align` card, and the
/// `$k0` register card with its warning.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_help_ --test-threads=1`"]
fn shots_w_help_dock_edge() {
    for (theme, name) in THEMES {
        let mut shot = reference_shot(theme, 9, "lwz");
        save(&mut shot, &format!("dock_edge_align_{name}"));
    }
    let mut shot = reference_shot(ThemeChoice::Light, 42, "");
    // The caret on `$k0` (column 17 of line 42).
    shot.app(|app| {
        app.nav.editor_select = Some(crate::panels::EditorSelect { loc: SourceLoc::new(0, 42), column: 18, len: 0 });
    });
    shot.frames(4);
    save(&mut shot, "dock_edge_k0_light");
}

/// The empty state: the caret on a blank line, no query: the hint and BROWSE.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_help_ --test-threads=1`"]
fn shots_w_help_dock_empty() {
    for (theme, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        let mut shot = reference_shot(theme, 27, "");
        save(&mut shot, &format!("dock_empty_{name}"));
    }
}

/// The dock at the 1024 px layout (board `2-system/SysNarrow1024.png`).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_help_ --test-threads=1`"]
fn shots_w_help_dock_1024() {
    let mut shot = Shot::new(1024.0, 768.0);
    shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light)).example("factorial.asm").app(|app| {
        app.doc.text = FACT.to_string();
        app.doc.mark_edited();
    });
    shot.frames(3);
    shot.app(|app| {
        app.shell.commands.push(Command::Act(Action::GotoSource(SourceLoc::new(0, 40))));
        app.workbench.focus(Tab::Reference);
        app.panels.reference.query = "l".into();
    });
    shot.frames(4);
    shot.app(dismiss_toasts).frames(2);
    shot.save(out_dir("w_help").join("dock_1024_light.png"));
}
