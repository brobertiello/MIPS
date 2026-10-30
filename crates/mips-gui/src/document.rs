//! The source document being edited.

use crate::build_report::{BuildReport, LiveState, ProblemView};
use mips_core::Diagnostic;
use mips_core::syscalls::TextEncoding;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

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
        self.dirty = true;
        self.revision += 1;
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

    /// Changed-line hunks against the saved text (D23); `None` when unknown.
    pub fn unsaved_edits(&self) -> Option<u64> {
        // stub → WA-MODEL
        None
    }

    /// 1-based new-text line ranges changed since the last successful assembly.
    pub fn stale_hunks(&self) -> Vec<Range<u32>> {
        // stub → WA-MODEL
        Vec::new()
    }

    /// When the text first changed since it was saved.
    pub fn dirty_since(&self) -> Option<SystemTime> {
        // stub → WA-MODEL
        None
    }

    /// The problems shown while writing (WA §2.4).
    pub fn problems(&self) -> Arc<ProblemView> {
        // stub → WA-MODEL
        Arc::default()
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
}
