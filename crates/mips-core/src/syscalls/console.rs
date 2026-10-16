//! Console services: printing (1–4, 11, 34–36) and reading (5–8, 12).
//!
//! Reads take their text from [`Machine::input`]. When not enough input is
//! buffered, the service returns [`SyscallOutcome::NeedsInput`] *before
//! changing anything*, and the machine re-executes it once the user has typed
//! a line. Consumed text is recorded for undo and, with
//! `config.echo_input`, copied to the console so the transcript shows it.

use super::memio::{self, check_store, store_error};
use super::text::{
    bytes_to_text, char_to_byte, java_double_string, java_float_string, parse_f32, parse_f64, parse_int, text_to_bytes,
};
use super::{A0, A1, SysResult, SyscallOutcome, V0, emit};
use crate::exceptions::{Exception, ExceptionCause};
use crate::history::StepRecord;
use crate::io::IoRequest;
use crate::machine::Machine;

/// Copy consumed console input to the console output when `config.echo_input` is on.
pub fn echo(m: &mut Machine, rec: &mut StepRecord, text: &str) {
    if m.config.echo_input {
        emit(m, rec, text);
    }
}

/// Whether a line-oriented read can proceed: a full line is buffered, or input
/// has ended and some text is left (the final, unterminated line).
pub fn line_available(m: &Machine) -> bool {
    m.input.has_line() || (m.files.stdin_eof() && !m.input.is_empty())
}

/// Consume the next line (including its `'\n'`, if any) for a read syscall,
/// recording it for undo and echoing it. Call only when [`line_available`].
fn consume_line(m: &mut Machine, rec: &mut StepRecord) -> String {
    let line = match m.input.take_line() {
        Some(line) => line,
        None => {
            let n = m.input.len();
            m.input.take_upto(n).unwrap_or_default()
        }
    };
    rec.note_input(&line);
    echo(m, rec, &line);
    line
}

/// The error for a read when input has ended.
fn end_of_input(service: &str) -> Exception {
    Exception::new(ExceptionCause::Syscall, format!("{service}: end of input reached (no more input to read)"))
}

/// Shortens text typed by the user for quoting in an error message.
fn quote(text: &str) -> String {
    let t = text.trim();
    if t.chars().count() > 40 { format!("{}...", t.chars().take(40).collect::<String>()) } else { t.to_string() }
}

/// Waits for, then consumes, one line for `service`.
fn read_line(m: &mut Machine, rec: &mut StepRecord, service: &str, request: IoRequest) -> Result<String, SysResult> {
    if !line_available(m) {
        return Err(if m.files.stdin_eof() {
            Err(end_of_input(service))
        } else {
            Ok(SyscallOutcome::NeedsInput(request))
        });
    }
    Ok(consume_line(m, rec))
}

/// Syscall 1: print `$a0` as a signed decimal integer.
pub fn print_int(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let text = (m.cpu.reg(A0) as i32).to_string();
    emit(m, rec, &text);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 2: print the float in `$f12` (Java `Float.toString` style).
pub fn print_float(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let text = java_float_string(m.cpu.f32(12));
    emit(m, rec, &text);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 3: print the double in `$f12/$f13` (Java `Double.toString` style).
pub fn print_double(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let text = java_double_string(m.cpu.f64(12));
    emit(m, rec, &text);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 4: print the NUL-terminated string at `$a0` (one Latin-1
/// character per byte, as MARS).
pub fn print_string(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let addr = m.cpu.reg(A0);
    let bytes =
        memio::read_cstring(m, addr).map_err(|e| memio::string_error("print_string", "string", "$a0", addr, e))?;
    emit(m, rec, &bytes_to_text(&bytes));
    Ok(SyscallOutcome::Continue)
}

/// Syscall 11: print the low byte of `$a0` as a character.
pub fn print_char(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    // Latin-1, as MARS's `(char) byte`.
    let c = char::from(m.cpu.reg(A0) as u8);
    rec.note_console(m.console.len());
    m.console.print_char(c);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 34: print `$a0` in hexadecimal (`0x` and 8 digits).
pub fn print_hex(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let text = format!("0x{:08x}", m.cpu.reg(A0));
    emit(m, rec, &text);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 35: print `$a0` as 32 binary digits.
pub fn print_binary(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let text = format!("{:032b}", m.cpu.reg(A0));
    emit(m, rec, &text);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 36: print `$a0` as an unsigned decimal integer.
pub fn print_unsigned(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let text = m.cpu.reg(A0).to_string();
    emit(m, rec, &text);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 5: read a line containing an integer into `$v0`.
pub fn read_int(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let line = match read_line(m, rec, "read_int", IoRequest::ReadInt) {
        Ok(line) => line,
        Err(outcome) => return outcome,
    };
    let Some(v) = parse_int(&line) else {
        let message = if line.trim().is_empty() {
            "read_int: invalid integer input: the line was empty (type a whole number such as 42, -7 or 0x1F)"
                .to_string()
        } else {
            format!(
                "read_int: invalid integer input: '{}' is not a valid integer (type a whole number such as 42, \
                 -7 or 0x1F)",
                quote(&line)
            )
        };
        return Err(Exception::new(ExceptionCause::Syscall, message));
    };
    m.cpu.set_reg(V0, v as u32);
    Ok(SyscallOutcome::Continue)
}

/// The error for unparsable float input.
fn invalid_float(service: &str, line: &str) -> Exception {
    let what = if line.trim().is_empty() {
        "the line was empty".to_string()
    } else {
        format!("'{}' is not a valid number", quote(line))
    };
    Exception::new(
        ExceptionCause::Syscall,
        format!("{service}: invalid floating-point input: {what} (type a number such as 3.14, -2.5e3 or 7)"),
    )
}

/// Syscall 6: read a line containing a float into `$f0`.
pub fn read_float(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let line = match read_line(m, rec, "read_float", IoRequest::ReadFloat) {
        Ok(line) => line,
        Err(outcome) => return outcome,
    };
    let v = parse_f32(&line).ok_or_else(|| invalid_float("read_float", &line))?;
    m.cpu.set_f32(0, v);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 7: read a line containing a double into `$f0/$f1`.
pub fn read_double(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let line = match read_line(m, rec, "read_double", IoRequest::ReadDouble) {
        Ok(line) => line,
        Err(outcome) => return outcome,
    };
    let v = parse_f64(&line).ok_or_else(|| invalid_float("read_double", &line))?;
    m.cpu.set_f64(0, v);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 8: read a line into the buffer at `$a0` of size `$a1` = n.
///
/// MARS semantics: one whole line is consumed; at most n−1 bytes are stored,
/// including the `'\n'` if it fits, followed by a NUL. n = 1 stores only the
/// NUL; n < 1 stores nothing. (A `"\r\n"` line ending counts as `'\n'`.)
/// Each character is stored as one Latin-1 byte (`'?'` above U+00FF).
pub fn read_string(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let buf = m.cpu.reg(A0);
    let n = m.cpu.reg(A1) as i32;
    if n >= 1 {
        // Report a bad buffer before making the user type anything.
        check_store(m, buf).map_err(|e| store_error("read_string", e))?;
    }
    if !line_available(m) {
        if !m.files.stdin_eof() {
            return Ok(SyscallOutcome::NeedsInput(IoRequest::ReadString { max_len: n.max(0) as u32 }));
        }
        // End of input: store an empty string.
        if n >= 1 {
            memio::write_bytes(m, "read_string", buf, &[0])?;
        }
        return Ok(SyscallOutcome::Continue);
    }
    let line = consume_line(m, rec);
    if n < 1 {
        return Ok(SyscallOutcome::Continue);
    }
    let content = line.strip_suffix('\n').unwrap_or(&line);
    let content = content.strip_suffix('\r').unwrap_or(content);
    let room = (n - 1) as usize;
    let mut bytes = text_to_bytes(content);
    // The '\n' follows only a line that was stored whole (MARS).
    if bytes.len() < room {
        bytes.push(b'\n');
    } else {
        bytes.truncate(room);
    }
    bytes.push(0);
    memio::write_bytes(m, "read_string", buf, &bytes)?;
    Ok(SyscallOutcome::Continue)
}

/// Syscall 12: read one character into `$v0`: its Latin-1 code (0–255), or
/// `'?'` for a character above U+00FF, so the value is the byte that
/// print_char and `sb` handle.
pub fn read_char(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let Some(c) = m.input.take_char() else {
        return if m.files.stdin_eof() {
            Err(end_of_input("read_char"))
        } else {
            Ok(SyscallOutcome::NeedsInput(IoRequest::ReadChar))
        };
    };
    let mut buf = [0u8; 4];
    let text: &str = c.encode_utf8(&mut buf);
    rec.note_input(text);
    // The echo shows what was typed; the program gets its byte.
    echo(m, rec, text);
    m.cpu.set_reg(V0, u32::from(char_to_byte(c)));
    Ok(SyscallOutcome::Continue)
}
