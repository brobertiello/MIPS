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
use crate::dialogs::{self, PendingOp, PromptChoice, PromptCtx, SyscallDialog, WelcomeChoice, WindowCtx};
use crate::export_sheet::{ExportSheet, ExportSheetEvent};
use crate::include_viewer::{IncludeViewer, ViewerCtx, ViewerEvent};
use crate::panels::{Action, RefTarget, Tab};
use crate::range_dialog::{RangeDialog, RangeRequest};
use crate::reference_window::{ReferenceWindow, ReferenceWindowEvent};
use crate::settings_ui::{LoadedState, SettingsUi};
use crate::statistics::StatisticsWindow;
use eframe::egui;
use mips_core::program::SourceFile;
use mips_core::{DialogResponse, SourceLoc, Status};
use std::collections::HashSet;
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
}

impl MipsApp {
    /// A modal window is open, so the shell consumes no shortcut. Stub → SHELL
    /// widens it to Settings, Welcome, Shortcuts, About and the Export sheet (D61).
    pub(in crate::app) fn modal_open(&self) -> bool {
        // stub → SHELL
        self.shell.windows.pending.is_some() || self.machine.pending_request().is_some_and(|r| !r.is_console())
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
            source_files,
            ..
        } = shell;
        let loaded = LoadedState { program_args: loaded_args.as_deref(), last_reassemble_reason: None };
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
        if windows.include_viewer.open {
            ev.include = show_include_viewer(ctx, &mut windows.include_viewer, &wcx, source_files);
        }
        if windows.range_dialog.open {
            ev.range = windows.range_dialog.show(ctx, &mut wcx);
        }
        if windows.show_about {
            dialogs::about_window(ctx, &mut windows.show_about);
        }
        if windows.show_shortcuts {
            dialogs::shortcuts_window(ctx, &mut windows.show_shortcuts);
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
        match ev.welcome {
            Some(WelcomeChoice::GettingStarted) => self
                .shell
                .commands
                .push(Command::Act(Action::ShowReference(RefTarget::Topic("getting-started".to_string())))),
            Some(WelcomeChoice::OpenExample(i)) => self.shell.commands.push(Command::Act(Action::OpenExample(i))),
            Some(WelcomeChoice::Reference) => self.shell.commands.push(Command::Act(Action::Focus(Tab::Reference))),
            Some(WelcomeChoice::OpenExamples) => self.shell.commands.push(Command::Act(Action::Focus(Tab::Examples))),
            Some(WelcomeChoice::Start) | None => {}
        }
        if let Some(event) = ev.export {
            self.handle_export_event(ctx, frame, event);
        }
        match ev.reference {
            Some(ReferenceWindowEvent::OpenExample(i)) => self.actions.push(Action::OpenExample(i)),
            Some(ReferenceWindowEvent::Close) | None => {}
        }
    }
}

/// The read-only "Included file" window; returns what the user did.
fn show_include_viewer(
    ctx: &egui::Context,
    viewer: &mut IncludeViewer,
    wcx: &WindowCtx,
    files: &[SourceFile],
) -> Vec<ViewerEvent> {
    let machine = &*wcx.machine;
    let breakpoint_lines: HashSet<SourceLoc> = match &machine.program {
        Some(p) => machine.breakpoints.iter().filter_map(|&a| p.text_at(a)).map(|e| e.loc).collect(),
        None => HashSet::new(),
    };
    let stale = wcx.doc.changed_includes();
    let pc_loc = if machine.status == Status::Idle { None } else { machine.source_loc_at_pc() };
    let cx = ViewerCtx {
        files,
        pc_loc,
        breakpoint_lines: &breakpoint_lines,
        diagnostics: &wcx.doc.diagnostics,
        stale: &stale,
    };
    viewer.show(ctx, &cx)
}
