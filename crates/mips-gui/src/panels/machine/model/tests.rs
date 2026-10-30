//! The Machine model per RC §7.1 state, from small assembled programs with
//! the machine's real preview of the next instruction.

use super::*;
use crate::run_loop::RunLoop;
use crate::run_state::{RunView, classify};
use mips_core::layout::DATA_BASE;
use mips_core::{AsmOptions, MachineConfig};
use std::sync::Arc;
use std::time::Instant;

/// A machine with `src` assembled and loaded.
fn machine_with(src: &str, config: MachineConfig) -> Machine {
    let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
    let mut m = Machine::new(config);
    m.load(Arc::new(program));
    m
}

fn load(src: &str) -> Machine {
    machine_with(src, MachineConfig::default())
}

/// Step until `done` holds (at most 1,000 steps).
fn step_until(m: &mut Machine, done: impl Fn(&Machine) -> bool) {
    for _ in 0..1_000 {
        if done(m) {
            return;
        }
        m.step();
    }
    assert!(done(m), "state not reached; pc = {:#x}, status = {:?}", m.cpu.pc, m.status);
}

/// Run until the program halts.
fn run_to_halt(m: &mut Machine) {
    step_until(m, |m| matches!(m.status, Status::Halted(_)));
}

/// The situation as the shell classifies it (not running).
fn situation(m: &Machine) -> RunSituation {
    classify(m, &RunView::default(), &RunLoop::default(), Instant::now())
}

/// The model of `m` as the panel builds it (with the real preview).
fn model_of(m: &mut Machine) -> MachineModel {
    let preview = m.preview_next();
    build(m, &situation(m), preview.as_ref())
}

fn values(model: &MachineModel) -> Vec<(&'static str, String, BoxKind)> {
    model.path.iter().map(|b| (b.part.name(), b.value.clone(), b.kind)).collect()
}

fn labels(model: &MachineModel) -> Vec<(String, SegState)> {
    model.segments.iter().map(|s| (s.label.clone(), s.state)).collect()
}

fn plain(names: &[&str]) -> Vec<(String, SegState)> {
    names.iter().map(|n| (n.to_string(), SegState::Normal)).collect()
}

const PUSH_LOAD: &str = "main:   addiu $sp, $sp, -8
        li    $t0, 2
        sw    $t0, 0($sp)
        lw    $a0, 0($sp)
        li    $v0, 10
        syscall
";

#[test]
fn normal_paused_lights_the_parts_of_a_load_and_its_write_back() {
    let mut m = load(PUSH_LOAD);
    step_until(&mut m, |m| m.stats.instructions == 3);
    let model = model_of(&mut m);
    assert_eq!(model.presentation, Presentation::Next);
    assert_eq!(model.lead_line(), "Next: lw $a0, 0($sp) — the parts it uses light up");
    assert!(!model.inst_bad);
    assert_eq!(
        values(&model),
        vec![
            ("PC", "…000c".to_string(), BoxKind::Cpu),
            ("Instr", "8fa40000".to_string(), BoxKind::Cpu),
            ("Regs", "$sp".to_string(), BoxKind::Cpu),
            ("ALU", "+0".to_string(), BoxKind::Cpu),
            ("Data mem", "→ 2".to_string(), BoxKind::Mem),
        ]
    );
    assert_eq!(model.write_back.as_ref().map(WriteBack::text).as_deref(), Some("↺ write back $a0 ← 2"));
    assert_eq!(model.last_active(), Some(4));
    assert_eq!(model.alert, None);
    let mut segs = plain(&[".text", ".data", "heap", "free", "stack ←", "MMIO"]);
    segs[4].1 = SegState::Hot;
    assert_eq!(labels(&model), segs);
    assert_eq!(model.bus, "Bus: address 7fffeff4 (stack) → data 2");
    assert_eq!(model.alu_what, "computes the address $sp + 0");
}

#[test]
fn a_store_shows_the_value_going_to_memory_and_no_write_back() {
    let mut m = load(PUSH_LOAD);
    step_until(&mut m, |m| m.stats.instructions == 2);
    let model = model_of(&mut m);
    assert_eq!(model.inst, "sw $t0, 0($sp)");
    assert_eq!(model.part(Part::Regs).map(|b| b.value.as_str()), Some("$sp $t0"));
    assert_eq!(model.part(Part::DataMem).map(|b| (b.value.as_str(), b.kind)), Some(("← 2", BoxKind::Mem)));
    assert_eq!(model.write_back, None);
    assert_eq!(model.bus, "Bus: address 7fffeff4 (stack) ← data 2");
}

#[test]
fn an_instruction_without_memory_lights_text_and_writes_back() {
    let mut m = load("main: li $a0, 7\n      slti $t0, $a0, 2\n      li $v0, 10\n      syscall\n");
    step_until(&mut m, |m| m.stats.instructions == 1);
    let model = model_of(&mut m);
    assert_eq!(model.part(Part::Alu).map(|b| b.value.as_str()), Some("7 < 2 ?"));
    assert_eq!(model.part(Part::DataMem).map(|b| b.kind), Some(BoxKind::Off));
    assert_eq!(model.write_back.as_ref().map(WriteBack::text).as_deref(), Some("↺ write back $t0 ← 0"));
    assert_eq!(model.last_active(), Some(3), "the bracket ends at the ALU");
    assert_eq!(model.segments[0].state, SegState::Hot);
    assert_eq!(model.segments[0].label, ".text");
    assert_eq!(model.bus, BUS_IDLE);
}

#[test]
fn running_shows_a_snapshot_without_the_loop() {
    let mut m = load("main: li $a0, 7\nloop: slti $t0, $a0, 2\n      j loop\n");
    step_until(&mut m, |m| m.stats.instructions == 1);
    let preview = m.preview_next();
    let mut sit = situation(&m);
    sit.phase = Phase::Running { goal: None, sleeping: None };
    let model = build(&m, &sit, preview.as_ref());
    assert_eq!(model.presentation, Presentation::Snapshot);
    assert_eq!(model.lead_line(), "Snapshot: slti $t0, $a0, 2 — no memory access");
    assert_eq!(
        values(&model),
        vec![
            ("PC", "…0004".to_string(), BoxKind::Cpu),
            ("Instr", "28880002".to_string(), BoxKind::Cpu),
            ("Regs", "$a0".to_string(), BoxKind::Cpu),
            ("ALU", "7 < 2 ?".to_string(), BoxKind::Cpu),
            ("Data mem", "—".to_string(), BoxKind::Off),
        ]
    );
    assert_eq!(model.write_back, None, "no loop while running");
    assert_eq!((model.segments[0].label.as_str(), model.segments[0].state), (".text", SegState::Hot));
    assert_eq!(model.bus, BUS_IDLE);
    // Slower than the snapshot speed it animates every step: `Next:`, still no loop.
    let slow = build_with(&m, &sit, preview.as_ref(), BuildOptions { reg_names: true, live: false });
    assert_eq!((slow.lead.as_str(), slow.write_back.is_none()), ("Next:", true));
}

/// fact.asm's push with `-6`: the `sw` faults on alignment.
const BAD_PUSH: &str = "main:   addi $sp, $sp, -6
        sw   $ra, 4($sp)
        li   $v0, 10
        syscall
";

#[test]
fn a_memory_fault_without_a_handler_is_the_exception_presentation() {
    let mut m = load(BAD_PUSH);
    run_to_halt(&mut m);
    let model = model_of(&mut m);
    assert_eq!(model.presentation, Presentation::Faulted);
    assert_eq!(model.lead_line(), "Faulted: sw $ra, 4($sp) — the address check failed before memory");
    assert!(model.inst_bad);
    assert_eq!(
        values(&model),
        vec![
            ("PC", "…0004".to_string(), BoxKind::Cpu),
            ("Instr", "afbf0004".to_string(), BoxKind::Cpu),
            ("Regs", "$sp $ra".to_string(), BoxKind::Cpu),
            ("ALU", "+4 = …effa".to_string(), BoxKind::Bad),
            ("Data mem", "✕ AdES".to_string(), BoxKind::Bad),
        ]
    );
    assert_eq!(
        model.alert.as_deref(),
        Some(
            "Store blocked: 0x7fffeffa is not word-aligned. Nothing was written; with no exception handler \
             (.ktext) loaded, the program stopped."
        )
    );
    assert_eq!(model.write_back, None);
    let mut segs = plain(&[".text", ".data", "heap", "free", "stack ✕", "MMIO"]);
    segs[4].1 = SegState::Bad;
    assert_eq!(labels(&model), segs);
    assert_eq!(model.bus, BUS_BLOCKED);
}

#[test]
fn a_fault_the_next_step_raises_is_predicted_with_the_handler_sentence() {
    let src = format!("{BAD_PUSH}\n        .ktext 0x80000180\n        eret\n");
    let mut m = load(&src);
    step_until(&mut m, |m| m.stats.instructions == 1);
    let model = model_of(&mut m);
    assert_eq!(model.presentation, Presentation::Next);
    assert_eq!(model.lead_line(), "Next: sw $ra, 4($sp) — the address check will fail before memory");
    assert!(model.inst_bad);
    assert_eq!(model.part(Part::Alu).map(|b| (b.value.as_str(), b.kind)), Some(("+4 = …effa", BoxKind::Bad)));
    assert_eq!(model.part(Part::DataMem).map(|b| (b.value.as_str(), b.kind)), Some(("✕ AdES", BoxKind::Bad)));
    assert_eq!(
        model.alert.as_deref(),
        Some(
            "Store blocked: 0x7fffeffa is not word-aligned. Nothing will be written; the CPU will jump to the \
             handler at 0x80000180."
        )
    );
    assert_eq!(model.bus, BUS_BLOCKED);
    assert_eq!(model.write_back, None);
}

/// `jr $ra` into the second word of `.data`.
const INTO_DATA: &str = ".data
x:      .word 0, -1
        .text
main:   la    $ra, x
        addiu $ra, $ra, 4
        jr    $ra
";

#[test]
fn the_pc_inside_data_is_the_edge_presentation() {
    for (self_modifying, second) in [
        (true, "Running this word raises a Reserved Instruction exception."),
        (false, "Running this word stops the program: it is not an instruction."),
    ] {
        let config = MachineConfig { self_modifying_code: self_modifying, ..MachineConfig::default() };
        let mut m = machine_with(INTO_DATA, config);
        step_until(&mut m, |m| m.cpu.pc == DATA_BASE + 4);
        let model = model_of(&mut m);
        assert_eq!(model.presentation, Presentation::Edge);
        assert_eq!(model.lead_line(), "PC is in .data — the CPU is about to run your data as code");
        assert!(model.inst_bad);
        assert_eq!(
            values(&model),
            vec![
                ("PC", "1001 0004".to_string(), BoxKind::Bad),
                ("Instr", "ffffffff".to_string(), BoxKind::Bad),
                ("Regs", "—".to_string(), BoxKind::Off),
                ("ALU", "—".to_string(), BoxKind::Off),
                ("Data mem", "—".to_string(), BoxKind::Off),
            ]
        );
        assert_eq!(
            model.alert,
            Some(format!("jr $ra jumped to 0x10010004 — $ra held a data address. {second}")),
            "self-modifying code {self_modifying}"
        );
        let mut segs = plain(&[".text", ".data ← PC", "heap", "free", "stack", "MMIO"]);
        segs[1].1 = SegState::Bad;
        assert_eq!(labels(&model), segs);
        assert_eq!(model.bus, "Last jump: jr $ra at 0x0040000c (line 6)");
    }
}

#[test]
fn jr_ra_to_zero_is_the_bad_jump_presentation() {
    let mut m = load("main:   jr $ra\n");
    run_to_halt(&mut m);
    let model = model_of(&mut m);
    assert_eq!(model.presentation, Presentation::BadJump);
    assert_eq!(model.lead_line(), "Stopped: jr $ra — with $ra = 0");
    assert!(model.inst_bad);
    assert_eq!(
        values(&model),
        vec![
            ("PC", "0000 0000".to_string(), BoxKind::Bad),
            ("Instr", "— none —".to_string(), BoxKind::Bad),
            ("Regs", "—".to_string(), BoxKind::Off),
            ("ALU", "—".to_string(), BoxKind::Off),
            ("Data mem", "—".to_string(), BoxKind::Off),
        ]
    );
    assert_eq!(
        model.alert.as_deref(),
        Some(
            "Fetching from address 0 raised AdEL — it’s below .text. main ended with jr $ra, but nothing called \
             main, so $ra was 0. End with li $v0, 10 / syscall."
        )
    );
    let mut segs = plain(&["0 ← PC", ".text", ".data", "heap", "free", "stack"]);
    segs[0].1 = SegState::Bad;
    assert_eq!(labels(&model), segs, "0 is prepended and MMIO dropped");
    assert_eq!(model.bus, "Last jump: jr $ra at 0x00400000 (line 1)");
}

#[test]
fn every_halt_names_what_ran_last() {
    let cases: [(&str, &str, &str); 9] = [
        ("main: li $v0, 10\n      syscall\n", "Stopped after", "syscall (exit)"),
        ("main: li $a0, 3\n      li $v0, 17\n      syscall\n", "Stopped after", "syscall 17 (exit2)"),
        ("main: nop\n", "Stopped after", "the last instruction"),
        ("main: li $v0, 99\n      syscall\n", "Stopped at", "syscall ($v0 = 99)"),
        ("main: li $t0, 0x7fffffff\n      addi $t1, $t0, 1\n", "Stopped at", "addi $t1, $t0, 1"),
        ("main: teq $zero, $zero\n", "Stopped at", "teq $zero, $zero"),
        ("main: break 1\n", "Stopped at", "break 1"),
        ("main: li $v0, 7\n      div $s1, $v0, $s0\n", "Stopped at", "break (inside div $s1, $v0, $s0)"),
        ("main: la $t0, main\n      sw $t1, 0($t0)\n", "Stopped at", "sw $t1, 0($t0)"),
    ];
    for (src, lead, inst) in cases {
        let mut m = load(src);
        run_to_halt(&mut m);
        let model = model_of(&mut m);
        assert_eq!(model.presentation, Presentation::Halted, "{src}");
        assert_eq!((model.lead.as_str(), model.inst.as_str()), (lead, inst), "{src}");
        assert_eq!(model.tail, HALTED_TAIL);
        assert!(!model.inst_bad);
        assert!(model.path.iter().all(|b| b.kind == BoxKind::Off), "{src}: every part is off");
        assert!(model.path[0].value.starts_with('…'), "{src}: the PC keeps its last digits");
        assert!(model.path[1..].iter().all(|b| b.value == NONE));
        assert_eq!(model.write_back, None);
        assert_eq!(model.alert, None);
        assert_eq!(labels(&model), plain(&[".text", ".data", "heap", "free", "stack", "MMIO"]));
        assert_eq!(model.bus, BUS_HALTED);
    }
}

const HANDLER: &str = "main:   li   $t0, 0x7fffffff
        addi $t1, $t0, 1
        li   $v0, 10
        syscall
        .ktext 0x80000180
        mfc0  $k0, $14
        addiu $k0, $k0, 4
        mtc0  $k0, $14
        eret
";

#[test]
fn the_kernel_handler_shows_cp0_and_the_ktext_segment() {
    let mut m = load(HANDLER);
    step_until(&mut m, |m| m.cpu.pc == EXCEPTION_HANDLER);
    let mfc0 = model_of(&mut m);
    assert_eq!(mfc0.part(Part::Cp0).map(|b| (b.value.as_str(), b.kind)), Some(("EPC", BoxKind::Mem)));
    assert_eq!(mfc0.part(Part::Regs), None, "CP0 replaces Regs");
    step_until(&mut m, |m| m.cpu.pc == EXCEPTION_HANDLER + 12);
    let model = model_of(&mut m);
    assert_eq!(model.presentation, Presentation::Next);
    assert_eq!(model.lead_line(), "Next: eret — jumps to EPC and clears EXL");
    assert_eq!(
        values(&model),
        vec![
            ("PC", "…018c".to_string(), BoxKind::Cpu),
            ("Instr", "42000018".to_string(), BoxKind::Cpu),
            ("CP0", "EPC · EXL".to_string(), BoxKind::Mem),
            ("ALU", "—".to_string(), BoxKind::Off),
            ("Data mem", "—".to_string(), BoxKind::Off),
        ]
    );
    assert_eq!(model.write_back, None);
    let mut segs = plain(&[".text", ".data", "heap", "free", "stack", ".ktext ← PC"]);
    segs[5].1 = SegState::Hot;
    assert_eq!(labels(&model), segs, ".ktext replaces MMIO");
    assert_eq!(model.bus, BUS_IDLE);
}

#[test]
fn without_a_program_every_part_is_off() {
    let m = Machine::new(MachineConfig::default());
    let model = build(&m, &RunSituation::default(), None);
    assert_eq!(model.presentation, Presentation::Idle);
    assert_eq!(model.lead_line(), format!("{IDLE_LEAD} — {IDLE_TAIL}"));
    assert!(model.path.iter().all(|b| b.kind == BoxKind::Off && b.value == NONE));
    assert_eq!(model.bus, BUS_IDLE);
}

#[test]
fn register_numbers_follow_the_setting() {
    let mut m = load(PUSH_LOAD);
    step_until(&mut m, |m| m.stats.instructions == 3);
    let preview = m.preview_next();
    let opts = BuildOptions { reg_names: false, live: false };
    let model = build_with(&m, &situation(&m), preview.as_ref(), opts);
    assert_eq!(model.part(Part::Regs).map(|b| b.value.as_str()), Some("$29"));
    assert_eq!(model.write_back.map(|w| w.reg), Some("$4".to_string()));
}

#[test]
fn the_segment_strip_adds_and_drops_boxes() {
    let names = |segs: Vec<SegBox>| segs.into_iter().map(|s| s.label).collect::<Vec<_>>();
    assert_eq!(names(segments(&[], HEAP_BASE)), [".text", ".data", "heap", "free", "stack", "MMIO"]);
    assert_eq!(
        names(segments(&[(SegKind::KText, SegState::Hot, " ← PC"), (SegKind::Mmio, SegState::Hot, " ←")], HEAP_BASE)),
        [".text", ".data", "heap", "free", "stack", ".ktext ← PC", "MMIO ←"],
        "an MMIO access from the handler keeps both"
    );
    assert_eq!(
        names(segments(&[(SegKind::Stack, SegState::Hot, " ←"), (SegKind::Stack, SegState::Normal, " ← PC")], 0)),
        [".text", ".data", "heap", "free", "stack ← PC", "MMIO"]
    );
    // The heap box ends at the heap pointer; free space starts there.
    assert_eq!(SegKind::of(HEAP_BASE + 8, HEAP_BASE + 16), SegKind::Heap);
    assert_eq!(SegKind::of(HEAP_BASE + 16, HEAP_BASE + 16), SegKind::Free);
    assert_eq!(SegKind::Heap.range(HEAP_BASE + 16), (HEAP_BASE, HEAP_BASE + 15));
    let stack = &segments(&[], HEAP_BASE)[4];
    assert_eq!(
        stack.tooltip(),
        "stack: 0x70000000–0x7fffffff\nThe stack: it grows down from 0x7fffeffc, and $sp points at its top."
    );
}

#[test]
fn tooltips_name_the_part_and_the_pc() {
    let mut m = load(PUSH_LOAD);
    step_until(&mut m, |m| m.stats.instructions == 3);
    let model = model_of(&mut m);
    assert_eq!(model.tooltip(Part::Pc), "Program counter: the address of the next instruction (0x0040000c).");
    assert_eq!(
        model.tooltip(Part::Alu),
        "Arithmetic/logic unit: computes the address $sp + 0. Loads and stores add the offset to the base \
         register here."
    );
    assert_eq!(Part::Instr.topic(), "instruction-formats");
    assert_eq!(Part::Regs.topic(), "registers-and-conventions");
    assert_eq!(Part::DataMem.topic(), "memory-layout");
    assert_eq!(Part::Cp0.topic(), "exceptions-and-interrupts");
}
