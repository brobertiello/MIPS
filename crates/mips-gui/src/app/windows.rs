//! Window plumbing: every window's open flag and state ([`WindowsState`]), drawing the windows,
//! and whether a modal window is open.

use super::MipsApp;
use crate::breakpoint_list::{self, BreakpointEvent};
use crate::commands::Command;
use crate::dialogs::{self, PendingOp, SyscallDialog, WelcomeChoice};
use crate::examples::EXAMPLES;
use crate::include_viewer::{IncludeViewer, ViewerCtx, ViewerEvent};
use crate::panels::{Action, RefTarget, Tab};
use crate::range_dialog::RangeDialog;
use crate::settings_ui::{LoadedState, SettingsUi};
use crate::statistics::StatisticsWindow;
use eframe::egui;
use mips_core::{SourceLoc, Status};
use std::collections::HashSet;

/// Every window's open flag and state.
#[derive(Default)]
pub struct WindowsState {
    pub syscall_dialog: SyscallDialog,
    /// Operation waiting for the unsaved-changes prompt.
    pub pending: Option<PendingOp>,
    pub show_settings: bool,
    pub show_about: bool,
    pub show_shortcuts: bool,
    pub show_welcome: bool,
    /// The settings window's own state (the program-arguments line as typed).
    pub settings_ui: SettingsUi,
    pub show_statistics: bool,
    pub statistics: StatisticsWindow,
    pub show_breakpoints: bool,
    /// The read-only "Included file" window.
    pub include_viewer: IncludeViewer,
    /// File › Export › Memory range….
    pub range_dialog: RangeDialog,
}

impl MipsApp {
    pub(in crate::app) fn modal_open(&self) -> bool {
        self.shell.windows.pending.is_some() || self.machine.pending_request().is_some_and(|r| !r.is_console())
    }

    pub(in crate::app) fn show_windows(&mut self, ctx: &egui::Context, frame: &eframe::Frame) {
        // Syscall dialogs (50-59).
        if let Some(req) = self.machine.pending_request().filter(|r| !r.is_console()).cloned()
            && let Some(response) = self.shell.windows.syscall_dialog.show(ctx, &req)
        {
            self.machine.respond_dialog(response);
            self.resume_after_input(ctx);
        }
        // Unsaved-changes prompt.
        if let Some(op) = self.shell.windows.pending.clone()
            && let Some(choice) = dialogs::unsaved_prompt(ctx, &self.display_name(), &op)
        {
            self.resolve_prompt(ctx, frame, choice);
        }
        if self.shell.windows.show_settings {
            let loaded = LoadedState { program_args: self.shell.loaded_args.as_deref(), last_reassemble_reason: None };
            crate::settings_ui::settings_window(
                ctx,
                &mut self.shell.windows.show_settings,
                &mut self.settings,
                &mut self.shell.windows.settings_ui,
                &loaded,
            );
        }
        if self.shell.windows.show_statistics {
            let running = self.run.running;
            self.shell.windows.statistics.show(
                ctx,
                &mut self.shell.windows.show_statistics,
                &self.machine,
                &self.settings.pipeline,
                running,
            );
        }
        if self.shell.windows.show_breakpoints {
            self.sync_breakpoint_lines();
            let pending = if self.machine.program.is_none() { self.shell.bp_lines.len() } else { 0 };
            let events = breakpoint_list::breakpoints_window(
                ctx,
                &mut self.shell.windows.show_breakpoints,
                self.machine.program.as_deref(),
                &self.machine.breakpoints,
                pending,
            );
            for event in events {
                match event {
                    BreakpointEvent::Remove(addr) => self.actions.push(Action::ToggleBreakpoint(addr)),
                    BreakpointEvent::ClearAll => self.actions.push(Action::ClearBreakpoints),
                    // The main file's line in the editor (the Text Segment scrolls
                    // there too once shown); other code in the Text Segment.
                    BreakpointEvent::Show { addr, loc } => match loc {
                        Some(loc) if loc.file == 0 => {
                            self.nav.text_addr = Some(addr);
                            self.actions.push(Action::GotoSource(loc));
                        }
                        Some(loc) => {
                            self.actions.push(Action::ShowInText(addr));
                            self.actions.push(Action::GotoSource(loc));
                        }
                        None => self.actions.push(Action::ShowInText(addr)),
                    },
                }
            }
        }
        self.show_include_viewer(ctx);
        if self.shell.windows.range_dialog.open {
            let program = self.machine.program.clone();
            let request = self.shell.windows.range_dialog.show(
                ctx,
                program.as_deref(),
                &self.machine.cpu,
                self.machine.sys.heap_ptr,
            );
            if let Some(req) = request {
                self.export_range(ctx, frame, req);
            }
        }
        if self.shell.windows.show_about {
            dialogs::about_window(ctx, &mut self.shell.windows.show_about);
        }
        if self.shell.windows.show_shortcuts {
            dialogs::shortcuts_window(ctx, &mut self.shell.windows.show_shortcuts);
        }
        if self.shell.windows.show_welcome {
            let example = EXAMPLES
                .iter()
                .position(|e| e.file_name == "hello.asm")
                .or((!EXAMPLES.is_empty()).then_some(0))
                .map(|i| (i, EXAMPLES[i].title));
            let choice = dialogs::welcome_window(
                ctx,
                &mut self.shell.windows.show_welcome,
                &mut self.settings.show_welcome,
                example,
            );
            match choice {
                Some(WelcomeChoice::GettingStarted) => self
                    .shell
                    .commands
                    .push(Command::Act(Action::ShowReference(RefTarget::Topic("getting-started".to_string())))),
                Some(WelcomeChoice::OpenExample(i)) => self.shell.commands.push(Command::Act(Action::OpenExample(i))),
                Some(WelcomeChoice::Reference) => self.shell.commands.push(Command::Act(Action::Focus(Tab::Reference))),
                None => {}
            }
        }
    }

    /// The read-only "Included file" window.
    pub(in crate::app) fn show_include_viewer(&mut self, ctx: &egui::Context) {
        if !self.shell.windows.include_viewer.open {
            return;
        }
        let breakpoint_lines: HashSet<SourceLoc> = match &self.machine.program {
            Some(p) => self.machine.breakpoints.iter().filter_map(|&a| p.text_at(a)).map(|e| e.loc).collect(),
            None => HashSet::new(),
        };
        let stale = self.doc.changed_includes();
        let pc_loc = if self.machine.status == Status::Idle { None } else { self.machine.source_loc_at_pc() };
        let cx = ViewerCtx {
            files: &self.shell.source_files,
            pc_loc,
            breakpoint_lines: &breakpoint_lines,
            diagnostics: &self.doc.diagnostics,
            stale: &stale,
        };
        for event in self.shell.windows.include_viewer.show(ctx, &cx) {
            match event {
                ViewerEvent::ToggleBreakpoint(loc) => self.actions.push(Action::ToggleBreakpointAtLine(loc)),
            }
        }
    }
}
