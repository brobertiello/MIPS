//! Fault context: what the faulting instruction was doing (RB §3.4).
//!
//! [`FaultContext::from_machine`] reads a machine stopped by a runtime error
//! and collects what the register and CP0 notes explain: the instruction at
//! the PC, its source line, the registers it read, the width and the
//! base + offset of a load or store, the bad address, the last control
//! transfer and whether a `break` belongs to a division pseudo-instruction.
//! Everything here is pure (no egui).

use mips_core::isa::{DisasmOptions, Instr, Op, Syntax, decode, disassemble};
use mips_core::machine::ControlTransfer;
use mips_core::{ExceptionCause, Halt, Machine, RuntimeError, SourceLoc, Status};

/// What the faulting instruction was doing (the registers it read, its width, address).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FaultContext {
    pub pc: u32,
    pub instruction: Option<String>,
    pub loc: Option<SourceLoc>,
    /// The registers it read.
    pub operands: Vec<u8>,
    /// Access width in bytes.
    pub width: Option<u8>,
    /// (base register, offset) of a load or store.
    pub base_offset: Option<(u8, i32)>,
    pub bad_vaddr: Option<u32>,
    pub last_transfer: Option<ControlTransfer>,
    /// A `break` inside a division pseudo-instruction.
    pub div_pseudo: bool,
}

impl FaultContext {
    /// The context of the runtime error the machine stopped with, if any.
    ///
    /// `instruction` is the disassembly of the word at the PC (`None` when the
    /// PC itself was bad: a fetch fault has no instruction); `loc` is its
    /// source line; `operands` are the general-purpose registers it reads, in
    /// source order (`$zero` included, so `teq $t1, $zero` reads both).
    pub fn from_machine(machine: &Machine) -> Option<FaultContext> {
        let Status::Halted(Halt::Error(e)) = &machine.status else { return None };
        let pc = e.pc;
        let program = machine.program.as_deref();
        let instr = if is_fetch_fault(e) { None } else { decode(machine.mem.peek_u32(pc)) };
        let instruction = instr.map(|i| {
            let lookup = |a: u32| program.and_then(|p| p.label_at(a)).map(str::to_string);
            let opts = DisasmOptions { reg_names: true, hex_imm: false, symbols: Some(&lookup) };
            disassemble(&i, pc, &opts)
        });
        let loc = program.and_then(|p| p.text_at(pc)).map(|t| t.loc);
        let width = instr.and_then(|i| access_width(i.op));
        let base_offset = width.and(instr).map(|i| (i.rs() as u8, i.simm()));
        Some(FaultContext {
            pc,
            instruction,
            loc,
            operands: instr.map(|i| operands(&i)).unwrap_or_default(),
            width,
            base_offset,
            bad_vaddr: e.bad_addr,
            last_transfer: machine.last_transfer(),
            div_pseudo: e.cause == Some(ExceptionCause::Breakpoint) && in_division_check(machine, pc),
        })
    }
}

/// The error happened while fetching the instruction at the PC (the PC itself
/// was bad), not while executing it: no cause (the PC reached a word that is
/// not an instruction), or an address or bus error on the PC.
pub fn is_fetch_fault(e: &RuntimeError) -> bool {
    match e.cause {
        None => true,
        Some(ExceptionCause::AddressLoad | ExceptionCause::BusInstruction) => e.bad_addr.is_none_or(|a| a == e.pc),
        Some(_) => false,
    }
}

/// The bytes a load or store accesses; `None` for every other instruction.
pub fn access_width(op: Op) -> Option<u8> {
    match op {
        Op::Lb | Op::Lbu | Op::Sb => Some(1),
        Op::Lh | Op::Lhu | Op::Sh => Some(2),
        Op::Ldc1 | Op::Sdc1 => Some(8),
        op if op.is_load() || op.is_store() => Some(4),
        _ => None,
    }
}

/// The general-purpose registers an instruction reads, in source order,
/// without repeats (`$zero` included).
pub fn operands(i: &Instr) -> Vec<u8> {
    let (rs, rt) = (i.rs() as u8, i.rt() as u8);
    let list: Vec<u8> = match i.op.syntax() {
        Syntax::RdRsRt | Syntax::RsRt | Syntax::RsRtLabel => vec![rs, rt],
        Syntax::RdRtRs => vec![rt, rs],
        Syntax::RdRtSa | Syntax::RdRt => vec![rt],
        Syntax::Rs | Syntax::RdRs | Syntax::RdRsCc | Syntax::RtRsImm | Syntax::RsImm | Syntax::RsLabel => vec![rs],
        Syntax::RtRsPosSize => vec![rs],
        Syntax::FdFsRt => vec![rt],
        // A store reads the value and the base; a load only the base.
        Syntax::RtMem if i.op.is_store() => vec![rt, rs],
        Syntax::RtMem | Syntax::FtMem => vec![rs],
        // mtc0 / mtc1 read their GPR.
        Syntax::RtCp0 if i.op == Op::Mtc0 => vec![rt],
        Syntax::RtFs if matches!(i.op, Op::Mtc1) => vec![rt],
        _ => Vec::new(),
    };
    let mut out = Vec::with_capacity(list.len());
    for r in list {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// The `break` at `pc` belongs to the expansion of a `div`/`divu`/`rem`/`remu`
/// that checks its divisor for zero.
pub fn in_division_check(machine: &Machine, pc: u32) -> bool {
    let Some(entry) = machine.program.as_deref().and_then(|p| p.text_at(pc)) else { return false };
    if !entry.is_expanded() {
        return false;
    }
    let mnemonic = entry.source.split_whitespace().next().unwrap_or("").to_ascii_lowercase();
    matches!(mnemonic.as_str(), "div" | "divu" | "rem" | "remu")
}

/// The register a division pseudo-instruction checks for zero: the `rX` of
/// the `bne rX, $zero, …` before the `break` at `pc` in the same expansion.
pub fn division_divisor(machine: &Machine, pc: u32) -> Option<u8> {
    let entry = machine.program.as_deref().and_then(|p| p.text_at(pc))?;
    let first = pc.wrapping_sub(4 * u32::from(entry.expansion_index));
    let mut addr = pc;
    while addr > first {
        addr -= 4;
        if let Some(i) = decode(machine.mem.peek_u32(addr))
            && i.op == Op::Bne
            && i.rt() == 0
        {
            return Some(i.rs() as u8);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::layout::TEXT_BASE;
    use mips_core::{AsmOptions, MachineConfig};
    use std::sync::Arc;

    /// Assemble `src`, load it and run until it stops.
    fn ran(src: &str) -> Machine {
        let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
        let mut machine = Machine::new(MachineConfig::default());
        machine.load(Arc::new(program));
        machine.run(10_000);
        machine
    }

    #[test]
    fn nothing_without_a_runtime_error() {
        assert_eq!(FaultContext::from_machine(&Machine::new(MachineConfig::default())), None);
        let m = ran("main: li $v0, 10\n syscall\n");
        assert!(matches!(m.status, Status::Halted(Halt::Exited { .. })));
        assert_eq!(FaultContext::from_machine(&m), None);
    }

    #[test]
    fn an_overflow_names_the_add_and_its_operands() {
        let m = ran("main: li $s2, 0x7fffffff\n li $v0, 1\n add $s2, $s2, $v0\n");
        let f = FaultContext::from_machine(&m).expect("stopped by an exception");
        assert_eq!(f.pc, TEXT_BASE + 12, "li 0x7fffffff takes two words");
        assert_eq!(f.instruction.as_deref(), Some("add $s2, $s2, $v0"));
        assert_eq!(f.loc.map(|l| l.line), Some(3));
        assert_eq!(f.operands, vec![18, 2]);
        assert_eq!((f.width, f.base_offset, f.div_pseudo), (None, None, false));
    }

    #[test]
    fn a_misaligned_store_has_width_base_and_offset() {
        let m = ran("main: li $t0, 0x10010002\n sw $ra, 4($t0)\n");
        let f = FaultContext::from_machine(&m).unwrap();
        assert_eq!(f.width, Some(4));
        assert_eq!(f.base_offset, Some((8, 4)));
        assert_eq!(f.bad_vaddr, Some(0x1001_0006));
        assert_eq!(f.operands, vec![31, 8], "a store reads the value and the base");
        let m = ran("main: li $t0, 0x10010001\n lh $t1, -2($t0)\n");
        let f = FaultContext::from_machine(&m).unwrap();
        assert_eq!((f.width, f.base_offset, f.operands.clone()), (Some(2), Some((8, -2)), vec![8]));
    }

    #[test]
    fn a_trap_reads_both_registers_including_zero() {
        let m = ran("main: li $t1, 0\n teq $t1, $zero\n");
        let f = FaultContext::from_machine(&m).unwrap();
        assert_eq!(f.instruction.as_deref(), Some("teq $t1, $zero"));
        assert_eq!(f.operands, vec![9, 0]);
    }

    #[test]
    fn a_bad_jump_has_no_instruction_but_the_last_transfer() {
        let m = ran("main: li $ra, 0\n jr $ra\n");
        let f = FaultContext::from_machine(&m).unwrap();
        assert_eq!((f.pc, f.instruction.clone(), f.loc), (0, None, None));
        let t = f.last_transfer.expect("the jr");
        assert_eq!((t.from, t.target), (TEXT_BASE + 4, 0));
        assert_eq!(decode(t.word).map(|i| i.op), Some(Op::Jr));
    }

    #[test]
    fn a_division_break_is_told_apart_from_a_user_break() {
        let m = ran("main: li $s0, 0\n li $v0, 7\n div $s1, $v0, $s0\n");
        let f = FaultContext::from_machine(&m).unwrap();
        assert!(f.div_pseudo);
        assert_eq!(f.instruction.as_deref(), Some("break"));
        assert_eq!(division_divisor(&m, f.pc), Some(16), "bne $s0, $zero checks the divisor");
        let m = ran("main: break 1\n");
        let f = FaultContext::from_machine(&m).unwrap();
        assert!(!f.div_pseudo);
        assert_eq!(division_divisor(&m, f.pc), None);
    }

    #[test]
    fn operand_lists_follow_the_syntax() {
        let i = |w: u32| decode(w).unwrap();
        // sllv $t0, $t1, $t2 reads rt ($t1) then rs ($t2).
        assert_eq!(operands(&i(0x0149_4004)), vec![9, 10]);
        // addi $t0, $t0, 1 reads $t0 once.
        assert_eq!(operands(&i(0x2108_0001)), vec![8]);
        // syscall reads nothing here.
        assert!(operands(&i(0x0000_000c)).is_empty());
        assert_eq!(access_width(Op::Sb), Some(1));
        assert_eq!(access_width(Op::Lwc1), Some(4));
        assert_eq!(access_width(Op::Sdc1), Some(8));
        assert_eq!(access_width(Op::Add), None);
    }
}
