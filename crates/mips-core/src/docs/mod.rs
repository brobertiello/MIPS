//! Built-in reference documentation: instructions, pseudo-instructions,
//! directives, syscalls, registers, exceptions and tutorial topics.
//! OWNED BY: docs agent — see DESIGN.md. This file is a stub with the
//! required public API; the implementation replaces the bodies.

use crate::isa::{Instr, Op};

/// Documentation of one real instruction.
#[derive(Debug)]
pub struct InstrDoc {
    pub op: Op,
    /// One line, e.g. "Add (with overflow)".
    pub summary: &'static str,
    /// A short paragraph in plain language for beginners.
    pub description: &'static str,
    /// Register-transfer notation using placeholders `{rd}`, `{rs}`, `{rt}`,
    /// `{imm}`, `{sa}`, `{fd}`, `{fs}`, `{ft}`, `{cc}`, `{label}`, `{pos}`, `{size}`,
    /// e.g. `{rd} = {rs} + {rt}`. Multiple statements separated by `; `.
    pub operation: &'static str,
    /// Example assembly line(s) with a comment, e.g. `add $t0, $t1, $t2   # $t0 = $t1 + $t2`.
    pub example: &'static str,
    /// Extra notes: exceptions raised, delay slot behaviour, pitfalls ("" if none).
    pub notes: &'static str,
}

/// Documentation of one pseudo-instruction form.
#[derive(Debug)]
pub struct PseudoDoc {
    pub mnemonic: &'static str,
    /// Operand form, e.g. `blt $rs, $rt, label`.
    pub syntax: &'static str,
    pub summary: &'static str,
    /// The real instructions it expands to, one per line, e.g.
    /// "slt $at, $rs, $rt\nbne $at, $zero, label".
    pub expansion: &'static str,
    pub example: &'static str,
}

/// Documentation of one assembler directive.
#[derive(Debug)]
pub struct DirectiveDoc {
    /// With leading dot, e.g. `.word`.
    pub name: &'static str,
    pub syntax: &'static str,
    pub summary: &'static str,
    pub description: &'static str,
    pub example: &'static str,
}

/// Documentation of one syscall service.
#[derive(Debug)]
pub struct SyscallDoc {
    /// Service number placed in `$v0`.
    pub number: u32,
    /// e.g. `print_int`.
    pub name: &'static str,
    pub summary: &'static str,
    /// Arguments, e.g. "$a0 = integer to print".
    pub arguments: &'static str,
    /// Results, e.g. "$v0 = integer read" ("" if none).
    pub results: &'static str,
    pub notes: &'static str,
}

/// Documentation of one register.
#[derive(Debug)]
pub struct RegisterDoc {
    /// e.g. `$t0`, `$f12`, `$12 (Status)`, `hi`.
    pub name: &'static str,
    /// Register number (GPR / FPR / CP0 number; 0 for hi/lo/pc).
    pub number: u32,
    /// What it is conventionally used for.
    pub usage: &'static str,
    /// Preserved across function calls (callee-saved).
    pub preserved: bool,
}

/// A tutorial / concept page.
#[derive(Debug)]
pub struct Topic {
    /// Stable id, e.g. `getting-started`.
    pub id: &'static str,
    pub title: &'static str,
    /// Body in lightweight markdown: `# `/`## ` headings, blank-line separated
    /// paragraphs, `- ` bullet lists, ``` fenced code blocks, `inline code`,
    /// and **bold**. No tables, links or images.
    pub body: &'static str,
}

/// Documentation for a real instruction.
pub fn instr_doc(op: Op) -> &'static InstrDoc {
    let _ = op;
    static PLACEHOLDER: InstrDoc = InstrDoc {
        op: Op::Add,
        summary: "",
        description: "",
        operation: "",
        example: "",
        notes: "",
    };
    &PLACEHOLDER
}

pub fn pseudo_docs() -> &'static [PseudoDoc] {
    &[]
}

pub fn directive_docs() -> &'static [DirectiveDoc] {
    &[]
}

pub fn syscall_docs() -> &'static [SyscallDoc] {
    &[]
}

/// General-purpose registers, then hi/lo/pc.
pub fn gpr_docs() -> &'static [RegisterDoc] {
    &[]
}

/// FPU registers (grouped where sensible, e.g. `$f0-$f3`) and condition flags.
pub fn fpr_docs() -> &'static [RegisterDoc] {
    &[]
}

/// Coprocessor-0 registers (BadVAddr, Status, Cause, EPC) with bit layouts.
pub fn cp0_docs() -> &'static [RegisterDoc] {
    &[]
}

/// Tutorial and concept pages, in reading order.
pub fn topics() -> &'static [Topic] {
    &[]
}

/// Render an instruction's `operation` template with the actual registers and
/// immediates of `instr` located at `pc`, e.g. `$t0 = $t1 + $t2`.
pub fn render_operation(instr: &Instr, pc: u32) -> String {
    let _ = pc;
    instr_doc(instr.op).operation.to_string()
}
