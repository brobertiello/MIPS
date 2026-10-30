//! Shots of the Memory tab in the real app (PLAN §0 rule 14), cropped to the
//! bottom dock so they sit next to the 560 × 402 boards:
//! `1-wb/DockRunBottomMemory.png`, `4-more/DockRunBottomMemEdit.png`,
//! `DockRunBottomMemEditBad.png`, `DockRunBottomMemDouble.png`,
//! `DockRunBottomMemDoubleBad.png`, `DockRunBottomMemRunning.png`, and the
//! BadVAddr state of `3-states/WbRunException.png`. Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_b_memory_ --test-threads=1`.

use super::edit::{MemEdit, MemEditKey};
use super::{Follow, REGISTER_CONTEXT_ROWS};
use crate::app::MipsApp;
use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers};
use mips_core::isa::registers::SP;
use mips_core::layout::DATA_BASE;

/// The factorial example, assembled and stepped `steps` times, in the Run
/// stage with the Memory tab in front.
fn factorial(theme: ThemeChoice, steps: usize) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").key(Key::F3, Modifiers::NONE);
    for _ in 0..steps {
        shot.key(Key::F7, Modifiers::NONE);
    }
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Memory);
    });
    shot
}

/// Show `$sp` the way its chip does.
fn sp_chip(app: &mut MipsApp) {
    let sp = app.machine.cpu.reg(SP);
    let m = &mut app.panels.memory;
    m.goto_text = "$sp".into();
    m.jump_to(sp, REGISTER_CONTEXT_ROWS);
    m.cells.selected = Some(sp);
    m.follow = Some(Follow::Sp);
}

/// Show `.data` the way its chip does.
fn data_chip(app: &mut MipsApp) {
    let m = &mut app.panels.memory;
    m.goto_text = ".data".into();
    m.jump_to(DATA_BASE, 0);
    m.follow = None;
}

/// Open the editor on `key` and type `text` into it.
fn edit(shot: &mut Shot, key: MemEditKey, text: &str) {
    shot.app(|app| {
        let edit = MemEdit::with_format(key, &app.machine, app.settings.mem_format);
        app.panels.memory.cells.edit = Some(edit);
    });
    shot.frames(2);
    shot.type_text(text);
    shot.frames(2);
}

/// Save the whole window and the bottom dock (the tab bar, the frame and
/// the Memory tab) cropped from it.
fn save(shot: &mut Shot, name: &str) {
    let dir = out_dir("b_memory");
    shot.save(dir.join(format!("{name}_full.png")));
    let mut rect = eframe::egui::Rect::NOTHING;
    shot.app(|app| rect = app.panels.memory.shown);
    assert!(rect.is_positive(), "the Memory tab was drawn");
    let image = shot.image();
    // The tab bar (36 px + the frame + its rule) sits above the body, the frame around it.
    let left = (rect.left() - 2.0).max(0.0) as u32;
    let top = (rect.top() - 39.0).max(0.0) as u32;
    let right = ((rect.right() + 2.0) as u32).min(image.width());
    let bottom = ((rect.bottom() + 2.0) as u32).min(image.height());
    let crop = image::imageops::crop_imm(&image, left, top, right - left, bottom - top).to_image();
    let path = dir.join(format!("{name}.png"));
    crop.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
    println!("{name}: dock {}x{} at ({left}, {top})", right - left, bottom - top);
}

/// DockRunBottomMemory: paused in fact(0) after it saved $ra and n, `$sp ✓`, in the three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_memory_default() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = factorial(theme, 10);
        shot.app(sp_chip);
        shot.frames(3);
        save(&mut shot, &format!("memory_default_{name}"));
    }
}

/// DockRunBottomMemEdit / MemEditBad: a word of `.data` being edited.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_memory_edit() {
    for (text, name) in [("2", "memory_edit"), ("5000000000", "memory_edit_bad")] {
        let mut shot = factorial(ThemeChoice::Light, 5);
        shot.app(data_chip);
        shot.frames(2);
        edit(&mut shot, MemEditKey::Word(DATA_BASE + 0x10), text);
        save(&mut shot, name);
    }
}

/// DockRunBottomMemDouble / MemDoubleBad: the Double format, a double being edited.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_memory_double() {
    for (text, name) in [("2.5", "memory_double"), ("2,5", "memory_double_bad")] {
        let mut shot = factorial(ThemeChoice::Light, 5);
        shot.app(|app| {
            data_chip(app);
            app.panels.memory.double_request = Some(true);
        });
        shot.frames(2);
        shot.app(|app| assert_eq!(app.settings.mem_format, crate::format::NumFormat::Float));
        edit(&mut shot, MemEditKey::Double(DATA_BASE + 0x20), text);
        save(&mut shot, name);
    }
}

/// DockRunBottomMemRunning: running at full speed (a live snapshot), after a
/// double-click on a word was refused.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_memory_running() {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light))
        .example("keyboard_echo.asm")
        .key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        app.settings.run_speed = 0;
        app.actions.push(crate::panels::Action::Run);
    });
    shot.frames(10);
    shot.app(|app| {
        assert!(app.run.running, "the echo loop keeps running");
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Memory);
        sp_chip(app);
        let sp = app.machine.cpu.reg(SP);
        app.panels.memory.cells.blocked = Some((MemEditKey::Word(sp & !3), 1.0e9));
    });
    shot.frames(10);
    shot.app(|app| assert!(app.run_view.live, "max speed shows a live snapshot"));
    save(&mut shot, "memory_running");
}

/// WbRunException (Memory): `sw $ra, 4($sp)` with `$sp` 6 below its start
/// stops with AdES at BadVAddr 0x7fffeffa; both words it straddles are red.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_memory_exception() {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| {
        app.settings.set_theme_choice(ThemeChoice::Light);
        app.doc.text = "        .text\nmain:   addi    $sp, $sp, -6\n        sw      $ra, 4($sp)\n        li      $v0, 10\n        syscall\n".into();
        app.doc.mark_edited();
    })
    .key(Key::F3, Modifiers::NONE)
    .key(Key::F7, Modifiers::NONE)
    .key(Key::F7, Modifiers::NONE);
    shot.app(|app| {
        assert!(super::BadAccess::from_machine(&app.machine).is_some(), "{:?}", app.machine.status);
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Memory);
        sp_chip(app);
    });
    shot.frames(3);
    save(&mut shot, "memory_exception");
}

/// The Stack tab skeleton (today's stack view on the shared table), for a look.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_memory_stack_skeleton() {
    let mut shot = factorial(ThemeChoice::Light, 21);
    shot.app(|app| app.workbench.focus(Tab::Stack));
    shot.frames(2);
    shot.save(out_dir("b_memory").join("stack_skeleton_full.png"));
}

/// The Memory tab in the 1024 px window (board 2-system/SysNarrow1024.png's dock width).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
fn shots_b_memory_1024() {
    let mut shot = Shot::new(1024.0, 768.0);
    shot.example("factorial.asm").key(Key::F3, Modifiers::NONE);
    for _ in 0..10 {
        shot.key(Key::F7, Modifiers::NONE);
    }
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Memory);
        sp_chip(app);
    });
    shot.frames(3);
    save(&mut shot, "memory_1024");
}
