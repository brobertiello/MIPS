//! A small MIPS assembly tokenizer used to syntax-highlight code shown in the
//! reference (examples, syntax templates, expansions) and in device help.
//! It is deliberately forgiving: anything it does not recognise is plain text.

use crate::theme::Palette;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{Color32, FontId};
use mips_core::assembler::pseudo_mnemonics;
use mips_core::isa::Op;

/// What a piece of a source line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    /// A real instruction mnemonic (`add`, `lw`, `add.s`).
    Instruction,
    /// A pseudo-instruction mnemonic (`li`, `blt`, `move`).
    Pseudo,
    /// An assembler directive (`.word`, `.text`).
    Directive,
    /// A register (`$t0`, `$f12`, `$8`).
    Register,
    /// A numeric literal (`42`, `0x1F`, `1.5e3`).
    Number,
    /// A string literal including its quotes.
    Str,
    /// A character literal including its quotes.
    Char,
    /// A `#` comment to the end of the line.
    Comment,
    /// A label definition (`loop:`), including the colon.
    Label,
    /// A macro parameter (`%reg`).
    MacroParam,
    /// Anything else: punctuation, whitespace, label references.
    Text,
}

/// A classified byte range of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub kind: TokenKind,
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c == b'.'
}

fn is_ident_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_' || c == b'.' || c == b'$'
}

/// Classify a mnemonic-position identifier.
fn mnemonic_kind(word: &str) -> TokenKind {
    let lower = word.to_ascii_lowercase();
    if Op::from_mnemonic(&lower).is_some() {
        TokenKind::Instruction
    } else if pseudo_mnemonics().contains(&lower.as_str()) {
        TokenKind::Pseudo
    } else {
        // Probably a macro invocation.
        TokenKind::Text
    }
}

/// Split one source line (no newline) into classified tokens covering it completely.
pub fn tokenize(line: &str) -> Vec<Token> {
    let b = line.as_bytes();
    let mut out: Vec<Token> = Vec::new();
    let mut push = |start: usize, end: usize, kind: TokenKind| {
        if start >= end {
            return;
        }
        if let Some(last) = out.last_mut()
            && last.kind == TokenKind::Text
            && kind == TokenKind::Text
            && last.end == start
        {
            last.end = end;
            return;
        }
        out.push(Token { start, end, kind });
    };
    let mut seen_mnemonic = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let start = i;
        match c {
            b'#' => {
                push(start, b.len(), TokenKind::Comment);
                break;
            }
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    i += if b[i] == b'\\' { 2 } else { 1 };
                }
                i = (i + 1).min(b.len());
                push(start, i, TokenKind::Str);
            }
            b'\'' => {
                // 'a', '\n' — otherwise just a quote character.
                let close = if b.get(i + 1) == Some(&b'\\') { i + 3 } else { i + 2 };
                if b.get(close) == Some(&b'\'') {
                    i = close + 1;
                    push(start, i, TokenKind::Char);
                } else {
                    i += 1;
                    push(start, i, TokenKind::Text);
                }
            }
            b'$' => {
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'.') {
                    i += 1;
                }
                let kind = if i > start + 1 { TokenKind::Register } else { TokenKind::Text };
                push(start, i, kind);
            }
            b'%' => {
                i += 1;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let kind = if i > start + 1 { TokenKind::MacroParam } else { TokenKind::Text };
                push(start, i, kind);
            }
            c if c.is_ascii_digit() => {
                i += 1;
                while i < b.len() {
                    let d = b[i];
                    let exponent_sign = (d == b'+' || d == b'-')
                        && matches!(b[i - 1], b'e' | b'E')
                        && !line[start..i].starts_with("0x")
                        && !line[start..i].starts_with("0X");
                    if d.is_ascii_alphanumeric() || d == b'.' || d == b'_' || exponent_sign {
                        i += 1;
                    } else {
                        break;
                    }
                }
                push(start, i, TokenKind::Number);
            }
            c if is_ident_start(c) => {
                i += 1;
                while i < b.len() && is_ident_char(b[i]) {
                    i += 1;
                }
                let word = &line[start..i];
                // Look past spaces for a ':' that makes this a label definition.
                let mut j = i;
                while j < b.len() && (b[j] == b' ' || b[j] == b'\t') {
                    j += 1;
                }
                if b.get(j) == Some(&b':') {
                    push(start, i, TokenKind::Label);
                    push(i, j + 1, TokenKind::Label);
                    i = j + 1;
                } else if word.starts_with('.') && word.len() > 1 {
                    push(start, i, TokenKind::Directive);
                } else if !seen_mnemonic {
                    seen_mnemonic = true;
                    push(start, i, mnemonic_kind(word));
                } else {
                    push(start, i, TokenKind::Text);
                }
            }
            _ => {
                // Advance by one whole character (non-ASCII text stays intact).
                i += line[i..].chars().next().map_or(1, char::len_utf8);
                push(start, i, TokenKind::Text);
            }
        }
    }
    out
}

/// The palette colour for a token kind (`text` for plain text).
pub fn token_color(kind: TokenKind, pal: &Palette, text: Color32) -> Color32 {
    match kind {
        TokenKind::Instruction => pal.syn_instruction,
        TokenKind::Pseudo => pal.syn_pseudo,
        TokenKind::Directive => pal.syn_directive,
        TokenKind::Register => pal.syn_register,
        TokenKind::Number => pal.syn_number,
        TokenKind::Str | TokenKind::Char => pal.syn_string,
        TokenKind::Comment => pal.syn_comment,
        TokenKind::Label => pal.syn_label,
        TokenKind::MacroParam => pal.syn_macro,
        TokenKind::Text => text,
    }
}

/// Lay out (possibly multi-line) assembly source with syntax colours.
pub fn asm_job(source: &str, font: FontId, pal: &Palette, text: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (n, line) in source.split('\n').enumerate() {
        if n > 0 {
            job.append("\n", 0.0, TextFormat::simple(font.clone(), text));
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        for t in tokenize(line) {
            job.append(&line[t.start..t.end], 0.0, TextFormat::simple(font.clone(), token_color(t.kind, pal, text)));
        }
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    use TokenKind::*;

    /// Tokens other than plain text, as `(text, kind)`.
    fn kinds(line: &str) -> Vec<(&str, TokenKind)> {
        tokenize(line).into_iter().filter(|t| t.kind != Text).map(|t| (&line[t.start..t.end], t.kind)).collect()
    }

    #[test]
    fn instruction_line() {
        assert_eq!(
            kinds("loop: addi $t0, $t0, -1   # count down"),
            vec![
                ("loop", Label),
                (":", Label),
                ("addi", Instruction),
                ("$t0", Register),
                ("$t0", Register),
                ("1", Number),
                ("# count down", Comment)
            ]
        );
    }

    #[test]
    fn pseudo_directives_and_literals() {
        assert_eq!(kinds("li $v0, 4"), vec![("li", Pseudo), ("$v0", Register), ("4", Number)]);
        assert_eq!(
            kinds("msg: .asciiz \"Hi # not a comment\\n\""),
            vec![("msg", Label), (":", Label), (".asciiz", Directive), ("\"Hi # not a comment\\n\"", Str)]
        );
        assert_eq!(
            kinds(".byte 'a', '\\n', 0x1F"),
            vec![(".byte", Directive), ("'a'", Char), ("'\\n'", Char), ("0x1F", Number)]
        );
        assert_eq!(kinds("li.d $f2, 1.5e-3"), vec![("li.d", Pseudo), ("$f2", Register), ("1.5e-3", Number)]);
        assert_eq!(
            kinds("lw $t0, 8($sp)"),
            vec![("lw", Instruction), ("$t0", Register), ("8", Number), ("$sp", Register)]
        );
    }

    #[test]
    fn only_the_first_word_is_a_mnemonic() {
        // `b` is a pseudo mnemonic, but here it is a label operand.
        assert_eq!(kinds("j b"), vec![("j", Instruction)]);
        assert_eq!(kinds("ADD.S $f0, $f1, $f2")[0], ("ADD.S", Instruction));
        assert_eq!(kinds("print_str(%msg)"), vec![("%msg", MacroParam)]);
    }

    #[test]
    fn tokens_cover_the_whole_line() {
        for line in ["  sw $ra, 0($sp)  # save", "x: .word 1:4", "é ünïcode 'q", "$ % 'ab'", ""] {
            let toks = tokenize(line);
            let mut pos = 0;
            for t in &toks {
                assert_eq!(t.start, pos, "gap in {line:?}");
                assert!(t.end > t.start);
                pos = t.end;
            }
            assert_eq!(pos, line.len(), "tokens do not reach the end of {line:?}");
        }
    }
}
