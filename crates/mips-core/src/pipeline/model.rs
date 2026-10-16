//! The timing algorithm behind [`super::simulate`].
//!
//! Instructions are processed in execution order. For each one we compute,
//! in this order:
//!
//! 1. **IF**: the cycle it is fetched — when the instruction ahead leaves IF
//!    (moves to ID), and never before a pending redirect lets fetching resume.
//! 2. **ID**: the first cycle the ID stage is free (the instruction ahead has
//!    moved on to EX). Cycles spent waiting for that are *blocked* stalls.
//! 3. **Data hazards**: for every source register, the most recent earlier
//!    instruction that writes it (the producer) determines the earliest cycle
//!    the consumer may be in the stage where it needs the value (its last ID
//!    cycle, or EX). The latest such cycle wins; the instruction is held in
//!    ID until then, and the difference to the structural earliest cycle is
//!    the number of bubbles inserted into EX.
//! 4. **Forwarding**: a value is forwarded when it is not yet in the register
//!    file at the consumer's last register read; its source is the pipeline
//!    register holding it in the cycle it is used.
//! 5. **Control**: after a taken branch/jump (or after its delay slot) and
//!    after an exception, the sequential fetches made before the redirect is
//!    known are squashed, and fetching resumes the cycle after.

use super::{
    ControlInfo, ControlKind, ExceptionInfo, Forward, HazardKind, HazardNote, PipeEntry, PipelineConfig,
    PipelineTimeline, SquashedSlot, Stage, Stall, StallCause, Totals,
};
use crate::exceptions::ExceptionCause;
use crate::isa::usage::{Reg, reg_usage};
use crate::isa::{Instr, Op};
use crate::layout::{EXCEPTION_HANDLER, TEXT_BASE};
use crate::trace::ExecRecord;

/// The source registers of one instruction that come from the same producer.
struct DepGroup {
    /// Index of the producer in `entries`.
    producer: usize,
    regs: Vec<Reg>,
    /// Earliest cycle the consumer may be in the stage where it needs the values.
    required: u64,
}

/// A fetch redirect waiting to be applied: resolved in `resolve_cycle`,
/// caused by the entry at index `cause`.
#[derive(Clone, Copy)]
struct Redirect {
    resolve_cycle: u64,
    cause: usize,
}

/// Replay `records`; the first one is fetched in `first_cycle` (>= 1).
pub(super) fn simulate(records: &[ExecRecord], config: &PipelineConfig, first_cycle: u64) -> PipelineTimeline {
    let mut entries: Vec<PipeEntry> = Vec::with_capacity(records.len());
    // Index (into `entries`) of the latest instruction writing each register.
    let mut last_writer: [Option<usize>; Reg::COUNT] = [None; Reg::COUNT];
    // Earliest cycle the next instruction may be fetched (raised by redirects).
    let mut fetch_floor: u64 = first_cycle;
    // A taken branch/jump whose redirect applies after its delay slot.
    let mut delayed: Option<Redirect> = None;

    for (k, rec) in records.iter().enumerate() {
        // Execution continued somewhere other than where the previous
        // instruction pointed: an interrupt was taken, or the fetch at that
        // address failed. Neither executes an instruction, so neither is traced.
        let redirected = k > 0 && records[k - 1].next_pc != rec.pc;
        if redirected && let Some(r) = delayed.take() {
            // The interrupt came before the delay slot: the transfer never
            // happened, and the branch runs again after the handler returns.
            let e = &entries[r.cause];
            let text = format!(
                "{} {} (resolved in {}), but an interrupt was taken before its delay-slot instruction ran: the \
                 transfer is abandoned and the branch executes again after the handler returns",
                mnemonic(e.op, e.word),
                transfer_verb(e.control.map(|c| c.kind)),
                config.branch_stage()
            );
            let note =
                HazardNote { kind: HazardKind::ControlTaken, cycle: r.resolve_cycle, stalls: 0, squashed: 0, text };
            entries[r.cause].notes.push(note);
        }

        let prev = entries.last();
        // ---- IF: when the instruction ahead moves to ID.
        let if_cycle = prev.map_or(first_cycle, |p| p.cycle(Stage::Id)).max(fetch_floor);
        // ---- ID is free once the instruction ahead has moved to EX.
        let id_free = (if_cycle + 1).max(prev.map_or(0, |p| p.cycle(Stage::Ex)));
        let mut stalls: Vec<Stall> = match prev {
            Some(p) => (if_cycle + 1..id_free)
                .map(|cycle| Stall { cycle, before: Stage::Id, cause: StallCause::Blocked { by_seq: p.seq } })
                .collect(),
            None => Vec::new(),
        };

        let instr = rec.op.map(|op| Instr { op, word: rec.word });
        let usage = instr.map(|i| reg_usage(&i)).unwrap_or_default();
        let control_kind = rec.op.and_then(control_kind);
        // Where this instruction needs its source values.
        let need =
            if !config.forwarding || (config.branch_in_id && control_kind.is_some()) { Stage::Id } else { Stage::Ex };

        // ---- Data dependences, grouped by producer.
        let mut groups: Vec<DepGroup> = Vec::new();
        for &reg in usage.reads.iter() {
            let Some(p) = last_writer[reg.index()] else { continue };
            let pe = &entries[p];
            let required = if config.forwarding {
                // Forwarded from the pipeline register after the result stage.
                pe.cycle(result_stage(pe.op)) + 1
            } else {
                // Read from the register file, written in the first half of WB.
                pe.cycle(Stage::Wb)
            };
            match groups.iter_mut().find(|g| g.producer == p) {
                Some(g) => {
                    g.regs.push(reg);
                    g.required = g.required.max(required);
                }
                None => groups.push(DepGroup { producer: p, regs: vec![reg], required }),
            }
        }

        // ---- Stage cycles. The hazard detection unit sits in ID: the
        // instruction enters ID as soon as it is free and is held there (a
        // bubble goes into EX each cycle) until it can read its operands in
        // ID or receive them in EX. `required` is the cycle it uses them: its
        // last ID cycle (need = ID) or its EX cycle (need = EX).
        let baseline = if need == Stage::Id { id_free } else { id_free + 1 };
        let required = groups.iter().map(|g| g.required).max().unwrap_or(0).max(baseline);
        let id_cycle = id_free;
        let ex_cycle = if need == Stage::Id { required + 1 } else { required };
        let cycles = [if_cycle, id_cycle, ex_cycle, ex_cycle + 1, ex_cycle + 2];
        let binding = if required > baseline { groups.iter().position(|g| g.required == required) } else { None };
        if let Some(b) = binding {
            let g = &groups[b];
            let cause = StallCause::Data { reg: g.regs[0], producer_seq: entries[g.producer].seq };
            stalls.extend((id_cycle + 1..ex_cycle).map(|cycle| Stall { cycle, before: Stage::Ex, cause }));
        }
        // The cycle the instruction finishes `stage`. One held in ID resolves
        // its branch, or raises an exception detected in ID, in its last ID cycle.
        let done = |stage: Stage| if stage == Stage::Id { ex_cycle - 1 } else { cycles[stage.index()] };

        // ---- Forwarding paths.
        let use_cycle = required;
        // The last cycle this instruction reads the register file (it re-reads
        // while held in ID).
        let last_read = ex_cycle - 1;
        let mut forwards = Vec::new();
        if config.forwarding {
            for g in &groups {
                let pe = &entries[g.producer];
                if last_read >= pe.cycle(Stage::Wb) {
                    continue; // the register file already holds the value
                }
                // `use_cycle` is the producer's MEM cycle (value in EX/MEM) or
                // its WB cycle (value in MEM/WB).
                let from_stage = if use_cycle == pe.cycle(Stage::Mem) { Stage::Ex } else { Stage::Mem };
                for &reg in &g.regs {
                    forwards.push(Forward { from_seq: pe.seq, from_stage, to_stage: need, reg, cycle: use_cycle });
                }
            }
        }

        // ---- Notes on data hazards.
        let me = mnemonic(rec.op, rec.word);
        let mut notes = Vec::new();
        for (gi, g) in groups.iter().enumerate() {
            let pe = &entries[g.producer];
            let regs = reg_list(&g.regs);
            let producer = mnemonic(pe.op, pe.word);
            let forward = forwards.iter().find(|f| f.from_seq == pe.seq);
            if g.required > baseline {
                let is_binding = binding == Some(gi);
                let stall_count = if is_binding { (required - baseline) as u32 } else { 0 };
                let (kind, mut text) = if !config.forwarding {
                    (
                        HazardKind::DataStall,
                        format!(
                            "data hazard on {regs}: forwarding is off, so {me} must read {regs} from the register \
                             file in ID, after {producer} writes it back in WB (cycle {})",
                            pe.cycle(Stage::Wb)
                        ),
                    )
                } else {
                    let after = result_stage(pe.op).label();
                    if need == Stage::Id {
                        (
                            HazardKind::BranchData,
                            format!(
                                "branch hazard on {regs}: {producer} result is available after {after}, {me} needs \
                                 it in ID, where branches and jumps are resolved"
                            ),
                        )
                    } else if pe.op.is_some_and(|op| op.is_load()) {
                        (
                            HazardKind::LoadUse,
                            format!(
                                "load-use hazard on {regs}: {producer} result is available after {after}, {me} \
                                 needs it in EX"
                            ),
                        )
                    } else {
                        (
                            HazardKind::DataStall,
                            format!(
                                "data hazard on {regs}: {producer} result is available after {after}, {me} needs \
                                 it in EX"
                            ),
                        )
                    }
                };
                if is_binding {
                    text.push_str(&format!(" - {}", plural(stall_count as usize, "stall", "stalls")));
                    if let Some(f) = forward {
                        text.push_str(&format!(" (then forwarded from {})", f.source_register()));
                    }
                } else if let Some(b) = binding {
                    text.push_str(&format!(" - covered by the stall for {}", reg_list(&groups[b].regs)));
                }
                notes.push(HazardNote { kind, cycle: use_cycle, stalls: stall_count, squashed: 0, text });
            } else if let Some(f) = forward {
                let target = if f.to_stage == Stage::Id { "branch comparator in ID" } else { "ALU input in EX" };
                notes.push(HazardNote {
                    kind: HazardKind::Forwarded,
                    cycle: use_cycle,
                    stalls: 0,
                    squashed: 0,
                    text: format!(
                        "data hazard on {regs} resolved by forwarding: {producer} result goes from the {} register \
                         straight to {me}'s {target} - no stall",
                        f.source_register()
                    ),
                });
            }
        }

        // ---- Execution jumped without an instruction causing it.
        if redirected {
            let expected = records[k - 1].next_pc;
            let text = match fetch_fault_reason(expected).filter(|_| rec.pc == EXCEPTION_HANDLER) {
                Some(why) => format!(
                    "execution continued at 0x{:08x} instead of 0x{expected:08x}: the fetch at 0x{expected:08x} \
                     raised an address error ({}: {why}), so fetching restarted at the exception handler; the \
                     failed fetch executes nothing and this model charges no penalty for it",
                    rec.pc,
                    ExceptionCause::AddressLoad.mnemonic()
                ),
                None => format!(
                    "execution continued at 0x{:08x} instead of 0x{expected:08x}: an interrupt (or another event \
                     outside the program) redirected fetching; this model charges no penalty for it",
                    rec.pc
                ),
            };
            notes.push(HazardNote { kind: HazardKind::Redirect, cycle: if_cycle, stalls: 0, squashed: 0, text });
        }

        let control = control_kind.map(|kind| {
            let resolve_stage = config.branch_stage();
            ControlInfo {
                kind,
                taken: kind != ControlKind::Branch || rec.taken,
                resolve_stage,
                resolve_cycle: done(resolve_stage),
            }
        });
        let exception = rec.exception.map(|cause| {
            let stage = exception_stage(cause, rec.op);
            ExceptionInfo { cause, stage, cycle: done(stage) }
        });
        if let Some(c) = control.filter(|c| !c.taken) {
            notes.push(HazardNote {
                kind: HazardKind::ControlNotTaken,
                cycle: c.resolve_cycle,
                stalls: 0,
                squashed: 0,
                text: format!(
                    "{me} is not taken (resolved in {}): predict-not-taken already fetched the right instruction \
                     - no penalty",
                    c.resolve_stage
                ),
            });
        }

        // A faulting instruction never writes its destination, so it is not
        // a producer for anyone.
        if exception.is_none() {
            for &reg in usage.writes.iter() {
                last_writer[reg.index()] = Some(k);
            }
        }

        entries.push(PipeEntry {
            seq: rec.seq,
            pc: rec.pc,
            word: rec.word,
            op: rec.op,
            in_delay_slot: rec.in_delay_slot,
            cycles,
            stalls,
            forwards,
            squashed: Vec::new(),
            control,
            exception,
            notes,
        });

        // ---- Redirects that take effect after this instruction.
        let mut redirect = delayed.take();
        let mut events: Vec<usize> = redirect.iter().map(|r| r.cause).collect();
        if let Some(e) = exception {
            redirect = Some(later(redirect, Redirect { resolve_cycle: e.cycle, cause: k }));
            events.push(k);
        } else if let Some(c) = control.filter(|c| c.taken) {
            let r = Redirect { resolve_cycle: c.resolve_cycle, cause: k };
            if config.delay_slots && c.kind != ControlKind::Eret {
                // The delay slot executes first; the redirect follows it.
                delayed = Some(r);
            } else {
                redirect = Some(later(redirect, r));
                events.push(k);
            }
        }
        if let Some(r) = redirect {
            let slots = squash_after(&entries[k], r.resolve_cycle, entries[r.cause].seq);
            fetch_floor = fetch_floor.max(r.resolve_cycle + 1);
            let squashed = slots.len();
            entries[k].squashed = slots;
            // Where fetching continues: after an exception the next executed
            // instruction (the handler); otherwise the address the control
            // transfer chose (`rec` is the delay slot when the branch has
            // one, and its `next_pc` is the branch target). That address may
            // never execute: an interrupt can come first, or its fetch can fail.
            let target = if exception.is_some() { records.get(k + 1).map(|n| n.pc) } else { Some(rec.next_pc) };
            for &ev in &events {
                let count = if ev == r.cause { squashed } else { 0 };
                if let Some(note) = event_note(&entries[ev], count, target, ev != k) {
                    entries[ev].notes.push(note);
                }
            }
        }
    }

    // A taken branch whose delay slot has not executed yet.
    if let Some(r) = delayed {
        let e = &entries[r.cause];
        let me = mnemonic(e.op, e.word);
        let text = format!(
            "{me} {} (resolved in {}); its delay-slot instruction executes next, then fetching continues at \
             the target",
            transfer_verb(e.control.map(|c| c.kind)),
            config.branch_stage()
        );
        let cycle = e.control.map_or(e.cycle(Stage::Id), |c| c.resolve_cycle);
        entries[r.cause].notes.push(HazardNote { kind: HazardKind::ControlTaken, cycle, stalls: 0, squashed: 0, text });
    }

    let totals = totals(&entries);
    PipelineTimeline { config: *config, entries, totals }
}

/// The redirect resolved later (ties go to the newer one).
fn later(a: Option<Redirect>, b: Redirect) -> Redirect {
    match a {
        Some(a) if a.resolve_cycle > b.resolve_cycle => a,
        _ => b,
    }
}

/// Wrong-path fetches made after `last` (the last instruction on the correct
/// path) until the redirect resolves at the end of `resolve_cycle`.
fn squash_after(last: &PipeEntry, resolve_cycle: u64, cause_seq: u64) -> Vec<SquashedSlot> {
    let mut slots = Vec::new();
    // The first wrong-path fetch happens when `last` moves on to ID.
    let mut fetch = last.cycle(Stage::Id);
    // ID becomes free when `last` moves to EX, and EX when it moves to MEM.
    let mut id_free = last.cycle(Stage::Ex);
    let mut ex_free = last.cycle(Stage::Mem);
    let mut pc = last.pc;
    while fetch <= resolve_cycle {
        pc = pc.wrapping_add(4);
        let decode = (fetch + 1).max(id_free);
        // A redirect resolved late (an address error in MEM) lets the first
        // wrong-path instruction get as far as EX.
        let execute = (decode + 1).max(ex_free);
        slots.push(SquashedSlot {
            pc,
            fetch_cycle: fetch,
            decode_cycle: (decode <= resolve_cycle).then_some(decode),
            execute_cycle: (execute <= resolve_cycle).then_some(execute),
            flush_cycle: resolve_cycle,
            cause_seq,
        });
        id_free = execute;
        ex_free = execute + 1;
        fetch = decode;
    }
    slots
}

/// Note for a taken control transfer or an exception that squashed
/// `squashed` fetches (`None` if `e` is neither).
fn event_note(e: &PipeEntry, squashed: usize, target: Option<u32>, via_delay_slot: bool) -> Option<HazardNote> {
    let me = mnemonic(e.op, e.word);
    let squash_phrase = |n: usize| match n {
        0 => "no wrong-path instruction was fetched".to_string(),
        1 => "the 1 instruction fetched after it is squashed".to_string(),
        n => format!("the {n} instructions fetched after it are squashed"),
    };
    if let Some(x) = e.exception {
        let mut text = format!(
            "{me} raised an exception ({}) detected in {}: it is cancelled and {}",
            x.cause.description(),
            x.stage,
            match squashed {
                0 => "no younger instruction had been fetched".to_string(),
                1 => "the 1 younger instruction is squashed".to_string(),
                n => format!("the {n} younger instructions are squashed"),
            }
        );
        if let Some(t) = target {
            text.push_str(&format!("; fetching restarts at 0x{t:08x}"));
        }
        return Some(HazardNote {
            kind: HazardKind::Exception,
            cycle: x.cycle,
            stalls: 0,
            squashed: squashed as u32,
            text,
        });
    }
    let c = e.control?;
    let verb = transfer_verb(Some(c.kind));
    let destination = target.map(|t| format!(" to 0x{t:08x}")).unwrap_or_default();
    let consequence = if via_delay_slot {
        match squashed {
            0 => "the delay-slot instruction fills the only slot - no penalty".to_string(),
            1 => "the delay-slot instruction fills the first slot and 1 wrong-path fetch is squashed".to_string(),
            n => format!("the delay-slot instruction fills the first slot and {n} wrong-path fetches are squashed"),
        }
    } else {
        format!("{} (predict not-taken)", squash_phrase(squashed))
    };
    Some(HazardNote {
        kind: HazardKind::ControlTaken,
        cycle: c.resolve_cycle,
        stalls: 0,
        squashed: squashed as u32,
        text: format!("control hazard: {me} {verb}{destination}, resolved in {}: {consequence}", c.resolve_stage),
    })
}

fn transfer_verb(kind: Option<ControlKind>) -> &'static str {
    match kind {
        Some(ControlKind::Jump) => "jumps",
        Some(ControlKind::Eret) => "returns from the exception handler",
        _ => "is taken",
    }
}

fn totals(entries: &[PipeEntry]) -> Totals {
    let instructions = entries.len() as u64;
    let last = entries
        .iter()
        .map(|e| e.last_cycle())
        .chain(entries.iter().flat_map(|e| e.squashed.iter().map(|s| s.flush_cycle)))
        .max();
    // From the first fetch (which need not be cycle 1) to the last cycle.
    let cycles = match (entries.first(), last) {
        (Some(first), Some(last)) => last - first.first_cycle() + 1,
        _ => 0,
    };
    let stalls = entries.iter().map(|e| e.own_stalls() as u64).sum();
    let squashed = entries.iter().map(|e| e.squashed.len() as u64).sum();
    let forwards = entries.iter().map(|e| e.forwards.len() as u64).sum();
    let (cpi, steady_cpi) = if instructions == 0 {
        (0.0, 0.0)
    } else {
        (cycles as f64 / instructions as f64, cycles.saturating_sub(4) as f64 / instructions as f64)
    };
    Totals { instructions, cycles, stalls, squashed, forwards, cpi, steady_cpi }
}

/// Branches, jumps and `eret` redirect fetching.
fn control_kind(op: Op) -> Option<ControlKind> {
    if op.is_branch() {
        Some(ControlKind::Branch)
    } else if op.is_jump() {
        Some(ControlKind::Jump)
    } else if op == Op::Eret {
        Some(ControlKind::Eret)
    } else {
        None
    }
}

/// The stage at whose end an instruction's result is available: MEM for
/// loads and `sc` (memory data), EX for everything else.
pub(super) fn result_stage(op: Option<Op>) -> Stage {
    match op {
        Some(op) if op.is_load() || op == Op::Sc => Stage::Mem,
        _ => Stage::Ex,
    }
}

/// Why fetching the instruction at `pc` raises an address error (AdEL), if
/// it does: like the machine, refuse a misaligned address or one below the
/// text segment.
fn fetch_fault_reason(pc: u32) -> Option<&'static str> {
    if pc & 3 != 0 {
        Some("the address is not word-aligned")
    } else if pc < TEXT_BASE {
        Some("the address is below the text segment")
    } else {
        None
    }
}

/// The stage in which an exception is detected. (A fetch address error
/// executes no instruction, so a real trace never reaches the IF arm.)
pub(super) fn exception_stage(cause: ExceptionCause, op: Option<Op>) -> Stage {
    use ExceptionCause::*;
    let memory_op = op.is_some_and(|op| op.is_load() || op.is_store());
    match cause {
        ReservedInstruction | Syscall | Breakpoint | CoprocessorUnusable | Interrupt => Stage::Id,
        Overflow | Trap | FloatingPoint => Stage::Ex,
        AddressLoad | AddressStore | BusData if memory_op => Stage::Mem,
        AddressLoad | AddressStore | BusData | BusInstruction => Stage::If,
    }
}

/// Name used in notes: the mnemonic, `nop` for the all-zero word.
pub(super) fn mnemonic(op: Option<Op>, word: u32) -> &'static str {
    match op {
        _ if word == 0 => "nop",
        Some(op) => op.mnemonic(),
        None => "the unknown instruction",
    }
}

/// `$t0`, or `$f0/$f1` for several registers.
fn reg_list(regs: &[Reg]) -> String {
    regs.iter().map(|r| r.to_string()).collect::<Vec<_>>().join("/")
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {many}") }
}
