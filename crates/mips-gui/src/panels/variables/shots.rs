//! Shots of the Variables tab in the real app (PLAN §0 rule 14), cropped to
//! the bottom dock so they sit next to the 560 × 402 boards
//! `1-wb/DockRunBottomVariables.png` and `3-states/EdgeRunBottomVariables.png`.
//! Context menus need a right click, which the Shot API does not have (R52);
//! the ui tests cover them. Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_b_vars_ --test-threads=1`.

use crate::app::MipsApp;
use crate::document::Document;
use crate::panels::Tab;
use crate::settings::ThemeChoice;
use crate::shots::{Shot, out_dir};
use crate::workbench::Stage;
use eframe::egui::{self, Key, Modifiers, Rect};

/// The board's variables, and code that fills `results` the way factorial would.
const BOARD: &str = "# fact.asm
        .data
s_title: .asciiz \"Recursive factorial\\n\"
s_bang:  .asciiz \"! = \"
s_limit: .asciiz \"13! does not fit in 32 bits (it is 6227020800), so we stop at 12.\\n\"
results: .word 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0
pi:      .float 3.1415927
buffer:  .space 64
        .text
main:   la   $s0, results
        li   $t0, 1
        sw   $t0, 0($s0)
        sw   $t0, 4($s0)
        li   $v0, 10
        syscall
";

/// The edge board's variables: a long name and a huge array, a long prompt,
/// odd bytes in a buffer, NaN, the largest double, a missing NUL, a big sparse area.
fn edge_source() -> String {
    let mut scores: Vec<String> = ["87", "92", "-1", "100", "64", "71", "55", "99"].map(String::from).to_vec();
    scores.extend((0..4088).map(|i| (40 + i % 60).to_string()));
    format!(
        "# sorting_lab.asm
        .data
input_array_of_unsorted_student_scores_for_lab7: .word {}
msg_prompt: .asciiz \"Enter the number of scores you want to sort (max 4096), then press Enter: \"
name_buf:   .space 32
nan_marker: .float 0.0
big:        .double 1.7976931348623157e308
not_terminated: .ascii \"ABCD\"
            .byte 1
tmp:        .space 16384
        .text
main:   li   $v0, 10
        syscall
",
        scores.join(", ")
    )
}

/// Close every toast (R45: full-app shots that are not about toasts).
fn dismiss_toasts(app: &mut MipsApp) {
    let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
    for id in ids {
        app.shell.notifier.dismiss(id);
    }
}

/// An app with `src` assembled, in the Run stage with the Variables tab in front.
fn with_source(theme: ThemeChoice, src: &str, width: f32, height: f32) -> Shot {
    let mut shot = Shot::new(width, height);
    shot.app(|app| {
        app.settings.set_theme_choice(theme);
        app.doc = Document::new(src.to_string(), None);
    })
    .key(Key::F3, Modifiers::NONE);
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.workbench.focus(Tab::Variables);
    });
    shot
}

/// Save the whole window and the bottom dock cropped from it.
fn save(shot: &mut Shot, name: &str) {
    shot.app(dismiss_toasts).frames(3);
    let dir = out_dir("b_vars");
    shot.save(dir.join(format!("{name}_full.png")));
    let mut rect = Rect::NOTHING;
    shot.app(|app| rect = app.panels.variables.shown.unwrap_or(Rect::NOTHING));
    assert!(rect.is_positive(), "the Variables tab was drawn");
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

/// DockRunBottomVariables: `results` just written by the last step, in the three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_vars_ --test-threads=1`"]
fn shots_b_vars_board() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = with_source(theme, BOARD, 1440.0, 900.0);
        // la (2 words), li, sw, sw: the last step stores results[1].
        for _ in 0..5 {
            shot.key(Key::F7, Modifiers::NONE);
        }
        shot.app(|app| app.workbench.focus(Tab::Variables));
        save(&mut shot, &format!("vars_board_{name}"));
    }
}

/// EdgeRunBottomVariables: long names, a huge array, odd bytes, NaN, a missing NUL.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_vars_ --test-threads=1`"]
fn shots_b_vars_edge() {
    for (theme, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        let mut shot = with_source(theme, &edge_source(), 1440.0, 900.0);
        shot.app(|app| super::tests::edge_memory(&mut app.machine));
        shot.app(|app| app.workbench.focus(Tab::Variables));
        save(&mut shot, &format!("vars_edge_{name}"));
    }
}

/// The filter typed (".asciiz" → "{total} labels · showing {n}") and a value's tooltip.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_vars_ --test-threads=1`"]
fn shots_b_vars_filter_and_tooltip() {
    let mut shot = with_source(ThemeChoice::Light, BOARD, 1440.0, 900.0);
    for _ in 0..5 {
        shot.key(Key::F7, Modifiers::NONE);
    }
    shot.app(|app| app.workbench.focus(Tab::Variables)).frames(2);
    let mut rect = Rect::NOTHING;
    shot.app(|app| rect = app.panels.variables.shown.unwrap_or(Rect::NOTHING));
    // The results row is the fourth under the header (rows of 24 px).
    shot.hover(rect.min + egui::vec2(260.0, 8.0 + 24.0 + 6.0 + 24.0 + 3.5 * 24.0));
    save(&mut shot, "vars_tooltip");
    shot.click(rect.min + egui::vec2(40.0, 20.0)).type_text(".asciiz");
    save(&mut shot, "vars_filtered");
}

/// The Variables tab expanded and watched, and in the 1024 px window
/// (board 2-system/SysNarrow1024.png's dock width).
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_b_vars_ --test-threads=1`"]
fn shots_b_vars_expanded_1024() {
    let mut shot = with_source(ThemeChoice::Light, &edge_source(), 1024.0, 768.0);
    shot.app(|app| {
        super::tests::edge_memory(&mut app.machine);
        let panel = &mut app.panels.variables;
        panel.expanded.insert("input_array_of_unsorted_student_scores_for_lab7".into());
        panel.watched.insert("nan_marker".into());
        panel.selected = Some("nan_marker".into());
    });
    save(&mut shot, "vars_expanded_1024");
}
