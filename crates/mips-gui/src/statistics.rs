//! View › Statistics: how many instructions the program executed and of
//! which kinds (the instruction mix, a classic computer-organisation
//! exercise, like MARS's Instruction Statistics tool), plus branches taken,
//! syscalls, exceptions and interrupts, and the cycles per instruction the
//! 5-stage pipeline model gives for the most recent instructions.
//!
//! Everything comes from `Machine::stats`, so it is live while running and
//! step-back restores it.

use crate::run_loop::group_thousands;
use crate::settings::PipelineSettings;
use crate::theme::palette;
use eframe::egui::{self, Color32, Id, RichText};
use mips_core::Machine;
use mips_core::pipeline::{self, PipelineConfig};
use mips_core::trace::{ExecRecord, Stats};

/// One category of the instruction mix.
#[derive(Clone, Debug, PartialEq)]
pub struct MixRow {
    pub label: &'static str,
    pub count: u64,
    /// What the category contains.
    pub tip: &'static str,
}

/// The instruction mix: every executed instruction is in exactly one row.
pub fn mix_rows(stats: &Stats) -> Vec<MixRow> {
    let named = [
        ("ALU", stats.alu, "Arithmetic, logical, shift, compare, multiply/divide and conditional moves."),
        ("Loads", stats.loads, "Memory reads: lb, lbu, lh, lhu, lw, lwl, lwr, ll, lwc1, ldc1."),
        ("Stores", stats.stores, "Memory writes: sb, sh, sw, swl, swr, sc, swc1, sdc1."),
        ("Branches", stats.branches, "Conditional branches (beq, bne, bgez, bc1t, ...), taken or not."),
        ("Jumps", stats.jumps, "j, jal, jr and jalr."),
        ("Syscalls", stats.syscalls, "syscall instructions (services such as print_int or exit)."),
        ("Floating point", stats.fp, "FPU arithmetic, conversions, comparisons and moves."),
    ];
    let known: u64 = named.iter().map(|r| r.1).sum();
    let mut rows: Vec<MixRow> = named.iter().map(|&(label, count, tip)| MixRow { label, count, tip }).collect();
    rows.push(MixRow {
        label: "Other",
        count: stats.instructions.saturating_sub(known),
        tip: "Everything else: traps, break, eret, mfc0/mtc0 and nop-like system instructions.",
    });
    rows
}

/// `n` as a percentage of `total` (0 when nothing ran).
pub fn percent(n: u64, total: u64) -> f64 {
    if total == 0 { 0.0 } else { 100.0 * n as f64 / total as f64 }
}

/// What the pipeline model says about the most recent instructions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PipelineSummary {
    /// Instructions simulated (the newest ones in the trace).
    pub instructions: u64,
    pub cycles: u64,
    pub cpi: f64,
    /// CPI without the 4 cycles that fill the pipeline.
    pub steady_cpi: f64,
    pub stalls: u64,
    pub squashed: u64,
    pub config: PipelineConfig,
}

/// Simulate the trace window (oldest first) with the Pipeline panel's options.
pub fn pipeline_summary(records: &[ExecRecord], settings: &PipelineSettings, delay_slots: bool) -> PipelineSummary {
    let config = PipelineConfig {
        forwarding: settings.forwarding,
        branch_in_id: settings.branch_in_id,
        delay_slots: pipeline::infer_delay_slots(records).unwrap_or(delay_slots),
    };
    let t = pipeline::simulate(records, &config).totals;
    PipelineSummary {
        instructions: t.instructions,
        cycles: t.cycles,
        cpi: t.cpi,
        steady_cpi: t.steady_cpi,
        stalls: t.stalls,
        squashed: t.squashed,
        config,
    }
}

fn pipeline_options(c: &PipelineConfig) -> String {
    format!(
        "forwarding {}, branches resolved in {}{}",
        if c.forwarding { "on" } else { "off" },
        if c.branch_in_id { "ID" } else { "EX" },
        if c.delay_slots { ", delay slots" } else { "" }
    )
}

/// The statistics as plain text (for the Copy button and reports).
pub fn report_text(stats: &Stats, pipe: Option<&PipelineSummary>) -> String {
    let total = stats.instructions;
    let mut out = format!("Instructions executed: {}\n", group_thousands(total));
    for row in mix_rows(stats) {
        out.push_str(&format!(
            "  {:<15} {:>12}  {:>5.1}%\n",
            row.label,
            group_thousands(row.count),
            percent(row.count, total)
        ));
    }
    out.push_str(&format!(
        "Branches taken: {} of {} ({:.1}%)\n",
        group_thousands(stats.branches_taken),
        group_thousands(stats.branches),
        percent(stats.branches_taken, stats.branches)
    ));
    out.push_str(&format!(
        "Memory accesses: {} ({:.1}% of instructions)\n",
        group_thousands(stats.loads + stats.stores),
        percent(stats.loads + stats.stores, total)
    ));
    out.push_str(&format!("Exceptions: {}\n", group_thousands(stats.exceptions)));
    out.push_str(&format!("Interrupts: {}\n", group_thousands(stats.interrupts)));
    if let Some(p) = pipe.filter(|p| p.instructions > 0) {
        out.push_str(&format!(
            "Pipeline model (last {} instructions; {}): {} cycles, CPI {:.2} ({:.2} without the pipeline fill), \
             {} stall{}, {} flushed slot{}\n",
            group_thousands(p.instructions),
            pipeline_options(&p.config),
            group_thousands(p.cycles),
            p.cpi,
            p.steady_cpi,
            group_thousands(p.stalls),
            if p.stalls == 1 { "" } else { "s" },
            group_thousands(p.squashed),
            if p.squashed == 1 { "" } else { "s" },
        ));
    }
    out
}

/// How often the pipeline model is re-run while the program runs (it is
/// simulated over the whole trace window).
const RUNNING_REFRESH_SECS: f64 = 0.25;

/// What the pipeline summary was computed from.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CacheKey {
    executed: u64,
    newest_seq: Option<u64>,
    trace_len: usize,
    settings: PipelineSettings,
    delay_slots: bool,
}

/// The Statistics window.
#[derive(Default)]
pub struct StatisticsWindow {
    /// The window is shown.
    pub open: bool,
    cache: Option<(CacheKey, PipelineSummary, f64)>,
}

impl StatisticsWindow {
    fn summary(&mut self, machine: &Machine, settings: &PipelineSettings, running: bool, now: f64) -> PipelineSummary {
        let key = CacheKey {
            executed: machine.stats.instructions,
            newest_seq: machine.trace.last().map(|r| r.seq),
            trace_len: machine.trace.len(),
            settings: *settings,
            delay_slots: machine.delay_slots_active(),
        };
        if let Some((k, s, at)) = &self.cache {
            let fresh = running && (0.0..RUNNING_REFRESH_SECS).contains(&(now - at)) && k.settings == key.settings;
            if *k == key || fresh {
                return *s;
            }
        }
        let records = machine.trace.to_vec();
        let summary = pipeline_summary(&records, settings, key.delay_slots);
        self.cache = Some((key, summary, now));
        summary
    }

    /// Draw the window while open.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut crate::dialogs::WindowCtx) {
        if !self.open {
            return;
        }
        let mut open = true;
        let pipeline = wcx.settings.pipeline;
        self.draw(ctx, &mut open, wcx.machine, &pipeline, wcx.ui.running);
        self.open = open;
    }

    /// Draw the window (when `open`).
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        open: &mut bool,
        machine: &Machine,
        settings: &PipelineSettings,
        running: bool,
    ) {
        let now = ctx.input(|i| i.time);
        let pipe = self.summary(machine, settings, running, now);
        if running {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(RUNNING_REFRESH_SECS));
        }
        let stats = machine.stats;
        egui::Window::new("Statistics")
            .id(Id::new("mips-statistics"))
            .open(open)
            .resizable(true)
            .default_width(420.0)
            .show(ctx, |ui| contents(ui, &stats, &pipe));
    }
}

fn contents(ui: &mut egui::Ui, stats: &Stats, pipe: &PipelineSummary) {
    let p = palette(ui);
    let total = stats.instructions;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(group_thousands(total))
                .strong()
                .size(ui.style().text_styles[&egui::TextStyle::Body].size * 1.4),
        );
        ui.label("instructions executed");
    })
    .response
    .on_hover_text("Since the program was loaded or reset. Step Back (F8) takes counts back with the instructions.");
    if total == 0 {
        ui.label(RichText::new("Run or step the program to see its instruction mix.").weak());
    }
    ui.add_space(4.0);
    let colors: [Color32; 8] = [
        p.syn_instruction,
        p.syn_register,
        p.syn_string,
        p.syn_label,
        p.syn_directive,
        p.syn_pseudo,
        p.syn_number,
        p.muted,
    ];
    egui::Grid::new("mips-statistics-mix").num_columns(4).spacing([12.0, 4.0]).striped(true).show(ui, |ui| {
        ui.label(RichText::new("Kind").strong());
        ui.label(RichText::new("Count").strong());
        ui.label(RichText::new("Share").strong());
        ui.label("");
        ui.end_row();
        for (row, color) in mix_rows(stats).iter().zip(colors) {
            let share = percent(row.count, total);
            ui.label(row.label).on_hover_text(row.tip);
            ui.label(RichText::new(group_thousands(row.count)).monospace());
            ui.label(RichText::new(format!("{share:5.1}%")).monospace());
            bar(ui, share / 100.0, color);
            ui.end_row();
        }
    });
    ui.add_space(6.0);
    egui::Grid::new("mips-statistics-more").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
        ui.label("Branches taken");
        ui.label(format!(
            "{} of {} ({:.1}%)",
            group_thousands(stats.branches_taken),
            group_thousands(stats.branches),
            percent(stats.branches_taken, stats.branches)
        ))
        .on_hover_text("A taken branch changes the flow of control; a pipeline must discard what it fetched after it.");
        ui.end_row();
        ui.label("Memory accesses");
        ui.label(format!(
            "{} ({:.1}% of instructions)",
            group_thousands(stats.loads + stats.stores),
            percent(stats.loads + stats.stores, total)
        ));
        ui.end_row();
        ui.label("Exceptions");
        ui.label(group_thousands(stats.exceptions))
            .on_hover_text("Instructions that raised an exception (overflow, address error, trap, ...).");
        ui.end_row();
        ui.label("Interrupts");
        ui.label(group_thousands(stats.interrupts)).on_hover_text("Device or software interrupts taken.");
        ui.end_row();
    });
    ui.add_space(6.0);
    ui.separator();
    ui.label(RichText::new("Pipeline model").strong());
    if pipe.instructions == 0 {
        ui.label(RichText::new("No instructions in the trace yet.").weak());
    } else {
        ui.label(format!(
            "Last {} instructions: {} cycles, CPI {:.2} ({:.2} without the 4 fill cycles).",
            group_thousands(pipe.instructions),
            group_thousands(pipe.cycles),
            pipe.cpi,
            pipe.steady_cpi
        ))
        .on_hover_text(
            "Cycles per instruction of the classic 5-stage pipeline (IF ID EX MEM WB) for the instructions in \
             the trace, with the Pipeline panel's options. An ideal pipeline approaches 1.0; stalls and \
             flushed slots add to it.",
        );
        ui.label(
            RichText::new(format!(
                "{} stall{}, {} flushed slot{}; {}.",
                group_thousands(pipe.stalls),
                if pipe.stalls == 1 { "" } else { "s" },
                group_thousands(pipe.squashed),
                if pipe.squashed == 1 { "" } else { "s" },
                pipeline_options(&pipe.config)
            ))
            .weak(),
        );
    }
    ui.add_space(4.0);
    if ui.button("Copy as text").on_hover_text("Copy these statistics to the clipboard.").clicked() {
        ui.ctx().copy_text(report_text(stats, Some(pipe)));
    }
}

/// A horizontal bar filled to `fraction`.
fn bar(ui: &mut egui::Ui, fraction: f64, color: Color32) {
    let height = ui.spacing().interact_size.y * 0.6;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(120.0, height), egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 2.0, ui.visuals().extreme_bg_color);
    let mut filled = rect;
    filled.set_width(rect.width() * fraction.clamp(0.0, 1.0) as f32);
    painter.rect_filled(filled, 2.0, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn run(src: &str) -> Machine {
        let program = mips_core::assemble(src, &mips_core::AsmOptions::default()).expect("assembles");
        let mut m = Machine::new(mips_core::MachineConfig::default());
        m.load(Arc::new(program));
        m.run(100_000);
        m
    }

    const LOOP: &str = "
        .data
arr:    .word 1, 2, 3, 4
        .text
main:   la   $t0, arr
        li   $t1, 4
        li   $t2, 0
loop:   lw   $t3, 0($t0)
        add  $t2, $t2, $t3
        sw   $t2, 0($t0)
        addi $t0, $t0, 4
        addi $t1, $t1, -1
        bnez $t1, loop
        li   $v0, 10
        syscall
";

    #[test]
    fn every_instruction_is_in_one_row() {
        let m = run(LOOP);
        let rows = mix_rows(&m.stats);
        let sum: u64 = rows.iter().map(|r| r.count).sum();
        assert_eq!(sum, m.stats.instructions);
        let count = |label: &str| rows.iter().find(|r| r.label == label).unwrap().count;
        assert_eq!(count("Loads"), 4);
        assert_eq!(count("Stores"), 4);
        assert_eq!(count("Branches"), 4);
        assert_eq!(count("Syscalls"), 1);
        assert_eq!(m.stats.branches_taken, 3);
        let shares: f64 = rows.iter().map(|r| percent(r.count, m.stats.instructions)).sum();
        assert!((shares - 100.0).abs() < 1e-9);
        assert_eq!(percent(1, 0), 0.0);
    }

    #[test]
    fn the_report_names_the_mix_and_the_pipeline() {
        let m = run(LOOP);
        let pipe = pipeline_summary(&m.trace.to_vec(), &PipelineSettings::default(), false);
        assert_eq!(pipe.instructions, m.stats.instructions);
        assert!(pipe.cpi >= 1.0);
        let text = report_text(&m.stats, Some(&pipe));
        assert!(text.starts_with(&format!("Instructions executed: {}\n", m.stats.instructions)), "{text}");
        assert!(text.contains("  Loads"), "{text}");
        assert!(text.contains("Branches taken: 3 of 4 (75.0%)"), "{text}");
        assert!(text.contains("Pipeline model (last"), "{text}");
        assert!(text.contains("forwarding on, branches resolved in ID"), "{text}");
        let empty = report_text(&Stats::default(), None);
        assert!(empty.contains("Instructions executed: 0") && !empty.contains("Pipeline"), "{empty}");
    }

    #[test]
    fn step_back_takes_the_counts_back() {
        let program = mips_core::assemble(LOOP, &mips_core::AsmOptions::default()).unwrap();
        let mut m = Machine::new(mips_core::MachineConfig::default());
        m.load(Arc::new(program));
        for _ in 0..6 {
            m.step();
        }
        let before = mix_rows(&m.stats);
        m.step(); // add
        m.step_back();
        assert_eq!(mix_rows(&m.stats), before);
    }

    #[test]
    fn the_window_renders_and_caches_the_pipeline_model() {
        let m = run(LOOP);
        let ctx = egui::Context::default();
        let mut w = StatisticsWindow::default();
        for _ in 0..2 {
            let mut open = true;
            let mut out = ctx.run_ui(egui::RawInput::default(), |_| {
                w.draw(&ctx, &mut open, &m, &PipelineSettings::default(), false);
            });
            out.textures_delta.clear();
        }
        let (key, summary, _) = w.cache.expect("computed");
        assert_eq!(key.executed, m.stats.instructions);
        assert_eq!(summary.instructions, m.stats.instructions);
    }
}
