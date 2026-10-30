//! Run Variables tab: the program's variables with live values.
//!
//! Transitional (HOOKS): the tab wraps its own Labels & Variables panel
//! ([`SymbolsPanel`]) until B-VARS builds the live view (wave 7).

use super::symbols::SymbolsPanel;
use super::{PanelCtx, TabBadge};
use eframe::egui::Ui;

/// The Variables tab of the Run dock.
#[derive(Default)]
pub struct VariablesPanel {
    symbols: SymbolsPanel,
}

impl std::fmt::Debug for VariablesPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("VariablesPanel").finish_non_exhaustive()
    }
}

impl VariablesPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        ui.push_id("variables", |ui| self.symbols.ui(ui, cx));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::testing::paint::{Harness, loaded_machine, sample_program};

    #[test]
    fn lists_the_programs_labels_and_variables() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = VariablesPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("msg") && text.contains("loop") && text.contains("0x10010000"), "{text}");
    }
}
