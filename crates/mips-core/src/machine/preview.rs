//! A side-effect-free preview of what the next instruction will do (RC RUNCORE-03).
//!
//! [`Machine::preview_next`] answers "what will the next step do?" for the
//! Run code view's `next →` hints. It follows [`Machine::step`] exactly, but
//! nothing it does reaches the machine:
//!
//! 1. The device tick and the Cause mirror that start every step are applied
//!    to copies (a clone of the devices, which is cheap, and of the registers).
//! 2. A pending interrupt that the program handles is taken instead of the
//!    instruction, as in a step.
//! 3. The word at the PC is fetched and decoded as the fetch stage does
//!    ([`Machine::is_executable`]).
//! 4. The instruction runs through `cpu::exec::execute` on a copy of the
//!    registers. A load from ordinary memory reads the real memory (loads
//!    never write it; debug builds assert that the memory generation is
//!    unchanged). Every other instruction, every store and every access to the
//!    memory-mapped devices runs against an empty scratch memory that holds
//!    the copied devices, so its effects (and its faults, which depend only on
//!    the address) are computed but never land. A `syscall` is not run: the
//!    preview names the service in `$v0`.

use super::{Machine, Status};
use crate::cpu::exec::{self, Flow, SW_INTERRUPT_LATCH};
use crate::cpu::{CpuState, cause, status};
use crate::exceptions::ExceptionCause;
use crate::isa::registers::{CP0_CAUSE, CP0_EPC, CP0_STATUS, V0};
use crate::isa::usage::{Reg, reg_usage};
use crate::isa::{Instr, Op, decode};
use crate::layout::{EXCEPTION_HANDLER, TEXT_BASE};
use crate::memory::Memory;
use crate::mmio::Devices;
use crate::syscalls;

#[cfg(test)]
mod tests;

/// A register the next instruction writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegSlot {
    /// A general-purpose register, `$0`..`$31`.
    Gpr(u8),
    /// A floating-point register, `$f0`..`$f31`.
    Fpr(u8),
    Hi,
    Lo,
    /// A coprocessor 0 register, by number.
    Cp0(u8),
    /// A floating-point condition flag, `0`..`7`.
    Fcc(u8),
}

/// The memory access of the next instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemPreview {
    /// The effective address.
    pub addr: u32,
    /// Bytes accessed (1, 2, 4 or 8).
    pub size: u8,
    /// A store (else a load).
    pub store: bool,
    /// The value stored, or the value the load will read.
    pub value: u64,
}

/// What executing the instruction at the PC would do, computed without
/// changing anything observable.
#[derive(Clone, Debug, PartialEq)]
pub struct Preview {
    /// The registers written, with their new values.
    pub writes: Vec<(RegSlot, u32)>,
    /// The memory access, if any.
    pub mem: Option<MemPreview>,
    /// For a branch: whether it will be taken.
    pub taken: Option<bool>,
    /// The PC after the instruction.
    pub next_pc: u32,
    /// The exception the instruction will raise, if any.
    pub exception: Option<ExceptionCause>,
    /// For a `syscall`: the service number in `$v0`.
    pub syscall: Option<u32>,
}

impl Machine {
    /// Preview the instruction at the PC. Never changes observable state.
    ///
    /// `None` when nothing would execute: no program is loaded, the program
    /// has halted, or the PC holds no instruction (the next step drops off the
    /// end of the program or stops at a non-instruction). While the machine
    /// waits for input this previews the waiting `syscall`, which runs again
    /// once the input arrives.
    ///
    /// The fields describe the step as [`Machine::step`] will perform it:
    ///
    /// * `writes`: every register the instruction writes, in the order of
    ///   [`reg_usage`] (destination GPR, both halves of a double, HI then LO,
    ///   FPU flags), then CP0 (`mtc0` to Status, Cause or EPC; Status for
    ///   `eret`). Unchanged values are listed too (`move $t0, $t0`); a write
    ///   that does not happen is not (a conditional move whose condition is
    ///   false, `div`/`divu` by zero, writes to `$zero`). Empty when the
    ///   instruction raises an exception and for `syscall`, whose results
    ///   are only known once it runs.
    /// * `mem`: the access as the execution trace records it (also for an
    ///   access that faults, then with `value` 0, and for an `sc` that fails).
    ///   A load's `value` is the bytes it reads, zero-extended (the aligned
    ///   word for `lwl`/`lwr`); a store's is the value written, masked to its
    ///   size (for `swl`/`swr` the aligned word as it will be afterwards).
    /// * `taken`: for conditional branches (including `bc1t`/`bc1f` and the
    ///   linking `bltzal`/`bgezal`) that do not fault; `None` otherwise.
    /// * `next_pc`: where the PC will be after the step, delay slots
    ///   respected (with delay slots on, the delay slot follows a branch or
    ///   jump). For an exception it is the handler at 0x80000180 when the
    ///   program has one, else the instruction itself (the machine halts).
    /// * `exception`: the exception the step raises: an interrupt taken
    ///   before the instruction, a fetch address error, a reserved
    ///   instruction, overflow, an address error, a trap or `break`, or an
    ///   invalid syscall service. Errors that a valid syscall service reports
    ///   while it runs are not predicted.
    /// * `syscall`: the service number in `$v0` for a `syscall`.
    pub fn preview_next(&mut self) -> Option<Preview> {
        if !matches!(self.status, Status::Ready | Status::WaitingForInput(_)) {
            return None;
        }
        // The start of every step: one device tick, then Cause mirrors the
        // interrupt lines (see `Machine::step`), here on copies.
        let mut devices = self.mem.devices.clone();
        if devices.needs_tick() {
            devices.tick();
        }
        let mut cpu = self.cpu;
        mirror_interrupt_lines(&mut cpu, &devices);
        let handler = self.exception_handler_present();
        let pc = cpu.pc;
        let fault_pc = if handler { EXCEPTION_HANDLER } else { pc };
        if handler && interrupt_pending(&cpu) {
            return Some(Preview::exception(ExceptionCause::Interrupt, EXCEPTION_HANDLER));
        }

        // Fetch, as `Machine::fetch` does after the decode cache is synced
        // with memory (the cache then holds exactly the words in memory).
        if pc & 3 != 0 || pc < TEXT_BASE {
            return Some(Preview::exception(ExceptionCause::AddressLoad, fault_pc));
        }
        if !self.is_executable(pc) {
            return None;
        }
        let ins = match self.mem.fetch(pc).map(decode) {
            Ok(Some(ins)) => ins,
            Ok(None) => return Some(Preview::exception(ExceptionCause::ReservedInstruction, fault_pc)),
            Err(_) => return Some(Preview::exception(ExceptionCause::AddressLoad, fault_pc)),
        };

        let delay_slots = self.delay_slots_active();
        let link = pc.wrapping_add(if delay_slots { 8 } else { 4 });
        let before = cpu;
        let mut access = None;
        let ea = before.reg(ins.rs()).wrapping_add(ins.simm() as u32);
        let result = if ins.op.is_load() && !Devices::contains(ea) {
            let generation = self.mem.generation();
            let result = exec::execute(&mut cpu, &mut self.mem, ins, pc, link, &mut access);
            debug_assert_eq!(self.mem.generation(), generation, "a previewed load wrote memory");
            result
        } else {
            let mut scratch = Memory::new();
            scratch.allow_text_write = self.mem.allow_text_write;
            scratch.devices = devices.clone();
            // What the scratch devices show or capture is never read: drop it,
            // so a previewed transmitter write does not copy the display text.
            scratch.devices.clear_display();
            scratch.devices.capture_output(false);
            exec::execute(&mut cpu, &mut scratch, ins, pc, link, &mut access)
        };

        let flow = match result {
            Err(e) => {
                let mem = access.map(|a| MemPreview { addr: a.addr, size: a.size, store: a.store, value: 0 });
                return Some(Preview { mem, ..Preview::exception(e.cause, fault_pc) });
            }
            Ok(Flow::Syscall) => {
                let service = before.reg(V0);
                let valid = syscalls::service_name(service).is_some();
                return Some(Preview {
                    writes: Vec::new(),
                    mem: None,
                    taken: None,
                    // Syscall errors halt at the syscall; they never reach a handler.
                    next_pc: if valid { before.npc } else { pc },
                    exception: (!valid).then_some(ExceptionCause::Syscall),
                    syscall: Some(service),
                });
            }
            Ok(flow) => flow,
        };

        let mem = access.map(|a| {
            let value = if a.store {
                stored_value(ins, &before, ea, || peek(&self.mem, &devices, ea & !3, 4) as u32)
            } else {
                peek(&self.mem, &devices, a.addr, a.size)
            };
            MemPreview { addr: a.addr, size: a.size, store: a.store, value }
        });
        Some(Preview {
            writes: written(ins, &before, &cpu),
            mem,
            taken: match flow {
                Flow::Branch { taken, .. } => Some(taken),
                _ => None,
            },
            next_pc: next_pc(flow, &cpu, delay_slots),
            exception: None,
            syscall: None,
        })
    }
}

impl Preview {
    /// A step that raises `cause` (nothing written) and continues at `next_pc`.
    fn exception(cause: ExceptionCause, next_pc: u32) -> Self {
        Self { writes: Vec::new(), mem: None, taken: None, next_pc, exception: Some(cause), syscall: None }
    }
}

/// Cause.IP mirrors the device interrupt lines, ORed with the software
/// interrupt bits written by `mtc0` (the same rule as the step).
fn mirror_interrupt_lines(cpu: &mut CpuState, devices: &Devices) {
    let lines = devices.interrupt_lines() | cpu.cp0[SW_INTERRUPT_LATCH];
    let c = &mut cpu.cp0[CP0_CAUSE];
    *c = (*c & !cause::IP_MASK) | (lines & cause::IP_MASK);
}

/// Interrupts are taken when enabled (IE = 1), not already handling an
/// exception (EXL = 0) and some pending line is unmasked (the same rule as
/// the step).
fn interrupt_pending(cpu: &CpuState) -> bool {
    let st = cpu.cp0[CP0_STATUS];
    st & status::IE != 0 && st & status::EXL == 0 && cpu.cp0[CP0_CAUSE] & st & cause::IP_MASK != 0
}

/// Where the PC goes after an instruction that completed with `flow` (the
/// rule of `Machine::advance`). `cpu` is the state after the instruction.
fn next_pc(flow: Flow, cpu: &CpuState, delay_slots: bool) -> u32 {
    match flow {
        // `eret` has no delay slot: it continues at EPC at once.
        Flow::Eret => cpu.cp0[CP0_EPC],
        Flow::Branch { taken: true, target } | Flow::Jump(target) if !delay_slots => target,
        // Fall through, or with delay slots the delay slot comes first.
        _ => cpu.npc,
    }
}

/// `size` little-endian bytes from `addr` as the instruction sees them: the
/// device registers from `devices` (the state after the step's tick), every
/// other byte from `mem`.
fn peek(mem: &Memory, devices: &Devices, addr: u32, size: u8) -> u64 {
    (0..u32::from(size)).rev().fold(0, |value, i| {
        let a = addr.wrapping_add(i);
        let byte = if Devices::contains(a) { (devices.peek(a & !3) >> ((a & 3) * 8)) as u8 } else { mem.peek_u8(a) };
        (value << 8) | u64::from(byte)
    })
}

/// The value a store writes, masked to its size. For `swl`/`swr` it is the
/// aligned word at `ea & !3` after the store, merged with `old_word`.
fn stored_value(ins: Instr, cpu: &CpuState, ea: u32, old_word: impl FnOnce() -> u32) -> u64 {
    let rt = cpu.reg(ins.rt());
    let ft = ins.ft();
    match ins.op {
        Op::Sb => u64::from(rt & 0xff),
        Op::Sh => u64::from(rt & 0xffff),
        Op::Swc1 => u64::from(cpu.fpr[ft]),
        Op::Sdc1 => u64::from(cpu.fpr[ft & 31]) | u64::from(cpu.fpr[(ft + 1) & 31]) << 32,
        // Little-endian SWL: bytes 0..=b of the word get the top b + 1 bytes of rt.
        Op::Swl => {
            let b = ea & 3;
            let mask = ((1u64 << (8 * (b + 1))) - 1) as u32;
            u64::from((old_word() & !mask) | ((rt >> (8 * (3 - b))) & mask))
        }
        // Little-endian SWR: bytes b..=3 of the word get the low 4 - b bytes of rt.
        Op::Swr => {
            let b = ea & 3;
            let keep = ((1u64 << (8 * b)) - 1) as u32;
            u64::from((old_word() & keep) | ((u64::from(rt) << (8 * b)) as u32))
        }
        _ => u64::from(rt),
    }
}

/// The registers `ins` writes, with their values in `after` (see
/// [`Machine::preview_next`]); `before` is the state it executed in.
fn written(ins: Instr, before: &CpuState, after: &CpuState) -> Vec<(RegSlot, u32)> {
    let mut writes = Vec::new();
    if !write_suppressed(ins, before) {
        for &reg in reg_usage(&ins).writes.iter() {
            let slot = match reg {
                Reg::Gpr(n) => RegSlot::Gpr(n),
                Reg::Fpr(n) => RegSlot::Fpr(n),
                Reg::Hi => RegSlot::Hi,
                Reg::Lo => RegSlot::Lo,
                Reg::Fcc(n) => RegSlot::Fcc(n),
            };
            writes.push((slot, slot_value(after, slot)));
        }
    }
    let cp0 = match ins.op {
        // BadVAddr is read-only and the other numbers are not modelled.
        Op::Mtc0 if matches!(ins.rd(), CP0_STATUS | CP0_CAUSE | CP0_EPC) => Some(ins.rd()),
        Op::Eret => Some(CP0_STATUS),
        _ => None,
    };
    if let Some(n) = cp0 {
        let slot = RegSlot::Cp0(n as u8);
        writes.push((slot, slot_value(after, slot)));
    }
    // Every other change, so the preview never hides one (the rules above
    // cover every instruction; this is a safety net).
    for slot in changed_slots(before, after) {
        if !writes.iter().any(|&(s, _)| s == slot) {
            writes.push((slot, slot_value(after, slot)));
        }
    }
    writes
}

/// Whether the destination of `ins` is left alone this time: a conditional
/// move whose condition is false, or `div`/`divu` by zero (no exception,
/// HI and LO unchanged, as MARS).
fn write_suppressed(ins: Instr, cpu: &CpuState) -> bool {
    use Op::*;
    let rt_zero = cpu.reg(ins.rt()) == 0;
    let flag = cpu.fcc(ins.cc_hi());
    match ins.op {
        Movn | MovnS | MovnD => rt_zero,
        Movz | MovzS | MovzD => !rt_zero,
        Movt | MovtS | MovtD => !flag,
        Movf | MovfS | MovfD => flag,
        Div | Divu => rt_zero,
        _ => false,
    }
}

/// The value of `slot` in `cpu` (a flag reads as 0 or 1).
fn slot_value(cpu: &CpuState, slot: RegSlot) -> u32 {
    match slot {
        RegSlot::Gpr(n) => cpu.reg(usize::from(n)),
        RegSlot::Fpr(n) => cpu.fpr[usize::from(n) & 31],
        RegSlot::Hi => cpu.hi,
        RegSlot::Lo => cpu.lo,
        RegSlot::Cp0(n) => cpu.cp0[usize::from(n) & 31],
        RegSlot::Fcc(n) => u32::from(cpu.fcc(usize::from(n))),
    }
}

/// Every register slot whose value differs between `before` and `after`
/// (`$zero` and the internal software-interrupt latch are not slots).
fn changed_slots(before: &CpuState, after: &CpuState) -> impl Iterator<Item = RegSlot> {
    let gpr = (1..32).map(RegSlot::Gpr);
    let fpr = (0..32).map(RegSlot::Fpr);
    let fcc = (0..8).map(RegSlot::Fcc);
    let cp0 = (0..32).filter(|&n| usize::from(n) != SW_INTERRUPT_LATCH).map(RegSlot::Cp0);
    let (before, after) = (*before, *after);
    gpr.chain(fpr)
        .chain([RegSlot::Hi, RegSlot::Lo])
        .chain(fcc)
        .chain(cp0)
        .filter(move |&slot| slot_value(&before, slot) != slot_value(&after, slot))
}
