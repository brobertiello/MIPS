//! MIPS syntax tokenizer and the highlighting layout job built from it.
//!
//! Source is tokenised one line at a time (MIPS statements never span lines).
//! Highlighting a document takes two passes: first every name the document
//! defines (labels, macros and `.eqv` constants) is recorded, so that
//! [`classify_line`] can then colour *references* to them, e.g. the `loop`
//! in `j loop`.
//!
//! Everything here is pure (no egui state) except [`Highlighter`], which
//! caches each laid-out line so that an edit only re-tokenises and lays out
//! the lines it touched.
//!
//! The editor sets its code with a [`CodeStyle`] (WA §1.2, §3.3.5): `syn.*`
//! colours, instructions and label definitions in `syn_strong_weight`, rows
//! of code size × [`ROW_FACTOR`] with the text centred, and comments in
//! `muted` instead of `syn.com` (= `faint`) on tinted rows, because `faint`
//! lives on panel and canvas only.

use crate::theme::Palette;
use crate::wb::text::Weight;
use eframe::egui::{self, Color32, FontId, TextFormat, text::LayoutJob};
use mips_core::assembler::{directive_names, pseudo_mnemonics};
use mips_core::isa::{Op, registers};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

/// Directives the assembler accepts but ignores (with a warning); they are
/// still coloured as directives.
pub const IGNORED_DIRECTIVES: &[&str] = &[".ent", ".end", ".frame", ".mask", ".fmask", ".type", ".size", ".section"];

/// What a piece of source text is, for colouring and hover help.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// Spaces, tabs and carriage returns.
    Whitespace,
    /// `# ...` up to the end of the line.
    Comment,
    /// `"..."` (also when unterminated).
    String,
    /// `'a'`, `'\n'`.
    Char,
    /// `42`, `-7`, `0x1f`, `0b101`, `1.5e-3`.
    Number,
    /// `$t0`, `$8`, `$f12`.
    Register,
    /// A real instruction mnemonic (`add`, `lw`, `add.s`).
    Instruction,
    /// A pseudo-instruction mnemonic (`li`, `blt`, `move`).
    Pseudo,
    /// An assembler directive (`.data`, `.word`).
    Directive,
    /// A label definition, `main:` (the colon is a separate token of the same kind).
    LabelDef,
    /// A use of a label defined somewhere in the document (`j loop`).
    LabelRef,
    /// A macro name, at its `.macro` definition or where it is invoked.
    MacroName,
    /// A macro parameter, `%x`.
    MacroParam,
    /// A `.eqv` constant name, where defined or used.
    EqvName,
    /// Any other name (unknown mnemonic, undefined label, ...).
    Identifier,
    /// Commas, parentheses, operators and other punctuation.
    Punct,
}

/// One classified token: its kind and byte range within its line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub range: Range<usize>,
}

/// Names defined by a document, each with the 1-based line of its definition.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocNames {
    /// Label name → line.
    pub labels: HashMap<String, u32>,
    /// Macro name → line of its `.macro`.
    pub macros: HashMap<String, u32>,
    /// `.eqv` name → (line, replacement text).
    pub eqvs: HashMap<String, (u32, String)>,
}

// ---------------------------------------------------------------- lexing

/// Raw lexical classes, before context (mnemonic vs operand) is considered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Raw {
    Ws,
    Comment,
    Str,
    Char,
    Num,
    /// Identifier-like word, including `$`-names and dotted mnemonics/directives.
    Word,
    /// `%name`
    Percent,
    Colon,
    Comma,
    LParen,
    RParen,
    Other,
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'.' || b == b'$'
}

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'.' || b == b'$'
}

fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\r' | 0x0b | 0x0c)
}

/// Scan a quoted literal starting at `start` (the opening quote). Returns the
/// byte index just past the closing quote, or the end of the line if the
/// literal is unterminated. Backslash escapes the next byte.
fn scan_quoted(b: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            q if q == quote => return i + 1,
            _ => i += 1,
        }
    }
    b.len()
}

/// Scan a number whose first digit is at `start`. Accepts `0x..`, `0b..`,
/// decimals with fraction and exponent; trailing identifier characters are
/// absorbed so that malformed numbers stay one token.
fn scan_number(b: &[u8], start: usize) -> usize {
    let mut i = start;
    let len = b.len();
    if b[i] == b'0' && i + 1 < len && (b[i + 1] | 0x20) == b'x' {
        i += 2;
        while i < len && b[i].is_ascii_hexdigit() {
            i += 1;
        }
    } else if b[i] == b'0' && i + 1 < len && (b[i + 1] | 0x20) == b'b' && i + 2 < len && matches!(b[i + 2], b'0' | b'1')
    {
        i += 2;
        while i < len && matches!(b[i], b'0' | b'1') {
            i += 1;
        }
    } else {
        while i < len && b[i].is_ascii_digit() {
            i += 1;
        }
        if i + 1 < len && b[i] == b'.' && b[i + 1].is_ascii_digit() {
            i += 1;
            while i < len && b[i].is_ascii_digit() {
                i += 1;
            }
        }
        if i < len && (b[i] | 0x20) == b'e' {
            let mut j = i + 1;
            if j < len && matches!(b[j], b'+' | b'-') {
                j += 1;
            }
            if j < len && b[j].is_ascii_digit() {
                i = j;
                while i < len && b[i].is_ascii_digit() {
                    i += 1;
                }
            }
        }
    }
    while i < len && is_ident_byte(b[i]) {
        i += 1;
    }
    i
}

/// Split one line (without its `'\n'`) into raw tokens covering it completely.
pub fn lex(line: &str) -> Vec<(Raw, Range<usize>)> {
    let b = line.as_bytes();
    let len = b.len();
    let mut out = Vec::new();
    let mut i = 0;
    // Whether the previous significant token was a value; decides whether a
    // `-`/`+` before a digit is a sign (`, -4`) or an operator (`label-4`).
    let mut prev_value = false;
    // Words since the start of the statement: the first one is the mnemonic
    // (`.float -2.5`), which is not a value.
    let mut words = 0;
    while i < len {
        let start = i;
        let c = b[i];
        let raw = if is_space(c) {
            while i < len && is_space(b[i]) {
                i += 1;
            }
            Raw::Ws
        } else if c == b'#' {
            i = len;
            Raw::Comment
        } else if c == b'"' {
            i = scan_quoted(b, i, b'"');
            Raw::Str
        } else if c == b'\'' {
            i = scan_quoted(b, i, b'\'');
            Raw::Char
        } else if c.is_ascii_digit() {
            i = scan_number(b, i);
            Raw::Num
        } else if (c == b'-' || c == b'+') && !prev_value && i + 1 < len && b[i + 1].is_ascii_digit() {
            i = scan_number(b, i + 1);
            Raw::Num
        } else if c == b'%' && i + 1 < len && is_ident_start(b[i + 1]) {
            i += 1;
            while i < len && is_ident_byte(b[i]) {
                i += 1;
            }
            Raw::Percent
        } else if is_ident_start(c) {
            while i < len && is_ident_byte(b[i]) {
                i += 1;
            }
            Raw::Word
        } else {
            i += line[i..].chars().next().map_or(1, char::len_utf8);
            match c {
                b':' => Raw::Colon,
                b',' => Raw::Comma,
                b'(' => Raw::LParen,
                b')' => Raw::RParen,
                _ => Raw::Other,
            }
        };
        // Guard against scanners overshooting the line (e.g. a trailing `\`).
        i = i.min(len);
        match raw {
            Raw::Ws | Raw::Comment => {}
            Raw::Colon => {
                words = 0;
                prev_value = false;
            }
            Raw::Word => {
                words += 1;
                prev_value = words > 1;
            }
            _ => prev_value = matches!(raw, Raw::Num | Raw::Char | Raw::Str | Raw::RParen | Raw::Percent),
        }
        out.push((raw, start..i));
    }
    out
}

// ---------------------------------------------------------------- classification

/// `$t0`, `$8`, `$f12` (anything `isa::registers` can parse).
pub fn is_register(word: &str) -> bool {
    word.starts_with('$') && (registers::parse_gpr(word).is_some() || registers::parse_fpr(word).is_some())
}

/// A directive the assembler accepts (case-insensitive, with the dot).
pub fn is_directive(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    directive_names().contains(&lower.as_str()) || IGNORED_DIRECTIVES.contains(&lower.as_str())
}

/// A pseudo-instruction mnemonic (case-insensitive).
pub fn is_pseudo(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    pseudo_mnemonics().contains(&lower.as_str())
}

/// Kind of a word in mnemonic position (the first word after any labels).
fn classify_mnemonic(word: &str, names: Option<&DocNames>) -> TokenKind {
    if word.starts_with('.') {
        if is_directive(word) { TokenKind::Directive } else { TokenKind::Identifier }
    } else if Op::from_mnemonic(word).is_some() {
        TokenKind::Instruction
    } else if is_pseudo(word) {
        TokenKind::Pseudo
    } else if names.is_some_and(|n| n.macros.contains_key(word)) {
        TokenKind::MacroName
    } else {
        TokenKind::Identifier
    }
}

/// Kind of a word in operand position.
fn classify_operand(word: &str, names: Option<&DocNames>) -> TokenKind {
    let Some(names) = names else { return TokenKind::Identifier };
    if names.labels.contains_key(word) {
        TokenKind::LabelRef
    } else if names.eqvs.contains_key(word) {
        TokenKind::EqvName
    } else if names.macros.contains_key(word) {
        TokenKind::MacroName
    } else {
        TokenKind::Identifier
    }
}

/// Index of the next significant (non-whitespace, non-comment) raw token after `k`.
fn next_significant(raws: &[(Raw, Range<usize>)], k: usize) -> Option<usize> {
    (k + 1..raws.len()).find(|&j| !matches!(raws[j].0, Raw::Ws | Raw::Comment))
}

/// Classify every token of one line. `names` (what the document defines) lets
/// label/macro/`.eqv` references be recognised; pass `None` when unknown.
/// The returned tokens cover the line completely and in order.
pub fn classify_line(line: &str, names: Option<&DocNames>) -> Vec<Token> {
    let raws = lex(line);
    let mut out = Vec::with_capacity(raws.len());
    // Lower-cased mnemonic / directive of the statement once seen.
    let mut mnemonic: Option<String> = None;
    // Whether the defining name after `.macro` / `.eqv` has been seen.
    let mut defined_name_seen = false;
    // Colon tokens that belong to a label definition.
    let mut label_colon: Option<usize> = None;
    for (k, (raw, range)) in raws.iter().enumerate() {
        let text = &line[range.clone()];
        let kind = match raw {
            Raw::Ws => TokenKind::Whitespace,
            Raw::Comment => TokenKind::Comment,
            Raw::Str => TokenKind::String,
            Raw::Char => TokenKind::Char,
            Raw::Num => TokenKind::Number,
            Raw::Percent => TokenKind::MacroParam,
            Raw::Colon if label_colon == Some(k) => TokenKind::LabelDef,
            Raw::Colon | Raw::Comma | Raw::LParen | Raw::RParen | Raw::Other => TokenKind::Punct,
            Raw::Word => {
                let next = next_significant(&raws, k);
                let before_colon = next.is_some_and(|j| raws[j].0 == Raw::Colon);
                if is_register(text) {
                    TokenKind::Register
                } else if mnemonic.is_none() && before_colon {
                    label_colon = next;
                    TokenKind::LabelDef
                } else if mnemonic.is_none() {
                    let kind = classify_mnemonic(text, names);
                    mnemonic = Some(text.to_ascii_lowercase());
                    kind
                } else {
                    let m = mnemonic.as_deref().unwrap_or("");
                    if (m == ".macro" || m == ".eqv") && !defined_name_seen {
                        defined_name_seen = true;
                        if m == ".macro" { TokenKind::MacroName } else { TokenKind::EqvName }
                    } else {
                        classify_operand(text, names)
                    }
                }
            }
        };
        out.push(Token { kind, range: range.clone() });
    }
    out
}

/// The text of `line` with any comment removed (a `#` inside a string or
/// character literal does not start a comment).
pub fn strip_comment(line: &str) -> &str {
    match lex(line).iter().find(|(raw, _)| *raw == Raw::Comment) {
        Some((_, r)) => &line[..r.start],
        None => line,
    }
}

/// A name defined by one line.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Def {
    Label(String),
    Macro(String),
    /// Name and replacement text.
    Eqv(String, String),
}

/// The labels, macro and `.eqv` constant one line defines, in order.
fn line_defs(line: &str) -> Vec<Def> {
    let mut defs = Vec::new();
    let raws = lex(line);
    let sig: Vec<&(Raw, Range<usize>)> = raws.iter().filter(|(r, _)| !matches!(r, Raw::Ws | Raw::Comment)).collect();
    let mut k = 0;
    while k + 1 < sig.len() && sig[k].0 == Raw::Word && sig[k + 1].0 == Raw::Colon {
        let word = &line[sig[k].1.clone()];
        if is_register(word) {
            break;
        }
        defs.push(Def::Label(word.to_string()));
        k += 2;
    }
    let Some((Raw::Word, r)) = sig.get(k) else { return defs };
    let mnemonic = line[r.clone()].to_ascii_lowercase();
    let Some((Raw::Word, name_range)) = sig.get(k + 1) else { return defs };
    let name = &line[name_range.clone()];
    if mnemonic == ".macro" {
        defs.push(Def::Macro(name.to_string()));
    } else if mnemonic == ".eqv" {
        let value = strip_comment(&line[name_range.end..]).trim().to_string();
        defs.push(Def::Eqv(name.to_string(), value));
    }
    defs
}

/// Record the definitions of line `line_no` (1-based); earlier definitions win.
fn add_defs(names: &mut DocNames, defs: &[Def], line_no: u32) {
    for def in defs {
        match def {
            Def::Label(name) => {
                names.labels.entry(name.clone()).or_insert(line_no);
            }
            Def::Macro(name) => {
                names.macros.entry(name.clone()).or_insert(line_no);
            }
            Def::Eqv(name, value) => {
                names.eqvs.entry(name.clone()).or_insert_with(|| (line_no, value.clone()));
            }
        }
    }
}

/// First pass: every label, macro and `.eqv` name the document defines.
/// When a name is defined twice the first definition wins (the assembler
/// reports the duplicate). (The [`Highlighter`] gathers the same names line
/// by line and keeps them, see [`Highlighter::names`].)
pub fn collect_names(text: &str) -> DocNames {
    let mut names = DocNames::default();
    for (idx, line) in text.split('\n').enumerate() {
        add_defs(&mut names, &line_defs(line), idx as u32 + 1);
    }
    names
}

// ---------------------------------------------------------------- colouring

/// Colour of a token kind; `default` is used for plain text and punctuation.
pub fn color_for(kind: TokenKind, pal: &Palette, default: Color32) -> Color32 {
    match kind {
        TokenKind::Comment => pal.syn_comment,
        TokenKind::String | TokenKind::Char => pal.syn_string,
        TokenKind::Number => pal.syn_number,
        TokenKind::Register => pal.syn_register,
        TokenKind::Instruction => pal.syn_instruction,
        TokenKind::Pseudo => pal.syn_pseudo,
        TokenKind::Directive => pal.syn_directive,
        TokenKind::LabelDef | TokenKind::LabelRef => pal.syn_label,
        TokenKind::MacroName | TokenKind::MacroParam | TokenKind::EqvName => pal.syn_macro,
        TokenKind::Whitespace | TokenKind::Identifier | TokenKind::Punct => default,
    }
}

/// Whether a token is set in the strong weight (`syn_strong_weight`):
/// instruction mnemonics and label definitions (WA §1.1).
pub fn is_strong(kind: TokenKind) -> bool {
    matches!(kind, TokenKind::Instruction | TokenKind::LabelDef)
}

/// Editor rows are the code size times this (21 px rows at 13 px, 23 at 14; WA §1.2).
pub const ROW_FACTOR: f32 = 1.615;

/// How code is set: the regular font, the font of instructions and labels,
/// and the row height.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeStyle {
    /// Every token but the strong ones.
    pub font: FontId,
    /// Instructions and label definitions ([`is_strong`]).
    pub strong: FontId,
    /// Every row (also an empty one) is this tall, with its text centred;
    /// `None`: the font's own row height.
    pub row_height: Option<f32>,
}

impl CodeStyle {
    /// One font for every token, rows of the font's height.
    pub fn plain(font: &FontId) -> Self {
        Self { font: font.clone(), strong: font.clone(), row_height: None }
    }

    /// The editor's style in `ui`: the code font (`Settings.code_font_size`),
    /// the strong weight of the theme, rows of code size × [`ROW_FACTOR`]
    /// rounded to whole points.
    pub fn editor(ui: &egui::Ui) -> Self {
        let font = egui::TextStyle::Monospace.resolve(ui.style());
        let weight =
            if crate::theme::palette(ui).syn_strong_weight >= 600 { Weight::SemiBold } else { Weight::Regular };
        let strong = FontId::new(font.size, crate::wb::text::family(ui.ctx(), true, weight));
        let row_height = Some((font.size * ROW_FACTOR).round());
        Self { font, strong, row_height }
    }

    /// The format of a token: its colour (comments `muted` on a tinted row)
    /// and font, centred in the row when rows are taller than the font.
    pub fn format(&self, kind: TokenKind, pal: &Palette, default: Color32, tinted: bool) -> TextFormat {
        let color = if tinted && kind == TokenKind::Comment { pal.muted } else { color_for(kind, pal, default) };
        let font = if is_strong(kind) { self.strong.clone() } else { self.font.clone() };
        let mut format = TextFormat::simple(font, color);
        if self.row_height.is_some() {
            format.valign = egui::Align::Center;
        }
        format
    }
}

/// The non-wrapping layout settings of the editor's text.
fn editor_job() -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    job.break_on_newline = true;
    job.keep_trailing_whitespace = true;
    job
}

/// Append one highlighted line (without its `'\n'`) to `job`; returns the
/// tokens it was coloured by.
fn append_line(
    job: &mut LayoutJob,
    line: &str,
    names: &DocNames,
    style: &CodeStyle,
    pal: &Palette,
    default: Color32,
    tinted: bool,
) -> Vec<Token> {
    let tokens = classify_line(line, Some(names));
    for tok in &tokens {
        job.append(&line[tok.range.clone()], 0.0, style.format(tok.kind, pal, default, tinted));
    }
    tokens
}

/// Build the syntax-highlighted, non-wrapping layout job for a whole
/// document whose names were gathered with [`collect_names`], in the plain
/// style (one font). (The [`Highlighter`] lays out line by line; this is the
/// reference its tests compare against.)
#[cfg(test)]
pub fn build_layout_job(text: &str, names: &DocNames, font: &FontId, pal: &Palette, default: Color32) -> LayoutJob {
    let style = CodeStyle::plain(font);
    let mut job = editor_job();
    for (idx, line) in text.split('\n').enumerate() {
        if idx > 0 {
            job.append("\n", 0.0, TextFormat::simple(font.clone(), default));
        }
        append_line(&mut job, line, names, &style, pal, default, false);
    }
    if job.sections.is_empty() {
        job.append("", 0.0, TextFormat::simple(font.clone(), default));
    }
    job
}

/// Everything the highlighted galley depends on besides the text itself.
#[derive(Clone, Debug, PartialEq)]
struct StyleKey {
    style: CodeStyle,
    theme: crate::theme::ThemeId,
    dark_mode: bool,
    default_color: Color32,
    pixels_per_point: f32,
}

/// Hash of a word, to remember cheaply which names a line refers to.
fn word_hash(word: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    word.hash(&mut h);
    h.finish()
}

/// Hashes of every name whose colour differs between `old` and `new` (it
/// became, or stopped being, a label, macro or `.eqv` constant).
fn changed_names(old: &DocNames, new: &DocNames) -> std::collections::HashSet<u64> {
    let kind = |n: &DocNames, w: &str| (n.labels.contains_key(w), n.macros.contains_key(w), n.eqvs.contains_key(w));
    [old, new]
        .iter()
        .flat_map(|n| n.labels.keys().chain(n.macros.keys()).chain(n.eqvs.keys()))
        .filter(|w| kind(old, w) != kind(new, w))
        .map(|w| word_hash(w))
        .collect()
}

/// One source line in the [`Highlighter`]'s cache.
struct CachedLine {
    /// The line, without its `'\n'`.
    text: String,
    /// Names it defines.
    defs: Vec<Def>,
    /// Hashes of the words whose colour depends on the names the document
    /// defines (label, macro and constant references).
    refs: Vec<u64>,
    /// The highlighted line, laid out for the current names and style
    /// (`None`: must be laid out again).
    galley: Option<Arc<egui::Galley>>,
    /// Whether `galley` was laid out for a tinted row.
    tinted: bool,
}

impl CachedLine {
    fn new(text: &str) -> Self {
        Self { text: text.to_string(), defs: line_defs(text), refs: Vec::new(), galley: None, tinted: false }
    }
}

/// Lays out the highlighted document, and keeps it.
///
/// Each line is tokenised, coloured and laid out on its own and kept until
/// it changes; the document's galley is those lines stacked
/// (`Galley::concat`, which only shares their rows). An edit therefore costs
/// about one line of work, however long the file is. (Laying out the whole
/// text with `Fonts::layout_job` does split it into paragraphs too, but
/// epaint drops every paragraph not used in the previous frame, so after
/// any idle frame a keystroke re-laid out the whole file: about 0.6 s at
/// 20,000 lines.) A line is laid out again when its text changes, when a
/// name it refers to is defined or removed elsewhere, or when the style or
/// the font atlas changes.
///
/// The cache is keyed on the text itself (not just `Document::revision`),
/// because the `TextEdit` lays text out again mid-frame after applying
/// keystrokes, before the revision is bumped.
#[derive(Default)]
pub struct Highlighter {
    lines: Vec<CachedLine>,
    galley: Option<Arc<egui::Galley>>,
    key: Option<StyleKey>,
    /// `font_atlas_fill_ratio` when the lines were laid out. It only goes
    /// down when epaint rebuilt its font atlas, which invalidates every galley.
    atlas_fill: f32,
    /// Labels, macros and `.eqv` names of the cached text.
    names: Arc<DocNames>,
    /// The tinted lines the cached galley was laid out for.
    tinted: BTreeSet<usize>,
    /// How many lines the last change laid out (for tests).
    #[cfg(test)]
    pub relaid: usize,
}

impl Highlighter {
    /// The highlighted galley for `text` in the plain style of `font` (no
    /// tinted rows), re-tokenising and laying out only the lines that
    /// changed since the last call.
    pub fn layout(&mut self, ui: &egui::Ui, text: &str, font: &FontId) -> Arc<egui::Galley> {
        self.layout_styled(ui, text, &CodeStyle::plain(font), &BTreeSet::new())
    }

    /// The highlighted galley for `text` in `style`, where the 0-based lines
    /// in `tinted` sit on a tinted row (their comments are `muted`). Only the
    /// lines whose text, names, style or tint changed are laid out again.
    pub fn layout_styled(
        &mut self,
        ui: &egui::Ui,
        text: &str,
        style: &CodeStyle,
        tinted: &BTreeSet<usize>,
    ) -> Arc<egui::Galley> {
        let pal = crate::theme::palette(ui);
        let key = StyleKey {
            style: style.clone(),
            theme: pal.id,
            dark_mode: ui.visuals().dark_mode,
            default_color: ui.visuals().text_color(),
            pixels_per_point: ui.ctx().pixels_per_point(),
        };
        let atlas_fill = ui.fonts_mut(|f| f.font_atlas_fill_ratio());
        let style_changed = self.key.as_ref() != Some(&key) || atlas_fill < self.atlas_fill;
        if let Some(galley) = &self.galley
            && !style_changed
            && self.tinted == *tinted
            && galley.job.text == text
        {
            return Arc::clone(galley);
        }
        if style_changed {
            for line in &mut self.lines {
                line.galley = None;
            }
        }
        self.update_lines(text);
        for (i, line) in self.lines.iter_mut().enumerate() {
            let wanted = tinted.contains(&i);
            if line.tinted != wanted {
                line.tinted = wanted;
                line.galley = None;
            }
        }
        let default = key.default_color;
        let names = Arc::clone(&self.names);
        let galley = ui.fonts_mut(|fonts| {
            #[cfg(test)]
            {
                self.relaid = 0;
            }
            for line in self.lines.iter_mut().filter(|l| l.galley.is_none()) {
                let mut job = editor_job();
                let tokens = append_line(&mut job, &line.text, &names, style, &pal, default, line.tinted);
                if job.sections.is_empty() {
                    job.append("", 0.0, style.format(TokenKind::Whitespace, &pal, default, false));
                }
                if let Some(h) = style.row_height {
                    // One line per job: its only row is at least this tall, and
                    // the centred glyphs sit in the middle of it.
                    job.first_row_min_height = h;
                }
                line.refs = tokens
                    .iter()
                    .filter(|t| {
                        matches!(
                            t.kind,
                            TokenKind::LabelRef | TokenKind::MacroName | TokenKind::EqvName | TokenKind::Identifier
                        )
                    })
                    .map(|t| word_hash(&line.text[t.range.clone()]))
                    .collect();
                line.galley = Some(fonts.layout_job(job));
                #[cfg(test)]
                {
                    self.relaid += 1;
                }
            }
            let rows: Vec<Arc<egui::Galley>> = self.lines.iter().filter_map(|l| l.galley.clone()).collect();
            // The stacked galley's job only needs to carry the text and the
            // layout settings: every row was laid out (and coloured) above.
            let mut job = editor_job();
            job.append(text, 0.0, TextFormat::simple(style.font.clone(), default));
            Arc::new(egui::Galley::concat(Arc::new(job), &rows, key.pixels_per_point))
        });
        self.atlas_fill = ui.fonts_mut(|f| f.font_atlas_fill_ratio());
        self.galley = Some(Arc::clone(&galley));
        self.key = Some(key);
        self.tinted.clone_from(tinted);
        galley
    }

    /// Bring the line cache in line with `text`: lines before and after the
    /// edited region are kept; the names are gathered again when the
    /// definitions (or line numbers) may have changed, and lines referring
    /// to a name that changed meaning are marked for layout.
    fn update_lines(&mut self, text: &str) {
        let new: Vec<&str> = text.split('\n').collect();
        let old_len = self.lines.len();
        let prefix = self.lines.iter().zip(&new).take_while(|(old, new)| old.text == **new).count();
        let room = old_len.min(new.len()) - prefix;
        let suffix =
            self.lines.iter().rev().zip(new.iter().rev()).take(room).take_while(|(old, new)| old.text == **new).count();
        let inserted = new[prefix..new.len() - suffix].iter().map(|l| CachedLine::new(l));
        let removed: Vec<CachedLine> = self.lines.splice(prefix..old_len - suffix, inserted).collect();
        let defs_changed = removed.iter().any(|l| !l.defs.is_empty())
            || self.lines[prefix..self.lines.len() - suffix].iter().any(|l| !l.defs.is_empty());
        // Line numbers of later definitions move when lines are added or removed.
        if !(defs_changed || old_len != new.len()) && old_len > 0 {
            return;
        }
        let mut names = DocNames::default();
        for (idx, line) in self.lines.iter().enumerate().filter(|(_, l)| !l.defs.is_empty()) {
            add_defs(&mut names, &line.defs, idx as u32 + 1);
        }
        let changed = changed_names(&self.names, &names);
        if !changed.is_empty() {
            for line in &mut self.lines {
                if line.refs.iter().any(|h| changed.contains(h)) {
                    line.galley = None;
                }
            }
        }
        self.names = Arc::new(names);
    }

    /// Names defined by the most recently highlighted text.
    pub fn names(&self) -> Arc<DocNames> {
        Arc::clone(&self.names)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::DARK;

    /// (kind, text) pairs of the significant tokens of a line.
    fn kinds(line: &str, names: Option<&DocNames>) -> Vec<(TokenKind, String)> {
        classify_line(line, names)
            .into_iter()
            .filter(|t| t.kind != TokenKind::Whitespace)
            .map(|t| (t.kind, line[t.range].to_string()))
            .collect()
    }

    fn k(kind: TokenKind, s: &str) -> (TokenKind, String) {
        (kind, s.to_string())
    }

    #[test]
    fn label_instruction_and_comment() {
        use TokenKind::*;
        assert_eq!(
            kinds("main:   li   $v0, 4   # load service", None),
            vec![
                k(LabelDef, "main"),
                k(LabelDef, ":"),
                k(Pseudo, "li"),
                k(Register, "$v0"),
                k(Punct, ","),
                k(Number, "4"),
                k(Comment, "# load service"),
            ]
        );
    }

    #[test]
    fn real_and_fp_mnemonics() {
        use TokenKind::*;
        assert_eq!(
            kinds("add.s $f0, $f1, $f2", None),
            vec![
                k(Instruction, "add.s"),
                k(Register, "$f0"),
                k(Punct, ","),
                k(Register, "$f1"),
                k(Punct, ","),
                k(Register, "$f2")
            ]
        );
        assert_eq!(kinds("ADDU $8, $9, $zero", None)[0], k(Instruction, "ADDU"));
        assert_eq!(kinds("c.eq.d $f2, $f4", None)[0], k(Instruction, "c.eq.d"));
        // `mul` is both real and pseudo: the real instruction wins.
        assert_eq!(kinds("mul $t0, $t1, 5", None)[0], k(Instruction, "mul"));
        assert_eq!(kinds("blt $t0, $t1, done", None)[0], k(Pseudo, "blt"));
        assert_eq!(kinds("frobnicate $t0", None)[0], k(Identifier, "frobnicate"));
    }

    #[test]
    fn directives_strings_and_chars() {
        use TokenKind::*;
        assert_eq!(
            kinds("msg: .asciiz \"Hi # not a comment\\n\"  # real comment", None),
            vec![
                k(LabelDef, "msg"),
                k(LabelDef, ":"),
                k(Directive, ".asciiz"),
                k(String, "\"Hi # not a comment\\n\""),
                k(Comment, "# real comment"),
            ]
        );
        assert_eq!(kinds(".DATA", None), vec![k(Directive, ".DATA")]);
        assert_eq!(kinds(".ent main", None)[0], k(Directive, ".ent"));
        assert_eq!(kinds(".bogus 3", None)[0], k(Identifier, ".bogus"));
        assert_eq!(
            kinds("li $t0, '#'", None),
            vec![k(Pseudo, "li"), k(Register, "$t0"), k(Punct, ","), k(Char, "'#'")]
        );
        assert_eq!(kinds("li $a0, '\\''", None)[3], k(Char, "'\\''"));
        // Unterminated literals run to the end of the line.
        assert_eq!(kinds(".ascii \"oops", None)[1], k(String, "\"oops"));
    }

    #[test]
    fn numbers_and_signs() {
        use TokenKind::*;
        assert_eq!(
            kinds("lw $t0, -4($sp)", None),
            vec![
                k(Instruction, "lw"),
                k(Register, "$t0"),
                k(Punct, ","),
                k(Number, "-4"),
                k(Punct, "("),
                k(Register, "$sp"),
                k(Punct, ")")
            ]
        );
        assert_eq!(kinds(".word 0x1F, 0b101, 42", None)[1], k(Number, "0x1F"));
        assert_eq!(kinds(".word 0x1F, 0b101, 42", None)[3], k(Number, "0b101"));
        assert_eq!(kinds(".double 1.5e-3", None)[1], k(Number, "1.5e-3"));
        assert_eq!(kinds(".float -2.25", None)[1], k(Number, "-2.25"));
        // A minus after a value is an operator, not a sign.
        assert_eq!(
            kinds(".word 8-4", None),
            vec![k(Directive, ".word"), k(Number, "8"), k(Punct, "-"), k(Number, "4")]
        );
        assert_eq!(kinds("lw $t0, arr-4($s0)", None)[4], k(Punct, "-"));
        assert_eq!(kinds("x: .float -1.5", None)[3], k(Number, "-1.5"));
    }

    #[test]
    fn names_are_collected_and_referenced() {
        use TokenKind::*;
        let src = "\
.eqv SIZE 10   # elements
.macro print_int(%x)
    li $v0, 1
    move $a0, %x
    syscall
.end_macro
main:
loop:   addi $t0, $t0, SIZE
        print_int($t0)
        j loop
        j nowhere
";
        let names = collect_names(src);
        assert_eq!(names.labels.get("main"), Some(&7));
        assert_eq!(names.labels.get("loop"), Some(&8));
        assert_eq!(names.macros.get("print_int"), Some(&2));
        assert_eq!(names.eqvs.get("SIZE"), Some(&(1, "10".to_string())));
        let n = Some(&names);
        assert_eq!(kinds(".eqv SIZE 10", n)[1], k(EqvName, "SIZE"));
        assert_eq!(
            kinds(".macro print_int(%x)", n),
            vec![k(Directive, ".macro"), k(MacroName, "print_int"), k(Punct, "("), k(MacroParam, "%x"), k(Punct, ")")]
        );
        assert_eq!(kinds("move $a0, %x", n)[3], k(MacroParam, "%x"));
        assert_eq!(kinds("addi $t0, $t0, SIZE", n)[5], k(EqvName, "SIZE"));
        assert_eq!(kinds("print_int($t0)", n)[0], k(MacroName, "print_int"));
        assert_eq!(kinds("j loop", n)[1], k(LabelRef, "loop"));
        assert_eq!(kinds("j nowhere", n)[1], k(Identifier, "nowhere"));
        assert_eq!(kinds(".globl main", n)[1], k(LabelRef, "main"));
    }

    #[test]
    fn labels_named_after_mnemonics_are_labels() {
        // As in MARS (team decision D2), `b:`, `abs:` and `B:` define labels.
        use TokenKind::*;
        assert_eq!(
            kinds("b: abs: B: nop", None)[..6],
            [
                k(LabelDef, "b"),
                k(LabelDef, ":"),
                k(LabelDef, "abs"),
                k(LabelDef, ":"),
                k(LabelDef, "B"),
                k(LabelDef, ":")
            ]
        );
        assert_eq!(kinds("div: li $t0, 1", None)[0], k(LabelDef, "div"));
        let names = collect_names("b:   nop\nabs:  jr $ra\nB:    .word 7\n");
        for label in ["b", "abs", "B"] {
            assert!(names.labels.contains_key(label), "{label}");
        }
        let n = Some(&names);
        // Used as operands they are label references; in mnemonic position, mnemonics.
        assert_eq!(kinds("b b", n), vec![k(Pseudo, "b"), k(LabelRef, "b")]);
        assert_eq!(kinds("jal abs", n)[1], k(LabelRef, "abs"));
        assert_eq!(kinds("lw $t0, B($t1)", n)[3], k(LabelRef, "B"));
    }

    #[test]
    fn several_labels_and_registers_are_not_labels() {
        use TokenKind::*;
        assert_eq!(
            kinds("a: b: nop", None),
            vec![k(LabelDef, "a"), k(LabelDef, ":"), k(LabelDef, "b"), k(LabelDef, ":"), k(Pseudo, "nop")]
        );
        assert_eq!(kinds("$t0: nop", None)[0], k(Register, "$t0"));
        let names = collect_names("$t0: nop\n$fine: nop");
        assert!(!names.labels.contains_key("$t0"));
        assert!(names.labels.contains_key("$fine"));
    }

    #[test]
    fn tokens_cover_every_line_exactly() {
        let lines = [
            "",
            "   ",
            "main:\tli $v0, 4\r",
            "# ünïcödé comment ✔",
            ".asciiz \"héllo\\\"\" # x",
            "lw $t0, label+4($s0) @ ~ ^",
            "'\\",
            "\"\\",
            "-",
            "%",
            "0x",
            "1e+",
            "a:b:c",
        ];
        for line in lines {
            let toks = classify_line(line, None);
            let mut pos = 0;
            for t in &toks {
                assert_eq!(t.range.start, pos, "gap in {line:?}");
                assert!(t.range.end > t.range.start, "empty token in {line:?}");
                assert!(line.is_char_boundary(t.range.end), "split char in {line:?}");
                pos = t.range.end;
            }
            assert_eq!(pos, line.len(), "tokens do not reach the end of {line:?}");
        }
    }

    #[test]
    fn strip_comment_respects_literals() {
        assert_eq!(strip_comment("li $t0, 5 # five"), "li $t0, 5 ");
        assert_eq!(strip_comment(".asciiz \"#1\" # c"), ".asciiz \"#1\" ");
        assert_eq!(strip_comment("li $t0, '#'"), "li $t0, '#'");
        assert_eq!(strip_comment("nop"), "nop");
    }

    #[test]
    fn layout_job_colours_tokens() {
        let src = "main: li $t0, 5 # c\n.data";
        let font = FontId::monospace(14.0);
        let default = Color32::from_rgb(1, 2, 3);
        let job = build_layout_job(src, &collect_names(src), &font, &DARK, default);
        assert_eq!(job.text, src);
        let color_at = |needle: &str| {
            let at = src.find(needle).expect("needle in source");
            job.format_at_byte(egui::text::ByteIndex(at)).color
        };
        assert_eq!(color_at("main"), DARK.syn_label);
        assert_eq!(color_at("li"), DARK.syn_pseudo);
        assert_eq!(color_at("$t0"), DARK.syn_register);
        assert_eq!(color_at("5"), DARK.syn_number);
        assert_eq!(color_at("# c"), DARK.syn_comment);
        assert_eq!(color_at(".data"), DARK.syn_directive);
        assert_eq!(color_at(","), default);
        // Sections are contiguous and cover the whole text.
        let mut pos = 0;
        for s in &job.sections {
            assert_eq!(s.byte_range.start.0, pos);
            pos = s.byte_range.end.0;
        }
        assert_eq!(pos, src.len());
        assert!(job.wrap.max_width.is_infinite());
    }

    /// Run `f` inside one frame of a headless context (text layout needs fonts).
    fn in_frame(ctx: &egui::Context, mut f: impl FnMut(&mut egui::Ui)) {
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| f(ui));
        out.textures_delta.clear();
    }

    #[test]
    fn line_by_line_layout_matches_a_whole_document_layout() {
        let ctx = egui::Context::default();
        let font = FontId::monospace(14.0);
        let docs = [
            "",
            "nop",
            "main:\n    li $v0, 10\n    syscall\n",
            "\n\n",
            "x\n",
            "a: .word 1\r\nb:\tj a   # ünïcödé ✔\n\n.eqv N 4\n  addi $t0, $t0, N\n",
        ];
        for doc in docs {
            in_frame(&ctx, |ui| {
                let mut highlighter = Highlighter::default();
                let ours = highlighter.layout(ui, doc, &font);
                let pal = crate::theme::palette(ui);
                let job = build_layout_job(doc, &collect_names(doc), &font, &pal, ui.visuals().text_color());
                let whole = ui.fonts_mut(|f| f.layout_job(job));
                assert_eq!(ours.text(), doc);
                assert_eq!(ours.rows.len(), whole.rows.len(), "{doc:?}");
                for (i, (a, b)) in ours.rows.iter().zip(&whole.rows).enumerate() {
                    assert_eq!((a.pos, a.ends_with_newline), (b.pos, b.ends_with_newline), "{doc:?} row {i}");
                    assert_eq!(a.row.glyphs, b.row.glyphs, "{doc:?} row {i}");
                    assert_eq!(a.row.size, b.row.size, "{doc:?} row {i}");
                    assert_eq!(a.row.visuals, b.row.visuals, "{doc:?} row {i}: same glyphs and colours");
                }
                assert_eq!(ours.rect, whole.rect, "{doc:?}");
                assert_eq!(ours.mesh_bounds, whole.mesh_bounds, "{doc:?}");
                assert_eq!(*highlighter.names(), collect_names(doc));
            });
        }
    }

    #[test]
    fn edits_lay_out_only_what_changed() {
        let ctx = egui::Context::default();
        let font = FontId::monospace(14.0);
        let mut h = Highlighter::default();
        let mut doc: String = (0..2_000).map(|i| format!("L{i}:  addi $t0, $t0, 1  # count {i}\n")).collect();
        doc.push_str("        j later\n");
        in_frame(&ctx, |ui| {
            h.layout(ui, &doc, &font);
        });
        assert_eq!(h.relaid, 2_002);
        // An idle frame (epaint forgets the galleys it did not lay out), then a keystroke.
        in_frame(&ctx, |ui| {
            h.layout(ui, &doc, &font);
        });
        doc.insert(4, 'x');
        let galley = std::cell::RefCell::new(None);
        in_frame(&ctx, |ui| {
            *galley.borrow_mut() = Some(h.layout(ui, &doc, &font));
        });
        assert_eq!(h.relaid, 1, "only the edited line");
        let galley = galley.into_inner().unwrap();
        assert_eq!(galley.rows.len(), 2_002);
        assert_eq!(galley.rows[0].text(), "L0: x addi $t0, $t0, 1  # count 0");
        // A new line shifts the line numbers of every later definition.
        doc.insert_str(0, "# header\n");
        in_frame(&ctx, |ui| {
            h.layout(ui, &doc, &font);
        });
        assert_eq!(h.relaid, 1);
        assert_eq!(h.names().labels.get("L0"), Some(&2));
        assert_eq!(h.names().labels.get("L1999"), Some(&2_001));
        // Defining a label recolours the lines that use it (and only those).
        let jump_row = 2_001; // "        j later"
        let later_color = |g: &egui::Galley| {
            let row = &g.rows[jump_row].row;
            let at = row.glyphs.iter().position(|gl| gl.chr == 'l').expect("the `later` in `j later`");
            row.visuals.mesh.vertices[row.glyphs[at].first_vertex as usize].color
        };
        let colors = std::cell::Cell::new((Color32::TRANSPARENT, Color32::TRANSPARENT));
        in_frame(&ctx, |ui| {
            let before = later_color(&h.layout(ui, &doc, &font));
            doc.push_str("later:  nop\n");
            let after = later_color(&h.layout(ui, &doc, &font));
            colors.set((before, after));
        });
        assert_eq!(h.relaid, 2, "the new line and the `j later` that refers to it");
        let (before, after) = colors.get();
        assert_eq!(before, ui_text_color(&ctx), "an undefined name is plain text");
        assert_eq!(after, crate::theme::palette_ctx(&ctx).syn_label, "now a label reference");
    }

    fn ui_text_color(ctx: &egui::Context) -> Color32 {
        ctx.global_style().visuals.text_color()
    }

    #[test]
    fn the_editor_style_tints_comments_sets_weights_and_centres_rows() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        // The installed faces are known from the second pass on (`fonts::installed`).
        in_frame(&ctx, |ui| {
            ui.label("x");
        });
        let src = "main:   li $v0, 4   # one
        add $t0, $t0, $t0   # two

";
        in_frame(&ctx, |ui| {
            let pal = crate::theme::palette(ui);
            let style = CodeStyle::editor(ui);
            let h = style.row_height.expect("editor rows have a height");
            assert_eq!(h, (style.font.size * ROW_FACTOR).round());
            let mut highlighter = Highlighter::default();
            let galley = highlighter.layout_styled(ui, src, &style, &[0].into_iter().collect());
            let color_of = |row: usize, ch: char| {
                let r = &galley.rows[row].row;
                let at = r.glyphs.iter().position(|g| g.chr == ch).expect("char in row");
                (r.visuals.mesh.vertices[r.glyphs[at].first_vertex as usize].color, r.glyphs[at].font_face_height)
            };
            assert_eq!(color_of(0, '#').0, pal.muted, "a comment on a tinted row");
            assert_eq!(color_of(1, '#').0, pal.syn_comment, "elsewhere syn.com");
            // Every row, the empty one too, is exactly the row height, and its text is centred.
            for row in &galley.rows {
                assert_eq!(row.size.y, h);
            }
            assert_eq!(galley.rows[1].pos.y, h);
            let glyph = &galley.rows[0].row.glyphs[0];
            let centred = glyph.font_face_ascent + (h - glyph.font_face_height) / 2.0;
            assert!((glyph.pos.y - centred).abs() <= 1.0, "{glyph:?}");
            // Instructions and label definitions take the strong font (Plex is
            // installed, so it is another face than the regular one).
            assert_ne!(style.strong, style.font);
            let font_of = |line: usize, word: &str| {
                let g = highlighter.lines[line].galley.as_ref().expect("laid out");
                let at = g.job.text.find(word).expect("word in line");
                let at = egui::text::ByteIndex(at);
                let section = g.job.sections.iter().find(|s| s.byte_range.contains(&at)).expect("a section");
                section.format.font_id.clone()
            };
            assert_eq!(font_of(0, "main:"), style.strong, "a label definition");
            assert_eq!(font_of(0, "li"), style.font, "a pseudo-instruction");
            assert_eq!(font_of(0, "$v0"), style.font, "a register");
            assert_eq!(font_of(1, "add"), style.strong, "an instruction");
            assert_eq!(font_of(1, "#"), style.font, "a comment");
            assert!(is_strong(TokenKind::Instruction) && is_strong(TokenKind::LabelDef));
            assert!(!is_strong(TokenKind::Pseudo) && !is_strong(TokenKind::LabelRef));
            // Moving the tint lays out only the two rows it touched.
            highlighter.layout_styled(ui, src, &style, &[1].into_iter().collect());
            assert_eq!(highlighter.relaid, 2);
            assert_eq!(collect_names(src).labels.get("main"), Some(&1));
        });
    }

    #[test]
    fn empty_document_still_has_a_section() {
        let job = build_layout_job("", &DocNames::default(), &FontId::monospace(12.0), &DARK, Color32::WHITE);
        assert_eq!(job.sections.len(), 1);
        assert!(job.text.is_empty());
    }
}
