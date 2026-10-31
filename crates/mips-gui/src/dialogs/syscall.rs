//! The syscall dialogs (50–59), WN §8: the modal for each dialog request, its
//! title, tag, icon, legend, Escape answer and input hints.
//!
//! The modal sits on the strong scrim, 500 px wide, with the caption "The
//! program is paused until you answer · …" above it. The title bar names the
//! request ("Program question" / "Program input" / "Program message") and tags
//! the syscall ("syscall 54 · InputDialogString") from `$v0` as read when the
//! request first appears. A 34 px icon disc, the message (and for input
//! dialogs the field and its status hint), the footer buttons and the legend
//! strip follow. Answers, the Escape mapping and the hint's status prediction
//! are unchanged from before the restyle.

pub mod shell;

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

use crate::run_loop::group_thousands;
use crate::theme::palette;
use crate::wb::button::ButtonKind;
use crate::wb::input::{DIALOG_FIELD_H, Field, FieldState, text_field_h};
use crate::wb::text::{self, Weight};
use crate::wb::window::Scrim;
use crate::wb::{Icon, Tone, TypeRole, icons, metrics};
use eframe::egui::text::TextWrapping;
use eframe::egui::{self, Color32, FontId, Id, Key, Modifiers, Sense, Ui, WidgetInfo, WidgetType, pos2, vec2};
use mips_core::syscalls;
use mips_core::{ConfirmChoice, DialogResponse, IoRequest, MessageKind};
use shell::DialogSpec;

/// Width of a syscall dialog (board px, WN §8).
pub const SYSCALL_DIALOG_W: f32 = 500.0;

/// Printed on the scrim above every syscall dialog (WN §8).
pub const CAPTION: &str = "The program is paused until you answer · Run controls are disabled while this is open";

/// The hint before anything is typed (advice).
pub const HINT_NOTHING_TYPED: &str = "Nothing typed yet: the program would get −3 (empty).";
/// The hint for a valid answer.
pub const HINT_SENDS: &str = "Enter or OK sends it to the program.";
/// The hint once the field was emptied again.
pub const HINT_EMPTY: &str = "Empty: the program gets −3.";
/// The hint for an integer the dialog does not take.
pub const HINT_NOT_DECIMAL: &str = "Not a whole number in decimal (digits with an optional sign; no spaces or 0x).";
/// The hint for a float or double the dialog does not take.
pub const HINT_NOT_NUMBER: &str = "Not a valid number.";
/// Appended to the too-long hint when a character is beyond Latin-1.
pub const HINT_BEYOND_LATIN1: &str = " A character beyond Latin-1, such as €, is stored as ?.";

/// Title of the dialog for a request (WN §8).
pub fn dialog_title(req: &IoRequest) -> &'static str {
    match req {
        IoRequest::Confirm { .. } => "Program question",
        IoRequest::Message { .. } | IoRequest::MessageValue { .. } => "Program message",
        _ => "Program input",
    }
}

/// The MARS name of a dialog syscall.
pub fn service_name(service: u32) -> Option<&'static str> {
    Some(match service {
        50 => "ConfirmDialog",
        51 => "InputDialogInt",
        52 => "InputDialogFloat",
        53 => "InputDialogDouble",
        54 => "InputDialogString",
        55 => "MessageDialog",
        56 => "MessageDialogInt",
        57 => "MessageDialogFloat",
        58 => "MessageDialogDouble",
        59 => "MessageDialogString",
        _ => return None,
    })
}

/// The service number of a request: `$v0` (read when the request appeared)
/// when it lies in the request's range, else the request's default (50, 51…,
/// 55). `None` for a value message (56–59) whose `$v0` is unknown, and for
/// console requests.
pub fn dialog_service(req: &IoRequest, v0: Option<u32>) -> Option<u32> {
    let (default, range) = match req {
        IoRequest::Confirm { .. } => (Some(50), 50..=50),
        IoRequest::InputInt { .. } => (Some(51), 51..=51),
        IoRequest::InputFloat { .. } => (Some(52), 52..=52),
        IoRequest::InputDouble { .. } => (Some(53), 53..=53),
        IoRequest::InputString { .. } => (Some(54), 54..=54),
        IoRequest::Message { .. } => (Some(55), 55..=55),
        IoRequest::MessageValue { .. } => (None, 56..=59),
        _ => return None,
    };
    v0.filter(|n| range.contains(n)).or(default)
}

/// The title bar tag, "syscall {n} · {Name}" ("syscalls 56–59 · MessageDialog"
/// for a value message whose service is unknown; empty for console requests).
pub fn dialog_tag(req: &IoRequest, v0: Option<u32>) -> String {
    match (dialog_service(req, v0), req) {
        (Some(n), _) => format!("syscall {n} · {}", service_name(n).unwrap_or("Dialog")),
        (None, IoRequest::MessageValue { .. }) => "syscalls 56–59 · MessageDialog".to_string(),
        (None, _) => String::new(),
    }
}

/// The legend strip under the footer (WN §8 table). It is set in a mono
/// font, so minus signs are ASCII; `←` is painted.
pub fn dialog_legend(req: &IoRequest, service: Option<u32>) -> &'static str {
    match req {
        IoRequest::Confirm { .. } => "$a0 ← 0 Yes · 1 No · 2 Cancel",
        IoRequest::InputInt { .. } => "$a0 ← the number · $a1 ← 0 OK · -1 not a number · -2 Cancel · -3 empty",
        IoRequest::InputFloat { .. } | IoRequest::InputDouble { .. } => {
            "$f0 ← the number · $a1 ← 0 OK · -1 not a number · -2 Cancel · -3 empty"
        }
        IoRequest::InputString { .. } => "$a1 ← 0 OK · -2 Cancel · -3 empty · -4 cut short",
        IoRequest::Message { .. } => "$a1 picks the icon: 0 error · 1 info · 2 warning · 3 question · other: none",
        IoRequest::MessageValue { .. } => match service {
            Some(56) => "message + the integer in $a1",
            Some(57) => "message + the float in $f12",
            Some(58) => "message + the double in $f12",
            Some(59) => "message + the string at $a1",
            _ => "message + the value in $a1 or $f12",
        },
        _ => "",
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

/// What the input dialog tells the student about their answer: the `$a1`
/// status the program will receive, a sentence, and whether it is a problem
/// (warn colours) or advice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputHint {
    pub status: i32,
    pub sentence: String,
    pub problem: bool,
}

impl InputHint {
    fn new(status: i32, sentence: impl Into<String>, problem: bool) -> Self {
        Self { status, sentence: sentence.into(), problem }
    }
}

/// The hint for `text` in an input dialog (51–54) before the user typed
/// anything else; `None` for other requests. See [`input_hint_after`].
#[cfg(test)]
pub fn input_hint(req: &IoRequest, text: &str) -> Option<InputHint> {
    input_hint_after(req, text, false)
}

/// The status the program will receive for `text` (the syscall reports
/// problems through `$a1`) and a sentence explaining it (WN §8 table).
/// `typed`: the user has typed something since the dialog opened, so an
/// empty field is a problem rather than advice. The checks are the
/// syscalls' own parsers ([`syscalls::parse_dialog_int`],
/// [`syscalls::parse_f32`], [`syscalls::parse_f64`]), so the hint predicts
/// exactly what the program gets.
pub fn input_hint_after(req: &IoRequest, text: &str, typed: bool) -> Option<InputHint> {
    if !matches!(
        req,
        IoRequest::InputInt { .. }
            | IoRequest::InputFloat { .. }
            | IoRequest::InputDouble { .. }
            | IoRequest::InputString { .. }
    ) {
        return None;
    }
    // Only a zero-length answer is "empty" (-3); blanks are unparsable (-1), as in MARS.
    if text.is_empty() {
        return Some(if typed {
            InputHint::new(-3, HINT_EMPTY, true)
        } else {
            InputHint::new(-3, HINT_NOTHING_TYPED, false)
        });
    }
    Some(match req {
        // Java's Integer.parseInt, as in MARS: no blanks, no 0x (unlike read_int).
        IoRequest::InputInt { .. } if syscalls::parse_dialog_int(text).is_none() => {
            InputHint::new(-1, HINT_NOT_DECIMAL, true)
        }
        IoRequest::InputFloat { .. } if syscalls::parse_f32(text).is_none() => {
            InputHint::new(-1, HINT_NOT_NUMBER, true)
        }
        IoRequest::InputDouble { .. } if syscalls::parse_f64(text).is_none() => {
            InputHint::new(-1, HINT_NOT_NUMBER, true)
        }
        // The buffer holds `max_len - 1` characters, one Latin-1 byte each,
        // plus the terminating NUL.
        IoRequest::InputString { max_len, .. } if text.chars().count() as u64 + 1 > u64::from(*max_len) => {
            let n = text.chars().count() as u64;
            let room = u64::from(max_len.saturating_sub(1));
            let mut sentence = format!(
                "{} characters, but the buffer holds {} (+ NUL). The end will be cut.",
                group_thousands(n),
                group_thousands(room)
            );
            if text.chars().any(|c| u32::from(c) > 0xff) {
                sentence.push_str(HINT_BEYOND_LATIN1);
            }
            InputHint::new(-4, sentence, true)
        }
        _ => InputHint::new(0, HINT_SENDS, false),
    })
}

/// The status chip of a hint, "$a1 → -4" (mono: ASCII minus, painted arrow).
pub fn status_chip(ctx: &egui::Context, status: i32) -> String {
    format!("$a1 {} {status}", text::glyph_or(ctx, '→', "->"))
}

/// The accessible name of a message dialog's icon.
fn message_kind_label(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Error => "Error",
        MessageKind::Information => "Information",
        MessageKind::Warning => "Warning",
        MessageKind::Question => "Question",
        MessageKind::Plain => "Message",
    }
}

/// The icon disc of a request: its tone, painted mark and accessible name
/// (WN §8: a plain message has none).
pub fn dialog_icon(req: &IoRequest) -> Option<(Tone, Icon, &'static str)> {
    match req {
        IoRequest::Confirm { .. } => Some((Tone::Accent, Icon::Question, "Question")),
        IoRequest::InputInt { .. }
        | IoRequest::InputFloat { .. }
        | IoRequest::InputDouble { .. }
        | IoRequest::InputString { .. } => Some((Tone::Accent, Icon::Pencil, "Input")),
        IoRequest::Message { kind, .. } => {
            let label = message_kind_label(*kind);
            match kind {
                MessageKind::Error => Some((Tone::Error, Icon::Cross, label)),
                MessageKind::Information => Some((Tone::Ok, Icon::Info, label)),
                MessageKind::Warning => Some((Tone::Warn, Icon::Warn, label)),
                MessageKind::Question => Some((Tone::Accent, Icon::Question, label)),
                MessageKind::Plain => None,
            }
        }
        IoRequest::MessageValue { .. } => Some((Tone::Ok, Icon::Info, "Information")),
        _ => None,
    }
}

/// State of the syscall dialog: the request shown, its service number and
/// the text typed so far.
#[derive(Debug, Default)]
pub struct SyscallDialog {
    request: Option<IoRequest>,
    /// `$v0` when the request first appeared (None when unknown).
    v0: Option<u32>,
    input: String,
    /// Something was typed since the request appeared.
    typed: bool,
    /// Move the keyboard focus to the field (or the primary button) this frame.
    focus_pending: bool,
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
        let v0 = wcx.machine.cpu.reg(2);
        self.show_with(ctx, &req, Some(v0))
    }

    /// Show the modal for a dialog request (service from the request alone);
    /// returns the user's answer once they give one.
    #[cfg(test)]
    pub fn show_request(&mut self, ctx: &egui::Context, req: &IoRequest) -> Option<DialogResponse> {
        self.show_with(ctx, req, None)
    }

    /// Show the modal for a request; `v0` is read only when the request first
    /// appears (WN §8).
    fn show_with(&mut self, ctx: &egui::Context, req: &IoRequest, v0: Option<u32>) -> Option<DialogResponse> {
        if req.is_console() {
            return None;
        }
        if self.request.as_ref() != Some(req) {
            *self = Self { request: Some(req.clone()), v0, focus_pending: true, ..Self::default() };
        }
        let tag = dialog_tag(req, self.v0);
        let spec = DialogSpec {
            id: Id::new("mips-syscall-dialog"),
            width: SYSCALL_DIALOG_W,
            scrim: Scrim::Strong,
            caption: Some(CAPTION),
            title: dialog_title(req),
            title_role: TypeRole::DialogTitle,
            tag: Some(&tag),
            title_pad: vec2(16.0, 10.0),
        };
        let shown = shell::show(ctx, spec, |ui, _| self.body(ui, req));
        let mut answer = shown.inner;
        if answer.is_none() && shown.top && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            answer = escape_response(req);
        }
        if answer.is_some() {
            self.request = None;
            self.input.clear();
            self.typed = false;
        }
        answer
    }

    /// Everything below the title bar: icon, message, field and hint, footer, legend.
    fn body(&mut self, ui: &mut Ui, req: &IoRequest) -> Option<DialogResponse> {
        let p = palette(ui);
        let s = metrics(ui).s;
        let mut answer = None;
        let mut submitted = false;
        shell::padded(ui, vec2(16.0, 18.0), |ui| {
            let width = ui.available_width();
            let disc = 34.0 * s;
            let gap = 14.0 * s;
            let icon = dialog_icon(req);
            let column = if icon.is_some() { width - disc - gap } else { width };
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                if let Some((tone, mark, label)) = icon {
                    let (rect, response) = ui.allocate_exact_size(vec2(disc, disc), Sense::hover());
                    icons::disc(ui.painter(), rect.center(), disc / 2.0, tone.color(&p), mark, p.on_accent);
                    response.widget_info(|| WidgetInfo::labeled(WidgetType::Image, true, label));
                }
                ui.vertical(|ui| {
                    ui.set_width(column.max(1.0));
                    ui.spacing_mut().item_spacing.y = 10.0 * s;
                    message(ui, req, column);
                    if dialog_service(req, None).is_some_and(|n| (51..=54).contains(&n)) {
                        submitted = self.field(ui, req, column);
                    }
                });
            });
        });
        shell::footer(ui, vec2(16.0, 10.0), |ui| {
            let focus = std::mem::take(&mut self.focus_pending);
            match req {
                IoRequest::Confirm { .. } => {
                    let yes = shell::footer_button(ui, "Yes", ButtonKind::Accent)
                        .tooltip("The program receives 0 in $a0.")
                        .show(ui);
                    if focus {
                        yes.request_focus();
                    }
                    let no = shell::footer_button(ui, "No", ButtonKind::Secondary)
                        .tooltip("The program receives 1 in $a0.")
                        .show(ui);
                    let cancel = shell::footer_button(ui, "Cancel", ButtonKind::Secondary)
                        .tooltip("The program receives 2 in $a0.")
                        .show(ui);
                    if yes.clicked() {
                        answer = Some(DialogResponse::Confirm(ConfirmChoice::Yes));
                    } else if no.clicked() {
                        answer = Some(DialogResponse::Confirm(ConfirmChoice::No));
                    } else if cancel.clicked() {
                        answer = Some(DialogResponse::Confirm(ConfirmChoice::Cancel));
                    }
                }
                IoRequest::InputInt { .. }
                | IoRequest::InputFloat { .. }
                | IoRequest::InputDouble { .. }
                | IoRequest::InputString { .. } => {
                    // The field took the first-frame focus.
                    let ok = shell::footer_button(ui, "OK", ButtonKind::Accent).show(ui);
                    let cancel = shell::footer_button(ui, "Cancel", ButtonKind::Secondary)
                        .tooltip("The program receives status -2 in $a1.")
                        .show(ui);
                    if ok.clicked() || submitted {
                        answer = Some(DialogResponse::Input(Some(self.input.clone())));
                    } else if cancel.clicked() {
                        answer = Some(DialogResponse::Input(None));
                    }
                }
                IoRequest::Message { .. } | IoRequest::MessageValue { .. } => {
                    let ok = shell::footer_button(ui, "OK", ButtonKind::Accent).show(ui);
                    if focus {
                        ok.request_focus();
                    }
                    if ok.clicked() {
                        answer = Some(DialogResponse::Ack);
                    }
                }
                _ => {}
            }
        });
        let legend =
            dialog_legend(req, dialog_service(req, self.v0)).replace('←', &text::glyph_or(ui.ctx(), '←', "<-"));
        shell::legend(ui, &legend);
        answer
    }

    /// The input field and the hint row under it; returns whether Enter was
    /// pressed in the field.
    fn field(&mut self, ui: &mut Ui, req: &IoRequest, width: f32) -> bool {
        let p = palette(ui);
        let s = metrics(ui).s;
        ui.spacing_mut().item_spacing.y = 6.0 * s;
        let before = input_hint_after(req, &self.input, self.typed);
        let state = if before.as_ref().is_some_and(|h| h.problem) { FieldState::Warn } else { FieldState::Normal };
        let field = Field {
            text: &mut self.input,
            id_salt: Id::new("mips-syscall-input"),
            width: Some(width),
            hint: "",
            state,
            role: TypeRole::Input,
        };
        let response = text_field_h(ui, field, DIALOG_FIELD_H);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::TextEdit, true, "Your answer"));
        if self.focus_pending {
            response.request_focus();
            self.focus_pending = false;
        }
        self.typed |= !self.input.is_empty();
        let submitted = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if let Some(hint) = input_hint_after(req, &self.input, self.typed) {
            hint_row(ui, &hint, width, if hint.problem { p.warn } else { p.muted });
        }
        submitted
    }
}

/// The message in BodyLarge; a value message adds its value in mono 600.
fn message(ui: &mut Ui, req: &IoRequest, width: f32) {
    let p = palette(ui);
    let body = text::format(ui, TypeRole::BodyLarge, p.ink);
    let laid = match req {
        IoRequest::MessageValue { message, value } => {
            let font = FontId::new(body.font_id.size, text::family(ui.ctx(), true, Weight::SemiBold));
            let mono = text::format_with(font, TypeRole::BodyLarge, p.ink);
            text::layout_glyphs(ui.ctx(), &[(message, body), (value, mono)], TextWrapping::wrap_at_width(width))
        }
        IoRequest::Confirm { message }
        | IoRequest::InputInt { message }
        | IoRequest::InputFloat { message }
        | IoRequest::InputDouble { message }
        | IoRequest::InputString { message, .. }
        | IoRequest::Message { message, .. } => {
            text::layout_glyphs(ui.ctx(), &[(message, body)], TextWrapping::wrap_at_width(width))
        }
        _ => return,
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, laid.size().y), Sense::hover());
    laid.paint(ui.painter(), rect.min, p.ink);
    let text_ = laid.galley.text().to_owned();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &text_));
}

/// "$a1 → {status}" (mono 600) and the sentence, wrapped beside it, in `color`.
fn hint_row(ui: &mut Ui, hint: &InputHint, width: f32, color: Color32) {
    let s = metrics(ui).s;
    let body = text::format(ui, TypeRole::Body, color);
    let font = FontId::new(body.font_id.size, text::family(ui.ctx(), true, Weight::SemiBold));
    let chip_format =
        egui::TextFormat { line_height: body.line_height, ..text::format_with(font, TypeRole::Body, color) };
    let chip = status_chip(ui.ctx(), hint.status);
    let chip = text::layout_glyphs(ui.ctx(), &[(&chip, chip_format)], TextWrapping::no_max_width());
    let gap = 8.0 * s;
    let room = (width - chip.size().x - gap).max(40.0);
    let sentence = text::layout_glyphs(ui.ctx(), &[(&hint.sentence, body)], TextWrapping::wrap_at_width(room));
    let height = chip.size().y.max(sentence.size().y);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    chip.paint(ui.painter(), rect.min, color);
    sentence.paint(ui.painter(), pos2(rect.left() + chip.size().x + gap, rect.top()), color);
    let label = format!("{} {}", chip.galley.text(), hint.sentence);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &label));
}
