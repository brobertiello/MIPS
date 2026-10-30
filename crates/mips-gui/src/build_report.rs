//! The build report: what the last assembly produced (WA §2.2), plus the
//! problem and lint types the Write and Assemble surfaces share (WA §2.4).
//!
//! CONTRACTS declares the data types; WA-MODEL implements
//! [`BuildReport::build`] and the classifiers (stub → WA-MODEL).

use mips_core::assembler::AsmReport;
use mips_core::program::{DataItem, SourceFile, Symbol};
use mips_core::{Diagnostic, Program, Severity, SourceLoc};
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
    /// The revision checked (0 = none yet).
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

impl BuildReport {
    /// The report of an assembly.
    pub fn build(
        report: &AsmReport,
        program: Option<Arc<Program>>,
        took: Duration,
        revision: u64,
        file_name: &str,
        when: SystemTime,
        doc_dir: Option<&Path>,
    ) -> BuildReport {
        // stub → WA-MODEL: stats, mix, error classes and include failures.
        let _ = doc_dir;
        let symbols = program.as_ref().map(|p| p.symbols.clone()).unwrap_or_default();
        let data_items = program.as_ref().map(|p| p.data_items.clone()).unwrap_or_default();
        BuildReport {
            when,
            took,
            revision,
            file_name: file_name.to_string(),
            files: report.files.clone(),
            outcome: if program.is_some() { Outcome::Ok } else { Outcome::Failed },
            diagnostics: report.diagnostics.clone(),
            program,
            symbols,
            data_items,
            stats: BuildStats::default(),
            mix: [
                (MixKind::ArithLogic, 0),
                (MixKind::LoadStore, 0),
                (MixKind::BranchJump, 0),
                (MixKind::Syscall, 0),
                (MixKind::Float, 0),
            ],
            errors: Vec::new(),
            include_failures: Vec::new(),
        }
    }
}
