//! The overview ruler and the horizontal scroll bar of the code area
//! (WA §3.3.5).
//!
//! The ruler replaces the vertical scroll bar: a 14 px strip at the right
//! edge of the code area (`canvas` fill, 1 px `cell_border` on its left), a
//! thumb in `border` inset 2 px, as tall as the visible share of the text (at
//! least 6 px), and a 3 px tick, inset 3 px, at `line / lines` for every
//! error (`error`) and warning (`warn`). Drag the thumb to scroll, click the
//! track to jump there, click a tick to go to its line. It shows when the
//! text is taller than the viewport or has any problem.
//!
//! egui's `ScrollArea::scroll_bar_visibility` hides both bars at once, so
//! the horizontal bar is drawn here too, the same way along x: a track along
//! the bottom with a thumb that drags and a track that jumps.
//!
//! Both work in two steps around the scroll area: [`Bar::interact`] before
//! it (so a new offset shows in the same frame) and [`Bar::paint`] after it
//! (with the offset the scroll area ended up at).

use crate::theme::Palette;
use eframe::egui::{self, Color32, CursorIcon, Id, Rangef, Rect, Sense, Stroke, Ui};
use mips_core::Severity;

/// Board px of the ruler's width.
pub const RULER_PX: f32 = 14.0;
/// Board px of the horizontal bar's height.
pub const HBAR_PX: f32 = 10.0;
/// Board px of the smallest thumb.
pub const MIN_THUMB_PX: f32 = 6.0;
/// Board px a tick is tall.
pub const TICK_PX: f32 = 3.0;

/// Whether the ruler shows: the text is taller than the viewport, or it has a problem.
pub fn shows(content_h: f32, view_h: f32, any_problem: bool) -> bool {
    content_h > view_h + 0.5 || any_problem
}

/// A scroll range mapped onto a track (along one axis).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollMap {
    /// The track, in screen points.
    pub track: Rangef,
    /// Size of the scrolled content.
    pub content: f32,
    /// Size of the viewport.
    pub view: f32,
    /// The current scroll offset.
    pub offset: f32,
    /// The smallest thumb length.
    pub min_thumb: f32,
}

impl ScrollMap {
    /// The largest offset.
    pub fn max_offset(&self) -> f32 {
        (self.content - self.view).max(0.0)
    }

    /// Length of the thumb: the visible share of the track, at least `min_thumb`.
    pub fn thumb_len(&self) -> f32 {
        let share = if self.content > 0.0 { (self.view / self.content).min(1.0) } else { 1.0 };
        (self.track.span() * share).max(self.min_thumb).min(self.track.span())
    }

    /// The thumb on the track.
    pub fn thumb(&self) -> Rangef {
        let len = self.thumb_len();
        let free = self.track.span() - len;
        let max = self.max_offset();
        let start =
            if max > 0.0 { self.track.min + free * (self.offset / max).clamp(0.0, 1.0) } else { self.track.min };
        Rangef::new(start, start + len)
    }

    /// The offset that puts the thumb's centre at `pos` (a click on the track).
    pub fn offset_centred_at(&self, pos: f32) -> f32 {
        let len = self.thumb_len();
        let free = self.track.span() - len;
        if free <= 0.0 {
            return 0.0;
        }
        ((pos - self.track.min - len / 2.0) / free * self.max_offset()).clamp(0.0, self.max_offset())
    }

    /// The offset after dragging the thumb by `delta` from where it was at `start_offset`.
    pub fn offset_dragged(&self, start_offset: f32, delta: f32) -> f32 {
        let free = self.track.span() - self.thumb_len();
        if free <= 0.0 {
            return 0.0;
        }
        (start_offset + delta / free * self.max_offset()).clamp(0.0, self.max_offset())
    }
}

/// A problem mark on the ruler.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tick {
    /// 1-based line.
    pub line: u32,
    pub severity: Severity,
}

/// Where the tick of 1-based `line` of `lines` starts on `track`.
pub fn tick_pos(track: Rangef, line: u32, lines: usize) -> f32 {
    let lines = lines.max(1) as f32;
    track.min + track.span() * ((line.max(1) - 1) as f32 / lines).min(1.0)
}

/// The line of the tick under `pos` (within `slop` of it), nearest first.
pub fn tick_at(track: Rangef, ticks: &[Tick], lines: usize, tick_h: f32, pos: f32, slop: f32) -> Option<u32> {
    ticks
        .iter()
        .map(|t| (t.line, (tick_pos(track, t.line, lines) + tick_h / 2.0 - pos).abs()))
        .filter(|&(_, d)| d <= tick_h / 2.0 + slop)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(line, _)| line)
}

/// What a click or drag on a bar asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BarEvent {
    /// Scroll to this offset.
    Scroll(f32),
    /// Go to this 1-based line (a tick was clicked).
    GotoLine(u32),
}

/// The vertical ruler or the horizontal bar of the code area.
#[derive(Clone, Copy, Debug)]
pub struct Bar {
    pub id: Id,
    pub rect: Rect,
    /// Along y (the ruler) or x (the horizontal bar).
    pub vertical: bool,
    pub map: ScrollMap,
}

/// The press that grabbed a thumb: (offset then, pointer position then).
pub type Grab = Option<(f32, f32)>;

impl Bar {
    fn along(&self, p: egui::Pos2) -> f32 {
        if self.vertical { p.y } else { p.x }
    }

    /// The thumb's rectangle (inset 2 px across the bar; `s` = points per board px).
    pub fn thumb_rect(&self, s: f32) -> Rect {
        let thumb = self.map.thumb();
        let inset = 2.0 * s;
        if self.vertical {
            Rect::from_x_y_ranges(Rangef::new(self.rect.left() + inset, self.rect.right() - inset), thumb)
        } else {
            Rect::from_x_y_ranges(thumb, Rangef::new(self.rect.top() + inset, self.rect.bottom() - inset))
        }
    }

    /// Handle the pointer on the bar: a press on the thumb grabs it, a drag
    /// moves it, a press or drag elsewhere on the track jumps there, and a
    /// click on a tick (ruler only) goes to its line.
    pub fn interact(&self, ui: &Ui, grab: &mut Grab, ticks: &[Tick], lines: usize, s: f32) -> Option<BarEvent> {
        // A pointer-only control: not a Tab stop (the code area scrolls by keyboard).
        let response = ui.interact(self.rect, self.id, Sense::CLICK | Sense::DRAG);
        let pointer = response.interact_pointer_pos().or_else(|| response.hover_pos());
        if response.hovered() || response.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Default);
        }
        let pressed = ui.input(|i| i.pointer.primary_pressed());
        if pressed && response.is_pointer_button_down_on() {
            let pos = pointer.map(|p| self.along(p));
            let on_thumb = pointer.is_some_and(|p| self.thumb_rect(s).expand(1.0).contains(p));
            *grab = pos.filter(|_| on_thumb).map(|pos| (self.map.offset, pos));
        }
        if !response.is_pointer_button_down_on() && !response.clicked() {
            *grab = None;
        }
        let pos = pointer.map(|p| self.along(p))?;
        if response.clicked() {
            let tick = self.vertical.then(|| tick_at(self.map.track, ticks, lines, TICK_PX * s, pos, 2.0 * s));
            if let Some(Some(line)) = tick {
                return Some(BarEvent::GotoLine(line));
            }
            if grab.is_none() {
                return Some(BarEvent::Scroll(self.map.offset_centred_at(pos)));
            }
        }
        if response.dragged() || (pressed && response.is_pointer_button_down_on()) {
            return Some(BarEvent::Scroll(match *grab {
                Some((offset, from)) => self.map.offset_dragged(offset, pos - from),
                None => self.map.offset_centred_at(pos),
            }));
        }
        None
    }

    /// Paint the bar with the scroll offset the area ended up at: the track,
    /// its rule, the thumb and (ruler only) the ticks.
    pub fn paint(&self, ui: &Ui, offset: f32, ticks: &[Tick], lines: usize, s: f32, p: &Palette) {
        let painter = ui.painter();
        painter.rect_filled(self.rect, 0.0, p.canvas);
        let rule = Stroke::new(1.0, p.cell_border);
        if self.vertical {
            painter.vline(self.rect.left() + 0.5, self.rect.y_range(), rule);
        } else {
            painter.hline(self.rect.x_range(), self.rect.top() + 0.5, rule);
        }
        let bar = Bar { map: ScrollMap { offset, ..self.map }, ..*self };
        painter.rect_filled(bar.thumb_rect(s), 0.0, p.border);
        if !self.vertical {
            return;
        }
        let tick_h = TICK_PX * s;
        let x = Rangef::new(self.rect.left() + 3.0 * s, self.rect.right() - 3.0 * s);
        // Warnings first, so an error on a nearby line stays on top.
        for severity in [Severity::Warning, Severity::Error] {
            let color: Color32 = if severity == Severity::Error { p.error } else { p.warn };
            for t in ticks.iter().filter(|t| t.severity == severity) {
                let y = tick_pos(self.map.track, t.line, lines).min(self.map.track.max - tick_h);
                painter.rect_filled(Rect::from_x_y_ranges(x, Rangef::new(y, y + tick_h)), 0.0, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(offset: f32) -> ScrollMap {
        // A 1,000 pt text in a 250 pt viewport on a 500 pt track.
        ScrollMap { track: Rangef::new(100.0, 600.0), content: 1000.0, view: 250.0, offset, min_thumb: 6.0 }
    }

    #[test]
    fn the_thumb_shows_the_visible_share() {
        assert_eq!(map(0.0).thumb(), Rangef::new(100.0, 225.0));
        assert_eq!(map(750.0).thumb(), Rangef::new(475.0, 600.0), "at the end");
        assert_eq!(map(375.0).thumb(), Rangef::new(287.5, 412.5), "half way");
        // A huge text still has a thumb you can grab.
        let huge = ScrollMap { content: 1_000_000.0, ..map(0.0) };
        assert_eq!(huge.thumb_len(), 6.0);
        // Text that fits: the thumb fills the track and nothing scrolls.
        let fits = ScrollMap { content: 200.0, ..map(0.0) };
        assert_eq!(fits.thumb(), Rangef::new(100.0, 600.0));
        assert_eq!(fits.offset_centred_at(400.0), 0.0);
    }

    #[test]
    fn clicks_and_drags_map_to_offsets() {
        let m = map(0.0);
        // A click centres the thumb on the pointer: the middle of the track is the middle of the text.
        assert_eq!(m.offset_centred_at(350.0), 375.0);
        assert_eq!(m.offset_centred_at(100.0), 0.0, "clamped at the top");
        assert_eq!(m.offset_centred_at(600.0), 750.0, "clamped at the end");
        // Dragging the thumb by the free track moves the text by its whole range.
        assert_eq!(m.offset_dragged(0.0, 375.0), 750.0);
        assert_eq!(m.offset_dragged(375.0, -37.5), 300.0);
        assert_eq!(m.offset_dragged(700.0, 500.0), 750.0);
    }

    #[test]
    fn ticks_sit_at_their_share_of_the_lines() {
        let track = Rangef::new(0.0, 1000.0);
        assert_eq!(tick_pos(track, 1, 100), 0.0);
        assert_eq!(tick_pos(track, 51, 100), 500.0);
        assert_eq!(tick_pos(track, 100, 100), 990.0);
        let ticks = [Tick { line: 51, severity: Severity::Error }, Tick { line: 60, severity: Severity::Warning }];
        assert_eq!(tick_at(track, &ticks, 100, 3.0, 501.0, 2.0), Some(51));
        assert_eq!(tick_at(track, &ticks, 100, 3.0, 592.0, 2.0), Some(60));
        assert_eq!(tick_at(track, &ticks, 100, 3.0, 550.0, 2.0), None, "the track between ticks");
    }

    #[test]
    fn the_ruler_shows_for_long_text_or_problems() {
        assert!(shows(1000.0, 500.0, false));
        assert!(shows(100.0, 500.0, true));
        assert!(!shows(100.0, 500.0, false));
    }
}
