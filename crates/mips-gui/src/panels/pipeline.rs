//! 5-stage pipeline diagram with hazards, stalls and forwarding.
//!
//! The panel replays the machine's execution trace through the textbook
//! IF/ID/EX/MEM/WB pipeline ([`mips_core::pipeline`]). Docked (narrower than
//! [`SIDE_BY_SIDE_MIN_WIDTH`]) it uses the compact layout of RC §7.2
//! ([`compact`]): the options row, a 10-column grid with a cycle pager, the
//! hazard sentence, the stats, window and CPI lines and the dropped-trace
//! strip, with the snapshot, the hazard list and the model explanation
//! collapsed below. Wide (popped out) it keeps the side-by-side layout: the
//! scrolling diagram ([`diagram`]) with the details beside it ([`details`]).
//! The strip under the tab bar comes from `code_view::story::top_strip`.
//!
//! This is a timing visualisation of instructions that already executed; the
//! simulator itself runs one whole instruction per step.

pub mod compact;
pub mod details;
pub mod diagram;
pub mod text;

#[cfg(test)]
mod shots;
#[cfg(test)]
mod ui_tests;

use super::code_view::story::{self, StoryCtx};
use super::{Action, PanelCtx, Tab};
use crate::panels::TabBadge;
use crate::run_loop::group_thousands;
use crate::settings::PipelineSettings;
use crate::status_bar::NoteKind;
use crate::theme::palette;
use crate::wb::metrics;
use details::{Labeler, ViewState};
use diagram::{DiagramEvent, DiagramInput, RowLabel, RowRef};
use eframe::egui;
use mips_core::pipeline::{self, PipelineConfig, PipelineTimeline};
use mips_core::trace::{ExecRecord, Trace};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Most rows the diagram can show.
const MAX_ROWS: usize = 200;
/// Only the newest part of a long trace is replayed (keeps each refresh cheap).
const MAX_SIMULATED: usize = 4096;
/// Below this width the details go under the diagram instead of beside it.
pub const SIDE_BY_SIDE_MIN_WIDTH: f32 = 880.0;

/// The `(?)` tooltip: what the panel shows.
pub const ABOUT: &str = "This is a timing visualisation of instructions that have already executed. The simulator \
    runs one whole instruction per step; this panel replays the recorded trace through the textbook 5-stage \
    pipeline (IF, ID, EX, MEM, WB) to show when each instruction would be in each stage, where the hazard \
    detection unit stalls, which values are forwarded and which fetches are squashed after taken branches. \
    It never changes what the program does.";

/// Tooltip of the toolbar's delay-slot indicator: where the setting lives and
/// what changing it does (app.rs reassembles and resets the program at once).
pub const DELAY_SLOTS_TIP: &str = "Whether the program ran with branch delay slots (the instruction after a branch \
    always executes and fills the first slot after it). Change it with the Delay slots toggle (in the toolbar, \
    the Settings menu, or the Execution section of the settings window); a loaded program is reassembled and \
    reset right away.";

/// Tooltip of the Forwarding option.
pub const FORWARDING_TIP: &str = "On: results go straight from the EX/MEM and MEM/WB pipeline registers to the \
    instructions that need them, so most data hazards cost no stall (a load followed by a use still costs 1).\nOff: \
    an instruction must wait in ID until its operands have been written back to the register file.";
/// Tooltip of `Branches resolve in`.
pub const BRANCH_TIP: &str = "The stage in which a branch or jump decides where to go. The pipeline predicts \
    not-taken and squashes the instructions fetched in the meantime when it is taken.";
/// Tooltip of the ID segment.
pub const BRANCH_ID_TIP: &str = "Resolved in ID (extra comparator in decode): a taken branch squashes 1 \
    instruction, but a branch waits for operands produced just before it (1 stall after an ALU instruction, 2 \
    after a load).";
/// Tooltip of the EX segment.
pub const BRANCH_EX_TIP: &str =
    "Resolved by the ALU in EX: a taken branch squashes the 2 instructions fetched after it.";
/// Tooltip of the Rows box.
pub const ROWS_TIP: &str = "How many of the most recently executed instructions the diagram shows.";

/// Identifies the inputs a computed timeline depends on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CacheKey {
    len: usize,
    /// Hash of the simulated records (catches step-back + different re-execution).
    hash: u64,
    forwarding: bool,
    branch_in_id: bool,
    delay_slot_setting: bool,
}

impl CacheKey {
    fn new(trace: &Trace, settings: &PipelineSettings, delay_slot_setting: bool) -> Self {
        let mut h = DefaultHasher::new();
        for r in trace.iter().skip(trace.len().saturating_sub(MAX_SIMULATED)) {
            hash_record(r, &mut h);
        }
        Self {
            len: trace.len(),
            hash: h.finish(),
            forwarding: settings.forwarding,
            branch_in_id: settings.branch_in_id,
            delay_slot_setting,
        }
    }
}

/// What decides, cheaply, whether the trace may have changed: the snapshot
/// generation (D65: it changes with every step, rewind, edit or load, and at
/// most 4× a second while running), the trace's length and newest record,
/// and the options. Only when it changes is the trace hashed again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct QuickKey {
    snapshot: u64,
    len: usize,
    newest: Option<u64>,
    forwarding: bool,
    branch_in_id: bool,
    delay_slot_setting: bool,
}

/// Hash the fields of a record that the pipeline model uses.
fn hash_record(r: &ExecRecord, h: &mut impl Hasher) {
    (r.seq, r.pc, r.word, r.op, r.taken, r.next_pc, r.in_delay_slot).hash(h);
    r.exception.map(|c| c.code()).hash(h);
}

/// A computed timeline and what it was computed from.
struct Cache {
    key: CacheKey,
    timeline: PipelineTimeline,
    /// Executed instructions older than the simulated records: the ones the
    /// trace ring buffer already dropped plus any cut by [`MAX_SIMULATED`]
    /// (the sequence number of the oldest simulated record).
    skipped: u64,
}

/// The Pipeline tab.
pub struct PipelinePanel {
    cache: Option<Cache>,
    quick: Option<QuickKey>,
    view: ViewState,
    grid: compact::GridState,
    /// Where the tab was drawn last (the shots crop the dock from the app).
    #[cfg(test)]
    shown: Option<egui::Rect>,
}

impl Default for PipelinePanel {
    fn default() -> Self {
        Self::new()
    }
}

impl PipelinePanel {
    pub fn new() -> Self {
        Self {
            cache: None,
            quick: None,
            view: ViewState::default(),
            grid: compact::GridState::default(),
            #[cfg(test)]
            shown: None,
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        #[cfg(test)]
        {
            self.shown = Some(ui.available_rect_before_wrap());
        }
        self.refresh(cx);
        if let Some(pc) = cx.nav.pipeline_select.take() {
            self.select_pc(pc, cx);
        }
        if cx.machine.program.is_some() {
            let story = StoryCtx {
                machine: cx.machine,
                situation: &cx.run_view.situation,
                run_view: cx.run_view,
                breakpoints: cx.breakpoints,
                settings: cx.settings,
            };
            if let Some((role, line)) = story::top_strip(&story) {
                compact::top_strip(ui, role, &line);
            }
        }
        if ui.available_width() >= SIDE_BY_SIDE_MIN_WIDTH {
            self.wide(ui, cx);
        } else {
            self.docked(ui, cx);
        }
    }

    /// Select the newest timeline row that ran `pc` and bring it into view
    /// (`Show in Pipeline`, D27).
    fn select_pc(&mut self, pc: u32, cx: &mut PanelCtx) {
        let rows = cx.settings.pipeline.rows.clamp(1, MAX_ROWS);
        let found = self.cache.as_ref().and_then(|c| {
            let entries = &c.timeline.entries;
            let i = entries.iter().rposition(|e| e.pc == pc)?;
            // Instructions that ran after it: it is shown only within the newest `Rows`.
            Some((entries[i].seq, entries.len() - 1 - i))
        });
        match found {
            Some((seq, after)) => {
                self.view.selected_seq = Some(seq);
                self.grid.reveal_seq = Some(seq);
                if after >= rows {
                    let what = if after == 1 { "instruction" } else { "instructions" };
                    cx.note(
                        NoteKind::Info,
                        format!(
                            "0x{pc:08x} last ran {} {what} ago, before the {rows} rows the grid shows: raise Rows to \
                             see it.",
                            group_thousands(after as u64)
                        ),
                    );
                }
            }
            None => cx.note(
                NoteKind::Info,
                format!("0x{pc:08x} has not run recently, so it is not in the pipeline timeline."),
            ),
        }
    }

    /// The delay-slot mode the timeline ran with.
    fn delay_slots(&self, cx: &PanelCtx) -> bool {
        self.cache.as_ref().map_or(cx.machine.config.delay_slots, |c| c.timeline.config.delay_slots)
    }

    /// The docked layout (RC §7.2).
    fn docked(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let s = metrics(ui).s;
        let delay_slots = self.delay_slots(cx);
        let margin = egui::Margin::symmetric((14.0 * s).round() as i8, (8.0 * s).round() as i8);
        let before = cx.settings.pipeline;
        let mut events = Vec::new();
        egui::Frame::NONE.inner_margin(margin).show(ui, |ui| {
            let viewport_h = ui.available_height();
            egui::ScrollArea::vertical().id_salt("pipeline_dock").auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let top = ui.cursor().top();
                let gap = 5.0 * s;
                compact::options_row(ui, &mut cx.settings.pipeline, &mut self.view, delay_slots, MAX_ROWS);
                ui.add_space(gap);
                if self.view.show_legend {
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        details::legend(ui);
                    });
                    ui.add_space(gap);
                }
                let Self { cache, view, grid, .. } = self;
                let Some(cache) = cache.as_ref().filter(|c| !c.timeline.is_empty()) else {
                    let (title, detail) = empty_texts(cx);
                    empty_state(ui, title, detail);
                    return;
                };
                let t = &cache.timeline;
                let rows_setting = cx.settings.pipeline.rows.clamp(1, MAX_ROWS);
                let start = t.len().saturating_sub(rows_setting);
                let rows = diagram::build_rows(t, start);
                let span = diagram::cycle_span(t, &rows).unwrap_or((1, 1));
                let program = cx.machine.program.clone();
                let labeler = Labeler { timeline: t, program: program.as_deref(), reg_names: cx.settings.reg_names };
                let labels: Vec<RowLabel> = rows.iter().map(|&r| row_label(t, r, &labeler)).collect();
                let used = ui.cursor().top() - top;
                let input = compact::BodyInput {
                    timeline: t,
                    rows: &rows,
                    labels: &labels,
                    start,
                    span,
                    skipped: cache.skipped,
                    rows_setting,
                    viewport_h: viewport_h - used,
                };
                events = compact::body(ui, &input, view, grid);
                // Below the fold: the snapshot, the hazard list and the model (collapsed).
                ui.add_space(10.0 * s);
                ui.spacing_mut().item_spacing.y = 4.0 * s;
                egui::CollapsingHeader::new("This cycle in each stage")
                    .id_salt("pipeline_dock_snapshot")
                    .default_open(false)
                    .show(ui, |ui| details::snapshot(ui, &labeler, view, span));
                egui::CollapsingHeader::new("Hazard list")
                    .id_salt("pipeline_dock_hazards")
                    .default_open(false)
                    .show(ui, |ui| details::hazard_list(ui, t, start, view));
                details::about(ui, &t.config);
            });
        });
        if cx.settings.pipeline != before {
            // Show the effect of a changed option right away.
            self.refresh(cx);
            ui.ctx().request_repaint();
        }
        self.handle(events, cx);
    }

    /// The side-by-side layout of a wide (popped-out) panel.
    fn wide(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let delay_slots = self.delay_slots(cx);
        let before = cx.settings.pipeline;
        toolbar(ui, &mut cx.settings.pipeline, &mut self.view, delay_slots);
        if cx.settings.pipeline != before {
            // Show the effect of a changed option right away.
            self.refresh(cx);
        }
        if self.view.show_legend {
            details::legend(ui);
        }
        ui.separator();

        let Some(cache) = self.cache.as_ref().filter(|c| !c.timeline.is_empty()) else {
            let (title, detail) = empty_texts(cx);
            empty_state(ui, title, detail);
            return;
        };
        let t = &cache.timeline;
        let view = &mut self.view;

        // The newest `rows` instructions and their squashed fetches.
        let rows_setting = cx.settings.pipeline.rows.clamp(1, MAX_ROWS);
        let start = t.len().saturating_sub(rows_setting);
        let rows = diagram::build_rows(t, start);
        let span = diagram::cycle_span(t, &rows).unwrap_or((1, 1));
        let program = cx.machine.program.clone();
        let labeler = Labeler { timeline: t, program: program.as_deref(), reg_names: cx.settings.reg_names };
        let labels: Vec<RowLabel> = rows.iter().map(|&r| row_label(t, r, &labeler)).collect();

        details::stats(ui, &t.totals, &pipeline::window_stats(&t.entries[start..]), cache.skipped);
        ui.add_space(2.0);

        let input = DiagramInput {
            timeline: t,
            rows: &rows,
            labels: &labels,
            selected_cycle: Some(view.cycle(t, span)),
            selected_seq: view.selected_seq,
            max_height: None,
        };
        egui::Panel::right(egui::Id::new("pipeline_details_panel"))
            .resizable(true)
            .default_size(380.0)
            .size_range(260.0..=640.0)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin { left: 8, ..Default::default() }))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("pipeline_details")
                    .auto_shrink([false, false])
                    .show(ui, |ui| details_view(ui, &labeler, view, start, span));
            });
        let events = egui::CentralPanel::no_frame().show(ui, |ui| diagram::show(ui, &input)).inner;
        self.handle(events, cx);
    }

    /// Apply the grid's or the diagram's events.
    fn handle(&mut self, events: Vec<DiagramEvent>, cx: &mut PanelCtx) {
        let view = &mut self.view;
        for event in events {
            match event {
                DiagramEvent::SelectCycle(c) => view.pinned_cycle = Some(c),
                DiagramEvent::SelectRow(seq) => view.selected_seq = Some(seq),
                DiagramEvent::ToggleRow(seq) => {
                    view.selected_seq = if view.selected_seq == Some(seq) { None } else { Some(seq) };
                }
                DiagramEvent::ShowInText(pc) => cx.act(Action::ShowInText(pc)),
            }
        }
    }

    /// Recompute the timeline when the trace or the options changed. The
    /// trace is hashed again only when the snapshot generation, its length,
    /// its newest record or the options changed ([`QuickKey`]), so a live
    /// run refreshes at most as often as its snapshot (D65).
    fn refresh(&mut self, cx: &PanelCtx) {
        let trace = &cx.machine.trace;
        let settings = &cx.settings.pipeline;
        let quick = QuickKey {
            snapshot: cx.run_view.snapshot_gen,
            len: trace.len(),
            newest: trace.last().map(|r| r.seq),
            forwarding: settings.forwarding,
            branch_in_id: settings.branch_in_id,
            delay_slot_setting: cx.machine.config.delay_slots,
        };
        if self.cache.is_some() && self.quick == Some(quick) {
            return;
        }
        self.quick = Some(quick);
        let key = CacheKey::new(trace, settings, cx.machine.config.delay_slots);
        if self.cache.as_ref().is_some_and(|c| c.key == key) {
            return;
        }
        let records: Vec<ExecRecord> = trace.iter().skip(trace.len().saturating_sub(MAX_SIMULATED)).copied().collect();
        let config = pipeline_config(settings, &records, cx.machine.config.delay_slots);
        let (timeline, skipped) = simulate_window(&records, &config);
        self.cache = Some(Cache { key, timeline, skipped });
        // New contents: follow the newest cycle and rows again.
        self.view.pinned_cycle = None;
        self.grid.page_end = None;
        self.grid.from_bottom = 0;
    }
}

/// The empty-state texts: why there is no pipeline to show.
fn empty_texts(cx: &PanelCtx) -> (&'static str, &'static str) {
    if cx.machine.trace.capacity() == 0 {
        (
            "The execution trace is turned off (trace capacity 0).",
            "Raise the trace capacity in the settings to see the pipeline.",
        )
    } else if cx.machine.program.is_none() {
        (
            "Assemble the program (F3) to see the pipeline.",
            "Then step through it (F7) to see instructions flow through the pipeline.",
        )
    } else {
        (
            "Step through a program to see instructions flow through the pipeline.",
            "F7 executes one instruction; F5 runs. Each executed instruction appears as a row here.",
        )
    }
}

/// Simulate the newest part of the execution (`records`, oldest first) and
/// return it with the number of older instructions it leaves out.
///
/// Cycle numbers are based on sequence numbers, which do not change when old
/// records drop out of the trace: the oldest record, instruction #n, is
/// fetched in cycle n + 1 (as in an ideal pipeline), so the numbers keep
/// advancing as you step instead of starting again at 1 once the trace is full.
fn simulate_window(records: &[ExecRecord], config: &PipelineConfig) -> (PipelineTimeline, u64) {
    let skipped = records.first().map_or(0, |r| r.seq);
    (pipeline::simulate_from(records, config, skipped + 1), skipped)
}

/// The model options: forwarding and branch stage from the settings; delay
/// slots as the trace was actually executed (the machine setting is just the
/// fallback for a trace without a branch).
fn pipeline_config(settings: &PipelineSettings, records: &[ExecRecord], delay_slot_setting: bool) -> PipelineConfig {
    PipelineConfig {
        forwarding: settings.forwarding,
        branch_in_id: settings.branch_in_id,
        delay_slots: pipeline::infer_delay_slots(records).unwrap_or(delay_slot_setting),
    }
}

/// The toolbar of the wide layout.
fn toolbar(ui: &mut egui::Ui, s: &mut PipelineSettings, view: &mut ViewState, delay_slots: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.checkbox(&mut s.forwarding, "Forwarding").on_hover_text(FORWARDING_TIP);
        ui.separator();
        ui.label("Branches resolve in").on_hover_text(BRANCH_TIP);
        ui.selectable_value(&mut s.branch_in_id, true, "ID").on_hover_text(BRANCH_ID_TIP);
        ui.selectable_value(&mut s.branch_in_id, false, "EX").on_hover_text(BRANCH_EX_TIP);
        ui.separator();
        ui.label("Rows");
        ui.add(egui::DragValue::new(&mut s.rows).range(1..=MAX_ROWS).speed(0.25)).on_hover_text(ROWS_TIP);
        ui.separator();
        let ds = if delay_slots { "Delay slots: on" } else { "Delay slots: off" };
        ui.weak(ds).on_hover_text(DELAY_SLOTS_TIP);
        ui.separator();
        ui.toggle_value(&mut view.show_legend, "Legend").on_hover_text("Show what the cells, colours and arrows mean.");
        ui.weak("(?)").on_hover_text(ABOUT);
    });
}

/// Everything beside / below the diagram.
fn details_view(ui: &mut egui::Ui, labeler: &Labeler, view: &mut ViewState, start: usize, span: (u64, u64)) {
    details::snapshot(ui, labeler, view, span);
    ui.separator();
    details::hazard_list(ui, labeler.timeline, start, view);
    ui.separator();
    details::about(ui, &labeler.timeline.config);
}

/// The instruction-column text of one diagram row.
fn row_label(t: &PipelineTimeline, row: RowRef, labeler: &Labeler) -> RowLabel {
    match row {
        RowRef::Entry(i) => {
            let e = &t.entries[i];
            let suffix = if e.exception.is_some() {
                Some("exception")
            } else if e.in_delay_slot {
                Some("delay slot")
            } else {
                None
            };
            RowLabel {
                text: labeler.entry(i),
                suffix,
                tone: if e.exception.is_some() { text::Tone::Error } else { text::Tone::Normal },
                newest: i + 1 == t.len(),
                struck: false,
            }
        }
        RowRef::Squashed { owner, slot } => RowLabel {
            text: labeler.squashed(owner, slot),
            suffix: Some("squashed"),
            tone: text::Tone::Muted,
            newest: false,
            struck: true,
        },
    }
}

/// Centred, muted explanatory text for when there is nothing to draw.
fn empty_state(ui: &mut egui::Ui, title: &str, detail: &str) {
    let p = palette(ui);
    ui.add_space((ui.available_height() * 0.3).min(120.0));
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new(title).color(p.muted)).on_hover_text(ABOUT);
        ui.add_space(4.0);
        ui.label(egui::RichText::new(detail).small().color(p.muted));
    });
}

/// Dock hooks (PLAN §3 C18).
impl PipelinePanel {
    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// `Pop out ⤢` at the right of the tab bar.
    pub fn tab_bar_accessory(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        if compact::accent_link(ui, compact::POP_OUT, "Show the Pipeline tab in its own window").clicked() {
            cx.act(Action::PopOut(Tab::Pipeline));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::isa::{Fields, Op, encode};

    fn rec(seq: u64, op: Op, taken: bool, in_delay_slot: bool) -> ExecRecord {
        let pc = 0x0040_0000 + 4 * seq as u32;
        ExecRecord {
            seq,
            pc,
            word: encode(op, &Fields::default()),
            op: Some(op),
            mem: None,
            taken,
            next_pc: pc + 4,
            in_delay_slot,
            exception: None,
        }
    }

    #[test]
    fn config_prefers_how_the_trace_ran() {
        let s = PipelineSettings { forwarding: false, branch_in_id: false, rows: 16 };
        let with_ds = [rec(0, Op::Beq, true, false), rec(1, Op::Sll, false, true)];
        let c = pipeline_config(&s, &with_ds, false);
        assert_eq!(c, PipelineConfig { forwarding: false, branch_in_id: false, delay_slots: true });
        let without = [rec(0, Op::Beq, true, false), rec(1, Op::Sll, false, false)];
        assert!(!pipeline_config(&s, &without, true).delay_slots);
        // No branch in the trace: fall back to the machine setting.
        assert!(pipeline_config(&s, &[rec(0, Op::Sll, false, false)], true).delay_slots);
    }

    #[test]
    fn delay_slot_tip_names_the_real_controls() {
        // The settings window has no "Machine" section, and changing the
        // setting reassembles the program immediately (no Reset needed).
        assert!(!DELAY_SLOTS_TIP.contains("Settings > Machine"));
        assert!(!DELAY_SLOTS_TIP.contains("after Reset"));
        for needle in ["Delay slots toggle", "toolbar", "Execution section", "reassembled and reset right away"] {
            assert!(DELAY_SLOTS_TIP.contains(needle), "{needle}");
        }
    }

    #[test]
    fn cache_key_tracks_trace_contents_and_options() {
        let s = PipelineSettings::default();
        let mut trace = Trace::new(8);
        let empty = CacheKey::new(&trace, &s, false);
        trace.push(rec(0, Op::Sll, false, false));
        let one = CacheKey::new(&trace, &s, false);
        assert_ne!(empty, one);
        assert_eq!(one, CacheKey::new(&trace, &s, false));
        // Step back and execute something different with the same sequence number.
        trace.pop();
        trace.push(rec(0, Op::Beq, true, false));
        assert_ne!(one, CacheKey::new(&trace, &s, false));
        let other = PipelineSettings { forwarding: !s.forwarding, ..s };
        assert_ne!(CacheKey::new(&trace, &s, false), CacheKey::new(&trace, &other, false));
        assert_ne!(CacheKey::new(&trace, &s, false), CacheKey::new(&trace, &s, true));
    }

    /// All text painted in a frame.
    fn painted_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
        fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
            match shape {
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                _ => {}
            }
        }
        let mut out = Vec::new();
        shapes.iter().for_each(|c| walk(&c.shape, &mut out));
        out
    }

    /// Render the panel for a few frames without a window and return the
    /// text painted in the last one.
    fn render(machine: &mut mips_core::Machine, settings: &mut crate::settings::Settings, width: f32) -> Vec<String> {
        let mut doc = crate::document::Document::new(String::new(), None);
        let mut log = crate::panels::MessageLog::default();
        let run = crate::panels::RunInfo::default();
        let mut nav = crate::panels::Nav::default();
        let mut actions = Vec::new();
        let ui_state = crate::commands::UiState::default();
        let run_view = crate::run_state::RunView::default();
        let book = crate::breakpoint_list::BreakpointBook::default();
        let mut chrome = crate::panels::Chrome::default();
        let mut panel = PipelinePanel::new();
        let ctx = egui::Context::default();
        let mut texts = Vec::new();
        for frame in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 800.0))),
                time: Some(frame as f64 * 0.1),
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let mut cx = PanelCtx {
                    machine: &mut *machine,
                    doc: &mut doc,
                    settings: &mut *settings,
                    log: &mut log,
                    run: &run,
                    nav: &mut nav,
                    actions: &mut actions,
                    stage: crate::workbench::Stage::Run,
                    mode: crate::workbench::LayoutMode::Wide,
                    ui: &ui_state,
                    run_view: &run_view,
                    breakpoints: &book,
                    chrome: &mut chrome,
                };
                panel.ui(ui, &mut cx);
            });
            // No renderer: discard the font texture uploads.
            out.textures_delta.clear();
            texts = painted_texts(&out.shapes);
        }
        texts
    }

    #[test]
    fn panel_renders_without_a_window() {
        use mips_core::{Machine, MachineConfig};
        let mut machine = Machine::new(MachineConfig::default());
        let mut settings = crate::settings::Settings::default();

        // Nothing loaded: an explanatory empty state.
        let texts = render(&mut machine, &mut settings, 1200.0);
        assert!(texts.iter().any(|t| t.contains("Assemble the program (F3)")), "{texts:?}");

        // lw $t0, 0($sp); add $t1, $t0, $t2; beq taken; addi at the target.
        let base = 0x0040_0000;
        let mk = |seq: u64, pc: u32, op: Op, f: Fields, taken: bool, next_pc: u32| ExecRecord {
            seq,
            pc,
            word: encode(op, &f),
            op: Some(op),
            mem: None,
            taken,
            next_pc,
            in_delay_slot: false,
            exception: None,
        };
        machine.trace.push(mk(0, base, Op::Lw, Fields { rt: 8, rs: 29, ..Default::default() }, false, base + 4));
        machine.trace.push(mk(
            1,
            base + 4,
            Op::Add,
            Fields { rd: 9, rs: 8, rt: 10, ..Default::default() },
            false,
            base + 8,
        ));
        machine.trace.push(mk(2, base + 8, Op::Beq, Fields { imm: 4, ..Default::default() }, true, base + 0x1c));
        machine.trace.push(mk(
            3,
            base + 0x1c,
            Op::Addi,
            Fields { rt: 11, rs: 9, imm: 1, ..Default::default() },
            false,
            base + 0x20,
        ));
        // Wide: the side-by-side layout; docked (700): the compact grid of RC §7.2,
        // whose cells read ** and ×, with the hazard sentence and the window line.
        let wide = ["IF", "MEM", "WB", "stall", "Cycle", "load-use", "lw $t0, 0($sp)", "squashed", "Forwarding"];
        let docked =
            ["IF", "MEM", "WB", "**", "×", "stalls", "Cycles", "flush", "lw $t0, 0($sp)", "(squashed)", "Forwarding"];
        for (width, needles) in [(1400.0, &wide[..]), (700.0, &docked[..])] {
            let texts = render(&mut machine, &mut settings, width);
            for needle in needles {
                assert!(texts.iter().any(|t| t.contains(needle)), "'{needle}' missing at width {width}: {texts:?}");
            }
            assert!(!texts.iter().any(|t| t.contains("Double use") || t.contains("clash")), "{texts:?}");
        }

        // A long trace with the maximum number of rows stays well-formed.
        machine.trace.set_capacity(10_000);
        for seq in 4..6000u64 {
            let pc = base + 0x20 + 4 * (seq as u32 % 64);
            machine.trace.push(mk(
                seq,
                pc,
                Op::Addi,
                Fields { rt: 8 + (seq % 4) as u32, rs: 8, imm: 1, ..Default::default() },
                false,
                pc + 4,
            ));
        }
        settings.pipeline.rows = MAX_ROWS;
        let texts = render(&mut machine, &mut settings, 1400.0);
        let notice = "Older instructions dropped: #0-#1903 are not in this timeline; cycle 1905 = fetch of #1904";
        assert!(texts.iter().any(|t| t == notice), "{texts:?}");
    }

    #[test]
    fn window_is_numbered_from_its_oldest_sequence_number() {
        let recs: Vec<ExecRecord> = (88..92).map(|seq| rec(seq, Op::Sll, false, false)).collect();
        let (t, skipped) = simulate_window(&recs, &PipelineConfig::default());
        assert_eq!(skipped, 88);
        assert_eq!(t.entries[0].first_cycle(), 89);
        assert_eq!(t.newest_known_cycle(), Some(92));
        assert_eq!(t.totals.cycles, 8);
        let (t, skipped) = simulate_window(&recs[..0], &PipelineConfig::default());
        assert_eq!((t.len(), skipped), (0, 0));
        let from_start: Vec<ExecRecord> = (0..2).map(|seq| rec(seq, Op::Sll, false, false)).collect();
        assert_eq!(simulate_window(&from_start, &PipelineConfig::default()).0.entries[0].first_cycle(), 1);
    }

    #[test]
    fn full_trace_keeps_cycle_numbers_advancing_and_says_so() {
        use mips_core::{Machine, MachineConfig};
        // A trace ring buffer of 8 records after 20 executed instructions.
        let mut machine = Machine::new(MachineConfig { trace_capacity: 8, ..MachineConfig::default() });
        let mut settings = crate::settings::Settings::default();
        let push = |m: &mut Machine, seq: u64| m.trace.push(rec(seq, Op::Sll, false, false));
        for seq in 0..20 {
            push(&mut machine, seq);
        }
        let texts = render(&mut machine, &mut settings, 1400.0);
        let has = |texts: &[String], s: &str| texts.iter().any(|t| t == s);
        assert!(has(&texts, "Cycle 20"), "{texts:?}");
        assert!(has(&texts, "Older instructions dropped: #0-#11 are not in this timeline; cycle 13 = fetch of #12"));
        // One more step: the newest cycle advances instead of staying put.
        push(&mut machine, 20);
        let texts = render(&mut machine, &mut settings, 1400.0);
        assert!(has(&texts, "Cycle 21"), "{texts:?}");
        assert!(has(&texts, "Older instructions dropped: #0-#12 are not in this timeline; cycle 14 = fetch of #13"));
    }

    #[test]
    fn row_labels_mark_newest_delay_slots_and_squashed() {
        let recs = [rec(0, Op::Beq, true, false), rec(1, Op::Addi, false, true)];
        let mut recs = recs.to_vec();
        recs[0].next_pc = recs[1].pc;
        let t = pipeline::simulate(&recs, &PipelineConfig { forwarding: true, branch_in_id: false, delay_slots: true });
        let labeler = Labeler { timeline: &t, program: None, reg_names: true };
        let rows = diagram::build_rows(&t, 0);
        let labels: Vec<RowLabel> = rows.iter().map(|&r| row_label(&t, r, &labeler)).collect();
        assert_eq!(labels.len(), 3, "{rows:?}");
        assert_eq!(labels[0].text, "beq $zero, $zero, 0x00400004");
        assert!(!labels[0].newest);
        assert_eq!(labels[1].suffix, Some("delay slot"));
        assert!(labels[1].newest);
        assert!(labels[2].struck);
        assert_eq!(labels[2].suffix, Some("squashed"));
        assert_eq!(labels[2].text, "(nothing at 0x00400008)");
    }
}
