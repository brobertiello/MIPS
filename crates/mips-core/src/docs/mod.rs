//! Built-in reference documentation: instructions, pseudo-instructions,
//! directives, syscalls, registers, exceptions and tutorial topics.
//!
//! Everything here is static data compiled into the program, so the GUI can
//! show it without any files. The content follows the simulator's own
//! semantics as specified in `DESIGN.md` (MARS-compatible syntax, memory map
//! and syscalls; branch delay slots off by default).
//!
//! The data lives in submodules, one per kind of page:
//! * `instructions` — one [`InstrDoc`] per real instruction ([`Op`]),
//! * `pseudo` — one [`PseudoDoc`] per pseudo-instruction operand form,
//! * `directives`, `syscalls`, `registers`, `exceptions`,
//! * `topics` — tutorial pages in lightweight markdown.
//!
//! [`render_operation`] turns an instruction's operation template into text
//! with the real operands of a decoded instruction (used by the inspector).

mod directives;
mod exceptions;
mod instructions;
mod pseudo;
mod registers;
mod syscalls;
mod topics;

use crate::exceptions::ExceptionCause;
use crate::isa::registers::{cp0_name, fpr_name, gpr_display};
use crate::isa::{ImmKind, Instr, Op, Syntax};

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
    ///
    /// Lines starting with `#` are annotations (for example the condition
    /// under which the following lines are used). `hi(x)`/`lo(x)` are the
    /// upper/lower 16 bits of `x`, `hiadj(x)` is `(x + 0x8000) >> 16`, and
    /// `li $at, imm` stands for the expansion of the `li` pseudo-instruction.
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
    /// Whether its value survives a function call: `true` for the
    /// callee-saved registers (and `$zero`, which never changes). For the
    /// registers outside the caller/callee-saved convention this alone says
    /// nothing useful: show [`RegisterDoc::convention`] instead.
    pub preserved: bool,
}

impl RegisterDoc {
    /// The register's place in the calling convention: `Some(true)` for a
    /// callee-saved register (a function that changes it must restore it),
    /// `Some(false)` for a caller-saved one (any call may change it), and
    /// `None` for registers the convention says nothing about: `$zero` (a
    /// constant), `$k0`/`$k1` (exception handlers may change them at any
    /// moment), `pc` and the coprocessor-0 registers. Views should show no
    /// "preserved" verdict for `None`.
    pub fn convention(&self) -> Option<bool> {
        if registers::outside_convention(self.name) { None } else { Some(self.preserved) }
    }
}

/// A tutorial / concept page.
#[derive(Debug)]
pub struct Topic {
    /// Stable id, e.g. `getting-started`.
    pub id: &'static str,
    pub title: &'static str,
    /// Body in lightweight markdown: `# `/`## ` headings, blank-line separated
    /// paragraphs, `- ` bullet lists, ``` fenced code blocks, `inline code`,
    /// **bold**, and pipe tables. A table is a header row, a `| --- |`
    /// separator row and one or more body rows, every row starting and ending
    /// with `|` and having the same number of cells; cells may hold `inline
    /// code` and **bold**. No links or images.
    pub body: &'static str,
}

/// Documentation of one exception cause (the `ExcCode` field of CP0 Cause).
#[derive(Debug)]
pub struct ExceptionDoc {
    pub cause: ExceptionCause,
    /// What raises it, in plain language.
    pub description: &'static str,
    /// Typical mistakes that cause it and how to track them down.
    pub advice: &'static str,
}

/// Documentation for a real instruction.
pub fn instr_doc(op: Op) -> &'static InstrDoc {
    let docs = instructions::INSTR_DOCS;
    match docs.get(op as usize) {
        Some(doc) if doc.op == op => doc,
        // The table is in `Op` order (checked by the tests); fall back to a
        // search so a misordered entry can never show the wrong page.
        _ => docs.iter().find(|d| d.op == op).expect("every Op has an InstrDoc (checked by tests)"),
    }
}

/// Every pseudo-instruction operand form, grouped by kind.
pub fn pseudo_docs() -> &'static [PseudoDoc] {
    pseudo::PSEUDO_DOCS
}

/// All documented forms of one pseudo mnemonic (case-insensitive), e.g. the
/// register and immediate forms of `blt`.
pub fn pseudo_docs_for(mnemonic: &str) -> impl Iterator<Item = &'static PseudoDoc> + '_ {
    pseudo::PSEUDO_DOCS.iter().filter(move |d| d.mnemonic.eq_ignore_ascii_case(mnemonic))
}

/// Every assembler directive, in reference order.
pub fn directive_docs() -> &'static [DirectiveDoc] {
    directives::DIRECTIVE_DOCS
}

/// Look up a directive by name, with or without the leading dot (case-insensitive).
/// Alternative spellings documented on another directive's page (`.asciz`
/// on the `.asciiz` page) find that page.
pub fn directive_doc(name: &str) -> Option<&'static DirectiveDoc> {
    let name = name.trim();
    let bare = name.strip_prefix('.').unwrap_or(name);
    let bare = if bare.eq_ignore_ascii_case("asciz") { "asciiz" } else { bare };
    directives::DIRECTIVE_DOCS.iter().find(|d| d.name[1..].eq_ignore_ascii_case(bare))
}

/// Every syscall service, by increasing number.
pub fn syscall_docs() -> &'static [SyscallDoc] {
    syscalls::SYSCALL_DOCS
}

/// Look up a syscall service by its `$v0` number.
pub fn syscall_doc(number: u32) -> Option<&'static SyscallDoc> {
    syscalls::SYSCALL_DOCS.iter().find(|d| d.number == number)
}

/// General-purpose registers, then hi/lo/pc.
pub fn gpr_docs() -> &'static [RegisterDoc] {
    registers::GPR_DOCS
}

/// Documentation of general-purpose register `index` (0..=31).
pub fn gpr_doc(index: usize) -> &'static RegisterDoc {
    &registers::GPR_DOCS[index & 31]
}

/// FPU registers and condition flags.
///
/// Rather than grouping registers, each of `$f0`..`$f31` has its own entry
/// (in order, so `fpr_docs()[n]` documents `$fn` and panels can look up a
/// register by number); registers that share a role, such as the
/// temporaries, share their wording. The eight condition flags `FCC0`..`FCC7`
/// follow.
pub fn fpr_docs() -> &'static [RegisterDoc] {
    registers::FPR_DOCS
}

/// Documentation of FPU register `$f<index>` (0..=31).
pub fn fpr_doc(index: usize) -> &'static RegisterDoc {
    &registers::FPR_DOCS[index & 31]
}

/// Coprocessor-0 registers (BadVAddr, Status, Cause, EPC) with bit layouts.
pub fn cp0_docs() -> &'static [RegisterDoc] {
    registers::CP0_DOCS
}

/// Documentation of coprocessor-0 register `number`, if the simulator models it.
pub fn cp0_doc(number: usize) -> Option<&'static RegisterDoc> {
    registers::CP0_DOCS.iter().find(|d| d.number as usize == number)
}

/// Every exception cause, by ExcCode.
pub fn exception_docs() -> &'static [ExceptionDoc] {
    exceptions::EXCEPTION_DOCS
}

/// Documentation of one exception cause.
pub fn exception_doc(cause: ExceptionCause) -> &'static ExceptionDoc {
    exceptions::EXCEPTION_DOCS
        .iter()
        .find(|d| d.cause == cause)
        .expect("every ExceptionCause has an ExceptionDoc (checked by tests)")
}

/// Tutorial and concept pages, in reading order.
pub fn topics() -> &'static [Topic] {
    topics::TOPICS
}

/// Look up a topic by its id, e.g. `getting-started`.
pub fn topic(id: &str) -> Option<&'static Topic> {
    topics::TOPICS.iter().find(|t| t.id == id)
}

/// Render an instruction's `operation` template with the actual registers and
/// immediates of `instr` located at `pc`, e.g. `$t0 = $t1 + $t2`.
pub fn render_operation(instr: &Instr, pc: u32) -> String {
    render_operation_with(instr, pc, true)
}

/// Like [`render_operation`], choosing between register names (`$t0`, when
/// `reg_names` is true) and numbers (`$8`).
///
/// Substitutions: registers by name or number; signed immediates and offsets
/// in decimal (an addition of a negative value is shown as a subtraction,
/// `$sp - 8`); zero-extended immediates in hex (`0x00ff`); `{label}` as the
/// branch/jump target address (`0x00400010`); `{cc}`, `{sa}`, `{pos}` and
/// `{size}` in decimal; coprocessor-0 registers as `$12 (Status)`. For
/// `syscall`/`break`, `{imm}` is the 20-bit code. Unknown placeholders are
/// left as they are.
pub fn render_operation_with(instr: &Instr, pc: u32, reg_names: bool) -> String {
    let template = instr_doc(instr.op).operation;
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let substituted = after
            .find('}')
            .and_then(|end| operand_value(instr, pc, &after[..end], reg_names).map(|value| (end, value)));
        match substituted {
            Some((end, value)) => {
                push_operand(&mut out, value);
                rest = &after[end + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A substituted operand: plain text, or a signed number whose sign may be
/// folded into a preceding `+`/`-`.
enum OperandValue {
    Text(String),
    Signed(i32),
}

/// The text for placeholder `name` of `instr`, or `None` if `name` is not a placeholder.
fn operand_value(instr: &Instr, pc: u32, name: &str, reg_names: bool) -> Option<OperandValue> {
    use OperandValue::{Signed, Text};
    let syntax = instr.op.syntax();
    let gpr = |i: usize| Text(gpr_display(i, reg_names));
    let fpr = |i: usize| Text(format!("${}", fpr_name(i)));
    Some(match name {
        "rd" if syntax == Syntax::RtCp0 => {
            let n = instr.rd();
            match cp0_name(n) {
                "" => Text(format!("${n}")),
                cp0 => Text(format!("${n} ({cp0})")),
            }
        }
        "rd" => gpr(instr.rd()),
        "rs" => gpr(instr.rs()),
        "rt" => gpr(instr.rt()),
        "fd" => fpr(instr.fd()),
        "fs" => fpr(instr.fs()),
        "ft" => fpr(instr.ft()),
        "imm" if syntax == Syntax::Code => Text(instr.code().to_string()),
        "imm" => match instr.op.info().imm {
            ImmKind::Unsigned => Text(format!("0x{:04x}", instr.zimm())),
            ImmKind::Signed | ImmKind::None => Signed(instr.simm()),
        },
        "sa" => Text(instr.sa().to_string()),
        "cc" => Text(instr.cc().unwrap_or(0).to_string()),
        "pos" => Text(instr.pos().to_string()),
        "size" => Text(instr.size().to_string()),
        "label" => Text(format!("0x{:08x}", instr.static_target(pc)?)),
        _ => return None,
    })
}

/// Append an operand, turning `x + -5` into `x - 5` and `x - -5` into `x + 5`.
fn push_operand(out: &mut String, value: OperandValue) {
    match value {
        OperandValue::Text(text) => out.push_str(&text),
        OperandValue::Signed(v) if v < 0 && (out.ends_with("+ ") || out.ends_with("- ")) => {
            let flipped = if out.ends_with("+ ") { "- " } else { "+ " };
            out.truncate(out.len() - 2);
            out.push_str(flipped);
            out.push_str(&v.unsigned_abs().to_string());
        }
        OperandValue::Signed(v) => out.push_str(&v.to_string()),
    }
}

#[cfg(test)]
mod tests;
