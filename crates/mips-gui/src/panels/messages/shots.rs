//! Shots of the Messages tab in the real app (PLAN §0 rule 14), cropped to
//! the console dock so they sit next to the 824 × 196 boards
//! `1-wb/DockConsoleMessages.png`, `4-more/DockConsoleCapped.png` and
//! `3-states/EdgeConsoleMessages.png`, plus the exception state of the
//! WbRun boards, the running state (● LIVE) and the 1024 px window. Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_b_messages_ --test-threads=1`.

use super::*;
use crate::app::MipsApp;
use crate::document::Document;
use crate::panels::{LogTime, Tab};
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers};
use mips_core::SourceLoc;

/// The time the boards' entries were logged.
fn at(h: u8, m: u8, s: u8) -> Option<LogTime> {
    Some(LogTime { h, m, s })
}

/// An entry logged at `time`.
fn timed(time: Option<LogTime>, kind: LogKind, text: &str, line: Option<u32>) -> LogEntry {
    LogEntry { time, ..LogEntry::new(kind, text, line.map(|l| SourceLoc::new(0, l))) }
}

/// The assembler's success line of the boards.
fn assembled(time: Option<LogTime>, text: &str) -> LogEntry {
    timed(time, LogKind::Success, text, None).from_source(LogSource::Assemble)
}

/// Close every toast (R45: full-app shots that are not about toasts).
fn dismiss_toasts(app: &mut MipsApp) {
    let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
    for id in ids {
        app.shell.notifier.dismiss(id);
    }
}

/// `src` (or the factorial example) assembled, the Run stage with the
/// Messages tab in front and the log replaced by `fill`'s entries.
fn messages_shot(theme: ThemeChoice, size: (f32, f32), src: Option<&str>, fill: impl FnOnce(&mut MessageLog)) -> Shot {
    let mut shot = Shot::new(size.0, size.1);
    shot.app(|app| app.settings.set_theme_choice(theme));
    match src {
        Some(src) => shot.app(|app| app.doc = Document::new(src.to_string(), None)),
        None => shot.example("factorial.asm"),
    };
    shot.key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Messages);
        app.log.clear();
        fill(&mut app.log);
        dismiss_toasts(app);
    });
    shot.frames(3);
    shot
}

/// Save the whole window and the console dock cropped from it.
fn save(shot: &mut Shot, name: &str) {
    let dir = out_dir("b_messages");
    shot.app(dismiss_toasts).frames(2);
    shot.save(dir.join(format!("{name}_full.png")));
    let mut rect = Rect::NOTHING;
    shot.app(|app| rect = app.panels.messages.shown.unwrap_or(Rect::NOTHING));
    assert!(rect.is_positive(), "the Messages tab was drawn");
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

/// The five entries of DockConsoleMessages.
fn default_entries(log: &mut MessageLog) {
    log.push_entry(assembled(
        at(10, 42, 7),
        "Assembled fact.asm: 38 instruction words (152 bytes) and 144 bytes of data, with 1 warning. Press F5 to run or F7 to step.",
    ));
    log.push_entry(timed(at(10, 42, 7), LogKind::Warning, "\"buffer\" is declared but never used", Some(8)));
    log.push_entry(LogEntry {
        repeat: 3,
        ..timed(
            at(10, 42, 11),
            LogKind::Info,
            "Paused at breakpoint 0x00400050 (line 34: beq $t0, $zero, recurse).",
            Some(34),
        )
    });
    log.push_entry(timed(
        at(10, 42, 15),
        LogKind::Info,
        "Reached 0x00400064 (line 39: jal fact) (run to cursor).",
        Some(39),
    ));
    log.push_entry(timed(
        at(10, 42, 19),
        LogKind::Info,
        "Stepped over the call at 0x00400064 (line 39: jal fact) (9 instructions). Next: 0x00400068 (line 40: lw $a0, 0($sp)).",
        Some(40),
    ));
}

/// DockConsoleMessages in the three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_messages_ --test-threads=1`"]
fn shots_b_messages_default() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = messages_shot(theme, (1440.0, 900.0), None, default_entries);
        save(&mut shot, &format!("messages_{name}"));
    }
}

/// DockConsoleCapped: 13,000 dropped, 9,412 kept, the newest selected.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_messages_ --test-threads=1`"]
fn shots_b_messages_capped() {
    const OV: &str = "Exception at 0x00400048: arithmetic overflow in add: 2147483647 + 1 = 2147483648 does not fit in a signed 32-bit register (use addu for wrap-around arithmetic) [Ov - arithmetic overflow]. Execution continues in the exception handler at 0x80000180.";
    const TR: &str = "Exception at 0x00400054: trap: the condition of teq was true (comparing 7 with 7) [Tr - trap]. Execution continues in the exception handler at 0x80000180.";
    let mut shot = messages_shot(ThemeChoice::Light, (1440.0, 900.0), None, |log| {
        let mut i = 0u32;
        while !(log.dropped == 13_000 && log.entries.len() == 9_412) {
            let (text, line) = if i.is_multiple_of(2) { (OV, 18) } else { (TR, 21) };
            log.push_entry(timed(at(11, 20, 41), LogKind::Runtime, text, Some(line)));
            i += 1;
        }
    });
    shot.app(|app| app.panels.messages.selected = Some(app.log.entries.len() - 1));
    shot.frames(3);
    save(&mut shot, "messages_capped");
}

/// EdgeConsoleMessages: 1,284 messages, big repeat counts, a long include path.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_messages_ --test-threads=1`"]
fn shots_b_messages_edge() {
    let mut shot = messages_shot(ThemeChoice::Light, (1440.0, 900.0), None, |log| {
        for i in 0..1_069 {
            log.push_entry(timed(at(10, 50, 0), LogKind::Warning, &format!("warning {i}"), Some(i + 1)));
        }
        for i in 0..210 {
            log.push_entry(timed(at(10, 58, 12), LogKind::Error, &format!("error {i}"), Some(i + 1)));
        }
        log.push_entry(LogEntry {
            repeat: 1_071,
            ..timed(
                at(11, 5, 40),
                LogKind::Warning,
                "Unaligned .word after .byte — the assembler added 3 bytes of padding so the word starts on a multiple of 4",
                Some(1_204),
            )
        });
        log.push_entry(LogEntry {
            repeat: 173,
            loc: Some(SourceLoc::new(1, 88)),
            ..timed(at(10, 58, 12), LogKind::Error, "Macro \"print_int\" expects 1 argument, got 3", None)
                .with_file("C:\\Users\\student\\Documents\\CS-2200\\labs\\lab7\\include\\macros.asm")
        });
        log.push_entry(timed(
            at(10, 58, 12),
            LogKind::Error,
            "Branch target \"merge_sorted_halves_into_buffer_loop_end\" is 140,212 bytes away — too far for beq (max ±131,068)",
            Some(1_722),
        ));
        log.push_entry(timed(
            at(11, 5, 39),
            LogKind::Runtime,
            "Reset: memory cleared, registers zeroed, history emptied",
            None,
        ));
        log.push_entry(assembled(
            at(11, 5, 38),
            "Assembled sorting_lab.asm in 41 ms — 0 errors (the errors above are from the 10:58 attempt)",
        ));
    });
    save(&mut shot, "messages_edge");
}

/// The exception state of the WbRun boards: the runtime error selected and
/// expanded on its hot row, "Messages · 2 ●".
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_messages_ --test-threads=1`"]
fn shots_b_messages_exception() {
    for (theme, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        let mut shot = messages_shot(theme, (1440.0, 900.0), None, |log| {
            log.push_entry(assembled(
                at(10, 44, 2),
                "Assembled fact.asm: 38 instruction words (152 bytes) and 144 bytes of data. Press F5 to run or F7 to step.",
            ));
            log.push_entry(timed(
                at(10, 44, 31),
                LogKind::Error,
                "Runtime exception at 0x00400044: store address not aligned on word boundary 0x7fffeffa [AdES - address error on store]",
                Some(31),
            ));
            log.reveal(1);
        });
        save(&mut shot, &format!("messages_exception_{name}"));
    }
}

/// While the program runs: ● LIVE in the tab bar.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_messages_ --test-threads=1`"]
fn shots_b_messages_running() {
    let mut shot = messages_shot(ThemeChoice::Light, (1440.0, 900.0), Some("main: j main\n"), default_entries);
    shot.key(Key::F5, Modifiers::NONE);
    shot.app(|app| assert!(app.run.running, "the loop runs"));
    save(&mut shot, "messages_running");
    shot.app(|app| app.run.running = false);
}

/// The Messages tab in the 1024 px window (board 2-system/SysNarrow1024.png's dock width).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_messages_ --test-threads=1`"]
fn shots_b_messages_1024() {
    let mut shot = messages_shot(ThemeChoice::Light, (1024.0, 768.0), None, default_entries);
    save(&mut shot, "messages_1024");
}
