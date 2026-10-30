//! Assemble dock Memory layout tab: the segments the program occupies.

use super::{PanelCtx, Tab, TabBadge};
use eframe::egui::Ui;

/// The Memory layout tab of the Assemble dock. Stub → A-REPORT: a placeholder notice until the owner builds it.
#[derive(Debug, Default)]
pub struct LayoutMapPanel;

impl LayoutMapPanel {
    pub fn new() -> Self {
        Self
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        // stub → A-REPORT
        let _ = cx;
        super::placeholder(ui, Tab::MemoryLayout);
    }

    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}
