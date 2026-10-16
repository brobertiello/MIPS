//! Access to simulated memory on behalf of syscalls, with student-friendly
//! error messages.
//!
//! Reads use the side-effect-free `peek` accessors plus the same range check
//! as a checked load (everything below `.text` is reserved). That way a
//! syscall that reads a string never consumes a keyboard key or disturbs the
//! MMIO device state, and reading can safely happen *before* a syscall
//! decides it must wait for input. Writes go through the checked, journaled
//! stores so they are undone by step-back.

use crate::exceptions::{Exception, ExceptionCause};
use crate::layout::{
    DATA_BASE, EXTERN_BASE, HEAP_BASE, KDATA_BASE, KTEXT_BASE, MMIO_BASE, STACK_REGION, Segment, TEXT_BASE,
};
use crate::machine::Machine;
use crate::memory::{MemError, MemFault};

/// Longest NUL-terminated string a syscall will read (1 MiB).
pub const MAX_STRING_LEN: usize = 1 << 20;

/// Why a NUL-terminated string could not be read from memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrError {
    /// This address is not readable.
    Fault(u32),
    /// No NUL byte within [`MAX_STRING_LEN`] bytes.
    Unterminated,
}

/// Whether a byte at `addr` may be read (everything except the reserved region).
#[inline]
fn readable(addr: u32) -> bool {
    addr >= TEXT_BASE
}

/// Reads the NUL-terminated string at `addr` (terminator excluded) without side effects.
pub fn read_cstring(m: &Machine, addr: u32) -> Result<Vec<u8>, StrError> {
    let mut out = Vec::new();
    let mut a = addr;
    loop {
        if out.len() >= MAX_STRING_LEN {
            return Err(StrError::Unterminated);
        }
        if !readable(a) {
            return Err(StrError::Fault(a));
        }
        match m.mem.peek_u8(a) {
            0 => return Ok(out),
            b => out.push(b),
        }
        // Wrapping past 0xffffffff lands in the reserved region and faults.
        a = a.wrapping_add(1);
    }
}

/// Reads `len` bytes starting at `addr` without side effects.
/// On failure returns the first unreadable address.
pub fn read_bytes(m: &Machine, addr: u32, len: usize) -> Result<Vec<u8>, u32> {
    let mut out = Vec::with_capacity(len);
    let mut a = addr;
    for _ in 0..len {
        if !readable(a) {
            return Err(a);
        }
        out.push(m.mem.peek_u8(a));
        a = a.wrapping_add(1);
    }
    Ok(out)
}

/// Whether a checked byte store to `addr` would succeed (mirrors the checks in
/// `Memory::store_u8`), without storing anything.
pub fn check_store(m: &Machine, addr: u32) -> Result<(), MemError> {
    if addr < TEXT_BASE {
        return Err(MemError { fault: MemFault::Reserved, addr, store: true });
    }
    if !m.mem.allow_text_write && Segment::of(addr).is_code() {
        return Err(MemError { fault: MemFault::ReadOnlyText, addr, store: true });
    }
    Ok(())
}

/// Segment boundaries, ascending: storability can only change at these addresses.
const BOUNDARIES: [u32; 8] =
    [TEXT_BASE, EXTERN_BASE, DATA_BASE, HEAP_BASE, STACK_REGION, KTEXT_BASE, KDATA_BASE, MMIO_BASE];

/// Whether `len` bytes starting at `start` could all be stored. Runs in time
/// proportional to the number of segments crossed, not to `len`.
pub fn check_store_range(m: &Machine, start: u32, len: usize) -> Result<(), MemError> {
    let end = start as u64 + len as u64;
    let mut a = start as u64;
    while a < end {
        if a > u32::MAX as u64 {
            // The range wraps around to address 0, which is reserved.
            return Err(MemError { fault: MemFault::Reserved, addr: 0, store: true });
        }
        check_store(m, a as u32)?;
        let next = BOUNDARIES.iter().map(|&b| b as u64).find(|&b| b > a).unwrap_or(1 << 32);
        a = next;
    }
    Ok(())
}

/// Stores `bytes` at `addr` with checked, journaled byte stores, after
/// verifying the whole range so that a failure leaves memory untouched.
pub fn write_bytes(m: &mut Machine, service: &str, addr: u32, bytes: &[u8]) -> Result<(), Exception> {
    check_store_range(m, addr, bytes.len()).map_err(|e| store_error(service, e))?;
    m.mem.write_bytes(addr, bytes).map_err(|e| store_error(service, e))
}

/// The error for a string argument that could not be read.
///
/// * `what` names the argument, e.g. `"string"` or `"file name"`;
/// * `reg` is the register that holds its address, e.g. `"$a0"`.
pub fn string_error(service: &str, what: &str, reg: &str, start: u32, e: StrError) -> Exception {
    match e {
        StrError::Fault(a) if a == start => Exception::with_addr(
            ExceptionCause::AddressLoad,
            a,
            format!(
                "{service}: address 0x{a:08x} is out of range (memory below 0x{TEXT_BASE:08x} is reserved; \
                 check that {reg} holds the address of the {what}, e.g. with la {reg}, label)"
            ),
        ),
        StrError::Fault(a) => Exception::with_addr(
            ExceptionCause::AddressLoad,
            a,
            format!(
                "{service}: the {what} at 0x{start:08x} runs into invalid address 0x{a:08x} before its NUL terminator"
            ),
        ),
        StrError::Unterminated => Exception::new(
            ExceptionCause::Syscall,
            format!(
                "{service}: the {what} at 0x{start:08x} has no NUL terminator within 1 MiB \
                 (declare strings with .asciiz, or end them with a zero byte)"
            ),
        ),
    }
}

/// The error for a memory buffer that could not be read.
pub fn buffer_read_error(service: &str, reg: &str, start: u32, bad: u32) -> Exception {
    let message = if bad == start {
        format!(
            "{service}: buffer address 0x{bad:08x} is out of range (memory below 0x{TEXT_BASE:08x} is reserved; \
             check that {reg} holds the buffer's address)"
        )
    } else {
        format!("{service}: the buffer at 0x{start:08x} runs into invalid address 0x{bad:08x}")
    };
    Exception::with_addr(ExceptionCause::AddressLoad, bad, message)
}

/// The error for a failed store into a syscall's output buffer.
pub fn store_error(service: &str, e: MemError) -> Exception {
    let a = e.addr;
    let message = match e.fault {
        MemFault::Reserved => format!(
            "{service}: buffer address 0x{a:08x} is out of range (memory below 0x{TEXT_BASE:08x} is reserved; \
             is the buffer address register set, e.g. with la?)"
        ),
        MemFault::ReadOnlyText => format!(
            "{service}: cannot store into the text segment at 0x{a:08x} (put the buffer in .data, \
             or turn on self-modifying code)"
        ),
        MemFault::Misaligned => format!("{service}: {}", e.message()),
    };
    Exception::with_addr(ExceptionCause::AddressStore, a, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::MachineConfig;

    fn machine() -> Machine {
        Machine::new(MachineConfig::default())
    }

    #[test]
    fn cstrings() {
        let mut m = machine();
        m.mem.load_image(DATA_BASE, b"hi\0there");
        assert_eq!(read_cstring(&m, DATA_BASE).unwrap(), b"hi");
        assert_eq!(read_cstring(&m, DATA_BASE + 2).unwrap(), b"");
        assert_eq!(read_cstring(&m, 0), Err(StrError::Fault(0)));
        // A string that runs off the top of memory wraps into the reserved region.
        m.mem.load_image(0xffff_fff0, &[b'x'; 16]);
        assert_eq!(read_cstring(&m, 0xffff_fff0), Err(StrError::Fault(0)));
    }

    #[test]
    fn unterminated_strings() {
        let mut m = machine();
        m.mem.load_image(HEAP_BASE, &vec![b'a'; MAX_STRING_LEN + 10]);
        assert_eq!(read_cstring(&m, HEAP_BASE), Err(StrError::Unterminated));
    }

    #[test]
    fn reading_mmio_has_no_side_effects() {
        let mut m = machine();
        m.mem.devices.push_key(b'k');
        m.mem.devices.tick();
        assert!(m.mem.devices.receiver_ready());
        let _ = read_bytes(&m, MMIO_BASE, 16).unwrap();
        assert!(m.mem.devices.receiver_ready(), "a syscall read must not consume the key");
    }

    #[test]
    fn store_ranges() {
        let mut m = machine();
        assert!(check_store_range(&m, DATA_BASE, 100).is_ok());
        assert!(check_store_range(&m, DATA_BASE, 0).is_ok());
        assert_eq!(check_store_range(&m, 0x10, 4).unwrap_err().fault, MemFault::Reserved);
        assert_eq!(check_store_range(&m, TEXT_BASE, 4).unwrap_err().fault, MemFault::ReadOnlyText);
        // Crossing from the stack into .ktext is caught at the boundary.
        let e = check_store_range(&m, KTEXT_BASE - 4, 8).unwrap_err();
        assert_eq!((e.fault, e.addr), (MemFault::ReadOnlyText, KTEXT_BASE));
        // Huge lengths are checked without iterating over every byte.
        assert!(check_store_range(&m, DATA_BASE, 0x5000_0000).is_ok());
        assert_eq!(check_store_range(&m, 0xffff_fff0, 32).unwrap_err().addr, 0);
        m.mem.allow_text_write = true;
        assert!(check_store_range(&m, TEXT_BASE, 4).is_ok());
    }

    #[test]
    fn friendly_messages() {
        let e = string_error("print_string", "string", "$a0", 0, StrError::Fault(0));
        assert!(e.message.starts_with("print_string: address 0x00000000 is out of range"), "{}", e.message);
        assert_eq!(e.bad_addr, Some(0));
        assert_eq!(e.cause, ExceptionCause::AddressLoad);
        let e = store_error("read_string", MemError { fault: MemFault::ReadOnlyText, addr: TEXT_BASE, store: true });
        assert!(e.message.contains("text segment at 0x00400000"), "{}", e.message);
        assert_eq!(e.cause, ExceptionCause::AddressStore);
        // The hint fits every front end: no GUI settings, no CLI flags.
        assert!(e.message.ends_with("(put the buffer in .data, or turn on self-modifying code)"), "{}", e.message);
        assert!(!e.message.contains("settings"), "{}", e.message);
    }
}
