//! FINISH (wave 10b, R89): the one warning count over the `assemble_warnings`
//! scenario, and the package's shots (PLAN §0 rule 14), to
//! `target/shots/finish/`:
//!
//! * `warnings_1440`, `warnings_1440_report`: 4-more/WbAssembleWarnings.png and
//!   DockAssembleWarnings.png (one count everywhere; the last message card
//!   above the CTA row).
//! * `report_{1440,1024}`: 1-wb/WbAssemble.png's Report with the example's
//!   longer list, folded so its last card shows in full above the CTA row.
//! * `assemble_1024_24pt`: the listing keeps SOURCE readable at 1024 px and
//!   24 pt (2-system/SysNarrow1024.png at large text).
//! * `run_960_24pt`: the Run CODE view at 960 × 600 and 24 pt (annotations
//!   never over the operands; the logo's gap from the stage tabs).
//! * `run_1440`, `run_1280`: 1-wb/WbRun.png and 2-system/SysNarrow1280.png
//!   (the Machine tab's segment strip at the bottom, R87).
//! * `undo_toast`: 5-windows/WinToasts.png (the ↺ Undo disc).
//! * `breakpoints`: 5-windows/WinBreakpoints.png (resizes vertically only).
//! * `app_menu`, `shortcuts`: 5-windows/WbWindow.png and WinShortcuts.png
//!   (`Ctrl+⇧+S` with the painted ⇧).
//!
//! Toasts are dismissed before each capture unless the shot is about them
//! (R45). Run them one at a time (R24):
//! `cargo test -p mips-gui --lib -- --ignored shots_finish_ --test-threads=1`.

use crate::app::MipsApp;
use crate::assemble_stage::{self, BuildState, build_state};
use crate::panels::testing::scenarios::{Scenario, scenario_app};
use eframe::egui;

/// Every text painted in a frame.
fn painted(out: &egui::FullOutput) -> Vec<String> {
    fn walk(shape: &egui::Shape, texts: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => texts.push(t.galley.text().to_string()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, texts)),
            _ => {}
        }
    }
    let mut texts = Vec::new();
    for clipped in &out.shapes {
        walk(&clipped.shape, &mut texts);
    }
    texts
}

/// R89 item 1: the listing strip, the header hint, the Report, the status
/// bar and Problems show one number: the assembler's warning plus the unused
/// label, and no surface shows the assembler's count alone.
#[test]
fn one_warning_count_in_the_assemble_warnings_scenario() {
    let mut a = scenario_app(Scenario::AssembleWarnings);
    a.dismiss_toasts();
    a.frame();
    let out = a.frame();
    let texts = painted(&out);
    let app: &MipsApp = &a.app;
    let build = app.doc.last_build.clone().expect("a build");
    assert_eq!(build.warning_count(), 1, "the assembler's .ent warning");
    assert_eq!(assemble_stage::report_warnings(&app.doc, &build), 2, "plus the unused label");
    assert_eq!(build_state(&app.doc, &app.shell.frame_ui), BuildState::Ok { warnings: 2 });
    assert_eq!(app.doc.problems().warnings, 2, "Problems");
    let has = |needle: &str| texts.iter().any(|t| t.contains(needle));
    for needle in [
        "Assembled with 2 warnings.",
        "2 warnings \u{2014} they don\u{2019}t block Run",
        "ASSEMBLED \u{b7} 2 WARNINGS",
        "0 ERRORS \u{b7} 2 WARNINGS",
        "0 errors \u{b7} 2 warnings",
        "with 2 warnings",
    ] {
        assert!(has(needle), "{needle:?} is painted: {texts:#?}");
    }
    let one = texts.iter().filter(|t| t.to_lowercase().contains("1 warning")).collect::<Vec<_>>();
    assert!(one.is_empty(), "no surface counts the assembler's warning alone: {one:?}");
}

mod shots {
    use crate::app::MipsApp;
    use crate::commands::{Command, ShellWindow};
    use crate::panels::reference::dock::shots::FACT;
    use crate::panels::{Action, Tab};
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};
    use crate::workbench::Stage;
    use eframe::egui::{self, Key, Modifiers, Rect};
    use mips_core::SourceLoc;

    fn dismiss_toasts(app: &mut MipsApp) {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    }

    fn save(shot: &mut Shot, name: &str) {
        shot.app(dismiss_toasts).frames(3);
        shot.save(out_dir("finish").join(format!("{name}.png")));
    }

    /// Save the leaf holding `tab` as `{name}.png`.
    fn save_leaf(shot: &mut Shot, name: &str, tab: Tab) {
        shot.app(dismiss_toasts).frames(3);
        let mut leaf: Option<Rect> = None;
        shot.app(|app| {
            leaf = app.workbench.dock().iter_leaves().find(|(_, l)| l.tabs.contains(&tab)).map(|(_, l)| l.rect);
        });
        let image = shot.image();
        let rect = leaf.expect("the tab's leaf");
        let (x, y) = (rect.left().max(0.0) as u32, rect.top().max(0.0) as u32);
        let w = (rect.width() as u32).min(image.width().saturating_sub(x));
        let h = (rect.height() as u32).min(image.height().saturating_sub(y));
        let crop = image::imageops::crop_imm(&image, x, y, w, h).to_image();
        let path = out_dir("finish").join(format!("{name}.png"));
        crop.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
    }

    /// The board's fact.asm (`src`), untitled and edited, at `w` × `h` and `text` pt.
    fn fact(w: f32, h: f32, text: f32, src: &str) -> Shot {
        let mut shot = Shot::new(w, h);
        shot.app(|app| {
            app.settings.set_theme_choice(ThemeChoice::Light);
            app.settings.font_size = text;
            app.settings.code_font_size = text;
        })
        .example("factorial.asm")
        .app(|app| {
            app.doc.text = src.to_string();
            app.doc.path = None;
            app.doc.mark_edited();
        });
        shot.frames(3);
        shot
    }

    /// The factorial example, assembled, in Run after 52 steps (the boards' state).
    fn run(w: f32, h: f32, text: f32) -> Shot {
        let mut shot = Shot::new(w, h);
        shot.app(|app| {
            app.settings.set_theme_choice(ThemeChoice::Light);
            app.settings.font_size = text;
            app.settings.code_font_size = text;
        })
        .example("factorial.asm")
        .key(Key::F3, Modifiers::NONE);
        for _ in 0..52 {
            shot.key(Key::F7, Modifiers::NONE);
        }
        shot.app(|app| assert_eq!(app.workbench.stage, Stage::Run));
        shot
    }

    fn assemble(shot: &mut Shot, tab: Tab) {
        shot.key(Key::F3, Modifiers::NONE).app(|app| {
            app.workbench.switch(Stage::Assemble);
            app.workbench.focus(tab);
        });
        shot.frames(3);
    }

    /// WbAssembleWarnings / DockAssembleWarnings: `.ent` warns, and the
    /// example's data labels are unused lints; at 1024 px and 24 pt the listing.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_finish_ --test-threads=1`"]
    fn shots_finish_warnings() {
        let src = format!("        .ent main\n{FACT}");
        let mut shot = fact(1440.0, 900.0, 14.0, &src);
        assemble(&mut shot, Tab::Report);
        save(&mut shot, "warnings_1440");
        save_leaf(&mut shot, "warnings_1440_report", Tab::Report);
        for (w, h) in [(1024.0, 768.0), (1440.0, 900.0)] {
            let mut shot = fact(w, h, 24.0, &src);
            assemble(&mut shot, Tab::Report);
            save(&mut shot, &format!("assemble_{w}_24pt"));
        }
        let mut shot = fact(1024.0, 768.0, 24.0, FACT);
        assemble(&mut shot, Tab::Report);
        save(&mut shot, "assemble_1024_24pt_ok");
        for (w, h) in [(1024.0, 768.0), (960.0, 600.0)] {
            let mut shot = fact(w, h, 14.0, &src);
            assemble(&mut shot, Tab::Report);
            save(&mut shot, &format!("assemble_{w}"));
        }
        // The example's five unused labels and the pseudo-op note overflow the
        // Report at 1440 and 1024: the list folds above the CTA row.
        for (w, h) in [(1440.0, 900.0), (1024.0, 768.0)] {
            let mut shot = fact(w, h, 14.0, FACT);
            assemble(&mut shot, Tab::Report);
            save_leaf(&mut shot, &format!("report_{w}"), Tab::Report);
        }
    }

    /// The Run stage at 960 × 600 and 24 pt; WbRun and SysNarrow1280 (R87).
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_finish_ --test-threads=1`"]
    fn shots_finish_run() {
        let mut shot = run(960.0, 600.0, 24.0);
        save(&mut shot, "run_960_24pt");
        let mut shot = run(960.0, 600.0, 14.0);
        save(&mut shot, "run_960_14pt");
        for (w, h) in [(1440.0, 900.0), (1280.0, 800.0)] {
            let mut shot = run(w, h, 14.0);
            save(&mut shot, &format!("run_{w}"));
            save_leaf(&mut shot, &format!("run_{w}_machine"), Tab::Machine);
        }
    }

    /// WinToasts: the Undo card after Clear all breakpoints.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_finish_ --test-threads=1`"]
    fn shots_finish_undo_toast() {
        let mut shot = run(1440.0, 900.0, 14.0);
        shot.app(|app| {
            dismiss_toasts(app);
            for line in [34, 40] {
                app.actions.push(Action::ToggleBreakpointAtLine(SourceLoc::new(0, line)));
            }
        });
        shot.app(|app| app.actions.push(Action::ClearBreakpoints)).frames(3);
        shot.save(out_dir("finish").join("undo_toast.png"));
    }

    /// WinBreakpoints: three breakpoints, the window sized to its rows.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_finish_ --test-threads=1`"]
    fn shots_finish_breakpoints() {
        let mut shot = run(1440.0, 900.0, 14.0);
        shot.app(|app| {
            for line in [34, 40, 44] {
                app.actions.push(Action::ToggleBreakpointAtLine(SourceLoc::new(0, line)));
            }
        });
        shot.app(|app| app.actions.push(Action::ShowBreakpoints)).frames(6);
        save(&mut shot, "breakpoints");
    }

    /// WbWindow (the app menu) and WinShortcuts: Save As is `Ctrl+⇧+S`.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_finish_ --test-threads=1`"]
    fn shots_finish_shortcuts() {
        let mut shot = run(1440.0, 900.0, 14.0);
        shot.app(dismiss_toasts);
        let mut logo = egui::Pos2::ZERO;
        shot.app(|app| logo = app.shell.logo.center());
        shot.click(logo).frames(3);
        shot.save(out_dir("finish").join("app_menu.png"));
        let mut shot = run(1440.0, 900.0, 14.0);
        shot.app(|app| app.shell.commands.push(Command::OpenWindow(ShellWindow::Shortcuts))).frames(4);
        save(&mut shot, "shortcuts");
    }
}
