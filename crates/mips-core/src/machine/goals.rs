//! "Step over" / "step out" stop conditions, and the executability query
//! shared by the CPU's fetch stage and the GUI.

use super::Machine;
use crate::isa::registers::{RA, SP};
use crate::isa::{Op, decode};

/// A temporary stop condition for debugger commands that run more than one
/// instruction. A front end checks it with [`Machine::goal_reached`] before
/// executing each instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// Stop when the PC reaches `addr` with `$sp >= sp` (a call made with this
    /// stack pointer has returned; deeper recursive calls returning to the same
    /// address have a smaller `$sp` and do not stop).
    Return { addr: u32, sp: u32 },
    /// Stop when the function that is executing now returns to its caller.
    /// `depth` counts calls made since the goal was set that have not returned.
    Out { depth: u32 },
}

impl Machine {
    /// The goal for **Step Over**, if the instruction at the PC is a call
    /// (`jal`, `jalr`, `bal`/`bgezal`/`bltzal`): run until it returns to the
    /// instruction after the call (after the delay slot when delay slots are
    /// on). `None` means an ordinary single step does the job.
    pub fn step_over_goal(&self) -> Option<Goal> {
        let ins = self.current_instruction()?;
        if !ins.op.links() {
            return None;
        }
        // The mode fixed at the last load/reset, which `step` links with (a
        // changed `config.delay_slots` only applies from the next reset).
        let after = if self.delay_slots_active() { 8 } else { 4 };
        Some(Goal::Return { addr: self.cpu.pc.wrapping_add(after), sp: self.cpu.reg(SP) })
    }

    /// The goal for **Step Out**: run until the current function returns.
    pub fn step_out_goal(&self) -> Goal {
        Goal::Out { depth: 0 }
    }

    /// Check `goal` before executing the instruction at the PC. Returns true
    /// when the goal is reached (stop *before* executing that instruction).
    /// Otherwise updates the goal for the instruction about to execute (call
    /// depth for [`Goal::Out`]); call it exactly once per executed instruction.
    pub fn goal_reached(&self, goal: &mut Goal) -> bool {
        match *goal {
            Goal::Return { addr, sp } => self.cpu.pc == addr && !self.cpu.in_delay_slot && self.cpu.reg(SP) >= sp,
            Goal::Out { depth } => {
                let Some(ins) = decode(self.mem.peek_u32(self.cpu.pc)) else { return false };
                if ins.op.links() {
                    *goal = Goal::Out { depth: depth + 1 };
                } else if ins.op == Op::Jr && ins.rs() == RA {
                    if depth == 0 {
                        // This `jr $ra` returns from the function we are leaving:
                        // stop where it lands, once the frame has been popped.
                        *goal = Goal::Return { addr: self.cpu.reg(RA), sp: self.cpu.reg(SP) };
                    } else {
                        *goal = Goal::Out { depth: depth - 1 };
                    }
                }
                false
            }
        }
    }

    /// Whether the CPU would execute the word at `addr` (rather than halting with
    /// "dropped off the end" or "attempt to execute non-instruction"), following
    /// DESIGN 4.2: the program has an instruction there, or self-modifying code
    /// is on and the address's memory page is mapped (in any segment; a zero
    /// word executes as `nop`), except that an all-zero word at the end of the
    /// user text counts as never written, so execution still drops off the end.
    ///
    /// This is the one implementation of the rule: the fetch stage calls it, and
    /// views should too, so that what they show matches what the next step
    /// does. Alignment and range faults (AdEL) are not considered here.
    #[inline]
    pub fn is_executable(&self, addr: u32) -> bool {
        if self.code.has(addr) {
            return true;
        }
        self.mem.allow_text_write
            && self.mem.is_mapped(addr)
            && (addr != self.user_text_end || self.mem.peek_u32(addr) != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembler::{AsmOptions, assemble};
    use crate::machine::StepOutcome;
    use crate::{MachineConfig, isa::registers::V0};
    use std::sync::Arc;

    const RECURSIVE: &str = "
        .text
main:   li   $a0, 4
        jal  fact
        move $s0, $v0
        li   $v0, 10
        syscall
fact:   addi $sp, $sp, -8
        sw   $ra, 4($sp)
        sw   $a0, 0($sp)
        li   $v0, 1
        blez $a0, done
        addi $a0, $a0, -1
        jal  fact
        lw   $a0, 0($sp)
        mul  $v0, $v0, $a0
done:   lw   $ra, 4($sp)
        addi $sp, $sp, 8
        jr   $ra
";

    fn machine(delay_slots: bool) -> Machine {
        let program = assemble(RECURSIVE, &AsmOptions { delay_slots, ..Default::default() }).unwrap();
        let mut m = Machine::new(MachineConfig { delay_slots, ..Default::default() });
        m.load(Arc::new(program));
        m
    }

    /// Run with `goal` checked before every instruction; returns the instructions executed.
    fn run_to(m: &mut Machine, mut goal: Goal) -> u64 {
        let mut n = 0;
        while !m.goal_reached(&mut goal) {
            assert!(matches!(m.step(), StepOutcome::Executed), "{:?}", m.status);
            n += 1;
            assert!(n < 10_000);
        }
        n
    }

    #[test]
    fn step_over_a_recursive_call_stops_after_the_outermost_return() {
        let mut m = machine(false);
        m.step(); // li $a0, 4
        let goal = m.step_over_goal().expect("jal is a call");
        let call_pc = m.cpu.pc;
        run_to(&mut m, goal);
        assert_eq!(m.cpu.pc, call_pc + 4, "stopped at the instruction after the call");
        assert_eq!(m.cpu.reg(V0), 24, "4! computed");
        assert_eq!(m.cpu.reg(SP), crate::layout::SP_INIT);
    }

    #[test]
    fn step_over_is_none_for_ordinary_instructions() {
        let m = machine(false);
        assert_eq!(m.step_over_goal(), None);
    }

    #[test]
    fn step_out_returns_to_the_caller_from_inside_recursion() {
        let mut m = machine(false);
        // Enter fact twice (depth 2), then step out of the inner call.
        let mut seen = 0;
        while seen < 2 {
            if m.current_instruction().map(|i| i.op) == Some(Op::Jal) {
                seen += 1;
            }
            m.step();
        }
        let sp_inner = m.cpu.reg(SP);
        let goal = m.step_out_goal();
        run_to(&mut m, goal);
        // Back in the outer activation, just after its `jal fact`, with the inner frame popped.
        assert_eq!(m.cpu.reg(SP), sp_inner);
        assert_eq!(m.current_instruction().map(|i| i.op), Some(Op::Lw));
        assert_eq!(m.cpu.reg(V0), 6, "3! returned to the activation computing 4!");
    }

    #[test]
    fn step_over_with_delay_slots_skips_the_slot() {
        let mut m = machine(true);
        m.step(); // li $a0, 4 (a single addiu)
        let call_pc = m.cpu.pc;
        let goal = m.step_over_goal().unwrap();
        assert_eq!(goal, Goal::Return { addr: call_pc + 8, sp: crate::layout::SP_INIT });
    }

    #[test]
    fn step_over_follows_the_delay_slot_mode_of_the_loaded_program() {
        // Changing the setting takes effect at the next reset; until then the
        // call still links (and returns) to pc + 4.
        let mut m = machine(false);
        m.step();
        let call_pc = m.cpu.pc;
        m.set_config(MachineConfig { delay_slots: true, ..m.config.clone() });
        assert!(m.config.delay_slots && !m.delay_slots_active());
        let goal = m.step_over_goal().unwrap();
        assert_eq!(goal, Goal::Return { addr: call_pc + 4, sp: crate::layout::SP_INIT });
        run_to(&mut m, goal);
        assert_eq!(m.cpu.pc, call_pc + 4);
        assert_eq!(m.cpu.reg(V0), 24);
    }

    #[test]
    fn executability_matches_fetch() {
        let m = machine(false);
        let (start, end) = m.program.as_ref().unwrap().user_text_range().unwrap();
        assert!(m.is_executable(start));
        assert!(!m.is_executable(end));
        assert!(!m.is_executable(crate::layout::DATA_BASE));
    }
}
