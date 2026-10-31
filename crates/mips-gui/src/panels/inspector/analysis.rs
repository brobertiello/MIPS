//! Pure (GUI-free) analysis of one instruction for the Instruction Inspector:
//! which registers it reads and writes, the memory address a load or store
//! would touch, whether a branch would be taken with the current registers,
//! where control flow goes, and plain-language help for each encoding field.

use crate::format::{double_text, float_text, hex32};
use mips_core::cpu::CpuState;
use mips_core::isa::registers::{CP0_EPC, CP0_STATUS, RA, V0, cp0_name, gpr_display};
use mips_core::isa::{FieldSpan, Instr, Op};
use mips_core::layout::{Segment, TEXT_BASE};

/// A register (or flag) an instruction reads or writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegRef {
    /// General-purpose register `$0..$31`.
    Gpr(usize),
    /// FPU register used as a single-precision float.
    Single(usize),
    /// Even/odd FPU register pair used as a double (named by the even register).
    Double(usize),
    /// FPU register used as raw bits / a 32-bit integer (`mtc1`, `cvt.w.s`, ...).
    FprWord(usize),
    Hi,
    Lo,
    /// FPU condition flag 0..7.
    Fcc(usize),
    /// Coprocessor-0 register.
    Cp0(usize),
}

impl RegRef {
    /// Display name, e.g. `$t0`, `$f2`, `$f2/$f3`, `HI`, `FP flag 1`, `$12 (Status)`.
    pub fn name(self, reg_names: bool) -> String {
        match self {
            RegRef::Gpr(i) => gpr_display(i, reg_names),
            RegRef::Single(i) | RegRef::FprWord(i) => format!("$f{}", i & 31),
            RegRef::Double(i) => format!("$f{}/$f{}", i & 30, (i & 30) + 1),
            RegRef::Hi => "HI".to_string(),
            RegRef::Lo => "LO".to_string(),
            RegRef::Fcc(cc) => format!("FP flag {}", cc & 7),
            RegRef::Cp0(n) => match cp0_name(n) {
                "" => format!("CP0 ${n}"),
                name => format!("${n} ({name})"),
            },
        }
    }

    /// The register's current value as `(raw bits, readable form)`.
    pub fn value(self, cpu: &CpuState) -> (String, String) {
        match self {
            RegRef::Gpr(i) => int_parts(cpu.reg(i)),
            RegRef::Hi => int_parts(cpu.hi),
            RegRef::Lo => int_parts(cpu.lo),
            RegRef::FprWord(i) => int_parts(cpu.fpr[i & 31]),
            RegRef::Cp0(n) => (hex32(cpu.cp0[n & 31]), (cpu.cp0[n & 31]).to_string()),
            RegRef::Single(i) => (hex32(cpu.fpr[i & 31]), float_text(cpu.f32(i))),
            RegRef::Double(i) => {
                let even = i & 30;
                (format!("0x{:08x}_{:08x}", cpu.fpr[even + 1], cpu.fpr[even]), double_text(cpu.f64(even)))
            }
            RegRef::Fcc(cc) => {
                let set = cpu.fcc(cc);
                (u8::from(set).to_string(), if set { "true".into() } else { "false".into() })
            }
        }
    }

    /// True for `$zero`, whose writes are discarded.
    pub fn is_zero_register(self) -> bool {
        self == RegRef::Gpr(0)
    }
}

/// `0x0000000a` and `10` (with the unsigned value too when negative).
fn int_parts(v: u32) -> (String, String) {
    let readable = if (v as i32) < 0 { format!("{} (unsigned {v})", v as i32) } else { v.to_string() };
    (hex32(v), readable)
}

/// The registers an instruction reads and writes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub reads: Vec<RegRef>,
    pub writes: Vec<RegRef>,
}

/// Which registers `instr` reads and writes (in operand order, without duplicates).
pub fn usage(instr: &Instr) -> Usage {
    use Op::*;
    use RegRef::{Double, Fcc, FprWord, Gpr, Hi, Lo, Single};
    let rs = Gpr(instr.rs());
    let rt = Gpr(instr.rt());
    let rd = Gpr(instr.rd());
    let (fs, ft, fd) = (instr.fs(), instr.ft(), instr.fd());
    let cc_hi = Fcc(instr.cc_hi());
    let cc_lo = Fcc(instr.cc_lo());
    let (reads, writes): (Vec<RegRef>, Vec<RegRef>) = match instr.op {
        Add | Addu | Sub | Subu | And | Or | Xor | Nor | Slt | Sltu | Mul | Movn | Movz => (vec![rs, rt], vec![rd]),
        Sllv | Srlv | Srav | Rotrv => (vec![rt, rs], vec![rd]),
        Sll | Srl | Sra | Rotr => (vec![rt], vec![rd]),
        Mult | Multu | Div | Divu => (vec![rs, rt], vec![Hi, Lo]),
        Madd | Maddu | Msub | Msubu => (vec![rs, rt, Hi, Lo], vec![Hi, Lo]),
        Mfhi => (vec![Hi], vec![rd]),
        Mflo => (vec![Lo], vec![rd]),
        Mthi => (vec![rs], vec![Hi]),
        Mtlo => (vec![rs], vec![Lo]),
        Addi | Addiu | Slti | Sltiu | Andi | Ori | Xori => (vec![rs], vec![rt]),
        Lui => (vec![], vec![rt]),
        Movf | Movt => (vec![rs, cc_hi], vec![rd]),
        Clo | Clz => (vec![rs], vec![rd]),
        Seb | Seh | Wsbh => (vec![rt], vec![rd]),
        Ext => (vec![rs], vec![rt]),
        Ins => (vec![rs, rt], vec![rt]),
        Beq | Bne => (vec![rs, rt], vec![]),
        Blez | Bgtz | Bltz | Bgez => (vec![rs], vec![]),
        Bltzal | Bgezal => (vec![rs], vec![Gpr(RA)]),
        J => (vec![], vec![]),
        Jal => (vec![], vec![Gpr(RA)]),
        Jr => (vec![rs], vec![]),
        Jalr => (vec![rs], vec![rd]),
        Lb | Lbu | Lh | Lhu | Lw | Ll => (vec![rs], vec![rt]),
        Lwl | Lwr => (vec![rs, rt], vec![rt]),
        Sb | Sh | Sw | Swl | Swr => (vec![rs, rt], vec![]),
        Sc => (vec![rs, rt], vec![rt]),
        Teq | Tne | Tge | Tgeu | Tlt | Tltu => (vec![rs, rt], vec![]),
        Teqi | Tnei | Tgei | Tgeiu | Tlti | Tltiu => (vec![rs], vec![]),
        Syscall => (vec![Gpr(V0)], vec![]),
        Break => (vec![], vec![]),
        Eret => (vec![RegRef::Cp0(CP0_EPC)], vec![RegRef::Cp0(CP0_STATUS)]),
        Mfc0 => (vec![RegRef::Cp0(instr.rd())], vec![rt]),
        Mtc0 => (vec![rt], vec![RegRef::Cp0(instr.rd())]),
        Mfc1 => (vec![FprWord(fs)], vec![rt]),
        Mtc1 => (vec![rt], vec![FprWord(fs)]),
        Lwc1 => (vec![rs], vec![Single(ft)]),
        Ldc1 => (vec![rs], vec![Double(ft)]),
        Swc1 => (vec![rs, Single(ft)], vec![]),
        Sdc1 => (vec![rs, Double(ft)], vec![]),
        Bc1f | Bc1t => (vec![cc_hi], vec![]),
        AddS | SubS | MulS | DivS => (vec![Single(fs), Single(ft)], vec![Single(fd)]),
        AddD | SubD | MulD | DivD => (vec![Double(fs), Double(ft)], vec![Double(fd)]),
        SqrtS | AbsS | NegS | MovS => (vec![Single(fs)], vec![Single(fd)]),
        SqrtD | AbsD | NegD | MovD => (vec![Double(fs)], vec![Double(fd)]),
        MovfS | MovtS => (vec![Single(fs), cc_hi], vec![Single(fd)]),
        MovfD | MovtD => (vec![Double(fs), cc_hi], vec![Double(fd)]),
        MovzS | MovnS => (vec![Single(fs), rt], vec![Single(fd)]),
        MovzD | MovnD => (vec![Double(fs), rt], vec![Double(fd)]),
        CvtSD => (vec![Double(fs)], vec![Single(fd)]),
        CvtSW => (vec![FprWord(fs)], vec![Single(fd)]),
        CvtDS => (vec![Single(fs)], vec![Double(fd)]),
        CvtDW => (vec![FprWord(fs)], vec![Double(fd)]),
        CvtWS | RoundWS | TruncWS | CeilWS | FloorWS => (vec![Single(fs)], vec![FprWord(fd)]),
        CvtWD | RoundWD | TruncWD | CeilWD | FloorWD => (vec![Double(fs)], vec![FprWord(fd)]),
        CEqS | CLtS | CLeS => (vec![Single(fs), Single(ft)], vec![cc_lo]),
        CEqD | CLtD | CLeD => (vec![Double(fs), Double(ft)], vec![cc_lo]),
    };
    Usage { reads: dedup(reads), writes: dedup(writes) }
}

fn dedup(regs: Vec<RegRef>) -> Vec<RegRef> {
    let mut out: Vec<RegRef> = Vec::with_capacity(regs.len());
    for r in regs {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

/// The memory access a load or store would make with the current registers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemAccess {
    /// Base register number.
    pub base: usize,
    /// Sign-extended 16-bit offset.
    pub offset: i32,
    /// Current value of the base register.
    pub base_value: u32,
    /// Effective address: base + offset.
    pub addr: u32,
    /// Bytes transferred (8 for `ldc1`/`sdc1`).
    pub size: u32,
    /// Required alignment (1 for the unaligned helpers `lwl`/`lwr`/`swl`/`swr`).
    pub align: u32,
    pub store: bool,
}

/// Compute the effective address of a load/store; `None` for other instructions.
pub fn mem_access(instr: &Instr, cpu: &CpuState) -> Option<MemAccess> {
    use Op::*;
    let op = instr.op;
    if !op.is_load() && !op.is_store() {
        return None;
    }
    let (size, align) = match op {
        Lb | Lbu | Sb => (1, 1),
        Lh | Lhu | Sh => (2, 2),
        Lwl | Lwr | Swl | Swr => (4, 1),
        Ldc1 | Sdc1 => (8, 8),
        _ => (4, 4),
    };
    let base = instr.rs();
    let base_value = cpu.reg(base);
    let offset = instr.simm();
    Some(MemAccess {
        base,
        offset,
        base_value,
        addr: base_value.wrapping_add(offset as u32),
        size,
        align,
        store: op.is_store(),
    })
}

impl MemAccess {
    /// Why executing this access now would raise an exception, if it would.
    /// Mirrors the checks of the memory system: alignment, then the reserved
    /// region, then the read-only text segment.
    pub fn problem(&self, allow_text_write: bool) -> Option<String> {
        let (kind, exc) = if self.store { ("store", "AdES") } else { ("load", "AdEL") };
        if !self.addr.is_multiple_of(self.align) {
            return Some(format!(
                "{} is not a multiple of {}, so this {kind} would raise an address error exception ({exc}).",
                hex32(self.addr),
                self.align
            ));
        }
        if self.addr < TEXT_BASE {
            return Some(format!(
                "{} is in the reserved region below {}, so this {kind} would raise an address error exception ({exc}).",
                hex32(self.addr),
                hex32(TEXT_BASE)
            ));
        }
        if self.store && !allow_text_write && Segment::of(self.addr).is_code() {
            return Some(format!(
                "{} is in the text segment, which is read-only unless self-modifying code is enabled in \
                 Settings, so this store would raise an address error exception (AdES).",
                hex32(self.addr)
            ));
        }
        None
    }
}

/// The register value an integer load produces from the `raw` bits it reads
/// (sign- or zero-extended as the instruction specifies); `None` for other
/// instructions (including `lwl`/`lwr`, which merge bytes into the register).
pub fn extend_loaded(op: Op, raw: u32) -> Option<u32> {
    Some(match op {
        Op::Lb => raw as u8 as i8 as i32 as u32,
        Op::Lbu => raw & 0xff,
        Op::Lh => raw as u16 as i16 as i32 as u32,
        Op::Lhu => raw & 0xffff,
        Op::Lw | Op::Ll => raw,
        _ => return None,
    })
}

/// Whether a load sign-extends (`Some(true)`), zero-extends (`Some(false)`)
/// or does neither (`None`, full-width loads).
pub fn load_extension(op: Op) -> Option<bool> {
    match op {
        Op::Lb | Op::Lh => Some(true),
        Op::Lbu | Op::Lhu => Some(false),
        _ => None,
    }
}

/// `byte`, `halfword`, `word` or `doubleword`.
pub fn size_name(size: u32) -> &'static str {
    match size {
        1 => "byte",
        2 => "halfword",
        8 => "doubleword",
        _ => "word",
    }
}

/// The value a store would write (the low `size` bytes of the result), as
/// `(value, size in bytes)`; `None` for instructions that are not stores.
/// `swl`/`swr` report the whole register: they write only part of it,
/// depending on the address.
pub fn store_data(instr: &Instr, cpu: &CpuState) -> Option<(u64, u32)> {
    use Op::*;
    let rt = u64::from(cpu.reg(instr.rt()));
    Some(match instr.op {
        Sb => (rt & 0xff, 1),
        Sh => (rt & 0xffff, 2),
        Sw | Sc | Swl | Swr => (rt, 4),
        Swc1 => (u64::from(cpu.fpr[instr.ft() & 31]), 4),
        Sdc1 => (cpu.f64(instr.ft()).to_bits(), 8),
        _ => return None,
    })
}

/// What kind of decision an instruction makes from the current state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CondKind {
    /// Conditional branch: taken or not.
    Branch,
    /// Conditional move: moves or leaves the destination unchanged.
    Move,
    /// Conditional trap: raises a Trap exception or not.
    Trap,
}

/// A condition evaluated with the current registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Condition {
    pub kind: CondKind,
    /// The condition is true right now.
    pub holds: bool,
    /// The condition with the values substituted, e.g. `$t0 == $t1  (5 == 7)`.
    pub text: String,
}

/// Evaluate the condition of a branch, conditional move or trap with the
/// current registers; `None` for unconditional instructions.
pub fn condition(instr: &Instr, cpu: &CpuState, reg_names: bool) -> Option<Condition> {
    use Op::*;
    let name = |i: usize| gpr_display(i, reg_names);
    let (rs, rt) = (instr.rs(), instr.rt());
    let (vs, vt) = (cpu.reg(rs), cpu.reg(rt));
    let (ss, st) = (vs as i32, vt as i32);
    let imm = instr.simm();

    // `$a op $b  (x op y)` with signed or unsigned values.
    let cmp_regs = |op: &str, signed: bool, holds: bool| {
        let (x, y) = if signed { (ss.to_string(), st.to_string()) } else { (vs.to_string(), vt.to_string()) };
        (holds, format!("{} {op} {}  ({x} {op} {y})", name(rs), name(rt)))
    };
    let cmp_zero =
        |reg: usize, op: &str, holds: bool| (holds, format!("{} {op} 0  ({} {op} 0)", name(reg), cpu.reg(reg) as i32));
    let cmp_imm = |op: &str, signed: bool, holds: bool| {
        let (x, y) =
            if signed { (ss.to_string(), imm.to_string()) } else { (vs.to_string(), (imm as u32).to_string()) };
        (holds, format!("{} {op} {}  ({x} {op} {y})", name(rs), imm))
    };
    let flag = |cc: usize, want: bool| {
        let set = cpu.fcc(cc);
        let state = if want { "true" } else { "false" };
        let now = if set { "true" } else { "false" };
        (set == want, format!("FP flag {cc} is {state}  (it is {now})"))
    };

    let (kind, (holds, text)) = match instr.op {
        Beq => (CondKind::Branch, cmp_regs("==", true, vs == vt)),
        Bne => (CondKind::Branch, cmp_regs("!=", true, vs != vt)),
        Blez => (CondKind::Branch, cmp_zero(rs, "<=", ss <= 0)),
        Bgtz => (CondKind::Branch, cmp_zero(rs, ">", ss > 0)),
        Bltz | Bltzal => (CondKind::Branch, cmp_zero(rs, "<", ss < 0)),
        Bgez | Bgezal => (CondKind::Branch, cmp_zero(rs, ">=", ss >= 0)),
        Bc1t => (CondKind::Branch, flag(instr.cc_hi(), true)),
        Bc1f => (CondKind::Branch, flag(instr.cc_hi(), false)),
        Movn | MovnS | MovnD => (CondKind::Move, cmp_zero(rt, "!=", vt != 0)),
        Movz | MovzS | MovzD => (CondKind::Move, cmp_zero(rt, "==", vt == 0)),
        Movt | MovtS | MovtD => (CondKind::Move, flag(instr.cc_hi(), true)),
        Movf | MovfS | MovfD => (CondKind::Move, flag(instr.cc_hi(), false)),
        Teq => (CondKind::Trap, cmp_regs("==", true, vs == vt)),
        Tne => (CondKind::Trap, cmp_regs("!=", true, vs != vt)),
        Tge => (CondKind::Trap, cmp_regs(">=", true, ss >= st)),
        Tgeu => (CondKind::Trap, cmp_regs(">=", false, vs >= vt)),
        Tlt => (CondKind::Trap, cmp_regs("<", true, ss < st)),
        Tltu => (CondKind::Trap, cmp_regs("<", false, vs < vt)),
        Teqi => (CondKind::Trap, cmp_imm("==", true, ss == imm)),
        Tnei => (CondKind::Trap, cmp_imm("!=", true, ss != imm)),
        Tgei => (CondKind::Trap, cmp_imm(">=", true, ss >= imm)),
        Tgeiu => (CondKind::Trap, cmp_imm(">=", false, vs >= imm as u32)),
        Tlti => (CondKind::Trap, cmp_imm("<", true, ss < imm)),
        Tltiu => (CondKind::Trap, cmp_imm("<", false, vs < imm as u32)),
        _ => return None,
    };
    Some(Condition { kind, holds, text })
}

/// Where a branch or jump sends execution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flow {
    /// Target address (for a conditional branch: where it goes when taken).
    pub target: u32,
    /// The register holding the target (`jr`/`jalr`).
    pub target_reg: Option<usize>,
    /// Return address written by linking instructions: `(register, address)`.
    pub link: Option<(usize, u32)>,
}

/// The control-flow effect of a branch or jump located at `pc`; `None` for
/// other instructions.
pub fn flow(instr: &Instr, pc: u32, cpu: &CpuState, delay_slots: bool) -> Option<Flow> {
    let (target, target_reg) = match instr.op {
        Op::Jr | Op::Jalr => (cpu.reg(instr.rs()), Some(instr.rs())),
        _ => (instr.static_target(pc)?, None),
    };
    let link = instr.op.links().then(|| {
        let reg = if instr.op == Op::Jalr { instr.rd() } else { RA };
        (reg, pc.wrapping_add(if delay_slots { 8 } else { 4 }))
    });
    Some(Flow { target, target_reg, link })
}

/// Plain-language explanation of an encoding field name from
/// [`mips_core::isa::field_layout`].
pub fn field_help(name: &str) -> &'static str {
    match name {
        "op" => {
            "Opcode: the top 6 bits choose the instruction, or a group of instructions that the function field then narrows down."
        }
        "rs" => "First source register (for loads and stores: the base address register).",
        "rt" => "Second source register, or the destination register of most I-type instructions.",
        "rd" => "Destination register of R-type instructions.",
        "shamt" => "Shift amount (0-31) for shifts by a constant; unused (0) otherwise.",
        "funct" => "Function code: selects the exact operation when the opcode names a group (SPECIAL, SPECIAL2, ...).",
        "imm" => "16-bit immediate: a constant, a memory offset, or a branch distance counted in instructions.",
        "offset" => {
            "16-bit signed offset: a memory displacement, or a branch distance counted in instructions from PC+4."
        }
        "target" => {
            "26-bit jump target: the word address inside the current 256 MB region (shifted left by 2 when used)."
        }
        "code" => "20-bit code ignored by the CPU; an exception handler can read it to tell syscalls or breaks apart.",
        "base" => "Base register: its value plus the offset gives the memory address.",
        "ft" => "FPU register: second source, or the register loaded or stored.",
        "fs" => "FPU source register.",
        "fd" => "FPU destination register.",
        "fmt" => "Floating-point format or sub-operation: S = single, D = double, W = 32-bit integer, BC = branch.",
        "cc" => "Floating-point condition flag number (0-7).",
        "nd" => "Nullify-delay bit (used by branch-likely instructions); always 0 here.",
        "tf" => "True/false bit: act when the condition flag is true (1) or false (0).",
        "co" => "Coprocessor-operation bit: 1 means the rest of the word is a coprocessor instruction.",
        "zero" | "0" => "Unused bits; they must be zero.",
        "sub" => "Coprocessor sub-operation: MF = move from the coprocessor, MT = move to it.",
        "cond" => "Comparison condition encoded in the function field (equal, less than, ...).",
        "msbd" => "ext: the field size minus one.",
        "msb" => "ins: the position of the field's most significant bit (pos + size - 1).",
        "lsb" => "Position of the field's least significant bit.",
        "op2" => "Secondary opcode that selects seb, seh or wsbh within the BSHFL group.",
        _ => "A field of the instruction word.",
    }
}

/// Preferred palette slot for a field, so the same field keeps the same
/// colour across instructions (op red, rs blue, rt green, ...).
fn preferred_color(name: &str) -> usize {
    match name {
        "op" => 0,
        "rs" | "base" | "fmt" | "sub" => 1,
        "rt" | "ft" => 2,
        "rd" | "fs" | "msb" | "msbd" => 3,
        "shamt" | "fd" | "cc" | "co" | "lsb" => 4,
        "funct" | "cond" | "op2" | "tf" => 5,
        "imm" | "offset" | "target" | "code" => 6,
        _ => 7,
    }
}

/// Palette slot (index into `Palette::fields`) for each field: the field's
/// usual colour unless an earlier field of this instruction already took it.
pub fn field_color_indices(spans: &[FieldSpan]) -> Vec<usize> {
    const SLOTS: usize = 8;
    let mut used = [false; SLOTS];
    spans
        .iter()
        .map(|span| {
            let preferred = preferred_color(span.name);
            let slot = (0..SLOTS).map(|k| (preferred + k) % SLOTS).find(|&s| !used[s]).unwrap_or(preferred);
            used[slot] = true;
            slot
        })
        .collect()
}

/// The operation of `instr` as the Inspector card's effect box writes it
/// (RC §7.4): `docs::render_operation_with` with `←` for assignments and
/// `memory[…]` for the sized memory cells (`$a0 ← memory[$sp + 0]`).
pub fn effect_template(instr: &Instr, pc: u32, reg_names: bool) -> String {
    let rendered = mips_core::docs::render_operation_with(instr, pc, reg_names);
    let mut out = rendered.replace(" = ", " ← ");
    for cell in ["MEM64[", "MEM32[", "MEM16[", "MEM8[", "MEM["] {
        out = out.replace(cell, "memory[");
    }
    out
}

/// A value in the effect box: decimal when small, else hex.
pub fn effect_value(v: u32) -> String {
    if (v as i32).unsigned_abs() >= 65_536 { hex32(v) } else { (v as i32).to_string() }
}

/// Whether some instruction uses the 6-bit primary `opcode`.
pub fn opcode_used(opcode: u32) -> bool {
    use mips_core::isa::{Fields, OPS, encode};
    OPS.iter().any(|info| encode(info.op, &Fields::default()) >> 26 == opcode & 63)
}

/// Why `word` is not an instruction, after the bold `Not a MIPS32
/// instruction.` lead (RC §7.4): an unused opcode, or a used one whose
/// function or format field names nothing.
pub fn ri_explanation(word: u32) -> String {
    let opcode = word >> 26;
    if opcode_used(opcode) {
        format!(
            "Opcode {opcode:06b} is used, but no instruction has the rest of these fields (function code \
             {:06b}), so running it raises a Reserved Instruction exception (RI, ExcCode 10).",
            word & 63
        )
    } else {
        format!(
            "Opcode {opcode:06b} is unused, so running it raises a Reserved Instruction exception (RI, ExcCode 10)."
        )
    }
}

/// The name of a control byte (`NUL`, `LF`, `DEL`), or the byte as a
/// Latin-1 character; C1 controls (0x80–0x9f) as hex.
pub fn byte_name(b: u8) -> String {
    const NAMES: [&str; 33] = [
        "NUL", "SOH", "STX", "ETX", "EOT", "ENQ", "ACK", "BEL", "BS", "HT", "LF", "VT", "FF", "CR", "SO", "SI", "DLE",
        "DC1", "DC2", "DC3", "DC4", "NAK", "SYN", "ETB", "CAN", "EM", "SUB", "ESC", "FS", "GS", "RS", "US", "SP",
    ];
    match b {
        0..=0x20 => NAMES[b as usize].to_string(),
        0x7f => "DEL".to_string(),
        0x80..=0x9f => format!("0x{b:02x}"),
        _ => char::from(b).to_string(),
    }
}

/// A signed number with thousands separators (`-67,108,864`).
pub fn group_signed(v: i64) -> String {
    let digits = crate::run_loop::group_thousands(v.unsigned_abs());
    if v < 0 { format!("-{digits}") } else { digits }
}

/// The interpretation grid of a word that is not an instruction (RC §7.4):
/// `signed int`, `unsigned`, `float` and `ASCII` (most significant byte
/// first, control bytes by name).
pub fn interpretations(word: u32) -> [(&'static str, String); 4] {
    let ascii: Vec<String> = word.to_be_bytes().iter().map(|&b| byte_name(b)).collect();
    [
        ("signed int", group_signed(i64::from(word as i32))),
        ("unsigned", crate::run_loop::group_thousands(u64::from(word))),
        ("float", float_text(f32::from_bits(word))),
        ("ASCII", ascii.join(" ")),
    ]
}

/// Bits of a field for the card: grouped by four from the right when wider
/// than 8 bits (`0000 0000 0000 0100`, `00 0001 0000 …`).
pub fn grouped_bits(bits: &str) -> String {
    if bits.len() <= 8 {
        return bits.to_string();
    }
    let lead = bits.len() % 4;
    let mut out = String::with_capacity(bits.len() + bits.len() / 4);
    for (i, c) in bits.chars().enumerate() {
        if i > 0 && (i + 4 - lead).is_multiple_of(4) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// The name line of a field box: `op lw`, `rs $sp`, `offset 0`, `target ·
/// 0x00400040 >> 2 (low 28 bits)`. The `imm` of a load or store is its
/// `offset`.
pub fn field_name_line(span: &FieldSpan, op: Op) -> String {
    let name = if span.name == "imm" && (op.is_load() || op.is_store()) { "offset" } else { span.name };
    match span.meaning.as_str() {
        "" => name.to_string(),
        m if m.contains(' ') => format!("{name} · {m}"),
        m => format!("{name} {m}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::isa::registers::SP;
    use mips_core::isa::{Fields, OPS, decode, encode, field_layout};
    use mips_core::layout::{DATA_BASE, KTEXT_BASE};

    const T0: usize = 8;
    const T1: usize = 9;
    const T2: usize = 10;

    fn ins(op: Op, f: Fields) -> Instr {
        decode(encode(op, &f)).expect("valid instruction")
    }

    fn cpu_with(regs: &[(usize, u32)]) -> CpuState {
        let mut cpu = CpuState::default();
        for &(r, v) in regs {
            cpu.set_reg(r, v);
        }
        cpu
    }

    #[test]
    fn register_names_and_values() {
        assert_eq!(RegRef::Gpr(8).name(true), "$t0");
        assert_eq!(RegRef::Gpr(8).name(false), "$8");
        assert_eq!(RegRef::Double(3).name(true), "$f2/$f3");
        assert_eq!(RegRef::Cp0(12).name(true), "$12 (Status)");
        assert_eq!(RegRef::Cp0(3).name(true), "CP0 $3");
        let mut cpu = cpu_with(&[(T0, 0xffff_fffe)]);
        assert_eq!(RegRef::Gpr(T0).value(&cpu), ("0xfffffffe".into(), "-2 (unsigned 4294967294)".into()));
        cpu.set_f32(4, 1.5);
        assert_eq!(RegRef::Single(4).value(&cpu).1, "1.5");
        cpu.set_f64(6, -2.25);
        assert_eq!(RegRef::Double(6).value(&cpu).1, "-2.25");
        cpu.set_fcc(3, true);
        assert_eq!(RegRef::Fcc(3).value(&cpu), ("1".into(), "true".into()));
        assert!(RegRef::Gpr(0).is_zero_register());
        assert!(!RegRef::Gpr(1).is_zero_register());
    }

    #[test]
    fn usage_of_common_instructions() {
        // add $t0, $t1, $t2
        let u = usage(&ins(Op::Add, Fields { rd: 8, rs: 9, rt: 10, ..Default::default() }));
        assert_eq!(u.reads, vec![RegRef::Gpr(9), RegRef::Gpr(10)]);
        assert_eq!(u.writes, vec![RegRef::Gpr(8)]);
        // add $t0, $t1, $t1 reads $t1 once.
        let u = usage(&ins(Op::Add, Fields { rd: 8, rs: 9, rt: 9, ..Default::default() }));
        assert_eq!(u.reads, vec![RegRef::Gpr(9)]);
        // sw $t0, 4($sp)
        let u = usage(&ins(Op::Sw, Fields { rt: 8, rs: 29, imm: 4, ..Default::default() }));
        assert_eq!(u.reads, vec![RegRef::Gpr(29), RegRef::Gpr(8)]);
        assert!(u.writes.is_empty());
        // jal writes $ra; mult writes HI and LO.
        assert_eq!(usage(&ins(Op::Jal, Fields::default())).writes, vec![RegRef::Gpr(RA)]);
        assert_eq!(
            usage(&ins(Op::Mult, Fields { rs: 9, rt: 10, ..Default::default() })).writes,
            vec![RegRef::Hi, RegRef::Lo]
        );
        // add.d $f0, $f2, $f4 uses register pairs.
        let u = usage(&ins(Op::AddD, Fields { fd: 0, fs: 2, ft: 4, ..Default::default() }));
        assert_eq!(u.reads, vec![RegRef::Double(2), RegRef::Double(4)]);
        assert_eq!(u.writes, vec![RegRef::Double(0)]);
        // c.lt.s 2, $f1, $f3 writes flag 2.
        let u = usage(&ins(Op::CLtS, Fields { cc: 2, fs: 1, ft: 3, ..Default::default() }));
        assert_eq!(u.writes, vec![RegRef::Fcc(2)]);
        // cvt.w.d $f0, $f2 reads a double and writes an integer.
        let u = usage(&ins(Op::CvtWD, Fields { fd: 0, fs: 2, ..Default::default() }));
        assert_eq!((u.reads, u.writes), (vec![RegRef::Double(2)], vec![RegRef::FprWord(0)]));
        // syscall reads the service number in $v0.
        assert_eq!(usage(&ins(Op::Syscall, Fields::default())).reads, vec![RegRef::Gpr(V0)]);
    }

    #[test]
    fn usage_covers_every_op() {
        for info in OPS {
            let word = encode(info.op, &Fields { rs: 9, rt: 10, rd: 8, fs: 2, ft: 4, fd: 6, ..Default::default() });
            let Some(instr) = decode(word) else { continue };
            let u = usage(&instr);
            // Every listed register is distinct within its list.
            for list in [&u.reads, &u.writes] {
                for (i, a) in list.iter().enumerate() {
                    assert!(!list[i + 1..].contains(a), "{} lists {a:?} twice", info.mnemonic);
                }
            }
        }
    }

    #[test]
    fn effective_addresses() {
        let cpu = cpu_with(&[(T1, DATA_BASE + 8)]);
        // lw $t0, -4($t1)
        let acc =
            mem_access(&ins(Op::Lw, Fields { rt: T0 as u32, rs: T1 as u32, imm: 0xFFFC, ..Default::default() }), &cpu)
                .unwrap();
        assert_eq!((acc.base, acc.offset, acc.base_value, acc.addr), (T1, -4, DATA_BASE + 8, DATA_BASE + 4));
        assert_eq!((acc.size, acc.align, acc.store), (4, 4, false));
        assert_eq!(acc.problem(false), None);
        // sb $t0, 3($t1): byte stores need no alignment.
        let acc = mem_access(&ins(Op::Sb, Fields { rt: T0 as u32, rs: T1 as u32, imm: 3, ..Default::default() }), &cpu)
            .unwrap();
        assert_eq!((acc.addr, acc.size, acc.store), (DATA_BASE + 11, 1, true));
        assert_eq!(acc.problem(false), None);
        // ldc1 needs 8-byte alignment; lwl needs none.
        let acc =
            mem_access(&ins(Op::Ldc1, Fields { ft: 2, rs: T1 as u32, imm: 4, ..Default::default() }), &cpu).unwrap();
        assert_eq!((acc.size, acc.align), (8, 8));
        assert!(acc.problem(false).unwrap().contains("multiple of 8"));
        let acc =
            mem_access(&ins(Op::Lwl, Fields { rt: 8, rs: T1 as u32, imm: 3, ..Default::default() }), &cpu).unwrap();
        assert_eq!(acc.problem(false), None);
        // Not a memory instruction.
        assert_eq!(mem_access(&ins(Op::Add, Fields::default()), &cpu), None);
    }

    #[test]
    fn loaded_values() {
        assert_eq!(extend_loaded(Op::Lb, 0xff), Some(0xffff_ffff));
        assert_eq!(extend_loaded(Op::Lb, 0x7f), Some(0x7f));
        assert_eq!(extend_loaded(Op::Lbu, 0xff), Some(0xff));
        assert_eq!(extend_loaded(Op::Lh, 0x8000), Some(0xffff_8000));
        assert_eq!(extend_loaded(Op::Lhu, 0x8000), Some(0x8000));
        assert_eq!(extend_loaded(Op::Lw, 0x8000_0000), Some(0x8000_0000));
        assert_eq!(extend_loaded(Op::Lwl, 0x1234), None);
        assert_eq!(load_extension(Op::Lb), Some(true));
        assert_eq!(load_extension(Op::Lhu), Some(false));
        assert_eq!(load_extension(Op::Lw), None);
        assert_eq!(
            (size_name(1), size_name(2), size_name(4), size_name(8)),
            ("byte", "halfword", "word", "doubleword")
        );
    }

    #[test]
    fn stored_values() {
        let mut cpu = cpu_with(&[(T0, 0x1234_5678)]);
        let f = Fields { rt: T0 as u32, ft: 2, ..Default::default() };
        assert_eq!(store_data(&ins(Op::Sb, f), &cpu), Some((0x78, 1)));
        assert_eq!(store_data(&ins(Op::Sh, f), &cpu), Some((0x5678, 2)));
        assert_eq!(store_data(&ins(Op::Sw, f), &cpu), Some((0x1234_5678, 4)));
        cpu.set_f32(2, 1.0);
        assert_eq!(store_data(&ins(Op::Swc1, f), &cpu), Some((u64::from(1.0f32.to_bits()), 4)));
        cpu.set_f64(2, 2.5);
        assert_eq!(store_data(&ins(Op::Sdc1, f), &cpu), Some((2.5f64.to_bits(), 8)));
        assert_eq!(store_data(&ins(Op::Lw, f), &cpu), None);
    }

    #[test]
    fn access_problems() {
        let cpu = cpu_with(&[(T1, 0x0040_0000), (T2, 0x0000_0010)]);
        // Misaligned word load.
        let lw = mem_access(&ins(Op::Lw, Fields { rt: 8, rs: T1 as u32, imm: 2, ..Default::default() }), &cpu).unwrap();
        let p = lw.problem(false).unwrap();
        assert!(p.contains("AdEL") && p.contains("multiple of 4"), "{p}");
        // Reserved region.
        let lw = mem_access(&ins(Op::Lw, Fields { rt: 8, rs: T2 as u32, ..Default::default() }), &cpu).unwrap();
        assert!(lw.problem(false).unwrap().contains("reserved"));
        // Store into text: refused unless self-modifying code is enabled.
        let sw = mem_access(&ins(Op::Sw, Fields { rt: 8, rs: T1 as u32, ..Default::default() }), &cpu).unwrap();
        assert!(sw.problem(false).unwrap().contains("AdES"));
        assert_eq!(sw.problem(true), None);
        // Loads from text are fine.
        let lw = mem_access(&ins(Op::Lw, Fields { rt: 8, rs: T1 as u32, ..Default::default() }), &cpu).unwrap();
        assert_eq!(lw.problem(false), None);
        // The kernel text is code too.
        let cpu = cpu_with(&[(T1, KTEXT_BASE)]);
        let sw = mem_access(&ins(Op::Sw, Fields { rt: 8, rs: T1 as u32, ..Default::default() }), &cpu).unwrap();
        assert!(sw.problem(false).is_some());
    }

    #[test]
    fn branch_conditions() {
        let cpu = cpu_with(&[(T0, 5), (T1, 5), (T2, (-3i32) as u32)]);
        let beq = ins(Op::Beq, Fields { rs: T0 as u32, rt: T1 as u32, ..Default::default() });
        let c = condition(&beq, &cpu, true).unwrap();
        assert_eq!((c.kind, c.holds), (CondKind::Branch, true));
        assert_eq!(c.text, "$t0 == $t1  (5 == 5)");
        let bne = ins(Op::Bne, Fields { rs: T0 as u32, rt: T1 as u32, ..Default::default() });
        assert!(!condition(&bne, &cpu, true).unwrap().holds);
        let blez = ins(Op::Blez, Fields { rs: T2 as u32, ..Default::default() });
        let c = condition(&blez, &cpu, false).unwrap();
        assert!(c.holds);
        assert_eq!(c.text, "$10 <= 0  (-3 <= 0)");
        for (op, reg, expect) in [
            (Op::Bgtz, T0, true),
            (Op::Bgtz, T2, false),
            (Op::Bltz, T2, true),
            (Op::Bltz, 0, false),
            (Op::Bgez, 0, true),
            (Op::Bgez, T2, false),
            (Op::Bltzal, T2, true),
            (Op::Bgezal, T0, true),
            (Op::Blez, 0, true),
            (Op::Blez, T0, false),
        ] {
            let i = ins(op, Fields { rs: reg as u32, ..Default::default() });
            assert_eq!(condition(&i, &cpu, true).unwrap().holds, expect, "{op:?} on ${reg}");
        }
    }

    #[test]
    fn fp_branch_conditions() {
        let mut cpu = CpuState::default();
        let bc1t = ins(Op::Bc1t, Fields { cc: 2, ..Default::default() });
        let bc1f = ins(Op::Bc1f, Fields { cc: 2, ..Default::default() });
        assert!(!condition(&bc1t, &cpu, true).unwrap().holds);
        assert!(condition(&bc1f, &cpu, true).unwrap().holds);
        cpu.set_fcc(2, true);
        let c = condition(&bc1t, &cpu, true).unwrap();
        assert!(c.holds);
        assert_eq!(c.text, "FP flag 2 is true  (it is true)");
        assert!(!condition(&bc1f, &cpu, true).unwrap().holds);
    }

    #[test]
    fn move_and_trap_conditions() {
        let cpu = cpu_with(&[(T0, 0), (T1, 7), (T2, 0xffff_ffff)]);
        let movn = ins(Op::Movn, Fields { rd: 8, rs: 9, rt: T1 as u32, ..Default::default() });
        let c = condition(&movn, &cpu, true).unwrap();
        assert_eq!((c.kind, c.holds), (CondKind::Move, true));
        let movz = ins(Op::Movz, Fields { rd: 8, rs: 9, rt: T1 as u32, ..Default::default() });
        assert!(!condition(&movz, &cpu, true).unwrap().holds);
        let movz_s = ins(Op::MovzS, Fields { fd: 0, fs: 2, rt: T0 as u32, ..Default::default() });
        assert!(condition(&movz_s, &cpu, true).unwrap().holds);
        let movt = ins(Op::Movt, Fields { rd: 8, rs: 9, cc: 1, ..Default::default() });
        assert!(!condition(&movt, &cpu, true).unwrap().holds);

        // Signed vs unsigned traps: $t2 = -1 = 0xffffffff.
        let tge = ins(Op::Tge, Fields { rs: T2 as u32, rt: T1 as u32, ..Default::default() });
        let c = condition(&tge, &cpu, true).unwrap();
        assert_eq!((c.kind, c.holds), (CondKind::Trap, false));
        let tgeu = ins(Op::Tgeu, Fields { rs: T2 as u32, rt: T1 as u32, ..Default::default() });
        let c = condition(&tgeu, &cpu, true).unwrap();
        assert!(c.holds);
        assert_eq!(c.text, "$t2 >= $t1  (4294967295 >= 7)");
        let teqi = ins(Op::Teqi, Fields { rs: T2 as u32, imm: 0xffff, ..Default::default() });
        let c = condition(&teqi, &cpu, true).unwrap();
        assert!(c.holds);
        assert_eq!(c.text, "$t2 == -1  (-1 == -1)");
        // tltiu compares against the sign-extended immediate as unsigned.
        let tltiu = ins(Op::Tltiu, Fields { rs: T1 as u32, imm: 0xffff, ..Default::default() });
        assert!(condition(&tltiu, &cpu, true).unwrap().holds);
        let tlti = ins(Op::Tlti, Fields { rs: T1 as u32, imm: 0xffff, ..Default::default() });
        assert!(!condition(&tlti, &cpu, true).unwrap().holds);
        // Unconditional instructions have no condition.
        assert_eq!(condition(&ins(Op::J, Fields::default()), &cpu, true), None);
        assert_eq!(condition(&ins(Op::Add, Fields::default()), &cpu, true), None);
    }

    #[test]
    fn control_flow_targets() {
        let pc = 0x0040_0010;
        let cpu = cpu_with(&[(T0, 0x0040_0100)]);
        // beq with offset -2 → pc + 4 - 8.
        let beq = ins(Op::Beq, Fields { imm: 0xFFFE, ..Default::default() });
        assert_eq!(flow(&beq, pc, &cpu, false), Some(Flow { target: pc - 4, target_reg: None, link: None }));
        // j 0x00400000
        let j = ins(Op::J, Fields { target: 0x0040_0000 >> 2, ..Default::default() });
        assert_eq!(flow(&j, pc, &cpu, false).unwrap().target, 0x0040_0000);
        // jal links to pc+4, or pc+8 with delay slots.
        let jal = ins(Op::Jal, Fields { target: 0x0040_0040 >> 2, ..Default::default() });
        assert_eq!(flow(&jal, pc, &cpu, false).unwrap().link, Some((RA, pc + 4)));
        assert_eq!(flow(&jal, pc, &cpu, true).unwrap().link, Some((RA, pc + 8)));
        // jr $t0 / jalr $t1, $t0 take the register value.
        let jr = ins(Op::Jr, Fields { rs: T0 as u32, ..Default::default() });
        assert_eq!(flow(&jr, pc, &cpu, false), Some(Flow { target: 0x0040_0100, target_reg: Some(T0), link: None }));
        let jalr = ins(Op::Jalr, Fields { rs: T0 as u32, rd: T1 as u32, ..Default::default() });
        assert_eq!(flow(&jalr, pc, &cpu, false).unwrap().link, Some((T1, pc + 4)));
        // bgezal links even though it is a branch.
        let bgezal = ins(Op::Bgezal, Fields { imm: 4, ..Default::default() });
        let f = flow(&bgezal, pc, &cpu, false).unwrap();
        assert_eq!((f.target, f.link), (pc + 4 + 16, Some((RA, pc + 4))));
        // bc1t has a PC-relative target too.
        let bc1t = ins(Op::Bc1t, Fields { imm: 1, ..Default::default() });
        assert_eq!(flow(&bc1t, pc, &cpu, false).unwrap().target, pc + 8);
        // Not control flow.
        assert_eq!(flow(&ins(Op::Lw, Fields { rs: SP as u32, ..Default::default() }), pc, &cpu, false), None);
    }

    #[test]
    fn every_field_has_help_and_distinct_colours() {
        for info in OPS {
            let word =
                encode(info.op, &Fields { rs: 9, rt: 10, rd: 8, fs: 2, ft: 4, fd: 6, size: 4, ..Default::default() });
            let instr = decode(word).unwrap();
            let spans = field_layout(&instr);
            for span in &spans {
                assert_ne!(
                    field_help(span.name),
                    field_help("?"),
                    "{}: field {} has no help",
                    info.mnemonic,
                    span.name
                );
            }
            let colors = field_color_indices(&spans);
            assert_eq!(colors.len(), spans.len());
            for (i, c) in colors.iter().enumerate() {
                assert!(*c < 8);
                assert!(!colors[i + 1..].contains(c), "{}: colour {c} reused", info.mnemonic);
            }
        }
    }

    #[test]
    fn card_helpers() {
        let lw = ins(Op::Lw, Fields { rt: 4, rs: SP as u32, ..Default::default() });
        assert_eq!(effect_template(&lw, 0x0040_0068, true), "$a0 ← memory[$sp + 0]");
        let slti = ins(Op::Slti, Fields { rt: 8, rs: 4, imm: 2, ..Default::default() });
        assert_eq!(effect_template(&slti, 0, true), "$t0 ← ($a0 < 2) ? 1 : 0");
        assert_eq!(effect_value(2), "2");
        assert_eq!(effect_value(0x7fff_eff4), "0x7fffeff4");
        assert_eq!(grouped_bits("100011"), "100011");
        assert_eq!(grouped_bits("0000000000000000"), "0000 0000 0000 0000");
        assert_eq!(grouped_bits("00000100000000000000010000"), "00 0001 0000 0000 0000 0001 0000");
        let spans = field_layout(&lw);
        let lines: Vec<String> = spans.iter().map(|s| field_name_line(s, Op::Lw)).collect();
        assert_eq!(lines, vec!["op lw", "rs $sp", "rt $a0", "offset 0"]);
        let jal = ins(Op::Jal, Fields { target: 0x0040_0040 >> 2, ..Default::default() });
        let spans = field_layout(&jal);
        assert_eq!(field_name_line(&spans[1], Op::Jal), "target · 0x00400040 >> 2 (low 28 bits)");
    }

    #[test]
    fn invalid_words_are_explained() {
        assert!(!opcode_used(0b111111));
        assert!(opcode_used(0b100011));
        assert_eq!(
            ri_explanation(0xfc00_0000),
            "Opcode 111111 is unused, so running it raises a Reserved Instruction exception (RI, ExcCode 10)."
        );
        assert!(ri_explanation(0x0000_003f).starts_with("Opcode 000000 is used"));
        let grid = interpretations(0xfc00_0000);
        assert_eq!(grid[0], ("signed int", "-67,108,864".to_string()));
        assert_eq!(grid[1], ("unsigned", "4,227,858,432".to_string()));
        assert_eq!(grid[2], ("float", "-2.658456e36".to_string()));
        assert_eq!(grid[3], ("ASCII", "ü NUL NUL NUL".to_string()));
        assert_eq!(byte_name(10), "LF");
        assert_eq!(byte_name(0x7f), "DEL");
        assert_eq!(byte_name(b'A'), "A");
        assert_eq!(group_signed(-1234), "-1,234");
    }

    #[test]
    fn field_colours_are_stable_across_formats() {
        let r = field_layout(&ins(Op::Add, Fields { rd: 8, rs: 9, rt: 10, ..Default::default() }));
        let i = field_layout(&ins(Op::Addi, Fields { rt: 8, rs: 9, imm: 5, ..Default::default() }));
        let rc = field_color_indices(&r);
        let ic = field_color_indices(&i);
        // op, rs and rt keep their colours between R- and I-type.
        assert_eq!(&rc[..3], &ic[..3]);
        assert_eq!(rc, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(ic, vec![0, 1, 2, 6]);
    }
}
