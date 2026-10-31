//! Machine tab model (RC §7.1): what each part of the data path shows for the
//! instruction at the PC, the write-back loop, the alert, the memory segment
//! strip and the bus line.
//!
//! [`build`] is pure: it reads the machine, the run situation and the preview
//! of the next instruction (`Machine::preview_next`, which the panel caches
//! per snapshot) and returns the texts and kinds `machine.rs` paints. The
//! presentations follow the RC §7.1 table: the next instruction while paused
//! (with its write-back), a snapshot while running, a memory fault that
//! stopped the program, the PC inside data, a bad jump, the other halts, and
//! the kernel handler.

use crate::panels::code_view::hints::fmt_value;
use crate::panels::code_view::story::{function_name, line_at, statement};
use crate::panels::inspector::analysis::{self, RegRef};
use crate::run_loop::group_thousands;
use crate::run_state::{Phase, RunSituation, Stop};
use mips_core::isa::registers::{RA, cp0_name, gpr_display};
use mips_core::isa::{DisasmOptions, Instr, Op, decode, disassemble};
use mips_core::layout::{
    EXCEPTION_HANDLER, EXTERN_BASE, HEAP_BASE, KDATA_BASE, KTEXT_BASE, MMIO_BASE, STACK_REGION, Segment, TEXT_BASE,
};
use mips_core::machine::ControlTransfer;
use mips_core::{ExceptionCause, Machine, Preview, RegSlot, Status};

// ---- Verbatim texts (RC §7.1).

/// The tail of the lead while paused.
pub const NEXT_TAIL: &str = "the parts it uses light up";
/// The tail of a halted program's lead.
pub const HALTED_TAIL: &str = "nothing more will be fetched";
/// The tail of a memory fault that stopped the program.
pub const FAULTED_TAIL: &str = "the address check failed before memory";
/// The tail of a memory fault the next step will raise.
pub const FAULTS_NEXT_TAIL: &str = "the address check will fail before memory";
/// The tail while the PC is inside data.
pub const EDGE_TAIL: &str = "the CPU is about to run your data as code";
/// The tail of `eret`.
pub const ERET_TAIL: &str = "jumps to EPC and clears EXL";
/// The right half of the bus line.
pub const HOVER_HINT: &str = "Hover a part for its reference";
/// The bus line without a transfer.
pub const BUS_IDLE: &str = "Bus: idle";
/// The bus line of a halted program.
pub const BUS_HALTED: &str = "Bus: idle · Reset (F12) runs it again";
/// The bus line of a blocked access.
pub const BUS_BLOCKED: &str = "Bus: no transfer (blocked)";
/// The value of an unused part.
pub const NONE: &str = "—";
/// The Instr value when nothing is fetched.
pub const NOTHING_FETCHED: &str = "— none —";
/// The CP0 value of `eret`.
pub const ERET_CP0: &str = "EPC · EXL";
/// The lead without a program.
pub const IDLE_LEAD: &str = "No program loaded";
/// The tail without a program.
pub const IDLE_TAIL: &str = "assemble (F3) and the parts each instruction uses light up here";

/// How a box is drawn (RC §7.1): CPU part, memory part, faulting, unused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxKind {
    Cpu,
    Mem,
    Bad,
    Off,
}

/// A part of the data path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Pc,
    Instr,
    Regs,
    /// Replaces `Regs` for `mfc0`, `mtc0` and `eret`.
    Cp0,
    Alu,
    DataMem,
}

impl Part {
    /// The box's name.
    pub fn name(self) -> &'static str {
        match self {
            Part::Pc => "PC",
            Part::Instr => "Instr",
            Part::Regs => "Regs",
            Part::Cp0 => "CP0",
            Part::Alu => "ALU",
            Part::DataMem => "Data mem",
        }
    }

    /// The name in the narrow strip's mini path.
    pub fn short_name(self) -> &'static str {
        match self {
            Part::DataMem => "Mem",
            other => other.name(),
        }
    }

    /// The Reference topic a click opens.
    pub fn topic(self) -> &'static str {
        match self {
            Part::Pc | Part::Instr | Part::Alu => "instruction-formats",
            Part::Regs => "registers-and-conventions",
            Part::Cp0 => "exceptions-and-interrupts",
            Part::DataMem => "memory-layout",
        }
    }
}

/// One box of the path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathBox {
    pub part: Part,
    pub value: String,
    pub kind: BoxKind,
}

/// A box of the segment strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SegKind {
    /// The reserved area below `.text` (shown as `0`).
    Reserved,
    Text,
    /// `.data` (with `.extern` and the `$gp` area).
    Data,
    /// `sbrk` memory up to the heap pointer.
    Heap,
    /// Between the heap pointer and the stack.
    Free,
    Stack,
    KText,
    KData,
    Mmio,
}

impl SegKind {
    /// The box's name.
    pub fn name(self) -> &'static str {
        match self {
            SegKind::Reserved => "0",
            SegKind::Text => ".text",
            SegKind::Data => ".data",
            SegKind::Heap => "heap",
            SegKind::Free => "free",
            SegKind::Stack => "stack",
            SegKind::KText => ".ktext",
            SegKind::KData => ".kdata",
            SegKind::Mmio => "MMIO",
        }
    }

    /// The name in running text (the bus line).
    pub fn word(self) -> &'static str {
        match self {
            SegKind::Reserved => "reserved",
            other => other.name(),
        }
    }

    /// What lives there (the box's tooltip).
    pub fn description(self) -> &'static str {
        match self {
            SegKind::Reserved => "Reserved: no program may read, write or run anything below .text.",
            SegKind::Text => "Your program's instructions (read-only while it runs).",
            SegKind::Data => "Global variables from .data (and .extern, around $gp).",
            SegKind::Heap => "Memory handed out by sbrk (syscall 9); it grows upward.",
            SegKind::Free => "Unused space between the heap and the stack.",
            SegKind::Stack => "The stack: it grows down from 0x7fffeffc, and $sp points at its top.",
            SegKind::KText => "Kernel code: the exception handler starts at 0x80000180.",
            SegKind::KData => "Kernel data, for the exception handler.",
            SegKind::Mmio => "Memory-mapped devices: the keyboard and display registers.",
        }
    }

    /// Flex weight in the strip (`free` takes two shares).
    pub fn grow(self) -> f32 {
        if self == SegKind::Free { 2.0 } else { 1.0 }
    }

    /// The box an address falls in (`heap_ptr` splits heap from free space).
    pub fn of(addr: u32, heap_ptr: u32) -> SegKind {
        match Segment::of(addr) {
            Segment::Reserved => SegKind::Reserved,
            Segment::Text => SegKind::Text,
            Segment::Extern | Segment::Data => SegKind::Data,
            Segment::Heap if addr < heap_ptr => SegKind::Heap,
            Segment::Heap => SegKind::Free,
            Segment::Stack => SegKind::Stack,
            Segment::KText => SegKind::KText,
            Segment::KData => SegKind::KData,
            Segment::Mmio => SegKind::Mmio,
        }
    }

    /// The addresses the box covers.
    pub fn range(self, heap_ptr: u32) -> (u32, u32) {
        let heap_ptr = heap_ptr.clamp(HEAP_BASE, STACK_REGION);
        match self {
            SegKind::Reserved => (0, TEXT_BASE - 1),
            SegKind::Text => (TEXT_BASE, EXTERN_BASE - 1),
            SegKind::Data => (EXTERN_BASE, HEAP_BASE - 1),
            SegKind::Heap => (HEAP_BASE, heap_ptr.saturating_sub(1).max(HEAP_BASE)),
            SegKind::Free => (heap_ptr, STACK_REGION - 1),
            SegKind::Stack => (STACK_REGION, KTEXT_BASE - 1),
            SegKind::KText => (KTEXT_BASE, KDATA_BASE - 1),
            SegKind::KData => (KDATA_BASE, MMIO_BASE - 1),
            SegKind::Mmio => (MMIO_BASE, u32::MAX),
        }
    }
}

/// How a segment box is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SegState {
    Normal,
    /// The access goes here (or the PC is here): `label` border on `hi_bg`.
    Hot,
    /// Blocked or not code: `error` border on `error_bg`.
    Bad,
}

/// One box of the segment strip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegBox {
    pub kind: SegKind,
    /// The name with its suffix (` ←`, ` ← PC`, ` ✕`).
    pub label: String,
    pub state: SegState,
    /// The addresses it covers (inclusive).
    pub range: (u32, u32),
}

impl SegBox {
    /// The box's tooltip: its range and what lives there.
    pub fn tooltip(&self) -> String {
        let (start, end) = self.range;
        format!("{}: {start:#010x}–{end:#010x}\n{}", self.kind.word(), self.kind.description())
    }
}

/// The write-back loop under the path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteBack {
    /// `$a0`.
    pub reg: String,
    /// `2`.
    pub value: String,
}

impl WriteBack {
    /// `↺ write back $a0 ← 2`.
    pub fn text(&self) -> String {
        format!("↺ write back {} ← {}", self.reg, self.value)
    }
}

/// Which row of the RC §7.1 table the model follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Presentation {
    /// No program.
    Idle,
    /// Paused before the instruction at the PC (also ready, waiting, and
    /// running slower than the snapshot speed).
    Next,
    /// Running fast: the values are a snapshot.
    Snapshot,
    /// A memory fault stopped the program.
    Faulted,
    /// The PC is inside data, not yet run.
    Edge,
    /// A jump sent the PC where nothing can be fetched.
    BadJump,
    /// Finished or stopped by any other error.
    Halted,
}

/// What the Machine tab shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MachineModel {
    pub presentation: Presentation,
    /// `Next:`, `Snapshot:`, `Faulted:`, `PC is in`, `Stopped:`, `Stopped after`, …
    pub lead: String,
    /// The instruction (Mono 600); empty when there is none.
    pub inst: String,
    /// The instruction is drawn in `error`.
    pub inst_bad: bool,
    pub tail: String,
    /// PC, Instr, Regs (or CP0), ALU, Data mem.
    pub path: Vec<PathBox>,
    pub write_back: Option<WriteBack>,
    pub alert: Option<String>,
    pub segments: Vec<SegBox>,
    pub bus: String,
    /// The PC the boxes describe.
    pub pc: u32,
    /// What the ALU does, for its tooltip (`adds`, `computes the address $sp + 0`).
    pub alu_what: String,
}

impl MachineModel {
    /// The box of a part, if the path has it.
    #[cfg(test)]
    pub fn part(&self, part: Part) -> Option<&PathBox> {
        self.path.iter().find(|b| b.part == part)
    }

    /// Index of the last box that is not off (the write-back bracket's end).
    pub fn last_active(&self) -> Option<usize> {
        self.path.iter().rposition(|b| b.kind != BoxKind::Off)
    }

    /// The lead line as one string: `{lead} {inst} — {tail}`.
    pub fn lead_line(&self) -> String {
        let mut out = self.lead.clone();
        if !self.inst.is_empty() {
            out.push(' ');
            out.push_str(&self.inst);
        }
        if !self.tail.is_empty() {
            out.push_str(" — ");
            out.push_str(&self.tail);
        }
        out
    }

    /// The tooltip of a part.
    pub fn tooltip(&self, part: Part) -> String {
        match part {
            Part::Pc => format!("Program counter: the address of the next instruction ({:#010x}).", self.pc),
            Part::Instr => {
                "Instruction memory: the word fetched at the PC, split into fields in the Inspector.".to_string()
            }
            Part::Regs => {
                "Register file: reads up to two source registers; the result is written back at the end.".to_string()
            }
            Part::Cp0 => "Coprocessor 0: exception state (Status, Cause, EPC, BadVAddr).".to_string(),
            Part::Alu => format!(
                "Arithmetic/logic unit: {}. Loads and stores add the offset to the base register here.",
                self.alu_what
            ),
            Part::DataMem => {
                "Data memory: loads read here and stores write here; other instructions skip it.".to_string()
            }
        }
    }
}

/// Options of [`build_with`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BuildOptions {
    /// Register names (`$t0`) rather than numbers (`$8`).
    pub reg_names: bool,
    /// Running fast enough that views show snapshots (`RunView::live`).
    pub live: bool,
}

impl Default for BuildOptions {
    fn default() -> Self {
        Self { reg_names: true, live: true }
    }
}

/// The model of the Machine tab, with register names and a running program
/// treated as live (see [`build_with`]).
#[cfg(test)]
pub fn build(machine: &Machine, situation: &RunSituation, preview: Option<&Preview>) -> MachineModel {
    build_with(machine, situation, preview, BuildOptions::default())
}

/// The model of the Machine tab for `machine` in `situation`, with `preview`
/// the effect of the instruction at the PC (`Machine::preview_next`).
pub fn build_with(
    machine: &Machine,
    situation: &RunSituation,
    preview: Option<&Preview>,
    opts: BuildOptions,
) -> MachineModel {
    let b = Builder { m: machine, names: opts.reg_names };
    if machine.program.is_none() || machine.status == Status::Idle {
        return b.idle();
    }
    match &situation.phase {
        Phase::Running { .. } => b.next(preview, opts.live, true),
        Phase::Finished { exit2, .. } => {
            let inst = if *exit2 { "syscall 17 (exit2)" } else { "syscall (exit)" };
            b.halted("Stopped after", inst.to_string(), machine.cpu.pc)
        }
        Phase::DroppedOff => b.halted("Stopped after", "the last instruction".to_string(), machine.cpu.pc),
        Phase::Stopped(stop) => b.stopped(stop),
        Phase::Idle | Phase::Ready | Phase::Paused | Phase::Waiting(_) => match &machine.status {
            // A situation older than the machine (tests, the first frame).
            Status::Halted(_) => b.halted("Stopped at", statement(machine, machine.cpu.pc), machine.cpu.pc),
            _ => b.next(preview, false, false),
        },
    }
}

/// `…0068`: the last four hex digits.
fn short_pc(pc: u32) -> String {
    format!("…{:04x}", pc & 0xffff)
}

/// `1001 0004`: all eight hex digits in two groups.
fn full_pc(pc: u32) -> String {
    format!("{:04x} {:04x}", pc >> 16, pc & 0xffff)
}

/// `+4`, `-8`.
fn offset_text(off: i32) -> String {
    if off < 0 { format!("-{}", off.unsigned_abs()) } else { format!("+{off}") }
}

/// A short form of a register for the Regs box (`$sp`, `$f2`, `HI`).
fn reg_text(r: RegRef, names: bool) -> Option<String> {
    match r {
        RegRef::Gpr(0) => None,
        RegRef::Gpr(i) => Some(gpr_display(i, names)),
        RegRef::Single(i) | RegRef::FprWord(i) => Some(format!("$f{}", i & 31)),
        RegRef::Double(i) => Some(format!("$f{}", i & 30)),
        RegRef::Hi => Some("HI".to_string()),
        RegRef::Lo => Some("LO".to_string()),
        RegRef::Fcc(_) | RegRef::Cp0(_) => None,
    }
}

/// The memory access of an instruction: (address, store, value, size).
#[derive(Clone, Copy, Debug, PartialEq)]
struct Access {
    addr: u32,
    store: bool,
    value: u64,
    size: u32,
}

struct Builder<'a> {
    m: &'a Machine,
    names: bool,
}

impl Builder<'_> {
    fn heap_ptr(&self) -> u32 {
        self.m.sys.heap_ptr
    }

    fn handler(&self) -> bool {
        self.m.exception_handler_present()
    }

    fn reg(&self, i: usize) -> String {
        gpr_display(i, self.names)
    }

    /// The text of the instruction at `pc`: the source statement, or the
    /// disassembly for one word of a longer pseudo-instruction expansion.
    fn inst_text(&self, pc: u32) -> String {
        let program = self.m.program.as_deref();
        if let Some(entry) = program.and_then(|p| p.text_at(pc))
            && entry.expansion_len <= 1
        {
            return entry.source.clone();
        }
        match decode(self.m.mem.peek_u32(pc)) {
            Some(ins) => {
                let names = |a: u32| program.and_then(|p| p.label_at(a)).map(str::to_string);
                let opts = DisasmOptions { reg_names: self.names, symbols: Some(&names), ..Default::default() };
                disassemble(&ins, pc, &opts)
            }
            None => statement(self.m, pc),
        }
    }

    fn model(&self, presentation: Presentation, pc: u32) -> MachineModel {
        MachineModel {
            presentation,
            lead: String::new(),
            inst: String::new(),
            inst_bad: false,
            tail: String::new(),
            path: Vec::new(),
            write_back: None,
            alert: None,
            segments: segments(&[], self.heap_ptr()),
            bus: BUS_IDLE.to_string(),
            pc,
            alu_what: "not used by this instruction".to_string(),
        }
    }

    fn idle(&self) -> MachineModel {
        let mut model = self.model(Presentation::Idle, self.m.cpu.pc);
        model.lead = IDLE_LEAD.to_string();
        model.tail = IDLE_TAIL.to_string();
        model.path = off_path(NONE.to_string(), NONE.to_string());
        model
    }

    fn halted(&self, lead: &str, inst: String, pc: u32) -> MachineModel {
        let mut model = self.model(Presentation::Halted, pc);
        model.lead = lead.to_string();
        model.inst = inst;
        model.tail = HALTED_TAIL.to_string();
        model.path = off_path(short_pc(pc), NONE.to_string());
        model.bus = BUS_HALTED.to_string();
        model
    }

    fn stopped(&self, stop: &Stop) -> MachineModel {
        let m = self.m;
        match stop {
            Stop::MemFault { cause, pc, addr, text_store: false, .. } => self.faulted(*pc, *addr, *cause),
            Stop::BadJump { from, target } => self.bad_jump(*from, *target),
            Stop::InvalidSyscall { pc, service } => {
                self.halted("Stopped at", format!("syscall ($v0 = {service})"), *pc)
            }
            Stop::Break { pc, in_div: true, .. } => {
                self.halted("Stopped at", format!("break (inside {})", statement(m, *pc)), *pc)
            }
            Stop::MemFault { pc, .. }
            | Stop::Overflow { pc }
            | Stop::Trap { pc }
            | Stop::Break { pc, .. }
            | Stop::ReservedInstruction { pc }
            | Stop::Other { pc, .. } => self.halted("Stopped at", statement(m, *pc), *pc),
        }
    }

    /// The Regs (or CP0) box of `ins`.
    fn regs_box(&self, ins: &Instr) -> PathBox {
        match ins.op {
            Op::Eret => PathBox { part: Part::Cp0, value: ERET_CP0.to_string(), kind: BoxKind::Mem },
            Op::Mfc0 | Op::Mtc0 => {
                let n = ins.rd();
                let value = match cp0_name(n) {
                    "" => format!("${n}"),
                    name => name.to_string(),
                };
                PathBox { part: Part::Cp0, value, kind: BoxKind::Mem }
            }
            _ => {
                let reads: Vec<String> =
                    analysis::usage(ins).reads.into_iter().filter_map(|r| reg_text(r, self.names)).collect();
                if reads.is_empty() {
                    PathBox { part: Part::Regs, value: NONE.to_string(), kind: BoxKind::Off }
                } else {
                    PathBox { part: Part::Regs, value: reads.join(" "), kind: BoxKind::Cpu }
                }
            }
        }
    }

    /// The ALU box value and what it does (`None`: the ALU is not used).
    fn alu(&self, ins: &Instr, fault_addr: Option<u32>) -> Option<(String, String)> {
        use Op::*;
        let cpu = &self.m.cpu;
        if ins.op.is_load() || ins.op.is_store() {
            let off = offset_text(ins.simm());
            let what = format!("computes the address {} {} {}", self.reg(ins.rs()), &off[..1], &off[1..]);
            let value = match fault_addr {
                Some(addr) => format!("{off} = …{:04x}", addr & 0xffff),
                None => off,
            };
            return Some((value, what));
        }
        let gv = |r: usize| fmt_value(Some(RegSlot::Gpr(r as u8)), cpu.reg(r), None);
        let short = |a: &str, b: &str| a.len() + b.len() <= 6;
        // `{a} op {b} ?` when the values are short, else `op {b} ?` / `op ?`.
        let compare = |op: &str, a: String, b: Option<String>| {
            let text = match b {
                Some(b) if short(&a, &b) => format!("{a} {op} {b} ?"),
                Some(b) if b.len() <= 4 => format!("{op} {b} ?"),
                _ => format!("{op} ?"),
            };
            (text, "compares two values".to_string())
        };
        let (rs, rt) = (ins.rs(), ins.rt());
        let imm = || ins.simm().to_string();
        let uimm = || (ins.simm() as u32).to_string();
        let plain = |glyph: &str, what: &str| (glyph.to_string(), what.to_string());
        Some(match ins.op {
            _ if ins.word == 0 => return None,
            Add | Addu | Addi | Addiu | AddS | AddD => plain("+", "adds"),
            Sub | Subu | SubS | SubD => plain("−", "subtracts"),
            And | Andi => plain("&", "ANDs the bits"),
            Or | Ori => plain("|", "ORs the bits"),
            Xor | Xori => plain("^", "XORs the bits"),
            Nor => plain("~|", "NORs the bits"),
            Sll | Sllv => plain("<<", "shifts left"),
            Srl | Srlv | Sra | Srav | Rotr | Rotrv => plain(">>", "shifts right"),
            Lui => plain("<< 16", "moves the immediate into the upper half"),
            Mult | Multu | Mul | Madd | Maddu | Msub | Msubu | MulS | MulD => plain("×", "multiplies"),
            Div | Divu | DivS | DivD => plain("÷", "divides"),
            Slt | Sltu => compare("<", gv(rs), Some(gv(rt))),
            Slti => compare("<", gv(rs), Some(imm())),
            Sltiu => compare("<", gv(rs), Some(uimm())),
            Beq | Teq => compare("==", gv(rs), Some(gv(rt))),
            Bne | Tne => compare("!=", gv(rs), Some(gv(rt))),
            Tge | Tgeu => compare(">=", gv(rs), Some(gv(rt))),
            Tlt | Tltu => compare("<", gv(rs), Some(gv(rt))),
            Teqi => compare("==", gv(rs), Some(imm())),
            Tnei => compare("!=", gv(rs), Some(imm())),
            Tgei | Tgeiu => compare(">=", gv(rs), Some(imm())),
            Tlti | Tltiu => compare("<", gv(rs), Some(imm())),
            Blez => compare("<=", gv(rs), Some("0".to_string())),
            Bgtz => compare(">", gv(rs), Some("0".to_string())),
            Bltz | Bltzal => compare("<", gv(rs), Some("0".to_string())),
            Bgez | Bgezal => compare(">=", gv(rs), Some("0".to_string())),
            Movn => compare("!=", gv(rt), Some("0".to_string())),
            Movz => compare("==", gv(rt), Some("0".to_string())),
            CEqS | CEqD => compare("==", "a".to_string(), None),
            CLtS | CLtD => compare("<", "a".to_string(), None),
            CLeS | CLeD => compare("<=", "a".to_string(), None),
            Bc1t | Bc1f | Movf | Movt | MovfS | MovtS | MovfD | MovtD => plain("flag ?", "tests an FP condition flag"),
            MovnS | MovnD => compare("!=", gv(rt), Some("0".to_string())),
            MovzS | MovzD => compare("==", gv(rt), Some("0".to_string())),
            Clo | Clz => plain("count", "counts leading bits"),
            Seb | Seh | Wsbh | Ext | Ins => plain("bits", "rearranges bits"),
            SqrtS | SqrtD => plain("sqrt", "takes the square root"),
            AbsS | AbsD => plain("abs", "takes the absolute value"),
            NegS | NegD => plain("neg", "negates"),
            CvtSD | CvtSW | CvtDS | CvtDW | CvtWS | CvtWD => plain("cvt", "converts the number format"),
            RoundWS | TruncWS | CeilWS | FloorWS | RoundWD | TruncWD | CeilWD | FloorWD => {
                plain("round", "rounds to a whole number")
            }
            _ => return None,
        })
    }

    /// The access of `ins` at the PC: from the preview, else from the registers.
    fn access(&self, ins: &Instr, preview: Option<&Preview>) -> Option<Access> {
        if let Some(mem) = preview.and_then(|p| p.mem) {
            return Some(Access { addr: mem.addr, store: mem.store, value: mem.value, size: u32::from(mem.size) });
        }
        let a = analysis::mem_access(ins, &self.m.cpu)?;
        let value = if a.store {
            analysis::store_data(ins, &self.m.cpu).map_or(0, |(v, _)| v)
        } else {
            u64::from(self.m.mem.peek_u32(a.addr & !3))
        };
        Some(Access { addr: a.addr, store: a.store, value, size: a.size })
    }

    /// A value read or written on the bus.
    fn data_text(&self, access: &Access) -> String {
        if access.size == 8 { format!("{:016x}", access.value) } else { fmt_value(None, access.value as u32, None) }
    }

    /// Paused (or running) before the instruction at the PC.
    fn next(&self, preview: Option<&Preview>, live: bool, running: bool) -> MachineModel {
        let m = self.m;
        let pc = m.cpu.pc;
        let snapshot = running && live;
        let presentation = if snapshot { Presentation::Snapshot } else { Presentation::Next };
        if !Segment::of(pc).is_code() {
            return self.edge(preview);
        }
        let word = m.mem.peek_u32(pc);
        let Some(ins) = decode(word).filter(|_| preview.is_some() || m.is_executable(pc)) else {
            // Nothing to fetch here (past the end) or a word that is no instruction.
            let mut model = self.model(presentation, pc);
            model.lead = if snapshot { "Snapshot:" } else { "Next:" }.to_string();
            if m.is_executable(pc) {
                model.inst = format!("{word:#010x}");
                model.inst_bad = true;
                model.tail = "not a MIPS32 instruction".to_string();
                model.path = vec![
                    PathBox { part: Part::Pc, value: short_pc(pc), kind: BoxKind::Cpu },
                    PathBox { part: Part::Instr, value: format!("{word:08x}"), kind: BoxKind::Bad },
                ];
            } else {
                model.inst = "the last instruction".to_string();
                model.lead = "PC is past".to_string();
                model.tail = "the next step ends the program".to_string();
                model.path = vec![
                    PathBox { part: Part::Pc, value: short_pc(pc), kind: BoxKind::Cpu },
                    PathBox { part: Part::Instr, value: NOTHING_FETCHED.to_string(), kind: BoxKind::Off },
                ];
            }
            fill_off(&mut model.path);
            model.segments = segments(&[(SegKind::of(pc, self.heap_ptr()), SegState::Hot, "")], self.heap_ptr());
            return model;
        };
        let exception = preview.and_then(|p| p.exception);
        let access = self.access(&ins, preview);
        let mem_fault =
            matches!(exception, Some(ExceptionCause::AddressLoad | ExceptionCause::AddressStore)) && access.is_some();
        let mut model = self.model(presentation, pc);
        model.lead = if snapshot { "Snapshot:" } else { "Next:" }.to_string();
        model.inst = self.inst_text(pc);
        model.inst_bad = exception.is_some_and(|c| c != ExceptionCause::Syscall && c != ExceptionCause::Interrupt);
        model.tail = if ins.op == Op::Eret {
            ERET_TAIL.to_string()
        } else if mem_fault {
            FAULTS_NEXT_TAIL.to_string()
        } else if snapshot {
            match access {
                Some(a) if a.store => "writes memory".to_string(),
                Some(_) => "reads memory".to_string(),
                None => "no memory access".to_string(),
            }
        } else {
            NEXT_TAIL.to_string()
        };
        let (alu, alu_what) = match self.alu(&ins, access.filter(|_| mem_fault).map(|a| a.addr)) {
            Some((value, what)) => {
                let bad = mem_fault || matches!(exception, Some(ExceptionCause::Overflow | ExceptionCause::Trap));
                (PathBox { part: Part::Alu, value, kind: if bad { BoxKind::Bad } else { BoxKind::Cpu } }, what)
            }
            None => (PathBox { part: Part::Alu, value: NONE.to_string(), kind: BoxKind::Off }, model.alu_what.clone()),
        };
        model.alu_what = alu_what;
        let data = match (access, exception) {
            (Some(_), Some(c)) if mem_fault => {
                PathBox { part: Part::DataMem, value: format!("✕ {}", c.mnemonic()), kind: BoxKind::Bad }
            }
            (Some(a), _) => {
                let arrow = if a.store { "←" } else { "→" };
                PathBox { part: Part::DataMem, value: format!("{arrow} {}", self.data_text(&a)), kind: BoxKind::Mem }
            }
            (None, _) => PathBox { part: Part::DataMem, value: NONE.to_string(), kind: BoxKind::Off },
        };
        let instr_kind =
            if exception == Some(ExceptionCause::ReservedInstruction) { BoxKind::Bad } else { BoxKind::Cpu };
        model.path = vec![
            PathBox { part: Part::Pc, value: short_pc(pc), kind: BoxKind::Cpu },
            PathBox { part: Part::Instr, value: format!("{word:08x}"), kind: instr_kind },
            self.regs_box(&ins),
            alu,
            data,
        ];
        // Write-back: paused only.
        if !running
            && !mem_fault
            && let Some((r, v)) = preview.and_then(|p| {
                p.writes.iter().find_map(|&(slot, v)| match slot {
                    RegSlot::Gpr(r) if r != 0 => Some((r, v)),
                    _ => None,
                })
            })
        {
            let value = fmt_value(Some(RegSlot::Gpr(r)), v, Some(ins.op));
            model.write_back = Some(WriteBack { reg: self.reg(usize::from(r)), value });
        }
        // Segments and bus.
        let heap = self.heap_ptr();
        let pc_kind = SegKind::of(pc, heap);
        let mut marks: Vec<(SegKind, SegState, &'static str)> = Vec::new();
        match access {
            Some(a) => {
                let kind = SegKind::of(a.addr, heap);
                if mem_fault {
                    marks.push((kind, SegState::Bad, " ✕"));
                    model.bus = BUS_BLOCKED.to_string();
                    model.alert = Some(self.fault_alert(&ins, a.addr, a.store, true));
                } else {
                    marks.push((kind, SegState::Hot, " ←"));
                    let arrow = if a.store { "←" } else { "→" };
                    model.bus =
                        format!("Bus: address {:08x} ({}) {arrow} data {}", a.addr, kind.word(), self.data_text(&a));
                }
                if pc_kind == SegKind::KText {
                    marks.push((SegKind::KText, SegState::Normal, " ← PC"));
                }
            }
            None if pc_kind == SegKind::KText => marks.push((SegKind::KText, SegState::Hot, " ← PC")),
            None => marks.push((pc_kind, SegState::Hot, "")),
        }
        model.segments = segments(&marks, heap);
        model
    }

    /// The alert of a blocked load or store at `addr`.
    fn fault_alert(&self, ins: &Instr, addr: u32, store: bool, predicted: bool) -> String {
        let kind = if store { "Store" } else { "Load" };
        let access = analysis::mem_access(ins, &self.m.cpu);
        let align = access.map_or(4, |a| a.align);
        let size = access.map_or("word", |a| analysis::size_name(a.size));
        let why = if align > 1 && !addr.is_multiple_of(align) {
            format!("{addr:#010x} is not {size}-aligned")
        } else if addr < TEXT_BASE {
            format!("{addr:#010x} is below .text (reserved)")
        } else if store && Segment::of(addr).is_code() {
            format!("{addr:#010x} is in .text, which is read-only")
        } else {
            format!("{addr:#010x} cannot be accessed")
        };
        let nothing = match (store, predicted) {
            (true, false) => "Nothing was written",
            (false, false) => "Nothing was read",
            (true, true) => "Nothing will be written",
            (false, true) => "Nothing will be read",
        };
        let then = match (self.handler(), predicted) {
            (true, _) => format!("; the CPU will jump to the handler at {EXCEPTION_HANDLER:#010x}."),
            (false, false) => "; with no exception handler (.ktext) loaded, the program stopped.".to_string(),
            (false, true) => "; with no exception handler (.ktext) loaded, the program will stop.".to_string(),
        };
        format!("{kind} blocked: {why}. {nothing}{then}")
    }

    /// A memory fault stopped the program (no handler).
    fn faulted(&self, pc: u32, addr: u32, cause: ExceptionCause) -> MachineModel {
        let m = self.m;
        let mut model = self.model(Presentation::Faulted, pc);
        model.lead = "Faulted:".to_string();
        model.inst = self.inst_text(pc);
        model.inst_bad = true;
        model.tail = FAULTED_TAIL.to_string();
        let word = m.mem.peek_u32(pc);
        let ins = decode(word);
        let regs = ins.as_ref().map_or_else(
            || PathBox { part: Part::Regs, value: NONE.to_string(), kind: BoxKind::Off },
            |i| self.regs_box(i),
        );
        let (alu_value, what) = ins
            .as_ref()
            .and_then(|i| self.alu(i, Some(addr)))
            .unwrap_or_else(|| (format!("= …{:04x}", addr & 0xffff), "computes the address".to_string()));
        model.alu_what = what;
        model.path = vec![
            PathBox { part: Part::Pc, value: short_pc(pc), kind: BoxKind::Cpu },
            PathBox { part: Part::Instr, value: format!("{word:08x}"), kind: BoxKind::Cpu },
            regs,
            PathBox { part: Part::Alu, value: alu_value, kind: BoxKind::Bad },
            PathBox { part: Part::DataMem, value: format!("✕ {}", cause.mnemonic()), kind: BoxKind::Bad },
        ];
        let store = cause == ExceptionCause::AddressStore;
        model.alert = ins.as_ref().map(|i| self.fault_alert(i, addr, store, false));
        let heap = self.heap_ptr();
        let mut marks = vec![(SegKind::of(addr, heap), SegState::Bad, " ✕")];
        if SegKind::of(pc, heap) == SegKind::KText {
            marks.push((SegKind::KText, SegState::Normal, " ← PC"));
        }
        model.segments = segments(&marks, heap);
        model.bus = BUS_BLOCKED.to_string();
        model
    }

    /// `Last jump: jr $ra at 0x00401f40 (line 1,288)`.
    fn last_jump(&self, t: Option<ControlTransfer>) -> String {
        match t {
            Some(t) => {
                let line = line_at(self.m, t.from)
                    .map_or_else(String::new, |l| format!(" (line {})", group_thousands(u64::from(l.line))));
                format!("Last jump: {} at {:#010x}{line}", statement(self.m, t.from), t.from)
            }
            None => BUS_IDLE.to_string(),
        }
    }

    /// The register a `jr`/`jalr` jumped through.
    fn jump_reg(&self, t: &ControlTransfer) -> Option<usize> {
        decode(t.word).filter(|i| matches!(i.op, Op::Jr | Op::Jalr)).map(|i| i.rs())
    }

    /// The PC is inside data (paused before running it).
    fn edge(&self, preview: Option<&Preview>) -> MachineModel {
        let m = self.m;
        let pc = m.cpu.pc;
        let heap = self.heap_ptr();
        let kind = SegKind::of(pc, heap);
        let mut model = self.model(Presentation::Edge, pc);
        model.lead = "PC is in".to_string();
        model.inst = kind.word().to_string();
        model.inst_bad = true;
        model.tail = EDGE_TAIL.to_string();
        let word = m.mem.peek_u32(pc);
        model.path = vec![
            PathBox { part: Part::Pc, value: full_pc(pc), kind: BoxKind::Bad },
            PathBox { part: Part::Instr, value: format!("{word:08x}"), kind: BoxKind::Bad },
        ];
        fill_off(&mut model.path);
        let t = m.last_transfer();
        let first = match t {
            Some(t) => match self.jump_reg(&t) {
                Some(r) => {
                    format!("{} jumped to {pc:#010x} — {} held a data address.", statement(m, t.from), self.reg(r))
                }
                None => format!("{} jumped to {pc:#010x}, which holds data.", statement(m, t.from)),
            },
            None => format!("The PC reached {pc:#010x}, which holds data."),
        };
        let second = match preview {
            Some(p) if p.exception == Some(ExceptionCause::ReservedInstruction) => {
                "Running this word raises a Reserved Instruction exception.".to_string()
            }
            Some(_) => match decode(word) {
                Some(ins) => format!("The CPU will run it as {}.", disassemble(&ins, pc, &DisasmOptions::default())),
                None => "Running this word raises a Reserved Instruction exception.".to_string(),
            },
            None => "Running this word stops the program: it is not an instruction.".to_string(),
        };
        model.alert = Some(format!("{first} {second}"));
        model.segments = segments(&[(kind, SegState::Bad, " ← PC")], heap);
        model.bus = self.last_jump(t);
        model
    }

    /// A jump sent the PC where the fetch failed.
    fn bad_jump(&self, from: Option<ControlTransfer>, target: u32) -> MachineModel {
        let m = self.m;
        let heap = self.heap_ptr();
        let mut model = self.model(Presentation::BadJump, target);
        model.lead = "Stopped:".to_string();
        model.inst_bad = true;
        let reg = from.and_then(|t| self.jump_reg(&t));
        match from {
            Some(t) => {
                model.inst = statement(m, t.from);
                model.tail = match reg {
                    Some(r) => {
                        let v = if target == 0 { "0".to_string() } else { format!("{target:#010x}") };
                        format!("with {} = {v}", self.reg(r))
                    }
                    None => format!("to {target:#010x}"),
                };
            }
            None => {
                model.inst = "the PC".to_string();
                model.tail = format!("reached {target:#010x}");
            }
        }
        let fetch_fault = target < TEXT_BASE || !target.is_multiple_of(4);
        let instr = if fetch_fault {
            PathBox { part: Part::Instr, value: NOTHING_FETCHED.to_string(), kind: BoxKind::Bad }
        } else {
            PathBox { part: Part::Instr, value: format!("{:08x}", m.mem.peek_u32(target)), kind: BoxKind::Bad }
        };
        model.path = vec![PathBox { part: Part::Pc, value: full_pc(target), kind: BoxKind::Bad }, instr];
        fill_off(&mut model.path);
        let jumped = from.map_or_else(|| "The PC".to_string(), |t| statement(m, t.from));
        model.alert = Some(if target == 0 && reg == Some(RA) {
            let func = from.and_then(|t| function_name(m, t.from)).unwrap_or_else(|| "main".to_string());
            format!(
                "Fetching from address 0 raised AdEL — it’s below .text. {func} ended with jr $ra, but nothing \
                 called {func}, so $ra was 0. End with li $v0, 10 / syscall."
            )
        } else if target < TEXT_BASE {
            format!("Fetching from {target:#010x} raised AdEL — it’s below .text. {jumped} jumped there.")
        } else if !target.is_multiple_of(4) {
            format!("Fetching from {target:#010x} raised AdEL — it’s not a multiple of 4. {jumped} jumped there.")
        } else {
            format!(
                "{jumped} jumped to {target:#010x}, which is {} — not code, so the program stopped.",
                SegKind::of(target, heap).word()
            )
        });
        model.segments = segments(&[(SegKind::of(target, heap), SegState::Bad, " ← PC")], heap);
        model.bus = self.last_jump(from.or(m.last_transfer()));
        model
    }
}

/// Pad a path to its five boxes with unused parts.
fn fill_off(path: &mut Vec<PathBox>) {
    for part in [Part::Pc, Part::Instr, Part::Regs, Part::Alu, Part::DataMem] {
        if !path.iter().any(|b| b.part == part) {
            path.push(PathBox { part, value: NONE.to_string(), kind: BoxKind::Off });
        }
    }
}

/// Five unused boxes, with the PC and Instr values given.
fn off_path(pc: String, instr: String) -> Vec<PathBox> {
    let mut path = vec![
        PathBox { part: Part::Pc, value: pc, kind: BoxKind::Off },
        PathBox { part: Part::Instr, value: instr, kind: BoxKind::Off },
    ];
    fill_off(&mut path);
    path
}

/// The segment strip with `marks` (kind, state, suffix) applied: `.text
/// .data heap free stack MMIO`, with `0` in front for the reserved area
/// (MMIO then leaves), and `.ktext` / `.kdata` replacing MMIO when marked.
pub fn segments(marks: &[(SegKind, SegState, &str)], heap_ptr: u32) -> Vec<SegBox> {
    let marked = |k: SegKind| marks.iter().any(|m| m.0 == k);
    let mut kinds = Vec::new();
    if marked(SegKind::Reserved) {
        kinds.push(SegKind::Reserved);
    }
    kinds.extend([SegKind::Text, SegKind::Data, SegKind::Heap, SegKind::Free, SegKind::Stack]);
    let kernel: Vec<SegKind> = [SegKind::KText, SegKind::KData].into_iter().filter(|&k| marked(k)).collect();
    let mmio = marked(SegKind::Mmio) || (kernel.is_empty() && !marked(SegKind::Reserved));
    kinds.extend(kernel);
    if mmio {
        kinds.push(SegKind::Mmio);
    }
    kinds
        .into_iter()
        .map(|kind| {
            let mut state = SegState::Normal;
            let mut suffix = "";
            for &(_, s, sfx) in marks.iter().filter(|m| m.0 == kind) {
                state = state.max(s);
                // ` ← PC` says more than ` ←`.
                if suffix.is_empty() || sfx == " ← PC" {
                    suffix = sfx;
                }
            }
            SegBox { kind, label: format!("{}{suffix}", kind.name()), state, range: kind.range(heap_ptr) }
        })
        .collect()
}

#[cfg(test)]
mod tests;
