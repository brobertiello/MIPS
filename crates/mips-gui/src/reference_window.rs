//! The Reference window (Help ▸ Reference, WN §11, WA §8).
//!
//! A modal on the soft scrim, 1160 × 770 (smaller when the app window is,
//! and lowered so that, centred, it stays inside the workspace below the
//! header, R25). Its title bar (48 px) holds "Reference", the segmented
//! tabs, the search field and the ‹ › history buttons before the ✕; the body
//! is the [`ReferenceBrowser`]'s navigation list and page.
//!
//! * Esc first clears a non-empty search, then closes; a click on the
//!   backdrop closes.
//! * `Open the example: {title}` closes the window and returns
//!   [`ReferenceWindowEvent::OpenExample`] (the shell opens it through the
//!   unsaved-changes prompt).
//! * The window keeps every shortcut live (D61): the shell never counts it
//!   in `modal_open`.

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

pub use crate::panels::reference::pages::{TOPIC_EXAMPLES, topic_example};

use crate::dialogs::WindowCtx;
use crate::panels::reference::ReferenceBrowser;
use crate::panels::{Action, Chrome, Nav, PanelCtx, RefTarget, RunInfo};
use crate::wb::text::{self};
use crate::wb::window::{self, CloseReason, ModalSpec, Scrim};
use crate::wb::{TypeRole, metrics};
use crate::workbench::LayoutMode;
use eframe::egui::text::TextWrapping;
use eframe::egui::{self, Align, Color32, Id, Key, LayerId, Layout, Modifiers, Rect, UiBuilder, pos2, vec2};
use std::cell::RefCell;

/// The window's egui id (WN §11).
pub const WINDOW_ID: &str = "mips-reference-window";
/// The window's size on the board (px).
pub const WINDOW_SIZE: [f32; 2] = [1160.0, 770.0];
/// The title bar's height (px).
pub const TITLE_H: f32 = 48.0;

/// The window's state: its own browser.
#[derive(Default)]
pub struct ReferenceWindow {
    /// The window is shown.
    pub open: bool,
    pub browser: ReferenceBrowser,
    /// Where to go the next time it draws.
    target: Option<RefTarget>,
    /// The body's rect in the last frame (below the title bar).
    pub body_rect: Option<Rect>,
    /// The window has drawn a page before (until then the browser's first
    /// topic was never seen, so opening at a target leaves no Back entry).
    shown: bool,
}

/// What the user did in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceWindowEvent {
    /// Open this example (index into `examples::EXAMPLES`).
    OpenExample(usize),
    Close,
}

/// The window's size in board px: 1160 × 770, lowered so that, centred on
/// the screen, it stays inside the workspace below the header (R25).
pub fn window_size(ctx: &egui::Context, workspace: Rect) -> egui::Vec2 {
    let s = metrics::metrics_ctx(ctx).s;
    let screen = ctx.content_rect();
    let mut height = WINDOW_SIZE[1];
    if workspace.is_positive() && screen.is_positive() {
        let margin = 8.0 * s;
        let cy = screen.center().y;
        let room = 2.0 * (cy - workspace.top() - margin).min(workspace.bottom() - margin - cy);
        height = height.min((room / s).max(200.0));
    }
    vec2(WINDOW_SIZE[0], height)
}

impl ReferenceWindow {
    /// Open the window, optionally at a target.
    pub fn open(&mut self, target: Option<RefTarget>) {
        self.open = true;
        if target.is_some() {
            self.target = target;
        }
    }

    /// Close the window (its pages and history stay for the next time).
    pub fn close(&mut self) {
        self.open = false;
        self.body_rect = None;
    }

    /// Draw the window while open; returns what the user did.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut WindowCtx) -> Option<ReferenceWindowEvent> {
        if !self.open {
            return None;
        }
        if let Some(target) = self.target.take() {
            self.browser.open_target(&target);
            if !self.shown {
                // The first topic was never on screen: no "‹ Back" to it (WinReference).
                self.browser.forget_history();
            }
        }
        self.shown = true;
        // The first Esc clears a non-empty search (while this window is the top modal).
        let layer = LayerId::new(window::MODAL_ORDER, Id::new(WINDOW_ID));
        let on_top = ctx.memory(|m| m.top_modal_layer()) == Some(layer);
        if on_top
            && !self.browser.search_text().is_empty()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.browser.clear_search();
        }

        let mut nav = Nav::default();
        let run = RunInfo { running: wcx.ui.running, ..RunInfo::default() };
        let mut chrome = Chrome::default();
        let mut actions = Vec::new();
        let spec = ModalSpec {
            id: Id::new(WINDOW_ID),
            title: "Reference",
            subtitle: None,
            size: window_size(ctx, wcx.workspace),
            scrim: Scrim::Soft,
            caption_above: None,
            close_on_backdrop: true,
            title_h: TITLE_H,
            order: window::MODAL_ORDER,
            close_button: true,
            auto_height: false,
        };
        let browser = RefCell::new(&mut self.browser);
        let mut body_rect = None;
        let (_, reason) = window::modal(
            ctx,
            spec,
            |ui| title_extras(ui, &mut browser.borrow_mut()),
            |ui| {
                body_rect = Some(ui.max_rect());
                let mut cx = PanelCtx {
                    machine: &mut *wcx.machine,
                    doc: &mut *wcx.doc,
                    settings: &mut *wcx.settings,
                    log: &mut *wcx.log,
                    run: &run,
                    nav: &mut nav,
                    actions: &mut actions,
                    stage: wcx.stage,
                    mode: LayoutMode::Wide,
                    ui: wcx.ui,
                    run_view: wcx.run_view,
                    breakpoints: wcx.breakpoints,
                    chrome: &mut chrome,
                };
                browser.borrow_mut().body(ui, &mut cx);
            },
        );
        self.body_rect = body_rect;
        let mut event = None;
        for action in actions {
            match action {
                Action::OpenExample(i) => event = Some(ReferenceWindowEvent::OpenExample(i)),
                other => wcx.actions.push(other),
            }
        }
        if event.is_some() || reason != CloseReason::None {
            self.close();
            event = event.or(Some(ReferenceWindowEvent::Close));
        }
        event
    }
}

/// The title bar's extras, in the kit's right-to-left row (after the ✕):
/// › ‹ and the search field, then the segmented tabs placed after the title
/// on the left. The search field narrows before the tabs are cut.
fn title_extras(ui: &mut egui::Ui, browser: &mut ReferenceBrowser) {
    let s = metrics::metrics(ui).s;
    let inner = ui.max_rect();
    let title =
        text::glyph_text(ui, TypeRole::WindowTitle, "Reference", Color32::PLACEHOLDER, TextWrapping::no_max_width());
    let tabs_left = inner.left() + title.size().x + 14.0 * s;
    let tabs_w = browser.tabs_width(ui);
    // ✕ (24) + gap, ‹ › (2 × 24 + gaps) and the gaps around the field.
    let fixed = 24.0 * s * 3.0 + 8.0 * s * 3.0 + 4.0 * s + 14.0 * s;
    let room = inner.right() - tabs_left - tabs_w - fixed;
    let search_w = room.clamp(90.0 * s, metrics::text_w(ui, 250.0, false));
    browser.search_ui(ui, search_w);
    let tabs_right = (ui.min_rect().left() - 14.0 * s).max(tabs_left);
    let rect = Rect::from_min_max(pos2(tabs_left, inner.top()), pos2(tabs_right, inner.bottom()));
    let mut left = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    left.set_clip_rect(rect.intersect(ui.clip_rect()));
    browser.tabs_ui(&mut left);
}
