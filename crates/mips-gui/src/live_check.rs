//! Live checking: assembling the source in the background while it is edited (WA §2.3).

use crate::document::Document;
use mips_core::AsmOptions;
use std::time::Duration;

/// Debounces edits and checks the newest revision on a worker thread.
#[derive(Debug, Default)]
pub struct LiveChecker {
    /// Run jobs on the calling thread (tests).
    inline: bool,
}

impl LiveChecker {
    /// A checker with a worker thread.
    pub fn new() -> Self {
        Self { inline: false }
    }

    /// A checker that runs its jobs synchronously (tests).
    pub fn new_inline() -> Self {
        Self { inline: true }
    }

    /// Advance: start or collect a check; returns when to call again.
    pub fn tick(&mut self, doc: &mut Document, opts: &AsmOptions, enabled: bool, now: f64) -> Option<Duration> {
        // stub → WA-MODEL
        let _ = (self.inline, doc, opts, enabled, now);
        None
    }
}
