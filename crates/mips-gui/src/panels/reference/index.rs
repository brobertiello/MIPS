//! The reference's table of contents: every page, grouped for the navigation
//! list, with lower-cased text for searching, plus resolution of
//! [`RefTarget`] navigation requests to pages.
//!
//! Everything is built once from `mips_core::docs` and the ISA tables. When
//! a docs list is empty the index falls back to names from the assembler and
//! ISA so the browser still works.

use super::isa_info::syntax_template;
use crate::panels::RefTarget;
use mips_core::ExceptionCause;
use mips_core::assembler::{directive_names, pseudo_mnemonics};
use mips_core::docs::{self, ExceptionDoc, InstrDoc, PseudoDoc, RegisterDoc};
use mips_core::isa::registers::{CP0_VISIBLE, cp0_name, gpr_name, parse_fpr, parse_gpr};
use mips_core::isa::{Category, Format, Op};

/// One page of the reference.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    /// The welcome page.
    #[default]
    Home,
    /// Index into `docs::topics()`.
    Topic(usize),
    Instruction(Op),
    /// Lower-case pseudo-instruction mnemonic (all its operand forms).
    Pseudo(String),
    /// Lower-case directive name with the dot.
    Directive(String),
    /// Syscall service number.
    Syscall(u32),
    /// Index into [`RefIndex::registers`].
    Register(usize),
    /// Exception cause code.
    Exception(u32),
}

/// Top-level groups of the navigation list, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Topics,
    Instructions,
    Pseudo,
    Directives,
    Syscalls,
    Registers,
    Exceptions,
}

impl Group {
    /// Every group, in navigation-list order.
    pub const ALL: [Group; 7] = [
        Group::Topics,
        Group::Instructions,
        Group::Pseudo,
        Group::Directives,
        Group::Syscalls,
        Group::Registers,
        Group::Exceptions,
    ];

    /// Header text in the navigation list.
    pub fn title(self) -> &'static str {
        match self {
            Group::Topics => "Topics",
            Group::Instructions => "Instructions",
            Group::Pseudo => "Pseudo-instructions",
            Group::Directives => "Directives",
            Group::Syscalls => "Syscalls",
            Group::Registers => "Registers",
            Group::Exceptions => "Exceptions",
        }
    }

    /// Explanation shown when hovering the group header.
    pub fn tooltip(self) -> &'static str {
        match self {
            Group::Topics => "Tutorials and concepts, written for beginners",
            Group::Instructions => "Real MIPS32 instructions, grouped by what they do",
            Group::Pseudo => "Convenience instructions the assembler expands into real ones",
            Group::Directives => "Assembler commands such as .data, .word and .asciiz",
            Group::Syscalls => "Operating-system services: put the number in $v0, then execute syscall",
            Group::Registers => "General-purpose, floating-point and coprocessor-0 registers",
            Group::Exceptions => "What happens when an instruction fails (cause codes)",
        }
    }
}

/// One row of the navigation list / one search result.
#[derive(Clone, Debug)]
pub struct Entry {
    pub page: Page,
    pub group: Group,
    /// Sub-group within the group (category, register file), or "".
    pub sub: &'static str,
    /// Text shown in the list.
    pub title: String,
    /// Dimmed text after the title.
    pub summary: String,
    /// Show the title in monospace (mnemonics, names).
    pub code_title: bool,
    /// Lower-case identifiers that count as an exact match (mnemonic, name, number).
    keys: Vec<String>,
    title_lc: String,
    summary_lc: String,
    body_lc: String,
}

impl Entry {
    fn new(page: Page, group: Group, sub: &'static str, title: String, summary: String, keys: Vec<String>) -> Self {
        let title_lc = title.to_lowercase();
        let summary_lc = summary.to_lowercase();
        Self { page, group, sub, title, summary, code_title: true, keys, title_lc, summary_lc, body_lc: String::new() }
    }

    fn body(mut self, parts: &[&str]) -> Self {
        self.body_lc = parts.join("\n").to_lowercase();
        self
    }

    fn prose(mut self) -> Self {
        self.code_title = false;
        self
    }

    /// Relevance of this entry for the lower-case search `terms` (smaller is
    /// better), or `None` if some term does not occur anywhere.
    pub fn score(&self, terms: &[String]) -> Option<u32> {
        let mut total = 0;
        for t in terms {
            total += if self.keys.iter().any(|k| k == t) {
                0
            } else if self.keys.iter().any(|k| k.starts_with(t.as_str())) {
                1
            } else if self.title_lc.contains(t.as_str()) {
                2
            } else if self.summary_lc.contains(t.as_str()) {
                4
            } else if self.body_lc.contains(t.as_str()) {
                6
            } else {
                return None;
            };
        }
        Some(total)
    }

    /// Whether every term names this entry: it is one of its keys (a
    /// mnemonic, name or number) or most of one (`bc1` for `bc1f`, not `x`
    /// for `xor`).
    pub fn named_by(&self, terms: &[String]) -> bool {
        let names = |t: &String| {
            self.keys.iter().any(|k| k == t || t.len() >= 2 && 2 * t.len() >= k.len() && k.starts_with(t.as_str()))
        };
        !terms.is_empty() && terms.iter().all(names)
    }
}

/// Which register file a register belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegKind {
    /// General-purpose registers plus `hi`, `lo` and `pc`.
    Gpr,
    /// Floating-point registers and condition flags.
    Fpr,
    /// Coprocessor 0.
    Cp0,
}

impl RegKind {
    /// Sub-group title in the navigation list.
    pub fn title(self) -> &'static str {
        match self {
            RegKind::Gpr => "General purpose",
            RegKind::Fpr => "Floating point",
            RegKind::Cp0 => "Coprocessor 0",
        }
    }
}

/// A register page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RegEntry {
    pub kind: RegKind,
    /// As documented, e.g. `$t0`, `$f0-$f3`, `$12 (Status)`, `hi`.
    pub name: String,
    pub number: u32,
    /// Conventional use ("" when undocumented).
    pub usage: &'static str,
    /// Callee-saved; `None` when undocumented or outside the calling convention.
    pub preserved: Option<bool>,
}

impl RegEntry {
    fn from_doc(kind: RegKind, d: &RegisterDoc) -> Self {
        // No verdict for registers outside the calling convention ($zero, $k0/$k1, pc, CP0).
        Self { kind, name: d.name.to_string(), number: d.number, usage: d.usage, preserved: d.convention() }
    }

    fn bare(kind: RegKind, name: String, number: u32) -> Self {
        Self { kind, name, number, usage: "", preserved: None }
    }
}

/// The register name up to the first space or parenthesis: `$12 (Status)` → `$12`.
pub fn first_token(name: &str) -> &str {
    name.split(|c: char| c.is_whitespace() || c == '(').next().unwrap_or(name)
}

/// FP register numbers named in a doc name: `$f12` → [12], `$f0-$f3` →
/// [0, 1, 2, 3], `$f12, $f14` → [12, 14].
pub fn fpr_numbers(name: &str) -> Vec<usize> {
    let mut nums = Vec::new();
    let mut gaps = Vec::new();
    let mut rest = name;
    let mut last_end = 0;
    let mut offset = 0;
    while let Some(pos) = rest.find("$f").or_else(|| rest.find("$F")) {
        let digits: String = rest[pos + 2..].chars().take_while(char::is_ascii_digit).collect();
        if let Ok(n) = digits.parse::<usize>()
            && n < 32
        {
            if !nums.is_empty() {
                gaps.push(&name[last_end..offset + pos]);
            }
            nums.push(n);
        }
        let advance = pos + 2 + digits.len();
        last_end = offset + advance;
        offset += advance;
        rest = &rest[advance..];
    }
    if nums.len() == 2 && gaps.first().is_some_and(|g| g.contains(['-', '–'])) && nums[0] <= nums[1] {
        return (nums[0]..=nums[1]).collect();
    }
    nums
}

/// What a register page refers to in the CPU state (for showing live values).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegRef {
    Gpr(usize),
    Fprs(Vec<usize>),
    Hi,
    Lo,
    Pc,
    Cp0(usize),
    /// The FPU condition flags.
    Fcc,
    Unknown,
}

/// Interpret a register entry's name.
pub fn reg_ref(r: &RegEntry) -> RegRef {
    let token = first_token(&r.name);
    let lower = r.name.to_ascii_lowercase();
    match r.kind {
        RegKind::Gpr => match token.trim_start_matches('$').to_ascii_lowercase().as_str() {
            "hi" => RegRef::Hi,
            "lo" => RegRef::Lo,
            "pc" => RegRef::Pc,
            _ => parse_gpr(token).map_or(RegRef::Unknown, RegRef::Gpr),
        },
        RegKind::Fpr => {
            let nums = fpr_numbers(&r.name);
            if !nums.is_empty() {
                RegRef::Fprs(nums)
            } else if lower.contains("cc") || lower.contains("flag") || lower.contains("condition") {
                RegRef::Fcc
            } else {
                RegRef::Unknown
            }
        }
        RegKind::Cp0 => {
            if let Some(n) = token.strip_prefix('$').and_then(|d| d.parse::<usize>().ok()) {
                return RegRef::Cp0(n);
            }
            CP0_VISIBLE
                .iter()
                .find(|&&n| lower.contains(&cp0_name(n).to_ascii_lowercase()))
                .map_or(RegRef::Unknown, |&n| RegRef::Cp0(n))
        }
    }
}

/// The modelled CP0 register called `name` (`Status`, `epc`, ...).
fn cp0_by_name(name: &str) -> Option<usize> {
    CP0_VISIBLE.iter().copied().find(|&n| cp0_name(n).eq_ignore_ascii_case(name.trim()))
}

/// Find the register page for a name, with or without `$`: `$sp`, `sp`,
/// `$29`, `$s8`, `$f12`, `f12`, `hi`, `$lo`, `PC`, `Status`, `$12 (Status)`,
/// `FCC3` / `cc3`.
///
/// A plain number is a general-purpose register (`$12` is `$t4`, as in
/// assembly code); coprocessor-0 registers are named (`Status`) or written
/// with the name in parentheses (`$12 (Status)`, as the docs list them).
pub fn match_register(target: &str, regs: &[RegEntry]) -> Option<usize> {
    let t = target.trim();
    if t.is_empty() {
        return None;
    }
    // The documented name itself (`$t0`, `$12 (Status)`, `FCC3`, `hi`).
    if let Some(i) = regs.iter().position(|r| r.name.eq_ignore_ascii_case(t)) {
        return Some(i);
    }
    let refs: Vec<RegRef> = regs.iter().map(reg_ref).collect();
    let find = |want: RegRef| refs.iter().position(|r| *r == want);
    let (head, paren) = match t.split_once('(') {
        Some((head, rest)) => (head.trim(), Some(rest.trim_end_matches(')').trim())),
        None => (t, None),
    };
    let bare = head.trim_start_matches('$').to_ascii_lowercase();
    // `$12 (Status)` / `12 (status)`: the name in parentheses decides.
    if let Some(name) = paren {
        if let Some(n) = cp0_by_name(name) {
            return find(RegRef::Cp0(n));
        }
        if let Ok(n) = bare.parse::<usize>() {
            return find(RegRef::Cp0(n));
        }
    }
    match bare.as_str() {
        "hi" => return find(RegRef::Hi),
        "lo" => return find(RegRef::Lo),
        "pc" => return find(RegRef::Pc),
        _ => {}
    }
    let with_dollar = format!("${bare}");
    if let Some(n) = parse_gpr(&with_dollar) {
        return find(RegRef::Gpr(n));
    }
    if let Some(n) = parse_fpr(&with_dollar) {
        return refs.iter().position(|r| matches!(r, RegRef::Fprs(v) if v.contains(&n)));
    }
    if let Some(n) = cp0_by_name(&bare) {
        return find(RegRef::Cp0(n));
    }
    // FPU condition flags: `fcc3`, `cc3` (one entry per flag, or one for all).
    if let Some(digit) = bare.strip_prefix("fcc").or_else(|| bare.strip_prefix("cc"))
        && digit.parse::<u8>().is_ok_and(|n| n < 8)
    {
        let name = format!("fcc{digit}");
        return regs.iter().position(|r| r.name.eq_ignore_ascii_case(&name)).or_else(|| find(RegRef::Fcc));
    }
    // The first part of a documented name, e.g. `$f0` for `$f0-$f3`.
    regs.iter().position(|r| first_token(&r.name).eq_ignore_ascii_case(head))
}

/// The documentation of `op`, if the docs module provides it.
pub fn instr_doc(op: Op) -> Option<&'static InstrDoc> {
    let d = docs::instr_doc(op);
    (d.op == op).then_some(d)
}

/// Every exception cause the simulator knows, in code order: the documented
/// ones (`docs::exception_docs`), plus any cause the docs do not cover.
pub fn exception_causes() -> Vec<ExceptionCause> {
    let mut causes: Vec<ExceptionCause> = docs::exception_docs().iter().map(|d| d.cause).collect();
    for cause in (0..32).filter_map(ExceptionCause::from_code) {
        if !causes.contains(&cause) {
            causes.push(cause);
        }
    }
    causes.sort_by_key(|c| c.code());
    causes
}

/// The documentation of exception `cause`, if any.
pub fn exception_doc(cause: ExceptionCause) -> Option<&'static ExceptionDoc> {
    docs::exception_docs().iter().find(|d| d.cause == cause)
}

/// Every documented form of the pseudo-instruction `mnemonic`.
pub fn pseudo_forms(mnemonic: &str) -> Vec<&'static PseudoDoc> {
    docs::pseudo_docs_for(mnemonic).collect()
}

/// Pseudo-instruction mnemonics with all their documented forms, in order of
/// first appearance in the docs, then any mnemonic the assembler accepts that
/// the docs do not describe (with no forms).
pub fn pseudo_groups() -> Vec<(String, Vec<&'static PseudoDoc>)> {
    let mut out: Vec<(String, Vec<&'static PseudoDoc>)> = Vec::new();
    for d in docs::pseudo_docs() {
        let m = d.mnemonic.to_ascii_lowercase();
        if !out.iter().any(|(k, _)| *k == m) {
            let forms = pseudo_forms(&m);
            out.push((m, forms));
        }
    }
    for m in pseudo_mnemonics() {
        let m = m.to_ascii_lowercase();
        if !out.iter().any(|(k, _)| *k == m) {
            out.push((m, Vec::new()));
        }
    }
    out
}

/// All register pages: documented ones, or bare names when undocumented.
fn build_registers() -> Vec<RegEntry> {
    let mut regs = Vec::new();
    let lists = [(RegKind::Gpr, docs::gpr_docs()), (RegKind::Fpr, docs::fpr_docs()), (RegKind::Cp0, docs::cp0_docs())];
    for (kind, list) in lists {
        if !list.is_empty() {
            regs.extend(list.iter().map(|d| RegEntry::from_doc(kind, d)));
            continue;
        }
        match kind {
            RegKind::Gpr => {
                regs.extend((0..32).map(|i| RegEntry::bare(kind, format!("${}", gpr_name(i)), i as u32)));
                regs.extend(["hi", "lo", "pc"].into_iter().map(|n| RegEntry::bare(kind, n.to_string(), 0)));
            }
            RegKind::Fpr => regs.extend((0..32).map(|i| RegEntry::bare(kind, format!("$f{i}"), i as u32))),
            RegKind::Cp0 => regs
                .extend(CP0_VISIBLE.iter().map(|&n| RegEntry::bare(kind, format!("${n} ({})", cp0_name(n)), n as u32))),
        }
    }
    regs
}

/// The whole table of contents.
pub struct RefIndex {
    /// Entries in search tie-break order (instructions first).
    pub entries: Vec<Entry>,
    pub registers: Vec<RegEntry>,
}

/// Result of resolving a navigation request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolved {
    Page(Page),
    /// Nothing specific matched: search for this text instead.
    Search(String),
}

impl RefIndex {
    /// Collect every page from the docs and the ISA tables.
    pub fn build() -> Self {
        let registers = build_registers();
        let mut entries = Vec::new();

        for cat in Category::ALL {
            for op in Op::all().filter(|op| op.category() == cat) {
                let mn = op.mnemonic();
                let template = syntax_template(op);
                let doc = instr_doc(op);
                let summary = doc.map(|d| d.summary).filter(|s| !s.is_empty()).unwrap_or(&template).to_string();
                let mut body = vec![template.as_str(), cat.label(), op.info().format.label()];
                if let Some(d) = doc {
                    body.extend([d.description, d.operation, d.example, d.notes]);
                }
                entries.push(
                    Entry::new(
                        Page::Instruction(op),
                        Group::Instructions,
                        cat.label(),
                        mn.into(),
                        summary,
                        vec![mn.into()],
                    )
                    .body(&body),
                );
            }
        }

        for (m, forms) in pseudo_groups() {
            let summary = forms
                .first()
                .map(|d| if d.summary.is_empty() { d.syntax } else { d.summary })
                .unwrap_or("pseudo-instruction")
                .to_string();
            let mut body: Vec<&str> = Vec::new();
            for d in &forms {
                body.extend([d.syntax, d.summary, d.expansion, d.example]);
            }
            entries
                .push(Entry::new(Page::Pseudo(m.clone()), Group::Pseudo, "", m.clone(), summary, vec![m]).body(&body));
        }

        let directive_docs = docs::directive_docs();
        if directive_docs.is_empty() {
            for name in directive_names() {
                entries.push(Entry::new(
                    Page::Directive(name.to_string()),
                    Group::Directives,
                    "",
                    name.to_string(),
                    String::new(),
                    vec![name.to_string(), name.trim_start_matches('.').to_string()],
                ));
            }
        } else {
            for d in directive_docs {
                let name = d.name.to_ascii_lowercase();
                let keys = vec![name.clone(), name.trim_start_matches('.').to_string()];
                entries.push(
                    Entry::new(Page::Directive(name), Group::Directives, "", d.name.into(), d.summary.into(), keys)
                        .body(&[d.syntax, d.description, d.example]),
                );
            }
        }

        for d in docs::syscall_docs() {
            let keys = vec![d.number.to_string(), d.name.to_ascii_lowercase()];
            entries.push(
                Entry::new(
                    Page::Syscall(d.number),
                    Group::Syscalls,
                    "",
                    format!("{:>2} {}", d.number, d.name),
                    d.summary.into(),
                    keys,
                )
                .body(&[d.arguments, d.results, d.notes]),
            );
        }

        for (i, r) in registers.iter().enumerate() {
            let lower = r.name.to_ascii_lowercase();
            let token = first_token(&lower).to_string();
            let mut keys = vec![lower.clone(), token.clone(), token.trim_start_matches('$').to_string()];
            if let RegRef::Gpr(n) = reg_ref(r) {
                keys.push(format!("${n}"));
            }
            let saved = match r.preserved {
                Some(true) => "preserved callee-saved",
                Some(false) => "not preserved caller-saved temporary",
                None => "",
            };
            entries.push(
                Entry::new(Page::Register(i), Group::Registers, r.kind.title(), r.name.clone(), r.usage.into(), keys)
                    .body(&[saved]),
            );
        }

        for cause in exception_causes() {
            let code = cause.code();
            let body = exception_doc(cause).map_or([""; 2], |d| [d.description, d.advice]);
            entries.push(
                Entry::new(
                    Page::Exception(code),
                    Group::Exceptions,
                    "",
                    format!("{code:>2} {}", cause.mnemonic()),
                    cause.description().into(),
                    vec![cause.mnemonic().to_ascii_lowercase(), code.to_string()],
                )
                .body(&body),
            );
        }

        for (i, t) in docs::topics().iter().enumerate() {
            entries.push(
                Entry::new(
                    Page::Topic(i),
                    Group::Topics,
                    "",
                    t.title.into(),
                    String::new(),
                    vec![t.id.into(), t.title.to_lowercase()],
                )
                .body(&[t.body])
                .prose(),
            );
        }

        Self { entries, registers }
    }

    /// Index of the entry for `page`.
    pub fn find(&self, page: &Page) -> Option<usize> {
        self.entries.iter().position(|e| e.page == *page)
    }

    /// Score of every entry for `query` (`None` = no match). An empty query matches everything.
    pub fn search(&self, query: &str) -> Vec<Option<u32>> {
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.entries.iter().map(|e| e.score(&terms)).collect()
    }

    /// The most relevant entry for `query`.
    #[cfg(test)]
    pub fn best_match(&self, query: &str) -> Option<usize> {
        if query.trim().is_empty() {
            return None;
        }
        let mut scored: Vec<(u32, usize)> =
            self.search(query).iter().enumerate().filter_map(|(i, s)| s.map(|s| (s, i))).collect();
        self.rank(&mut scored);
        scored.first().map(|&(_, i)| i)
    }

    /// Sort `(score, entry)` hits best first. Equal scores keep the groups in
    /// index order (instructions first) and sort alphabetically by title
    /// inside a group, so the prefix matches of `l` read lb, lbu, lh, lui, lw …
    /// (R50).
    pub fn rank(&self, scored: &mut [(u32, usize)]) {
        let group_at = |g: Group| self.entries.iter().position(|e| e.group == g).unwrap_or(usize::MAX);
        let ranks: Vec<(Group, usize)> = Group::ALL.iter().map(|&g| (g, group_at(g))).collect();
        let group_rank = |i: usize| {
            let g = self.entries[i].group;
            ranks.iter().find(|(r, _)| *r == g).map_or(usize::MAX, |&(_, at)| at)
        };
        scored.sort_by(|&(sa, a), &(sb, b)| {
            sa.cmp(&sb)
                .then_with(|| group_rank(a).cmp(&group_rank(b)))
                .then_with(|| self.entries[a].title_lc.cmp(&self.entries[b].title_lc))
                .then_with(|| a.cmp(&b))
        });
    }

    /// The best entry that `query` *names* (each word is a key of it, or
    /// the start of one), as opposed to one that merely mentions the words
    /// in its title or text. Used to jump straight to a page from elsewhere
    /// (F1 in the editor); looser matches are only listed.
    pub fn named_match(&self, query: &str) -> Option<usize> {
        let terms: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| e.named_by(&terms))
            .filter_map(|(i, e)| e.score(&terms).map(|s| (s, i)))
            .min()
            .map(|(_, i)| i)
    }

    /// Turn a navigation request into a page (or a search when nothing matches).
    pub fn resolve(&self, target: &RefTarget) -> Resolved {
        let page_if_known = |page: Page, fallback: &str| {
            if self.find(&page).is_some() { Resolved::Page(page) } else { Resolved::Search(fallback.to_string()) }
        };
        match target {
            RefTarget::Instruction(op) => Resolved::Page(Page::Instruction(*op)),
            RefTarget::Pseudo(m) => {
                let lower = m.trim().to_ascii_lowercase();
                if self.find(&Page::Pseudo(lower.clone())).is_some() {
                    Resolved::Page(Page::Pseudo(lower))
                } else if let Some(op) = Op::from_mnemonic(&lower) {
                    Resolved::Page(Page::Instruction(op))
                } else {
                    Resolved::Search(m.clone())
                }
            }
            RefTarget::Directive(d) => {
                let mut name = d.trim().to_ascii_lowercase();
                if !name.starts_with('.') {
                    name.insert(0, '.');
                }
                let alias = match name.as_str() {
                    ".global" => Some(".globl"),
                    ".globl" => Some(".global"),
                    _ => None,
                };
                if self.find(&Page::Directive(name.clone())).is_some() {
                    Resolved::Page(Page::Directive(name))
                } else if let Some(a) = alias.filter(|a| self.find(&Page::Directive(a.to_string())).is_some()) {
                    Resolved::Page(Page::Directive(a.to_string()))
                } else {
                    Resolved::Search(name)
                }
            }
            // Always a page: it explains gracefully when a number is undocumented.
            RefTarget::Syscall(n) => Resolved::Page(Page::Syscall(*n)),
            RefTarget::Register(name) => match match_register(name, &self.registers) {
                Some(i) => Resolved::Page(Page::Register(i)),
                None => Resolved::Search(name.clone()),
            },
            RefTarget::Topic(id) => match docs::topics().iter().position(|t| t.id == id) {
                Some(i) => page_if_known(Page::Topic(i), id),
                None => Resolved::Search(id.replace('-', " ")),
            },
            RefTarget::Search(text) => Resolved::Search(text.clone()),
        }
    }
}

// ------------------------------------------------------------------ dock filters (WA §4.1)

/// The category chips of the Reference dock: single-select, each a set of
/// [`Group`]s (All is every group).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Filter {
    #[default]
    All,
    Topics,
    Instructions,
    Pseudo,
    Directives,
    Syscalls,
}

impl Filter {
    /// Every chip, in display order.
    pub const ALL: [Filter; 6] =
        [Filter::All, Filter::Topics, Filter::Instructions, Filter::Pseudo, Filter::Directives, Filter::Syscalls];

    /// The chip's text.
    pub fn label(self) -> &'static str {
        match self {
            Filter::All => "All",
            Filter::Topics => "Topics",
            Filter::Instructions => "Instructions",
            Filter::Pseudo => "Pseudo",
            Filter::Directives => "Directives",
            Filter::Syscalls => "Syscalls",
        }
    }

    /// Whether entries of `group` pass this filter.
    pub fn admits(self, group: Group) -> bool {
        match self {
            Filter::All => true,
            Filter::Topics => group == Group::Topics,
            Filter::Instructions => group == Group::Instructions,
            Filter::Pseudo => group == Group::Pseudo,
            Filter::Directives => group == Group::Directives,
            Filter::Syscalls => group == Group::Syscalls,
        }
    }
}

/// The rows of the dock's BROWSE list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BrowseGroup {
    ArithmeticLogic,
    LoadStore,
    BranchesJumps,
    FloatingPoint,
    Pseudo,
    Syscalls,
    Directives,
}

impl BrowseGroup {
    /// Every row, in display order.
    pub const ALL: [BrowseGroup; 7] = [
        BrowseGroup::ArithmeticLogic,
        BrowseGroup::LoadStore,
        BrowseGroup::BranchesJumps,
        BrowseGroup::FloatingPoint,
        BrowseGroup::Pseudo,
        BrowseGroup::Syscalls,
        BrowseGroup::Directives,
    ];

    /// The row's name (verbatim, WA §4.1).
    pub fn label(self) -> &'static str {
        match self {
            BrowseGroup::ArithmeticLogic => "Arithmetic & logic",
            BrowseGroup::LoadStore => "Load & store",
            BrowseGroup::BranchesJumps => "Branches & jumps",
            BrowseGroup::FloatingPoint => "Floating point",
            BrowseGroup::Pseudo => "Pseudo-instructions",
            BrowseGroup::Syscalls => "Syscalls",
            BrowseGroup::Directives => "Directives",
        }
    }

    /// The examples after the name (verbatim, WA §4.1).
    pub fn examples(self) -> &'static str {
        match self {
            BrowseGroup::ArithmeticLogic => "add, sub, and, sll\u{2026}",
            BrowseGroup::LoadStore => "lw, sb, lui\u{2026}",
            BrowseGroup::BranchesJumps => "beq, j, jal, jr\u{2026}",
            BrowseGroup::FloatingPoint => "add.s, cvt.w.d\u{2026}",
            BrowseGroup::Pseudo => "li, la, move, blt\u{2026}",
            BrowseGroup::Syscalls => "print_int, read_string\u{2026}",
            BrowseGroup::Directives => ".word, .asciiz, .align\u{2026}",
        }
    }

    /// The chip a click on the row selects.
    pub fn filter(self) -> Filter {
        match self {
            BrowseGroup::Pseudo => Filter::Pseudo,
            BrowseGroup::Syscalls => Filter::Syscalls,
            BrowseGroup::Directives => Filter::Directives,
            _ => Filter::Instructions,
        }
    }

    /// The browse row an instruction category belongs to. `lui` is listed
    /// with the loads; traps and system instructions with the jumps.
    pub fn of_category(cat: Category) -> BrowseGroup {
        match cat {
            Category::Arithmetic
            | Category::MulDiv
            | Category::Logical
            | Category::Shift
            | Category::Compare
            | Category::CondMove
            | Category::BitManip => BrowseGroup::ArithmeticLogic,
            Category::Load | Category::Store => BrowseGroup::LoadStore,
            Category::Branch | Category::Jump | Category::Trap | Category::System => BrowseGroup::BranchesJumps,
            Category::FpArith
            | Category::FpConvert
            | Category::FpCompare
            | Category::FpBranch
            | Category::FpMove
            | Category::FpLoadStore => BrowseGroup::FloatingPoint,
        }
    }

    /// The browse row of an instruction (`lui` counts as a load, as the row's examples say).
    pub fn of_op(op: Op) -> BrowseGroup {
        if op == Op::Lui { BrowseGroup::LoadStore } else { BrowseGroup::of_category(op.category()) }
    }

    /// Whether `entry` is listed under this row.
    pub fn contains(self, entry: &Entry) -> bool {
        match (&entry.page, self) {
            (Page::Instruction(op), _) => BrowseGroup::of_op(*op) == self,
            (Page::Pseudo(_), BrowseGroup::Pseudo)
            | (Page::Syscall(_), BrowseGroup::Syscalls)
            | (Page::Directive(_), BrowseGroup::Directives) => true,
            _ => false,
        }
    }
}

/// The kind column of a dock result row: `I-type`, `R-type`, `J-type`,
/// `FPU`, `CP0`, `pseudo`, `syscall {n}`, `directive`, `register`, `topic`
/// or `exception`.
pub fn entry_kind(entry: &Entry) -> String {
    match &entry.page {
        Page::Instruction(op) => {
            if BrowseGroup::of_category(op.category()) == BrowseGroup::FloatingPoint {
                return "FPU".to_string();
            }
            match op.info().format {
                Format::R => "R-type",
                Format::I => "I-type",
                Format::J => "J-type",
                Format::FR | Format::FI => "FPU",
                Format::Cop => "CP0",
            }
            .to_string()
        }
        Page::Pseudo(_) => "pseudo".to_string(),
        Page::Syscall(n) => format!("syscall {n}"),
        Page::Directive(_) => "directive".to_string(),
        Page::Register(_) => "register".to_string(),
        Page::Topic(_) | Page::Home => "topic".to_string(),
        Page::Exception(_) => "exception".to_string(),
    }
}

/// An entry's summary as a result row shows it: lower-case first letter
/// (`load word`) unless the summary starts with an acronym (`FPU …`).
pub fn row_summary(entry: &Entry) -> String {
    let s = entry.summary.trim();
    let mut chars = s.chars();
    match (chars.next(), chars.next()) {
        (Some(first), Some(second)) if first.is_uppercase() && second.is_lowercase() => {
            first.to_lowercase().chain(s.chars().skip(1)).collect()
        }
        _ => s.to_string(),
    }
}

impl RefIndex {
    /// How many entries a BROWSE row lists.
    pub fn browse_count(&self, group: BrowseGroup) -> usize {
        self.entries.iter().filter(|e| group.contains(e)).count()
    }

    /// How many entries pass a chip.
    #[cfg(test)]
    pub fn filter_count(&self, filter: Filter) -> usize {
        self.entries.iter().filter(|e| filter.admits(e.group)).count()
    }

    /// The entries matching `query` that pass `filter` (and `browse`, when
    /// set), best first ([`RefIndex::rank`]). An
    /// empty query lists every entry that passes, in index order.
    pub fn filtered(&self, query: &str, filter: Filter, browse: Option<BrowseGroup>) -> Vec<usize> {
        let passes = |e: &Entry| filter.admits(e.group) && browse.is_none_or(|b| b.contains(e));
        if query.trim().is_empty() {
            return self.entries.iter().enumerate().filter(|(_, e)| passes(e)).map(|(i, _)| i).collect();
        }
        let mut scored: Vec<(u32, usize)> = self
            .search(query)
            .into_iter()
            .enumerate()
            .filter(|&(i, _)| passes(&self.entries[i]))
            .filter_map(|(i, s)| s.map(|s| (s, i)))
            .collect();
        self.rank(&mut scored);
        scored.into_iter().map(|(_, i)| i).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reg(kind: RegKind, name: &str) -> RegEntry {
        RegEntry::bare(kind, name.to_string(), 0)
    }

    fn sample_regs() -> Vec<RegEntry> {
        vec![
            reg(RegKind::Gpr, "$zero"),
            reg(RegKind::Gpr, "$t0"),
            reg(RegKind::Gpr, "$sp"),
            reg(RegKind::Gpr, "$fp"),
            reg(RegKind::Gpr, "hi"),
            reg(RegKind::Gpr, "pc"),
            reg(RegKind::Fpr, "$f0-$f3"),
            reg(RegKind::Fpr, "$f12, $f14"),
            reg(RegKind::Fpr, "Condition flags 0-7"),
            reg(RegKind::Cp0, "$12 (Status)"),
            reg(RegKind::Cp0, "$14 (EPC)"),
        ]
    }

    #[test]
    fn register_lookup() {
        let regs = sample_regs();
        let find = |t: &str| match_register(t, &regs).map(|i| regs[i].name.as_str());
        assert_eq!(find("$t0"), Some("$t0"));
        assert_eq!(find("$8"), Some("$t0"));
        assert_eq!(find("$29"), Some("$sp"));
        assert_eq!(find("$s8"), Some("$fp"));
        assert_eq!(find("sp"), Some("$sp"));
        assert_eq!(find("$HI"), Some("hi"));
        assert_eq!(find("pc"), Some("pc"));
        assert_eq!(find("$f2"), Some("$f0-$f3"));
        assert_eq!(find("$f14"), Some("$f12, $f14"));
        assert_eq!(find("$f13"), None);
        assert_eq!(find("Status"), Some("$12 (Status)"));
        assert_eq!(find("$14 (EPC)"), Some("$14 (EPC)"));
        assert_eq!(find("epc"), Some("$14 (EPC)"));
        assert_eq!(find("$t9"), None);
        assert_eq!(find(""), None);
    }

    /// Lookups against the real register docs (`docs::gpr_docs` / `fpr_docs` / `cp0_docs`).
    #[test]
    fn register_lookup_with_the_real_docs() {
        let idx = RefIndex::build();
        let regs = &idx.registers;
        let find = |t: &str| match_register(t, regs).map(|i| regs[i].name.as_str());
        for (target, page) in [
            ("pc", "pc"),
            ("$pc", "pc"),
            ("PC", "pc"),
            ("hi", "hi"),
            ("$HI", "hi"),
            ("lo", "lo"),
            ("$lo", "lo"),
            ("$t0", "$t0"),
            ("t0", "$t0"),
            ("$8", "$t0"),
            ("$12", "$t4"),
            ("$s8", "$fp"),
            ("29", "$sp"),
            ("$f12", "$f12"),
            ("f12", "$f12"),
            ("$F13", "$f13"),
            ("$12 (Status)", "$12 (Status)"),
            ("12 (status)", "$12 (Status)"),
            ("$12(Status)", "$12 (Status)"),
            ("Status", "$12 (Status)"),
            ("cause", "$13 (Cause)"),
            ("$14 (EPC)", "$14 (EPC)"),
            ("BadVAddr", "$8 (BadVAddr)"),
            ("$8 (BadVAddr)", "$8 (BadVAddr)"),
            ("FCC3", "FCC3"),
            ("fcc0", "FCC0"),
            ("cc7", "FCC7"),
        ] {
            assert_eq!(find(target), Some(page), "{target:?}");
        }
        for unknown in ["$f32", "$40", "cc8", "nope", "$"] {
            assert_eq!(find(unknown), None, "{unknown:?}");
        }
        // Every documented register is reachable by its own name and its page shows live values.
        for (i, r) in regs.iter().enumerate() {
            assert_eq!(match_register(&r.name, regs), Some(i), "{}", r.name);
            assert_ne!(reg_ref(r), RegRef::Unknown, "{}", r.name);
        }
        assert!(matches!(idx.resolve(&RefTarget::Register("$12 (Status)".into())), Resolved::Page(Page::Register(_))));
        // No "preserved" verdict for registers outside the calling convention.
        let verdict = |name: &str| regs.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("{name}")).preserved;
        for outside in ["$zero", "$k0", "$k1", "pc", "$12 (Status)"] {
            assert_eq!(verdict(outside), None, "{outside}");
        }
        assert_eq!((verdict("$s0"), verdict("$t0")), (Some(true), Some(false)));
    }

    #[test]
    fn exceptions_and_pseudo_forms_come_from_the_docs() {
        let idx = RefIndex::build();
        // Every documented cause has an entry whose search text includes its advice.
        for d in docs::exception_docs() {
            let i = idx.find(&Page::Exception(d.cause.code())).expect("exception entry");
            assert!(exception_causes().contains(&d.cause));
            if let Some(word) = d.advice.split_whitespace().find(|w| w.len() > 6) {
                let word = word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase();
                assert!(idx.entries[i].body_lc.contains(&word), "{word}");
            }
        }
        let codes: Vec<u32> = exception_causes().iter().map(|c| c.code()).collect();
        assert!(codes.windows(2).all(|w| w[0] < w[1]), "in code order: {codes:?}");
        // Pseudo pages group every form of a mnemonic, as `pseudo_docs_for` does.
        for (m, forms) in pseudo_groups() {
            assert_eq!(forms.len(), docs::pseudo_docs_for(&m).count(), "{m}");
            assert!(idx.find(&Page::Pseudo(m.clone())).is_some(), "{m}");
        }
        assert!(pseudo_forms("BLT").len() >= 2, "register and immediate forms of blt");
        for m in pseudo_mnemonics() {
            assert!(pseudo_groups().iter().any(|(k, _)| k == m), "{m} has a page");
        }
    }

    #[test]
    fn register_refs() {
        let regs = sample_regs();
        let refs: Vec<RegRef> = regs.iter().map(reg_ref).collect();
        assert_eq!(refs[1], RegRef::Gpr(8));
        assert_eq!(refs[4], RegRef::Hi);
        assert_eq!(refs[6], RegRef::Fprs(vec![0, 1, 2, 3]));
        assert_eq!(refs[7], RegRef::Fprs(vec![12, 14]));
        assert_eq!(refs[8], RegRef::Fcc);
        assert_eq!(refs[9], RegRef::Cp0(12));
        assert_eq!(reg_ref(&reg(RegKind::Cp0, "Cause")), RegRef::Cp0(13));
    }

    #[test]
    fn fpr_name_parsing() {
        assert_eq!(fpr_numbers("$f12"), vec![12]);
        assert_eq!(fpr_numbers("$f0–$f3"), vec![0, 1, 2, 3]);
        assert_eq!(fpr_numbers("$f4 - $f10"), (4..=10).collect::<Vec<_>>());
        assert_eq!(fpr_numbers("$f12, $f14"), vec![12, 14]);
        assert_eq!(fpr_numbers("$f40"), Vec::<usize>::new());
        assert_eq!(fpr_numbers("none"), Vec::<usize>::new());
        assert_eq!(first_token("$12 (Status)"), "$12");
        assert_eq!(first_token("$t0"), "$t0");
    }

    #[test]
    fn index_contains_every_instruction_and_exception() {
        let idx = RefIndex::build();
        for op in Op::all() {
            assert!(idx.find(&Page::Instruction(op)).is_some(), "{} missing", op.mnemonic());
        }
        for cause in exception_causes() {
            assert!(idx.find(&Page::Exception(cause.code())).is_some());
        }
        assert_eq!(exception_causes().len(), 12);
        // Registers are always available (documented or bare names).
        assert!(match_register("$sp", &idx.registers).is_some());
        assert!(match_register("$f12", &idx.registers).is_some());
        assert!(!pseudo_groups().is_empty());
    }

    #[test]
    fn search_ranks_exact_mnemonics_first() {
        let idx = RefIndex::build();
        let best = |q: &str| idx.best_match(q).map(|i| idx.entries[i].page.clone());
        assert_eq!(best("add"), Some(Page::Instruction(Op::Add)));
        assert_eq!(best("ADD.S"), Some(Page::Instruction(Op::AddS)));
        assert_eq!(best("lw"), Some(Page::Instruction(Op::Lw)));
        assert_eq!(best("bc1"), Some(Page::Instruction(Op::Bc1f)));
        assert_eq!(best("ov"), Some(Page::Exception(12)));
        assert_eq!(best(""), None);
        assert_eq!(best("zzzz-no-such-thing"), None);
        // Multi-word queries must match every word.
        let scores = idx.search("add floating");
        assert!(scores[idx.find(&Page::Instruction(Op::AddS)).unwrap()].is_some());
        let count = |q: &str| idx.search(q).iter().filter(|s| s.is_some()).count();
        assert!(count("add floating") < count("add"));
        // Empty query matches everything.
        assert!(idx.search("  ").iter().all(Option::is_some));
    }

    #[test]
    fn only_names_count_as_a_named_match() {
        let idx = RefIndex::build();
        let named = |q: &str| idx.named_match(q).map(|i| idx.entries[i].page.clone());
        assert_eq!(named("sltiu"), Some(Page::Instruction(Op::Sltiu)));
        assert_eq!(named("ADD.S"), Some(Page::Instruction(Op::AddS)));
        // Words that only occur in descriptions name nothing (F1 on a label
        // "main" used to open the div page because its text mentions "remainder").
        for word in ["main", "count", "result", "done", "sum", "x"] {
            assert_eq!(named(word), None, "{word}");
            assert!(idx.best_match(word).is_some(), "{word} still has search results");
        }
        assert_eq!(named(""), None);
    }

    #[test]
    fn entry_scoring() {
        let e = Entry::new(
            Page::Syscall(1),
            Group::Syscalls,
            "",
            " 1 print_int".into(),
            "Print an integer".into(),
            vec!["1".into(), "print_int".into()],
        )
        .body(&["$a0 = integer to print"]);
        let t = |q: &str| e.score(&q.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>());
        assert_eq!(t("print_int"), Some(0));
        assert_eq!(t("print"), Some(1));
        assert_eq!(t("int"), Some(2));
        assert_eq!(t("integer"), Some(4));
        assert_eq!(t("$a0"), Some(6));
        assert_eq!(t("print $a0"), Some(7));
        assert_eq!(t("float"), None);
    }

    #[test]
    fn resolving_targets() {
        let idx = RefIndex::build();
        assert_eq!(idx.resolve(&RefTarget::Instruction(Op::Sw)), Resolved::Page(Page::Instruction(Op::Sw)));
        assert_eq!(idx.resolve(&RefTarget::Pseudo("LI".into())), Resolved::Page(Page::Pseudo("li".into())));
        // A real mnemonic with no pseudo page goes to the instruction.
        assert_eq!(idx.resolve(&RefTarget::Pseudo("sllv".into())), Resolved::Page(Page::Instruction(Op::Sllv)));
        assert_eq!(idx.resolve(&RefTarget::Pseudo("frobnicate".into())), Resolved::Search("frobnicate".into()));
        assert_eq!(idx.resolve(&RefTarget::Directive("word".into())), Resolved::Page(Page::Directive(".word".into())));
        assert_eq!(idx.resolve(&RefTarget::Syscall(10)), Resolved::Page(Page::Syscall(10)));
        assert!(matches!(idx.resolve(&RefTarget::Register("$ra".into())), Resolved::Page(Page::Register(_))));
        assert_eq!(idx.resolve(&RefTarget::Register("$nope".into())), Resolved::Search("$nope".into()));
        assert_eq!(idx.resolve(&RefTarget::Search("loop".into())), Resolved::Search("loop".into()));
        match idx.resolve(&RefTarget::Topic("getting-started".into())) {
            Resolved::Page(Page::Topic(_)) | Resolved::Search(_) => {}
            other => panic!("unexpected {other:?}"),
        }
    }
}
