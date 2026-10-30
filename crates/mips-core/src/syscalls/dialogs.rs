//! Dialog services 50–59 (MARS's `JOptionPane` dialogs).
//!
//! Each dialog runs in two passes. The first time the syscall executes there
//! is no answer yet, so it returns [`SyscallOutcome::NeedsInput`] with an
//! [`IoRequest`] describing the dialog (having changed nothing). The front
//! end shows the dialog and answers with `Machine::respond_dialog`, which
//! stores the answer in [`Machine::dialog_response`]; the machine then
//! re-executes the syscall, which takes the answer and sets the result
//! registers. A response of an unexpected kind counts as "Cancel".
//!
//! **Replay (RUNCORE-04).** The answer a syscall consumed is kept in the
//! step's undo record. Stepping back over the step hands it to the machine,
//! and the next dialog of the same kind takes it without asking again, so
//! stepping forward repeats the run exactly ([`take_answer`]).

use super::memio::{self, check_store, store_error};
use super::text::{
    bytes_to_text, java_double_string, java_float_string, parse_dialog_int, parse_f32, parse_f64, text_to_bytes,
};
use super::{A0, A1, A2, SysResult, SyscallOutcome};
use crate::history::StepRecord;
use crate::io::{ConfirmChoice, DialogResponse, IoRequest, MessageKind};
use crate::machine::Machine;

/// Status codes returned in `$a1` by the input dialogs.
pub mod status {
    /// OK with valid data.
    pub const OK: i32 = 0;
    /// The text could not be parsed as a number.
    pub const UNPARSABLE: i32 = -1;
    /// The user pressed Cancel.
    pub const CANCELLED: i32 = -2;
    /// OK with no data.
    pub const EMPTY: i32 = -3;
    /// The string was longer than the buffer (it was truncated).
    pub const TOO_LONG: i32 = -4;
}

/// The message string at `$a0`.
fn message(m: &Machine, service: &str) -> Result<String, crate::exceptions::Exception> {
    let addr = m.cpu.reg(A0);
    let bytes = memio::read_cstring(m, addr).map_err(|e| memio::string_error(service, "message", "$a0", addr, e))?;
    Ok(bytes_to_text(&bytes))
}

/// The text typed into an input dialog: `Some` for OK, `None` for Cancel.
fn typed_text(response: DialogResponse) -> Option<String> {
    match response {
        DialogResponse::Input(text) => text,
        _ => None,
    }
}

/// Interprets an input dialog's answer as a number: `(value, status)`.
/// As in MARS, only a zero-length answer is empty; blanks are unparsable.
fn parse_answer<T: Default>(response: DialogResponse, parse: impl Fn(&str) -> Option<T>) -> (T, i32) {
    match typed_text(response) {
        None => (T::default(), status::CANCELLED),
        Some(t) if t.is_empty() => (T::default(), status::EMPTY),
        Some(t) => match parse(&t) {
            Some(v) => (v, status::OK),
            None => (T::default(), status::UNPARSABLE),
        },
    }
}

/// The kinds of answer a dialog takes, to check a replayed answer against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Expect {
    /// A yes/no/cancel choice (syscall 50).
    Confirm,
    /// Typed text or Cancel (syscalls 51–54).
    Input,
    /// OK on a message (syscalls 55–59).
    Ack,
}

impl Expect {
    fn fits(self, response: &DialogResponse) -> bool {
        matches!(
            (self, response),
            (Expect::Confirm, DialogResponse::Confirm(_))
                | (Expect::Input, DialogResponse::Input(_))
                | (Expect::Ack, DialogResponse::Ack)
        )
    }
}

/// The answer to the dialog being shown: the user's ([`Machine::respond_dialog`]),
/// else one kept for replay by a step-back if it is of the `expect`ed kind,
/// else `None` (the syscall waits for the user). The answer is noted in the
/// step's record, so stepping back over it keeps it for replay.
fn take_answer(m: &mut Machine, rec: &mut StepRecord, expect: Expect) -> Option<DialogResponse> {
    let response = match m.dialog_response.take() {
        Some(response) => response,
        None => m.take_replayed_answer(|r| expect.fits(r))?,
    };
    rec.extra_mut().dialog = Some(response.clone());
    Some(response)
}

/// Syscall 50: yes/no/cancel question with the message at `$a0`;
/// `$a0` = 0 (yes), 1 (no) or 2 (cancel).
pub fn confirm(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let message = message(m, "ConfirmDialog")?;
    let Some(response) = take_answer(m, rec, Expect::Confirm) else {
        return Ok(SyscallOutcome::NeedsInput(IoRequest::Confirm { message }));
    };
    let choice = match response {
        DialogResponse::Confirm(choice) => choice,
        _ => ConfirmChoice::Cancel,
    };
    m.cpu.set_reg(A0, choice as u32);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 51: ask for an integer; `$a0` = value, `$a1` = status
/// (0 OK, -1 unparsable, -2 cancel, -3 empty). `$a0` is 0 unless OK.
/// The answer is parsed like Java's `Integer.parseInt` (as MARS does): a
/// decimal number with an optional sign and nothing else, so `" 42 "` and
/// `"0x1F"` give -1 ([`parse_dialog_int`]).
pub fn input_int(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let message = message(m, "InputDialogInt")?;
    let Some(response) = take_answer(m, rec, Expect::Input) else {
        return Ok(SyscallOutcome::NeedsInput(IoRequest::InputInt { message }));
    };
    let (value, status) = parse_answer(response, parse_dialog_int);
    m.cpu.set_reg(A0, value as u32);
    m.cpu.set_reg(A1, status as u32);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 52: ask for a float; `$f0` = value (0.0 unless OK), `$a1` = status.
pub fn input_float(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let message = message(m, "InputDialogFloat")?;
    let Some(response) = take_answer(m, rec, Expect::Input) else {
        return Ok(SyscallOutcome::NeedsInput(IoRequest::InputFloat { message }));
    };
    let (value, status) = parse_answer(response, parse_f32);
    m.cpu.set_f32(0, value);
    m.cpu.set_reg(A1, status as u32);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 53: ask for a double; `$f0/$f1` = value (0.0 unless OK), `$a1` = status.
pub fn input_double(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let message = message(m, "InputDialogDouble")?;
    let Some(response) = take_answer(m, rec, Expect::Input) else {
        return Ok(SyscallOutcome::NeedsInput(IoRequest::InputDouble { message }));
    };
    let (value, status) = parse_answer(response, parse_f64);
    m.cpu.set_f64(0, value);
    m.cpu.set_reg(A1, status as u32);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 54: ask for a string, stored with a NUL (no newline) in the buffer
/// at `$a1` of size `$a2`; `$a1` = status (0 OK, -2 cancel, -3 empty,
/// -4 too long: truncated to `$a2`-1 bytes). On cancel or empty input the
/// buffer is left unchanged. Each character is stored as one Latin-1 byte
/// (`'?'` above U+00FF).
pub fn input_string(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let message = message(m, "InputDialogString")?;
    let buf = m.cpu.reg(A1);
    let max = m.cpu.reg(A2) as i32;
    if max >= 1 {
        // Report a bad buffer before showing the dialog.
        check_store(m, buf).map_err(|e| store_error("InputDialogString", e))?;
    }
    let Some(response) = take_answer(m, rec, Expect::Input) else {
        return Ok(SyscallOutcome::NeedsInput(IoRequest::InputString { message, max_len: max.max(0) as u32 }));
    };
    let status = match typed_text(response) {
        None => status::CANCELLED,
        Some(text) if text.is_empty() => status::EMPTY,
        Some(text) => {
            // Checked before subtracting: `max - 1` overflows for i32::MIN.
            let room = if max >= 1 { (max - 1) as usize } else { 0 };
            let mut bytes = text_to_bytes(&text);
            let too_long = bytes.len() > room;
            if max >= 1 {
                bytes.truncate(room);
                bytes.push(0);
                memio::write_bytes(m, "InputDialogString", buf, &bytes)?;
            }
            if too_long { status::TOO_LONG } else { status::OK }
        }
    };
    m.cpu.set_reg(A1, status as u32);
    Ok(SyscallOutcome::Continue)
}

/// Waits for the OK of a message dialog. Any answer acknowledges it (a
/// replayed one only if it was an OK).
fn show(m: &mut Machine, rec: &mut StepRecord, request: IoRequest) -> SysResult {
    match take_answer(m, rec, Expect::Ack) {
        None => Ok(SyscallOutcome::NeedsInput(request)),
        Some(_) => Ok(SyscallOutcome::Continue),
    }
}

/// Syscall 55: show the message at `$a0`; `$a1` selects the icon
/// (0 error, 1 information, 2 warning, 3 question, other: plain).
pub fn message_dialog(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let message = message(m, "MessageDialog")?;
    let kind = MessageKind::from_code(m.cpu.reg(A1) as i32);
    show(m, rec, IoRequest::Message { message, kind })
}

/// Syscall 56: show the message at `$a0` followed by the integer in `$a1`.
pub fn message_int(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let message = message(m, "MessageDialogInt")?;
    let value = (m.cpu.reg(A1) as i32).to_string();
    show(m, rec, IoRequest::MessageValue { message, value })
}

/// Syscall 57: show the message at `$a0` followed by the float in `$f12`.
pub fn message_float(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let message = message(m, "MessageDialogFloat")?;
    let value = java_float_string(m.cpu.f32(12));
    show(m, rec, IoRequest::MessageValue { message, value })
}

/// Syscall 58: show the message at `$a0` followed by the double in `$f12/$f13`.
pub fn message_double(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let message = message(m, "MessageDialogDouble")?;
    let value = java_double_string(m.cpu.f64(12));
    show(m, rec, IoRequest::MessageValue { message, value })
}

/// Syscall 59: show the message at `$a0` followed by the string at `$a1`.
pub fn message_string(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let message = message(m, "MessageDialogString")?;
    let addr = m.cpu.reg(A1);
    let value = memio::read_cstring(m, addr)
        .map_err(|e| memio::string_error("MessageDialogString", "string", "$a1", addr, e))?;
    let value = bytes_to_text(&value);
    show(m, rec, IoRequest::MessageValue { message, value })
}
