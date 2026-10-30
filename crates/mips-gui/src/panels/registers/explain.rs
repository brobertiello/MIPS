//! Explanations of register values: the exception context of RB §3.4 (which
//! registers to outline as bad or as a warning, and the note that says why)
//! and the header note of RB §3.3. Everything here is pure (no egui).

use super::fault::{self, FaultContext};
use mips_core::cpu::status;
use mips_core::isa::registers::{CP0_STATUS, gpr_display};
use mips_core::isa::{Op, decode};
use mips_core::layout::{Segment, TEXT_BASE};
use mips_core::{ExceptionCause, Halt, Machine, Program, Status};

/// A register of the Registers tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RegId {
    Gpr(u8),
    Pc,
    Hi,
    Lo,
}

/// Which registers the state explains, and the note that explains them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RegContext {
    /// The header note (RB §3.3 "stopped by an exception" row), if the state has one.
    pub note: Option<String>,
    /// Outlined in `error`: what the faulting instruction read, and `pc`.
    pub bad: Vec<RegId>,
    /// Outlined in `warn`: what a silent division by zero left behind (D49).
    pub warn: Vec<RegId>,
}

impl RegContext {
    /// Whether `r` is outlined as bad.
    pub fn is_bad(&self, r: RegId) -> bool {
        self.bad.contains(&r)
    }

    /// Whether `r` is outlined as a warning.
    pub fn is_warn(&self, r: RegId) -> bool {
        self.warn.contains(&r)
    }

    fn mark_bad(&mut self, r: RegId) {
        if !self.bad.contains(&r) {
            self.bad.push(r);
        }
    }

    fn mark_warn(&mut self, r: RegId) {
        if !self.warn.contains(&r) {
            self.warn.push(r);
        }
    }
}

/// What the machine's state explains about its registers (RB §3.4):
/// after a runtime error the faulting instruction's registers, otherwise a
/// silent division by zero (`Machine::last_div_by_zero`, D49).
pub fn reg_context(machine: &Machine, names: bool) -> RegContext {
    match &machine.status {
        Status::Halted(Halt::Error(e)) => {
            let mut cx = RegContext::default();
            if e.cause.is_some() {
                cx.mark_bad(RegId::Pc);
            }
            if let Some(f) = FaultContext::from_machine(machine) {
                explain_fault(machine, e.cause, fault::is_fetch_fault(e), &f, names, &mut cx);
            }
            cx
        }
        _ => division_context(machine, names),
    }
}

/// `$t0` or `$8`.
fn reg(n: u8, names: bool) -> String {
    gpr_display(usize::from(n), names)
}

/// A target address the way the notes write it: decimal below 16, else hex.
fn address_text(a: u32) -> String {
    if a < 16 { a.to_string() } else { format!("0x{a:08x}") }
}

fn explain_fault(
    machine: &Machine,
    cause: Option<ExceptionCause>,
    fetch: bool,
    f: &FaultContext,
    names: bool,
    cx: &mut RegContext,
) {
    let cpu = &machine.cpu;
    if fetch {
        // A jump through a register sent the PC somewhere it could not fetch
        // from. Only when that jump is what brought the PC here: after a PC
        // edit or a fall-through the last transfer is an older, innocent one.
        if let Some(t) = f.last_transfer.filter(|t| t.target == f.pc)
            && let Some(i) = decode(t.word)
            && matches!(i.op, Op::Jr | Op::Jalr)
        {
            let rs = i.rs() as u8;
            cx.mark_bad(RegId::Gpr(rs));
            let (r, target) = (reg(rs, names), address_text(t.target));
            cx.note = Some(format!("{r} was {target}, so {} {r} jumped to address {target}", i.op.mnemonic()));
        }
        return;
    }
    let Some(i) = decode(machine.mem.peek_u32(f.pc)) else { return };
    match cause {
        Some(ExceptionCause::Overflow) => {
            let rd = match i.op {
                Op::Addi => i.rt() as u8,
                _ => i.rd() as u8,
            };
            cx.mark_bad(RegId::Gpr(rd));
            for &r in &f.operands {
                cx.mark_bad(RegId::Gpr(r));
            }
            let old = cpu.reg(usize::from(rd));
            let mn = i.op.mnemonic();
            let article = if mn.starts_with(['a', 'e', 'i', 'o', 'u']) { "an" } else { "a" };
            cx.note = Some(format!(
                "{} kept 0x{old:08x} ({}): {article} {mn} that overflows writes nothing",
                reg(rd, names),
                old as i32
            ));
        }
        Some(ExceptionCause::Trap) => {
            for &r in &f.operands {
                cx.mark_bad(RegId::Gpr(r));
            }
            cx.note = trap_note(machine, &i, names);
        }
        Some(ExceptionCause::Breakpoint) => {
            if f.div_pseudo {
                if let Some(r) = fault::division_divisor(machine, f.pc) {
                    cx.mark_bad(RegId::Gpr(r));
                    cx.note = Some(format!(
                        "{} = 0 is the divisor · the break ran before div, so HI/LO are untouched",
                        reg(r, names)
                    ));
                }
            } else if i.op == Op::Break {
                cx.note = Some(format!(
                    "break changes no registers · its code ({}) is inside the instruction word",
                    i.code()
                ));
            }
        }
        Some(ExceptionCause::AddressLoad | ExceptionCause::AddressStore | ExceptionCause::BusData) => {
            let Some((base, _)) = f.base_offset else { return };
            cx.mark_bad(RegId::Gpr(base));
            let addr = f.bad_vaddr.unwrap_or(0);
            let width = u32::from(f.width.unwrap_or(4));
            let segment = Segment::of(addr);
            let text_store = cause == Some(ExceptionCause::AddressStore)
                && addr.is_multiple_of(width)
                && addr >= TEXT_BASE
                && segment.is_code();
            if text_store {
                let value = cpu.reg(usize::from(base));
                let label = machine.program.as_deref().and_then(|p| label_near(p, value));
                let place = label.map(|l| format!(" ({l})")).unwrap_or_default();
                cx.note = Some(format!(
                    "{} = 0x{value:08x} points into {}{place} · the store was blocked",
                    reg(base, names),
                    segment.name()
                ));
            }
        }
        _ => {}
    }
}

/// "teq compared $t1 with $zero: 0 == 0, so it trapped".
fn trap_note(machine: &Machine, i: &mips_core::Instr, names: bool) -> Option<String> {
    let cpu = &machine.cpu;
    let a = cpu.reg(i.rs());
    let (op, unsigned) = match i.op {
        Op::Teq | Op::Teqi => ("==", false),
        Op::Tne | Op::Tnei => ("!=", false),
        Op::Tge | Op::Tgei => (">=", false),
        Op::Tgeu | Op::Tgeiu => (">=", true),
        Op::Tlt | Op::Tlti => ("<", false),
        Op::Tltu | Op::Tltiu => ("<", true),
        _ => return None,
    };
    let num = |v: u32| if unsigned { v.to_string() } else { (v as i32).to_string() };
    let rs = reg(i.rs() as u8, names);
    let mn = i.op.mnemonic();
    let (with, b) = match i.op.syntax() {
        mips_core::isa::Syntax::RsImm => {
            let imm = i.simm() as u32;
            (num(imm), imm)
        }
        _ => (reg(i.rt() as u8, names), cpu.reg(i.rt())),
    };
    Some(format!("{mn} compared {rs} with {with}: {} {op} {}, so it trapped", num(a), num(b)))
}

/// The label at `addr`, or the nearest label before it as `label+off`.
fn label_near(program: &Program, addr: u32) -> Option<String> {
    if let Some(l) = program.label_at(addr) {
        return Some(l.to_string());
    }
    let before = program.symbols.iter().filter(|s| s.addr <= addr && Segment::of(s.addr) == Segment::of(addr));
    let s = before.max_by_key(|s| s.addr)?;
    Some(format!("{}+{}", s.name, addr - s.addr))
}

/// The warn outlines and note of a division by zero that raised nothing:
/// HI and LO, plus the destination of an `mflo` / `mfhi` that read them after.
fn division_context(machine: &Machine, names: bool) -> RegContext {
    let mut cx = RegContext::default();
    let Some(div_pc) = machine.last_div_by_zero() else { return cx };
    cx.mark_warn(RegId::Hi);
    cx.mark_warn(RegId::Lo);
    let Some(div) = decode(machine.mem.peek_u32(div_pc)) else { return cx };
    let divisor = reg(div.rt() as u8, names);
    // The newest record of that division, then the first move from HI/LO after it.
    let newest = machine.trace.iter().rposition(|r| r.pc == div_pc);
    let start = newest.map_or(machine.trace.iter().len(), |i| i + 1);
    let read = machine.trace.iter().skip(start).find(|r| matches!(r.op, Some(Op::Mflo | Op::Mfhi)));
    let mut note = format!("div by {divisor} = 0 left HI and LO as they were");
    if let Some(r) = read
        && let Some(mv) = decode(r.word)
    {
        let rd = mv.rd() as u8;
        if rd != 0 {
            cx.mark_warn(RegId::Gpr(rd));
        }
        let old = if mv.op == Op::Mflo { machine.cpu.lo } else { machine.cpu.hi };
        note.push_str(&format!(" · {} copied the old {}", mv.op.mnemonic(), old as i32));
    }
    cx.note = Some(note);
    cx
}

// ---------------------------------------------------------------- header note (RB §3.3)

/// No program loaded.
pub const NOTE_NO_PROGRAM: &str = "no program loaded · these are the reset values · assemble (F3) to start";
/// A Step Over runs.
pub const NOTE_STEPPING_OVER: &str = "stepping over · live snapshot, refreshed 4× a second";
/// The program runs.
pub const NOTE_RUNNING: &str = "editing is off while running";
/// The PC is in the exception handler.
pub const NOTE_IN_HANDLER: &str = "pc is in .ktext — your exception handler";
/// Loaded or reset, nothing ran yet.
pub const NOTE_FRESH: &str = "fresh after Reset: only $gp, $sp and pc are set · nothing has run";
/// Everything else.
pub const NOTE_DEFAULT: &str = "changed last step are outlined · double-click a value to edit while paused";

/// What the header note depends on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteInputs {
    pub program: bool,
    pub stepping_over: bool,
    pub running: bool,
    /// The note of [`reg_context`].
    pub context: Option<String>,
    /// The PC is in `.ktext` with EXL = 1.
    pub in_handler: bool,
    /// No instruction has run since the program was loaded or reset.
    pub fresh: bool,
}

impl NoteInputs {
    /// The inputs of `machine`'s state (`running` / `stepping_over` come from the run loop).
    pub fn of(machine: &Machine, running: bool, stepping_over: bool, context: Option<String>) -> Self {
        let cpu = &machine.cpu;
        Self {
            program: machine.program.is_some(),
            stepping_over: running && stepping_over,
            running,
            context,
            in_handler: Segment::of(cpu.pc) == Segment::KText && cpu.cp0[CP0_STATUS] & status::EXL != 0,
            fresh: machine.stats.instructions == 0,
        }
    }
}

/// The header note: the first row of the RB §3.3 table that matches.
pub fn header_note(n: &NoteInputs) -> String {
    if !n.program {
        NOTE_NO_PROGRAM.into()
    } else if n.stepping_over {
        NOTE_STEPPING_OVER.into()
    } else if n.running {
        NOTE_RUNNING.into()
    } else if let Some(note) = &n.context {
        note.clone()
    } else if n.in_handler {
        NOTE_IN_HANDLER.into()
    } else if n.fresh {
        NOTE_FRESH.into()
    } else {
        NOTE_DEFAULT.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::{AsmOptions, MachineConfig};
    use std::sync::Arc;

    fn loaded(src: &str, config: MachineConfig) -> Machine {
        let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
        let mut machine = Machine::new(config);
        machine.load(Arc::new(program));
        machine
    }

    /// Run `src` until it stops; its register context with names.
    fn context_of(src: &str) -> RegContext {
        let mut m = loaded(src, MachineConfig::default());
        m.run(10_000);
        reg_context(&m, true)
    }

    use RegId::{Gpr, Hi, Lo, Pc};

    /// One row per line of the RB §3.4 table.
    #[test]
    fn the_exception_context_table() {
        // Ov: rd, rs, rt and pc; the note shows what rd kept.
        let cx = context_of("main: li $s2, 0x7233f000\n li $v0, 0x1c8cfc00\n add $s2, $s2, $v0\n");
        assert_eq!(cx.bad, vec![Pc, Gpr(18), Gpr(2)]);
        assert_eq!(cx.note.as_deref(), Some("$s2 kept 0x7233f000 (1916006400): an add that overflows writes nothing"));
        let cx = context_of("main: li $t0, 0x80000000\n li $t1, 1\n sub $t2, $t0, $t1\n");
        assert_eq!(cx.bad, vec![Pc, Gpr(10), Gpr(8), Gpr(9)]);
        assert!(cx.note.unwrap().ends_with("a sub that overflows writes nothing"));
        let cx = context_of("main: li $t0, 0x7fffffff\n addi $t3, $t0, 1\n");
        assert_eq!(cx.bad, vec![Pc, Gpr(11), Gpr(8)], "addi: rt, rs");
        assert!(cx.note.unwrap().starts_with("$t3 kept 0x00000000 (0): an addi"));

        // Tr: rs, rt (with $zero) and the comparison.
        let cx = context_of("main: li $t1, 0\n teq $t1, $zero\n");
        assert_eq!(cx.bad, vec![Pc, Gpr(9), Gpr(0)]);
        assert_eq!(cx.note.as_deref(), Some("teq compared $t1 with $zero: 0 == 0, so it trapped"));
        let cx = context_of("main: li $t1, -3\n tlti $t1, 5\n");
        assert_eq!(cx.note.as_deref(), Some("tlti compared $t1 with 5: -3 < 5, so it trapped"));
        let cx = context_of("main: li $t1, -3\n li $t2, 5\n tgeu $t1, $t2\n");
        assert_eq!(cx.note.as_deref(), Some("tgeu compared $t1 with $t2: 4294967293 >= 5, so it trapped"));

        // Bp from the user: no registers, the code.
        let cx = context_of("main: break 1\n");
        assert_eq!(cx.bad, vec![Pc]);
        assert_eq!(
            cx.note.as_deref(),
            Some("break changes no registers · its code (1) is inside the instruction word")
        );

        // Bp from the div pseudo-instruction: the divisor.
        let cx = context_of("main: li $s0, 0\n li $v0, 7\n div $s1, $v0, $s0\n");
        assert_eq!(cx.bad, vec![Pc, Gpr(16)]);
        assert_eq!(
            cx.note.as_deref(),
            Some("$s0 = 0 is the divisor · the break ran before div, so HI/LO are untouched")
        );

        // AdES into .text with self-modifying code off: the base and the label.
        let cx = context_of("main: la $t0, fact\n li $t1, 1\n sw $t1, 0($t0)\nfact: jr $ra\n");
        assert_eq!(cx.bad, vec![Pc, Gpr(8)]);
        assert_eq!(cx.note.as_deref(), Some("$t0 = 0x00400010 points into .text (fact) · the store was blocked"));

        // Misaligned: the base, no note.
        let cx = context_of("main: li $sp, 0x7fffeff6\n sw $ra, 4($sp)\n");
        assert_eq!((cx.bad, cx.note), (vec![Pc, Gpr(29)], None));

        // AdEL fetch after jr: the jump register.
        let cx = context_of("main: li $ra, 0\n jr $ra\n");
        assert_eq!(cx.bad, vec![Pc, Gpr(31)]);
        assert_eq!(cx.note.as_deref(), Some("$ra was 0, so jr $ra jumped to address 0"));
        let cx = context_of("main: li $t9, 0x00400002\n jalr $t9\n");
        assert_eq!(cx.note.as_deref(), Some("$t9 was 0x00400002, so jalr $t9 jumped to address 0x00400002"));

        // Any other cause: pc only, no note.
        let cx = context_of("main: li $v0, 99\n syscall\n");
        assert!(cx.note.is_none() && cx.warn.is_empty(), "{cx:?}");
    }

    #[test]
    fn an_older_jump_does_not_explain_a_bad_fetch() {
        // `jr $ra` returned to main; then the PC was edited to a misaligned
        // address: the fetch fault is not the jump's doing.
        let mut m = loaded("main: jal f\n li $v0, 10\n syscall\nf: jr $ra\n", MachineConfig::default());
        m.step();
        m.step();
        assert_eq!(m.last_transfer().map(|t| t.target), Some(m.cpu.pc), "jr $ra returned to main");
        m.edit_registers(&[(mips_core::RegTarget::Pc, 0x0040_0002)]);
        m.run(100);
        assert!(matches!(m.status, Status::Halted(Halt::Error(_))), "{:?}", m.status);
        assert_eq!(reg_context(&m, true), RegContext { note: None, bad: vec![Pc], warn: Vec::new() });
    }

    #[test]
    fn numbers_replace_names_when_names_are_off() {
        let mut m = loaded("main: li $t1, 0\n teq $t1, $zero\n", MachineConfig::default());
        m.run(100);
        assert_eq!(reg_context(&m, false).note.as_deref(), Some("teq compared $9 with $0: 0 == 0, so it trapped"));
    }

    #[test]
    fn a_silent_division_by_zero_warns_about_hi_lo_and_the_move() {
        let src = "main: li $t0, 6\n mtlo $t0\n li $s0, 0\n div $t1, $s0\n mflo $s1\n nop\n";
        let mut m = loaded(src, MachineConfig::default());
        for _ in 0..4 {
            m.step();
        }
        let cx = reg_context(&m, true);
        assert_eq!(cx.warn, vec![Hi, Lo]);
        assert_eq!(cx.note.as_deref(), Some("div by $s0 = 0 left HI and LO as they were"));
        assert!(cx.bad.is_empty());
        m.step();
        let cx = reg_context(&m, true);
        assert_eq!(cx.warn, vec![Hi, Lo, Gpr(17)]);
        assert_eq!(cx.note.as_deref(), Some("div by $s0 = 0 left HI and LO as they were · mflo copied the old 6"));
        // Nothing before the division.
        let mut m = loaded(src, MachineConfig::default());
        m.step();
        assert_eq!(reg_context(&m, true), RegContext::default());
    }

    /// One row per line of the RB §3.3 table, first match wins.
    #[test]
    fn the_header_note_table() {
        let all = NoteInputs {
            program: true,
            stepping_over: true,
            running: true,
            context: Some("context".into()),
            in_handler: true,
            fresh: true,
        };
        assert_eq!(header_note(&NoteInputs { program: false, ..all.clone() }), NOTE_NO_PROGRAM);
        assert_eq!(header_note(&all), NOTE_STEPPING_OVER);
        assert_eq!(header_note(&NoteInputs { stepping_over: false, ..all.clone() }), NOTE_RUNNING);
        let paused = NoteInputs { stepping_over: false, running: false, ..all.clone() };
        assert_eq!(header_note(&paused), "context");
        let paused = NoteInputs { context: None, ..paused };
        assert_eq!(header_note(&paused), NOTE_IN_HANDLER);
        let paused = NoteInputs { in_handler: false, ..paused };
        assert_eq!(header_note(&paused), NOTE_FRESH);
        assert_eq!(header_note(&NoteInputs { fresh: false, ..paused }), NOTE_DEFAULT);
    }

    #[test]
    fn note_inputs_read_the_machine() {
        let empty = Machine::new(MachineConfig::default());
        assert!(!NoteInputs::of(&empty, false, false, None).program);
        let mut m = loaded("main: nop\n nop\n", MachineConfig::default());
        let n = NoteInputs::of(&m, false, true, None);
        assert!(n.program && n.fresh && !n.in_handler && !n.stepping_over, "{n:?}");
        assert!(NoteInputs::of(&m, true, true, None).stepping_over);
        m.step();
        assert!(!NoteInputs::of(&m, false, false, None).fresh);
        m.cpu.pc = mips_core::layout::EXCEPTION_HANDLER;
        m.cpu.cp0[CP0_STATUS] |= status::EXL;
        assert!(NoteInputs::of(&m, false, false, None).in_handler);
    }
}
