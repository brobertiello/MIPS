//! Modal dialogs and informational windows: syscall dialogs (50–59), the
//! unsaved-changes prompt, Welcome, About and Keyboard shortcuts.

use crate::shortcuts;
use crate::theme::palette;
use eframe::egui::{self, Id, Key, Modifiers, RichText};
use mips_core::syscalls;
use mips_core::{ConfirmChoice, DialogResponse, IoRequest, MessageKind};
use std::path::PathBuf;

/// Width of dialog text before it wraps.
const DIALOG_WIDTH: f32 = 420.0;

// ------------------------------------------------------------------ syscall dialogs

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

    /// Show the modal for a pending dialog request; returns the user's answer
    /// once they give one.
    pub fn show(&mut self, ctx: &egui::Context, req: &IoRequest) -> Option<DialogResponse> {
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

// ------------------------------------------------------------------ unsaved changes

/// An operation waiting for the unsaved-changes prompt.
#[derive(Clone, Debug, PartialEq)]
pub enum PendingOp {
    New,
    /// Show the open-file dialog.
    Open,
    OpenPath(PathBuf),
    OpenExample(usize),
    Exit,
}

impl PendingOp {
    /// "… before {verb}?"
    pub fn verb(&self) -> &'static str {
        match self {
            PendingOp::New => "creating a new file",
            PendingOp::Open | PendingOp::OpenPath(_) => "opening another file",
            PendingOp::OpenExample(_) => "opening the example",
            PendingOp::Exit => "quitting",
        }
    }
}

/// The user's answer to the unsaved-changes prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptChoice {
    Save,
    Discard,
    Cancel,
}

/// Show the "save changes?" modal. Returns the choice once made.
pub fn unsaved_prompt(ctx: &egui::Context, file_name: &str, op: &PendingOp) -> Option<PromptChoice> {
    egui::Modal::new(Id::new("mips-unsaved-prompt"))
        .show(ctx, |ui| {
            ui.set_max_width(DIALOG_WIDTH);
            ui.heading("Unsaved changes");
            ui.add_space(4.0);
            ui.label(format!("Do you want to save the changes to {file_name} before {}?", op.verb()));
            ui.label(RichText::new("If you don't save, your changes will be lost.").weak());
            ui.add_space(8.0);
            let mut choice = None;
            ui.horizontal(|ui| {
                if ui.button(RichText::new("Save").strong()).clicked() {
                    choice = Some(PromptChoice::Save);
                }
                if ui.button("Don't save").clicked() {
                    choice = Some(PromptChoice::Discard);
                }
                if ui.button("Cancel").clicked() {
                    choice = Some(PromptChoice::Cancel);
                }
            });
            if choice.is_none() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                choice = Some(PromptChoice::Cancel);
            }
            choice
        })
        .inner
}

// ------------------------------------------------------------------ information windows

/// What the user picked in the welcome window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WelcomeChoice {
    GettingStarted,
    OpenExample(usize),
    Reference,
}

/// Quick-start tips shown on first run.
pub const WELCOME_TIPS: [(&str, &str); 6] = [
    ("Write or open a program.", "File › Examples has ready-made programs, each explaining what it teaches."),
    (
        "Assemble with F3.",
        "Your code becomes machine code in the Text Segment. Errors appear in Messages: click one to jump to the line.",
    ),
    (
        "Run with F5 or step with F7.",
        "Watch the Registers (changed values are highlighted), Memory and the Console as each instruction \
         executes. F10 steps over a function call, F11 steps out of the current function.",
    ),
    ("Step back with F8.", "Undo instructions one at a time, so you can experiment freely."),
    ("Set breakpoints.", "Click next to a line number in the editor, or press F9, to make execution stop there."),
    (
        "Look things up.",
        "The Reference tab explains every instruction, pseudo-instruction, directive and syscall; the \
         Instruction Inspector shows how an instruction is encoded in binary.",
    ),
];

/// Hover text of the welcome window's "show on startup" checkbox, naming the
/// Help menu item exactly.
pub fn reopen_hint() -> String {
    format!("You can reopen it any time from Help › {}.", crate::menus::WELCOME_TIPS_LABEL)
}

/// The welcome window. `example` is the index of the example offered as a first program.
pub fn welcome_window(
    ctx: &egui::Context,
    open: &mut bool,
    show_on_startup: &mut bool,
    example: Option<(usize, &str)>,
) -> Option<WelcomeChoice> {
    let mut choice = None;
    let mut close = false;
    egui::Window::new("Welcome to the MIPS Assembly Simulator")
        .id(Id::new("mips-welcome"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(460.0)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .show(ctx, |ui| {
            let p = palette(ui);
            ui.label("Write MIPS32 assembly, then watch it execute one instruction at a time.");
            ui.add_space(6.0);
            for (i, (title, text)) in WELCOME_TIPS.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(format!("{}.", i + 1)).strong().color(p.info));
                    ui.label(RichText::new(*title).strong());
                    ui.label(*text);
                });
                ui.add_space(2.0);
            }
            ui.add_space(6.0);
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button("Getting started guide")
                    .on_hover_text("Open the beginner's guide in the Reference tab.")
                    .clicked()
                {
                    choice = Some(WelcomeChoice::GettingStarted);
                    close = true;
                }
                if let Some((index, title)) = example
                    && ui
                        .button(format!("Open \"{title}\""))
                        .on_hover_text("Load this example into the editor.")
                        .clicked()
                {
                    choice = Some(WelcomeChoice::OpenExample(index));
                    close = true;
                }
                if ui.button("Instruction reference").clicked() {
                    choice = Some(WelcomeChoice::Reference);
                    close = true;
                }
                if ui.button("Start coding").clicked() {
                    close = true;
                }
            });
            ui.add_space(4.0);
            ui.checkbox(show_on_startup, "Show this window when the simulator starts").on_hover_text(reopen_hint());
        });
    if close {
        *open = false;
    }
    choice
}

/// Help ▸ About.
pub fn about_window(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("About")
        .id(Id::new("mips-about"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(400.0)
        .show(ctx, |ui| {
            ui.heading("MIPS Assembly Simulator");
            ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
            ui.add_space(6.0);
            ui.label(
                "A teaching tool for MIPS32 assembly language: an editor, assembler and simulator with \
                 step-by-step execution, step back, breakpoints, register and memory views, a pipeline \
                 visualiser, memory-mapped devices and a built-in reference.",
            );
            ui.add_space(6.0);
            ui.label(
                "Syntax, memory layout and system calls follow MARS, so programs and course material \
                 written for MARS work here too.",
            );
            ui.add_space(6.0);
            ui.label(RichText::new("Written in Rust with egui.").weak());
        });
}

/// Help ▸ Keyboard shortcuts.
pub fn shortcuts_window(ctx: &egui::Context, open: &mut bool) {
    egui::Window::new("Keyboard shortcuts")
        .id(Id::new("mips-shortcuts"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(520.0)
        .show(ctx, |ui| {
            let p = palette(ui);
            for section in &shortcuts::HELP {
                ui.label(RichText::new(section.title).strong());
                egui::Grid::new(("mips-shortcuts-grid", section.title))
                    .num_columns(2)
                    .min_col_width(110.0)
                    .spacing([16.0, 4.0])
                    .striped(true)
                    .show(ui, |ui| {
                        for (sc, what) in section.rows {
                            ui.label(RichText::new(shortcuts::text(ctx, sc)).monospace().color(p.info));
                            ui.label(*what);
                            ui.end_row();
                        }
                    });
                ui.add_space(8.0);
            }
            ui.label(
                RichText::new("Tip: hover over buttons and values anywhere in the simulator for an explanation.")
                    .weak(),
            );
        });
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn pending_op_verbs() {
        assert_eq!(PendingOp::Exit.verb(), "quitting");
        assert_eq!(PendingOp::OpenPath("a.asm".into()).verb(), "opening another file");
        assert_eq!(PendingOp::OpenExample(0).verb(), "opening the example");
        assert_eq!(PendingOp::New.verb(), "creating a new file");
    }

    #[test]
    fn message_kinds_have_labels() {
        assert_eq!(message_kind_label(MessageKind::Warning), "Warning");
        assert_eq!(message_kind_label(MessageKind::Plain), "Message");
        assert_eq!(WELCOME_TIPS.len(), 6);
    }

    #[test]
    fn the_reopen_hint_names_the_help_menu_item() {
        assert_eq!(reopen_hint(), "You can reopen it any time from Help › Welcome tips.");
    }
}
