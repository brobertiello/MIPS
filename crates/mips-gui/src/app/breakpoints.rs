//! Breakpoints by source line: toggling them (the only place that does), turning them off and
//! on, clearing them (with Undo), remembering them per file and in the session, and the
//! Breakpoints window's events.

use super::MipsApp;
use crate::breakpoint_list::{self, BreakpointBook, BreakpointEvent};
use crate::notify::{NoticeAction, NoticeBuilder, NoticeKind, UndoToken};
use crate::panels::{Action, LogKind, Tab, editor};
use crate::persist::Session;
use crate::reports;
use crate::status_bar::NoteKind;
use eframe::egui;
use mips_core::SourceLoc;

impl MipsApp {
    /// Bring the source-line image of the breakpoints up to date after any
    /// change to `machine.breakpoints`; file the book under a new document
    /// (with the disabled breakpoints remembered for its file); resolve the
    /// disabled breakpoints in a newly loaded program.
    pub(in crate::app) fn sync_breakpoint_lines(&mut self) {
        if self.shell.breakpoints.document() != Some(self.doc.id) {
            let disabled = self.doc.path.as_deref().map(|p| self.shell.bp_store.get_disabled(p)).unwrap_or_default();
            self.shell.breakpoints.adopt(self.doc.id, disabled);
        }
        let book = &mut self.shell.breakpoints;
        if self.machine.breakpoints != book.addrs {
            book.addrs = self.machine.breakpoints.clone();
            match &self.machine.program {
                Some(program) => book.lines = breakpoint_list::to_lines(program, &self.machine.breakpoints),
                // Without a program the lines cannot be known; only clearing them is.
                None if self.machine.breakpoints.is_empty() => book.lines.clear(),
                None => {}
            }
        }
        if let Some(program) = &self.machine.program {
            book.resolve_disabled(program, &self.machine.breakpoints);
        }
    }

    /// Store the document's breakpoints for its file, enabled and disabled
    /// (so reopening it brings them back).
    pub(in crate::app) fn remember_breakpoints(&mut self) {
        self.sync_breakpoint_lines();
        if let Some(path) = self.doc.path.clone() {
            let book = &self.shell.breakpoints;
            self.shell.bp_store.set(&path, book.lines.clone());
            self.shell.bp_store.set_disabled(&path, book.disabled.clone());
        }
    }

    /// Remove every breakpoint, enabled and disabled (also the ones
    /// remembered by line), with an Undo toast that puts them back (WN §4.3).
    pub(in crate::app) fn clear_breakpoints(&mut self, ctx: &egui::Context) {
        self.sync_breakpoint_lines();
        let before = self.shell.breakpoints.clone();
        let n = before.total();
        self.machine.breakpoints.clear();
        self.shell.breakpoints.clear();
        if n == 0 {
            self.note(ctx, NoteKind::Info, "There are no breakpoints to remove.");
            return;
        }
        let s = if n == 1 { "" } else { "s" };
        let undo = NoticeAction::Undo(UndoToken::Breakpoints(Box::new(before)));
        self.notify(
            ctx,
            NoticeBuilder::new(NoticeKind::Info, format!("Removed {n} breakpoint{s}")).toast().action(undo),
        );
    }

    /// Set or remove the breakpoint at `addr`. A disabled breakpoint counts
    /// as present: toggling it removes it (WN §9).
    pub(in crate::app) fn toggle_breakpoint(&mut self, ctx: &egui::Context, addr: u32) {
        self.sync_breakpoint_lines();
        let program = self.machine.program.clone();
        if self.shell.breakpoints.remove_disabled(program.as_deref(), addr) {
            let at = self.describe_pc(addr);
            self.note(ctx, NoteKind::Info, format!("Breakpoint removed from {at}"));
            return;
        }
        let set = self.machine.toggle_breakpoint(addr);
        let at = self.describe_pc(addr);
        if set {
            let is_instruction = self.machine.program.as_ref().is_none_or(|p| p.text_at(addr).is_some());
            if is_instruction {
                self.note(ctx, NoteKind::Info, format!("Breakpoint set at {at}"));
            } else {
                self.note(ctx, NoteKind::Warning, format!("Breakpoint set at {at}, but no instruction is there"));
            }
        } else {
            self.note(ctx, NoteKind::Info, format!("Breakpoint removed from {at}"));
        }
    }

    /// Toggle a breakpoint on the first instruction of a source line (editor
    /// gutter, F9 in the editor). Breakpoints live on assembled instructions,
    /// so a missing or out-of-date program is assembled first when
    /// auto-assemble is on. A disabled breakpoint on the line is removed.
    pub(in crate::app) fn toggle_breakpoint_at_line(&mut self, ctx: &egui::Context, loc: SourceLoc) {
        self.check_includes_now();
        if self.machine.program.is_none() || self.doc.needs_assemble() {
            if self.settings.auto_assemble && !self.run.running {
                if !self.assemble(ctx, false) {
                    return;
                }
            } else if self.machine.program.is_none() {
                self.log.push(
                    LogKind::Info,
                    "Breakpoints go on assembled instructions: assemble the program (F3) first, then set them.",
                );
                self.note(ctx, NoteKind::Warning, "Assemble the program (F3) before setting breakpoints.");
                return;
            } else if !self.shell.stale_warned {
                self.shell.stale_warned = true;
                self.log.push(
                    LogKind::Warning,
                    "The source changed since it was assembled, so breakpoints use the old line numbers. \
                     Press F3 to assemble your changes.",
                );
            }
        }
        let Some(program) = self.machine.program.clone() else { return };
        // A disabled breakpoint on the line counts as present: toggling removes it.
        self.sync_breakpoint_lines();
        if let Some(&addr) = self.shell.breakpoints.disabled_on_line(&program, loc).first() {
            self.toggle_breakpoint(ctx, addr);
            return;
        }
        match program.first_address_for_line(loc) {
            Some(addr) => self.toggle_breakpoint(ctx, addr),
            None => {
                let text = reports::no_code_on_line(loc.line);
                self.log.push_at(LogKind::Info, text.clone(), loc);
                self.note(ctx, NoteKind::Info, text);
            }
        }
    }

    /// F9: the cursor line ([`Self::cursor_loc`]) while the editor has the
    /// keyboard focus; else the selected row while the Text Segment tab is in
    /// front; else the cursor line while the Editor tab is in front; else the
    /// current instruction.
    pub(in crate::app) fn toggle_breakpoint_here(&mut self, ctx: &egui::Context) {
        if self.workbench.stage == crate::workbench::Stage::Run
            && let Some(loc) = self.panels.code_view.selected_loc()
        {
            self.toggle_breakpoint_at_line(ctx, loc);
            return;
        }
        let editor_line = self.workbench.is_active(Tab::Editor).then(|| self.cursor_loc()).flatten();
        let typing = ctx.memory(|m| m.has_focus(editor::text_id()));
        if typing && let Some(loc) = editor_line {
            self.toggle_breakpoint_at_line(ctx, loc);
            return;
        }
        if self.workbench.is_active(Tab::TextSegment)
            && let Some(addr) = self.panels.text_segment.selected()
            && self.machine.program.as_ref().is_some_and(|p| p.text_at(addr).is_some())
        {
            self.toggle_breakpoint(ctx, addr);
            return;
        }
        if let Some(loc) = editor_line {
            self.toggle_breakpoint_at_line(ctx, loc);
            return;
        }
        if self.machine.program.is_some() {
            self.toggle_breakpoint(ctx, self.machine.cpu.pc);
        } else {
            self.note(ctx, NoteKind::Warning, "Click a line in the editor (or assemble with F3) to set a breakpoint.");
        }
    }

    /// Turn the breakpoint at `addr` off without removing it (the machine no
    /// longer stops there; the gutters draw a `bp_off` dot), or back on.
    pub(in crate::app) fn set_breakpoint_enabled(&mut self, ctx: &egui::Context, addr: u32, on: bool) {
        self.sync_breakpoint_lines();
        let Some(program) = self.machine.program.clone() else {
            self.note(ctx, NoteKind::Warning, "Assemble the program (F3) before turning breakpoints on or off.");
            return;
        };
        let book = &mut self.shell.breakpoints;
        if book.set_enabled(&mut self.machine.breakpoints, &program, addr, on) {
            let at = self.describe_pc(addr);
            let what = if on { "enabled" } else { "disabled" };
            self.note(ctx, NoteKind::Info, format!("Breakpoint {what} at {at}"));
        }
    }

    /// Turn every breakpoint off (`on == false`) or back on (Disable all / Enable all).
    pub(in crate::app) fn set_all_breakpoints_enabled(&mut self, ctx: &egui::Context, on: bool) {
        self.sync_breakpoint_lines();
        let Some(program) = self.machine.program.clone() else { return };
        let book = &mut self.shell.breakpoints;
        let addrs: Vec<u32> = if on {
            book.disabled_addrs.iter().copied().collect()
        } else {
            self.machine.breakpoints.iter().copied().collect()
        };
        let n = addrs.into_iter().filter(|&a| book.set_enabled(&mut self.machine.breakpoints, &program, a, on)).count();
        if n > 0 {
            let s = if n == 1 { "" } else { "s" };
            let what = if on { "Enabled" } else { "Disabled" };
            self.note(ctx, NoteKind::Info, format!("{what} {n} breakpoint{s}"));
        }
    }

    /// What the user did in the Breakpoints window.
    pub(in crate::app) fn handle_breakpoint_event(&mut self, ctx: &egui::Context, ev: BreakpointEvent) {
        match ev {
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
            BreakpointEvent::SetEnabled(addr, on) => self.set_breakpoint_enabled(ctx, addr, on),
            BreakpointEvent::SetAllEnabled(on) => self.set_all_breakpoints_enabled(ctx, on),
        }
    }

    /// Put back a breakpoint book (the Undo of Clear all): its lines with the
    /// addresses they have in the loaded program, and its disabled set. The
    /// hit counts stay as they are now (they are never rewound). A book of
    /// another document (the file changed since) is not put back.
    pub fn restore_breakpoints(&mut self, mut book: BreakpointBook) {
        if book.document().is_some_and(|doc| doc != self.doc.id) {
            return;
        }
        self.machine.breakpoints = match &self.machine.program {
            Some(program) => breakpoint_list::to_addresses(program, &book.lines),
            None => book.addrs.clone(),
        };
        book.addrs = self.machine.breakpoints.clone();
        if let Some(program) = &self.machine.program {
            book.lines = breakpoint_list::to_lines(program, &self.machine.breakpoints);
        }
        book.hits = std::mem::take(&mut self.shell.breakpoints.hits);
        if book.document().is_none() {
            let disabled = std::mem::take(&mut book.disabled);
            book.adopt(self.doc.id, disabled);
        }
        book.unresolve();
        self.shell.breakpoints = book;
        self.sync_breakpoint_lines();
    }

    /// Store the document's breakpoints in the session, enabled and disabled
    /// (the only way session data touches breakpoints).
    pub(in crate::app) fn breakpoints_into_session(&self, s: &mut Session) {
        // The breakpoints belong to the document the session brings back.
        if s.file.is_some() || s.text.is_some() {
            s.breakpoints = self.shell.breakpoints.lines.clone();
            s.disabled_breakpoints = self.shell.breakpoints.disabled.clone();
        }
    }

    /// Take the document's breakpoints from a restored session (they come back
    /// on their lines after the first assemble, the disabled ones disabled),
    /// or else the ones remembered for its file. Not when the file could not
    /// be reopened and the default program came instead.
    pub(in crate::app) fn breakpoints_from_session(&mut self, s: &Session) {
        let (lines, disabled) = if self.doc.path != s.file {
            (Vec::new(), Vec::new())
        } else if !s.breakpoints.is_empty() || !s.disabled_breakpoints.is_empty() {
            (s.breakpoints.clone(), s.disabled_breakpoints.clone())
        } else {
            let store = &self.shell.bp_store;
            self.doc.path.as_deref().map(|p| (store.get(p), store.get_disabled(p))).unwrap_or_default()
        };
        self.shell.breakpoints.lines = lines;
        self.shell.breakpoints.addrs.clear();
        self.shell.breakpoints.adopt(self.doc.id, disabled);
    }
}
