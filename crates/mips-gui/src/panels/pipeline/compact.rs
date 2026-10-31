//! The docked Pipeline layout (RC §7.2), used below
//! `SIDE_BY_SIDE_MIN_WIDTH`: the options row, the older-rows notice, a
//! 10-column grid with stage tokens and a cycle pager, the hazard sentence,
//! the stats row, the window line, the CPI foot and the dropped-trace strip,
//! with the snapshot, the hazard list and the model explanation collapsed
//! below. Also the strip under the tab bar and the `Pop out ⤢` link, shared
//! with the Inspector.

use super::details::{self, ViewState};
use super::diagram::{self, DiagramEvent, RowLabel, RowRef};
use super::text::{self as ptext, Tone};
use crate::run_loop::group_thousands;
use crate::settings::PipelineSettings;
use crate::theme::{Palette, PipeStage, palette};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{Role, TypeRole, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CursorIcon, FontId, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2,
};
use mips_core::pipeline::{CellKind, PipelineTimeline, Stage, Totals, WindowStats};

/// The number of cycle columns on a page.
pub const PAGE_COLS: u64 = 10;
/// Narrowest cycle column (board px).
const MIN_COL_PX: f32 = 26.0;
/// The label column (board px, mono text; 124 with the compact row height).
const LABEL_PX: f32 = 124.0;
/// The Rows setting the box is not tinted for.
pub const DEFAULT_ROWS: usize = 16;

/// The `Pop out ⤢` link of the Pipeline and Inspector tab bars.
pub const POP_OUT: &str = "Pop out ⤢";

/// Grid state that survives between frames.
#[derive(Clone, Debug, Default)]
pub struct GridState {
    /// Last cycle of the shown page; `None` follows the newest cycle.
    pub page_end: Option<u64>,
    /// Rows scrolled up from the newest (0 = the newest row is at the bottom).
    pub from_bottom: usize,
    /// Wheel and drag distance not yet turned into whole rows / columns.
    pub scroll_acc: Pos2,
    /// Bring this instruction (sequence number) into view on the next frame.
    pub reveal_seq: Option<u64>,
}

/// Lay out runs on one line cut to `width`.
fn one_line(ui: &Ui, runs: &[(&str, TextFormat)], width: f32) -> GlyphText {
    let mut wrap = TextWrapping::truncate_at_width(width.max(1.0));
    wrap.max_rows = 1;
    text::layout_glyphs(ui.ctx(), runs, wrap)
}

/// A role's format in another weight.
fn fmt(ui: &Ui, role: TypeRole, weight: Weight, color: Color32) -> TextFormat {
    text::format_with(text::font_weighted(ui, role, weight), role, color)
}

/// A role's format at another board size (same family and weight).
fn fmt_px(ui: &Ui, role: TypeRole, weight: Weight, px: f32, color: Color32) -> TextFormat {
    let font = text::font_weighted(ui, role, weight);
    let size = font.size * px / text::spec(role).mock_px;
    text::format_with(FontId::new(size, font.family), role, color)
}

/// The strip under the tab bar (RC §6): pad 4/12, Caption, cut with `…`, a
/// 1 px rule below. Allocates its row and returns it.
pub fn top_strip(ui: &mut Ui, role: Role, line: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let c = role.colors(&p);
    let ink = if role == Role::Neutral { p.muted } else { c.ink };
    let pad = vec2(12.0 * s, 4.0 * s);
    let width = ui.available_width();
    let laid = one_line(ui, &[(line, text::format(ui, TypeRole::Caption, ink))], width - 2.0 * pad.x);
    let line_h = text::row_height(ui, TypeRole::Caption);
    let (rect, response) = ui.allocate_exact_size(vec2(width, line_h + 2.0 * pad.y + 1.0), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, c.bg);
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, c.line));
    laid.paint(&painter, pos2(rect.left() + pad.x, rect.top() + pad.y + (line_h - laid.size().y) / 2.0), ink);
    if laid.galley.elided { response.on_hover_text(line) } else { response }
}

/// An accent link in the Sans 500 12 tab-bar style (`Pop out ⤢`).
pub fn accent_link(ui: &mut Ui, label: &str, tip: &str) -> Response {
    text_link(ui, label, Weight::Medium, tip)
}

/// An accent link in Sans 12 of `weight`: underlined on hover, pointing hand.
pub fn text_link(ui: &mut Ui, label: &str, weight: Weight, tip: &str) -> Response {
    let p = palette(ui);
    let laid = one_line(ui, &[(label, fmt(ui, TypeRole::Ui, weight, p.accent))], f32::INFINITY);
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::click());
    laid.paint(ui.painter(), rect.min - laid.galley.rect.min.to_vec2(), p.accent);
    if response.hovered() {
        ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, p.accent));
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip)
}

// ---------------------------------------------------------------- options row

/// A 12 px check box with a Micro label: 1 px `ink` border, checked = `ink`
/// fill with a painted ✓ in `on_accent`.
fn mini_check(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let side = 12.0 * s;
    let gap = 5.0 * s;
    let laid = one_line(ui, &[(label, text::format(ui, TypeRole::Micro, p.ink))], f32::INFINITY);
    let h = laid.size().y.max(side);
    let (rect, mut response) = ui.allocate_exact_size(vec2(side + gap + laid.size().x, h), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let boxed = Rect::from_min_size(pos2(rect.left(), rect.center().y - side / 2.0), vec2(side, side));
    let painter = ui.painter();
    if *value {
        painter.rect_filled(boxed, 0.0, p.ink);
        crate::wb::icons::paint(painter, boxed.shrink(side * 0.18), crate::wb::Icon::Check, p.on_accent);
    } else {
        painter.rect(boxed, 0.0, p.input_bg, Stroke::new(1.0, p.ink), StrokeKind::Inside);
    }
    laid.paint(painter, pos2(boxed.right() + gap, rect.center().y - laid.size().y / 2.0), p.ink);
    crate::wb::focus::ring_part(ui, &response, boxed);
    response
}

/// Joined `ID | EX` segments: 1 px `ink` borders, pad 1/7, the active one
/// `ink` filled with `on_accent` text.
fn mini_segments(ui: &mut Ui, branch_in_id: &mut bool) -> [Response; 2] {
    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = vec2(7.0, 1.0) * s;
    let labels = [("ID", true), ("EX", false)];
    let laid: Vec<GlyphText> = labels
        .iter()
        .map(|(l, _)| one_line(ui, &[(l, text::format(ui, TypeRole::Micro, Color32::PLACEHOLDER))], f32::INFINITY))
        .collect();
    let h = laid.iter().map(|l| l.size().y).fold(0.0, f32::max) + 2.0 * pad.y + 2.0;
    let widths: Vec<f32> = laid.iter().map(|l| l.size().x + 2.0 * pad.x + 1.0).collect();
    let (rect, _) = ui.allocate_exact_size(vec2(widths.iter().sum::<f32>() + 1.0, h), Sense::hover());
    let mut x = rect.left();
    let out: Vec<Response> = labels
        .iter()
        .zip(&laid)
        .zip(&widths)
        .enumerate()
        .map(|(i, (((_, value), laid), w))| {
            let seg = Rect::from_min_size(pos2(x, rect.top()), vec2(w + 1.0, h));
            x += w;
            let response = ui.interact(seg, ui.id().with(("pipe-branch-seg", i)), Sense::click());
            let on = *branch_in_id == *value;
            let (bg, fg) = if on {
                (p.ink, p.on_accent)
            } else if response.hovered() {
                (p.raised, p.ink)
            } else {
                (p.panel, p.ink)
            };
            ui.painter().rect_filled(seg.shrink(0.5), 0.0, bg);
            ui.painter().rect_stroke(seg, 0.0, Stroke::new(1.0, p.ink), StrokeKind::Inside);
            laid.paint(ui.painter(), seg.center() - laid.size() / 2.0, fg);
            if response.clicked() {
                *branch_in_id = *value;
            }
            response
        })
        .collect();
    [out[0].clone(), out[1].clone()]
}

/// The Rows box: a mono DragValue with a 1 px `ink` border, `hi_bg` when
/// the value is not the default 16.
fn rows_box(ui: &mut Ui, rows: &mut usize, max: usize) -> Response {
    let p = palette(ui);
    let tinted = *rows != DEFAULT_ROWS;
    let (fill, ink) = match (tinted, p.is_phosphor()) {
        (true, true) => (p.hi_bg, p.hi_ink),
        (true, false) => (p.hi_bg, p.ink),
        (false, _) => (p.input_bg, p.ink),
    };
    ui.scope(|ui| {
        let mut v = ui.visuals().clone();
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::new(1.0, p.ink);
            w.fg_stroke = Stroke::new(1.0, ink);
            w.corner_radius = egui::CornerRadius::ZERO;
            w.expansion = 0.0;
        }
        v.override_text_color = Some(ink);
        *ui.visuals_mut() = v;
        let s = metrics(ui).s;
        ui.spacing_mut().button_padding = vec2(6.0, 1.0) * s;
        ui.spacing_mut().interact_size.y = 0.0;
        let font = text::font(ui, TypeRole::MonoSmall);
        ui.style_mut().override_font_id = Some(FontId::new(font.size * 11.0 / 11.5, font.family));
        ui.add(egui::DragValue::new(rows).range(1..=max).speed(0.25))
    })
    .inner
}

/// The options row (RC §7.2 item 1). Returns the response of the `Legend` toggle.
pub fn options_row(ui: &mut Ui, s: &mut PipelineSettings, view: &mut ViewState, delay_slots: bool, max_rows: usize) {
    let p = palette(ui);
    let k = metrics(ui).s;
    let mut wrapped = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0 * k;
        mini_check(ui, &mut s.forwarding, "Forwarding").on_hover_text(super::FORWARDING_TIP);
        let lead = one_line(ui, &[("Branches resolve in", text::format(ui, TypeRole::Micro, p.ink))], f32::INFINITY);
        let (r, resp) = ui.allocate_exact_size(lead.size(), Sense::hover());
        lead.paint(ui.painter(), r.min, p.ink);
        resp.on_hover_text(super::BRANCH_TIP);
        let [id, ex] = mini_segments(ui, &mut s.branch_in_id);
        id.on_hover_text(super::BRANCH_ID_TIP);
        ex.on_hover_text(super::BRANCH_EX_TIP);
        let rows = one_line(ui, &[("Rows", text::format(ui, TypeRole::Micro, p.ink))], f32::INFINITY);
        let (r, _) = ui.allocate_exact_size(rows.size(), Sense::hover());
        rows.paint(ui.painter(), r.min, p.ink);
        rows_box(ui, &mut s.rows, max_rows).on_hover_text(super::ROWS_TIP);
        // Legend and (?) go to a row of their own when they no longer fit
        // (a 380 px dock, 24 pt text) instead of covering Rows.
        if ui.available_width() < right_w(ui) {
            wrapped = true;
            return;
        }
        right_side(ui, view, delay_slots);
    });
    if wrapped {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0 * k;
            right_side(ui, view, delay_slots);
        });
    }
}

/// The width the Legend toggle and (?) take with their gaps.
fn right_w(ui: &Ui) -> f32 {
    legend_size(ui).x + measure(ui, "(?)").x + 3.0 * ui.spacing().item_spacing.x
}

/// The right of the options row: the delay-slot indicator (cut with `…` or
/// left out when narrow), then `Legend` and `(?)` at the right end.
fn right_side(ui: &mut Ui, view: &mut ViewState, delay_slots: bool) {
    let p = palette(ui);
    let k = metrics(ui).s;
    let ds = if delay_slots { "Delay slots: on" } else { "Delay slots: off" };
    let room = ui.available_width() - right_w(ui);
    if room >= 24.0 * k {
        let laid = one_line(ui, &[(ds, text::format(ui, TypeRole::Micro, p.muted))], room);
        let (r, resp) = ui.allocate_exact_size(laid.size(), Sense::hover());
        laid.paint(ui.painter(), r.min, p.muted);
        if laid.galley.elided {
            resp.on_hover_text(format!(
                "{ds}

{}",
                super::DELAY_SLOTS_TIP
            ));
        } else {
            resp.on_hover_text(super::DELAY_SLOTS_TIP);
        }
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 6.0 * k;
        let q = one_line(ui, &[("(?)", text::format(ui, TypeRole::Micro, p.muted))], f32::INFINITY);
        let (r, resp) = ui.allocate_exact_size(q.size(), Sense::hover());
        q.paint(ui.painter(), r.min, p.muted);
        resp.on_hover_text(super::ABOUT);
        legend_toggle(ui, &mut view.show_legend).on_hover_text("Show what the cells, colours and marks mean.");
    });
}

/// The size of a Micro text on one line.
fn measure(ui: &Ui, label: &str) -> egui::Vec2 {
    one_line(ui, &[(label, text::format(ui, TypeRole::Micro, Color32::PLACEHOLDER))], f32::INFINITY).size()
}

/// The size of the `Legend` toggle.
fn legend_size(ui: &Ui) -> egui::Vec2 {
    let pad = vec2(7.0, 1.0) * metrics(ui).s;
    measure(ui, "Legend") + 2.0 * pad + vec2(2.0, 2.0)
}

/// `Legend`: a toggle with a 1 px `border` box, `raised` while on.
fn legend_toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let p = palette(ui);
    let laid = one_line(ui, &[("Legend", text::format(ui, TypeRole::Micro, p.ink))], f32::INFINITY);
    let size = legend_size(ui);
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let fill = if *on {
        p.raised
    } else if response.hovered() {
        p.field
    } else {
        p.panel
    };
    ui.painter().rect(rect, 0.0, fill, Stroke::new(1.0, if *on { p.ink } else { p.border }), StrokeKind::Inside);
    laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, p.ink);
    crate::wb::focus::ring_part(ui, &response, rect);
    response
}

// ---------------------------------------------------------------- pure helpers

/// The shown page of `cols` cycle columns over `span`: its first cycle and
/// whether ◀ and ▶ can page further. The default page ends at the newest cycle.
pub fn page_window(span: (u64, u64), cols: u64, page_end: Option<u64>) -> (u64, bool, bool) {
    let cols = cols.max(1);
    let len = span.1.saturating_sub(span.0) + 1;
    if len <= cols {
        return (span.0, false, false);
    }
    let end = page_end.unwrap_or(span.1).clamp(span.0 + cols - 1, span.1);
    let first = end + 1 - cols;
    (first, first > span.0, end < span.1)
}

/// The cycle header labels: every number, or only the first and the last
/// as `…{last 3 digits}` when the numbers do not fit their columns.
pub fn header_labels(first: u64, cols: u64, fits: bool) -> Vec<String> {
    (0..cols)
        .map(|i| {
            let c = first + i;
            if fits {
                c.to_string()
            } else if i == 0 || i + 1 == cols {
                format!("…{:03}", c % 1000)
            } else {
                String::new()
            }
        })
        .collect()
}

/// `▲ {k} older rows above (Rows = {rows}) — scroll up`
pub fn older_rows_notice(hidden: usize, rows: usize) -> String {
    let what = if hidden == 1 { "row" } else { "rows" };
    format!("▲ {hidden} older {what} above (Rows = {rows}) — scroll up")
}

/// `CPI leaves out the 4 fill cycles: ({cycles} - 4) / {instructions} = {steady} · with them {cpi}`
pub fn cpi_foot(t: &Totals) -> String {
    format!(
        "CPI leaves out the 4 fill cycles: ({} - 4) / {} = {:.2} · with them {:.2}",
        t.cycles, t.instructions, t.steady_cpi, t.cpi
    )
}

/// `showing {n} instr, cycles {a}-{b}: {s} stalls, {f} flushed` (verbatim, D34).
pub fn window_line(w: &WindowStats) -> String {
    format!(
        "showing {} instr, cycles {}-{}: {} stalls, {} flushed",
        w.instructions, w.first_cycle, w.last_cycle, w.stalls, w.squashed
    )
}

/// The colour of a stats value (RC §7.2 item 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatTone {
    Ink,
    Ok,
    Warn,
    Error,
    Accent,
    Muted,
}

impl StatTone {
    pub fn color(self, p: &Palette) -> Color32 {
        match self {
            StatTone::Ink => p.ink,
            StatTone::Ok => p.ok,
            StatTone::Warn => p.warn,
            StatTone::Error => p.error,
            StatTone::Accent => p.accent,
            StatTone::Muted => p.muted,
        }
    }
}

/// One stat of the stats row: label, value, tone and tooltip.
#[derive(Clone, Debug, PartialEq)]
pub struct Stat {
    pub label: &'static str,
    pub value: String,
    pub tone: StatTone,
    pub tip: String,
}

/// The stats row: `Instructions` `Cycles` `CPI` `Stalls` `Flushed` `Forwarded`.
pub fn stats(t: &Totals) -> Vec<Stat> {
    let count = |n: u64| group_thousands(n);
    let st = |label, value, tone, tip: &str| Stat { label, value, tone, tip: tip.to_string() };
    vec![
        st("Instructions", count(t.instructions), StatTone::Ink, details::INSTRUCTIONS_TIP),
        st("Cycles", count(t.cycles), StatTone::Ink, details::CYCLES_TIP),
        Stat {
            label: "CPI",
            value: format!("{:.2}", t.steady_cpi),
            tone: if t.steady_cpi > 1.0005 { StatTone::Warn } else { StatTone::Ok },
            tip: details::cpi_tip(t.cpi),
        },
        st("Stalls", count(t.stalls), if t.stalls > 0 { StatTone::Warn } else { StatTone::Ink }, details::STALLS_TIP),
        st(
            "Flushed",
            count(t.squashed),
            if t.squashed > 0 { StatTone::Error } else { StatTone::Ink },
            details::FLUSHED_TIP,
        ),
        st(
            "Forwarded",
            count(t.forwards),
            if t.forwards > 0 { StatTone::Accent } else { StatTone::Muted },
            details::FORWARDED_TIP,
        ),
    ]
}

/// The stage token of a pipeline stage.
pub fn pipe_stage(s: Stage) -> PipeStage {
    match s {
        Stage::If => PipeStage::If,
        Stage::Id => PipeStage::Id,
        Stage::Ex => PipeStage::Ex,
        Stage::Mem => PipeStage::Mem,
        Stage::Wb => PipeStage::Wb,
    }
}

/// What one grid cell shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridCell {
    Stage(Stage),
    /// The stage that raised an exception.
    Exception(Stage),
    /// `**`: a stall (bubble) or waiting behind one.
    Stall,
    /// `×`: squashed, or cancelled by an exception.
    Squash,
}

impl GridCell {
    /// The text in the cell.
    pub fn text(self) -> &'static str {
        match self {
            GridCell::Stage(s) | GridCell::Exception(s) => s.label(),
            GridCell::Stall => "**",
            GridCell::Squash => "×",
        }
    }

    /// Fill and text colour.
    pub fn colors(self, p: &Palette) -> (Color32, Color32) {
        match self {
            GridCell::Stage(s) => p.stage(pipe_stage(s)),
            GridCell::Exception(_) => (p.error_bg, p.error),
            GridCell::Stall => p.stage(PipeStage::Stall),
            GridCell::Squash => p.stage(PipeStage::Flushed),
        }
    }
}

/// The cell of `row` in `cycle`, if the row occupies it.
pub fn grid_cell(t: &PipelineTimeline, row: RowRef, cycle: u64) -> Option<GridCell> {
    match row {
        RowRef::Entry(i) => {
            let e = t.entries.get(i)?;
            Some(match e.cell_at(cycle)? {
                CellKind::Stage(s) if e.exception.is_some_and(|x| x.stage == s) => GridCell::Exception(s),
                CellKind::Stage(s) => GridCell::Stage(s),
                CellKind::Stall { .. } => GridCell::Stall,
                CellKind::Flushed(_) => GridCell::Squash,
            })
        }
        RowRef::Squashed { owner, slot } => {
            t.entries.get(owner)?.squashed.get(slot)?.stage_at(cycle)?;
            Some(GridCell::Squash)
        }
    }
}

/// The text of a row's label column: the instruction with its suffix, or
/// `(squashed)`.
pub fn label_text(label: &RowLabel) -> String {
    if label.struck {
        return "(squashed)".to_string();
    }
    match label.suffix {
        Some(suffix) => format!("{}  ({suffix})", label.text),
        None => label.text.clone(),
    }
}

// ---------------------------------------------------------------- the body

/// What the compact body draws.
pub struct BodyInput<'a> {
    pub timeline: &'a PipelineTimeline,
    /// Every displayed row (the newest `Rows` instructions and their squashed fetches).
    pub rows: &'a [RowRef],
    pub labels: &'a [RowLabel],
    /// The first displayed entry (index into the timeline).
    pub start: usize,
    /// The span of the displayed rows.
    pub span: (u64, u64),
    /// Executed instructions older than the timeline.
    pub skipped: u64,
    /// The Rows setting.
    pub rows_setting: usize,
    /// Height of the viewport the main section fills (the bottom lines sit at its bottom).
    pub viewport_h: f32,
}

/// Measured grid geometry for one frame.
struct Geo {
    label_w: f32,
    col_w: f32,
    gap: f32,
    row_h: f32,
    cols: u64,
}

impl Geo {
    fn pitch(&self) -> f32 {
        self.row_h + self.gap
    }

    /// The x of column `i`'s left edge, relative to the grid's left.
    fn col_x(&self, i: u64) -> f32 {
        self.label_w + self.gap + i as f32 * (self.col_w + self.gap)
    }
}

fn geometry(ui: &Ui, width: f32) -> Geo {
    let s = metrics(ui).s;
    let gap = 2.0 * s;
    let label_w = crate::wb::metrics::text_w(ui, LABEL_PX, true).min(width * 0.45);
    let font = text::font(ui, TypeRole::Grid);
    let row_h = ui.ctx().fonts_mut(|f| f.row_height(&font)) + 2.0 * s;
    let room = (width - label_w).max(0.0);
    let cols = ((room / (MIN_COL_PX * s + gap)).floor() as u64).clamp(1, PAGE_COLS);
    let col_w = ((room - gap * cols as f32) / cols as f32).max(1.0);
    Geo { label_w, col_w, gap, row_h, cols }
}

/// What a grid point is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hit {
    Header(u64),
    Label(usize),
    Cell(usize, u64),
    Prev,
    Next,
    Nothing,
}

/// Draw the compact body; returns the user's interactions with the grid.
pub fn body(ui: &mut Ui, input: &BodyInput, view: &mut ViewState, grid: &mut GridState) -> Vec<DiagramEvent> {
    let p = palette(ui);
    let s = metrics(ui).s;
    let t = input.timeline;
    let width = ui.available_width();
    let top = ui.cursor().top();
    let gap = 5.0 * s;
    let geo = geometry(ui, width);
    let total = input.rows.len();

    // ---- the bottom lines, measured first (they sit at the bottom of the viewport).
    let newest = view.cycle(t, input.span);
    let sentence_cycle = view.pinned_cycle.or_else(|| ptext::event_cycle(t, input.span.0, newest));
    let sentence = sentence_cycle.map(|c| ptext::hazard_sentence(t, c)).unwrap_or_default();
    let hazard = (!sentence.is_empty()).then(|| {
        text::layout_glyphs(
            ui.ctx(),
            &[(&sentence, text::format(ui, TypeRole::Caption, p.body))],
            TextWrapping::wrap_at_width(width.max(1.0)),
        )
    });
    let stats = stats(&t.totals);
    let window = pipeline_window(t, input.start);
    let window_text = window_line(&window);
    let window_laid =
        one_line(ui, &[(&window_text, fmt_px(ui, TypeRole::Micro, Weight::Regular, 11.0, p.muted))], width);
    let foot_text = cpi_foot(&t.totals);
    let foot_laid = one_line(ui, &[(&foot_text, text::format(ui, TypeRole::Micro, p.muted))], width);
    let dropped_text = (input.skipped > 0).then(|| details::dropped_notice(input.skipped));
    let strip_pad = vec2(8.0, 3.0) * s;
    let dropped_laid = dropped_text.as_ref().map(|d| {
        one_line(ui, &[(d, text::format(ui, TypeRole::Caption, p.warn))], width - 2.0 * strip_pad.x - 3.0 * s)
    });
    let stat_laid: Vec<GlyphText> = stats
        .iter()
        .map(|st| {
            let label = format!("{} ", st.label);
            one_line(
                ui,
                &[
                    (&label, text::format(ui, TypeRole::Caption, p.muted)),
                    (&st.value, fmt(ui, TypeRole::Caption, Weight::Bold, st.tone.color(&p))),
                ],
                f32::INFINITY,
            )
        })
        .collect();
    let stat_gap = 12.0 * s;
    let stat_rows = flow(&stat_laid.iter().map(|l| l.size().x).collect::<Vec<_>>(), stat_gap, width);
    let stat_h = stat_laid.first().map_or(0.0, |l| l.size().y) * stat_rows.iter().max().map_or(1, |r| r + 1) as f32;
    let mut bottom_h = stat_h + window_laid.size().y + foot_laid.size().y + 2.0 * gap;
    if let Some(h) = &hazard {
        bottom_h += h.size().y + gap;
    }
    if let Some(d) = &dropped_laid {
        bottom_h += d.size().y + 2.0 * strip_pad.y + gap;
    }

    // ---- grid rows: as many as fit above the bottom lines.
    let used_top = ui.cursor().top() - top;
    let header_h = geo.row_h;
    let budget = (input.viewport_h - used_top - bottom_h - gap).max(header_h + geo.pitch());
    let fit = |room: f32| (((room - header_h - geo.gap) / geo.pitch()).floor().max(1.0) as usize).min(total.max(1));
    let mut visible = fit(budget);
    if let Some(seq) = grid.reveal_seq.take()
        && let Some(r) = input.rows.iter().position(|row| matches!(*row, RowRef::Entry(i) if t.entries[i].seq == seq))
    {
        let first = total.saturating_sub(visible + grid.from_bottom);
        if r < first || r >= first + visible {
            grid.from_bottom = total.saturating_sub(r + visible).min(total.saturating_sub(visible));
        }
        let e = &t.entries[match input.rows[r] {
            RowRef::Entry(i) => i,
            RowRef::Squashed { owner, .. } => owner,
        }];
        let end = e.last_cycle().max(e.first_cycle() + geo.cols - 1);
        grid.page_end = (end < input.span.1).then_some(end);
    }
    grid.from_bottom = grid.from_bottom.min(total.saturating_sub(visible));
    let mut first_row = total.saturating_sub(visible + grid.from_bottom);
    let notice_h = text::row_height(ui, TypeRole::Micro) + gap;
    if first_row > 0 {
        visible = fit(budget - notice_h);
        grid.from_bottom = grid.from_bottom.min(total.saturating_sub(visible));
        first_row = total.saturating_sub(visible + grid.from_bottom);
        let line = older_rows_notice(first_row, input.rows_setting);
        let laid = one_line(ui, &[(&line, text::format(ui, TypeRole::Micro, p.muted))], width);
        let (r, resp) = ui.allocate_exact_size(vec2(width, laid.size().y), Sense::hover());
        laid.paint(ui.painter(), r.min, p.muted);
        resp.on_hover_text("Scroll the grid with the mouse wheel to see the older rows.");
        ui.add_space(gap);
    }

    // ---- the grid.
    let (page_first, can_prev, can_next) = page_window(input.span, geo.cols, grid.page_end);
    let grid_h = header_h + geo.gap + visible as f32 * geo.pitch() - geo.gap;
    let (rect, response) = ui.allocate_exact_size(vec2(width, grid_h), Sense::click_and_drag());
    let painter = ui.painter_at(rect.expand(1.0));
    let cell_font = text::font(ui, TypeRole::Grid);
    let head_fmt = fmt(ui, TypeRole::Grid, Weight::Regular, p.muted);
    // Header: `cycle`, the pager arrows, the cycle numbers.
    let cycle_word =
        one_line(ui, &[("cycle", fmt_px(ui, TypeRole::Micro, Weight::Regular, 10.5, p.muted))], geo.label_w);
    cycle_word.paint(&painter, pos2(rect.left(), rect.top() + (header_h - cycle_word.size().y) / 2.0), p.muted);
    let arrow_w = header_h;
    let next_rect = Rect::from_min_size(pos2(rect.left() + geo.label_w - arrow_w, rect.top()), vec2(arrow_w, header_h));
    let prev_rect = next_rect.translate(vec2(-arrow_w, 0.0));
    let paged = can_prev || can_next;
    if paged {
        for (r, icon, on) in
            [(prev_rect, crate::wb::Icon::Back, can_prev), (next_rect, crate::wb::Icon::Play, can_next)]
        {
            let side = header_h * 0.62;
            let color = if on { p.accent } else { p.disabled };
            crate::wb::icons::paint(&painter, Rect::from_center_size(r.center(), vec2(side, side)), icon, color);
        }
    }
    let widest = ui.ctx().fonts_mut(|f| {
        f.layout_no_wrap((page_first + geo.cols - 1).to_string(), head_fmt.font_id.clone(), p.muted).size().x
    });
    let labels = header_labels(page_first, geo.cols, widest + 2.0 <= geo.col_w);
    for (i, label) in labels.iter().enumerate() {
        if label.is_empty() {
            continue;
        }
        let c = page_first + i as u64;
        let color = if view.pinned_cycle == Some(c) { p.accent } else { p.muted };
        let laid = one_line(ui, &[(label.as_str(), head_fmt.clone())], geo.col_w + geo.gap);
        let x = rect.left() + geo.col_x(i as u64) + geo.col_w / 2.0 - laid.size().x / 2.0;
        laid.paint(&painter, pos2(x, rect.top() + (header_h - laid.size().y) / 2.0), color);
    }
    // Rows.
    let rows_top = rect.top() + header_h + geo.gap;
    for (k, r) in (first_row..(first_row + visible).min(total)).enumerate() {
        let y = rows_top + k as f32 * geo.pitch();
        let row = input.rows[r];
        if let Some(label) = input.labels.get(r) {
            paint_label(
                ui,
                &painter,
                Rect::from_min_size(pos2(rect.left(), y), vec2(geo.label_w - 4.0 * s, geo.row_h)),
                label,
                t,
                row,
                view,
                &p,
            );
        }
        for i in 0..geo.cols {
            let c = page_first + i;
            let Some(cell) = grid_cell(t, row, c) else { continue };
            let cell_rect = Rect::from_min_size(pos2(rect.left() + geo.col_x(i), y), vec2(geo.col_w, geo.row_h));
            let (bg, fg) = cell.colors(&p);
            painter.rect_filled(cell_rect, 0.0, bg);
            let laid = one_line(
                ui,
                &[(cell.text(), TextFormat { font_id: cell_font.clone(), color: fg, ..Default::default() })],
                geo.col_w,
            );
            laid.paint(&painter, cell_rect.center() - laid.size() / 2.0, fg);
        }
    }

    // ---- interaction.
    let mut events = Vec::new();
    let hit_at = |pos: Pos2| -> Hit {
        let x = pos.x - rect.left();
        let y = pos.y - rect.top();
        if y < 0.0 || x < 0.0 {
            return Hit::Nothing;
        }
        if y < header_h {
            if paged && prev_rect.contains(pos) {
                return Hit::Prev;
            }
            if paged && next_rect.contains(pos) {
                return Hit::Next;
            }
            if x < geo.label_w + geo.gap {
                return Hit::Nothing;
            }
            let i = ((x - geo.label_w - geo.gap) / (geo.col_w + geo.gap)).floor() as u64;
            return if i < geo.cols { Hit::Header(page_first + i) } else { Hit::Nothing };
        }
        let k = ((y - header_h - geo.gap) / geo.pitch()).floor();
        if k < 0.0 || k as usize >= visible || first_row + k as usize >= total {
            return Hit::Nothing;
        }
        let r = first_row + k as usize;
        if x < geo.label_w {
            return Hit::Label(r);
        }
        let i = ((x - geo.label_w - geo.gap) / (geo.col_w + geo.gap)).floor() as u64;
        if i < geo.cols { Hit::Cell(r, page_first + i) } else { Hit::Nothing }
    };
    let clicked = (response.clicked() || response.double_clicked())
        .then(|| response.interact_pointer_pos().map(hit_at))
        .flatten();
    match clicked {
        Some(Hit::Prev) => grid.page_end = Some(page_first.saturating_sub(1).max(input.span.0 + geo.cols - 1)),
        Some(Hit::Next) => {
            let end = page_first + 2 * geo.cols - 1;
            grid.page_end = (end < input.span.1).then_some(end);
        }
        Some(Hit::Header(c)) => events.push(DiagramEvent::SelectCycle(c)),
        Some(Hit::Cell(r, c)) => {
            events.push(DiagramEvent::SelectCycle(c));
            if let RowRef::Entry(i) = input.rows[r] {
                events.push(DiagramEvent::SelectRow(t.entries[i].seq));
            }
        }
        Some(Hit::Label(r)) => {
            let i = match input.rows[r] {
                RowRef::Entry(i) | RowRef::Squashed { owner: i, .. } => i,
            };
            if let Some(e) = t.entries.get(i) {
                if response.double_clicked() {
                    events.push(DiagramEvent::SelectRow(e.seq));
                    events.push(DiagramEvent::ShowInText(e.pc));
                } else {
                    events.push(DiagramEvent::ToggleRow(e.seq));
                }
            }
        }
        _ => {}
    }
    // Wheel scrolls the rows; a horizontal wheel or a drag pages through the cycles.
    if response.hovered() {
        let delta = ui.input(|i| i.smooth_scroll_delta);
        let rows_scroll = total > visible && delta.y != 0.0;
        if rows_scroll || delta.x != 0.0 {
            grid.scroll_acc += vec2(delta.x, if rows_scroll { delta.y } else { 0.0 });
            ui.ctx().input_mut(|i| {
                if rows_scroll {
                    i.smooth_scroll_delta.y = 0.0;
                }
                i.smooth_scroll_delta.x = 0.0;
            });
        }
    }
    if response.dragged() {
        grid.scroll_acc.x += response.drag_delta().x;
    }
    while grid.scroll_acc.y >= geo.pitch() {
        grid.scroll_acc.y -= geo.pitch();
        grid.from_bottom = (grid.from_bottom + 1).min(total.saturating_sub(visible));
    }
    while grid.scroll_acc.y <= -geo.pitch() {
        grid.scroll_acc.y += geo.pitch();
        grid.from_bottom = grid.from_bottom.saturating_sub(1);
    }
    let col_pitch = geo.col_w + geo.gap;
    while grid.scroll_acc.x >= col_pitch {
        grid.scroll_acc.x -= col_pitch;
        let end = page_first + geo.cols - 1;
        if end > input.span.0 + geo.cols - 1 {
            grid.page_end = Some(end - 1);
        }
    }
    while grid.scroll_acc.x <= -col_pitch {
        grid.scroll_acc.x += col_pitch;
        let end = page_first + geo.cols;
        grid.page_end = (end < input.span.1).then_some(end);
    }
    if let Some(pos) = response.hover_pos() {
        let tip = match hit_at(pos) {
            Hit::Prev => Some(format!("Earlier cycles (showing cycles {}–{})", page_first, page_first + geo.cols - 1)),
            Hit::Next => Some(format!("Later cycles (showing cycles {}–{})", page_first, page_first + geo.cols - 1)),
            Hit::Header(c) => Some(format!("Cycle {c}. Click to explain this cycle below the grid.")),
            Hit::Label(r) => diagram::label_tooltip(t, input.rows[r], &input.labels[r].text),
            Hit::Cell(r, c) => diagram::cell_tip(t, input.rows[r], c, &input.labels[r].text),
            Hit::Nothing => None,
        };
        if matches!(hit_at(pos), Hit::Prev | Hit::Next) {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if let Some(tip) = tip {
            let _ = response.on_hover_text_at_pointer(tip);
        }
    }

    // ---- the bottom lines, at the bottom of the viewport.
    let used = ui.cursor().top() - top;
    let room = input.viewport_h - used - bottom_h;
    if room > 0.0 {
        ui.add_space(room);
    } else {
        ui.add_space(gap);
    }
    if let Some(h) = &hazard {
        let (r, _) = ui.allocate_exact_size(vec2(width, h.size().y), Sense::hover());
        h.paint(ui.painter(), r.min, p.body);
        ui.add_space(gap);
    }
    // Stats row.
    let line_h = stat_laid.first().map_or(0.0, |l| l.size().y);
    let (stats_rect, _) = ui.allocate_exact_size(vec2(width, stat_h), Sense::hover());
    let mut x = stats_rect.left();
    let mut row_index = 0;
    for ((laid, st), row) in stat_laid.iter().zip(&stats).zip(&stat_rows) {
        if *row != row_index {
            row_index = *row;
            x = stats_rect.left();
        }
        let r = Rect::from_min_size(pos2(x, stats_rect.top() + *row as f32 * line_h), laid.size());
        laid.paint(ui.painter(), r.min, p.muted);
        ui.interact(r, ui.id().with(("pipe-stat", st.label)), Sense::hover()).on_hover_text(&st.tip);
        x = r.right() + stat_gap;
    }
    ui.add_space(gap);
    let (r, resp) = ui.allocate_exact_size(vec2(width, window_laid.size().y), Sense::hover());
    window_laid.paint(ui.painter(), r.min, p.muted);
    resp.on_hover_text("Statistics for the rows shown in the grid.");
    let (r, resp) = ui.allocate_exact_size(vec2(width, foot_laid.size().y), Sense::hover());
    foot_laid.paint(ui.painter(), r.min, p.muted);
    if foot_laid.galley.elided {
        resp.on_hover_text(&foot_text);
    }
    if let (Some(laid), Some(line)) = (&dropped_laid, &dropped_text) {
        ui.add_space(gap);
        let (r, resp) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * strip_pad.y), Sense::hover());
        ui.painter().rect_filled(r, 0.0, p.warn_bg);
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3.0 * s, r.height())), 0.0, p.warn);
        laid.paint(ui.painter(), pos2(r.left() + 3.0 * s + strip_pad.x, r.top() + strip_pad.y), p.warn);
        resp.on_hover_text(format!("{line}\n\n{}", details::DROPPED_TIP));
    }
    events
}

/// Paint a row's label: Mono, cut with `…`; the newest or selected row
/// bold; squashed rows `(squashed)` struck through in `disabled`.
#[allow(clippy::too_many_arguments)]
fn paint_label(
    ui: &Ui,
    painter: &egui::Painter,
    r: Rect,
    label: &RowLabel,
    t: &PipelineTimeline,
    row: RowRef,
    view: &ViewState,
    p: &Palette,
) {
    let selected = matches!(row, RowRef::Entry(i) if view.selected_seq.is_some() && t.entries.get(i).map(|e| e.seq) == view.selected_seq);
    let weight = if (label.newest || selected) && !label.struck { Weight::SemiBold } else { Weight::Regular };
    let color = if label.struck {
        p.disabled
    } else {
        match label.tone {
            Tone::Error => p.error,
            Tone::Muted => p.muted,
            _ => p.ink,
        }
    };
    let text = label_text(label);
    let laid = one_line(ui, &[(&text, fmt(ui, TypeRole::Grid, weight, color))], r.width());
    let pos = pos2(r.left(), r.center().y - laid.size().y / 2.0);
    laid.paint(painter, pos, color);
    if label.struck {
        let y = r.center().y;
        painter.hline(pos.x..=pos.x + laid.size().x, y, Stroke::new(1.0, color));
    }
}

/// Lay out widths left to right with `gap` between, wrapping at `width`;
/// the row index of each item.
fn flow(widths: &[f32], gap: f32, width: f32) -> Vec<usize> {
    let mut row = 0;
    let mut x = 0.0;
    widths
        .iter()
        .map(|&w| {
            if x > 0.0 && x + w > width {
                row += 1;
                x = 0.0;
            }
            x += w + gap;
            row
        })
        .collect()
}

/// The window statistics of the displayed entries.
fn pipeline_window(t: &PipelineTimeline, start: usize) -> WindowStats {
    mips_core::pipeline::window_stats(t.entries.get(start..).unwrap_or(&[]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_end_at_the_newest_cycle_and_stop_at_the_ends() {
        // Short spans fit on one page from their first cycle.
        assert_eq!(page_window((1, 9), 10, None), (1, false, false));
        assert_eq!(page_window((5, 14), 10, None), (5, false, false));
        // Longer spans show the newest 10 cycles by default.
        assert_eq!(page_window((182, 194), 10, None), (185, true, false));
        // Paging back clamps at the first cycle, forward at the newest.
        assert_eq!(page_window((182, 194), 10, Some(186)), (182, false, true));
        assert_eq!(page_window((182, 194), 10, Some(150)), (182, false, true));
        assert_eq!(page_window((182, 194), 10, Some(500)), (185, true, false));
        assert_eq!(page_window((1, 40), 10, Some(20)), (11, true, true));
        // Fewer columns in a narrow dock.
        assert_eq!(page_window((1, 40), 4, None), (37, true, false));
    }

    #[test]
    fn header_numbers_shorten_when_they_do_not_fit() {
        assert_eq!(header_labels(1, 3, true), vec!["1", "2", "3"]);
        let short = header_labels(10_391, 10, false);
        assert_eq!(short[0], "…391");
        assert_eq!(short[9], "…400");
        assert!(short[1..9].iter().all(String::is_empty));
    }

    #[test]
    fn notices_and_foot_texts() {
        assert_eq!(older_rows_notice(10, 16), "▲ 10 older rows above (Rows = 16) — scroll up");
        assert_eq!(older_rows_notice(1, 2), "▲ 1 older row above (Rows = 2) — scroll up");
        let t = Totals {
            instructions: 52,
            cycles: 70,
            stalls: 5,
            squashed: 9,
            forwards: 14,
            cpi: 1.3462,
            steady_cpi: 1.2692,
        };
        assert_eq!(cpi_foot(&t), "CPI leaves out the 4 fill cycles: (70 - 4) / 52 = 1.27 · with them 1.35");
        let w = WindowStats { instructions: 6, first_cycle: 182, last_cycle: 194, stalls: 1, squashed: 2, forwards: 0 };
        assert_eq!(window_line(&w), "showing 6 instr, cycles 182-194: 1 stalls, 2 flushed");
    }

    #[test]
    fn stats_take_their_tones() {
        let t = Totals {
            instructions: 4096,
            cycles: 5920,
            stalls: 0,
            squashed: 426,
            forwards: 0,
            cpi: 1.45,
            steady_cpi: 1.0,
        };
        let s = stats(&t);
        let get = |l: &str| s.iter().find(|x| x.label == l).unwrap().clone();
        assert_eq!(get("Instructions").value, "4,096");
        assert_eq!(get("CPI").tone, StatTone::Ok);
        assert_eq!(get("Stalls").tone, StatTone::Ink);
        assert_eq!(get("Flushed").tone, StatTone::Error);
        assert_eq!(get("Forwarded").tone, StatTone::Muted);
        let t = Totals { steady_cpi: 1.27, stalls: 5, forwards: 14, ..t };
        let s = stats(&t);
        assert_eq!(s[2].tone, StatTone::Warn);
        assert_eq!(s[3].tone, StatTone::Warn);
        assert_eq!(s[5].tone, StatTone::Accent);
    }

    #[test]
    fn rows_flow_onto_new_lines_when_full() {
        assert_eq!(flow(&[50.0, 50.0, 50.0], 10.0, 200.0), vec![0, 0, 0]);
        assert_eq!(flow(&[50.0, 50.0, 50.0], 10.0, 120.0), vec![0, 0, 1]);
    }
}
