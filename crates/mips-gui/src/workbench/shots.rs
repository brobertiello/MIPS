//! See what the layout engine draws (PLAN §0 rule 14): the three stages at
//! 1440, 1280 and 1024 wide next to boards `1-wb/Wb*.png`,
//! `2-system/SysNarrow1280.png` and `SysNarrow1024.png`, the Compact console
//! drawer (closed and open), More ▾, the Machine strip and the caption in
//! Light, Dark and Phosphor, and a popped-out tab. Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_workbench_ --test-threads=1`.

use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers, Pos2, Rect};

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// The factorial example in a `width` × `height` window, in `theme`.
fn factorial(theme: ThemeChoice, width: f32, height: f32) -> Shot {
    let mut shot = Shot::new(width, height);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm");
    shot
}

/// Assemble and step `n` instructions (the boards stop at step 52, in fact(2)).
fn step(shot: &mut Shot, n: usize) {
    shot.key(Key::F3, Modifiers::NONE);
    for _ in 0..n {
        shot.key(Key::F7, Modifiers::NONE);
    }
}

/// Dismiss the toast cards (R45), then let the app settle.
fn quiet(shot: &mut Shot) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
    shot.frames(3);
}

fn save(shot: &mut Shot, name: &str) {
    quiet(shot);
    shot.save(out_dir("workbench").join(format!("{name}.png")));
}

/// The rect of the leaf that holds `tab` in the dock shown.
fn leaf_rect(shot: &mut Shot, tab: Tab) -> Rect {
    let mut rect = Rect::NOTHING;
    shot.app(|app| {
        let dock = app.workbench.dock();
        if let Some(path) = dock.find_tab(&tab) {
            rect = dock.leaf(path.node_path()).map(|l| l.rect).unwrap_or(Rect::NOTHING);
        }
    });
    rect
}

/// The three stages at the boards' three window sizes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_workbench_ --test-threads=1`"]
fn shots_workbench_stages() {
    for (w, h, size) in [(1440.0, 900.0, "1440"), (1280.0, 800.0, "1280"), (1024.0, 768.0, "1024")] {
        let mut shot = factorial(ThemeChoice::Light, w, h);
        save(&mut shot, &format!("write_{size}"));
        shot.key(Key::F3, Modifiers::NONE);
        shot.app(|app| assert_eq!(app.workbench.stage, Stage::Assemble));
        save(&mut shot, &format!("assemble_{size}"));
        for _ in 0..52 {
            shot.key(Key::F7, Modifiers::NONE);
        }
        shot.app(|app| assert_eq!(app.workbench.stage, Stage::Run));
        save(&mut shot, &format!("run_{size}"));
    }
}

/// The Compact Run layout (board SysNarrow1024) in every theme: the drawer
/// closed and open on each tab, and the merged dock with More ▾ open.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_workbench_ --test-threads=1`"]
fn shots_workbench_compact() {
    for (theme, name) in THEMES {
        let mut shot = factorial(theme, 1024.0, 768.0);
        step(&mut shot, 52);
        save(&mut shot, &format!("compact_{name}"));
        shot.app(|app| app.workbench.focus(Tab::Console));
        save(&mut shot, &format!("compact_drawer_console_{name}"));
        shot.app(|app| app.workbench.focus(Tab::Messages));
        save(&mut shot, &format!("compact_drawer_messages_{name}"));
        shot.key(Key::Escape, Modifiers::NONE);
        shot.app(|app| assert!(!app.workbench.drawer_open, "Esc closes the drawer"));
        // More ▾ sits right after the merged leaf's whole tabs.
        let merged = leaf_rect(&mut shot, Tab::Registers);
        shot.click(Pos2::new(merged.left() + 300.0, merged.top() + 20.0));
        save(&mut shot, &format!("compact_more_{name}"));
        shot.key(Key::Escape, Modifiers::NONE);
        shot.app(|app| app.workbench.focus(Tab::Variables));
        save(&mut shot, &format!("compact_variables_{name}"));
        shot.app(|app| app.workbench.focus(Tab::Machine));
        save(&mut shot, &format!("compact_machine_{name}"));
    }
}

/// Asks for n and reads it.
const READ: &str = "        .data
ask:    .asciiz \"Enter n: \"
        .text
main:   li $v0, 4
        la $a0, ask
        syscall
        li $v0, 5
        syscall
        li $v0, 10
        syscall
";

/// A console read in the Compact layout opens the drawer by itself.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_workbench_ --test-threads=1`"]
fn shots_workbench_drawer_waits() {
    let mut shot = Shot::new(1024.0, 768.0);
    shot.app(|app| {
        app.settings.set_theme_choice(ThemeChoice::Light);
        app.doc = crate::document::Document::new(READ.to_string(), None);
    });
    shot.key(Key::F5, Modifiers::NONE).frames(10);
    shot.app(|app| assert!(app.workbench.drawer_open, "the read opened the drawer"));
    save(&mut shot, "compact_read_waits");
}

/// A popped-out tab floats at 70 % of the body; the Medium Run layout with a
/// popped-out Pipeline.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_workbench_ --test-threads=1`"]
fn shots_workbench_pop_out() {
    let mut shot = factorial(ThemeChoice::Light, 1280.0, 800.0);
    step(&mut shot, 12);
    shot.app(|app| {
        let body = app.shell.workspace;
        app.workbench.pop_out(Tab::Pipeline, body);
    });
    save(&mut shot, "popout_1280");
}

/// Badge marks a space after the label, ink on the front tab and toned
/// behind it (R46, R58): Messages with an error, behind and in front.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_workbench_ --test-threads=1`"]
fn shots_workbench_badges() {
    let mut shot = factorial(ThemeChoice::Light, 1440.0, 900.0);
    step(&mut shot, 12);
    shot.app(|app| app.log.push(crate::panels::LogKind::Error, "Runtime error: address out of range"));
    shot.app(|app| app.workbench.focus(Tab::Console));
    save(&mut shot, "badges_behind");
    shot.app(|app| app.workbench.focus(Tab::Messages));
    save(&mut shot, "badges_front");
}

/// WORKBENCH-BASE's shots (wave 2, folded in here by SWEEP, R68): the three
/// stages at 1440 × 900 next to boards `1-wb/Wb*.png`, each dock cropped next to the
/// `1-wb/Dock*.png` boards, and the Run stage in Dark and Phosphor.
mod base {
    use crate::app::MipsApp;
    use crate::panels::Tab;
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};
    use crate::workbench::Stage;
    use eframe::egui::{Key, Modifiers, Rect};

    /// The factorial example in a 1440 × 900 window, in `theme`.
    fn factorial(theme: ThemeChoice) -> Shot {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm");
        shot
    }

    /// Save the whole window as `{name}.png` and every leaf of the dock as
    /// `{name}_{first tab}.png`.
    fn save(shot: &mut Shot, name: &str) {
        let dir = out_dir("workbench_base");
        shot.save(dir.join(format!("{name}.png")));
        let mut leaves: Vec<(Tab, Rect)> = Vec::new();
        shot.app(|app: &mut MipsApp| {
            leaves = app.workbench.dock().iter_leaves().map(|(_, l)| (l.tabs[0], l.rect)).collect();
        });
        let image = shot.image();
        for (tab, rect) in leaves {
            let (x, y) = (rect.left().max(0.0) as u32, rect.top().max(0.0) as u32);
            let (w, h) = (rect.width() as u32, rect.height() as u32);
            if w == 0 || h == 0 || x + w > image.width() || y + h > image.height() {
                continue;
            }
            let crop = image::imageops::crop_imm(&image, x, y, w, h).to_image();
            let path = dir.join(format!("{name}_{tab:?}.png"));
            crop.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
        }
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_workbench_base_write() {
        let mut shot = factorial(ThemeChoice::Light);
        shot.app(|app| assert_eq!(app.workbench.stage, Stage::Write));
        save(&mut shot, "WbWrite");
        shot.app(|app| app.workbench.focus(Tab::Problems));
        save(&mut shot, "WbWrite_problems");
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_workbench_base_assemble() {
        let mut shot = factorial(ThemeChoice::Light);
        shot.key(Key::F3, Modifiers::NONE);
        shot.app(|app| assert_eq!(app.workbench.stage, Stage::Assemble));
        save(&mut shot, "WbAssemble");
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_workbench_base_run() {
        for (theme, name) in [
            (ThemeChoice::Light, "WbRun"),
            (ThemeChoice::Dark, "WbRun_dark"),
            (ThemeChoice::Phosphor, "WbRun_phosphor"),
        ] {
            let mut shot = factorial(theme);
            shot.key(Key::F3, Modifiers::NONE);
            for _ in 0..12 {
                shot.key(Key::F7, Modifiers::NONE);
            }
            shot.app(|app| app.workbench.switch(Stage::Run));
            save(&mut shot, name);
        }
    }

    /// The Wide trees at the 1024 × 768 board size (SysNarrow1024 is WORKBENCH's, wave 7).
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_workbench_base_narrow() {
        let mut shot = Shot::new(1024.0, 768.0);
        shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light)).example("factorial.asm");
        shot.key(Key::F3, Modifiers::NONE);
        shot.app(|app| app.workbench.switch(Stage::Run));
        save(&mut shot, "Narrow1024_run");
    }

    /// A tab popped out into a floating window.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_workbench_base_pop_out() {
        let mut shot = factorial(ThemeChoice::Light);
        shot.key(Key::F3, Modifiers::NONE);
        shot.app(|app| {
            let body = app.shell.workspace;
            app.workbench.pop_out(Tab::Pipeline, body);
        });
        shot.frames(3);
        save(&mut shot, "WbRun_popout");
    }
}
