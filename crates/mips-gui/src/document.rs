//! The source document being edited.

use mips_core::Diagnostic;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

pub const UNTITLED: &str = "untitled.asm";

/// Source of [`Document::id`]s.
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// The open assembly source file.
#[derive(Debug, Default)]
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
}

impl Document {
    pub fn new(text: String, path: Option<PathBuf>) -> Self {
        Self { id: NEXT_ID.fetch_add(1, Ordering::Relaxed), text, path, ..Default::default() }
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

    /// The source changed since it was last assembled (or never was).
    pub fn needs_assemble(&self) -> bool {
        self.assembled_revision != Some(self.revision)
    }

    /// Directory of the file, for `.include` and file syscalls.
    pub fn dir(&self) -> Option<PathBuf> {
        self.path.as_ref().and_then(|p| p.parent()).map(|p| p.to_path_buf())
    }
}
