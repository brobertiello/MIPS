//! Sparse, paged, little-endian memory with MMIO dispatch and undo logging.
//!
//! * Checked accessors (`load_*` / `store_*`) enforce alignment, reject the
//!   reserved region below `.text`, protect the code segments unless
//!   self-modifying code is enabled, and route the keyboard/display MMIO
//!   registers to [`Devices`]. They are what the CPU and syscalls use.
//! * `peek_*` / `poke_*` are side-effect-free debug accessors for the GUI.
//! * Between [`Memory::begin_log`] and [`Memory::end_log`] every byte written
//!   is journaled (address + old value), so are the pages the step brought
//!   into existence, and the device state is saved ([`DeviceUndo`]) before
//!   its first mutation, so a step can be undone exactly. (Whether a page
//!   exists matters: with self-modifying code on, every word of a mapped page
//!   is executable.)

use crate::exceptions::ExceptionCause;
use crate::layout::{Segment, TEXT_BASE};
use crate::mmio::{DeviceUndo, Devices};
use std::collections::HashMap;
use std::collections::hash_map::Entry;

pub const PAGE_BITS: u32 = 12;
pub const PAGE_SIZE: usize = 1 << PAGE_BITS;
const PAGE_MASK: u32 = (PAGE_SIZE as u32) - 1;

/// Why a checked memory access failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemFault {
    /// Address not a multiple of the access size.
    Misaligned,
    /// Address in the reserved region below the text segment.
    Reserved,
    /// Store into `.text`/`.ktext` while self-modifying code is disabled.
    ReadOnlyText,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemError {
    pub fault: MemFault,
    pub addr: u32,
    pub store: bool,
}

impl MemError {
    /// The exception this fault raises (AdEL or AdES).
    pub fn cause(&self) -> ExceptionCause {
        if self.store { ExceptionCause::AddressStore } else { ExceptionCause::AddressLoad }
    }

    /// The message for a word access (or a byte access, which is never
    /// misaligned), worded as in MARS, e.g. "fetch address not aligned on
    /// word boundary 0x10010002". Use [`MemError::message_for_size`] for
    /// halfword and doubleword accesses.
    pub fn message(&self) -> String {
        self.message_for_size(4)
    }

    /// The message for an access of `size` bytes (1, 2, 4 or 8), worded as in
    /// MARS: "fetch address not aligned on halfword boundary 0x…" (loads and
    /// instruction fetches) or "store address not aligned on … boundary 0x…",
    /// "address out of range 0x…" below the text segment, and "store to text
    /// segment address 0x… is not allowed (turn on self-modifying code)".
    pub fn message_for_size(&self, size: u32) -> String {
        let a = self.addr;
        match self.fault {
            MemFault::Misaligned => {
                let kind = if self.store { "store" } else { "fetch" };
                let unit = match size {
                    2 => "halfword",
                    8 => "doubleword",
                    _ => "word",
                };
                format!("{kind} address not aligned on {unit} boundary 0x{a:08x}")
            }
            MemFault::Reserved => format!("address out of range 0x{a:08x}"),
            MemFault::ReadOnlyText => {
                format!("store to text segment address 0x{a:08x} is not allowed (turn on self-modifying code)")
            }
        }
    }
}

type Page = Box<[u8; PAGE_SIZE]>;

/// Undo information for one step's memory effects.
#[derive(Clone, Debug, Default)]
pub struct MemUndo {
    /// `(address, previous byte)` in write order.
    pub bytes: Vec<(u32, u8)>,
    /// Device state before its first mutation during the step.
    pub devices: Option<Box<DeviceUndo>>,
    /// Page numbers (`addr >> PAGE_BITS`) of the pages the step created by
    /// writing to them; undoing the step removes them again. Rare (a page's
    /// first write only), so it is boxed to keep undo records small.
    pub new_pages: Option<Box<[u32]>>,
}

impl MemUndo {
    pub fn is_empty(&self) -> bool {
        self.bytes.is_empty() && self.devices.is_none() && self.new_pages.is_none()
    }
}

#[derive(Clone)]
pub struct Memory {
    pages: HashMap<u32, Page>,
    /// Memory-mapped keyboard & display.
    pub devices: Devices,
    /// Permit stores into code segments.
    pub allow_text_write: bool,
    logging: bool,
    log: MemUndo,
    /// Pages created while logging (moved into [`MemUndo::new_pages`] by `end_log`).
    log_pages: Vec<u32>,
    generation: u64,
}

impl Default for Memory {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Memory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Memory").field("pages", &self.pages.len()).field("generation", &self.generation).finish()
    }
}

impl Memory {
    pub fn new() -> Self {
        Self {
            pages: HashMap::new(),
            devices: Devices::default(),
            allow_text_write: false,
            logging: false,
            log: MemUndo::default(),
            log_pages: Vec::new(),
            generation: 0,
        }
    }

    /// Erase all memory and reset the devices.
    pub fn clear(&mut self) {
        self.pages.clear();
        self.devices = Devices::default();
        self.log = MemUndo::default();
        self.log_pages.clear();
        self.logging = false;
        self.generation += 1;
    }

    /// Incremented by every write; lets views cache rendered memory.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    // ---------------------------------------------------------------- raw

    #[inline]
    fn raw_read(&self, addr: u32) -> u8 {
        match self.pages.get(&(addr >> PAGE_BITS)) {
            Some(p) => p[(addr & PAGE_MASK) as usize],
            None => 0,
        }
    }

    /// The page containing `addr`, created (zero-filled) if needed. A page
    /// created while logging is journaled, so undo can remove it again.
    #[inline]
    fn page_mut(&mut self, addr: u32) -> &mut Page {
        let key = addr >> PAGE_BITS;
        match self.pages.entry(key) {
            Entry::Occupied(e) => e.into_mut(),
            Entry::Vacant(e) => {
                if self.logging {
                    self.log_pages.push(key);
                }
                e.insert(Box::new([0u8; PAGE_SIZE]))
            }
        }
    }

    #[inline]
    fn raw_write(&mut self, addr: u32, v: u8) {
        self.page_mut(addr)[(addr & PAGE_MASK) as usize] = v;
    }

    #[inline]
    fn logged_write(&mut self, addr: u32, v: u8) {
        if self.logging {
            let old = self.raw_read(addr);
            self.log.bytes.push((addr, old));
        }
        self.raw_write(addr, v);
    }

    fn snapshot_devices(&mut self) {
        if self.logging && self.log.devices.is_none() {
            self.log.devices = Some(Box::new(self.devices.undo_point()));
        }
    }

    /// Record the current device state for undo before mutating
    /// [`Memory::devices`] directly during a step.
    pub fn note_device_change(&mut self) {
        self.snapshot_devices();
    }

    // ---------------------------------------------------------------- undo log

    /// Start journaling writes for one step.
    pub fn begin_log(&mut self) {
        self.log.bytes.clear();
        self.log.devices = None;
        self.log_pages.clear();
        self.logging = true;
    }

    /// Stop journaling and return what the step changed.
    pub fn end_log(&mut self) -> MemUndo {
        self.logging = false;
        let devices = self.log.devices.take();
        // A step that wrote no bytes leaves the (empty) journal buffer here
        // for the next step instead of carrying its allocation away.
        let bytes = if self.log.bytes.is_empty() { Vec::new() } else { std::mem::take(&mut self.log.bytes) };
        let new_pages = (!self.log_pages.is_empty()).then(|| self.log_pages.drain(..).collect());
        MemUndo { bytes, devices, new_pages }
    }

    /// Give back the journal of a step that no longer needs undoing (e.g. one
    /// dropped from a full history), so the next step that writes memory
    /// reuses its allocation instead of allocating a new one. Only small
    /// buffers are kept, so one large write cannot pin a large allocation.
    #[inline]
    pub fn recycle_log(&mut self, undo: MemUndo) {
        const MAX_RECYCLED: usize = 64;
        let bytes = undo.bytes;
        if !self.logging && self.log.bytes.capacity() == 0 && bytes.capacity() <= MAX_RECYCLED {
            let mut bytes = bytes;
            bytes.clear();
            self.log.bytes = bytes;
        }
    }

    /// Undo a step's memory effects: restore the overwritten bytes, remove
    /// the pages the step created (so the set of mapped pages is as before
    /// the step, which decides what is executable with self-modifying code
    /// on) and restore the devices. A created page that holds non-zero bytes
    /// again (a debugger edit made since) is kept, so no edit is lost.
    pub fn rollback(&mut self, undo: MemUndo) {
        for &(addr, old) in undo.bytes.iter().rev() {
            self.raw_write(addr, old);
        }
        for key in undo.new_pages.iter().flatten() {
            if self.pages.get(key).is_some_and(|p| p.iter().all(|&b| b == 0)) {
                self.pages.remove(key);
            }
        }
        if let Some(d) = undo.devices {
            self.devices.restore(*d);
        }
        self.generation += 1;
    }

    // ---------------------------------------------------------------- checked

    fn check(&self, addr: u32, size: u32, store: bool) -> Result<(), MemError> {
        if !addr.is_multiple_of(size) {
            return Err(MemError { fault: MemFault::Misaligned, addr, store });
        }
        if addr < TEXT_BASE {
            return Err(MemError { fault: MemFault::Reserved, addr, store });
        }
        if store && !self.allow_text_write && Segment::of(addr).is_code() {
            return Err(MemError { fault: MemFault::ReadOnlyText, addr, store });
        }
        Ok(())
    }

    /// Only an access that includes byte 0 of a register counts as an access
    /// to the register (MARS reacts to the register's own address only), so
    /// reading bytes 1-3 of the receiver data register leaves the key there.
    fn device_read(&mut self, addr: u32, size: u32) -> u32 {
        let word = if addr & 3 == 0 {
            self.snapshot_devices();
            self.devices.read(addr)
        } else {
            self.devices.peek(addr & !3)
        };
        let shift = (addr & 3) * 8;
        match size {
            1 => (word >> shift) & 0xFF,
            2 => (word >> shift) & 0xFFFF,
            _ => word,
        }
    }

    fn device_write(&mut self, addr: u32, size: u32, value: u32) {
        self.snapshot_devices();
        let word_addr = addr & !3;
        let merged = match size {
            4 => value,
            _ => {
                let shift = (addr & 3) * 8;
                let mask = if size == 1 { 0xFFu32 } else { 0xFFFF } << shift;
                (self.devices.peek(word_addr) & !mask) | ((value << shift) & mask)
            }
        };
        if addr & 3 == 0 {
            self.devices.write_journaled(word_addr, merged, self.log.devices.as_deref_mut());
        } else {
            // sb/sh to bytes 1-3: no side effects (see `device_read`).
            self.devices.write_upper_bytes(word_addr, merged);
        }
        self.generation += 1;
    }

    pub fn load_u8(&mut self, addr: u32) -> Result<u8, MemError> {
        self.check(addr, 1, false)?;
        if Devices::contains(addr) {
            return Ok(self.device_read(addr, 1) as u8);
        }
        Ok(self.raw_read(addr))
    }

    pub fn load_u16(&mut self, addr: u32) -> Result<u16, MemError> {
        self.check(addr, 2, false)?;
        if Devices::contains(addr) {
            return Ok(self.device_read(addr, 2) as u16);
        }
        Ok(u16::from_le_bytes([self.raw_read(addr), self.raw_read(addr + 1)]))
    }

    pub fn load_u32(&mut self, addr: u32) -> Result<u32, MemError> {
        self.check(addr, 4, false)?;
        if Devices::contains(addr) {
            return Ok(self.device_read(addr, 4));
        }
        Ok(self.raw_u32(addr))
    }

    /// Load the aligned word at `word_addr` for an instruction that uses only
    /// its bytes `first_byte..=3` (little-endian `lwr`, with `first_byte` =
    /// address & 3). Checked like [`Memory::load_u32`], but a device register
    /// only sees an access (with its side effects, such as consuming a key)
    /// when the bytes used include byte 0, as for byte and halfword loads.
    pub fn load_u32_from_byte(&mut self, word_addr: u32, first_byte: u32) -> Result<u32, MemError> {
        self.check(word_addr, 4, false)?;
        if Devices::contains(word_addr) {
            return Ok(if first_byte & 3 == 0 { self.device_read(word_addr, 4) } else { self.devices.peek(word_addr) });
        }
        Ok(self.raw_u32(word_addr))
    }

    pub fn store_u8(&mut self, addr: u32, v: u8) -> Result<(), MemError> {
        self.check(addr, 1, true)?;
        if Devices::contains(addr) {
            self.device_write(addr, 1, v as u32);
            return Ok(());
        }
        self.logged_write(addr, v);
        self.generation += 1;
        Ok(())
    }

    pub fn store_u16(&mut self, addr: u32, v: u16) -> Result<(), MemError> {
        self.check(addr, 2, true)?;
        if Devices::contains(addr) {
            self.device_write(addr, 2, v as u32);
            return Ok(());
        }
        let b = v.to_le_bytes();
        self.logged_write(addr, b[0]);
        self.logged_write(addr + 1, b[1]);
        self.generation += 1;
        Ok(())
    }

    pub fn store_u32(&mut self, addr: u32, v: u32) -> Result<(), MemError> {
        self.check(addr, 4, true)?;
        if Devices::contains(addr) {
            self.device_write(addr, 4, v);
            return Ok(());
        }
        // Aligned, so the word lies within one page: a single page lookup.
        let off = (addr & PAGE_MASK) as usize;
        let logging = self.logging;
        let page = self.page_mut(addr);
        let old = [page[off], page[off + 1], page[off + 2], page[off + 3]];
        page[off..off + 4].copy_from_slice(&v.to_le_bytes());
        if logging {
            for (i, b) in old.into_iter().enumerate() {
                self.log.bytes.push((addr + i as u32, b));
            }
        }
        self.generation += 1;
        Ok(())
    }

    /// Fetch an instruction word (alignment and range checked, never MMIO side effects).
    pub fn fetch(&self, addr: u32) -> Result<u32, MemError> {
        self.check(addr, 4, false)?;
        Ok(self.raw_u32(addr))
    }

    /// Read a NUL-terminated string (at most `max_len` bytes, terminator excluded).
    pub fn read_cstring(&mut self, addr: u32, max_len: usize) -> Result<Vec<u8>, MemError> {
        let mut out = Vec::new();
        let mut a = addr;
        while out.len() < max_len {
            let b = self.load_u8(a)?;
            if b == 0 {
                break;
            }
            out.push(b);
            a = a.wrapping_add(1);
        }
        Ok(out)
    }

    /// Read `len` bytes with checked byte loads.
    pub fn read_bytes(&mut self, addr: u32, len: usize) -> Result<Vec<u8>, MemError> {
        (0..len as u32).map(|i| self.load_u8(addr.wrapping_add(i))).collect()
    }

    /// Write bytes with checked (and journaled) byte stores.
    pub fn write_bytes(&mut self, addr: u32, bytes: &[u8]) -> Result<(), MemError> {
        for (i, &b) in bytes.iter().enumerate() {
            self.store_u8(addr.wrapping_add(i as u32), b)?;
        }
        Ok(())
    }

    // ---------------------------------------------------------------- loader / debug

    #[inline]
    fn raw_u32(&self, addr: u32) -> u32 {
        let off = (addr & PAGE_MASK) as usize;
        if off <= PAGE_SIZE - 4 {
            return match self.pages.get(&(addr >> PAGE_BITS)) {
                Some(p) => u32::from_le_bytes([p[off], p[off + 1], p[off + 2], p[off + 3]]),
                None => 0,
            };
        }
        u32::from_le_bytes([
            self.raw_read(addr),
            self.raw_read(addr.wrapping_add(1)),
            self.raw_read(addr.wrapping_add(2)),
            self.raw_read(addr.wrapping_add(3)),
        ])
    }

    /// Copy bytes into memory with no checks or journaling (program loading).
    pub fn load_image(&mut self, addr: u32, bytes: &[u8]) {
        for (i, &b) in bytes.iter().enumerate() {
            self.raw_write(addr.wrapping_add(i as u32), b);
        }
        self.generation += 1;
    }

    /// Read a byte without side effects (device registers show their current value).
    pub fn peek_u8(&self, addr: u32) -> u8 {
        if Devices::contains(addr) {
            return (self.devices.peek(addr & !3) >> ((addr & 3) * 8)) as u8;
        }
        self.raw_read(addr)
    }

    /// Read a little-endian halfword without side effects (no alignment needed).
    pub fn peek_u16(&self, addr: u32) -> u16 {
        u16::from_le_bytes([self.peek_u8(addr), self.peek_u8(addr.wrapping_add(1))])
    }

    /// Read a little-endian word without side effects (no alignment needed).
    pub fn peek_u32(&self, addr: u32) -> u32 {
        if !Devices::contains(addr) && !Devices::contains(addr.wrapping_add(3)) {
            return self.raw_u32(addr);
        }
        u32::from_le_bytes([
            self.peek_u8(addr),
            self.peek_u8(addr.wrapping_add(1)),
            self.peek_u8(addr.wrapping_add(2)),
            self.peek_u8(addr.wrapping_add(3)),
        ])
    }

    /// Fill `out` with consecutive little-endian words starting at `addr`,
    /// without side effects. Much faster than repeated [`Memory::peek_u32`]
    /// for large regions (one page lookup per 4 KiB). `addr` should be word-aligned.
    pub fn peek_words(&self, addr: u32, out: &mut [u32]) {
        let mut cached: Option<(u32, Option<&Page>)> = None;
        for (i, slot) in out.iter_mut().enumerate() {
            let a = addr.wrapping_add((i as u32) << 2);
            let off = (a & PAGE_MASK) as usize;
            if Devices::contains(a) || off > PAGE_SIZE - 4 {
                *slot = self.peek_u32(a);
                continue;
            }
            let key = a >> PAGE_BITS;
            let page = match cached {
                Some((k, p)) if k == key => p,
                _ => {
                    let p = self.pages.get(&key);
                    cached = Some((key, p));
                    p
                }
            };
            *slot = page.map_or(0, |p| u32::from_le_bytes([p[off], p[off + 1], p[off + 2], p[off + 3]]));
        }
    }

    /// Debug write of one byte (no checks, not undoable).
    pub fn poke_u8(&mut self, addr: u32, v: u8) {
        if Devices::contains(addr) {
            self.device_write(addr, 1, v as u32);
        } else {
            self.raw_write(addr, v);
            self.generation += 1;
        }
    }

    /// Debug write of one little-endian word (no checks, not undoable).
    pub fn poke_u32(&mut self, addr: u32, v: u32) {
        for (i, b) in v.to_le_bytes().into_iter().enumerate() {
            self.poke_u8(addr.wrapping_add(i as u32), b);
        }
    }

    /// Whether any byte of the page containing `addr` has ever been written.
    pub fn is_mapped(&self, addr: u32) -> bool {
        self.pages.contains_key(&(addr >> PAGE_BITS))
    }

    /// Base addresses of all allocated pages, ascending.
    pub fn page_bases(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.pages.keys().map(|k| k << PAGE_BITS).collect();
        v.sort_unstable();
        v
    }

    /// Advance device timers by one instruction (journaled when needed).
    pub fn tick_devices(&mut self) {
        if self.devices.needs_tick() {
            self.snapshot_devices();
            self.devices.tick();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::DATA_BASE;

    #[test]
    fn little_endian_words() {
        let mut m = Memory::new();
        m.store_u32(DATA_BASE, 0x1122_3344).unwrap();
        assert_eq!(m.load_u8(DATA_BASE).unwrap(), 0x44);
        assert_eq!(m.load_u16(DATA_BASE + 2).unwrap(), 0x1122);
        assert_eq!(m.peek_u32(DATA_BASE), 0x1122_3344);
    }

    #[test]
    fn faults() {
        let mut m = Memory::new();
        assert_eq!(m.load_u32(DATA_BASE + 1).unwrap_err().fault, MemFault::Misaligned);
        assert_eq!(m.load_u32(0x100).unwrap_err().fault, MemFault::Reserved);
        assert_eq!(m.store_u32(TEXT_BASE, 1).unwrap_err().fault, MemFault::ReadOnlyText);
        m.allow_text_write = true;
        assert!(m.store_u32(TEXT_BASE, 1).is_ok());
    }

    #[test]
    fn fault_messages_follow_mars() {
        let mut m = Memory::new();
        let message = |r: Result<(), MemError>| r.unwrap_err().message();
        assert_eq!(
            m.load_u32(DATA_BASE + 2).unwrap_err().message(),
            "fetch address not aligned on word boundary 0x10010002"
        );
        assert_eq!(
            m.load_u16(DATA_BASE + 1).unwrap_err().message_for_size(2),
            "fetch address not aligned on halfword boundary 0x10010001"
        );
        assert_eq!(message(m.store_u32(DATA_BASE + 2, 0)), "store address not aligned on word boundary 0x10010002");
        assert_eq!(
            m.store_u16(DATA_BASE + 3, 0).unwrap_err().message_for_size(2),
            "store address not aligned on halfword boundary 0x10010003"
        );
        assert_eq!(
            m.fetch(TEXT_BASE + 1).unwrap_err().message(),
            "fetch address not aligned on word boundary 0x00400001"
        );
        assert_eq!(m.load_u8(0).unwrap_err().message(), "address out of range 0x00000000");
        assert_eq!(message(m.store_u8(0x10, 0)), "address out of range 0x00000010");
        assert_eq!(
            message(m.store_u8(TEXT_BASE, 0)),
            "store to text segment address 0x00400000 is not allowed (turn on self-modifying code)"
        );
        let e = MemError { fault: MemFault::Misaligned, addr: DATA_BASE + 4, store: false };
        assert_eq!(e.message_for_size(8), "fetch address not aligned on doubleword boundary 0x10010004");
    }

    #[test]
    fn undo_restores_bytes() {
        let mut m = Memory::new();
        m.store_u32(DATA_BASE, 0xAAAA_AAAA).unwrap();
        m.begin_log();
        m.store_u32(DATA_BASE, 0x1234_5678).unwrap();
        m.store_u8(DATA_BASE, 0x99).unwrap();
        let undo = m.end_log();
        assert_eq!(undo.bytes.len(), 5);
        m.rollback(undo);
        assert_eq!(m.peek_u32(DATA_BASE), 0xAAAA_AAAA);
    }

    #[test]
    fn undo_removes_the_pages_a_step_created() {
        use crate::layout::HEAP_BASE;
        let page = |a: u32| a >> PAGE_BITS;
        let mut m = Memory::new();
        m.store_u32(DATA_BASE, 1).unwrap();
        m.begin_log();
        m.store_u8(DATA_BASE + 3, 9).unwrap(); // an existing page
        m.store_u32(HEAP_BASE, 7).unwrap(); // a new page ...
        m.store_u8(HEAP_BASE + 5, 1).unwrap(); // ... written again
        m.store_u16(HEAP_BASE + 2 * PAGE_SIZE as u32, 3).unwrap(); // another new page
        let undo = m.end_log();
        assert_eq!(undo.new_pages.as_deref(), Some(&[page(HEAP_BASE), page(HEAP_BASE) + 2][..]));
        assert!(!undo.is_empty());
        m.rollback(undo);
        assert_eq!(m.page_bases(), vec![DATA_BASE], "only the page that existed before is left");
        assert_eq!(m.peek_u32(DATA_BASE), 1);
        assert!(!m.is_mapped(HEAP_BASE));

        // A debugger edit made to a created page after the step keeps the
        // page (and the edit) when the step is undone.
        m.begin_log();
        m.store_u32(HEAP_BASE, 7).unwrap();
        let undo = m.end_log();
        m.poke_u8(HEAP_BASE + 100, 0x55);
        m.rollback(undo);
        assert_eq!((m.peek_u32(HEAP_BASE), m.peek_u8(HEAP_BASE + 100)), (0, 0x55));
        m.poke_u8(HEAP_BASE + 100, 0);

        // Writes outside a step (loading, debugger pokes) are not journaled,
        // and a step that creates no page records none.
        m.poke_u8(HEAP_BASE, 1);
        m.begin_log();
        m.store_u8(HEAP_BASE + 1, 2).unwrap();
        let undo = m.end_log();
        assert!(undo.new_pages.is_none());
        m.rollback(undo);
        assert!(m.is_mapped(HEAP_BASE));
        assert_eq!(m.peek_u16(HEAP_BASE), 1);
    }

    #[test]
    fn lwr_style_loads_touch_a_device_only_through_byte_0() {
        use crate::layout::{RECEIVER_CONTROL, RECEIVER_DATA};
        let mut m = Memory::new();
        m.devices.push_key(b'k');
        m.tick_devices();
        for first in 1..4 {
            assert_eq!(m.load_u32_from_byte(RECEIVER_DATA, first).unwrap(), b'k' as u32);
            assert!(m.devices.receiver_ready(), "bytes {first}..=3 leave the key");
        }
        assert_eq!(m.load_u32_from_byte(RECEIVER_CONTROL, 2).unwrap(), 1);
        assert_eq!(m.load_u32_from_byte(RECEIVER_DATA, 0).unwrap(), b'k' as u32);
        assert!(!m.devices.receiver_ready(), "byte 0 consumes it");
        // Ordinary memory and the usual checks.
        m.store_u32(DATA_BASE, 0x1122_3344).unwrap();
        assert_eq!(m.load_u32_from_byte(DATA_BASE, 3).unwrap(), 0x1122_3344);
        assert_eq!(m.load_u32_from_byte(DATA_BASE + 2, 2).unwrap_err().fault, MemFault::Misaligned);
        assert_eq!(m.load_u32_from_byte(0, 1).unwrap_err().fault, MemFault::Reserved);
    }

    #[test]
    fn recycled_journal_buffers_are_reused_empty() {
        let mut m = Memory::new();
        m.begin_log();
        m.store_u32(DATA_BASE, 1).unwrap();
        let undo = m.end_log();
        let capacity = undo.bytes.capacity();
        assert!(capacity >= 4);
        m.recycle_log(undo);
        m.begin_log();
        assert_eq!(m.log.bytes.capacity(), capacity, "the next journal reuses the buffer");
        // A step without stores leaves the buffer for the next one.
        let nothing = m.end_log();
        assert!(nothing.is_empty() && nothing.bytes.capacity() == 0);
        m.begin_log();
        assert_eq!(m.log.bytes.capacity(), capacity);
        m.store_u8(DATA_BASE + 8, 2).unwrap();
        let undo = m.end_log();
        assert_eq!(undo.bytes, vec![(DATA_BASE + 8, 0)], "and starts out empty");
        m.rollback(undo);
        assert_eq!(m.peek_u32(DATA_BASE), 1);
        assert_eq!(m.peek_u8(DATA_BASE + 8), 0);

        // Large buffers are not kept.
        let big = MemUndo { bytes: Vec::with_capacity(4096), ..MemUndo::default() };
        m.recycle_log(big);
        assert_eq!(m.log.bytes.capacity(), 0);
    }

    #[test]
    fn peek_words_matches_peek_u32() {
        let mut m = Memory::new();
        let base = DATA_BASE + 4096 - 8; // straddles a page boundary
        for i in 0..6u32 {
            m.store_u32(base + 4 * i, 0x0101_0101 * (i + 1)).unwrap();
        }
        let mut out = [0u32; 8];
        m.peek_words(base, &mut out);
        for (i, w) in out.iter().enumerate() {
            assert_eq!(*w, m.peek_u32(base + 4 * i as u32));
        }
    }
}
