//! Constant expressions: `+ - * / % << >> & | ^ ~`, unary minus/plus,
//! parentheses, integers, character literals and label names.
//!
//! Precedence (high to low): unary `- + ~`; `* / %`; `+ -`; `<< >>`; `&`;
//! `^`; `|`. Arithmetic is done on 64-bit integers with wrapping, so 32-bit
//! values (signed or unsigned) are represented exactly; range checks happen
//! where the value is used.

use super::AsmError;
use super::lexer::{TokKind, Token, is_decimal_digits, join_tokens};

/// A binary operator.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Shl,
    Shr,
    And,
    Or,
    Xor,
}

/// Expression tree.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Node {
    Num(i64),
    /// A label (resolved to its address in pass 2).
    Sym {
        name: String,
        col: u32,
    },
    Neg(Box<Node>),
    Not(Box<Node>),
    Bin {
        op: BinOp,
        lhs: Box<Node>,
        rhs: Box<Node>,
        col: u32,
    },
}

/// A parsed expression with its source text.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Expr {
    pub node: Node,
    /// The expression mentions at least one label.
    pub has_label: bool,
    /// Column of the first token.
    pub col: u32,
    /// Tidied source text, e.g. `table + 4`.
    pub text: String,
}

impl Expr {
    /// A constant expression (used for synthesised operands).
    pub fn constant(v: i64, col: u32) -> Expr {
        Expr { node: Node::Num(v), has_label: false, col, text: v.to_string() }
    }

    /// The single label this expression consists of, if it is just a name.
    pub fn as_symbol(&self) -> Option<&str> {
        match &self.node {
            Node::Sym { name, .. } => Some(name),
            _ => None,
        }
    }

    /// If this expression is an address - a label, or a label plus or minus
    /// a constant (`len`, `table + 4`) - the first label it uses. A
    /// difference of labels (`end - start`) is a constant and gives `None`,
    /// and so does any expression that transforms a label with another
    /// operator (`label >> 16`, `label & 0xffff`): that is deliberate.
    pub fn address_label(&self) -> Option<&str> {
        /// The sum of the label coefficients of a `+`/`-` expression, or
        /// `None` when a label appears under another operator.
        fn weight(n: &Node) -> Option<i64> {
            match n {
                Node::Num(_) => Some(0),
                Node::Sym { .. } => Some(1),
                Node::Neg(inner) => weight(inner).map(|w| -w),
                Node::Bin { op: BinOp::Add, lhs, rhs, .. } => Some(weight(lhs)? + weight(rhs)?),
                Node::Bin { op: BinOp::Sub, lhs, rhs, .. } => Some(weight(lhs)? - weight(rhs)?),
                other if !has_sym(other) => Some(0),
                _ => None,
            }
        }
        fn has_sym(n: &Node) -> bool {
            match n {
                Node::Num(_) => false,
                Node::Sym { .. } => true,
                Node::Neg(inner) | Node::Not(inner) => has_sym(inner),
                Node::Bin { lhs, rhs, .. } => has_sym(lhs) || has_sym(rhs),
            }
        }
        fn first_sym(n: &Node) -> Option<&str> {
            match n {
                Node::Num(_) => None,
                Node::Sym { name, .. } => Some(name),
                Node::Neg(inner) | Node::Not(inner) => first_sym(inner),
                Node::Bin { lhs, rhs, .. } => first_sym(lhs).or_else(|| first_sym(rhs)),
            }
        }
        if !self.has_label || weight(&self.node).is_none_or(|w| w == 0) {
            return None;
        }
        first_sym(&self.node)
    }

    /// Evaluate. `lookup(name, col)` resolves labels (and reports undefined ones).
    pub fn eval(&self, lookup: &mut dyn FnMut(&str, u32) -> Result<i64, AsmError>) -> Result<i64, AsmError> {
        eval_node(&self.node, lookup)
    }

    /// Evaluate an expression that must not contain labels.
    pub fn eval_const(&self) -> Result<i64, AsmError> {
        self.eval(&mut |name, col| {
            Err(AsmError::new(format!("'{name}' is a label, but a constant value is required here"), col))
        })
    }
}

fn eval_node(node: &Node, lookup: &mut dyn FnMut(&str, u32) -> Result<i64, AsmError>) -> Result<i64, AsmError> {
    Ok(match node {
        Node::Num(v) => *v,
        Node::Sym { name, col } => lookup(name, *col)?,
        Node::Neg(n) => eval_node(n, lookup)?.wrapping_neg(),
        Node::Not(n) => !eval_node(n, lookup)?,
        Node::Bin { op, lhs, rhs, col } => {
            let a = eval_node(lhs, lookup)?;
            let b = eval_node(rhs, lookup)?;
            match op {
                BinOp::Add => a.wrapping_add(b),
                BinOp::Sub => a.wrapping_sub(b),
                BinOp::Mul => a.wrapping_mul(b),
                BinOp::Div | BinOp::Rem => {
                    if b == 0 {
                        return Err(AsmError::new("division by zero in expression", *col));
                    }
                    if *op == BinOp::Div { a.wrapping_div(b) } else { a.wrapping_rem(b) }
                }
                BinOp::Shl | BinOp::Shr => {
                    if !(0..64).contains(&b) {
                        return Err(AsmError::new(format!("shift amount {b} is out of range (0 to 63)"), *col));
                    }
                    if *op == BinOp::Shl { a.wrapping_shl(b as u32) } else { a >> b }
                }
                BinOp::And => a & b,
                BinOp::Or => a | b,
                BinOp::Xor => a ^ b,
            }
        }
    })
}

/// Parse a whole token slice as one expression.
///
/// `is_dollar_label` says whether a `$`-prefixed name that is not a register
/// is a label defined somewhere in the program (otherwise it is reported as
/// a bad register name).
pub(crate) fn parse_expr(toks: &[Token], is_dollar_label: &dyn Fn(&str) -> bool) -> Result<Expr, AsmError> {
    let Some(first) = toks.first() else {
        return Err(AsmError::nocol("missing value"));
    };
    let mut p = Parser { toks, i: 0, has_label: false, is_dollar_label };
    let node = p.or()?;
    if let Some(t) = toks.get(p.i) {
        return Err(match t.kind {
            TokKind::RParen => AsmError::new("unmatched ')'", t.col),
            _ => AsmError::new(format!("unexpected '{}' after the value", t.text), t.col),
        });
    }
    Ok(Expr { node, has_label: p.has_label, col: first.col, text: join_tokens(toks) })
}

struct Parser<'a> {
    toks: &'a [Token],
    i: usize,
    has_label: bool,
    is_dollar_label: &'a dyn Fn(&str) -> bool,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.toks.get(self.i)
    }

    fn binary(
        &mut self,
        ops: &[(TokKind, BinOp)],
        next: fn(&mut Self) -> Result<Node, AsmError>,
    ) -> Result<Node, AsmError> {
        let mut lhs = next(self)?;
        while let Some(t) = self.peek() {
            let Some(&(_, op)) = ops.iter().find(|(k, _)| *k == t.kind) else { break };
            let col = t.col;
            self.i += 1;
            let rhs = next(self)?;
            lhs = Node::Bin { op, lhs: Box::new(lhs), rhs: Box::new(rhs), col };
        }
        Ok(lhs)
    }

    fn or(&mut self) -> Result<Node, AsmError> {
        self.binary(&[(TokKind::Pipe, BinOp::Or)], Self::xor)
    }

    fn xor(&mut self) -> Result<Node, AsmError> {
        self.binary(&[(TokKind::Caret, BinOp::Xor)], Self::and)
    }

    fn and(&mut self) -> Result<Node, AsmError> {
        self.binary(&[(TokKind::Amp, BinOp::And)], Self::shift)
    }

    fn shift(&mut self) -> Result<Node, AsmError> {
        self.binary(&[(TokKind::Shl, BinOp::Shl), (TokKind::Shr, BinOp::Shr)], Self::add)
    }

    fn add(&mut self) -> Result<Node, AsmError> {
        self.binary(&[(TokKind::Plus, BinOp::Add), (TokKind::Minus, BinOp::Sub)], Self::mul)
    }

    fn mul(&mut self) -> Result<Node, AsmError> {
        let mut lhs = self.unary()?;
        while let Some(t) = self.peek() {
            let op = match t.kind {
                TokKind::Star => BinOp::Mul,
                TokKind::Slash => BinOp::Div,
                TokKind::Percent => BinOp::Rem,
                TokKind::Param => {
                    // `a %b` lexes as a macro parameter; outside a macro it can
                    // only mean `a % b`.
                    let col = t.col;
                    let name = t.text[1..].to_string();
                    self.i += 1;
                    self.has_label = true;
                    let rhs = Node::Sym { name, col: col + 1 };
                    lhs = Node::Bin { op: BinOp::Rem, lhs: Box::new(lhs), rhs: Box::new(rhs), col };
                    continue;
                }
                _ => break,
            };
            let col = t.col;
            self.i += 1;
            let rhs = self.unary()?;
            lhs = Node::Bin { op, lhs: Box::new(lhs), rhs: Box::new(rhs), col };
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> Result<Node, AsmError> {
        match self.peek().map(|t| &t.kind) {
            Some(TokKind::Minus) => {
                self.i += 1;
                Ok(Node::Neg(Box::new(self.unary()?)))
            }
            Some(TokKind::Plus) => {
                self.i += 1;
                self.unary()
            }
            Some(TokKind::Tilde) => {
                self.i += 1;
                Ok(Node::Not(Box::new(self.unary()?)))
            }
            _ => self.primary(),
        }
    }

    fn primary(&mut self) -> Result<Node, AsmError> {
        let Some(t) = self.peek() else {
            let msg = match self.toks.last() {
                Some(last) => format!("missing value after '{}'", last.text),
                None => "missing value".to_string(),
            };
            let col = self.toks.last().map(|t| t.col);
            return Err(AsmError { msg, col });
        };
        let col = t.col;
        let node = match &t.kind {
            TokKind::Int(v) | TokKind::Char(v) => Node::Num(*v),
            TokKind::Ident => {
                if t.register().is_some() {
                    return Err(AsmError::new(
                        format!("'{}' is a register, but a number or label is expected here", t.text),
                        col,
                    ));
                }
                if t.text.starts_with('$') && !(self.is_dollar_label)(&t.text) {
                    return Err(AsmError::new(format!("'{}' is not a register", t.text), col));
                }
                self.has_label = true;
                Node::Sym { name: t.text.clone(), col }
            }
            TokKind::LParen => {
                self.i += 1;
                let inner = self.or()?;
                match self.peek() {
                    Some(t) if t.kind == TokKind::RParen => {}
                    Some(t) => return Err(AsmError::new(format!("expected ')' but found '{}'", t.text), t.col)),
                    None => return Err(AsmError::new("missing ')'", col)),
                }
                self.i += 1;
                return Ok(inner);
            }
            TokKind::Float(_) if is_decimal_digits(&t.text) => {
                // A whole number beyond the 64-bit range (the lexer keeps it
                // as a float for `.double` and `li.d`).
                return Err(AsmError::new(format!("number {} is too large", t.text), col));
            }
            TokKind::Float(_) => {
                return Err(AsmError::new(
                    format!(
                        "floating-point number {} can't be used here (only li.s, li.d, .float and .double take \
                         floating-point values)",
                        t.text
                    ),
                    col,
                ));
            }
            TokKind::Str(_) => {
                return Err(AsmError::new(format!("string {} can't be used as a number here", t.text), col));
            }
            TokKind::Param => {
                return Err(AsmError::new(format!("'{}' can only be used inside a macro definition", t.text), col));
            }
            _ => return Err(AsmError::new(format!("expected a number or label but found '{}'", t.text), col)),
        };
        self.i += 1;
        Ok(node)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assembler::lexer::lex_line;

    fn eval(src: &str) -> Result<i64, AsmError> {
        let toks = lex_line(src).unwrap();
        let e = parse_expr(&toks, &|_| false)?;
        e.eval(&mut |name, col| match name {
            "lbl" => Ok(0x1001_0000),
            _ => Err(AsmError::new(format!("label '{name}' is not defined"), col)),
        })
    }

    #[test]
    fn precedence() {
        assert_eq!(eval("1 + 2 * 3").unwrap(), 7);
        assert_eq!(eval("(1 + 2) * 3").unwrap(), 9);
        assert_eq!(eval("1 << 4 | 1").unwrap(), 17);
        assert_eq!(eval("0xff & ~0x0f").unwrap(), 0xf0);
        assert_eq!(eval("-5 + +2").unwrap(), -3);
        assert_eq!(eval("17 % 5 ^ 1").unwrap(), 3);
        assert_eq!(eval("10 - 4 - 3").unwrap(), 3);
        assert_eq!(eval("100 / 7").unwrap(), 14);
        assert_eq!(eval("-16 >> 2").unwrap(), -4);
        assert_eq!(eval("'a' + 1").unwrap(), 98);
        assert_eq!(eval("lbl + 8").unwrap(), 0x1001_0008);
        assert_eq!(eval("lbl %lbl").unwrap(), 0);
    }

    #[test]
    fn errors() {
        assert!(eval("1 / 0").unwrap_err().msg.contains("division by zero"));
        assert!(eval("1 << 64").unwrap_err().msg.contains("shift amount"));
        assert!(eval("nope").unwrap_err().msg.contains("not defined"));
        assert!(eval("(1 + 2").unwrap_err().msg.contains("missing ')'"));
        assert!(eval("1 +").unwrap_err().msg.contains("missing value"));
        assert!(eval("1 2").unwrap_err().msg.contains("unexpected '2'"));
        assert!(eval("$t0 + 1").unwrap_err().msg.contains("is a register"));
        assert_eq!(eval("$t10").unwrap_err().msg, "'$t10' is not a register");
        assert!(eval("1.5").unwrap_err().msg.contains("floating-point"));
        assert!(eval("%x").unwrap_err().msg.contains("inside a macro"));
        // A whole number beyond 64 bits is "too large", not a float.
        assert_eq!(eval("99999999999999999999").unwrap_err().msg, "number 99999999999999999999 is too large");
    }

    #[test]
    fn addresses_versus_constants() {
        let label =
            |src: &str| parse_expr(&lex_line(src).unwrap(), &|_| false).unwrap().address_label().map(String::from);
        // A label, or a label moved by a constant, is an address...
        assert_eq!(label("len").as_deref(), Some("len"));
        assert_eq!(label("table + 4").as_deref(), Some("table"));
        assert_eq!(label("8 + table - 4").as_deref(), Some("table"));
        assert_eq!(label("-x").as_deref(), Some("x"));
        assert_eq!(label("a - b + c").as_deref(), Some("a"));
        // ...a difference of labels is a constant, and so is anything that
        // transforms a label on purpose.
        for src in ["end - start", "(end - start) / 4", "end - start + 1", "x - x", "lbl >> 16", "lbl & 0xffff", "5"] {
            assert_eq!(label(src), None, "{src}");
        }
    }

    #[test]
    fn label_detection_and_text() {
        let toks = lex_line("table  +   4").unwrap();
        let e = parse_expr(&toks, &|_| false).unwrap();
        assert!(e.has_label);
        assert_eq!(e.text, "table + 4");
        let toks = lex_line("4*8").unwrap();
        let e = parse_expr(&toks, &|_| false).unwrap();
        assert!(!e.has_label);
        assert_eq!(e.text, "4*8");
        assert_eq!(e.eval_const().unwrap(), 32);
    }
}
