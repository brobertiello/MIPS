//! Assemble dock Encoding tab: how the selected instruction is encoded.

use super::{PanelCtx, Tab, TabBadge};
use eframe::egui::Ui;

/// The Encoding tab of the Assemble dock. Stub → HOOKS: a placeholder notice until the owner builds it.
#[derive(Debug, Default)]
pub struct EncodingPanel;

impl EncodingPanel {
    pub fn new() -> Self {
        Self
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        // stub → HOOKS
        let _ = cx;
        super::placeholder(ui, Tab::Encoding);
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
