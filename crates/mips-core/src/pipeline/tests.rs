//! Hand-computed timelines for the textbook pipeline rules.
//!
//! Cycle numbers start at 1 with the first fetch, so an isolated instruction
//! is `IF 1, ID 2, EX 3, MEM 4, WB 5`. Each test lists the expected
//! `[IF, ID, EX, MEM, WB]` cycles of every instruction.

use super::*;
use crate::exceptions::ExceptionCause;
use crate::isa::usage::Reg;
use crate::isa::{Fields, Op, encode};
use crate::trace::ExecRecord;

const BASE: u32 = 0x0040_0000;
const HANDLER: u32 = 0x8000_0180;
const T0: u32 = 8;
const T1: u32 = 9;
const T2: u32 = 10;
const T3: u32 = 11;
const SP: u32 = 29;
const RA: u32 = 31;

/// Builds an execution trace. Instructions are laid out sequentially from
/// `BASE` unless a control transfer or exception moves the PC.
struct Trace {
    recs: Vec<ExecRecord>,
    pc: u32,
    /// Set after a branch when delay slots are on: where execution continues
    /// after the delay-slot instruction.
    after_delay_slot: Option<u32>,
}

impl Trace {
    fn new() -> Self {
        Self { recs: Vec::new(), pc: BASE, after_delay_slot: None }
    }

    fn push(
        &mut self,
        op: Op,
        f: Fields,
        taken: bool,
        next: Option<u32>,
        exception: Option<ExceptionCause>,
    ) -> &mut Self {
        let pc = self.pc;
        let after_ds = self.after_delay_slot.take();
        self.recs.push(ExecRecord {
            seq: self.recs.len() as u64,
            pc,
            word: encode(op, &f),
            op: Some(op),
            mem: None,
            taken,
            next_pc: 0,
            in_delay_slot: after_ds.is_some(),
            exception,
        });
        self.pc = next.or(after_ds).unwrap_or(pc + 4);
        self
    }

    /// A sequential instruction.
    fn op(&mut self, op: Op, f: Fields) -> &mut Self {
        self.push(op, f, false, None, None)
    }

    /// A branch that is not taken (no delay slots).
    fn not_taken(&mut self, op: Op, f: Fields) -> &mut Self {
        self.push(op, f, false, None, None)
    }

    /// A taken branch/jump without delay slots.
    fn taken(&mut self, op: Op, f: Fields, target: u32) -> &mut Self {
        self.push(op, f, true, Some(target), None)
    }

    /// A taken branch/jump with delay slots: the next instruction pushed is
    /// the delay slot, then execution continues at `target`.
    fn taken_ds(&mut self, op: Op, f: Fields, target: u32) -> &mut Self {
        self.push(op, f, true, None, None);
        self.after_delay_slot = Some(target);
        self
    }

    /// A branch that is not taken, with delay slots.
    fn not_taken_ds(&mut self, op: Op, f: Fields) -> &mut Self {
        self.push(op, f, false, None, None);
        self.after_delay_slot = Some(self.pc + 4);
        self
    }

    /// An instruction that raises `cause`; execution continues at the handler.
    fn fault(&mut self, op: Op, f: Fields, cause: ExceptionCause) -> &mut Self {
        self.push(op, f, false, Some(HANDLER), Some(cause))
    }

    /// Records with `next_pc` filled in from the following record.
    fn records(&self) -> Vec<ExecRecord> {
        let mut recs = self.recs.clone();
        for k in 0..recs.len() {
            recs[k].next_pc = recs.get(k + 1).map_or(self.pc, |n| n.pc);
        }
        recs
    }

    fn run(&self, config: PipelineConfig) -> PipelineTimeline {
        simulate(&self.records(), &config)
    }
}

fn r3(rd: u32, rs: u32, rt: u32) -> Fields {
    Fields { rd, rs, rt, ..Default::default() }
}

fn ri(rt: u32, rs: u32, imm: u32) -> Fields {
    Fields { rt, rs, imm, ..Default::default() }
}

fn cfg(forwarding: bool, branch_in_id: bool, delay_slots: bool) -> PipelineConfig {
    PipelineConfig { forwarding, branch_in_id, delay_slots }
}

const FWD: PipelineConfig = PipelineConfig { forwarding: true, branch_in_id: true, delay_slots: false };
const NO_FWD: PipelineConfig = PipelineConfig { forwarding: false, branch_in_id: true, delay_slots: false };

fn cycles(t: &PipelineTimeline) -> Vec<[u64; 5]> {
    t.entries.iter().map(|e| e.cycles).collect()
}

/// `(cycle, stage it waits to enter)` of the own (`true`) or blocked stalls.
fn stalls(e: &PipeEntry, own: bool) -> Vec<(u64, Stage)> {
    e.stalls.iter().filter(|s| s.is_own() == own).map(|s| (s.cycle, s.before)).collect()
}

fn gpr(n: u32) -> Reg {
    Reg::Gpr(n as u8)
}

fn note_texts(e: &PipeEntry) -> Vec<&str> {
    e.notes.iter().map(|n| n.text.as_str()).collect()
}

// ---------------------------------------------------------------- basics

#[test]
fn empty_trace() {
    let t = simulate(&[], &FWD);
    assert!(t.is_empty());
    assert_eq!(t.totals, Totals::default());
    assert_eq!(t.newest_known_cycle(), None);
    assert_eq!(t.snapshot(1), [StageSlot::Empty; 5]);
    assert_eq!(window_stats(t.tail(10)), WindowStats::default());
}

#[test]
fn independent_alu_ops_flow_one_per_cycle() {
    let t = Trace::new().op(Op::Addi, ri(T0, 0, 1)).op(Op::Addi, ri(T1, 0, 2)).op(Op::Addi, ri(T2, 0, 3)).run(FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 4, 5, 6], [3, 4, 5, 6, 7]]);
    assert!(t.entries.iter().all(|e| e.stalls.is_empty() && e.forwards.is_empty() && e.notes.is_empty()));
    assert_eq!(t.totals.instructions, 3);
    assert_eq!(t.totals.cycles, 7);
    assert_eq!((t.totals.stalls, t.totals.squashed, t.totals.forwards), (0, 0, 0));
    assert!((t.totals.cpi - 7.0 / 3.0).abs() < 1e-9);
    assert!((t.totals.steady_cpi - 1.0).abs() < 1e-9);
    assert_eq!(t.newest_known_cycle(), Some(3));
}

#[test]
fn stage_metadata() {
    assert_eq!(Stage::ALL.map(|s| s.label()), ["IF", "ID", "EX", "MEM", "WB"]);
    assert_eq!(Stage::Ex.output_register(), "EX/MEM");
    assert_eq!(Stage::Mem.output_register(), "MEM/WB");
    assert_eq!(Stage::Wb.next(), None);
    assert_eq!(Stage::If.next(), Some(Stage::Id));
    assert_eq!(PipelineConfig::default(), FWD);
    assert_eq!(cfg(true, false, false).branch_stage(), Stage::Ex);
}

// ---------------------------------------------------------------- ALU -> ALU

#[test]
fn alu_to_alu_with_forwarding_never_stalls() {
    let t = Trace::new()
        .op(Op::Add, r3(T0, T1, T2)) // add $t0, $t1, $t2
        .op(Op::Sub, r3(T3, T0, T1)) // sub $t3, $t0, $t1   (distance 1)
        .op(Op::Or, r3(T2, T0, T0)) //  or  $t2, $t0, $t0   (distance 2)
        .op(Op::And, r3(T1, T0, T3)) // and $t1, $t0, $t3   ($t0 distance 3, $t3 distance 2)
        .run(FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 4, 5, 6], [3, 4, 5, 6, 7], [4, 5, 6, 7, 8]]);
    assert_eq!(t.totals.stalls, 0);
    // Distance 1: EX/MEM -> EX in cycle 4.
    assert_eq!(
        t.entries[1].forwards,
        vec![Forward { from_seq: 0, from_stage: Stage::Ex, to_stage: Stage::Ex, reg: gpr(T0), cycle: 4 }]
    );
    assert_eq!(
        note_texts(&t.entries[1]),
        vec![
            "data hazard on $t0 resolved by forwarding: add result goes from the EX/MEM register straight to \
             sub's ALU input in EX - no stall"
        ]
    );
    // Distance 2: MEM/WB -> EX in cycle 5.
    assert_eq!(
        t.entries[2].forwards,
        vec![Forward { from_seq: 0, from_stage: Stage::Mem, to_stage: Stage::Ex, reg: gpr(T0), cycle: 5 }]
    );
    // Distance 3: $t0 comes from the register file (written in the first half
    // of cycle 5, read in the second half); $t3 is forwarded from MEM/WB.
    assert_eq!(
        t.entries[3].forwards,
        vec![Forward { from_seq: 1, from_stage: Stage::Mem, to_stage: Stage::Ex, reg: gpr(T3), cycle: 6 }]
    );
    assert_eq!(t.totals.forwards, 3);
    assert!(t.entries.iter().flat_map(|e| &e.notes).all(|n| n.kind == HazardKind::Forwarded));
}

#[test]
fn alu_to_alu_without_forwarding_waits_for_write_back() {
    // Distance 1: two stalls, ID lines up with the producer's WB (cycle 5).
    let t = Trace::new().op(Op::Add, r3(T0, T1, T2)).op(Op::Sub, r3(T3, T0, T1)).op(Op::Or, r3(T2, T1, T1)).run(NO_FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 5, 6, 7, 8], [5, 6, 7, 8, 9]]);
    assert_eq!(stalls(&t.entries[1], true), vec![(3, Stage::Id), (4, Stage::Id)]);
    assert!(t.entries[2].stalls.is_empty());
    assert!(t.entries.iter().all(|e| e.forwards.is_empty()));
    assert_eq!(t.totals.stalls, 2);
    assert_eq!(t.totals.cycles, 9);
    let note = &t.entries[1].notes[0];
    assert_eq!(note.kind, HazardKind::DataStall);
    assert_eq!(note.stalls, 2);
    assert_eq!(
        note.text,
        "data hazard on $t0: forwarding is off, so sub must read $t0 from the register file in ID, after add \
         writes it back in WB (cycle 5) - 2 stalls"
    );
    assert_eq!(t.entries[1].stalls[0].cause, StallCause::Data { reg: gpr(T0), producer_seq: 0 });

    // Distance 2: one stall. Distance 3: none (split-cycle register file).
    let t = Trace::new().op(Op::Add, r3(T0, T1, T2)).op(Op::Addi, ri(T3, 0, 1)).op(Op::Sub, r3(T3, T0, T1)).run(NO_FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 4, 5, 6], [3, 5, 6, 7, 8]]);
    assert_eq!(stalls(&t.entries[2], true), vec![(4, Stage::Id)]);
    let t = Trace::new()
        .op(Op::Add, r3(T0, T1, T2))
        .op(Op::Addi, ri(T3, 0, 1))
        .op(Op::Addi, ri(T3, 0, 2))
        .op(Op::Sub, r3(T3, T0, T1))
        .run(NO_FWD);
    assert_eq!(t.entries[3].cycles, [4, 5, 6, 7, 8]);
    assert!(t.entries[3].stalls.is_empty() && t.entries[3].notes.is_empty());
}

#[test]
fn several_producers_without_forwarding() {
    // add $t0; add $t1; add $t2, $t0, $t1: $t1 (WB 6) is the binding wait.
    let t =
        Trace::new().op(Op::Add, r3(T0, T1, T2)).op(Op::Add, r3(T1, T2, T2)).op(Op::Add, r3(T2, T0, T1)).run(NO_FWD);
    assert_eq!(cycles(&t)[2], [3, 6, 7, 8, 9]);
    assert_eq!(stalls(&t.entries[2], true), vec![(4, Stage::Id), (5, Stage::Id)]);
    assert_eq!(t.entries[2].stalls[0].cause, StallCause::Data { reg: gpr(T1), producer_seq: 1 });
    let notes = &t.entries[2].notes;
    assert_eq!(notes.len(), 2);
    assert_eq!(notes[0].stalls, 0);
    assert!(notes[0].text.starts_with("data hazard on $t0:"));
    assert!(notes[0].text.ends_with("- covered by the stall for $t1"), "{}", notes[0].text);
    assert_eq!(notes[1].stalls, 2);
    assert!(notes[1].text.ends_with("(cycle 6) - 2 stalls"), "{}", notes[1].text);
    assert_eq!(t.totals.stalls, 2);
}

// ---------------------------------------------------------------- loads

#[test]
fn load_use_with_forwarding_costs_one_stall() {
    let t = Trace::new()
        .op(Op::Lw, ri(T0, SP, 0)) //   lw  $t0, 0($sp)
        .op(Op::Add, r3(T1, T0, T2)) // add $t1, $t0, $t2
        .op(Op::Or, r3(T3, T1, T1)) //  or  $t3, $t1, $t1
        .op(Op::Addi, ri(T2, 0, 7)) //  addi $t2, $zero, 7
        .run(FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 5, 6, 7], [3, 5, 6, 7, 8], [5, 6, 7, 8, 9]]);
    // add waits in ID for one cycle; the bubble goes into EX.
    assert_eq!(stalls(&t.entries[1], true), vec![(4, Stage::Ex)]);
    assert_eq!(
        t.entries[1].forwards,
        vec![Forward { from_seq: 0, from_stage: Stage::Mem, to_stage: Stage::Ex, reg: gpr(T0), cycle: 5 }]
    );
    let note = &t.entries[1].notes[0];
    assert_eq!(note.kind, HazardKind::LoadUse);
    assert_eq!(note.stalls, 1);
    assert_eq!(note.cycle, 5);
    assert_eq!(
        note.text,
        "load-use hazard on $t0: lw result is available after MEM, add needs it in EX - 1 stall (then forwarded \
         from MEM/WB)"
    );
    // or waits behind add in IF (not an extra bubble), then gets $t1 from EX/MEM.
    assert_eq!(stalls(&t.entries[2], false), vec![(4, Stage::Id)]);
    assert!(stalls(&t.entries[2], true).is_empty());
    assert_eq!(t.entries[2].stalls[0].cause, StallCause::Blocked { by_seq: 1 });
    assert_eq!(t.entries[2].forwards[0].from_stage, Stage::Ex);
    assert_eq!(t.totals.stalls, 1);
    assert_eq!(t.totals.cycles, 9);
    assert!((t.totals.steady_cpi - 5.0 / 4.0).abs() < 1e-9);

    // The classic diagram rows.
    let row = |e: &PipeEntry| e.cells().into_iter().map(|c| (c.cycle, c.kind)).collect::<Vec<_>>();
    assert_eq!(
        row(&t.entries[1]),
        vec![
            (2, CellKind::Stage(Stage::If)),
            (3, CellKind::Stage(Stage::Id)),
            (4, CellKind::Stall { before: Stage::Ex, own: true }),
            (5, CellKind::Stage(Stage::Ex)),
            (6, CellKind::Stage(Stage::Mem)),
            (7, CellKind::Stage(Stage::Wb)),
        ]
    );
    assert_eq!(row(&t.entries[2])[1], (4, CellKind::Stall { before: Stage::Id, own: false }));
}

#[test]
fn load_use_without_forwarding_costs_two_stalls() {
    let t = Trace::new().op(Op::Lw, ri(T0, SP, 0)).op(Op::Add, r3(T1, T0, T2)).run(NO_FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 5, 6, 7, 8]]);
    assert_eq!(stalls(&t.entries[1], true), vec![(3, Stage::Id), (4, Stage::Id)]);
    assert_eq!(t.entries[1].notes[0].kind, HazardKind::DataStall);
}

#[test]
fn load_then_independent_then_use_needs_no_stall() {
    let t = Trace::new().op(Op::Lw, ri(T0, SP, 0)).op(Op::Addi, ri(T3, 0, 1)).op(Op::Add, r3(T1, T0, T2)).run(FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 4, 5, 6], [3, 4, 5, 6, 7]]);
    assert_eq!(
        t.entries[2].forwards,
        vec![Forward { from_seq: 0, from_stage: Stage::Mem, to_stage: Stage::Ex, reg: gpr(T0), cycle: 5 }]
    );
    assert_eq!(t.entries[2].notes[0].kind, HazardKind::Forwarded);
    assert!(t.entries[2].notes[0].text.contains("from the MEM/WB register"));
}

#[test]
fn store_of_loaded_value_stalls_like_any_operand() {
    // lw $t0, 0($sp); sw $t0, 4($sp): textbook hazard unit, 1 stall.
    let t = Trace::new().op(Op::Lw, ri(T0, SP, 0)).op(Op::Sw, ri(T0, SP, 4)).run(FWD);
    assert_eq!(t.entries[1].cycles, [2, 3, 5, 6, 7]);
    assert_eq!(t.entries[1].notes[0].kind, HazardKind::LoadUse);
}

#[test]
fn double_precision_pairs_are_one_dependence() {
    // ldc1 $f0, 0($sp); add.d $f2, $f0, $f0
    let t = Trace::new()
        .op(Op::Ldc1, Fields { ft: 0, rs: SP, ..Default::default() })
        .op(Op::AddD, Fields { fd: 2, fs: 0, ft: 0, ..Default::default() })
        .run(FWD);
    assert_eq!(t.entries[1].cycles, [2, 3, 5, 6, 7]);
    assert_eq!(t.entries[1].forwards.len(), 2);
    assert_eq!(
        note_texts(&t.entries[1]),
        vec![
            "load-use hazard on $f0/$f1: ldc1 result is available after MEM, add.d needs it in EX - 1 stall (then \
             forwarded from MEM/WB)"
        ]
    );
}

#[test]
fn hi_lo_dependences_forward() {
    let t = Trace::new().op(Op::Mult, r3(0, T0, T1)).op(Op::Madd, r3(0, T0, T1)).op(Op::Mflo, r3(T2, 0, 0)).run(FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 4, 5, 6], [3, 4, 5, 6, 7]]);
    assert!(t.entries[1].notes[0].text.starts_with("data hazard on hi/lo resolved by forwarding: mult"));
    assert_eq!(
        t.entries[2].forwards,
        vec![Forward { from_seq: 1, from_stage: Stage::Ex, to_stage: Stage::Ex, reg: Reg::Lo, cycle: 5 }]
    );
}

// ---------------------------------------------------------------- branches

#[test]
fn branch_in_id_after_alu_stalls_once_and_forwards_to_id() {
    let t = Trace::new()
        .op(Op::Add, r3(T0, T1, T2))
        .not_taken(Op::Beq, ri(0, T0, 3)) // beq $t0, $zero, +3
        .op(Op::Addi, ri(T3, 0, 1))
        .run(FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 4, 5, 6, 7], [4, 5, 6, 7, 8]]);
    assert_eq!(stalls(&t.entries[1], true), vec![(3, Stage::Id)]);
    assert_eq!(
        t.entries[1].forwards,
        vec![Forward { from_seq: 0, from_stage: Stage::Ex, to_stage: Stage::Id, reg: gpr(T0), cycle: 4 }]
    );
    assert_eq!(
        t.entries[1].control,
        Some(ControlInfo { kind: ControlKind::Branch, taken: false, resolve_stage: Stage::Id, resolve_cycle: 4 })
    );
    assert_eq!(
        note_texts(&t.entries[1]),
        vec![
            "branch hazard on $t0: add result is available after EX, beq needs it in ID, where branches and jumps \
             are resolved - 1 stall (then forwarded from EX/MEM)",
            "beq is not taken (resolved in ID): predict-not-taken already fetched the right instruction - no \
             penalty",
        ]
    );
    assert_eq!(t.entries[1].notes[0].kind, HazardKind::BranchData);
    assert_eq!(t.entries[1].notes[1].kind, HazardKind::ControlNotTaken);
    assert!(t.entries[1].squashed.is_empty());
}

#[test]
fn branch_in_id_after_load_stalls_twice() {
    let t = Trace::new().op(Op::Lw, ri(T0, SP, 0)).not_taken(Op::Beq, ri(0, T0, 3)).run(FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 5, 6, 7, 8]]);
    assert_eq!(stalls(&t.entries[1], true), vec![(3, Stage::Id), (4, Stage::Id)]);
    // Read from the register file in the same cycle lw writes it back.
    assert!(t.entries[1].forwards.is_empty());
    assert!(t.entries[1].notes[0].text.ends_with(
        "lw result is available after MEM, beq needs it in ID, where branches and jumps are resolved - 2 stalls"
    ));
}

#[test]
fn branch_in_id_two_after_load_stalls_once() {
    let t = Trace::new().op(Op::Lw, ri(T0, SP, 0)).op(Op::Addi, ri(T3, 0, 1)).not_taken(Op::Bne, ri(0, T0, 3)).run(FWD);
    assert_eq!(t.entries[2].cycles, [3, 5, 6, 7, 8]);
    assert_eq!(stalls(&t.entries[2], true), vec![(4, Stage::Id)]);
}

#[test]
fn branch_in_ex_uses_alu_forwarding() {
    let config = cfg(true, false, false);
    let t = Trace::new().op(Op::Add, r3(T0, T1, T2)).not_taken(Op::Beq, ri(0, T0, 3)).run(config);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 4, 5, 6]]);
    assert_eq!(t.entries[1].forwards[0].to_stage, Stage::Ex);
    assert_eq!(t.entries[1].control.unwrap().resolve_cycle, 4);

    let t = Trace::new().op(Op::Lw, ri(T0, SP, 0)).not_taken(Op::Beq, ri(0, T0, 3)).run(config);
    assert_eq!(t.entries[1].cycles, [2, 3, 5, 6, 7]);
    assert_eq!(t.entries[1].notes[0].kind, HazardKind::LoadUse);
}

#[test]
fn branch_without_forwarding_reads_register_file() {
    let t = Trace::new().op(Op::Add, r3(T0, T1, T2)).not_taken(Op::Beq, ri(0, T0, 3)).run(NO_FWD);
    assert_eq!(t.entries[1].cycles, [2, 5, 6, 7, 8]);
    assert_eq!(t.entries[1].notes[0].kind, HazardKind::DataStall);
    assert!(t.entries[1].notes[0].text.contains("forwarding is off"));
}

#[test]
fn taken_branch_resolved_in_id_squashes_one() {
    let t = Trace::new()
        .taken(Op::Beq, ri(0, 0, 3), BASE + 0x10) // beq $zero, $zero, +3
        .op(Op::Addi, ri(T0, 0, 1))
        .run(FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [3, 4, 5, 6, 7]]);
    assert_eq!(
        t.entries[0].squashed,
        vec![SquashedSlot { pc: BASE + 4, fetch_cycle: 2, decode_cycle: None, flush_cycle: 2, cause_seq: 0 }]
    );
    assert_eq!(
        note_texts(&t.entries[0]),
        vec![
            "control hazard: beq is taken to 0x00400010, resolved in ID: the 1 instruction fetched after it is \
             squashed (predict not-taken)"
        ]
    );
    assert_eq!(t.entries[0].notes[0].squashed, 1);
    assert_eq!(t.totals.squashed, 1);
    assert_eq!(t.totals.cycles, 7);
}

#[test]
fn taken_branch_resolved_in_ex_squashes_two() {
    let t =
        Trace::new().taken(Op::Beq, ri(0, 0, 3), BASE + 0x10).op(Op::Addi, ri(T0, 0, 1)).run(cfg(true, false, false));
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [4, 5, 6, 7, 8]]);
    assert_eq!(
        t.entries[0].squashed,
        vec![
            SquashedSlot { pc: BASE + 4, fetch_cycle: 2, decode_cycle: Some(3), flush_cycle: 3, cause_seq: 0 },
            SquashedSlot { pc: BASE + 8, fetch_cycle: 3, decode_cycle: None, flush_cycle: 3, cause_seq: 0 },
        ]
    );
    assert!(t.entries[0].notes[0].text.contains("resolved in EX: the 2 instructions fetched after it are squashed"));
    assert_eq!(t.totals.squashed, 2);

    // Squashed slots in the diagram: IF, then ID for the first one.
    let cells: Vec<_> = t.entries[0].squashed[0].cells().into_iter().map(|c| (c.cycle, c.kind)).collect();
    assert_eq!(cells, vec![(2, CellKind::Stage(Stage::If)), (3, CellKind::Stage(Stage::Id))]);
}

#[test]
fn stalled_taken_branch_in_ex_holds_wrong_path_fetch_in_if() {
    // lw $t0; beq $t0, ... taken, branch resolved in EX: 1 load-use stall,
    // the first wrong-path fetch waits in IF during the stall.
    let t = Trace::new()
        .op(Op::Lw, ri(T0, SP, 0))
        .taken(Op::Beq, ri(0, T0, 3), BASE + 0x20)
        .op(Op::Addi, ri(T1, 0, 1))
        .run(cfg(true, false, false));
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 5, 6, 7], [6, 7, 8, 9, 10]]);
    assert_eq!(
        t.entries[1].squashed,
        vec![
            SquashedSlot { pc: BASE + 8, fetch_cycle: 3, decode_cycle: Some(5), flush_cycle: 5, cause_seq: 1 },
            SquashedSlot { pc: BASE + 12, fetch_cycle: 5, decode_cycle: None, flush_cycle: 5, cause_seq: 1 },
        ]
    );
}

#[test]
fn delay_slot_fills_the_slot_when_resolved_in_id() {
    let t = Trace::new()
        .taken_ds(Op::Beq, ri(0, 0, 3), BASE + 0x10)
        .op(Op::Addi, ri(T0, 0, 1)) // delay slot
        .op(Op::Addi, ri(T1, 0, 2)) // target
        .run(cfg(true, true, true));
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 4, 5, 6], [3, 4, 5, 6, 7]]);
    assert!(t.entries[1].in_delay_slot);
    assert!(t.entries.iter().all(|e| e.squashed.is_empty()));
    assert_eq!(
        note_texts(&t.entries[0]),
        vec![
            "control hazard: beq is taken to 0x00400010, resolved in ID: the delay-slot instruction fills the only \
             slot - no penalty"
        ]
    );
    assert_eq!(t.totals.squashed, 0);
}

#[test]
fn delay_slot_fills_first_of_two_slots_when_resolved_in_ex() {
    let t = Trace::new()
        .taken_ds(Op::Beq, ri(0, 0, 3), BASE + 0x10)
        .op(Op::Addi, ri(T0, 0, 1))
        .op(Op::Addi, ri(T1, 0, 2))
        .run(cfg(true, false, true));
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 4, 5, 6], [4, 5, 6, 7, 8]]);
    assert!(t.entries[0].squashed.is_empty());
    // The wrong-path fetch follows the delay slot.
    assert_eq!(
        t.entries[1].squashed,
        vec![SquashedSlot { pc: BASE + 8, fetch_cycle: 3, decode_cycle: None, flush_cycle: 3, cause_seq: 0 }]
    );
    assert!(t.entries[0].notes[0].text.ends_with(
        "resolved in EX: the delay-slot instruction fills the first slot and 1 wrong-path fetch is squashed"
    ));
    assert_eq!(t.totals.squashed, 1);
}

#[test]
fn not_taken_branch_with_delay_slot_has_no_penalty() {
    let t = Trace::new()
        .not_taken_ds(Op::Bne, ri(0, 0, 3))
        .op(Op::Addi, ri(T0, 0, 1))
        .op(Op::Addi, ri(T1, 0, 2))
        .run(cfg(true, false, true));
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 4, 5, 6], [3, 4, 5, 6, 7]]);
    assert_eq!(t.entries[0].notes[0].kind, HazardKind::ControlNotTaken);
    assert_eq!(t.totals.squashed, 0);
}

#[test]
fn delayed_branch_at_end_of_trace() {
    let t = Trace::new().op(Op::Addi, ri(T0, 0, 1)).taken_ds(Op::J, Fields::default(), BASE).run(cfg(true, true, true));
    assert!(t.entries[1].squashed.is_empty());
    assert_eq!(
        note_texts(&t.entries[1]),
        vec![
            "j jumps (resolved in ID); its delay-slot instruction executes next, then fetching continues at the target"
        ]
    );
}

#[test]
fn taken_branch_at_end_of_trace_still_shows_squash() {
    let t =
        Trace::new().taken(Op::J, Fields { target: (BASE + 0x40) >> 2, ..Default::default() }, BASE + 0x40).run(FWD);
    assert_eq!(t.entries[0].squashed.len(), 1);
    assert!(t.entries[0].notes[0].text.starts_with("control hazard: j jumps to 0x00400040, resolved in ID"));
}

#[test]
fn jr_needs_its_register_in_id() {
    // lw $ra, 0($sp); jr $ra; (target)
    let t = Trace::new()
        .op(Op::Lw, ri(RA, SP, 0))
        .taken(Op::Jr, Fields { rs: RA, ..Default::default() }, BASE + 0x100)
        .op(Op::Addi, ri(T0, 0, 1))
        .run(FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 5, 6, 7, 8], [6, 7, 8, 9, 10]]);
    assert_eq!(stalls(&t.entries[1], true), vec![(3, Stage::Id), (4, Stage::Id)]);
    assert_eq!(
        t.entries[1].squashed,
        vec![SquashedSlot { pc: BASE + 8, fetch_cycle: 5, decode_cycle: None, flush_cycle: 5, cause_seq: 1 }]
    );
    assert_eq!(t.entries[1].control.unwrap().kind, ControlKind::Jump);
    assert!(t.entries[1].notes[0].text.starts_with("branch hazard on $ra: lw result is available after MEM, jr"));
    assert!(t.entries[1].notes[1].text.starts_with("control hazard: jr jumps to 0x00400100, resolved in ID"));
    assert_eq!((t.totals.stalls, t.totals.squashed), (2, 1));

    // After an ALU write of $ra: one stall, value forwarded EX/MEM -> ID.
    let t = Trace::new()
        .op(Op::Addiu, ri(RA, RA, 8))
        .taken(Op::Jr, Fields { rs: RA, ..Default::default() }, BASE + 0x100)
        .run(FWD);
    assert_eq!(t.entries[1].cycles, [2, 4, 5, 6, 7]);
    assert_eq!(t.entries[1].forwards[0].from_stage, Stage::Ex);
    assert_eq!(t.entries[1].forwards[0].to_stage, Stage::Id);
}

#[test]
fn jal_link_feeds_jr() {
    // jal f; f: jr $ra   (no delay slots, branch in ID)
    let t = Trace::new()
        .taken(Op::Jal, Fields { target: (BASE + 0x40) >> 2, ..Default::default() }, BASE + 0x40)
        .taken(Op::Jr, Fields { rs: RA, ..Default::default() }, BASE + 4)
        .run(FWD);
    // jal: [1..5], squash at 2; jr fetched at 3, ID 4 >= jal EX 3 + 1: no stall.
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [3, 4, 5, 6, 7]]);
    assert_eq!(
        t.entries[1].forwards,
        vec![Forward { from_seq: 0, from_stage: Stage::Ex, to_stage: Stage::Id, reg: gpr(RA), cycle: 4 }]
    );
}

#[test]
fn eret_has_no_delay_slot() {
    let t = Trace::new()
        .push(Op::Eret, Fields::default(), true, Some(BASE + 0x20), None)
        .op(Op::Addi, ri(T0, 0, 1))
        .run(cfg(true, true, true));
    assert_eq!(t.entries[0].squashed.len(), 1);
    assert_eq!(t.entries[0].control.unwrap().kind, ControlKind::Eret);
    assert!(t.entries[0].notes[0].text.contains("eret returns from the exception handler to 0x00400020"));
}

#[test]
fn infers_delay_slots_from_the_trace() {
    let with = Trace::new().taken_ds(Op::Beq, ri(0, 0, 3), BASE + 0x10).op(Op::Addi, ri(T0, 0, 1)).records();
    assert_eq!(infer_delay_slots(&with), Some(true));
    let without = Trace::new().taken(Op::Beq, ri(0, 0, 3), BASE + 0x10).op(Op::Addi, ri(T0, 0, 1)).records();
    assert_eq!(infer_delay_slots(&without), Some(false));
    let none = Trace::new().op(Op::Addi, ri(T0, 0, 1)).records();
    assert_eq!(infer_delay_slots(&none), None);
}

// ---------------------------------------------------------------- exceptions & interrupts

#[test]
fn overflow_flushes_the_pipeline() {
    let t = Trace::new()
        .fault(Op::Add, r3(T0, T1, T2), ExceptionCause::Overflow)
        .op(Op::Addu, r3(T1, T0, T0)) // handler: reads $t0, which add never wrote
        .run(FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [4, 5, 6, 7, 8]]);
    assert_eq!(
        t.entries[0].exception,
        Some(ExceptionInfo { cause: ExceptionCause::Overflow, stage: Stage::Ex, cycle: 3 })
    );
    assert_eq!(
        t.entries[0].squashed,
        vec![
            SquashedSlot { pc: BASE + 4, fetch_cycle: 2, decode_cycle: Some(3), flush_cycle: 3, cause_seq: 0 },
            SquashedSlot { pc: BASE + 8, fetch_cycle: 3, decode_cycle: None, flush_cycle: 3, cause_seq: 0 },
        ]
    );
    assert_eq!(
        note_texts(&t.entries[0]),
        vec![
            "add raised an exception (arithmetic overflow) detected in EX: it is cancelled and the 2 younger \
             instructions are squashed; fetching restarts at 0x80000180"
        ]
    );
    assert!(t.entries[1].forwards.is_empty() && t.entries[1].notes.is_empty());
    let kinds: Vec<_> = t.entries[0].cells().into_iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        vec![
            CellKind::Stage(Stage::If),
            CellKind::Stage(Stage::Id),
            CellKind::Stage(Stage::Ex),
            CellKind::Flushed(Stage::Mem),
            CellKind::Flushed(Stage::Wb),
        ]
    );
    assert_eq!(t.occupant(Stage::Mem, 4), StageSlot::Flushed { index: 0 });
}

#[test]
fn exception_stages() {
    use super::model::exception_stage;
    use ExceptionCause::*;
    assert_eq!(exception_stage(ReservedInstruction, None), Stage::Id);
    assert_eq!(exception_stage(Breakpoint, Some(Op::Break)), Stage::Id);
    assert_eq!(exception_stage(Trap, Some(Op::Teq)), Stage::Ex);
    assert_eq!(exception_stage(AddressLoad, Some(Op::Lw)), Stage::Mem);
    assert_eq!(exception_stage(AddressStore, Some(Op::Sw)), Stage::Mem);
    // A misaligned PC (e.g. after jr to a bad address) faults on fetch.
    assert_eq!(exception_stage(AddressLoad, Some(Op::Add)), Stage::If);
    assert_eq!(exception_stage(AddressLoad, None), Stage::If);
}

#[test]
fn unknown_instruction_raises_in_id() {
    let mut recs = Trace::new().op(Op::Addi, ri(T0, 0, 1)).records();
    recs[0].op = None;
    recs[0].word = 0xFC00_0000;
    recs[0].exception = Some(ExceptionCause::ReservedInstruction);
    let t = simulate(&recs, &FWD);
    let e = &t.entries[0];
    assert_eq!(e.exception.unwrap().stage, Stage::Id);
    assert_eq!(e.squashed.len(), 1);
    assert!(
        e.notes[0].text.starts_with("the unknown instruction raised an exception (reserved (unknown) instruction)")
    );
}

#[test]
fn interrupt_redirect_is_noted_without_penalty() {
    let mut recs = Trace::new().op(Op::Addi, ri(T0, 0, 1)).op(Op::Addi, ri(T1, 0, 1)).records();
    recs[1].pc = HANDLER;
    let t = simulate(&recs, &FWD);
    assert_eq!(cycles(&t), vec![[1, 2, 3, 4, 5], [2, 3, 4, 5, 6]]);
    assert_eq!(t.entries[1].notes[0].kind, HazardKind::Redirect);
    assert!(t.entries[1].notes[0].text.starts_with("execution continued at 0x80000180 instead of 0x00400004"));
}

// ---------------------------------------------------------------- snapshots & windows

#[test]
fn snapshot_shows_stalls_as_held_instructions_and_bubbles() {
    let t = Trace::new()
        .op(Op::Lw, ri(T0, SP, 0))
        .op(Op::Add, r3(T1, T0, T2))
        .op(Op::Or, r3(T3, T1, T1))
        .op(Op::Addi, ri(T2, 0, 7))
        .run(FWD);
    use StageSlot::*;
    assert_eq!(t.snapshot(1), [Instr { index: 0, held: false }, Empty, Empty, Empty, Empty]);
    assert_eq!(
        t.snapshot(4),
        [
            Instr { index: 2, held: true },
            Instr { index: 1, held: true },
            Bubble { from_stall: true },
            Instr { index: 0, held: false },
            Empty,
        ]
    );
    assert_eq!(
        t.snapshot(5),
        [
            Instr { index: 3, held: false },
            Instr { index: 2, held: false },
            Instr { index: 1, held: false },
            Bubble { from_stall: true },
            Instr { index: 0, held: false },
        ]
    );
    assert_eq!(t.snapshot(6)[4], Bubble { from_stall: true });
    assert_eq!(t.snapshot(20), [Empty; 5]);
    assert_eq!(t.newest_known_cycle(), Some(5));
}

#[test]
fn snapshot_shows_squashed_fetches_and_flush_bubbles() {
    let t =
        Trace::new().taken(Op::Beq, ri(0, 0, 3), BASE + 0x10).op(Op::Addi, ri(T0, 0, 1)).run(cfg(true, false, false));
    use StageSlot::*;
    assert_eq!(
        t.snapshot(3),
        [Squashed { owner: 0, slot: 1 }, Squashed { owner: 0, slot: 0 }, Instr { index: 0, held: false }, Empty, Empty,]
    );
    assert_eq!(
        t.snapshot(4),
        [
            Instr { index: 1, held: false },
            Bubble { from_stall: false },
            Bubble { from_stall: false },
            Instr { index: 0, held: false },
            Empty,
        ]
    );
}

#[test]
fn window_statistics() {
    let t = Trace::new()
        .op(Op::Lw, ri(T0, SP, 0))
        .op(Op::Add, r3(T1, T0, T2))
        .taken(Op::Beq, ri(0, 0, 3), BASE + 0x20)
        .op(Op::Addi, ri(T2, 0, 7))
        .run(FWD);
    let all = window_stats(&t.entries);
    assert_eq!(all.instructions, 4);
    assert_eq!((all.first_cycle, all.last_cycle), (1, t.totals.cycles));
    assert_eq!((all.stalls, all.squashed, all.forwards), (1, 1, 1));
    assert_eq!(all.cycles(), t.totals.cycles);
    let tail = window_stats(t.tail(2));
    assert_eq!(tail.instructions, 2);
    assert_eq!(tail.first_cycle, t.entries[2].first_cycle());
    assert_eq!((tail.stalls, tail.squashed), (0, 1));
    assert_eq!(t.tail(100).len(), 4);
    assert_eq!(t.index_of_seq(2), Some(2));
    assert_eq!(t.entry_by_seq(9), None);
}

#[test]
fn nop_is_named_nop() {
    assert_eq!(super::model::mnemonic(Some(Op::Sll), 0), "nop");
    assert_eq!(super::model::mnemonic(Some(Op::Sll), 0x0008_4080), "sll");
}

#[test]
fn every_simulated_timeline_is_consistent() {
    // A longer mixed program under every forwarding / branch-stage setting: stage cycles
    // strictly increase per stage across entries, every gap is a recorded
    // stall, and the totals match the entries.
    let mut tr = Trace::new();
    tr.op(Op::Lw, ri(T0, SP, 0))
        .op(Op::Add, r3(T1, T0, T0))
        .not_taken(Op::Beq, ri(0, T1, 2))
        .op(Op::Mult, r3(0, T1, T0))
        .op(Op::Mflo, r3(T2, 0, 0))
        .taken(Op::Bne, ri(0, T2, 4), BASE + 0x40)
        .op(Op::Sw, ri(T2, SP, 4))
        .op(Op::Lw, ri(T3, SP, 4))
        .taken(Op::Jr, Fields { rs: T3, ..Default::default() }, BASE + 0x80)
        .op(Op::Addi, ri(T0, T3, 1));
    for bits in 0..4u8 {
        let config = cfg(bits & 1 != 0, bits & 2 != 0, false);
        let t = tr.run(config);
        for s in Stage::ALL {
            assert!(t.entries.windows(2).all(|w| w[0].cycle(s) < w[1].cycle(s)), "{config:?} {s}");
        }
        for e in &t.entries {
            let gaps = (e.cycle(Stage::Id) - e.cycle(Stage::If) - 1) + (e.cycle(Stage::Ex) - e.cycle(Stage::Id) - 1);
            assert_eq!(gaps as usize, e.stalls.len(), "{config:?} seq {}", e.seq);
            assert_eq!(e.cycle(Stage::Mem), e.cycle(Stage::Ex) + 1);
            assert_eq!(e.cycle(Stage::Wb), e.cycle(Stage::Ex) + 2);
            assert_eq!(e.cells().len() as u64, e.last_cycle() - e.first_cycle() + 1);
        }
        let stalls: u32 = t.entries.iter().flat_map(|e| &e.notes).map(|n| n.stalls).sum();
        assert_eq!(stalls as u64, t.totals.stalls, "{config:?}");
        let squashed: u32 = t.entries.iter().flat_map(|e| &e.notes).map(|n| n.squashed).sum();
        assert_eq!(squashed as u64, t.totals.squashed, "{config:?}");
        assert_eq!(t.totals.cycles, t.entries.last().unwrap().last_cycle());
        // Every cycle of every stage holds exactly one thing.
        for c in 1..=t.totals.cycles {
            let snap = t.snapshot(c);
            for (i, slot) in snap.iter().enumerate() {
                if let StageSlot::Instr { index, .. } = slot {
                    assert_eq!(t.entries[*index].stage_at(c).map(|(s, _)| s), Some(Stage::ALL[i]));
                }
            }
        }
    }
}
