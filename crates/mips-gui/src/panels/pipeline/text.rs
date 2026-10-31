//! Plain-text descriptions used by the pipeline panel: row labels, cell
//! tooltips and snapshot captions. Pure functions, unit-tested below.

use mips_core::isa::{DisasmOptions, Instr, Op, decode, disassemble};
use mips_core::pipeline::{CellKind, HazardKind, PipeEntry, PipelineTimeline, Stage, StageSlot, StallCause};

/// How a piece of text should be coloured (mapped to the theme palette by the UI).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Normal,
    Muted,
    Warning,
    Error,
    Info,
    Success,
}

/// Disassembly of a traced instruction; unknown words show as `.word 0x...`.
pub fn instr_text(op: Option<Op>, word: u32, pc: u32, opts: &DisasmOptions) -> String {
    match op {
        Some(op) => disassemble(&Instr { op, word }, pc, opts),
        None => format!(".word 0x{word:08x}"),
    }
}

/// Disassembly of a raw word (e.g. a squashed fetch), or a note when there
/// is no instruction at that address.
pub fn word_text(word: Option<u32>, pc: u32, opts: &DisasmOptions) -> String {
    match word {
        Some(w) => instr_text(decode(w).map(|i| i.op), w, pc, opts),
        None => format!("(nothing at 0x{pc:08x})"),
    }
}

/// Short name of an instruction for sentences: its mnemonic, `nop` for the
/// all-zero word.
pub fn mnemonic(e: &PipeEntry) -> &'static str {
    match e.op {
        _ if e.word == 0 => "nop",
        Some(op) => op.mnemonic(),
        None => "unknown instruction",
    }
}

/// Split a hazard note into its headline (up to and including the first
/// `": "`'s colon) and the explanation after it.
pub fn split_note(note: &str) -> (&str, &str) {
    match note.find(": ") {
        Some(i) => note.split_at(i + 1),
        None => (note, ""),
    }
}

/// Text shown inside a diagram cell.
pub fn cell_text(kind: CellKind) -> &'static str {
    match kind {
        CellKind::Stage(s) => s.label(),
        CellKind::Stall { own: true, .. } => "stall",
        CellKind::Stall { own: false, .. } => "wait",
        CellKind::Flushed(_) => "\u{d7}",
    }
}

/// The tone a hazard note is shown in.
pub fn note_tone(kind: HazardKind) -> Tone {
    match kind {
        HazardKind::LoadUse | HazardKind::DataStall | HazardKind::BranchData => Tone::Warning,
        HazardKind::Forwarded => Tone::Info,
        HazardKind::ControlTaken | HazardKind::Exception => Tone::Error,
        HazardKind::ControlNotTaken => Tone::Success,
        HazardKind::Redirect => Tone::Muted,
    }
}

/// Mnemonic of the entry with sequence number `seq`, or a placeholder when it
/// is older than the simulated part of the trace.
fn name_of(t: &PipelineTimeline, seq: u64) -> String {
    t.entry_by_seq(seq).map(mnemonic).unwrap_or("an earlier instruction").to_string()
}

/// Tooltip for one cell of an instruction's row.
pub fn cell_tooltip(t: &PipelineTimeline, index: usize, cycle: u64, kind: CellKind, label: &str) -> String {
    let Some(e) = t.entries.get(index) else { return String::new() };
    let me = mnemonic(e);
    let mut text = match kind {
        CellKind::Stage(stage) => {
            let mut s =
                format!("Cycle {cycle} - {} ({}): {label}\n{}", stage.label(), stage.name(), stage.description());
            if let Some(x) = e.exception.filter(|x| x.stage == stage) {
                s.push_str(&format!("\n\nThis instruction raises an exception here: {}.", x.cause.description()));
            }
            if let Some(c) = e.control.filter(|c| c.resolve_cycle == cycle && c.resolve_stage == stage) {
                let outcome = if c.taken { "control is transferred" } else { "the branch is not taken" };
                s.push_str(&format!("\n\nThe branch outcome is known in this cycle: {outcome}."));
            }
            for f in e.forwards.iter().filter(|f| f.cycle == cycle) {
                s.push_str(&format!(
                    "\n\nForwarding: {} arrives from {} through the {} register.",
                    f.reg,
                    name_of(t, f.from_seq),
                    f.source_register()
                ));
            }
            s
        }
        CellKind::Stall { before, own } => {
            let stall = e.stalls.iter().find(|s| s.cycle == cycle);
            let waiting = if before == Stage::Ex { "is held in ID" } else { "waits to enter ID" };
            let mut s = match stall.map(|s| s.cause) {
                Some(StallCause::Data { reg, producer_seq }) => format!(
                    "Cycle {cycle} - stall (bubble)\n{me} {waiting}: it needs {reg} from {}, which was not ready \
                     in time. The hazard detection unit keeps it there and inserts a bubble (a nop) into {}.",
                    name_of(t, producer_seq),
                    before.label()
                ),
                Some(StallCause::Blocked { by_seq }) => format!(
                    "Cycle {cycle} - waiting in IF\n{me} cannot move into ID because {} ahead of it is stalled. \
                     This is the same stall seen from behind, not an extra bubble.",
                    name_of(t, by_seq)
                ),
                None if own => format!("Cycle {cycle} - stall"),
                None => format!("Cycle {cycle} - waiting"),
            };
            if before == Stage::Ex {
                // Held in ID: a value needed in ID arrives in the last of these
                // cycles, and a branch resolved in ID decides there.
                for f in e.forwards.iter().filter(|f| f.cycle == cycle) {
                    s.push_str(&format!(
                        "\n\nForwarding: {} arrives in ID from {} through the {} register.",
                        f.reg,
                        name_of(t, f.from_seq),
                        f.source_register()
                    ));
                }
                if let Some(c) = e.control.filter(|c| c.resolve_cycle == cycle && c.resolve_stage == Stage::Id) {
                    let outcome = if c.taken { "control is transferred" } else { "the branch is not taken" };
                    s.push_str(&format!("\n\nThe branch outcome is known in this cycle: {outcome}."));
                }
            }
            s
        }
        CellKind::Flushed(stage) => {
            let why = e
                .exception
                .map(|x| format!("{me} raised an exception in {} ({})", x.stage, x.cause.description()))
                .unwrap_or_else(|| format!("{me} was cancelled"));
            format!("Cycle {cycle} - {} cancelled\n{why}, so this stage does no work.", stage.label())
        }
    };
    if e.in_delay_slot {
        text.push_str("\n\nThis instruction is in a branch delay slot: it always executes.");
    }
    text
}

/// Tooltip for a cell of a squashed (wrong-path) row.
pub fn squashed_tooltip(t: &PipelineTimeline, owner: usize, slot: usize, cycle: u64, label: &str) -> String {
    let Some(s) = t.entries.get(owner).and_then(|e| e.squashed.get(slot)) else { return String::new() };
    let stage = s.stage_at(cycle).unwrap_or(Stage::If);
    let cause = t.entry_by_seq(s.cause_seq);
    let reason = match cause {
        Some(c) if c.exception.is_some() => format!("{} raised an exception", mnemonic(c)),
        Some(c) => format!("{} transferred control (predict not-taken was wrong)", mnemonic(c)),
        None => "control was transferred".to_string(),
    };
    format!(
        "Cycle {cycle} - squashed fetch in {}\n0x{:08x}: {label}\nFetched on the sequential path and flushed at \
         the end of cycle {} because {reason}. It never executes.",
        stage.label(),
        s.pc,
        s.flush_cycle
    )
}

/// Caption of one stage in the snapshot view, and its tone.
pub fn slot_caption(
    t: &PipelineTimeline,
    slot: StageSlot,
    label_of: &dyn Fn(usize) -> String,
    squashed_label_of: &dyn Fn(usize, usize) -> String,
) -> (String, Tone) {
    match slot {
        StageSlot::Empty => ("-".to_string(), Tone::Muted),
        StageSlot::Instr { index, held } => {
            let mut s = label_of(index);
            if held {
                s.push_str("   (stalled)");
                (s, Tone::Warning)
            } else {
                (s, Tone::Normal)
            }
        }
        StageSlot::Squashed { owner, slot } => {
            (format!("{}   (squashed)", squashed_label_of(owner, slot)), Tone::Muted)
        }
        StageSlot::Bubble { from_stall: true } => ("bubble (nop) from a stall".to_string(), Tone::Warning),
        StageSlot::Bubble { from_stall: false } => ("bubble (nop) left by a flush".to_string(), Tone::Muted),
        StageSlot::Flushed { index } => {
            let name = t.entries.get(index).map(mnemonic).unwrap_or("instruction");
            (format!("{}   (cancelled: {name} raised an exception)", label_of(index)), Tone::Error)
        }
    }
}

/// Short name of an instruction in the hazard sentence: its mnemonic, with
/// the target register of `jr` / `jalr` (`jr $ra`).
pub fn short_name(e: &PipeEntry) -> String {
    match e.op {
        Some(Op::Jr | Op::Jalr) if e.word != 0 => {
            let rs = ((e.word >> 21) & 31) as usize;
            format!("{} {}", mnemonic(e), mips_core::isa::registers::gpr_display(rs, true))
        }
        _ => mnemonic(e).to_string(),
    }
}

/// `1 cycle`, `2 cycles`.
fn cycles(n: usize) -> String {
    if n == 1 { "1 cycle".to_string() } else { format!("{n} cycles") }
}

/// The instructions squashed because of `e` (its taken branch or jump).
fn squashed_by(t: &PipelineTimeline, seq: u64) -> usize {
    t.entries.iter().map(|o| o.squashed.iter().filter(|s| s.cause_seq == seq).count()).sum()
}

/// Whether anything the hazard sentence describes happens in `cycle`: an own
/// stall, a forwarded value, or a taken branch that squashes fetches.
fn has_event(t: &PipelineTimeline, cycle: u64) -> bool {
    let lo = t.entries.partition_point(|e| e.last_cycle() < cycle);
    let hi = t.entries.partition_point(|e| e.first_cycle() <= cycle);
    t.entries.get(lo..hi).unwrap_or(&[]).iter().any(|e| {
        e.stalls.iter().any(|s| s.cycle == cycle && s.is_own())
            || e.forwards.iter().any(|f| f.cycle == cycle)
            || e.control.is_some_and(|c| c.taken && c.resolve_cycle == cycle && squashed_by(t, e.seq) > 0)
    })
}

/// The newest cycle in `[from, to]` that the hazard sentence has something
/// to say about.
pub fn event_cycle(t: &PipelineTimeline, from: u64, to: u64) -> Option<u64> {
    (from..=to).rev().find(|&c| has_event(t, c))
}

/// One or two sentences about what slows down (or is sped up for) the
/// instructions in `cycle` (RC §7.2 item 4): a stall, a taken branch, a
/// forwarded value. Empty when nothing happens.
pub fn hazard_sentence(t: &PipelineTimeline, cycle: u64) -> String {
    let lo = t.entries.partition_point(|e| e.last_cycle() < cycle);
    let hi = t.entries.partition_point(|e| e.first_cycle() <= cycle);
    let active = t.entries.get(lo..hi).unwrap_or(&[]);

    // A stall: the consumer waits for a value.
    let mut stalled: Option<u64> = None;
    let mut stall = None;
    for (k, e) in active.iter().enumerate() {
        let Some(st) = e.stalls.iter().find(|s| s.cycle == cycle && s.is_own()) else { continue };
        let StallCause::Data { reg, producer_seq } = st.cause else { continue };
        let n = e.stalls.iter().filter(|s| matches!(s.cause, StallCause::Data { reg: r, .. } if r == reg)).count();
        let producer = t.entry_by_seq(producer_seq);
        let consumer = short_name(e);
        let producer_name = producer.map_or_else(|| "an earlier instruction".to_string(), short_name);
        stalled = Some(e.seq);
        stall = Some(if !t.config.forwarding {
            let when = producer.map(|p| format!(" (cycle {})", p.cycle(Stage::Wb))).unwrap_or_default();
            format!(
                "data hazard on {reg}: forwarding is off, so {consumer} must read {reg} from the register file in \
                 ID, after {producer_name} writes it back in WB{when}."
            )
        } else if e.control.is_some() {
            format!("{consumer} (in ID) waits {} for {reg}.", cycles(n))
        } else if producer.and_then(|p| p.op).is_some_and(Op::is_load) {
            // A branch right behind, waiting in ID for this instruction's result.
            let tail = active
                .get(k + 1..)
                .unwrap_or(&[])
                .iter()
                .chain(t.entries.get(hi..hi + 2).unwrap_or(&[]))
                .find_map(|b| {
                    b.control?;
                    let waits: Vec<_> = b
                        .stalls
                        .iter()
                        .filter_map(|s| match s.cause {
                            StallCause::Data { reg, producer_seq } if producer_seq == e.seq => Some(reg),
                            _ => None,
                        })
                        .collect();
                    let reg2 = *waits.first()?;
                    Some(format!("; {} (in ID) waits {} more for {reg2}", short_name(b), waits.len()))
                })
                .unwrap_or_default();
            format!("Load-use: {consumer} waits {} for {reg}{tail}.", cycles(n))
        } else {
            format!("{consumer} waits {} for {reg} from {producer_name}.", cycles(n))
        });
        break;
    }

    // A taken branch or jump that squashes the fetches after it.
    let control = active.iter().find_map(|e| {
        let c = e.control?;
        if !(c.taken && c.resolve_cycle == cycle) {
            return None;
        }
        let n = squashed_by(t, e.seq);
        (n > 0).then(|| (short_name(e), n))
    });

    // A value forwarded without a stall.
    let forward = active.iter().filter(|e| Some(e.seq) != stalled).find_map(|e| {
        let f = e.forwards.iter().find(|f| f.cycle == cycle)?;
        Some(format!("{} gets {} by forwarding — no stall.", short_name(e), f.reg))
    });

    let long = |(branch, n): &(String, usize)| {
        let what = if *n == 1 { "instruction".to_string() } else { format!("{n} instructions") };
        if t.config.branch_in_id {
            if *n == 1 {
                format!("{branch} resolves in ID, so only the 1 instruction fetched after it is squashed.")
            } else {
                format!("{branch} resolves in ID, so the {what} fetched after it are squashed.")
            }
        } else if *n == 1 {
            format!("Branches in EX: {branch} squashes the 1 {what} fetched after it.")
        } else {
            format!("Branches in EX: {branch} squashes the {what} fetched after it.")
        }
    };
    match (stall, control, forward) {
        (Some(s), Some(c), _) => format!("{s} {}", long(&c)),
        (Some(s), None, Some(f)) => format!("{s} {f}"),
        (Some(s), None, None) => s,
        (None, Some((branch, n)), Some(f)) => format!("{branch} → {n} flush. Next, {f}"),
        (None, Some(c), None) => long(&c),
        (None, None, Some(f)) => f,
        (None, None, None) => String::new(),
    }
}

/// Tooltip explaining a snapshot caption.
pub fn slot_tooltip(slot: StageSlot) -> &'static str {
    match slot {
        StageSlot::Empty => {
            "Nothing known: this is before the oldest traced instruction reached this stage, or after the newest \
             one left it (later instructions have not executed yet)."
        }
        StageSlot::Instr { held: true, .. } => {
            "This instruction is stalled: it stays in this stage while it waits for an operand (or for the \
             instruction ahead of it)."
        }
        StageSlot::Instr { held: false, .. } => "This instruction is doing this stage's work in this cycle.",
        StageSlot::Squashed { .. } => {
            "A wrong-path instruction fetched after a taken branch or jump; it is flushed before it can change \
             anything."
        }
        StageSlot::Bubble { from_stall: true } => {
            "A bubble: the hazard detection unit held an instruction back, so this stage does nothing this cycle."
        }
        StageSlot::Bubble { from_stall: false } => {
            "A bubble left behind by squashed instructions (a flushed fetch becomes a nop)."
        }
        StageSlot::Flushed { .. } => "The instruction raised an exception earlier, so this stage of it is cancelled.",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::isa::{Fields, encode};
    use mips_core::pipeline::{PipelineConfig, simulate};
    use mips_core::trace::ExecRecord;

    fn rec(seq: u64, op: Op, f: Fields) -> ExecRecord {
        let pc = 0x0040_0000 + 4 * seq as u32;
        ExecRecord {
            seq,
            pc,
            word: encode(op, &f),
            op: Some(op),
            mem: None,
            taken: false,
            next_pc: pc + 4,
            in_delay_slot: false,
            exception: None,
        }
    }

    /// lw $t0, 0($sp); add $t1, $t0, $t2 (load-use, 1 stall at cycle 4).
    fn load_use() -> PipelineTimeline {
        let recs = [
            rec(0, Op::Lw, Fields { rt: 8, rs: 29, ..Default::default() }),
            rec(1, Op::Add, Fields { rd: 9, rs: 8, rt: 10, ..Default::default() }),
            rec(2, Op::Or, Fields { rd: 11, rs: 9, rt: 9, ..Default::default() }),
        ];
        simulate(&recs, &PipelineConfig::default())
    }

    #[test]
    fn disassembly_helpers() {
        let opts = DisasmOptions::default();
        assert_eq!(instr_text(Some(Op::Add), 0x012A_4020, 0x0040_0000, &opts), "add $t0, $t1, $t2");
        assert_eq!(instr_text(None, 0xFC00_0000, 0x0040_0000, &opts), ".word 0xfc000000");
        assert_eq!(word_text(Some(0), 0x0040_0000, &opts), "nop");
        assert_eq!(word_text(None, 0x0040_0000, &opts), "(nothing at 0x00400000)");
    }

    #[test]
    fn cell_texts() {
        assert_eq!(cell_text(CellKind::Stage(Stage::Mem)), "MEM");
        assert_eq!(cell_text(CellKind::Stall { before: Stage::Ex, own: true }), "stall");
        assert_eq!(cell_text(CellKind::Stall { before: Stage::Id, own: false }), "wait");
        assert_eq!(cell_text(CellKind::Flushed(Stage::Wb)), "\u{d7}");
    }

    #[test]
    fn tooltips_explain_stalls_and_forwarding() {
        let t = load_use();
        let stall = cell_tooltip(&t, 1, 4, CellKind::Stall { before: Stage::Ex, own: true }, "add $t1, $t0, $t2");
        assert!(stall.starts_with("Cycle 4 - stall (bubble)\nadd is held in ID: it needs $t0 from lw"), "{stall}");
        let wait = cell_tooltip(&t, 2, 4, CellKind::Stall { before: Stage::Id, own: false }, "or");
        assert!(wait.contains("or cannot move into ID because add ahead of it is stalled"), "{wait}");
        let ex = cell_tooltip(&t, 1, 5, CellKind::Stage(Stage::Ex), "add $t1, $t0, $t2");
        assert!(ex.starts_with("Cycle 5 - EX (Execute): add $t1, $t0, $t2"), "{ex}");
        assert!(ex.contains("Forwarding: $t0 arrives from lw through the MEM/WB register."), "{ex}");
        // Out-of-range indices never panic.
        assert_eq!(cell_tooltip(&t, 99, 1, CellKind::Stage(Stage::If), ""), "");
        assert_eq!(squashed_tooltip(&t, 0, 5, 1, ""), "");
    }

    #[test]
    fn branch_held_in_id_resolves_in_its_last_stall_cycle() {
        // add $t0, $t1, $t2; beq $t0, $zero (not taken, resolved in ID): beq
        // is held in ID in cycle 4, gets $t0 over EX/MEM there and resolves.
        let recs = [
            rec(0, Op::Add, Fields { rd: 8, rs: 9, rt: 10, ..Default::default() }),
            rec(1, Op::Beq, Fields { rs: 8, imm: 3, ..Default::default() }),
        ];
        let t = simulate(&recs, &PipelineConfig::default());
        let kind = t.entries[1].cell_at(4).unwrap();
        assert_eq!(kind, CellKind::Stall { before: Stage::Ex, own: true });
        let tip = cell_tooltip(&t, 1, 4, kind, "beq $t0, $zero, 3");
        assert!(tip.starts_with("Cycle 4 - stall (bubble)\nbeq is held in ID: it needs $t0 from add"), "{tip}");
        assert!(tip.contains("inserts a bubble (a nop) into EX"), "{tip}");
        assert!(tip.contains("Forwarding: $t0 arrives in ID from add through the EX/MEM register."), "{tip}");
        assert!(tip.contains("The branch outcome is known in this cycle: the branch is not taken."), "{tip}");
    }

    #[test]
    fn squashed_tooltip_names_the_cause() {
        let mut beq = rec(0, Op::Beq, Fields::default());
        beq.taken = true;
        beq.next_pc = 0x0040_0010;
        let mut target = rec(1, Op::Addi, Fields { rt: 8, ..Default::default() });
        target.pc = 0x0040_0010;
        let t = simulate(&[beq, target], &PipelineConfig::default());
        let tip = squashed_tooltip(&t, 0, 0, 2, "addi $t0, $zero, 0");
        assert!(tip.starts_with("Cycle 2 - squashed fetch in IF\n0x00400004: addi"), "{tip}");
        assert!(tip.contains("because beq transferred control"), "{tip}");
    }

    #[test]
    fn snapshot_captions() {
        let t = load_use();
        let label = |i: usize| format!("row{i}");
        let sq = |o: usize, s: usize| format!("sq{o}.{s}");
        let snap = t.snapshot(4);
        assert_eq!(slot_caption(&t, snap[0], &label, &sq), ("row2   (stalled)".to_string(), Tone::Warning));
        assert_eq!(slot_caption(&t, snap[2], &label, &sq), ("bubble (nop) from a stall".to_string(), Tone::Warning));
        assert_eq!(slot_caption(&t, snap[3], &label, &sq), ("row0".to_string(), Tone::Normal));
        assert_eq!(slot_caption(&t, snap[4], &label, &sq).1, Tone::Muted);
        assert!(!slot_tooltip(snap[2]).is_empty());
    }

    #[test]
    fn notes_split_at_the_first_colon() {
        assert_eq!(
            split_note("load-use hazard on $t0: lw result is available after MEM: x"),
            ("load-use hazard on $t0:", " lw result is available after MEM: x")
        );
        assert_eq!(split_note("no colon here"), ("no colon here", ""));
    }

    fn timeline(recs: &[ExecRecord], forwarding: bool, branch_in_id: bool) -> PipelineTimeline {
        simulate(recs, &PipelineConfig { forwarding, branch_in_id, delay_slots: false })
    }

    #[test]
    fn hazard_sentence_load_use_and_forwarding() {
        // lw $t0; add $t1, $t0, $t2 (1 stall in cycle 4); or $t3, $t1, $t1 (forwarded in 6).
        let t = load_use();
        assert_eq!(hazard_sentence(&t, 4), "Load-use: add waits 1 cycle for $t0.");
        assert_eq!(hazard_sentence(&t, 6), "or gets $t1 by forwarding — no stall.");
        assert_eq!(hazard_sentence(&t, 1), "");
        assert_eq!(event_cycle(&t, 1, 7), Some(6));
        assert_eq!(event_cycle(&t, 1, 3), None);
    }

    #[test]
    fn hazard_sentence_without_forwarding() {
        let recs = [
            rec(0, Op::Lw, Fields { rt: 4, rs: 29, ..Default::default() }),
            rec(1, Op::Mul, Fields { rd: 2, rs: 4, rt: 2, ..Default::default() }),
        ];
        let t = timeline(&recs, false, true);
        let wb = t.entries[0].cycle(Stage::Wb);
        let stall = t.entries[1].stalls.iter().find(|s| s.is_own()).expect("a stall").cycle;
        assert_eq!(
            hazard_sentence(&t, stall),
            format!(
                "data hazard on $a0: forwarding is off, so mul must read $a0 from the register file in ID, \
                 after lw writes it back in WB (cycle {wb})."
            )
        );
    }

    #[test]
    fn hazard_sentence_taken_branches() {
        let jr = |seq| {
            let mut r = rec(seq, Op::Jr, Fields { rs: 31, ..Default::default() });
            r.taken = true;
            r.next_pc = 0x0040_0040;
            r
        };
        let mut target = rec(1, Op::Addi, Fields { rt: 8, ..Default::default() });
        target.pc = 0x0040_0040;
        // Resolved in ID: one squashed fetch.
        let t = timeline(&[jr(0), target], true, true);
        let c = t.entries[0].control.unwrap().resolve_cycle;
        assert_eq!(
            hazard_sentence(&t, c),
            "jr $ra resolves in ID, so only the 1 instruction fetched after it is squashed."
        );
        // Resolved in EX: two.
        let t = timeline(&[jr(0), target], true, false);
        let c = t.entries[0].control.unwrap().resolve_cycle;
        assert_eq!(hazard_sentence(&t, c), "Branches in EX: jr $ra squashes the 2 instructions fetched after it.");
        // With a forwarded value in the same cycle: the short form.
        let mut add = rec(1, Op::Add, Fields { rd: 9, rs: 8, rt: 8, ..Default::default() });
        add.pc = 0x0040_0004;
        let mut j = rec(2, Op::J, Fields { target: 0x0040_0040 >> 2, ..Default::default() });
        j.pc = 0x0040_0008;
        j.taken = true;
        j.next_pc = 0x0040_0040;
        let mut addi = rec(0, Op::Addi, Fields { rt: 8, ..Default::default() });
        addi.pc = 0x0040_0000;
        let mut after = rec(3, Op::Or, Fields { rd: 10, rs: 9, rt: 9, ..Default::default() });
        after.pc = 0x0040_0040;
        let t = timeline(&[addi, add, j, after], true, true);
        let c = t.entries[2].control.unwrap().resolve_cycle;
        let s = hazard_sentence(&t, c);
        if t.entries.iter().any(|e| e.forwards.iter().any(|f| f.cycle == c)) {
            assert!(s.starts_with("j → 1 flush. Next, "), "{s}");
            assert!(s.ends_with("by forwarding — no stall."), "{s}");
        } else {
            assert_eq!(s, "j resolves in ID, so only the 1 instruction fetched after it is squashed.");
        }
    }

    #[test]
    fn short_names() {
        let t = load_use();
        assert_eq!(short_name(&t.entries[0]), "lw");
        let jr = simulate(&[rec(0, Op::Jr, Fields { rs: 31, ..Default::default() })], &PipelineConfig::default());
        assert_eq!(short_name(&jr.entries[0]), "jr $ra");
    }

    #[test]
    fn note_tones() {
        assert_eq!(note_tone(HazardKind::LoadUse), Tone::Warning);
        assert_eq!(note_tone(HazardKind::Forwarded), Tone::Info);
        assert_eq!(note_tone(HazardKind::ControlTaken), Tone::Error);
        assert_eq!(note_tone(HazardKind::ControlNotTaken), Tone::Success);
    }
}
