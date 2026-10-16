//! System services: heap allocation (9), program exit (10, 17), time (30),
//! sound (31, 33) and sleep (32).

use super::{A0, A1, SysResult, SyscallOutcome, V0};
use crate::exceptions::{Exception, ExceptionCause};
use crate::history::StepRecord;
use crate::layout::STACK_REGION;
use crate::machine::Machine;

/// The heap may grow up to (not including) this address, where the stack region begins.
pub const HEAP_LIMIT: u32 = STACK_REGION;

/// Duration MARS uses for a MIDI note when `$a1` is negative (milliseconds).
pub const DEFAULT_MIDI_DURATION_MS: u32 = 1000;

/// Syscall 9: allocate `$a0` bytes on the heap; `$v0` = address of the block.
/// The heap pointer advances by `$a0` rounded up to a multiple of 4, so every
/// block is word aligned.
pub fn sbrk(m: &mut Machine, rec: &mut StepRecord) -> SysResult {
    let request = m.cpu.reg(A0) as i32;
    if request < 0 {
        return Err(Exception::new(
            ExceptionCause::Syscall,
            format!("sbrk: cannot allocate a negative number of bytes ({request}); $a0 must be 0 or more"),
        ));
    }
    let old = m.sys.heap_ptr;
    let size = (request as u64 + 3) & !3;
    let new = old as u64 + size;
    if new > HEAP_LIMIT as u64 {
        return Err(Exception::new(
            ExceptionCause::Syscall,
            format!(
                "sbrk: request of {request} bytes exceeds the available heap space (heap pointer 0x{old:08x}, \
                 the heap ends at 0x{HEAP_LIMIT:08x})"
            ),
        ));
    }
    if size > 0 {
        rec.note_sys(&m.sys);
        m.sys.heap_ptr = new as u32;
    }
    m.cpu.set_reg(V0, old);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 10: terminate with exit code 0.
pub fn exit(_m: &mut Machine, _rec: &mut StepRecord) -> SysResult {
    Ok(SyscallOutcome::Exit(0))
}

/// Syscall 17: terminate with the exit code in `$a0`.
pub fn exit2(m: &mut Machine, _rec: &mut StepRecord) -> SysResult {
    Ok(SyscallOutcome::Exit(m.cpu.reg(A0) as i32))
}

/// Milliseconds since the Unix epoch.
fn now_millis() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Syscall 30: system time in milliseconds since 1 January 1970:
/// low word in `$a0`, high word in `$a1`.
pub fn time(m: &mut Machine, _rec: &mut StepRecord) -> SysResult {
    let ms = now_millis();
    m.cpu.set_reg(A0, ms as u32);
    m.cpu.set_reg(A1, (ms >> 32) as u32);
    Ok(SyscallOutcome::Continue)
}

/// Syscall 31: MIDI out. The simulator has no sound output, so this returns
/// immediately (MARS would start the note and continue without waiting).
pub fn midi_out(_m: &mut Machine, _rec: &mut StepRecord) -> SysResult {
    Ok(SyscallOutcome::Continue)
}

/// Syscall 32: pause for `$a0` milliseconds (negative counts as 0).
pub fn sleep(m: &mut Machine, _rec: &mut StepRecord) -> SysResult {
    let ms = (m.cpu.reg(A0) as i32).max(0) as u32;
    Ok(SyscallOutcome::Sleep(ms))
}

/// Syscall 33: MIDI out synchronous. No sound; pauses for the note's duration
/// in `$a1` milliseconds (MARS uses 1000 ms when it is negative).
pub fn midi_out_sync(m: &mut Machine, _rec: &mut StepRecord) -> SysResult {
    let duration = m.cpu.reg(A1) as i32;
    let ms = if duration < 0 { DEFAULT_MIDI_DURATION_MS } else { duration as u32 };
    Ok(SyscallOutcome::Sleep(ms))
}
