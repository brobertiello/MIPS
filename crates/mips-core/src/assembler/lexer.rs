//! Line-oriented lexer.
//!
//! Every source line is tokenised on its own (statements end at the end of a
//! line). Comments (`#` to end of line) are dropped. Each token remembers its
//! exact text, its 1-based character column and whether whitespace preceded
//! it, so statements can be re-printed tidily and errors can point at the
//! offending token.

use crate::isa::registers::{parse_fpr, parse_gpr};

/// What kind of token this is (with the decoded value for literals).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TokKind {
    /// Identifier: label, mnemonic, directive (`.word`) or register (`$t0`).
    Ident,
    /// Macro parameter such as `%reg`.
    Param,
    /// Integer literal (decimal, `0x` hex or `0b` binary).
    Int(i64),
    /// Floating-point literal (`1.5`, `2e-3`).
    Float(f64),
    /// Character literal such as `'a'` (holds the character code).
    Char(i64),
    /// String literal with escapes decoded (UTF-8 bytes).
    Str(Vec<u8>),
    Comma,
    LParen,
    RParen,
    Colon,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Shl,
    Shr,
    Amp,
    Pipe,
    Caret,
    Tilde,
}

/// One token of a source line.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Token {
    pub kind: TokKind,
    /// The token exactly as written.
    pub text: String,
    /// 1-based character column of the first character.
    pub col: u32,
    /// Whitespace came directly before this token.
    pub space_before: bool,
}

/// A register named by an identifier token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RegTok {
    /// General-purpose register; `numeric` is true for the `$8` spelling
    /// (which is also how coprocessor-0 registers are written).
    Gpr { num: u8, numeric: bool },
    /// Floating-point register `$f0`..`$f31`.
    Fpr(u8),
}

impl Token {
    pub fn is_ident(&self) -> bool {
        self.kind == TokKind::Ident
    }

    /// The register this token names, if it is one.
    pub fn register(&self) -> Option<RegTok> {
        if self.kind != TokKind::Ident || !self.text.starts_with('$') {
            return None;
        }
        if let Some(n) = parse_gpr(&self.text) {
            let numeric = self.text[1..].bytes().all(|b| b.is_ascii_digit());
            return Some(RegTok::Gpr { num: n as u8, numeric });
        }
        parse_fpr(&self.text).map(|n| RegTok::Fpr(n as u8))
    }

    /// Lowercased text (mnemonics and directives are case-insensitive).
    pub fn lower(&self) -> String {
        self.text.to_ascii_lowercase()
    }
}

/// Re-print tokens as tidy text: a single space wherever the source had
/// whitespace, but none just inside parentheses, before a comma, or between
/// an offset and its `(base)`.
pub(crate) fn join_tokens(toks: &[Token]) -> String {
    let mut s = String::new();
    for (i, t) in toks.iter().enumerate() {
        if i > 0 && t.space_before {
            let prev = &toks[i - 1].kind;
            let offset_base = t.kind == TokKind::LParen
                && matches!(prev, TokKind::Int(_) | TokKind::Char(_) | TokKind::Ident | TokKind::RParen);
            let tight = *prev == TokKind::LParen || offset_base || matches!(t.kind, TokKind::RParen | TokKind::Comma);
            if !tight {
                s.push(' ');
            }
        }
        s.push_str(&t.text);
    }
    s
}

/// A lexical error: message and 1-based column.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LexError {
    pub msg: String,
    pub col: u32,
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_' || c == '.' || c == '$'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '$'
}

/// Tokenise one line of source (without its line terminator).
pub(crate) fn lex_line(line: &str) -> Result<Vec<Token>, LexError> {
    let chars: Vec<char> = line.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    let mut space_before = true;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            space_before = true;
            i += 1;
            continue;
        }
        if c == '#' {
            break;
        }
        let start = i;
        let col = start as u32 + 1;
        let kind = match c {
            ',' => {
                i += 1;
                TokKind::Comma
            }
            '(' => {
                i += 1;
                TokKind::LParen
            }
            ')' => {
                i += 1;
                TokKind::RParen
            }
            ':' => {
                i += 1;
                TokKind::Colon
            }
            '+' => {
                i += 1;
                TokKind::Plus
            }
            '-' => {
                i += 1;
                TokKind::Minus
            }
            '*' => {
                i += 1;
                TokKind::Star
            }
            '/' => {
                i += 1;
                TokKind::Slash
            }
            '&' => {
                i += 1;
                TokKind::Amp
            }
            '|' => {
                i += 1;
                TokKind::Pipe
            }
            '^' => {
                i += 1;
                TokKind::Caret
            }
            '~' => {
                i += 1;
                TokKind::Tilde
            }
            '<' | '>' => {
                if chars.get(i + 1) == Some(&c) {
                    i += 2;
                    if c == '<' { TokKind::Shl } else { TokKind::Shr }
                } else {
                    return Err(LexError {
                        msg: format!("unexpected character '{c}' (did you mean '{c}{c}' for a shift?)"),
                        col,
                    });
                }
            }
            '%' => {
                if chars.get(i + 1).is_some_and(|&n| n.is_ascii_alphabetic() || n == '_') {
                    i += 1;
                    while i < chars.len() && is_ident_char(chars[i]) {
                        i += 1;
                    }
                    TokKind::Param
                } else {
                    i += 1;
                    TokKind::Percent
                }
            }
            '"' => {
                let (bytes, end) = lex_string(&chars, i)?;
                i = end;
                TokKind::Str(bytes)
            }
            '\'' => {
                let (value, end) = lex_char(&chars, i)?;
                i = end;
                TokKind::Char(value)
            }
            c if c.is_ascii_digit() => {
                let (kind, end) = lex_number(&chars, i)?;
                i = end;
                kind
            }
            c if is_ident_start(c) => {
                while i < chars.len() && is_ident_char(chars[i]) {
                    i += 1;
                }
                TokKind::Ident
            }
            ';' => {
                return Err(LexError {
                    msg: "unexpected character ';' (each statement goes on its own line; comments start with '#')"
                        .into(),
                    col,
                });
            }
            other => {
                return Err(LexError { msg: format!("unexpected character '{other}'"), col });
            }
        };
        let text: String = chars[start..i].iter().collect();
        toks.push(Token { kind, text, col, space_before });
        space_before = false;
    }
    Ok(toks)
}

/// Lex a number starting at `start` (a digit). Returns the token kind and the
/// index just past the number.
fn lex_number(chars: &[char], start: usize) -> Result<(TokKind, usize), LexError> {
    let col = start as u32 + 1;
    let mut i = start;
    let radix_prefix = if chars[i] == '0' {
        match chars.get(i + 1) {
            Some('x') | Some('X') => Some(16),
            Some('b') | Some('B') => Some(2),
            _ => None,
        }
    } else {
        None
    };
    let word_end = |mut j: usize| {
        while j < chars.len() && is_ident_char(chars[j]) {
            j += 1;
        }
        j
    };
    if let Some(radix) = radix_prefix {
        i += 2;
        let digits_start = i;
        while i < chars.len() && chars[i].is_digit(radix) {
            i += 1;
        }
        let digits: String = chars[digits_start..i].iter().collect();
        if digits.is_empty() || (i < chars.len() && is_ident_char(chars[i])) {
            let end = word_end(i);
            let text: String = chars[start..end].iter().collect();
            let what = if radix == 16 { "hexadecimal" } else { "binary" };
            return Err(LexError { msg: format!("'{text}' is not a valid {what} number"), col });
        }
        return match u64::from_str_radix(&digits, radix) {
            Ok(v) if v <= i64::MAX as u64 => Ok((TokKind::Int(v as i64), i)),
            _ => {
                let text: String = chars[start..i].iter().collect();
                Err(LexError { msg: format!("number {text} is too large"), col })
            }
        };
    }
    while i < chars.len() && chars[i].is_ascii_digit() {
        i += 1;
    }
    let mut is_float = false;
    if i < chars.len() && chars[i] == '.' && chars.get(i + 1).is_none_or(|&c| c.is_ascii_digit() || !is_ident_char(c)) {
        is_float = true;
        i += 1;
        while i < chars.len() && chars[i].is_ascii_digit() {
            i += 1;
        }
    }
    if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
        let mut j = i + 1;
        if j < chars.len() && (chars[j] == '+' || chars[j] == '-') {
            j += 1;
        }
        if j < chars.len() && chars[j].is_ascii_digit() {
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            is_float = true;
            i = j;
        }
    }
    if i < chars.len() && is_ident_char(chars[i]) {
        let end = word_end(i);
        let text: String = chars[start..end].iter().collect();
        return Err(LexError { msg: format!("'{text}' is not a valid number"), col });
    }
    let text: String = chars[start..i].iter().collect();
    if is_float {
        return text
            .parse::<f64>()
            .map(|v| (TokKind::Float(v), i))
            .map_err(|_| LexError { msg: format!("'{text}' is not a valid floating-point number"), col });
    }
    match text.parse::<i64>() {
        Ok(v) => Ok((TokKind::Int(v), i)),
        Err(_) => Err(LexError { msg: format!("number {text} is too large"), col }),
    }
}

/// Decode one escape sequence; `i` points just past the backslash. Returns
/// the byte value and the index after the escape.
fn lex_escape(chars: &[char], i: usize, quote: char) -> Result<(u8, usize), LexError> {
    let col = i as u32; // column of the backslash (1-based)
    let Some(&c) = chars.get(i) else {
        return Err(LexError { msg: "unfinished escape sequence at end of line".into(), col });
    };
    let v = match c {
        'n' => b'\n',
        't' => b'\t',
        'r' => b'\r',
        '0' => 0,
        '\\' => b'\\',
        '"' => b'"',
        '\'' => b'\'',
        'x' | 'X' => {
            let hex: String = chars.iter().skip(i + 1).take(2).collect();
            if hex.len() == 2 && hex.chars().all(|h| h.is_ascii_hexdigit()) {
                return Ok((u8::from_str_radix(&hex, 16).unwrap_or(0), i + 3));
            }
            return Err(LexError { msg: "'\\x' must be followed by two hexadecimal digits, e.g. '\\x41'".into(), col });
        }
        other => {
            let hint = if quote == '"' { " (write '\\\\' for a backslash)" } else { "" };
            return Err(LexError {
                msg: format!(
                    "unknown escape sequence '\\{other}'{hint}; valid escapes are \\n \\t \\r \\0 \\\\ \\\" \\' \\xHH"
                ),
                col,
            });
        }
    };
    Ok((v, i + 1))
}

/// Lex a string literal starting at the opening quote.
fn lex_string(chars: &[char], start: usize) -> Result<(Vec<u8>, usize), LexError> {
    let mut bytes = Vec::new();
    let mut i = start + 1;
    while i < chars.len() {
        match chars[i] {
            '"' => return Ok((bytes, i + 1)),
            '\\' => {
                let (b, next) = lex_escape(chars, i + 1, '"')?;
                bytes.push(b);
                i = next;
            }
            c => {
                let mut buf = [0u8; 4];
                bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                i += 1;
            }
        }
    }
    Err(LexError { msg: "string is missing its closing '\"'".into(), col: start as u32 + 1 })
}

/// Lex a character literal starting at the opening `'`.
fn lex_char(chars: &[char], start: usize) -> Result<(i64, usize), LexError> {
    let col = start as u32 + 1;
    let i = start + 1;
    let (value, next) = match chars.get(i) {
        None => return Err(LexError { msg: "character literal is missing its closing \"'\"".into(), col }),
        Some('\'') => return Err(LexError { msg: "empty character literal ''".into(), col }),
        Some('\\') => {
            let (b, n) = lex_escape(chars, i + 1, '\'')?;
            (b as i64, n)
        }
        Some(&c) => (c as i64, i + 1),
    };
    if chars.get(next) == Some(&'\'') {
        return Ok((value, next + 1));
    }
    // Find a closing quote to give a better message.
    if let Some(close) = chars[next..].iter().position(|&c| c == '\'') {
        let text: String = chars[start..next + close + 1].iter().collect();
        return Err(LexError {
            msg: format!("character literal {text} has more than one character (use double quotes for strings)"),
            col,
        });
    }
    Err(LexError { msg: "character literal is missing its closing \"'\"".into(), col })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(line: &str) -> Vec<TokKind> {
        lex_line(line).unwrap().into_iter().map(|t| t.kind).collect()
    }

    #[test]
    fn basic_statement() {
        let t = lex_line("loop: addi $t0, $t0, -1  # comment").unwrap();
        let texts: Vec<&str> = t.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["loop", ":", "addi", "$t0", ",", "$t0", ",", "-", "1"]);
        assert_eq!(t[2].col, 7);
        assert!(t[2].space_before);
        assert!(!t[1].space_before);
    }

    #[test]
    fn numbers() {
        assert_eq!(kinds("0x1F 0b101 42"), [TokKind::Int(31), TokKind::Int(5), TokKind::Int(42)]);
        assert_eq!(kinds("0xffffffff"), [TokKind::Int(0xffff_ffff)]);
        assert_eq!(kinds("1.5 2e-3 3."), [TokKind::Float(1.5), TokKind::Float(2e-3), TokKind::Float(3.0)]);
        assert!(lex_line("12abc").is_err());
        assert!(lex_line("0x").is_err());
        assert!(lex_line("0xfg").is_err());
        assert!(lex_line("99999999999999999999").is_err());
    }

    #[test]
    fn chars_and_strings() {
        assert_eq!(
            kinds(r"'a' '\n' '\0' '\\' '\'' '\x41'"),
            [
                TokKind::Char(97),
                TokKind::Char(10),
                TokKind::Char(0),
                TokKind::Char(92),
                TokKind::Char(39),
                TokKind::Char(65)
            ]
        );
        assert_eq!(kinds(r##""a\tb\"#\x21""##), [TokKind::Str(b"a\tb\"#!".to_vec())]);
        assert_eq!(kinds("'#'"), [TokKind::Char(35)]);
        assert!(lex_line("\"abc").is_err());
        assert!(lex_line("'ab'").unwrap_err().msg.contains("more than one character"));
        assert!(lex_line(r#""\q""#).unwrap_err().msg.contains("unknown escape"));
    }

    #[test]
    fn operators_and_params() {
        assert_eq!(
            kinds("1<<2>>3 %x % 4 ~"),
            [
                TokKind::Int(1),
                TokKind::Shl,
                TokKind::Int(2),
                TokKind::Shr,
                TokKind::Int(3),
                TokKind::Param,
                TokKind::Percent,
                TokKind::Int(4),
                TokKind::Tilde
            ]
        );
        assert!(lex_line("a < b").is_err());
        assert!(lex_line("nop; nop").unwrap_err().msg.contains("own line"));
    }

    #[test]
    fn registers() {
        let t = lex_line("$t0 $8 $f12 $t10 add.s").unwrap();
        assert_eq!(t[0].register(), Some(RegTok::Gpr { num: 8, numeric: false }));
        assert_eq!(t[1].register(), Some(RegTok::Gpr { num: 8, numeric: true }));
        assert_eq!(t[2].register(), Some(RegTok::Fpr(12)));
        assert_eq!(t[3].register(), None);
        assert_eq!(t[4].text, "add.s");
    }
}
