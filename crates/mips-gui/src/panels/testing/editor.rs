//! Headless egui harness for exercising panels in unit tests: owns every
//! piece of state a [`PanelCtx`] borrows and runs whole frames with
//! synthetic input events.

use super::TestCtx;
use crate::document::Document;
use crate::panels::PanelCtx;
use eframe::egui::{self, Key, Modifiers, Pos2, Rect, vec2};

pub struct Harness {
    pub ctx: egui::Context,
    /// The state the panel context borrows (`h.machine`, `h.nav`, … through `Deref`).
    pub t: TestCtx,
    /// Modifier keys held during the next frames.
    pub modifiers: Modifiers,
    time: f64,
}

impl Harness {
    pub fn new(text: &str) -> Self {
        let ctx = egui::Context::default();
        super::install(&ctx);
        let t = TestCtx { doc: Document::new(text.to_string(), None), ..TestCtx::new() };
        Self { ctx, t, modifiers: Modifiers::NONE, time: 0.0 }
    }

    /// Run one frame (1000×700 points) with `events`, drawing with `draw`.
    pub fn frame(&mut self, events: Vec<egui::Event>, mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx)) {
        self.time += 1.0 / 60.0;
        let mut all_events = vec![egui::Event::ModifiersChanged(self.modifiers)];
        all_events.extend(events);
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
            time: Some(self.time),
            events: all_events,
            ..Default::default()
        };
        let Self { ctx, t, .. } = self;
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = t.cx();
            draw(ui, &mut cx);
        });
        output.textures_delta.clear();
    }
}

impl std::ops::Deref for Harness {
    type Target = TestCtx;

    fn deref(&self) -> &TestCtx {
        &self.t
    }
}

impl std::ops::DerefMut for Harness {
    fn deref_mut(&mut self) -> &mut TestCtx {
        &mut self.t
    }
}

/// A key press event.
pub fn key(key: Key, modifiers: Modifiers) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }
}

/// Move the pointer to `pos`, then press and release `button` there, one frame each.
pub fn click(
    h: &mut Harness,
    pos: egui::Pos2,
    button: egui::PointerButton,
    mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx),
) {
    let modifiers = h.modifiers;
    h.frame(vec![egui::Event::PointerMoved(pos)], &mut draw);
    h.frame(vec![egui::Event::PointerButton { pos, button, pressed: true, modifiers }], &mut draw);
    h.frame(vec![egui::Event::PointerButton { pos, button, pressed: false, modifiers }], &mut draw);
}
