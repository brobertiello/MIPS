//! Translating typed keys into the bytes the MMIO keyboard delivers, and
//! decoding the device control registers for display.

use eframe::egui::{Event, Key};

/// Code sent for Enter: newline (10), as MARS does.
pub const ENTER: u8 = b'\n';
/// Code sent for Backspace (8).
pub const BACKSPACE: u8 = 8;
/// Code sent for Tab (9).
pub const TAB: u8 = b'\t';

/// The byte sent for a special key, if it has one.
pub fn key_byte(key: Key) -> Option<u8> {
    match key {
        Key::Enter => Some(ENTER),
        Key::Backspace => Some(BACKSPACE),
        Key::Tab => Some(TAB),
        _ => None,
    }
}

/// Bytes for typed text: printable characters up to U+00FF (one byte each,
/// Latin-1); anything else cannot be represented in one byte and is dropped.
pub fn text_bytes(text: &str) -> Vec<u8> {
    text.chars().filter(|c| !c.is_control()).filter_map(|c| u8::try_from(c as u32).ok()).collect()
}

/// Bytes for pasted text: like [`text_bytes`] but keeps newlines (`\r\n` and
/// `\r` become `\n`) and tabs.
pub fn paste_bytes(text: &str) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    normalized
        .chars()
        .filter_map(|c| match c {
            '\n' => Some(ENTER),
            '\t' => Some(TAB),
            c if c.is_control() => None,
            c => u8::try_from(c as u32).ok(),
        })
        .collect()
}

/// All bytes produced by a frame's input events (key presses, text, paste).
pub fn event_bytes(events: &[Event]) -> Vec<u8> {
    let mut out = Vec::new();
    for e in events {
        match e {
            Event::Text(t) => out.extend(text_bytes(t)),
            Event::Paste(t) => out.extend(paste_bytes(t)),
            Event::Key { key, pressed: true, modifiers, .. } if !modifiers.ctrl && !modifiers.command => {
                out.extend(key_byte(*key));
            }
            _ => {}
        }
    }
    out
}

/// A short readable name for a key byte (monospace glyphs): `a`, `↵`, `⇤`, `⇥`, `SP`, `0x07`.
pub fn key_label(b: u8) -> String {
    match b {
        ENTER => "↵".into(),
        BACKSPACE => "⇤".into(),
        TAB => "⇥".into(),
        b' ' => "SP".into(),
        0x21..=0x7e | 0xa1..=0xff => (b as char).to_string(),
        _ => format!("0x{b:02x}"),
    }
}

/// Describe a byte for tooltips: `'a' = 97 = 0x61`.
pub fn key_description(b: u8) -> String {
    let name = match b {
        ENTER => "Enter (newline)".to_string(),
        BACKSPACE => "Backspace".to_string(),
        TAB => "Tab".to_string(),
        b' ' => "space".to_string(),
        0x21..=0x7e | 0xa1..=0xff => format!("'{}'", b as char),
        _ => "control character".to_string(),
    };
    format!("{name} = {b} = 0x{b:02x}")
}

/// The two meaningful bits of a receiver / transmitter control register.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlBits {
    /// Bit 0: a key is waiting (receiver) / the display can accept a character (transmitter).
    pub ready: bool,
    /// Bit 1: raise an interrupt when ready.
    pub interrupt_enable: bool,
}

impl ControlBits {
    /// Decode a control register value.
    pub fn from_word(word: u32) -> Self {
        Self { ready: word & 1 != 0, interrupt_enable: word & 2 != 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Modifiers;

    fn key(k: Key, pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key { key: k, physical_key: None, pressed, repeat: false, modifiers }
    }

    #[test]
    fn special_keys() {
        assert_eq!(key_byte(Key::Enter), Some(10));
        assert_eq!(key_byte(Key::Backspace), Some(8));
        assert_eq!(key_byte(Key::Tab), Some(9));
        assert_eq!(key_byte(Key::A), None);
    }

    #[test]
    fn text_and_paste() {
        assert_eq!(text_bytes("Hi 5!"), b"Hi 5!".to_vec());
        assert_eq!(text_bytes("é€"), vec![0xe9]); // € has no single-byte code
        assert_eq!(paste_bytes("a\r\nb\rc\td\u{1}"), b"a\nb\nc\td".to_vec());
    }

    #[test]
    fn events_to_bytes() {
        let events = vec![
            Event::Text("ab".into()),
            key(Key::Enter, true, Modifiers::NONE),
            key(Key::Enter, false, Modifiers::NONE),
            key(Key::Backspace, true, Modifiers::NONE),
            key(Key::Tab, true, Modifiers::CTRL),
            Event::Paste("x\ny".into()),
        ];
        assert_eq!(event_bytes(&events), vec![b'a', b'b', 10, 8, b'x', 10, b'y']);
    }

    #[test]
    fn labels() {
        assert_eq!(key_label(b'a'), "a");
        assert_eq!(key_label(10), "↵");
        assert_eq!(key_label(7), "0x07");
        assert_eq!(key_description(b'a'), "'a' = 97 = 0x61");
        assert_eq!(key_description(10), "Enter (newline) = 10 = 0x0a");
    }

    #[test]
    fn control_bits() {
        assert_eq!(ControlBits::from_word(0), ControlBits { ready: false, interrupt_enable: false });
        assert_eq!(ControlBits::from_word(1), ControlBits { ready: true, interrupt_enable: false });
        assert_eq!(ControlBits::from_word(3), ControlBits { ready: true, interrupt_enable: true });
        assert!(ControlBits::from_word(2).interrupt_enable);
        assert!(!ControlBits::from_word(2).ready);
    }
}
