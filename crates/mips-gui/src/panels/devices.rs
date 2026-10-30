//! Run Devices tab: the bitmap display and the keyboard side by side.

use super::bitmap::BitmapPanel;
use super::keyboard::KeyboardPanel;
use super::{PanelCtx, Tab, TabBadge};
use eframe::egui::Ui;

/// The Devices tab of the Run dock (Bitmap and Keyboard side by side).
/// Stub → HOOKS: a placeholder notice until the owner builds it.
#[derive(Debug, Default)]
pub struct DevicesPanel;

impl DevicesPanel {
    pub fn new() -> Self {
        Self
    }

    /// Draw the tab over the shared Bitmap and Keyboard panels.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx, bitmap: &mut BitmapPanel, keyboard: &mut KeyboardPanel) {
        // stub → HOOKS
        let _ = (cx, bitmap, keyboard);
        super::placeholder(ui, Tab::Devices);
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
