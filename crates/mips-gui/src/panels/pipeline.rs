//! 5-stage pipeline diagram with hazards, stalls and forwarding.
//! OWNED BY: pipeline agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct PipelinePanel {}

impl PipelinePanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("PipelinePanel - not implemented yet");
    }
}