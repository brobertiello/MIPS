//! Assemble dock Encoding tab: how the selected instruction is encoded.
//!
//! Transitional (HOOKS): the tab wraps its own Inspector ([`InspectorPanel`]),
//! which follows the Listing's selection (`nav.inspect_addr`), until
//! A-LABELS-ENC builds the designed tab (wave 6).

use super::inspector::InspectorPanel;
use super::{PanelCtx, TabBadge};
use eframe::egui::Ui;

/// The Encoding tab of the Assemble dock.
#[derive(Default)]
pub struct EncodingPanel {
    inspector: InspectorPanel,
}

impl std::fmt::Debug for EncodingPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EncodingPanel").finish_non_exhaustive()
    }
}

impl EncodingPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        ui.push_id("encoding", |ui| self.inspector.ui(ui, cx));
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
    use mips_core::layout::TEXT_BASE;

    #[test]
    fn shows_the_instruction_the_listing_selected() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = EncodingPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("addiu"), "the PC's instruction: {text}");
        // A Listing selection (`nav.inspect_addr`) is shown and consumed.
        h.nav.inspect_addr = Some(TEXT_BASE + 12);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("lw"), "{text}");
        assert_eq!(h.nav.inspect_addr, None);
    }
}
