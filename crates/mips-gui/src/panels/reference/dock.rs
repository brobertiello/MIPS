//! The Reference dock tab, which hosts a [`ReferenceBrowser`].

use super::ReferenceBrowser;
use crate::panels::PanelCtx;
use crate::panels::TabBadge;
use eframe::egui::Ui;

/// The Reference tab of the dock. It wraps a [`ReferenceBrowser`] and behaves exactly like it.
pub struct ReferenceDock {
    pub browser: ReferenceBrowser,
}

impl Default for ReferenceDock {
    fn default() -> Self {
        Self::new()
    }
}

impl ReferenceDock {
    /// A dock tab whose browser is on the home page.
    pub fn new() -> Self {
        Self { browser: ReferenceBrowser::new() }
    }

    /// Draw the browser; consumes `nav.reference`.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        self.browser.ui(ui, cx);
    }
}

/// Dock hooks (PLAN §3 C18): defaults until the owning package fills them.
impl ReferenceDock {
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
