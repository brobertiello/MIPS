//! Hover help for the token under the mouse pointer: instruction summaries
//! and syntax, pseudo-instruction expansions, directive and register
//! descriptions (from `mips_core::docs`), and where labels, macros and
//! `.eqv` constants are defined.
//!
//! The docs tables may be incomplete (or empty in a partial build); every
//! lookup falls back to information derived from the instruction table, so
//! the tooltip is never blank.

use super::highlight::{DocNames, IGNORED_DIRECTIVES, TokenKind, classify_line, is_pseudo};
use crate::panels::RefTarget;
use crate::run_loop::group_thousands;
use mips_core::docs;
use mips_core::isa::{Op, Syntax, registers};
use std::ops::Range;

/// What a token refers to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelpTarget {
    Instruction(Op),
    /// Lower-case pseudo-instruction mnemonic.
    Pseudo(String),
    /// Lower-case directive, with its dot.
    Directive(String),
    Gpr(usize),
    Fpr(usize),
    /// Coprocessor-0 register operand of `mfc0` / `mtc0`.
    Cp0(usize),
    Label {
        name: String,
        line: u32,
    },
    Macro {
        name: String,
        line: u32,
    },
    Eqv {
        name: String,
        line: u32,
        value: String,
    },
    MacroParam(String),
}

impl HelpTarget {
    /// The 1-based line where the name is defined (labels, macros, constants).
    pub fn definition_line(&self) -> Option<u32> {
        match self {
            HelpTarget::Label { line, .. } | HelpTarget::Macro { line, .. } | HelpTarget::Eqv { line, .. } => {
                Some(*line)
            }
            _ => None,
        }
    }

    /// Where this target is described in the built-in reference.
    pub fn reference(&self) -> Option<RefTarget> {
        match self {
            HelpTarget::Instruction(op) => Some(RefTarget::Instruction(*op)),
            HelpTarget::Pseudo(m) => Some(RefTarget::Pseudo(m.clone())),
            HelpTarget::Directive(d) => Some(RefTarget::Directive(d.clone())),
            HelpTarget::Gpr(n) => Some(RefTarget::Register(format!("${}", registers::gpr_name(*n)))),
            HelpTarget::Fpr(n) => Some(RefTarget::Register(format!("${}", registers::fpr_name(*n)))),
            // Modelled CP0 registers have their own page, e.g. `$12 (Status)`.
            HelpTarget::Cp0(n) => Some(match docs::cp0_doc(*n) {
                Some(d) => RefTarget::Register(d.name.to_string()),
                None => RefTarget::Topic("exceptions-and-interrupts".into()),
            }),
            HelpTarget::Macro { .. } | HelpTarget::Eqv { .. } | HelpTarget::MacroParam(_) => {
                Some(RefTarget::Topic("macros-and-eqv".into()))
            }
            HelpTarget::Label { .. } => None,
        }
    }

    /// Short name for menus, e.g. `add`, `$t0`, `.word`.
    pub fn display_name(&self) -> String {
        match self {
            HelpTarget::Instruction(op) => op.mnemonic().to_string(),
            HelpTarget::Pseudo(s) | HelpTarget::Directive(s) | HelpTarget::MacroParam(s) => s.clone(),
            HelpTarget::Gpr(n) => format!("${}", registers::gpr_name(*n)),
            HelpTarget::Fpr(n) => format!("${}", registers::fpr_name(*n)),
            HelpTarget::Cp0(n) => format!("${n}"),
            HelpTarget::Label { name, .. } | HelpTarget::Macro { name, .. } | HelpTarget::Eqv { name, .. } => {
                name.clone()
            }
        }
    }
}

/// One line of a help tooltip.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelpLine {
    /// Ordinary prose.
    Text(String),
    /// Assembly code / syntax (shown monospace).
    Code(String),
    /// De-emphasised hint.
    Hint(String),
}

/// The content of a hover tooltip.
///
/// `lines` is the flat list the editor's old tooltip draws; the other fields
/// are the typed sections of the hover card (WA §3.3.7, [`super::hover::card`]),
/// built from the same sources.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Help {
    /// The name, e.g. `add` or `$t0`.
    pub title: String,
    /// One-line summary shown next to the title.
    pub summary: String,
    pub lines: Vec<HelpLine>,
    /// Syntax lines (an instruction's operand template, a pseudo-instruction's
    /// forms, a directive's syntax), shown in one box.
    pub syntax: Vec<String>,
    /// The faint kind line: category · format (`Load · I-type`).
    pub kind: Option<String>,
    /// What it does, in plain language.
    pub description: Option<String>,
    /// The register-transfer notation of an instruction (`{rt} = MEM32[{rs} + {imm}]`).
    pub operation: Option<String>,
    /// The operation with the hovered line's operands (`$a0 = MEM32[$sp + 0]`),
    /// filled in by [`help_for_line`].
    pub on_this_line: Option<String>,
    /// Notes: exceptions, pitfalls.
    pub notes: Vec<String>,
    /// De-emphasised hints.
    pub hints: Vec<String>,
    /// The dashed footer line.
    pub footer: Option<HelpFooter>,
}

/// The footer of the hover card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HelpFooter {
    /// Instructions, pseudo-instructions, directives and registers:
    /// `F1 opens {name} in the Reference · Ctrl+click a label jumps to it`.
    Reference(String),
    /// Labels, macros and `.eqv` constants: `Ctrl+click jumps to line {n}`.
    JumpTo(u32),
}

impl HelpFooter {
    /// The footer as runs of (text, is a key); keys are drawn bold in `ink`.
    pub fn runs(&self) -> Vec<(String, bool)> {
        match self {
            HelpFooter::Reference(name) => vec![
                ("F1".to_string(), true),
                (format!(" opens {name} in the Reference"), false),
                ("  \u{b7}  ".to_string(), false),
                ("Ctrl+click".to_string(), true),
                (" a label jumps to it".to_string(), false),
            ],
            HelpFooter::JumpTo(line) => vec![
                ("Ctrl+click".to_string(), true),
                (format!(" jumps to line {}", group_thousands(u64::from(*line))), false),
            ],
        }
    }

    /// The footer as plain text.
    pub fn text(&self) -> String {
        self.runs().into_iter().map(|(t, _)| t).collect()
    }
}

/// The help target of the token at byte offset `byte` in `line`, with the
/// token's byte range.
pub fn target_at(line: &str, byte: usize, names: Option<&DocNames>) -> Option<(HelpTarget, Range<usize>)> {
    let tokens = classify_line(line, names);
    let idx = tokens.iter().position(|t| t.range.contains(&byte))?;
    let tok = &tokens[idx];
    let text = &line[tok.range.clone()];
    let target = match tok.kind {
        TokenKind::Instruction => HelpTarget::Instruction(Op::from_mnemonic(text)?),
        TokenKind::Pseudo => HelpTarget::Pseudo(text.to_ascii_lowercase()),
        TokenKind::Directive => HelpTarget::Directive(text.to_ascii_lowercase()),
        TokenKind::Register => {
            if let Some(n) = registers::parse_fpr(text) {
                HelpTarget::Fpr(n)
            } else {
                let n = registers::parse_gpr(text)?;
                // `mfc0 $t0, $12`: the second operand names a CP0 register.
                let mnemonic = tokens.iter().find(|t| t.kind == TokenKind::Instruction).map(|t| &line[t.range.clone()]);
                let is_cp0_move =
                    mnemonic.is_some_and(|m| m.eq_ignore_ascii_case("mfc0") || m.eq_ignore_ascii_case("mtc0"));
                let commas_before = tokens[..idx].iter().filter(|t| &line[t.range.clone()] == ",").count();
                match registers::parse_cp0(text) {
                    Some(c) if is_cp0_move && commas_before == 1 => HelpTarget::Cp0(c),
                    _ => HelpTarget::Gpr(n),
                }
            }
        }
        TokenKind::LabelDef | TokenKind::LabelRef => {
            let name = if text == ":" {
                // The colon of `name:` – use the label before it.
                let prev = tokens[..idx].iter().rev().find(|t| t.kind == TokenKind::LabelDef)?;
                &line[prev.range.clone()]
            } else {
                text
            };
            let line_no = names.and_then(|n| n.labels.get(name)).copied()?;
            HelpTarget::Label { name: name.to_string(), line: line_no }
        }
        TokenKind::MacroName => {
            let line_no = names.and_then(|n| n.macros.get(text)).copied()?;
            HelpTarget::Macro { name: text.to_string(), line: line_no }
        }
        TokenKind::EqvName => {
            let (line_no, value) = names.and_then(|n| n.eqvs.get(text)).cloned()?;
            HelpTarget::Eqv { name: text.to_string(), line: line_no, value }
        }
        TokenKind::MacroParam => HelpTarget::MacroParam(text.to_string()),
        _ => return None,
    };
    Some((target, tok.range.clone()))
}

/// The word (letters, digits, `_`, `.`, `$`) around byte offset `byte` of
/// `line`, e.g. to search the Reference for it. A sentence-ending `.` is
/// not part of it.
pub fn word_at(line: &str, byte: usize) -> Option<&str> {
    let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.' | '$');
    let byte = byte.min(line.len());
    if !line.is_char_boundary(byte) {
        return None;
    }
    let start = line[..byte].char_indices().rev().take_while(|&(_, c)| is_word(c)).last().map_or(byte, |(i, _)| i);
    let end = byte + line[byte..].chars().take_while(|&c| is_word(c)).map(char::len_utf8).sum::<usize>();
    let word = line[start..end].trim_end_matches('.');
    (!word.is_empty() && word != "$").then_some(word)
}

/// Operand template of a real instruction, e.g. `add $rd, $rs, $rt`.
pub fn syntax_template(op: Op) -> String {
    let operands = match op.syntax() {
        Syntax::None => "",
        Syntax::Code => {
            if op == Op::Break {
                "[code]"
            } else {
                ""
            }
        }
        Syntax::RdRsRt => "$rd, $rs, $rt",
        Syntax::RdRtRs => "$rd, $rt, $rs",
        Syntax::RdRtSa => "$rd, $rt, sa",
        Syntax::RsRt => "$rs, $rt",
        Syntax::Rs => "$rs",
        Syntax::Rd => "$rd",
        Syntax::RdRs => "$rd, $rs",
        Syntax::RdRt => "$rd, $rt",
        Syntax::RdRsCc => "$rd, $rs, cc",
        Syntax::RtRsImm => "$rt, $rs, imm",
        Syntax::RtImm => "$rt, imm",
        Syntax::RsImm => "$rs, imm",
        Syntax::RtMem => "$rt, offset($rs)",
        Syntax::RsRtLabel => "$rs, $rt, label",
        Syntax::RsLabel => "$rs, label",
        Syntax::Label => "label",
        Syntax::RtRsPosSize => "$rt, $rs, pos, size",
        Syntax::RtCp0 => "$rt, $rd",
        Syntax::RtFs => "$rt, $fs",
        Syntax::FtMem => "$ft, offset($rs)",
        Syntax::CcLabel => "cc, label",
        Syntax::FdFsFt => "$fd, $fs, $ft",
        Syntax::FdFs => "$fd, $fs",
        Syntax::FdFsCc => "$fd, $fs, cc",
        Syntax::FdFsRt => "$fd, $fs, $rt",
        Syntax::CcFsFt => "cc, $fs, $ft",
    };
    if operands.is_empty() { op.mnemonic().to_string() } else { format!("{} {operands}", op.mnemonic()) }
}

/// Whether register-doc `name` (e.g. `$f12`, `$f0-$f3`, `$f4, $f5`) covers FP register `n`.
fn fpr_doc_covers(name: &str, n: usize) -> bool {
    let name = name.split_whitespace().next().unwrap_or("").trim_end_matches(',');
    let parts: Vec<&str> = name.split(['-', '–']).collect();
    match parts.as_slice() {
        [one] => registers::parse_fpr(one) == Some(n),
        [lo, hi] => {
            let lo = registers::parse_fpr(lo);
            // Accept both `$f0-$f3` and `$f0-3`.
            let hi = registers::parse_fpr(hi).or_else(|| hi.parse().ok());
            matches!((lo, hi), (Some(lo), Some(hi)) if (lo..=hi).contains(&n))
        }
        _ => false,
    }
}

fn push_text(lines: &mut Vec<HelpLine>, s: &str) {
    if !s.trim().is_empty() {
        lines.push(HelpLine::Text(s.trim().to_string()));
    }
}

fn push_code(lines: &mut Vec<HelpLine>, s: &str) {
    for l in s.lines().filter(|l| !l.trim().is_empty()) {
        lines.push(HelpLine::Code(l.to_string()));
    }
}

/// Build the tooltip content for a target.
pub fn help_for(target: &HelpTarget) -> Help {
    let mut lines = Vec::new();
    let mut help = Help::default();
    let (title, summary) = match target {
        HelpTarget::Instruction(op) => {
            let doc = docs::instr_doc(*op);
            let documented = doc.op == *op && !doc.summary.is_empty();
            let kind = format!("{} · {}", op.category().label(), op.info().format.label());
            lines.push(HelpLine::Code(syntax_template(*op)));
            lines.push(HelpLine::Hint(kind.clone()));
            help.syntax.push(syntax_template(*op));
            help.kind = Some(kind);
            if documented {
                push_text(&mut lines, doc.description);
                if !doc.operation.is_empty() {
                    lines.push(HelpLine::Code(doc.operation.to_string()));
                    help.operation = Some(doc.operation.to_string());
                }
                push_text(&mut lines, doc.notes);
                help.description = non_empty(doc.description);
                help.notes.extend(non_empty(doc.notes));
            }
            if is_pseudo(op.mnemonic()) {
                let hint = format!("Other operand forms of `{}` are pseudo-instructions.", op.mnemonic());
                lines.push(HelpLine::Hint(hint.clone()));
                help.hints.push(hint);
            }
            let summary = if documented { doc.summary.to_string() } else { "Real MIPS instruction".to_string() };
            (op.mnemonic().to_string(), summary)
        }
        HelpTarget::Pseudo(m) => {
            let forms: Vec<&docs::PseudoDoc> =
                docs::pseudo_docs().iter().filter(|d| d.mnemonic.eq_ignore_ascii_case(m)).collect();
            for form in forms.iter().take(3) {
                lines.push(HelpLine::Code(form.syntax.to_string()));
                help.syntax.push(form.syntax.to_string());
                let expansion: Vec<&str> = form.expansion.lines().filter(|l| !l.trim().is_empty()).collect();
                if !expansion.is_empty() {
                    lines.push(HelpLine::Hint(format!("  expands to: {}", expansion.join("; "))));
                    help.hints.push(format!("{} expands to: {}", form.syntax.trim(), expansion.join("; ")));
                }
            }
            if forms.len() > 3 {
                let more = format!("…and {} more forms (see the Reference).", forms.len() - 3);
                lines.push(HelpLine::Hint(more.clone()));
                help.hints.push(more);
            }
            let about = "A pseudo-instruction: the assembler replaces it with one or more real instructions \
                         (using $at as a scratch register). The Text Segment shows the result.";
            lines.push(HelpLine::Text(about.to_string()));
            help.kind = Some("Pseudo-instruction".to_string());
            help.description = Some(
                "The assembler replaces it with one or more real instructions (using $at as a scratch \
                 register); the Assemble listing shows the result."
                    .to_string(),
            );
            let summary = forms.first().map(|d| d.summary.to_string()).filter(|s| !s.is_empty());
            (m.clone(), summary.unwrap_or_else(|| "Pseudo-instruction".to_string()))
        }
        HelpTarget::Directive(d) => {
            let doc = docs::directive_doc(d);
            if let Some(doc) = doc {
                if !doc.syntax.is_empty() {
                    lines.push(HelpLine::Code(doc.syntax.to_string()));
                    help.syntax.push(doc.syntax.to_string());
                }
                push_text(&mut lines, doc.description);
                help.description = non_empty(doc.description);
                if !doc.example.is_empty() {
                    lines.push(HelpLine::Hint("Example:".to_string()));
                    push_code(&mut lines, doc.example);
                }
            }
            help.kind = Some("Directive · no machine code".to_string());
            if IGNORED_DIRECTIVES.contains(&d.as_str()) {
                let hint = "Accepted for compatibility and ignored (with a warning).";
                lines.push(HelpLine::Hint(hint.to_string()));
                help.hints.push(hint.to_string());
            }
            let summary = doc.map(|x| x.summary.to_string()).filter(|s| !s.is_empty());
            (d.clone(), summary.unwrap_or_else(|| "Assembler directive".to_string()))
        }
        HelpTarget::Gpr(n) => {
            let name = format!("${}", registers::gpr_name(*n));
            let doc = docs::gpr_docs().iter().find(|d| d.name.starts_with('$') && d.number as usize == *n);
            if let Some(doc) = doc {
                push_text(&mut lines, doc.usage);
                help.description = non_empty(doc.usage);
                // No verdict for registers outside the convention ($zero, $k0, $k1).
                let verdict = match doc.convention() {
                    Some(true) => Some("Preserved across function calls (callee-saved)."),
                    Some(false) => Some("Not preserved across function calls."),
                    None => None,
                };
                if let Some(v) = verdict {
                    lines.push(HelpLine::Hint(v.into()));
                    help.hints.push(v.into());
                }
            }
            let also = format!("Also written ${n}.");
            lines.push(HelpLine::Hint(also.clone()));
            help.hints.push(also);
            (name, format!("General-purpose register {n}"))
        }
        HelpTarget::Fpr(n) => {
            let doc = docs::fpr_docs().iter().find(|d| fpr_doc_covers(d.name, *n));
            if let Some(doc) = doc {
                push_text(&mut lines, doc.usage);
                help.description = non_empty(doc.usage);
            }
            let even = n & !1;
            let pair = format!("A double uses the pair $f{even}/$f{} (low word in $f{even}).", even + 1);
            lines.push(HelpLine::Hint(pair.clone()));
            help.hints.push(pair);
            (format!("$f{n}"), format!("Floating-point register {n} (coprocessor 1)"))
        }
        HelpTarget::Cp0(n) => {
            let reg = registers::cp0_name(*n);
            let doc = docs::cp0_docs().iter().find(|d| d.number as usize == *n);
            if let Some(doc) = doc {
                push_text(&mut lines, doc.usage);
                help.description = non_empty(doc.usage);
            }
            if reg.is_empty() {
                let hint = "The simulator does not model this register (it reads as 0).";
                lines.push(HelpLine::Hint(hint.to_string()));
                help.hints.push(hint.to_string());
            }
            let what = if reg.is_empty() { String::new() } else { format!(" ({reg})") };
            (format!("${n}"), format!("Coprocessor 0 register {n}{what}"))
        }
        HelpTarget::Label { name, line } => {
            lines.push(HelpLine::Text(format!("Defined on line {line}.")));
            lines.push(HelpLine::Hint("Ctrl+click to go to its definition.".to_string()));
            help.description = Some(format!("Defined on line {}.", group_thousands(u64::from(*line))));
            (name.clone(), "Label".to_string())
        }
        HelpTarget::Macro { name, line } => {
            lines.push(HelpLine::Text(format!("Defined with .macro on line {line}.")));
            lines.push(HelpLine::Hint("Ctrl+click to go to its definition.".to_string()));
            help.description = Some(format!("Defined with .macro on line {}.", group_thousands(u64::from(*line))));
            (name.clone(), "Macro".to_string())
        }
        HelpTarget::Eqv { name, line, value } => {
            lines.push(HelpLine::Code(format!(".eqv {name} {value}")));
            let text = format!("Every later use of {name} is replaced by `{value}` (defined on line {line}).");
            lines.push(HelpLine::Text(text.clone()));
            lines.push(HelpLine::Hint("Ctrl+click to go to its definition.".to_string()));
            help.syntax.push(format!(".eqv {name} {value}"));
            help.description = Some(text);
            (name.clone(), "Constant (.eqv)".to_string())
        }
        HelpTarget::MacroParam(p) => {
            let text = format!("Inside the macro body, {p} is replaced by the argument given when the macro is used.");
            lines.push(HelpLine::Text(text.clone()));
            help.description = Some(text);
            (p.clone(), "Macro parameter".to_string())
        }
    };
    if target.reference().is_some() {
        lines.push(HelpLine::Hint("Right-click and choose \"Look up in Reference\" for the full page.".to_string()));
    }
    help.footer = match target {
        HelpTarget::Label { line, .. } | HelpTarget::Macro { line, .. } | HelpTarget::Eqv { line, .. } => {
            Some(HelpFooter::JumpTo(*line))
        }
        HelpTarget::MacroParam(_) => None,
        _ => Some(HelpFooter::Reference(title.clone())),
    };
    Help { title, summary, lines, ..help }
}

/// [`help_for`] for a token of the source line `line`: an instruction's
/// card also gets the operation with this line's operands ("on this line").
pub fn help_for_line(target: &HelpTarget, line: &str) -> Help {
    let mut help = help_for(target);
    if let HelpTarget::Instruction(op) = target {
        let operands = parse_operands(line);
        let operands: Vec<&str> = operands.iter().map(String::as_str).collect();
        help.on_this_line = instantiate_operation(*op, &operands);
    }
    help
}

/// `Some(text)` unless it is blank.
fn non_empty(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty()).then(|| s.to_string())
}

/// One operand slot of an instruction's syntax, with the placeholder it fills.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// A general-purpose register.
    Gpr(&'static str),
    /// A floating-point register.
    Fpr(&'static str),
    /// A coprocessor-0 register number (`$12`).
    Cp0(&'static str),
    /// A number (immediate, shift amount, position, size, condition flag).
    Value(&'static str),
    /// A label.
    Label,
    /// `offset(base)`: fills `{imm}` and `{rs}`.
    Mem,
}

/// The operand slots of a syntax, in the order they are written.
fn slots(syntax: Syntax) -> &'static [Slot] {
    use Slot::{Cp0, Fpr, Gpr, Label, Mem, Value};
    match syntax {
        Syntax::None => &[],
        Syntax::Code => &[Value("imm")],
        Syntax::RdRsRt => &[Gpr("rd"), Gpr("rs"), Gpr("rt")],
        Syntax::RdRtRs => &[Gpr("rd"), Gpr("rt"), Gpr("rs")],
        Syntax::RdRtSa => &[Gpr("rd"), Gpr("rt"), Value("sa")],
        Syntax::RsRt => &[Gpr("rs"), Gpr("rt")],
        Syntax::Rs => &[Gpr("rs")],
        Syntax::Rd => &[Gpr("rd")],
        Syntax::RdRs => &[Gpr("rd"), Gpr("rs")],
        Syntax::RdRt => &[Gpr("rd"), Gpr("rt")],
        Syntax::RdRsCc => &[Gpr("rd"), Gpr("rs"), Value("cc")],
        Syntax::RtRsImm => &[Gpr("rt"), Gpr("rs"), Value("imm")],
        Syntax::RtImm => &[Gpr("rt"), Value("imm")],
        Syntax::RsImm => &[Gpr("rs"), Value("imm")],
        Syntax::RtMem => &[Gpr("rt"), Mem],
        Syntax::RsRtLabel => &[Gpr("rs"), Gpr("rt"), Label],
        Syntax::RsLabel => &[Gpr("rs"), Label],
        Syntax::Label => &[Label],
        Syntax::RtRsPosSize => &[Gpr("rt"), Gpr("rs"), Value("pos"), Value("size")],
        Syntax::RtCp0 => &[Gpr("rt"), Cp0("rd")],
        Syntax::RtFs => &[Gpr("rt"), Fpr("fs")],
        Syntax::FtMem => &[Fpr("ft"), Mem],
        Syntax::CcLabel => &[Value("cc"), Label],
        Syntax::FdFsFt => &[Fpr("fd"), Fpr("fs"), Fpr("ft")],
        Syntax::FdFs => &[Fpr("fd"), Fpr("fs")],
        Syntax::FdFsCc => &[Fpr("fd"), Fpr("fs"), Value("cc")],
        Syntax::FdFsRt => &[Fpr("fd"), Fpr("fs"), Gpr("rt")],
        Syntax::CcFsFt => &[Value("cc"), Fpr("fs"), Fpr("ft")],
    }
}

/// Whether `s` is written like a number: decimal, hex, a character literal,
/// with an optional sign.
fn is_number(s: &str) -> bool {
    let digits = s.strip_prefix(['-', '+']).unwrap_or(s);
    digits.starts_with(|c: char| c.is_ascii_digit()) || digits.starts_with('\'')
}

/// The instruction's syntax with the user's operands filled in, if they fit.
///
/// `operands` are the operands as written ([`parse_operands`]), mapped in
/// `op.syntax()` order to the placeholders `{rd} {rs} {rt} {imm} {sa} {fd}
/// {fs} {ft} {cc} {pos} {size} {label}` of the instruction's documented
/// operation; `offset(base)` fills `{imm}` and `{rs}`. A condition flag the
/// line leaves out is 0, as the assembler assumes. `None` when the operation
/// is undocumented or the operands do not fit this instruction (a
/// pseudo-instruction form such as `lw $t0, label`).
pub fn instantiate_operation(op: Op, operands: &[&str]) -> Option<String> {
    let doc = docs::instr_doc(op);
    if doc.op != op || doc.operation.is_empty() {
        return None;
    }
    let slots = slots(op.syntax());
    let mut given: Vec<&str> = operands.iter().map(|o| o.trim()).collect();
    if op == Op::Jalr && given.len() == 1 {
        // `jalr $rs` links into $ra.
        given.insert(0, "$ra");
    }
    if given.len() + 1 == slots.len() {
        // The optional condition flag (`bc1t label`, `c.eq.s $f0, $f2`) or `break` code.
        if let Some(i) = slots.iter().position(|s| *s == Slot::Value("cc")) {
            given.insert(i, "0");
        } else if op.syntax() == Syntax::Code {
            given.push("0");
        }
    }
    if given.len() != slots.len() {
        return None;
    }
    let mut values: Vec<(&str, String)> = Vec::new();
    for (slot, text) in slots.iter().zip(&given) {
        let text = *text;
        match *slot {
            Slot::Gpr(name) => {
                registers::parse_gpr(text)?;
                values.push((name, text.to_string()));
            }
            Slot::Fpr(name) => {
                registers::parse_fpr(text)?;
                values.push((name, text.to_string()));
            }
            Slot::Cp0(name) => {
                registers::parse_cp0(text).or_else(|| registers::parse_gpr(text))?;
                values.push((name, text.to_string()));
            }
            Slot::Value(name) => {
                if text.is_empty() || text.starts_with('$') {
                    return None;
                }
                values.push((name, text.to_string()));
            }
            Slot::Label => {
                if text.is_empty() || text.starts_with('$') || text.contains(char::is_whitespace) {
                    return None;
                }
                values.push(("label", text.to_string()));
            }
            Slot::Mem => {
                let open = text.find('(')?;
                let base = text[open + 1..].strip_suffix(')')?.trim();
                registers::parse_gpr(base)?;
                let offset = text[..open].trim();
                let offset = if offset.is_empty() { "0" } else { offset };
                if !is_number(offset) {
                    return None;
                }
                values.push(("imm", offset.to_string()));
                values.push(("rs", base.to_string()));
            }
        }
    }
    fill_template(doc.operation, &values)
}

/// Replace the `{name}` placeholders of `template` with `values`; `None` if
/// a placeholder has no value. A negative value after `+ ` becomes `- n`.
fn fill_template(template: &str, values: &[(&str, String)]) -> Option<String> {
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let end = after.find('}')?;
        let value = values.iter().find(|(n, _)| *n == &after[..end]).map(|(_, v)| v.as_str())?;
        match value.strip_prefix('-') {
            Some(magnitude) if out.ends_with("+ ") => {
                out.truncate(out.len() - 2);
                out.push_str("- ");
                out.push_str(magnitude);
            }
            _ => out.push_str(value),
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

/// The code part of a source line: everything before a `#` that is not
/// inside a string or character literal.
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' => return &line[..i],
            None => {}
        }
    }
    line
}

/// The operands written on a source line, as written and trimmed: the
/// labels before the statement, its mnemonic and the comment are left out,
/// and the rest is split at the commas outside parentheses and quotes, e.g.
/// `fact: lw $a0, 0($sp) # n` → `["$a0", "0($sp)"]`.
pub fn parse_operands(line: &str) -> Vec<String> {
    let mut rest = strip_comment(line).trim();
    // Labels: `name:` (possibly several) before the statement.
    while let Some(colon) = rest.find(':') {
        let name = &rest[..colon];
        let is_label = !name.is_empty()
            && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '$'))
            && !name.starts_with('$');
        if !is_label {
            break;
        }
        rest = rest[colon + 1..].trim_start();
    }
    let Some(space) = rest.find(char::is_whitespace) else { return Vec::new() };
    let args = rest[space..].trim();
    if args.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut current = String::new();
    let mut depth = 0u32;
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in args.chars() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
                current.push(c);
            }
            None => match c {
                '"' | '\'' => {
                    quote = Some(c);
                    current.push(c);
                }
                '(' => {
                    depth += 1;
                    current.push(c);
                }
                ')' => {
                    depth = depth.saturating_sub(1);
                    current.push(c);
                }
                ',' if depth == 0 => out.push(std::mem::take(&mut current).trim().to_string()),
                _ => current.push(c),
            },
        }
    }
    out.push(current.trim().to_string());
    out
}

#[cfg(test)]
mod tests {
    use super::super::highlight::collect_names;
    use super::*;

    fn at(line: &str, needle: &str, names: Option<&DocNames>) -> Option<HelpTarget> {
        let byte = line.find(needle).expect("needle");
        target_at(line, byte, names).map(|(t, r)| {
            assert!(r.contains(&byte));
            t
        })
    }

    #[test]
    fn finds_targets() {
        let line = "loop: add $t0, $t1, $f2 # sum";
        let names = collect_names(line);
        assert_eq!(at(line, "add", None), Some(HelpTarget::Instruction(Op::Add)));
        assert_eq!(at(line, "$t0", None), Some(HelpTarget::Gpr(8)));
        assert_eq!(at(line, "$f2", None), Some(HelpTarget::Fpr(2)));
        assert_eq!(at(line, "loop", Some(&names)), Some(HelpTarget::Label { name: "loop".into(), line: 1 }));
        assert_eq!(at(line, ":", Some(&names)), Some(HelpTarget::Label { name: "loop".into(), line: 1 }));
        assert_eq!(at(line, "# sum", None), None);
        assert_eq!(at(line, ",", None), None);
        assert_eq!(at("li $v0, 4", "li", None), Some(HelpTarget::Pseudo("li".into())));
        assert_eq!(at(".WORD 5", ".WORD", None), Some(HelpTarget::Directive(".word".into())));
        assert_eq!(target_at("nop", 99, None), None);
    }

    #[test]
    fn cp0_operands() {
        assert_eq!(at("mfc0 $k0, $13", "$13", None), Some(HelpTarget::Cp0(13)));
        assert_eq!(at("mfc0 $k0, $13", "$k0", None), Some(HelpTarget::Gpr(26)));
        assert_eq!(at("add $12, $12, $12", "$12", None), Some(HelpTarget::Gpr(12)));
    }

    #[test]
    fn macro_and_eqv_targets() {
        let src = ".eqv N 8\n.macro done\nli $v0, 10\n.end_macro\nli $t0, N\ndone\n";
        let names = collect_names(src);
        assert_eq!(
            at("li $t0, N", "N", Some(&names)),
            Some(HelpTarget::Eqv { name: "N".into(), line: 1, value: "8".into() })
        );
        assert_eq!(at("done", "done", Some(&names)), Some(HelpTarget::Macro { name: "done".into(), line: 2 }));
        assert_eq!(at("move $a0, %x", "%x", None), Some(HelpTarget::MacroParam("%x".into())));
        // Without document names, references cannot be resolved.
        assert_eq!(at("j loop", "loop", None), None);
    }

    #[test]
    fn syntax_templates() {
        assert_eq!(syntax_template(Op::Add), "add $rd, $rs, $rt");
        assert_eq!(syntax_template(Op::Lw), "lw $rt, offset($rs)");
        assert_eq!(syntax_template(Op::Syscall), "syscall");
        assert_eq!(syntax_template(Op::Break), "break [code]");
        assert_eq!(syntax_template(Op::Eret), "eret");
        assert_eq!(syntax_template(Op::CEqS), "c.eq.s cc, $fs, $ft");
        for op in Op::all() {
            assert!(syntax_template(op).starts_with(op.mnemonic()));
        }
    }

    #[test]
    fn help_is_never_empty() {
        let targets = [
            HelpTarget::Instruction(Op::Mul),
            HelpTarget::Pseudo("blt".into()),
            HelpTarget::Directive(".word".into()),
            HelpTarget::Directive(".ent".into()),
            HelpTarget::Gpr(29),
            HelpTarget::Fpr(13),
            HelpTarget::Cp0(12),
            HelpTarget::Cp0(3),
            HelpTarget::Label { name: "main".into(), line: 3 },
            HelpTarget::Macro { name: "m".into(), line: 1 },
            HelpTarget::Eqv { name: "N".into(), line: 1, value: "8".into() },
            HelpTarget::MacroParam("%x".into()),
        ];
        for t in &targets {
            let h = help_for(t);
            assert!(!h.title.is_empty() && !h.summary.is_empty(), "{t:?}");
            assert!(!h.lines.is_empty(), "{t:?}");
        }
        let mul = help_for(&HelpTarget::Instruction(Op::Mul));
        assert_eq!(mul.title, "mul");
        assert_eq!(mul.lines[0], HelpLine::Code("mul $rd, $rs, $rt".into()));
        assert!(mul.lines.iter().any(|l| matches!(l, HelpLine::Hint(h) if h.contains("pseudo"))));
        assert_eq!(help_for(&HelpTarget::Gpr(29)).title, "$sp");
        // A verdict on preservation only for registers inside the calling convention.
        let verdict = |n: usize| {
            help_for(&HelpTarget::Gpr(n))
                .lines
                .iter()
                .any(|l| matches!(l, HelpLine::Hint(h) if h.contains("reserved across")))
        };
        assert!(verdict(16) && verdict(8));
        assert!(!verdict(0) && !verdict(26) && !verdict(27), "$zero, $k0 and $k1 have no convention");
        assert_eq!(help_for(&HelpTarget::Cp0(12)).summary, "Coprocessor 0 register 12 (Status)");
    }

    #[test]
    fn fpr_doc_ranges() {
        assert!(fpr_doc_covers("$f12", 12));
        assert!(!fpr_doc_covers("$f12", 13));
        assert!(fpr_doc_covers("$f0-$f3", 2));
        assert!(fpr_doc_covers("$f4–$f10", 10));
        assert!(fpr_doc_covers("$f0-3", 3));
        assert!(!fpr_doc_covers("$f0-$f3", 4));
        assert!(!fpr_doc_covers("cc0-7", 1));
    }

    #[test]
    fn references() {
        assert_eq!(HelpTarget::Instruction(Op::Add).reference(), Some(RefTarget::Instruction(Op::Add)));
        assert_eq!(HelpTarget::Gpr(8).reference(), Some(RefTarget::Register("$t0".into())));
        assert_eq!(HelpTarget::Fpr(12).reference(), Some(RefTarget::Register("$f12".into())));
        assert_eq!(HelpTarget::Cp0(12).reference(), Some(RefTarget::Register("$12 (Status)".into())));
        assert_eq!(HelpTarget::Cp0(3).reference(), Some(RefTarget::Topic("exceptions-and-interrupts".into())));
        assert_eq!(HelpTarget::Label { name: "x".into(), line: 1 }.reference(), None);
        assert_eq!(HelpTarget::Label { name: "x".into(), line: 4 }.definition_line(), Some(4));
        assert_eq!(HelpTarget::Fpr(4).display_name(), "$f4");
    }

    #[test]
    fn words_for_a_reference_search() {
        let line = "loop:   frobnicate $t0   # print the sum.";
        let at = |needle: &str, offset: usize| line.find(needle).unwrap() + offset;
        assert_eq!(word_at(line, at("frob", 3)), Some("frobnicate"));
        assert_eq!(word_at(line, at("frob", 10)), Some("frobnicate"), "caret just after the word");
        assert_eq!(word_at(line, at("loop", 0)), Some("loop"));
        assert_eq!(word_at(line, at("print", 2)), Some("print"), "words in comments too");
        assert_eq!(word_at(line, at("sum", 3)), Some("sum"), "without the full stop");
        assert_eq!(word_at(line, at("$t0", 1)), Some("$t0"));
        assert_eq!(word_at(line, at("#", 0)), None);
        assert_eq!(word_at("   ", 1), None);
        assert_eq!(word_at("", 0), None);
        assert_eq!(word_at("é", 1), None, "not a char boundary");
        assert_eq!(word_at("x", 99), Some("x"));
    }
}

#[cfg(test)]
mod section_tests {
    use super::*;

    fn on_line(op: Op, line: &str) -> Option<String> {
        let operands = parse_operands(line);
        let operands: Vec<&str> = operands.iter().map(String::as_str).collect();
        instantiate_operation(op, &operands)
    }

    #[test]
    fn operands_as_written() {
        assert_eq!(parse_operands("    lw   $a0, 0($sp)      # restore n"), vec!["$a0", "0($sp)"]);
        assert_eq!(parse_operands("fact: addi $sp, $sp, -8"), vec!["$sp", "$sp", "-8"]);
        assert_eq!(parse_operands("a: b: jal fact"), vec!["fact"]);
        assert_eq!(parse_operands("li $t0, ','  # comma"), vec!["$t0", "','"]);
        assert_eq!(parse_operands("la $a0, msg # \"x, y\""), vec!["$a0", "msg"]);
        assert_eq!(parse_operands("syscall"), Vec::<String>::new());
        assert_eq!(parse_operands("   # only a comment"), Vec::<String>::new());
        assert_eq!(parse_operands("main:"), Vec::<String>::new());
        assert_eq!(parse_operands("add $t0,,$t1"), vec!["$t0", "", "$t1"]);
    }

    #[test]
    fn instantiates_lw_sw_add_beq_j() {
        assert_eq!(on_line(Op::Lw, "lw $a0, 0($sp)").as_deref(), Some("$a0 = MEM32[$sp + 0]"));
        assert_eq!(on_line(Op::Lw, "lw $t0, ($t1)").as_deref(), Some("$t0 = MEM32[$t1 + 0]"));
        assert_eq!(on_line(Op::Lw, "lw $t0, -4($fp)").as_deref(), Some("$t0 = MEM32[$fp - 4]"));
        assert_eq!(on_line(Op::Sw, "sw $ra, 4($sp)").as_deref(), Some("MEM32[$sp + 4] = $ra"));
        assert_eq!(on_line(Op::Add, "add $t0, $t1, $t2").as_deref(), Some("$t0 = $t1 + $t2"));
        assert_eq!(on_line(Op::Addi, "addi $sp, $sp, -8").as_deref(), Some("$sp = $sp - 8"));
        assert_eq!(on_line(Op::Beq, "beq $t1, $zero, too_big").as_deref(), Some("if ($t1 == $zero) PC = too_big"));
        assert_eq!(on_line(Op::J, "j print").as_deref(), Some("PC = print"));
        assert_eq!(on_line(Op::Jal, "jal fact").as_deref(), Some("$ra = PC + 4; PC = fact"));
    }

    #[test]
    fn pseudo_forms_and_mismatches_give_nothing() {
        // `li` is a pseudo-instruction: no real instruction to instantiate, and its card has no row.
        assert_eq!(Op::from_mnemonic("li"), None);
        let li = help_for_line(&HelpTarget::Pseudo("li".into()), "li $v0, 4");
        assert_eq!(li.on_this_line, None);
        // Pseudo-instruction forms of real mnemonics.
        assert_eq!(on_line(Op::Lw, "lw $t0, label"), None, "label form");
        assert_eq!(on_line(Op::Lw, "lw $t0, label($t1)"), None);
        assert_eq!(on_line(Op::Add, "add $t0, $t1, 5"), None, "immediate form");
        // Wrong operand counts or kinds.
        assert_eq!(on_line(Op::Add, "add $t0, $t1"), None);
        assert_eq!(on_line(Op::Add, "add $t0,,$t1"), None);
        assert_eq!(on_line(Op::J, "j $t0"), None);
        assert_eq!(on_line(Op::Lw, "lw $t0, 0($nope)"), None);
    }

    #[test]
    fn optional_condition_flags_and_codes() {
        assert_eq!(on_line(Op::Break, "break").as_deref(), Some("raise Breakpoint exception (code 0)"));
        let bc1t = on_line(Op::Bc1t, "bc1t done").expect("bc1t");
        assert!(bc1t.contains("done") && bc1t.contains('0'), "{bc1t}");
        let cc2 = on_line(Op::Bc1t, "bc1t 2, done").expect("bc1t with a flag");
        assert!(cc2.contains("done") && cc2.contains('2') && cc2 != bc1t, "{cc2}");
        assert!(on_line(Op::CEqS, "c.eq.s $f0, $f2").is_some());
    }

    #[test]
    fn every_documented_instruction_instantiates_its_sample() {
        use crate::panels::reference::isa_info::{sample_assembly, sample_instr};
        for op in Op::all() {
            let doc = docs::instr_doc(op);
            if doc.op != op || doc.operation.is_empty() {
                continue;
            }
            let Some(instr) = sample_instr(op) else { continue };
            let line = sample_assembly(&instr);
            let got = on_line(op, &line);
            assert!(got.as_deref().is_some_and(|s| !s.contains('{')), "{op:?}: {line:?} → {got:?}");
        }
    }

    #[test]
    fn typed_sections_of_lw() {
        let h = help_for_line(&HelpTarget::Instruction(Op::Lw), "        lw   $a0, 0($sp)     # restore n");
        assert_eq!(h.title, "lw");
        assert_eq!(h.summary, "Load word");
        assert_eq!(h.syntax, vec!["lw $rt, offset($rs)"]);
        assert_eq!(h.kind.as_deref(), Some("Load · I-type"));
        assert!(h.description.as_deref().is_some_and(|d| d.starts_with("Loads a 32-bit word")));
        assert_eq!(h.operation.as_deref(), Some("{rt} = MEM32[{rs} + {imm}]"));
        assert_eq!(h.on_this_line.as_deref(), Some("$a0 = MEM32[$sp + 0]"));
        assert_eq!(h.notes.len(), 1);
        assert_eq!(h.footer, Some(HelpFooter::Reference("lw".into())));
        assert_eq!(h.footer.unwrap().text(), "F1 opens lw in the Reference  \u{b7}  Ctrl+click a label jumps to it");
    }

    #[test]
    fn footers_by_target() {
        let label = help_for(&HelpTarget::Label { name: "fact".into(), line: 1207 });
        assert_eq!(label.footer, Some(HelpFooter::JumpTo(1207)));
        assert_eq!(label.footer.unwrap().text(), "Ctrl+click jumps to line 1,207");
        let eqv = help_for(&HelpTarget::Eqv { name: "N".into(), line: 3, value: "8".into() });
        assert_eq!(eqv.footer, Some(HelpFooter::JumpTo(3)));
        assert_eq!(eqv.syntax, vec![".eqv N 8"]);
        assert_eq!(help_for(&HelpTarget::Gpr(29)).footer, Some(HelpFooter::Reference("$sp".into())));
        assert_eq!(
            help_for(&HelpTarget::Directive(".word".into())).footer,
            Some(HelpFooter::Reference(".word".into()))
        );
        assert_eq!(help_for(&HelpTarget::MacroParam("%x".into())).footer, None);
        let li = help_for(&HelpTarget::Pseudo("li".into()));
        assert!(!li.syntax.is_empty() && li.kind.as_deref() == Some("Pseudo-instruction"));
        assert!(li.hints.iter().any(|h| h.contains("expands to")));
    }
}
