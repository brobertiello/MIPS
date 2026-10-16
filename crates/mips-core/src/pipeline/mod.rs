//! Classic 5-stage (IF/ID/EX/MEM/WB) pipeline model computed from the
//! execution trace, with hazard detection, stalls and forwarding.
//!
//! The simulator itself is *functional*: [`crate::Machine::step`] executes one
//! whole instruction at a time. This module replays the recorded trace
//! ([`ExecRecord`]s) through the textbook pipeline of Patterson & Hennessy to
//! show *when* each instruction would occupy each stage, where the hazard
//! detection unit inserts stalls, which values are forwarded and which fetches
//! are squashed after taken branches. It never changes what a program does.
//!
//! # The model
//!
//! * Five stages: **IF** (fetch), **ID** (decode, register read, and branch
//!   resolution when `branch_in_id`), **EX** (ALU), **MEM** (data memory),
//!   **WB** (register write back). One instruction is issued per cycle from
//!   the executed instruction stream; the first fetch happens in cycle 1.
//! * The register file is written in the first half of a cycle and read in
//!   the second half, so an instruction in ID reads a value written back by
//!   WB in the *same* cycle.
//! * Results are produced at the end of EX, except for loads (and `sc`),
//!   whose value is available at the end of MEM. Multiply, divide, FP and
//!   `syscall` (which MARS executes instantly) are treated as single-cycle EX
//!   operations.
//! * **Forwarding on:** EX/MEM and MEM/WB pipeline registers feed the ALU
//!   inputs, so ALU→ALU dependences never stall; a load followed by an
//!   instruction that uses the loaded value (*load-use*) stalls 1 cycle. A
//!   branch or jump resolved in ID needs its operands in ID: a value from the
//!   immediately preceding ALU instruction costs 1 stall (then arrives over
//!   the EX/MEM → ID path), one from a preceding load costs 2 stalls. Store
//!   data is treated like any other EX operand (no MEM-to-MEM forwarding), as
//!   in the textbook hazard unit.
//! * **Forwarding off:** an instruction reads its registers in ID no earlier
//!   than the cycle in which its producer is in WB; until then it is held in
//!   ID.
//! * **Control:** predict not-taken. A taken branch or jump (and `eret`)
//!   squashes the instructions fetched after it until it resolves: 1 slot
//!   when resolved in ID, 2 when resolved in EX. With delay slots on, the
//!   delay-slot instruction (which always executes) fills the first slot.
//! * **Exceptions** are detected in the stage that raises them (RI, `break`
//!   in ID; overflow and traps in EX; data address errors in MEM). The
//!   faulting instruction's later stages are flushed, as are the younger
//!   instructions fetched before the exception was detected (these may have
//!   got as far as EX). Its results are never forwarded.
//! * **Stalls:** the hazard detection unit sits in ID. An instruction whose
//!   operand is not ready yet is held in ID, and a bubble enters EX in each
//!   stall cycle. A value needed in ID (forwarding off, or a branch resolved
//!   in ID) is read in the instruction's last ID cycle, which is also when
//!   such a branch resolves; a value needed in EX (load-use) is forwarded
//!   into EX. The instruction behind a stalled one waits in IF (a "blocked"
//!   stall, not counted as an extra bubble).
//! * Interrupts and instruction-fetch address errors (a jump to a misaligned
//!   address, or below the text segment) execute no instruction, so they are
//!   not in the trace. When execution continues somewhere other than where
//!   the previous instruction pointed, the model notes it (naming the fetch
//!   address error when the expected address could not be fetched) but
//!   charges no penalty. A taken branch whose delay slot was interrupted
//!   redirects nothing: it executes again after the handler returns.
//!
//! [`simulate`] produces a [`PipelineTimeline`]: one [`PipeEntry`] per executed
//! instruction with its stage cycles, stalls, forwarding paths, squashed
//! fetches and plain-English [`HazardNote`]s, plus [`Totals`].

mod model;
mod snapshot;
#[cfg(test)]
mod tests;

pub use snapshot::{StageSlot, WindowStats, window_stats};

use crate::exceptions::ExceptionCause;
use crate::isa::Op;
use crate::isa::usage::Reg;
use crate::trace::ExecRecord;

/// One of the five pipeline stages.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    /// Instruction fetch.
    If = 0,
    /// Instruction decode and register read.
    Id = 1,
    /// Execute (ALU).
    Ex = 2,
    /// Data memory access.
    Mem = 3,
    /// Register write back.
    Wb = 4,
}

impl Stage {
    /// All stages in pipeline order.
    pub const ALL: [Stage; 5] = [Stage::If, Stage::Id, Stage::Ex, Stage::Mem, Stage::Wb];

    /// Short label: `IF`, `ID`, `EX`, `MEM`, `WB`.
    pub fn label(self) -> &'static str {
        match self {
            Stage::If => "IF",
            Stage::Id => "ID",
            Stage::Ex => "EX",
            Stage::Mem => "MEM",
            Stage::Wb => "WB",
        }
    }

    /// Full name, e.g. `Instruction fetch`.
    pub fn name(self) -> &'static str {
        match self {
            Stage::If => "Instruction fetch",
            Stage::Id => "Instruction decode / register read",
            Stage::Ex => "Execute",
            Stage::Mem => "Memory access",
            Stage::Wb => "Write back",
        }
    }

    /// One-sentence description of the work done in this stage.
    pub fn description(self) -> &'static str {
        match self {
            Stage::If => "Reads the instruction word at PC from instruction memory and computes PC + 4.",
            Stage::Id => {
                "Decodes the instruction and reads its source registers; the hazard detection unit \
                 stalls here, and branches resolve here when 'branch in ID' is selected."
            }
            Stage::Ex => "The ALU computes the result, the memory address, or the branch condition.",
            Stage::Mem => "Loads read and stores write data memory; other instructions pass through.",
            Stage::Wb => "The result is written into the register file (first half of the cycle).",
        }
    }

    /// Position in the pipeline (0 = IF ... 4 = WB).
    pub fn index(self) -> usize {
        self as usize
    }

    /// The stage after this one, if any.
    pub fn next(self) -> Option<Stage> {
        Stage::ALL.get(self.index() + 1).copied()
    }

    /// Name of the pipeline register *after* this stage (`IF/ID`, `ID/EX`,
    /// `EX/MEM`, `MEM/WB`), which forwarding paths read from. `WB` has none.
    pub fn output_register(self) -> &'static str {
        match self {
            Stage::If => "IF/ID",
            Stage::Id => "ID/EX",
            Stage::Ex => "EX/MEM",
            Stage::Mem => "MEM/WB",
            Stage::Wb => "register file",
        }
    }
}

impl std::fmt::Display for Stage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

/// Pipeline model options.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PipelineConfig {
    /// Forwarding (bypassing) paths from EX/MEM and MEM/WB are present.
    pub forwarding: bool,
    /// Branches and jumps resolve in ID (1 squashed slot when taken) rather
    /// than EX (2 squashed slots).
    pub branch_in_id: bool,
    /// The trace was executed with branch delay slots (the instruction after
    /// every branch/jump always executes and fills the first slot).
    pub delay_slots: bool,
}

impl Default for PipelineConfig {
    /// Forwarding on, branches in ID, no delay slots (the MARS default).
    fn default() -> Self {
        Self { forwarding: true, branch_in_id: true, delay_slots: false }
    }
}

impl PipelineConfig {
    /// The stage in which branches and jumps resolve.
    pub fn branch_stage(&self) -> Stage {
        if self.branch_in_id { Stage::Id } else { Stage::Ex }
    }
}

/// Why an instruction is stalled in a given cycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StallCause {
    /// Data hazard: waiting for `reg`, produced by instruction `producer_seq`.
    /// Each such cycle is a bubble inserted by the hazard detection unit.
    Data { reg: Reg, producer_seq: u64 },
    /// Waiting in IF because the instruction ahead (`by_seq`) is stalled in
    /// ID. Not an extra bubble: it is the same stall seen from behind.
    Blocked { by_seq: u64 },
}

/// One stall cycle of an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stall {
    pub cycle: u64,
    /// The stage the instruction is waiting to enter: [`Stage::Id`] (it waits
    /// in IF behind a stalled instruction) or [`Stage::Ex`] (the hazard
    /// detection unit holds it in ID).
    pub before: Stage,
    pub cause: StallCause,
}

impl Stall {
    /// A bubble caused by this instruction's own data hazard (counted in
    /// [`Totals::stalls`]), as opposed to waiting behind another instruction.
    pub fn is_own(&self) -> bool {
        matches!(self.cause, StallCause::Data { .. })
    }
}

/// A forwarding (bypass) path used by an instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forward {
    /// The instruction that produced the value.
    pub from_seq: u64,
    /// The producer's stage whose output pipeline register supplies the
    /// value: [`Stage::Ex`] = the EX/MEM register, [`Stage::Mem`] = MEM/WB.
    pub from_stage: Stage,
    /// The consumer's stage that receives it: [`Stage::Ex`] (ALU inputs) or
    /// [`Stage::Id`] (branch comparator).
    pub to_stage: Stage,
    pub reg: Reg,
    /// The cycle in which the value is forwarded (the consumer's `to_stage` cycle).
    pub cycle: u64,
}

impl Forward {
    /// The pipeline register the value comes from, e.g. `EX/MEM`.
    pub fn source_register(&self) -> &'static str {
        self.from_stage.output_register()
    }
}

/// A wrong-path instruction fetched after a taken control transfer (or an
/// exception) and squashed before it could execute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SquashedSlot {
    /// Address that was fetched (sequentially after the instruction it follows).
    pub pc: u32,
    /// First cycle in IF.
    pub fetch_cycle: u64,
    /// The cycle it entered ID, if it got that far before the flush.
    pub decode_cycle: Option<u64>,
    /// The cycle it entered EX, if it got that far before the flush (only
    /// when the flush is resolved late, e.g. by an address error in MEM).
    pub execute_cycle: Option<u64>,
    /// Last cycle it occupied the pipeline; it is flushed at the end of this cycle.
    pub flush_cycle: u64,
    /// The instruction whose control transfer or exception caused the flush.
    pub cause_seq: u64,
}

/// What kind of control-transfer instruction an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ControlKind {
    /// Conditional branch (`beq`, `bc1t`, ...).
    Branch,
    /// Unconditional jump (`j`, `jal`, `jr`, `jalr`).
    Jump,
    /// Return from exception.
    Eret,
}

/// Control-flow facts about a branch/jump entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ControlInfo {
    pub kind: ControlKind,
    /// Control was transferred (always true for jumps and `eret`).
    pub taken: bool,
    /// Stage in which the outcome is known ([`PipelineConfig::branch_stage`]).
    pub resolve_stage: Stage,
    /// Cycle in which the outcome is known (for ID: the branch's last ID
    /// cycle, once its operands are available).
    pub resolve_cycle: u64,
}

/// Where an exception was detected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExceptionInfo {
    pub cause: ExceptionCause,
    pub stage: Stage,
    /// The cycle it is detected (for ID: the instruction's last ID cycle).
    pub cycle: u64,
}

/// Category of a [`HazardNote`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HazardKind {
    /// A load result needed in EX by the next instruction (forwarding on).
    LoadUse,
    /// Any other data (read-after-write) hazard that costs stalls.
    DataStall,
    /// A branch/jump resolved in ID waiting for its operand.
    BranchData,
    /// A dependence satisfied by forwarding with no stall.
    Forwarded,
    /// A taken branch, jump or `eret` (squashed fetches).
    ControlTaken,
    /// A branch that was not taken (predicted correctly).
    ControlNotTaken,
    /// An exception flushed the pipeline.
    Exception,
    /// Execution continued elsewhere without a branch: an interrupt, or an
    /// instruction-fetch address error (neither is a traced instruction).
    Redirect,
}

impl HazardKind {
    /// Data hazards that cost (or could cost) stall cycles.
    pub fn is_data_stall(self) -> bool {
        matches!(self, HazardKind::LoadUse | HazardKind::DataStall | HazardKind::BranchData)
    }

    /// Control-flow related notes (branches, jumps, exceptions, interrupts).
    pub fn is_control(self) -> bool {
        matches!(
            self,
            HazardKind::ControlTaken | HazardKind::ControlNotTaken | HazardKind::Exception | HazardKind::Redirect
        )
    }

    /// Short label for lists, e.g. `load-use`.
    pub fn label(self) -> &'static str {
        match self {
            HazardKind::LoadUse => "load-use",
            HazardKind::DataStall => "data hazard",
            HazardKind::BranchData => "branch hazard",
            HazardKind::Forwarded => "forwarding",
            HazardKind::ControlTaken => "control hazard",
            HazardKind::ControlNotTaken => "branch not taken",
            HazardKind::Exception => "exception",
            HazardKind::Redirect => "redirect",
        }
    }
}

/// A plain-English explanation of something that happened to an instruction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HazardNote {
    pub kind: HazardKind,
    /// The cycle the note is about (value used, branch resolved, ...).
    pub cycle: u64,
    /// Bubbles this hazard added (0 for forwarding and informational notes,
    /// and for a dependence whose wait was covered by another one's stall).
    pub stalls: u32,
    /// Squashed fetch slots this event caused.
    pub squashed: u32,
    /// E.g. "load-use hazard on $t0: lw result is available after MEM, add
    /// needs it in EX - 1 stall".
    pub text: String,
}

/// One executed instruction in the pipeline timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct PipeEntry {
    /// Trace sequence number ([`ExecRecord::seq`]).
    pub seq: u64,
    pub pc: u32,
    pub word: u32,
    /// `None` if the word did not decode.
    pub op: Option<Op>,
    pub in_delay_slot: bool,
    /// The cycle in which the instruction is in each stage, indexed by
    /// [`Stage::index`]. For IF and ID this is the *first* cycle in that
    /// stage; stall cycles follow (see [`PipeEntry::stalls`]). EX, MEM and WB
    /// take one cycle each.
    pub cycles: [u64; 5],
    /// Stall cycles, in cycle order (between IF and ID, then between ID and EX).
    pub stalls: Vec<Stall>,
    /// Forwarding paths that delivered operands to this instruction.
    pub forwards: Vec<Forward>,
    /// Wrong-path fetches squashed right after this instruction (in fetch
    /// order). They follow the delay slot, not the branch, when delay slots are on.
    pub squashed: Vec<SquashedSlot>,
    /// Set for branches, jumps and `eret`.
    pub control: Option<ControlInfo>,
    /// Set when the instruction raised an exception.
    pub exception: Option<ExceptionInfo>,
    /// Explanations of the hazards involving this instruction.
    pub notes: Vec<HazardNote>,
}

impl PipeEntry {
    /// The cycle of `stage` (first cycle for IF/ID).
    pub fn cycle(&self, stage: Stage) -> u64 {
        self.cycles[stage.index()]
    }

    /// First cycle the instruction occupies (its fetch).
    pub fn first_cycle(&self) -> u64 {
        self.cycles[0]
    }

    /// Last cycle the instruction occupies (its write back).
    pub fn last_cycle(&self) -> u64 {
        self.cycles[4]
    }

    /// Number of bubbles caused by this instruction's own data hazards.
    pub fn own_stalls(&self) -> usize {
        self.stalls.iter().filter(|s| s.is_own()).count()
    }

    /// The stage and kind of cell this instruction shows in `cycle`, if it
    /// occupies the pipeline then.
    pub fn cell_at(&self, cycle: u64) -> Option<CellKind> {
        if cycle < self.first_cycle() || cycle > self.last_cycle() {
            return None;
        }
        if let Some(s) = self.stalls.iter().find(|s| s.cycle == cycle) {
            return Some(CellKind::Stall { before: s.before, own: s.is_own() });
        }
        let stage = Stage::ALL.into_iter().rev().find(|&s| self.cycle(s) <= cycle)?;
        if self.cycle(stage) != cycle {
            // Defensive: every cycle between stages is a recorded stall.
            return Some(CellKind::Stall { before: stage.next().unwrap_or(Stage::Wb), own: false });
        }
        match self.exception {
            Some(e) if stage > e.stage => Some(CellKind::Flushed(stage)),
            _ => Some(CellKind::Stage(stage)),
        }
    }

    /// Every cell of this instruction's row, in cycle order.
    pub fn cells(&self) -> Vec<Cell> {
        (self.first_cycle()..=self.last_cycle())
            .filter_map(|cycle| self.cell_at(cycle).map(|kind| Cell { cycle, kind }))
            .collect()
    }

    /// The stage the instruction occupies in `cycle` (IF while waiting to
    /// enter ID, ID while waiting to enter EX), and whether it is held there
    /// rather than doing new work. `None` outside its lifetime.
    pub fn stage_at(&self, cycle: u64) -> Option<(Stage, bool)> {
        if cycle < self.first_cycle() || cycle > self.last_cycle() {
            return None;
        }
        let stage = Stage::ALL.into_iter().rev().find(|&s| self.cycle(s) <= cycle)?;
        Some((stage, self.cycle(stage) != cycle))
    }
}

/// What a diagram cell shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellKind {
    /// The instruction is in this stage.
    Stage(Stage),
    /// A stall cycle waiting to enter `before`; `own` = caused by this
    /// instruction's hazard (a bubble), otherwise waiting behind another one.
    Stall { before: Stage, own: bool },
    /// This stage was cancelled because an earlier stage raised an exception.
    Flushed(Stage),
}

/// One cell of a diagram row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub cycle: u64,
    pub kind: CellKind,
}

impl SquashedSlot {
    /// The stage the slot occupies in `cycle`, if any (IF, then possibly ID
    /// and EX).
    pub fn stage_at(&self, cycle: u64) -> Option<Stage> {
        if cycle < self.fetch_cycle || cycle > self.flush_cycle {
            return None;
        }
        match (self.decode_cycle, self.execute_cycle) {
            (_, Some(x)) if cycle >= x => Some(Stage::Ex),
            (Some(d), _) if cycle >= d => Some(Stage::Id),
            _ => Some(Stage::If),
        }
    }

    /// The slot's cells, in cycle order (IF, repeated while held, then ID
    /// and EX if it got that far).
    pub fn cells(&self) -> Vec<Cell> {
        (self.fetch_cycle..=self.flush_cycle)
            .filter_map(|cycle| self.stage_at(cycle).map(|s| Cell { cycle, kind: CellKind::Stage(s) }))
            .collect()
    }
}

/// Whole-timeline statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    /// Instructions in the timeline.
    pub instructions: u64,
    /// Cycles from the first fetch to the last write back (includes the 4
    /// cycles needed to fill the pipeline).
    pub cycles: u64,
    /// Bubbles inserted by the hazard detection unit.
    pub stalls: u64,
    /// Wrong-path fetches flushed after taken branches/jumps and exceptions.
    pub squashed: u64,
    /// Operands delivered over forwarding paths.
    pub forwards: u64,
    /// Cycles per instruction: `cycles / instructions` (0 when empty).
    pub cpi: f64,
    /// CPI ignoring the 4 pipeline-fill cycles: `(cycles - 4) / instructions`.
    /// Equals 1.0 for a hazard-free stream.
    pub steady_cpi: f64,
}

/// The pipeline timing of a sequence of executed instructions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PipelineTimeline {
    pub config: PipelineConfig,
    /// One entry per trace record, in execution order.
    pub entries: Vec<PipeEntry>,
    pub totals: Totals,
}

impl PipelineTimeline {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// The newest `n` entries (all of them if there are fewer).
    pub fn tail(&self, n: usize) -> &[PipeEntry] {
        &self.entries[self.entries.len().saturating_sub(n)..]
    }

    /// Index of the entry with trace sequence number `seq`.
    pub fn index_of_seq(&self, seq: u64) -> Option<usize> {
        self.entries.binary_search_by_key(&seq, |e| e.seq).ok()
    }

    /// The entry with trace sequence number `seq`.
    pub fn entry_by_seq(&self, seq: u64) -> Option<&PipeEntry> {
        self.index_of_seq(seq).map(|i| &self.entries[i])
    }

    /// The most recent cycle in which the contents of every stage are known:
    /// the cycle the newest instruction was fetched (later cycles would hold
    /// instructions that have not executed yet).
    pub fn newest_known_cycle(&self) -> Option<u64> {
        self.entries.last().map(|e| e.first_cycle())
    }
}

/// Replay `records` (oldest first) through the 5-stage pipeline. The first
/// record is fetched in cycle 1.
pub fn simulate(records: &[ExecRecord], config: &PipelineConfig) -> PipelineTimeline {
    simulate_from(records, config, 1)
}

/// Like [`simulate`], but the first record is fetched in cycle `first_cycle`
/// (at least 1) and every later cycle number is shifted to match.
///
/// Use it for a window of a longer execution whose older records are gone:
/// numbering the window from its oldest record's sequence number
/// (`seq + 1`, the cycle an ideal pipeline would fetch it in) keeps the
/// cycle numbers advancing as old records drop out, instead of starting
/// again at 1. [`Totals::cycles`] still counts only the window's cycles.
pub fn simulate_from(records: &[ExecRecord], config: &PipelineConfig, first_cycle: u64) -> PipelineTimeline {
    model::simulate(records, config, first_cycle.max(1))
}

/// Whether `records` were executed with delay slots, judged from the
/// `in_delay_slot` flag of the record that followed the first branch or jump.
/// Only a pair where that record really is the next instruction (the
/// branch's `next_pc`) counts: an interrupt taken between a branch and its
/// delay slot puts the handler's first instruction there instead, which is
/// never in a delay slot. `None` if no such pair is in the trace.
///
/// The GUI uses this so the diagram matches how the trace actually ran,
/// whatever the delay-slot setting says now.
pub fn infer_delay_slots(records: &[ExecRecord]) -> Option<bool> {
    records
        .windows(2)
        .find(|w| w[0].op.is_some_and(|op| op.has_delay_slot()) && w[0].exception.is_none() && w[1].pc == w[0].next_pc)
        .map(|w| w[1].in_delay_slot)
}
