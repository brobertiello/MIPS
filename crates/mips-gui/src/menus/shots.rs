//! Shots of the app menu and the Export menu (PLAN §0 rule 14), to
//! `target/shots/menu/`:
//!
//! * `app_menu_{light,dark,phosphor}.png`: `5-windows/WbWindow.png` (the Run
//!   stage paused after 52 steps of factorial, two recent files, Export hot).
//! * `app_menu_960.png`: the same at 960 × 600.
//! * `file_not_assembled.png`: `5-windows/WinExportMenu.png` (Write, nothing
//!   assembled: the state exports greyed, Registers… hovered with its reason).
//! * `export_menu.png`: the Assemble header's Export dump… menu.
//!
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_menu_ --test-threads=1`.

use super::row_rect;
use crate::appearance::{self, StyleKey};
use crate::header::fixtures::{self, Fixture};
use crate::header::{HeaderLayout, Part};
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::theme::palette;
use crate::wb::canvas;
use crate::workbench::Stage;
use eframe::egui::{self, Pos2, Rect, UiBuilder, Vec2};
use egui_kittest::Harness;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

/// Two recent files that exist (the board's fact.asm and sorting_lab.asm).
fn recent_files() -> Vec<PathBuf> {
    let dir = std::env::temp_dir().join(format!("mips-menu-shots-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    ["fact.asm", "sorting_lab.asm"]
        .iter()
        .map(|name| {
            let path = dir.join(name);
            std::fs::write(&path, "main: li $v0, 10\n      syscall\n").unwrap();
            path
        })
        .collect()
}

/// Close every toast (R45), so the shot shows the menu only.
fn dismiss_toasts(shot: &mut Shot) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
}

/// Click the logo and wait for the menu.
fn open_menu(shot: &mut Shot) {
    let mut logo = Pos2::ZERO;
    shot.app(|app| logo = app.shell.logo.center());
    shot.click(logo).frames(3);
}

/// Hover the row labelled `label` (the menu must be open).
fn hover_row(shot: &mut Shot, label: &str) {
    let rect = row_rect(label).unwrap_or_else(|| panic!("no row {label:?} drawn"));
    shot.hover(rect.left_center() + Vec2::new(rect.width() * 0.4, 0.0)).frames(2);
}

/// The WbWindow board's state: factorial assembled and stepped 52 times, paused in Run.
fn run_paused(width: f32, height: f32, theme: ThemeChoice) -> Shot {
    let mut shot = Shot::new(width, height);
    let recent = recent_files();
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.settings.recent_files = recent;
    });
    shot.example("factorial.asm").key(egui::Key::F3, egui::Modifiers::NONE);
    for _ in 0..52 {
        shot.key(egui::Key::F7, egui::Modifiers::NONE);
    }
    shot.app(|app| assert_eq!(app.workbench.stage, Stage::Run));
    dismiss_toasts(&mut shot);
    shot
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_menu_ --test-threads=1`"]
fn shots_menu_app_menu() {
    let dir = out_dir("menu");
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = run_paused(1440.0, 900.0, theme);
        open_menu(&mut shot);
        hover_row(&mut shot, "Export");
        shot.save(dir.join(format!("app_menu_{name}.png")));
    }
    let mut shot = run_paused(960.0, 600.0, ThemeChoice::Light);
    open_menu(&mut shot);
    hover_row(&mut shot, "Step over");
    shot.save(dir.join("app_menu_960.png"));
    // A submenu: Examples ▸ a category.
    let mut shot = run_paused(1440.0, 900.0, ThemeChoice::Light);
    open_menu(&mut shot);
    hover_row(&mut shot, "Examples");
    let category = super::example_categories(crate::examples::EXAMPLES)[1].0;
    hover_row(&mut shot, category);
    shot.save(dir.join("app_menu_examples.png"));
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_menu_ --test-threads=1`"]
fn shots_menu_file_not_assembled() {
    let dir = out_dir("menu");
    let mut shot = Shot::new(1440.0, 900.0);
    let recent = recent_files();
    shot.app(|app| {
        app.settings.set_theme_choice(ThemeChoice::Light);
        app.settings.recent_files = recent;
    });
    shot.example("factorial.asm");
    shot.app(|app| assert!(app.machine.program.is_none(), "nothing assembled"));
    dismiss_toasts(&mut shot);
    open_menu(&mut shot);
    hover_row(&mut shot, "Registers…");
    shot.save(dir.join("file_not_assembled.png"));
}

/// The Assemble header's Export dump… menu, drawn by the real header (its fixtures).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_menu_ --test-threads=1`"]
fn shots_menu_export_menu() {
    let dir = out_dir("menu");
    for (theme, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        let parts: Rc<RefCell<Vec<(Part, Rect)>>> = Rc::default();
        let recorded = parts.clone();
        let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
        let run = fixtures::paused();
        let mut first = true;
        let mut harness = Harness::builder()
            .with_size(Vec2::new(1440.0, 600.0))
            .with_pixels_per_point(1.0)
            .with_max_steps(60)
            .wgpu()
            .build_ui(move |ui| {
                if first {
                    first = false;
                    crate::fonts::install(ui.ctx());
                    appearance::apply(ui.ctx(), StyleKey { theme, body: 14.0, mono: 14.0 });
                    ui.ctx().request_repaint();
                }
                let screen = ui.ctx().content_rect();
                let mut root = ui.new_child(UiBuilder::new().max_rect(screen));
                root.set_clip_rect(screen);
                let p = palette(&root);
                root.painter().rect_filled(screen, 0.0, p.canvas);
                canvas::grid(root.painter(), screen, &p);
                let mut out = Vec::new();
                let layout: HeaderLayout = fx.header(&mut root, Stage::Assemble, &run, &mut out);
                *recorded.borrow_mut() = layout.parts;
            });
        harness.run();
        let export =
            parts.borrow().iter().find(|(p, _)| *p == Part::Control(1)).map(|(_, r)| *r).expect("Export dump…");
        harness.hover_at(export.center());
        harness.event(egui::Event::PointerButton {
            pos: export.center(),
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: egui::Modifiers::NONE,
        });
        harness.event(egui::Event::PointerButton {
            pos: export.center(),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run();
        // The pointer rests on the button (a row's tooltip would cover the menu).
        let row = row_rect("Data segment dump…").expect("the Export menu is open");
        assert!(row.top() > export.bottom(), "below its button");
        let path = dir.join(format!("export_menu_{name}.png"));
        std::fs::create_dir_all(&dir).unwrap();
        harness.render().expect("rendered").save(&path).unwrap();
    }
}
