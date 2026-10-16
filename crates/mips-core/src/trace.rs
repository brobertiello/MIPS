//! Execution trace records (feed the pipeline visualiser) and statistics.

use crate::exceptions::ExceptionCause;
use crate::isa::Op;
use std::collections::VecDeque;

/// A data-memory access performed by one instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemAccess {
    pub addr: u32,
    /// Access size in bytes (1, 2, 4 or 8).
    pub size: u8,
    pub store: bool,
}

/// What one executed instruction did, as far as timing models care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExecRecord {
    /// 0-based sequence number (the value of `Stats::instructions` before it executed).
    pub seq: u64,
    pub pc: u32,
    pub word: u32,
    /// `None` if the word did not decode (a Reserved Instruction exception).
    pub op: Option<Op>,
    pub mem: Option<MemAccess>,
    /// Control transfer happened: branch taken, jump, or `eret`.
    pub taken: bool,
    /// Address of the next instruction that actually executes after this one
    /// (accounting for delay slots and exceptions).
    pub next_pc: u32,
    /// This instruction executed in a branch delay slot.
    pub in_delay_slot: bool,
    /// Exception raised by this instruction, if any.
    pub exception: Option<ExceptionCause>,
}

/// Ring buffer of the most recent [`ExecRecord`]s.
#[derive(Clone, Debug)]
pub struct Trace {
    buf: VecDeque<ExecRecord>,
    cap: usize,
}

impl Trace {
    pub fn new(capacity: usize) -> Self {
        Self { buf: VecDeque::with_capacity(capacity.min(4096)), cap: capacity }
    }

    pub fn push(&mut self, rec: ExecRecord) {
        if self.cap == 0 {
            return;
        }
        while self.buf.len() >= self.cap {
            self.buf.pop_front();
        }
        self.buf.push_back(rec);
    }

    /// Remove the newest record (used by step-back).
    pub fn pop(&mut self) -> Option<ExecRecord> {
        self.buf.pop_back()
    }

    pub fn last(&self) -> Option<&ExecRecord> {
        self.buf.back()
    }

    pub fn clear(&mut self) {
        self.buf.clear();
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.cap
    }

    pub fn set_capacity(&mut self, cap: usize) {
        self.cap = cap;
        while self.buf.len() > cap {
            self.buf.pop_front();
        }
    }

    /// Oldest first.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &ExecRecord> + ExactSizeIterator {
        self.buf.iter()
    }

    /// Contiguous copy, oldest first.
    pub fn to_vec(&self) -> Vec<ExecRecord> {
        self.buf.iter().copied().collect()
    }
}

/// Running counters for the current program execution.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Instructions executed (retired), including ones that raised exceptions.
    pub instructions: u64,
    pub alu: u64,
    pub loads: u64,
    pub stores: u64,
    pub branches: u64,
    pub branches_taken: u64,
    pub jumps: u64,
    pub syscalls: u64,
    pub fp: u64,
    pub exceptions: u64,
    pub interrupts: u64,
}
