//! The source document being edited, and what is derived from it: unsaved
//! and stale edits (changed-line hunks, PLAN D23), the problems shown while
//! writing (WA §2.4) and the as-you-type check results (WA §2.3).

use crate::build_report::{BuildReport, LintKind, LiveState, Problem, ProblemFix, ProblemView, QuickFix};
use crate::files;
use crate::live_check::{LiveChecker, LiveKey};
use crate::quickfix;
use crate::text_diff;
use mips_core::syscalls::TextEncoding;
use mips_core::{AsmOptions, Diagnostic, Severity};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

pub const UNTITLED: &str = "untitled.asm";

/// Source of [`Document::id`]s.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The open assembly source file.
#[derive(Debug)]
pub struct Document {
    /// Identity of this document: every [`Document::new`] (New, Open, an
    /// example, a restored session) gets a different one, while edits and
    /// Save As keep it. Lets the editor tell a different file from a renamed one.
    pub id: u64,
    pub text: String,
    /// Where the file lives on disk (`None` until first saved).
    pub path: Option<PathBuf>,
    /// Modified since last load/save.
    pub dirty: bool,
    /// Incremented on every edit.
    pub revision: u64,
    /// `revision` at the time of the last successful assemble.
    pub assembled_revision: Option<u64>,
    /// Errors and warnings from the last assemble.
    pub diagnostics: Vec<Diagnostic>,
    /// The `.include`d files of the last assemble, with their modification
    /// times then: editing one on disk makes the program out of date too.
    pub includes: Vec<IncludedFile>,
    /// An `.include`d file changed on disk since the last assemble (see
    /// [`Document::check_includes`]).
    pub includes_changed: bool,
    // ---- WA §2.1 (not persisted)
    /// How the file was stored (`files::SourceText::encoding`).
    pub encoding: TextEncoding,
    /// Bytes were replaced with U+FFFD on open.
    pub lossy: bool,
    /// The file uses CRLF line endings (mirror of the shell's `LineEnding`).
    pub crlf: bool,
    pub opened_at: Option<SystemTime>,
    /// Last successful save (or open).
    pub saved_at: Option<SystemTime>,
    /// When the session draft was last stored.
    pub draft_saved_at: Option<SystemTime>,
    /// The text at the last open or save, for "{n} unsaved edits".
    pub saved_text: Option<Arc<str>>,
    /// The text at the last successful assembly, for the stale banner.
    pub assembled_text: Option<Arc<str>>,
    pub last_build: Option<Arc<BuildReport>>,
    /// As-you-type check results.
    pub live: LiveState,
    pub encoding_notice_dismissed: bool,
    /// D18: a failed assembly kept this older build loaded (`None`: nothing kept).
    pub kept_build_at: Option<SystemTime>,
    // ---- private: derived state
    /// When the text first changed since it was opened or saved ([`Document::dirty_since`]).
    dirty_at: Option<SystemTime>,
    /// When [`Document::live`] was last filled (a live check or an assembly).
    live_at: Option<SystemTime>,
    /// What [`Document::live`] was computed for.
    live_key: Option<LiveKey>,
    /// Bumped whenever [`Document::live`] is replaced (cache key).
    live_gen: u64,
    /// The settings `problems()` follows (`live_check`, `lint_hints`).
    problem_options: ProblemOptions,
    /// Checks this document while it is edited (WA §2.3).
    checker: LiveChecker,
    /// Per-revision caches of the derived values.
    cache: Mutex<DocCache>,
}

/// The settings that decide what [`Document::problems`] shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProblemOptions {
    live_check: bool,
    lint_hints: bool,
}

impl Default for ProblemOptions {
    fn default() -> Self {
        Self { live_check: true, lint_hints: true }
    }
}

/// What [`ProblemView`] was built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ProblemsKey {
    revision: u64,
    live_gen: u64,
    options: ProblemOptions,
    from_live: bool,
    /// Identity of `diagnostics` (address, length): the shell replaces the vector.
    diagnostics: (usize, usize),
    /// Identity of `last_build`.
    build: usize,
}

/// (revision, address of the text compared with) for the diff caches.
type DiffKey = (u64, usize);

/// Values worked out once per revision.
#[derive(Debug, Default)]
struct DocCache {
    /// Unsaved edits against the saved text.
    unsaved: Option<(DiffKey, u64)>,
    /// Stale hunks against the assembled text.
    stale: Option<(DiffKey, Vec<Range<u32>>)>,
    problems: Option<(ProblemsKey, Arc<ProblemView>)>,
}

/// Address of an optional shared text, as a cache key.
fn text_id(text: Option<&Arc<str>>) -> usize {
    text.map_or(0, |t| Arc::as_ptr(t).cast::<u8>() as usize)
}

impl Default for Document {
    fn default() -> Self {
        Self {
            id: 0,
            text: String::new(),
            path: None,
            dirty: false,
            revision: 0,
            assembled_revision: None,
            diagnostics: Vec::new(),
            includes: Vec::new(),
            includes_changed: false,
            encoding: TextEncoding::Utf8,
            lossy: false,
            crlf: false,
            opened_at: None,
            saved_at: None,
            draft_saved_at: None,
            saved_text: None,
            assembled_text: None,
            last_build: None,
            live: LiveState::default(),
            encoding_notice_dismissed: false,
            kept_build_at: None,
            dirty_at: None,
            live_at: None,
            live_key: None,
            live_gen: 0,
            problem_options: ProblemOptions::default(),
            checker: LiveChecker::new(),
            cache: Mutex::new(DocCache::default()),
        }
    }
}

/// An `.include`d source file and when it was last modified at assembly time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncludedFile {
    pub path: PathBuf,
    /// `None` when the time could not be read (e.g. the file was missing).
    pub modified: Option<SystemTime>,
}

/// When `path` was last modified, if that can be read.
pub fn modified_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Document {
    pub fn new(text: String, path: Option<PathBuf>) -> Self {
        Self { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), text, path, ..Default::default() }
    }

    /// Remember the `.include`d files of an assembly (and when each was
    /// modified), so later changes to them are noticed.
    pub fn record_includes(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        self.includes = paths.into_iter().map(|path| IncludedFile { modified: modified_time(&path), path }).collect();
        self.includes_changed = false;
    }

    /// Look at the `.include`d files on disk; returns the ones that changed
    /// since the last assemble (and were not reported before). From then on
    /// [`Document::needs_assemble`] is true.
    pub fn check_includes(&mut self) -> Vec<PathBuf> {
        if self.includes_changed {
            return Vec::new();
        }
        let changed = self.changed_includes();
        self.includes_changed = !changed.is_empty();
        changed
    }

    /// The `.include`d files that changed on disk since the last assemble.
    pub fn changed_includes(&self) -> Vec<PathBuf> {
        self.includes.iter().filter(|f| modified_time(&f.path) != f.modified).map(|f| f.path.clone()).collect()
    }

    /// Call after any change to `text`.
    pub fn mark_edited(&mut self) {
        if !self.dirty {
            self.dirty_at = Some(SystemTime::now());
        }
        self.dirty = true;
        self.revision += 1;
    }

    /// The text was written to its file (or the file was just opened) at `at`:
    /// it is clean, and unsaved edits count from here.
    pub fn mark_saved(&mut self, at: SystemTime) {
        self.dirty = false;
        self.dirty_at = None;
        self.saved_at = Some(at);
        self.saved_text = Some(self.text.as_str().into());
    }

    /// File name for titles and diagnostics.
    pub fn file_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| UNTITLED.to_string())
    }

    /// Window/tab title, with a `•` when there are unsaved changes.
    pub fn title(&self) -> String {
        if self.dirty { format!("{} •", self.file_name()) } else { self.file_name() }
    }

    /// The source changed since it was last assembled (or never was), or one
    /// of its `.include`d files changed on disk (once [`Document::check_includes`] saw it).
    pub fn needs_assemble(&self) -> bool {
        self.assembled_revision != Some(self.revision) || self.includes_changed
    }

    /// Directory of the file, for `.include` and file syscalls.
    pub fn dir(&self) -> Option<PathBuf> {
        self.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf())
    }

    /// Changed-line hunks against the saved text (D23): `Some(0)` when the
    /// document is clean, `None` when it is dirty and its saved text is
    /// unknown (never saved, or a restored draft). Cached per revision.
    pub fn unsaved_edits(&self) -> Option<u64> {
        if !self.dirty {
            return Some(0);
        }
        let saved = self.saved_text.as_ref()?;
        let key = (self.revision, text_id(Some(saved)));
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, n)) = cache.unsaved
            && k == key
        {
            return Some(n);
        }
        let n = text_diff::line_hunks(saved, &self.text).len() as u64;
        cache.unsaved = Some((key, n));
        Some(n)
    }

    /// 1-based new-text line ranges changed since the last successful
    /// assembly (`assembled_text`); a deletion is an empty range at the line
    /// that follows it. Empty when nothing was assembled. Cached per revision.
    pub fn stale_hunks(&self) -> Vec<Range<u32>> {
        let Some(assembled) = self.assembled_text.as_ref() else { return Vec::new() };
        let key = (self.revision, text_id(Some(assembled)));
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, hunks)) = &cache.stale
            && *k == key
        {
            return hunks.clone();
        }
        let hunks: Vec<Range<u32>> = text_diff::line_hunks(assembled, &self.text)
            .into_iter()
            .map(|h| h.new.start.saturating_add(1)..h.new.end.saturating_add(1))
            .collect();
        cache.stale = Some((key, hunks.clone()));
        hunks
    }

    /// When the text first changed since it was opened or saved (`None` when
    /// clean, or when that is unknown, e.g. for a restored draft).
    pub fn dirty_since(&self) -> Option<SystemTime> {
        if self.dirty { self.dirty_at } else { None }
    }

    /// The problems shown while writing (WA §2.4): the assembler's
    /// diagnostics (from the live check when it is on and has run, else from
    /// the last assembly) plus the lints, sorted by (file, line, column).
    /// Cached per revision.
    ///
    /// Counting (the Write footer and the Problems chips): `errors` =
    /// assembler errors; `warnings` = assembler warnings plus every lint shown,
    /// where all delay-slot lints together are one card (×N) and count once
    /// (WA §2.4: grouped "to limit noise"; boards WbWrite / DockWriteProblems).
    /// Every occurrence is still in `problems`, so `problems.len()` can be
    /// larger than `errors + warnings`. The visual "warnings" outcome of the
    /// Assemble stage uses the build's assembler warnings only.
    pub fn problems(&self) -> Arc<ProblemView> {
        let from_live = self.problem_options.live_check && self.live_at.is_some();
        let key = ProblemsKey {
            revision: self.revision,
            live_gen: self.live_gen,
            options: self.problem_options,
            from_live,
            diagnostics: (self.diagnostics.as_ptr() as usize, self.diagnostics.len()),
            build: self.last_build.as_ref().map_or(0, |b| Arc::as_ptr(b) as usize),
        };
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((k, view)) = &cache.problems
            && *k == key
        {
            return Arc::clone(view);
        }
        let view = Arc::new(self.build_problems(from_live));
        cache.problems = Some((key, Arc::clone(&view)));
        view
    }

    fn build_problems(&self, from_live: bool) -> ProblemView {
        let (diags, files) = if from_live {
            (&self.live.diagnostics, self.live.files.as_slice())
        } else {
            (&self.diagnostics, self.last_build.as_ref().map_or(&[][..], |b| b.files.as_slice()))
        };
        let lints: &[crate::build_report::Lint] = if self.problem_options.lint_hints { &self.live.lints } else { &[] };
        let main: Vec<&str> = self.text.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect();
        let mut included: HashMap<u16, Vec<String>> = HashMap::new();
        let mut source_line = |file: u16, line: u32| -> String {
            let i = (line as usize).wrapping_sub(1);
            if file == 0 {
                return main.get(i).map_or_else(String::new, |l| l.trim().to_string());
            }
            let lines = included.entry(file).or_insert_with(|| {
                files
                    .get(usize::from(file))
                    .and_then(|f| f.path.as_deref())
                    .and_then(|p| files::read_source(p).ok())
                    .map(|src| src.text.lines().map(str::to_string).collect())
                    .unwrap_or_default()
            });
            lines.get(i).map_or_else(String::new, |l| l.trim().to_string())
        };
        // Quick fixes of the main file, counted by (message, replacement).
        let fixes: Vec<Option<QuickFix>> = diags
            .iter()
            .map(|d| {
                let line = main.get((d.loc.line as usize).wrapping_sub(1)).filter(|_| d.loc.file == 0)?;
                quickfix::extract(&d.message, line, d.loc, d.column)
            })
            .collect();
        let mut counts: HashMap<(&str, &str), usize> = HashMap::new();
        for (d, f) in diags.iter().zip(&fixes) {
            if let Some(f) = f {
                *counts.entry((d.message.as_str(), f.replacement.as_str())).or_default() += 1;
            }
        }
        let mut problems: Vec<Problem> = Vec::with_capacity(diags.len() + lints.len());
        for (d, f) in diags.iter().zip(&fixes) {
            let fix = match f {
                Some(f) => {
                    let count = counts[&(d.message.as_str(), f.replacement.as_str())];
                    let f = QuickFix { count, ..f.clone() };
                    Some(if count > 1 { ProblemFix::FixAll(f) } else { ProblemFix::Quick(f) })
                }
                None if d.loc.file != 0 => Some(ProblemFix::OpenFile(d.loc)),
                None => None,
            };
            problems.push(Problem {
                severity: d.severity,
                loc: d.loc,
                column: d.column,
                text: d.message.clone(),
                source_line: source_line(d.loc.file, d.loc.line),
                fix,
                lint: None,
            });
        }
        for l in lints {
            problems.push(Problem {
                severity: Severity::Warning,
                loc: l.loc,
                column: None,
                text: l.text.clone(),
                source_line: source_line(l.loc.file, l.loc.line),
                fix: l.fix.clone().map(ProblemFix::Text),
                lint: Some(l.kind),
            });
        }
        problems.sort_by_key(|p| (p.loc.file, p.loc.line, p.column.unwrap_or(0)));
        let errors = diags.iter().filter(|d| d.is_error()).count();
        // Every delay-slot occurrence is listed (for its ×N card), but the
        // group is one card, so it counts once.
        let delay_slots = lints.iter().filter(|l| l.kind == LintKind::DelaySlot).count();
        let lint_warnings = lints.len() - delay_slots + usize::from(delay_slots > 0);
        ProblemView {
            errors,
            warnings: diags.len() - errors + lint_warnings,
            problems,
            from_live,
            checked_at: if from_live { self.live_at } else { self.last_build.as_ref().map(|b| b.when) },
        }
    }

    // ------------------------------------------------------------ live checking

    /// Follow the settings that decide what [`Document::problems`] shows
    /// (`settings.live_check`, `settings.lint_hints`); the shell calls it
    /// every frame.
    pub fn set_problem_options(&mut self, live_check: bool, lint_hints: bool) {
        self.problem_options = ProblemOptions { live_check, lint_hints };
    }

    /// Whether the lints are shown (`settings.lint_hints`, as last set).
    pub fn lint_hints(&self) -> bool {
        self.problem_options.lint_hints
    }

    /// Replace the as-you-type results: `live` was computed for `key` (a
    /// live check, or an assembly of that revision) at `at`.
    pub fn set_live(&mut self, live: LiveState, key: LiveKey, at: SystemTime) {
        self.live = live;
        self.live_key = Some(key);
        self.live_at = Some(at);
        self.live_gen += 1;
    }

    /// What [`Document::live`] was computed for, once it has results.
    pub fn live_key(&self) -> Option<&LiveKey> {
        self.live_key.as_ref()
    }

    /// When [`Document::live`] was last filled (`None` before the first check or assembly).
    pub fn live_checked_at(&self) -> Option<SystemTime> {
        self.live_at
    }

    /// Advance this document's live check ([`LiveChecker::tick`]); returns
    /// when to call again.
    pub fn tick_live_check(&mut self, opts: &AsmOptions, enabled: bool, now: f64) -> Option<Duration> {
        let mut checker = std::mem::take(&mut self.checker);
        let again = checker.tick(self, opts, enabled, now);
        self.checker = checker;
        again
    }

    /// The live checker of this document (tests count its jobs).
    #[cfg(test)]
    pub fn live_checker(&self) -> &LiveChecker {
        &self.checker
    }

    /// Replace the live checker (tests use [`LiveChecker::new_inline`]).
    #[cfg(test)]
    pub fn set_live_checker(&mut self, checker: LiveChecker) {
        self.checker = checker;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_an_included_file_on_disk_makes_the_program_stale() {
        let dir = std::env::temp_dir().join(format!("mips-gui-doc-includes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let lib = dir.join("lib.asm");
        std::fs::write(&lib, "nop\n").unwrap();
        let mut doc = Document::new("main: nop\n".into(), Some(dir.join("main.asm")));
        doc.assembled_revision = Some(doc.revision);
        doc.record_includes([lib.clone()]);
        assert!(!doc.needs_assemble());
        assert!(doc.check_includes().is_empty(), "unchanged");
        // Rewrite it with a different modification time.
        let later = doc.includes[0].modified.unwrap() + std::time::Duration::from_secs(5);
        std::fs::write(&lib, "addi $t0, $t0, 1\n").unwrap();
        std::fs::File::options().write(true).open(&lib).unwrap().set_modified(later).unwrap();
        assert_eq!(doc.check_includes(), vec![lib.clone()], "reported once");
        assert!(doc.needs_assemble());
        assert!(doc.check_includes().is_empty(), "not reported again");
        assert_eq!(doc.changed_includes(), vec![lib.clone()]);
        // Assembling again records the new time.
        doc.record_includes([lib.clone()]);
        assert!(!doc.needs_assemble());
        // A file that disappears counts as changed.
        std::fs::remove_file(&lib).unwrap();
        assert_eq!(doc.check_includes(), vec![lib]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn edit(doc: &mut Document, text: &str) {
        doc.text = text.to_string();
        doc.mark_edited();
    }

    #[test]
    fn unsaved_edits_count_changed_line_hunks() {
        let mut doc = Document::new("a\nb\nc\nd\ne\n".into(), None);
        assert_eq!(doc.unsaved_edits(), Some(0), "clean");
        edit(&mut doc, "a\nB\nc\nd\ne\n");
        assert_eq!(doc.unsaved_edits(), None, "never saved: unknown");
        doc.mark_saved(SystemTime::now());
        assert_eq!((doc.unsaved_edits(), doc.dirty), (Some(0), false));
        // Two separate places, one of them two lines long: two edits.
        edit(&mut doc, "a\nB\nC\nD\ne\nf\n");
        assert_eq!(doc.unsaved_edits(), Some(2));
        assert_eq!(doc.unsaved_edits(), Some(2), "cached");
        // Undoing back to the saved text: no edits, though still marked dirty.
        edit(&mut doc, "a\nB\nc\nd\ne\n");
        assert!(doc.dirty);
        assert_eq!(doc.unsaved_edits(), Some(0));
    }

    #[test]
    fn stale_hunks_are_one_based_new_lines() {
        let mut doc = Document::new("a\nb\nc\nd\n".into(), None);
        assert!(doc.stale_hunks().is_empty(), "nothing assembled");
        doc.assembled_text = Some(doc.text.as_str().into());
        assert!(doc.stale_hunks().is_empty());
        edit(&mut doc, "a\nX\nc\n");
        assert_eq!(doc.stale_hunks(), vec![2..3, 4..4], "line 2 changed, line 4 deleted");
        edit(&mut doc, "a\nX\nc\nd\n");
        assert_eq!(doc.stale_hunks(), vec![2..3]);
        // A new assembly is the new baseline.
        doc.assembled_text = Some(doc.text.as_str().into());
        assert!(doc.stale_hunks().is_empty());
    }

    #[test]
    fn dirty_since_is_the_first_edit_after_a_save() {
        let mut doc = Document::new("a\n".into(), None);
        assert_eq!(doc.dirty_since(), None);
        let before = SystemTime::now();
        edit(&mut doc, "b\n");
        let first = doc.dirty_since().expect("dirty");
        assert!(first >= before);
        edit(&mut doc, "c\n");
        assert_eq!(doc.dirty_since(), Some(first), "the first edit counts");
        doc.mark_saved(SystemTime::now());
        assert_eq!(doc.dirty_since(), None);
        // A restored draft is dirty since an unknown time.
        let mut draft = Document::new("x\n".into(), None);
        draft.dirty = true;
        assert_eq!(draft.dirty_since(), None);
    }

    fn diag(severity: Severity, line: u32, column: Option<u32>, message: &str) -> Diagnostic {
        Diagnostic { severity, loc: mips_core::SourceLoc::new(0, line), column, message: message.into() }
    }

    fn lint(kind: crate::build_report::LintKind, line: u32) -> crate::build_report::Lint {
        crate::build_report::Lint {
            kind,
            loc: mips_core::SourceLoc::new(0, line),
            text: format!("lint on {line}"),
            fix: Some("do this".into()),
        }
    }

    fn live_key(doc: &Document) -> LiveKey {
        LiveKey { revision: doc.revision, opts: AsmOptions::default(), lints: true }
    }

    /// WA §2.4: the delay-slot lints are one card (×N), so they count once.
    #[test]
    fn delay_slot_lints_count_as_one_warning() {
        let mut doc = Document::new("a\nb\nc\nd\n".into(), None);
        let lints = vec![
            lint(LintKind::DelaySlot, 1),
            lint(LintKind::DelaySlot, 2),
            lint(LintKind::DelaySlot, 3),
            lint(LintKind::UnusedLabel, 4),
        ];
        let live = LiveState { lints, ..LiveState::default() };
        let key = live_key(&doc);
        doc.set_live(live, key, SystemTime::now());
        let view = doc.problems();
        assert_eq!(view.problems.len(), 4, "every occurrence is listed");
        assert_eq!((view.errors, view.warnings), (0, 2), "one delay-slot card + one unused label");
    }

    #[test]
    fn problems_merge_diagnostics_and_lints() {
        let src = "main: jal fac\n      jal fac\nfact: lw $t0, 0($sp)\n      jal fac\n";
        let mut doc = Document::new(src.into(), None);
        let undefined = "label 'fac' is not defined - did you mean 'fact'?";
        // Before any check: the last assembly's diagnostics (here: none).
        assert!(doc.problems().problems.is_empty());
        assert!(!doc.problems().from_live);
        let live = LiveState {
            revision: doc.revision,
            diagnostics: vec![
                diag(Severity::Error, 1, Some(11), undefined),
                diag(Severity::Error, 2, Some(11), undefined),
                diag(Severity::Warning, 3, None, "some warning"),
                diag(Severity::Error, 4, Some(11), "label 'fac' is not defined - did you mean 'fact'?"),
            ],
            lints: vec![lint(LintKind::UnusedLabel, 3), lint(LintKind::DelaySlot, 1)],
            ..LiveState::default()
        };
        let key = live_key(&doc);
        doc.set_live(live, key, SystemTime::now());
        let view = doc.problems();
        assert!(view.from_live && view.checked_at.is_some());
        assert_eq!((view.errors, view.warnings), (3, 3), "warnings: 1 from the assembler + 2 lints");
        let rows: Vec<(u32, Severity, Option<LintKind>)> =
            view.problems.iter().map(|p| (p.loc.line, p.severity, p.lint)).collect();
        assert_eq!(
            rows,
            vec![
                (1, Severity::Warning, Some(LintKind::DelaySlot)),
                (1, Severity::Error, None),
                (2, Severity::Error, None),
                (3, Severity::Warning, None),
                (3, Severity::Warning, Some(LintKind::UnusedLabel)),
                (4, Severity::Error, None),
            ]
        );
        let err = &view.problems[1];
        assert_eq!(err.source_line, "main: jal fac");
        assert_eq!(err.text, undefined, "the assembler's text, verbatim");
        match &err.fix {
            Some(ProblemFix::FixAll(f)) => {
                assert_eq!((f.replacement.as_str(), f.count, f.chars.clone()), ("fact", 3, 10..13))
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(view.problems[0].fix, Some(ProblemFix::Text("do this".into())));
        assert_eq!(view.problems[3].fix, None);
        assert!(Arc::ptr_eq(&view, &doc.problems()), "cached");
        // Extra checks off: the lints go, the counts follow.
        doc.set_problem_options(true, false);
        assert_eq!((doc.problems().errors, doc.problems().warnings), (3, 1));
        // Live checking off: the last assembly's diagnostics instead.
        doc.set_problem_options(false, true);
        doc.diagnostics = vec![diag(Severity::Error, 2, Some(7), "unknown instruction 'jal'")];
        let view = doc.problems();
        assert!(!view.from_live);
        assert_eq!((view.errors, view.warnings), (1, 2));
        assert_eq!(view.problems.iter().filter(|p| p.lint.is_none()).count(), 1);
    }

    #[test]
    fn problems_in_included_files_offer_to_open_them() {
        let dir = std::env::temp_dir().join(format!("mips-gui-doc-problems-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.asm"), "# lib\n   bogus $t0\n").unwrap();
        let mut doc = Document::new("  .include \"lib.asm\"\n".into(), Some(dir.join("main.asm")));
        let loc = mips_core::SourceLoc::new(1, 2);
        let live = LiveState {
            diagnostics: vec![Diagnostic {
                severity: Severity::Error,
                loc,
                column: Some(4),
                message: "unknown instruction 'bogus'".into(),
            }],
            files: vec![
                mips_core::program::SourceFile { name: "main.asm".into(), path: Some(dir.join("main.asm")) },
                mips_core::program::SourceFile { name: "lib.asm".into(), path: Some(dir.join("lib.asm")) },
            ],
            ..LiveState::default()
        };
        let key = live_key(&doc);
        doc.set_live(live, key, SystemTime::now());
        let view = doc.problems();
        assert_eq!(view.problems[0].fix, Some(ProblemFix::OpenFile(loc)));
        assert_eq!(view.problems[0].source_line, "bogus $t0", "read from the included file");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
