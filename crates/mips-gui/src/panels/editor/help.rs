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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Help {
    /// The name, e.g. `add` or `$t0`.
    pub title: String,
    /// One-line summary shown next to the title.
    pub summary: String,
    pub lines: Vec<HelpLine>,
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
    let (title, summary) = match target {
        HelpTarget::Instruction(op) => {
            let doc = docs::instr_doc(*op);
            let documented = doc.op == *op && !doc.summary.is_empty();
            lines.push(HelpLine::Code(syntax_template(*op)));
            lines.push(HelpLine::Hint(format!("{} · {}", op.category().label(), op.info().format.label())));
            if documented {
                push_text(&mut lines, doc.description);
                if !doc.operation.is_empty() {
                    lines.push(HelpLine::Code(doc.operation.to_string()));
                }
                push_text(&mut lines, doc.notes);
            }
            if is_pseudo(op.mnemonic()) {
                lines.push(HelpLine::Hint(format!(
                    "Other operand forms of `{}` are pseudo-instructions.",
                    op.mnemonic()
                )));
            }
            let summary = if documented { doc.summary.to_string() } else { "Real MIPS instruction".to_string() };
            (op.mnemonic().to_string(), summary)
        }
        HelpTarget::Pseudo(m) => {
            let forms: Vec<&docs::PseudoDoc> =
                docs::pseudo_docs().iter().filter(|d| d.mnemonic.eq_ignore_ascii_case(m)).collect();
            for form in forms.iter().take(3) {
                lines.push(HelpLine::Code(form.syntax.to_string()));
                let expansion: Vec<&str> = form.expansion.lines().filter(|l| !l.trim().is_empty()).collect();
                if !expansion.is_empty() {
                    lines.push(HelpLine::Hint(format!("  expands to: {}", expansion.join("; "))));
                }
            }
            if forms.len() > 3 {
                lines.push(HelpLine::Hint(format!("…and {} more forms (see the Reference).", forms.len() - 3)));
            }
            lines.push(HelpLine::Text(
                "A pseudo-instruction: the assembler replaces it with one or more real instructions \
                 (using $at as a scratch register). The Text Segment shows the result."
                    .to_string(),
            ));
            let summary = forms.first().map(|d| d.summary.to_string()).filter(|s| !s.is_empty());
            (m.clone(), summary.unwrap_or_else(|| "Pseudo-instruction".to_string()))
        }
        HelpTarget::Directive(d) => {
            let doc = docs::directive_doc(d);
            if let Some(doc) = doc {
                if !doc.syntax.is_empty() {
                    lines.push(HelpLine::Code(doc.syntax.to_string()));
                }
                push_text(&mut lines, doc.description);
                if !doc.example.is_empty() {
                    lines.push(HelpLine::Hint("Example:".to_string()));
                    push_code(&mut lines, doc.example);
                }
            }
            if IGNORED_DIRECTIVES.contains(&d.as_str()) {
                lines.push(HelpLine::Hint("Accepted for compatibility and ignored (with a warning).".to_string()));
            }
            let summary = doc.map(|x| x.summary.to_string()).filter(|s| !s.is_empty());
            (d.clone(), summary.unwrap_or_else(|| "Assembler directive".to_string()))
        }
        HelpTarget::Gpr(n) => {
            let name = format!("${}", registers::gpr_name(*n));
            let doc = docs::gpr_docs().iter().find(|d| d.name.starts_with('$') && d.number as usize == *n);
            if let Some(doc) = doc {
                push_text(&mut lines, doc.usage);
                // No verdict for registers outside the convention ($zero, $k0, $k1).
                match doc.convention() {
                    Some(true) => lines.push(HelpLine::Hint("Preserved across function calls (callee-saved).".into())),
                    Some(false) => lines.push(HelpLine::Hint("Not preserved across function calls.".into())),
                    None => {}
                }
            }
            lines.push(HelpLine::Hint(format!("Also written ${n}.")));
            (name, format!("General-purpose register {n}"))
        }
        HelpTarget::Fpr(n) => {
            let doc = docs::fpr_docs().iter().find(|d| fpr_doc_covers(d.name, *n));
            if let Some(doc) = doc {
                push_text(&mut lines, doc.usage);
            }
            let even = n & !1;
            lines.push(HelpLine::Hint(format!(
                "A double uses the pair $f{even}/$f{} (low word in $f{even}).",
                even + 1
            )));
            (format!("$f{n}"), format!("Floating-point register {n} (coprocessor 1)"))
        }
        HelpTarget::Cp0(n) => {
            let reg = registers::cp0_name(*n);
            let doc = docs::cp0_docs().iter().find(|d| d.number as usize == *n);
            if let Some(doc) = doc {
                push_text(&mut lines, doc.usage);
            }
            if reg.is_empty() {
                lines.push(HelpLine::Hint("The simulator does not model this register (it reads as 0).".to_string()));
            }
            let what = if reg.is_empty() { String::new() } else { format!(" ({reg})") };
            (format!("${n}"), format!("Coprocessor 0 register {n}{what}"))
        }
        HelpTarget::Label { name, line } => {
            lines.push(HelpLine::Text(format!("Defined on line {line}.")));
            lines.push(HelpLine::Hint("Ctrl+click to go to its definition.".to_string()));
            (name.clone(), "Label".to_string())
        }
        HelpTarget::Macro { name, line } => {
            lines.push(HelpLine::Text(format!("Defined with .macro on line {line}.")));
            lines.push(HelpLine::Hint("Ctrl+click to go to its definition.".to_string()));
            (name.clone(), "Macro".to_string())
        }
        HelpTarget::Eqv { name, line, value } => {
            lines.push(HelpLine::Code(format!(".eqv {name} {value}")));
            lines.push(HelpLine::Text(format!(
                "Every later use of {name} is replaced by `{value}` (defined on line {line})."
            )));
            lines.push(HelpLine::Hint("Ctrl+click to go to its definition.".to_string()));
            (name.clone(), "Constant (.eqv)".to_string())
        }
        HelpTarget::MacroParam(p) => {
            lines.push(HelpLine::Text(format!(
                "Inside the macro body, {p} is replaced by the argument given when the macro is used."
            )));
            (p.clone(), "Macro parameter".to_string())
        }
    };
    if target.reference().is_some() {
        lines.push(HelpLine::Hint("Right-click and choose \"Look up in Reference\" for the full page.".to_string()));
    }
    Help { title, summary, lines }
}

/// The instruction's syntax with the user's operands filled in, if they fit.
pub fn instantiate_operation(op: Op, operands: &[&str]) -> Option<String> {
    // stub → W-HELP
    let _ = (op, operands);
    None
}

/// The operands written on a source line.
pub fn parse_operands(line: &str) -> Vec<String> {
    // stub → W-HELP
    let _ = line;
    Vec::new()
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
