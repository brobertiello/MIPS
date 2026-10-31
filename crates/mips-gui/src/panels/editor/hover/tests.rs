//! Tests of the hover card: placement, sections, three-theme renders with
//! the readability audit (PLAN §0 rule 12) and the glyphs it uses.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::editor::help::{HelpFooter, HelpTarget, help_for, help_for_line};
use crate::panels::testing::{self, audit};
use crate::settings::ThemeChoice;
use crate::theme::palette_ctx;
use eframe::egui::{self, Context, FontFamily, RawInput, Shape};
use mips_core::isa::Op;

const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    let mut out = ctx.run_ui(RawInput::default(), |_| {});
    out.textures_delta.clear();
    ctx
}

/// Frames of a 1440 × 900 screen with a panel-filled pane and the card for
/// `help` at `anchor`; returns the last frame and the card's rect.
fn render(
    ctx: &Context,
    help: &Help,
    diags: &[(Severity, &str)],
    anchor: Rect,
    pane: Rect,
) -> (egui::FullOutput, Rect) {
    let mut last = None;
    for _ in 0..3 {
        let input =
            RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))), ..Default::default() };
        let mut rect = Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| {
            ui.painter().rect_filled(pane, 0.0, palette_ctx(ui.ctx()).panel);
            rect = card(ui, help, diags, anchor, pane).rect;
        });
        out.textures_delta.clear();
        last = Some((out, rect));
    }
    last.expect("frames ran")
}

/// Every text run painted: (shown text, rect, colour of its first section).
fn texts(out: &egui::FullOutput) -> Vec<(String, Rect, Color32)> {
    let mut found = Vec::new();
    for c in &out.shapes {
        if let Shape::Text(t) = &c.shape {
            let color = t.galley.job.sections.first().map_or(t.fallback_color, |s| s.format.color);
            let shown: String = t.galley.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|g| g.chr)).collect();
            found.push((shown, t.visual_bounding_rect(), color));
        }
    }
    found
}

fn find<'a>(texts: &'a [(String, Rect, Color32)], needle: &str) -> &'a (String, Rect, Color32) {
    texts.iter().find(|(t, ..)| t.contains(needle)).unwrap_or_else(|| {
        panic!("{needle:?} not painted; painted: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>())
    })
}

/// The pane of the board's editor and the `lw` of line 40 near its bottom.
const PANE: Rect = Rect { min: Pos2::new(22.0, 145.0), max: Pos2::new(922.0, 818.0) };
const LW_40: Rect = Rect { min: Pos2::new(164.0, 764.0), max: Pos2::new(180.0, 785.0) };
const LW_12: Rect = Rect { min: Pos2::new(164.0, 176.0), max: Pos2::new(180.0, 197.0) };

#[test]
fn the_card_opens_below_or_above_and_stays_in_the_pane() {
    let size = vec2(456.0, 300.0);
    // Room below: under the token, a little left of it.
    let below = card_pos(LW_12, size, PANE, 1.0);
    assert_eq!(below, pos2(140.0, 205.0));
    // No room below: above the token.
    let above = card_pos(LW_40, size, PANE, 1.0);
    assert_eq!(above.y, LW_40.top() - 8.0 - 300.0);
    // Never past the pane's right edge.
    let right = card_pos(Rect::from_min_size(pos2(900.0, 300.0), vec2(10.0, 20.0)), size, PANE, 1.0);
    assert!(right.x + size.x <= PANE.right());
    // No room either way: below.
    let tall = card_pos(Rect::from_min_size(pos2(200.0, 400.0), vec2(10.0, 20.0)), vec2(456.0, 600.0), PANE, 1.0);
    assert_eq!(tall.y, 428.0);
}

/// R50: the card is measured before it is placed, so a card for another
/// token (of another height) is at its final place on its very first frame,
/// not where the previous card's size put it.
#[test]
fn a_new_card_is_placed_by_its_own_size_on_its_first_frame() {
    let ctx = themed(ThemeChoice::Light);
    let frame = |help: &Help, anchor: Rect| {
        let input =
            RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0))), ..Default::default() };
        let mut rect = Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| rect = card(ui, help, &[], anchor, PANE).rect);
        out.textures_delta.clear();
        rect
    };
    // A short card (a label) settles below line 12 …
    let short = help_for(&HelpTarget::Label { name: "loop".into(), line: 3 });
    for _ in 0..3 {
        frame(&short, LW_12);
    }
    // … then a tall card (lw) for line 40: above the token at once.
    let tall = help_for_line(&HelpTarget::Instruction(Op::Lw), "        lw   $a0, 0($sp)");
    let first = frame(&tall, LW_40);
    let mut settled = first;
    for _ in 0..3 {
        settled = frame(&tall, LW_40);
    }
    assert_eq!(first, settled, "the first frame already has the final place");
    assert!(first.bottom() <= LW_40.top(), "above the token: {first:?}");
}

#[test]
fn the_card_shows_every_section_in_order() {
    let ctx = themed(ThemeChoice::Light);
    let p = palette_ctx(&ctx);
    let help = help_for_line(&HelpTarget::Instruction(Op::Lw), "        lw   $a0, 0($sp)     # restore n");
    let diags = [(Severity::Error, "label 'fac' is not defined - did you mean 'fact'?")];
    let (out, rect) = render(&ctx, &help, &diags, LW_40, PANE);
    let t = texts(&out);
    let order = [
        "Error: label 'fac'",
        "lw \u{2014} Load word",
        "lw $rt, offset($rs)",
        "Load \u{b7} I-type",
        "Loads a 32-bit word",
        "{rt} = MEM32[{rs} + {imm}]",
        "on this line",
        "The address must be a multiple of 4",
        "opens lw in the Reference",
    ];
    let mut y = f32::MIN;
    for needle in order {
        let r = find(&t, needle).1;
        assert!(r.top() >= y - 0.5, "{needle:?} out of order");
        y = r.top();
    }
    assert_eq!(find(&t, "Error: label").2, p.error);
    assert_eq!(find(&t, "Load \u{b7} I-type").2, p.faint);
    assert_eq!(find(&t, "The address must").2, p.body);
    assert_eq!(find(&t, "$a0 = MEM32[$sp + 0]").2, p.hi_ink);
    // The chip of "on this line" is on hi_bg.
    let chip = find(&t, "$a0 = MEM32[$sp + 0]").1;
    let filled = out
        .shapes
        .iter()
        .any(|c| matches!(&c.shape, Shape::Rect(r) if r.fill == p.hi_bg && r.rect.contains_rect(chip.shrink(1.0))));
    assert!(filled, "the on-this-line chip has the hi_bg fill");
    // 456 px at the default text size (× 1.12), above the token (no room below), inside the pane.
    assert!((rect.width() - 456.0 * 1.12).abs() < 2.0, "{rect:?}");
    assert!(rect.bottom() <= LW_40.top(), "above: {rect:?}");
    assert!(PANE.contains_rect(rect), "{rect:?}");
}

#[test]
fn a_narrow_pane_caps_the_width_and_diagnostics_stand_alone() {
    let ctx = themed(ThemeChoice::Dark);
    let pane = Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 600.0));
    let help = help_for(&HelpTarget::Gpr(29));
    let (_, rect) = render(&ctx, &help, &[], LW_12, pane);
    assert!(rect.width() <= 500.0 * MAX_PANE_SHARE + 0.5, "{rect:?}");
    // Diagnostics only (a token with no help).
    let diags = [(Severity::Warning, "unused label")];
    let (out, _) = render(&ctx, &Help::default(), &diags, LW_12, pane);
    let t = texts(&out);
    assert_eq!(find(&t, "Warning: unused label").2, palette_ctx(&ctx).warn);
    assert!(!t.iter().any(|(s, ..)| s.contains("Reference")));
}

#[test]
fn labels_get_the_jump_footer() {
    let ctx = themed(ThemeChoice::Light);
    let p = palette_ctx(&ctx);
    let help = help_for(&HelpTarget::Label { name: "fact".into(), line: 30 });
    assert_eq!(help.footer, Some(HelpFooter::JumpTo(30)));
    let (out, _) = render(&ctx, &help, &[], LW_12, PANE);
    let t = texts(&out);
    find(&t, "fact \u{2014} Label");
    let footer = find(&t, "Ctrl+click jumps to line 30");
    // The key is bold ink, the rest muted.
    let Some(Shape::Text(shape)) = out
        .shapes
        .iter()
        .map(|c| &c.shape)
        .find(|s| matches!(s, Shape::Text(t) if t.galley.text().contains("jumps to line 30")))
    else {
        panic!("footer shape")
    };
    let colors: Vec<Color32> = shape.galley.job.sections.iter().map(|s| s.format.color).collect();
    assert_eq!(colors, vec![p.ink, p.muted], "{footer:?}");
}

#[test]
fn the_card_reads_well_in_three_themes() {
    let targets = [
        (HelpTarget::Instruction(Op::Lw), "lw $a0, 0($sp)"),
        (HelpTarget::Pseudo("li".into()), "li $v0, 4"),
        (HelpTarget::Directive(".align".into()), ".align 2"),
        (HelpTarget::Gpr(26), "add $k0, $t0, $t1"),
        (HelpTarget::Eqv { name: "N".into(), line: 3, value: "8".into() }, "li $t0, N"),
    ];
    let diags = [(Severity::Error, "boom"), (Severity::Warning, "careful")];
    for theme in THEMES {
        let ctx = themed(theme);
        for (target, line) in &targets {
            let help = help_for_line(target, line);
            for anchor in [LW_12, LW_40] {
                let (out, _) = render(&ctx, &help, &diags, anchor, PANE);
                audit::assert_readable(&ctx, &out);
            }
        }
    }
}

#[test]
fn every_glyph_the_card_uses_renders() {
    let ctx = themed(ThemeChoice::Light);
    let strings = [
        "\u{2716} Error: \u{26a0} Warning: lw \u{2014} Load word",
        &HelpFooter::Reference("lw".into()).text(),
        &HelpFooter::JumpTo(1207).text(),
        "Load \u{b7} I-type \u{2026}and 3 more forms",
    ]
    .concat();
    let missing = crate::wb::text::missing_glyphs(&ctx, &FontFamily::Proportional, &strings);
    let painted: Vec<char> = missing.iter().copied().filter(|&c| crate::wb::icons::glyph_icon(c).is_some()).collect();
    assert_eq!(missing, painted, "glyphs neither in the font nor painted");
}
