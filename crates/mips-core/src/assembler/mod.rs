//! Two-pass MIPS assembler (MARS-compatible syntax).
//! OWNED BY: assembler agent — see DESIGN.md. This file is a stub with the
//! required public API; the implementation replaces the bodies.

use crate::program::{Diagnostic, Program, SourceLoc};
use std::path::PathBuf;

/// Assembler options.
#[derive(Clone, Debug, PartialEq)]
pub struct AsmOptions {
    /// Accept pseudo-instructions (and extended operand forms). When false,
    /// only real instructions with their basic operand syntax are accepted.
    pub allow_pseudo: bool,
    /// Branch delay slots are enabled: internal branches inside
    /// pseudo-instruction expansions get a `nop` in their delay slot.
    pub delay_slots: bool,
    /// Display name of the main source file (used in diagnostics).
    pub file_name: String,
    /// Directory used to resolve `.include "file"` paths.
    pub base_dir: Option<PathBuf>,
}

impl Default for AsmOptions {
    fn default() -> Self {
        Self { allow_pseudo: true, delay_slots: false, file_name: "untitled.asm".into(), base_dir: None }
    }
}

/// Assemble `source`. On success the returned program's `diagnostics` holds
/// any warnings; on failure every error (and warning) is returned, sorted by
/// location.
pub fn assemble(source: &str, opts: &AsmOptions) -> Result<Program, Vec<Diagnostic>> {
    let _ = (source, opts);
    Err(vec![Diagnostic::error(SourceLoc::new(0, 1), "assembler not implemented yet")])
}

/// Every pseudo-instruction mnemonic the assembler accepts (lowercase).
/// Some (e.g. `mul`, `div`, `beq`) are also real mnemonics: the operand form
/// decides which is used.
pub fn pseudo_mnemonics() -> &'static [&'static str] {
    &[
        "nop", "move", "li", "la", "li.s", "li.d", "neg", "negu", "not", "abs", "subi", "subiu", "mul", "mulu",
        "mulo", "mulou", "div", "divu", "rem", "remu", "seq", "sne", "sge", "sgeu", "sgt", "sgtu", "sle", "sleu",
        "b", "bal", "beqz", "bnez", "beq", "bne", "blt", "bltu", "bgt", "bgtu", "ble", "bleu", "bge", "bgeu", "rol",
        "ror", "ulw", "usw", "ulh", "ulhu", "ush", "ld", "sd", "l.s", "s.s", "l.d", "s.d", "mfc1.d", "mtc1.d",
    ]
}

/// Every directive the assembler accepts (lowercase, with the leading dot).
pub fn directive_names() -> &'static [&'static str] {
    &[
        ".text", ".data", ".ktext", ".kdata", ".word", ".half", ".byte", ".float", ".double", ".ascii", ".asciiz",
        ".space", ".align", ".globl", ".global", ".extern", ".eqv", ".macro", ".end_macro", ".include", ".set",
    ]
}
