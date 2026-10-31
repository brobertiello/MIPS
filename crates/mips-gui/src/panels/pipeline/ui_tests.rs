//! Pipeline tab tests: the docked layout drawn headless (options row, grid,
//! hazard sentence, stats, window and CPI lines, dropped strip), Show in
//! Pipeline, the snapshot-keyed refresh, the tab-bar link, three themes with
//! the readability audit, and the glyphs of its strings.

use super::compact::{self, PAGE_COLS};
use super::*;
use crate::panels::testing::audit;
use crate::panels::testing::paint::Harness;
use crate::settings::{Settings, ThemeChoice};
use crate::wb::text::{self as wtext, Weight};
use eframe::egui::{Rect, vec2};
use mips_core::{AsmOptions, Machine, MachineConfig};
use std::sync::Arc;

/// A function call and return with a load-use hazard and a taken `jr`.
const CALLS: &str = "main:   li    $a0, 3
        jal   f
        move  $s1, $v0
        li    $v0, 10
        syscall
f:      addi  $sp, $sp, -8
        sw    $a0, 0($sp)
        sw    $ra, 4($sp)
        lw    $a0, 0($sp)
        lw    $ra, 4($sp)
        mul   $v0, $a0, $a0
        addi  $sp, $sp, 8
        jr    $ra
";

/// A loop that runs for a long time.
const LOOP: &str = "main:   li    $t0, 0
loop:   addi  $t0, $t0, 1
        lw    $t1, 0($sp)
        add   $t2, $t1, $t0
        j     loop
";

/// `src` assembled, loaded and stepped `steps` times (or until it halts).
fn machine(src: &str, steps: usize, config: MachineConfig) -> Machine {
    let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
    let mut m = Machine::new(config);
    m.load(Arc::new(program));
    for _ in 0..steps {
        if matches!(m.status, mips_core::Status::Halted(_)) {
            break;
        }
        m.step();
    }
    m
}

fn calls() -> Machine {
    machine(CALLS, 12, MachineConfig::default())
}

/// The loop with a 64-record trace after 200 steps: older instructions dropped.
fn dropped() -> Machine {
    machine(LOOP, 200, MachineConfig { trace_capacity: 64, ..MachineConfig::default() })
}

fn draw(h: &mut Harness, panel: &mut PipelinePanel) -> String {
    h.frames(3, |ui, cx| panel.ui(ui, cx))
}

#[test]
fn the_docked_layout_shows_options_grid_sentence_and_stats() {
    let mut h = Harness::new(calls()).with_screen_size(560.0, 294.0);
    let mut panel = PipelinePanel::new();
    let text = draw(&mut h, &mut panel);
    for needle in ["Forwarding", "Branches resolve in", "ID", "EX", "Rows", "Delay slots: off", "Legend", "(?)"] {
        assert!(text.contains(needle), "{needle:?} in {text}");
    }
    for needle in ["cycle", "IF", "MEM", "WB", "jr $ra", "(squashed)", "Instructions 12", "Cycles ", "CPI "] {
        assert!(text.contains(needle), "{needle:?} in {text}");
    }
    assert!(text.contains("Stalls ") && text.contains("Flushed ") && text.contains("Forwarded "), "{text}");
    assert!(text.contains("showing 12 instr, cycles 1-"), "the window line, verbatim: {text}");
    assert!(text.contains("CPI leaves out the 4 fill cycles: ("), "{text}");
    assert!(!text.contains("Older instructions dropped"), "{text}");
    // The newest stall or forward is explained under the grid.
    let sentence = text
        .lines()
        .any(|l| l.contains("by forwarding — no stall") || l.contains("waits") || l.contains("resolves in"));
    assert!(sentence, "a hazard sentence: {text}");
    // The legend starts closed; the details are below the fold.
    assert!(!text.contains("bubble"), "{text}");
    assert!(!text.contains("This cycle in each stage"), "{text}");
}

#[test]
fn a_dropped_trace_says_so_in_a_strip() {
    let mut h = Harness::new(dropped()).with_screen_size(560.0, 294.0);
    let mut panel = PipelinePanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("Older instructions dropped: #0-#135 are not in this timeline"), "{text}");
    // 16 rows do not fit in the dock: the older ones are above.
    assert!(text.contains("older rows above (Rows = 16) — scroll up"), "{text}");
    let p = crate::theme::palette_ctx(&h.ctx);
    assert!(h.colored.iter().any(|(t, c)| t.starts_with("Older instructions dropped") && *c == p.warn));
}

#[test]
fn the_options_row_changes_the_model() {
    let mut h = Harness::new(calls()).with_screen_size(560.0, 294.0);
    let mut panel = PipelinePanel::new();
    draw(&mut h, &mut panel);
    assert!(h.settings.pipeline.forwarding);
    h.click_text("Forwarding", false, |ui, cx| panel.ui(ui, cx));
    assert!(!h.settings.pipeline.forwarding, "the check box toggles forwarding");
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("Forwarded 0"), "{text}");
    h.click_text("EX", false, |ui, cx| panel.ui(ui, cx));
    assert!(!h.settings.pipeline.branch_in_id, "EX resolves branches in EX");
    draw(&mut h, &mut panel);
    assert!(!panel.cache.as_ref().unwrap().timeline.config.branch_in_id, "the model follows at once");
    h.click_text("Legend", false, |ui, cx| panel.ui(ui, cx));
    assert!(panel.view.show_legend);
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("bubble") && text.contains("forwarding"), "the legend: {text}");
}

#[test]
fn show_in_pipeline_selects_the_newest_row_with_that_pc() {
    let mut h = Harness::new(calls()).with_screen_size(560.0, 294.0);
    let mut panel = PipelinePanel::new();
    draw(&mut h, &mut panel);
    let program = h.machine.program.clone().unwrap();
    let lw = program.text.iter().find(|e| e.source.contains("lw") && e.source.contains("$a0")).unwrap().addr;
    h.nav.pipeline_select = Some(lw);
    draw(&mut h, &mut panel);
    assert_eq!(h.nav.pipeline_select, None, "consumed");
    let t = &panel.cache.as_ref().unwrap().timeline;
    let newest = t.entries.iter().rev().find(|e| e.pc == lw).unwrap().seq;
    assert_eq!(panel.view.selected_seq, Some(newest));
    // An address that has not run: a note, no selection change.
    h.nav.pipeline_select = Some(0x0040_1000);
    draw(&mut h, &mut panel);
    assert_eq!(panel.view.selected_seq, Some(newest));
    assert!(h.actions.iter().any(|a| matches!(a, Action::Note(_, t) if t.contains("not in the pipeline timeline"))));
    // Older than the rows the grid shows: selected, and a note says how to see it.
    h.settings.pipeline.rows = 4;
    draw(&mut h, &mut panel);
    let main = program.text[0].addr;
    h.nav.pipeline_select = Some(main);
    draw(&mut h, &mut panel);
    let t = &panel.cache.as_ref().unwrap().timeline;
    let first = t.entries.iter().rev().find(|e| e.pc == main).unwrap().seq;
    assert_eq!(panel.view.selected_seq, Some(first));
    assert!(
        h.actions.iter().any(|a| matches!(a, Action::Note(_, t) if t.contains("before the 4 rows the grid shows"))),
        "{:?}",
        h.actions
    );
}

#[test]
fn the_timeline_is_recomputed_only_when_the_snapshot_moves() {
    let mut h = Harness::new(calls()).with_screen_size(560.0, 294.0);
    let mut panel = PipelinePanel::new();
    draw(&mut h, &mut panel);
    let quick = panel.quick;
    assert!(quick.is_some());
    // Repaints with nothing new keep the cached timeline and key.
    draw(&mut h, &mut panel);
    assert_eq!(panel.quick, quick);
    // A step: the trace grows (and the shell moves the snapshot generation).
    h.machine.step();
    h.t.run_view.snapshot_gen += 1;
    draw(&mut h, &mut panel);
    assert_ne!(panel.quick, quick);
    assert_eq!(panel.cache.as_ref().unwrap().timeline.len(), 13);
}

#[test]
fn the_cycle_header_pages_by_ten_columns() {
    let mut h = Harness::new(machine(LOOP, 40, MachineConfig::default())).with_screen_size(560.0, 294.0);
    let mut panel = PipelinePanel::new();
    let text = draw(&mut h, &mut panel);
    let t = &panel.cache.as_ref().unwrap().timeline;
    let rows = diagram::build_rows(t, t.len() - 16);
    let span = diagram::cycle_span(t, &rows).unwrap();
    // The default page ends at the newest cycle.
    assert!(text.lines().any(|l| l == span.1.to_string()), "{} in {text}", span.1);
    panel.grid.page_end = Some(span.1 - PAGE_COLS);
    let text = draw(&mut h, &mut panel);
    assert!(text.lines().any(|l| l == (span.1 - PAGE_COLS).to_string()), "{text}");
    assert!(!text.lines().any(|l| l == span.1.to_string()), "{text}");
}

#[test]
fn the_tab_bar_link_pops_the_tab_out() {
    let mut h = Harness::new(calls()).with_screen_size(300.0, 40.0);
    let mut panel = PipelinePanel::new();
    let text = h.frames(2, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(text.contains("Pop out"), "{text}");
    h.click_text("Pop out", false, |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(h.actions.contains(&Action::PopOut(Tab::Pipeline)), "{:?}", h.actions);
}

/// Draw `machine` at `width` × `height` in each theme and audit the last frame.
fn audit_three_themes(machine: impl Fn() -> Machine, width: f32, height: f32, legend: bool) {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = Harness::new(machine()).with_screen_size(width, height);
        h.settings.pipeline.rows = 6;
        let defaults = Settings::default();
        crate::appearance::apply(
            &h.ctx,
            crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
        );
        let mut panel = PipelinePanel::new();
        panel.view.show_legend = legend;
        h.frames(3, |ui, cx| panel.ui(ui, cx));
        let ctx = h.ctx.clone();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, height))),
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
fn every_presentation_reads_in_three_themes() {
    audit_three_themes(calls, 560.0, 294.0, false);
    audit_three_themes(calls, 560.0, 294.0, true);
    audit_three_themes(dropped, 560.0, 294.0, false);
    audit_three_themes(calls, 1200.0, 700.0, true);
    audit_three_themes(|| Machine::new(MachineConfig::default()), 560.0, 294.0, false);
}

#[test]
fn the_painted_glyphs_are_in_the_fonts() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    // Every literal non-ASCII character of this package's pipeline strings,
    // minus the ones `wb::icons` paints (▲ → ⤢ ◀ ▶ ✓).
    let typed = "— · × – ’ …";
    for (mono, weight) in [
        (false, Weight::Regular),
        (false, Weight::Medium),
        (false, Weight::Bold),
        (true, Weight::Regular),
        (true, Weight::SemiBold),
    ] {
        let family = wtext::family(&ctx, mono, weight);
        let missing = wtext::missing_glyphs(&ctx, &family, typed);
        assert!(missing.is_empty(), "{family:?} lacks {missing:?}");
    }
    for c in ['▲', '→', '⤢', '◀', '▶', '✓'] {
        assert!(crate::wb::icons::glyph_icon(c).is_some(), "{c} is painted");
    }
    assert_eq!(compact::POP_OUT, "Pop out ⤢");
}
