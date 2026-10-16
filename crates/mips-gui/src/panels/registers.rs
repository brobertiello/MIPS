//! GPR, FPU and CP0 register views with formats, change highlighting and editing.
//! OWNED BY: state agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct RegistersPanel {}

impl RegistersPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("RegistersPanel - not implemented yet");
    }
}