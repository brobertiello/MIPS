//! The dock's tab viewer: draws each tab with its panel and runs the per-tab
//! Chrome protocol (PLAN §3 C8, errata §1.1).
//!
//! 1. `on_tab_button`, called for every tab of a leaf before that leaf's
//!    body, records the bar's vertical extent and the right edge of the
//!    leaf's last tab.
//! 2. `ui`, for the leaf's active tab, computes the free width of the bar
//!    `[last_tab_right + 8, bar_right − 8]`, sets `chrome.accessory_hidden`
//!    (free < 60) and `chrome.bottom_inset`, draws `Panels::tab_bar_accessory`
//!    into that slot, calls `Panels::tab_ui`, and resets both fields.

use crate::menus::tab_description;
use crate::panels::{Chrome, PanelCtx, Panels, Tab, TabBadge};
use eframe::egui::{self, Align, Layout, Rangef, Rect, UiBuilder};
use egui_dock::TabViewer;

/// Below this free width (points) the tab bar has no room for an accessory.
pub const ACCESSORY_MIN_WIDTH: f32 = 60.0;

/// Draws each dock tab with its panel.
pub struct Viewer<'a, 'b> {
    pub panels: &'a mut Panels,
    pub cx: &'a mut PanelCtx<'b>,
    /// The current leaf's tab bar: its vertical extent and the right edge of its last tab.
    bar: Option<(Rangef, f32)>,
}

impl<'a, 'b> Viewer<'a, 'b> {
    pub fn new(panels: &'a mut Panels, cx: &'a mut PanelCtx<'b>) -> Self {
        Self { panels, cx, bar: None }
    }
}

impl TabViewer for Viewer<'_, '_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> egui::Id {
        egui::Id::new(("mips-tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> egui::WidgetText {
        // stub → WORKBENCH-BASE: the painted badge mark.
        match self.panels.badge(*tab, self.cx) {
            Some(TabBadge { text: Some(text), .. }) => format!("{} · {text}", tab.title()).into(),
            _ => tab.title().into(),
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Tab) {
        let body = ui.max_rect();
        let slot = self.bar.take().map(|(y, last_right)| {
            Rect::from_x_y_ranges(Rangef::new(last_right + 8.0, (body.max.x - 8.0).max(last_right + 8.0)), y)
        });
        let hidden = slot.is_none_or(|s| s.width() < ACCESSORY_MIN_WIDTH);
        self.cx.chrome.accessory_hidden = hidden;
        self.cx.chrome.bottom_inset = 0.0;
        if let Some(slot) = slot.filter(|_| !hidden) {
            let mut bar_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(slot)
                    .layout(Layout::right_to_left(Align::Center))
                    .id_salt(("mips-tab-bar", *tab)),
            );
            bar_ui.set_clip_rect(slot);
            self.panels.tab_bar_accessory(*tab, &mut bar_ui, self.cx);
        }
        self.panels.tab_ui(*tab, ui, self.cx);
        let state_edited = self.cx.chrome.state_edited;
        *self.cx.chrome = Chrome { state_edited, ..Chrome::default() };
    }

    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        let rect = response.rect;
        self.bar = Some(match self.bar {
            Some((y, right)) => (y, right.max(rect.right())),
            None => (rect.y_range(), rect.right()),
        });
        response.clone().on_hover_text(tab_description(*tab));
    }

    /// Panels manage their own scroll areas.
    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        [false, false]
    }
}
