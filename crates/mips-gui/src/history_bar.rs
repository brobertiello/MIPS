//! The Run stage's 30 px history bar (RC §5): the recorded steps on a track,
//! the knob at the current step, the hatched recorded future, breakpoint
//! ticks and the label of [`story::history_label`]. Pressing or dragging on
//! the track rewinds (`Action::RewindTo`, at most one seek per frame); the
//! shell performs the seek.

use crate::breakpoint_list::BreakpointBook;
use crate::panels::Action;
use crate::panels::code_view::story::{self, StoryCtx};
use crate::run_controls::BACK_HISTORY_OFF_NOTE;
use crate::run_loop::group_thousands;
use crate::run_state::{Phase, RunView};
use crate::settings::Settings;
use crate::theme::{Palette, palette};
use crate::wb::{self, TypeRole};
use crate::workbench::LayoutMode;
use eframe::egui::{Color32, Painter, Rect, Sense, Stroke, Ui, pos2, vec2};
use mips_core::Machine;
use std::sync::Arc;

/// What the history bar reads.
pub struct HistoryBarCtx<'a> {
    pub machine: &'a Machine,
    pub run_view: &'a RunView,
    pub settings: &'a Settings,
}

/// Gap between the title, the track and the label.
const GAP: f32 = 12.0;
/// Height of the track.
const TRACK_H: f32 = 12.0;
/// The knob: width, and how far it reaches above and below the track.
const KNOB_W: f32 = 4.0;
const KNOB_OVER: f32 = 4.0;
/// Width of a breakpoint tick.
const TICK_W: f32 = 2.0;
/// The hatch: one 4 px stripe every 8 px, measured across the 45° stripes.
const HATCH_PERIOD: f32 = 8.0;
const HATCH_STRIPE: f32 = 4.0;
/// The narrowest track still drawn.
const MIN_TRACK: f32 = 24.0;

/// The hover text of the track while a run is in progress.
pub const RUNNING_TIP: &str = "Pause (F6) to rewind";
/// The hover title of the track with the history off.
pub const HISTORY_OFF_TIP: &str = "Step back is off: set a history limit above 0 in Settings.";

/// The step at screen `x` on `track`, for a bar spanning `[first, end]`.
pub fn step_at(x: f32, track: Rect, first: u64, end: u64) -> u64 {
    if track.width() <= 0.0 || end <= first {
        return first;
    }
    let frac = f64::from(((x - track.left()) / track.width()).clamp(0.0, 1.0));
    first + (frac * (end - first) as f64).round() as u64
}

/// The screen `x` of `step` on `track`, for a bar spanning `[first, end]`.
pub fn x_of(step: u64, track: Rect, first: u64, end: u64) -> f32 {
    if end <= first {
        return track.left();
    }
    let frac = (step.clamp(first, end) - first) as f64 / (end - first) as f64;
    track.left() + frac as f32 * track.width()
}

/// Draw the bar; returns `Action::RewindTo(step)` while the track is pressed or dragged.
pub fn show(ui: &mut Ui, cx: &HistoryBarCtx) -> Option<Action> {
    let p = palette(ui);
    let m = wb::metrics(ui);
    let s = m.s;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), m.history_h), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, p.panel);
    let border = p.frame;
    painter.hline(rect.x_range(), rect.top() + border.width / 2.0, border);

    let book = BreakpointBook::default();
    let story = StoryCtx {
        machine: cx.machine,
        situation: &cx.run_view.situation,
        run_view: cx.run_view,
        breakpoints: &book,
        settings: cx.settings,
    };
    let label = story::history_label(&story);
    // The page gutter, as the status bar's padding: 20 px wide, 16 px in the
    // 1280 and 1024 layouts (WbNarrow).
    let pad = LayoutMode::of(ui.ctx().content_rect().width()).gutter();
    let content =
        Rect::from_min_max(pos2(rect.left() + pad, rect.top() + border.width), pos2(rect.right() - pad, rect.bottom()));
    let cy = content.center().y;

    // HISTORY, at the left.
    let title = painter.layout_job(wb::text::job(ui, TypeRole::Section, "HISTORY", p.ink));
    let title_rect = Rect::from_min_size(pos2(content.left(), cy - title.size().y / 2.0), title.size());
    painter.galley(title_rect.min, title.clone(), p.ink);

    // The label, at the right ("▓" is painted as a swatch).
    let parts = Label::layout(ui, &painter, &label, p.ink, content.height());
    let label_rect = Rect::from_min_size(
        pos2(content.right() - parts.width, cy - parts.height / 2.0),
        vec2(parts.width, parts.height),
    );
    parts.paint(&painter, label_rect, &p);

    // The track, in between.
    let left = title_rect.right() + GAP * s;
    let right = label_rect.left() - GAP * s;
    if right - left < MIN_TRACK * s {
        return None;
    }
    let track = Rect::from_min_max(pos2(left, cy - TRACK_H * s / 2.0), pos2(right, cy + TRACK_H * s / 2.0));
    track_ui(ui, cx, &painter, &p, s, track)
}

/// The track: fill, hatch, ticks, knob, and the press/drag to rewind.
fn track_ui(ui: &mut Ui, cx: &HistoryBarCtx, painter: &Painter, p: &Palette, s: f32, track: Rect) -> Option<Action> {
    let machine = cx.machine;
    let now = machine.stats.instructions;
    let (first, end) = story::history_range(machine, cx.run_view);
    let newest = cx.run_view.newest_step.max(now);
    let off = machine.history.limit() == 0;
    let running = matches!(cx.run_view.situation.phase, Phase::Running { .. });

    painter.rect_filled(track, 0.0, p.raised);
    if off {
        hatch(painter, track, p);
    } else if newest > now {
        hatch(painter, Rect::from_min_max(pos2(x_of(now, track, first, end), track.top()), track.max), p);
    }
    for &(step, _) in &cx.run_view.hit_steps {
        if step >= first && step <= end {
            let x = x_of(step, track, first, end);
            let tick =
                Rect::from_min_max(pos2(x - TICK_W * s / 2.0, track.top()), pos2(x + TICK_W * s / 2.0, track.bottom()));
            painter.rect_filled(tick, 0.0, p.accent);
        }
    }
    // Disabled when nothing is recorded, behind or ahead (rewound to step 0 keeps a future).
    let knob_color = if off || newest <= first { p.disabled } else { p.label };
    let knob = |x: f32| {
        Rect::from_min_max(pos2(x - KNOB_W * s, track.top() - KNOB_OVER * s), pos2(x, track.bottom() + KNOB_OVER * s))
    };
    // The knob's right edge marks the step (at step 0 it stands just left of the track).
    let knob_x = if off { track.left() } else { x_of(now, track, first, end) };
    painter.rect_filled(knob(knob_x), 0.0, knob_color);

    // Pressing or dragging seeks; hovering shows a ghost knob.
    let interactive = !off && !running && machine.program.is_some() && newest > first;
    let hit = track.expand2(vec2(0.0, (KNOB_OVER + 2.0) * s));
    let id = ui.id().with("history-track");
    let sense = if interactive { Sense::click_and_drag() } else { Sense::hover() };
    let response = ui.interact(hit, id, sense);
    if !interactive {
        if running {
            let _ = response.on_hover_text(RUNNING_TIP);
        } else if off {
            wb::tooltip::dark(&response, HISTORY_OFF_TIP, BACK_HISTORY_OFF_NOTE);
        }
        return None;
    }
    let mut action = None;
    let pressed = response.is_pointer_button_down_on() || response.clicked() || response.dragged();
    if let Some(pos) = response.interact_pointer_pos().filter(|_| pressed) {
        let step = step_at(pos.x, track, first, end).min(newest);
        if step != now {
            action = Some(Action::RewindTo(step));
        }
    }
    if let Some(pos) = response.hover_pos() {
        let step = step_at(pos.x, track, first, end).min(newest);
        if !pressed {
            let x = x_of(step, track, first, end);
            painter.rect_filled(knob(x), 0.0, p.label.gamma_multiply(0.45));
        }
        let _ = response.on_hover_text_at_pointer(format!("step {}", group_thousands(step)));
    }
    action
}

/// 45° stripes over `rect` (`cell_border` on `raised`), as the recorded future.
fn hatch(painter: &Painter, rect: Rect, p: &Palette) {
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return;
    }
    let clip = painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    clip.rect_filled(rect, 0.0, p.raised);
    // Stripes run from top-left to bottom-right (CSS `repeating-linear-gradient(45deg, …)`).
    let step = HATCH_PERIOD * std::f32::consts::SQRT_2;
    let width = HATCH_STRIPE;
    let h = rect.height();
    let mut x = rect.left() - h - step;
    while x < rect.right() + step {
        clip.line_segment([pos2(x, rect.top()), pos2(x + h, rect.bottom())], Stroke::new(width, p.cell_border));
        x += step;
    }
}

/// The bar's label, split around the `▓` legend swatch.
struct Label {
    before: Arc<eframe::egui::Galley>,
    after: Option<Arc<eframe::egui::Galley>>,
    swatch: eframe::egui::Vec2,
    width: f32,
    height: f32,
}

impl Label {
    fn layout(ui: &Ui, painter: &Painter, text: &str, color: Color32, room: f32) -> Self {
        let lay = |t: &str| painter.layout_job(wb::text::job(ui, TypeRole::Values, t, color));
        let (before, after) = match text.split_once('▓') {
            Some((a, b)) => (lay(a), Some(lay(b))),
            None => (lay(text), None),
        };
        let font = wb::text::font(ui, TypeRole::Values);
        // As tall as the board's `▓` (nearly the bar), one character wide.
        let swatch =
            if after.is_some() { vec2(font.size * 0.6, (font.size * 1.85).min(room - 4.0)) } else { vec2(0.0, 0.0) };
        let width = before.size().x + swatch.x + after.as_ref().map_or(0.0, |g| g.size().x);
        let height = before.size().y.max(swatch.y);
        Self { before, after, swatch, width, height }
    }

    fn paint(&self, painter: &Painter, rect: Rect, p: &Palette) {
        let cy = rect.center().y;
        let mut x = rect.left();
        painter.galley(pos2(x, cy - self.before.size().y / 2.0), self.before.clone(), p.ink);
        x += self.before.size().x;
        if let Some(after) = &self.after {
            // The legend swatch: a dense block in the text colour, as the board's `▓`.
            let sw = Rect::from_center_size(pos2(x + self.swatch.x / 2.0, cy), self.swatch);
            painter.rect_filled(sw, 0.0, p.ink);
            let mut y = sw.top() + 1.0;
            while y < sw.bottom() {
                painter.hline(sw.x_range(), y + 0.5, Stroke::new(1.0, p.panel.gamma_multiply(0.6)));
                y += 2.0;
            }
            x += self.swatch.x;
            painter.galley(pos2(x, cy - after.size().y / 2.0), after.clone(), p.ink);
        }
    }
}

#[cfg(test)]
mod tests;
