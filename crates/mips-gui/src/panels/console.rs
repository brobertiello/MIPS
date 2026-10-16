//! Program console: output and input prompts.
//! OWNED BY: devices/reference agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct ConsolePanel {}

impl ConsolePanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("ConsolePanel - not implemented yet");
    }
}