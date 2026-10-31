//! Run Machine tab (RC §7.1): the data path of the instruction at the PC.
//!
//! Top to bottom: the strip under the tabs (`code_view::story::top_strip`:
//! a snapshot while running fast, a stop by an exception or a bad jump), the
//! lead line (`Next: lw $a0, 0($sp) — the parts it uses light up`), five
//! boxes `PC → Instr → Regs → ALU → Data mem` lit by what the instruction
//! uses, the write-back bracket while paused, the alert, and at the bottom
//! the memory segments and the bus line. The texts come from the pure
//! [`model`], rebuilt when the snapshot changes; the preview of the next
//! instruction (`Machine::preview_next`) is cached with it. Every part has a
//! tooltip and opens its Reference topic on click. Below 280 px of dock the
//! view tightens and the alert becomes a `⚠` chip (RC §7.1, 1280 board).
//!
//! [`MachinePanel::strip`] is the one-line Machine strip the Compact Run
//! layout draws over its merged dock (RC §7.6), from the same model.

pub mod model;

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

use super::code_view::story::{self, StoryCtx};
use super::{Action, PanelCtx, RefTarget, Tab, TabBadge};
use crate::theme::{Palette, palette};
use crate::wb::chip::{ChipKind, chip};
use crate::wb::table::dashed_rule;
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{Role, TypeRole, icons, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{self, Color32, CursorIcon, FontId, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, vec2};
use mips_core::{Machine, Preview};
use model::{BoxKind, BuildOptions, MachineModel, Part, PathBox, SegBox, SegState};
use std::mem::Discriminant;

/// Below this dock height (board px, tab bar included) the view tightens:
/// the alert becomes a chip and the bus line loses its right half.
pub const COMPACT_BELOW: f32 = 280.0;
/// The tab bar's height on the boards.
const TAB_BAR_PX: f32 = 36.0;
/// The tab-bar link (D35).
pub const POP_OUT: &str = "Machine stage ⤢";
/// The narrow strip's link.
pub const STRIP_LINK: &str = "Machine ▸";

/// What the cached model was built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Key {
    snapshot: u64,
    names: bool,
    live: bool,
    /// `None` while live: the snapshot alone decides.
    state: Option<State>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct State {
    pc: u32,
    instructions: u64,
    history: usize,
    mem: u64,
    status: Discriminant<mips_core::Status>,
    phase: Discriminant<crate::run_state::Phase>,
    program: usize,
    heap: u32,
}

/// The Machine tab of the Run dock.
#[derive(Default)]
pub struct MachinePanel {
    /// The model and what it was built from.
    cache: Option<(Key, MachineModel)>,
    /// The strip under the tabs, built with the model.
    top_strip: Option<(Role, String)>,
    /// The preview of the next instruction the model was built with.
    preview: Option<Preview>,
    /// Where the tab was drawn last (the shots crop the dock from the app).
    #[cfg(test)]
    shown: Option<Rect>,
}

impl std::fmt::Debug for MachinePanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MachinePanel").finish_non_exhaustive()
    }
}

/// Box colours (border, fill, text) of a kind (RC §7.1).
fn box_colors(kind: BoxKind, p: &Palette) -> (Color32, Color32, Color32) {
    match kind {
        BoxKind::Cpu => (p.cpu_border, p.cpu_bg, p.cpu_fg),
        BoxKind::Mem => (p.mem_border, p.mem_bg, p.mem_fg),
        BoxKind::Bad => (p.error, p.error_bg, p.error),
        BoxKind::Off => (p.off_border, p.panel, p.off_fg),
    }
}

/// Segment colours (border width, border, fill, text).
fn seg_colors(state: SegState, p: &Palette) -> (f32, Color32, Color32, Color32) {
    match state {
        SegState::Normal => (1.0, p.border, p.panel, p.ink),
        // Phosphor's highlight fill is inverted: its text is the dark highlight ink.
        SegState::Hot => (2.0, p.label, p.hi_bg, if p.is_phosphor() { p.hi_ink } else { p.ink }),
        SegState::Bad => (2.0, p.error, p.error_bg, p.ink),
    }
}

/// The write-back caption's colour: `hi_ink` (`label` on Phosphor, whose
/// `hi_ink` is the dark ink of its inverted highlight).
fn write_back_color(p: &Palette) -> Color32 {
    if p.is_phosphor() { p.label } else { p.hi_ink }
}

/// Points per board px of sans text (12 px Ui role).
fn sans_px(ui: &Ui) -> f32 {
    text::font(ui, TypeRole::Ui).size / 12.0
}

/// A text format of a role in another weight.
fn fmt(ui: &Ui, role: TypeRole, weight: Weight, color: Color32) -> TextFormat {
    text::format_with(text::font_weighted(ui, role, weight), role, color)
}

/// Lay out runs with their glyphs painted, on one line cut to `width`.
fn one_line(ui: &Ui, runs: &[(&str, TextFormat)], width: f32) -> GlyphText {
    let mut wrap = TextWrapping::truncate_at_width(width.max(1.0));
    wrap.max_rows = 1;
    text::layout_glyphs(ui.ctx(), runs, wrap)
}

/// Paint `laid` centred in `rect`.
fn paint_centered(painter: &egui::Painter, laid: &GlyphText, rect: Rect, color: Color32) {
    let size = laid.size();
    let pos = pos2(rect.center().x - size.x / 2.0, rect.center().y - size.y / 2.0);
    laid.paint(painter, pos - laid.galley.rect.min.to_vec2(), color);
}

/// Whether a laid-out line was cut.
fn elided(laid: &GlyphText) -> bool {
    laid.galley.elided
}

impl MachinePanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// The model for this frame: rebuilt (with a fresh preview) when the
    /// snapshot or, while not live, the observable state changed.
    fn model(&mut self, cx: &mut PanelCtx) -> &MachineModel {
        let live = cx.run_view.live;
        let m: &Machine = cx.machine;
        let state = (!live).then(|| State {
            pc: m.cpu.pc,
            instructions: m.stats.instructions,
            history: m.history.len(),
            mem: m.mem.generation(),
            status: std::mem::discriminant(&m.status),
            phase: std::mem::discriminant(&cx.run_view.situation.phase),
            program: m.program.as_ref().map_or(0, |p| std::sync::Arc::as_ptr(p) as usize),
            heap: m.sys.heap_ptr,
        });
        let key = Key { snapshot: cx.run_view.snapshot_gen, names: cx.settings.reg_names, live, state };
        if self.cache.as_ref().is_none_or(|(k, _)| *k != key) {
            self.preview = cx.machine.preview_next();
            let sit = &cx.run_view.situation;
            let opts = BuildOptions { reg_names: cx.settings.reg_names, live };
            let built = model::build_with(cx.machine, sit, self.preview.as_ref(), opts);
            let story = StoryCtx {
                machine: cx.machine,
                situation: sit,
                run_view: cx.run_view,
                breakpoints: cx.breakpoints,
                settings: cx.settings,
            };
            self.top_strip = cx.machine.program.as_ref().and_then(|_| story::top_strip(&story));
            self.cache = Some((key, built));
        }
        &self.cache.as_ref().expect("built above").1
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        // Popped out (a floating window, above the main dock's layer), the
        // boxes keep 120 px and a narrower window scrolls (RC §7.1, R54).
        let min_w = popped_min_width(ui);
        if ui.layer_id().order != egui::Order::Background && ui.available_width() < min_w {
            egui::ScrollArea::horizontal().id_salt("mips-machine-popped").auto_shrink([false, false]).show(ui, |ui| {
                let size = vec2(min_w, ui.available_height());
                self.view(ui, size, cx);
            });
        } else {
            self.view(ui, ui.available_size(), cx);
        }
    }

    /// The view in a `size` rect.
    fn view(&mut self, ui: &mut Ui, size: egui::Vec2, cx: &mut PanelCtx) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let model = self.model(cx).clone();
        let strip = self.top_strip.clone();
        let (full, _) = ui.allocate_exact_size(size, Sense::hover());
        #[cfg(test)]
        {
            self.shown = Some(full);
        }
        let painter = ui.painter_at(full);
        painter.rect_filled(full, 0.0, p.panel);
        let mut top = full.top();
        if let Some((role, text)) = &strip {
            top = paint_top_strip(ui, full, *role, text);
        }
        let compact = full.height() + TAB_BAR_PX * s < COMPACT_BELOW * s;
        let body = Rect::from_min_max(pos2(full.left(), top), full.max);
        if let Some(part) = paint_view(ui, &painter, body, &model, compact) {
            cx.act(Action::ShowReference(RefTarget::Topic(part.to_string())));
        }
    }

    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// `Machine stage ⤢` at the right of the tab bar: pops the tab out (D35).
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        if accent_link(ui, POP_OUT, Weight::Medium, "Show the Machine tab in its own window").clicked() {
            cx.act(Action::PopOut(Tab::Machine));
        }
    }

    /// The one-line Machine strip of the Compact Run layout (RC §7.6):
    /// `Next: {inst}` with a `Machine ▸` link (focuses the Machine tab), and a
    /// mini path `PC → Instr → Regs → ALU → Mem → 2`.
    pub fn strip(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let model = self.model(cx).clone();
        let p = palette(ui);
        let s = metrics(ui).s;
        let k = sans_px(ui);
        let pad = vec2(12.0 * s, 8.0 * s);
        let width = ui.available_width();
        let line_h = text::row_height(ui, TypeRole::Ui);
        let mini_font = text::font_weighted(ui, TypeRole::Grid, Weight::Regular);
        let mini_text_h = ui.ctx().fonts_mut(|f| f.row_height(&mini_font));
        let mini_h = mini_text_h + 2.0 * (2.0 * s) + 2.0;
        let height = pad.y * 2.0 + line_h + 6.0 * s + mini_h;
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, p.canvas);
        dashed_rule(&painter, rect.bottom() - 0.5, rect.x_range(), p.dashed);
        let inner = rect.shrink2(pad);
        // Line 1: Next: {inst} … Machine ▸
        let link_runs = [(STRIP_LINK, fmt(ui, TypeRole::Ui, Weight::Regular, p.accent))];
        let link = one_line(ui, &link_runs, inner.width());
        let link_rect =
            Rect::from_min_size(pos2(inner.right() - link.size().x, inner.top()), vec2(link.size().x, line_h));
        let lead = format!("{} ", model.lead);
        let inst_color = if model.inst_bad { p.error } else { p.ink };
        let runs = [
            (lead.as_str(), fmt(ui, TypeRole::Ui, Weight::Regular, p.muted)),
            (model.inst.as_str(), fmt(ui, TypeRole::CodeHint, Weight::SemiBold, inst_color)),
        ];
        let laid = one_line(ui, &runs, link_rect.left() - inner.left() - 8.0 * k);
        laid.paint(&painter, pos2(inner.left(), inner.top() + (line_h - laid.size().y) / 2.0), p.muted);
        let response = ui
            .interact(link_rect, ui.id().with("mips-machine-strip-link"), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Show the Machine tab");
        link.paint(&painter, pos2(link_rect.left(), link_rect.top() + (line_h - link.size().y) / 2.0), p.accent);
        if response.hovered() {
            let y = link_rect.center().y + link.size().y / 2.0 - 1.0;
            painter.hline(link_rect.x_range(), y, Stroke::new(1.0, p.accent));
        }
        if response.clicked() {
            cx.act(Action::Focus(Tab::Machine));
        }
        // Line 2: the mini path.
        let row = Rect::from_min_size(pos2(inner.left(), inner.top() + line_h + 6.0 * s), vec2(inner.width(), mini_h));
        let gap = 3.0 * s;
        let arrow_w = 10.0 * k;
        let n = model.path.len() as f32;
        let box_w = ((row.width() - (n - 1.0) * (arrow_w + 2.0 * gap)) / n).max(1.0);
        let mut x = row.left();
        for (i, b) in model.path.iter().enumerate() {
            let r = Rect::from_min_size(pos2(x, row.top()), vec2(box_w, mini_h));
            let (border, bg, fg) = box_colors(b.kind, &p);
            painter.rect_filled(r, 0.0, bg);
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
            let label = if b.part == Part::DataMem && b.value != model::NONE {
                format!("{} {}", b.part.short_name(), b.value)
            } else {
                b.part.short_name().to_string()
            };
            let format = TextFormat { font_id: mini_font.clone(), color: fg, ..Default::default() };
            let laid = one_line(ui, &[(&label, format)], r.width() - 2.0);
            paint_centered(&painter, &laid, r, fg);
            x = r.right();
            if i + 1 < model.path.len() {
                let a = Rect::from_center_size(pos2(x + gap + arrow_w / 2.0, r.center().y), vec2(arrow_w, arrow_w));
                icons::paint(&painter, a, icons::Icon::ArrowRight, p.accent);
                x += arrow_w + 2.0 * gap;
            }
        }
    }
}

/// An accent link painted in a role weight (the tab-bar and strip links).
fn accent_link(ui: &mut Ui, label: &str, weight: Weight, tip: &str) -> egui::Response {
    let p = palette(ui);
    let laid = one_line(ui, &[(label, fmt(ui, TypeRole::Ui, weight, p.accent))], f32::INFINITY);
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::click());
    laid.paint(ui.painter(), rect.min - laid.galley.rect.min.to_vec2(), p.accent);
    if response.hovered() {
        ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, p.accent));
    }
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip)
}

/// The strip under the tabs (RC §6): pad 4/12, Caption, cut with `…`, a
/// 1 px rule below. Returns its bottom.
fn paint_top_strip(ui: &mut Ui, full: Rect, role: Role, text: &str) -> f32 {
    let p = palette(ui);
    let s = metrics(ui).s;
    let c = role.colors(&p);
    let ink = if role == Role::Neutral { p.muted } else { c.ink };
    let pad = vec2(12.0 * s, 4.0 * s);
    let laid = one_line(ui, &[(text, text::format(ui, TypeRole::Caption, ink))], full.width() - 2.0 * pad.x);
    let line_h = text::row_height(ui, TypeRole::Caption);
    let rect = Rect::from_min_size(full.min, vec2(full.width(), line_h + 2.0 * pad.y + 1.0));
    let painter = ui.painter_at(full);
    painter.rect_filled(rect, 0.0, c.bg);
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, c.line));
    laid.paint(&painter, pos2(rect.left() + pad.x, rect.top() + pad.y + (line_h - laid.size().y) / 2.0), ink);
    if elided(&laid) {
        ui.interact(rect, ui.id().with("mips-machine-top-strip"), Sense::hover()).on_hover_text(text);
    }
    rect.bottom()
}

/// Board px → points for this view.
struct Scale {
    /// Chrome (paddings, borders).
    s: f32,
    /// Sans text px.
    k: f32,
}

impl Scale {
    fn px(&self, v: f32) -> f32 {
        v * self.s
    }
}

/// Paint the view into `body`; returns the Reference topic of a clicked part.
fn paint_view(
    ui: &mut Ui,
    painter: &egui::Painter,
    body: Rect,
    model: &MachineModel,
    compact: bool,
) -> Option<&'static str> {
    let p = palette(ui);
    let sc = Scale { s: metrics(ui).s, k: sans_px(ui) };
    // Compact: the 1280 board's 10/12 padding and 9 px gaps, 6 px when the alert chip needs the room.
    let (pad_x, pad_y, gap) = match (compact, model.alert.is_some()) {
        (false, _) => (14.0, 12.0, 10.0),
        (true, false) => (12.0, 10.0, 9.0),
        (true, true) => (12.0, 10.0, 6.0),
    };
    let inner = Rect::from_min_max(
        pos2(body.left() + sc.px(pad_x), body.top() + sc.px(pad_y)),
        pos2(body.right() - sc.px(pad_x), body.bottom() - sc.px(pad_y)),
    );
    if inner.width() <= 0.0 || inner.height() <= 0.0 {
        return None;
    }
    let mut clicked = None;
    let mut y = inner.top();

    // 1. Lead line.
    let line_h = text::row_height(ui, TypeRole::Ui);
    let inst_color = if model.inst_bad { p.error } else { p.ink };
    let lead = format!("{} ", model.lead);
    let tail = if model.tail.is_empty() { String::new() } else { format!(" — {}", model.tail) };
    let runs = [
        (lead.as_str(), fmt(ui, TypeRole::Ui, Weight::Regular, p.muted)),
        (model.inst.as_str(), fmt(ui, TypeRole::CodeHint, Weight::SemiBold, inst_color)),
        (tail.as_str(), fmt(ui, TypeRole::Ui, Weight::Regular, p.muted)),
    ];
    let laid = one_line(ui, &runs, inner.width());
    laid.paint(painter, pos2(inner.left(), y + (line_h - laid.size().y) / 2.0), p.muted);
    if elided(&laid) {
        let r = Rect::from_min_size(pos2(inner.left(), y), vec2(inner.width(), line_h));
        ui.interact(r, ui.id().with("mips-machine-lead"), Sense::hover()).on_hover_text(model.lead_line());
    }
    y += line_h + sc.px(gap);

    // 2. Path.
    let rects = path_rects(&sc, inner, y, model.path.len(), compact);
    for (i, (b, r)) in model.path.iter().zip(&rects).enumerate() {
        paint_box(ui, painter, &sc, *r, b, compact);
        let id = ui.id().with(("mips-machine-part", i));
        let response = ui
            .interact(*r, id, Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(model.tooltip(b.part));
        if response.clicked() {
            clicked = Some(b.part.topic());
        }
        if let Some(next) = rects.get(i + 1) {
            let color = if b.kind == BoxKind::Off { p.off_border } else { p.accent };
            let side = 12.0 * sc.k;
            let a = Rect::from_center_size(pos2((r.right() + next.left()) / 2.0, r.center().y), vec2(side, side));
            icons::paint(painter, a, icons::Icon::ArrowRight, color);
        }
    }
    let path_bottom = rects.first().map_or(y, |r| r.bottom());
    y = path_bottom;

    // 3. Write-back loop.
    if let Some(wb) = &model.write_back {
        let regs = model.path.iter().position(|b| matches!(b.part, Part::Regs | Part::Cp0));
        if let (Some(from), Some(to)) = (regs, model.last_active()) {
            let (left, right) = write_back_span(inner, &rects, from, to);
            let right = right.max(left + sc.px(20.0));
            let top = path_bottom + sc.px(4.0);
            let bottom = top + sc.px(if compact { 12.0 } else { 14.0 });
            let stroke = Stroke::new(sc.px(2.0), p.mem_border);
            let hw = stroke.width / 2.0;
            painter.line_segment([pos2(left + hw, top), pos2(left + hw, bottom - hw)], stroke);
            painter.line_segment([pos2(right - hw, top), pos2(right - hw, bottom - hw)], stroke);
            painter.line_segment([pos2(left, bottom - hw), pos2(right, bottom - hw)], stroke);
            let color = write_back_color(&p);
            let text = wb.text();
            let laid = one_line(ui, &[(&text, fmt(ui, TypeRole::Ui, Weight::SemiBold, color))], inner.width());
            let ty = bottom + sc.px(2.0);
            laid.paint(painter, pos2(inner.center().x - laid.size().x / 2.0, ty), color);
            y = ty + laid.size().y;
        }
    }

    // 5 and 6 (bottom up): bus line, then segments.
    let bus_h = line_h;
    let bus_top = inner.bottom() - bus_h;
    let seg_h = seg_height(ui, &sc, compact);
    let seg_top = bus_top - sc.px(gap) - seg_h;

    // 4. Alert (between the path and the segments).
    if let Some(alert) = &model.alert {
        let top = y + sc.px(gap);
        if compact {
            let short = alert_title(alert);
            let r = Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), top + line_h * 2.0));
            let mut child = ui.new_child(UiBuilder::new().max_rect(r).id_salt("mips-machine-alert-chip"));
            let response = chip(&mut child, &format!("⚠ {short}"), ChipKind::Alert).on_hover_text(alert.as_str());
            y = response.rect.bottom();
        } else {
            y = paint_alert(ui, painter, &sc, inner, top, alert, &p);
        }
    }

    // 5. Segments: at the bottom, but never more than a band of BAND_MAX
    //    under the path in a tall dock (R67); the free room stays below.
    let seg_top = seg_top.min(y + sc.px(BAND_MAX)).max(y + sc.px(gap));
    let seg_rects = seg_rects(&sc, inner, seg_top, seg_h, &model.segments);
    for (i, (seg, r)) in model.segments.iter().zip(&seg_rects).enumerate() {
        paint_segment(ui, painter, *r, seg, &p);
        let id = ui.id().with(("mips-machine-seg", i));
        let response =
            ui.interact(*r, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand).on_hover_text(seg.tooltip());
        if response.clicked() {
            clicked = Some("memory-layout");
        }
    }

    // 6. Bus line.
    let bus_y = seg_top + seg_h + sc.px(gap);
    let muted = fmt(ui, TypeRole::Ui, Weight::Regular, p.muted);
    // The hint goes when compact, and when the bus text would not fit beside it
    // (the wider Phosphor mono): the bus says more than the hint.
    let hint = one_line(ui, &[(model::HOVER_HINT, muted.clone())], inner.width());
    let bus_full = one_line(ui, &[(model.bus.as_str(), muted.clone())], f32::INFINITY).size().x;
    let hint_w = if compact || bus_full + sc.px(12.0) + hint.size().x > inner.width() {
        0.0
    } else {
        let w = hint.size().x;
        hint.paint(painter, pos2(inner.right() - w, bus_y), p.muted);
        w + sc.px(12.0)
    };
    let bus = one_line(ui, &[(model.bus.as_str(), muted)], inner.width() - hint_w);
    bus.paint(painter, pos2(inner.left(), bus_y), p.muted);
    if elided(&bus) {
        let r = Rect::from_min_size(pos2(inner.left(), bus_y), vec2(inner.width() - hint_w, line_h));
        ui.interact(r, ui.id().with("mips-machine-bus"), Sense::hover()).on_hover_text(model.bus.as_str());
    }
    clicked
}

/// Where the write-back bracket starts.
pub const WRITE_BACK_LEFT: f32 = 0.30;
/// How far from the right of the path row the bracket ends when it reaches the last box.
pub const WRITE_BACK_RIGHT_INSET: f32 = 0.06;

/// The write-back bracket's left and right x (R54, the boards' `margin: 0 6% 0 30%`):
/// it starts at 30 % of the path row's width and runs to the centre of the
/// last active box, or to 6 % short of the row's end when that is the last box.
/// `jal` writes `$ra` from the PC side (the last active box is left of Regs):
/// then it joins the two centres.
pub fn write_back_span(row: Rect, rects: &[Rect], regs: usize, last_active: usize) -> (f32, f32) {
    let (a, b) = (rects[regs].center().x, rects[last_active].center().x);
    if last_active < regs {
        return (a.min(b), a.max(b));
    }
    let left = row.left() + WRITE_BACK_LEFT * row.width();
    let right = if last_active + 1 == rects.len() { row.right() - WRITE_BACK_RIGHT_INSET * row.width() } else { b };
    (left.min(a), right)
}

/// The alert's chip text: its first clause (`Store blocked`).
pub fn alert_title(alert: &str) -> String {
    let cut = [": ", " — ", ". ", ", "].iter().filter_map(|sep| alert.find(sep)).min().unwrap_or(alert.len());
    let title = alert[..cut].trim_end_matches('.');
    if title.chars().count() > 48 {
        format!("{}…", title.chars().take(47).collect::<String>())
    } else {
        title.to_string()
    }
}

/// The most room between the path (or its write-back loop and alert) and
/// the segment strip (board px, R67).
pub const BAND_MAX: f32 = 28.0;

/// The narrowest a path box gets in the popped-out window (board px).
pub const POPPED_BOX_MIN: f32 = 120.0;

/// The width that keeps the five boxes at [`POPPED_BOX_MIN`]: boxes, arrows
/// with their gaps, and the 14 px padding.
pub fn popped_min_width(ui: &Ui) -> f32 {
    let sc = Scale { s: metrics(ui).s, k: sans_px(ui) };
    let n = 5.0;
    n * sc.px(POPPED_BOX_MIN) + (n - 1.0) * (12.0 * sc.k + 2.0 * sc.px(4.0)) + 2.0 * sc.px(14.0)
}

/// Height of a box: 2 px border, pad, name and value lines of 15 px.
fn box_height(sc: &Scale, compact: bool) -> f32 {
    let pad = if compact { 5.0 } else { 6.0 };
    2.0 * sc.px(2.0) + 2.0 * sc.px(pad) + 2.0 * 15.0 * sc.k
}

/// The five box rects (flex 1, gap 4, with the arrows between).
fn path_rects(sc: &Scale, inner: Rect, top: f32, n: usize, compact: bool) -> Vec<Rect> {
    let gap = sc.px(if compact { 3.0 } else { 4.0 });
    let arrow = 12.0 * sc.k;
    let n_f = n as f32;
    let room = inner.width() - (n_f - 1.0) * (arrow + 2.0 * gap);
    let w = (room / n_f).max(1.0);
    let h = box_height(sc, compact);
    (0..n)
        .map(|i| {
            let x = inner.left() + i as f32 * (w + arrow + 2.0 * gap);
            Rect::from_min_size(pos2(x, top), vec2(w, h))
        })
        .collect()
}

/// One path box: 2 px border, name (Sans 700 12) over value (Mono 11), centred.
fn paint_box(ui: &Ui, painter: &egui::Painter, sc: &Scale, r: Rect, b: &PathBox, compact: bool) {
    let p = palette(ui);
    let (border, bg, fg) = box_colors(b.kind, &p);
    painter.rect_filled(r, 0.0, bg);
    painter.rect_stroke(r, 0.0, Stroke::new(sc.px(2.0), border), StrokeKind::Inside);
    // The value may use the padding of a narrow box (`0000 0000` at 480 px).
    let inner = r.shrink2(vec2(sc.px(if compact { 1.0 } else { 2.0 }) + sc.px(2.0), sc.px(2.0)));
    let name_font = if compact {
        let f = text::font_weighted(ui, TypeRole::Ui, Weight::Bold);
        FontId::new(f.size * 11.5 / 12.0, f.family)
    } else {
        text::font_weighted(ui, TypeRole::Ui, Weight::Bold)
    };
    let name_fmt = TextFormat { font_id: name_font, color: fg, ..Default::default() };
    let value_fmt = fmt(ui, TypeRole::MonoSmall, Weight::Regular, fg);
    let line = 15.0 * sc.k;
    let name = one_line(ui, &[(b.part.name(), name_fmt)], inner.width());
    let value = one_line(ui, &[(b.value.as_str(), value_fmt)], inner.width());
    let mid = r.center().y;
    let name_rect = Rect::from_center_size(pos2(r.center().x, mid - line / 2.0), vec2(inner.width(), line));
    let value_rect = Rect::from_center_size(pos2(r.center().x, mid + line / 2.0), vec2(inner.width(), line));
    paint_centered(painter, &name, name_rect, fg);
    paint_centered(painter, &value, value_rect, fg);
}

/// The alert box: 2 px `error` border on `error_bg`, pad 6/10, Body 12/17
/// `error_ink`, wrapped.
/// Returns its bottom.
fn paint_alert(ui: &Ui, painter: &egui::Painter, sc: &Scale, inner: Rect, top: f32, text: &str, p: &Palette) -> f32 {
    let pad = vec2(sc.px(10.0), sc.px(6.0));
    let mut format = fmt(ui, TypeRole::Ui, Weight::Regular, p.error_ink);
    format.line_height = Some(17.0 * sc.k);
    let width = inner.width() - 2.0 * pad.x - 2.0 * sc.px(2.0);
    let laid = text::layout_glyphs(ui.ctx(), &[(text, format)], TextWrapping::wrap_at_width(width.max(1.0)));
    let r = Rect::from_min_size(
        pos2(inner.left(), top),
        vec2(inner.width(), laid.size().y + 2.0 * pad.y + 2.0 * sc.px(2.0)),
    );
    painter.rect_filled(r, 0.0, p.error_bg);
    painter.rect_stroke(r, 0.0, Stroke::new(sc.px(2.0), p.error), StrokeKind::Inside);
    laid.paint(painter, pos2(r.left() + pad.x + sc.px(2.0), r.top() + pad.y + sc.px(2.0)), p.error_ink);
    r.bottom()
}

/// Height of a segment box: pad 5, Caption 11 text.
fn seg_height(ui: &Ui, sc: &Scale, compact: bool) -> f32 {
    let font = text::font(ui, TypeRole::Micro);
    let row = ui.ctx().fonts_mut(|f| f.row_height(&font));
    2.0 * sc.px(if compact { 4.0 } else { 5.0 }) + row + 2.0 * sc.px(1.0)
}

/// The segment rects: flex `1 1 1 2 1 1`, gap 4.
fn seg_rects(sc: &Scale, inner: Rect, top: f32, h: f32, segs: &[SegBox]) -> Vec<Rect> {
    let gap = sc.px(4.0);
    let shares: f32 = segs.iter().map(|s| s.kind.grow()).sum();
    let room = inner.width() - gap * (segs.len().saturating_sub(1)) as f32;
    let mut x = inner.left();
    segs.iter()
        .map(|s| {
            let w = (room * s.kind.grow() / shares.max(1.0)).max(1.0);
            let r = Rect::from_min_size(pos2(x, top), vec2(w, h));
            x += w + gap;
            r
        })
        .collect()
}

fn paint_segment(ui: &Ui, painter: &egui::Painter, r: Rect, seg: &SegBox, p: &Palette) {
    let s = metrics(ui).s;
    let (w, border, bg, fg) = seg_colors(seg.state, p);
    painter.rect_filled(r, 0.0, bg);
    painter.rect_stroke(r, 0.0, Stroke::new(w * s, border), StrokeKind::Inside);
    let laid = one_line(ui, &[(seg.label.as_str(), text::format(ui, TypeRole::Micro, fg))], r.width() - 4.0 * s);
    paint_centered(painter, &laid, r, fg);
}
