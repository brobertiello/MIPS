//! The two assembly passes.
//!
//! **Pass 1** walks the preprocessed statements, tracks the location counter
//! of each segment, binds labels to addresses, handles directives, parses
//! operands and sizes every instruction (choosing the expansion without
//! needing label values). **Pass 2** evaluates every operand with all labels
//! known and produces the instruction words and data bytes.

use super::expr::{Expr, parse_expr};
use super::instr::{Expander, Val, forms_for, to_f32, to_f64};
use super::lexer::{TokKind, Token, join_tokens};
use super::operands::{K, Opnd, parse_float, parse_operand, split_operands};
use super::preprocess::{Preprocessed, Stmt};
use super::{
    AsmError, AsmOptions, IGNORED_DIRECTIVES, canonical_directive, directive_names, is_any_directive, is_mnemonic,
    pseudo_mnemonics, suggest, suggest_within,
};
use crate::isa::Op;
use crate::layout::{DATA_BASE, EXTERN_BASE, KDATA_BASE, KTEXT_BASE, MMIO_BASE, TEXT_BASE};
use crate::program::{DataChunk, DataItem, DataKind, Diagnostic, SourceLoc, Symbol, TextEntry};
use std::collections::{HashMap, HashSet};

/// Most initialised data a program may contain (`.space` does not count).
const MAX_DATA_BYTES: u64 = 64 << 20;
/// Most code (instruction words) a program may contain.
const MAX_CODE_BYTES: u64 = 4 << 20;
/// Size of the `.extern` area.
const EXTERN_SIZE: u64 = 0x1_0000;

/// An assembler segment with its own location counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seg {
    Text,
    Data,
    KText,
    KData,
}

impl Seg {
    fn index(self) -> usize {
        self as usize
    }

    fn directive(self) -> &'static str {
        match self {
            Seg::Text => ".text",
            Seg::Data => ".data",
            Seg::KText => ".ktext",
            Seg::KData => ".kdata",
        }
    }

    fn is_code(self) -> bool {
        matches!(self, Seg::Text | Seg::KText)
    }

    /// The segment a (lowercase) segment directive switches to.
    fn from_directive(lower: &str) -> Option<Seg> {
        match lower {
            ".text" => Some(Seg::Text),
            ".data" => Some(Seg::Data),
            ".ktext" => Some(Seg::KText),
            ".kdata" => Some(Seg::KData),
            _ => None,
        }
    }

    /// Default start address.
    fn base(self) -> u32 {
        match self {
            Seg::Text => TEXT_BASE,
            Seg::Data => DATA_BASE,
            Seg::KText => KTEXT_BASE,
            Seg::KData => KDATA_BASE,
        }
    }

    /// Addresses a segment directive may name: `[lo, hi)`.
    fn range(self) -> (u64, u64) {
        match self {
            Seg::Text => (TEXT_BASE as u64, EXTERN_BASE as u64),
            Seg::Data => (EXTERN_BASE as u64, KTEXT_BASE as u64),
            Seg::KText => (KTEXT_BASE as u64, KDATA_BASE as u64),
            Seg::KData => (KDATA_BASE as u64, MMIO_BASE as u64),
        }
    }
}

/// Integer data unit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    Byte,
    Half,
    Word,
}

impl Unit {
    fn size(self) -> u64 {
        match self {
            Unit::Byte => 1,
            Unit::Half => 2,
            Unit::Word => 4,
        }
    }

    fn range(self) -> (i64, i64, &'static str) {
        match self {
            Unit::Byte => (-128, 255, "a byte (-128 to 255)"),
            Unit::Half => (-32768, 65535, "a halfword (-32768 to 65535)"),
            Unit::Word => (-(1 << 31), 0xFFFF_FFFF, "a word (32 bits)"),
        }
    }

    fn kind(self) -> DataKind {
        match self {
            Unit::Byte => DataKind::Byte,
            Unit::Half => DataKind::Half,
            Unit::Word => DataKind::Word,
        }
    }
}

/// A data value: known now, or depending on labels.
#[derive(Clone, Debug)]
enum DataVal {
    Const(i64),
    Expr(Expr),
}

/// What a placed statement produces in pass 2.
#[derive(Clone, Debug)]
enum Item {
    Instr { mnemonic: String, ops: Vec<Opnd>, words: usize },
    TextWords(Vec<(DataVal, u64)>),
    TextPad(usize),
    Ints(Unit, Vec<(DataVal, u64)>),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug)]
struct Placed {
    stmt: usize,
    /// Address where alignment padding starts (== `addr` without padding).
    pad_from: u32,
    addr: u32,
    item: Item,
}

#[derive(Clone, Debug)]
struct SymInfo {
    addr: u32,
    loc: SourceLoc,
}

/// Output of the passes.
pub(crate) struct Output {
    pub text: Vec<TextEntry>,
    pub data: Vec<DataChunk>,
    pub symbols: Vec<Symbol>,
    /// Every data declaration, sorted by address.
    pub data_items: Vec<DataItem>,
}

struct Asm<'a> {
    opts: &'a AsmOptions,
    pre: &'a Preprocessed,
    diags: &'a mut Vec<Diagnostic>,
    seg: Seg,
    counters: [u64; 4],
    extern_counter: u64,
    auto_align: bool,
    pending: Vec<(String, SourceLoc)>,
    symbols: HashMap<String, SymInfo>,
    /// Where each label name was first defined (for duplicate detection).
    defined: HashMap<String, SourceLoc>,
    globals: Vec<(String, SourceLoc, u32)>,
    dollar_labels: HashSet<String>,
    placed: Vec<Placed>,
    /// Data declarations in `.data`/`.kdata`/`.extern` (see [`DataItem`]).
    data_items: Vec<DataItem>,
    segment_full: [bool; 4],
    /// Bytes of code / initialised data generated so far (see the limits).
    code_bytes: u64,
    data_bytes: u64,
    code_limit_reported: bool,
    data_limit_reported: bool,
}

/// Run both passes over the preprocessed statements.
pub(crate) fn run(pre: &Preprocessed, opts: &AsmOptions, diags: &mut Vec<Diagnostic>) -> Output {
    let dollar_labels = pre
        .stmts
        .iter()
        .flat_map(|s| s.labels.iter())
        .filter(|t| t.text.starts_with('$') && t.register().is_none())
        .map(|t| t.text.clone())
        .collect();
    let mut asm = Asm {
        opts,
        pre,
        diags,
        seg: Seg::Text,
        counters: [Seg::Text, Seg::Data, Seg::KText, Seg::KData].map(|s| s.base() as u64),
        extern_counter: EXTERN_BASE as u64,
        auto_align: true,
        pending: Vec::new(),
        symbols: HashMap::new(),
        defined: HashMap::new(),
        globals: Vec::new(),
        dollar_labels,
        placed: Vec::new(),
        data_items: Vec::new(),
        segment_full: [false; 4],
        code_bytes: 0,
        data_bytes: 0,
        code_limit_reported: false,
        data_limit_reported: false,
    };
    for (i, s) in pre.stmts.iter().enumerate() {
        asm.pass1(i, s);
    }
    let end = asm.counter();
    asm.bind(end);
    asm.pass2()
}

fn align_up(v: u64, a: u64) -> u64 {
    v.div_ceil(a) * a
}

impl Asm<'_> {
    fn err(&mut self, s: &Stmt, e: AsmError) {
        self.diags.push(s.diag(e));
    }

    fn counter(&self) -> u64 {
        self.counters[self.seg.index()]
    }

    fn set_counter(&mut self, v: u64) {
        self.counters[self.seg.index()] = v;
    }

    /// Bind all pending labels to `addr`; returns their names.
    fn bind(&mut self, addr: u64) -> Vec<String> {
        let addr = addr.min(u32::MAX as u64) as u32;
        let mut names = Vec::new();
        for (name, loc) in std::mem::take(&mut self.pending) {
            names.push(name.clone());
            self.symbols.insert(name, SymInfo { addr, loc });
        }
        names
    }

    /// Record a data declaration (only in data segments: `.word` in `.text`
    /// is code).
    fn data_item(&mut self, s: &Stmt, addr: u64, kind: DataKind, size: u64, labels: Vec<String>) {
        if self.seg.is_code() {
            return;
        }
        let size = size.min(u32::MAX as u64) as u32;
        self.data_items.push(DataItem { addr: addr as u32, kind, size, labels, loc: s.loc });
    }

    /// Check that `size` bytes fit at the current location; reports once per segment.
    fn fits(&mut self, s: &Stmt, size: u64) -> bool {
        let end = self.counter() + size;
        let limit = self.seg.range().1;
        if end <= limit {
            return true;
        }
        let i = self.seg.index();
        if !self.segment_full[i] {
            self.segment_full[i] = true;
            let msg = format!(
                "this does not fit in the {} segment (it would end past 0x{:08x})",
                self.seg.directive(),
                limit - 1
            );
            let col = s.head.as_ref().map(|h| h.col);
            self.err(s, AsmError { msg, col });
        }
        false
    }

    fn is_dollar_label(&self) -> impl Fn(&str) -> bool + '_ {
        |name: &str| self.dollar_labels.contains(name)
    }

    // ---------------------------------------------------------------- pass 1

    fn pass1(&mut self, idx: usize, s: &Stmt) {
        for l in &s.labels {
            // (When the rest of the line is the directive's operands, the
            // preprocessor already reported this and made it the head.)
            if l.text.starts_with('.') && is_any_directive(&l.text) {
                // `.data:` - a directive written like a label.
                let msg = format!("'{}' is a directive, not a label - remove the ':' after it", l.text);
                self.err(s, AsmError::new(msg, l.col));
                // Still switch segments, so the lines below don't report
                // "put data after a '.data' directive" as well.
                if let Some(seg) = Seg::from_directive(&l.lower()) {
                    self.enter_segment(seg);
                }
                continue;
            }
            self.define_label(l, s);
        }
        let Some(head) = &s.head else { return };
        if !head.is_ident() || head.register().is_some() {
            let what = if head.register().is_some() { "register " } else { "" };
            let msg = format!(
                "expected an instruction or directive at the start of the statement, but found {what}'{}'",
                head.text
            );
            return self.err(s, AsmError::new(msg, head.col));
        }
        if head.text.starts_with('.') {
            self.directive(idx, s, head);
        } else {
            self.instruction(idx, s, head);
        }
    }

    fn define_label(&mut self, t: &Token, s: &Stmt) {
        let name = &t.text;
        // Like MARS, a label may be named after an instruction (`b:`, `B:`,
        // `abs:`): the ':' makes the definition unambiguous, and operands
        // refer to it by name (`lw $t0, B($t1)`, `jal abs`).
        let problem = if t.register().is_some() {
            Some(format!("'{name}' is a register name and can't be used as a label"))
        } else if name.starts_with('.') && is_any_directive(name) {
            Some(format!("'{name}' is a directive and can't be used as a label"))
        } else if self.pre.eqv_names.contains(name) {
            Some(format!("'{name}' is already defined with '.eqv' and can't also be a label"))
        } else {
            self.defined.get(name).map(|prev| format!("label '{name}' is already defined{}", where_(prev, s.loc)))
        };
        if let Some(msg) = problem {
            return self.err(s, AsmError::new(msg, t.col));
        }
        self.defined.insert(name.clone(), s.loc);
        self.pending.push((name.clone(), s.loc));
    }

    fn operands<'t>(&mut self, s: &'t Stmt) -> Option<Vec<&'t [Token]>> {
        match split_operands(&s.rest) {
            Ok(v) => Some(v),
            Err(e) => {
                self.err(s, e);
                None
            }
        }
    }

    fn instruction(&mut self, idx: usize, s: &Stmt, head: &Token) {
        let addr = self.counter();
        self.bind(addr);
        let mnemonic = head.lower();
        // An unknown word gets the same advice in every segment (`word 1`
        // in .data is a missing '.', not misplaced code).
        if !is_mnemonic(&mnemonic) {
            return self.unknown_instruction(s, head);
        }
        if !self.seg.is_code() {
            let msg =
                format!("instructions can't go in the {} segment - add '.text' before your code", self.seg.directive());
            return self.err(s, AsmError::new(msg, head.col));
        }
        let Some(raw) = self.operands(s) else { return };
        let mut ops = Vec::with_capacity(raw.len());
        for (i, toks) in raw.iter().enumerate() {
            let parsed = if i == 1 && (mnemonic == "li.s" || mnemonic == "li.d") {
                parse_float(toks, &self.is_dollar_label()).map(|v| Opnd::Float {
                    v,
                    col: toks[0].col,
                    text: join_tokens(toks),
                })
            } else {
                parse_operand(toks, &self.is_dollar_label())
            };
            match parsed {
                Ok(o) => ops.push(o),
                Err(e) => return self.err(s, e),
            }
        }
        let mut resolve = |e: &Expr| -> Result<Val, AsmError> {
            if e.has_label { Ok(Val { v: 0, label: true, known: false }) } else { e.eval_const().map(Val::constant) }
        };
        let mut ex = Expander::new(self.opts.allow_pseudo, self.opts.delay_slots, &mut resolve);
        let words = match ex.expand(&mnemonic, &ops) {
            Ok(Some(gens)) => gens.len(),
            Ok(None) => return self.unknown_instruction(s, head),
            Err(mut e) => {
                e.col = e.col.or(Some(head.col));
                return self.err(s, e);
            }
        };
        if !self.check_total(s, head, 4 * words as u64) {
            return;
        }
        if mnemonic == "syscall"
            && let [Opnd::Imm(e)] = ops.as_slice()
            && let Ok(code) = e.eval_const()
            && code != 0
        {
            // `syscall 10`: students expect the number to pick the service.
            let msg = format!(
                "the code operand of 'syscall' does not choose the service (the simulator ignores it): put the \
                 service number in $v0 first, e.g. 'li $v0, {code}' followed by 'syscall'"
            );
            self.diags.push(Diagnostic::warning(s.loc, msg).at_column(e.col));
        }
        self.placed.push(Placed {
            stmt: idx,
            pad_from: addr as u32,
            addr: addr as u32,
            item: Item::Instr { mnemonic, ops, words },
        });
        self.set_counter(addr + 4 * words as u64);
    }

    fn unknown_instruction(&mut self, s: &Stmt, head: &Token) {
        let name = &head.text;
        if self.pre.macro_names.contains(name) {
            let msg =
                format!("macro '{name}' is used before it is defined (move the '.macro' definition above this line)");
            return self.err(s, AsmError::new(msg, head.col));
        }
        // `word 1, 2` / `asciiz "x"` / `data`: a directive without its dot.
        let dotted = format!(".{}", name.to_ascii_lowercase());
        if directive_names().contains(&canonical_directive(&dotted)) {
            let msg = format!(
                "unknown instruction '{name}' - did you mean the directive '{dotted}'? (directives start with '.')"
            );
            return self.err(s, AsmError::new(msg, head.col));
        }
        // `my label: .word 1`: a label written with a space.
        if let [next, colon, ..] = s.rest.as_slice()
            && next.is_ident()
            && next.register().is_none()
            && colon.kind == TokKind::Colon
        {
            let msg = format!(
                "unknown instruction '{name}' - labels can't contain spaces: write '{name}_{}:' (or '{name}{}:')",
                next.text, next.text
            );
            return self.err(s, AsmError::new(msg, head.col));
        }
        if let Some(msg) = foreign_instruction_hint(name, &s.rest) {
            return self.err(s, AsmError::new(msg, head.col));
        }
        // Suggest only instructions that accept operands like the ones
        // written (`shl $t0, $t0, 2` is not `sh`, `lw.s $f0, 0($t0)` is
        // `l.s`, not `li.s`). Without operands the word is more likely a
        // label missing its ':' than a misspelt instruction that needs
        // operands, so only operand-less instructions qualify then.
        let no_operands = s.rest.is_empty();
        let written: Option<Vec<Option<K>>> = split_operands(&s.rest)
            .ok()
            .map(|ops| ops.iter().map(|t| parse_operand(t, &self.is_dollar_label()).ok().map(|o| o.kind())).collect());
        let accepts = |forms: &[Vec<K>]| {
            forms.iter().any(|f| match &written {
                Some(kinds) => f.len() == kinds.len() && f.iter().zip(kinds).all(|(k, w)| w.is_none_or(|w| w == *k)),
                None => !no_operands || f.is_empty(),
            })
        };
        let candidates = mnemonic_forms()
            .iter()
            .filter(|(_, forms)| accepts(forms))
            .map(|(mn, _)| *mn)
            .chain(self.pre.macro_names.iter().map(String::as_str));
        let limit = if no_operands || name.chars().count() <= 3 { 1 } else { 2 };
        let msg = match suggest_within(name, candidates, limit) {
            Some(best) => format!("unknown instruction '{name}' - did you mean '{best}'?"),
            None if s.rest.is_empty() => {
                format!("unknown instruction '{name}' (if '{name}' is meant to be a label, add a ':' after it)")
            }
            None => format!("unknown instruction '{name}'"),
        };
        self.err(s, AsmError::new(msg, head.col));
    }

    fn directive(&mut self, idx: usize, s: &Stmt, head: &Token) {
        let lower = head.lower();
        let name = canonical_directive(&lower);
        match name {
            ".text" => self.switch_segment(s, head, Seg::Text),
            ".data" => self.switch_segment(s, head, Seg::Data),
            ".ktext" => self.switch_segment(s, head, Seg::KText),
            ".kdata" => self.switch_segment(s, head, Seg::KData),
            ".word" => self.int_data(idx, s, head, Unit::Word),
            ".half" => self.int_data(idx, s, head, Unit::Half),
            ".byte" => self.int_data(idx, s, head, Unit::Byte),
            ".float" | ".double" => self.float_data(idx, s, head, name == ".double"),
            ".ascii" | ".asciiz" => self.string_data(idx, s, head, name == ".asciiz"),
            ".space" => self.space(s, head),
            ".align" => self.align(idx, s, head),
            ".globl" | ".global" => self.globl(s, head),
            ".extern" => self.extern_symbol(s, head),
            // Handled by the preprocessor; nothing left to do here.
            ".set" | ".eqv" | ".macro" | ".end_macro" | ".include" => {}
            n if IGNORED_DIRECTIVES.contains(&n) => {
                let d = Diagnostic::warning(s.loc, format!("'{}' is not supported and was ignored", head.text))
                    .at_column(head.col);
                self.diags.push(d);
            }
            _ => {
                // '.asciiz' wins ties: suggesting '.ascii' (no terminating
                // zero byte) for a misspelt '.asciiz' would silently change
                // what the program does.
                let candidates = std::iter::once(".asciiz").chain(directive_names().iter().copied());
                let msg = match (foreign_directive_hint(name), suggest(name, candidates)) {
                    (Some(advice), _) => format!("unknown directive '{}' - {advice}", head.text),
                    (None, Some(best)) => format!("unknown directive '{}' - did you mean '{best}'?", head.text),
                    (None, None) => format!("unknown directive '{}'", head.text),
                };
                self.err(s, AsmError::new(msg, head.col));
            }
        }
    }

    /// Evaluate a directive argument that must be a label-free constant.
    fn const_arg(&self, toks: &[Token], what: &str) -> Result<i64, AsmError> {
        let e = parse_expr(toks, &self.is_dollar_label())?;
        if e.has_label {
            return Err(AsmError::new(format!("{what} must be a constant (labels are not allowed here)"), e.col));
        }
        e.eval_const()
    }

    /// The single operand of a directive, if present.
    fn single_arg<'t>(&self, s: &'t Stmt, head: &Token) -> Result<Option<&'t [Token]>, AsmError> {
        let ops = split_operands(&s.rest)?;
        match ops.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(one)),
            [_, extra, ..] => Err(AsmError::new(format!("'{}' takes one value", head.text), extra[0].col)),
        }
    }

    /// Bind pending labels here, then continue in `seg` where it left off.
    fn enter_segment(&mut self, seg: Seg) {
        let here = self.counter();
        self.bind(here);
        self.seg = seg;
        self.auto_align = true;
    }

    fn switch_segment(&mut self, s: &Stmt, head: &Token, seg: Seg) {
        self.enter_segment(seg);
        let arg = match self.single_arg(s, head) {
            Ok(a) => a,
            Err(e) => return self.err(s, e),
        };
        let Some(arg) = arg else { return };
        let addr = match self.const_arg(arg, "the segment address") {
            Ok(v) => v,
            Err(e) => return self.err(s, e),
        };
        let (lo, hi) = seg.range();
        if addr < lo as i64 || addr >= hi as i64 {
            let msg = format!(
                "{} address 0x{:08x} is outside the {} segment (0x{lo:08x} to 0x{:08x})",
                seg.directive(),
                addr as u32,
                seg.directive(),
                hi - 1
            );
            return self.err(s, AsmError::new(msg, arg[0].col));
        }
        if seg.is_code() && addr % 4 != 0 {
            let msg = format!("{} address 0x{addr:08x} must be a multiple of 4", seg.directive());
            return self.err(s, AsmError::new(msg, arg[0].col));
        }
        self.set_counter(addr as u64);
    }

    /// Align for a data directive (if automatic alignment is on) and bind labels.
    /// Returns (padding start, aligned address, names of the labels bound).
    fn align_and_bind(&mut self, align: u64) -> (u64, u64, Vec<String>) {
        let from = self.counter();
        let addr = if self.auto_align { align_up(from, align) } else { from };
        self.set_counter(addr);
        let labels = self.bind(addr);
        (from, addr, labels)
    }

    fn not_in_code(&mut self, s: &Stmt, head: &Token) -> bool {
        if !self.seg.is_code() {
            return true;
        }
        let here = self.counter();
        self.bind(here);
        let msg = format!(
            "'{}' can't be used in the {} segment (only instructions and .word) - put data after a '.data' directive",
            head.text,
            self.seg.directive()
        );
        self.err(s, AsmError::new(msg, head.col));
        false
    }

    /// Parse `value` or `value:count` items.
    fn repeated<'t>(&mut self, s: &'t Stmt, head: &Token) -> Option<Vec<(&'t [Token], u64)>> {
        let ops = self.operands(s)?;
        if ops.is_empty() {
            self.err(s, AsmError::new(format!("'{}' needs at least one value", head.text), head.col));
            return None;
        }
        let mut out = Vec::with_capacity(ops.len());
        for toks in ops {
            let colon = toks.iter().position(|t| t.kind == TokKind::Colon);
            let Some(c) = colon else {
                out.push((toks, 1));
                continue;
            };
            let (value, count) = (&toks[..c], &toks[c + 1..]);
            if value.is_empty() || count.is_empty() {
                self.err(s, AsmError::new("expected 'value:count', e.g. '0:10' for ten zeros", toks[c].col));
                return None;
            }
            match self.const_arg(count, "the repeat count") {
                Ok(n) if n >= 1 => out.push((value, n as u64)),
                Ok(n) => {
                    self.err(s, AsmError::new(format!("repeat count {n} must be at least 1"), count[0].col));
                    return None;
                }
                Err(e) => {
                    self.err(s, e);
                    return None;
                }
            }
        }
        Some(out)
    }

    /// Check that a directive's output fits the program-wide budget and the
    /// current segment.
    fn check_total(&mut self, s: &Stmt, head: &Token, total: u64) -> bool {
        self.reserve(s, head, total) && self.fits(s, total)
    }

    /// Charge `bytes` of generated output (code or initialised data, by the
    /// current segment) against the program-wide limit; reports once per kind.
    fn reserve(&mut self, s: &Stmt, head: &Token, bytes: u64) -> bool {
        let code = self.seg.is_code();
        let (used, limit, what) =
            if code { (self.code_bytes, MAX_CODE_BYTES, "code") } else { (self.data_bytes, MAX_DATA_BYTES, "data") };
        let new = used.saturating_add(bytes);
        if new > limit {
            let reported = if code { &mut self.code_limit_reported } else { &mut self.data_limit_reported };
            if !std::mem::replace(reported, true) {
                let hint = if code { "" } else { " (use .space for large empty areas)" };
                let msg = format!(
                    "'{}' would make the program contain {new} bytes of {what}; the limit is {} MiB for the whole \
                     program{hint}",
                    head.text,
                    limit >> 20
                );
                self.err(s, AsmError::new(msg, head.col));
            }
            return false;
        }
        if code {
            self.code_bytes = new;
        } else {
            self.data_bytes = new;
        }
        true
    }

    fn int_data(&mut self, idx: usize, s: &Stmt, head: &Token, unit: Unit) {
        let in_code = self.seg.is_code();
        if in_code && unit != Unit::Word {
            self.not_in_code(s, head);
            return;
        }
        let (from, addr, labels) = self.align_and_bind(unit.size());
        let Some(items) = self.repeated(s, head) else { return };
        let mut values = Vec::with_capacity(items.len());
        let mut count = 0u64;
        for (toks, n) in items {
            let parsed = parse_expr(toks, &self.is_dollar_label());
            let e = match parsed {
                Ok(e) => e,
                Err(e) => return self.err(s, e),
            };
            if e.has_label {
                values.push((DataVal::Expr(e), n));
            } else {
                let v = match e.eval_const() {
                    Ok(v) => v,
                    Err(err) => return self.err(s, err),
                };
                if let Err(err) = check_unit(unit, v, &e) {
                    return self.err(s, err);
                }
                values.push((DataVal::Const(v), n));
            }
            count = count.saturating_add(n);
        }
        let total = count.saturating_mul(unit.size());
        if !self.check_total(s, head, total) {
            return;
        }
        let item = if in_code { Item::TextWords(values) } else { Item::Ints(unit, values) };
        self.placed.push(Placed { stmt: idx, pad_from: from as u32, addr: addr as u32, item });
        self.data_item(s, addr, unit.kind(), total, labels);
        self.set_counter(addr + total);
    }

    fn float_data(&mut self, idx: usize, s: &Stmt, head: &Token, double: bool) {
        if !self.not_in_code(s, head) {
            return;
        }
        let size = if double { 8 } else { 4 };
        let (from, addr, labels) = self.align_and_bind(size);
        let Some(items) = self.repeated(s, head) else { return };
        let total = items.iter().fold(0u64, |acc, (_, n)| acc.saturating_add(n.saturating_mul(size)));
        if !self.check_total(s, head, total) {
            return;
        }
        let mut bytes = Vec::with_capacity(total as usize);
        for (toks, n) in items {
            let parsed = parse_float(toks, &self.is_dollar_label());
            let v = match parsed {
                Ok(v) => v,
                Err(e) => return self.err(s, e),
            };
            let text = join_tokens(toks);
            let one: Vec<u8> = if double {
                match to_f64(v, &text, toks[0].col) {
                    Ok(d) => d.to_le_bytes().to_vec(),
                    Err(e) => return self.err(s, e),
                }
            } else {
                match to_f32(v, &text, toks[0].col) {
                    Ok(f) => f.to_le_bytes().to_vec(),
                    Err(e) => return self.err(s, e),
                }
            };
            for _ in 0..n {
                bytes.extend_from_slice(&one);
            }
        }
        self.placed.push(Placed { stmt: idx, pad_from: from as u32, addr: addr as u32, item: Item::Bytes(bytes) });
        let kind = if double { DataKind::Double } else { DataKind::Float };
        self.data_item(s, addr, kind, total, labels);
        self.set_counter(addr + total);
    }

    fn string_data(&mut self, idx: usize, s: &Stmt, head: &Token, nul: bool) {
        if !self.not_in_code(s, head) {
            return;
        }
        let addr = self.counter();
        let labels = self.bind(addr);
        let Some(ops) = self.operands(s) else { return };
        if ops.is_empty() {
            let msg = format!("'{}' needs a string in double quotes, e.g. {} \"Hello\"", head.text, head.text);
            return self.err(s, AsmError::new(msg, head.col));
        }
        let mut bytes = Vec::new();
        for toks in ops {
            match toks {
                [Token { kind: TokKind::Str(b), .. }] => {
                    bytes.extend_from_slice(b);
                    if nul {
                        bytes.push(0);
                    }
                }
                _ => {
                    let msg =
                        format!("'{}' expects strings in double quotes, but found '{}'", head.text, join_tokens(toks));
                    return self.err(s, AsmError::new(msg, toks[0].col));
                }
            }
        }
        if !self.check_total(s, head, bytes.len() as u64) {
            return;
        }
        let len = bytes.len() as u64;
        self.placed.push(Placed { stmt: idx, pad_from: addr as u32, addr: addr as u32, item: Item::Bytes(bytes) });
        let kind = if nul { DataKind::Asciiz } else { DataKind::Ascii };
        self.data_item(s, addr, kind, len, labels);
        self.set_counter(addr + len);
    }

    fn space(&mut self, s: &Stmt, head: &Token) {
        if !self.not_in_code(s, head) {
            return;
        }
        let addr = self.counter();
        let labels = self.bind(addr);
        let n = match self.single_arg(s, head) {
            Ok(Some(arg)) => match self.const_arg(arg, "the size of '.space'") {
                Ok(n) if n >= 0 => n as u64,
                Ok(n) => return self.err(s, AsmError::new(format!("'.space' size {n} can't be negative"), arg[0].col)),
                Err(e) => return self.err(s, e),
            },
            Ok(None) => {
                let msg = "'.space' needs a size in bytes, e.g. '.space 40' for room for ten words";
                return self.err(s, AsmError::new(msg, head.col));
            }
            Err(e) => return self.err(s, e),
        };
        if self.fits(s, n) {
            self.data_item(s, addr, DataKind::Space, n, labels);
            self.set_counter(addr + n);
        }
    }

    fn align(&mut self, idx: usize, s: &Stmt, head: &Token) {
        let n = match self.single_arg(s, head) {
            Ok(Some(arg)) => match self.const_arg(arg, "the '.align' amount") {
                Ok(n) if (0..=3).contains(&n) => n,
                Ok(n) => {
                    let msg = format!("'.align {n}' is not supported: use 0, 1, 2 or 3 (aligns to 2^n bytes)");
                    return self.err(s, AsmError::new(msg, arg[0].col));
                }
                Err(e) => return self.err(s, e),
            },
            Ok(None) => {
                let msg = "'.align' needs an amount: '.align 2' aligns to a multiple of 4 bytes";
                return self.err(s, AsmError::new(msg, head.col));
            }
            Err(e) => return self.err(s, e),
        };
        if n == 0 {
            self.auto_align = false;
            return;
        }
        let from = self.counter();
        let to = align_up(from, 1 << n);
        if to == from || !self.fits(s, to - from) {
            return;
        }
        let item = if self.seg.is_code() {
            Item::TextPad(((to - from) / 4) as usize)
        } else {
            Item::Bytes(vec![0; (to - from) as usize])
        };
        self.placed.push(Placed { stmt: idx, pad_from: from as u32, addr: from as u32, item });
        self.set_counter(to);
    }

    fn globl(&mut self, s: &Stmt, head: &Token) {
        let Some(ops) = self.operands(s) else { return };
        if ops.is_empty() {
            let msg = format!("'{}' needs a label name, e.g. '{} main'", head.text, head.text);
            return self.err(s, AsmError::new(msg, head.col));
        }
        for toks in ops {
            match toks {
                [t] if t.is_ident() && t.register().is_none() => self.globals.push((t.text.clone(), s.loc, t.col)),
                _ => {
                    let msg = format!("'{}' expects label names, but found '{}'", head.text, join_tokens(toks));
                    return self.err(s, AsmError::new(msg, toks[0].col));
                }
            }
        }
    }

    /// `.extern name size`: reserve `size` bytes in the `.extern` area.
    fn extern_symbol(&mut self, s: &Stmt, head: &Token) {
        let Some(ops) = self.operands(s) else { return };
        let usage = "usage: '.extern name size', e.g. '.extern buffer 64'";
        let [name_toks, size_toks] = ops.as_slice() else {
            return self.err(s, AsmError::new(format!("'.extern' needs a name and a size ({usage})"), head.col));
        };
        let [name] = name_toks else {
            return self.err(s, AsmError::new(format!("'.extern' needs a symbol name ({usage})"), name_toks[0].col));
        };
        if !name.is_ident() || name.text.starts_with('.') && is_any_directive(&name.text) {
            return self
                .err(s, AsmError::new(format!("'{}' is not a valid symbol name ({usage})", name.text), name.col));
        }
        let size = match self.const_arg(size_toks, "the '.extern' size") {
            Ok(n) if n >= 1 => n as u64,
            Ok(n) => {
                return self.err(s, AsmError::new(format!("'.extern' size {n} must be at least 1"), size_toks[0].col));
            }
            Err(e) => return self.err(s, e),
        };
        // Validate the name like a label (this also reports duplicates).
        let before = self.pending.len();
        let errors_before = self.diags.len();
        self.define_label(name, s);
        if self.diags.len() != errors_before {
            return;
        }
        self.pending.truncate(before);
        let addr = align_up(self.extern_counter, 4);
        if addr + size > EXTERN_BASE as u64 + EXTERN_SIZE {
            let msg = format!(
                "the .extern area (0x{EXTERN_BASE:08x} to 0x{:08x}) is full",
                EXTERN_BASE as u64 + EXTERN_SIZE - 1
            );
            return self.err(s, AsmError::new(msg, name.col));
        }
        self.symbols.insert(name.text.clone(), SymInfo { addr: addr as u32, loc: s.loc });
        self.globals.push((name.text.clone(), s.loc, name.col));
        self.extern_counter = addr + size;
        // `.extern` declares data wherever it appears (even in `.text`).
        let size = size.min(u32::MAX as u64) as u32;
        let item =
            DataItem { addr: addr as u32, kind: DataKind::Extern, size, labels: vec![name.text.clone()], loc: s.loc };
        self.data_items.push(item);
    }

    // ---------------------------------------------------------------- pass 2

    fn lookup(&self, name: &str, col: u32) -> Result<i64, AsmError> {
        if let Some(sym) = self.symbols.get(name) {
            return Ok(sym.addr as i64);
        }
        let mut msg = format!("label '{name}' is not defined");
        let reg = format!("${name}");
        if crate::isa::registers::parse_gpr(&reg).is_some() || crate::isa::registers::parse_fpr(&reg).is_some() {
            msg.push_str(&format!(" - did you mean the register '{reg}'?"));
        } else if let Some(best) = suggest(name, self.symbols.keys().map(String::as_str)) {
            msg.push_str(&format!(" - did you mean '{best}'?"));
        }
        Err(AsmError::new(msg, col))
    }

    fn eval(&self, e: &Expr) -> Result<i64, AsmError> {
        e.eval(&mut |name, col| self.lookup(name, col))
    }

    fn pass2(mut self) -> Output {
        let mut text: Vec<TextEntry> = Vec::new();
        let mut data = DataBuilder::default();
        let placed = std::mem::take(&mut self.placed);
        for p in &placed {
            let s = &self.pre.stmts[p.stmt];
            match &p.item {
                Item::Instr { mnemonic, ops, words } => {
                    let source = statement_text(s);
                    let mut resolve = |e: &Expr| -> Result<Val, AsmError> {
                        self.eval(e).map(|v| Val { v, label: e.has_label, known: true })
                    };
                    let mut ex = Expander::new(self.opts.allow_pseudo, self.opts.delay_slots, &mut resolve);
                    let gens = match ex.expand(mnemonic, ops) {
                        Ok(Some(g)) => g,
                        Ok(None) => continue,
                        Err(e) => {
                            self.err(s, e);
                            continue;
                        }
                    };
                    if gens.len() != *words {
                        let msg = format!("internal assembler error: '{mnemonic}' changed size between passes");
                        self.err(s, AsmError::nocol(msg));
                        continue;
                    }
                    let len = gens.len().min(u8::MAX as usize) as u8;
                    let mut entries = Vec::with_capacity(gens.len());
                    let mut failed = false;
                    for (k, g) in gens.iter().enumerate() {
                        let addr = p.addr.wrapping_add(4 * k as u32);
                        match g.encode(addr) {
                            Ok(word) => entries.push(TextEntry {
                                addr,
                                word,
                                loc: s.loc,
                                source: source.clone(),
                                expansion_index: k.min(u8::MAX as usize) as u8,
                                expansion_len: len,
                            }),
                            Err(e) => {
                                self.err(s, e);
                                failed = true;
                                break;
                            }
                        }
                    }
                    if !failed {
                        text.extend(entries);
                    }
                }
                Item::TextWords(values) => {
                    let source = statement_text(s);
                    let mut addr = p.addr;
                    for (val, n) in values {
                        let v = match self.data_value(s, val, Unit::Word) {
                            Some(v) => v,
                            None => break,
                        };
                        for _ in 0..*n {
                            text.push(TextEntry {
                                addr,
                                word: v as u32,
                                loc: s.loc,
                                source: source.clone(),
                                expansion_index: 0,
                                expansion_len: 1,
                            });
                            addr = addr.wrapping_add(4);
                        }
                    }
                }
                Item::TextPad(words) => {
                    let source = statement_text(s);
                    for k in 0..*words {
                        text.push(TextEntry {
                            addr: p.addr.wrapping_add(4 * k as u32),
                            word: 0,
                            loc: s.loc,
                            source: source.clone(),
                            expansion_index: 0,
                            expansion_len: 1,
                        });
                    }
                }
                Item::Ints(unit, values) => {
                    let mut bytes = Vec::new();
                    for (val, n) in values {
                        let Some(v) = self.data_value(s, val, *unit) else { break };
                        let le = (v as u32).to_le_bytes();
                        for _ in 0..*n {
                            bytes.extend_from_slice(&le[..unit.size() as usize]);
                        }
                    }
                    data.write_padded(p.pad_from, p.addr, &bytes);
                }
                Item::Bytes(bytes) => data.write_padded(p.pad_from, p.addr, bytes),
            }
        }

        // Overlapping code (e.g. two `.text` sections at the same address).
        text.sort_by_key(|e| e.addr);
        let mut reported = HashSet::new();
        for w in text.windows(2) {
            if w[0].addr == w[1].addr && reported.insert(w[1].loc) {
                let msg = format!(
                    "code at 0x{:08x} overlaps code from line {} that was already placed at that address",
                    w[1].addr, w[0].loc.line
                );
                self.diags.push(Diagnostic::error(w[1].loc, msg));
            }
        }

        let mut global_names = HashSet::new();
        for (name, loc, col) in std::mem::take(&mut self.globals) {
            if self.symbols.contains_key(&name) {
                global_names.insert(name);
            } else {
                let msg = format!("'.globl {name}': the label '{name}' is never defined");
                self.diags.push(Diagnostic::warning(loc, msg).at_column(col));
            }
        }
        let mut symbols: Vec<Symbol> = self
            .symbols
            .iter()
            .map(|(name, info)| Symbol {
                name: name.clone(),
                addr: info.addr,
                global: global_names.contains(name),
                loc: info.loc,
            })
            .collect();
        symbols.sort_by(|a, b| a.addr.cmp(&b.addr).then_with(|| a.name.cmp(&b.name)));
        let mut data_items = std::mem::take(&mut self.data_items);
        // Stable: declarations at the same address (`.space 0`) keep their order.
        data_items.sort_by_key(|d| d.addr);
        Output { text, data: data.chunks, symbols, data_items }
    }

    /// Evaluate and range-check a data value in pass 2.
    fn data_value(&mut self, s: &Stmt, val: &DataVal, unit: Unit) -> Option<i64> {
        match val {
            DataVal::Const(v) => Some(*v),
            DataVal::Expr(e) => match self.eval(e).and_then(|v| check_unit(unit, v, e).map(|_| v)) {
                Ok(v) => Some(v),
                Err(err) => {
                    self.err(s, err);
                    None
                }
            },
        }
    }
}

/// A mnemonic with the operand kinds of each of its forms.
type MnemonicForms = (&'static str, Vec<Vec<K>>);

/// Every instruction mnemonic with the operand kinds of each of its forms,
/// for "did you mean" suggestions. The instructions beginners use most come
/// first so they win ties ("addd" suggests "add", not "addu"; "bqe" "beq").
fn mnemonic_forms() -> &'static [MnemonicForms] {
    const COMMON: &[&str] = &[
        "add", "addi", "addu", "addiu", "sub", "subu", "li", "la", "move", "lw", "sw", "lb", "sb", "lbu", "lh", "sh",
        "beq", "bne", "blt", "bgt", "ble", "bge", "beqz", "bnez", "b", "j", "jal", "jr", "syscall", "mul", "div",
        "rem", "and", "or", "xor", "not", "nor", "andi", "ori", "sll", "srl", "sra", "slt", "slti", "lui", "nop",
        "mfhi", "mflo", "mult",
    ];
    static FORMS: std::sync::OnceLock<Vec<MnemonicForms>> = std::sync::OnceLock::new();
    FORMS.get_or_init(|| {
        COMMON
            .iter()
            .copied()
            .chain(Op::all().map(|o| o.mnemonic()))
            .chain(pseudo_mnemonics().iter().copied())
            .map(|mn| (mn, forms_for(mn).into_iter().map(|f| f.kinds).collect()))
            .collect()
    })
}

/// The full message for a word from other assembly languages or habits
/// (`exit`, `push`, `ret`, `inc`, `shl`, `jz`, ...) that MIPS spells
/// differently, so the student is not sent to an unrelated near miss such
/// as `ext`, `ush`, `sh` or `jr`.
fn foreign_instruction_hint(name: &str, rest: &[Token]) -> Option<String> {
    // Use the register the student wrote (`inc $t3`) in the advice.
    let reg = rest.first().filter(|t| t.register().is_some()).map_or("$t0", |t| t.text.as_str());
    // Words that are also plausible label names, written without operands.
    let label = if rest.is_empty() {
        format!("if '{name}' is meant to be a label, add a ':' after it; ")
    } else {
        String::new()
    };
    let compare = "MIPS has no compare instruction or flags: compare and branch in one step with 'beq', 'bne', \
                   'blt', 'ble', 'bgt' or 'bge', or set a register to 0 or 1 with 'slt'";
    let lower = name.to_ascii_lowercase();
    let advice = match lower.as_str() {
        "exit" | "halt" | "end" => format!("{label}to end the program use 'li $v0, 10' followed by 'syscall'"),
        "ret" => "to return from a function use 'jr $ra'".to_string(),
        "call" | "bl" => {
            "to call a function use 'jal label' (or 'jalr $t9' if its address is in a register)".to_string()
        }
        "push" => format!("MIPS has no push: use 'addi $sp, $sp, -4' followed by 'sw {reg}, 0($sp)'"),
        "pop" => format!("MIPS has no pop: use 'lw {reg}, 0($sp)' followed by 'addi $sp, $sp, 4'"),
        "inc" | "incr" => format!("to add 1 use 'addi {reg}, {reg}, 1'"),
        "dec" | "decr" => format!("to subtract 1 use 'addi {reg}, {reg}, -1'"),
        "mov" => "did you mean 'move'? (to load a constant use 'li')".to_string(),
        "jmp" => "did you mean 'j'? (to jump to an address held in a register use 'jr')".to_string(),
        "bra" | "br" => "to branch unconditionally use 'b label' (or 'j label')".to_string(),
        "cmp" => compare.to_string(),
        "test" => format!("{label}{compare}"),
        "jz" | "jnz" => {
            let b = if lower == "jz" { "beqz" } else { "bnez" };
            format!("MIPS has no flags: to branch on a register being zero use '{b} {reg}, label'")
        }
        "je" | "jne" | "jg" | "jgt" | "jl" | "jlt" | "jge" | "jle" => {
            let b = match lower.as_str() {
                "je" => "beq",
                "jne" => "bne",
                "jg" | "jgt" => "bgt",
                "jl" | "jlt" => "blt",
                "jge" => "bge",
                _ => "ble",
            };
            format!("MIPS has no flags: compare and branch in one step with '{b} $t0, $t1, label'")
        }
        "shl" | "sal" => format!(
            "to shift left use 'sll' (e.g. 'sll {reg}, {reg}, 2'), or 'sllv' for a shift amount held in a register"
        ),
        "shr" => format!(
            "to shift right use 'srl' (fills with zeros, e.g. 'srl {reg}, {reg}, 2') or 'sra' (keeps the sign); \
             'srlv'/'srav' take the amount from a register"
        ),
        "sar" => format!(
            "to shift right keeping the sign use 'sra' (e.g. 'sra {reg}, {reg}, 2'), or 'srav' for a shift amount \
             held in a register"
        ),
        "int" => "MIPS has no 'int': to call an operating-system service put the service number in $v0 and use \
                  'syscall'"
            .to_string(),
        "ldr" => "to load a word from memory use 'lw' (e.g. 'lw $t0, 0($t1)')".to_string(),
        "str" => "to store a word to memory use 'sw' (e.g. 'sw $t0, 0($t1)')".to_string(),
        "st" if !rest.is_empty() => "to store a word to memory use 'sw' (e.g. 'sw $t0, 0($t1)')".to_string(),
        "lea" => "to load an address use 'la' (e.g. 'la $t0, label')".to_string(),
        "sum" | "plus" if !rest.is_empty() => "to add use 'add' (e.g. 'add $t0, $t1, $t2')".to_string(),
        "mod" if !rest.is_empty() => {
            "to get a remainder use 'rem' (e.g. 'rem $t0, $t1, $t2'), or 'div' followed by 'mfhi'".to_string()
        }
        "print" => format!(
            "{label}to print, put a service number in $v0 and use 'syscall' (e.g. 'li $v0, 1' prints the integer \
             in $a0, 'li $v0, 4' the string at $a0)"
        ),
        "read" => format!(
            "{label}to read input, put a service number in $v0 and use 'syscall' (e.g. 'li $v0, 5' reads an \
             integer into $v0)"
        ),
        _ => return None,
    };
    Some(format!("unknown instruction '{name}' - {advice}"))
}

/// Advice for a directive from another assembler (`.int`, `.balign`, ...)
/// that this one spells differently (lowercase in, `None` if there is none).
fn foreign_directive_hint(lower: &str) -> Option<&'static str> {
    Some(match lower {
        ".string" => "did you mean '.asciiz'? (it stores the string followed by a zero byte)",
        ".int" | ".long" => "use '.word' for 32-bit integers",
        ".short" => "use '.half' for 16-bit integers",
        ".quad" | ".dword" | ".8byte" => {
            "MIPS32 has no 64-bit integer directive: use two '.word' values (low word first)"
        }
        ".balign" | ".p2align" => "use '.align n', which aligns to 2^n bytes ('.align 2' = a multiple of 4 bytes)",
        ".skip" | ".zero" | ".fill" => "use '.space n' to reserve n zero bytes",
        ".equ" | ".equiv" | ".define" => "use '.eqv NAME value' to define a constant",
        ".bss" | ".rodata" | ".rdata" | ".sdata" => "put variables after '.data' ('.space n' reserves n zero bytes)",
        _ => return None,
    })
}

/// " on line N" (or " on line N of file #k").
fn where_(prev: &SourceLoc, here: SourceLoc) -> String {
    if prev.file == here.file {
        format!(" on line {}", prev.line)
    } else {
        format!(" on line {} of another file", prev.line)
    }
}

fn check_unit(unit: Unit, v: i64, e: &Expr) -> Result<(), AsmError> {
    let (lo, hi, what) = unit.range();
    if v < lo || v > hi {
        let shown = if e.has_label { format!("'{}' (= 0x{:x})", e.text, v) } else { v.to_string() };
        return Err(AsmError::new(format!("value {shown} does not fit in {what}"), e.col));
    }
    Ok(())
}

/// The normalised statement text: mnemonic and operands separated by `", "`.
fn statement_text(s: &Stmt) -> String {
    let Some(head) = &s.head else { return String::new() };
    let mut out = head.text.clone();
    if let Ok(ops) = split_operands(&s.rest) {
        for (i, toks) in ops.iter().enumerate() {
            out.push_str(if i == 0 { " " } else { ", " });
            out.push_str(&join_tokens(toks));
        }
    }
    out
}

/// Collects data bytes into contiguous chunks.
#[derive(Default)]
struct DataBuilder {
    chunks: Vec<DataChunk>,
}

impl DataBuilder {
    fn write(&mut self, addr: u32, bytes: &[u8]) {
        if bytes.is_empty() {
            return;
        }
        if let Some(last) = self.chunks.last_mut()
            && last.addr as u64 + last.bytes.len() as u64 == addr as u64
        {
            last.bytes.extend_from_slice(bytes);
            return;
        }
        self.chunks.push(DataChunk { addr, bytes: bytes.to_vec() });
    }

    /// Write `bytes` at `addr`, zero-filling from `pad_from` first.
    fn write_padded(&mut self, pad_from: u32, addr: u32, bytes: &[u8]) {
        if pad_from < addr && !bytes.is_empty() {
            self.write(pad_from, &vec![0; (addr - pad_from) as usize]);
        }
        self.write(addr, bytes);
    }
}
