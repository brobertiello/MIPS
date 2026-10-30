//! The keyboard focus ring (SS §3.10): shown only after keyboard navigation.
//!
//! [`track`] runs once per frame (before the widgets): a Tab, Shift+Tab or
//! arrow key turns keyboard navigation on, any pointer press turns it off.
//! Every kit control that takes Tab focus calls [`ring`] (or [`ring_rect`] for
//! a part of itself), so the ring appears only for keyboard users.

use super::table::dashed_rect;
use crate::theme::Palette;
use eframe::egui::{Context, CornerRadius, Event, Id, Key, Painter, Rect, Response, Stroke, StrokeKind, Ui};

/// Width of the ring and of the gap between it and the control (px).
pub const RING_W: f32 = 2.0;

fn nav_id() -> Id {
    Id::new("wb-keyboard-nav")
}

/// Whether this frame's events move the focus by keyboard (`Some(true)`), by
/// pointer (`Some(false)`) or not at all (`None`). The last such event wins.
fn nav_change(events: &[Event]) -> Option<bool> {
    let mut change = None;
    for event in events {
        match event {
            Event::Key {
                key: Key::Tab | Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight,
                pressed: true,
                ..
            } => change = Some(true),
            Event::PointerButton { pressed: true, .. } => change = Some(false),
            _ => {}
        }
    }
    change
}

/// Note this frame's Tab / arrow keys and pointer presses (once per frame).
pub fn track(ctx: &Context) {
    if let Some(on) = ctx.input(|i| nav_change(&i.events)) {
        ctx.data_mut(|d| d.insert_temp(nav_id(), on));
    }
}

/// Whether the keyboard was used to move the focus since the last pointer press.
pub fn keyboard_nav(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(nav_id())).unwrap_or(false)
}

/// Paint the focus ring around a focused control (keyboard navigation only).
pub fn ring(ui: &Ui, response: &Response) {
    if response.has_focus() && keyboard_nav(ui.ctx()) {
        ring_rect(ui.painter(), response.rect, &crate::theme::palette(ui));
    }
}

/// [`ring`] around a part of a control (a checkbox's box, one segment).
pub fn ring_part(ui: &Ui, response: &Response, part: Rect) {
    if response.has_focus() && keyboard_nav(ui.ctx()) {
        ring_rect(ui.painter(), part, &crate::theme::palette(ui));
    }
}

/// The outer edge of the ring: 2 px outside `rect` beyond a 2 px gap, or, when
/// that would be clipped (a control flush with its frame), inset onto the
/// control's own 2 px edge.
pub fn ring_bounds(rect: Rect, clip: Rect) -> Rect {
    let outside = rect.expand(2.0 * RING_W);
    if clip.contains_rect(outside) { outside } else { rect }
}

/// Paint the focus ring around `rect`: 2 px outline, 2 px gap, focus colour,
/// dashed 3/3 in Phosphor.
pub fn ring_rect(painter: &Painter, rect: Rect, p: &Palette) {
    let bounds = ring_bounds(rect, painter.clip_rect());
    let stroke = Stroke::new(RING_W, p.focus);
    if p.focus_dashed {
        dashed_rect(painter, bounds.shrink(RING_W / 2.0), stroke);
    } else {
        let radius = CornerRadius::same(p.btn_radius.saturating_add(4));
        painter.rect_stroke(bounds, radius, stroke, StrokeKind::Inside);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Modifiers, PointerButton, pos2};

    fn key(key: Key) -> Event {
        Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }
    }

    fn press() -> Event {
        Event::PointerButton {
            pos: pos2(1.0, 1.0),
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn keys_turn_navigation_on_and_pointer_presses_off() {
        assert_eq!(nav_change(&[]), None);
        assert_eq!(nav_change(&[key(Key::Tab)]), Some(true));
        assert_eq!(nav_change(&[key(Key::ArrowDown)]), Some(true));
        assert_eq!(nav_change(&[key(Key::A)]), None);
        assert_eq!(nav_change(&[key(Key::Tab), press()]), Some(false));
        assert_eq!(nav_change(&[press(), key(Key::Tab)]), Some(true));
    }

    #[test]
    fn the_ring_insets_when_it_would_be_clipped() {
        let rect = Rect::from_min_max(pos2(10.0, 10.0), pos2(50.0, 30.0));
        let roomy = Rect::from_min_max(pos2(0.0, 0.0), pos2(100.0, 100.0));
        assert_eq!(ring_bounds(rect, roomy), rect.expand(4.0));
        let tight = rect.expand(1.0);
        assert_eq!(ring_bounds(rect, tight), rect);
    }
}
