//! The Messages log: entries, their kinds, repeat counting and the size cap.

use crate::run_loop::group_thousands;
use mips_core::{ExceptionCause, SourceLoc};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogKind {
    Info,
    Success,
    Warning,
    Error,
    /// Messages produced while the program runs (exceptions, halts).
    Runtime,
}

/// Local time of day of a log entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogTime {
    pub h: u8,
    pub m: u8,
    pub s: u8,
}

/// What produced a log entry.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum LogSource {
    #[default]
    General,
    Assemble,
    Run,
    File,
    Edit,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub kind: LogKind,
    pub text: String,
    /// Source location to jump to when clicked.
    pub loc: Option<SourceLoc>,
    /// How many times in a row this message occurred (1 = once); shown as "x N".
    pub repeat: u64,
    /// When it was logged (local time), once known.
    pub time: Option<LogTime>,
    /// What produced it.
    pub source: LogSource,
    /// A short label shown before the text, if any.
    pub label: Option<&'static str>,
    /// The file it concerns, if any.
    pub file: Option<Arc<str>>,
}

impl LogEntry {
    /// An entry that occurred once.
    pub fn new(kind: LogKind, text: impl Into<String>, loc: Option<SourceLoc>) -> Self {
        Self {
            kind,
            text: text.into(),
            loc,
            repeat: 1,
            time: None,
            source: LogSource::General,
            label: None,
            file: None,
        }
    }
}

/// Most entries the Messages log keeps. When it is full the oldest entries
/// are dropped, and the first entry says how many.
pub const MAX_LOG_ENTRIES: usize = 10_000;

/// Entries dropped at once when the log is full (in batches, so that adding
/// to a full log stays cheap).
const LOG_DROP_BATCH: usize = MAX_LOG_ENTRIES / 10;

/// What makes two consecutive runtime events "the same", so that the second
/// only counts a repeat of the first (see [`MessageLog::push_repeating`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepeatKey {
    /// An exception or interrupt with this cause, taken at this PC.
    Exception(ExceptionCause, u32),
    /// A runtime note with exactly this text.
    Note(String),
}

/// The Messages panel log.
#[derive(Clone, Debug, Default)]
pub struct MessageLog {
    pub entries: Vec<LogEntry>,
    /// Incremented whenever entries are added, removed or rewritten (lets the
    /// panel auto-scroll). Not changed when only the last entry's repeat count grows.
    pub generation: u64,
    /// Incremented by every [`MessageLog::clear`].
    pub clears: u64,
    /// Entries dropped since the last clear because the log was full. While
    /// it is non-zero, `entries[0]` is the note that says so.
    pub dropped: u64,
    /// The event the last entry was logged for, while repeats of it may be merged into it.
    last_key: Option<RepeatKey>,
}

impl MessageLog {
    pub fn push(&mut self, kind: LogKind, text: impl Into<String>) {
        self.add(LogEntry::new(kind, text, None), None);
    }

    pub fn push_at(&mut self, kind: LogKind, text: impl Into<String>, loc: SourceLoc) {
        self.add(LogEntry::new(kind, text, Some(loc)), None);
    }

    /// Log an entry with its source (Assemble, Run, File, Edit).
    pub fn push_from(&mut self, source: LogSource, kind: LogKind, text: impl Into<String>) {
        let entry = LogEntry { source, ..LogEntry::new(kind, text, None) };
        self.add(entry, None);
    }

    /// Log a runtime event, or, when the last entry was logged for the same
    /// event, count one more repeat of it instead. A program stuck in an
    /// exception loop then shows one line ("... x 1,234,567") instead of
    /// millions. `make` builds the entry only when a new one is needed.
    pub fn push_repeating(&mut self, key: RepeatKey, make: impl FnOnce() -> LogEntry) {
        if self.last_key.as_ref() == Some(&key)
            && let Some(last) = self.entries.last_mut()
        {
            last.repeat = last.repeat.saturating_add(1);
            return;
        }
        let entry = make();
        self.add(entry, Some(key));
    }

    fn add(&mut self, entry: LogEntry, key: Option<RepeatKey>) {
        if self.entries.len() >= MAX_LOG_ENTRIES {
            self.drop_oldest();
        }
        self.entries.push(entry);
        self.last_key = key;
        self.generation += 1;
    }

    /// Make room by dropping the oldest entries (after the "dropped" note).
    fn drop_oldest(&mut self) {
        let start = usize::from(self.dropped > 0);
        let n = LOG_DROP_BATCH.min(self.entries.len().saturating_sub(start + 1));
        self.entries.drain(start..start + n);
        self.dropped += n as u64;
        let note = LogEntry::new(
            LogKind::Info,
            format!(
                "{} earlier messages were dropped: the log keeps at most the newest {}.",
                group_thousands(self.dropped),
                group_thousands(MAX_LOG_ENTRIES as u64)
            ),
            None,
        );
        if start == 1 {
            self.entries[0] = note;
        } else {
            self.entries.insert(0, note);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.dropped = 0;
        self.last_key = None;
        self.clears += 1;
        self.generation += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn overflow_at(pc: u32) -> (RepeatKey, impl FnOnce() -> LogEntry) {
        (RepeatKey::Exception(ExceptionCause::Overflow, pc), move || {
            LogEntry::new(LogKind::Runtime, format!("overflow at {pc:#x}"), None)
        })
    }

    #[test]
    fn repeated_events_are_counted_not_listed() {
        let mut log = MessageLog::default();
        for _ in 0..1_000_000 {
            let (key, make) = overflow_at(0x0040_0004);
            log.push_repeating(key, make);
        }
        assert_eq!(log.entries.len(), 1);
        assert_eq!(log.entries[0].repeat, 1_000_000);
        assert_eq!(log.generation, 1, "repeats do not count as new messages");
        // Another PC, a note in between or another kind of event start a new entry.
        let (key, make) = overflow_at(0x0040_0008);
        log.push_repeating(key, make);
        log.push(LogKind::Info, "Paused");
        let (key, make) = overflow_at(0x0040_0008);
        log.push_repeating(key, make);
        log.push_repeating(RepeatKey::Note("x".into()), || LogEntry::new(LogKind::Runtime, "x", None));
        log.push_repeating(RepeatKey::Note("x".into()), || LogEntry::new(LogKind::Runtime, "x", None));
        let repeats: Vec<u64> = log.entries.iter().map(|e| e.repeat).collect();
        assert_eq!(repeats, vec![1_000_000, 1, 1, 1, 2]);
        log.clear();
        let (key, make) = overflow_at(0x0040_0008);
        log.push_repeating(key, make);
        assert_eq!(log.entries.len(), 1, "a clear forgets the last event");
        assert_eq!(log.entries[0].repeat, 1);
    }

    #[test]
    fn push_from_records_the_source() {
        let mut log = MessageLog::default();
        log.push(LogKind::Info, "plain");
        log.push_from(LogSource::File, LogKind::Success, "Saved a.asm.");
        assert_eq!(log.entries[0].source, LogSource::General);
        assert_eq!(log.entries[1].source, LogSource::File);
        assert_eq!(log.entries[1].text, "Saved a.asm.");
        assert!(log.entries[1].time.is_none() && log.entries[1].label.is_none() && log.entries[1].file.is_none());
    }

    #[test]
    fn the_log_is_capped_and_says_how_much_was_dropped() {
        let mut log = MessageLog::default();
        for i in 0..50_000 {
            log.push(LogKind::Runtime, format!("message {i}"));
            assert!(log.entries.len() <= MAX_LOG_ENTRIES);
        }
        assert!(log.dropped >= 40_000, "{}", log.dropped);
        assert_eq!(log.dropped + (log.entries.len() as u64 - 1), 50_000, "every message is kept or counted");
        let note = &log.entries[0];
        assert_eq!(note.kind, LogKind::Info);
        assert!(note.text.starts_with(&format!("{} earlier messages were dropped", group_thousands(log.dropped))));
        assert_eq!(log.entries.iter().filter(|e| e.text.contains("dropped")).count(), 1, "a single note");
        assert_eq!(log.entries.last().unwrap().text, "message 49999", "the newest are kept");
        assert_eq!(log.entries[1].text, format!("message {}", log.dropped));
        let clears = log.clears;
        log.clear();
        assert_eq!((log.entries.len(), log.dropped, log.clears), (0, 0, clears + 1));
    }
}
