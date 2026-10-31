//! Shots of the workbench chrome after POLISH-KIT (PLAN §0 rule 14), to
//! `target/shots/polish_kit/`: the three stages at 1440, 1280, 1024 and
//! 960 px (boards `1-wb/Wb*.png`, `2-system/SysNarrow1280.png`,
//! `SysNarrow1024.png`), the same at 24 pt text, the Compact Run dock with
//! More ▾ open and the drawer, badges, and Run in Dark and Phosphor (boards
//! `2-system/SysRunDark.png`, `SysRunPhosphor.png`, with the vignette).
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_polish_kit_ --test-threads=1`.

use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use eframe::egui::{Key, Modifiers, Pos2};

/// The factorial example in a `width` × `height` window, in `theme`, at `text` pt.
fn factorial(theme: ThemeChoice, width: f32, height: f32, text: f32) -> Shot {
    let mut shot = Shot::new(width, height);
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.settings.font_size = text;
        app.settings.code_font_size = text;
    })
    .example("factorial.asm");
    shot
}

/// Assemble and step `n` instructions (the boards stop at step 52, in fact(2)).
fn step(shot: &mut Shot, n: usize) {
    shot.key(Key::F3, Modifiers::NONE);
    for _ in 0..n {
        shot.key(Key::F7, Modifiers::NONE);
    }
}

/// Dismiss the toast cards (R45), settle and save.
fn save(shot: &mut Shot, name: &str) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
    shot.frames(3);
    shot.save(out_dir("polish_kit").join(format!("{name}.png")));
}

/// The three stages at every width, at 14 and 24 pt.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_kit_ --test-threads=1`"]
fn shots_polish_kit_widths() {
    for text in [14.0, 24.0] {
        for (w, h) in [(1440.0, 900.0), (1280.0, 800.0), (1024.0, 768.0), (960.0, 600.0)] {
            let tag = format!("{w}_{text}pt");
            let mut shot = factorial(ThemeChoice::Light, w, h, text);
            save(&mut shot, &format!("write_{tag}"));
            shot.key(Key::F3, Modifiers::NONE);
            save(&mut shot, &format!("assemble_{tag}"));
            for _ in 0..52 {
                shot.key(Key::F7, Modifiers::NONE);
            }
            save(&mut shot, &format!("run_{tag}"));
        }
    }
}

/// The Compact Run dock: More ▾ open, the drawer open, and the badges.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_kit_ --test-threads=1`"]
fn shots_polish_kit_compact() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = factorial(theme, 1024.0, 768.0, 14.0);
        step(&mut shot, 52);
        save(&mut shot, &format!("compact_{name}"));
        let mut merged = eframe::egui::Rect::NOTHING;
        shot.app(|app| {
            let dock = app.workbench.dock();
            let path = dock.find_tab(&Tab::Registers).expect("merged leaf");
            merged = dock.leaf(path.node_path()).expect("leaf").rect;
        });
        shot.click(Pos2::new(merged.left() + 300.0, merged.top() + 20.0));
        save(&mut shot, &format!("compact_more_{name}"));
        shot.key(Key::Escape, Modifiers::NONE);
        shot.app(|app| app.workbench.focus(Tab::Console));
        save(&mut shot, &format!("compact_drawer_{name}"));
    }
}

/// Run at 1440 in Dark and Phosphor (vignette and scanlines over everything),
/// with an error in Messages for the toned badge.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_polish_kit_ --test-threads=1`"]
fn shots_polish_kit_run_themes() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = factorial(theme, 1440.0, 900.0, 14.0);
        step(&mut shot, 52);
        shot.app(|app| app.log.push(crate::panels::LogKind::Error, "Runtime error: address out of range"));
        save(&mut shot, &format!("run_{name}"));
    }
}
