//! A headless frame runner for panel smoke tests: drives real egui frames
//! (layout, text, textures, input events) without a window or GPU, so the
//! panels' drawing code is exercised for panics and its input handling can
//! be checked.

use crate::document::Document;
use crate::panels::{Action, MessageLog, Nav, PanelCtx, RunInfo};
use crate::settings::Settings;
use eframe::egui;
use mips_core::{Machine, MachineConfig};

/// Everything a panel needs, owned, plus an egui context.
pub struct Harness {
    pub ctx: egui::Context,
    pub machine: Machine,
    pub doc: Document,
    pub settings: Settings,
    pub log: MessageLog,
    pub run: RunInfo,
    pub nav: Nav,
    pub actions: Vec<Action>,
    pub screen: egui::Vec2,
    /// Every text painted in the last frame (only visible text is painted).
    pub texts: Vec<String>,
    frame: u32,
}

impl Default for Harness {
    fn default() -> Self {
        Self::new()
    }
}

impl Harness {
    /// Default state: an idle machine, default settings, a 1000×700 screen.
    pub fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            machine: Machine::new(MachineConfig::default()),
            doc: Document::new(String::new(), None),
            settings: Settings::default(),
            log: MessageLog::default(),
            run: RunInfo::default(),
            nav: Nav::default(),
            actions: Vec::new(),
            screen: egui::vec2(1000.0, 700.0),
            texts: Vec::new(),
            frame: 0,
        }
    }

    /// Run one frame delivering `events`; `draw` gets a ui covering the
    /// whole screen and a [`PanelCtx`] over the harness state.
    pub fn frame(&mut self, events: Vec<egui::Event>, mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx)) {
        self.frame += 1;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.screen)),
            time: Some(self.frame as f64 / 60.0),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            let mut cx = PanelCtx {
                machine: &mut self.machine,
                doc: &mut self.doc,
                settings: &mut self.settings,
                log: &mut self.log,
                run: &self.run,
                nav: &mut self.nav,
                actions: &mut self.actions,
            };
            draw(ui, &mut cx);
        });
        self.texts.clear();
        for clipped in std::mem::take(&mut output.shapes) {
            collect_text(&clipped.shape, &mut self.texts);
        }
        output.drop_without_applying_deltas();
    }

    /// The texts painted in the last frame, one per line.
    pub fn painted(&self) -> String {
        self.texts.join("\n")
    }

    /// Run `n` frames without input.
    pub fn frames(&mut self, n: usize, mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx)) {
        for _ in 0..n {
            self.frame(Vec::new(), &mut draw);
        }
    }
}

fn collect_text(shape: &egui::Shape, out: &mut Vec<String>) {
    match shape {
        egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| collect_text(s, out)),
        _ => {}
    }
}

/// A key press event.
pub fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
}

/// Typed text.
pub fn text(s: &str) -> egui::Event {
    egui::Event::Text(s.to_string())
}
