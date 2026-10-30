//! Shots of the hover card (PLAN §0 rule 14), compared with
//! `design/screens/4-more/WbWriteHover.png`. The editor shows the card from
//! wave 6 on (W-CHROME wires it), so these shots draw the board's code lines
//! in a plain pane and the real card over the hovered `lw` of line 40, at the
//! board's positions, in Light, Dark and Phosphor. Run with
//! `cargo test -p mips-gui --lib -- --ignored shots_w_help_ --test-threads=1`.

use super::card;
use crate::appearance::{self, StyleKey};
use crate::panels::editor::help::{HelpTarget, help_for, help_for_line};
use crate::panels::testing;
use crate::settings::ThemeChoice;
use crate::shots::out_dir;
use crate::theme::palette;
use crate::wb::{TypeRole, text};
use eframe::egui::{self, Pos2, Rect, pos2, vec2};
use egui_kittest::Harness;
use mips_core::Severity;
use mips_core::isa::Op;

/// The board's lines 25–40: (number, label, mnemonic, operands, comment).
const LINES: [(u32, &str, &str, &str, &str); 16] = [
    (25, "", "move", "$s1, $v0", ""),
    (26, "", "j", "print", ""),
    (27, "", "", "", ""),
    (28, "", "", "", "# int fact(int n)"),
    (29, "", "", "", "# returns n! in $v0"),
    (30, "fact:", "addi", "$sp, $sp, -8", "# push frame"),
    (31, "", "sw", "$ra, 4($sp)", ""),
    (32, "", "sw", "$a0, 0($sp)", ""),
    (33, "", "slti", "$t0, $a0, 2", "# n < 2 ?"),
    (34, "", "beq", "$t0, $zero, recurse", ""),
    (35, "", "li", "$v0, 1", "# base case"),
    (36, "", "addi", "$sp, $sp, 8", ""),
    (37, "", "jr", "$ra", ""),
    (38, "recurse:", "addi", "$a0, $a0, -1", ""),
    (39, "", "jal", "fact", "# fact(n-1)"),
    (40, "", "lw", "$a0, 0($sp)", "# restore n"),
];

/// The editor pane and the hovered `lw` on the board.
const PANE: Rect = Rect { min: Pos2::new(22.0, 110.0), max: Pos2::new(922.0, 818.0) };
const LW_40: Rect = Rect { min: Pos2::new(164.0, 764.0), max: Pos2::new(181.0, 785.0) };

/// Draw the pane, the code lines and the card for `help`.
fn scene(ui: &mut egui::Ui, help: &crate::panels::editor::help::Help, diags: &[(Severity, &str)]) {
    let p = palette(ui);
    let painter = ui.painter().clone();
    painter.rect_filled(ui.max_rect(), 0.0, p.canvas);
    painter.rect_filled(PANE, 0.0, p.panel);
    painter.rect_stroke(PANE, 0.0, p.frame, egui::StrokeKind::Inside);
    let mono = text::font(ui, TypeRole::Code);
    for (n, label, mn, ops, comment) in LINES {
        let y = LW_40.center().y - (40 - n) as f32 * 21.0;
        if n == 40 {
            painter.rect_filled(
                Rect::from_x_y_ranges(PANE.left() + 2.0..=PANE.right() - 2.0, y - 10.5..=y + 10.5),
                0.0,
                p.hi_bg,
            );
            painter.rect_filled(LW_40, 0.0, p.token_hover_bg);
        }
        let ink = |c| if n == 40 && p.is_phosphor() { p.hi_ink } else { c };
        let at = |x: f32| pos2(x, y);
        painter.text(at(72.0), egui::Align2::RIGHT_CENTER, n.to_string(), mono.clone(), ink(p.faint));
        painter.text(at(86.0), egui::Align2::LEFT_CENTER, label, mono.clone(), ink(p.syn.lab));
        painter.text(at(164.0), egui::Align2::LEFT_CENTER, mn, mono.clone(), ink(p.syn.ins));
        painter.text(at(226.0), egui::Align2::LEFT_CENTER, ops, mono.clone(), ink(p.ink));
        painter.text(at(494.0), egui::Align2::LEFT_CENTER, comment, mono.clone(), ink(p.faint));
    }
    card(ui, help, diags, LW_40, PANE);
}

fn shot(theme: ThemeChoice, name: &str, help: &crate::panels::editor::help::Help, diags: &[(Severity, &str)]) {
    let help = help.clone();
    let diags: Vec<(Severity, String)> = diags.iter().map(|(s, m)| (*s, (*m).to_string())).collect();
    let mut harness =
        Harness::builder().with_size(vec2(1440.0, 900.0)).with_pixels_per_point(1.0).wgpu().build_ui(move |ui| {
            let d: Vec<(Severity, &str)> = diags.iter().map(|(s, m)| (*s, m.as_str())).collect();
            scene(ui, &help, &d);
        });
    testing::install(&harness.ctx);
    appearance::apply(&harness.ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    harness.run_steps(4);
    let image = harness.render().unwrap_or_else(|e| panic!("shots: rendering failed: {e}"));
    let dir = out_dir("w_help");
    std::fs::create_dir_all(&dir).expect("shots folder");
    image.save(dir.join(format!("{name}.png"))).expect("shot saved");
}

/// WbWriteHover: the `lw` card above line 40, in three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_w_help_ --test-threads=1`"]
fn shots_w_help_hover_card() {
    let help = help_for_line(&HelpTarget::Instruction(Op::Lw), "        lw      $a0, 0($sp)           # restore n");
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        shot(theme, &format!("hover_lw_{name}"), &help, &[]);
    }
    // A diagnostic on the token, and a label's card.
    let diags = [(Severity::Error, "label 'fac' is not defined - did you mean 'fact'?")];
    shot(ThemeChoice::Light, "hover_lw_diag_light", &help, &diags);
    let label = help_for(&HelpTarget::Label { name: "recurse".into(), line: 38 });
    shot(ThemeChoice::Light, "hover_label_light", &label, &[]);
}
