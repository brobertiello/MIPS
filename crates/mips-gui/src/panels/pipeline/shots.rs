//! Shots of the Pipeline tab in the real app (PLAN §0 rule 14), cropped to
//! the top dock so they sit next to the 560 × 330 boards
//! `1-wb/DockRunTopPipeline.png`, `4-more/DockRunTopPipelineOptions.png`,
//! `4-more/DockRunTopPipelineDropped.png` and `3-states/EdgeRunTopPipeline.png`,
//! plus the whole window. Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`.

use crate::app::MipsApp;
use crate::document::Document;
use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{Key, Modifiers, Rect};

const THEMES: [(ThemeChoice, &str); 3] =
    [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

/// A loop with a load-use hazard and a taken jump (the dropped board).
const LOOP: &str = "# loop.asm
        .text
main:   li    $t0, 0
loop:   addi  $t0, $t0, 1
        lw    $t1, 0($sp)
        add   $t2, $t1, $t0
        j     loop
";

/// Long label names and a branch whose delay slot waits (the edge board).
const LONG_NAMES: &str = "# merge.asm
        .data
buf:    .word buf, buf
        .text
main:   la    $a0, buf
merge_sorted_halves_into_buffer_loop:
        lw    $t0, 0($a0)
        lw    $t1, 0($t0)
        beq   $t1, $zero, merge_sorted_halves_into_buffer_loop_end
        addiu $a0, $t0, 4
        j     merge_sorted_halves_into_buffer_loop
        addiu $a0, $a0, -4
merge_sorted_halves_into_buffer_loop_end:
        j     merge_sorted_halves_into_buffer_loop
        nop
";

fn front(app: &mut MipsApp) {
    app.workbench.switch(Stage::Run);
    app.workbench.focus(Tab::Pipeline);
}

/// An app with `src` assembled (after `setup`), in the Run stage with the Pipeline tab in front.
fn with_source(theme: ThemeChoice, src: &str, setup: impl FnOnce(&mut MipsApp)) -> Shot {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        setup(app);
        app.doc = Document::new(src.to_string(), None);
    })
    .key(Key::F3, Modifiers::NONE);
    shot.app(front);
    shot
}

/// Step the machine `n` times.
fn steps(app: &mut MipsApp, n: usize) {
    for _ in 0..n {
        app.machine.step();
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

/// Save the whole window and the top dock cropped from it.
fn save(shot: &mut Shot, name: &str) {
    quiet(shot);
    let dir = out_dir("r_pipe_insp");
    shot.save(dir.join(format!("{name}_full.png")));
    let mut rect = Rect::NOTHING;
    shot.app(|app| rect = app.panels.pipeline.shown.unwrap_or(Rect::NOTHING));
    assert!(rect.is_positive(), "the Pipeline tab was drawn");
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

/// DockRunTopPipeline: the factorial example after 52 steps, three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`"]
fn shots_r_pipe_insp_pipeline() {
    for (theme, name) in THEMES {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").key(Key::F3, Modifiers::NONE);
        shot.app(|app| {
            front(app);
            steps(app, 52);
        });
        shot.frames(3);
        save(&mut shot, &format!("pipeline_{name}"));
    }
}

/// DockRunTopPipelineOptions: forwarding off, branches in EX, Rows 6.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`"]
fn shots_r_pipe_insp_pipeline_options() {
    let mut shot = Shot::new(1440.0, 900.0);
    shot.app(|app| {
        app.settings.set_theme_choice(ThemeChoice::Light);
        app.settings.pipeline.forwarding = false;
        app.settings.pipeline.branch_in_id = false;
        app.settings.pipeline.rows = 6;
    })
    .example("factorial.asm")
    .key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        front(app);
        steps(app, 96);
    });
    shot.frames(3);
    save(&mut shot, "pipeline_options");
}

/// DockRunTopPipelineDropped: a full trace, older instructions dropped, 16 rows.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`"]
fn shots_r_pipe_insp_pipeline_dropped() {
    let mut shot = with_source(ThemeChoice::Light, LOOP, |_| {});
    shot.app(|app| steps(app, 600));
    shot.frames(3);
    save(&mut shot, "pipeline_dropped");
}

/// EdgeRunTopPipeline: delay slots on, long label names, thousands of cycles.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`"]
fn shots_r_pipe_insp_pipeline_edge() {
    let mut shot = with_source(ThemeChoice::Light, LONG_NAMES, |app| {
        app.settings.machine.delay_slots = true;
        app.settings.machine.trace_capacity = 10_000;
    });
    shot.app(|app| steps(app, 6_000));
    shot.frames(3);
    save(&mut shot, "pipeline_edge");
}

/// SysNarrow1280: the shorter top dock of the 1280 × 800 window.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_pipe_insp_ --test-threads=1`"]
fn shots_r_pipe_insp_pipeline_1280() {
    let mut shot = Shot::new(1280.0, 800.0);
    shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light))
        .example("factorial.asm")
        .key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        front(app);
        steps(app, 52);
    });
    shot.frames(3);
    save(&mut shot, "pipeline_1280");
}
