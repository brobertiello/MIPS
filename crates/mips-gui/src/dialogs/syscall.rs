//! The syscall dialogs (50–59): the modal for each dialog request, its title, Escape answer and input hints.

use super::DIALOG_WIDTH;
use crate::theme::palette;
use eframe::egui::{self, Id, Key, Modifiers, RichText};
use mips_core::syscalls;
use mips_core::{ConfirmChoice, DialogResponse, IoRequest, MessageKind};

/// Title of the dialog for a request, naming the syscall that asked for it.
pub fn dialog_title(req: &IoRequest) -> &'static str {
    match req {
        IoRequest::Confirm { .. } => "Confirm (syscall 50)",
        IoRequest::InputInt { .. } => "Enter an integer (syscall 51)",
        IoRequest::InputFloat { .. } => "Enter a float (syscall 52)",
        IoRequest::InputDouble { .. } => "Enter a double (syscall 53)",
        IoRequest::InputString { .. } => "Enter text (syscall 54)",
        IoRequest::Message { .. } => "Message (syscall 55)",
        IoRequest::MessageValue { .. } => "Message (syscalls 56-59)",
        _ => "Program input",
    }
}

/// The answer given when the user presses Escape: Cancel for questions and
/// input dialogs, OK for messages. `None` for console requests.
pub fn escape_response(req: &IoRequest) -> Option<DialogResponse> {
    match req {
        IoRequest::Confirm { .. } => Some(DialogResponse::Confirm(ConfirmChoice::Cancel)),
        IoRequest::InputInt { .. }
        | IoRequest::InputFloat { .. }
        | IoRequest::InputDouble { .. }
        | IoRequest::InputString { .. } => Some(DialogResponse::Input(None)),
        IoRequest::Message { .. } | IoRequest::MessageValue { .. } => Some(DialogResponse::Ack),
        _ => None,
    }
}

/// A note telling the student what status the program will receive for
/// this input (the syscall reports problems through `$a1`). The checks are
/// the syscalls' own parsers ([`syscalls::parse_dialog_int`],
/// [`syscalls::parse_f32`], [`syscalls::parse_f64`]), so the hint predicts
/// exactly what the program gets.
pub fn input_hint(req: &IoRequest, text: &str) -> Option<String> {
    // Only a zero-length answer is "empty" (-3); blanks are unparsable (-1), as in MARS.
    let empty = text.is_empty();
    match req {
        IoRequest::InputInt { .. } if empty => Some("Empty: the program will get status -3 in $a1.".into()),
        // Java's Integer.parseInt, as in MARS: no blanks, no 0x (unlike read_int).
        IoRequest::InputInt { .. } if syscalls::parse_dialog_int(text).is_none() => Some(
            "Not a whole number in decimal (digits with an optional sign; no spaces or 0x): the program will \
             get status -1 in $a1."
                .into(),
        ),
        IoRequest::InputFloat { .. } | IoRequest::InputDouble { .. } if empty => {
            Some("Empty: the program will get status -3 in $a1.".into())
        }
        IoRequest::InputFloat { .. } if syscalls::parse_f32(text).is_none() => {
            Some("Not a valid number: the program will get status -1 in $a1.".into())
        }
        IoRequest::InputDouble { .. } if syscalls::parse_f64(text).is_none() => {
            Some("Not a valid number: the program will get status -1 in $a1.".into())
        }
        IoRequest::InputString { .. } if text.is_empty() => {
            Some("Empty: the program will get status -3 in $a1.".into())
        }
        // The buffer holds `max_len - 1` characters, one Latin-1 byte each,
        // plus the terminating NUL.
        IoRequest::InputString { max_len, .. } if text.chars().count() as u64 + 1 > u64::from(*max_len) => {
            let room = max_len.saturating_sub(1);
            let beyond_latin1 = if text.chars().any(|c| u32::from(c) > 0xff) {
                " (a character beyond Latin-1, such as €, is stored as ?)"
            } else {
                ""
            };
            Some(format!(
                "Longer than the buffer: only the first {room} characters are stored{beyond_latin1} (status -4)."
            ))
        }
        _ => None,
    }
}

fn message_kind_label(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Error => "Error",
        MessageKind::Information => "Information",
        MessageKind::Warning => "Warning",
        MessageKind::Question => "Question",
        MessageKind::Plain => "Message",
    }
}

/// State of the syscall dialog (the text typed so far).
#[derive(Debug, Default)]
pub struct SyscallDialog {
    request: Option<IoRequest>,
    input: String,
    focus_input: bool,
}

impl SyscallDialog {
    /// Forget any typed text (program reset / reloaded).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Show the modal for the machine's pending dialog request (syscalls
    /// 50–59), if any; returns the user's answer once they give one.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut super::WindowCtx) -> Option<DialogResponse> {
        let req = wcx.machine.pending_request().filter(|r| !r.is_console()).cloned()?;
        self.show_request(ctx, &req)
    }

    /// Show the modal for a dialog request; returns the user's answer once they give one.
    pub fn show_request(&mut self, ctx: &egui::Context, req: &IoRequest) -> Option<DialogResponse> {
        if req.is_console() {
            return None;
        }
        if self.request.as_ref() != Some(req) {
            self.request = Some(req.clone());
            self.input.clear();
            self.focus_input = true;
        }
        let modal = egui::Modal::new(Id::new("mips-syscall-dialog")).show(ctx, |ui| {
            ui.set_min_width(DIALOG_WIDTH * 0.75);
            ui.set_max_width(DIALOG_WIDTH);
            let p = palette(ui);
            ui.heading(dialog_title(req));
            ui.add_space(4.0);
            let mut answer = None;
            match req {
                IoRequest::Confirm { message } => {
                    ui.label(message);
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("Yes").on_hover_text("The program receives 0 in $a0.").clicked() {
                            answer = Some(DialogResponse::Confirm(ConfirmChoice::Yes));
                        }
                        if ui.button("No").on_hover_text("The program receives 1 in $a0.").clicked() {
                            answer = Some(DialogResponse::Confirm(ConfirmChoice::No));
                        }
                        if ui.button("Cancel").on_hover_text("The program receives 2 in $a0.").clicked() {
                            answer = Some(DialogResponse::Confirm(ConfirmChoice::Cancel));
                        }
                    });
                }
                IoRequest::InputInt { message }
                | IoRequest::InputFloat { message }
                | IoRequest::InputDouble { message }
                | IoRequest::InputString { message, .. } => {
                    ui.label(message);
                    ui.add_space(4.0);
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.input)
                            .desired_width(DIALOG_WIDTH)
                            .font(egui::TextStyle::Monospace),
                    );
                    if self.focus_input {
                        edit.request_focus();
                        self.focus_input = false;
                    }
                    let submitted = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                    match input_hint(req, &self.input) {
                        // Before anything is typed the hint is advice, not a warning.
                        Some(hint) if self.input.is_empty() => ui.label(RichText::new(hint).small().weak()),
                        Some(hint) => ui.label(RichText::new(hint).small().color(p.warning)),
                        None => ui.label(RichText::new("Press Enter or OK to send it to the program.").small().weak()),
                    };
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.button("OK").clicked() || submitted {
                            answer = Some(DialogResponse::Input(Some(self.input.clone())));
                        }
                        if ui.button("Cancel").on_hover_text("The program receives status -2 in $a1.").clicked() {
                            answer = Some(DialogResponse::Input(None));
                        }
                    });
                }
                IoRequest::Message { message, kind } => {
                    let color = match kind {
                        MessageKind::Error => p.error,
                        MessageKind::Warning => p.warning,
                        MessageKind::Information => p.info,
                        MessageKind::Question => p.info,
                        MessageKind::Plain => ui.visuals().text_color(),
                    };
                    ui.label(RichText::new(message_kind_label(*kind)).strong().color(color));
                    ui.label(message);
                    ui.add_space(8.0);
                    if ui.button("OK").clicked() {
                        answer = Some(DialogResponse::Ack);
                    }
                }
                IoRequest::MessageValue { message, value } => {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(message);
                        ui.label(RichText::new(value).monospace().strong());
                    });
                    ui.add_space(8.0);
                    if ui.button("OK").clicked() {
                        answer = Some(DialogResponse::Ack);
                    }
                }
                _ => {}
            }
            if answer.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                answer = escape_response(req);
            }
            answer
        });
        let answer = modal.inner;
        if answer.is_some() {
            self.request = None;
            self.input.clear();
        }
        answer
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dialogs::welcome::WELCOME_TIPS;

    fn msg(s: &str) -> String {
        s.to_string()
    }

    #[test]
    fn titles_and_escape() {
        let confirm = IoRequest::Confirm { message: msg("Sure?") };
        assert_eq!(dialog_title(&confirm), "Confirm (syscall 50)");
        assert_eq!(escape_response(&confirm), Some(DialogResponse::Confirm(ConfirmChoice::Cancel)));
        let input = IoRequest::InputString { message: msg("Name"), max_len: 10 };
        assert_eq!(escape_response(&input), Some(DialogResponse::Input(None)));
        let m = IoRequest::Message { message: msg("Hi"), kind: MessageKind::Information };
        assert_eq!(escape_response(&m), Some(DialogResponse::Ack));
        assert_eq!(escape_response(&IoRequest::ReadInt), None);
        assert_eq!(
            dialog_title(&IoRequest::MessageValue { message: msg("x"), value: msg("1") }),
            "Message (syscalls 56-59)"
        );
    }

    /// The `$a1` status the input-dialog syscall `service` (51-54, with a
    /// 4-byte buffer for 54) really returns when the user types `text`.
    fn syscall_status(service: u32, text: &str) -> i32 {
        use mips_core::{AsmOptions, Machine, MachineConfig, RunOutcome};
        let src = format!(
            ".data\nbuf: .space 8\nmsg: .asciiz \"?\"\n.text\nmain: la $a0, msg\n la $a1, buf\n li $a2, 4\n \
             li $v0, {service}\n syscall\n li $v0, 10\n syscall\n"
        );
        let program = mips_core::assemble(&src, &AsmOptions::default()).expect("test program assembles");
        let mut m = Machine::new(MachineConfig::default());
        m.load(std::sync::Arc::new(program));
        assert_eq!(m.run(100), RunOutcome::NeedsInput);
        m.respond_dialog(DialogResponse::Input(Some(text.to_string())));
        m.step();
        m.cpu.reg(5) as i32
    }

    /// The status a hint announces (`None`: no problem, status 0).
    fn hinted_status(req: &IoRequest, text: &str) -> i32 {
        match input_hint(req, text) {
            None => 0,
            Some(h) => ["-1", "-3", "-4"]
                .iter()
                .find(|s| h.contains(*s))
                .map(|s| s.parse().unwrap())
                .unwrap_or_else(|| panic!("hint without a status: {h}")),
        }
    }

    #[test]
    fn hints_predict_the_status_the_syscall_returns() {
        let samples = [
            "",
            " ",
            "42",
            " -7 ",
            "+7",
            "0x1F",
            "-0x10",
            "0x+5",
            "0xffffffff",
            "2147483648",
            "12a",
            "1.5",
            "1.5f",
            "2d",
            "-2.5e-3",
            "NaN",
            "Infinity",
            "one",
            "abc",
            "abcd",
            "héllo",
            "€",
        ];
        let requests = [
            (51, IoRequest::InputInt { message: msg("n") }),
            (52, IoRequest::InputFloat { message: msg("x") }),
            (53, IoRequest::InputDouble { message: msg("x") }),
            (54, IoRequest::InputString { message: msg("s"), max_len: 4 }),
        ];
        for (service, req) in &requests {
            for text in samples {
                assert_eq!(hinted_status(req, text), syscall_status(*service, text), "syscall {service}, {text:?}");
            }
        }
    }

    #[test]
    fn hints_explain_status_codes() {
        let int = IoRequest::InputInt { message: msg("n") };
        assert!(input_hint(&int, "").unwrap().contains("-3"));
        assert!(input_hint(&int, "abc").unwrap().contains("-1"));
        assert_eq!(input_hint(&int, "12"), None);
        let f = IoRequest::InputFloat { message: msg("x") };
        assert_eq!(input_hint(&f, "1.5"), None);
        assert!(input_hint(&f, "one").unwrap().contains("-1"));
        let s = IoRequest::InputString { message: msg("name"), max_len: 4 };
        assert_eq!(input_hint(&s, "abc"), None);
        assert!(input_hint(&s, "abcd").unwrap().contains("first 3 characters"));
        // Each character is one Latin-1 byte: "héé" fits in 3 bytes.
        assert_eq!(input_hint(&s, "héé"), None);
        assert!(input_hint(&s, "héél").unwrap().contains("first 3 characters are stored (status -4)"));
        assert!(input_hint(&s, "€€€€").unwrap().contains("is stored as ?"));
        assert!(input_hint(&s, "").unwrap().contains("-3"));
        // The dialog takes decimal only, as MARS (Java's Integer.parseInt) does.
        assert!(input_hint(&int, "-0x10").unwrap().contains("-1"));
        assert!(input_hint(&int, " 42 ").unwrap().contains("no spaces or 0x"));
        assert_eq!(input_hint(&int, "-7"), None);
        assert!(input_hint(&int, "0x+5").unwrap().contains("-1"));
        assert_eq!(input_hint(&f, "1.5f"), None);
        assert_eq!(input_hint(&IoRequest::Confirm { message: msg("?") }, ""), None);
    }

    #[test]
    fn message_kinds_have_labels() {
        assert_eq!(message_kind_label(MessageKind::Warning), "Warning");
        assert_eq!(message_kind_label(MessageKind::Plain), "Message");
        assert_eq!(WELCOME_TIPS.len(), 6);
    }
}
