//! Instruction inspector: bit-field breakdown, binary/hex, meaning and live operand values.
//!
//! Shows one instruction word — the one selected in the Text Segment, or the
//! one at the PC while "Follow PC" is on — in every form a student needs:
//! hex, binary, disassembly, source line, format, a coloured bit-field
//! diagram, the reference description, and what it would do with the current
//! registers (operand values, memory address, branch decision, targets).
//! A decoder playground decodes any typed word or assembles a single line,
//! and a number converter shows any value in every representation
//! (two's complement, hex, binary, characters, IEEE-754 single and double).

pub mod analysis;
pub mod converter;
pub mod fields;
pub mod playground;

use self::analysis::{CondKind, Condition, MemAccess, RegRef};
use super::text_segment::{empty_state, model};
use super::{Action, PanelCtx, RefTarget};
use crate::format::{bin32, double_text, float_text, hex32, printable};
use crate::panels::TabBadge;
use crate::theme::{self, Palette};
use eframe::egui::{self, RichText};
use mips_core::isa::registers::{V0, gpr_display};
use mips_core::isa::{self, DisasmOptions, Instr, Op};
use mips_core::layout::Segment;
use mips_core::program::{Program, TextEntry};
use mips_core::{Machine, Status, docs};

/// Which view the panel shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The selected instruction (or the one at the PC).
    Instruction,
    /// Decode / assemble arbitrary input.
    Playground,
    /// Convert a number between representations.
    Converter,
}

/// The Instruction Inspector panel.
pub struct InspectorPanel {
    mode: Mode,
    /// Show the instruction at the PC instead of the pinned address.
    follow_pc: bool,
    /// Address chosen by the user (selection in the Text Segment, prev/next, address box).
    pinned: Option<u32>,
    addr_input: String,
    /// Error from the address box.
    note: Option<String>,
    playground: playground::Playground,
    converter: converter::Converter,
}

impl Default for InspectorPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl InspectorPanel {
    pub fn new() -> Self {
        Self {
            mode: Mode::Instruction,
            follow_pc: true,
            pinned: None,
            addr_input: String::new(),
            note: None,
            playground: playground::Playground::default(),
            converter: converter::Converter::default(),
        }
    }

    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let pal = theme::palette(ui);
        if let Some(addr) = cx.nav.inspect_addr.take() {
            self.pin(addr);
            self.mode = Mode::Instruction;
        }
        let program = cx.machine.program.clone();
        let pc = (program.is_some() && cx.machine.status != Status::Idle).then_some(cx.machine.cpu.pc);
        self.toolbar(ui, program.as_deref(), if self.follow_pc { pc } else { self.pinned });
        // The toolbar may have picked another address; show it this frame.
        let target = if self.follow_pc { pc } else { self.pinned };
        if let Some(note) = &self.note {
            ui.colored_label(pal.error, note);
        }

        match self.mode {
            Mode::Playground => {
                egui::ScrollArea::both().id_salt("inspector_playground").auto_shrink([false, false]).show(ui, |ui| {
                    self.playground.ui(ui, cx.settings, &pal);
                });
            }
            Mode::Converter => {
                egui::ScrollArea::both().id_salt("inspector_converter").auto_shrink([false, false]).show(ui, |ui| {
                    self.converter.ui(ui, &pal);
                });
            }
            Mode::Instruction => {
                let Some(program) = program else {
                    empty_state(
                        ui,
                        "Assemble the program (F3), then click an instruction in the Text Segment to inspect it.\n\
                         The Decoder playground and the Number converter work at any time.",
                    );
                    return;
                };
                let Some(addr) = target else {
                    empty_state(ui, "Click an instruction in the Text Segment to inspect it, or turn on Follow PC.");
                    return;
                };
                let mut actions = Vec::new();
                egui::ScrollArea::both().id_salt("inspector_view").auto_shrink([false, false]).show(ui, |ui| {
                    let view = View {
                        program: &program,
                        machine: &*cx.machine,
                        reg_names: cx.settings.reg_names,
                        pal: &pal,
                        pc,
                    };
                    view.show(ui, addr, &mut actions);
                });
                if !actions.is_empty() {
                    // Other panels react to these on the next frame.
                    ui.ctx().request_repaint();
                }
                for action in actions {
                    cx.act(action);
                }
            }
        }
    }

    /// Whether the panel shows the instruction at the PC (not a pinned one).
    #[cfg(test)]
    pub fn follows_pc(&self) -> bool {
        self.follow_pc
    }

    /// Show `addr` and stop following the PC. Only for the user's own choices:
    /// a selection in the Text Segment (`nav.inspect_addr`), prev/next, the address box.
    fn pin(&mut self, addr: u32) {
        self.pinned = Some(addr);
        self.follow_pc = false;
        self.note = None;
    }

    fn toolbar(&mut self, ui: &mut egui::Ui, program: Option<&Program>, target: Option<u32>) {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.mode, Mode::Instruction, "Instruction")
                .on_hover_text("Inspect the selected instruction, or the one at the PC.");
            ui.selectable_value(&mut self.mode, Mode::Playground, "Decoder playground")
                .on_hover_text("Decode any machine word, or assemble one line, and see how it is encoded.");
            ui.selectable_value(&mut self.mode, Mode::Converter, "Number converter").on_hover_text(
                "See any number as signed, unsigned, hex, binary and characters, and how IEEE-754 stores it \
                 as a float and a double.",
            );
            if self.mode != Mode::Instruction {
                return;
            }
            ui.separator();
            let follow = ui.checkbox(&mut self.follow_pc, "Follow PC").on_hover_text(
                "Always show the next instruction to execute. \
                 Turn it off to keep showing the instruction you picked.",
            );
            if follow.changed() {
                if self.follow_pc {
                    self.note = None;
                } else {
                    self.pinned = target;
                }
            }
            let text: &[TextEntry] = program.map(|p| p.text.as_slice()).unwrap_or(&[]);
            let prev = target.and_then(|a| model::adjacent_entry(text, a, false));
            let next = target.and_then(|a| model::adjacent_entry(text, a, true));
            let prev_clicked = ui
                .add_enabled(prev.is_some(), egui::Button::new("◀").small())
                .on_hover_text("Inspect the previous instruction.")
                .clicked();
            let next_clicked = ui
                .add_enabled(next.is_some(), egui::Button::new("▶").small())
                .on_hover_text("Inspect the next instruction.")
                .clicked();
            let step = if prev_clicked {
                prev
            } else if next_clicked {
                next
            } else {
                None
            };
            if let Some(a) = step {
                self.pin(a);
            }
            let edit = ui
                .add(
                    egui::TextEdit::singleline(&mut self.addr_input)
                        .id_salt("inspector_addr")
                        .hint_text("address or label")
                        .desired_width(130.0),
                )
                .on_hover_text(
                    "Inspect the word at an address (0x00400010, 400010) or a label (main), then press Enter.",
                );
            if edit.changed() {
                self.note = None;
            }
            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                match model::resolve_address(&self.addr_input, program) {
                    Ok(addr) => self.pin(addr),
                    Err(message) => self.note = Some(message),
                }
            }
        });
    }
}

/// Everything needed to describe one instruction word.
struct View<'a> {
    program: &'a Program,
    machine: &'a Machine,
    reg_names: bool,
    pal: &'a Palette,
    pc: Option<u32>,
}

impl View<'_> {
    fn show(&self, ui: &mut egui::Ui, addr: u32, actions: &mut Vec<Action>) {
        let word = self.machine.mem.peek_u32(addr);
        let entry = self.program.text_at(addr);
        let instr = isa::decode(word);

        self.heading(ui, addr, entry, instr, actions);
        if entry.is_none() {
            ui.colored_label(self.pal.warning, self.not_assembled_note(addr));
        }
        ui.add_space(4.0);
        self.overview(ui, addr, word, entry, instr);
        let Some(instr) = instr else { return };

        ui.add_space(4.0);
        egui::CollapsingHeader::new(RichText::new("Encoding").strong())
            .id_salt("inspector_encoding")
            .default_open(true)
            .show(ui, |ui| {
                ui.weak("How the 32 bits are split into fields. Hover a field for an explanation.");
                fields::encoding_view(ui, &instr, self.pal, "inspector");
            });
        egui::CollapsingHeader::new(RichText::new("What it does").strong())
            .id_salt("inspector_docs")
            .default_open(true)
            .show(ui, |ui| self.docs(ui, &instr, addr, actions));
        egui::CollapsingHeader::new(RichText::new("With the current registers").strong())
            .id_salt("inspector_live")
            .default_open(true)
            .show(ui, |ui| self.live(ui, &instr, addr, actions));
    }

    /// What happens with a word no instruction was assembled at. Whether the
    /// CPU executes it is decided by `Machine::is_executable`, the rule the
    /// fetch stage uses (DESIGN §4.2): with self-modifying code on, a word of
    /// a mapped page runs (zero = `nop`), except a zero word just past the
    /// program, where execution drops off the end.
    fn not_assembled_note(&self, addr: u32) -> &'static str {
        let executable = self.machine.is_executable(addr);
        let past_end = self.program.user_text_range().is_some_and(|(_, end)| end == addr);
        match (self.pc == Some(addr), executable) {
            (true, true) => {
                "No instruction was assembled at the PC; with self-modifying code on, \
                 the word in memory below runs next."
            }
            (true, false) if past_end => {
                "The PC is just past the program's last instruction, so the next step ends the program \
                 (it drops off the end). Below, the memory contents are decoded as if they were an instruction."
            }
            (true, false) => {
                "No instruction was assembled at the PC, so the next step stops the program. \
                 Below, the memory contents are decoded as if they were an instruction."
            }
            (false, true) => {
                "No instruction was assembled at this address, but with self-modifying code on the CPU \
                 would execute this word if the program jumped here."
            }
            (false, false) => {
                "No instruction was assembled at this address. \
                 Below, the memory contents are decoded as if they were an instruction."
            }
        }
    }

    fn heading(
        &self,
        ui: &mut egui::Ui,
        addr: u32,
        entry: Option<&TextEntry>,
        instr: Option<Instr>,
        actions: &mut Vec<Action>,
    ) {
        let pal = self.pal;
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(hex32(addr)).monospace().strong());
            if let Some(place) = model::label_offset_text(&self.program.symbols, addr) {
                ui.label(RichText::new(place).monospace().color(pal.syn_label))
                    .on_hover_text("The nearest label at or before this address, plus the byte offset from it.");
            }
            ui.weak(format!("in {}", Segment::of(addr).name()));
            if self.pc == Some(addr) {
                ui.label(RichText::new("▶ next to execute (PC)").color(pal.pc_marker))
                    .on_hover_text("The PC points here: this instruction runs on the next step.");
            }
            if self.machine.breakpoints.contains(&addr) {
                ui.label(RichText::new("breakpoint").color(pal.breakpoint))
                    .on_hover_text("Running stops before this instruction.");
            }
        });
        ui.horizontal_wrapped(|ui| {
            if let Some(e) = entry
                && ui.small_button("Go to source").on_hover_text("Show this line in the editor.").clicked()
            {
                actions.push(Action::GotoSource(e.loc));
            }
            if ui.small_button("Show in Text Segment").clicked() {
                actions.push(Action::ShowInText(addr));
            }
            if ui.small_button("Show in Memory").on_hover_text("See the four bytes of this word in memory.").clicked() {
                actions.push(Action::ShowInMemory(addr));
            }
            if let Some(i) = instr
                && ui.small_button(format!("Reference: {}", i.op.mnemonic())).clicked()
            {
                actions.push(Action::ShowReference(RefTarget::Instruction(i.op)));
            }
        });
    }

    fn overview(&self, ui: &mut egui::Ui, addr: u32, word: u32, entry: Option<&TextEntry>, instr: Option<Instr>) {
        let pal = self.pal;
        egui::Grid::new("inspector_overview").num_columns(2).spacing([14.0, 4.0]).striped(true).show(ui, |ui| {
            ui.weak("Machine code").on_hover_text("The 32-bit word stored at this address, in hexadecimal.");
            ui.label(RichText::new(hex32(word)).monospace());
            ui.end_row();

            ui.weak("Binary").on_hover_text("The same word bit by bit, in groups of four (one group per hex digit).");
            ui.label(RichText::new(bin32(word)).monospace());
            ui.end_row();

            ui.weak("As a number");
            ui.label(format!("{word} unsigned, {} signed", word as i32));
            ui.end_row();

            ui.weak("Instruction");
            match instr {
                Some(i) => {
                    let lookup = |a: u32| self.program.label_at(a).map(str::to_string);
                    let opts = DisasmOptions { reg_names: self.reg_names, hex_imm: false, symbols: Some(&lookup) };
                    ui.label(
                        RichText::new(isa::disassemble(&i, addr, &opts))
                            .monospace()
                            .strong()
                            .color(pal.syn_instruction),
                    );
                    ui.end_row();
                    let info = i.op.info();
                    ui.weak("Format").on_hover_text(
                        "R-type: register operands. I-type: a 16-bit immediate. J-type: a 26-bit jump target. \
                         FR/FI: floating-point register / branch forms.",
                    );
                    ui.label(format!("{} · {}", info.format.label(), info.category.label()));
                }
                None => {
                    ui.colored_label(
                        pal.warning,
                        "Not a valid MIPS32 instruction: executing it raises a Reserved Instruction exception.",
                    );
                }
            }
            ui.end_row();

            ui.weak("Source");
            match entry {
                Some(e) => {
                    let loc = model::loc_text(self.program, e.loc);
                    ui.label(RichText::new(format!("line {loc}: {}", e.source)).monospace());
                    ui.end_row();
                    let kind = model::source_kind(e, instr.map(|i| i.op));
                    let expansion = if e.is_expanded() {
                        Some(format!(
                            "word {} of {} of a pseudo-instruction expansion",
                            u32::from(e.expansion_index) + 1,
                            e.expansion_len
                        ))
                    } else {
                        match kind {
                            model::SourceKind::Pseudo => {
                                Some("a pseudo-instruction, assembled as this one real instruction".to_string())
                            }
                            model::SourceKind::Directive => Some("a word placed by a data directive".to_string()),
                            model::SourceKind::Real => None,
                        }
                    };
                    if let Some(text) = expansion {
                        ui.weak("Expansion");
                        ui.label(text);
                        ui.end_row();
                    }
                    if e.word != word {
                        ui.weak("Changed");
                        ui.colored_label(
                            pal.changed,
                            format!("overwritten while running; it was assembled as {}", hex32(e.word)),
                        );
                        ui.end_row();
                    }
                }
                None => {
                    ui.weak("no source line: the assembler did not put an instruction here");
                    ui.end_row();
                }
            }
        });
    }

    fn docs(&self, ui: &mut egui::Ui, instr: &Instr, addr: u32, actions: &mut Vec<Action>) {
        let doc = docs::instr_doc(instr.op);
        let mnemonic = instr.op.mnemonic();
        if doc.op != instr.op || doc.summary.is_empty() {
            ui.weak(format!("No reference text is available for {mnemonic}."));
        } else {
            ui.label(RichText::new(doc.summary).strong());
            if !doc.description.is_empty() {
                ui.label(doc.description);
            }
            let rendered = docs::render_operation(instr, addr);
            if !rendered.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.weak("Operation:");
                    let response = ui.label(RichText::new(rendered).monospace().color(self.pal.syn_register));
                    if !doc.operation.is_empty() {
                        response.on_hover_text(format!("General form: {}", doc.operation));
                    }
                });
            }
            if !doc.example.is_empty() {
                ui.weak("Example:");
                ui.label(RichText::new(doc.example).monospace());
            }
            if !doc.notes.is_empty() {
                ui.label(RichText::new(doc.notes).color(self.pal.info));
            }
        }
        if ui.button(format!("Open {mnemonic} in the Reference")).clicked() {
            actions.push(Action::ShowReference(RefTarget::Instruction(instr.op)));
        }
    }

    fn live(&self, ui: &mut egui::Ui, instr: &Instr, addr: u32, actions: &mut Vec<Action>) {
        let pal = self.pal;
        let cpu = &self.machine.cpu;
        match &self.machine.status {
            Status::Halted(_) => {
                ui.colored_label(
                    pal.warning,
                    "The program has stopped; these are the final register values. Reset (F12) to run it again.",
                );
            }
            _ if self.pc == Some(addr) => {
                ui.weak("This instruction runs next, so these are the values it will use.");
            }
            _ => {
                ui.weak("Computed from the registers as they are now: what would happen if this instruction ran next.");
            }
        }

        self.registers(ui, instr);
        if let Some(access) = analysis::mem_access(instr, cpu) {
            ui.add_space(4.0);
            self.memory_access(ui, instr, &access);
        }
        let condition = analysis::condition(instr, cpu, self.reg_names);
        if let Some(cond) = &condition {
            ui.add_space(4.0);
            self.condition(ui, cond);
        }
        if let Some(flow) = analysis::flow(instr, addr, cpu, self.machine.config.delay_slots) {
            ui.add_space(4.0);
            self.flow(ui, instr, addr, &flow, condition.as_ref());
        }
        match instr.op {
            Op::Syscall => {
                ui.add_space(4.0);
                self.syscall(ui, actions);
            }
            Op::Eret => {
                ui.add_space(4.0);
                let epc = cpu.cp0[mips_core::isa::registers::CP0_EPC];
                ui.label(format!(
                    "Returns from the exception handler to EPC = {} and clears Status.EXL.",
                    self.target_text(epc)
                ));
            }
            Op::Break => {
                ui.add_space(4.0);
                ui.label(format!("Raises a Breakpoint exception (code {}).", instr.code()));
            }
            _ => {}
        }
    }

    /// `0x00400010 <loop>`
    fn target_text(&self, addr: u32) -> String {
        match model::label_offset_text(&self.program.symbols, addr) {
            Some(place) => format!("{} <{place}>", hex32(addr)),
            None => hex32(addr),
        }
    }

    fn registers(&self, ui: &mut egui::Ui, instr: &Instr) {
        let usage = analysis::usage(instr);
        if usage.reads.is_empty() && usage.writes.is_empty() {
            ui.weak("This instruction does not use any registers.");
            return;
        }
        let cpu = &self.machine.cpu;
        egui::Grid::new("inspector_registers").num_columns(4).spacing([12.0, 3.0]).striped(true).show(ui, |ui| {
            for title in ["", "Register", "Bits", "Value"] {
                ui.strong(title);
            }
            ui.end_row();
            for reg in &usage.reads {
                ui.label("reads").on_hover_text("A source operand: its current value is used.");
                self.register_cells(ui, *reg, cpu, false);
            }
            for reg in &usage.writes {
                ui.label("writes").on_hover_text(
                    "A destination: it receives the result. Its value before the instruction runs is shown.",
                );
                self.register_cells(ui, *reg, cpu, true);
            }
        });
        if usage.writes.iter().any(|r| r.is_zero_register()) {
            ui.weak("Writes to $zero are discarded: it always reads as 0.");
        }
    }

    fn register_cells(&self, ui: &mut egui::Ui, reg: RegRef, cpu: &mips_core::CpuState, dim: bool) {
        let (bits, value) = reg.value(cpu);
        let name = RichText::new(reg.name(self.reg_names)).monospace().color(self.pal.syn_register);
        ui.label(name);
        let bits = RichText::new(bits).monospace();
        let value = RichText::new(if dim { format!("now {value}") } else { value }).monospace();
        if dim {
            ui.label(bits.color(self.pal.muted));
            ui.label(value.color(self.pal.muted));
        } else {
            ui.label(bits);
            ui.label(value);
        }
        ui.end_row();
    }

    fn memory_access(&self, ui: &mut egui::Ui, instr: &Instr, access: &MemAccess) {
        let pal = self.pal;
        let base = gpr_display(access.base, self.reg_names);
        let (sign, magnitude) =
            if access.offset < 0 { ('-', access.offset.unsigned_abs()) } else { ('+', access.offset as u32) };
        ui.horizontal_wrapped(|ui| {
            ui.weak("Memory address:");
            ui.label(
                RichText::new(format!(
                    "{base} {sign} {magnitude} = {} {sign} {magnitude} = {}",
                    hex32(access.base_value),
                    hex32(access.addr)
                ))
                .monospace(),
            )
            .on_hover_text("Effective address = base register + sign-extended 16-bit offset.");
        });
        let place = match model::label_offset_text(&self.program.symbols, access.addr) {
            Some(label) => format!("in {} ({label})", Segment::of(access.addr).name()),
            None => format!("in {}", Segment::of(access.addr).name()),
        };
        ui.weak(format!("{} {place}", hex32(access.addr)));
        if let Some(problem) = access.problem(self.machine.mem.allow_text_write) {
            ui.colored_label(pal.error, problem);
            return;
        }

        let mem = &self.machine.mem;
        let a = access.addr;
        let raw: u64 = match access.size {
            1 => u64::from(mem.peek_u8(a)),
            2 => u64::from(mem.peek_u16(a)),
            8 => (u64::from(mem.peek_u32(a.wrapping_add(4))) << 32) | u64::from(mem.peek_u32(a)),
            _ => u64::from(mem.peek_u32(a)),
        };
        let size = analysis::size_name(access.size);
        let raw_text = match access.size {
            1 => format!("0x{raw:02x}"),
            2 => format!("0x{raw:04x}"),
            8 => format!("0x{:08x}_{:08x}", raw >> 32, raw as u32),
            _ => format!("0x{raw:08x}"),
        };
        let dest = RegRef::Gpr(instr.rt()).name(self.reg_names);
        let text = if access.store {
            match analysis::store_data(instr, &self.machine.cpu) {
                Some((value, _)) if matches!(instr.op, Op::Swl | Op::Swr) => {
                    format!(
                        "Writes part of {} (0x{value:08x}) into the word at {}, which now holds 0x{:08x}.",
                        dest,
                        hex32(a & !3),
                        mem.peek_u32(a & !3)
                    )
                }
                Some((value, n)) => {
                    let value_text = match n {
                        1 => format!("0x{value:02x}"),
                        2 => format!("0x{value:04x}"),
                        8 => format!(
                            "0x{:08x}_{:08x} ({})",
                            value >> 32,
                            value as u32,
                            double_text(f64::from_bits(value))
                        ),
                        _ => format!("0x{value:08x}"),
                    };
                    format!("Writes the {size} {value_text}; that memory now holds {raw_text}.")
                }
                None => format!("Writes a {size}; that memory now holds {raw_text}."),
            }
        } else {
            match instr.op {
                Op::Lwl | Op::Lwr => format!(
                    "The aligned word at {} holds 0x{:08x}; {} merges some of its bytes into {dest}.",
                    hex32(a & !3),
                    mem.peek_u32(a & !3),
                    instr.op.mnemonic()
                ),
                Op::Lwc1 => {
                    let f = RegRef::Single(instr.ft()).name(self.reg_names);
                    format!("Reads the word {raw_text}, so {f} becomes {}.", float_text(f32::from_bits(raw as u32)))
                }
                Op::Ldc1 => {
                    let f = RegRef::Double(instr.ft()).name(self.reg_names);
                    format!("Reads {raw_text}, so {f} becomes {}.", double_text(f64::from_bits(raw)))
                }
                op => match analysis::extend_loaded(op, raw as u32) {
                    Some(result) => {
                        let how = match analysis::load_extension(op) {
                            Some(true) => " (sign-extended)",
                            Some(false) => " (zero-extended)",
                            None => "",
                        };
                        let chr = if access.size == 1 { format!(" '{}'", printable(raw as u8)) } else { String::new() };
                        format!(
                            "Reads the {size} {raw_text}{chr}, so {dest} becomes {} = {}{how}.",
                            hex32(result),
                            result as i32
                        )
                    }
                    None => format!("Reads the {size} {raw_text}."),
                },
            }
        };
        ui.label(text);
    }

    fn condition(&self, ui: &mut egui::Ui, cond: &Condition) {
        let pal = self.pal;
        let (question, yes, no, yes_color) = match cond.kind {
            CondKind::Branch => (
                "Branch taken?",
                "Yes: execution continues at the branch target.",
                "No: execution continues with the next instruction.",
                pal.success,
            ),
            CondKind::Move => (
                "Moves?",
                "Yes: the destination gets the source value.",
                "No: the destination keeps its value.",
                pal.success,
            ),
            CondKind::Trap => ("Traps?", "Yes: a Trap exception would be raised.", "No: nothing happens.", pal.error),
        };
        ui.horizontal_wrapped(|ui| {
            ui.weak("Condition:");
            ui.label(RichText::new(&cond.text).monospace());
        });
        ui.horizontal_wrapped(|ui| {
            ui.weak(question);
            if cond.holds {
                ui.label(RichText::new(yes).strong().color(yes_color));
            } else {
                ui.label(RichText::new(no).strong().color(pal.muted));
            }
        });
    }

    fn flow(&self, ui: &mut egui::Ui, instr: &Instr, addr: u32, flow: &analysis::Flow, cond: Option<&Condition>) {
        let pal = self.pal;
        let target = self.target_text(flow.target);
        if instr.op.is_branch() {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Branch target:");
                ui.label(RichText::new(&target).monospace()).on_hover_text(format!(
                    "PC + 4 + offset × 4 = {} + 4 + ({} × 4)",
                    hex32(addr),
                    instr.simm()
                ));
            });
        } else if let Some(reg) = flow.target_reg {
            ui.horizontal_wrapped(|ui| {
                ui.weak(format!("Jumps to the address in {}:", gpr_display(reg, self.reg_names)));
                ui.label(RichText::new(&target).monospace());
            });
            if !flow.target.is_multiple_of(4) {
                ui.colored_label(
                    pal.error,
                    "That address is not a multiple of 4, so fetching from it raises an address error (AdEL).",
                );
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Jump target:");
                ui.label(RichText::new(&target).monospace())
                    .on_hover_text("The top 4 bits of PC + 4, followed by the 26-bit target field × 4.");
            });
        }
        if let Some((reg, ret)) = flow.link {
            let always = if instr.op.is_branch() { " (even if the branch is not taken)" } else { "" };
            ui.label(format!(
                "Saves the return address {} in {}{always}.",
                hex32(ret),
                gpr_display(reg, self.reg_names)
            ));
        }
        let taken = cond.is_none_or(|c| c.holds);
        let next = if taken { flow.target } else { addr.wrapping_add(4) };
        let next_text = if self.machine.config.delay_slots {
            if taken {
                format!(
                    "Delay slots are on: the instruction at {} runs first, then execution continues at {}.",
                    hex32(addr.wrapping_add(4)),
                    self.target_text(next)
                )
            } else {
                format!(
                    "Delay slots are on: the instruction at {} (the delay slot) runs next either way.",
                    hex32(addr.wrapping_add(4))
                )
            }
        } else {
            format!("Next instruction: {}", self.target_text(next))
        };
        ui.label(next_text);
    }

    fn syscall(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let pal = self.pal;
        let service = self.machine.cpu.reg(V0);
        let all = docs::syscall_docs();
        let doc = all.iter().find(|d| d.number == service);
        ui.horizontal_wrapped(|ui| {
            ui.weak("Service:");
            let name = gpr_display(V0, self.reg_names);
            match doc {
                Some(d) => ui.label(RichText::new(format!("{name} = {service}: {}", d.name)).monospace().strong()),
                None => ui.label(RichText::new(format!("{name} = {service}")).monospace().strong()),
            };
        });
        match doc {
            Some(d) => {
                if !d.summary.is_empty() {
                    ui.label(d.summary);
                }
                if !d.arguments.is_empty() {
                    ui.label(format!("Arguments: {}", d.arguments));
                }
                if !d.results.is_empty() {
                    ui.label(format!("Results: {}", d.results));
                }
            }
            None if !all.is_empty() => {
                ui.colored_label(
                    pal.error,
                    format!("{service} is not a valid syscall service: running this stops the program with an error."),
                );
            }
            None => {}
        }
        if ui.small_button(format!("Reference: syscall {service}")).clicked() {
            actions.push(Action::ShowReference(RefTarget::Syscall(service)));
        }
    }
}

/// Dock hooks (PLAN §3 C18): defaults until the owning package fills them.
impl InspectorPanel {
    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::text_segment::test_support::{Harness, loaded_machine, sample_program};
    use mips_core::layout::{DATA_BASE, TEXT_BASE};
    use mips_core::{Halt, MachineConfig};

    #[test]
    fn renders_without_a_program() {
        let mut h = Harness::new(Machine::new(MachineConfig::default()));
        let mut panel = InspectorPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Assemble the program (F3)"), "{text}");
        // The playground works without a program.
        panel.mode = Mode::Playground;
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Decode a machine word"), "{text}");
        assert!(text.contains("add $t0, $t1, $t2"), "{text}");
        assert!(text.contains("funct"), "{text}");
    }

    #[test]
    fn follows_the_pc_through_every_instruction() {
        let program = sample_program();
        let addrs: Vec<u32> = program.text.iter().map(|e| e.addr).collect();
        let mut h = Harness::new(loaded_machine(program));
        // Registers that make the loads/stores, branch and jr interesting.
        h.machine.cpu.set_reg(4, DATA_BASE);
        h.machine.cpu.set_reg(8, 3);
        h.machine.cpu.set_reg(2, 4);
        h.machine.cpu.set_reg(31, TEXT_BASE + 0x1d);
        let mut panel = InspectorPanel::new();
        for (k, addr) in addrs.iter().enumerate() {
            h.machine.cpu.set_pc(*addr);
            h.machine.config.delay_slots = k % 2 == 1;
            let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
            assert!(text.contains(&hex32(*addr)), "{addr:#x} not shown:\n{text}");
            assert!(text.contains("next to execute"), "{text}");
        }
        assert!(panel.follow_pc);
        assert!(h.actions.is_empty());
    }

    #[test]
    fn explains_loads_branches_and_jumps() {
        // With the full reference text in "What it does", the live values are
        // further down than a 700-point window shows (only visible text is painted).
        let mut h = Harness::new(loaded_machine(sample_program())).with_screen_size(1000.0, 2400.0);
        h.machine.cpu.set_reg(4, DATA_BASE);
        h.machine.cpu.set_reg(8, 3);
        h.machine.cpu.set_reg(31, TEXT_BASE + 0x1e);
        let mut panel = InspectorPanel::new();

        // lw $t1, 0($a0) with $a0 = msg: effective address and loaded value.
        h.nav.inspect_addr = Some(TEXT_BASE + 12);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(!panel.follow_pc);
        assert_eq!(panel.pinned, Some(TEXT_BASE + 12));
        assert!(text.contains("$a0 + 0 = 0x10010000 + 0 = 0x10010000"), "{text}");
        assert!(text.contains("0x0a216948"), "{text}");
        assert!(text.contains("I-type"), "{text}");

        // bne $t0, $zero, loop with $t0 = 3: taken.
        h.nav.inspect_addr = Some(TEXT_BASE + 24);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("$t0 != $zero  (3 != 0)"), "{text}");
        assert!(text.contains("Yes: execution continues at the branch target."), "{text}");
        assert!(text.contains("0x00400014 <loop>"), "{text}");

        // jal func: target and link.
        h.nav.inspect_addr = Some(TEXT_BASE + 28);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("0x0040002c <func>"), "{text}");
        assert!(text.contains("Saves the return address 0x00400020 in $ra."), "{text}");

        // jr $ra with a misaligned $ra.
        h.nav.inspect_addr = Some(TEXT_BASE + 44);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("not a multiple of 4"), "{text}");

        // An invalid word and a data address.
        h.nav.inspect_addr = Some(TEXT_BASE + 40);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Not a valid MIPS32 instruction"), "{text}");
        h.nav.inspect_addr = Some(DATA_BASE);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("no source line"), "{text}");
    }

    #[test]
    fn says_what_the_cpu_does_at_a_pc_without_an_instruction() {
        use mips_core::StepOutcome;
        use mips_core::layout::HEAP_BASE;
        // The note follows the fetch stage's own rule (Machine::is_executable),
        // so it needs a machine that really loaded a program.
        let program = mips_core::assemble(".text\nmain: li $t0, 1\n", &Default::default()).unwrap();
        let end = program.user_text_range().unwrap().1;
        let mut m = Machine::new(MachineConfig { self_modifying_code: true, ..Default::default() });
        m.load(std::sync::Arc::new(program));
        // A zeroed heap word (mapped by the store) runs as a nop with self-modifying code on.
        m.mem.poke_u32(HEAP_BASE, 0);
        m.cpu.set_pc(HEAP_BASE);
        let mut h = Harness::new(m);
        let mut panel = InspectorPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("the word in memory below runs next"), "{text}");
        assert_eq!(h.machine.step(), StepOutcome::Executed, "the CPU agrees: a nop runs");
        assert!(h.machine.step_back());

        // The zero word just past the program: execution drops off the end.
        h.machine.cpu.set_pc(end);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("drops off the end"), "{text}");
        h.machine.step();
        assert!(matches!(h.machine.status, Status::Halted(Halt::DroppedOff { .. })), "{:?}", h.machine.status);
        h.machine.status = Status::Ready;

        // Without self-modifying code an unassembled word stops the program.
        h.machine.config.self_modifying_code = false;
        h.machine.mem.allow_text_write = false;
        h.machine.cpu.set_pc(HEAP_BASE);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("the next step stops the program"), "{text}");
        // An address the user picked (not the PC) that would run if jumped to.
        h.machine.mem.allow_text_write = true;
        h.nav.inspect_addr = Some(HEAP_BASE);
        h.machine.cpu.set_pc(TEXT_BASE);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("would execute this word if the program jumped here"), "{text}");
    }

    #[test]
    fn number_converter_mode() {
        let mut h = Harness::new(Machine::new(MachineConfig::default())).with_screen_size(1000.0, 2000.0);
        let mut panel = InspectorPanel::new();
        h.frames(2, |ui, cx| panel.ui(ui, cx));
        h.click_text("Number converter", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.mode, Mode::Converter);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        for expected in [
            "IEEE-754 single precision",
            "0.100000001490116119384765625",
            "cannot be stored exactly as a float",
            "0x3fb999999999999a",
            "01111111011 = 1019 → 1019 - 1023 = -4",
        ] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
        // Clicking the float's sign bit (the box under the "s" label) flips it.
        let s = h.exact_text_rect("s").expect("sign field label");
        h.click_at(egui::pos2(s.left() + 3.0, s.bottom() + 10.0), false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.converter.input, "0xbdcccccd", "-0.1 as a float");
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("1: negative"), "{text}");
        panel.converter.input = "-5".into();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        for expected in ["0xfffffffb", "4294967291", "1111 1111 1111 1111 1111 1111 1111 1011", "cvt.s.w"] {
            assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
        }
    }

    #[test]
    fn toolbar_and_buttons_respond_to_clicks() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        let mut panel = InspectorPanel::new();
        panel.pin(TEXT_BASE + 8);
        h.frames(3, |ui, cx| panel.ui(ui, cx));

        // Previous / next step through the instruction words.
        h.click_text("◀", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.pinned, Some(TEXT_BASE + 4));
        h.click_text("▶", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.pinned, Some(TEXT_BASE + 8));

        // Buttons in the heading become actions for the shell.
        h.click_text("Show in Memory", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.actions, vec![Action::ShowInMemory(TEXT_BASE + 8)]);
        h.actions.clear();
        h.click_text("Reference: ori", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(h.actions, vec![Action::ShowReference(RefTarget::Instruction(Op::Ori))]);

        // Follow PC jumps back to the PC.
        h.click_text("Follow PC", false, |ui, cx| panel.ui(ui, cx));
        assert!(panel.follow_pc);
        let text = h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("next to execute"), "{text}");

        // Switching to the playground and back.
        h.click_text("Decoder playground", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.mode, Mode::Playground);
        h.click_text("Instruction", false, |ui, cx| panel.ui(ui, cx));
        assert_eq!(panel.mode, Mode::Instruction);
    }

    #[test]
    fn halted_machine_and_navigation() {
        let mut h = Harness::new(loaded_machine(sample_program()));
        h.machine.status = Status::Halted(Halt::Exited { code: 0 });
        let mut panel = InspectorPanel::new();
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("The program has stopped"), "{text}");
        // Pinning stops following; prev/next neighbours come from the program.
        panel.pin(TEXT_BASE + 4);
        let text = h.frames(2, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("la $a0, msg"), "{text}");
        assert!(!panel.follow_pc);
    }

    #[test]
    fn playground_assembles_and_reports() {
        let mut h = Harness::new(Machine::new(MachineConfig::default()));
        let mut panel = InspectorPanel::new();
        panel.mode = Mode::Playground;
        // Whatever the assembler says (words or diagnostics), the view renders.
        let text = h.frames(3, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("Assemble one line"), "{text}");
        // An invalid word is explained.
        panel.playground = playground::Playground::default();
        let text = h.frames(1, |ui, cx| panel.ui(ui, cx));
        assert!(text.contains("0x012a4020"), "{text}");
    }
}
