//! Where code labels are referenced (WA §5.4.2): a pure analysis of the
//! decoded `program.text` for the CODE section of Labels & Variables.
//!
//! Every `jal` target is a procedure; the procedure that holds a call site is
//! the nearest procedure (or the entry point) at or before it. A label reads
//! `entry point`, `called from main, fact` (at most three callers, then
//! `+{n}`), `called ×3 (recursive)` when a procedure calls itself and some
//! caller calls it more than once, `jump target ×{n}`, `branch target ×{n}`,
//! or `not referenced`. A `.globl` naming a label that does not exist adds
//! `· not .globl (line {n} says {typo})` to the label it most likely meant.

use mips_core::isa::{self, Category, Op};
use mips_core::layout::EXCEPTION_HANDLER;
use mips_core::program::{Program, Symbol};
use mips_core::{Diagnostic, Severity};
use std::collections::{BTreeSet, HashMap};

/// Callers listed by name before the rest is counted (`+{n}`).
pub const MAX_CALLERS: usize = 3;

/// How the code at one address is reached.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Refs {
    /// Addresses of the `jal` instructions that call it, ascending.
    pub calls: Vec<u32>,
    /// `j` instructions that jump to it.
    pub jumps: usize,
    /// Conditional branches (including `b` / `bc1t` …) that go to it.
    pub branches: usize,
}

/// The references of every code address that something reaches.
#[derive(Clone, Debug, Default)]
pub struct RefMap {
    pub by_addr: HashMap<u32, Refs>,
    /// Procedure starts: the entry point and every `jal` target, ascending.
    pub procedures: Vec<u32>,
    pub entry: Option<u32>,
}

/// The text of the references column and whether it is muted (`not referenced`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RefText {
    pub text: String,
    pub muted: bool,
}

/// Where the instruction at `pc` transfers control to, and how.
fn transfer(op: Op, word: u32, pc: u32) -> Option<(u32, Kind)> {
    let instr = isa::Instr { op, word };
    match op {
        Op::J | Op::Jal => {
            let target = (pc.wrapping_add(4) & 0xF000_0000) | (instr.target() << 2);
            Some((target, if op == Op::Jal { Kind::Call } else { Kind::Jump }))
        }
        _ if matches!(op.category(), Category::Branch | Category::FpBranch) => {
            let target = pc.wrapping_add(4).wrapping_add((instr.simm() << 2) as u32);
            // `bal` / `bgezal` … link like a call, but they are branches to the reader.
            Some((target, Kind::Branch))
        }
        _ => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Call,
    Jump,
    Branch,
}

/// Every reference in `program.text`. `entry` is where execution starts.
pub fn analyze(program: &Program, entry: Option<u32>) -> RefMap {
    let mut map = RefMap { entry, ..RefMap::default() };
    let mut procedures: BTreeSet<u32> = entry.into_iter().collect();
    for e in &program.text {
        let Some(instr) = isa::decode(e.word) else { continue };
        let Some((target, kind)) = transfer(instr.op, e.word, e.addr) else { continue };
        let refs = map.by_addr.entry(target).or_default();
        match kind {
            Kind::Call => {
                refs.calls.push(e.addr);
                procedures.insert(target);
            }
            Kind::Jump => refs.jumps += 1,
            Kind::Branch => refs.branches += 1,
        }
    }
    map.procedures = procedures.into_iter().collect();
    map
}

impl RefMap {
    /// The procedure holding the instruction at `addr`: the nearest
    /// procedure start at or before it.
    pub fn procedure_of(&self, addr: u32) -> Option<u32> {
        let i = self.procedures.partition_point(|&p| p <= addr);
        i.checked_sub(1).map(|i| self.procedures[i])
    }

    /// The references column of the label at `addr` (labels are looked up in `program`).
    pub fn text(&self, program: &Program, addr: u32) -> RefText {
        let mut parts: Vec<String> = Vec::new();
        if self.entry == Some(addr) {
            parts.push("entry point".to_string());
        } else if addr == EXCEPTION_HANDLER {
            parts.push("exception handler".to_string());
        }
        if let Some(refs) = self.by_addr.get(&addr) {
            if !refs.calls.is_empty() {
                parts.push(self.calls_text(program, addr, &refs.calls));
            }
            if refs.jumps > 0 {
                parts.push(format!("jump target \u{d7}{}", refs.jumps));
            }
            if refs.branches > 0 {
                parts.push(format!("branch target \u{d7}{}", refs.branches));
            }
        }
        if parts.is_empty() {
            return RefText { text: "not referenced".to_string(), muted: true };
        }
        RefText { text: parts.join(" \u{b7} "), muted: false }
    }

    /// `called from main, fact` / `called from a, b, c +2` / `called ×3 (recursive)`.
    fn calls_text(&self, program: &Program, addr: u32, calls: &[u32]) -> String {
        let mut callers: Vec<String> = Vec::new();
        for &site in calls {
            let name = match self.procedure_of(site) {
                Some(p) => program.label_at(p).map_or_else(|| format!("0x{p:08x}"), str::to_string),
                None => format!("0x{site:08x}"),
            };
            if !callers.contains(&name) {
                callers.push(name);
            }
        }
        let recursive = calls.iter().any(|&site| self.procedure_of(site) == Some(addr));
        if recursive && calls.len() > callers.len() {
            return format!("called \u{d7}{} (recursive)", calls.len());
        }
        let shown = callers.iter().take(MAX_CALLERS).cloned().collect::<Vec<_>>().join(", ");
        match callers.len().checked_sub(MAX_CALLERS) {
            Some(more) if more > 0 => format!("called from {shown} +{more}"),
            _ => format!("called from {shown}"),
        }
    }
}

/// The `.globl` typos of a build: for each label a typo most likely meant,
/// the typo's line and text. A warning `'.globl {typo}': the label '{typo}'
/// is never defined` names a label within edit distance 2 that is not global.
pub fn globl_typos(diagnostics: &[Diagnostic], symbols: &[Symbol]) -> HashMap<String, (u32, String)> {
    let mut out = HashMap::new();
    for d in diagnostics.iter().filter(|d| d.severity == Severity::Warning) {
        let Some(typo) = d.message.strip_prefix("'.globl ").and_then(|r| r.split_once('\'')).map(|(t, _)| t) else {
            continue;
        };
        if !d.message.ends_with("is never defined") {
            continue;
        }
        let best = symbols
            .iter()
            .filter(|s| !s.global && s.segment().is_code())
            .map(|s| (edit_distance(&s.name, typo), s))
            .filter(|(dist, _)| *dist <= 2)
            .min_by_key(|(dist, s)| (*dist, s.addr));
        if let Some((_, sym)) = best {
            out.entry(sym.name.clone()).or_insert((d.loc.line, typo.to_string()));
        }
    }
    out
}

/// `· not .globl (line {n} says {typo})`.
pub fn globl_note(line: u32, typo: &str) -> String {
    format!(" \u{b7} not .globl (line {} says {typo})", crate::run_loop::group_thousands(u64::from(line)))
}

/// Levenshtein distance between two names (transpositions count 2, as `mian`).
pub fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut row = vec![i + 1; b.len() + 1];
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            row[j + 1] = (prev[j] + cost).min(prev[j + 1] + 1).min(row[j] + 1);
        }
        prev = row;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::assembler::{AsmOptions, assemble_report};
    use mips_core::{SourceLoc, layout::TEXT_BASE};

    fn program(src: &str) -> Program {
        let out = assemble_report(src, &AsmOptions::default());
        out.program.unwrap_or_else(|| panic!("assembles: {:?}", out.diagnostics))
    }

    fn texts(src: &str) -> Vec<(String, RefText)> {
        let p = program(src);
        let map = analyze(&p, Some(p.entry_point(true)));
        p.symbols.iter().filter(|s| s.segment().is_code()).map(|s| (s.name.clone(), map.text(&p, s.addr))).collect()
    }

    fn text_of(all: &[(String, RefText)], name: &str) -> String {
        all.iter().find(|(n, _)| n == name).map(|(_, t)| t.text.clone()).unwrap_or_default()
    }

    const FACT: &str = "\
.text
.globl main
main:
    nop
ask:
    li   $v0, 5
    syscall
    j    print
    move $a0, $v0
    jal  fact
    beq  $v0, $zero, too_big
    j    ask
fact:
    addi $sp, $sp, -8
    sw   $ra, 4($sp)
    bgt  $a0, 1, recurse
    li   $v0, 1
    jr   $ra
recurse:
    addi $a0, $a0, -1
    jal  fact
    jr   $ra
too_big:
    li   $v0, 10
    syscall
print:
    jr   $ra
unused:
    nop
";

    #[test]
    fn labels_say_how_they_are_reached() {
        let all = texts(FACT);
        assert_eq!(text_of(&all, "main"), "entry point");
        assert_eq!(text_of(&all, "fact"), "called from main, fact");
        assert_eq!(text_of(&all, "recurse"), "branch target \u{d7}1");
        assert_eq!(text_of(&all, "too_big"), "branch target \u{d7}1");
        assert_eq!(text_of(&all, "print"), "jump target \u{d7}1");
        assert_eq!(text_of(&all, "ask"), "jump target \u{d7}1");
        let unused = all.iter().find(|(n, _)| n == "unused").map(|(_, t)| t.clone()).unwrap();
        assert_eq!(unused, RefText { text: "not referenced".into(), muted: true });
    }

    #[test]
    fn recursion_and_many_callers() {
        let src = "\
main:
    jal msort
    jal a
    jal b
    jal c
    jal d
msort:
    jal msort
    jal msort
    jr  $ra
a:  jal helper
    jr $ra
b:  jal helper
    jr $ra
c:  jal helper
    jr $ra
d:  jal helper
    jal helper
    jr $ra
helper:
    jr $ra
";
        let all = texts(src);
        assert_eq!(text_of(&all, "msort"), "called \u{d7}3 (recursive)");
        assert_eq!(text_of(&all, "helper"), "called from a, b, c +1");
        assert_eq!(text_of(&all, "a"), "called from main");
    }

    #[test]
    fn the_handler_and_procedures() {
        let src = "main:\n    jal f\n    nop\nf:\n    jr $ra\n.ktext 0x80000180\nh:\n    eret\n";
        let p = program(src);
        let map = analyze(&p, Some(TEXT_BASE));
        assert_eq!(map.procedures, vec![TEXT_BASE, TEXT_BASE + 8]);
        assert_eq!(map.procedure_of(TEXT_BASE + 4), Some(TEXT_BASE));
        assert_eq!(map.procedure_of(TEXT_BASE + 8), Some(TEXT_BASE + 8));
        assert_eq!(map.text(&p, EXCEPTION_HANDLER).text, "exception handler");
        assert_eq!(map.by_addr[&(TEXT_BASE + 8)].calls, vec![TEXT_BASE]);
    }

    #[test]
    fn globl_typos_point_at_the_label_meant() {
        let sym = |name: &str, addr, global| Symbol { name: name.into(), addr, global, loc: SourceLoc::new(0, 3) };
        let symbols =
            vec![sym("main", TEXT_BASE, false), sym("loop", TEXT_BASE + 4, false), sym("g", TEXT_BASE + 8, true)];
        let warn = |line, msg: &str| Diagnostic::warning(SourceLoc::new(0, line), msg);
        let diags = vec![
            warn(11, "'.globl mian': the label 'mian' is never defined"),
            warn(12, "'.globl zzzzzz': the label 'zzzzzz' is never defined"),
            warn(13, "'.globl gg': the label 'gg' is never defined"),
            warn(14, "something else"),
        ];
        let typos = globl_typos(&diags, &symbols);
        assert_eq!(typos.get("main"), Some(&(11, "mian".to_string())));
        assert_eq!(typos.len(), 1, "g is already global, zzzzzz is too far: {typos:?}");
        assert_eq!(globl_note(11, "mian"), " \u{b7} not .globl (line 11 says mian)");
        assert_eq!(edit_distance("main", "mian"), 2);
        assert_eq!(edit_distance("", "ab"), 2);
        assert_eq!(edit_distance("fact", "fact"), 0);
    }

    #[test]
    fn the_globl_typo_reaches_the_assembler_warning() {
        let src = ".globl mian\nmain:\n    li $v0, 10\n    syscall\n";
        let out = assemble_report(src, &AsmOptions::default());
        let p = out.program.expect("a warning only");
        let typos = globl_typos(&out.diagnostics, &p.symbols);
        assert_eq!(typos.get("main"), Some(&(1, "mian".to_string())), "{:?}", out.diagnostics);
    }
}
