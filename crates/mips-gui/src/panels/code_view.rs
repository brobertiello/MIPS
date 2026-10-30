//! Run stage CODE view: the program as it runs, with the current line, hints and story.

pub mod hints;
pub mod lines;
pub mod paint;
pub mod story;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub mod ui_tests;

use super::{PanelCtx, Tab, TabBadge};
use eframe::egui::Ui;
use mips_core::SourceLoc;

/// The Code view of the Run stage. Stub → HOOKS: a placeholder notice until the owner builds it.
#[derive(Debug, Default)]
pub struct CodeViewPanel {
    selected: Option<SourceLoc>,
}

impl CodeViewPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        // stub → HOOKS
        let _ = cx;
        super::placeholder(ui, Tab::Code);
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

    /// The source line of the selected row, if any.
    pub fn selected_loc(&self) -> Option<SourceLoc> {
        // stub → HOOKS
        self.selected
    }

    /// Select (and reveal) the row of a source line; `None` clears the selection.
    pub fn select_loc(&mut self, loc: Option<SourceLoc>) {
        // stub → HOOKS
        self.selected = loc;
    }
}
