//! The Reference dock tab, which hosts a [`ReferenceBrowser`].

use super::ReferenceBrowser;
use crate::panels::PanelCtx;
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
