//! The call stack the debugger keeps while a program runs (RB §11.1, RC
//! RUNCORE-01, PLAN D28).
//!
//! The machine pushes a [`CallFrame`] for every executed linking instruction
//! that links (`jal`, `jalr`, and `bal` / `bgezal` / `bltzal` when taken) and
//! for every entry into the kernel exception handler, and pops frames on
//! returns (`jr`) and `eret`:
//!
//! * **Return.** A `jr` to `target` pops the newest [`FrameKind::Call`] frame
//!   whose `return_addr == target` and whose `sp_at_call <= $sp`, together
//!   with every frame above it. That handles non-local returns, and a deeper
//!   recursive activation returning to the same address (it has a smaller
//!   `$sp`) never pops a shallower one: the same rule as `Goal::Return`. A
//!   `jr` that matches no frame (`jr $ra` from `main`, a jump table) changes
//!   nothing.
//! * **Exceptions.** Entering the handler pushes [`FrameKind::Exception`]
//!   (`entry` = the handler address, `return_addr` = EPC); `eret` pops the
//!   newest exception frame and anything above it.
//! * **Delay slots.** With delay slots on, a call or return takes effect when
//!   control reaches its target, i.e. once the delay slot after the `jal` or
//!   `jr` has run (as part of the caller or callee). The frame then holds the
//!   `$a0`..`$a3` and `$sp` the callee starts with (an argument is often set
//!   in the delay slot), its `return_addr` is the link (`jal` address + 8),
//!   and the common `jr $ra` + `addiu $sp, $sp, 8` idiom matches its frame.
//!   An exception or interrupt in the delay slot re-executes the branch after
//!   `eret` (EPC points at it), so it never leaves a half-made call behind.
//!
//! At most [`CALL_STACK_CAP`] frames are kept; further pushes are counted in
//! [`Machine::call_stack_dropped`]. The stack is cleared by load and reset,
//! and every change is recorded in the step's undo record
//! ([`crate::history::CallDelta`]), so step-back restores it exactly.

use super::{ControlTransfer, Machine};
use crate::cpu::exec::Flow;
use crate::exceptions::ExceptionCause;
use crate::history::{CallDelta, StepRecord};
use crate::isa::registers::{A0, A1, A2, A3, SP};
use crate::isa::{Op, decode};
use crate::layout::EXCEPTION_HANDLER;

/// Most frames [`Machine::call_stack`] keeps; pushes beyond it are counted
/// in [`Machine::call_stack_dropped`] instead.
pub const CALL_STACK_CAP: usize = 1_000_000;

/// One activation on the call stack. `main` is implicit and never listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallFrame {
    /// The callee's address (the target of the linking instruction).
    pub entry: u32,
    /// Address of the `jal` / `jalr` / `bal` / `bgezal` / `bltzal` that made the call.
    pub call_site: u32,
    /// The value written to `$ra` (or `rd` for `jalr`).
    pub return_addr: u32,
    /// `$sp` when the call executed.
    pub sp_at_call: u32,
    /// `$a0`..`$a3` at the call.
    pub args: [u32; 4],
    /// A call, or the entry of an exception handler (`eret` pops it).
    pub kind: FrameKind,
}

/// What pushed a [`CallFrame`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameKind {
    /// A linking instruction.
    Call,
    /// An exception or interrupt entering the kernel handler.
    Exception { cause: ExceptionCause },
}

/// The deepest the program has called since the last load or reset (PLAN
/// D28), for "deepest recursion seen: {n} frames ({label})".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DeepestCall {
    /// Number of [`FrameKind::Call`] frames on the stack at the deepest point.
    pub depth: usize,
    /// Entry address of the innermost frame when that depth was first reached.
    pub entry: u32,
}

impl Machine {
    /// The frames of the calls in progress, oldest first; `main` is implicit.
    pub fn call_stack(&self) -> &[CallFrame] {
        &self.calls
    }

    /// Frames not kept because the call stack had reached [`CALL_STACK_CAP`]
    /// (since the last load or reset; step-back takes them back off).
    pub fn call_stack_dropped(&self) -> u64 {
        self.calls_dropped
    }

    /// The high-water mark of [`FrameKind::Call`] frames since the last load
    /// or reset, with the entry address of the innermost frame at that
    /// moment; `None` before the first call. Step-back does not lower it.
    /// Frames dropped at the cap are not counted.
    pub fn deepest_call(&self) -> Option<DeepestCall> {
        self.deepest
    }
}

/// Call-stack upkeep, called by the stepping code in `machine.rs`.
impl Machine {
    /// A frame for the current register state (`$sp`, `$a0`..`$a3`).
    fn frame(&self, entry: u32, call_site: u32, return_addr: u32, kind: FrameKind) -> CallFrame {
        let r = |i| self.cpu.reg(i);
        CallFrame { entry, call_site, return_addr, sp_at_call: r(SP), args: [r(A0), r(A1), r(A2), r(A3)], kind }
    }

    /// The instruction `op` at `pc` completed with a control-flow `flow`
    /// (anything but `Flow::Next`): pop on `eret`, and without delay slots
    /// enter a call or apply a return now (with them, [`Machine::arrive`]
    /// does once the delay slot has run).
    #[inline]
    pub(super) fn track_control(&mut self, rec: &mut StepRecord, op: Op, pc: u32, flow: Flow) {
        match flow {
            Flow::Eret => self.pop_exception(rec),
            _ if self.delay_slots => {}
            Flow::Jump(target) | Flow::Branch { taken: true, target } => self.control_reached(rec, op, pc, target),
            _ => {}
        }
    }

    /// Delay slots on: the delay slot at `slot_pc` completed as an ordinary
    /// instruction, so control now reaches where the branch before it went.
    pub(super) fn arrive(&mut self, rec: &mut StepRecord, slot_pc: u32) {
        let Some(ControlTransfer { from, word, target }) = rec.last_transfer else { return };
        if from != slot_pc.wrapping_sub(4) || self.cpu.pc != target {
            return; // the branch before the slot was not taken
        }
        if let Some(ins) = decode(word) {
            self.control_reached(rec, ins.op, from, target);
        }
    }

    /// Control reached `target` through the taken branch or jump `op` at
    /// `from`: a linking one entered a call (`bgezal` / `bltzal` link even
    /// when not taken, but only a taken one gets here); `jr` may return.
    fn control_reached(&mut self, rec: &mut StepRecord, op: Op, from: u32, target: u32) {
        if op.links() {
            let link = from.wrapping_add(if self.delay_slots { 8 } else { 4 });
            self.push_frame(rec, self.frame(target, from, link, FrameKind::Call));
        } else if op == Op::Jr {
            self.pop_return(rec, target);
        }
    }

    /// Entering the exception handler (an exception or interrupt at `pc`):
    /// push an exception frame returning to EPC.
    pub(super) fn push_exception(&mut self, rec: &mut StepRecord, pc: u32, cause: ExceptionCause) {
        let epc = self.cpu.cp0[crate::isa::registers::CP0_EPC];
        let frame = self.frame(EXCEPTION_HANDLER, pc, epc, FrameKind::Exception { cause });
        self.push_frame(rec, frame);
    }

    fn push_frame(&mut self, rec: &mut StepRecord, frame: CallFrame) {
        if self.calls.len() >= CALL_STACK_CAP {
            self.calls_dropped += 1;
            rec.calls = CallDelta::Dropped;
            return;
        }
        if frame.kind == FrameKind::Call {
            self.call_depth += 1;
            if self.deepest.is_none_or(|d| self.call_depth > d.depth) {
                self.deepest = Some(DeepestCall { depth: self.call_depth, entry: frame.entry });
            }
        }
        self.calls.push(frame);
        rec.calls = CallDelta::Pushed;
    }

    /// A return to `target`: pop the newest call frame that returns there
    /// with `sp_at_call <= $sp`, and every frame above it.
    fn pop_return(&mut self, rec: &mut StepRecord, target: u32) {
        let sp = self.cpu.reg(SP);
        let found =
            self.calls.iter().rposition(|f| f.kind == FrameKind::Call && f.return_addr == target && f.sp_at_call <= sp);
        if let Some(i) = found {
            self.pop_from(rec, i);
        }
    }

    /// `eret`: pop the newest exception frame and every frame above it.
    fn pop_exception(&mut self, rec: &mut StepRecord) {
        if let Some(i) = self.calls.iter().rposition(|f| matches!(f.kind, FrameKind::Exception { .. })) {
            self.pop_from(rec, i);
        }
    }

    /// Pop the frames from index `i` up, recording them for step-back
    /// (unless the history is off, when the record is discarded anyway).
    fn pop_from(&mut self, rec: &mut StepRecord, i: usize) {
        self.call_depth -= self.calls[i..].iter().filter(|f| f.kind == FrameKind::Call).count();
        if self.history.limit() == 0 {
            self.calls.truncate(i);
        } else if i + 1 == self.calls.len() {
            rec.calls = self.calls.pop().map_or(CallDelta::None, CallDelta::Popped);
        } else {
            rec.calls = CallDelta::PoppedMany(self.calls.split_off(i));
        }
    }

    /// Step-back: undo a step's call-stack change.
    pub(super) fn undo_calls(&mut self, delta: CallDelta) {
        match delta {
            CallDelta::None => {}
            CallDelta::Pushed => {
                if let Some(f) = self.calls.pop()
                    && f.kind == FrameKind::Call
                {
                    self.call_depth -= 1;
                }
            }
            CallDelta::Dropped => self.calls_dropped = self.calls_dropped.saturating_sub(1),
            CallDelta::Popped(f) => {
                self.call_depth += usize::from(f.kind == FrameKind::Call);
                self.calls.push(f);
            }
            CallDelta::PoppedMany(frames) => {
                self.call_depth += frames.iter().filter(|f| f.kind == FrameKind::Call).count();
                self.calls.extend(frames);
            }
        }
    }

    /// Forget the call stack (load, reset, unload).
    pub(super) fn clear_calls(&mut self) {
        self.calls.clear();
        self.calls_dropped = 0;
        self.call_depth = 0;
        self.deepest = None;
    }
}
