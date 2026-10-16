//! Keyboard & display MMIO simulator.
//! OWNED BY: devices/reference agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct KeyboardPanel {}

impl KeyboardPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("KeyboardPanel - not implemented yet");
    }
}