//! The Messages log: entries, their kinds, repeat counting and the size cap
//! (RB §10.1, log model v2).
//!
//! Every entry records when it was logged ([`LogTime`], from the log's
//! [`MessageLog::clock`], which tests replace), what produced it
//! ([`LogSource`]), an optional kind-column label and the display path of
//! the file it concerns. The log keeps its error count incrementally and
//! carries one pending "reveal" request for the Messages tab.

use crate::clock::{self, Offset};
use crate::run_loop::group_thousands;
use mips_core::{ExceptionCause, SourceLoc};
use std::cell::Cell;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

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

impl LogTime {
    /// `"10:42:07"`.
    pub fn hh_mm_ss(self) -> String {
        format!("{:02}:{:02}:{:02}", self.h, self.m, self.s)
    }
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
    /// How many times in a row this message occurred (1 = once); shown as "×N".
    pub repeat: u64,
    /// When it was logged (local time), once known. The log stamps entries
    /// that arrive without a time with its clock.
    pub time: Option<LogTime>,
    /// What produced it.
    pub source: LogSource,
    /// Overrides the kind column (e.g. "Exception").
    pub label: Option<&'static str>,
    /// Display path of the file it concerns (when `loc.file != 0`).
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

    /// The same entry with this source.
    pub fn from_source(mut self, source: LogSource) -> Self {
        self.source = source;
        self
    }

    /// The same entry with this kind-column label (e.g. "Exception").
    pub fn with_label(mut self, label: &'static str) -> Self {
        self.label = Some(label);
        self
    }

    /// The same entry with the display path of its file.
    pub fn with_file(mut self, file: impl Into<Arc<str>>) -> Self {
        self.file = Some(file.into());
        self
    }
}

/// Most entries the Messages log keeps. When it is full the oldest entries
/// are dropped, and the first entry says how many.
pub const MAX_LOG_ENTRIES: usize = 10_000;

/// Entries dropped at once when the log is full (in batches, so that adding
/// to a full log stays cheap).
const LOG_DROP_BATCH: usize = MAX_LOG_ENTRIES / 10;

/// How long the default clock trusts the time-zone offset it looked up.
const OFFSET_REFRESH: Duration = Duration::from_secs(60);

/// What makes two consecutive runtime events "the same", so that the second
/// only counts a repeat of the first (see [`MessageLog::push_repeating`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepeatKey {
    /// An exception or interrupt with this cause, taken at this PC.
    Exception(ExceptionCause, u32),
    /// A runtime note with exactly this text.
    Note(String),
}

/// The local time of day now, or `None` when the time zone is unknown: the
/// default [`MessageLog::clock`]. The zone offset is looked up at most once
/// a minute per thread, so a program that logs millions of exceptions does
/// not ask the OS for its time zone every time.
pub fn local_clock() -> Option<LogTime> {
    thread_local! {
        static OFFSET: Cell<Option<(Instant, Option<Offset>)>> = const { Cell::new(None) };
    }
    let now = SystemTime::now();
    let offset = OFFSET.with(|cached| match cached.get() {
        Some((at, offset)) if at.elapsed() < OFFSET_REFRESH => offset,
        _ => {
            let offset = clock::local_offset(now);
            cached.set(Some((Instant::now(), offset)));
            offset
        }
    })?;
    let (h, m, s) = clock::hms_at(now, offset);
    Some(LogTime { h, m, s })
}

/// The Messages panel log.
#[derive(Clone, Debug)]
pub struct MessageLog {
    /// The entries, oldest first. Read freely; add entries through the
    /// `push*` methods so that the error count and the cap stay right.
    pub entries: Vec<LogEntry>,
    /// Incremented whenever entries are added, removed or rewritten (lets the
    /// panel auto-scroll). Not changed when only the last entry's repeat count grows.
    pub generation: u64,
    /// Incremented by every [`MessageLog::clear`].
    pub clears: u64,
    /// Entries dropped since the last clear because the log was full. While
    /// it is non-zero, `entries[0]` is the note that says so.
    pub dropped: u64,
    /// Stamps entries that arrive without a time ([`local_clock`] by
    /// default; tests put a fixed clock here).
    pub clock: fn() -> Option<LogTime>,
    /// The event the last entry was logged for, while repeats of it may be merged into it.
    last_key: Option<RepeatKey>,
    /// Error entries in `entries`.
    errors: usize,
    /// An entry the Messages tab should select, scroll to and expand.
    reveal: Option<usize>,
}

impl Default for MessageLog {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            generation: 0,
            clears: 0,
            dropped: 0,
            clock: local_clock,
            last_key: None,
            errors: 0,
            reveal: None,
        }
    }
}

impl MessageLog {
    /// An empty log whose entries are stamped by `clock`.
    #[cfg(test)]
    pub fn with_clock(clock: fn() -> Option<LogTime>) -> Self {
        Self { clock, ..Self::default() }
    }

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

    /// Log a complete entry (its source, label, file, location and, when
    /// given, time). Like [`MessageLog::push`] it never merges into the
    /// previous entry, and it respects the cap.
    pub fn push_entry(&mut self, entry: LogEntry) {
        self.add(entry, None);
    }

    /// Log a runtime event, or, when the last entry was logged for the same
    /// event, count one more repeat of it instead. A program stuck in an
    /// exception loop then shows one line ("... ×1,234,567") instead of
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

    /// Ask the Messages tab to select entry `index`, scroll it into view and
    /// expand it (runtime errors, Step Over / Out results).
    pub fn reveal(&mut self, index: usize) {
        self.reveal = Some(index);
    }

    /// The entry to reveal, once (the Messages tab calls this).
    pub fn take_reveal(&mut self) -> Option<usize> {
        self.reveal.take()
    }

    /// Error entries in the log (kept as entries come and go).
    pub fn error_count(&self) -> usize {
        self.errors
    }

    fn add(&mut self, mut entry: LogEntry, key: Option<RepeatKey>) {
        if self.entries.len() >= MAX_LOG_ENTRIES {
            self.drop_oldest();
        }
        if entry.time.is_none() {
            entry.time = (self.clock)();
        }
        if entry.kind == LogKind::Error {
            self.errors += 1;
        }
        self.entries.push(entry);
        self.last_key = key;
        self.generation += 1;
    }

    /// Make room by dropping the oldest entries (after the "dropped" note).
    fn drop_oldest(&mut self) {
        let start = usize::from(self.dropped > 0);
        let n = LOG_DROP_BATCH.min(self.entries.len().saturating_sub(start + 1));
        let gone = self.entries.drain(start..start + n).filter(|e| e.kind == LogKind::Error).count();
        self.errors -= gone;
        self.dropped += n as u64;
        // A reveal request keeps pointing at its entry (or is dropped with it).
        self.reveal = self.reveal.and_then(|r| match r {
            r if r < start => Some(r),
            r if r < start + n => None,
            r => Some(r - n + usize::from(start == 0)),
        });
        let mut note = LogEntry::new(
            LogKind::Info,
            format!(
                "{} earlier messages were dropped: the log keeps at most the newest {}.",
                group_thousands(self.dropped),
                group_thousands(MAX_LOG_ENTRIES as u64)
            ),
            None,
        );
        note.time = (self.clock)();
        if start == 1 {
            self.entries[0] = note;
        } else {
            self.entries.insert(0, note);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.dropped = 0;
        self.errors = 0;
        self.reveal = None;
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

    fn ten_past_ten() -> Option<LogTime> {
        Some(LogTime { h: 10, m: 10, s: 7 })
    }

    fn no_clock() -> Option<LogTime> {
        None
    }

    /// Changed deliberately in wave 6: entries are now stamped by the log's
    /// clock (a fixed one here), so `time` is no longer `None`.
    #[test]
    fn push_from_records_the_source() {
        let mut log = MessageLog { clock: ten_past_ten, ..MessageLog::default() };
        log.push(LogKind::Info, "plain");
        log.push_from(LogSource::File, LogKind::Success, "Saved a.asm.");
        assert_eq!(log.entries[0].source, LogSource::General);
        assert_eq!(log.entries[1].source, LogSource::File);
        assert_eq!(log.entries[1].text, "Saved a.asm.");
        assert_eq!(log.entries[1].time, ten_past_ten());
        assert!(log.entries[1].label.is_none() && log.entries[1].file.is_none());
    }

    #[test]
    fn the_clock_stamps_entries_without_a_time() {
        let mut log = MessageLog { clock: ten_past_ten, ..MessageLog::default() };
        log.push(LogKind::Info, "now");
        let given = LogEntry { time: Some(LogTime { h: 9, m: 0, s: 1 }), ..LogEntry::new(LogKind::Info, "then", None) };
        log.push_entry(given);
        let (key, make) = overflow_at(4);
        log.push_repeating(key, make);
        let times: Vec<_> = log.entries.iter().map(|e| e.time.map(LogTime::hh_mm_ss)).collect();
        assert_eq!(times, [Some("10:10:07".into()), Some("09:00:01".into()), Some("10:10:07".into())]);
        log.clock = no_clock;
        log.push(LogKind::Info, "unknown zone");
        assert_eq!(log.entries[3].time, None, "an unknown time zone leaves the time out");
        // The default clock reads the local time (the zone is known on every test machine).
        let mut log = MessageLog::default();
        log.push(LogKind::Info, "real");
        let t = log.entries[0].time.expect("local time");
        assert!(t.h < 24 && t.m < 60 && t.s < 61, "{t:?}");
    }

    #[test]
    fn push_entry_keeps_every_field_and_never_merges() {
        let mut log = MessageLog { clock: no_clock, ..MessageLog::default() };
        let (key, make) = overflow_at(8);
        log.push_repeating(key, make);
        let entry = LogEntry::new(LogKind::Error, "Arithmetic overflow in add", Some(SourceLoc::new(1, 18)))
            .from_source(LogSource::Run)
            .with_label("Exception")
            .with_file("lib/macros.asm");
        log.push_entry(LogEntry { repeat: 3, ..entry });
        let (key, make) = overflow_at(8);
        log.push_repeating(key, make);
        assert_eq!(log.entries.len(), 3, "push_entry ends the run of repeats");
        let e = &log.entries[1];
        assert_eq!((e.kind, e.source, e.label, e.repeat), (LogKind::Error, LogSource::Run, Some("Exception"), 3));
        assert_eq!((e.loc, e.file.as_deref()), (Some(SourceLoc::new(1, 18)), Some("lib/macros.asm")));
    }

    #[test]
    fn the_error_count_follows_pushes_drops_and_clears() {
        let mut log = MessageLog { clock: no_clock, ..MessageLog::default() };
        assert_eq!(log.error_count(), 0);
        log.push(LogKind::Error, "e1");
        log.push(LogKind::Warning, "w");
        log.push_entry(LogEntry::new(LogKind::Error, "e2", None));
        let (key, make) = (RepeatKey::Note("boom".into()), || LogEntry::new(LogKind::Error, "boom", None));
        log.push_repeating(key.clone(), make);
        log.push_repeating(key, || unreachable!("a repeat"));
        assert_eq!(log.error_count(), 3, "a repeat is not another error entry");
        // Fill the log: the oldest entries, errors among them, are dropped.
        for i in 0..MAX_LOG_ENTRIES {
            log.push(if i % 10 == 0 { LogKind::Error } else { LogKind::Info }, format!("m{i}"));
        }
        assert!(log.dropped > 0);
        let errors = log.entries.iter().filter(|e| e.kind == LogKind::Error).count();
        assert_eq!(log.error_count(), errors, "errors dropped with the oldest entries are no longer counted");
        log.clear();
        assert_eq!(log.error_count(), 0);
    }

    #[test]
    fn reveal_is_taken_once_and_follows_drops() {
        let mut log = MessageLog { clock: no_clock, ..MessageLog::default() };
        assert_eq!(log.take_reveal(), None);
        log.push(LogKind::Info, "a");
        log.push(LogKind::Error, "b");
        log.reveal(1);
        assert_eq!(log.take_reveal(), Some(1));
        assert_eq!(log.take_reveal(), None, "taken once");
        log.reveal(0);
        log.clear();
        assert_eq!(log.take_reveal(), None, "a clear drops the request");
        // A request for an entry that survives a drop moves with it.
        for i in 0..MAX_LOG_ENTRIES - 1 {
            log.push(LogKind::Info, format!("m{i}"));
        }
        log.reveal(MAX_LOG_ENTRIES - 2);
        log.push(LogKind::Info, "full");
        log.push(LogKind::Info, "drops");
        assert!(log.dropped > 0);
        let r = log.take_reveal().expect("the entry survived");
        assert_eq!(log.entries[r].text, format!("m{}", MAX_LOG_ENTRIES - 2));
        // A request for a dropped entry is gone.
        log.reveal(1);
        while log.dropped < 2 * LOG_DROP_BATCH as u64 {
            log.push(LogKind::Info, "more");
        }
        assert_eq!(log.take_reveal(), None);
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
