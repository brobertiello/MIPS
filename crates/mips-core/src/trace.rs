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
///
/// Records that fall out of the front of a full ring can be kept aside (up
/// to a number set with [`Trace::retain_evicted`], the machine's undo depth;
/// none by default), so that stepping back with [`Trace::pop`] puts them
/// back: the trace of a state reached by stepping back is then the one it
/// had when it was first reached.
#[derive(Clone, Debug)]
pub struct Trace {
    buf: VecDeque<ExecRecord>,
    cap: usize,
    /// Records pushed out of the full ring, newest last. Non-empty only while
    /// the ring is full.
    evicted: VecDeque<ExecRecord>,
    /// At most this many records are kept in `evicted`.
    keep_evicted: usize,
}

impl Trace {
    pub fn new(capacity: usize) -> Self {
        Self {
            buf: VecDeque::with_capacity(capacity.min(4096)),
            cap: capacity,
            evicted: VecDeque::new(),
            keep_evicted: 0,
        }
    }

    pub fn push(&mut self, rec: ExecRecord) {
        if self.cap == 0 {
            return;
        }
        while self.buf.len() >= self.cap {
            if let Some(old) = self.buf.pop_front() {
                self.evicted.push_back(old);
            }
        }
        self.trim_evicted();
        self.buf.push_back(rec);
    }

    /// Remove the newest record (used by step-back). If its push pushed an
    /// older record out of the full ring, that record comes back.
    pub fn pop(&mut self) -> Option<ExecRecord> {
        let rec = self.buf.pop_back()?;
        if let Some(old) = self.evicted.pop_back() {
            self.buf.push_front(old);
        }
        Some(rec)
    }

    /// From now on keep up to `n` of the records pushed out of the ring for
    /// [`Trace::pop`] (the oldest beyond that are forgotten): as many as
    /// there are steps that can be undone. 0 keeps none.
    pub fn retain_evicted(&mut self, n: usize) {
        self.keep_evicted = n;
        self.trim_evicted();
    }

    fn trim_evicted(&mut self) {
        while self.evicted.len() > self.keep_evicted {
            self.evicted.pop_front();
        }
    }

    pub fn last(&self) -> Option<&ExecRecord> {
        self.buf.back()
    }

    pub fn clear(&mut self) {
        self.buf.clear();
        self.evicted.clear();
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
            if let Some(old) = self.buf.pop_front() {
                self.evicted.push_back(old);
            }
        }
        // A larger ring takes back the records it now has room for.
        while self.buf.len() < cap
            && let Some(old) = self.evicted.pop_back()
        {
            self.buf.push_front(old);
        }
        if cap == 0 {
            self.evicted.clear();
        }
        self.trim_evicted();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(seq: u64) -> ExecRecord {
        ExecRecord {
            seq,
            pc: 0x0040_0000 + 4 * seq as u32,
            word: 0,
            op: None,
            mem: None,
            taken: false,
            next_pc: 0,
            in_delay_slot: false,
            exception: None,
        }
    }

    fn seqs(t: &Trace) -> Vec<u64> {
        t.iter().map(|r| r.seq).collect()
    }

    #[test]
    fn pop_restores_records_pushed_out_of_the_ring() {
        let mut t = Trace::new(3);
        t.retain_evicted(10);
        for s in 0..6 {
            t.push(rec(s));
        }
        assert_eq!(seqs(&t), [3, 4, 5]);
        assert_eq!(t.pop().map(|r| r.seq), Some(5));
        assert_eq!(seqs(&t), [2, 3, 4]);
        // Resizing keeps the window consistent with the records it had.
        t.set_capacity(4);
        assert_eq!(seqs(&t), [1, 2, 3, 4]);
        t.set_capacity(2);
        assert_eq!(seqs(&t), [3, 4]);
        assert_eq!(t.pop().map(|r| r.seq), Some(4));
        assert_eq!(seqs(&t), [2, 3]);
        while t.pop().is_some() {}
        assert!(t.is_empty());
    }

    #[test]
    fn evicted_records_are_bounded() {
        // By default (and with no undo) nothing is kept aside.
        let mut t = Trace::new(2);
        for s in 0..100 {
            t.push(rec(s));
        }
        assert_eq!(t.evicted.len(), 0);
        t.pop();
        assert_eq!(seqs(&t), [98]);

        let mut t = Trace::new(2);
        t.retain_evicted(5);
        for s in 0..100 {
            t.push(rec(s));
        }
        assert_eq!(t.evicted.len(), 5);
        t.retain_evicted(1);
        assert_eq!(t.evicted.len(), 1);
        t.pop();
        assert_eq!(seqs(&t), [97, 98]);
        t.pop();
        assert_eq!(seqs(&t), [97]);
    }
}
