//! Window plumbing (WN §17): every window's open flag and state
//! ([`WindowsState`]), drawing the windows through one [`WindowCtx`], handling
//! every window's events, and whether a modal window is open.
//!
//! Breakpoint events go to `app/breakpoints.rs::handle_breakpoint_event` and
//! export events to `app/export.rs` (`handle_export_event`, `export_range`), so
//! the window packages never edit this file.

use super::{MipsApp, Shell};
use crate::breakpoint_list::{BreakpointEvent, BreakpointsWindow};
use crate::commands::Command;
use crate::dialogs::{
    self, PendingOp, PromptChoice, PromptCtx, ShortcutsEvent, SyscallDialog, WelcomeChoice, WindowCtx,
};
use crate::export_sheet::{ExportSheet, ExportSheetEvent};
use crate::include_viewer::{IncludeViewer, ViewerEvent};
use crate::panels::{Action, Tab};
use crate::range_dialog::{RangeDialog, RangeRequest};
use crate::reference_window::{ReferenceWindow, ReferenceWindowEvent};
use crate::settings_ui::{LoadedState, SettingsUi};
use crate::statistics::StatisticsWindow;
use eframe::egui;
use mips_core::DialogResponse;
use std::time::SystemTime;

/// Every window's open flag and state.
#[derive(Default)]
pub struct WindowsState {
    pub syscall_dialog: SyscallDialog,
    /// Operation waiting for the unsaved-changes prompt.
    pub pending: Option<PendingOp>,
    pub show_about: bool,
    pub show_shortcuts: bool,
    pub show_welcome: bool,
    /// The settings window (its own open flag, page and the program-arguments line as typed).
    pub settings_ui: SettingsUi,
    pub statistics: StatisticsWindow,
    /// Run › Breakpoints….
    pub breakpoints: BreakpointsWindow,
    /// The read-only "Included file" window.
    pub include_viewer: IncludeViewer,
    /// File › Export › Memory range….
    pub range_dialog: RangeDialog,
    /// The export preview sheet.
    pub export_sheet: ExportSheet,
    /// Help ▸ Reference.
    pub reference_window: ReferenceWindow,
}

/// What the windows reported this frame, handled once they are drawn.
#[derive(Default)]
struct WindowEvents {
    dialog: Option<DialogResponse>,
    prompt: Option<PromptChoice>,
    breakpoints: Vec<BreakpointEvent>,
    include: Vec<ViewerEvent>,
    range: Option<RangeRequest>,
    welcome: Option<WelcomeChoice>,
    export: Option<ExportSheetEvent>,
    reference: Option<ReferenceWindowEvent>,
    shortcuts: Option<ShortcutsEvent>,
}

impl MipsApp {
    /// A modal window is open, so the shell consumes no shortcut (C15, D61):
    /// the unsaved-changes prompt, a syscall dialog, Settings, Welcome,
    /// Keyboard shortcuts, About or the Export sheet. The Reference window
    /// (soft scrim) and the tool windows (Breakpoints, Statistics, Included
    /// file, Memory range) keep every shortcut live.
    pub(in crate::app) fn modal_open(&self) -> bool {
        let w = &self.shell.windows;
        w.pending.is_some()
            || self.machine.pending_request().is_some_and(|r| !r.is_console())
            || w.settings_ui.open
            || w.show_welcome
            || w.show_shortcuts
            || w.show_about
            || w.export_sheet.open
    }

    /// A window drawn above the toast layer is open (R43, R72): every modal
    /// of [`Self::modal_open`] and the Reference window. The shell holds the
    /// cards' timers meanwhile, so a card shown under it (the session-restore
    /// cards under Welcome, the Undo card of Settings ▸ Restore defaults)
    /// still lives its full time once it closes.
    pub(in crate::app) fn toasts_covered(&self) -> bool {
        self.modal_open() || self.shell.windows.reference_window.open
    }

    /// Draw every open window through one [`WindowCtx`], then handle their events.
    pub(in crate::app) fn show_windows(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        self.sync_breakpoint_lines();
        let file_label = self.display_name();
        let example = self.doc.path.is_none().then(|| self.shell.example_name.clone()).flatten();
        let prompt = PromptCtx {
            file_label: &file_label,
            untitled: self.doc.path.is_none(),
            edits: self.doc.unsaved_edits(),
            saved_at: self.doc.saved_at,
            now: SystemTime::now(),
        };
        let now = ctx.input(|i| i.time);
        let mut ev = WindowEvents::default();
        // A settings change that reassembled the program is told in the
        // Settings window while it stays open (R70).
        if !self.shell.windows.settings_ui.open {
            self.shell.last_reassemble_reason = None;
        }
        let MipsApp { machine, doc, settings, log, run_view, actions, shell, workbench, .. } = self;
        let Shell {
            windows,
            notifier,
            commands,
            loaded_args,
            breakpoints,
            frame_ui,
            anchors,
            workspace,
            last_reassemble_reason,
            ..
        } = shell;
        let loaded = LoadedState {
            program_args: loaded_args.as_deref(),
            last_reassemble_reason: last_reassemble_reason.clone(),
        };
        let mut wcx = WindowCtx {
            machine,
            doc,
            settings,
            log,
            ui: frame_ui,
            run_view,
            breakpoints,
            notifier,
            stage: workbench.stage,
            workspace: *workspace,
            now,
            loaded: &loaded,
            actions,
            commands,
            file_label: &file_label,
            example: example.as_deref(),
            anchors: *anchors,
        };
        // Syscall dialogs (50-59).
        ev.dialog = windows.syscall_dialog.show(ctx, &mut wcx);
        // Unsaved-changes prompt.
        if let Some(op) = &windows.pending {
            ev.prompt = dialogs::unsaved_prompt(ctx, op, &prompt);
        }
        windows.settings_ui.show(ctx, &mut wcx);
        windows.statistics.show(ctx, &mut wcx);
        ev.breakpoints = windows.breakpoints.show(ctx, &mut wcx);
        ev.include = windows.include_viewer.show(ctx, &mut wcx);
        if windows.range_dialog.open {
            ev.range = windows.range_dialog.show(ctx, &mut wcx);
        }
        if windows.show_about {
            dialogs::about_window(ctx, &mut windows.show_about);
        }
        if windows.show_shortcuts {
            ev.shortcuts = dialogs::shortcuts_window(ctx, &mut windows.show_shortcuts);
        }
        if windows.show_welcome {
            ev.welcome = dialogs::welcome_window(ctx, &mut windows.show_welcome, &mut wcx);
        }
        ev.export = windows.export_sheet.show(ctx, &mut wcx);
        ev.reference = windows.reference_window.show(ctx, &mut wcx);
        self.handle_window_events(ctx, frame, ev);
    }

    /// Every window event; breakpoint and export events go to their own files.
    fn handle_window_events(&mut self, ctx: &egui::Context, frame: &eframe::Frame, ev: WindowEvents) {
        if let Some(response) = ev.dialog {
            self.machine.respond_dialog(response);
            self.resume_after_input(ctx);
        }
        if let Some(choice) = ev.prompt {
            self.resolve_prompt(ctx, frame, choice);
        }
        for event in ev.breakpoints {
            self.handle_breakpoint_event(ctx, event);
        }
        for event in ev.include {
            match event {
                ViewerEvent::ToggleBreakpoint(loc) => self.actions.push(Action::ToggleBreakpointAtLine(loc)),
                ViewerEvent::Assemble => self.actions.push(Action::Assemble),
            }
        }
        if let Some(req) = ev.range {
            self.export_range(ctx, frame, req);
        }
        // Welcome emits Open an example… (the Write dock's Examples tab) and
        // Start; it no longer emits the legacy choices (R75).
        if ev.welcome == Some(WelcomeChoice::OpenExamples) {
            self.shell.commands.push(Command::Act(Action::Focus(Tab::Examples)));
        }
        if let Some(event) = ev.export {
            self.handle_export_event(ctx, frame, event);
        }
        // The shortcuts window's Licenses link opens the one About modal over it (R82).
        if ev.shortcuts == Some(ShortcutsEvent::Licenses) {
            self.shell.windows.show_about = true;
            ctx.move_to_top(dialogs::about_layer());
        }
        match ev.reference {
            Some(ReferenceWindowEvent::OpenExample(i)) => self.actions.push(Action::OpenExample(i)),
            Some(ReferenceWindowEvent::Close) | None => {}
        }
    }
}
