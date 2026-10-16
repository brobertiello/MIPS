//! Program console: everything the program prints (syscalls 1–4, 11, 34–36,
//! writes to stdout/stderr) plus an input line for the read syscalls.
//!
//! Output can be huge (a runaway loop printing for minutes), so it is split
//! into display rows once ([`lines::LineIndex`], updated incrementally) and
//! only the visible rows are drawn.

pub mod input;
pub mod lines;

use super::reference::widgets::{copy_button, empty_state};
use super::{Action, PanelCtx};
use crate::theme::{Palette, palette};
use eframe::egui::{self, Key, RichText, TextStyle, TextWrapMode, Ui};
use input::InputMode;
use lines::LineIndex;
use mips_core::{Halt, Status};

/// The console tab.
pub struct ConsolePanel {
    /// Display rows of `machine.console`.
    lines: LineIndex,
    /// Text being typed in the input line.
    input: String,
    /// Why the last submission was rejected (shown under the input line).
    error: Option<String>,
    /// Whether a console read was pending last frame (to focus the input once).
    was_waiting: bool,
}

impl Default for ConsolePanel {
    fn default() -> Self {
        Self::new()
    }
}

impl ConsolePanel {
    /// An empty console view.
    pub fn new() -> Self {
        Self { lines: LineIndex::default(), input: String::new(), error: None, was_waiting: false }
    }

    /// Widget id of the input line, e.g. for focusing it with
    /// `ctx.memory_mut(|m| m.request_focus(ConsolePanel::input_id()))`.
    pub fn input_id() -> egui::Id {
        egui::Id::new("console_input_line")
    }

    /// Draw the toolbar, the output and the input bar.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let pal = palette(ui);
        self.lines.update(cx.machine.console.text());

        self.toolbar(ui, cx, &pal);

        egui::Panel::bottom("console_input_bar")
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, 4)))
            .show(ui, |ui| self.input_bar(ui, cx, &pal));

        egui::CentralPanel::no_frame().show(ui, |ui| self.output(ui, cx));
    }

    fn toolbar(&mut self, ui: &mut Ui, cx: &mut PanelCtx, pal: &Palette) {
        ui.horizontal(|ui| {
            let empty = cx.machine.console.is_empty();
            ui.add_enabled_ui(!empty, |ui| {
                copy_button(ui, cx.machine.console.text(), "Copy all console output to the clipboard");
                if ui
                    .small_button("Clear")
                    .on_hover_text("Erase the console output. The program is not affected.")
                    .clicked()
                {
                    cx.machine.console.clear();
                }
            });
            ui.separator();
            let rows = if empty { 0 } else { self.lines.row_count() };
            let chars = cx.machine.console.len();
            ui.label(RichText::new(format!("{rows} lines · {chars} bytes")).small().color(pal.muted))
                .on_hover_text("Size of the program's output so far");
        });
        ui.separator();
    }

    /// The scrolling output area.
    fn output(&mut self, ui: &mut Ui, cx: &PanelCtx) {
        let text = cx.machine.console.text();
        if text.is_empty() {
            let msg = match cx.machine.status {
                Status::Idle => "Program output appears here. Assemble (F3) and run (F5) a program.",
                _ => "Program output appears here (nothing printed yet).",
            };
            empty_state(ui, msg);
            return;
        }
        let row_height = ui.text_style_height(&TextStyle::Monospace);
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::both().id_salt("console_output").auto_shrink([false, false]).stick_to_bottom(true).show_rows(
            ui,
            row_height,
            self.lines.row_count(),
            |ui, range| {
                for i in range {
                    let row = lines::display_row(self.lines.row(text, i));
                    if row.is_empty() {
                        ui.allocate_exact_size(egui::vec2(1.0, row_height), egui::Sense::hover());
                    } else {
                        ui.add(egui::Label::new(RichText::new(row).monospace()).wrap_mode(TextWrapMode::Extend));
                    }
                }
            },
        );
    }

    /// Input line, buffered-input line, validation message and halt footer.
    fn input_bar(&mut self, ui: &mut Ui, cx: &mut PanelCtx, pal: &Palette) {
        ui.separator();
        let loaded = cx.machine.status != Status::Idle;
        let halted = cx.machine.is_halted();
        let enabled = loaded && !halted;
        let pending = cx.machine.pending_request().cloned();
        let mode = InputMode::from_request(pending.as_ref());
        let waiting = enabled && mode.is_waiting();

        if !cx.machine.input.is_empty() {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Buffered input:").small().color(pal.muted));
                ui.label(RichText::new(input::visible_input(&cx.machine.input.pending())).monospace())
                    .on_hover_text("Typed ahead but not yet read by the program (Enter is shown as a return arrow).");
                if ui.small_button("Discard").on_hover_text("Throw away the buffered input").clicked() {
                    cx.machine.input.clear();
                }
            });
        }

        let prompt = pending.as_ref().filter(|r| r.is_console()).map(|r| r.prompt());
        let input_id = Self::input_id();
        let mut submit: Option<String> = None;
        ui.horizontal(|ui| {
            match (&prompt, waiting) {
                (Some(p), true) => {
                    ui.label(RichText::new(format!("▶ {p}:")).color(pal.info).strong())
                        .on_hover_text("The program is paused in a read syscall until you answer.");
                }
                _ => {
                    ui.label(RichText::new("Input:").color(pal.muted));
                }
            }
            let hint = if !loaded {
                "Assemble a program (F3) to enable input".to_string()
            } else if halted {
                "The program has finished".to_string()
            } else if mode == InputMode::Char {
                "Press a key: it is sent immediately (Enter sends a newline)".to_string()
            } else if waiting {
                format!("{}, then press Enter", prompt.as_deref().unwrap_or("Type a line"))
            } else {
                "Type ahead for the next read, then press Enter".to_string()
            };
            let send_width = 48.0;
            let edit = egui::TextEdit::singleline(&mut self.input)
                .id(input_id)
                .hint_text(hint)
                .font(TextStyle::Monospace)
                .desired_width((ui.available_width() - send_width).max(60.0));
            let resp = ui.add_enabled(enabled, edit);
            if resp.changed() {
                self.error = None;
            }
            if waiting && !self.was_waiting {
                resp.request_focus();
            }
            let entered = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let send = ui
                .add_enabled(enabled, egui::Button::new("Send"))
                .on_hover_text("Send the line to the program (same as pressing Enter)")
                .clicked();
            if enabled && mode == InputMode::Char && !self.input.is_empty() {
                // read_char takes one key: send it as soon as it is typed.
                let c = self.input.remove(0);
                submit = Some(c.to_string());
            } else if enabled && (entered || send) {
                if mode == InputMode::Char {
                    submit = Some("\n".to_string());
                } else {
                    match input::validate(mode, &self.input) {
                        Ok(()) => submit = Some(std::mem::take(&mut self.input)),
                        Err(e) => self.error = Some(e),
                    }
                }
                resp.request_focus();
            }
        });
        self.was_waiting = waiting;
        if !waiting {
            self.error = None;
        }
        if let Some(text) = submit {
            self.error = None;
            cx.act(Action::SubmitInput(text));
        }

        if let Some(err) = &self.error {
            ui.label(RichText::new(format!("⚠ {err}")).color(pal.error));
        } else if let (InputMode::Str { max_len }, true) = (mode, waiting)
            && let Some(hint) = input::string_length_hint(&self.input, max_len)
        {
            ui.label(RichText::new(hint).small().color(pal.warning));
        }

        if let Status::Halted(halt) = &cx.machine.status {
            let (icon, color) = match halt {
                Halt::Exited { code: 0 } | Halt::DroppedOff { .. } => ("✔", pal.success),
                Halt::Exited { .. } => ("⚠", pal.warning),
                Halt::Error(_) => ("✖", pal.error),
            };
            ui.label(RichText::new(format!("{icon} {halt}")).color(color))
                .on_hover_text("Reset (F12) to run the program again, or step back (F8) to see what led here.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::reference::test_support::{Harness, key, text};
    use mips_core::{IoRequest, RuntimeError};

    fn draw(p: &mut ConsolePanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
        move |ui, cx| p.ui(ui, cx)
    }

    #[test]
    fn renders_empty_huge_and_cleared_output() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.frames(2, draw(&mut p));
        for i in 0..20_000 {
            h.machine.console.print(&format!("line {i}\tvalue\n"));
        }
        h.machine.console.print(&"x".repeat(50_000));
        h.frames(2, draw(&mut p));
        assert!(p.lines.row_count() > 20_000);
        h.machine.console.clear();
        h.frames(1, draw(&mut p));
        assert_eq!(p.lines.row_count(), 1);
    }

    #[test]
    fn invalid_integers_are_rejected_and_valid_ones_submitted() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
        // The input is focused when the read becomes pending.
        h.frames(2, draw(&mut p));
        h.frame(vec![text("4x")], draw(&mut p));
        h.frame(vec![key(Key::Enter)], draw(&mut p));
        assert!(p.error.as_deref().is_some_and(|e| e.contains("not an integer")), "{:?}", p.error);
        assert!(h.actions.is_empty());
        // Still focused: fix the typo and submit.
        h.frame(vec![key(Key::Backspace)], draw(&mut p));
        h.frame(vec![text("2")], draw(&mut p));
        h.frame(vec![key(Key::Enter)], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("42".into())]);
        assert!(p.error.is_none());
        assert!(p.input.is_empty());
    }

    #[test]
    fn read_char_sends_each_key_immediately() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.status = Status::WaitingForInput(IoRequest::ReadChar);
        h.frames(2, draw(&mut p));
        h.frame(vec![text("ab")], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("a".into())]);
        assert_eq!(p.input, "b");
        // Enter on an empty line sends a newline character.
        p.input.clear();
        h.actions.clear();
        h.frame(vec![key(Key::Enter)], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("\n".into())]);
    }

    #[test]
    fn type_ahead_while_running_is_not_validated() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        h.machine.status = Status::Ready;
        h.machine.input.push("12\n");
        h.frames(1, draw(&mut p));
        p.input = "hello".into();
        // Focus the line, as a click would.
        h.frame(Vec::new(), |ui, cx| {
            ui.memory_mut(|m| m.request_focus(ConsolePanel::input_id()));
            p.ui(ui, cx);
        });
        h.frame(vec![key(Key::Enter)], draw(&mut p));
        assert_eq!(h.actions, vec![Action::SubmitInput("hello".into())]);
    }

    #[test]
    fn halted_programs_show_the_halt_status() {
        let mut h = Harness::new();
        let mut p = ConsolePanel::new();
        for halt in [
            Halt::Exited { code: 0 },
            Halt::Exited { code: 3 },
            Halt::DroppedOff { pc: 0x0040_0010 },
            Halt::Error(RuntimeError { pc: 0x0040_0000, cause: None, bad_addr: None, message: "boom".into() }),
        ] {
            h.machine.status = Status::Halted(halt);
            h.frames(1, draw(&mut p));
        }
        // Typing is impossible once halted.
        h.frame(vec![text("x"), key(Key::Enter)], draw(&mut p));
        assert!(h.actions.is_empty());
    }
}
