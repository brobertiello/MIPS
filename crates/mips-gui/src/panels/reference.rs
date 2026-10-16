//! Built-in MIPS reference browser with search.
//! OWNED BY: devices/reference agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct ReferencePanel {}

impl ReferencePanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("ReferencePanel - not implemented yet");
    }
}