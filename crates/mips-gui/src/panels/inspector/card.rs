//! The instruction card of the Inspector (RC §7.4): the title and meta, the
//! proportional field grid, the effect box with live values, the note and the
//! links. [`build`] is pure (unit-tested below); the panel paints the card.

use super::analysis::{self, effect_template, effect_value, field_name_line, grouped_bits};
use crate::format::{double_text, float_text, hex32};
use crate::panels::text_segment::model;
use crate::wb::bitfields::FieldTone;
use mips_core::isa::{self, DisasmOptions, Op};
use mips_core::program::{Program, SourceLoc};
use mips_core::{ExceptionCause, Machine, Preview, docs};

/// One field box of the card.
#[derive(Clone, Debug, PartialEq)]
pub struct CardField {
    /// The field's bits, grouped by four when long.
    pub bits: String,
    /// `op lw`, `rs $sp`, `offset 0`.
    pub name: String,
    pub width: u8,
    pub tone: FieldTone,
    /// `analysis::field_help` of the field.
    pub help: &'static str,
}

/// A memory-fault halt at an instruction (`run_state::Stop::MemFault`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemFault {
    pub cause: ExceptionCause,
    pub pc: u32,
    pub addr: u32,
    pub align: u32,
}

/// What the card is built from.
pub struct CardInput<'a> {
    pub program: &'a Program,
    pub machine: &'a Machine,
    pub addr: u32,
    pub reg_names: bool,
    /// The PC while a program is loaded and not idle.
    pub pc: Option<u32>,
    /// Follow PC is on.
    pub follow: bool,
    /// Running at ≥ 60 steps/s: the card is a snapshot.
    pub live: bool,
    /// The memory fault that stopped the program, if any.
    pub fault: Option<MemFault>,
    /// The preview of the instruction at the PC.
    pub preview: Option<&'a Preview>,
    /// Why there is no assembled instruction at the address (warn line).
    pub not_assembled: Option<&'static str>,
}

/// Everything the card shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// The disassembly (`lw $a0, 0($sp)`), or `.word 0x…` for a word that is no instruction.
    pub title: String,
    /// Shown in `error` (a faulted or invalid instruction).
    pub title_bad: bool,
    /// `0x00400068 · fact+40 · I-type · Load` with ` · snapshot`, ` · faulted` or ` · pinned`.
    pub meta: String,
    pub fields: Vec<CardField>,
    /// The effect box; empty for a word that is no instruction.
    pub effect: String,
    pub effect_bad: bool,
    /// The note under the effect box.
    pub note: String,
    /// The note starts with the bold `Not a MIPS32 instruction.` lead.
    pub invalid: bool,
    /// A warning under the note (no instruction was assembled here).
    pub warning: Option<&'static str>,
    pub op: Option<Op>,
    pub word: u32,
    pub loc: Option<SourceLoc>,
}

/// The tone of a field box.
fn tone(name: &str, bad: bool) -> FieldTone {
    match name {
        "imm" | "offset" | "target" if bad => FieldTone::Bad,
        "op" => FieldTone::Op,
        "imm" | "offset" | "target" => FieldTone::Hot,
        _ => FieldTone::Plain,
    }
}

/// The two boxes of a word whose opcode names no instruction.
pub fn invalid_fields(word: u32) -> Vec<CardField> {
    let bits = format!("{word:032b}");
    vec![
        CardField {
            bits: bits[..6].to_string(),
            name: "op ?".to_string(),
            width: 6,
            tone: FieldTone::Bad,
            help: analysis::field_help("op"),
        },
        CardField {
            bits: grouped_bits(&bits[6..]),
            name: "fields can’t be named without a valid opcode".to_string(),
            width: 26,
            tone: FieldTone::Plain,
            help: "Without a valid opcode the CPU does not know how the other 26 bits are split into fields.",
        },
    ]
}

/// The field boxes of a decoded instruction (`bad`: the offset field caused a fault).
pub fn fields_of(instr: &isa::Instr, bad: bool) -> Vec<CardField> {
    isa::field_layout(instr)
        .iter()
        .map(|span| CardField {
            bits: grouped_bits(&span.bits()),
            name: field_name_line(span, instr.op),
            width: span.width(),
            tone: tone(span.name, bad),
            help: analysis::field_help(span.name),
        })
        .collect()
}

/// `{Summary} needs an aligned address, …` and the other fault notes.
fn fault_note(summary: &str, f: &MemFault, store: bool) -> String {
    let did = if store { "wrote nothing" } else { "loaded nothing" };
    let exc = f.cause.mnemonic();
    let code = f.cause.code();
    if f.align > 1 && !f.addr.is_multiple_of(f.align) {
        format!("{summary} needs an aligned address, so the CPU raised {exc} (ExcCode {code}) and {did}.")
    } else {
        format!("{summary} at {} raised {exc} (ExcCode {code}) and {did}.", hex32(f.addr))
    }
}

/// Build the card for the word at `input.addr`.
pub fn build(input: &CardInput) -> Card {
    let m = input.machine;
    let addr = input.addr;
    let word = m.mem.peek_u32(addr);
    let entry = input.program.text_at(addr);
    let place = model::label_offset_text(&input.program.symbols, addr);
    let mut meta = hex32(addr);
    if let Some(place) = &place {
        meta.push_str(" · ");
        meta.push_str(place);
    }
    let at_pc = input.pc == Some(addr);
    let fault = input.fault.filter(|f| f.pc == addr);
    let pinned = !input.follow && input.pc.is_some() && !at_pc;
    let Some(instr) = isa::decode(word) else {
        meta.push_str(" · not an instruction");
        if pinned {
            meta.push_str(" · pinned");
        }
        return Card {
            title: format!(".word {}", hex32(word)),
            title_bad: true,
            meta,
            fields: invalid_fields(word),
            effect: String::new(),
            effect_bad: true,
            note: analysis::ri_explanation(word),
            invalid: true,
            warning: input.not_assembled,
            op: None,
            word,
            loc: entry.map(|e| e.loc),
        };
    };
    let info = instr.op.info();
    meta.push_str(&format!(" · {} · {}", info.format.label(), info.category.label()));
    if input.live {
        meta.push_str(" · snapshot");
    } else if fault.is_some() {
        meta.push_str(" · faulted");
    } else if pinned {
        meta.push_str(" · pinned");
    }
    let lookup = |a: u32| input.program.label_at(a).map(str::to_string);
    let opts = DisasmOptions { reg_names: input.reg_names, hex_imm: false, symbols: Some(&lookup) };
    let title = isa::disassemble(&instr, addr, &opts);
    let doc = docs::instr_doc(instr.op);
    let summary = if doc.op == instr.op && !doc.summary.is_empty() { doc.summary } else { instr.op.mnemonic() };
    let template = effect_template(&instr, addr, input.reg_names);
    let access = analysis::mem_access(&instr, &m.cpu);
    let mn = instr.op.mnemonic();

    let (effect, effect_bad, note) = if input.live {
        (template, false, "Following the PC while running at max speed shows a snapshot 4× a second.".to_string())
    } else if let Some(f) = fault {
        let effect = match access {
            Some(a) if a.align > 1 && !a.addr.is_multiple_of(a.align) => format!(
                "memory[{} + {}] = memory[{}] ✕ not a multiple of {}",
                hex32(a.base_value),
                a.offset,
                hex32(a.addr),
                a.align
            ),
            _ => format!("memory[{}] ✕ {}", hex32(f.addr), f.cause.mnemonic()),
        };
        (effect, true, fault_note(summary, &f, instr.op.is_store()))
    } else if pinned {
        let pc = input.pc.unwrap_or_default();
        let note = format!(
            "Follow PC is off, so this keeps showing the {mn} you picked. The PC is at {}: tick Follow PC to \
             inspect that instead.",
            hex32(pc)
        );
        (template, false, note)
    } else {
        let mut note = format!("{summary}.");
        if let Some(a) = access
            && a.align > 1
        {
            let exc = if a.store { "AdES" } else { "AdEL" };
            note.push_str(&format!(" Address must be a multiple of {}, or the CPU raises {exc}.", a.align));
        }
        let (effect, bad) = live_effect(input, &instr, template, access, at_pc);
        (effect, bad, note)
    };
    Card {
        title,
        title_bad: fault.is_some(),
        meta,
        fields: fields_of(&instr, fault.is_some()),
        effect,
        effect_bad,
        note,
        invalid: false,
        warning: input.not_assembled,
        op: Some(instr.op),
        word,
        loc: entry.map(|e| e.loc),
    }
}

/// The effect with live values: the memory cell and value of a load or a
/// store, or the result the preview of the next instruction computes.
fn live_effect(
    input: &CardInput,
    instr: &isa::Instr,
    template: String,
    access: Option<analysis::MemAccess>,
    at_pc: bool,
) -> (String, bool) {
    let m = input.machine;
    if let Some(a) = access {
        if let Some(_problem) = a.problem(m.mem.allow_text_write) {
            let why = if a.align > 1 && !a.addr.is_multiple_of(a.align) {
                format!("not a multiple of {}", a.align)
            } else {
                (if a.store { "AdES" } else { "AdEL" }).to_string()
            };
            return (format!("{template} = memory[{}] ✕ {why}", hex32(a.addr)), true);
        }
        let cell = hex32(a.addr);
        let value = match instr.op {
            Op::Lwc1 => float_text(f32::from_bits(m.mem.peek_u32(a.addr))),
            Op::Swc1 => float_text(f32::from_bits(m.cpu.fpr[instr.ft() & 31])),
            Op::Ldc1 => double_text(f64::from_bits(
                (u64::from(m.mem.peek_u32(a.addr.wrapping_add(4))) << 32) | u64::from(m.mem.peek_u32(a.addr)),
            )),
            Op::Sdc1 => double_text(m.cpu.f64(instr.ft())),
            _ if a.store => match analysis::store_data(instr, &m.cpu) {
                Some((v, _)) => effect_value(v as u32),
                None => String::new(),
            },
            op => {
                let raw = match a.size {
                    1 => u32::from(m.mem.peek_u8(a.addr)),
                    2 => u32::from(m.mem.peek_u16(a.addr)),
                    _ => m.mem.peek_u32(a.addr),
                };
                analysis::extend_loaded(op, raw).map(effect_value).unwrap_or_else(|| hex32(raw))
            }
        };
        return if a.store {
            (format!("{template} → memory[{cell}] ← {value}"), false)
        } else {
            (format!("{template} = memory[{cell}] = {value}"), false)
        };
    }
    if at_pc
        && let Some(p) = input.preview
        && !template.contains(';')
    {
        if let Some(taken) = p.taken {
            let how = if taken { "taken" } else { "not taken" };
            return (format!("{template}  ({how})"), false);
        }
        if let [(_, value)] = p.writes.as_slice() {
            return (format!("{template} = {}", effect_value(*value)), false);
        }
    }
    (template, false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::{AsmOptions, MachineConfig};
    use std::sync::Arc;

    const SRC: &str = "main:   addiu $sp, $sp, -8
        li    $t0, 2
        sw    $t0, 0($sp)
        lw    $a0, 0($sp)
        slti  $t0, $a0, 2
        li    $v0, 10
        syscall
";

    /// SRC loaded and stepped `n` times.
    fn machine(src: &str, n: usize) -> Machine {
        let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
        let mut m = Machine::new(MachineConfig::default());
        m.load(Arc::new(program));
        for _ in 0..n {
            m.step();
        }
        m
    }

    fn input<'a>(m: &'a Machine, program: &'a Program, addr: u32) -> CardInput<'a> {
        CardInput {
            program,
            machine: m,
            addr,
            reg_names: true,
            pc: Some(m.cpu.pc),
            follow: true,
            live: false,
            fault: None,
            preview: None,
            not_assembled: None,
        }
    }

    #[test]
    fn the_load_at_the_pc_shows_its_memory_cell_and_value() {
        let m = machine(SRC, 3);
        let program = m.program.clone().unwrap();
        let card = build(&input(&m, &program, m.cpu.pc));
        assert_eq!(card.title, "lw $a0, 0($sp)");
        assert_eq!(card.meta, format!("{} · main+12 · I-type · Load", hex32(m.cpu.pc)));
        let names: Vec<&str> = card.fields.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["op lw", "rs $sp", "rt $a0", "offset 0"]);
        assert_eq!(card.fields[0].tone, FieldTone::Op);
        assert_eq!(card.fields[3].tone, FieldTone::Hot);
        assert_eq!(card.fields[3].bits, "0000 0000 0000 0000");
        assert_eq!(card.effect, "$a0 ← memory[$sp + 0] = memory[0x7fffeff4] = 2");
        assert_eq!(card.note, "Load word. Address must be a multiple of 4, or the CPU raises AdEL.");
        assert!(!card.title_bad && !card.effect_bad);
    }

    #[test]
    fn running_cards_are_snapshots() {
        let m = machine(SRC, 4);
        let program = m.program.clone().unwrap();
        let card = build(&CardInput { live: true, ..input(&m, &program, m.cpu.pc) });
        assert!(card.meta.ends_with(" · snapshot"), "{}", card.meta);
        assert_eq!(card.effect, "$t0 ← ($a0 < 2) ? 1 : 0");
        assert_eq!(card.note, "Following the PC while running at max speed shows a snapshot 4× a second.");
    }

    #[test]
    fn a_misaligned_store_is_faulted() {
        let src = "main: addi $sp, $sp, -6\nsw $ra, 4($sp)\nli $v0, 10\nsyscall\n";
        let m = machine(src, 1);
        let program = m.program.clone().unwrap();
        let pc = m.cpu.pc;
        let fault = MemFault { cause: ExceptionCause::AddressStore, pc, addr: 0x7fff_effa, align: 4 };
        let card = build(&CardInput { fault: Some(fault), ..input(&m, &program, pc) });
        assert!(card.meta.ends_with("I-type · Store · faulted"), "{}", card.meta);
        assert!(card.title_bad && card.effect_bad);
        assert_eq!(card.effect, "memory[0x7fffeff6 + 4] = memory[0x7fffeffa] ✕ not a multiple of 4");
        assert_eq!(
            card.note,
            "Store word needs an aligned address, so the CPU raised AdES (ExcCode 5) and wrote nothing."
        );
        assert_eq!(card.fields[3].tone, FieldTone::Bad);
    }

    #[test]
    fn a_pinned_card_shows_the_template_and_where_the_pc_is() {
        let m = machine(SRC, 5);
        let program = m.program.clone().unwrap();
        let lw = program.text[3].addr;
        let card = build(&CardInput { follow: false, ..input(&m, &program, lw) });
        assert!(card.meta.ends_with("I-type · Load · pinned"), "{}", card.meta);
        assert_eq!(card.effect, "$a0 ← memory[$sp + 0]");
        assert_eq!(
            card.note,
            format!(
                "Follow PC is off, so this keeps showing the lw you picked. The PC is at {}: tick Follow PC to \
                 inspect that instead.",
                hex32(m.cpu.pc)
            )
        );
    }

    #[test]
    fn the_preview_adds_the_result_of_the_next_instruction() {
        let mut m = machine(SRC, 4);
        let preview = m.preview_next();
        let program = m.program.clone().unwrap();
        let card = build(&CardInput { preview: preview.as_ref(), ..input(&m, &program, m.cpu.pc) });
        assert_eq!(card.effect, "$t0 ← ($a0 < 2) ? 1 : 0 = 0");
    }

    #[test]
    fn a_word_that_is_no_instruction() {
        let mut m = machine(SRC, 0);
        let program = m.program.clone().unwrap();
        let addr = program.text[1].addr;
        m.mem.poke_u32(addr, 0xfc00_0000);
        let card = build(&input(&m, &program, addr));
        assert!(card.invalid && card.title_bad);
        assert_eq!(card.title, ".word 0xfc000000");
        assert_eq!(card.fields[0].name, "op ?");
        assert_eq!(card.fields[1].name, "fields can’t be named without a valid opcode");
        assert!(card.note.starts_with("Opcode 111111 is unused"), "{}", card.note);
    }
}
