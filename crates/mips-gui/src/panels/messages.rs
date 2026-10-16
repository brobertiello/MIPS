//! Assembler diagnostics and runtime messages (clickable to jump to source).
//! OWNED BY: editor agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct MessagesPanel {}

impl MessagesPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("MessagesPanel - not implemented yet");
    }
}