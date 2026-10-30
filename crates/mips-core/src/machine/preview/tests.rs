//! `Machine::preview_next`: the preview of every step of every example
//! program equals what the step then does, and previewing never changes the
//! machine.

use super::{MemPreview, Preview, RegSlot, changed_slots, slot_value};
use crate::assembler::{AsmOptions, assemble};
use crate::config::MachineConfig;
use crate::cpu::{CpuState, cause};
use crate::exceptions::ExceptionCause;
use crate::io::{ConfirmChoice, DialogResponse, IoRequest};
use crate::isa::Op;
use crate::isa::registers::{CP0_CAUSE, CP0_EPC, CP0_STATUS, K0, RA, V0};
use crate::layout::{DATA_BASE, EXCEPTION_HANDLER, RECEIVER_CONTROL, RECEIVER_DATA, TEXT_BASE, TRANSMITTER_DATA};
use crate::machine::{Halt, Machine, MachineEvent, Status, StepOutcome};
use crate::mmio::Devices;
use crate::syscalls::SysState;
use crate::trace::{ExecRecord, Stats};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const T0: usize = 8;
const T1: usize = 9;
const T2: usize = 10;
const S7: usize = 23;

// ------------------------------------------------------------------ harness

/// Everything a preview must leave alone.
#[derive(Debug, PartialEq)]
struct Observed {
    cpu: CpuState,
    status: Status,
    stats: Stats,
    console: (usize, usize, u64),
    input: String,
    devices: Devices,
    display: String,
    mem_generation: u64,
    pages: Vec<u32>,
    history: (usize, Option<(CpuState, Stats)>),
    trace: (usize, Option<ExecRecord>),
    events: (usize, Option<MachineEvent>),
    last_writes: Vec<u32>,
    sys: SysState,
    dialog_response: Option<DialogResponse>,
    last_transfer: Option<crate::machine::ControlTransfer>,
}

impl Observed {
    fn of(m: &Machine) -> Self {
        Self {
            cpu: m.cpu,
            status: m.status.clone(),
            stats: m.stats,
            console: (m.console.len(), m.console.dropped_bytes(), m.console.generation()),
            input: m.input.pending(),
            devices: m.mem.devices.clone(),
            display: m.mem.devices.display_text().to_string(),
            mem_generation: m.mem.generation(),
            pages: m.mem.page_bases(),
            history: (m.history.len(), m.history.last().map(|r| (r.cpu, r.stats))),
            trace: (m.trace.len(), m.trace.last().copied()),
            events: (m.events.len(), m.events.last().cloned()),
            last_writes: m.last_writes.clone(),
            sys: m.sys.clone(),
            dialog_response: m.dialog_response.clone(),
            last_transfer: m.last_transfer(),
        }
    }
}

/// Preview the next step, checking that previewing changes nothing and gives
/// the same answer twice.
fn preview(m: &mut Machine) -> Option<Preview> {
    let before = Observed::of(m);
    let p = m.preview_next();
    assert_eq!(Observed::of(m), before, "preview_next changed the machine");
    assert_eq!(m.preview_next(), p, "a second preview differs");
    p
}

/// Preview the next step, take it, check that the preview described it and
/// return the preview.
fn check_step(m: &mut Machine) -> (Option<Preview>, StepOutcome) {
    let p = preview(m);
    let before = m.cpu;
    let stats = m.stats;
    let outcome = m.step();
    compare(&p, &before, &stats, m, &outcome);
    (p, outcome)
}

/// `size` bytes at `addr`, little-endian, read without side effects.
fn peek(m: &Machine, addr: u32, size: u8) -> u64 {
    (0..u32::from(size)).rev().fold(0, |v, i| (v << 8) | u64::from(m.mem.peek_u8(addr.wrapping_add(i))))
}

/// Check the preview `p` (taken in state `before`) against the step that
/// followed (`outcome`, with `m` now after the step).
fn compare(p: &Option<Preview>, before: &CpuState, stats: &Stats, m: &Machine, outcome: &StepOutcome) {
    let at = format!("step at 0x{:08x} ({outcome:?})", before.pc);
    match outcome {
        StepOutcome::NotRunnable => return,
        StepOutcome::NeedsInput => {
            let p = p.as_ref().unwrap_or_else(|| panic!("{at}: no preview"));
            assert_eq!(p.syscall, Some(before.reg(V0)), "{at}");
            assert_eq!((p.exception, &p.writes, p.mem), (None, &Vec::new(), None), "{at}");
            assert_eq!(m.cpu, *before, "{at}: a syscall that waits changes nothing");
            return;
        }
        _ => {}
    }
    if m.stats.instructions == stats.instructions {
        // Nothing executed: an interrupt, a fetch fault or a halt before executing.
        match (outcome, &m.status) {
            (StepOutcome::ExceptionTaken(cause), _) => {
                let p = p.as_ref().unwrap_or_else(|| panic!("{at}: no preview"));
                assert_eq!(p.exception, Some(*cause), "{at}");
                assert_eq!(p.next_pc, m.cpu.pc, "{at}");
                assert!(p.writes.is_empty() && p.mem.is_none() && p.taken.is_none(), "{at}: {p:?}");
            }
            (_, Status::Halted(Halt::Error(e))) if e.cause.is_some() => {
                let p = p.as_ref().unwrap_or_else(|| panic!("{at}: no preview"));
                assert_eq!(p.exception, e.cause, "{at}");
                assert_eq!(p.next_pc, before.pc, "{at}");
            }
            (_, Status::Halted(_)) => assert_eq!(p, &None, "{at}: nothing executes"),
            other => panic!("{at}: unexpected {other:?}"),
        }
        return;
    }

    let t = *m.trace.last().unwrap_or_else(|| panic!("{at}: no trace record"));
    assert_eq!(t.pc, before.pc, "{at}");
    let p = p.as_ref().unwrap_or_else(|| panic!("{at}: no preview"));
    if t.op == Some(Op::Syscall) {
        assert_eq!(p.syscall, Some(before.reg(V0)), "{at}");
        assert!(p.writes.is_empty() && p.mem.is_none() && p.taken.is_none(), "{at}: {p:?}");
        // Errors reported by a valid service are only known once it runs.
        if t.exception.is_none() || p.exception.is_some() {
            assert_eq!((p.exception, p.next_pc), (t.exception, t.next_pc), "{at}");
        }
        return;
    }
    assert_eq!(p.syscall, None, "{at}");
    assert_eq!(p.exception, t.exception, "{at}: {p:?}");
    assert_eq!(p.next_pc, t.next_pc, "{at}: {p:?}");
    assert_eq!(p.mem.map(|a| (a.addr, a.size, a.store)), t.mem.map(|a| (a.addr, a.size, a.store)), "{at}");
    let branch = t.op.is_some_and(Op::is_branch) && t.exception.is_none();
    assert_eq!(p.taken, branch.then_some(t.taken), "{at}");

    let slots: Vec<RegSlot> = p.writes.iter().map(|&(s, _)| s).collect();
    for (i, slot) in slots.iter().enumerate() {
        assert!(!slots[..i].contains(slot), "{at}: {slot:?} is listed twice: {p:?}");
    }
    if t.exception.is_some() {
        assert!(p.writes.is_empty(), "{at}: an exception writes nothing: {p:?}");
        return;
    }
    for &(slot, value) in &p.writes {
        assert_eq!(slot_value(&m.cpu, slot), value, "{at}: {slot:?}");
    }
    // Every register the step changed is listed (the device mirror into
    // Cause.IP at the start of every step is not the instruction's doing).
    for slot in changed_slots(before, &m.cpu) {
        let mirror_only = slot == RegSlot::Cp0(CP0_CAUSE as u8)
            && (before.cp0[CP0_CAUSE] ^ m.cpu.cp0[CP0_CAUSE]) & !cause::IP_MASK == 0;
        assert!(mirror_only || slots.contains(&slot), "{at}: {slot:?} changed but is not previewed: {p:?}");
    }
    let ins = t.op.map(|op| crate::isa::Instr { op, word: t.word });
    if let Some(a) = p.mem
        && (!Devices::contains(a.addr) || (a.store && a.addr & !3 == TRANSMITTER_DATA))
    {
        // A load leaves memory alone, so it still holds what was read; a
        // store left its value there (unless it is an `sc` that failed). The
        // transmitter data register keeps the last value written to it.
        let failed_sc = t.op == Some(Op::Sc) && ins.is_some_and(|i| m.cpu.reg(i.rt()) == 0);
        if !failed_sc {
            assert_eq!(peek(m, a.addr, a.size), a.value, "{at}: memory value");
        }
    }
    // A load's value is what the step put into its destination (device
    // registers included, whose reads may change them).
    if let (Some(a), Some(ins)) = (p.mem, ins)
        && !a.store
    {
        let (rt, ft) = (ins.rt(), ins.ft());
        let loaded = match ins.op {
            Op::Lw | Op::Ll | Op::Lb | Op::Lbu | Op::Lh | Op::Lhu if rt != 0 => Some(u64::from(m.cpu.reg(rt))),
            Op::Lwc1 => Some(u64::from(m.cpu.fpr[ft])),
            Op::Ldc1 => Some(u64::from(m.cpu.fpr[ft]) | u64::from(m.cpu.fpr[(ft + 1) & 31]) << 32),
            _ => None, // lwl / lwr merge the word into the register
        };
        if let Some(loaded) = loaded {
            let mask = if a.size == 8 { u64::MAX } else { (1u64 << (8 * a.size)) - 1 };
            assert_eq!(loaded & mask, a.value, "{at}: loaded value");
        }
    }
}

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// Load `src` into a machine with `config`.
fn load(src: &str, config: MachineConfig) -> Machine {
    let opts = AsmOptions { delay_slots: config.delay_slots, base_dir: Some(examples_dir()), ..AsmOptions::default() };
    let program = assemble(src, &opts).unwrap_or_else(|d| panic!("assembly failed: {d:#?}"));
    let mut m = Machine::new(config);
    m.load(Arc::new(program));
    m
}

fn machine(src: &str) -> Machine {
    load(src, MachineConfig::default())
}

/// Step until the PC is at `label` (preview-checking every step on the way).
fn run_to(m: &mut Machine, label: &str) {
    let addr = m.program.as_ref().and_then(|p| p.symbol(label)).unwrap_or_else(|| panic!("no label {label}")).addr;
    for _ in 0..10_000 {
        if m.cpu.pc == addr {
            return;
        }
        check_step(m);
    }
    panic!("never reached {label}");
}

/// Preview the instruction at `label`, then step it (checking the preview).
fn preview_at(m: &mut Machine, label: &str) -> Preview {
    run_to(m, label);
    check_step(m).0.expect("a preview")
}

/// Answer whatever the machine waits for, the way a patient user would.
fn answer(m: &mut Machine, request: &IoRequest) {
    match request {
        r if r.is_console() => m.push_input("42\n"),
        IoRequest::Confirm { .. } => m.respond_dialog(DialogResponse::Confirm(ConfirmChoice::No)),
        IoRequest::InputInt { .. }
        | IoRequest::InputFloat { .. }
        | IoRequest::InputDouble { .. }
        | IoRequest::InputString { .. } => m.respond_dialog(DialogResponse::Input(Some("42".into()))),
        _ => m.respond_dialog(DialogResponse::Ack),
    }
}

/// What the property test saw, so it can check that it covered every path.
#[derive(Debug, Default)]
struct Coverage {
    steps: u64,
    loads: u64,
    stores: u64,
    device_loads: u64,
    device_stores: u64,
    branches_taken: u64,
    branches_not_taken: u64,
    exceptions: u64,
    interrupts: u64,
    syscalls: u64,
    waits: u64,
    fpu_writes: u64,
    halts_without_executing: u64,
}

/// Run one example for at most `cap` steps, checking every step.
fn run_example(name: &str, delay_slots: bool, cap: u64, seen: &mut Coverage) {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let work = std::env::temp_dir().join(format!("mips-core-preview-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).expect("temp dir");

    let src = std::fs::read_to_string(examples_dir().join(format!("{name}.asm"))).expect("example source");
    let config = MachineConfig {
        delay_slots,
        random_seed: Some(1),
        working_dir: Some(work.clone()),
        ..MachineConfig::default()
    };
    let mut m = load(&src, config);
    // Type a key every 23 steps, so keys reach the receiver (on a step's
    // device tick) at every point of the programs' polling loops and
    // interrupt handling. A line is never empty, so the keyboard examples
    // keep running.
    let mut keys = b"MIPS!\n".iter().copied().cycle();
    let mut steps = 0;
    while steps < cap {
        if let Status::WaitingForInput(request) = m.status.clone() {
            let p = preview(&mut m).unwrap_or_else(|| panic!("{name}: no preview while waiting"));
            assert_eq!(p.syscall, Some(m.cpu.reg(V0)), "{name}: waiting on a syscall");
            seen.waits += 1;
            answer(&mut m, &request);
            continue;
        }
        if m.is_halted() {
            assert_eq!(preview(&mut m), None, "{name}: halted");
            break;
        }
        let (p, outcome) = check_step(&mut m);
        steps += 1;
        if steps % 23 == 1 {
            m.mem.devices.push_key(keys.next().unwrap_or(b'\n'));
        }
        let Some(p) = p else {
            seen.halts_without_executing += 1;
            continue;
        };
        match (p.mem, p.exception) {
            (Some(MemPreview { addr, store, .. }), None) => match (store, Devices::contains(addr)) {
                (false, false) => seen.loads += 1,
                (true, false) => seen.stores += 1,
                (false, true) => seen.device_loads += 1,
                (true, true) => seen.device_stores += 1,
            },
            (_, Some(ExceptionCause::Interrupt)) => seen.interrupts += 1,
            (_, Some(_)) => seen.exceptions += 1,
            _ => {}
        }
        match p.taken {
            Some(true) => seen.branches_taken += 1,
            Some(false) => seen.branches_not_taken += 1,
            None => {}
        }
        seen.syscalls += u64::from(p.syscall.is_some());
        seen.fpu_writes += u64::from(p.writes.iter().any(|(s, _)| matches!(s, RegSlot::Fpr(_) | RegSlot::Fcc(_))));
        if outcome == StepOutcome::NotRunnable {
            break;
        }
    }
    seen.steps += steps;
    let _ = std::fs::remove_dir_all(&work);
}

// ------------------------------------------------------------------ property test

/// Before every step of every example program (both delay-slot modes, a few
/// thousand steps each, answering every input request), the preview equals
/// the effect of the step: register writes, memory access, branch outcome,
/// next PC and exception; and previewing changes nothing observable.
#[test]
fn previews_match_every_step_of_the_examples() {
    let mut names: Vec<String> = std::fs::read_dir(examples_dir())
        .expect("examples directory")
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().to_string_lossy().strip_suffix(".asm").map(str::to_string))
        .collect();
    names.sort();
    assert!(names.len() >= 20, "found only {names:?}");
    let mut seen = Coverage::default();
    for name in &names {
        for delay_slots in [false, true] {
            run_example(name, delay_slots, 20_000, &mut seen);
        }
    }
    println!("{seen:?}");
    // The examples exercise every kind of preview.
    let c = &seen;
    let counts = [
        c.loads,
        c.stores,
        c.device_loads,
        c.device_stores,
        c.branches_taken,
        c.branches_not_taken,
        c.exceptions,
        c.interrupts,
        c.syscalls,
        c.waits,
        c.fpu_writes,
        c.halts_without_executing,
    ];
    assert!(counts.iter().all(|&n| n > 0), "a kind of step was never previewed: {seen:?}");
    assert!(c.steps > 30_000, "{seen:?}");
}

// ------------------------------------------------------------------ targeted tests

#[test]
fn nothing_to_preview_without_a_runnable_instruction() {
    let mut idle = Machine::new(MachineConfig::default());
    assert_eq!(preview(&mut idle), None, "no program");

    // Dropping off the end of the program.
    let mut m = machine("main: nop");
    let (p, _) = check_step(&mut m);
    assert!(p.is_some());
    let (p, outcome) = check_step(&mut m);
    assert_eq!((p, outcome), (None, StepOutcome::Halted));
    assert_eq!(preview(&mut m), None, "halted");

    // Exit: the syscall is previewed, then nothing.
    let mut m = machine("main: li $v0, 10\n syscall");
    check_step(&mut m);
    let (p, _) = check_step(&mut m);
    let p = p.expect("syscall preview");
    assert_eq!((p.syscall, p.exception, p.next_pc), (Some(10), None, TEXT_BASE + 8));
    assert_eq!(preview(&mut m), None);
}

#[test]
fn register_writes_and_overflow() {
    let mut m = machine(
        "main: li $t0, 0x7fffffff
               li $t1, 1
        sum:   addu $t2, $t0, $t1
        same:  move $t1, $t1
        ovf:   add $t2, $t0, $t1",
    );
    let p = preview_at(&mut m, "sum");
    assert_eq!(p.writes, vec![(RegSlot::Gpr(T2 as u8), 0x8000_0000)]);
    assert_eq!((p.mem, p.taken, p.exception, p.syscall), (None, None, None, None));
    assert_eq!(p.next_pc, m.cpu.pc);

    let p = preview_at(&mut m, "same");
    assert_eq!(p.writes, vec![(RegSlot::Gpr(T1 as u8), 1)], "an unchanged destination is still listed");

    let t2 = m.cpu.reg(T2);
    let p = preview_at(&mut m, "ovf");
    assert_eq!(p.exception, Some(ExceptionCause::Overflow));
    assert!(p.writes.is_empty());
    assert_eq!(p.next_pc, m.cpu.pc, "no handler: the machine halts at the add");
    assert_eq!(m.cpu.reg(T2), t2);
    assert!(m.is_halted());
}

#[test]
fn loads_and_stores_compute_their_effect_without_writing() {
    let mut m = machine(
        ".data
        w:  .word 0x11223344, 0
        .text
        main: la $t0, w
              li $t1, 0xaabbccdd
        sw:   sw $t1, 4($t0)
        sb:   sb $t1, 1($t0)
        lb:   lb $t2, 1($t0)
        swl:  swl $t1, 2($t0)",
    );
    let generation = m.mem.generation();
    run_to(&mut m, "sw");
    let p = preview(&mut m).expect("preview");
    assert_eq!(p.mem, Some(MemPreview { addr: DATA_BASE + 4, size: 4, store: true, value: 0xaabb_ccdd }));
    assert!(p.writes.is_empty());
    assert_eq!(m.mem.peek_u32(DATA_BASE + 4), 0, "the store has not happened");
    assert_eq!(m.mem.generation(), generation, "memory was not written");
    check_step(&mut m);

    let p = preview_at(&mut m, "sb");
    assert_eq!(p.mem, Some(MemPreview { addr: DATA_BASE + 1, size: 1, store: true, value: 0xdd }));
    let p = preview_at(&mut m, "lb");
    assert_eq!(p.mem, Some(MemPreview { addr: DATA_BASE + 1, size: 1, store: false, value: 0xdd }));
    assert_eq!(p.writes, vec![(RegSlot::Gpr(T2 as u8), 0xffff_ffdd)], "sign-extended");
    // swl at offset 2 stores the top three bytes of $t1 into bytes 0..=2.
    let p = preview_at(&mut m, "swl");
    assert_eq!(p.mem, Some(MemPreview { addr: DATA_BASE, size: 4, store: true, value: 0x11aa_bbcc }));
    assert_eq!(m.mem.peek_u32(DATA_BASE), 0x11aa_bbcc);
}

#[test]
fn misaligned_and_forbidden_accesses_are_address_errors() {
    for (code, cause, addr, size, store) in [
        ("lw $t1, 2($t0)", ExceptionCause::AddressLoad, DATA_BASE + 2, 4, false),
        ("sw $t1, 1($t0)", ExceptionCause::AddressStore, DATA_BASE + 1, 4, true),
        ("lh $t1, 1($t0)", ExceptionCause::AddressLoad, DATA_BASE + 1, 2, false),
        ("sb $t1, 0x10($zero)", ExceptionCause::AddressStore, 0x10, 1, true),
    ] {
        let src = format!(".data\nw: .word 1, 2\n.text\nmain: la $t0, w\nli $t1, 7\nbad: {code}");
        let mut m = machine(&src);
        run_to(&mut m, "bad");
        let pc = m.cpu.pc;
        let p = check_step(&mut m).0.expect("preview");
        assert_eq!(p.exception, Some(cause), "{code}");
        assert_eq!(p.mem, Some(MemPreview { addr, size, store, value: 0 }), "{code}");
        assert_eq!((p.next_pc, p.writes.len()), (pc, 0), "{code}");
    }

    // A store into .text without self-modifying code.
    let mut m = machine("main: la $t0, main\nbad: sb $t0, 0($t0)");
    let p = preview_at(&mut m, "bad");
    assert_eq!(p.exception, Some(ExceptionCause::AddressStore));
    assert_eq!(p.mem.map(|a| (a.addr, a.size, a.store)), Some((TEXT_BASE, 1, true)));

    // With a handler, an exception continues there.
    let mut m = machine(
        ".text
        main: li $t0, 3
        bad:  lw $t1, 0($t0)
              li $v0, 10
              syscall
        .ktext 0x80000180
              mfc0 $k0, $14
              addiu $k0, $k0, 4
              mtc0 $k0, $14
              eret",
    );
    let p = preview_at(&mut m, "bad");
    assert_eq!((p.exception, p.next_pc), (Some(ExceptionCause::AddressLoad), EXCEPTION_HANDLER));
    assert_eq!(m.cpu.pc, EXCEPTION_HANDLER);
}

#[test]
fn branches_say_whether_they_are_taken() {
    let mut m = machine(
        "main: li $t0, 1
        no:   beq $t0, $zero, out
        yes:  bne $t0, $zero, out
              nop
        out:  nop",
    );
    let out = m.program.as_ref().unwrap().symbol("out").unwrap().addr;
    let p = preview_at(&mut m, "no");
    assert_eq!((p.taken, p.next_pc), (Some(false), m.cpu.pc));
    let p = preview_at(&mut m, "yes");
    assert_eq!((p.taken, p.next_pc), (Some(true), out));
    assert!(p.writes.is_empty());
}

#[test]
fn jal_with_delay_slots_runs_the_delay_slot_next() {
    let config = MachineConfig { delay_slots: true, ..MachineConfig::default() };
    let mut m = load(
        "main: nop
        call: jal f
              li $t0, 5
              li $v0, 10
              syscall
        f:    jr $ra
              nop",
        config,
    );
    let call = m.program.as_ref().unwrap().symbol("call").unwrap().addr;
    let p = preview_at(&mut m, "call");
    assert_eq!(p.writes, vec![(RegSlot::Gpr(RA as u8), call + 8)], "the return address skips the delay slot");
    assert_eq!((p.taken, p.next_pc), (None, call + 4), "the delay slot runs next");
    let p = check_step(&mut m).0.expect("delay slot preview");
    assert_eq!(p.writes, vec![(RegSlot::Gpr(T0 as u8), 5)]);
    assert_eq!(p.next_pc, m.program.as_ref().unwrap().symbol("f").unwrap().addr);
    // jr $ra: the delay slot, then back after the call's delay slot.
    let p = check_step(&mut m).0.expect("jr preview");
    assert_eq!(p.next_pc, m.cpu.pc);
    check_step(&mut m);
    assert_eq!(m.cpu.pc, call + 8);
}

#[test]
fn mtc0_and_eret_write_coprocessor_0() {
    let mut m = machine(
        ".text
        main: li $t0, 0x00400010
        epc:  mtc0 $t0, $14
              li $t1, 0x0000ff13
        st:   mtc0 $t1, $12
        back: eret
              nop
              nop",
    );
    let p = preview_at(&mut m, "epc");
    assert_eq!(p.writes, vec![(RegSlot::Cp0(CP0_EPC as u8), 0x0040_0010)]);
    let p = preview_at(&mut m, "st");
    assert_eq!(p.writes, vec![(RegSlot::Cp0(CP0_STATUS as u8), 0xff13)]);
    let p = preview_at(&mut m, "back");
    assert_eq!(p.writes, vec![(RegSlot::Cp0(CP0_STATUS as u8), 0xff11)], "eret clears EXL");
    assert_eq!((p.next_pc, p.taken), (0x0040_0010, None));
    assert_eq!(m.cpu.pc, 0x0040_0010);
}

#[test]
fn div_writes_hi_and_lo_but_not_when_dividing_by_zero() {
    let mut m = machine(
        "main: li $t0, 17
              li $t1, 5
        d:    div $t0, $t1
        z:    div $t0, $zero
        mf:   mflo $t2",
    );
    let p = preview_at(&mut m, "d");
    assert_eq!(p.writes, vec![(RegSlot::Hi, 2), (RegSlot::Lo, 3)]);
    let p = preview_at(&mut m, "z");
    assert!(p.writes.is_empty(), "HI and LO stay as they are: {p:?}");
    assert_eq!(p.exception, None);
    let p = preview_at(&mut m, "mf");
    assert_eq!(p.writes, vec![(RegSlot::Gpr(T2 as u8), 3)]);
}

#[test]
fn conditional_moves_write_only_when_their_condition_holds() {
    let mut m = machine(
        "main: li $t0, 7
              li $t1, 1
        n1:   movn $t2, $t0, $t1
        n0:   movn $t2, $zero, $zero
        z1:   movz $t2, $t1, $zero
        z0:   movz $t2, $t0, $t1
              c.eq.s $f0, $f0
        t1:   movt $t2, $t0
        f0:   movf $t2, $t1",
    );
    for (label, writes) in [
        ("n1", vec![(RegSlot::Gpr(T2 as u8), 7)]),
        ("n0", vec![]),
        ("z1", vec![(RegSlot::Gpr(T2 as u8), 1)]),
        ("z0", vec![]),
        ("t1", vec![(RegSlot::Gpr(T2 as u8), 7)]),
        ("f0", vec![]),
    ] {
        assert_eq!(preview_at(&mut m, label).writes, writes, "{label}");
    }
}

#[test]
fn fpu_loads_and_stores() {
    let mut m = machine(
        ".data
        .align 3
        d:  .double 2.5
        f:  .float 1.5
        out: .word 0
        .text
        main: la $t0, d
        ld:   ldc1 $f2, 0($t0)
        lw:   lwc1 $f4, 8($t0)
        sw:   swc1 $f4, 12($t0)
        mv:   movn.s $f6, $f4, $zero",
    );
    let bits = 2.5f64.to_bits();
    let p = preview_at(&mut m, "ld");
    assert_eq!(p.mem, Some(MemPreview { addr: DATA_BASE, size: 8, store: false, value: bits }));
    assert_eq!(p.writes, vec![(RegSlot::Fpr(2), bits as u32), (RegSlot::Fpr(3), (bits >> 32) as u32)]);
    let p = preview_at(&mut m, "lw");
    assert_eq!(p.writes, vec![(RegSlot::Fpr(4), 1.5f32.to_bits())]);
    let p = preview_at(&mut m, "sw");
    assert_eq!(p.mem, Some(MemPreview { addr: DATA_BASE + 12, size: 4, store: true, value: 1.5f32.to_bits().into() }));
    let p = preview_at(&mut m, "mv");
    assert!(p.writes.is_empty(), "a conditional move whose condition is false writes nothing: {p:?}");
}

#[test]
fn syscalls_name_the_service_without_running_it() {
    let mut m = machine(
        ".data
        msg: .asciiz \"hi\"
        .text
        main: li $v0, 4
              la $a0, msg
        p:    syscall
              li $v0, 5
        r:    syscall
              li $v0, 99
        bad:  syscall",
    );
    run_to(&mut m, "p");
    let p = preview(&mut m).expect("preview");
    assert_eq!(p, Preview { syscall: Some(4), next_pc: m.cpu.pc + 4, ..Preview::exception_free() });
    assert_eq!(m.console.text(), "", "nothing printed by the preview");
    check_step(&mut m);
    assert_eq!(m.console.text(), "hi");

    // A read that waits: the preview is the same before and while waiting.
    run_to(&mut m, "r");
    let p = check_step(&mut m).0.expect("preview");
    assert_eq!(p.syscall, Some(5));
    assert!(matches!(m.status, Status::WaitingForInput(IoRequest::ReadInt)));
    assert_eq!(preview(&mut m), Some(p));
    m.push_input("7\n");
    check_step(&mut m);
    assert_eq!(m.cpu.reg(V0), 7);

    // An unknown service halts at the syscall.
    let p = preview_at(&mut m, "bad");
    assert_eq!((p.syscall, p.exception, p.next_pc), (Some(99), Some(ExceptionCause::Syscall), m.cpu.pc));
    assert!(m.is_halted());
}

#[test]
fn device_registers_are_read_and_written_on_copies() {
    let mut m = machine(
        ".text
        main: lui $s0, 0xffff
        ctl:  lw $t0, 0($s0)
        key:  lw $t1, 4($s0)
        tx:   li $t2, 0x41
        put:  sw $t2, 12($s0)
              nop",
    );
    run_to(&mut m, "ctl");
    // The key reaches the receiver on the next step's tick, which the
    // preview of the load at `ctl` already takes into account.
    m.mem.devices.push_key(b'k');
    assert!(!m.mem.devices.receiver_ready());
    let p = check_step(&mut m).0.expect("preview");
    assert_eq!(p.mem, Some(MemPreview { addr: RECEIVER_CONTROL, size: 4, store: false, value: 1 }));
    assert_eq!(p.writes, vec![(RegSlot::Gpr(T0 as u8), 1)]);

    run_to(&mut m, "key");
    let p = preview(&mut m).expect("preview");
    assert_eq!(p.mem, Some(MemPreview { addr: RECEIVER_DATA, size: 4, store: false, value: u64::from(b'k') }));
    assert!(m.mem.devices.receiver_ready(), "previewing the read did not consume the key");
    check_step(&mut m);
    assert!(!m.mem.devices.receiver_ready(), "the step did");

    run_to(&mut m, "put");
    let p = preview(&mut m).expect("preview");
    assert_eq!(p.mem, Some(MemPreview { addr: TRANSMITTER_DATA, size: 4, store: true, value: 0x41 }));
    assert_eq!(m.mem.devices.display_text(), "", "previewing the store printed nothing");
    assert!(m.mem.devices.transmitter_ready());
    check_step(&mut m);
    assert_eq!(m.mem.devices.display_text(), "A");
}

#[test]
fn a_pending_interrupt_is_previewed_instead_of_the_instruction() {
    let mut m = machine(
        ".text
        main: lui $s0, 0xffff
              li $t0, 2
              sw $t0, 0($s0)      # keyboard interrupts on
        spin: addiu $t1, $t1, 1
              j spin
        .ktext 0x80000180
              lw $k0, 4($s0)
              eret",
    );
    run_to(&mut m, "spin");
    m.mem.devices.push_key(b'x');
    let spin = m.cpu.pc;
    let p = check_step(&mut m).0.expect("preview");
    assert_eq!((p.exception, p.next_pc), (Some(ExceptionCause::Interrupt), EXCEPTION_HANDLER));
    assert!(p.writes.is_empty());
    assert_eq!(m.cpu.cp0[CP0_EPC], spin);
    let p = check_step(&mut m).0.expect("handler preview");
    assert_eq!(p.writes, vec![(RegSlot::Gpr(K0 as u8), u32::from(b'x'))]);
    let p = check_step(&mut m).0.expect("eret preview");
    assert_eq!(p.next_pc, spin);
}

#[test]
fn reserved_instructions_and_bad_fetches() {
    let mut m = machine(".text\nmain: .word 0xfc000000\nnop");
    let p = check_step(&mut m).0.expect("preview");
    assert_eq!((p.exception, p.next_pc), (Some(ExceptionCause::ReservedInstruction), TEXT_BASE));

    // A jump to a misaligned address faults on the next fetch.
    let mut m = machine("main: li $t0, 0x00400002\n jr $t0");
    for _ in 0..3 {
        check_step(&mut m); // lui, ori, jr
    }
    let pc = m.cpu.pc;
    assert_eq!(pc, 0x0040_0002);
    let (p, outcome) = check_step(&mut m);
    assert_eq!(outcome, StepOutcome::Halted);
    assert_eq!(
        (p.as_ref().and_then(|p| p.exception), p.map(|p| p.next_pc)),
        (Some(ExceptionCause::AddressLoad), Some(pc))
    );
}

#[test]
fn preview_never_changes_the_machine() {
    // `preview` checks status, statistics, console, input, devices, memory
    // generation and pages, history, trace, events and syscall state; here
    // across a program that prints, stores, reads a device, allocates and
    // sleeps, with the history off as well as on.
    let src = ".data
        buf: .space 8
        .text
        main: li $v0, 9
              li $a0, 16
              syscall
              sw $v0, buf
              lui $s0, 0xffff
              li $t0, 0x42
              sw $t0, 12($s0)
              lw $t1, 8($s0)
              li $v0, 32
              li $a0, 1
              syscall
              li $v0, 1
              li $a0, 7
              syscall
              li $v0, 10
              syscall";
    for history_limit in [0, 100] {
        let mut m = load(src, MachineConfig { history_limit, ..MachineConfig::default() });
        while !m.is_halted() {
            check_step(&mut m);
        }
        assert_eq!(m.console.text(), "7");
        assert_eq!(m.mem.devices.display_text(), "B");
    }
}

/// Instructions the examples rarely or never use (partial-word loads and
/// stores, ll/sc, HI/LO arithmetic, bit-field ops, linking branches, traps,
/// `break`, overflow, a store into `.text`, a software interrupt, FPU moves
/// and conversions), each step previewed and compared with the step, with
/// delay slots off and on and with self-modifying code on. The handler skips
/// every faulting instruction and clears the software interrupt.
#[test]
fn rarely_used_instructions_match_their_steps() {
    let src = ".data
        .align 3
        dbl: .double 1.5, -2.25
        w:   .word 0x11223344, 0x55667788, 0, 0
        .text
        main: la $s0, w
              li $t0, 0xaabbccdd
              lwl $t1, 1($s0)
              lwr $t1, 5($s0)
              lwr $t2, 4($s0)
              swl $t0, 9($s0)
              swr $t0, 14($s0)
              sh $t0, 2($s0)
              lh $t3, 2($s0)
              lhu $t4, 2($s0)
              lbu $t5, 3($s0)
              lb $t6, 3($s0)
              ll $t7, 0($s0)
              sc $t0, 0($s0)
              sc $t0, 0($s0)
              mult $t0, $t1
              multu $t0, $t1
              madd $t0, $t1
              msubu $t0, $t1
              mthi $t0
              mtlo $t1
              mfhi $t2
              clz $t3, $t4
              clo $t3, $t0
              seb $t3, $t0
              seh $t3, $t0
              wsbh $t3, $t0
              ext $t3, $t0, 4, 8
              ins $t3, $t0, 4, 8
              rotr $t3, $t0, 4
              rotrv $t3, $t0, $t1
              srav $t3, $t0, $t1
              nor $t3, $t0, $t1
              sltiu $t3, $t0, -1
              divu $t0, $t1
              li $t9, 1
              bltzal $t9, main
              nop
              bgezal $t9, sub1
              nop
              la $t8, sub2
              jalr $t8
              nop
              teq $t9, $zero
              teq $t9, $t9
              tgei $t9, 0
              break
              li $t0, 0x7fffffff
              addi $t0, $t0, 1
              la $t0, patch
              li $t1, 0x24170022
              sw $t1, 0($t0)
        patch: nop
              la $s1, dbl
              ldc1 $f0, 0($s1)
              ldc1 $f2, 8($s1)
              add.d $f4, $f0, $f2
              c.lt.d $f2, $f0
              bc1t fp
              nop
        fp:   movt.d $f6, $f0
              movf.d $f8, $f0
              movz.d $f10, $f0, $zero
              cvt.s.d $f12, $f4
              cvt.w.d $f14, $f0
              mfc1 $t0, $f14
              mtc1 $t0, $f16
              sqrt.d $f18, $f0
              neg.s $f20, $f12
              sdc1 $f4, 8($s0)
              swc1 $f12, 4($s0)
              lw $t0, 8($s0)
              li $t0, 0x0301
              mtc0 $t0, $12
              li $t0, 0x0100
              mtc0 $t0, $13
              nop
              nop
              li $v0, 10
              syscall
        sub1: jr $ra
              nop
        sub2: jr $ra
              nop
        .ktext 0x80000180
              mfc0 $k0, $13
              andi $k1, $k0, 0x7c
              beq $k1, $zero, irq
              nop
              mfc0 $k0, $14
              addiu $k0, $k0, 4
              mtc0 $k0, $14
              eret
        irq:  mtc0 $zero, $13
              eret";
    for (delay_slots, self_modifying_code) in [(false, false), (true, false), (false, true)] {
        let mut m = load(src, MachineConfig { delay_slots, self_modifying_code, ..MachineConfig::default() });
        let mut exceptions = Vec::new();
        let mut steps = 0;
        while !m.is_halted() {
            let (p, _) = check_step(&mut m);
            exceptions.extend(p.and_then(|p| p.exception));
            steps += 1;
            assert!(steps < 1000, "the program loops");
        }
        assert!(matches!(m.status, Status::Halted(Halt::Exited { .. })), "{:?}", m.status);
        let mut expected = vec![
            ExceptionCause::Trap,
            ExceptionCause::Trap,
            ExceptionCause::Breakpoint,
            ExceptionCause::Overflow,
            ExceptionCause::AddressStore,
            ExceptionCause::Interrupt,
        ];
        if self_modifying_code {
            expected.retain(|&c| c != ExceptionCause::AddressStore);
            assert_eq!(m.cpu.reg(S7), 0x22, "the patched word ran");
        } else {
            assert_eq!(m.cpu.reg(S7), 0, "the store into .text faulted");
        }
        assert_eq!(exceptions, expected, "delay slots {delay_slots}, self-modifying code {self_modifying_code}");
    }
}

impl Preview {
    /// A preview with nothing filled in except `next_pc` = 0 (for struct update syntax).
    fn exception_free() -> Self {
        Self { writes: Vec::new(), mem: None, taken: None, next_pc: 0, exception: None, syscall: None }
    }
}
