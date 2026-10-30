//! Stack tab tests: the panel drawn headless (rows, note, footer, banner,
//! folding clicks, call-site clicks, editing, paging, badge), three themes
//! with the readability audit, and the glyphs of its strings.

use super::*;
use crate::format;
use crate::panels::memory::edit::{MemEdit, MemEditKey};
use crate::panels::registers::test_support::{Harness, press, type_text};
use crate::panels::testing::audit;
use crate::panels::testing::paint::{Harness as PaintHarness, loaded_machine, sample_program};
use crate::settings::{Settings, ThemeChoice};
use mips_core::{AsmOptions, Machine, MachineConfig};
use std::sync::Arc;

/// `deep` calls of `f` that never return (the same argument every time),
/// after `main` called it with 7.
const RUNAWAY: &str = "main: li   $a0, 7
      jal  f
      li   $v0, 10
      syscall
f:    addiu $sp, $sp, -8
      sw   $ra, 4($sp)
      sw   $a0, 0($sp)
      beq  $a0, $zero, out
      jal  f
out:  lw   $ra, 4($sp)
      addiu $sp, $sp, 8
      jr   $ra
";

/// A machine running [`RUNAWAY`] until `depth` frames are on the call stack.
fn runaway(depth: usize) -> Machine {
    let program = mips_core::assemble(RUNAWAY, &AsmOptions::default()).expect("assembles");
    let mut m = Machine::new(MachineConfig { history_limit: 0, ..MachineConfig::default() });
    m.load(Arc::new(program));
    while m.call_stack().len() < depth {
        m.step();
    }
    m
}

fn draw(h: &mut PaintHarness, panel: &mut StackPanel) -> String {
    h.frames(2, |ui, cx| panel.ui(ui, cx))
}

#[test]
fn shows_the_stack_view_from_sp() {
    let mut h = PaintHarness::new(loaded_machine(sample_program()));
    let mut panel = StackPanel::new();
    h.nav.stack_addr = Some(SP_INIT);
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("$sp = 7fffeffc") && text.contains("$sp+0"), "{text}");
    assert!(text.contains(NOTE) && text.contains("initial $sp (main has no frame)"), "{text}");
    assert!(!text.contains("Bytes") && !text.contains("Hex"), "no Memory view switch: {text}");
    assert_eq!(h.nav.stack_addr, None, "consumed");
    assert_eq!(panel.cells.selected, Some(SP_INIT), "Show in Stack selects the word");
}

#[test]
fn says_what_to_do_without_a_program() {
    let mut h = PaintHarness::new(Machine::new(MachineConfig::default()));
    let mut panel = StackPanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains(EMPTY), "{text}");
}

#[test]
fn stack_columns_are_ordered_and_fill_the_dock() {
    for fmt in format::NumFormat::ALL {
        for avail in [380.0, 560.0, 900.0] {
            let c = stack_cols(|px| px * 14.0 / 13.0, word_cell_chars(fmt), 7.4, avail);
            assert!(c.addr.0 >= c.offset.0 + c.offset.1);
            assert!(c.word.0 >= c.addr.0 + c.addr.1);
            assert!(c.meaning.0 >= c.word.0 + c.word.1);
            assert!(c.word.1 >= word_cell_chars(fmt) as f32 * 7.4, "{fmt:?} fits its column");
            assert_eq!(c.meaning.0 + c.meaning.1, c.width);
            assert!(c.width >= avail);
        }
    }
}

/// Moved from the Memory tab (`stack_view_edits_words`): editing goes
/// through the shared edit card.
#[test]
fn stack_view_edits_words() {
    let mut h = Harness::new();
    let mut panel = StackPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    let sp = h.machine.cpu.reg(SP);
    panel.cells.edit = Some(MemEdit::with_format(MemEditKey::Word(sp), &h.machine, h.settings.mem_format));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![type_text("77"), press(egui::Key::Enter)], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.machine.mem.peek_u32(sp), 77);
    assert!(panel.cells.edit.is_none());
    assert!(h.chrome.state_edited);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("$sp+0"));
    assert!(h.machine.step_back(), "Back undoes the edit");
    assert_ne!(h.machine.mem.peek_u32(sp), 77);
}

/// Moved from the Memory tab (`stack_paging_scrolls_the_list`).
#[test]
fn stack_paging_scrolls_the_list() {
    let mut p = StackPanel::new();
    p.visible_rows = 10;
    p.scroll_to_row = None;
    p.page(1);
    assert_eq!(p.scroll_to_row, Some(10));
    p.top_row = 10;
    p.page(-1);
    p.top_row = 0;
    p.page(-1);
    assert_eq!(p.scroll_to_row, Some(0));
}

/// Moved from the Memory tab: the stack view publishes the words it lists.
#[test]
fn the_words_shown_are_published_for_the_memory_range_export() {
    let mut h = Harness::new();
    let mut panel = StackPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    let (start, end) = h.nav.memory_view.unwrap();
    let sp = h.machine.cpu.reg(SP);
    assert!(start <= sp && sp < end, "{start:#x}..{end:#x} shows $sp = {sp:#x}");
    assert_eq!(end, SP_INIT + 4, "up to the initial $sp");
}

#[test]
fn every_format_draws_hovers_and_reads_in_three_themes() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = Harness::new();
        let defaults = Settings::default();
        crate::appearance::apply(
            &h.ctx,
            crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
        );
        let mut panel = StackPanel::new();
        panel.below = true;
        for fmt in format::NumFormat::ALL {
            h.settings.mem_format = fmt;
            h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        }
        h.settings.mem_format = format::NumFormat::Hex;
        if theme == ThemeChoice::Light {
            h.hover_sweep(|ui, cx| panel.ui(ui, cx));
        }
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        let ctx = h.ctx.clone();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let mut cx = h.t.cx();
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        audit::assert_readable(&h.ctx, &out);
    }
}

/// Draw `machine` in the Stack tab in each theme and audit the last frame.
fn audit_three_themes(machine: impl Fn() -> Machine, width: f32) {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = PaintHarness::new(machine()).with_screen_size(width, 700.0);
        let defaults = Settings::default();
        crate::appearance::apply(
            &h.ctx,
            crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
        );
        let mut panel = StackPanel::new();
        draw(&mut h, &mut panel);
        let ctx = h.ctx.clone();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 700.0))),
                ..Default::default()
            },
            |ui| {
                let mut cx = h.t.cx();
                panel.ui(ui, &mut cx);
            },
        );
        out.textures_delta.clear();
        audit::assert_readable(&h.ctx, &out);
    }
}

#[test]
fn the_runaway_banner_shows_and_its_link_goes_to_the_base_case() {
    let mut h = PaintHarness::new(runaway(1_200)).with_screen_size(560.0, 700.0);
    let mut panel = StackPanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains(Runaway::TITLE), "{text}");
    assert!(text.contains("1,200 frames of f"), "{text}");
    assert!(text.contains("$a0 never change."), "{text}");
    assert!(text.contains(NOTE_FOLDED), "{text}");
    assert!(text.contains("1,199 more f frames, all (a0=7) — 9,592 bytes"), "{text}");
    assert!(text.contains("9 KB deep") && text.contains("f ×1,200"), "{text}");
    {
        let cx = h.t.cx();
        assert_eq!(panel.badge(&cx), Some(TabBadge { text: None, mark: Some(BadgeMark::WarnTriangle) }));
    }
    // At 560 px the link wraps to the start of the banner's second line (as on the board).
    let text = h.text_rect("Show the base case").expect("the link is painted");
    h.click_at(egui::pos2(text.left() + 30.0, text.bottom() - 8.0), false, |ui, cx| panel.ui(ui, cx));
    let base = h.machine.program.as_ref().unwrap().symbol("f").unwrap().loc.line + 3;
    assert!(
        h.actions.iter().any(|a| matches!(a, Action::GotoSource(l) if l.line == base)),
        "the beq on line {base}: {:?}",
        h.actions
    );
}

#[test]
fn the_badge_is_quiet_without_a_runaway() {
    let h = PaintHarness::new(runaway(4));
    let mut t = h.t;
    let panel = StackPanel::new();
    assert_eq!(panel.badge(&t.cx()), None);
}

#[test]
fn clicking_a_fold_opens_and_closes_it() {
    let mut h = PaintHarness::new(runaway(6)).with_screen_size(700.0, 900.0);
    let mut panel = StackPanel::new();
    let text = draw(&mut h, &mut panel);
    // f(7) from main, then five identical f(6)... no: every call passes the same $a0.
    assert!(text.contains("more f frames"), "{text}");
    let rows = panel.model.as_ref().unwrap().rows.len();
    h.click_text("more f frames", false, |ui, cx| panel.ui(ui, cx));
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("▾") || panel.model.as_ref().unwrap().rows.len() > rows, "{text}");
    assert_eq!(panel.expanded.len(), 1);
    assert!(panel.model.as_ref().unwrap().rows.len() > rows, "the folded words are listed");
    h.click_text("more f frames", false, |ui, cx| panel.ui(ui, cx));
    draw(&mut h, &mut panel);
    assert!(panel.expanded.is_empty(), "closed again");
    assert_eq!(panel.model.as_ref().unwrap().rows.len(), rows);
}

#[test]
fn a_frames_first_row_goes_to_its_call_site() {
    let mut h = PaintHarness::new(runaway(1)).with_screen_size(700.0, 600.0);
    // Let f push its frame and save $ra and $a0.
    for _ in 0..3 {
        h.machine.step();
    }
    let mut panel = StackPanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("f(7) · saved $a0 = 7"), "{text}");
    h.click_text("f(7) · saved $a0 = 7", false, |ui, cx| panel.ui(ui, cx));
    assert!(
        h.actions.iter().any(|a| matches!(a, Action::GotoSource(l) if l.line == 2)),
        "jal f on line 2: {:?}",
        h.actions
    );
}

#[test]
fn show_in_stack_unfolds_the_frames_it_names() {
    let m = runaway(8);
    let inside = m.call_stack()[3].sp_at_call - 4;
    let mut h = PaintHarness::new(m).with_screen_size(700.0, 900.0);
    let mut panel = StackPanel::new();
    draw(&mut h, &mut panel);
    assert!(panel.model.as_ref().unwrap().folded_at(inside).is_some());
    h.nav.stack_addr = Some(inside);
    draw(&mut h, &mut panel);
    assert_eq!(panel.expanded.len(), 1, "the fold opened");
    assert_eq!(panel.cells.selected, Some(inside));
}

#[test]
fn deep_and_misaligned_stacks_read_in_three_themes() {
    audit_three_themes(|| runaway(1_200), 560.0);
    audit_three_themes(
        || {
            let src = "main: jal fact\n      li $v0, 10\n      syscall\nfact: addi $sp, $sp, -6\n      sw $ra, 4($sp)\n      jr $ra\n";
            let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
            let mut m = Machine::new(MachineConfig::default());
            m.load(Arc::new(program));
            while !matches!(m.status, mips_core::Status::Halted(_)) {
                m.step();
            }
            m
        },
        380.0,
    );
}

/// Without call frames the `$fp` frame is its own group (shaded `raised`)
/// and reads in the three themes.
#[test]
fn the_fp_frame_is_shaded_without_call_frames() {
    let fp_machine = || {
        let src = "main: addiu $sp, $sp, -16
      sw $fp, 12($sp)
      addiu $fp, $sp, 16
      li $t0, 1
      li $v0, 10
      syscall
";
        let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
        let mut m = Machine::new(MachineConfig::default());
        m.load(Arc::new(program));
        for _ in 0..3 {
            m.step();
        }
        m
    };
    audit_three_themes(fp_machine, 560.0);
    let mut h = PaintHarness::new(fp_machine()).with_screen_size(560.0, 500.0);
    let mut panel = StackPanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("saved $fp = 0") && text.contains("initial $sp · main"), "{text}");
    let model = panel.model.as_ref().expect("built");
    assert_eq!(model.rows.iter().filter(|r| r.owner == Owner::FpFrame).count(), 4);
}

#[test]
fn a_misaligned_sp_shows_dashes_and_the_line_that_moved_it() {
    let src = "main: jal fact\n      li $v0, 10\n      syscall\nfact: addi $sp, $sp, -6\n      sw $ra, 4($sp)\n      jr $ra\n";
    let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
    let mut m = Machine::new(MachineConfig::default());
    m.load(Arc::new(program));
    while !matches!(m.status, mips_core::Status::Halted(_)) {
        m.step();
    }
    let mut h = PaintHarness::new(m).with_screen_size(700.0, 600.0);
    let mut panel = StackPanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("$sp is misaligned (ends in 6)"), "{text}");
    assert!(text.contains("sw $ra tried to write here (BadVAddr)"), "{text}");
    assert!(text.contains("$sp = 7fffeff6 · line 4 subtracted 6 instead of 8"), "{text}");
}

#[test]
fn follow_pointer_shows_the_target_in_memory() {
    let mut h = Harness::new();
    let mut panel = StackPanel::new();
    panel.cells.follow = Some(0x1001_0000);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.actions, vec![Action::ShowInMemory(0x1001_0000)]);
}

#[test]
fn the_painted_glyphs_are_in_the_fonts() {
    let h = Harness::new();
    let ctx = h.ctx.clone();
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    // The literal non-ASCII characters of the tab's strings that are typed
    // (the kit paints ▸ ▾ → ← ⋯ as icons).
    let strings = [
        NOTE_FOLDED,
        "fact(2) · saved $ra → main+56 (after jal fact)",
        "▸ 31,199 more msort frames, all (a0=0, a1=0) — 499,184 bytes",
        "— 31,201 frames of msort, 0.5 MB deep, and $a0/$a1 never change.",
        "$sp is misaligned (ends in 6) — every word access here faults",
        "main → msort ×31,201 → … → merge",
        "$sp+…",
        "—",
        crate::panels::memory::binary::BINARY_FOOTER,
        "⋯ 16,380 words of zeros (0x1001000c – 0x10019ffc)",
        "binary · one word per row",
    ];
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        for s in strings {
            let typed: String = s.chars().filter(|&c| crate::wb::icons::glyph_icon(c).is_none()).collect();
            let missing = crate::wb::text::missing_glyphs(&ctx, &family, &typed);
            assert!(missing.is_empty(), "{family:?} lacks {missing:?} of {s:?}");
        }
    }
}
