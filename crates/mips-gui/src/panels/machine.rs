//! Run Machine tab (data path, write-back, bus) and the narrow machine strip.

pub mod model;

use super::{PanelCtx, Tab, TabBadge};
use eframe::egui::Ui;

/// The Machine tab of the Run dock. Stub → R-MACHINE: a placeholder notice until the owner builds it.
#[derive(Debug, Default)]
pub struct MachinePanel;

impl MachinePanel {
    pub fn new() -> Self {
        Self
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        // stub → R-MACHINE
        let _ = cx;
        super::placeholder(ui, Tab::Machine);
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

    /// The one-line Machine strip of the Compact Run layout.
    pub fn strip(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        // stub → R-MACHINE
        let _ = (ui, cx);
    }
}
