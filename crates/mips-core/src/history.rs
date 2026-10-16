//! Undo history for step-back.
//!
//! Before each instruction the machine snapshots the register file and
//! statistics; while it executes, memory journals overwritten bytes and the
//! syscall layer records console/input/system-state changes. Undoing a step
//! replays that record in reverse.

use crate::cpu::CpuState;
use crate::machine::Status;
use crate::memory::MemUndo;
use crate::syscalls::SysState;
use crate::trace::Stats;
use std::collections::VecDeque;

/// Everything needed to undo one executed instruction.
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
}

impl StepRecord {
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
        }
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
#[derive(Clone, Debug)]
pub struct History {
    records: VecDeque<StepRecord>,
    limit: usize,
}

impl History {
    pub fn new(limit: usize) -> Self {
        Self { records: VecDeque::new(), limit }
    }

    pub fn push(&mut self, rec: StepRecord) {
        if self.limit == 0 {
            return;
        }
        while self.records.len() >= self.limit {
            self.records.pop_front();
        }
        self.records.push_back(rec);
    }

    pub fn pop(&mut self) -> Option<StepRecord> {
        self.records.pop_back()
    }

    pub fn last(&self) -> Option<&StepRecord> {
        self.records.back()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn clear(&mut self) {
        self.records.clear();
    }

    pub fn limit(&self) -> usize {
        self.limit
    }

    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        while self.records.len() > limit {
            self.records.pop_front();
        }
    }
}
