//! Run Devices tab: the bitmap display and the keyboard side by side.
//!
//! Transitional (HOOKS): a Bitmap | Keyboard switch over the shared Bitmap
//! Display and Keyboard & Display panels (the same state as their own tabs),
//! until R-DEVICES puts them side by side (wave 7).

#[cfg(test)]
mod shots;

use super::bitmap::BitmapPanel;
use super::keyboard::KeyboardPanel;
use super::{PanelCtx, TabBadge};
use crate::wb::tabs::{SegStyle, segmented};
use eframe::egui::Ui;

/// Which device the transitional tab shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
enum Device {
    #[default]
    Bitmap,
    Keyboard,
}

/// The Devices tab of the Run dock (Bitmap and Keyboard side by side).
#[derive(Debug, Default)]
pub struct DevicesPanel {
    shown: Device,
}

impl DevicesPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draw the tab over the shared Bitmap and Keyboard panels.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx, bitmap: &mut BitmapPanel, keyboard: &mut KeyboardPanel) {
        let options = [(Device::Bitmap, "Bitmap", None), (Device::Keyboard, "Keyboard", None)];
        segmented(ui, &mut self.shown, &options, SegStyle::Ink).on_hover_text(
            "The memory-mapped devices: the bitmap display and the keyboard & display (also in Go to panel).",
        );
        ui.separator();
        // Salted, so these widgets differ from the same panel drawn in its own tab.
        ui.push_id(("devices", self.shown), |ui| match self.shown {
            Device::Bitmap => bitmap.ui(ui, cx),
            Device::Keyboard => keyboard.ui(ui, cx),
        });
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
    use crate::panels::testing::paint::{loaded_machine, sample_program};
    use crate::panels::testing::reference::Harness;
    use crate::panels::{Panels, Tab};

    fn loaded() -> Harness {
        let mut h = Harness::new();
        h.machine = loaded_machine(sample_program());
        h
    }

    /// Draw `tab` the way the dock does, through `Panels::tab_ui`.
    fn tab(h: &mut Harness, panels: &mut Panels, tab: Tab) -> String {
        h.frames(2, |ui, cx| panels.tab_ui(tab, ui, cx));
        h.painted()
    }

    #[test]
    fn every_tab_renders_through_tab_ui() {
        let mut panels = Panels::new();
        for loaded_program in [false, true] {
            let mut h = if loaded_program { loaded() } else { Harness::new() };
            for t in Tab::ALL {
                let text = tab(&mut h, &mut panels, t);
                assert!(!text.contains("is not available yet") || !is_transitional(t), "{t:?}: {text}");
            }
        }
    }

    /// The tabs HOOKS gives a transitional body.
    fn is_transitional(tab: Tab) -> bool {
        matches!(tab, Tab::Code | Tab::Variables | Tab::Encoding | Tab::Stack | Tab::Devices | Tab::Fpu | Tab::Cp0)
    }

    #[test]
    fn transitional_tabs_show_the_panels_they_wrap() {
        let mut panels = Panels::new();
        let mut h = loaded();
        let code = tab(&mut h, &mut panels, Tab::Code);
        assert!(code.contains("sample.asm could not be read") && code.contains("$t0, 5"), "Code: {code}");
        let vars = tab(&mut h, &mut panels, Tab::Variables);
        assert!(vars.contains("msg") && vars.contains("handler"), "Variables: {vars}");
        let encoding = tab(&mut h, &mut panels, Tab::Encoding);
        assert!(encoding.contains("Click a row in the listing to see how it is encoded."), "Encoding: {encoding}");
        let stack = tab(&mut h, &mut panels, Tab::Stack);
        assert!(stack.contains("$sp = 7fffeffc") && stack.contains("$sp+0"), "Stack: {stack}");
        let devices = tab(&mut h, &mut panels, Tab::Devices);
        assert!(devices.contains("Bitmap") && devices.contains("Keyboard"), "Devices: {devices}");
    }

    #[test]
    fn the_switch_shows_the_bitmap_or_the_keyboard() {
        let mut h = crate::panels::testing::paint::Harness::new(loaded_machine(sample_program()));
        let (mut devices, mut bitmap, mut keyboard) = (DevicesPanel::new(), BitmapPanel::new(), KeyboardPanel::new());
        let mut draw = |ui: &mut eframe::egui::Ui, cx: &mut PanelCtx| devices.ui(ui, cx, &mut bitmap, &mut keyboard);
        let shown = h.frames(2, &mut draw);
        assert!(shown.contains("How the bitmap display works"), "{shown}");
        assert!(!shown.contains("How the keyboard & display work"), "{shown}");
        h.click_text("Keyboard", false, &mut draw);
        let shown = h.frames(1, &mut draw);
        assert!(shown.contains("How the keyboard & display work"), "{shown}");
        assert!(!shown.contains("How the bitmap display works"), "{shown}");
        h.click_text("Bitmap", false, &mut draw);
        let shown = h.frames(1, &mut draw);
        assert!(shown.contains("How the bitmap display works"), "{shown}");
    }
}
