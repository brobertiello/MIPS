//! Memory-mapped I/O devices: the MARS-style keyboard & display.
//! OWNED BY: syscalls/devices agent — see DESIGN.md. This file is a stub
//! with the required public API; the implementation replaces the bodies.
//!
//! Register map (word addresses):
//! * `0xffff0000` receiver control — bit 0 ready (a key is waiting), bit 1 interrupt enable (writable)
//! * `0xffff0004` receiver data    — low byte = ASCII of the key; reading it clears ready
//! * `0xffff0008` transmitter control — bit 0 ready (display can accept a char), bit 1 interrupt enable (writable)
//! * `0xffff000c` transmitter data — writing the low byte prints that char on the display

use crate::layout::MMIO_BASE;

/// State of all MMIO devices. Must be cheap to clone (it is snapshotted for undo).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Devices {
    display: String,
}

impl Devices {
    /// First byte of the device register block.
    pub const BASE: u32 = MMIO_BASE;
    /// One past the last byte of the device register block.
    pub const END: u32 = MMIO_BASE + 16;

    /// Whether `addr` falls inside the device register block.
    #[inline]
    pub fn contains(addr: u32) -> bool {
        (Self::BASE..Self::END).contains(&addr)
    }

    /// Current value of the register at `word_addr`, without side effects.
    pub fn peek(&self, _word_addr: u32) -> u32 {
        0
    }

    /// Read the register at `word_addr` (reading receiver data consumes the key).
    pub fn read(&mut self, word_addr: u32) -> u32 {
        self.peek(word_addr)
    }

    /// Write the register at `word_addr`.
    pub fn write(&mut self, _word_addr: u32, _value: u32) {}

    /// Whether [`Devices::tick`] would change anything (avoids needless undo snapshots).
    pub fn needs_tick(&self) -> bool {
        false
    }

    /// Advance one instruction of simulated time.
    pub fn tick(&mut self) {}

    /// Interrupt request lines, as Cause.IP bits (bit 8 keyboard, bit 9 display),
    /// for devices whose interrupt-enable bit is set and that are ready.
    pub fn interrupt_lines(&self) -> u32 {
        0
    }

    /// Queue a key typed by the user in the keyboard panel.
    pub fn push_key(&mut self, _byte: u8) {}

    /// Number of typed keys not yet delivered to the program (including the one in the receiver).
    pub fn pending_keys(&self) -> usize {
        0
    }

    /// Everything the program has written to the display.
    pub fn display_text(&self) -> &str {
        &self.display
    }

    /// Clear the display output.
    pub fn clear_display(&mut self) {
        self.display.clear();
    }
}
