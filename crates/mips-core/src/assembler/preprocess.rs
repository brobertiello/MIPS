//! Source loading and token-level preprocessing.
//!
//! Turns the main source (plus `.include`d files) into a flat list of
//! [`Stmt`]s, handling everything that works on tokens rather than on
//! addresses:
//!
//! * `.include "file"` — inserts another file (nested, with cycle detection);
//! * `.eqv NAME text` — token substitution from the definition onwards;
//! * `.macro` / `.end_macro` — definitions (overloaded by parameter count)
//!   and expansions, with per-expansion renaming of labels defined in the
//!   body (`loop` → `loop_M3`).

use super::lexer::{TokKind, Token, lex_line, lex_line_wide_strings, string_literal_text};
use super::operands::split_operands;
use super::{AsmError, AsmOptions, IGNORED_DIRECTIVES, is_any_directive, is_directive_name, is_mnemonic};
use crate::program::{Diagnostic, SourceFile, SourceLoc};
use crate::syscalls::{TextEncoding, decode_text};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

/// Maximum nesting of macro expansions.
pub(crate) const MAX_MACRO_DEPTH: usize = 32;
/// Maximum number of lines all macro expansions together may produce (a
/// macro that calls itself twice would otherwise grow exponentially).
pub(crate) const MAX_EXPANDED_LINES: usize = 250_000;

/// One logical statement after preprocessing.
#[derive(Clone, Debug)]
pub(crate) struct Stmt {
    /// Source line (for macro expansions: the invocation line).
    pub loc: SourceLoc,
    /// Innermost macro this statement was expanded from.
    pub macro_name: Option<Rc<str>>,
    /// Label definitions (`name:`), as identifier tokens.
    pub labels: Vec<Token>,
    /// Mnemonic or directive.
    pub head: Option<Token>,
    /// Operand tokens (after `.eqv` and macro parameter substitution).
    pub rest: Vec<Token>,
}

impl Stmt {
    /// Turn an error about this statement into a diagnostic.
    pub fn diag(&self, e: AsmError) -> Diagnostic {
        let mut msg = e.msg;
        if let Some(m) = &self.macro_name {
            msg.push_str(&format!(" (in expansion of macro '{m}')"));
        }
        let d = Diagnostic::error(self.loc, msg);
        match e.col {
            Some(c) => d.at_column(c),
            None => d,
        }
    }
}

/// The result of preprocessing.
#[derive(Debug, Default)]
pub(crate) struct Preprocessed {
    pub files: Vec<SourceFile>,
    pub stmts: Vec<Stmt>,
    /// Every `.eqv` name defined.
    pub eqv_names: HashSet<String>,
    /// Every macro name defined anywhere (to explain use-before-definition).
    pub macro_names: HashSet<String>,
}

#[derive(Debug)]
struct MacroDef {
    name: String,
    /// Parameter names including the `%`.
    params: Vec<String>,
    body: Vec<(SourceLoc, Vec<Token>)>,
    /// Labels defined in the body (renamed per expansion).
    locals: HashSet<String>,
    loc: SourceLoc,
    /// Directory for `.include`s inside the body.
    dir: Option<PathBuf>,
}

#[derive(Debug)]
struct Eqv {
    tokens: Vec<Token>,
    loc: SourceLoc,
}

/// Where the line being processed comes from.
#[derive(Clone, Debug)]
struct Ctx {
    dir: Option<PathBuf>,
    macro_name: Option<Rc<str>>,
    depth: usize,
}

struct Pre<'a> {
    /// The main file's folder (`AsmOptions::base_dir`): included files are
    /// named relative to it.
    base_dir: Option<PathBuf>,
    files: Vec<SourceFile>,
    /// Canonical path → index in `files`.
    file_index: HashMap<PathBuf, u16>,
    /// Canonical paths of the files currently being read (cycle detection).
    include_stack: Vec<PathBuf>,
    eqvs: HashMap<String, Eqv>,
    macros: HashMap<String, Vec<Rc<MacroDef>>>,
    defining: Option<MacroDef>,
    expansions: u32,
    /// Body lines produced by macro expansions so far.
    expanded_lines: usize,
    /// The expansion limit was hit (reported once; no further expansion).
    expansion_overflow: bool,
    stmts: Vec<Stmt>,
    diags: &'a mut Vec<Diagnostic>,
}

/// Preprocess `source` (the main file). Errors are appended to `diags`.
pub(crate) fn preprocess(source: &str, opts: &AsmOptions, diags: &mut Vec<Diagnostic>) -> Preprocessed {
    let main_path = opts.base_dir.as_ref().map(|d| d.join(&opts.file_name));
    let mut pre = Pre {
        base_dir: opts.base_dir.clone(),
        files: vec![SourceFile { name: opts.file_name.clone(), path: main_path.clone() }],
        file_index: HashMap::new(),
        include_stack: Vec::new(),
        eqvs: HashMap::new(),
        macros: HashMap::new(),
        defining: None,
        expansions: 0,
        expanded_lines: 0,
        expansion_overflow: false,
        stmts: Vec::new(),
        diags,
    };
    if let Some(p) = &main_path {
        let canon = canonical(p);
        pre.file_index.insert(canon.clone(), 0);
        pre.include_stack.push(canon);
    }
    let ctx = Ctx { dir: opts.base_dir.clone(), macro_name: None, depth: 0 };
    pre.process_file(source, 0, &ctx);
    let eqv_names = pre.eqvs.keys().cloned().collect();
    let macro_names = pre.macros.keys().cloned().collect();
    Preprocessed { files: pre.files, stmts: pre.stmts, eqv_names, macro_names }
}

fn canonical(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// `path` lexically normalised: `.` dropped, `x/..` folded away.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir if matches!(out.components().next_back(), Some(Component::Normal(_))) => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// How an `.include`d file at `path` is named in messages: its path relative
/// to the main file's folder `base`, written with `/` as in `.include`
/// (`a/util.asm`, `../lib/io.asm`), so that two included files with the same
/// name in different folders can be told apart. A file on another drive is
/// named by its full path; without a base folder (a program that was never
/// saved) the path is relative to the current folder.
pub(crate) fn include_display_name(path: &Path, base: Option<&Path>) -> String {
    let absolute = |p: &Path| normalize(&std::path::absolute(p).unwrap_or_else(|_| p.to_path_buf()));
    let path = absolute(path);
    let base = absolute(base.unwrap_or(Path::new(".")));
    let mut p = path.components().peekable();
    let mut b = base.components().peekable();
    // A different drive or root: no relative path exists.
    if p.peek() != b.peek() {
        return path.display().to_string();
    }
    while let (Some(x), Some(y)) = (p.peek(), b.peek()) {
        if x != y {
            break;
        }
        p.next();
        b.next();
    }
    let mut parts: Vec<String> = b.map(|_| "..".to_string()).collect();
    parts.extend(p.map(|c| c.as_os_str().to_string_lossy().into_owned()));
    parts.join("/")
}

/// Number of leading `name:` pairs.
fn label_count(toks: &[Token]) -> usize {
    let mut n = 0;
    while toks.get(2 * n).is_some_and(|t| t.is_ident()) && toks.get(2 * n + 1).is_some_and(|t| t.kind == TokKind::Colon)
    {
        n += 1;
    }
    n
}

/// For a line that failed to lex at column `col`: if it is a directive that
/// is ignored anyway (GCC output such as `.type main, @function` or
/// `.section .x,"ax",@progbits`), its labels and directive name, so it gets
/// the usual "ignored" warning instead of a lexical error.
fn ignored_directive_prefix(line: &str, col: u32) -> Option<Vec<Token>> {
    let end = line.char_indices().nth(col.saturating_sub(1) as usize).map_or(line.len(), |(b, _)| b);
    let mut toks = lex_line(&line[..end]).ok()?;
    let n = 2 * label_count(&toks);
    let head = toks.get(n)?;
    if !head.is_ident() || !IGNORED_DIRECTIVES.contains(&head.lower().as_str()) {
        return None;
    }
    toks.truncate(n + 1);
    Some(toks)
}

/// An `.include` line whose file name has characters a string can't store
/// (above U+00FF): lexed so that the name can be taken from the literal's
/// text instead.
fn wide_include_line(line: &str) -> Option<Vec<Token>> {
    let toks = lex_line_wide_strings(line).ok()?;
    let n = 2 * label_count(&toks);
    head_is(&toks[n..], ".include").then_some(toks)
}

/// Source text that is really UTF-16 (saved as "Unicode" by Notepad, or by
/// PowerShell 5's `>`): read as UTF-8 it has a NUL next to every ASCII
/// character, or starts with a byte-order mark read the wrong way.
fn looks_like_utf16(text: &str) -> bool {
    text.contains('\0') || ["\u{fffe}", "\u{ff}\u{fe}", "\u{fe}\u{ff}"].iter().any(|bom| text.starts_with(bom))
}

fn head_is(toks: &[Token], directive: &str) -> bool {
    toks.first().is_some_and(|t| t.is_ident() && t.text.eq_ignore_ascii_case(directive))
}

/// `.globl: main`, `.word: 7`, `.end_macro:`: the last label of the line is
/// a directive name and the rest of the line is its operands (not another
/// statement). Returns the index of the ':' to drop.
fn directive_label_colon(toks: &[Token], nlabels: usize, is_macro: impl Fn(&str) -> bool) -> Option<usize> {
    let last = toks.get(2 * nlabels.checked_sub(1)?)?;
    if !last.text.starts_with('.') || !is_any_directive(&last.text) {
        return None;
    }
    // `.text: nop` - the line goes on with a statement of its own.
    let starts_statement = toks
        .get(2 * nlabels)
        .is_some_and(|t| t.is_ident() && (is_mnemonic(&t.text) || is_any_directive(&t.text) || is_macro(&t.text)));
    (!starts_statement).then_some(2 * nlabels - 1)
}

fn directive_label_error(toks: &[Token], colon: usize) -> AsmError {
    let d = &toks[colon - 1];
    AsmError::new(format!("'{}' is a directive, not a label - remove the ':' after it", d.text), d.col)
}

impl Pre<'_> {
    fn error(&mut self, loc: SourceLoc, ctx: &Ctx, e: AsmError) {
        let stmt = Stmt { loc, macro_name: ctx.macro_name.clone(), labels: vec![], head: None, rest: vec![] };
        self.diags.push(stmt.diag(e));
    }

    fn process_file(&mut self, text: &str, file: u16, ctx: &Ctx) {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        if looks_like_utf16(text) {
            // One clear message instead of an "unexpected character" per line.
            let e = AsmError::nocol("this file looks like UTF-16 text; save it as UTF-8 or ASCII");
            self.error(SourceLoc::new(file, 1), ctx, e);
            return;
        }
        for (n, line) in text.lines().enumerate() {
            let loc = SourceLoc::new(file, n as u32 + 1);
            match lex_line(line) {
                Ok(toks) => self.line(toks, loc, ctx),
                Err(e) => match ignored_directive_prefix(line, e.col).or_else(|| wide_include_line(line)) {
                    Some(toks) => self.line(toks, loc, ctx),
                    None => {
                        let e = AsmError::new(e.msg, e.col);
                        self.error(loc, ctx, e);
                    }
                },
            }
        }
        if self.defining.as_ref().is_some_and(|d| d.loc.file == file)
            && let Some(def) = self.defining.take()
        {
            let msg = format!("macro '{}' is missing its '.end_macro'", def.name);
            self.diags.push(Diagnostic::error(def.loc, msg));
        }
    }

    /// Process one line of tokens.
    fn line(&mut self, mut toks: Vec<Token>, loc: SourceLoc, ctx: &Ctx) {
        if toks.is_empty() {
            return;
        }
        let mut nlabels = label_count(&toks);
        let macros = &self.macros;
        if let Some(colon) = directive_label_colon(&toks, nlabels, |name| macros.contains_key(name)) {
            // Inside a macro definition only `.macro:`/`.end_macro:` matter
            // now; other lines are checked when the macro is expanded.
            let directive = toks[colon - 1].lower();
            if self.defining.is_none() || directive == ".end_macro" || directive == ".macro" {
                let e = directive_label_error(&toks, colon);
                self.error(loc, ctx, e);
                toks.remove(colon);
                nlabels -= 1;
            }
        }
        let body = &toks[2 * nlabels..];

        if let Some(def) = &mut self.defining {
            if head_is(body, ".end_macro") {
                if let Some(extra) = body.get(1) {
                    let e = AsmError::new(format!("unexpected '{}' after '.end_macro'", extra.text), extra.col);
                    self.error(loc, ctx, e);
                }
                self.finish_macro(ctx);
            } else if head_is(body, ".macro") {
                let name = def.name.clone();
                let e = AsmError::new(
                    format!("a macro can't be defined inside another macro (is '.end_macro' missing for '{name}'?)"),
                    body[0].col,
                );
                self.error(loc, ctx, e);
            } else {
                def.body.push((loc, toks));
            }
            return;
        }

        let labels: Vec<Token> = (0..nlabels).map(|i| toks[2 * i].clone()).collect();
        if head_is(body, ".macro") {
            self.emit_labels(labels, loc, ctx);
            self.begin_macro(body, loc, ctx);
            return;
        }
        if head_is(body, ".end_macro") {
            self.emit_labels(labels, loc, ctx);
            self.error(loc, ctx, AsmError::new("'.end_macro' without a matching '.macro'", body[0].col));
            return;
        }
        if head_is(body, ".eqv") {
            self.emit_labels(labels, loc, ctx);
            self.define_eqv(body, loc, ctx);
            return;
        }
        if head_is(body, ".include") {
            self.emit_labels(labels, loc, ctx);
            self.include(body, loc, ctx);
            return;
        }

        let body = self.substitute_eqvs(body);
        if let Some(head) = body.first()
            && head.is_ident()
            && self.macros.contains_key(&head.text)
        {
            self.emit_labels(labels, loc, ctx);
            self.invoke(&body, loc, ctx);
            return;
        }
        let mut it = body.into_iter();
        let head = it.next();
        self.stmts.push(Stmt { loc, macro_name: ctx.macro_name.clone(), labels, head, rest: it.collect() });
    }

    fn emit_labels(&mut self, labels: Vec<Token>, loc: SourceLoc, ctx: &Ctx) {
        if !labels.is_empty() {
            self.stmts.push(Stmt { loc, macro_name: ctx.macro_name.clone(), labels, head: None, rest: vec![] });
        }
    }

    fn substitute_eqvs(&self, toks: &[Token]) -> Vec<Token> {
        if self.eqvs.is_empty() {
            return toks.to_vec();
        }
        let mut out = Vec::with_capacity(toks.len());
        for t in toks {
            match self.eqvs.get(&t.text).filter(|_| t.is_ident()) {
                Some(eqv) => {
                    for (i, v) in eqv.tokens.iter().enumerate() {
                        let mut v = v.clone();
                        v.col = t.col;
                        if i == 0 {
                            v.space_before = t.space_before;
                        }
                        out.push(v);
                    }
                }
                None => out.push(t.clone()),
            }
        }
        out
    }

    fn define_eqv(&mut self, body: &[Token], loc: SourceLoc, ctx: &Ctx) {
        let Some(name) = body.get(1) else {
            let e = AsmError::new("'.eqv' needs a name and a value, e.g. '.eqv SIZE 10'", body[0].col);
            return self.error(loc, ctx, e);
        };
        let problem = if !name.is_ident() {
            Some(format!("'{}' is not a valid name for '.eqv'", name.text))
        } else if name.register().is_some() {
            Some(format!("'{}' is a register and can't be redefined with '.eqv'", name.text))
        } else if name.text.starts_with('$') {
            Some(format!("'{}' is not a valid '.eqv' name (names starting with '$' look like registers)", name.text))
        } else if is_mnemonic(&name.text) {
            Some(format!("'{}' is an instruction name and can't be used as an '.eqv' name", name.text))
        } else if name.text.starts_with('.') && is_directive_name(&name.lower()) {
            Some(format!("'{}' is a directive and can't be used as an '.eqv' name", name.text))
        } else {
            None
        };
        if let Some(msg) = problem {
            return self.error(loc, ctx, AsmError::new(msg, name.col));
        }
        if body.len() < 3 {
            let msg = format!("'.eqv {}' needs a value, e.g. '.eqv {} 10'", name.text, name.text);
            return self.error(loc, ctx, AsmError::new(msg, name.col));
        }
        if let Some(prev) = self.eqvs.get(&name.text) {
            let msg = format!("'{}' is already defined by '.eqv' on line {}", name.text, prev.loc.line);
            return self.error(loc, ctx, AsmError::new(msg, name.col));
        }
        let tokens = self.substitute_eqvs(&body[2..]);
        self.eqvs.insert(name.text.clone(), Eqv { tokens, loc });
    }

    fn include(&mut self, body: &[Token], loc: SourceLoc, ctx: &Ctx) {
        // The name comes from the literal's text: a file name may contain
        // characters a string's bytes can't hold.
        let name = match body {
            [_, t] if matches!(t.kind, TokKind::Str(_)) => string_literal_text(&t.text),
            _ => String::new(),
        };
        if name.is_empty() {
            let e = AsmError::new(
                "'.include' expects a file name in double quotes, e.g. .include \"macros.asm\"",
                body[0].col,
            );
            return self.error(loc, ctx, e);
        }
        let col = body[1].col;
        let rel = PathBuf::from(&name);
        let full = match (&ctx.dir, rel.is_absolute()) {
            (Some(dir), false) => dir.join(&rel),
            _ => rel,
        };
        let canon = canonical(&full);
        if self.include_stack.contains(&canon) {
            let msg = format!("circular '.include': '{name}' is already being included (a file can't include itself)");
            return self.error(loc, ctx, AsmError::new(msg, col));
        }
        let text = match std::fs::read(&full) {
            Ok(bytes) => {
                // Decoded as the front ends decode the main file: UTF-8 (a BOM
                // is dropped), or UTF-16 with a byte-order mark, converted.
                let decoded = decode_text(&bytes);
                if decoded.encoding != TextEncoding::Utf8 {
                    let msg = format!(
                        "'{name}' is saved as {}; it was converted (save it as UTF-8)",
                        decoded.encoding.describe()
                    );
                    self.diags.push(Diagnostic::warning(loc, msg).at_column(col));
                }
                // (UTF-16 without a byte-order mark gets its own error from
                // `process_file`.)
                if decoded.replaced && !looks_like_utf16(&decoded.text) {
                    let msg = format!(
                        "'{name}' is not valid {} text; unreadable bytes were replaced (save it as UTF-8)",
                        decoded.encoding.describe()
                    );
                    self.diags.push(Diagnostic::warning(loc, msg).at_column(col));
                }
                decoded.text
            }
            Err(err) => {
                let hint = if ctx.dir.is_none() && !full.is_absolute() {
                    " (save your program first so relative paths can be found)"
                } else {
                    ""
                };
                let msg = format!("cannot read included file '{}': {err}{hint}", full.display());
                return self.error(loc, ctx, AsmError::new(msg, col));
            }
        };
        let index = match self.file_index.get(&canon) {
            Some(&i) => i,
            None => {
                let Ok(i) = u16::try_from(self.files.len()) else {
                    return self.error(loc, ctx, AsmError::new("too many included files", col));
                };
                let display = include_display_name(&full, self.base_dir.as_deref());
                self.files.push(SourceFile { name: display, path: Some(full.clone()) });
                self.file_index.insert(canon.clone(), i);
                i
            }
        };
        self.include_stack.push(canon);
        let inner =
            Ctx { dir: full.parent().map(Path::to_path_buf), macro_name: ctx.macro_name.clone(), depth: ctx.depth };
        self.process_file(&text, index, &inner);
        self.include_stack.pop();
    }

    fn begin_macro(&mut self, body: &[Token], loc: SourceLoc, ctx: &Ctx) {
        let Some(name) = body.get(1).filter(|t| t.is_ident() && !t.text.starts_with('$')) else {
            let col = body.get(1).map_or(body[0].col, |t| t.col);
            let e = AsmError::new("expected a macro name after '.macro', e.g. '.macro print_int(%value)'", col);
            self.error(loc, ctx, e);
            // Still swallow the body so its lines are not assembled.
            self.defining = Some(MacroDef {
                name: String::from("?"),
                params: vec![],
                body: vec![],
                locals: HashSet::new(),
                loc,
                dir: ctx.dir.clone(),
            });
            return;
        };
        let mut params_toks = &body[2..];
        if params_toks.first().is_some_and(|t| t.kind == TokKind::LParen) {
            match params_toks.last() {
                Some(t) if t.kind == TokKind::RParen && params_toks.len() >= 2 => {
                    params_toks = &params_toks[1..params_toks.len() - 1];
                }
                _ => {
                    let e = AsmError::new("missing ')' after the macro parameters", params_toks[0].col);
                    self.error(loc, ctx, e);
                    params_toks = &params_toks[1..];
                }
            }
        }
        let mut params: Vec<String> = Vec::new();
        for t in params_toks {
            match t.kind {
                TokKind::Comma => {}
                TokKind::Param => {
                    if params.contains(&t.text) {
                        let e = AsmError::new(format!("parameter '{}' is listed twice", t.text), t.col);
                        self.error(loc, ctx, e);
                    } else {
                        params.push(t.text.clone());
                    }
                }
                _ => {
                    let e = AsmError::new(
                        format!("macro parameters must start with '%' (e.g. %value), found '{}'", t.text),
                        t.col,
                    );
                    self.error(loc, ctx, e);
                }
            }
        }
        self.defining = Some(MacroDef {
            name: name.text.clone(),
            params,
            body: vec![],
            locals: HashSet::new(),
            loc,
            dir: ctx.dir.clone(),
        });
    }

    fn finish_macro(&mut self, ctx: &Ctx) {
        let Some(mut def) = self.defining.take() else { return };
        if def.name == "?" {
            return;
        }
        for (_, toks) in &def.body {
            for i in 0..label_count(toks) {
                def.locals.insert(toks[2 * i].text.clone());
            }
        }
        let mut bad = Vec::new();
        for (loc, toks) in &def.body {
            for t in toks.iter().filter(|t| t.kind == TokKind::Param) {
                if !def.params.contains(&t.text) {
                    bad.push((
                        *loc,
                        AsmError::new(format!("'{}' is not a parameter of macro '{}'", t.text, def.name), t.col),
                    ));
                }
            }
        }
        for (loc, e) in bad {
            self.error(loc, ctx, e);
        }
        let overloads = self.macros.entry(def.name.clone()).or_default();
        if let Some(prev) = overloads.iter().find(|m| m.params.len() == def.params.len()) {
            let msg = format!(
                "macro '{}' with {} parameter(s) is already defined on line {}",
                def.name,
                def.params.len(),
                prev.loc.line
            );
            let loc = def.loc;
            self.error(loc, ctx, AsmError::nocol(msg));
            return;
        }
        overloads.push(Rc::new(def));
    }

    fn invoke(&mut self, body: &[Token], loc: SourceLoc, ctx: &Ctx) {
        let head = &body[0];
        let args = match macro_args(&body[1..]) {
            Ok(a) => a,
            Err(e) => return self.error(loc, ctx, e),
        };
        let overloads = &self.macros[&head.text];
        let Some(def) = overloads.iter().find(|m| m.params.len() == args.len()).cloned() else {
            let mut counts: Vec<usize> = overloads.iter().map(|m| m.params.len()).collect();
            counts.sort_unstable();
            let expected = counts.iter().map(|c| c.to_string()).collect::<Vec<_>>().join(" or ");
            let msg = format!(
                "macro '{}' takes {expected} argument(s), but {} {} given",
                head.text,
                args.len(),
                if args.len() == 1 { "was" } else { "were" }
            );
            return self.error(loc, ctx, AsmError::new(msg, head.col));
        };
        if self.expansion_overflow {
            // A runaway expansion was already reported; don't pile on.
            return;
        }
        if ctx.depth >= MAX_MACRO_DEPTH {
            let msg = format!(
                "macro expansion nested more than {MAX_MACRO_DEPTH} levels deep - does macro '{}' call itself?",
                def.name
            );
            self.expansion_overflow = true;
            return self.error(loc, ctx, AsmError::new(msg, head.col));
        }
        let n = self.expansions;
        self.expansions += 1;
        let inner = Ctx { dir: def.dir.clone(), macro_name: Some(Rc::from(def.name.as_str())), depth: ctx.depth + 1 };
        for (_, line) in &def.body {
            if self.expansion_overflow {
                return;
            }
            self.expanded_lines += 1;
            if self.expanded_lines > MAX_EXPANDED_LINES {
                let msg = format!(
                    "macro expansions produced more than {MAX_EXPANDED_LINES} lines - does macro '{}' call itself?",
                    def.name
                );
                self.expansion_overflow = true;
                return self.error(loc, ctx, AsmError::new(msg, head.col));
            }
            let mut out = Vec::with_capacity(line.len());
            // The mnemonic is not a label use even when a local label has
            // the same name (`b: nop` and `b b` in one body).
            let mnemonic_at = 2 * label_count(line);
            for (k, t) in line.iter().enumerate() {
                if t.kind == TokKind::Param
                    && let Some(i) = def.params.iter().position(|p| *p == t.text)
                {
                    for (j, a) in args[i].iter().enumerate() {
                        let mut a = a.clone();
                        a.col = head.col;
                        if j == 0 {
                            a.space_before = t.space_before;
                        }
                        out.push(a);
                    }
                    continue;
                }
                let mut t = t.clone();
                t.col = head.col;
                if t.is_ident() && k != mnemonic_at && def.locals.contains(&t.text) {
                    t.text = format!("{}_M{n}", t.text);
                }
                out.push(t);
            }
            self.line(out, loc, &inner);
        }
    }
}

/// Split macro invocation arguments: `name(a, b)` or `name a, b`.
fn macro_args(toks: &[Token]) -> Result<Vec<Vec<Token>>, AsmError> {
    if toks.is_empty() {
        return Ok(vec![]);
    }
    let mut inner = toks;
    if toks[0].kind == TokKind::LParen {
        // Find the parenthesis matching the first one.
        let mut depth = 0usize;
        let mut close = None;
        for (i, t) in toks.iter().enumerate() {
            match t.kind {
                TokKind::LParen => depth += 1,
                TokKind::RParen => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        close = Some(i);
                        break;
                    }
                }
                _ => {}
            }
        }
        match close {
            Some(c) if c == toks.len() - 1 => inner = &toks[1..c],
            Some(_) => {}
            None => return Err(AsmError::new("missing ')' after the macro arguments", toks[0].col)),
        }
    }
    if inner.is_empty() {
        return Ok(vec![]);
    }
    Ok(split_operands(inner)?.into_iter().map(|a| a.to_vec()).collect())
}
