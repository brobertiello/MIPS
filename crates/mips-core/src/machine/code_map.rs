//! Pre-decoded view of the program's instruction words for the fetch stage.
//!
//! The assembled text is grouped into runs of consecutive words, each word
//! stored with its decoded operation, so that fetching an instruction is an
//! index into a vector instead of a memory read plus a decode. The map is the
//! authority on which addresses hold *instructions* (DESIGN 4.2), and it is
//! re-synchronised with memory whenever memory may have been changed behind
//! the CPU's back (debugger edits, self-modifying code).
//!
//! Every word also has a *flat index* (`0..len()`, in address order), which
//! the machine uses to index its per-instruction execution counters.

use crate::isa::{Instr, Op, decode};
use crate::memory::Memory;
use crate::program::Program;

/// One instruction word and its decoding (`None` if it is not a valid instruction).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CodeWord {
    pub word: u32,
    pub op: Option<Op>,
}

impl CodeWord {
    fn new(word: u32) -> Self {
        Self { word, op: decode(word).map(|i| i.op) }
    }

    /// The decoded instruction, if the word is a valid one.
    #[inline]
    pub fn instr(self) -> Option<Instr> {
        self.op.map(|op| Instr { op, word: self.word })
    }
}

/// Consecutive instruction words starting at `start`.
#[derive(Clone, Debug)]
struct Run {
    start: u32,
    /// Flat index of the run's first word.
    base: usize,
    words: Vec<CodeWord>,
}

impl Run {
    /// Index of the word at `addr` (which must be word-aligned), if it lies in this run.
    #[inline]
    fn index(&self, addr: u32) -> Option<usize> {
        let offset = addr.wrapping_sub(self.start) as usize;
        let i = offset >> 2;
        (i < self.words.len()).then_some(i)
    }
}

/// Instruction words of a loaded program, grouped into contiguous runs.
#[derive(Clone, Debug, Default)]
pub(crate) struct CodeMap {
    runs: Vec<Run>,
    /// Run that satisfied the last lookup (execution mostly stays in one run).
    hint: usize,
}

impl CodeMap {
    /// Build the map from a program's text entries (which are sorted by address).
    pub fn build(program: &Program) -> Self {
        let mut runs: Vec<Run> = Vec::new();
        for (base, entry) in program.text.iter().enumerate() {
            match runs.last_mut() {
                Some(run) if run.start.wrapping_add(4 * run.words.len() as u32) == entry.addr => {
                    run.words.push(CodeWord::new(entry.word));
                }
                _ => runs.push(Run { start: entry.addr, base, words: vec![CodeWord::new(entry.word)] }),
            }
        }
        Self { runs, hint: 0 }
    }

    /// Flat index of the word at `addr`, if the program has an instruction
    /// there. Checks the run of the last [`CodeMap::get`] first, so looking
    /// up the instruction just fetched costs a few comparisons.
    #[inline]
    pub fn index(&self, addr: u32) -> Option<usize> {
        if let Some(run) = self.runs.get(self.hint)
            && let Some(i) = run.index(addr)
        {
            return Some(run.base + i);
        }
        self.index_slow(addr)
    }

    #[cold]
    fn index_slow(&self, addr: u32) -> Option<usize> {
        let r = self.runs.partition_point(|run| run.start <= addr).checked_sub(1)?;
        let run = &self.runs[r];
        run.index(addr).map(|i| run.base + i)
    }

    /// Every instruction address, in flat-index order.
    pub fn addresses(&self) -> impl Iterator<Item = u32> + '_ {
        self.runs.iter().flat_map(|run| (0..run.words.len() as u32).map(move |i| run.start.wrapping_add(4 * i)))
    }

    /// The word at the word-aligned address `addr`, if the program has an instruction there.
    #[inline]
    pub fn get(&mut self, addr: u32) -> Option<CodeWord> {
        if let Some(run) = self.runs.get(self.hint)
            && let Some(i) = run.index(addr)
        {
            return Some(run.words[i]);
        }
        self.get_slow(addr)
    }

    #[cold]
    fn get_slow(&mut self, addr: u32) -> Option<CodeWord> {
        let r = self.runs.partition_point(|run| run.start <= addr).checked_sub(1)?;
        let i = self.runs[r].index(addr)?;
        self.hint = r;
        Some(self.runs[r].words[i])
    }

    /// Whether the program has an instruction word at the word-aligned address
    /// `addr`. Checks the run of the last [`CodeMap::get`] first (without
    /// updating the hint), so the fetch stage's query is as cheap as the lookup.
    #[inline]
    pub fn has(&self, addr: u32) -> bool {
        if let Some(run) = self.runs.get(self.hint)
            && run.index(addr).is_some()
        {
            return true;
        }
        self.has_slow(addr)
    }

    #[cold]
    fn has_slow(&self, addr: u32) -> bool {
        let Some(r) = self.runs.partition_point(|run| run.start <= addr).checked_sub(1) else { return false };
        self.runs[r].index(addr).is_some()
    }

    /// Re-read every word from memory and re-decode those that changed.
    pub fn refresh(&mut self, mem: &Memory) {
        for run in &mut self.runs {
            for (i, slot) in run.words.iter_mut().enumerate() {
                let word = mem.peek_u32(run.start.wrapping_add(4 * i as u32));
                if word != slot.word {
                    *slot = CodeWord::new(word);
                }
            }
        }
    }

    /// Number of instruction words in the map.
    pub fn len(&self) -> usize {
        self.runs.last().map_or(0, |r| r.base + r.words.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::{SourceLoc, TextEntry};

    fn entry(addr: u32, word: u32) -> TextEntry {
        TextEntry { addr, word, loc: SourceLoc::new(0, 1), source: String::new(), expansion_index: 0, expansion_len: 1 }
    }

    #[test]
    fn groups_runs_and_looks_up() {
        let program = Program {
            text: vec![
                entry(0x0040_0000, 0),
                entry(0x0040_0004, 0x0000_000C),
                entry(0x0050_0000, 0xFFFF_FFFF),
                entry(0x8000_0180, 0x4200_0018),
            ],
            ..Default::default()
        };
        let mut map = CodeMap::build(&program);
        assert_eq!(map.runs.len(), 3);
        assert_eq!(map.len(), 4);
        assert_eq!(map.get(0x0040_0004).and_then(|w| w.instr()).map(|i| i.op), Some(Op::Syscall));
        assert_eq!(map.get(0x8000_0180).and_then(|w| w.instr()).map(|i| i.op), Some(Op::Eret));
        assert_eq!(map.get(0x0050_0000), Some(CodeWord { word: 0xFFFF_FFFF, op: None }));
        assert!(map.get(0x0040_0008).is_none());
        assert!(map.get(0x003F_FFFC).is_none());
        assert!(map.get(0x0050_0004).is_none());
        assert!(map.has(0x0040_0000));
        // `has` agrees with `get`, whichever run the hint points at.
        for addr in [0x0040_0000, 0x0040_0004, 0x0040_0008, 0x0050_0000, 0x8000_0180, 0x8000_0184, 0x003F_FFFC] {
            for hint_addr in [0x0040_0000, 0x0050_0000, 0x8000_0180] {
                map.get(hint_addr);
                assert_eq!(map.has(addr), map.clone().get(addr).is_some(), "0x{addr:08x}");
            }
        }
    }

    #[test]
    fn flat_indices_follow_address_order() {
        let program = Program {
            text: vec![
                entry(0x0040_0000, 0),
                entry(0x0040_0004, 0),
                entry(0x0050_0000, 0),
                entry(0x8000_0180, 0),
                entry(0x8000_0184, 0),
            ],
            ..Default::default()
        };
        let mut map = CodeMap::build(&program);
        assert_eq!(map.len(), 5);
        let addrs: Vec<u32> = map.addresses().collect();
        assert_eq!(addrs, program.text.iter().map(|e| e.addr).collect::<Vec<_>>());
        for hint_addr in [0x0040_0000, 0x0050_0000, 0x8000_0184] {
            map.get(hint_addr);
            for (i, &addr) in addrs.iter().enumerate() {
                assert_eq!(map.index(addr), Some(i), "0x{addr:08x}");
            }
            for addr in [0x0040_0008, 0x003F_FFFC, 0x0050_0004, 0x8000_0188] {
                assert_eq!(map.index(addr), None, "0x{addr:08x}");
            }
        }
        assert_eq!(CodeMap::default().len(), 0);
    }

    #[test]
    fn refresh_picks_up_memory_edits() {
        let program = Program { text: vec![entry(0x0040_0000, 0)], ..Default::default() };
        let mut mem = Memory::new();
        let mut map = CodeMap::build(&program);
        mem.poke_u32(0x0040_0000, 0x0000_000C);
        map.refresh(&mem);
        assert_eq!(map.get(0x0040_0000).and_then(|w| w.instr()).map(|i| i.op), Some(Op::Syscall));
    }
}
