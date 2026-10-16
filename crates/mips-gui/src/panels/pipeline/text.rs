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

    #[test]
    fn note_tones() {
        assert_eq!(note_tone(HazardKind::LoadUse), Tone::Warning);
        assert_eq!(note_tone(HazardKind::Forwarded), Tone::Info);
        assert_eq!(note_tone(HazardKind::ControlTaken), Tone::Error);
        assert_eq!(note_tone(HazardKind::ControlNotTaken), Tone::Success);
    }
}
