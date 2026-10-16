//! Coprocessor 1 (floating-point unit) instruction semantics.
//!
//! IEEE-754 binary32/binary64 arithmetic is done with Rust's `f32`/`f64`
//! (round to nearest even). A double occupies an even/odd register pair with
//! the low word in the even register. No FP exceptions are raised: invalid
//! operations produce NaN, and float-to-integer conversions whose result is
//! NaN, infinite or out of range produce `0x7fffffff`, the MIPS default
//! "invalid" result.

use super::{Flow, mem_exception};
use crate::cpu::CpuState;
use crate::exceptions::{Exception, ExceptionCause};
use crate::isa::registers::fpr_name;
use crate::isa::{EVEN_FD, EVEN_FS, EVEN_FT, Instr, Op};
use crate::memory::{MemError, MemFault, Memory};
use crate::trace::MemAccess;

/// Result of a float-to-word conversion that is NaN, infinite or out of range.
pub(crate) const INVALID_WORD: u32 = 0x7fff_ffff;

/// How a float-to-word conversion rounds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rounding {
    /// `round.w`: to nearest, ties to even.
    NearestEven,
    /// `trunc.w` (and `cvt.w`, as in MARS): toward zero.
    TowardZero,
    /// `ceil.w`: toward +∞.
    Up,
    /// `floor.w`: toward −∞.
    Down,
}

/// Convert to a signed word with the given rounding; NaN, ±∞ and results
/// outside the `i32` range give [`INVALID_WORD`].
pub(crate) fn to_word(x: f64, mode: Rounding) -> u32 {
    let r = match mode {
        Rounding::NearestEven => x.round_ties_even(),
        Rounding::TowardZero => x.trunc(),
        Rounding::Up => x.ceil(),
        Rounding::Down => x.floor(),
    };
    if r.is_finite() && (-2_147_483_648.0..=2_147_483_647.0).contains(&r) { r as i32 as u32 } else { INVALID_WORD }
}

/// Execute an FPU instruction (any op whose category is a floating-point one,
/// plus `mfc1`/`mtc1`).
pub(super) fn execute(
    cpu: &mut CpuState,
    mem: &mut Memory,
    ins: Instr,
    pc: u32,
    access: &mut Option<MemAccess>,
) -> Result<Flow, Exception> {
    use Op::*;
    check_even_registers(ins)?;
    let (fd, fs, ft) = (ins.fd(), ins.fs(), ins.ft());
    match ins.op {
        // ---------------------------------------------------------------- moves to/from GPRs
        Mfc1 => cpu.set_reg(ins.rt(), cpu.fpr[fs]),
        Mtc1 => cpu.fpr[fs] = cpu.reg(ins.rt()),

        // ---------------------------------------------------------------- loads / stores
        Lwc1 => {
            let a = cpu.reg(ins.rs()).wrapping_add(ins.simm() as u32);
            *access = Some(MemAccess { addr: a, size: 4, store: false });
            cpu.fpr[ft] = mem.load_u32(a).map_err(mem_exception)?;
        }
        Swc1 => {
            let a = cpu.reg(ins.rs()).wrapping_add(ins.simm() as u32);
            *access = Some(MemAccess { addr: a, size: 4, store: true });
            mem.store_u32(a, cpu.fpr[ft]).map_err(mem_exception)?;
        }
        Ldc1 => {
            let a = cpu.reg(ins.rs()).wrapping_add(ins.simm() as u32);
            *access = Some(MemAccess { addr: a, size: 8, store: false });
            check_doubleword(a, false)?;
            let lo = mem.load_u32(a).map_err(mem_exception)?;
            let hi = mem.load_u32(a.wrapping_add(4)).map_err(mem_exception)?;
            cpu.fpr[ft] = lo;
            cpu.fpr[ft + 1] = hi;
        }
        Sdc1 => {
            let a = cpu.reg(ins.rs()).wrapping_add(ins.simm() as u32);
            *access = Some(MemAccess { addr: a, size: 8, store: true });
            check_doubleword(a, true)?;
            // Both words lie in the same 8-byte block, hence in the same
            // segment: if the first store succeeds, so does the second.
            mem.store_u32(a, cpu.fpr[ft]).map_err(mem_exception)?;
            mem.store_u32(a.wrapping_add(4), cpu.fpr[ft + 1]).map_err(mem_exception)?;
        }

        // ---------------------------------------------------------------- branches
        Bc1f | Bc1t => {
            let taken = cpu.fcc(ins.cc_hi()) == (ins.op == Bc1t);
            return Ok(Flow::Branch { taken, target: ins.branch_target(pc) });
        }

        // ---------------------------------------------------------------- arithmetic
        AddS => cpu.set_f32(fd, cpu.f32(fs) + cpu.f32(ft)),
        AddD => cpu.set_f64(fd, cpu.f64(fs) + cpu.f64(ft)),
        SubS => cpu.set_f32(fd, cpu.f32(fs) - cpu.f32(ft)),
        SubD => cpu.set_f64(fd, cpu.f64(fs) - cpu.f64(ft)),
        MulS => cpu.set_f32(fd, cpu.f32(fs) * cpu.f32(ft)),
        MulD => cpu.set_f64(fd, cpu.f64(fs) * cpu.f64(ft)),
        DivS => cpu.set_f32(fd, cpu.f32(fs) / cpu.f32(ft)),
        DivD => cpu.set_f64(fd, cpu.f64(fs) / cpu.f64(ft)),
        SqrtS => cpu.set_f32(fd, cpu.f32(fs).sqrt()),
        SqrtD => cpu.set_f64(fd, cpu.f64(fs).sqrt()),
        // abs/neg only touch the sign bit (also for NaN), as on MIPS hardware.
        AbsS => cpu.fpr[fd] = cpu.fpr[fs] & 0x7fff_ffff,
        AbsD => {
            cpu.fpr[fd] = cpu.fpr[fs];
            cpu.fpr[fd + 1] = cpu.fpr[fs + 1] & 0x7fff_ffff;
        }
        NegS => cpu.fpr[fd] = cpu.fpr[fs] ^ 0x8000_0000,
        NegD => {
            cpu.fpr[fd] = cpu.fpr[fs];
            cpu.fpr[fd + 1] = cpu.fpr[fs + 1] ^ 0x8000_0000;
        }

        // ---------------------------------------------------------------- moves between FPRs
        MovS => cpu.fpr[fd] = cpu.fpr[fs],
        MovD => move_double(cpu, fd, fs),
        MovfS | MovtS => {
            if cpu.fcc(ins.cc_hi()) == (ins.op == MovtS) {
                cpu.fpr[fd] = cpu.fpr[fs];
            }
        }
        MovfD | MovtD => {
            if cpu.fcc(ins.cc_hi()) == (ins.op == MovtD) {
                move_double(cpu, fd, fs);
            }
        }
        MovzS | MovnS => {
            if (cpu.reg(ins.rt()) == 0) == (ins.op == MovzS) {
                cpu.fpr[fd] = cpu.fpr[fs];
            }
        }
        MovzD | MovnD => {
            if (cpu.reg(ins.rt()) == 0) == (ins.op == MovzD) {
                move_double(cpu, fd, fs);
            }
        }

        // ---------------------------------------------------------------- conversions
        CvtSD => cpu.set_f32(fd, cpu.f64(fs) as f32),
        CvtSW => cpu.set_f32(fd, cpu.fpr[fs] as i32 as f32),
        CvtDS => cpu.set_f64(fd, cpu.f32(fs) as f64),
        CvtDW => cpu.set_f64(fd, cpu.fpr[fs] as i32 as f64),
        // MARS converts with Java's `(int)` cast, i.e. truncation toward zero;
        // invalid inputs follow the MIPS rule (0x7fffffff).
        CvtWS => cpu.fpr[fd] = to_word(cpu.f32(fs) as f64, Rounding::TowardZero),
        CvtWD => cpu.fpr[fd] = to_word(cpu.f64(fs), Rounding::TowardZero),
        RoundWS => cpu.fpr[fd] = to_word(cpu.f32(fs) as f64, Rounding::NearestEven),
        RoundWD => cpu.fpr[fd] = to_word(cpu.f64(fs), Rounding::NearestEven),
        TruncWS => cpu.fpr[fd] = to_word(cpu.f32(fs) as f64, Rounding::TowardZero),
        TruncWD => cpu.fpr[fd] = to_word(cpu.f64(fs), Rounding::TowardZero),
        CeilWS => cpu.fpr[fd] = to_word(cpu.f32(fs) as f64, Rounding::Up),
        CeilWD => cpu.fpr[fd] = to_word(cpu.f64(fs), Rounding::Up),
        FloorWS => cpu.fpr[fd] = to_word(cpu.f32(fs) as f64, Rounding::Down),
        FloorWD => cpu.fpr[fd] = to_word(cpu.f64(fs), Rounding::Down),

        // ---------------------------------------------------------------- compares
        // Ordered comparisons: false whenever either operand is NaN, which is
        // exactly how Rust's float comparison operators behave.
        CEqS => cpu.set_fcc(ins.cc_lo(), cpu.f32(fs) == cpu.f32(ft)),
        CEqD => cpu.set_fcc(ins.cc_lo(), cpu.f64(fs) == cpu.f64(ft)),
        CLtS => cpu.set_fcc(ins.cc_lo(), cpu.f32(fs) < cpu.f32(ft)),
        CLtD => cpu.set_fcc(ins.cc_lo(), cpu.f64(fs) < cpu.f64(ft)),
        CLeS => cpu.set_fcc(ins.cc_lo(), cpu.f32(fs) <= cpu.f32(ft)),
        CLeD => cpu.set_fcc(ins.cc_lo(), cpu.f64(fs) <= cpu.f64(ft)),

        other => unreachable!("{} is not a coprocessor 1 instruction", other.mnemonic()),
    }
    Ok(Flow::Next)
}

#[inline]
fn move_double(cpu: &mut CpuState, fd: usize, fs: usize) {
    cpu.fpr[fd] = cpu.fpr[fs];
    cpu.fpr[fd + 1] = cpu.fpr[fs + 1];
}

/// Double-precision operands must name even registers; an odd one (only
/// possible through a raw `.word`) is a Reserved Instruction.
#[inline]
fn check_even_registers(ins: Instr) -> Result<(), Exception> {
    let mask = ins.op.even_fpr_mask();
    if mask == 0 {
        return Ok(());
    }
    let odd = [(EVEN_FD, ins.fd()), (EVEN_FS, ins.fs()), (EVEN_FT, ins.ft())]
        .into_iter()
        .find(|&(bit, reg)| mask & bit != 0 && reg & 1 == 1);
    match odd {
        None => Ok(()),
        Some((_, reg)) => Err(Exception::new(
            ExceptionCause::ReservedInstruction,
            format!(
                "reserved instruction: {} works on double-precision register pairs and needs \
                 even-numbered registers, but ${} is odd",
                ins.op.mnemonic(),
                fpr_name(reg)
            ),
        )),
    }
}

/// `ldc1`/`sdc1` addresses must be 8-byte aligned.
#[inline]
fn check_doubleword(addr: u32, store: bool) -> Result<(), Exception> {
    if addr.is_multiple_of(8) {
        return Ok(());
    }
    let kind = if store { "store" } else { "load" };
    let e = MemError { fault: MemFault::Misaligned, addr, store };
    Err(Exception::with_addr(
        e.cause(),
        addr,
        format!("{kind} address 0x{addr:08x} is not aligned to a doubleword (8-byte) boundary"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_modes() {
        let cases: [(f64, [i32; 4]); 8] = [
            // value, [nearest-even, toward-zero, up, down]
            (2.5, [2, 2, 3, 2]),
            (3.5, [4, 3, 4, 3]),
            (-2.5, [-2, -2, -2, -3]),
            (-1.4, [-1, -1, -1, -2]),
            (1.6, [2, 1, 2, 1]),
            (0.0, [0, 0, 0, 0]),
            (-0.5, [0, 0, 0, -1]),
            (2_147_483_647.0, [i32::MAX, i32::MAX, i32::MAX, i32::MAX]),
        ];
        let modes = [Rounding::NearestEven, Rounding::TowardZero, Rounding::Up, Rounding::Down];
        for (x, expected) in cases {
            for (mode, want) in modes.iter().zip(expected) {
                assert_eq!(to_word(x, *mode), want as u32, "{x} rounded {mode:?}");
            }
        }
    }

    #[test]
    fn invalid_conversions() {
        for x in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, 2_147_483_648.0, -2_147_483_649.0, 1e20] {
            assert_eq!(to_word(x, Rounding::TowardZero), INVALID_WORD, "{x}");
        }
        assert_eq!(to_word(-2_147_483_648.0, Rounding::TowardZero), i32::MIN as u32);
        assert_eq!(to_word(-2_147_483_648.7, Rounding::TowardZero), i32::MIN as u32);
        assert_eq!(to_word(-2_147_483_648.7, Rounding::Down), INVALID_WORD);
        assert_eq!(to_word(2_147_483_647.5, Rounding::NearestEven), INVALID_WORD);
        assert_eq!(to_word(2_147_483_647.4, Rounding::TowardZero), i32::MAX as u32);
    }
}
