//! The Reference window (Help ▸ Reference, WN §11).
//!
//! Transitional (CONTRACTS): a [`ReferenceBrowser`] in an `egui::Window`
//! (stub → REFWIN).

use crate::dialogs::WindowCtx;
use crate::panels::reference::ReferenceBrowser;
use crate::panels::{Action, Chrome, Nav, PanelCtx, RefTarget, RunInfo};
use crate::workbench::LayoutMode;
use eframe::egui::{self, Id};

/// The window's state: its own browser.
#[derive(Default)]
pub struct ReferenceWindow {
    /// The window is shown.
    pub open: bool,
    pub browser: ReferenceBrowser,
    /// Where to go the next time it draws.
    target: Option<RefTarget>,
}

/// What the user did in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceWindowEvent {
    /// Open this example (index into `examples::EXAMPLES`).
    OpenExample(usize),
    Close,
}

impl ReferenceWindow {
    /// Open the window, optionally at a target.
    pub fn open(&mut self, target: Option<RefTarget>) {
        self.open = true;
        if target.is_some() {
            self.target = target;
        }
    }

    /// Draw the window while open; returns what the user did.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut WindowCtx) -> Option<ReferenceWindowEvent> {
        // stub → REFWIN
        if !self.open {
            return None;
        }
        let mut nav = Nav { reference: self.target.take(), ..Nav::default() };
        let run = RunInfo { running: wcx.ui.running, ..RunInfo::default() };
        let mut chrome = Chrome::default();
        let mut actions = Vec::new();
        let mut open = true;
        let browser = &mut self.browser;
        egui::Window::new("Reference")
            .id(Id::new("mips-reference-window"))
            .open(&mut open)
            .default_size([760.0, 560.0])
            .default_pos(ctx.content_rect().center() - egui::vec2(380.0, 280.0))
            .show(ctx, |ui| {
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
                browser.ui(ui, &mut cx);
            });
        let mut event = None;
        for action in actions {
            match action {
                Action::OpenExample(i) => event = Some(ReferenceWindowEvent::OpenExample(i)),
                other => wcx.actions.push(other),
            }
        }
        if !open {
            self.open = false;
            event = event.or(Some(ReferenceWindowEvent::Close));
        }
        event
    }
}
