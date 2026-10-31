//! Shots of the Console tab in the real app (PLAN §0 rule 14), cropped to
//! the console dock so they sit next to the 824 × 196 boards
//! `1-wb/DockConsole.png`, `3-states/EdgeConsole.png` and
//! `4-more/Console{ReadString,ReadChar,ReadFloat,Paste,NoProgram}.png`, plus
//! the console of the WbRun boards (exited, exit code 3, fall-off, exception,
//! running, sleeping, stepping over, stuck, divraw). The programs really
//! wait, run or stop; the printed text is the boards' (their en dashes cannot
//! be printed by a Latin-1 program). Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_b_console_ --test-threads=1`.

use super::*;
use crate::app::MipsApp;
use crate::document::Document;
use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers};

/// Close every toast (R45: full-app shots that are not about toasts).
fn dismiss_toasts(app: &mut MipsApp) {
    let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
    for id in ids {
        app.shell.notifier.dismiss(id);
    }
}

/// Waits in `read_int`.
const READ_INT: &str = "main:   li $v0, 5\n        syscall\n        li $v0, 10\n        syscall\n";
/// Waits in `read_float`.
const READ_FLOAT: &str = "main:   li $v0, 6\n        syscall\n        li $v0, 10\n        syscall\n";
/// Waits in `read_char`.
const READ_CHAR: &str = "main:   li $v0, 12\n        syscall\n        li $v0, 10\n        syscall\n";
/// Waits in `read_string` with `$a1 = 20`.
const READ_STRING: &str = "        .data\nbuf:    .space 20\n        .text\nmain:   la $a0, buf\n        li $a1, 20\n        li $v0, 8\n        syscall\n        li $v0, 10\n        syscall\n";
/// Exits at once.
const EXIT: &str = "main:   li $v0, 10\n        syscall\n";
/// A misaligned store (AdES).
const MISALIGNED: &str = "main:   li $t0, 0x7fffeffa\n        sw $t1, 0($t0)\n        li $v0, 10\n        syscall\n";
/// Loops forever.
const FOREVER: &str = "main:   addi $t0, $t0, 1\n        j main\n";
/// An overflow whose handler prints and returns to the same `add`.
const STUCK: &str = "        .text\nmain:   li $t0, 0x7fffffff\nloop:   add $t1, $t0, $t0\n        j loop\n        .kdata\nmsg:    .asciiz \"Overflow caught!\\n\"\n        .ktext 0x80000180\n        li $v0, 4\n        la $a0, msg\n        syscall\n        eret\n";
/// `div` by 0, then `mflo` reads the old LO (6 = 24 / 4).
const DIV_RAW: &str = "main:   li $t0, 24\n        li $t1, 4\n        div $t0, $t1\n        mflo $s0\n        li $t2, 0\n        div $t0, $t2\n        mflo $s1\n        li $v0, 10\n        syscall\n";

/// Prints a frame line, then sleeps a minute (syscall 32).
const SLEEP: &str = "        .data\nmsg:    .asciiz \"frame 42 drawn\\n\"\n        .text\nmain:   la $a0, msg\n        li $v0, 4\n        syscall\n        li $a0, 60000\n        li $v0, 32\n        syscall\n        j main\n";
/// Calls a function that never returns (Step Over runs on and on).
const STEP_OVER: &str = "main:   jal msort\n        li $v0, 10\n        syscall\nmsort:  j msort\n";
/// Exits with code 3 (syscall 17).
const EXIT3: &str = "main:   li $a0, 3\n        li $v0, 17\n        syscall\n";
/// Runs off the end of the text.
const FALL_OFF: &str = "main:   li $t0, 1\n";

/// The boards' factorial output so far.
const FACT_OUT: &str = "Recursive factorial\nEnter n (0–12): 1\n1! = 1\nEnter n (0–12): ";

/// `src` assembled and, with `run`, run (F5) until it waits, stops or the
/// frames run out; the Run stage with the Console tab in front.
fn console_shot(theme: ThemeChoice, size: (f32, f32), src: Option<&str>, run: bool) -> Shot {
    let mut shot = Shot::new(size.0, size.1);
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.settings.run_speed = 0;
    });
    if let Some(src) = src {
        shot.app(|app| app.doc = Document::new(src.to_string(), None));
        shot.key(Key::F3, Modifiers::NONE);
        if run {
            shot.key(Key::F5, Modifiers::NONE);
        }
    }
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Console);
        dismiss_toasts(app);
    });
    shot.frames(3);
    shot
}

/// Replace what the program printed with `text`.
fn print(shot: &mut Shot, text: &str) {
    let text = text.to_string();
    shot.app(move |app| {
        app.machine.console.clear();
        app.machine.console.print(&text);
    });
}

/// Save the whole window and the console dock cropped from it.
fn save(shot: &mut Shot, name: &str) {
    let dir = out_dir("b_console");
    shot.app(dismiss_toasts).frames(3);
    shot.save(dir.join(format!("{name}_full.png")));
    let mut rect = Rect::NOTHING;
    shot.app(|app| rect = app.panels.console.shown.unwrap_or(Rect::NOTHING));
    assert!(rect.is_positive(), "the Console tab was drawn");
    let image = shot.image();
    let left = (rect.left() - 2.0).max(0.0) as u32;
    let top = (rect.top() - 39.0).max(0.0) as u32;
    let right = ((rect.right() + 2.0) as u32).min(image.width());
    let bottom = ((rect.bottom() + 2.0) as u32).min(image.height());
    let crop = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
    let path = dir.join(format!("{name}.png"));
    crop.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
    println!("{name}: dock {}x{} at ({left}, {top})", right - left, bottom - top);
}

/// DockConsole: read_int waiting with "2" typed, in the three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_console_ --test-threads=1`"]
fn shots_b_console_dock() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = console_shot(theme, (1440.0, 900.0), Some(READ_INT), true);
        print(&mut shot, FACT_OUT);
        shot.app(|app| app.panels.console.input = "2".into());
        save(&mut shot, &format!("dock_{name}"));
    }
}

/// EdgeConsole: 48,210 trimmed lines, a wrapped long line, control tokens
/// and a rejected "12abc".
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_console_ --test-threads=1`"]
fn shots_b_console_edge() {
    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(READ_INT), true);
    shot.app(|app| {
        let console = &mut app.machine.console;
        console.clear();
        console.print(&"row\n".repeat(48_210));
        let end = console.len();
        console.discard_before(end);
        let (mut a, mut b) = (0u64, 1u64);
        let mut fib = Vec::new();
        while a <= 24_157_817 {
            fib.push(a.to_string());
            (a, b) = (b, a + b);
        }
        console.print(&format!(
            "row 4997: {} (one print_string with no newline — wraps instead of scrolling sideways)\n\
             Unprintable bytes are shown as boxes: Name: Ana\0\u{7}é ✓",
            fib.join(" ")
        ));
        let p = &mut app.panels.console;
        p.input = "12abc".into();
        p.error = input::validate(InputMode::Int, "12abc").err();
    });
    save(&mut shot, "edge");
}

/// ConsoleReadString, ConsoleReadChar, ConsoleReadFloat, ConsolePaste.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_console_ --test-threads=1`"]
fn shots_b_console_reads() {
    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(READ_STRING), true);
    print(&mut shot, "What is your name? ");
    shot.app(|app| app.panels.console.input = "Ana María Gómez-López".into());
    save(&mut shot, "read_string");

    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(READ_CHAR), true);
    print(&mut shot, "Score: 3 – 2\nPlay again? (y/n) ");
    save(&mut shot, "read_char");

    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(READ_FLOAT), true);
    print(&mut shot, "Circle area\nRadius: ");
    shot.app(|app| {
        let p = &mut app.panels.console;
        p.input = "3,14".into();
        p.error = input::validate(InputMode::Float, "3,14").err();
    });
    save(&mut shot, "read_float");

    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(READ_INT), true);
    print(&mut shot, FACT_OUT);
    shot.app(|app| {
        let p = &mut app.panels.console;
        p.input = "2".into();
        p.queue = vec!["3".into(), "4".into(), "5".into()];
    });
    save(&mut shot, "paste");
}

/// ConsoleNoProgram, and the 1280 px window.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_console_ --test-threads=1`"]
fn shots_b_console_no_program() {
    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), None, false);
    save(&mut shot, "no_program");
    let mut shot = console_shot(ThemeChoice::Light, (1280.0, 800.0), Some(READ_INT), true);
    print(&mut shot, FACT_OUT);
    save(&mut shot, "dock_1280");
}

/// The WbRun console states: exited, exception, running (● LIVE, caret,
/// queued input), stuck (fold and Same output footer), divraw, sleeping,
/// stepping over, exit code 3 and fall-off.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_console_ --test-threads=1`"]
fn shots_b_console_run_states() {
    // Exited.
    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(EXIT), false);
    print(&mut shot, "Enter n (0–12): 12\n12! = 479001600\nEnter n (0–12): 13\n13! does not fit in 32 bits — bye!\n");
    shot.key(Key::F5, Modifiers::NONE);
    save(&mut shot, "exited");

    // A runtime exception.
    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(MISALIGNED), false);
    print(&mut shot, "Recursive factorial\nEnter n (0–12): 3\n");
    shot.key(Key::F5, Modifiers::NONE);
    shot.app(|app| app.workbench.focus(Tab::Console));
    save(&mut shot, "exception");

    // Running at max speed.
    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(FOREVER), false);
    print(&mut shot, "Enter n (0–12): 7\n7! = 5040\nEnter n (0–12): 8\n8! = 40320\nEnter n (0–12): 9\n9");
    shot.app(|app| {
        app.machine.input.push("10\n");
        app.panels.console.input = "10".into();
    });
    shot.key(Key::F5, Modifiers::NONE);
    shot.app(|app| app.workbench.focus(Tab::Console));
    save(&mut shot, "running");
    shot.key(Key::F6, Modifiers::NONE);

    // A handler stuck returning to the faulting add, paused.
    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(STUCK), true);
    shot.frames(20);
    shot.key(Key::F6, Modifiers::NONE);
    shot.app(|app| app.workbench.focus(Tab::Console));
    save(&mut shot, "stuck");

    // A silent division by zero that mflo read.
    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(DIV_RAW), false);
    for _ in 0..7 {
        shot.key(Key::F7, Modifiers::NONE);
    }
    print(&mut shot, "Enter n (0–12): 4\n4! / 4 = 6\nEnter n (0–12): 0\n0");
    shot.app(|app| app.workbench.focus(Tab::Console));
    save(&mut shot, "divraw");

    // Sleeping in syscall 32 (WbRunSleeping): no LIVE badge and no caret.
    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(SLEEP), true);
    shot.frames(5);
    shot.app(|app| app.workbench.focus(Tab::Console));
    save(&mut shot, "sleeping");
    shot.key(Key::F6, Modifiers::NONE);

    // Stepping over a call that does not return (WbRunStepOver).
    let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(STEP_OVER), false);
    print(&mut shot, "sorting 8 numbers\n");
    shot.key(Key::F10, Modifiers::NONE);
    shot.frames(3);
    shot.app(|app| app.workbench.focus(Tab::Console));
    save(&mut shot, "step_over");
    shot.key(Key::F6, Modifiers::NONE);

    // Exit code 3 (WbRunExit2) and dropping off the bottom (WbRunFallOff).
    for (src, name) in [(EXIT3, "exit3"), (FALL_OFF, "fall_off")] {
        let mut shot = console_shot(ThemeChoice::Light, (1440.0, 900.0), Some(src), false);
        print(&mut shot, "Enter n (0–12): 13\n13! does not fit in 32 bits\n");
        shot.key(Key::F5, Modifiers::NONE);
        shot.app(|app| app.workbench.focus(Tab::Console));
        save(&mut shot, name);
    }

    // Dark and Phosphor: the exception and the paste states.
    for (theme, name) in [(ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")] {
        let mut shot = console_shot(theme, (1440.0, 900.0), Some(READ_STRING), true);
        print(&mut shot, "What is your name? ");
        shot.app(|app| app.panels.console.input = "Ana María Gómez-López".into());
        save(&mut shot, &format!("read_string_{name}"));
        let mut shot = console_shot(theme, (1440.0, 900.0), Some(READ_FLOAT), true);
        print(&mut shot, "Circle area\nRadius: ");
        shot.app(|app| {
            let p = &mut app.panels.console;
            p.input = "3,14".into();
            p.error = input::validate(InputMode::Float, "3,14").err();
        });
        save(&mut shot, &format!("read_float_{name}"));
    }
}
