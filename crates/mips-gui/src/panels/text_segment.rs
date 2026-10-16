//! Assembled text segment table: breakpoint, address, machine code, basic instruction, source.
//! OWNED BY: execute agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct TextSegmentPanel {}

impl TextSegmentPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("TextSegmentPanel - not implemented yet");
    }
}