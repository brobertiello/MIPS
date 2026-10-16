//! Label / symbol table.
//! OWNED BY: execute agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct SymbolsPanel {}

impl SymbolsPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("SymbolsPanel - not implemented yet");
    }
}