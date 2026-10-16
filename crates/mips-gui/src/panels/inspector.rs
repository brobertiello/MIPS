//! Instruction inspector: bit-field breakdown, binary/hex, meaning and live operand values.
//! OWNED BY: execute agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct InspectorPanel {}

impl InspectorPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("InspectorPanel - not implemented yet");
    }
}