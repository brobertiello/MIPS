//! Undo history for step-back.
//!
//! Before each instruction the machine snapshots the register file and
//! statistics; while it executes, memory journals overwritten bytes and the
//! syscall layer records console/input/system-state changes. Undoing a step
//! replays that record in reverse (see `Machine::step_back`).
//!
//! The history is a bounded stack: once `limit` records are stored, the oldest
//! is discarded for every new one, so long runs keep the most recent steps.
//!
//! Debugger edits (`Machine::edit_registers` / `edit_memory`) are recorded
//! here too, as records flagged [`StepRecord::edit`], so step-back undoes the
//! newest edit before any instruction.

use crate::cpu::CpuState;
use crate::io::DialogResponse;
use crate::machine::{CallFrame, ControlTransfer, Status};
use crate::memory::MemUndo;
use crate::syscalls::SysState;
use crate::trace::Stats;
use std::collections::VecDeque;

/// How a step changed the debugger's call stack (`Machine::call_stack`), so
/// step-back can restore it exactly.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum CallDelta {
    /// The call stack is unchanged.
    #[default]
    None,
    /// A frame was pushed (step-back pops it).
    Pushed,
    /// A frame was not kept because the stack was full (step-back lowers
    /// `Machine::call_stack_dropped`).
    Dropped,
    /// This frame was popped (a return or `eret`); the usual case, kept
    /// inline so returns never allocate.
    Popped(CallFrame),
    /// These frames were popped at once (a non-local return), oldest first.
    PoppedMany(Vec<CallFrame>),
}

/// Undo data that only a few steps need, boxed so ordinary records stay small.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StepExtra {
    /// The dialog answer the step's syscall consumed. Step-back keeps it so
    /// the dialog replays it instead of asking again (RUNCORE-04).
    pub dialog: Option<DialogResponse>,
    /// `Machine::last_div_by_zero` before the step, when the step changed it.
    pub div_by_zero: Option<Option<u32>>,
}

/// Everything needed to undo one executed instruction (or one debugger edit).
#[derive(Clone, Debug)]
pub struct StepRecord {
    /// Registers before the step.
    pub cpu: CpuState,
    /// Statistics before the step.
    pub stats: Stats,
    /// Machine status before the step.
    pub status: Status,
    /// Memory bytes and device state overwritten by the step.
    pub mem: MemUndo,
    /// Syscall state (heap pointer, RNGs, ...) before its first change in this step.
    pub sys: Option<Box<SysState>>,
    /// Console length before the step's first output.
    pub console_len: Option<usize>,
    /// Console input consumed by the step (pushed back on undo).
    pub input_consumed: String,
    /// Whether the step pushed an entry onto the execution trace.
    pub traced: bool,
    /// The machine's last control transfer before the step.
    pub last_transfer: Option<ControlTransfer>,
    /// A debugger edit rather than an executed step: step-back restores the
    /// registers and memory (and `last_div_by_zero`) but leaves the status,
    /// statistics, trace and pending dialog answer alone.
    pub edit: bool,
    /// How the step changed the call stack.
    pub calls: CallDelta,
    /// Rarely needed undo data (dialog answer, division-by-zero marker).
    pub extra: Option<Box<StepExtra>>,
}

impl StepRecord {
    /// A record of the state before a step; the memory journal, syscall and
    /// console notes are filled in while the step executes.
    pub fn new(cpu: CpuState, stats: Stats, status: Status) -> Self {
        Self {
            cpu,
            stats,
            status,
            mem: MemUndo::default(),
            sys: None,
            console_len: None,
            input_consumed: String::new(),
            traced: false,
            last_transfer: None,
            edit: false,
            calls: CallDelta::None,
            extra: None,
        }
    }

    /// The record's [`StepExtra`], created on first use.
    pub fn extra_mut(&mut self) -> &mut StepExtra {
        self.extra.get_or_insert_with(Box::default)
    }

    /// Call before the step first prints to the console.
    pub fn note_console(&mut self, len_before: usize) {
        if self.console_len.is_none() {
            self.console_len = Some(len_before);
        }
    }

    /// Call after consuming console input.
    pub fn note_input(&mut self, consumed: &str) {
        self.input_consumed.push_str(consumed);
    }

    /// Call before the step first mutates the syscall state.
    pub fn note_sys(&mut self, before: &SysState) {
        if self.sys.is_none() {
            self.sys = Some(Box::new(before.clone()));
        }
    }
}

/// Bounded stack of [`StepRecord`]s; the oldest are discarded past the limit.
/// A limit of 0 disables recording entirely.
#[derive(Clone, Debug)]
pub struct History {
    records: VecDeque<StepRecord>,
    limit: usize,
}

impl History {
    /// An empty history that keeps at most `limit` records.
    pub fn new(limit: usize) -> Self {
        Self { records: VecDeque::new(), limit }
    }

    /// Record a step, discarding the oldest record when full (ignored when
    /// the limit is 0). Returns the record that was discarded (the oldest one,
    /// or `rec` itself when recording is off), so its buffers can be reused.
    pub fn push(&mut self, rec: StepRecord) -> Option<StepRecord> {
        if self.limit == 0 {
            return Some(rec);
        }
        let mut evicted = None;
        while self.records.len() >= self.limit {
            evicted = self.records.pop_front();
        }
        let len = self.records.len();
        if len == self.records.capacity() {
            // Grow by doubling, but never past the limit: a plain push would
            // round the storage up to a power of two (65,536 records for the
            // default 50,000), i.e. up to twice the memory actually needed.
            let target = (2 * len).max(8).min(self.limit);
            self.records.reserve_exact(target - len);
        }
        self.records.push_back(rec);
        evicted
    }

    /// Remove and return the newest record.
    pub fn pop(&mut self) -> Option<StepRecord> {
        self.records.pop_back()
    }

    /// The newest record.
    pub fn last(&self) -> Option<&StepRecord> {
        self.records.back()
    }

    /// Number of steps that can currently be undone.
    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// Forget every record.
    pub fn clear(&mut self) {
        self.records.clear();
    }

    /// Maximum number of records kept.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Change the limit, discarding the oldest records if there are too many.
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        while self.records.len() > limit {
            self.records.pop_front();
        }
        if self.records.capacity() > limit.max(8) {
            self.records.shrink_to(limit);
        }
    }

    /// Records from oldest to newest.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &StepRecord> + ExactSizeIterator {
        self.records.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(pc: u32) -> StepRecord {
        StepRecord::new(CpuState::reset(pc), Stats::default(), Status::Ready)
    }

    #[test]
    fn bounded_stack() {
        let mut h = History::new(3);
        for pc in 0..5u32 {
            h.push(rec(0x0040_0000 + 4 * pc));
        }
        assert_eq!(h.len(), 3);
        assert_eq!(h.last().map(|r| r.cpu.pc), Some(0x0040_0010));
        assert_eq!(h.iter().next().map(|r| r.cpu.pc), Some(0x0040_0008));
        assert_eq!(h.pop().map(|r| r.cpu.pc), Some(0x0040_0010));
        h.set_limit(1);
        assert_eq!(h.len(), 1);
        assert_eq!(h.last().map(|r| r.cpu.pc), Some(0x0040_000c));
        h.clear();
        assert!(h.is_empty());
        assert_eq!(h.pop().map(|r| r.cpu.pc), None);
    }

    #[test]
    fn zero_limit_disables_recording() {
        let mut h = History::new(0);
        assert_eq!(h.push(rec(0x0040_0000)).map(|r| r.cpu.pc), Some(0x0040_0000), "handed straight back");
        assert!(h.is_empty());
        assert_eq!(h.limit(), 0);
    }

    #[test]
    fn storage_never_grows_past_the_limit() {
        for limit in [1, 5, 100, 1000] {
            let mut h = History::new(limit);
            for pc in 0..(2 * limit as u32 + 3) {
                h.push(rec(0x0040_0000 + 4 * pc));
                assert!(h.records.capacity() <= limit.max(8), "limit {limit}: capacity {}", h.records.capacity());
            }
            assert_eq!(h.len(), limit);
        }
        let mut h = History::new(1000);
        for pc in 0..1000u32 {
            h.push(rec(0x0040_0000 + 4 * pc));
        }
        h.set_limit(100);
        assert!(h.records.capacity() <= 100, "a lower limit releases the storage");
    }

    #[test]
    fn push_returns_the_discarded_record() {
        let mut h = History::new(2);
        assert!(h.push(rec(0x0040_0000)).is_none());
        assert!(h.push(rec(0x0040_0004)).is_none());
        assert_eq!(h.push(rec(0x0040_0008)).map(|r| r.cpu.pc), Some(0x0040_0000));
        assert_eq!(h.iter().map(|r| r.cpu.pc).collect::<Vec<_>>(), vec![0x0040_0004, 0x0040_0008]);
    }

    #[test]
    fn notes_keep_first_values() {
        let mut r = rec(0x0040_0000);
        r.note_console(5);
        r.note_console(9);
        assert_eq!(r.console_len, Some(5));
        r.note_input("ab");
        r.note_input("c\n");
        assert_eq!(r.input_consumed, "abc\n");
        let mut sys = SysState::new();
        let start = sys.heap_ptr;
        r.note_sys(&sys);
        sys.heap_ptr += 16;
        r.note_sys(&sys);
        assert_eq!(r.sys.as_ref().map(|s| s.heap_ptr), Some(start));
    }
}
