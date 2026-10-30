//! Two-pass MIPS assembler (MARS-compatible syntax).
//!
//! Pipeline (see DESIGN.md §5):
//!
//! 1. `lexer` tokenises each line (`expr` parses constant expressions and
//!    `operands` classifies instruction operands);
//! 2. `preprocess` handles `.include`, `.eqv` and macros, producing a flat
//!    list of statements;
//! 3. `passes`: pass 1 assigns addresses (labels, directives, instruction
//!    sizes); pass 2 evaluates operands and encodes every word through
//!    [`crate::isa::encode`]. Instruction forms and pseudo-instruction
//!    expansions live in `instr`.
//!
//! Errors never stop assembly early: every bad statement is reported (with
//! line and column) and the rest of the program is still checked.
//!
//! ```
//! use mips_core::assembler::{AsmOptions, assemble};
//!
//! let program = assemble("main: li $v0, 10\n      syscall", &AsmOptions::default()).unwrap();
//! assert_eq!(program.text.len(), 2);
//! assert_eq!(program.symbol("main").unwrap().addr, 0x0040_0000);
//!
//! let errors = assemble("addd $t0, $t1, $t2", &AsmOptions::default()).unwrap_err();
//! assert_eq!(errors[0].message, "unknown instruction 'addd' - did you mean 'add'?");
//! ```

mod expr;
mod instr;
mod lexer;
mod operands;
mod passes;
mod preprocess;

#[cfg(test)]
mod tests;

use crate::program::{DataItem, Diagnostic, Program, SourceFile, Symbol};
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

/// An error about one statement: message plus (optional) 1-based column.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct AsmError {
    pub msg: String,
    pub col: Option<u32>,
}

impl AsmError {
    pub fn new(msg: impl Into<String>, col: u32) -> Self {
        Self { msg: msg.into(), col: Some(col) }
    }

    pub fn nocol(msg: impl Into<String>) -> Self {
        Self { msg: msg.into(), col: None }
    }
}

/// Assemble `source`. On success the returned program's `diagnostics` holds
/// any warnings; on failure every error (and warning) is returned, sorted by
/// location.
pub fn assemble(source: &str, opts: &AsmOptions) -> Result<Program, Vec<Diagnostic>> {
    let report = assemble_report(source, opts);
    report.program.ok_or(report.diagnostics)
}

/// Full result of an assembly, successful or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsmReport {
    /// The program, if there were no errors (its `diagnostics` holds the warnings).
    pub program: Option<Program>,
    /// Every error and warning, sorted by location.
    pub diagnostics: Vec<Diagnostic>,
    /// The source files involved (index = `SourceLoc::file`), so diagnostics can
    /// name `.include`d files even when assembly failed.
    pub files: Vec<SourceFile>,
    /// Every label with its address, as in [`Program::symbols`]. Also filled
    /// when assembly failed: then the addresses are provisional (a statement
    /// with an error may not have its final size yet).
    pub symbols: Vec<Symbol>,
    /// Every data declaration, sorted by address, as in
    /// [`Program::data_items`]. Also filled when assembly failed.
    pub data_items: Vec<DataItem>,
}

/// Like [`assemble`], but also returns the file list, the symbols and the
/// data declarations on failure.
pub fn assemble_report(source: &str, opts: &AsmOptions) -> AsmReport {
    let mut diags = Vec::new();
    let pre = preprocess::preprocess(source, opts, &mut diags);
    let out = passes::run(&pre, opts, &mut diags);
    diags.sort_by_key(|d| (d.loc, d.column));
    let files = pre.files;
    if diags.iter().any(Diagnostic::is_error) {
        return AsmReport {
            program: None,
            diagnostics: diags,
            files,
            symbols: out.symbols,
            data_items: out.data_items,
        };
    }
    let program = Program {
        files: files.clone(),
        text: out.text,
        data: out.data,
        symbols: out.symbols.clone(),
        data_items: out.data_items.clone(),
        diagnostics: diags.clone(),
    };
    AsmReport { program: Some(program), diagnostics: diags, files, symbols: out.symbols, data_items: out.data_items }
}

/// Every pseudo-instruction mnemonic the assembler accepts (lowercase).
/// Some (e.g. `mul`, `div`, `beq`) are also real mnemonics: the operand form
/// decides which is used.
pub fn pseudo_mnemonics() -> &'static [&'static str] {
    &[
        "nop", "move", "li", "la", "li.s", "li.d", "neg", "negu", "not", "abs", "subi", "subiu", "mul", "mulu", "mulo",
        "mulou", "div", "divu", "rem", "remu", "seq", "sne", "sge", "sgeu", "sgt", "sgtu", "sle", "sleu", "b", "bal",
        "beqz", "bnez", "beq", "bne", "blt", "bltu", "bgt", "bgtu", "ble", "bleu", "bge", "bgeu", "rol", "ror", "ulw",
        "usw", "ulh", "ulhu", "ush", "ld", "sd", "l.s", "s.s", "l.d", "s.d", "mfc1.d", "mtc1.d",
    ]
}

/// Every directive the assembler accepts (lowercase, with the leading dot).
pub fn directive_names() -> &'static [&'static str] {
    &[
        ".text",
        ".data",
        ".ktext",
        ".kdata",
        ".word",
        ".half",
        ".byte",
        ".float",
        ".double",
        ".ascii",
        ".asciiz",
        ".asciz",
        ".space",
        ".align",
        ".globl",
        ".global",
        ".extern",
        ".eqv",
        ".macro",
        ".end_macro",
        ".include",
        ".set",
    ]
}

/// Directives from other assemblers (GCC/SPIM output) that are recognised
/// but ignored with a warning. They are not part of [`directive_names`].
pub fn ignored_directive_names() -> &'static [&'static str] {
    IGNORED_DIRECTIVES
}

pub(crate) const IGNORED_DIRECTIVES: &[&str] =
    &[".ent", ".end", ".frame", ".mask", ".fmask", ".type", ".size", ".section"];

/// Other assemblers' spellings accepted as aliases: (alias, directive).
pub(crate) const DIRECTIVE_ALIASES: &[(&str, &str)] = &[(".asciz", ".asciiz")];

/// The directive an alias stands for (lowercase in, lowercase out).
pub(crate) fn canonical_directive(lower: &str) -> &str {
    DIRECTIVE_ALIASES.iter().find(|(alias, _)| *alias == lower).map_or(lower, |(_, d)| d)
}

/// True if `lower` (lowercase, with the dot) is a directive the assembler
/// performs, including aliases.
pub(crate) fn is_directive_name(lower: &str) -> bool {
    directive_names().contains(&canonical_directive(lower))
}

/// True if `name` (any case, with the dot) is a directive the assembler
/// performs or one it recognises and ignores (`.ent`, `.type`, ...).
pub(crate) fn is_any_directive(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    is_directive_name(&lower) || IGNORED_DIRECTIVES.contains(&lower.as_str())
}

/// True if `name` is a real or pseudo instruction mnemonic (case-insensitive).
pub(crate) fn is_mnemonic(name: &str) -> bool {
    if crate::isa::Op::from_mnemonic(name).is_some() {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    pseudo_mnemonics().contains(&lower.as_str())
}

/// Edit distance between two strings (by characters, case-insensitive):
/// insertions, deletions, substitutions and swaps of two adjacent characters
/// each cost 1 (optimal string alignment), so the common slip `bqe` is one
/// edit away from `beq`.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().map(|c| c.to_ascii_lowercase()).collect();
    let b: Vec<char> = b.chars().map(|c| c.to_ascii_lowercase()).collect();
    // d[i][j] = distance between a[..i] and b[..j], kept as three rows.
    let mut before: Vec<usize> = vec![0; b.len() + 1];
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let sub = prev[j - 1] + usize::from(a[i - 1] != b[j - 1]);
            let mut d = sub.min(prev[j] + 1).min(cur[j - 1] + 1);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d = d.min(before[j - 2] + 1);
            }
            cur[j] = d;
        }
        std::mem::swap(&mut before, &mut prev);
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// The closest candidate to `word`, if it is close enough to be a likely typo
/// (and keeps at least half of its characters, so `x` never suggests `b`).
/// Earlier candidates win ties, so list the most likely ones first.
pub(crate) fn suggest<'a>(word: &str, candidates: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let limit = if word.chars().count() <= 3 { 1 } else { 2 };
    suggest_within(word, candidates, limit)
}

/// Like [`suggest`] with an explicit maximum edit distance.
pub(crate) fn suggest_within<'a>(
    word: &str,
    candidates: impl Iterator<Item = &'a str>,
    limit: usize,
) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    for c in candidates {
        if c == word {
            continue;
        }
        let d = edit_distance(word, c);
        if d <= limit && 2 * d <= c.chars().count() && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| c)
}
