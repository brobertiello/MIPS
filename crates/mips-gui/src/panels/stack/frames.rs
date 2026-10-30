//! What the Stack tab knows about a function from its code (RB §7.2, §7.4),
//! by static scans of the assembled program: its name, which argument
//! registers it reads, which registers its prologue saves where, the first
//! conditional branch (the base case of a recursion), the call that left a
//! return address, and the instruction that last moved `$sp`.

use crate::panels::memory::model::{label_with_offset, nearest_label};
use mips_core::isa::registers::{A0, RA, SP, fpr_name, gpr_name};
use mips_core::isa::usage::{Reg, reg_usage};
use mips_core::isa::{DisasmOptions, Instr, Op, decode, disassemble};
use mips_core::program::{Program, SourceLoc};
use mips_core::trace::ExecRecord;

/// Instructions scanned for argument reads ("fact(2)": the callee reads `$a0`).
pub const ARG_SCAN: usize = 16;
/// Most instructions scanned for a prologue.
pub const PROLOGUE_SCAN: usize = 32;
/// Most instructions scanned for the base case (until `jr $ra`).
pub const BASE_CASE_SCAN: usize = 512;

/// The instruction at `addr` in `program`.
fn instr_at(program: &Program, addr: u32) -> Option<Instr> {
    program.text_at(addr).and_then(|e| decode(e.word))
}

/// The callee's name: its label, else the nearest label before it plus the
/// offset ("helper+8"), else its address.
pub fn callee_name(program: Option<&Program>, entry: u32) -> String {
    let symbols = program.map(|p| p.symbols.as_slice()).unwrap_or(&[]);
    match program.and_then(|p| p.label_at(entry)) {
        Some(name) => name.to_string(),
        None => match nearest_label(symbols, entry, u32::MAX) {
            Some((name, off)) => label_with_offset(name, off),
            None => format!("0x{entry:08x}"),
        },
    }
}

/// The entry function's name (main's group): the label at the program's
/// entry, else "main".
pub fn main_name(program: Option<&Program>) -> String {
    program.and_then(|p| p.label_at(p.entry_point(true))).unwrap_or("main").to_string()
}

/// Which of `$a0`..`$a3` the function at `entry` reads before writing them
/// in its first [`ARG_SCAN`] instructions (in address order, up to its
/// first jump or `syscall`, whose register use is only a guess).
pub fn reads_args(program: Option<&Program>, entry: u32) -> [bool; 4] {
    let mut read = [false; 4];
    let Some(program) = program else { return read };
    let mut written = [false; 4];
    for i in 0..ARG_SCAN as u32 {
        let Some(instr) = instr_at(program, entry.wrapping_add(4 * i)) else { break };
        if instr.op == Op::Syscall {
            break;
        }
        let usage = reg_usage(&instr);
        for k in 0..4 {
            let reg = Reg::Gpr((A0 + k) as u8);
            if !written[k] && usage.reads_reg(reg) {
                read[k] = true;
            }
            if usage.writes_reg(reg) {
                written[k] = true;
            }
        }
        if instr.op.is_jump() {
            break;
        }
    }
    read
}

/// The argument registers a function reads, as "$a0/$a1" (the runaway
/// banner), or `None` when it reads none.
pub fn arg_regs(reads: [bool; 4]) -> Option<String> {
    let names: Vec<String> = (0..4).filter(|&k| reads[k]).map(|k| format!("${}", gpr_name(A0 + k))).collect();
    (!names.is_empty()).then(|| names.join("/"))
}

/// A frame's label: "fact(2)" when the callee reads only `$a0`, "msort(a0=0,
/// a1=4095)" when it reads more, the bare name when it reads none (PLAN D37:
/// register names, not source parameter names).
pub fn frame_label(name: &str, reads: [bool; 4], args: [u32; 4]) -> String {
    let read: Vec<usize> = (0..4).filter(|&k| reads[k]).collect();
    match read.as_slice() {
        [] => name.to_string(),
        [0] => format!("{name}({})", args[0] as i32),
        _ => format!("{name}{}", args_list(reads, args)),
    }
}

/// The arguments a callee reads, as "(a0=0, a1=0)" (fold rows), or "" for none.
pub fn args_list(reads: [bool; 4], args: [u32; 4]) -> String {
    let parts: Vec<String> = (0..4).filter(|&k| reads[k]).map(|k| format!("a{k}={}", args[k] as i32)).collect();
    if parts.is_empty() { String::new() } else { format!("({})", parts.join(", ")) }
}

/// A register a prologue saves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SavedReg {
    Gpr(u8),
    Fpr(u8),
}

impl SavedReg {
    /// "$ra", "$s0", "$f20".
    pub fn name(self) -> String {
        match self {
            SavedReg::Gpr(r) => format!("${}", gpr_name(r as usize)),
            SavedReg::Fpr(r) => format!("${}", fpr_name(r as usize)),
        }
    }
}

/// One register a prologue stores on the stack.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Save {
    pub reg: SavedReg,
    /// Where, as a byte offset from `$sp` at the call (negative: below it).
    pub rel: i64,
    /// The store instruction's address.
    pub at: u32,
}

/// What a function's prologue does to the stack.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prologue {
    /// Bytes it subtracts from `$sp`.
    pub frame: u32,
    pub saves: Vec<Save>,
    /// Address of the last instruction scanned.
    pub end: u32,
}

impl Prologue {
    /// The register saved at `addr` in a frame whose `$sp` at the call was `sp_at_call`.
    pub fn saved_at(&self, sp_at_call: u32, addr: u32) -> Option<&Save> {
        self.saves.iter().find(|s| sp_at_call.wrapping_add(s.rel as u32) == addr)
    }
}

/// Scan the first basic block from `entry` for `addi/addiu $sp, $sp, -k`
/// and the stores relative to `$sp` (`sw`, `swc1`, `sdc1`).
pub fn scan_prologue(program: Option<&Program>, entry: u32) -> Prologue {
    let mut out = Prologue { end: entry, ..Default::default() };
    let Some(program) = program else { return out };
    let mut delta: i64 = 0;
    for i in 0..PROLOGUE_SCAN as u32 {
        let at = entry.wrapping_add(4 * i);
        let Some(instr) = instr_at(program, at) else { break };
        out.end = at;
        let (op, rs, rt) = (instr.op, instr.rs(), instr.rt());
        match op {
            Op::Addi | Op::Addiu if rt == SP && rs == SP => {
                delta += i64::from(instr.simm());
                if delta < 0 {
                    out.frame = out.frame.max(delta.unsigned_abs() as u32);
                }
            }
            Op::Sw if rs == SP => {
                out.saves.push(Save { reg: SavedReg::Gpr(rt as u8), rel: delta + i64::from(instr.simm()), at });
            }
            Op::Swc1 if rs == SP => {
                out.saves.push(Save { reg: SavedReg::Fpr(rt as u8), rel: delta + i64::from(instr.simm()), at });
            }
            Op::Sdc1 if rs == SP => {
                let rel = delta + i64::from(instr.simm());
                out.saves.push(Save { reg: SavedReg::Fpr(rt as u8), rel, at });
                out.saves.push(Save { reg: SavedReg::Fpr(rt as u8 + 1), rel: rel + 4, at });
            }
            _ if op.has_delay_slot() || op == Op::Eret || op == Op::Syscall => break,
            _ if reg_usage(&instr).writes_reg(Reg::Gpr(SP as u8)) => break,
            _ => {}
        }
    }
    out
}

/// The first conditional branch of the function at `entry`, scanning until
/// its `jr $ra`: the test of a recursion's base case.
pub fn base_case(program: Option<&Program>, entry: u32) -> Option<u32> {
    let program = program?;
    for i in 0..BASE_CASE_SCAN as u32 {
        let at = entry.wrapping_add(4 * i);
        let instr = instr_at(program, at)?;
        if instr.op.is_branch() {
            return Some(at);
        }
        if instr.op == Op::Jr && instr.rs() == RA {
            return None;
        }
    }
    None
}

/// Disassembly of the instruction at `addr` ("jal fact"), labels named.
pub fn disasm_at(program: &Program, addr: u32) -> Option<String> {
    let instr = instr_at(program, addr)?;
    let lookup = |a: u32| program.label_at(a).map(str::to_string);
    let opts = DisasmOptions { reg_names: true, hex_imm: false, symbols: Some(&lookup) };
    Some(disassemble(&instr, addr, &opts))
}

/// The linking instruction that left `ret` as a return address: the one
/// before it (two before with delay slots), when it links ("jal fact").
pub fn linking_call(program: &Program, ret: u32, delay_slots: bool) -> Option<String> {
    let at = ret.wrapping_sub(if delay_slots { 8 } else { 4 });
    instr_at(program, at).filter(|i| i.op.links())?;
    disasm_at(program, at)
}

/// Where a code address is: "main+56", "fact".
pub fn code_place(program: &Program, addr: u32) -> String {
    match nearest_label(&program.symbols, addr, u32::MAX) {
        Some((name, off)) => label_with_offset(name, off),
        None => format!("0x{addr:08x}"),
    }
}

/// The source location of the instruction at `addr`.
pub fn loc_of(program: Option<&Program>, addr: u32) -> Option<SourceLoc> {
    program?.text_at(addr).map(|e| e.loc)
}

/// "line 39: jal fact" for a call site.
pub fn call_site_text(program: Option<&Program>, call_site: u32) -> Option<String> {
    let program = program?;
    let entry = program.text_at(call_site)?;
    let what = disasm_at(program, call_site).unwrap_or_else(|| entry.source.trim().to_string());
    Some(format!("line {}: {what}", entry.loc.line))
}

/// The last instruction in `trace` (newest first) that wrote `$sp` with an
/// immediate (`addi/addiu $sp, $sp, k`): its source line and `k`.
pub fn last_sp_adjust<'a>(
    program: Option<&Program>,
    newest_first: impl Iterator<Item = &'a ExecRecord>,
) -> Option<(u32, i32)> {
    let program = program?;
    for rec in newest_first {
        let Some(instr) = decode(rec.word) else { continue };
        if !reg_usage(&instr).writes_reg(Reg::Gpr(SP as u8)) {
            continue;
        }
        let line = program.text_at(rec.pc)?.loc.line;
        return matches!(instr.op, Op::Addi | Op::Addiu).then_some((line, instr.simm()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::AsmOptions;

    fn program(src: &str) -> Program {
        mips_core::assemble(src, &AsmOptions::default()).unwrap_or_else(|e| panic!("{e:?}"))
    }

    const FACT: &str = "
main:   li   $a0, 2
        jal  fact
        li   $v0, 10
        syscall
fact:   addi $sp, $sp, -8
        sw   $ra, 4($sp)
        sw   $a0, 0($sp)
        slti $t0, $a0, 2
        beqz $t0, recurse
        li   $v0, 1
        addi $sp, $sp, 8
        jr   $ra
recurse:
        addi $a0, $a0, -1
        jal  fact
        lw   $a0, 0($sp)
        lw   $ra, 4($sp)
        addi $sp, $sp, 8
        mul  $v0, $a0, $v0
        jr   $ra
";

    #[test]
    fn names_and_argument_reads() {
        let p = program(FACT);
        let fact = p.symbol("fact").unwrap().addr;
        assert_eq!(callee_name(Some(&p), fact), "fact");
        assert_eq!(callee_name(Some(&p), fact + 8), "fact+8");
        assert_eq!(main_name(Some(&p)), "main");
        assert_eq!(reads_args(Some(&p), fact), [true, false, false, false], "sw $a0 reads it first");
        let main = p.symbol("main").unwrap().addr;
        assert_eq!(reads_args(Some(&p), main), [false; 4], "li writes $a0 first");
        assert_eq!(frame_label("fact", [true, false, false, false], [2, 0, 0, 0]), "fact(2)");
        assert_eq!(frame_label("msort", [true, true, false, false], [0, 4095, 0, 0]), "msort(a0=0, a1=4095)");
        assert_eq!(frame_label("leaf", [false; 4], [1, 2, 3, 4]), "leaf");
        assert_eq!(args_list([true, true, false, false], [0, 0, 9, 9]), "(a0=0, a1=0)");
        assert_eq!(arg_regs([true, true, false, false]).as_deref(), Some("$a0/$a1"));
        assert_eq!(arg_regs([false; 4]), None);
        assert_eq!(frame_label("neg", [true, false, false, false], [u32::MAX, 0, 0, 0]), "neg(-1)");
    }

    #[test]
    fn the_prologue_scan_finds_the_saved_slots() {
        let p = program(FACT);
        let fact = p.symbol("fact").unwrap().addr;
        let pro = scan_prologue(Some(&p), fact);
        assert_eq!(pro.frame, 8);
        assert_eq!(
            pro.saves,
            vec![
                Save { reg: SavedReg::Gpr(31), rel: -4, at: fact + 4 },
                Save { reg: SavedReg::Gpr(4), rel: -8, at: fact + 8 }
            ]
        );
        let sp = 0x7fff_effc;
        assert_eq!(pro.saved_at(sp, sp - 4).map(|s| s.reg.name()).as_deref(), Some("$ra"));
        assert_eq!(pro.saved_at(sp, sp - 8).map(|s| s.reg.name()).as_deref(), Some("$a0"));
        assert_eq!(pro.saved_at(sp, sp), None);
        // The scan stops at the first branch.
        assert!(pro.end < p.symbol("recurse").unwrap().addr);
    }

    #[test]
    fn stores_before_the_push_and_doubles_are_found() {
        let p = program(
            "
f:  sw    $ra, -4($sp)
    addiu $sp, $sp, -16
    sdc1  $f20, 0($sp)
    swc1  $f22, 8($sp)
    jr    $ra
",
        );
        let pro = scan_prologue(Some(&p), 0x0040_0000);
        assert_eq!(pro.frame, 16);
        let regs: Vec<(String, i64)> = pro.saves.iter().map(|s| (s.reg.name(), s.rel)).collect();
        let regs: Vec<(&str, i64)> = regs.iter().map(|(n, r)| (n.as_str(), *r)).collect();
        assert_eq!(regs, [("$ra", -4), ("$f20", -16), ("$f21", -12), ("$f22", -8)]);
    }

    #[test]
    fn the_base_case_is_the_first_conditional_branch() {
        let p = program(FACT);
        let fact = p.symbol("fact").unwrap().addr;
        let at = base_case(Some(&p), fact).expect("beqz");
        assert_eq!(p.text_at(at).unwrap().loc.line, 10);
        let leaf = program("f: addi $v0, $a0, 1\n   jr $ra\n   beq $a0, $zero, f\n");
        assert_eq!(base_case(Some(&leaf), 0x0040_0000), None, "stops at jr $ra");
    }

    #[test]
    fn return_addresses_name_their_call() {
        let p = program(FACT);
        let main = p.symbol("main").unwrap().addr;
        // `li $a0, 2` is one word, so the jal is main+4 and returns to main+8.
        assert_eq!(linking_call(&p, main + 8, false).as_deref(), Some("jal fact"));
        assert_eq!(linking_call(&p, main + 12, true).as_deref(), Some("jal fact"));
        assert_eq!(linking_call(&p, main + 4, false), None, "li does not link");
        assert_eq!(code_place(&p, main + 8), "main+8");
        assert_eq!(call_site_text(Some(&p), main + 4).as_deref(), Some("line 3: jal fact"));
    }
}
