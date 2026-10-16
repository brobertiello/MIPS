//! Source code editor with syntax highlighting, line numbers, breakpoint gutter, error markers and find/replace.
//! OWNED BY: editor agent - see DESIGN.md. This is a stub; keep the public API.

use super::PanelCtx;
use eframe::egui;

#[derive(Default)]
pub struct EditorPanel {}

impl EditorPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = cx;
        ui.label("EditorPanel - not implemented yet");
    }
}