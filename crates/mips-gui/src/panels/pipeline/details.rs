//! The parts of the pipeline panel around the diagram: legend, statistics,
//! the "this cycle" snapshot, the hazard list and the model explanation.

use super::diagram::{self, CellLook};
use super::text::{self, Tone};
use crate::theme::Palette;
use crate::wb::Icon;
use crate::wb::button::{ButtonKind, ButtonSize, WbButton, small_button};
use crate::wb::chip::toggle_chip;
use eframe::egui::{self, Color32, FontId, RichText, Sense, Stroke, Vec2, text::LayoutJob, text::TextFormat, vec2};
use mips_core::Program;
use mips_core::isa::DisasmOptions;
use mips_core::pipeline::{PipelineConfig, PipelineTimeline, Stage, Totals, WindowStats};

/// Per-panel view state that survives between frames.
#[derive(Clone, Debug)]
pub struct ViewState {
    /// Cycle shown in the snapshot; `None` follows the newest cycle.
    pub pinned_cycle: Option<u64>,
    /// Highlighted instruction (trace sequence number).
    pub selected_seq: Option<u64>,
    pub show_legend: bool,
    pub show_stall_notes: bool,
    pub show_forwarding_notes: bool,
    pub show_control_notes: bool,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            pinned_cycle: None,
            selected_seq: None,
            show_legend: false,
            show_stall_notes: true,
            show_forwarding_notes: true,
            show_control_notes: true,
        }
    }
}

impl ViewState {
    /// The snapshot cycle: the pinned one (kept inside `span`), else the newest
    /// cycle whose stages are all known.
    pub fn cycle(&self, t: &PipelineTimeline, span: (u64, u64)) -> u64 {
        let newest = t.newest_known_cycle().unwrap_or(span.0);
        self.pinned_cycle.unwrap_or(newest).clamp(span.0, span.1.max(span.0))
    }
}

/// Turns timeline entries into readable assembly.
pub struct Labeler<'a> {
    pub timeline: &'a PipelineTimeline,
    pub program: Option<&'a Program>,
    /// `$t0` (true) or `$8` (false).
    pub reg_names: bool,
}

impl Labeler<'_> {
    fn with_opts<R>(&self, f: impl FnOnce(&DisasmOptions) -> R) -> R {
        let lookup = |addr: u32| self.program.and_then(|p| p.label_at(addr)).map(str::to_string);
        let opts = DisasmOptions { reg_names: self.reg_names, hex_imm: false, symbols: Some(&lookup) };
        f(&opts)
    }

    /// Disassembly of entry `index`.
    pub fn entry(&self, index: usize) -> String {
        let Some(e) = self.timeline.entries.get(index) else { return String::new() };
        self.with_opts(|o| text::instr_text(e.op, e.word, e.pc, o))
    }

    /// Disassembly of a squashed fetch (from the assembled program).
    pub fn squashed(&self, owner: usize, slot: usize) -> String {
        let Some(s) = self.timeline.entries.get(owner).and_then(|e| e.squashed.get(slot)) else {
            return String::new();
        };
        let word = self.program.and_then(|p| p.text_at(s.pc)).map(|t| t.word);
        self.with_opts(|o| text::word_text(word, s.pc, o))
    }
}

/// Size of a legend / snapshot chip for the current fonts.
fn chip_size(ui: &egui::Ui) -> Vec2 {
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    vec2((mono.size * 3.0).max(36.0), (mono.size + 7.0).round())
}

fn chip_font(ui: &egui::Ui) -> FontId {
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    FontId::monospace((mono.size * 0.8).max(8.0))
}

/// A cell-shaped chip, as drawn in the diagram.
fn chip(ui: &mut egui::Ui, look: CellLook, p: &Palette) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(chip_size(ui), Sense::hover());
    diagram::paint_cell(ui.painter(), rect, look, p, &chip_font(ui));
    response
}

/// The legend: what every cell, colour and mark in the diagram means.
pub fn legend(ui: &mut egui::Ui) {
    let p = crate::theme::palette(ui);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for s in Stage::ALL {
            chip(ui, CellLook::Stage(s), &p).on_hover_text(format!("{} - {}", s.name(), s.description()));
        }
        ui.add_space(8.0);
        chip(ui, CellLook::Stall, &p).on_hover_text(
            "A stall: the hazard detection unit holds this instruction in ID because an operand is not ready, \
             and a bubble (nop) goes into EX instead.",
        );
        ui.weak("bubble");
        ui.add_space(6.0);
        chip(ui, CellLook::Wait, &p).on_hover_text(
            "Waiting in IF because the instruction ahead is stalled (the same stall, seen from behind).",
        );
        ui.weak("waiting");
        ui.add_space(6.0);
        chip(ui, CellLook::Squashed(Stage::If), &p).on_hover_text(
            "A squashed fetch: fetched on the predicted (not-taken) path after a taken branch or jump, then \
             thrown away. Marked with an x in the cycle it is flushed.",
        );
        ui.weak("squashed");
        ui.add_space(6.0);
        chip(ui, CellLook::Exception(Stage::Ex), &p)
            .on_hover_text("The stage in which this instruction raised an exception.");
        chip(ui, CellLook::Flushed, &p).on_hover_text("A stage cancelled because of an exception.");
        ui.weak("exception");
        ui.add_space(6.0);
        let (rect, response) = ui.allocate_exact_size(chip_size(ui), Sense::hover());
        let y = rect.center().y;
        diagram::paint_arrow(
            ui.painter(),
            egui::pos2(rect.left() + 4.0, y - 4.0),
            egui::pos2(rect.right() - 4.0, y + 4.0),
            Stroke::new(1.6, p.accent),
        );
        response.on_hover_text(
            "A forwarding path: the value goes from a pipeline register (EX/MEM or MEM/WB) straight to the \
             instruction that needs it, without waiting for write back.",
        );
        ui.weak("forwarding");
        ui.add_space(6.0);
        let (rect, response) = ui.allocate_exact_size(chip_size(ui), Sense::hover());
        ui.painter().rect_filled(rect.shrink(1.0), 3.0, p.cur_bg);
        response
            .on_hover_text("The highlighted column is the cycle shown in the snapshot. Click a column to pick one.");
        ui.weak("selected cycle");
    });
}

fn stat(ui: &mut egui::Ui, label: &str, value: String, color: Color32, tip: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.weak(label);
        ui.label(RichText::new(value).monospace().strong().color(color));
    })
    .response
    .on_hover_text(tip);
}

/// Tooltip of the Instructions stat.
pub const INSTRUCTIONS_TIP: &str = "Instructions in the timeline (the most recent part of the execution trace).";
/// Tooltip of the Cycles stat.
pub const CYCLES_TIP: &str = "Clock cycles from the first fetch in the timeline to the last write back. An ideal \
    pipeline needs instructions + 4.";
/// Tooltip of the Stalls stat.
pub const STALLS_TIP: &str = "Bubbles inserted by the hazard detection unit because an operand was not ready.";
/// Tooltip of the Flushed stat.
pub const FLUSHED_TIP: &str =
    "Wrong-path fetches squashed after taken branches and jumps (predict not-taken) and exceptions.";
/// Tooltip of the Forwarded stat.
pub const FORWARDED_TIP: &str = "Operands delivered over a forwarding path instead of the register file.";
/// Tooltip of the dropped-instructions notice.
pub const DROPPED_TIP: &str = "The execution trace keeps only the most recent instructions (see the trace capacity \
    in the settings), and at most 4096 of them are replayed through the pipeline. Cycle numbers are counted from \
    the oldest replayed instruction: instruction #N is fetched in cycle N + 1, as in an ideal pipeline (the stalls \
    of the dropped instructions are not known), so the numbers keep advancing as you step. A row can still move \
    back a cycle when the instruction dropped from the front had stalled. The statistics cover only the replayed \
    instructions.";

/// Tooltip of the CPI stat (`cpi`: the CPI with the fill cycles).
pub fn cpi_tip(cpi: f64) -> String {
    format!(
        "Cycles per instruction, not counting the 4 cycles needed to fill the pipeline: (cycles - 4) / \
         instructions. 1.00 means no stalls or flushes. Including the fill cycles the CPI is {cpi:.2}."
    )
}

/// The statistics strip above the diagram. `skipped` executed instructions
/// are older than the timeline (dropped from the trace, or not replayed).
pub fn stats(ui: &mut egui::Ui, totals: &Totals, window: &WindowStats, skipped: u64) {
    let p = crate::theme::palette(ui);
    let normal = ui.visuals().text_color();
    let tone = |n: u64, c: Color32| if n > 0 { c } else { normal };
    ui.horizontal_wrapped(|ui| {
        stat(ui, "Instructions", totals.instructions.to_string(), normal, INSTRUCTIONS_TIP);
        stat(ui, "Cycles", totals.cycles.to_string(), normal, CYCLES_TIP);
        stat(
            ui,
            "CPI",
            format!("{:.2}", totals.steady_cpi),
            if totals.steady_cpi > 1.0005 { p.warn } else { p.ok },
            &cpi_tip(totals.cpi),
        );
        stat(ui, "Stalls", totals.stalls.to_string(), tone(totals.stalls, p.warn), STALLS_TIP);
        stat(ui, "Flushed", totals.squashed.to_string(), tone(totals.squashed, p.error), FLUSHED_TIP);
        stat(ui, "Forwarded", totals.forwards.to_string(), tone(totals.forwards, p.accent), FORWARDED_TIP);
        ui.separator();
        ui.weak(super::compact::window_line(window))
            .on_hover_text("Statistics for the rows currently shown in the diagram.");
        if skipped > 0 {
            ui.label(RichText::new(dropped_notice(skipped)).color(p.warn)).on_hover_text(DROPPED_TIP);
        }
    });
}

/// The notice shown when the `skipped` oldest executed instructions are no
/// longer in the timeline.
pub fn dropped_notice(skipped: u64) -> String {
    let older = if skipped == 1 { "#0 is".to_string() } else { format!("#0-#{} are", skipped - 1) };
    format!("Older instructions dropped: {older} not in this timeline; cycle {} = fetch of #{skipped}", skipped + 1)
}

/// A ◀ / ▶ cycle button: a kit Mini button with a painted triangle.
fn nav_button(ui: &mut egui::Ui, icon: Icon, enabled: bool) -> egui::Response {
    WbButton::new("").icon(icon).kind(ButtonKind::Secondary).size(ButtonSize::Mini).enabled(enabled).show(ui)
}

/// The "this cycle" snapshot: what each of the five stages holds in `cycle`.
pub fn snapshot(ui: &mut egui::Ui, labeler: &Labeler, view: &mut ViewState, span: (u64, u64)) {
    let t = labeler.timeline;
    let p = crate::theme::palette(ui);
    let normal = ui.visuals().text_color();
    let cycle = view.cycle(t, span);
    let newest = t.newest_known_cycle();
    ui.horizontal(|ui| {
        ui.strong(format!("Cycle {cycle}"));
        let prev = nav_button(ui, Icon::Back, cycle > span.0);
        if prev.on_hover_text("Previous cycle").clicked() {
            view.pinned_cycle = Some(cycle - 1);
        }
        let next = nav_button(ui, Icon::Play, cycle < span.1);
        if next.on_hover_text("Next cycle").clicked() {
            view.pinned_cycle = Some(cycle + 1);
        }
        if view.pinned_cycle.is_some() && view.pinned_cycle != newest {
            if small_button(ui, "Newest", true)
                .on_hover_text("Follow the newest cycle again (the cycle the last executed instruction was fetched).")
                .clicked()
            {
                view.pinned_cycle = None;
            }
        } else {
            ui.weak("(newest)").on_hover_text(
                "The most recent cycle in which every stage's contents are known: the cycle the last executed \
                 instruction was fetched. Later cycles would hold instructions that have not run yet. Click a \
                 column in the diagram to look at another cycle.",
            );
        }
    });

    let snap = t.snapshot(cycle);
    let entry_label = |i: usize| labeler.entry(i);
    let squashed_label = |o: usize, s: usize| labeler.squashed(o, s);
    egui::Grid::new("pipeline_snapshot").num_columns(2).spacing([8.0, 3.0]).striped(true).show(ui, |ui| {
        for (stage, slot) in Stage::ALL.into_iter().zip(snap) {
            chip(ui, CellLook::Stage(stage), &p).on_hover_text(format!("{} - {}", stage.name(), stage.description()));
            let (caption, tone) = text::slot_caption(t, slot, &entry_label, &squashed_label);
            let color = diagram::tone_color(&p, tone, normal);
            let response = ui.add(egui::Label::new(RichText::new(caption).monospace().color(color)).truncate());
            response.on_hover_text(text::slot_tooltip(slot));
            ui.end_row();
        }
    });

    // What happens in this cycle: forwarding, stalls and notes.
    let mut lines: Vec<(Tone, String)> = Vec::new();
    let lo = t.entries.partition_point(|e| e.last_cycle() < cycle);
    let hi = t.entries.partition_point(|e| e.first_cycle() <= cycle);
    for e in t.entries.get(lo..hi).unwrap_or(&[]) {
        let me = text::mnemonic(e);
        for f in e.forwards.iter().filter(|f| f.cycle == cycle) {
            let from = t.entry_by_seq(f.from_seq).map(text::mnemonic).unwrap_or("an earlier instruction");
            lines.push((
                Tone::Info,
                format!(
                    "forwarding: {} from {from} ({} register) into {me}'s {}",
                    f.reg,
                    f.source_register(),
                    f.to_stage
                ),
            ));
        }
        for n in e.notes.iter().filter(|n| n.cycle == cycle) {
            lines.push((text::note_tone(n.kind), n.text.clone()));
        }
    }
    if !lines.is_empty() {
        ui.add_space(4.0);
        ui.weak("In this cycle:");
        for (tone, line) in lines {
            ui.add(egui::Label::new(RichText::new(line).color(diagram::tone_color(&p, tone, normal))).wrap());
        }
    }
}

/// The hazard notes of the entries from `start` on, filtered by the toggles.
pub fn hazard_list(ui: &mut egui::Ui, t: &PipelineTimeline, start: usize, view: &mut ViewState) {
    let p = crate::theme::palette(ui);
    let normal = ui.visuals().text_color();
    ui.horizontal_wrapped(|ui| {
        ui.strong("Hazards").on_hover_text("Everything that slowed down, or was sped up for, the instructions shown.");
        toggle_chip(ui, &mut view.show_stall_notes, "Stalls")
            .on_hover_text("Data hazards that cost stall cycles (load-use, branch operands, no forwarding).");
        toggle_chip(ui, &mut view.show_forwarding_notes, "Forwarding")
            .on_hover_text("Data hazards that forwarding resolved without a stall.");
        toggle_chip(ui, &mut view.show_control_notes, "Control")
            .on_hover_text("Branches and jumps (taken or not), exceptions and interrupts.");
    });
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mono = egui::TextStyle::Monospace.resolve(ui.style());
    let mut shown = 0usize;
    for e in t.entries.iter().skip(start) {
        for n in &e.notes {
            let visible = if n.kind.is_data_stall() {
                view.show_stall_notes
            } else if n.kind.is_control() {
                view.show_control_notes
            } else {
                view.show_forwarding_notes
            };
            if !visible {
                continue;
            }
            shown += 1;
            let tone_c = diagram::tone_color(&p, text::note_tone(n.kind), normal);
            // The selected instruction's notes get an accent on cycle and number.
            let accent = if view.selected_seq == Some(e.seq) { p.cur_bar } else { p.muted };
            // "cycle 6  #2 add  load-use hazard on $t1: lw result is ..." with the
            // part before the colon in the hazard's colour.
            let (head, rest) = text::split_note(&n.text);
            let mut job = LayoutJob::default();
            job.append(&format!("cycle {:<4}", n.cycle), 0.0, TextFormat::simple(mono.clone(), accent));
            job.append(&format!("#{} {}", e.seq, text::mnemonic(e)), 6.0, TextFormat::simple(mono.clone(), accent));
            job.append(head, 8.0, TextFormat::simple(font.clone(), tone_c));
            job.append(rest, 0.0, TextFormat::simple(font.clone(), normal));
            let label = egui::Label::new(job).wrap().sense(Sense::click());
            let response =
                ui.add(label).on_hover_text("Click to show this cycle in the snapshot and highlight the row.");
            if response.clicked() {
                view.pinned_cycle = Some(n.cycle);
                view.selected_seq = Some(e.seq);
            }
        }
    }
    if shown == 0 {
        ui.weak("No hazards among the instructions shown: each one flowed through the pipeline without waiting.");
    }
}

/// A short explanation of the timing model.
pub fn about(ui: &mut egui::Ui, config: &PipelineConfig) {
    egui::CollapsingHeader::new("How this pipeline model works").id_salt("pipeline_about").default_open(false).show(
        ui,
        |ui| {
            let bullet = |ui: &mut egui::Ui, s: &str| {
                ui.add(egui::Label::new(format!("\u{2022} {s}")).wrap());
            };
            bullet(
                ui,
                "The simulator runs one whole instruction per step. This view replays the instructions that \
                 already ran through the textbook 5-stage pipeline (Patterson & Hennessy) to show when each \
                 one would be in each stage. It does not change what the program does.",
            );
            bullet(ui, "One instruction is fetched per cycle. Results are ready at the end of EX (loads: end of MEM).");
            bullet(
                ui,
                "The register file is written in the first half of a cycle and read in the second, so ID can read \
                 a value written back in the same cycle.",
            );
            if config.forwarding {
                bullet(
                    ui,
                    "Forwarding is on: ALU results reach the next instruction without a stall; a value loaded by \
                     lw costs the next instruction 1 stall (load-use hazard).",
                );
            } else {
                bullet(
                    ui,
                    "Forwarding is off: an instruction is held in ID until the producer of its operands is in \
                     WB (it reads the register file in that cycle), so a dependent instruction right after its \
                     producer waits 2 cycles.",
                );
            }
            if config.branch_in_id {
                bullet(
                    ui,
                    "Branches and jumps are resolved in ID: a taken one squashes 1 fetched instruction. A branch \
                     needs its operands in ID, so it stalls 1 cycle after an ALU instruction it depends on and 2 \
                     after a load.",
                );
            } else {
                bullet(
                    ui,
                    "Branches and jumps are resolved in EX: a taken one squashes the 2 instructions fetched after it.",
                );
            }
            if config.delay_slots {
                bullet(
                    ui,
                    "Delay slots are on: the instruction after a branch always executes and fills the first slot.",
                );
            } else {
                bullet(
                    ui,
                    "Branches predict not-taken: execution continues sequentially until the branch is resolved.",
                );
            }
            bullet(
                ui,
                "Multiply, divide and floating-point operations are treated as single-cycle EX operations; \
                 syscalls behave like ordinary instructions.",
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::isa::{Fields, Op, encode};
    use mips_core::pipeline::simulate;
    use mips_core::trace::ExecRecord;

    fn timeline() -> PipelineTimeline {
        let recs: Vec<ExecRecord> = (0..4u64)
            .map(|seq| {
                let pc = 0x0040_0000 + 4 * seq as u32;
                let f = Fields { rt: 8 + seq as u32, rs: 0, imm: 1, ..Default::default() };
                ExecRecord {
                    seq,
                    pc,
                    word: encode(Op::Addi, &f),
                    op: Some(Op::Addi),
                    mem: None,
                    taken: false,
                    next_pc: pc + 4,
                    in_delay_slot: false,
                    exception: None,
                }
            })
            .collect();
        simulate(&recs, &PipelineConfig::default())
    }

    #[test]
    fn snapshot_cycle_follows_newest_or_pin() {
        let t = timeline();
        let mut v = ViewState::default();
        assert_eq!(v.cycle(&t, (1, 8)), 4);
        v.pinned_cycle = Some(2);
        assert_eq!(v.cycle(&t, (1, 8)), 2);
        // Pins outside the visible span are clamped.
        v.pinned_cycle = Some(50);
        assert_eq!(v.cycle(&t, (1, 8)), 8);
        v.pinned_cycle = Some(1);
        assert_eq!(v.cycle(&t, (3, 8)), 3);
        let empty = PipelineTimeline::default();
        assert_eq!(ViewState::default().cycle(&empty, (1, 1)), 1);
    }

    #[test]
    fn dropped_notice_names_the_numbering() {
        assert_eq!(dropped_notice(1), "Older instructions dropped: #0 is not in this timeline; cycle 2 = fetch of #1");
        assert_eq!(
            dropped_notice(88),
            "Older instructions dropped: #0-#87 are not in this timeline; cycle 89 = fetch of #88"
        );
    }

    #[test]
    fn labeler_disassembles_entries() {
        let t = timeline();
        let l = Labeler { timeline: &t, program: None, reg_names: true };
        assert_eq!(l.entry(0), "addi $t0, $zero, 1");
        assert_eq!(l.entry(99), "");
        let l = Labeler { timeline: &t, program: None, reg_names: false };
        assert_eq!(l.entry(1), "addi $9, $0, 1");
        assert_eq!(l.squashed(0, 0), "");
    }
}
