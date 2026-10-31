//! Shots of the export sheet (PLAN §0 rule 14), to `target/shots/export/`:
//!
//! * `sheet_stale_{light,dark,phosphor}.png`: `5-windows/WinExportSheet.png`
//!   (factorial assembled and stepped 52 times, then edited twice, over the
//!   Assemble stage; Data segment dump chosen; the stale banner).
//! * `sheet_960.png`: the same at 960 × 600 (the sheet stays below the header).
//! * `sheet_range.png`: Memory range… chosen (the placeholder).
//! * `sheet_raw.png`: Text segment as raw bytes (rows of bytes).
//! * `sheet_not_assembled.png`: Write, nothing assembled: the state exports
//!   greyed, Registers… hovered with its reason.
//!
//! Run with `cargo test -p mips-gui --lib -- --ignored shots_export_ --test-threads=1`.

use crate::commands::Command;
use crate::export::ExportKind;
use crate::panels::Action;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui;

/// Close every toast (R45), so the shot shows the sheet only.
fn dismiss_toasts(shot: &mut Shot) {
    shot.app(|app| {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    });
}

/// The board's state: factorial assembled, stepped 52 times, shown in
/// Assemble, then edited twice (the build is out of date).
fn stale(width: f32, height: f32, theme: ThemeChoice) -> Shot {
    let mut shot = Shot::new(width, height);
    shot.app(|app| app.settings.set_theme_choice(theme));
    shot.example("factorial.asm").key(egui::Key::F3, egui::Modifiers::NONE);
    for _ in 0..52 {
        shot.key(egui::Key::F7, egui::Modifiers::NONE);
    }
    shot.app(|app| {
        assert_eq!(app.machine.stats.instructions, 52);
        app.actions.push(Action::SwitchStage(Stage::Assemble));
    });
    shot.app(|app| {
        for _ in 0..2 {
            app.doc.text.push_str("# changed\n");
            app.doc.mark_edited();
        }
    });
    dismiss_toasts(&mut shot);
    shot
}

/// Open the sheet on `kind` (as File ▸ Export does) and let it settle.
fn open(shot: &mut Shot, kind: ExportKind) {
    shot.app(|app| app.shell.commands.push(Command::Export(kind)));
    shot.frames(3);
    dismiss_toasts(shot);
    shot.frames(2);
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_export_ --test-threads=1`"]
fn shots_export_sheet() {
    let dir = out_dir("export");
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = stale(1440.0, 900.0, theme);
        open(&mut shot, ExportKind::DataDump);
        shot.app(|app| {
            assert!(app.shell.windows.export_sheet.open);
            assert_eq!(app.workbench.stage, Stage::Assemble);
            assert!(app.doc.needs_assemble(), "stale");
        });
        shot.save(dir.join(format!("sheet_stale_{name}.png")));
    }
    let mut shot = stale(960.0, 600.0, ThemeChoice::Light);
    open(&mut shot, ExportKind::DataDump);
    shot.save(dir.join("sheet_960.png"));
}

#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_export_ --test-threads=1`"]
fn shots_export_kinds() {
    let dir = out_dir("export");
    let mut shot = stale(1440.0, 900.0, ThemeChoice::Light);
    open(&mut shot, ExportKind::MemoryRange);
    shot.save(dir.join("sheet_range.png"));
    let mut shot = stale(1440.0, 900.0, ThemeChoice::Dark);
    open(&mut shot, ExportKind::TextRaw);
    shot.save(dir.join("sheet_raw.png"));
    // Nothing assembled: the state exports are greyed.
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light));
    shot.example("factorial.asm");
    dismiss_toasts(&mut shot);
    shot.app(|app| assert!(app.machine.program.is_none()));
    shot.app(|app| app.shell.commands.push(Command::Act(Action::OpenExportSheet(None))));
    shot.frames(3);
    let mut regs = egui::Pos2::ZERO;
    shot.app(|app| {
        let sheet = &app.shell.windows.export_sheet;
        assert_eq!(sheet.kind, Some(ExportKind::TextHex));
        regs = sheet.rects.items.iter().find(|(k, _)| *k == ExportKind::Registers).unwrap().1.center();
    });
    shot.hover(regs);
    shot.save(dir.join("sheet_not_assembled.png"));
}
