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
    /// Character literal such as `'a'` (holds the byte value: characters are
    /// Latin-1, as in MARS).
    Char(i64),
    /// String literal with escapes decoded: one byte per character (Latin-1,
    /// as in MARS).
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
    lex_line_with(line, false)
}

/// Like [`lex_line`], but string literals may contain characters above
/// U+00FF (their bytes are then meaningless). Used for `.include` lines, whose
/// file name is taken from the literal's text (see [`string_literal_text`]).
pub(crate) fn lex_line_wide_strings(line: &str) -> Result<Vec<Token>, LexError> {
    lex_line_with(line, true)
}

fn lex_line_with(line: &str, wide_strings: bool) -> Result<Vec<Token>, LexError> {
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
                if let Some(&next @ ('/' | '*')) = chars.get(i + 1) {
                    return Err(LexError {
                        msg: format!("'/{next}' is not a comment in MIPS assembly - comments start with '#'"),
                        col,
                    });
                }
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
                let (bytes, end) = lex_string(&chars, i, wide_strings)?;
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
        // `1loop:` at the start of a statement is meant as a label.
        let at_statement_start = chars[..start].iter().rev().find(|c| !c.is_whitespace()).is_none_or(|&c| c == ':');
        if at_statement_start && chars[end..].iter().find(|c| !c.is_whitespace()) == Some(&':') {
            return Err(LexError {
                msg: format!("labels can't start with a digit ('{text}:'); start the name with a letter or '_'"),
                col,
            });
        }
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
        // Too large for an integer, but a fine value for `.double` or
        // `li.d` (an integer context reports "number ... is too large").
        Err(_) => text
            .parse::<f64>()
            .map(|v| (TokKind::Float(v), i))
            .map_err(|_| LexError { msg: format!("number {text} is too large"), col }),
    }
}

/// True for the text of a decimal integer literal (digits only): a [`TokKind::Float`]
/// with such text is a whole number too large for an integer.
pub(crate) fn is_decimal_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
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

/// The byte a source character is stored as: characters are Latin-1 (one
/// byte each, as in MARS), so only U+0000..U+00FF can be stored.
fn latin1(c: char) -> Option<u8> {
    u8::try_from(u32::from(c)).ok()
}

/// Lex a string literal starting at the opening quote. With `wide`,
/// characters above U+00FF are accepted (stored as `?`).
fn lex_string(chars: &[char], start: usize, wide: bool) -> Result<(Vec<u8>, usize), LexError> {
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
                match latin1(c) {
                    Some(b) => bytes.push(b),
                    None if wide => bytes.push(b'?'),
                    None => {
                        return Err(LexError {
                            msg: format!(
                                "the character '{c}' (U+{:04X}) can't be stored in a string: strings hold one byte \
                                 per character (Latin-1, as in MARS), so only characters up to U+00FF are allowed",
                                u32::from(c)
                            ),
                            col: i as u32 + 1,
                        });
                    }
                }
                i += 1;
            }
        }
    }
    Err(LexError { msg: "string is missing its closing '\"'".into(), col: start as u32 + 1 })
}

/// The text a string literal token stands for (its escapes decoded), as
/// characters rather than bytes: used for `.include` file names, which may
/// contain any character.
pub(crate) fn string_literal_text(literal: &str) -> String {
    let inner = literal.strip_prefix('"').unwrap_or(literal);
    let inner = inner.strip_suffix('"').unwrap_or(inner);
    let mut out = String::with_capacity(inner.len());
    let mut it = inner.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('0') => out.push('\0'),
            Some('x' | 'X') => {
                let hex: String = it.by_ref().take(2).collect();
                out.push(u8::from_str_radix(&hex, 16).map_or('?', char::from));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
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
        Some(&c) => match latin1(c) {
            Some(b) => (b as i64, i + 1),
            None if chars.get(i + 1) == Some(&'\'') => {
                return Err(LexError {
                    msg: format!(
                        "the character '{c}' (U+{:04X}) doesn't fit in one byte: character literals hold one byte \
                         (Latin-1, as in MARS), so only characters up to U+00FF are allowed",
                        u32::from(c)
                    ),
                    col,
                });
            }
            None => (0, i + 1),
        },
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
        // Beyond the integer range a decimal literal is still a fine double.
        assert_eq!(kinds("99999999999999999999"), [TokKind::Float(99999999999999999999.0)]);
        assert!(is_decimal_digits("99999999999999999999") && !is_decimal_digits("1e5") && !is_decimal_digits(""));
        assert!(lex_line("0x1ffffffffffffffff").unwrap_err().msg.contains("too large"));
    }

    #[test]
    fn helpful_lexical_errors() {
        // C and Java comments.
        let e = lex_line("add $t0, $t1, $t2 // sum").unwrap_err();
        assert_eq!(e.msg, "'//' is not a comment in MIPS assembly - comments start with '#'");
        assert_eq!(e.col, 19);
        assert!(lex_line("/* note */").unwrap_err().msg.starts_with("'/*' is not a comment"));
        assert_eq!(kinds("8/2"), [TokKind::Int(8), TokKind::Slash, TokKind::Int(2)]);
        // A label starting with a digit.
        let e = lex_line("1loop: nop").unwrap_err();
        assert_eq!(e.msg, "labels can't start with a digit ('1loop:'); start the name with a letter or '_'");
        assert_eq!(e.col, 1);
        assert!(lex_line("a: 2nd :").unwrap_err().msg.contains("labels can't start with a digit"));
        assert_eq!(lex_line("li $t0, 12abc").unwrap_err().msg, "'12abc' is not a valid number");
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
    fn characters_are_latin1_bytes() {
        // One byte per character, the same in strings and char literals (as MARS).
        assert_eq!(
            kinds("\"café\" 'é' 'ÿ'"),
            [TokKind::Str(b"caf\xe9".to_vec()), TokKind::Char(0xe9), TokKind::Char(0xff)]
        );
        let e = lex_line(".asciiz \"5 €\"").unwrap_err();
        assert!(e.msg.starts_with("the character '€' (U+20AC) can't be stored in a string"), "{}", e.msg);
        assert_eq!(e.col, 12);
        let e = lex_line("li $t0, '€'").unwrap_err();
        assert!(e.msg.starts_with("the character '€' (U+20AC) doesn't fit in one byte"), "{}", e.msg);
        assert_eq!(e.col, 9);
        // `.include` names may use any character: they are read from the text.
        let toks = lex_line_wide_strings(".include \"日本\\x41.asm\"").unwrap();
        assert_eq!(string_literal_text(&toks[1].text), "日本A.asm");
        assert_eq!(string_literal_text(r#""a\"b\\c\n""#), "a\"b\\c\n");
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
