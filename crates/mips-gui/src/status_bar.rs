//! The status bar at the bottom of the window (SS §8), and the colour-coded
//! status chip shared with the toolbar.
//!
//! [`line_for`] builds the [`StatusLine`] of a stage (Run: [`run::line`], the
//! SS §8.2 table; Write and Assemble: their stage models), and [`show`] draws
//! it as the 34·s caps bar.

pub mod run;

#[cfg(test)]
mod render_tests;
#[cfg(test)]
mod run_tests;

use crate::header::StageInputs;
use crate::run_loop::group_thousands;
use crate::theme::{Palette, ThemeId, palette};
use crate::wb::text::{self as wb_text, GlyphText, Weight};
use crate::wb::{Icon, TypeRole, focus, icons, metrics};
use crate::workbench::{LayoutMode, Stage};
use crate::{assemble_stage, write_stage};
use eframe::egui::text::TextWrapping;
use eframe::egui::{self, Color32, CursorIcon, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use mips_core::isa::{DisasmOptions, disassemble};
use mips_core::layout::TEXT_BASE;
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
    pub instruction: Option<PcInstruction>,
    pub executed: u64,
    pub history: usize,
    pub history_limit: usize,
    pub file_title: String,
    pub cursor: Option<(u32, u32)>,
    pub note: Option<Note>,
}

/// What the status bar shows for the instruction at the PC.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PcInstruction {
    /// The instruction that executes on the next step, disassembled with label names.
    Code(String),
    /// The program finished, or the PC is just past its last instruction.
    EndOfProgram,
    /// Nothing executable is at the PC (e.g. after a jump into data).
    NoInstruction,
}

impl PcInstruction {
    /// Text shown in the status bar.
    pub fn text(&self) -> &str {
        match self {
            PcInstruction::Code(text) => text,
            PcInstruction::EndOfProgram => "(end of program)",
            PcInstruction::NoInstruction => "(no instruction)",
        }
    }

    /// Tooltip explaining the text.
    pub fn tooltip(&self) -> &'static str {
        match self {
            PcInstruction::Code(_) => "The instruction at the PC (it executes on the next step).",
            PcInstruction::EndOfProgram => {
                "The program has finished: there is no next instruction. Press Reset (F12) to run it again."
            }
            PcInstruction::NoInstruction => {
                "The PC does not point at an instruction the CPU can execute, so the next step stops with an \
                 error."
            }
        }
    }
}

/// The instruction at the PC, if a program is loaded.
///
/// What the CPU will do decides what is shown ([`Machine::is_executable`],
/// the rule the fetch stage uses): an assembled instruction, or with
/// self-modifying code any word of a mapped page (a zero word is a `nop`),
/// is disassembled; at the end of the user text (where execution drops off)
/// it says "end of program", and anywhere else, or at a misaligned PC,
/// "no instruction". Decoding whatever memory holds would show a misleading
/// `nop` past the end of the program.
pub fn pc_instruction(machine: &Machine, reg_names: bool) -> Option<PcInstruction> {
    let program = machine.program.as_ref()?;
    if machine.status == Status::Idle {
        return None;
    }
    if matches!(machine.status, Status::Halted(Halt::Exited { .. } | Halt::DroppedOff { .. })) {
        return Some(PcInstruction::EndOfProgram);
    }
    let pc = machine.cpu.pc;
    let fetchable = pc.is_multiple_of(4) && pc >= TEXT_BASE;
    if !fetchable || !machine.is_executable(pc) {
        let end = program.user_text_range().map_or(TEXT_BASE, |(_, end)| end);
        return Some(if pc == end { PcInstruction::EndOfProgram } else { PcInstruction::NoInstruction });
    }
    let Some(instr) = machine.current_instruction() else { return Some(PcInstruction::NoInstruction) };
    let lookup = |a: u32| program.label_at(a).map(str::to_string);
    let opts = DisasmOptions { reg_names, hex_imm: false, symbols: Some(&lookup) };
    Some(PcInstruction::Code(disassemble(&instr, pc, &opts)))
}

/// Hover text of the instruction count.
pub const EXECUTED_TOOLTIP: &str = "Instructions executed since the program was loaded or reset. Click for the \
                                    instruction mix (View › Statistics).";

/// Draw today's status bar contents (used until SHELL switches the frame loop
/// to [`show`]; INTEGRATION deletes it). The file name and cursor position sit
/// on the right; the left side (status, PC, counters, note) is truncated when
/// the window is too narrow, so the two never overlap. Returns true when the
/// instruction count was clicked (open the Statistics window).
pub fn show_legacy(ui: &mut egui::Ui, info: &StatusBarInfo) -> bool {
    let p = palette(ui);
    let mut open_statistics = false;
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
                if let Some(instr) = &info.instruction {
                    let color = match instr {
                        PcInstruction::Code(_) => p.syn_instruction,
                        PcInstruction::EndOfProgram | PcInstruction::NoInstruction => p.muted,
                    };
                    ui.label(RichText::new(instr.text()).monospace().color(color)).on_hover_text(instr.tooltip());
                }
                ui.separator();
                let executed = egui::Label::new(format!("{} executed", group_thousands(info.executed)))
                    .sense(egui::Sense::click());
                if ui.add(executed).on_hover_text(EXECUTED_TOOLTIP).clicked() {
                    open_statistics = true;
                }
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
    open_statistics
}

// ---- The workbench status bar (PLAN §3 C13): the line model, the Run-state
// table ([`run`]) and the rendering.

/// The colour role of the status bar's lead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusRole {
    Fg,
    Ok,
    Warn,
    Error,
    Info,
}

/// A clickable status item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusClick {
    /// STEP n: open Statistics.
    Statistics,
    /// PC: focus the Machine tab.
    Machine,
}

/// The status bar's first item: a painted icon and the state in its role colour.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusLead {
    pub icon: Icon,
    pub text: String,
    pub role: StatusRole,
}

/// One status item.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusItem {
    pub text: String,
    pub tooltip: Option<String>,
    pub click: Option<StatusClick>,
}

/// Everything the status bar shows.
#[derive(Clone, Debug, PartialEq)]
pub struct StatusLine {
    pub lead: Option<StatusLead>,
    pub items: Vec<StatusItem>,
    /// The right side: a live note or the stage's right text.
    pub right: String,
    pub right_tooltip: Option<String>,
    pub right_is_note: bool,
}

/// The status line of a stage: Write and Assemble come from their stage
/// models, Run from the run situation (SS §8.2).
pub fn line_for(stage: Stage, inputs: &StageInputs) -> StatusLine {
    match stage {
        Stage::Write => write_stage::status(inputs),
        Stage::Assemble => assemble_stage::status(inputs),
        Stage::Run => run::line(inputs),
    }
}

/// Today's status data as a status line: the status chip, PC, step count and
/// the note or file name. The Run stage no longer uses it; it stays only for
/// the transitional Write / Assemble stage models until SHELL-HEADER replaces
/// them (INTEGRATION deletes it with `show_legacy`).
pub fn transitional_line(inputs: &StageInputs) -> StatusLine {
    let kind = inputs.ui.status;
    let role = match kind {
        StatusKind::Idle => StatusRole::Fg,
        StatusKind::Ready | StatusKind::Paused => StatusRole::Info,
        StatusKind::Running | StatusKind::Sleeping | StatusKind::Finished(_) | StatusKind::FinishedDroppedOff => {
            StatusRole::Ok
        }
        StatusKind::WaitingForInput | StatusKind::PausedAtBreakpoint => StatusRole::Warn,
        StatusKind::Error => StatusRole::Error,
    };
    let lead = StatusLead { icon: Icon::Dot, text: status_caps(&kind.label()), role };
    let mut items = Vec::new();
    if inputs.machine.status != Status::Idle {
        items.push(StatusItem {
            text: format!("PC 0x{:08x}", inputs.machine.cpu.pc),
            tooltip: Some("Program counter: the address of the next instruction to execute.".to_string()),
            click: Some(StatusClick::Machine),
        });
        items.push(StatusItem {
            text: format!("STEP {}", group_thousands(inputs.machine.stats.instructions)),
            tooltip: Some(EXECUTED_TOOLTIP.to_string()),
            click: Some(StatusClick::Statistics),
        });
    }
    let (right, right_is_note) = match inputs.note {
        Some(note) => (note.text.clone(), true),
        None => (inputs.file_label.clone(), false),
    };
    StatusLine { lead: Some(lead), items, right, right_tooltip: None, right_is_note }
}

/// The text colour of a lead role (SS §8.1).
pub fn role_color(p: &Palette, role: StatusRole) -> Color32 {
    match role {
        StatusRole::Fg => p.status_fg,
        StatusRole::Ok => p.status_ok,
        StatusRole::Warn => p.status_warn,
        StatusRole::Error => p.status_error,
        StatusRole::Info => p.status_info,
    }
}

/// Size of the lead's painted icon, in em of the status font: about 10 px at
/// the board's 12 px, each sized so its ink matches the board's glyph (the
/// bullet 5 px, ■ 7 px, ❚❚ 9 px tall, ⚡ 5 × 8 px).
pub fn lead_icon_em(icon: Icon) -> f32 {
    match icon {
        Icon::Dot => 0.38,
        Icon::Bolt => 0.68,
        Icon::QuarterDot | Icon::CheckRound => 0.7,
        Icon::Stop => 0.76,
        Icon::Pause => 0.9,
        _ => 0.8,
    }
}

/// The weight of the lead's text: regular as on the Light boards (`WbRun*`),
/// semibold as on the Dark and Phosphor boards (`SysRunDark`,
/// `SysRunPhosphor`); on Phosphor every role is #050805, so the weight is what
/// sets the state apart.
pub fn lead_weight(p: &Palette) -> Weight {
    match p.id {
        ThemeId::Light => Weight::Regular,
        ThemeId::Dark | ThemeId::Phosphor => Weight::SemiBold,
    }
}

/// The layout of the status bar at a content width (SS §8.1): the side
/// padding and the gap between items, in points.
pub fn spacing(mode: LayoutMode) -> (f32, f32) {
    match mode {
        LayoutMode::Wide => (20.0, 22.0),
        LayoutMode::Medium | LayoutMode::Compact => (16.0, 20.0),
    }
}

/// One run of status text, laid out in the `Status` role (no case change: the
/// line's texts are already cased, SS §8.4).
fn status_text(ui: &Ui, text: &str, color: Color32, wrap: TextWrapping) -> GlyphText {
    wb_text::layout_glyphs(ui.ctx(), &[(text, wb_text::format(ui, TypeRole::Status, color))], wrap)
}

/// Paint `laid` with its left edge at `left`, centred on `mid`; returns its rect.
fn paint_text(painter: &egui::Painter, laid: &GlyphText, left: f32, mid: f32, color: Color32) -> Rect {
    let rect = Rect::from_min_size(pos2(left, mid - laid.size().y / 2.0), laid.size());
    laid.paint(painter, rect.min - laid.galley.rect.min.to_vec2(), color);
    rect
}

/// Draw a status line (SS §8.1) across the available width: the 34·s bar in
/// `status_bg` (it paints its own background, so the shell's panel needs no
/// frame), padding 0 20 (16 below Wide), items 22 apart (20); the lead's
/// painted icon and text in the role colour, items and right text in
/// `status_fg`. The left side never truncates; the right text shrinks first
/// (cut with "…", the full text on hover). Returns the item clicked: `STEP` /
/// `STEPS` → Statistics, `PC` → Machine (also by keyboard: the clickable items
/// take Tab focus).
pub fn show(ui: &mut Ui, line: &StatusLine) -> Option<StatusClick> {
    let p = palette(ui);
    let m = metrics(ui);
    let (pad, gap) = spacing(LayoutMode::of(ui.ctx().content_rect().width()));
    let (bar, bar_response) = ui.allocate_exact_size(vec2(ui.available_width(), m.status_h), Sense::hover());
    let painter = ui.painter_at(bar);
    painter.rect_filled(bar, 0.0, p.status_bg);
    let font = wb_text::font(ui, TypeRole::Status);
    let (space, digit) = ui.ctx().fonts_mut(|f| (f.glyph_width(&font, ' '), f.glyph_width(&font, '0')));
    let mid = bar.center().y;
    let id = bar_response.id;
    let mut x = bar.left() + pad;
    let mut clicked = None;

    if let Some(lead) = &line.lead {
        let color = role_color(&p, lead.role);
        let side = lead_icon_em(lead.icon) * font.size;
        let slot = side.max(digit);
        let format = wb_text::format_with(
            wb_text::font_weighted(ui, TypeRole::Status, lead_weight(&p)),
            TypeRole::Status,
            color,
        );
        let laid = wb_text::layout_glyphs(ui.ctx(), &[(&lead.text, format)], TextWrapping::no_max_width());
        let text = paint_text(&painter, &laid, x + slot + space, mid, color);
        // On the capitals' centre line, half a point below the line box's centre.
        let icon_mid = text.center().y + 0.5;
        icons::paint(
            &painter,
            Rect::from_center_size(pos2(x + slot / 2.0, icon_mid), vec2(side, side)),
            lead.icon,
            color,
        );
        let lead_rect = Rect::from_min_max(pos2(x, text.top()), text.max);
        let response = ui.interact(lead_rect, id.with("lead"), Sense::hover());
        if let Some(tip) = run::lead_explanation(lead) {
            response.on_hover_text(tip);
        }
        x = text.right() + gap;
    }

    for (i, item) in line.items.iter().enumerate() {
        let laid = status_text(ui, &item.text, p.status_fg, TextWrapping::no_max_width());
        let text = paint_text(&painter, &laid, x, mid, p.status_fg);
        let hit = text.expand2(vec2(4.0, 4.0)).intersect(bar);
        let sense = if item.click.is_some() { Sense::click() } else { Sense::hover() };
        let mut response = ui.interact(hit, id.with(i), sense);
        let kind = if item.click.is_some() { egui::WidgetType::Button } else { egui::WidgetType::Label };
        response.widget_info(|| egui::WidgetInfo::labeled(kind, true, &item.text));
        if item.click.is_some() {
            if response.hovered() {
                let y = text.bottom() + 1.0;
                painter.line_segment([pos2(text.left(), y), pos2(text.right(), y)], Stroke::new(1.0, p.status_fg));
            }
            focus::ring(ui, &response);
            response = response.on_hover_cursor(CursorIcon::PointingHand);
        }
        if let Some(tip) = &item.tooltip {
            response = response.on_hover_text(tip);
        }
        if response.clicked() {
            clicked = item.click;
        }
        x = text.right() + gap;
    }

    let right_edge = bar.right() - pad;
    let room = right_edge - x;
    if !line.right.is_empty() && room > digit {
        let full = status_text(ui, &line.right, p.status_fg, TextWrapping::no_max_width());
        let truncated = full.size().x > room;
        let laid = if truncated {
            status_text(ui, &line.right, p.status_fg, TextWrapping::truncate_at_width(room))
        } else {
            full
        };
        let text = paint_text(&painter, &laid, right_edge - laid.size().x, mid, p.status_fg);
        if truncated || line.right_tooltip.is_some() {
            let response = ui.interact(text, id.with("right"), Sense::hover());
            response.on_hover_text(line.right_tooltip.as_deref().unwrap_or(&line.right));
        }
    }
    clicked
}

/// Exception mnemonics that keep their case in the caps status text.
const MNEMONICS: [&str; 12] = ["Int", "AdEL", "AdES", "IBE", "DBE", "Sys", "Bp", "RI", "CpU", "Ov", "Tr", "FPE"];

/// A hex literal (`0x0040`): kept as written, like the bar's `PC 0x00400068`.
fn is_hex_literal(word: &str) -> bool {
    word.strip_prefix("0x").is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_hexdigit()))
}

/// The status bar's caps: every word in capitals except exception mnemonics
/// (`Int AdEL AdES IBE DBE Sys Bp RI CpU Ov Tr FPE`) and hex literals.
pub fn status_caps(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if MNEMONICS.contains(&word.as_str()) || is_hex_literal(word) {
            out.push_str(word);
        } else {
            out.push_str(&word.to_uppercase());
        }
        word.clear();
    };
    for ch in text.chars() {
        if ch.is_alphanumeric() {
            word.push(ch);
        } else {
            flush(&mut word, &mut out);
            out.push(ch);
        }
    }
    flush(&mut word, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::{IoRequest, MachineConfig, RuntimeError};
    use std::sync::Arc;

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

    fn loaded(src: &str, config: MachineConfig) -> Machine {
        let program = mips_core::assemble(src, &mips_core::AsmOptions::default()).expect("assembles");
        let mut m = Machine::new(config);
        m.load(Arc::new(program));
        m
    }

    #[test]
    fn pc_instruction_never_disassembles_past_the_program() {
        assert_eq!(pc_instruction(&Machine::new(MachineConfig::default()), true), None, "nothing loaded");
        let src = "main: addi $t0, $zero, 1\n      li $v0, 10\n      syscall\n";
        let mut m = loaded(src, MachineConfig::default());
        let code = |m: &Machine| match pc_instruction(m, true) {
            Some(PcInstruction::Code(text)) => text,
            other => panic!("expected code, got {other:?}"),
        };
        assert!(code(&m).starts_with("addi $t0, $zero, 1"), "{}", code(&m));
        // After exit (the PC is one past the syscall): no misleading "nop".
        m.run(100);
        assert_eq!(m.status, Status::Halted(Halt::Exited { code: 0 }));
        assert_eq!(pc_instruction(&m, true), Some(PcInstruction::EndOfProgram));
        // Dropping off the end.
        let mut m = loaded("nop\n", MachineConfig::default());
        m.run(10);
        assert!(matches!(m.status, Status::Halted(Halt::DroppedOff { .. })));
        assert_eq!(pc_instruction(&m, true), Some(PcInstruction::EndOfProgram));
        // Not halted, but nothing assembled at the PC.
        let mut m = loaded("nop\nnop\n", MachineConfig::default());
        m.cpu.pc = TEXT_BASE + 8;
        assert_eq!(pc_instruction(&m, true), Some(PcInstruction::EndOfProgram));
        m.cpu.pc = 0x1001_0000;
        assert_eq!(pc_instruction(&m, true), Some(PcInstruction::NoInstruction));
        // With self-modifying code, a word the program stored executes, so it is shown.
        let config = MachineConfig { self_modifying_code: true, ..MachineConfig::default() };
        let mut m = loaded("nop\nnop\n", config);
        m.mem.poke_u32(TEXT_BASE + 8, 0x2008_0001); // addi $t0, $zero, 1
        m.cpu.pc = TEXT_BASE + 8;
        assert!(code(&m).starts_with("addi"), "{}", code(&m));
        // ... and any other word of a mapped page, a zero word being a nop (the
        // CPU executes it), except a zero word at the end of the user text,
        // where execution drops off.
        let heap = mips_core::layout::HEAP_BASE;
        m.mem.poke_u32(heap + 4, 0x2008_0001); // maps the heap page; HEAP_BASE itself stays 0
        m.cpu.pc = heap;
        assert!(m.is_executable(heap));
        assert_eq!(code(&m), "nop", "a zeroed heap word executes as a nop");
        m.cpu.pc = TEXT_BASE + 8;
        m.mem.poke_u32(TEXT_BASE + 8, 0);
        assert_eq!(pc_instruction(&m, true), Some(PcInstruction::EndOfProgram), "the CPU drops off here");
        m.cpu.pc = heap + 2;
        assert_eq!(pc_instruction(&m, true), Some(PcInstruction::NoInstruction), "a misaligned PC faults");
        for p in [PcInstruction::Code("nop".into()), PcInstruction::EndOfProgram, PcInstruction::NoInstruction] {
            assert!(!p.text().is_empty() && !p.tooltip().is_empty());
        }
        assert_eq!(PcInstruction::EndOfProgram.text(), "(end of program)");
        assert_eq!(PcInstruction::NoInstruction.text(), "(no instruction)");
    }

    #[test]
    fn status_caps_keeps_mnemonics() {
        assert_eq!(status_caps("Paused at breakpoint"), "PAUSED AT BREAKPOINT");
        // Hex literals keep their case, like the bar's own `PC 0x00400068`.
        assert_eq!(status_caps("stopped: AdEL at 0x0040_0010 (Ov, Tr)"), "STOPPED: AdEL AT 0x0040_0010 (Ov, Tr)");
        assert_eq!(status_caps("breakpoint set at 0x004000ac."), "BREAKPOINT SET AT 0x004000ac.");
        assert_eq!(status_caps("0x is no number, 0xg neither"), "0X IS NO NUMBER, 0XG NEITHER");
        assert_eq!(
            status_caps("every Int, AdES, IBE, DBE, Sys, Bp, RI, CpU and FPE"),
            "EVERY Int, AdES, IBE, DBE, Sys, Bp, RI, CpU AND FPE"
        );
        assert_eq!(status_caps("ints and adel are words"), "INTS AND ADEL ARE WORDS");
        assert_eq!(status_caps(""), "");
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
