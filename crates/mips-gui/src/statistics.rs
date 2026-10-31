//! View ▸ Statistics: how many instructions the program executed and of
//! which kinds (the instruction mix, a classic computer-organisation
//! exercise, like MARS's Instruction Statistics tool), plus branches taken,
//! syscalls, exceptions and interrupts, and the cycles per instruction the
//! 5-stage pipeline model gives for the most recent instructions, with a bar
//! that splits those cycles into issue, fill, stalls and flushed slots.
//!
//! Everything comes from `Machine::stats`, so it is live while running and
//! step-back restores it. The window is a kit tool window (WN §13, board
//! 5-windows/WinStatistics).

use crate::run_loop::group_thousands;
use crate::settings::PipelineSettings;
use crate::theme::{Palette, palette};
use crate::wb::button::{ButtonKind, ButtonSize, WbButton};
use crate::wb::table::dashed_rule;
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::window::{self, ToolAnchor, ToolSpec};
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, FontId, Galley, Id, Layout, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2,
    vec2,
};
use mips_core::Machine;
use mips_core::pipeline::{self, PipelineConfig};
use mips_core::trace::{ExecRecord, Stats};
use std::sync::Arc;

#[cfg(test)]
pub mod tests;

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

/// The data colour of each [`mix_rows`] category, in the same order (WN §1.1):
/// ALU `accent`, Loads `ok`, Stores `warn`, Branches `label`, Jumps `error`,
/// Syscalls `ink`, Floating point `faint`, Other `disabled`.
pub fn mix_colors(p: &Palette) -> [Color32; 8] {
    [p.accent, p.ok, p.warn, p.label, p.error, p.ink, p.faint, p.disabled]
}

/// `n` as a percentage of `total` (0 when nothing ran).
pub fn percent(n: u64, total: u64) -> f64 {
    if total == 0 { 0.0 } else { 100.0 * n as f64 / total as f64 }
}

/// One line of the grid below the mix: name, value, hint and tooltip.
#[derive(Clone, Debug, PartialEq)]
pub struct MoreRow {
    pub key: &'static str,
    pub value: String,
    /// The faint hint at the end of the line (WN §13).
    pub hint: &'static str,
    pub tip: Option<&'static str>,
}

/// Branches taken, memory accesses, exceptions and interrupts.
pub fn more_rows(stats: &Stats) -> Vec<MoreRow> {
    let total = stats.instructions;
    let memory = stats.loads + stats.stores;
    vec![
        MoreRow {
            key: "Branches taken",
            value: format!(
                "{} of {} ({:.1}%)",
                group_thousands(stats.branches_taken),
                group_thousands(stats.branches),
                percent(stats.branches_taken, stats.branches)
            ),
            hint: "a taken branch makes a pipeline discard what it fetched",
            tip: Some("A taken branch changes the flow of control; a pipeline must discard what it fetched after it."),
        },
        MoreRow {
            key: "Memory accesses",
            value: format!("{} ({:.1}% of instructions)", group_thousands(memory), percent(memory, total)),
            hint: "loads + stores",
            tip: None,
        },
        MoreRow {
            key: "Exceptions",
            value: group_thousands(stats.exceptions),
            hint: "overflow, address error, trap, …",
            tip: Some("Instructions that raised an exception (overflow, address error, trap, ...)."),
        },
        MoreRow {
            key: "Interrupts",
            value: group_thousands(stats.interrupts),
            hint: "device or software interrupts taken",
            tip: Some("Device or software interrupts taken."),
        },
    ]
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

impl PipelineSummary {
    /// The cycles that are neither an issue, a stall nor a flushed slot: the
    /// pipeline fill (normally 4), so issue + fill + stalls + squashed = cycles.
    pub fn fill_cycles(&self) -> u64 {
        self.cycles.saturating_sub(self.instructions + self.stalls + self.squashed)
    }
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

/// The two lines of the PIPELINE MODEL section: cycles and CPI, then stalls,
/// flushed slots and the model's options.
pub fn pipeline_lines(pipe: &PipelineSummary) -> (String, String) {
    let first = format!(
        "Last {} instructions: {} cycles, CPI {:.2} ({:.2} without the 4 fill cycles).",
        group_thousands(pipe.instructions),
        group_thousands(pipe.cycles),
        pipe.cpi,
        pipe.steady_cpi
    );
    let second = format!(
        "{} stall{}, {} flushed slot{}; {}.",
        group_thousands(pipe.stalls),
        if pipe.stalls == 1 { "" } else { "s" },
        group_thousands(pipe.squashed),
        if pipe.squashed == 1 { "" } else { "s" },
        pipeline_options(&pipe.config)
    );
    (first, second)
}

/// A part of the cycle bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CyclePart {
    Issue,
    Fill,
    Stalls,
    Flushed,
}

impl CyclePart {
    pub const ALL: [CyclePart; 4] = [CyclePart::Issue, CyclePart::Fill, CyclePart::Stalls, CyclePart::Flushed];

    /// Its data colour (WN §1.1): issue `accent`, fill `disabled`, stalls
    /// `warn`, flushed `label`. Phosphor's `label` (#E6FFEC) cannot be told
    /// from its `accent` (#C8FFD4) in a 14 px bar, so flushed slots take
    /// `muted` there (R74).
    pub fn color(self, p: &Palette) -> Color32 {
        match self {
            CyclePart::Issue => p.accent,
            CyclePart::Fill => p.disabled,
            CyclePart::Stalls => p.warn,
            CyclePart::Flushed if p.is_phosphor() => p.muted,
            CyclePart::Flushed => p.label,
        }
    }

    /// Its cycles in `pipe`.
    pub fn cycles(self, pipe: &PipelineSummary) -> u64 {
        match self {
            CyclePart::Issue => pipe.instructions,
            CyclePart::Fill => pipe.fill_cycles(),
            CyclePart::Stalls => pipe.stalls,
            CyclePart::Flushed => pipe.squashed,
        }
    }

    /// Its legend text: "52 issue", "4 fill", "5 stalls", "9 flushed".
    pub fn legend(self, pipe: &PipelineSummary) -> String {
        let word = match self {
            CyclePart::Issue => "issue",
            CyclePart::Fill => "fill",
            CyclePart::Stalls => "stalls",
            CyclePart::Flushed => "flushed",
        };
        format!("{} {word}", group_thousands(self.cycles(pipe)))
    }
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

/// The window's title.
pub const TITLE: &str = "Statistics";
/// The subtitle next to the title.
pub const SUBTITLE: &str = "live while running · Back (F8) takes counts back";
/// Below the total while nothing ran.
pub const EMPTY_TEXT: &str = "Run or step the program to see its instruction mix.";
/// The PIPELINE MODEL section while the trace is empty.
pub const NO_TRACE: &str = "No instructions in the trace yet.";
/// The total's tooltip.
pub const TOTAL_TIP: &str =
    "Since the program was loaded or reset. Step Back (F8) takes counts back with the instructions.";
/// The CPI line's tooltip.
pub const CPI_TIP: &str = "Cycles per instruction of the classic 5-stage pipeline (IF ID EX MEM WB) for the \
                           instructions in the trace, with the Pipeline panel's options. An ideal pipeline \
                           approaches 1.0; stalls and flushed slots add to it.";
/// The footer button and its captions.
pub const COPY_LABEL: &str = "Copy as text";
pub const COPY_TIP: &str = "Copy these statistics to the clipboard.";
pub const COPY_CAPTION: &str = "copies these statistics as plain text";
pub const OPTIONS_CAPTION: &str = "model options live in the Pipeline tab";
/// The options line's tooltip.
pub const OPTIONS_TIP: &str = "The model's options live in the Pipeline tab.";

/// "since fact.asm was loaded or reset".
pub fn since_text(file_label: &str) -> String {
    let name = if file_label.trim().is_empty() { "the program" } else { file_label };
    format!("since {name} was loaded or reset")
}

/// The window's width and title-bar height, and where it first opens
/// relative to the workspace's top-left corner (board px; x 250 / y 88 on
/// the 1440 board, left of the right dock and below the 56 px header).
const WIDTH_PX: f32 = 560.0;
const TITLE_H_PX: f32 = 44.0;
const OFFSET_PX: Vec2 = vec2(250.0, 32.0);
/// Side padding of the window's content (px).
const PAD_X: f32 = 18.0;

/// The window's width in points: the board's 560 px scaled with the text
/// (PLAN §0 rule 7), and wider when the footer measured that its captions
/// need more (Phosphor's monospaced text), so both captions fit beside Copy
/// as text (R74).
pub fn window_width(ctx: &egui::Context) -> f32 {
    let need = ctx.data(|d| d.get_temp::<f32>(footer_need_id())).unwrap_or(0.0);
    crate::dialogs::text_width(ctx, WIDTH_PX).max(need)
}

/// Where the footer keeps the width it needs for both captions.
fn footer_need_id() -> Id {
    Id::new("mips-statistics").with("footer-need")
}

/// The window's first position: [`OFFSET_PX`] into the workspace, kept inside it.
#[cfg(test)]
pub fn first_position(workspace: Rect, s: f32) -> Pos2 {
    first_position_for(workspace, s, WIDTH_PX * s)
}

/// [`first_position`] for a window `width` points wide.
pub fn first_position_for(workspace: Rect, s: f32, width: f32) -> Pos2 {
    let pos = workspace.left_top() + OFFSET_PX * s;
    let x = pos.x.min(workspace.right() - width).max(workspace.left());
    let y = pos.y.min(workspace.bottom() - 200.0 * s).max(workspace.top());
    pos2(x, y)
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

/// What one frame of the window shows.
pub struct StatsView<'a> {
    pub machine: &'a Machine,
    pub settings: &'a PipelineSettings,
    pub running: bool,
    /// The document's display name ("fact.asm").
    pub file_label: &'a str,
    /// The area between the header and the status bar.
    pub workspace: Rect,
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
        let view = StatsView {
            machine: wcx.machine,
            settings: &pipeline,
            running: wcx.ui.running,
            file_label: wcx.file_label,
            workspace: wcx.workspace,
        };
        self.draw(ctx, &mut open, &view);
        self.open = open;
    }

    /// Draw the window (when `open`).
    pub fn draw(&mut self, ctx: &egui::Context, open: &mut bool, view: &StatsView<'_>) {
        if !*open {
            return;
        }
        let now = ctx.input(|i| i.time);
        let pipe = self.summary(view.machine, view.settings, view.running, now);
        if view.running {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(RUNNING_REFRESH_SECS));
        }
        let stats = view.machine.stats;
        let s = metrics::metrics_ctx(ctx).s;
        let width = window_width(ctx);
        let first = first_position_for(view.workspace, s, width);
        let spec = ToolSpec {
            id: Id::new("mips-statistics"),
            title: TITLE,
            subtitle: Some(SUBTITLE),
            // `tool_window` scales the width by the chrome scale.
            width: width / s,
            anchor: ToolAnchor::At(first),
            resizable: false,
            title_h: TITLE_H_PX,
        };
        // The body scrolls when the workspace is too short for it (960 × 600).
        // From where the window is (it may have been moved) to 8 px above the workspace's bottom.
        let top = ctx.memory(|m| m.area_rect(spec.id)).map_or(first.y, |r| r.top());
        let max_h = (view.workspace.bottom() - 8.0 * s - top - TITLE_H_PX * s - 4.0).max(120.0 * s);
        window::tool_window(
            ctx,
            open,
            spec,
            |_| {},
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("mips-statistics-scroll")
                    .max_height(max_h)
                    .min_scrolled_height(max_h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| contents(ui, &stats, &pipe, view.file_label));
            },
        );
    }
}

// ---------------------------------------------------------------- drawing

/// The font of `role` in `weight`, at `px` board px instead of the role's size.
fn font_px(ui: &Ui, role: TypeRole, weight: Weight, px: f32) -> FontId {
    let mut font = text::font_weighted(ui, role, weight);
    font.size *= px / text::spec(role).mock_px;
    font
}

/// One run of text, laid out without wrapping (or cut with "…" at `max_w`).
fn galley(ui: &Ui, text: &str, font: FontId, color: Color32, max_w: Option<f32>) -> Arc<Galley> {
    let mut job = LayoutJob::single_section(text.to_owned(), TextFormat { font_id: font, color, ..Default::default() });
    if let Some(w) = max_w {
        job.wrap = TextWrapping::truncate_at_width(w.max(1.0));
    }
    ui.ctx().fonts_mut(|f| f.layout_job(job))
}

/// The baseline of a galley's first row, from its top.
fn baseline(g: &Galley) -> f32 {
    g.rows.first().map_or(g.size().y, |r| r.pos.y + r.row.glyphs.first().map_or(r.row.size.y, |gl| gl.pos.y))
}

fn contents(ui: &mut Ui, stats: &Stats, pipe: &PipelineSummary, file_label: &str) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    let s = metrics(ui).s;
    total_row(ui, stats.instructions, file_label);
    if stats.instructions == 0 {
        padded(ui, |ui| {
            let p = palette(ui);
            text::label_with_glyphs(ui, TypeRole::Body, EMPTY_TEXT, p.muted);
        });
        ui.add_space(8.0 * s);
    }
    mix_table(ui, stats);
    ui.add_space(10.0 * s);
    more_grid(ui, stats);
    ui.add_space(14.0 * s);
    pipeline_section(ui, pipe);
    ui.add_space(14.0 * s);
    footer(ui, stats, pipe);
}

/// `add` in a child ui inset by the window's side padding.
fn padded<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let pad = PAD_X * metrics(ui).s;
    let mut rect = ui.available_rect_before_wrap();
    rect.min.x += pad;
    rect.max.x -= pad;
    let inner = ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)), |ui| {
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        add(ui)
    });
    inner.inner
}

/// `{total}  instructions executed            since fact.asm was loaded or reset`
fn total_row(ui: &mut Ui, total: u64, file_label: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let (top, bottom, gap) = (12.0 * s, 8.0 * s, 10.0 * s);
    let big = galley(ui, &group_thousands(total), font_px(ui, TypeRole::Stat, Weight::SemiBold, 30.0), p.ink, None);
    let words = galley(ui, "instructions executed", text::font(ui, TypeRole::BodyLarge), p.ink, None);
    let row_h = big.size().y.max(36.0 * text::scale(ui.style(), true));
    let (rect, response) = ui.allocate_exact_size(vec2(width, top + row_h + bottom), Sense::hover());
    response.on_hover_text(TOTAL_TIP);
    if !ui.is_rect_visible(rect) {
        return;
    }
    let left = rect.left() + PAD_X * s;
    let right = rect.right() - PAD_X * s;
    let line_top = rect.top() + top + (row_h - big.size().y) / 2.0;
    let base = line_top + baseline(&big);
    let painter = ui.painter();
    painter.galley(pos2(left, line_top), big.clone(), p.ink);
    let words_x = left + big.size().x + gap;
    painter.galley(pos2(words_x, base - baseline(&words)), words.clone(), p.ink);
    let room = right - (words_x + words.size().x + gap);
    if room > 24.0 * s {
        let since = galley(ui, &since_text(file_label), text::font(ui, TypeRole::Ui), p.muted, Some(room));
        painter.galley(pos2(right - since.size().x, base - baseline(&since)), since, p.muted);
    }
}

/// Column widths of the mix table: KIND, COUNT, SHARE (the bar takes the rest).
fn mix_columns(ui: &Ui) -> [f32; 3] {
    [metrics::text_w(ui, 124.0, false), metrics::text_w(ui, 64.0, false), metrics::text_w(ui, 70.0, false)]
}

/// The table header's text format: 11 px, 700, +0.08 em, caps, `muted`.
fn header_format(ui: &Ui, color: Color32) -> TextFormat {
    text::format_with(text::font_weighted(ui, TypeRole::Eyebrow, Weight::Bold), TypeRole::Eyebrow, color)
}

fn mix_table(ui: &mut Ui, stats: &Stats) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let gap = 12.0 * s;
    let cols = mix_columns(ui);
    let width = ui.available_width();
    let x0 = ui.available_rect_before_wrap().left() + PAD_X * s;
    let x1 = ui.available_rect_before_wrap().left() + width - PAD_X * s;
    let count_r = x0 + cols[0] + gap + cols[1];
    let share_r = count_r + gap + cols[2];
    let bar_l = share_r + gap;

    // Header: KIND | COUNT | SHARE over a header_rule.
    let fmt = header_format(ui, p.muted);
    let lay = |t: &str| {
        let job = LayoutJob::single_section(t.to_owned(), fmt.clone());
        ui.ctx().fonts_mut(|f| f.layout_job(job))
    };
    let (kind, count, share) = (lay("KIND"), lay("COUNT"), lay("SHARE"));
    let rule = p.header_rule.width;
    let (rect, _) = ui.allocate_exact_size(vec2(width, kind.size().y + 4.0 * s + rule), Sense::hover());
    let painter = ui.painter();
    painter.galley(pos2(x0, rect.top()), kind, p.muted);
    painter.galley(pos2(count_r - count.size().x, rect.top()), count, p.muted);
    painter.galley(pos2(share_r - share.size().x, rect.top()), share, p.muted);
    painter.rect_filled(
        Rect::from_min_max(pos2(x0, rect.bottom() - rule), pos2(x1, rect.bottom())),
        0.0,
        p.header_rule.color,
    );

    // Rows: swatch + label, count, share, bar.
    let total = stats.instructions;
    let row_h = 27.0 * s;
    let label_font = text::font(ui, TypeRole::Body13);
    let mono = text::font(ui, TypeRole::Input);
    for (row, color) in mix_rows(stats).iter().zip(mix_colors(&p)) {
        let (rect, response) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
        response.on_hover_text(row.tip);
        if !ui.is_rect_visible(rect) {
            continue;
        }
        let ink = if row.count == 0 { p.disabled } else { p.ink };
        let share = percent(row.count, total);
        let cy = rect.center().y;
        let painter = ui.painter();
        dashed_rule(painter, rect.bottom() - 0.5, egui::Rangef::new(x0, x1), p.cell_border);
        let sw = 9.0 * s;
        painter.rect_filled(Rect::from_center_size(pos2(x0 + sw / 2.0, cy), vec2(sw, sw)), 0.0, color);
        let label = galley(ui, row.label, label_font.clone(), ink, Some(cols[0] - sw - 7.0 * s));
        painter.galley(pos2(x0 + sw + 7.0 * s, cy - label.size().y / 2.0), label, ink);
        let n = galley(ui, &group_thousands(row.count), mono.clone(), ink, None);
        painter.galley(pos2(count_r - n.size().x, cy - n.size().y / 2.0), n, ink);
        let pc = galley(ui, &format!("{share:.1}%"), mono.clone(), ink, None);
        painter.galley(pos2(share_r - pc.size().x, cy - pc.size().y / 2.0), pc, ink);
        if x1 > bar_l {
            let track = Rect::from_min_max(pos2(bar_l, cy - 5.0 * s), pos2(x1, cy + 5.0 * s));
            painter.rect_filled(track, 0.0, p.raised);
            let mut fill = track;
            fill.set_width(track.width() * (share / 100.0).clamp(0.0, 1.0) as f32);
            painter.rect_filled(fill, 0.0, color);
        }
    }
}

fn more_grid(ui: &mut Ui, stats: &Stats) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let x0 = ui.available_rect_before_wrap().left() + PAD_X * s;
    let x1 = ui.available_rect_before_wrap().left() + width - PAD_X * s;
    let key_w = metrics::text_w(ui, 136.0, false);
    let value_w = metrics::text_w(ui, 212.0, false);
    let row_h = 26.0 * s;
    let key_font = text::font(ui, TypeRole::Body13);
    let value_font = text::font(ui, TypeRole::Mono);
    let hint_font = text::font(ui, TypeRole::Caption);
    for row in more_rows(stats) {
        let (rect, response) = ui.allocate_exact_size(vec2(width, row_h), Sense::hover());
        if let Some(tip) = row.tip {
            response.on_hover_text(tip);
        }
        if !ui.is_rect_visible(rect) {
            continue;
        }
        let cy = rect.center().y;
        let painter = ui.painter();
        dashed_rule(painter, rect.bottom() - 0.5, egui::Rangef::new(x0, x1), p.cell_border);
        let key = galley(ui, row.key, key_font.clone(), p.ink, Some(key_w));
        painter.galley(pos2(x0, cy - key.size().y / 2.0), key, p.ink);
        let value = galley(ui, &row.value, value_font.clone(), p.ink, None);
        painter.galley(pos2(x0 + key_w, cy - value.size().y / 2.0), value, p.ink);
        let hint_x = x0 + key_w + value_w;
        if x1 - hint_x > 24.0 * s {
            let hint = galley(ui, row.hint, hint_font.clone(), p.faint, Some(x1 - hint_x));
            painter.galley(pos2(hint_x, cy - hint.size().y / 2.0), hint, p.faint);
        }
    }
}

/// Text laid out over `width` (wrapping) in `font` and `color`, with a line height.
fn wrapped(ui: &Ui, text: &str, font: FontId, line_h: Option<f32>, color: Color32, width: f32) -> GlyphText {
    let format = TextFormat { font_id: font, color, line_height: line_h, ..Default::default() };
    text::layout_glyphs(ui.ctx(), &[(text, format)], TextWrapping::wrap_at_width(width.max(1.0)))
}

/// Show a laid-out text as the next item; returns its response.
fn show_text(ui: &mut Ui, laid: &GlyphText, color: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, color);
    }
    response
}

fn pipeline_section(ui: &mut Ui, pipe: &PipelineSummary) {
    let p = palette(ui);
    let s = metrics(ui).s;
    // The 2 px rule on top, 10 px above the title.
    let width = ui.available_width();
    let (rule_rect, _) = ui.allocate_exact_size(vec2(width, p.header_rule.width), Sense::hover());
    let left = rule_rect.left() + PAD_X * s;
    let right = rule_rect.right() - PAD_X * s;
    ui.painter().rect_filled(
        Rect::from_min_max(pos2(left, rule_rect.top()), pos2(right, rule_rect.bottom())),
        0.0,
        p.header_rule.color,
    );
    ui.add_space(10.0 * s);
    padded(ui, |ui| {
        let inner_w = ui.available_width();
        let title = text::glyph_text(ui, TypeRole::MenuGroup, "Pipeline model", p.label, TextWrapping::no_max_width());
        show_text(ui, &title, p.label);
        ui.add_space(4.0 * s);
        if pipe.instructions == 0 {
            text::label_with_glyphs(ui, TypeRole::Body, NO_TRACE, p.muted);
            return;
        }
        let (first, second) = pipeline_lines(pipe);
        let k = text::scale(ui.style(), false);
        let laid = wrapped(
            ui,
            &first,
            font_px(ui, TypeRole::BodyLarge, Weight::Regular, 13.5),
            Some(20.0 * k),
            p.ink,
            inner_w,
        );
        show_text(ui, &laid, p.ink).on_hover_text(CPI_TIP);
        ui.add_space(4.0 * s);
        let laid = wrapped(ui, &second, text::font(ui, TypeRole::Body), None, p.muted, inner_w);
        // The footer drops its right caption when the text is too wide for it.
        show_text(ui, &laid, p.muted).on_hover_text(OPTIONS_TIP);
        ui.add_space(10.0 * s);
        cycle_bar(ui, pipe);
        ui.add_space(4.0 * s);
        legend(ui, pipe);
    });
}

/// "{c} cycles" and the bar of issue, fill, stalls and flushed cycles.
fn cycle_bar(ui: &mut Ui, pipe: &PipelineSummary) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let label =
        galley(ui, &format!("{} cycles", group_thousands(pipe.cycles)), text::font(ui, TypeRole::Micro), p.muted, None);
    let bar_h = 14.0 * s;
    let (rect, response) = ui.allocate_exact_size(vec2(width, label.size().y.max(bar_h)), Sense::hover());
    let tip: Vec<String> = CyclePart::ALL.iter().map(|c| c.legend(pipe)).collect();
    response.on_hover_text(format!("{} cycles: {}", group_thousands(pipe.cycles), tip.join(", ")));
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let cy = rect.center().y;
    painter.galley(pos2(rect.left(), cy - label.size().y / 2.0), label.clone(), p.muted);
    let bar = Rect::from_min_max(
        pos2(rect.left() + label.size().x + 8.0 * s, cy - bar_h / 2.0),
        pos2(rect.right(), cy + bar_h / 2.0),
    );
    if bar.width() <= 2.0 {
        return;
    }
    let inner = bar.shrink(1.0);
    let total = pipe.cycles.max(1) as f32;
    let mut x = inner.left();
    for part in CyclePart::ALL {
        let w = inner.width() * part.cycles(pipe) as f32 / total;
        let seg = Rect::from_min_max(pos2(x, inner.top()), pos2((x + w).min(inner.right()), inner.bottom()));
        painter.rect_filled(seg, 0.0, part.color(&p));
        x += w;
    }
    painter.rect_stroke(bar, 0.0, Stroke::new(1.0, p.ink), StrokeKind::Inside);
}

/// The cycle bar's legend: a 9 px swatch and "{n} issue" for each part.
fn legend(ui: &mut Ui, pipe: &PipelineSummary) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let font = text::font(ui, TypeRole::Caption);
    let laid: Vec<(CyclePart, Arc<Galley>)> =
        CyclePart::ALL.iter().map(|&c| (c, galley(ui, &c.legend(pipe), font.clone(), p.muted, None))).collect();
    let h = laid.iter().map(|(_, g)| g.size().y).fold(0.0, f32::max);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let sw = 9.0 * s;
    let mut x = rect.left();
    for (part, g) in laid {
        if x + sw + 5.0 * s + g.size().x > rect.right() {
            break;
        }
        painter.rect_filled(
            Rect::from_min_size(pos2(x, rect.center().y - sw / 2.0), vec2(sw, sw)),
            0.0,
            part.color(&p),
        );
        x += sw + 5.0 * s;
        painter.galley(pos2(x, rect.center().y - g.size().y / 2.0), g.clone(), p.muted);
        x += g.size().x + 14.0 * s;
    }
}

/// The footer: a dashed rule, Copy as text and its captions.
fn footer(ui: &mut Ui, stats: &Stats, pipe: &PipelineSummary) {
    let p = palette(ui);
    let m = metrics(ui);
    let s = m.s;
    let pad = vec2(PAD_X, 10.0) * s;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, m.footer_button_h + 2.0 * pad.y), Sense::hover());
    dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.dashed);
    let row = rect.shrink2(pad);
    let mut child = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::left_to_right(Align::Center)));
    let button = WbButton::new(COPY_LABEL).kind(ButtonKind::Secondary).size(ButtonSize::Footer).tooltip(COPY_TIP);
    if button.show(&mut child).clicked() {
        ui.ctx().copy_text(report_text(stats, Some(pipe)));
    }
    let gap = 10.0 * s;
    let left = child.min_rect().right() + gap;
    let font = text::font(ui, TypeRole::Ui);
    let right_caption = galley(ui, OPTIONS_CAPTION, font.clone(), p.muted, None);
    let whole = galley(ui, COPY_CAPTION, font.clone(), p.muted, None);
    // The window's width for both captions on one line (read by `window_width` next frame).
    let need = (left - rect.left()) + whole.size().x + 2.0 * gap + right_caption.size().x + pad.x + 2.0 * p.frame.width;
    ui.ctx().data_mut(|d| d.insert_temp(footer_need_id(), need.ceil()));
    let caption = galley(ui, COPY_CAPTION, font, p.muted, Some((row.right() - left).max(1.0)));
    let painter = ui.painter();
    let cy = row.center().y;
    painter.galley(pos2(left, cy - caption.size().y / 2.0), caption.clone(), p.muted);
    if left + caption.size().x + 2.0 * gap + right_caption.size().x <= row.right() {
        painter.galley(
            pos2(row.right() - right_caption.size().x, cy - right_caption.size().y / 2.0),
            right_caption,
            p.muted,
        );
    }
}
