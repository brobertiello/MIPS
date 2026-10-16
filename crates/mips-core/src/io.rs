//! Console output, buffered console input, and interactive I/O requests.

use std::collections::VecDeque;

/// Text the program has printed (syscalls 1–4, 11, 34–36, file writes to fd 1/2)
/// plus echoed console input.
#[derive(Clone, Debug, Default)]
pub struct Console {
    text: String,
    generation: u64,
}

impl Console {
    pub fn print(&mut self, s: &str) {
        if !s.is_empty() {
            self.text.push_str(s);
            self.generation += 1;
        }
    }

    pub fn print_char(&mut self, c: char) {
        self.text.push(c);
        self.generation += 1;
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn len(&self) -> usize {
        self.text.len()
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Shrink back to `len` bytes (used by step-back). `len` must be a char boundary
    /// previously returned by [`Console::len`].
    pub fn truncate(&mut self, len: usize) {
        if len < self.text.len() {
            self.text.truncate(len);
            self.generation += 1;
        }
    }

    pub fn clear(&mut self) {
        self.text.clear();
        self.generation += 1;
    }

    /// Incremented on every change, so views can cheaply detect updates.
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

/// Characters typed by the user that the program has not consumed yet.
#[derive(Clone, Debug, Default)]
pub struct InputBuffer {
    chars: VecDeque<char>,
}

impl InputBuffer {
    /// Append typed text. GUI line submissions should end with `'\n'`.
    pub fn push(&mut self, s: &str) {
        self.chars.extend(s.chars());
    }

    /// Put previously consumed text back at the front (used by step-back).
    pub fn unread(&mut self, s: &str) {
        for c in s.chars().rev() {
            self.chars.push_front(c);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    pub fn len(&self) -> usize {
        self.chars.len()
    }

    /// Whether a complete line (terminated by `'\n'`) is available.
    pub fn has_line(&self) -> bool {
        self.chars.contains(&'\n')
    }

    /// Remove and return the next line including its `'\n'`, if a full line is buffered.
    pub fn take_line(&mut self) -> Option<String> {
        let end = self.chars.iter().position(|&c| c == '\n')?;
        Some(self.chars.drain(..=end).collect())
    }

    /// Remove and return up to `max` characters, stopping after a `'\n'`.
    /// Returns `None` if no full line is buffered and fewer than `max` chars are available.
    pub fn take_upto(&mut self, max: usize) -> Option<String> {
        let newline = self.chars.iter().position(|&c| c == '\n');
        let n = match newline {
            Some(i) => (i + 1).min(max),
            None if self.chars.len() >= max => max,
            None => return None,
        };
        Some(self.chars.drain(..n).collect())
    }

    /// Remove and return the next character.
    pub fn take_char(&mut self) -> Option<char> {
        self.chars.pop_front()
    }

    pub fn clear(&mut self) {
        self.chars.clear();
    }

    /// The buffered text (for display).
    pub fn pending(&self) -> String {
        self.chars.iter().collect()
    }
}

/// Icon/type of a message dialog (syscall 55, `$a1`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageKind {
    Error,
    Information,
    Warning,
    Question,
    Plain,
}

impl MessageKind {
    pub fn from_code(code: i32) -> Self {
        match code {
            0 => MessageKind::Error,
            1 => MessageKind::Information,
            2 => MessageKind::Warning,
            3 => MessageKind::Question,
            _ => MessageKind::Plain,
        }
    }
}

/// Something the program is waiting for the user to provide.
#[derive(Clone, Debug, PartialEq)]
pub enum IoRequest {
    /// Syscall 5: a line containing an integer.
    ReadInt,
    /// Syscall 6: a line containing a float.
    ReadFloat,
    /// Syscall 7: a line containing a double.
    ReadDouble,
    /// Syscall 8: a line of text; at most `max_len - 1` characters are stored.
    ReadString { max_len: u32 },
    /// Syscall 12: a single character.
    ReadChar,
    /// Syscall 14 on fd 0 (stdin): a line of text.
    ReadFile,
    /// Syscall 50: yes / no / cancel.
    Confirm { message: String },
    /// Syscall 51.
    InputInt { message: String },
    /// Syscall 52.
    InputFloat { message: String },
    /// Syscall 53.
    InputDouble { message: String },
    /// Syscall 54.
    InputString { message: String, max_len: u32 },
    /// Syscall 55: show a message and wait for OK.
    Message { message: String, kind: MessageKind },
    /// Syscalls 56–59: show a message followed by a value and wait for OK.
    MessageValue { message: String, value: String },
}

impl IoRequest {
    /// Console reads are satisfied by typing into the console (`Machine::push_input`);
    /// everything else is a dialog answered with `Machine::respond_dialog`.
    pub fn is_console(&self) -> bool {
        matches!(
            self,
            IoRequest::ReadInt
                | IoRequest::ReadFloat
                | IoRequest::ReadDouble
                | IoRequest::ReadString { .. }
                | IoRequest::ReadChar
                | IoRequest::ReadFile
        )
    }

    /// Short prompt describing what is expected.
    pub fn prompt(&self) -> String {
        match self {
            IoRequest::ReadInt => "Enter an integer".into(),
            IoRequest::ReadFloat => "Enter a float".into(),
            IoRequest::ReadDouble => "Enter a double".into(),
            IoRequest::ReadString { max_len } => {
                format!("Enter a string (up to {} characters)", max_len.saturating_sub(1))
            }
            IoRequest::ReadChar => "Press a key (one character)".into(),
            IoRequest::ReadFile => "Enter input for stdin".into(),
            IoRequest::Confirm { message }
            | IoRequest::InputInt { message }
            | IoRequest::InputFloat { message }
            | IoRequest::InputDouble { message }
            | IoRequest::InputString { message, .. }
            | IoRequest::Message { message, .. }
            | IoRequest::MessageValue { message, .. } => message.clone(),
        }
    }
}

/// Answer to a confirm dialog (syscall 50 returns 0, 1, 2 in `$a0`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfirmChoice {
    Yes = 0,
    No = 1,
    Cancel = 2,
}

/// The user's answer to a dialog request.
#[derive(Clone, Debug, PartialEq)]
pub enum DialogResponse {
    Confirm(ConfirmChoice),
    /// Text typed into an input dialog; `None` means the user pressed Cancel.
    Input(Option<String>),
    /// OK pressed on a message dialog.
    Ack,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_lines() {
        let mut b = InputBuffer::default();
        b.push("12\nab");
        assert!(b.has_line());
        assert_eq!(b.take_line().as_deref(), Some("12\n"));
        assert_eq!(b.take_line(), None);
        assert_eq!(b.take_char(), Some('a'));
        b.unread("xa");
        assert_eq!(b.pending(), "xab");
        assert_eq!(b.take_upto(2).as_deref(), Some("xa"));
    }
}
