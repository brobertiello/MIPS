//! The classic instruction x cycle pipeline diagram.
//!
//! Rows are instructions (oldest at the top) plus the squashed wrong-path
//! fetches that followed them; columns are clock cycles. The instruction
//! column and the cycle header stay frozen while the grid scrolls, and only
//! the visible rows and columns are painted.

use super::text::{self, Tone};
use crate::theme::Palette;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use mips_core::pipeline::{CellKind, PipelineTimeline, Stage};
use std::ops::Range;

/// One diagram row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowRef {
    /// `PipelineTimeline::entries[index]`.
    Entry(usize),
    /// Squashed fetch `slot` of entry `owner`.
    Squashed { owner: usize, slot: usize },
}

/// The rows for the entries from `start` to the end, each followed by the
/// wrong-path fetches squashed after it (in fetch order).
pub fn build_rows(t: &PipelineTimeline, start: usize) -> Vec<RowRef> {
    let mut rows = Vec::new();
    for (index, e) in t.entries.iter().enumerate().skip(start) {
        rows.push(RowRef::Entry(index));
        rows.extend((0..e.squashed.len()).map(|slot| RowRef::Squashed { owner: index, slot }));
    }
    rows
}

/// The `[first, last]` cycles occupied by `rows` (`None` if there are none).
pub fn cycle_span(t: &PipelineTimeline, rows: &[RowRef]) -> Option<(u64, u64)> {
    let mut span: Option<(u64, u64)> = None;
    for r in rows {
        let (a, b) = match *r {
            RowRef::Entry(i) => {
                let e = t.entries.get(i)?;
                (e.first_cycle(), e.last_cycle())
            }
            RowRef::Squashed { owner, slot } => {
                let s = t.entries.get(owner)?.squashed.get(slot)?;
                (s.fetch_cycle, s.flush_cycle)
            }
        };
        span = Some(match span {
            None => (a, b),
            Some((lo, hi)) => (lo.min(a), hi.max(b)),
        });
    }
    span
}

/// Sizes and positions of the diagram, in content coordinates (origin at
/// the top-left of the whole diagram, before scrolling).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Geometry {
    /// Width of the frozen instruction column.
    pub label_w: f32,
    pub cell_w: f32,
    pub row_h: f32,
    /// Height of the frozen cycle-number header.
    pub header_h: f32,
    /// Cycle shown in the first column.
    pub first_cycle: u64,
    /// Number of cycle columns.
    pub cols: u64,
    pub rows: usize,
}

/// What a point of the diagram is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// The cycle-number header above a column.
    Header(u64),
    /// The instruction column of a row.
    Label(usize),
    /// A grid cell: row index and cycle.
    Cell(usize, u64),
    /// The top-left corner, or outside the diagram.
    Nothing,
}

impl Geometry {
    /// Total content size.
    pub fn size(&self) -> Vec2 {
        vec2(self.label_w + self.cols as f32 * self.cell_w, self.header_h + self.rows as f32 * self.row_h)
    }

    /// Content x of the left edge of `cycle`'s column.
    pub fn col_x(&self, cycle: u64) -> f32 {
        self.label_w + (cycle as f32 - self.first_cycle as f32) * self.cell_w
    }

    /// Content y of the top of row `row`.
    pub fn row_y(&self, row: usize) -> f32 {
        self.header_h + row as f32 * self.row_h
    }

    /// The cycle columns at least partly visible in `viewport` (content
    /// coordinates), i.e. not hidden behind the frozen instruction column.
    pub fn visible_cycles(&self, viewport: Rect) -> Range<u64> {
        // Column k spans [label_w + k*cell_w, label_w + (k+1)*cell_w); the
        // frozen column covers content x up to viewport.min.x + label_w.
        let first = ((viewport.min.x / self.cell_w).floor().max(0.0) as u64).min(self.cols);
        let end = (((viewport.max.x - self.label_w) / self.cell_w).ceil().max(0.0) as u64).min(self.cols).max(first);
        self.first_cycle + first..self.first_cycle + end
    }

    /// The rows at least partly visible in `viewport` (content coordinates),
    /// i.e. not hidden behind the frozen header.
    pub fn visible_rows(&self, viewport: Rect) -> Range<usize> {
        let first = ((viewport.min.y / self.row_h).floor().max(0.0) as usize).min(self.rows);
        let end = (((viewport.max.y - self.header_h) / self.row_h).ceil().max(0.0) as usize).min(self.rows).max(first);
        first..end
    }

    /// What content point `p` is over, given that the label column and the
    /// header are frozen at the left/top of `viewport`.
    pub fn hit(&self, p: Pos2, viewport: Rect) -> Hit {
        if p.x < 0.0 || p.y < 0.0 {
            return Hit::Nothing;
        }
        let in_label = p.x < viewport.min.x + self.label_w;
        let in_header = p.y < viewport.min.y + self.header_h;
        let row = || {
            let r = ((p.y - self.header_h) / self.row_h).floor();
            (r >= 0.0 && (r as usize) < self.rows).then_some(r as usize)
        };
        let cycle = || {
            let c = ((p.x - self.label_w) / self.cell_w).floor();
            (c >= 0.0 && (c as u64) < self.cols).then_some(self.first_cycle + c as u64)
        };
        match (in_label, in_header) {
            (true, true) => Hit::Nothing,
            (true, false) => row().map_or(Hit::Nothing, Hit::Label),
            (false, true) => cycle().map_or(Hit::Nothing, Hit::Header),
            (false, false) => match (row(), cycle()) {
                (Some(r), Some(c)) => Hit::Cell(r, c),
                _ => Hit::Nothing,
            },
        }
    }
}

/// How a cell is drawn (shared by the diagram and the legend).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellLook {
    Stage(Stage),
    /// A bubble inserted by this instruction's own hazard.
    Stall,
    /// Waiting behind a stalled instruction.
    Wait,
    /// A stage cancelled by an exception.
    Flushed,
    /// A stage of a squashed (wrong-path) fetch.
    Squashed(Stage),
    /// The stage that raised an exception.
    Exception(Stage),
}

impl CellLook {
    pub fn text(self) -> &'static str {
        match self {
            CellLook::Stage(s) | CellLook::Squashed(s) | CellLook::Exception(s) => s.label(),
            CellLook::Stall => text::cell_text(CellKind::Stall { before: Stage::Ex, own: true }),
            CellLook::Wait => text::cell_text(CellKind::Stall { before: Stage::Id, own: false }),
            CellLook::Flushed => text::cell_text(CellKind::Flushed(Stage::Wb)),
        }
    }
}

/// Colour for a tone.
pub fn tone_color(p: &Palette, tone: Tone, normal: Color32) -> Color32 {
    match tone {
        Tone::Normal => normal,
        Tone::Muted => p.muted,
        Tone::Warning => p.warning,
        Tone::Error => p.error,
        Tone::Info => p.info,
        Tone::Success => p.success,
    }
}

/// Paint one cell in the stage colours (`Palette::stage`, RC §1): stages in
/// their own colours, stalls and waits in the stall colours, squashed and
/// cancelled work in the flushed colours, an exception in the error colours.
pub fn paint_cell(painter: &egui::Painter, rect: Rect, look: CellLook, p: &Palette, font: &FontId) {
    use super::compact::pipe_stage;
    use crate::theme::PipeStage;
    let rect = rect.shrink(1.0);
    let (fill, text) = match look {
        CellLook::Stage(s) => p.stage(pipe_stage(s)),
        CellLook::Stall | CellLook::Wait => p.stage(PipeStage::Stall),
        CellLook::Flushed | CellLook::Squashed(_) => p.stage(PipeStage::Flushed),
        CellLook::Exception(_) => (p.error_bg, p.error),
    };
    let stroke = match look {
        CellLook::Exception(_) => Stroke::new(1.5, p.error),
        CellLook::Flushed | CellLook::Squashed(_) => Stroke::new(1.0, p.cell_border),
        _ => Stroke::NONE,
    };
    painter.rect(rect, 0.0, fill, stroke, StrokeKind::Inside);
    painter.text(rect.center(), Align2::CENTER_CENTER, look.text(), font.clone(), text);
    if let CellLook::Squashed(_) = look {
        // Strike through: this work is thrown away.
        let y = rect.center().y;
        painter.line_segment([pos2(rect.left() + 3.0, y), pos2(rect.right() - 3.0, y)], Stroke::new(1.0, text));
    }
}

/// An arrow with a fixed-size head (the forwarding paths).
pub fn paint_arrow(painter: &egui::Painter, from: Pos2, to: Pos2, stroke: Stroke) {
    let v = to - from;
    if v.length() < 1.0 {
        return;
    }
    let dir = v.normalized();
    let head = 5.0;
    let normal = vec2(-dir.y, dir.x);
    painter.line_segment([from, to], stroke);
    painter.line_segment([to, to - dir * head + normal * head * 0.6], stroke);
    painter.line_segment([to, to - dir * head - normal * head * 0.6], stroke);
}

/// Text and look of one row's label.
pub struct RowLabel {
    pub text: String,
    /// Extra note after the text (e.g. `delay slot`), drawn muted.
    pub suffix: Option<&'static str>,
    pub tone: Tone,
    /// The newest executed instruction (gets a marker).
    pub newest: bool,
    /// Squashed rows are struck through.
    pub struck: bool,
}

/// Inputs for [`show`].
pub struct DiagramInput<'a> {
    pub timeline: &'a PipelineTimeline,
    pub rows: &'a [RowRef],
    pub labels: &'a [RowLabel],
    /// Cycle highlighted as the snapshot cycle.
    pub selected_cycle: Option<u64>,
    /// Sequence number of the highlighted instruction.
    pub selected_seq: Option<u64>,
    /// Limit the diagram's height (stacked layout); `None` fills the space.
    pub max_height: Option<f32>,
}

/// What the user did in the diagram this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagramEvent {
    SelectCycle(u64),
    /// A cell was clicked: highlight its instruction.
    SelectRow(u64),
    /// An instruction label was clicked: highlight it, or clear the highlight.
    ToggleRow(u64),
    /// Double-click on an instruction: show it in the text segment.
    ShowInText(u32),
}

/// Draw the diagram; returns the user's interactions.
pub fn show(ui: &mut egui::Ui, input: &DiagramInput) -> Vec<DiagramEvent> {
    let t = input.timeline;
    let p = crate::theme::palette(ui);
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    let cell_font = FontId::monospace((mono.size * 0.8).max(8.0));
    let Some((first_cycle, last_cycle)) = cycle_span(t, input.rows) else {
        return Vec::new();
    };

    // Size the columns from the actual fonts.
    let painter = ui.painter().clone();
    let measure = |s: &str, f: &FontId| painter.layout_no_wrap(s.to_string(), f.clone(), p.muted).size().x;
    let cell_w =
        (measure("stall", &cell_font) + 10.0).max(measure(&last_cycle.to_string(), &cell_font) + 8.0).max(34.0);
    let marker_w = measure("\u{23f5} ", &mono);
    let widest =
        input.labels.iter().map(|l| measure(&l.text, &mono) + l.suffix.map_or(0.0, |s| measure(s, &cell_font) + 8.0));
    let label_w = (widest.fold(0.0, f32::max) + marker_w + 16.0).clamp(150.0, 420.0);
    let row_h = (mono.size + 9.0).round();
    let geo = Geometry {
        label_w,
        cell_w,
        row_h,
        header_h: row_h,
        first_cycle,
        cols: last_cycle - first_cycle + 1,
        rows: input.rows.len(),
    };

    let mut scroll = egui::ScrollArea::both()
        .id_salt("pipeline_diagram")
        .auto_shrink([false, input.max_height.is_some()])
        .content_margin(egui::Margin::ZERO)
        .stick_to_right(true)
        .stick_to_bottom(true);
    if let Some(h) = input.max_height {
        scroll = scroll.max_height(h);
    }

    let mut events = Vec::new();
    scroll.show_viewport(ui, |ui, viewport| {
        let (rect, response) = ui.allocate_exact_size(geo.size(), Sense::click());
        let origin = rect.min;
        let to_screen = |x: f32, y: f32| origin + vec2(x, y);
        let painter = ui.painter().clone();
        let text_color = ui.visuals().text_color();
        let frozen_bg = ui.visuals().window_fill();
        let grid_line = Stroke::new(1.0, p.muted.gamma_multiply(0.18));
        let rows = geo.visible_rows(viewport);
        let cols = geo.visible_cycles(viewport);
        // The part of the viewport covered by content. While the scroll area
        // shrinks to fit, its clip rect can be larger than the content, so
        // full-height and full-width painting stops here.
        let vis = viewport.intersect(Rect::from_min_size(Pos2::ZERO, geo.size()));

        // ---- grid background: selected cycle column and selected row.
        if let Some(c) = input.selected_cycle.filter(|c| (first_cycle..=last_cycle).contains(c)) {
            let x = geo.col_x(c);
            painter.rect_filled(
                Rect::from_min_max(to_screen(x, vis.min.y), to_screen(x + cell_w, vis.max.y)),
                0.0,
                p.current_line_bg,
            );
        }
        for r in rows.clone() {
            let y = geo.row_y(r);
            let selected = match input.rows[r] {
                RowRef::Entry(i) => {
                    t.entries.get(i).map(|e| e.seq) == input.selected_seq && input.selected_seq.is_some()
                }
                RowRef::Squashed { .. } => false,
            };
            if selected {
                painter.rect_filled(
                    Rect::from_min_max(to_screen(vis.min.x, y), to_screen(vis.max.x, y + row_h)),
                    0.0,
                    p.info.gamma_multiply(0.12),
                );
            }
            painter.hline(origin.x + vis.min.x..=origin.x + vis.max.x, origin.y + y + row_h, grid_line);
        }

        // ---- cells.
        for r in rows.clone() {
            let y = geo.row_y(r);
            match input.rows[r] {
                RowRef::Entry(i) => {
                    let Some(e) = t.entries.get(i) else { continue };
                    for c in cols.clone() {
                        let Some(kind) = e.cell_at(c) else { continue };
                        let look = match kind {
                            CellKind::Stage(s) if e.exception.is_some_and(|x| x.stage == s) => CellLook::Exception(s),
                            CellKind::Stage(s) => CellLook::Stage(s),
                            CellKind::Stall { own: true, .. } => CellLook::Stall,
                            CellKind::Stall { own: false, .. } => CellLook::Wait,
                            CellKind::Flushed(_) => CellLook::Flushed,
                        };
                        let cell = Rect::from_min_size(to_screen(geo.col_x(c), y), vec2(cell_w, row_h));
                        paint_cell(&painter, cell, look, &p, &cell_font);
                    }
                }
                RowRef::Squashed { owner, slot } => {
                    let Some(s) = t.entries.get(owner).and_then(|e| e.squashed.get(slot)) else { continue };
                    for c in cols.clone() {
                        let Some(stage) = s.stage_at(c) else { continue };
                        let cell = Rect::from_min_size(to_screen(geo.col_x(c), y), vec2(cell_w, row_h));
                        paint_cell(&painter, cell, CellLook::Squashed(stage), &p, &cell_font);
                        if c == s.flush_cycle {
                            // Flushed at the end of this cycle.
                            painter.text(
                                cell.right_top() + vec2(-2.0, 1.0),
                                Align2::RIGHT_TOP,
                                "\u{d7}",
                                FontId::proportional(cell_font.size * 0.9),
                                p.error,
                            );
                        }
                    }
                }
            }
        }

        // ---- forwarding arrows (drawn over the cells). Producers are at most a
        // few rows above their consumers, so consumers just below the viewport
        // are included too.
        let arrow = Stroke::new(2.0, p.info);
        let arrow_rows = rows.start..(rows.end + 6).min(input.rows.len());
        for r in arrow_rows {
            let RowRef::Entry(i) = input.rows[r] else { continue };
            let Some(e) = t.entries.get(i) else { continue };
            for f in &e.forwards {
                let to_x = geo.col_x(f.cycle);
                let to_y = geo.row_y(r) + row_h * 0.5;
                let producer = t.index_of_seq(f.from_seq);
                let producer_row = producer.and_then(|pi| input.rows.binary_search_by_key(&(pi, 0), row_key).ok());
                let from = match (producer_row, producer.and_then(|pi| t.entries.get(pi))) {
                    // From the end of the producer's stage (its output pipeline register)...
                    (Some(pr), Some(pe)) => {
                        pos2(geo.col_x(pe.cycle(f.from_stage)) + cell_w * 0.72, geo.row_y(pr) + row_h * 0.55)
                    }
                    // ...or, when the producer is not shown, a stub from the row above.
                    _ => pos2(to_x - cell_w * 0.28, geo.row_y(r) - row_h * 0.45),
                };
                // ...to the start of the consumer's stage.
                let to = pos2(to_x + cell_w * 0.22, to_y - 1.0);
                // Skip arrows entirely outside the viewport.
                let bounds = Rect::from_two_pos(from, to).expand(4.0);
                if !bounds.intersects(viewport) {
                    continue;
                }
                paint_arrow(&painter, to_screen(from.x, from.y), to_screen(to.x, to.y), arrow);
            }
        }

        // ---- frozen header (cycle numbers).
        let header = Rect::from_min_size(to_screen(vis.min.x, vis.min.y), vec2(vis.width(), geo.header_h));
        painter.rect_filled(header, 0.0, frozen_bg);
        for c in cols.clone() {
            let x = geo.col_x(c);
            let selected = input.selected_cycle == Some(c);
            let pos = to_screen(x + cell_w * 0.5, viewport.min.y + geo.header_h * 0.5);
            if selected {
                painter.rect_filled(
                    Rect::from_center_size(pos, vec2(cell_w - 2.0, geo.header_h - 2.0)),
                    3.0,
                    p.current_line_bg,
                );
            }
            // Phosphor inverts the highlight: its text is `cur_ink`.
            let color = if selected { p.cur_ink.unwrap_or(p.pc_marker) } else { p.muted };
            painter.text(pos, Align2::CENTER_CENTER, c.to_string(), cell_font.clone(), color);
        }
        painter.hline(header.x_range(), header.bottom(), Stroke::new(1.0, p.muted.gamma_multiply(0.4)));

        // ---- frozen instruction column.
        let column = Rect::from_min_size(to_screen(vis.min.x, vis.min.y), vec2(label_w, vis.height()));
        painter.rect_filled(column, 0.0, frozen_bg);
        painter.vline(column.right(), column.y_range(), Stroke::new(1.0, p.muted.gamma_multiply(0.4)));
        painter.text(
            to_screen(viewport.min.x + 6.0, viewport.min.y + geo.header_h * 0.5),
            Align2::LEFT_CENTER,
            "Instruction  \\  cycle",
            cell_font.clone(),
            p.muted,
        );
        let label_clip = Rect::from_min_max(
            to_screen(viewport.min.x, viewport.min.y + geo.header_h),
            to_screen(viewport.min.x + label_w - 4.0, vis.max.y),
        );
        let label_painter = painter.with_clip_rect(label_clip.intersect(painter.clip_rect()));
        for r in rows.clone() {
            let Some(label) = input.labels.get(r) else { continue };
            let y = geo.row_y(r) + row_h * 0.5;
            let mut x = viewport.min.x + 6.0;
            if label.newest {
                label_painter.text(to_screen(x, y), Align2::LEFT_CENTER, "\u{23f5}", mono.clone(), p.pc_marker);
            }
            x += marker_w;
            let color = tone_color(&p, label.tone, text_color);
            let drawn = label_painter.text(to_screen(x, y), Align2::LEFT_CENTER, &label.text, mono.clone(), color);
            if label.struck {
                label_painter.line_segment(
                    [pos2(drawn.left(), drawn.center().y), pos2(drawn.right(), drawn.center().y)],
                    Stroke::new(1.0, p.muted),
                );
            }
            if let Some(suffix) = label.suffix {
                label_painter.text(
                    pos2(drawn.right() + 8.0, drawn.center().y),
                    Align2::LEFT_CENTER,
                    suffix,
                    cell_font.clone(),
                    p.muted,
                );
            }
        }

        // ---- interaction.
        let content_pos = |screen: Pos2| pos2(screen.x - origin.x, screen.y - origin.y);
        let hovered = response.hover_pos().map(|pos| geo.hit(content_pos(pos), viewport));
        let clicked = if response.clicked() || response.double_clicked() {
            response.interact_pointer_pos().map(|pos| geo.hit(content_pos(pos), viewport))
        } else {
            None
        };
        match clicked {
            Some(Hit::Header(c)) => events.push(DiagramEvent::SelectCycle(c)),
            Some(Hit::Cell(r, c)) => {
                events.push(DiagramEvent::SelectCycle(c));
                if let RowRef::Entry(i) = input.rows[r]
                    && let Some(e) = t.entries.get(i)
                {
                    events.push(DiagramEvent::SelectRow(e.seq));
                }
            }
            Some(Hit::Label(r)) => {
                if let Some(e) = row_entry(t, input.rows[r]) {
                    if response.double_clicked() {
                        // The first click of the pair already toggled the highlight on.
                        events.push(DiagramEvent::SelectRow(e.seq));
                        events.push(DiagramEvent::ShowInText(e.pc));
                    } else {
                        events.push(DiagramEvent::ToggleRow(e.seq));
                    }
                }
            }
            _ => {}
        }
        if let Some(tip) = hovered.and_then(|h| tooltip_for(t, input, h)) {
            let _ = response.on_hover_text_at_pointer(tip);
        }
    });
    events
}

/// Sort key of a row: rows are ordered by entry, each entry's squashed
/// fetches right after it.
fn row_key(row: &RowRef) -> (usize, usize) {
    match *row {
        RowRef::Entry(i) => (i, 0),
        RowRef::Squashed { owner, slot } => (owner, slot + 1),
    }
}

/// The instruction a row is about (for squashed rows: the one they followed).
fn row_entry(t: &PipelineTimeline, row: RowRef) -> Option<&mips_core::pipeline::PipeEntry> {
    match row {
        RowRef::Entry(i) | RowRef::Squashed { owner: i, .. } => t.entries.get(i),
    }
}

/// Tooltip text for whatever is under the pointer.
fn tooltip_for(t: &PipelineTimeline, input: &DiagramInput, hit: Hit) -> Option<String> {
    match hit {
        Hit::Header(c) => Some(format!("Cycle {c}. Click to show what every stage is doing in this cycle.")),
        Hit::Label(r) => label_tooltip(t, *input.rows.get(r)?, &input.labels.get(r)?.text),
        Hit::Cell(r, c) => {
            let label = input.labels.get(r).map_or("", |l| l.text.as_str());
            cell_tip(t, *input.rows.get(r)?, c, label)
        }
        Hit::Nothing => None,
    }
}

/// Tooltip of a row's instruction label (`label`: its text).
pub fn label_tooltip(t: &PipelineTimeline, row: RowRef, label: &str) -> Option<String> {
    match row {
        RowRef::Entry(i) => {
            let e = t.entries.get(i)?;
            let mut s = format!(
                "{label}
Instruction #{} at 0x{:08x} (machine code 0x{:08x})
IF {}  ID {}  EX {}  MEM {}  WB {}",
                e.seq, e.pc, e.word, e.cycles[0], e.cycles[1], e.cycles[2], e.cycles[3], e.cycles[4]
            );
            let own = e.own_stalls();
            if own > 0 {
                s.push_str(&format!(
                    "
Stalls: {own}"
                ));
            }
            if e.in_delay_slot {
                s.push_str(
                    "
In a branch delay slot (always executes).",
                );
            }
            for n in &e.notes {
                s.push_str(&format!(
                    "
- {}",
                    n.text
                ));
            }
            s.push_str(
                "
Double-click to show it in the listing.",
            );
            Some(s)
        }
        RowRef::Squashed { owner, slot } => {
            let sq = t.entries.get(owner)?.squashed.get(slot)?;
            Some(text::squashed_tooltip(t, owner, slot, sq.fetch_cycle, label))
        }
    }
}

/// Tooltip of the cell of `row` in `cycle` (`label`: the row's instruction text).
pub fn cell_tip(t: &PipelineTimeline, row: RowRef, cycle: u64, label: &str) -> Option<String> {
    match row {
        RowRef::Entry(i) => {
            let kind = t.entries.get(i)?.cell_at(cycle)?;
            Some(text::cell_tooltip(t, i, cycle, kind, label))
        }
        RowRef::Squashed { owner, slot } => {
            t.entries.get(owner)?.squashed.get(slot)?.stage_at(cycle)?;
            Some(text::squashed_tooltip(t, owner, slot, cycle, label))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::isa::{Fields, Op, encode};
    use mips_core::pipeline::{PipelineConfig, simulate};
    use mips_core::trace::ExecRecord;

    fn rec(seq: u64, pc: u32, op: Op, f: Fields, taken: bool, next_pc: u32) -> ExecRecord {
        ExecRecord {
            seq,
            pc,
            word: encode(op, &f),
            op: Some(op),
            mem: None,
            taken,
            next_pc,
            in_delay_slot: false,
            exception: None,
        }
    }

    /// addi; beq (taken, resolved in EX: 2 squashed); addi at the target.
    fn timeline() -> PipelineTimeline {
        let base = 0x0040_0000;
        let recs = [
            rec(0, base, Op::Addi, Fields { rt: 8, ..Default::default() }, false, base + 4),
            rec(1, base + 4, Op::Beq, Fields::default(), true, base + 0x20),
            rec(2, base + 0x20, Op::Addi, Fields { rt: 9, ..Default::default() }, false, base + 0x24),
        ];
        simulate(&recs, &PipelineConfig { forwarding: true, branch_in_id: false, delay_slots: false })
    }

    #[test]
    fn rows_interleave_squashed_fetches() {
        let t = timeline();
        let rows = build_rows(&t, 0);
        assert_eq!(
            rows,
            vec![
                RowRef::Entry(0),
                RowRef::Entry(1),
                RowRef::Squashed { owner: 1, slot: 0 },
                RowRef::Squashed { owner: 1, slot: 1 },
                RowRef::Entry(2),
            ]
        );
        assert_eq!(build_rows(&t, 2), vec![RowRef::Entry(2)]);
        assert_eq!(build_rows(&t, 9), vec![]);
        // beq: IF 2 .. WB 6; target fetched at 5 -> WB 9.
        assert_eq!(cycle_span(&t, &rows), Some((1, 9)));
        assert_eq!(cycle_span(&t, &rows[2..4]), Some((3, 4)));
        assert_eq!(cycle_span(&t, &[]), None);
    }

    fn geo() -> Geometry {
        Geometry { label_w: 100.0, cell_w: 40.0, row_h: 20.0, header_h: 20.0, first_cycle: 5, cols: 10, rows: 8 }
    }

    #[test]
    fn geometry_positions() {
        let g = geo();
        assert_eq!(g.size(), vec2(500.0, 180.0));
        assert_eq!(g.col_x(5), 100.0);
        assert_eq!(g.col_x(7), 180.0);
        assert_eq!(g.row_y(0), 20.0);
        assert_eq!(g.row_y(3), 80.0);
    }

    #[test]
    fn visible_ranges_follow_the_viewport() {
        let g = geo();
        let all = Rect::from_min_size(Pos2::ZERO, g.size());
        assert_eq!(g.visible_cycles(all), 5..15);
        assert_eq!(g.visible_rows(all), 0..8);
        // Scrolled right by 2.5 columns and down by 3 rows, 3 columns + label wide.
        let vp = Rect::from_min_size(pos2(100.0, 60.0), vec2(220.0, 60.0));
        assert_eq!(g.visible_cycles(vp), 7..11);
        assert_eq!(g.visible_rows(vp), 3..5);
        // Past the end: empty, never out of range.
        let far = Rect::from_min_size(pos2(5000.0, 5000.0), vec2(100.0, 100.0));
        assert!(g.visible_cycles(far).is_empty() || g.visible_cycles(far).end <= 15);
        assert!(g.visible_rows(far).is_empty());
    }

    #[test]
    fn hit_testing_respects_frozen_areas() {
        let g = geo();
        let vp = Rect::from_min_size(Pos2::ZERO, vec2(500.0, 180.0));
        assert_eq!(g.hit(pos2(10.0, 5.0), vp), Hit::Nothing);
        assert_eq!(g.hit(pos2(150.0, 5.0), vp), Hit::Header(6));
        assert_eq!(g.hit(pos2(10.0, 45.0), vp), Hit::Label(1));
        assert_eq!(g.hit(pos2(150.0, 45.0), vp), Hit::Cell(1, 6));
        assert_eq!(g.hit(pos2(-1.0, 45.0), vp), Hit::Nothing);
        // Scrolled: the label column is frozen at the viewport's left edge.
        let scrolled = Rect::from_min_size(pos2(200.0, 40.0), vec2(300.0, 140.0));
        assert_eq!(g.hit(pos2(250.0, 85.0), scrolled), Hit::Label(3));
        assert_eq!(g.hit(pos2(350.0, 85.0), scrolled), Hit::Cell(3, 11));
        assert_eq!(g.hit(pos2(350.0, 45.0), scrolled), Hit::Header(11));
        // Below the last row.
        assert_eq!(g.hit(pos2(150.0, 179.0), vp), Hit::Cell(7, 6));
        assert_eq!(g.hit(pos2(150.0, 185.0), Rect::from_min_size(Pos2::ZERO, vec2(500.0, 300.0))), Hit::Nothing);
    }

    #[test]
    fn cell_looks_have_labels() {
        assert_eq!(CellLook::Stage(Stage::Ex).text(), "EX");
        assert_eq!(CellLook::Squashed(Stage::If).text(), "IF");
        assert_eq!(CellLook::Exception(Stage::Mem).text(), "MEM");
        assert_eq!(CellLook::Stall.text(), "stall");
        assert_eq!(CellLook::Wait.text(), "wait");
    }
}
