//! Breakpoints by source line: toggling them (the only place that does), clearing them, and
//! remembering them per file.

use super::MipsApp;
use crate::breakpoint_list;
use crate::docking;
use crate::panels::{LogKind, Tab, editor};
use crate::reports;
use crate::status_bar::NoteKind;
use eframe::egui;
use mips_core::SourceLoc;

impl MipsApp {
    /// Bring the source-line image of the breakpoints up to date after any
    /// change to `machine.breakpoints`.
    pub(in crate::app) fn sync_breakpoint_lines(&mut self) {
        if self.machine.breakpoints == self.shell.bp_addrs {
            return;
        }
        self.shell.bp_addrs = self.machine.breakpoints.clone();
        match &self.machine.program {
            Some(program) => self.shell.bp_lines = breakpoint_list::to_lines(program, &self.machine.breakpoints),
            // Without a program the lines cannot be known; only clearing them is.
            None if self.machine.breakpoints.is_empty() => self.shell.bp_lines.clear(),
            None => {}
        }
    }

    /// Store the document's breakpoints for its file (so reopening it brings them back).
    pub(in crate::app) fn remember_breakpoints(&mut self) {
        self.sync_breakpoint_lines();
        if let Some(path) = self.doc.path.clone() {
            self.shell.bp_store.set(&path, self.shell.bp_lines.clone());
        }
    }

    /// Remove every breakpoint (also the ones remembered by line).
    pub(in crate::app) fn clear_breakpoints(&mut self, ctx: &egui::Context) {
        let n = self.machine.breakpoints.len().max(self.shell.bp_lines.len());
        self.machine.breakpoints.clear();
        self.shell.bp_lines.clear();
        self.shell.bp_addrs.clear();
        let s = if n == 1 { "" } else { "s" };
        self.note(ctx, NoteKind::Info, format!("Removed {n} breakpoint{s}"));
    }

    pub(in crate::app) fn toggle_breakpoint(&mut self, ctx: &egui::Context, addr: u32) {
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
    /// auto-assemble is on.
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
        match program.first_address_for_line(loc) {
            Some(addr) => self.toggle_breakpoint(ctx, addr),
            None => {
                let text = reports::no_code_on_line(loc.line);
                self.log.push_at(LogKind::Info, text.clone(), loc);
                self.note(ctx, NoteKind::Info, text);
            }
        }
    }

    /// F9: the editor's cursor line while the editor has the keyboard focus;
    /// else the selected row while the Text Segment tab is in front; else
    /// the editor's cursor line while the Editor tab is in front; else the
    /// current instruction.
    pub(in crate::app) fn toggle_breakpoint_here(&mut self, ctx: &egui::Context) {
        let editor_line = docking::is_active(&self.dock, Tab::Editor).then(|| self.editor_cursor()).flatten();
        let typing = ctx.memory(|m| m.has_focus(editor::text_id()));
        if typing && let Some((line, _)) = editor_line {
            self.toggle_breakpoint_at_line(ctx, SourceLoc::new(0, line));
            return;
        }
        if docking::is_active(&self.dock, Tab::TextSegment)
            && let Some(addr) = self.panels.text_segment.selected()
            && self.machine.program.as_ref().is_some_and(|p| p.text_at(addr).is_some())
        {
            self.toggle_breakpoint(ctx, addr);
            return;
        }
        if let Some((line, _)) = editor_line {
            self.toggle_breakpoint_at_line(ctx, SourceLoc::new(0, line));
            return;
        }
        if self.machine.program.is_some() {
            self.toggle_breakpoint(ctx, self.machine.cpu.pc);
        } else {
            self.note(ctx, NoteKind::Warning, "Click a line in the editor (or assemble with F3) to set a breakpoint.");
        }
    }
}
