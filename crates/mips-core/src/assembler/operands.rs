//! Splitting a statement into operands and classifying each operand.

use super::AsmError;
use super::expr::{Expr, parse_expr};
use super::lexer::{RegTok, TokKind, Token, join_tokens};
use crate::isa::registers::parse_gpr;

/// A parsed instruction operand.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Opnd {
    /// General-purpose register (`numeric`: written as `$8` rather than `$t0`).
    Gpr { num: u8, numeric: bool, col: u32, text: String },
    /// Floating-point register.
    Fpr { num: u8, col: u32, text: String },
    /// Immediate value, label or constant expression.
    Imm(Expr),
    /// Memory operand `offset($base)` or `($base)`.
    Mem { off: Option<Expr>, base: u8, col: u32, text: String },
    /// Floating-point literal (only for `li.s` / `li.d`).
    Float { v: f64, col: u32, text: String },
}

/// Operand kinds, used to pick an instruction form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum K {
    /// Integer register.
    G,
    /// Floating-point register.
    F,
    /// Immediate / label / expression.
    I,
    /// Memory operand `offset($rs)`.
    M,
    /// Floating-point number.
    X,
}

impl K {
    /// Description used in "expected ..." messages.
    pub fn expected(self) -> &'static str {
        match self {
            K::G => "an integer register (like $t0)",
            K::F => "a floating-point register (like $f0)",
            K::I => "a number or label",
            K::M => "a memory operand (like 4($sp))",
            K::X => "a floating-point number (like 1.5)",
        }
    }
}

impl Opnd {
    pub fn kind(&self) -> K {
        match self {
            Opnd::Gpr { .. } => K::G,
            Opnd::Fpr { .. } => K::F,
            Opnd::Imm(_) => K::I,
            Opnd::Mem { .. } => K::M,
            Opnd::Float { .. } => K::X,
        }
    }

    pub fn col(&self) -> u32 {
        match self {
            Opnd::Gpr { col, .. } | Opnd::Fpr { col, .. } | Opnd::Mem { col, .. } | Opnd::Float { col, .. } => *col,
            Opnd::Imm(e) => e.col,
        }
    }

    pub fn text(&self) -> &str {
        match self {
            Opnd::Gpr { text, .. } | Opnd::Fpr { text, .. } | Opnd::Mem { text, .. } | Opnd::Float { text, .. } => text,
            Opnd::Imm(e) => &e.text,
        }
    }

    /// Description of what this operand is, for error messages.
    pub fn describe(&self) -> &'static str {
        match self {
            Opnd::Gpr { .. } => "an integer register",
            Opnd::Fpr { .. } => "a floating-point register",
            Opnd::Imm(e) if e.as_symbol().is_some() => "a label",
            Opnd::Imm(_) => "a number",
            Opnd::Mem { .. } => "a memory operand",
            Opnd::Float { .. } => "a floating-point number",
        }
    }
}

fn ends_value(t: &Token) -> bool {
    matches!(
        t.kind,
        TokKind::Int(_)
            | TokKind::Float(_)
            | TokKind::Char(_)
            | TokKind::Str(_)
            | TokKind::Ident
            | TokKind::Param
            | TokKind::RParen
    )
}

fn starts_value(t: &Token) -> bool {
    matches!(
        t.kind,
        TokKind::Int(_) | TokKind::Float(_) | TokKind::Char(_) | TokKind::Str(_) | TokKind::Ident | TokKind::Param
    )
}

/// `t next after`: a literal followed by a sign that is written against the
/// number after it but apart from the literal (`1 -2`). Like MARS, that sign
/// starts a new signed number rather than a subtraction; `1 - 2`, `1-2` and
/// `x -2` (after a label) stay expressions.
fn starts_signed_number(t: &Token, next: &Token, after: Option<&Token>) -> bool {
    matches!(t.kind, TokKind::Int(_) | TokKind::Float(_) | TokKind::Char(_))
        && matches!(next.kind, TokKind::Minus | TokKind::Plus)
        && next.space_before
        && after.is_some_and(|a| !a.space_before && matches!(a.kind, TokKind::Int(_) | TokKind::Float(_)))
}

/// The literal at `i` is a whole value on its own: it begins its item
/// (`start`), possibly after unary signs (`-2`, `~0`), or follows the ':' of
/// a `value:count` item. A literal after a binary operator (`10 * 2 -1`) is
/// the end of an expression instead.
fn literal_begins_item(toks: &[Token], start: usize, i: usize) -> bool {
    i == start
        || toks[i - 1].kind == TokKind::Colon
        || toks[start..i].iter().all(|t| matches!(t.kind, TokKind::Plus | TokKind::Minus | TokKind::Tilde))
}

/// Split operand tokens at top-level commas. Like MARS, commas may be left
/// out where the boundary is unambiguous: after a register (`add $t0 $t1 $t2`)
/// or between two adjacent values (`.word 1 2 3`). In a list written without
/// commas, a value followed by a signed number starts a new value
/// (`.word 1 -2`); once the statement separates its operands with commas,
/// `x -1` is always an expression (`sw $ra, 32 -4($sp)`).
pub(crate) fn split_operands(toks: &[Token]) -> Result<Vec<&[Token]>, AsmError> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut depth = 0usize;
    let has_comma = {
        let mut d = 0usize;
        toks.iter().any(|t| {
            match t.kind {
                TokKind::LParen => d += 1,
                TokKind::RParen => d = d.saturating_sub(1),
                _ => {}
            }
            t.kind == TokKind::Comma && d == 0
        })
    };
    for i in 0..toks.len() {
        let t = &toks[i];
        match t.kind {
            TokKind::LParen => depth += 1,
            TokKind::RParen => depth = depth.saturating_sub(1),
            TokKind::Comma if depth == 0 => {
                if start == i {
                    return Err(AsmError::new("missing operand before ','", t.col));
                }
                out.push(&toks[start..i]);
                start = i + 1;
                continue;
            }
            _ => {}
        }
        if depth != 0 || i + 1 >= toks.len() {
            continue;
        }
        let next = &toks[i + 1];
        let split = if t.register().is_some() {
            !matches!(next.kind, TokKind::Comma | TokKind::RParen)
        } else {
            (ends_value(t) && starts_value(next))
                || (!has_comma && starts_signed_number(t, next, toks.get(i + 2)) && literal_begins_item(toks, start, i))
        };
        if split {
            out.push(&toks[start..=i]);
            start = i + 1;
        }
    }
    if start < toks.len() {
        out.push(&toks[start..]);
    } else if let Some(last) = toks.last() {
        return Err(AsmError::new("missing operand after ','", last.col));
    }
    Ok(out)
}

/// Parse one operand.
pub(crate) fn parse_operand(toks: &[Token], is_dollar_label: &dyn Fn(&str) -> bool) -> Result<Opnd, AsmError> {
    let Some(first) = toks.first() else {
        return Err(AsmError::nocol("missing operand"));
    };
    let col = first.col;
    let text = join_tokens(toks);
    if toks.len() == 1 {
        match first.register() {
            Some(RegTok::Gpr { num, numeric }) => return Ok(Opnd::Gpr { num, numeric, col, text }),
            Some(RegTok::Fpr(num)) => return Ok(Opnd::Fpr { num, col, text }),
            None => {}
        }
        if let TokKind::Str(_) = first.kind {
            return Err(AsmError::new(
                format!("a string ({}) can't be used as an instruction operand", first.text),
                col,
            ));
        }
    }
    // `4($sp))`: point at the ')' that has no '(' (the shape no longer looks
    // like offset(base), so the expression parser would blame the '(').
    let mut depth = 0usize;
    for t in toks {
        match t.kind {
            TokKind::LParen => depth += 1,
            TokKind::RParen if depth == 0 => return Err(AsmError::new("unmatched ')'", t.col)),
            TokKind::RParen => depth -= 1,
            _ => {}
        }
    }
    let n = toks.len();
    if n >= 3 && toks[n - 1].kind == TokKind::RParen && toks[n - 3].kind == TokKind::LParen {
        let reg_tok = &toks[n - 2];
        match reg_tok.register() {
            Some(RegTok::Gpr { num, .. }) => {
                let off_toks = &toks[..n - 3];
                // `4($t1)($t2)`: a second base register.
                let k = off_toks.len();
                if k >= 3
                    && off_toks[k - 1].kind == TokKind::RParen
                    && off_toks[k - 3].kind == TokKind::LParen
                    && off_toks[k - 2].register().is_some()
                {
                    return Err(AsmError::new(
                        "a memory operand has only one '(register)': write 'offset($base)', e.g. '4($t1)' (to add \
                         two registers, add them into one first)",
                        toks[n - 3].col,
                    ));
                }
                let off = if n == 3 { None } else { Some(parse_expr(off_toks, is_dollar_label)?) };
                return Ok(Opnd::Mem { off, base: num, col, text });
            }
            Some(RegTok::Fpr(_)) => {
                return Err(AsmError::new(
                    format!(
                        "'{}' can't be used as a base address register; use an integer register such as $sp or $t0",
                        reg_tok.text
                    ),
                    reg_tok.col,
                ));
            }
            None if reg_tok.text.starts_with('$') && !is_dollar_label(&reg_tok.text) => {
                return Err(AsmError::new(format!("'{}' is not a register", reg_tok.text), reg_tok.col));
            }
            // `0(sp)`: a value directly followed by `(name)` can only be
            // offset(base), so a register name without its '$' is a slip.
            None if n > 3
                && ends_value(&toks[n - 4])
                && reg_tok.is_ident()
                && parse_gpr(&format!("${}", reg_tok.text)).is_some() =>
            {
                return Err(AsmError::new(
                    format!("'{0}' is not a register - did you mean '${0}'? (registers start with '$')", reg_tok.text),
                    reg_tok.col,
                ));
            }
            None => {}
        }
    }
    // `4($t1`: the base register is not followed by ')'.
    if n >= 2 && toks[n - 2].kind == TokKind::LParen && toks[n - 1].register().is_some() {
        return Err(AsmError::new(
            format!("missing ')' after the base register '{}'", toks[n - 1].text),
            toks[n - 2].col,
        ));
    }
    Ok(Opnd::Imm(parse_expr(toks, is_dollar_label)?))
}

/// Parse a floating-point operand (`1.5`, `-2.0e-3`, `3`, `inf`, `nan`, or a
/// constant integer expression).
pub(crate) fn parse_float(toks: &[Token], is_dollar_label: &dyn Fn(&str) -> bool) -> Result<f64, AsmError> {
    let Some(first) = toks.first() else {
        return Err(AsmError::nocol("missing floating-point value"));
    };
    let compact: String = toks.iter().map(|t| t.text.as_str()).collect();
    if let Ok(v) = compact.parse::<f64>() {
        return Ok(v);
    }
    if !toks.iter().any(|t| matches!(t.kind, TokKind::Float(_)))
        && let Ok(e) = parse_expr(toks, is_dollar_label)
        && !e.has_label
    {
        return Ok(e.eval_const()? as f64);
    }
    Err(AsmError::new(format!("'{}' is not a valid floating-point number", join_tokens(toks)), first.col))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembler::lexer::lex_line;

    fn split(src: &str) -> Vec<String> {
        let toks = lex_line(src).unwrap();
        split_operands(&toks).unwrap().into_iter().map(join_tokens).collect()
    }

    fn op(src: &str) -> Opnd {
        let toks = lex_line(src).unwrap();
        parse_operand(&toks, &|_| false).unwrap()
    }

    #[test]
    fn splitting() {
        assert_eq!(split("$t0, $t1, 5"), ["$t0", "$t1", "5"]);
        assert_eq!(split("$t0 $t1 $t2"), ["$t0", "$t1", "$t2"]);
        assert_eq!(split("$t0 $t1 -5"), ["$t0", "$t1", "-5"]);
        assert_eq!(split("$t0, 4 ( $sp )"), ["$t0", "4($sp)"]);
        assert_eq!(split("$t0 label+4($t1)"), ["$t0", "label+4($t1)"]);
        assert_eq!(split("1 2 3"), ["1", "2", "3"]);
        assert_eq!(split("1, (2 + 3) * 4"), ["1", "(2 + 3) * 4"]);
        assert_eq!(split("foo 4"), ["foo", "4"]);
        assert_eq!(split("x:3, 'a'"), ["x:3", "'a'"]);
        // A sign against a number but apart from the literal before it starts
        // a new item (as in MARS); otherwise it is an operator.
        assert_eq!(split("1 -2"), ["1", "-2"]);
        assert_eq!(split("1 -2 +3 -4"), ["1", "-2", "+3", "-4"]);
        assert_eq!(split("1.5 -2.5"), ["1.5", "-2.5"]);
        assert_eq!(split("'a' -1"), ["'a'", "-1"]);
        assert_eq!(split("2:3 -1"), ["2:3", "-1"]);
        assert_eq!(split("1 - 2"), ["1 - 2"]);
        assert_eq!(split("1-2"), ["1-2"]);
        assert_eq!(split("1- 2"), ["1- 2"]);
        assert_eq!(split("x -2"), ["x -2"]);
        assert_eq!(split("(1) -2"), ["(1) -2"]);
        assert_eq!(split("1 -x"), ["1 -x"]);
        assert_eq!(split("-1 -2"), ["-1", "-2"]);
        // After a binary operator the literal ends the expression...
        assert_eq!(split("10 * 2 -1"), ["10 * 2 -1"]);
        assert_eq!(split("'z' - 'a' +1"), ["'z' - 'a' +1"]);
        assert_eq!(split("5 - 2 -1"), ["5 - 2 -1"]);
        // ...and once the operands are separated by commas, `x -1` is
        // always an expression.
        assert_eq!(split("$t0, 8 -4($sp)"), ["$t0", "8 -4($sp)"]);
        assert_eq!(split("$ra, 32 -4($sp)"), ["$ra", "32 -4($sp)"]);
        assert_eq!(split("1, 10 -1"), ["1", "10 -1"]);
        assert_eq!(split("$t0 8 -4($sp)"), ["$t0", "8", "-4($sp)"]);
        let toks = lex_line("$t0,,$t1").unwrap();
        assert!(split_operands(&toks).is_err());
        let toks = lex_line("$t0,").unwrap();
        assert!(split_operands(&toks).is_err());
    }

    #[test]
    fn operands() {
        assert!(matches!(op("$t0"), Opnd::Gpr { num: 8, numeric: false, .. }));
        assert!(matches!(op("$12"), Opnd::Gpr { num: 12, numeric: true, .. }));
        assert!(matches!(op("$f4"), Opnd::Fpr { num: 4, .. }));
        assert!(matches!(op("($sp)"), Opnd::Mem { off: None, base: 29, .. }));
        match op("-4($fp)") {
            Opnd::Mem { off: Some(e), base: 30, .. } => assert_eq!(e.eval_const().unwrap(), -4),
            other => panic!("{other:?}"),
        }
        assert!(matches!(op("label"), Opnd::Imm(e) if e.has_label));
        assert!(matches!(op("(4)"), Opnd::Imm(e) if !e.has_label));
        let toks = lex_line("4($f2)").unwrap();
        assert!(parse_operand(&toks, &|_| false).unwrap_err().msg.contains("base address"));
        let toks = lex_line("$t10").unwrap();
        assert_eq!(parse_operand(&toks, &|_| false).unwrap_err().msg, "'$t10' is not a register");
        let toks = lex_line("\"hi\"").unwrap();
        assert!(parse_operand(&toks, &|_| false).is_err());
        // A stray ')' is reported where it is, not at the '(' before it.
        let err = |s: &str| parse_operand(&lex_line(s).unwrap(), &|_| false).unwrap_err();
        assert_eq!(err("4($sp))"), AsmError::new("unmatched ')'", 7));
        assert_eq!(err("(4))"), AsmError::new("unmatched ')'", 4));
        assert_eq!(err("x)"), AsmError::new("unmatched ')'", 2));
        // Two base registers: point at the second.
        let e = err("4($t1)($t2)");
        assert!(e.msg.starts_with("a memory operand has only one '(register)'"), "{}", e.msg);
        assert_eq!(e.col, Some(7));
        assert!(matches!(op("(4)($t1)"), Opnd::Mem { base: 9, .. }));
    }

    #[test]
    fn floats() {
        let f = |s: &str| parse_float(&lex_line(s).unwrap(), &|_| false);
        assert_eq!(f("1.5").unwrap(), 1.5);
        assert_eq!(f("-2.0e-3").unwrap(), -2.0e-3);
        assert_eq!(f("3").unwrap(), 3.0);
        assert_eq!(f("inf").unwrap(), f64::INFINITY);
        assert_eq!(f("-inf").unwrap(), f64::NEG_INFINITY);
        assert!(f("nan").unwrap().is_nan());
        assert_eq!(f("2 * 3").unwrap(), 6.0);
        assert!(f("foo").is_err());
    }
}
