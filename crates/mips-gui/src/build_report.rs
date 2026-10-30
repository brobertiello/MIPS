//! The build report: what the last assembly produced (WA §2.2), plus the
//! problem and lint types the Write and Assemble surfaces share (WA §2.4).
//!
//! [`BuildReport::build`] is pure: it reads the assembler's report and the
//! program. The quick fixes of the main file need its text, which the report
//! does not carry, so the shell adds them with [`BuildReport::with_source`].

use crate::panels::text_segment::model::{SourceKind, source_kind, split_mnemonic};
use crate::quickfix;
use mips_core::assembler::AsmReport;
use mips_core::isa::{Category, Op, decode};
use mips_core::layout::Segment;
use mips_core::program::{DataItem, SourceFile, Symbol};
use mips_core::{Diagnostic, Program, Severity, SourceLoc};
use std::collections::{BTreeSet, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// One assembly (explicit or automatic, success or failure).
#[derive(Clone, Debug)]
pub struct BuildReport {
    pub when: SystemTime,
    pub took: Duration,
    /// `doc.revision` assembled.
    pub revision: u64,
    pub file_name: String,
    /// Index = `SourceLoc::file`.
    pub files: Vec<SourceFile>,
    pub outcome: Outcome,
    /// Sorted (assembler order).
    pub diagnostics: Vec<Diagnostic>,
    /// The program loaded (Ok only; the same `Arc`).
    pub program: Option<Arc<Program>>,
    pub symbols: Vec<Symbol>,
    pub data_items: Vec<DataItem>,
    pub stats: BuildStats,
    pub mix: [(MixKind, usize); 5],
    pub errors: Vec<ErrorEntry>,
    pub include_failures: Vec<IncludeFailure>,
}

/// Whether the assembly succeeded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Ok,
    Failed,
}

/// Counts for the Report and the notes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BuildStats {
    pub instructions: usize,
    pub data_bytes: usize,
    pub labels: usize,
    pub pseudo_ops: usize,
    pub real_from_pseudo: usize,
    pub procedures: usize,
    pub includes: usize,
    pub first_error_line: Option<SourceLoc>,
    pub text_range: Option<(u32, u32)>,
    pub ktext_words: usize,
    /// By frequency, at most 3.
    pub pseudo_mnemonics: Vec<String>,
}

/// An instruction-mix bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MixKind {
    ArithLogic,
    LoadStore,
    BranchJump,
    Syscall,
    Float,
}

/// A classified error of a failed build.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErrorEntry {
    /// Index into `BuildReport::diagnostics`.
    pub diag_index: usize,
    pub kind: ErrorKind,
    pub quick_fix: Option<QuickFix>,
    pub action: ErrorAction,
}

/// A real error, or one that only follows from a failed include.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorKind {
    Error,
    FollowOn,
}

/// The button an error row offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ErrorAction {
    Fix(QuickFix),
    Locate,
    OpenFile(PathBuf),
    GoToLine,
}

/// A missing, unreadable or circular include.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncludeFailure {
    pub loc: SourceLoc,
    pub path: String,
    pub looked_in: Option<PathBuf>,
    pub message: String,
}

/// Replace a span of a line with the suggested text ("did you mean …").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickFix {
    pub loc: SourceLoc,
    /// Character range on the line.
    pub chars: Range<usize>,
    pub replacement: String,
    /// How many times the same fix applies (Fix all N).
    pub count: usize,
}

/// A hint about the source that is not an assembler diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lint {
    pub kind: LintKind,
    pub loc: SourceLoc,
    pub text: String,
    pub fix: Option<String>,
}

/// The lints of WA §2.4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LintKind {
    UnusedLabel,
    DelaySlot,
    KernelRegister,
}

/// The results of checking the source while it is typed (WA §2.3).
#[derive(Clone, Debug, Default)]
pub struct LiveState {
    /// The revision checked (meaningful once `Document::live_checked_at` is
    /// `Some`: revision 0 is a document's first text).
    pub revision: u64,
    pub diagnostics: Vec<Diagnostic>,
    pub files: Vec<SourceFile>,
    pub symbols: Vec<Symbol>,
    pub lints: Vec<Lint>,
    pub took: Duration,
    /// A check is queued or running.
    pub pending: bool,
}

/// One row of the Problems tab.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub severity: Severity,
    pub loc: SourceLoc,
    pub column: Option<u32>,
    pub text: String,
    pub source_line: String,
    pub fix: Option<ProblemFix>,
    pub lint: Option<LintKind>,
}

/// What a problem row offers.
#[derive(Clone, Debug, PartialEq)]
pub enum ProblemFix {
    Quick(QuickFix),
    FixAll(QuickFix),
    OpenFile(SourceLoc),
    Text(String),
}

/// The problems shown while writing, with their counts.
#[derive(Clone, Debug, Default)]
pub struct ProblemView {
    pub problems: Vec<Problem>,
    pub errors: usize,
    pub warnings: usize,
    /// From the live check (else from the last build).
    pub from_live: bool,
    pub checked_at: Option<SystemTime>,
}

/// Messages of the assembler's `.include` failures.
const MISSING_INCLUDE: &str = "cannot read included file '";
const CIRCULAR_INCLUDE: &str = "circular '.include': '";
const TOO_MANY_INCLUDES: &str = "too many included files";

impl BuildReport {
    /// The report of an assembly. `report` is the assembler's report (its
    /// `program` may already have been taken: `program` is the one loaded),
    /// `doc_dir` the folder of the document, for the "looked in" folder of
    /// a missing include. Quick fixes for the main file need its text: see
    /// [`BuildReport::with_source`].
    pub fn build(
        report: &AsmReport,
        program: Option<Arc<Program>>,
        took: Duration,
        revision: u64,
        file_name: &str,
        when: SystemTime,
        doc_dir: Option<&Path>,
    ) -> BuildReport {
        let symbols = match (&program, report.symbols.is_empty()) {
            (Some(p), true) => p.symbols.clone(),
            _ => report.symbols.clone(),
        };
        let data_items = match (&program, report.data_items.is_empty()) {
            (Some(p), true) => p.data_items.clone(),
            _ => report.data_items.clone(),
        };
        let diagnostics = report.diagnostics.clone();
        let mut stats = BuildStats {
            labels: symbols.len(),
            includes: report.files.len().saturating_sub(1),
            first_error_line: diagnostics.iter().find(|d| d.is_error()).map(|d| d.loc),
            ..BuildStats::default()
        };
        let mut mix = [
            (MixKind::ArithLogic, 0),
            (MixKind::LoadStore, 0),
            (MixKind::BranchJump, 0),
            (MixKind::Syscall, 0),
            (MixKind::Float, 0),
        ];
        if let Some(p) = &program {
            program_stats(p, &mut stats);
            for op in p.text.iter().filter_map(|e| decode(e.word)).map(|i| i.op) {
                let kind = MixKind::of(op);
                if let Some(slot) = mix.iter_mut().find(|(k, _)| *k == kind) {
                    slot.1 += 1;
                }
            }
        }
        let include_failures: Vec<IncludeFailure> =
            diagnostics.iter().filter(|d| d.is_error()).filter_map(|d| include_failure(d, doc_dir)).collect();
        let errors = classify_errors(&diagnostics, &include_failures, &report.files);
        BuildReport {
            when,
            took,
            revision,
            file_name: file_name.to_string(),
            files: report.files.clone(),
            outcome: if program.is_some() { Outcome::Ok } else { Outcome::Failed },
            diagnostics,
            program,
            symbols,
            data_items,
            stats,
            mix,
            errors,
            include_failures,
        }
    }

    /// Add the quick fixes of the main file's errors, read from `main` (the
    /// text that was assembled): each error whose message suggests a
    /// replacement ("did you mean 'X'") gets its [`QuickFix`], with `count`
    /// = how many errors have the same message and replacement, and the
    /// action [`ErrorAction::Fix`]. Follow-on errors get none (fixing the
    /// include fixes them).
    pub fn with_source(mut self, main: &str) -> BuildReport {
        let lines: Vec<&str> = main.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
        for e in &mut self.errors {
            let d = &self.diagnostics[e.diag_index];
            e.quick_fix = None;
            if d.loc.file != 0 || e.kind == ErrorKind::FollowOn {
                continue;
            }
            let Some(line) = (d.loc.line as usize).checked_sub(1).and_then(|i| lines.get(i)) else { continue };
            e.quick_fix = quickfix::extract(&d.message, line, d.loc, d.column);
        }
        let key =
            |e: &ErrorEntry, f: &QuickFix| (self.diagnostics[e.diag_index].message.clone(), f.replacement.clone());
        let mut counts: HashMap<(String, String), usize> = HashMap::new();
        for e in &self.errors {
            if let Some(f) = &e.quick_fix {
                *counts.entry(key(e, f)).or_default() += 1;
            }
        }
        let counted: Vec<Option<usize>> =
            self.errors.iter().map(|e| e.quick_fix.as_ref().map(|f| counts[&key(e, f)])).collect();
        for (e, count) in self.errors.iter_mut().zip(counted) {
            match (&mut e.quick_fix, count) {
                (Some(f), Some(count)) => {
                    f.count = count;
                    if matches!(e.action, ErrorAction::GoToLine | ErrorAction::Fix(_)) {
                        e.action = ErrorAction::Fix(f.clone());
                    }
                }
                _ if matches!(e.action, ErrorAction::Fix(_)) => e.action = ErrorAction::GoToLine,
                _ => {}
            }
        }
        self
    }

    /// Assembler errors (follow-on errors included).
    pub fn error_count(&self) -> usize {
        self.diagnostics.iter().filter(|d| d.is_error()).count()
    }

    /// Assembler warnings.
    pub fn warning_count(&self) -> usize {
        self.diagnostics.len() - self.error_count()
    }

    /// Errors that only follow from a failed include.
    pub fn follow_on_count(&self) -> usize {
        self.errors.iter().filter(|e| e.kind == ErrorKind::FollowOn).count()
    }
}

impl MixKind {
    /// The bucket of an instruction.
    pub fn of(op: Op) -> MixKind {
        match op.category() {
            Category::Arithmetic
            | Category::MulDiv
            | Category::Logical
            | Category::Shift
            | Category::Compare
            | Category::CondMove
            | Category::BitManip => MixKind::ArithLogic,
            Category::Load | Category::Store => MixKind::LoadStore,
            Category::Branch | Category::Jump => MixKind::BranchJump,
            Category::System | Category::Trap => MixKind::Syscall,
            Category::FpArith
            | Category::FpConvert
            | Category::FpCompare
            | Category::FpBranch
            | Category::FpMove
            | Category::FpLoadStore => MixKind::Float,
        }
    }

    /// The label of the Report's mix row (WA §5.4.1).
    pub fn label(self) -> &'static str {
        match self {
            MixKind::ArithLogic => "Arithmetic / logic",
            MixKind::LoadStore => "Load / store",
            MixKind::BranchJump => "Branch / jump",
            MixKind::Syscall => "Syscall",
            MixKind::Float => "Floating point",
        }
    }
}

/// The counts that need the assembled program.
fn program_stats(p: &Program, stats: &mut BuildStats) {
    stats.instructions = p.instruction_count();
    stats.data_bytes = p.data_size();
    stats.text_range = p.user_text_range();
    stats.ktext_words = p.text.iter().filter(|e| Segment::of(e.addr) == Segment::KText).count();
    // Pseudo-instructions, by mnemonic in order of first use.
    let mut mnemonics: Vec<(String, usize)> = Vec::new();
    for e in p.text.iter().filter(|e| e.expansion_index == 0) {
        if source_kind(e, decode(e.word).map(|i| i.op)) != SourceKind::Pseudo {
            continue;
        }
        stats.pseudo_ops += 1;
        stats.real_from_pseudo += usize::from(e.expansion_len.max(1));
        let mn = split_mnemonic(e.source.trim_start()).0.to_ascii_lowercase();
        match mnemonics.iter_mut().find(|(m, _)| *m == mn) {
            Some((_, n)) => *n += 1,
            None => mnemonics.push((mn, 1)),
        }
    }
    mnemonics.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    stats.pseudo_mnemonics = mnemonics.into_iter().take(3).map(|(m, _)| m).collect();
    // Procedures: labels called with jal / bal / bgezal / bltzal.
    let mut targets = BTreeSet::new();
    for e in &p.text {
        let Some(i) = decode(e.word) else { continue };
        let next = e.addr.wrapping_add(4);
        let target = match i.op {
            Op::Jal => (next & 0xF000_0000) | (i.target() << 2),
            Op::Bgezal | Op::Bltzal => next.wrapping_add((i.simm() << 2) as u32),
            _ => continue,
        };
        if p.label_at(target).is_some() {
            targets.insert(target);
        }
    }
    stats.procedures = targets.len();
}

/// The include failure an error reports, if it is one.
fn include_failure(d: &Diagnostic, doc_dir: Option<&Path>) -> Option<IncludeFailure> {
    let m = d.message.as_str();
    let (path, looked_in) = if let Some(rest) = m.strip_prefix(MISSING_INCLUDE) {
        let path = rest.find("': ").map_or(rest.trim_end_matches('\''), |i| &rest[..i]);
        let p = Path::new(path);
        let parent = p.parent().filter(|d| !d.as_os_str().is_empty());
        let looked_in = if p.is_absolute() {
            parent.map(Path::to_path_buf)
        } else {
            doc_dir.map(|dir| parent.map_or_else(|| dir.to_path_buf(), |sub| dir.join(sub)))
        };
        (path.to_string(), looked_in)
    } else if let Some(rest) = m.strip_prefix(CIRCULAR_INCLUDE) {
        (rest.split('\'').next().unwrap_or_default().to_string(), None)
    } else if m.starts_with(TOO_MANY_INCLUDES) {
        (String::new(), None)
    } else {
        return None;
    };
    Some(IncludeFailure { loc: d.loc, path, looked_in, message: d.message.clone() })
}

/// Whether an error is likely caused by a failed include (WA §2.2): it comes
/// later in the same file and names something the include would define (an
/// unknown instruction, an undefined label). A message that suggests a
/// replacement ("did you mean 'X'") names something close to what the
/// program does define, so it is a real typo, not a follow-on error.
fn is_follow_on(d: &Diagnostic, failures: &[IncludeFailure]) -> bool {
    let m = d.message.as_str();
    let undefined =
        m.starts_with("unknown instruction '") || (m.starts_with("label '") && m.contains("' is not defined"));
    undefined
        && quickfix::suggestion(m).is_none()
        && failures.iter().any(|f| f.loc.file == d.loc.file && d.loc.line > f.loc.line)
}

/// The error entries of a build: include failures first, then the other
/// errors in source order, then the follow-on errors.
fn classify_errors(diags: &[Diagnostic], failures: &[IncludeFailure], files: &[SourceFile]) -> Vec<ErrorEntry> {
    let mut first = Vec::new();
    let mut real = Vec::new();
    let mut follow = Vec::new();
    for (i, d) in diags.iter().enumerate().filter(|(_, d)| d.is_error()) {
        let in_include = d.loc.file != 0;
        let open_file = || {
            files
                .get(usize::from(d.loc.file))
                .and_then(|f| f.path.clone())
                .map_or(ErrorAction::GoToLine, ErrorAction::OpenFile)
        };
        let entry = |kind, action| ErrorEntry { diag_index: i, kind, quick_fix: None, action };
        if failures.iter().any(|f| f.loc == d.loc && f.message == d.message) {
            let action = if in_include {
                open_file()
            } else if d.message.starts_with(MISSING_INCLUDE) {
                ErrorAction::Locate
            } else {
                ErrorAction::GoToLine
            };
            first.push(entry(ErrorKind::Error, action));
        } else {
            let action = if in_include { open_file() } else { ErrorAction::GoToLine };
            if is_follow_on(d, failures) {
                follow.push(entry(ErrorKind::FollowOn, action));
            } else {
                real.push(entry(ErrorKind::Error, action));
            }
        }
    }
    first.extend(real);
    first.extend(follow);
    first
}

#[cfg(test)]
mod tests;
