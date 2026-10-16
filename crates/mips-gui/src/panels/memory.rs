//! Memory hex viewer with segment navigation, formats, ASCII and write highlighting.
//! OWNED BY: state agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct MemoryPanel {}

impl MemoryPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("MemoryPanel - not implemented yet");
    }
}