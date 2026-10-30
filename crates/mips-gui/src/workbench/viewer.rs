//! The dock's tab viewer: draws each tab with its panel.

use crate::menus::tab_description;
use crate::panels::{PanelCtx, Panels, Tab};
use eframe::egui;
use egui_dock::TabViewer;

/// Draws each dock tab with its panel.
pub struct Viewer<'a> {
    pub panels: &'a mut Panels,
    pub cx: PanelCtx<'a>,
}

impl TabViewer for Viewer<'_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::new(("mips-tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        tab.title().into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        let cx = &mut self.cx;
        let p = &mut *self.panels;
        match tab {
            Tab::Editor => p.editor.ui(ui, cx),
            Tab::TextSegment => p.text_segment.ui(ui, cx),
            Tab::Inspector => p.inspector.ui(ui, cx),
            Tab::Registers => p.registers.ui(ui, cx),
            Tab::Memory => p.memory.ui(ui, cx),
            Tab::Console => p.console.ui(ui, cx),
            Tab::Messages => p.messages.ui(ui, cx),
            Tab::Symbols => p.symbols.ui(ui, cx),
            Tab::Reference => p.reference.ui(ui, cx),
            Tab::Pipeline => p.pipeline.ui(ui, cx),
            Tab::Bitmap => p.bitmap.ui(ui, cx),
            Tab::Keyboard => p.keyboard.ui(ui, cx),
        }
    }

    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        response.clone().on_hover_text(tab_description(*tab));
    }

    /// Panels manage their own scroll areas.
    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        [false, false]
    }
}
