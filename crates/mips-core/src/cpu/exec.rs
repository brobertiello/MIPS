//! Instruction semantics: execute one decoded instruction against the
//! register file and memory.
//!
//! [`execute`] performs every effect of an instruction *except* updating the
//! program counter, which the machine does afterwards from the returned
//! [`Flow`] (so that both delay-slot modes share one implementation), and
//! except `syscall`, which needs the whole machine and is dispatched by it.
//!
//! When an instruction raises an exception its destination register is never
//! written: every result is computed (and every memory access attempted)
//! before anything is committed.

mod fpu;

use crate::cpu::{CpuState, cause, status};
use crate::exceptions::{Exception, ExceptionCause};
use crate::isa::registers::{CP0_BADVADDR, CP0_CAUSE, CP0_EPC, CP0_STATUS, RA};
use crate::isa::{Instr, Op};
use crate::memory::{MemError, Memory};
use crate::trace::MemAccess;

/// CP0 register slot used to latch the software-interrupt bits (Cause bits
/// 8–9) written by `mtc0`, separately from the device lines that are mirrored
/// into Cause before every step.
///
/// CP0 register 22 is "implementation dependent" in MIPS32 and is not
/// modelled by the simulator: `mfc0` reads it as 0 and `mtc0` ignores it, so
/// programs cannot observe this slot. Keeping the latch inside [`CpuState`]
/// means it is snapshotted and restored by step-back like any other register.
pub(crate) const SW_INTERRUPT_LATCH: usize = 22;

/// Cause bits 8–9: the two software-interrupt request bits.
pub(crate) const SW_INTERRUPT_BITS: u32 = cause::IP_KEYBOARD | cause::IP_DISPLAY;

/// How control continues after an instruction completed without an exception.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Flow {
    /// Fall through to the next sequential instruction.
    Next,
    /// A conditional branch (has a delay slot); `taken` says whether it goes to `target`.
    Branch { taken: bool, target: u32 },
    /// An unconditional jump to the given address (has a delay slot).
    Jump(u32),
    /// `eret`: continue at EPC (no delay slot). Status.EXL and the LL bit are
    /// already cleared.
    Eret,
    /// `syscall`: the machine must dispatch to the syscall services.
    Syscall,
}

/// Execute `ins`, located at `pc`.
///
/// * `link` is the return address that linking instructions write (`pc + 4`,
///   or `pc + 8` when delay slots are modelled).
/// * `access` receives the data-memory access the instruction performs (or
///   attempts), for the execution trace.
///
/// On `Err` no register has been written; memory is only modified by stores
/// that succeeded (a store either completes or faults before writing).
#[inline]
pub(crate) fn execute(
    cpu: &mut CpuState,
    mem: &mut Memory,
    ins: Instr,
    pc: u32,
    link: u32,
    access: &mut Option<MemAccess>,
) -> Result<Flow, Exception> {
    use Op::*;
    let rs = cpu.reg(ins.rs());
    let rt = cpu.reg(ins.rt());
    let rd = ins.rd();
    match ins.op {
        // ---------------------------------------------------------------- arithmetic
        Add => {
            let v = checked_add("add", rs, rt)?;
            cpu.set_reg(rd, v);
        }
        Addu => cpu.set_reg(rd, rs.wrapping_add(rt)),
        Sub => {
            let v = checked_sub("sub", rs, rt)?;
            cpu.set_reg(rd, v);
        }
        Subu => cpu.set_reg(rd, rs.wrapping_sub(rt)),
        Addi => {
            let v = checked_add("addi", rs, ins.simm() as u32)?;
            cpu.set_reg(ins.rt(), v);
        }
        Addiu => cpu.set_reg(ins.rt(), rs.wrapping_add(ins.simm() as u32)),

        // ---------------------------------------------------------------- multiply / divide
        // `mul` writes only the low word; HI and LO are left unchanged (DESIGN 4.4).
        Mul => cpu.set_reg(rd, (rs as i32).wrapping_mul(rt as i32) as u32),
        Mult => set_hilo(cpu, ((rs as i32 as i64) * (rt as i32 as i64)) as u64),
        Multu => set_hilo(cpu, rs as u64 * rt as u64),
        Madd => {
            let acc = hilo(cpu) as i64;
            set_hilo(cpu, acc.wrapping_add((rs as i32 as i64) * (rt as i32 as i64)) as u64);
        }
        Maddu => {
            let acc = hilo(cpu);
            set_hilo(cpu, acc.wrapping_add(rs as u64 * rt as u64));
        }
        Msub => {
            let acc = hilo(cpu) as i64;
            set_hilo(cpu, acc.wrapping_sub((rs as i32 as i64) * (rt as i32 as i64)) as u64);
        }
        Msubu => {
            let acc = hilo(cpu);
            set_hilo(cpu, acc.wrapping_sub(rs as u64 * rt as u64));
        }
        // Division by zero raises nothing and leaves HI/LO unchanged (as MARS).
        // `0x80000000 / -1` wraps: LO = 0x80000000, HI = 0.
        Div => {
            if rt != 0 {
                cpu.lo = (rs as i32).wrapping_div(rt as i32) as u32;
                cpu.hi = (rs as i32).wrapping_rem(rt as i32) as u32;
            }
        }
        Divu => {
            if let (Some(q), Some(r)) = (rs.checked_div(rt), rs.checked_rem(rt)) {
                cpu.lo = q;
                cpu.hi = r;
            }
        }
        Mfhi => cpu.set_reg(rd, cpu.hi),
        Mflo => cpu.set_reg(rd, cpu.lo),
        Mthi => cpu.hi = rs,
        Mtlo => cpu.lo = rs,

        // ---------------------------------------------------------------- logical
        And => cpu.set_reg(rd, rs & rt),
        Or => cpu.set_reg(rd, rs | rt),
        Xor => cpu.set_reg(rd, rs ^ rt),
        Nor => cpu.set_reg(rd, !(rs | rt)),
        Andi => cpu.set_reg(ins.rt(), rs & ins.zimm()),
        Ori => cpu.set_reg(ins.rt(), rs | ins.zimm()),
        Xori => cpu.set_reg(ins.rt(), rs ^ ins.zimm()),
        Lui => cpu.set_reg(ins.rt(), ins.zimm() << 16),

        // ---------------------------------------------------------------- shifts / rotates
        Sll => cpu.set_reg(rd, rt << ins.sa()),
        Srl => cpu.set_reg(rd, rt >> ins.sa()),
        Sra => cpu.set_reg(rd, ((rt as i32) >> ins.sa()) as u32),
        Sllv => cpu.set_reg(rd, rt << (rs & 31)),
        Srlv => cpu.set_reg(rd, rt >> (rs & 31)),
        Srav => cpu.set_reg(rd, ((rt as i32) >> (rs & 31)) as u32),
        Rotr => cpu.set_reg(rd, rt.rotate_right(ins.sa())),
        Rotrv => cpu.set_reg(rd, rt.rotate_right(rs & 31)),

        // ---------------------------------------------------------------- comparison
        Slt => cpu.set_reg(rd, ((rs as i32) < (rt as i32)) as u32),
        Sltu => cpu.set_reg(rd, (rs < rt) as u32),
        Slti => cpu.set_reg(ins.rt(), ((rs as i32) < ins.simm()) as u32),
        // The immediate is sign-extended, then compared as unsigned.
        Sltiu => cpu.set_reg(ins.rt(), (rs < ins.simm() as u32) as u32),

        // ---------------------------------------------------------------- conditional moves
        Movn => {
            if rt != 0 {
                cpu.set_reg(rd, rs);
            }
        }
        Movz => {
            if rt == 0 {
                cpu.set_reg(rd, rs);
            }
        }
        Movf | Movt => {
            if cpu.fcc(ins.cc_hi()) == (ins.op == Movt) {
                cpu.set_reg(rd, rs);
            }
        }

        // ---------------------------------------------------------------- bit manipulation
        Clo => cpu.set_reg(rd, rs.leading_ones()),
        Clz => cpu.set_reg(rd, rs.leading_zeros()),
        Seb => cpu.set_reg(rd, rt as u8 as i8 as i32 as u32),
        Seh => cpu.set_reg(rd, rt as u16 as i16 as i32 as u32),
        Wsbh => cpu.set_reg(rd, ((rt & 0x00FF_00FF) << 8) | ((rt >> 8) & 0x00FF_00FF)),
        Ext => cpu.set_reg(ins.rt(), extract_bits(rs, ins.pos(), ins.size())),
        Ins => cpu.set_reg(ins.rt(), insert_bits(rt, rs, ins.pos(), ins.size())),

        // ---------------------------------------------------------------- branches
        Beq => return Ok(branch(rs == rt, ins, pc)),
        Bne => return Ok(branch(rs != rt, ins, pc)),
        Blez => return Ok(branch((rs as i32) <= 0, ins, pc)),
        Bgtz => return Ok(branch((rs as i32) > 0, ins, pc)),
        Bltz => return Ok(branch((rs as i32) < 0, ins, pc)),
        Bgez => return Ok(branch((rs as i32) >= 0, ins, pc)),
        // The linking branches write $ra whether or not they are taken (MIPS32).
        // The condition was evaluated from `rs` before $ra is overwritten.
        Bltzal => {
            cpu.set_reg(RA, link);
            return Ok(branch((rs as i32) < 0, ins, pc));
        }
        Bgezal => {
            cpu.set_reg(RA, link);
            return Ok(branch((rs as i32) >= 0, ins, pc));
        }

        // ---------------------------------------------------------------- jumps
        J => return Ok(Flow::Jump(ins.jump_target(pc))),
        Jal => {
            cpu.set_reg(RA, link);
            return Ok(Flow::Jump(ins.jump_target(pc)));
        }
        // A misaligned target raises AdEL when it is fetched, not here.
        Jr => return Ok(Flow::Jump(rs)),
        Jalr => {
            cpu.set_reg(rd, link);
            return Ok(Flow::Jump(rs));
        }

        // ---------------------------------------------------------------- loads
        Lb => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a, size: 1, store: false });
            let v = mem.load_u8(a).map_err(mem_exception)?;
            cpu.set_reg(ins.rt(), v as i8 as i32 as u32);
        }
        Lbu => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a, size: 1, store: false });
            let v = mem.load_u8(a).map_err(mem_exception)?;
            cpu.set_reg(ins.rt(), v as u32);
        }
        Lh => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a, size: 2, store: false });
            let v = mem.load_u16(a).map_err(halfword_exception)?;
            cpu.set_reg(ins.rt(), v as i16 as i32 as u32);
        }
        Lhu => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a, size: 2, store: false });
            let v = mem.load_u16(a).map_err(halfword_exception)?;
            cpu.set_reg(ins.rt(), v as u32);
        }
        Lw => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a, size: 4, store: false });
            let v = mem.load_u32(a).map_err(mem_exception)?;
            cpu.set_reg(ins.rt(), v);
        }
        Ll => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a, size: 4, store: false });
            let v = mem.load_u32(a).map_err(mem_exception)?;
            cpu.set_reg(ins.rt(), v);
            cpu.ll_bit = true;
        }
        Lwl => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a & !3, size: 4, store: false });
            let word = mem.load_u32(a & !3).map_err(|e| mem_exception(MemError { addr: a, ..e }))?;
            cpu.set_reg(ins.rt(), lwl_merge(rt, word, a & 3));
        }
        Lwr => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a & !3, size: 4, store: false });
            // Little-endian LWR reads bytes (a & 3)..=3 of the aligned word,
            // which include byte 0 only when `a` is aligned: reading bytes 1-3
            // of a device register has no side effects (DESIGN 6.1). LWL always
            // reads byte 0, so it can use a plain word load.
            let word = mem.load_u32_from_byte(a & !3, a & 3).map_err(|e| mem_exception(MemError { addr: a, ..e }))?;
            cpu.set_reg(ins.rt(), lwr_merge(rt, word, a & 3));
        }

        // ---------------------------------------------------------------- stores
        Sb => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a, size: 1, store: true });
            mem.store_u8(a, rt as u8).map_err(mem_exception)?;
        }
        Sh => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a, size: 2, store: true });
            mem.store_u16(a, rt as u16).map_err(halfword_exception)?;
        }
        Sw => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a, size: 4, store: true });
            mem.store_u32(a, rt).map_err(mem_exception)?;
        }
        Swl => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a & !3, size: 4, store: true });
            // Little-endian SWL stores the most significant (b + 1) bytes of
            // rt into bytes 0..=b of the aligned word, where b = a & 3.
            let b = a & 3;
            let bytes = (rt >> (8 * (3 - b))).to_le_bytes();
            store_partial(mem, a & !3, &bytes[..=b as usize], a)?;
        }
        Swr => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a & !3, size: 4, store: true });
            // Little-endian SWR stores the least significant (4 - b) bytes of
            // rt into bytes b..=3 of the aligned word.
            let b = a & 3;
            let bytes = rt.to_le_bytes();
            store_partial(mem, a, &bytes[..(4 - b) as usize], a)?;
        }
        Sc => {
            let a = ea(rs, ins);
            *access = Some(MemAccess { addr: a, size: 4, store: true });
            if cpu.ll_bit {
                mem.store_u32(a, rt).map_err(mem_exception)?;
                cpu.set_reg(ins.rt(), 1);
                // A link is consumed by the store that uses it, so a second
                // `sc` without a new `ll` fails.
                cpu.ll_bit = false;
            } else {
                // Alignment is still checked: an unaligned `sc` is an address
                // error even when it would fail.
                if !a.is_multiple_of(4) || a < crate::layout::TEXT_BASE {
                    return Err(mem_exception(store_check_error(a)));
                }
                cpu.set_reg(ins.rt(), 0);
            }
        }

        // ---------------------------------------------------------------- traps
        Teq => trap(rs == rt, ins, rs, rt)?,
        Tne => trap(rs != rt, ins, rs, rt)?,
        Tge => trap((rs as i32) >= (rt as i32), ins, rs, rt)?,
        Tgeu => trap(rs >= rt, ins, rs, rt)?,
        Tlt => trap((rs as i32) < (rt as i32), ins, rs, rt)?,
        Tltu => trap(rs < rt, ins, rs, rt)?,
        Teqi => trap(rs as i32 == ins.simm(), ins, rs, ins.simm() as u32)?,
        Tnei => trap(rs as i32 != ins.simm(), ins, rs, ins.simm() as u32)?,
        Tgei => trap(rs as i32 >= ins.simm(), ins, rs, ins.simm() as u32)?,
        Tgeiu => trap(rs >= ins.simm() as u32, ins, rs, ins.simm() as u32)?,
        Tlti => trap((rs as i32) < ins.simm(), ins, rs, ins.simm() as u32)?,
        Tltiu => trap(rs < ins.simm() as u32, ins, rs, ins.simm() as u32)?,

        // ---------------------------------------------------------------- system / CP0
        Syscall => return Ok(Flow::Syscall),
        Break => {
            return Err(Exception::new(
                ExceptionCause::Breakpoint,
                format!("break instruction executed (code {})", ins.code()),
            ));
        }
        Eret => {
            cpu.cp0[CP0_STATUS] &= !status::EXL;
            cpu.ll_bit = false;
            return Ok(Flow::Eret);
        }
        Mfc0 => cpu.set_reg(ins.rt(), read_cp0(cpu, rd)),
        Mtc0 => write_cp0(cpu, mem, rd, rt),

        // ---------------------------------------------------------------- coprocessor 1
        Mfc1 | Mtc1 | Lwc1 | Ldc1 | Swc1 | Sdc1 | Bc1f | Bc1t | AddS | AddD | SubS | SubD | MulS | MulD | DivS
        | DivD | SqrtS | SqrtD | AbsS | AbsD | NegS | NegD | MovS | MovD | MovfS | MovfD | MovtS | MovtD | MovzS
        | MovzD | MovnS | MovnD | CvtSD | CvtSW | CvtDS | CvtDW | CvtWS | CvtWD | RoundWS | RoundWD | TruncWS
        | TruncWD | CeilWS | CeilWD | FloorWS | FloorWD | CEqS | CEqD | CLtS | CLtD | CLeS | CLeD => {
            return fpu::execute(cpu, mem, ins, pc, access);
        }
    }
    Ok(Flow::Next)
}

// -------------------------------------------------------------------- helpers

/// Effective address of a load/store: base register + sign-extended offset.
#[inline]
fn ea(base: u32, ins: Instr) -> u32 {
    base.wrapping_add(ins.simm() as u32)
}

/// Convert a memory fault of a word (or byte) access into the exception it
/// raises (AdEL / AdES with BadVAddr).
#[cold]
pub(crate) fn mem_exception(e: MemError) -> Exception {
    Exception::with_addr(e.cause(), e.addr, e.message())
}

/// [`mem_exception`] for a halfword access (the message names the halfword boundary).
#[cold]
fn halfword_exception(e: MemError) -> Exception {
    Exception::with_addr(e.cause(), e.addr, e.message_for_size(2))
}

/// The error a word store to `addr` would produce (used by a failing `sc`).
fn store_check_error(addr: u32) -> MemError {
    use crate::memory::MemFault;
    let fault = if addr.is_multiple_of(4) { MemFault::Reserved } else { MemFault::Misaligned };
    MemError { fault, addr, store: true }
}

#[inline]
fn branch(taken: bool, ins: Instr, pc: u32) -> Flow {
    Flow::Branch { taken, target: ins.branch_target(pc) }
}

#[inline]
fn hilo(cpu: &CpuState) -> u64 {
    ((cpu.hi as u64) << 32) | cpu.lo as u64
}

#[inline]
fn set_hilo(cpu: &mut CpuState, v: u64) {
    cpu.hi = (v >> 32) as u32;
    cpu.lo = v as u32;
}

#[inline]
fn checked_add(mnemonic: &str, a: u32, b: u32) -> Result<u32, Exception> {
    match (a as i32).checked_add(b as i32) {
        Some(v) => Ok(v as u32),
        None => Err(overflow(mnemonic, a as i32, '+', b as i32)),
    }
}

#[inline]
fn checked_sub(mnemonic: &str, a: u32, b: u32) -> Result<u32, Exception> {
    match (a as i32).checked_sub(b as i32) {
        Some(v) => Ok(v as u32),
        None => Err(overflow(mnemonic, a as i32, '-', b as i32)),
    }
}

#[cold]
fn overflow(mnemonic: &str, a: i32, op: char, b: i32) -> Exception {
    let exact = if op == '+' { a as i64 + b as i64 } else { a as i64 - b as i64 };
    Exception::new(
        ExceptionCause::Overflow,
        format!(
            "arithmetic overflow in {mnemonic}: {a} {op} {b} = {exact} does not fit in a signed 32-bit register \
             (use {mnemonic}u for wrap-around arithmetic)",
        ),
    )
}

#[inline]
fn trap(condition: bool, ins: Instr, a: u32, b: u32) -> Result<(), Exception> {
    if condition { Err(trap_exception(ins, a, b)) } else { Ok(()) }
}

#[cold]
fn trap_exception(ins: Instr, a: u32, b: u32) -> Exception {
    let (a, b) = match ins.op {
        Op::Tgeu | Op::Tltu | Op::Tgeiu | Op::Tltiu => (a.to_string(), b.to_string()),
        _ => ((a as i32).to_string(), (b as i32).to_string()),
    };
    Exception::new(
        ExceptionCause::Trap,
        format!("trap: the condition of {} was true (comparing {a} with {b})", ins.op.mnemonic()),
    )
}

/// `ext`: the `size`-bit field of `value` starting at bit `pos`.
#[inline]
pub(crate) fn extract_bits(value: u32, pos: u32, size: u32) -> u32 {
    let mask = (1u64 << size.min(32)) - 1;
    ((value as u64 >> pos.min(31)) & mask) as u32
}

/// `ins`: replace the `size`-bit field of `target` at bit `pos` with the low bits of `src`.
#[inline]
pub(crate) fn insert_bits(target: u32, src: u32, pos: u32, size: u32) -> u32 {
    let pos = pos.min(31);
    let mask = (((1u64 << size.min(32)) - 1) << pos) as u32;
    (target & !mask) | (((src as u64) << pos) as u32 & mask)
}

/// Little-endian LWL: merge the low `b + 1` bytes of the aligned memory word
/// into the most significant bytes of `reg`.
#[inline]
pub(crate) fn lwl_merge(reg: u32, word: u32, b: u32) -> u32 {
    match b & 3 {
        0 => (word << 24) | (reg & 0x00FF_FFFF),
        1 => (word << 16) | (reg & 0x0000_FFFF),
        2 => (word << 8) | (reg & 0x0000_00FF),
        _ => word,
    }
}

/// Little-endian LWR: merge the high `4 - b` bytes of the aligned memory word
/// into the least significant bytes of `reg`.
#[inline]
pub(crate) fn lwr_merge(reg: u32, word: u32, b: u32) -> u32 {
    match b & 3 {
        0 => word,
        1 => (reg & 0xFF00_0000) | (word >> 8),
        2 => (reg & 0xFFFF_0000) | (word >> 16),
        _ => (reg & 0xFFFF_FF00) | (word >> 24),
    }
}

/// Store `bytes` at consecutive addresses starting at `addr` (all within one
/// aligned word), using the widest naturally aligned accesses so that a
/// full-word store to a device register is a single write. A fault is
/// reported at `ea`, the effective address of the `swl`/`swr` (BadVAddr).
fn store_partial(mem: &mut Memory, addr: u32, bytes: &[u8], ea: u32) -> Result<(), Exception> {
    match bytes.len() {
        4 => mem.store_u32(addr, u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        2 if addr.is_multiple_of(2) => mem.store_u16(addr, u16::from_le_bytes([bytes[0], bytes[1]])),
        _ => bytes.iter().enumerate().try_for_each(|(i, &b)| mem.store_u8(addr + i as u32, b)),
    }
    .map_err(|e| mem_exception(MemError { addr: ea, ..e }))
}

/// `mfc0`: BadVAddr, Status, Cause and EPC are modelled; other registers read 0.
#[inline]
fn read_cp0(cpu: &CpuState, n: usize) -> u32 {
    match n {
        CP0_BADVADDR | CP0_STATUS | CP0_CAUSE | CP0_EPC => cpu.cp0[n],
        _ => 0,
    }
}

/// `mtc0`: Status and EPC are fully writable; only the software-interrupt
/// bits (8–9) of Cause are writable; BadVAddr is read-only; other register
/// numbers are ignored.
///
/// Bits 8–9 are also the keyboard and display lines, so `mfc0` reads them as
/// set while a device interrupts. Writing such a bit back (a handler that
/// saves and restores Cause) does not create a software request: a bit that
/// a device currently drives is only kept if it was already latched. This is
/// what makes Cause read-modify-write handlers work as they do in MARS,
/// which has no software interrupts at all.
pub(crate) fn write_cp0(cpu: &mut CpuState, mem: &Memory, n: usize, value: u32) {
    match n {
        CP0_STATUS | CP0_EPC => cpu.cp0[n] = value,
        CP0_CAUSE => {
            let lines = mem.devices.interrupt_lines() & cause::IP_MASK;
            let driven = lines & SW_INTERRUPT_BITS;
            let latched = cpu.cp0[SW_INTERRUPT_LATCH];
            let sw = (value & SW_INTERRUPT_BITS & !driven) | (value & driven & latched);
            cpu.cp0[SW_INTERRUPT_LATCH] = sw;
            cpu.cp0[CP0_CAUSE] = (cpu.cp0[CP0_CAUSE] & !cause::IP_MASK) | sw | lines;
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests;
