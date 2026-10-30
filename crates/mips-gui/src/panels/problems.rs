//! Write dock Problems tab: errors, warnings and lints with their quick fixes.

use super::{PanelCtx, Tab, TabBadge};
use eframe::egui::Ui;

/// The Problems tab of the Write dock. Stub → W-DOCK: a placeholder notice until the owner builds it.
#[derive(Debug, Default)]
pub struct ProblemsPanel;

impl ProblemsPanel {
    pub fn new() -> Self {
        Self
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        // stub → W-DOCK
        let _ = cx;
        super::placeholder(ui, Tab::Problems);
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
