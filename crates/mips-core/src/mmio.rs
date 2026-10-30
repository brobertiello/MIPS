//! Memory-mapped I/O devices: the MARS-style keyboard & display
//! ("Keyboard and Display MMIO Simulator").
//!
//! Register map (word addresses):
//! * `0xffff0000` receiver control — bit 0 ready (a key is waiting, read-only),
//!   bit 1 interrupt enable (writable)
//! * `0xffff0004` receiver data — low byte = ASCII of the key; reading it clears ready
//! * `0xffff0008` transmitter control — bit 0 ready (display can accept a
//!   char, read-only), bit 1 interrupt enable (writable)
//! * `0xffff000c` transmitter data — writing the low byte prints that char on
//!   the display (form feed `'\x0c'` clears it) and makes the transmitter busy
//!   (not ready) for [`TRANSMIT_DELAY`] instructions
//!
//! **Timing.** The machine calls [`Devices::tick`] once before every
//! instruction. A tick counts down the transmitter's busy time and, when the
//! receiver is empty, moves the next key typed by the user (queued with
//! [`Devices::push_key`]) into the receiver data register and sets its ready bit.
//!
//! **Key queue cap** (opt-in, PLAN D31). By default the queue of typed keys
//! is unbounded. With a cap ([`Devices::set_key_queue_cap`], normally
//! [`Devices::KEY_QUEUE_CAP`] from `MachineConfig::key_queue_cap`), a key
//! typed while that many keys are already waiting is lost, like a full UART
//! FIFO, and counted in [`Devices::dropped_keys`].
//!
//! **Interrupts** ([`Devices::interrupt_lines`], as CP0 Cause.IP bits):
//! * bit 8 (keyboard) while the receiver is ready and its interrupt enable is set;
//! * bit 9 (display) from the moment the transmitter becomes ready while its
//!   interrupt enable is set, until the program next writes the transmitter
//!   data or control register.
//!
//! **Byte accesses.** As in MARS, which reacts to accesses to a register's
//! own address, only an access that includes byte 0 of a register has side
//! effects: a byte or halfword store to bytes 1-3 of the transmitter data
//! register only changes the stored value (nothing is printed), and reading
//! bytes 1-3 of the receiver data register does not consume the key.
//!
//! **Undo.** Before the first device change in each step the memory system
//! saves a [`DeviceUndo`] (O(1): the key queue is shared through an [`Arc`]).
//! It does not hold the display text, so printing never has to copy the
//! text: the record notes the text's length instead, plus the old buffer
//! when the step replaces it (form feed) or trims it. Keys the user types
//! after the record was made survive the undo, queued behind the keys the
//! undone step had delivered to the receiver, as console input does.
//! [`Devices`] itself stays cheap to clone (the text and the queue are
//! [`Arc`]s).
//!
//! **Streaming.** A front end that shows the display somewhere else (the CLI
//! copies it to standard output) turns on [`Devices::capture_output`] and
//! takes every transmitted character, in order, with [`Devices::take_output`];
//! the display's own scroll-back limit and form feeds do not affect that.

use crate::cpu::cause::{IP_DISPLAY, IP_KEYBOARD};
use crate::layout::{MMIO_BASE, RECEIVER_CONTROL, RECEIVER_DATA, TRANSMITTER_CONTROL, TRANSMITTER_DATA};
use std::sync::Arc;

/// Control register bit 0: the device is ready.
pub const READY_BIT: u32 = 1 << 0;
/// Control register bit 1: interrupt enable.
pub const INTERRUPT_ENABLE_BIT: u32 = 1 << 1;
/// Number of ticks (instructions) the transmitter stays busy after a character is written.
pub const TRANSMIT_DELAY: u8 = 5;
/// ASCII form feed: writing it to the transmitter clears the display.
pub const FORM_FEED: u8 = 0x0c;
/// The display keeps at most this many bytes of text; when it grows beyond
/// that, the oldest text is discarded (like a terminal's scrollback limit).
pub const DISPLAY_LIMIT: usize = 64 * 1024;
/// How much of the most recent display text is kept when the limit is exceeded.
const DISPLAY_KEEP: usize = 48 * 1024;

/// State of all MMIO devices. Cheap to clone (it is snapshotted for undo).
#[derive(Clone, Debug, Default)]
pub struct Devices {
    /// A key is waiting in the receiver data register.
    rx_ready: bool,
    /// Receiver interrupt enable (receiver control bit 1).
    rx_ie: bool,
    /// The most recently delivered key (receiver data register).
    rx_data: u8,
    /// Keys typed but not yet delivered: `keys[key_head..]`. Consuming a key
    /// only advances `key_head`, so it never copies the shared buffer.
    keys: Arc<Vec<u8>>,
    key_head: usize,
    /// Number of keys moved into the receiver so far, so that undo can tell
    /// keys a step delivered from keys typed later (not device state: it is
    /// ignored by `==`).
    delivered: u64,
    /// Transmitter interrupt enable (transmitter control bit 1).
    tx_ie: bool,
    /// Ticks until the transmitter is ready again; 0 = ready.
    tx_busy: u8,
    /// Last word written to the transmitter data register.
    tx_data: u32,
    /// The display interrupt line (Cause bit 9) is raised.
    display_irq: bool,
    /// Everything shown on the display.
    display: Arc<String>,
    /// Characters written to the display since the front end last took
    /// them, while it captures them ([`Devices::capture_output`]). Not device
    /// state: undo leaves it alone and `==` ignores it.
    output: Option<Vec<u8>>,
    /// Most keys that may wait in the queue (`None`: unbounded). Configuration,
    /// not device state: undo leaves it alone and `==` ignores it.
    key_cap: Option<usize>,
    /// Keys lost because the queue was full. Counts typing, not program
    /// state: undo leaves it alone and `==` ignores it.
    keys_dropped: u64,
}

/// Device state saved before a step's first device change, to undo the step
/// (see the module documentation). Made by the memory system's journal.
#[derive(Clone, Debug)]
pub struct DeviceUndo {
    rx_ready: bool,
    rx_ie: bool,
    rx_data: u8,
    keys: Arc<Vec<u8>>,
    key_head: usize,
    delivered: u64,
    tx_ie: bool,
    tx_busy: u8,
    tx_data: u32,
    display_irq: bool,
    /// How to restore the display text, once the step has changed it.
    display: Option<DisplayUndo>,
}

/// How to restore the display text without having copied it.
#[derive(Clone, Debug)]
struct DisplayUndo {
    /// Length of the text before the step's first change.
    len: usize,
    /// The buffer as it was before the step replaced it (form feed) or
    /// trimmed it, if it did.
    replaced: Option<Arc<String>>,
}

impl PartialEq for Devices {
    /// Compares the observable device state (not how the key queue is stored).
    fn eq(&self, other: &Self) -> bool {
        self.rx_ready == other.rx_ready
            && self.rx_ie == other.rx_ie
            && self.rx_data == other.rx_data
            && self.queued_keys() == other.queued_keys()
            && self.tx_ie == other.tx_ie
            && self.tx_busy == other.tx_busy
            && self.tx_data == other.tx_data
            && self.display_irq == other.display_irq
            && self.display == other.display
    }
}

impl Devices {
    /// The key queue cap the Settings ▸ Machine row turns on (PLAN D31).
    pub const KEY_QUEUE_CAP: usize = 16;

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
    /// Addresses that are not a device register read as 0.
    pub fn peek(&self, word_addr: u32) -> u32 {
        match word_addr {
            RECEIVER_CONTROL => control_word(self.rx_ready, self.rx_ie),
            RECEIVER_DATA => self.rx_data as u32,
            TRANSMITTER_CONTROL => control_word(self.transmitter_ready(), self.tx_ie),
            TRANSMITTER_DATA => self.tx_data,
            _ => 0,
        }
    }

    /// Read the register at `word_addr` (reading receiver data consumes the key).
    pub fn read(&mut self, word_addr: u32) -> u32 {
        let value = self.peek(word_addr);
        if word_addr == RECEIVER_DATA {
            self.rx_ready = false;
        }
        value
    }

    /// Write the register at `word_addr`.
    ///
    /// * Control registers: only the interrupt-enable bit (bit 1) is writable;
    ///   the ready bit is read-only. Writing the transmitter control register
    ///   also lowers a pending display interrupt.
    /// * Receiver data is read-only (writes are ignored).
    /// * Transmitter data: the low byte is appended to the display (form feed
    ///   clears it), the transmitter becomes busy for [`TRANSMIT_DELAY`] ticks
    ///   and a pending display interrupt is lowered. The character is accepted
    ///   even while the transmitter is busy (MARS would silently replace the
    ///   pending character in that case; showing it is friendlier), so polling
    ///   the ready bit is good practice rather than a source of lost output.
    pub fn write(&mut self, word_addr: u32, value: u32) {
        self.write_journaled(word_addr, value, None);
    }

    /// [`Devices::write`] during a journaled step: `undo` (the step's record)
    /// learns how to restore the display text.
    pub(crate) fn write_journaled(&mut self, word_addr: u32, value: u32, undo: Option<&mut DeviceUndo>) {
        match word_addr {
            RECEIVER_CONTROL => self.rx_ie = value & INTERRUPT_ENABLE_BIT != 0,
            TRANSMITTER_CONTROL => {
                self.tx_ie = value & INTERRUPT_ENABLE_BIT != 0;
                self.display_irq = false;
            }
            TRANSMITTER_DATA => {
                self.tx_data = value;
                self.display_irq = false;
                self.tx_busy = TRANSMIT_DELAY;
                self.display_byte(value as u8, undo);
            }
            _ => {}
        }
    }

    /// A store that leaves byte 0 of the register at `word_addr` alone (a
    /// byte or halfword store to bytes 1-3), with `value` the merged word.
    /// MARS only reacts to stores to a register's own address, so this
    /// prints nothing and changes no control bit: only the stored value of
    /// the transmitter data register changes (the other registers have no
    /// writable bits there).
    pub(crate) fn write_upper_bytes(&mut self, word_addr: u32, value: u32) {
        if word_addr == TRANSMITTER_DATA {
            self.tx_data = value;
        }
    }

    /// The undo record for the current state (see [`DeviceUndo`]).
    pub(crate) fn undo_point(&self) -> DeviceUndo {
        DeviceUndo {
            rx_ready: self.rx_ready,
            rx_ie: self.rx_ie,
            rx_data: self.rx_data,
            keys: Arc::clone(&self.keys),
            key_head: self.key_head,
            delivered: self.delivered,
            tx_ie: self.tx_ie,
            tx_busy: self.tx_busy,
            tx_data: self.tx_data,
            display_irq: self.display_irq,
            display: None,
        }
    }

    /// Return to the state saved in `undo`, except that keys typed since
    /// then stay queued, behind the keys the undone step delivered.
    pub(crate) fn restore(&mut self, undo: DeviceUndo) {
        let delivered_since = self.delivered.saturating_sub(undo.delivered) as usize;
        if delivered_since > 0 {
            let then_queued = undo.keys.get(undo.key_head..).unwrap_or_default();
            let back = &then_queued[..delivered_since.min(then_queued.len())];
            let mut queue = Vec::with_capacity(back.len() + self.queued_keys().len());
            queue.extend_from_slice(back);
            queue.extend_from_slice(self.queued_keys());
            self.keys = Arc::new(queue);
            self.key_head = 0;
        }
        self.delivered = undo.delivered;
        self.rx_ready = undo.rx_ready;
        self.rx_ie = undo.rx_ie;
        self.rx_data = undo.rx_data;
        self.tx_ie = undo.tx_ie;
        self.tx_busy = undo.tx_busy;
        self.tx_data = undo.tx_data;
        self.display_irq = undo.display_irq;
        if let Some(d) = undo.display {
            if let Some(text) = d.replaced {
                self.display = text;
            }
            if d.len < self.display.len() && self.display.is_char_boundary(d.len) {
                Arc::make_mut(&mut self.display).truncate(d.len);
            }
        }
    }

    /// Whether [`Devices::tick`] would change anything (avoids needless undo snapshots).
    pub fn needs_tick(&self) -> bool {
        self.tx_busy > 0 || (!self.rx_ready && self.has_queued_keys())
    }

    /// Advance one instruction of simulated time: count down the transmitter
    /// delay (raising the display interrupt when it becomes ready with
    /// interrupts enabled) and deliver the next queued key to an empty receiver.
    pub fn tick(&mut self) {
        if self.tx_busy > 0 {
            self.tx_busy -= 1;
            if self.tx_busy == 0 && self.tx_ie {
                self.display_irq = true;
            }
        }
        if !self.rx_ready
            && let Some(&key) = self.keys.get(self.key_head)
        {
            self.key_head += 1;
            if self.key_head == self.keys.len() {
                // Queue drained: drop our reference instead of mutating shared data.
                self.keys = Arc::default();
                self.key_head = 0;
            }
            self.rx_data = key;
            self.rx_ready = true;
            self.delivered += 1;
        }
    }

    /// Interrupt request lines, as Cause.IP bits (bit 8 keyboard, bit 9 display),
    /// for devices whose interrupt-enable bit is set and that are ready.
    pub fn interrupt_lines(&self) -> u32 {
        let mut lines = 0;
        if self.rx_ready && self.rx_ie {
            lines |= IP_KEYBOARD;
        }
        if self.display_irq {
            lines |= IP_DISPLAY;
        }
        lines
    }

    /// Queue a key typed by the user in the keyboard panel. It reaches the
    /// receiver on a later tick, once the receiver is empty. With a key queue
    /// cap and that many keys already queued (not counting the one in the
    /// receiver), the key is lost and counted in [`Devices::dropped_keys`].
    pub fn push_key(&mut self, byte: u8) {
        if let Some(cap) = self.key_cap
            && self.queued_keys().len() >= cap
        {
            self.keys_dropped += 1;
            return;
        }
        let keys = Arc::make_mut(&mut self.keys);
        if self.key_head > 0 {
            keys.drain(..self.key_head);
            self.key_head = 0;
        }
        keys.push(byte);
    }

    /// Number of typed keys not yet delivered to the program (including the one in the receiver).
    pub fn pending_keys(&self) -> usize {
        self.queued_keys().len() + self.rx_ready as usize
    }

    /// Keys typed by the user that have not reached the receiver yet, oldest first.
    pub fn queued_keys(&self) -> &[u8] {
        &self.keys[self.key_head..]
    }

    /// Discard typed keys that have not reached the receiver yet, and reset
    /// the count of lost keys.
    pub fn clear_queued_keys(&mut self) {
        self.keys = Arc::default();
        self.key_head = 0;
        self.keys_dropped = 0;
    }

    /// Limit the queue of typed keys to `cap` keys (`None`: unbounded, the
    /// default). Keys already queued stay; the cap applies to keys typed from
    /// now on. Step-back may still put keys the program had read back in
    /// front of a full queue.
    pub fn set_key_queue_cap(&mut self, cap: Option<usize>) {
        self.key_cap = cap;
    }

    /// The key queue cap (`None`: unbounded).
    pub fn key_queue_cap(&self) -> Option<usize> {
        self.key_cap
    }

    /// Keys lost because the queue was full (see [`Devices::set_key_queue_cap`]),
    /// since the devices were reset or [`Devices::clear_queued_keys`].
    pub fn dropped_keys(&self) -> u64 {
        self.keys_dropped
    }

    /// Everything the program has written to the display (at most
    /// [`DISPLAY_LIMIT`] bytes; older text is discarded).
    pub fn display_text(&self) -> &str {
        &self.display
    }

    /// Clear the display output.
    pub fn clear_display(&mut self) {
        self.display = Arc::default();
    }

    /// Start (`true`) or stop recording every character the program writes to
    /// the display, for a front end that shows it elsewhere as it appears (the
    /// CLI copies it to standard output). Take the characters with
    /// [`Devices::take_output`] regularly. The record is output, not device
    /// state: stepping back does not remove characters from it, and resetting
    /// the devices (load/reset) turns capturing off.
    pub fn capture_output(&mut self, on: bool) {
        if !on {
            self.output = None;
        } else if self.output.is_none() {
            self.output = Some(Vec::new());
        }
    }

    /// The characters written to the display since the last call (Latin-1
    /// bytes, oldest first, form feeds included) while capturing; empty when
    /// not capturing.
    pub fn take_output(&mut self) -> Vec<u8> {
        self.output.as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Whether captured display characters are waiting to be taken.
    pub fn has_output(&self) -> bool {
        self.output.as_ref().is_some_and(|o| !o.is_empty())
    }

    /// Receiver control bit 0: a key is waiting in the receiver data register.
    pub fn receiver_ready(&self) -> bool {
        self.rx_ready
    }

    /// Receiver control bit 1: keyboard interrupts are enabled.
    pub fn receiver_interrupt_enabled(&self) -> bool {
        self.rx_ie
    }

    /// The key in the receiver data register (the last one delivered).
    pub fn receiver_data(&self) -> u8 {
        self.rx_data
    }

    /// Transmitter control bit 0: the display can accept a character.
    pub fn transmitter_ready(&self) -> bool {
        self.tx_busy == 0
    }

    /// Transmitter control bit 1: display interrupts are enabled.
    pub fn transmitter_interrupt_enabled(&self) -> bool {
        self.tx_ie
    }

    /// Ticks until the transmitter is ready again (0 when ready).
    pub fn transmitter_busy_ticks(&self) -> u8 {
        self.tx_busy
    }

    /// Whether the display interrupt line (Cause bit 9) is currently raised.
    pub fn display_interrupt_pending(&self) -> bool {
        self.display_irq
    }

    fn has_queued_keys(&self) -> bool {
        self.key_head < self.keys.len()
    }

    /// Show one byte on the display (Latin-1, as MARS's `(char) byte`). With
    /// an undo record, appending only notes the old length; a form feed or a
    /// trim moves the old buffer into the record instead of copying it.
    fn display_byte(&mut self, byte: u8, undo: Option<&mut DeviceUndo>) {
        if let Some(out) = self.output.as_mut() {
            out.push(byte);
        }
        let len = self.display.len();
        let mut undo = undo.map(|u| u.display.get_or_insert(DisplayUndo { len, replaced: None }));
        if byte == FORM_FEED {
            let old = std::mem::take(&mut self.display);
            if let Some(u) = undo.as_mut()
                && u.replaced.is_none()
            {
                u.replaced = Some(old);
            }
            return;
        }
        let text = Arc::make_mut(&mut self.display);
        text.push(char::from(byte));
        if text.len() <= DISPLAY_LIMIT {
            return;
        }
        let mut cut = text.len() - DISPLAY_KEEP;
        while !text.is_char_boundary(cut) {
            cut += 1;
        }
        // Prefer to start the kept text at the beginning of a line.
        if let Some(nl) = text[cut..].bytes().take(1024).position(|b| b == b'\n') {
            cut += nl + 1;
        }
        match undo {
            Some(u) if u.replaced.is_none() => {
                let kept = Arc::new(text[cut..].to_string());
                u.replaced = Some(std::mem::replace(&mut self.display, kept));
            }
            _ => {
                text.drain(..cut);
            }
        }
    }
}

#[inline]
fn control_word(ready: bool, interrupt_enable: bool) -> u32 {
    (if ready { READY_BIT } else { 0 }) | (if interrupt_enable { INTERRUPT_ENABLE_BIT } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticks(d: &mut Devices, n: usize) {
        for _ in 0..n {
            d.tick();
        }
    }

    #[test]
    fn power_on_state() {
        let d = Devices::default();
        assert_eq!(d.peek(RECEIVER_CONTROL), 0);
        assert_eq!(d.peek(RECEIVER_DATA), 0);
        assert_eq!(d.peek(TRANSMITTER_CONTROL), READY_BIT, "the display starts ready");
        assert_eq!(d.interrupt_lines(), 0);
        assert!(!d.needs_tick());
        assert_eq!(d.pending_keys(), 0);
        assert_eq!(d.display_text(), "");
    }

    #[test]
    fn address_range() {
        assert!(Devices::contains(0xffff_0000));
        assert!(Devices::contains(0xffff_000f));
        assert!(!Devices::contains(0xffff_0010));
        assert!(!Devices::contains(0xfffe_ffff));
        assert_eq!(Devices::default().peek(0xffff_0010), 0);
    }

    #[test]
    fn keys_queue_and_reach_the_receiver_on_tick() {
        let mut d = Devices::default();
        d.push_key(b'a');
        d.push_key(b'b');
        assert_eq!(d.pending_keys(), 2);
        assert!(!d.receiver_ready(), "keys arrive on a tick, not immediately");
        assert!(d.needs_tick());
        d.tick();
        assert_eq!(d.peek(RECEIVER_CONTROL) & READY_BIT, READY_BIT);
        assert_eq!(d.peek(RECEIVER_DATA), b'a' as u32);
        assert_eq!(d.pending_keys(), 2);
        // While the receiver is full, ticks do not overwrite the key.
        assert!(!d.needs_tick());
        ticks(&mut d, 3);
        assert_eq!(d.peek(RECEIVER_DATA), b'a' as u32);
        // Reading the data consumes the key and clears ready.
        assert_eq!(d.read(RECEIVER_DATA), b'a' as u32);
        assert_eq!(d.peek(RECEIVER_CONTROL) & READY_BIT, 0);
        assert_eq!(d.pending_keys(), 1);
        d.tick();
        assert_eq!(d.read(RECEIVER_DATA), b'b' as u32);
        assert_eq!(d.pending_keys(), 0);
        assert!(!d.needs_tick());
        // The data register keeps the last key after it has been read.
        assert_eq!(d.peek(RECEIVER_DATA), b'b' as u32);
    }

    #[test]
    fn reading_control_has_no_side_effects() {
        let mut d = Devices::default();
        d.push_key(b'x');
        d.tick();
        assert_eq!(d.read(RECEIVER_CONTROL), READY_BIT);
        assert_eq!(d.read(RECEIVER_CONTROL), READY_BIT);
        assert!(d.receiver_ready());
    }

    #[test]
    fn ready_bits_are_read_only() {
        let mut d = Devices::default();
        d.write(RECEIVER_CONTROL, READY_BIT);
        assert!(!d.receiver_ready());
        d.write(RECEIVER_CONTROL, 0xffff_ffff);
        assert_eq!(d.peek(RECEIVER_CONTROL), INTERRUPT_ENABLE_BIT);
        d.write(RECEIVER_DATA, 0x41);
        assert_eq!(d.peek(RECEIVER_DATA), 0, "receiver data is read-only");
        d.write(TRANSMITTER_CONTROL, 0);
        assert_eq!(d.peek(TRANSMITTER_CONTROL), READY_BIT, "cannot clear ready by writing");
        d.write(TRANSMITTER_CONTROL, INTERRUPT_ENABLE_BIT);
        assert_eq!(d.peek(TRANSMITTER_CONTROL), READY_BIT | INTERRUPT_ENABLE_BIT);
    }

    #[test]
    fn transmitter_delay() {
        let mut d = Devices::default();
        d.write(TRANSMITTER_DATA, b'H' as u32);
        assert_eq!(d.display_text(), "H");
        assert_eq!(d.peek(TRANSMITTER_DATA), b'H' as u32);
        assert!(!d.transmitter_ready());
        assert_eq!(d.peek(TRANSMITTER_CONTROL) & READY_BIT, 0);
        for i in 1..TRANSMIT_DELAY {
            assert!(d.needs_tick());
            d.tick();
            assert!(!d.transmitter_ready(), "still busy after {i} ticks");
        }
        d.tick();
        assert!(d.transmitter_ready(), "ready after {TRANSMIT_DELAY} ticks");
        assert_eq!(d.peek(TRANSMITTER_CONTROL), READY_BIT);
        assert!(!d.needs_tick());
    }

    #[test]
    fn writing_while_busy_restarts_the_delay() {
        let mut d = Devices::default();
        d.write(TRANSMITTER_DATA, b'a' as u32);
        ticks(&mut d, 3);
        d.write(TRANSMITTER_DATA, b'b' as u32);
        assert_eq!(d.display_text(), "ab");
        ticks(&mut d, (TRANSMIT_DELAY - 1) as usize);
        assert!(!d.transmitter_ready());
        d.tick();
        assert!(d.transmitter_ready());
    }

    #[test]
    fn form_feed_clears_the_display() {
        let mut d = Devices::default();
        for &b in b"Hello" {
            d.write(TRANSMITTER_DATA, b as u32);
        }
        assert_eq!(d.display_text(), "Hello");
        d.write(TRANSMITTER_DATA, FORM_FEED as u32);
        assert_eq!(d.display_text(), "");
        d.write(TRANSMITTER_DATA, 0x100 | b'Z' as u32);
        assert_eq!(d.display_text(), "Z", "only the low byte is displayed");
        d.write(TRANSMITTER_DATA, 0xE9);
        assert_eq!(d.display_text(), "Zé", "bytes above 0x7f are Latin-1");
        d.clear_display();
        assert_eq!(d.display_text(), "");
    }

    #[test]
    fn keyboard_interrupt_line() {
        let mut d = Devices::default();
        d.push_key(b'q');
        d.tick();
        assert_eq!(d.interrupt_lines(), 0, "interrupts disabled");
        d.write(RECEIVER_CONTROL, INTERRUPT_ENABLE_BIT);
        assert_eq!(d.interrupt_lines(), IP_KEYBOARD);
        assert_eq!(d.interrupt_lines(), 1 << 8);
        d.read(RECEIVER_DATA);
        assert_eq!(d.interrupt_lines(), 0, "reading the key lowers the line");
        d.push_key(b'r');
        d.tick();
        assert_eq!(d.interrupt_lines(), IP_KEYBOARD);
        d.write(RECEIVER_CONTROL, 0);
        assert_eq!(d.interrupt_lines(), 0);
    }

    #[test]
    fn display_interrupt_pending_flag() {
        let mut d = Devices::default();
        d.write(TRANSMITTER_CONTROL, INTERRUPT_ENABLE_BIT);
        assert_eq!(d.interrupt_lines(), 0, "enabling while already ready raises nothing");
        d.write(TRANSMITTER_DATA, b'a' as u32);
        ticks(&mut d, (TRANSMIT_DELAY - 1) as usize);
        assert_eq!(d.interrupt_lines(), 0);
        d.tick();
        assert_eq!(d.interrupt_lines(), IP_DISPLAY);
        assert_eq!(d.interrupt_lines(), 1 << 9);
        assert!(d.display_interrupt_pending());
        // Stays raised (reads do not clear it) ...
        ticks(&mut d, 10);
        d.read(TRANSMITTER_CONTROL);
        assert_eq!(d.interrupt_lines(), IP_DISPLAY);
        // ... until the program writes the data register ...
        d.write(TRANSMITTER_DATA, b'b' as u32);
        assert_eq!(d.interrupt_lines(), 0);
        ticks(&mut d, TRANSMIT_DELAY as usize);
        assert_eq!(d.interrupt_lines(), IP_DISPLAY);
        // ... or the control register (even keeping interrupts enabled).
        d.write(TRANSMITTER_CONTROL, INTERRUPT_ENABLE_BIT);
        assert_eq!(d.interrupt_lines(), 0);
        assert!(!d.display_interrupt_pending());
    }

    #[test]
    fn display_interrupt_needs_enable_when_becoming_ready() {
        let mut d = Devices::default();
        d.write(TRANSMITTER_DATA, b'a' as u32);
        ticks(&mut d, TRANSMIT_DELAY as usize);
        assert_eq!(d.interrupt_lines(), 0, "interrupts were disabled when it became ready");
        // Enabling afterwards does not raise the line retroactively.
        d.write(TRANSMITTER_CONTROL, INTERRUPT_ENABLE_BIT);
        assert_eq!(d.interrupt_lines(), 0);
        // Enabling while busy does.
        d.write(TRANSMITTER_DATA, b'b' as u32);
        ticks(&mut d, TRANSMIT_DELAY as usize);
        assert_eq!(d.interrupt_lines(), IP_DISPLAY);
    }

    #[test]
    fn both_interrupt_lines() {
        let mut d = Devices::default();
        d.write(RECEIVER_CONTROL, INTERRUPT_ENABLE_BIT);
        d.write(TRANSMITTER_CONTROL, INTERRUPT_ENABLE_BIT);
        d.write(TRANSMITTER_DATA, b'.' as u32);
        d.push_key(b'k');
        ticks(&mut d, TRANSMIT_DELAY as usize);
        assert_eq!(d.interrupt_lines(), IP_KEYBOARD | IP_DISPLAY);
    }

    #[test]
    fn clones_are_independent_snapshots() {
        let mut d = Devices::default();
        d.push_key(b'1');
        d.push_key(b'2');
        d.write(TRANSMITTER_DATA, b'A' as u32);
        let snapshot = d.clone();
        assert_eq!(snapshot, d);
        d.tick();
        d.read(RECEIVER_DATA);
        d.write(TRANSMITTER_DATA, b'B' as u32);
        d.push_key(b'3');
        d.write(TRANSMITTER_DATA, FORM_FEED as u32);
        assert_ne!(snapshot, d);
        // The snapshot is unaffected by everything that happened since.
        assert_eq!(snapshot.display_text(), "A");
        assert_eq!(snapshot.queued_keys(), b"12");
        assert_eq!(d.queued_keys(), b"23");
        d = snapshot.clone();
        assert_eq!(d, snapshot);
        d.tick();
        assert_eq!(d.read(RECEIVER_DATA), b'1' as u32);
    }

    #[test]
    fn equality_ignores_queue_storage() {
        let mut a = Devices::default();
        a.push_key(b'x');
        a.push_key(b'y');
        a.tick();
        let mut b = Devices::default();
        b.push_key(b'y');
        b.rx_ready = true;
        b.rx_data = b'x';
        assert_eq!(a, b);
    }

    #[test]
    fn key_queue_cap_drops_and_counts_extra_keys() {
        let mut d = Devices::default();
        assert_eq!(d.key_queue_cap(), None);
        d.set_key_queue_cap(Some(Devices::KEY_QUEUE_CAP));
        for i in 0..18u8 {
            d.push_key(i);
        }
        assert_eq!(d.queued_keys(), &(0..16).collect::<Vec<u8>>()[..]);
        assert_eq!(d.dropped_keys(), 2);
        let copy = d.clone();
        assert_eq!(copy.dropped_keys(), 2);
        assert_eq!(copy, Devices { keys_dropped: 0, key_cap: None, ..copy.clone() }, "not device state");
        ticks(&mut d, 1);
        d.push_key(16);
        assert_eq!((d.pending_keys(), d.dropped_keys()), (17, 2), "the receiver does not count against the cap");
        d.clear_queued_keys();
        assert_eq!((d.pending_keys(), d.dropped_keys()), (1, 0));
        d.set_key_queue_cap(None);
        for i in 0..40u8 {
            d.push_key(i);
        }
        assert_eq!((d.queued_keys().len(), d.dropped_keys()), (40, 0));
    }

    #[test]
    fn clear_queued_keys() {
        let mut d = Devices::default();
        d.push_key(b'a');
        d.push_key(b'b');
        d.tick();
        d.clear_queued_keys();
        assert_eq!(d.pending_keys(), 1, "the key already in the receiver stays");
        assert!(!d.needs_tick());
    }

    #[test]
    fn through_checked_memory_accesses_with_undo() {
        use crate::memory::Memory;
        let mut mem = Memory::new();
        mem.devices.push_key(b'k');
        mem.begin_log();
        mem.tick_devices();
        let tick = mem.end_log();
        assert!(tick.devices.is_some(), "the tick was journaled");
        assert_eq!(mem.peek_u32(RECEIVER_CONTROL), READY_BIT);
        assert_eq!(mem.load_u8(RECEIVER_CONTROL).unwrap(), READY_BIT as u8);

        // One "instruction": lw from receiver data, then sb to transmitter data.
        mem.begin_log();
        assert_eq!(mem.load_u32(RECEIVER_DATA).unwrap(), b'k' as u32);
        mem.store_u8(TRANSMITTER_DATA, b'!').unwrap();
        let step = mem.end_log();
        assert_eq!(mem.devices.display_text(), "!");
        assert!(!mem.devices.receiver_ready());
        assert_eq!(mem.peek_u32(TRANSMITTER_CONTROL), 0, "busy");

        // Undo restores the key and removes the character.
        mem.rollback(step);
        assert_eq!(mem.devices.display_text(), "");
        assert!(mem.devices.receiver_ready());
        assert!(mem.devices.transmitter_ready());
        mem.rollback(tick);
        assert_eq!(mem.devices.pending_keys(), 1);
        assert!(!mem.devices.receiver_ready());

        // Byte stores to a control register set the interrupt enable.
        mem.store_u8(RECEIVER_CONTROL, INTERRUPT_ENABLE_BIT as u8).unwrap();
        assert!(mem.devices.receiver_interrupt_enabled());
        mem.store_u32(TRANSMITTER_CONTROL, INTERRUPT_ENABLE_BIT).unwrap();
        assert_eq!(mem.peek_u32(TRANSMITTER_CONTROL), READY_BIT | INTERRUPT_ENABLE_BIT);
        // Whole-word stores to the transmitter print the low byte.
        mem.store_u32(TRANSMITTER_DATA, 0x0000_0041).unwrap();
        assert_eq!(mem.devices.display_text(), "A");
    }

    #[test]
    fn only_accesses_to_byte_0_of_a_data_register_have_side_effects() {
        use crate::memory::Memory;
        let mut mem = Memory::new();
        mem.store_u32(TRANSMITTER_DATA, b'A' as u32).unwrap();
        ticks(&mut mem.devices, TRANSMIT_DELAY as usize);
        // Stores to bytes 1-3 of the transmitter data register update the
        // register but transmit nothing (as in MARS, which reacts to
        // 0xffff000c only).
        mem.store_u8(TRANSMITTER_DATA + 1, b'B').unwrap();
        mem.store_u16(TRANSMITTER_DATA + 2, 0x4443).unwrap();
        mem.store_u8(TRANSMITTER_DATA + 3, b'E').unwrap();
        assert_eq!(mem.devices.display_text(), "A");
        assert!(mem.devices.transmitter_ready(), "the transmitter did not start");
        assert_eq!(mem.peek_u32(TRANSMITTER_DATA), 0x4543_4241);
        // A store that covers byte 0 transmits its low byte.
        mem.store_u8(TRANSMITTER_DATA, b'F').unwrap();
        assert_eq!(mem.devices.display_text(), "AF");
        mem.store_u16(TRANSMITTER_DATA, 0x4847).unwrap();
        assert_eq!(mem.devices.display_text(), "AFG");
        assert_eq!(mem.peek_u32(TRANSMITTER_DATA), 0x4543_4847);

        // Reading bytes 1-3 of the receiver data register does not consume the key.
        mem.devices.push_key(b'k');
        mem.tick_devices();
        assert_eq!(mem.load_u8(RECEIVER_DATA + 1).unwrap(), 0);
        assert_eq!(mem.load_u16(RECEIVER_DATA + 2).unwrap(), 0);
        assert!(mem.devices.receiver_ready());
        assert_eq!(mem.load_u8(RECEIVER_DATA).unwrap(), b'k');
        assert!(!mem.devices.receiver_ready(), "reading byte 0 does");
    }

    /// Run one journaled "step" that writes `bytes` to the transmitter.
    fn transmit_step(mem: &mut crate::memory::Memory, bytes: &[u8]) -> crate::memory::MemUndo {
        mem.begin_log();
        for &b in bytes {
            mem.store_u8(TRANSMITTER_DATA, b).unwrap();
        }
        mem.end_log()
    }

    #[test]
    fn undo_records_do_not_copy_the_display_text() {
        use crate::memory::Memory;
        let mut mem = Memory::new();
        for i in 0..40_000u32 {
            mem.devices.write(TRANSMITTER_DATA, b'a' as u32 + i % 26);
        }
        let before = mem.devices.display_text().to_string();
        let buffer = Arc::as_ptr(&mem.devices.display);
        let undo = transmit_step(&mut mem, b"xy");
        assert!(undo.devices.is_some());
        assert_eq!(Arc::strong_count(&mem.devices.display), 1, "the undo record does not hold the text");
        assert_eq!(Arc::as_ptr(&mem.devices.display), buffer, "appending did not copy the text");
        assert_eq!(mem.devices.display_text().len(), before.len() + 2);
        mem.rollback(undo);
        assert_eq!(mem.devices.display_text(), before);
        assert_eq!(Arc::as_ptr(&mem.devices.display), buffer);
    }

    #[test]
    fn undo_restores_the_display_after_form_feeds_and_trimming() {
        use crate::memory::Memory;
        let mut mem = Memory::new();
        let undo1 = transmit_step(&mut mem, b"Hello");
        let undo2 = transmit_step(&mut mem, b"!\x0cBye");
        assert_eq!(mem.devices.display_text(), "Bye");
        let undo3 = transmit_step(&mut mem, b"\x0c");
        assert_eq!(mem.devices.display_text(), "");
        mem.rollback(undo3);
        assert_eq!(mem.devices.display_text(), "Bye");
        mem.rollback(undo2);
        assert_eq!(mem.devices.display_text(), "Hello");
        mem.rollback(undo1);
        assert_eq!(mem.devices.display_text(), "");

        // Steps that push the text past the limit (so the oldest text is
        // dropped) are undone exactly as well.
        let mut texts = vec![String::new()];
        let mut undos = Vec::new();
        for i in 0..DISPLAY_LIMIT / 500 + 40 {
            let line: Vec<u8> = (0..600).map(|j| if j == 599 { b'\n' } else { b'a' + ((i + j) % 26) as u8 }).collect();
            undos.push(transmit_step(&mut mem, &line));
            assert!(mem.devices.display_text().len() <= DISPLAY_LIMIT);
            texts.push(mem.devices.display_text().to_string());
        }
        assert!(texts.windows(2).any(|w| w[1].len() < w[0].len()), "the text was trimmed");
        while let Some(undo) = undos.pop() {
            texts.pop();
            mem.rollback(undo);
            assert_eq!(Some(mem.devices.display_text()), texts.last().map(String::as_str));
        }
    }

    #[test]
    fn captured_output_streams_every_character_in_order() {
        use crate::memory::Memory;
        let mut mem = Memory::new();
        mem.store_u8(TRANSMITTER_DATA, b'a').unwrap();
        assert!(mem.devices.take_output().is_empty(), "nothing is captured until asked");
        mem.devices.capture_output(true);
        let undo = transmit_step(&mut mem, b"Hi\x0c\xe9");
        // Bytes 1-3 transmit nothing (DESIGN 6.1), so they are not captured either.
        mem.store_u8(TRANSMITTER_DATA + 1, b'X').unwrap();
        assert!(mem.devices.has_output());
        assert_eq!(mem.devices.take_output(), b"Hi\x0c\xe9", "form feeds included, as written");
        assert!(!mem.devices.has_output() && mem.devices.take_output().is_empty());
        assert_eq!(mem.devices.display_text(), "é");
        // Undo restores the display but not what was already streamed.
        mem.rollback(undo);
        assert_eq!(mem.devices.display_text(), "a");
        assert!(mem.devices.take_output().is_empty());
        // Capturing does not affect device equality, and can be switched off.
        let mut plain = mem.devices.clone();
        plain.capture_output(false);
        assert_eq!(plain, mem.devices);
        mem.devices.capture_output(false);
        mem.store_u8(TRANSMITTER_DATA, b'z').unwrap();
        assert!(!mem.devices.has_output());
        // Resetting the devices (as loading a program does) stops capturing.
        mem.devices.capture_output(true);
        mem.clear();
        mem.store_u8(TRANSMITTER_DATA, b'q').unwrap();
        assert!(mem.devices.take_output().is_empty());
    }

    #[test]
    fn display_is_bounded() {
        let byte = |i: usize| if i % 80 == 79 { b'\n' } else { b'a' + (i % 26) as u8 };
        let mut d = Devices::default();
        let n = DISPLAY_LIMIT + 10;
        for i in 0..n {
            d.write(TRANSMITTER_DATA, byte(i) as u32);
        }
        let text = d.display_text();
        assert!(text.len() <= DISPLAY_LIMIT);
        assert!(text.len() >= DISPLAY_KEEP - 1024);
        let full: String = (0..n).map(|i| char::from(byte(i))).collect();
        assert!(full.ends_with(text), "the most recent text is kept, unchanged");
        let dropped = full.len() - text.len();
        assert_eq!(full.as_bytes()[dropped - 1], b'\n', "the kept text starts at a line");
    }
}
