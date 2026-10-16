//! The status bar at the bottom of the window, and the colour-coded status
//! chip shared with the toolbar.

use crate::run_loop::group_thousands;
use crate::theme::{Palette, palette};
use eframe::egui::{self, Color32, RichText};
use mips_core::isa::{DisasmOptions, disassemble};
use mips_core::{Halt, Machine, Status};

/// What the program is doing, as shown to the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusKind {
    /// No program assembled.
    Idle,
    /// Assembled and loaded, nothing executed yet.
    Ready,
    /// Running continuously.
    Running,
    /// Running, but waiting out a `sleep` syscall.
    Sleeping,
    /// Blocked until the user types input or answers a dialog.
    WaitingForInput,
    /// Stopped part-way (after stepping or pausing).
    Paused,
    /// Stopped at a breakpoint.
    PausedAtBreakpoint,
    /// Exited with this code.
    Finished(i32),
    /// Ran past the last instruction.
    FinishedDroppedOff,
    /// Stopped by a runtime error.
    Error,
}

impl StatusKind {
    /// Classify the machine state.
    pub fn classify(
        status: &Status,
        running: bool,
        sleeping: bool,
        paused_at_breakpoint: Option<u32>,
        pc: u32,
        executed: u64,
    ) -> Self {
        match status {
            Status::Idle => StatusKind::Idle,
            Status::Halted(Halt::Exited { code }) => StatusKind::Finished(*code),
            Status::Halted(Halt::DroppedOff { .. }) => StatusKind::FinishedDroppedOff,
            Status::Halted(Halt::Error(_)) => StatusKind::Error,
            Status::WaitingForInput(_) => StatusKind::WaitingForInput,
            Status::Ready if running && sleeping => StatusKind::Sleeping,
            Status::Ready if running => StatusKind::Running,
            Status::Ready if paused_at_breakpoint == Some(pc) => StatusKind::PausedAtBreakpoint,
            Status::Ready if executed > 0 => StatusKind::Paused,
            Status::Ready => StatusKind::Ready,
        }
    }

    /// Short label for the chip.
    pub fn label(self) -> String {
        match self {
            StatusKind::Idle => "Idle".into(),
            StatusKind::Ready => "Ready".into(),
            StatusKind::Running => "Running".into(),
            StatusKind::Sleeping => "Running (sleep)".into(),
            StatusKind::WaitingForInput => "Waiting for input".into(),
            StatusKind::Paused => "Paused".into(),
            StatusKind::PausedAtBreakpoint => "Paused at breakpoint".into(),
            StatusKind::Finished(code) => format!("Finished (exit code {code})"),
            StatusKind::FinishedDroppedOff => "Finished (end of program)".into(),
            StatusKind::Error => "Error".into(),
        }
    }

    /// Longer explanation (tooltip).
    pub fn explanation(self) -> &'static str {
        match self {
            StatusKind::Idle => "No program is loaded. Press Assemble (F3) to assemble the code in the editor.",
            StatusKind::Ready => {
                "The program is assembled and loaded. Press Run (F5) to run it, or Step (F7) to execute one \
                 instruction at a time."
            }
            StatusKind::Running => "The program is running. Press Pause (F6) to stop and inspect it.",
            StatusKind::Sleeping => "The program is running but waiting out a sleep syscall (32).",
            StatusKind::WaitingForInput => {
                "The program is waiting for you: type into the Console and press Enter, or answer the dialog."
            }
            StatusKind::Paused => {
                "Execution is paused. Step (F7), Step Back (F8) or Continue (F5); registers and memory can be edited."
            }
            StatusKind::PausedAtBreakpoint => {
                "Execution stopped before the instruction with a breakpoint. Press Continue (F5) or Step (F7)."
            }
            StatusKind::Finished(_) => {
                "The program called exit. Press Reset (F12) to run it again, or Step Back (F8) to go back."
            }
            StatusKind::FinishedDroppedOff => {
                "The program ran past its last instruction (it did not call exit, syscall 10). Press Reset \
                 (F12) to run it again."
            }
            StatusKind::Error => {
                "The program stopped because of a runtime error; see the Messages panel. Step Back (F8) to \
                 examine the state before the error, or Reset (F12)."
            }
        }
    }

    /// Chip colour from the theme palette.
    pub fn color(self, p: &Palette) -> Color32 {
        match self {
            StatusKind::Idle => p.muted,
            StatusKind::Ready | StatusKind::Paused => p.info,
            StatusKind::Running | StatusKind::Sleeping => p.success,
            StatusKind::WaitingForInput => p.warning,
            StatusKind::PausedAtBreakpoint => p.breakpoint,
            StatusKind::Finished(_) | StatusKind::FinishedDroppedOff => p.success,
            StatusKind::Error => p.error,
        }
    }
}

/// A rounded, tinted label showing a status.
pub fn status_chip(ui: &mut egui::Ui, kind: StatusKind) -> egui::Response {
    let p = palette(ui);
    let color = kind.color(&p);
    egui::Frame::new()
        .fill(color.gamma_multiply(0.18))
        .stroke(egui::Stroke::new(1.0, color.gamma_multiply(0.7)))
        .corner_radius(8.0)
        .inner_margin(egui::Margin::symmetric(8, 1))
        .show(ui, |ui| ui.label(RichText::new(format!("• {}", kind.label())).color(color).strong()))
        .response
        .on_hover_text(kind.explanation())
}

/// A transient note shown in the status bar ("Breakpoint set at …").
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub text: String,
    pub kind: NoteKind,
    /// `egui` time (seconds) when the note expires.
    pub until: f64,
}

/// Colour class of a [`Note`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteKind {
    Info,
    Success,
    Warning,
    Error,
}

impl NoteKind {
    pub fn color(self, p: &Palette) -> Color32 {
        match self {
            NoteKind::Info => p.info,
            NoteKind::Success => p.success,
            NoteKind::Warning => p.warning,
            NoteKind::Error => p.error,
        }
    }
}

/// How long a note stays visible.
pub const NOTE_SECONDS: f64 = 6.0;

/// Everything the status bar shows, gathered by the app each frame.
#[derive(Clone, Debug, Default)]
pub struct StatusBarInfo {
    pub kind: Option<StatusKind>,
    pub pc: Option<u32>,
    pub instruction: Option<String>,
    pub executed: u64,
    pub history: usize,
    pub history_limit: usize,
    pub file_title: String,
    pub cursor: Option<(u32, u32)>,
    pub note: Option<Note>,
}

/// The instruction at the PC, disassembled with label names, if a program is loaded.
pub fn current_instruction_text(machine: &Machine, reg_names: bool) -> Option<String> {
    let program = machine.program.as_ref()?;
    let pc = machine.cpu.pc;
    let instr = machine.current_instruction()?;
    let lookup = |a: u32| program.label_at(a).map(str::to_string);
    let opts = DisasmOptions { reg_names, hex_imm: false, symbols: Some(&lookup) };
    Some(disassemble(&instr, pc, &opts))
}

/// Draw the status bar contents. The file name and cursor position sit on
/// the right; the left side (status, PC, counters, note) is truncated when
/// the window is too narrow, so the two never overlap.
pub fn show(ui: &mut egui::Ui, info: &StatusBarInfo) {
    let p = palette(ui);
    egui::Sides::new().shrink_left().truncate().show(
        ui,
        |ui| {
            if let Some(kind) = info.kind {
                status_chip(ui, kind);
            }
            if let Some(pc) = info.pc {
                ui.separator();
                ui.label(RichText::new(format!("PC 0x{pc:08x}")).monospace())
                    .on_hover_text("Program counter: the address of the next instruction to execute.");
                if let Some(text) = &info.instruction {
                    ui.label(RichText::new(text).monospace().color(p.syn_instruction))
                        .on_hover_text("The instruction at the PC (it executes on the next step).");
                }
                ui.separator();
                ui.label(format!("{} executed", group_thousands(info.executed)))
                    .on_hover_text("Instructions executed since the program was loaded or reset.");
                ui.separator();
                let history = if info.history_limit == 0 {
                    "Undo off".to_string()
                } else {
                    format!("Undo {}", group_thousands(info.history as u64))
                };
                ui.label(history).on_hover_text(format!(
                    "How many steps Step Back (F8) can undo (history limit: {}). Change the limit in Settings.",
                    group_thousands(info.history_limit as u64)
                ));
            }
            if let Some(note) = &info.note {
                ui.separator();
                ui.label(RichText::new(&note.text).color(note.kind.color(&p))).on_hover_text(&note.text);
            }
        },
        |ui| {
            if let Some((line, col)) = info.cursor {
                ui.label(RichText::new(format!("Ln {line}, Col {col}")).monospace())
                    .on_hover_text("Position of the text cursor in the editor.");
                ui.separator();
            }
            ui.label(&info.file_title).on_hover_text("The file being edited (• = unsaved changes).");
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::{IoRequest, RuntimeError};

    fn classify(status: &Status, running: bool) -> StatusKind {
        StatusKind::classify(status, running, false, None, 0x0040_0000, 0)
    }

    #[test]
    fn classifies_every_status() {
        assert_eq!(classify(&Status::Idle, false), StatusKind::Idle);
        assert_eq!(classify(&Status::Ready, false), StatusKind::Ready);
        assert_eq!(classify(&Status::Ready, true), StatusKind::Running);
        assert_eq!(StatusKind::classify(&Status::Ready, true, true, None, 0, 5), StatusKind::Sleeping);
        assert_eq!(classify(&Status::WaitingForInput(IoRequest::ReadInt), true), StatusKind::WaitingForInput);
        assert_eq!(classify(&Status::Halted(Halt::Exited { code: 3 }), false), StatusKind::Finished(3));
        assert_eq!(classify(&Status::Halted(Halt::DroppedOff { pc: 0 }), false), StatusKind::FinishedDroppedOff);
        let err = RuntimeError { pc: 0, cause: None, bad_addr: None, message: "x".into() };
        assert_eq!(classify(&Status::Halted(Halt::Error(err)), false), StatusKind::Error);
    }

    #[test]
    fn paused_states() {
        let pc = 0x0040_0010;
        assert_eq!(StatusKind::classify(&Status::Ready, false, false, Some(pc), pc, 4), StatusKind::PausedAtBreakpoint);
        // Once the PC moves on, it is an ordinary pause.
        assert_eq!(StatusKind::classify(&Status::Ready, false, false, Some(pc), pc + 4, 5), StatusKind::Paused);
        assert_eq!(StatusKind::classify(&Status::Ready, false, false, None, pc, 0), StatusKind::Ready);
    }

    #[test]
    fn labels_and_colours() {
        assert_eq!(StatusKind::Finished(0).label(), "Finished (exit code 0)");
        assert_eq!(StatusKind::PausedAtBreakpoint.label(), "Paused at breakpoint");
        let p = crate::theme::DARK;
        assert_eq!(StatusKind::Error.color(&p), p.error);
        assert_eq!(StatusKind::Idle.color(&p), p.muted);
        assert_eq!(StatusKind::PausedAtBreakpoint.color(&p), p.breakpoint);
        for k in [StatusKind::Idle, StatusKind::Ready, StatusKind::Running, StatusKind::Error] {
            assert!(!k.explanation().is_empty());
        }
        assert_eq!(NoteKind::Warning.color(&p), p.warning);
    }
}
