//! Questions about a computed timeline: what is in each stage in a given
//! cycle, and statistics over a range of entries.

use super::{PipeEntry, PipelineTimeline, Stage};

/// What occupies one pipeline stage in one cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageSlot {
    /// Nothing is known: before the oldest traced instruction reached this
    /// stage, or after the newest one left it.
    Empty,
    /// The entry at `index` of [`PipelineTimeline::entries`]. `held` = it is
    /// stalled there (waiting in IF to enter ID, or in ID to enter EX).
    Instr { index: usize, held: bool },
    /// Squashed (wrong-path) fetch `slot` of entry `owner`'s
    /// [`PipeEntry::squashed`] list.
    Squashed { owner: usize, slot: usize },
    /// A bubble (a `nop` moving down the pipeline). `from_stall` = inserted by
    /// a stall; otherwise left behind by a flush.
    Bubble { from_stall: bool },
    /// Entry `index` raised an exception in an earlier stage; this stage of
    /// it was cancelled.
    Flushed { index: usize },
}

impl PipelineTimeline {
    /// Index of the entry occupying `stage` in `cycle` (including stall cycles).
    fn entry_in(&self, stage: Stage, cycle: u64) -> Option<usize> {
        // Each stage holds one instruction at a time, in program order, so the
        // entries are sorted by the cycle they enter any given stage.
        let i = self.entries.partition_point(|e| e.cycle(stage) <= cycle);
        let e = self.entries.get(i.checked_sub(1)?)?;
        let leaves = match stage.next() {
            Some(next) => e.cycle(next),
            None => e.cycle(Stage::Wb) + 1,
        };
        (cycle < leaves).then_some(i - 1)
    }

    /// What occupies `stage` in `cycle`.
    pub fn occupant(&self, stage: Stage, cycle: u64) -> StageSlot {
        if let Some(index) = self.entry_in(stage, cycle) {
            let e = &self.entries[index];
            if e.exception.is_some_and(|x| stage > x.stage) {
                return StageSlot::Flushed { index };
            }
            return StageSlot::Instr { index, held: e.cycle(stage) != cycle };
        }
        if stage <= Stage::Ex {
            // Wrong-path fetches belong to the last instruction fetched by
            // `cycle`; they can get as far as EX before the flush.
            let i = self.entries.partition_point(|e| e.cycle(Stage::If) <= cycle);
            if let Some(owner) = i.checked_sub(1) {
                let found = self.entries[owner].squashed.iter().position(|s| s.stage_at(cycle) == Some(stage));
                if let Some(slot) = found {
                    return StageSlot::Squashed { owner, slot };
                }
            }
        }
        match (self.entries.first(), self.entries.last()) {
            (Some(first), Some(last)) if cycle >= first.cycle(stage) && cycle <= last.cycle(stage) => {
                StageSlot::Bubble { from_stall: self.bubble_from_stall(stage, cycle) }
            }
            _ => StageSlot::Empty,
        }
    }

    /// Trace a bubble back to where it entered the pipeline: one stage
    /// earlier, one cycle earlier.
    fn bubble_from_stall(&self, stage: Stage, cycle: u64) -> bool {
        let (Some(earlier), Some(before)) = (stage.index().checked_sub(1), cycle.checked_sub(1)) else {
            return false;
        };
        let earlier = Stage::ALL[earlier];
        match self.occupant(earlier, before) {
            // The instruction there did not move on (it is held), so the slot
            // it would have filled carries a bubble.
            StageSlot::Instr { index, .. } => self.entries[index].stage_at(cycle) == Some((earlier, true)),
            StageSlot::Bubble { from_stall } => from_stall,
            StageSlot::Empty | StageSlot::Squashed { .. } | StageSlot::Flushed { .. } => false,
        }
    }

    /// The contents of all five stages in `cycle`, IF first.
    pub fn snapshot(&self, cycle: u64) -> [StageSlot; 5] {
        Stage::ALL.map(|s| self.occupant(s, cycle))
    }
}

/// Statistics over a contiguous range of entries (e.g. the rows on screen).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowStats {
    pub instructions: usize,
    /// First cycle any of the entries (or their squashed fetches) occupies.
    pub first_cycle: u64,
    /// Last cycle any of them occupies.
    pub last_cycle: u64,
    /// Bubbles caused by these entries' data hazards.
    pub stalls: usize,
    /// Wrong-path fetches squashed after these entries.
    pub squashed: usize,
    /// Operands these entries received by forwarding.
    pub forwards: usize,
}

impl WindowStats {
    /// Number of cycles spanned (`0` for an empty window).
    pub fn cycles(&self) -> u64 {
        if self.instructions == 0 { 0 } else { self.last_cycle - self.first_cycle + 1 }
    }
}

/// Statistics over `entries`.
pub fn window_stats(entries: &[PipeEntry]) -> WindowStats {
    let (Some(first), Some(_)) = (entries.first(), entries.last()) else {
        return WindowStats::default();
    };
    let last_cycle = entries
        .iter()
        .map(|e| e.last_cycle())
        .chain(entries.iter().flat_map(|e| e.squashed.iter().map(|s| s.flush_cycle)))
        .max()
        .unwrap_or(0);
    WindowStats {
        instructions: entries.len(),
        first_cycle: first.first_cycle(),
        last_cycle,
        stalls: entries.iter().map(|e| e.own_stalls()).sum(),
        squashed: entries.iter().map(|e| e.squashed.len()).sum(),
        forwards: entries.iter().map(|e| e.forwards.len()).sum(),
    }
}
