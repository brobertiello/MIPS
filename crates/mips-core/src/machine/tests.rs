//! Machine-level tests: fetch rules, control flow and delay slots,
//! exceptions and interrupts, run/breakpoints, undo history, trace, stats,
//! configuration and I/O state transitions.

use super::test_support::reg::*;
use super::test_support::*;
use super::*;
use crate::cpu::exec::SW_INTERRUPT_LATCH;
use crate::io::{ConfirmChoice, MessageKind};
use crate::isa::Op::*;
use crate::layout::DATA_BASE;

fn r(m: &Machine, reg: u32) -> u32 {
    m.cpu.reg(reg as usize)
}

/// Kernel handler that skips the faulting instruction:
/// `mfc0 $k0, $14; addiu $k0, $k0, 4; mtc0 $k0, $14; eret`.
fn skip_handler() -> Vec<u32> {
    code![cop0(Mfc0, K0, 14), ri(Addiu, K0, K0, 4), cop0(Mtc0, K0, 14), eret()]
}

fn halt_error(m: &Machine) -> RuntimeError {
    match &m.status {
        Status::Halted(Halt::Error(e)) => e.clone(),
        other => panic!("expected a runtime error, got {other:?}"),
    }
}

fn step_n(m: &mut Machine, n: usize) {
    for i in 0..n {
        assert_eq!(m.step(), StepOutcome::Executed, "step {i} at 0x{:08x}", m.cpu.pc);
    }
}

// ===================================================================== load / reset / status

#[test]
fn new_machine_is_idle_and_not_runnable() {
    let mut m = Machine::new(MachineConfig::default());
    assert_eq!(m.status, Status::Idle);
    assert_eq!(m.step(), StepOutcome::NotRunnable);
    assert_eq!(m.run(10), RunOutcome::NotRunnable);
    assert!(!m.step_back());
    m.reset();
    assert_eq!(m.status, Status::Idle, "reset is a no-op when idle");
}

#[test]
fn load_initialises_memory_and_registers() {
    let program = ProgramBuilder::new(code![nop(), nop()]).words(DATA_BASE, &[0xCAFE_BABE]).build();
    let m = machine(program);
    assert_eq!(m.status, Status::Ready);
    assert_eq!(m.cpu, CpuState::reset(TEXT_BASE));
    assert_eq!(m.cpu.reg(SP as usize), 0x7fff_effc);
    assert_eq!(m.cpu.reg(28), 0x1000_8000);
    assert_eq!(m.cpu.cp0[12], 0x0000_ff11);
    assert_eq!(m.mem.peek_u32(DATA_BASE), 0xCAFE_BABE);
    assert_eq!(m.mem.peek_u32(TEXT_BASE), 0);
    assert!(m.history.is_empty() && m.trace.is_empty());
    assert_eq!(m.stats, Stats::default());
    assert!(!m.exception_handler_present());
}

#[test]
fn entry_point_honours_start_at_main() {
    let program = || ProgramBuilder::new(code![nop(), nop(), nop()]).label("main", at(2)).build();
    let m = machine(program());
    assert_eq!(m.cpu.pc, at(2));
    let m = machine_with(program(), MachineConfig { start_at_main: false, ..MachineConfig::default() });
    assert_eq!(m.cpu.pc, at(0));
}

#[test]
fn reset_restores_the_loaded_state_and_keeps_breakpoints() {
    let mut m =
        machine(ProgramBuilder::new(code![li(S0, DATA_BASE), ri(Addiu, T0, ZERO, 9), ls(Sw, T0, 0, S0)]).build());
    m.toggle_breakpoint(at(3));
    m.toggle_breakpoint(DATA_BASE); // not an instruction: dropped on reload
    assert_eq!(m.run(100), RunOutcome::Breakpoint(at(3)));
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(m.mem.peek_u32(DATA_BASE), 9);
    m.reset();
    assert_eq!(m.status, Status::Ready);
    assert_eq!(m.cpu, CpuState::reset(TEXT_BASE));
    assert_eq!(m.mem.peek_u32(DATA_BASE), 0);
    assert_eq!(m.stats, Stats::default());
    assert!(m.history.is_empty() && m.trace.is_empty() && m.console.is_empty());
    assert_eq!(m.breakpoints.iter().copied().collect::<Vec<_>>(), vec![at(3)]);
}

/// Allocates heap, draws a random number into `$s0`, opens a file for
/// writing (path in .data), prints to the display, then blocks in read_int.
fn stateful_program(path: &str) -> Program {
    let mut name = path.as_bytes().to_vec();
    name.push(0);
    ProgramBuilder::new(code![
        ri(Addiu, A0, ZERO, 64),
        ri(Addiu, V0, ZERO, 9),
        syscall(), // sbrk 64
        ri(Addiu, A0, ZERO, 3),
        ri(Addiu, V0, ZERO, 41),
        syscall(), // random int from generator 3
        r3(Addu, S0, A0, ZERO),
        li(A0, DATA_BASE),
        ri(Addiu, A1, ZERO, 1),
        ri(Addiu, V0, ZERO, 13),
        syscall(), // open for writing
        li(T0, crate::layout::TRANSMITTER_DATA),
        ri(Addiu, T1, ZERO, b'Z' as i32),
        ls(Sw, T1, 0, T0),
        ri(Addiu, V0, ZERO, 5),
        syscall(), // read_int: blocks
    ])
    .data(DATA_BASE, &name)
    .build()
}

/// Asserts that `m` holds a freshly loaded program with nothing left over
/// from an earlier run.
fn assert_fresh(m: &Machine) {
    assert_eq!(m.status, Status::Ready);
    assert_eq!(m.cpu, CpuState::reset(TEXT_BASE));
    assert_eq!(m.sys, SysState::new(), "fresh heap pointer and no random generators");
    assert!(m.sys.generator_ids().is_empty());
    assert_eq!(m.files.open_count(), 0, "files are closed");
    assert_eq!(m.dialog_response, None);
    assert!(m.input.is_empty(), "typed input is discarded");
    assert_eq!(m.mem.devices, Devices::default(), "devices are reset");
    assert!(m.console.is_empty() && m.history.is_empty() && m.trace.is_empty() && m.last_writes.is_empty());
    assert_eq!(m.stats, Stats::default());
}

#[test]
fn load_and_reset_start_a_fresh_run() {
    let path = std::env::temp_dir().join(format!("mips-core-reset-test-{}.txt", std::process::id()));
    let path_text = path.to_string_lossy().into_owned();
    let seeded = MachineConfig { random_seed: Some(99), ..MachineConfig::default() };
    let mut m = machine_with(stateful_program(&path_text), seeded);
    assert_fresh(&m);
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    let first_random = r(&m, S0);
    assert_ne!(m.sys, SysState::new());
    assert_eq!(m.files.open_count(), 1);
    assert_eq!(m.mem.devices.display_text(), "Z");
    m.mem.devices.push_key(b'q');
    m.input.push("12");
    m.dialog_response = Some(DialogResponse::Ack);

    m.reset();
    assert_fresh(&m);
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    assert_eq!(r(&m, S0), first_random, "the generators are seeded from config.random_seed again");

    // Loading another program starts fresh as well.
    m.dialog_response = Some(DialogResponse::Ack);
    m.input.push("7\n");
    m.load(Arc::new(stateful_program(&path_text)));
    assert_fresh(&m);
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    assert_eq!(r(&m, S0), first_random);

    // Without a seed every run draws new numbers.
    let mut m = machine(stateful_program(&path_text));
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    let unseeded = r(&m, S0);
    m.reset();
    assert_fresh(&m);
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    assert_ne!(r(&m, S0), unseeded, "a reset re-seeds unseeded generators from the clock");
    m.unload();
    assert_eq!(m.files.open_count(), 0);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn unload_returns_to_idle() {
    let mut m = machine(ProgramBuilder::new(code![nop()]).build());
    m.step();
    m.unload();
    assert_eq!(m.status, Status::Idle);
    assert!(m.program.is_none());
    assert_eq!(m.step(), StepOutcome::NotRunnable);
    assert!(!m.can_step_back());
}

// ===================================================================== fetch rules

#[test]
fn dropping_off_the_bottom_halts() {
    let mut m = machine(ProgramBuilder::new(code![nop()]).build());
    assert_eq!(m.step(), StepOutcome::Executed);
    assert_eq!(m.step(), StepOutcome::Halted);
    assert_eq!(m.status, Status::Halted(Halt::DroppedOff { pc: at(1) }));
    assert_eq!(m.drain_events(), vec![MachineEvent::Halted(Halt::DroppedOff { pc: at(1) })]);
    assert_eq!(m.step(), StepOutcome::NotRunnable);
    assert_eq!(m.stats.instructions, 1);
    assert_eq!(m.history.len(), 1, "dropping off is not an instruction and is not recorded");
    assert_eq!(Halt::DroppedOff { pc: at(1) }.to_string(), "program finished running (dropped off bottom)");
}

#[test]
fn empty_program_drops_off_immediately() {
    let mut m = machine(Program::default());
    assert_eq!(m.cpu.pc, TEXT_BASE);
    assert_eq!(m.step(), StepOutcome::Halted);
    assert_eq!(m.status, Status::Halted(Halt::DroppedOff { pc: TEXT_BASE }));
}

#[test]
fn executing_data_is_a_non_instruction_error_even_with_a_handler() {
    for handler in [vec![], skip_handler()] {
        let mut m = machine(ProgramBuilder::new(code![li(T0, DATA_BASE), rs_only(Jr, T0)]).handler(handler).build());
        assert_eq!(m.run(100), RunOutcome::Halted);
        let e = halt_error(&m);
        assert_eq!(e.cause, None);
        assert_eq!(e.pc, DATA_BASE);
        let message = "attempt to execute non-instruction at 0x10010000 \
                       (jumped here from 'jr $t0' at 0x00400008, line 3, with $t0 = 0x10010000)";
        assert_eq!(e.message, message);
        assert_eq!(e.to_string(), format!("Runtime error at 0x10010000: {message}"));
    }
}

#[test]
fn falling_off_the_kernel_handler_is_a_non_instruction_error() {
    let mut m = machine(ProgramBuilder::new(code![brk(0)]).handler(code![nop()]).build());
    assert_eq!(m.run(100), RunOutcome::Halted);
    let e = halt_error(&m);
    assert_eq!(e.pc, EXCEPTION_HANDLER + 4);
    assert_eq!(
        e.message,
        "attempt to execute non-instruction at 0x80000184 \
         (execution ran past the last instruction, at 0x80000180 - end the exception handler with eret)"
    );
}

#[test]
fn undecodable_word_is_a_reserved_instruction() {
    let bad = 0xFC00_0000;
    let mut m = machine(ProgramBuilder::new(code![nop(), bad]).build());
    assert_eq!(m.run(10), RunOutcome::Halted);
    let e = halt_error(&m);
    assert_eq!(e.cause, Some(ExceptionCause::ReservedInstruction));
    assert_eq!(e.pc, at(1));
    assert!(e.message.contains("0xfc000000"), "{}", e.message);

    let mut m = machine(ProgramBuilder::new(code![nop(), bad, nop()]).handler(skip_handler()).build());
    m.step();
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::ReservedInstruction));
    let t = *m.trace.last().unwrap();
    assert_eq!((t.pc, t.word, t.op, t.exception), (at(1), bad, None, Some(ExceptionCause::ReservedInstruction)));
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(m.status, Status::Halted(Halt::DroppedOff { pc: at(3) }));
}

#[test]
fn misaligned_jump_target_faults_on_fetch() {
    let target = at(4) + 2;
    let mut m = machine(ProgramBuilder::new(code![li(T0, target), rs_only(Jr, T0), nop(), nop()]).build());
    assert_eq!(m.run(100), RunOutcome::Halted);
    let e = halt_error(&m);
    assert_eq!((e.cause, e.pc, e.bad_addr), (Some(ExceptionCause::AddressLoad), target, Some(target)));
    assert!(e.message.contains("not aligned"), "{}", e.message);
    assert_eq!(m.stats.instructions, 3, "the failed fetch is not an instruction");

    // With a handler the AdEL is vectored (and not traced: nothing executed).
    let mut m = machine(ProgramBuilder::new(code![li(T0, target), rs_only(Jr, T0)]).handler(skip_handler()).build());
    step_n(&mut m, 3);
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::AddressLoad));
    assert_eq!(m.cpu.pc, EXCEPTION_HANDLER);
    assert_eq!(m.cpu.cp0[8], target, "BadVAddr");
    assert_eq!(m.cpu.cp0[14], target, "EPC");
    assert_eq!(m.trace.len(), 3);
    assert_eq!(m.stats.exceptions, 1);
    assert_eq!(m.stats.instructions, 3);
}

#[test]
fn jump_below_text_is_out_of_range() {
    let mut m = machine(ProgramBuilder::new(code![rs_only(Jr, ZERO)]).build());
    assert_eq!(m.run(10), RunOutcome::Halted);
    let e = halt_error(&m);
    assert_eq!((e.cause, e.bad_addr), (Some(ExceptionCause::AddressLoad), Some(0)));
    assert!(e.message.contains("out of range"), "{}", e.message);
}

// ===================================================================== branches and jumps

#[test]
fn branches_without_delay_slots() {
    let m = run_words(code![
        li(T0, 1),
        br2(Beq, T0, T0, 1),    // 2: taken → 4
        ri(Addiu, S0, ZERO, 1), // 3: skipped
        br2(Bne, T0, T0, 1),    // 4: not taken
        ri(Addiu, S1, ZERO, 1), // 5: executed
        br1(Blez, ZERO, 1),     // 6: taken (0 <= 0)
        ri(Addiu, S2, ZERO, 1), // 7: skipped
        br1(Bgtz, ZERO, 1),     // 8: not taken
        ri(Addiu, T1, ZERO, 1), // 9: executed
        li(T2, 0xFFFF_FFFF),    // 10-11
        br1(Bltz, T2, 1),       // 12: taken
        ri(Addiu, T3, ZERO, 1), // 13: skipped
        br1(Bgez, T2, 1),       // 14: not taken
        ri(Addiu, T4, ZERO, 1), // 15: executed
    ]);
    assert_eq!((r(&m, S0), r(&m, S1), r(&m, S2)), (0, 1, 0));
    assert_eq!((r(&m, T1), r(&m, T3), r(&m, T4)), (1, 0, 1));
    assert_eq!((m.stats.branches, m.stats.branches_taken), (6, 3));
}

#[test]
fn backward_branch_loop() {
    // t0 counts down from 5; s0 accumulates.
    let m = run_words(code![
        ri(Addiu, T0, ZERO, 5),
        ri(Addiu, S0, S0, 2), // 1: loop
        ri(Addiu, T0, T0, -1),
        br2(Bne, T0, ZERO, -3),
    ]);
    assert_eq!(r(&m, S0), 10);
    assert_eq!(m.stats.branches_taken, 4);
}

#[test]
fn jumps_and_links_without_delay_slots() {
    let m = run_words(code![
        jump(Jal, at(3)),       // 0: → 3, $ra = at(1)
        ri(Addiu, S0, ZERO, 1), // 1: executed after the return
        jump(J, at(6)),         // 2: → 6
        ri(Addiu, S1, ZERO, 1), // 3: function body
        r3(Addu, S2, RA, ZERO), // 4: s2 = $ra
        rs_only(Jr, RA),        // 5: return to 1
        li(T0, at(10)),         // 6-7
        rd_rs(Jalr, T1, T0),    // 8: → 10, t1 = at(9)
        ri(Addiu, T2, ZERO, 1), // 9: skipped
        nop(),                  // 10
    ]);
    assert_eq!((r(&m, S0), r(&m, S1), r(&m, S2)), (1, 1, at(1)));
    assert_eq!(r(&m, T1), at(9));
    assert_eq!(r(&m, T2), 0);
    assert_eq!(m.stats.jumps, 4);
}

#[test]
fn linking_branches_link_even_when_not_taken() {
    let m = run_words(code![
        li(T0, 1),
        br1(Bltzal, T0, 1), // 2: not taken, $ra = at(3)
        r3(Addu, S0, RA, ZERO),
        br1(Bgezal, T0, 1), // 4: taken, $ra = at(5)
        nop(),
        r3(Addu, S1, RA, ZERO),
    ]);
    assert_eq!(r(&m, S0), at(3));
    assert_eq!(r(&m, S1), at(5));
}

// ===================================================================== delay slots

fn delay_program() -> Vec<u32> {
    code![
        li(T0, 1),
        br2(Beq, T0, T0, 2),    // 2: taken → 5
        ri(Addiu, T1, ZERO, 7), // 3: delay slot
        ri(Addiu, T2, ZERO, 9), // 4: skipped
        ri(Addiu, T3, ZERO, 3), // 5
    ]
}

#[test]
fn taken_branch_skips_its_successor_without_delay_slots() {
    let m = run_words(delay_program());
    assert_eq!((r(&m, T1), r(&m, T2), r(&m, T3)), (0, 0, 3));
}

#[test]
fn taken_branch_executes_its_delay_slot() {
    let mut m = machine_with(ProgramBuilder::new(delay_program()).build(), delay_slot_config());
    assert!(m.delay_slots_active());
    step_n(&mut m, 3);
    assert_eq!((m.cpu.pc, m.cpu.npc, m.cpu.in_delay_slot), (at(3), at(5), true));
    step_n(&mut m, 1);
    assert_eq!((m.cpu.pc, m.cpu.npc, m.cpu.in_delay_slot), (at(5), at(6), false));
    let t = *m.trace.last().unwrap();
    assert!(t.in_delay_slot && t.pc == at(3) && t.next_pc == at(5));
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!((r(&m, T1), r(&m, T2), r(&m, T3)), (7, 0, 3));
}

#[test]
fn not_taken_branch_still_marks_the_delay_slot() {
    let mut m =
        machine_with(ProgramBuilder::new(code![br2(Bne, ZERO, ZERO, 5), nop(), nop()]).build(), delay_slot_config());
    step_n(&mut m, 1);
    assert_eq!((m.cpu.pc, m.cpu.npc, m.cpu.in_delay_slot), (at(1), at(2), true));
    step_n(&mut m, 1);
    assert!(!m.cpu.in_delay_slot);
}

#[test]
fn link_addresses_with_delay_slots() {
    let m = run_with_delay_slots(code![
        jump(Jal, at(4)),       // 0: $ra = at(2)
        ri(Addiu, S0, ZERO, 1), // 1: delay slot (runs)
        ri(Addiu, S1, ZERO, 1), // 2: return point
        jump(J, at(8)),         // 3
        nop(),                  // 4: function entry (also the delay slot of `j` at 3)
        r3(Addu, S2, RA, ZERO), // 5
        rs_only(Jr, RA),        // 6: → at(2)
        nop(),                  // 7: delay slot of jr
        nop(),                  // 8
    ]);
    assert_eq!(r(&m, S2), at(2), "jal links PC+8 with delay slots");
    assert_eq!((r(&m, S0), r(&m, S1)), (1, 1));
}

fn run_with_delay_slots(words: Vec<u32>) -> Machine {
    let mut m = machine_with(ProgramBuilder::new(words).build(), delay_slot_config());
    assert_eq!(m.run(10_000), RunOutcome::Halted);
    assert!(matches!(m.status, Status::Halted(Halt::DroppedOff { .. })), "{:?}", m.status);
    m
}

#[test]
fn delay_slot_setting_applies_on_reset() {
    let mut m = machine(ProgramBuilder::new(delay_program()).build());
    m.set_config(delay_slot_config());
    assert!(!m.delay_slots_active(), "takes effect on the next load/reset");
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(r(&m, T1), 0);
    m.reset();
    assert!(m.delay_slots_active());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(r(&m, T1), 7);
}

// ===================================================================== exceptions

#[test]
fn exception_vectors_to_handler_and_eret_returns() {
    let mut m = machine(
        ProgramBuilder::new(code![
            li(T0, 0x7FFF_FFFF),
            r3(Add, T1, T0, T0),    // 2: overflow
            ri(Addiu, S0, ZERO, 1), // 3: runs after the handler skips the add
        ])
        .handler(skip_handler())
        .build(),
    );
    assert!(m.exception_handler_present());
    step_n(&mut m, 2);
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::Overflow));
    assert_eq!(m.cpu.pc, EXCEPTION_HANDLER);
    assert_eq!(m.cpu.cp0[14], at(2), "EPC = faulting instruction");
    assert_eq!((m.cpu.cp0[13] >> 2) & 31, 12, "Cause.ExcCode = Ov");
    assert_eq!(m.cpu.cp0[13] & cause::BD, 0);
    assert_ne!(m.cpu.cp0[12] & status::EXL, 0, "Status.EXL set");
    assert_eq!(r(&m, T1), 0, "destination not written");
    match m.drain_events().as_slice() {
        [MachineEvent::ExceptionVectored { cause, pc, message }] => {
            assert_eq!((*cause, *pc), (ExceptionCause::Overflow, at(2)));
            assert!(message.starts_with("arithmetic overflow"));
        }
        other => panic!("unexpected events {other:?}"),
    }
    step_n(&mut m, 3);
    assert_eq!(m.step(), StepOutcome::Executed, "eret");
    assert_eq!(m.cpu.pc, at(3));
    assert_eq!(m.cpu.cp0[12] & status::EXL, 0, "eret clears EXL");
    let t = *m.trace.last().unwrap();
    assert_eq!((t.op, t.taken, t.next_pc), (Some(Eret), true, at(3)));
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(r(&m, S0), 1);
    assert_eq!(m.stats.exceptions, 1);
}

#[test]
fn address_errors_set_badvaddr_and_cause() {
    let mut m = machine(
        ProgramBuilder::new(code![li(S0, DATA_BASE + 2), ls(Lw, T0, 0, S0), ls(Sw, T0, 1, S0)])
            .handler(skip_handler())
            .build(),
    );
    step_n(&mut m, 2);
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::AddressLoad));
    assert_eq!(m.cpu.cp0[8], DATA_BASE + 2);
    assert_eq!((m.cpu.cp0[13] >> 2) & 31, 4);
    step_n(&mut m, 4);
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::AddressStore));
    assert_eq!(m.cpu.cp0[8], DATA_BASE + 3);
    assert_eq!((m.cpu.cp0[13] >> 2) & 31, 5);
    assert_eq!(m.cpu.cp0[14], at(3));
    let t = *m.trace.last().unwrap();
    assert_eq!(t.mem, Some(MemAccess { addr: DATA_BASE + 3, size: 4, store: true }));
    assert_eq!(t.exception, Some(ExceptionCause::AddressStore));
}

#[test]
fn exception_in_delay_slot_sets_bd_and_points_epc_at_the_branch() {
    let mut m = machine_with(
        ProgramBuilder::new(code![
            li(T0, 0x7FFF_FFFF),
            br2(Beq, ZERO, ZERO, 2), // 2
            r3(Add, T1, T0, T0),     // 3: delay slot, overflows
            nop(),
            nop(),
        ])
        .handler(code![nop()])
        .build(),
        delay_slot_config(),
    );
    step_n(&mut m, 3);
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::Overflow));
    assert_ne!(m.cpu.cp0[13] & cause::BD, 0, "Cause.BD");
    assert_eq!(m.cpu.cp0[14], at(2), "EPC = the branch");
    assert!(!m.cpu.in_delay_slot);
    assert!(m.trace.last().unwrap().in_delay_slot);
}

#[test]
fn exceptions_and_eret_clear_the_link_bit() {
    // ll; break (handled, skipped); sc must fail.
    let m = run_words_with_handler(
        code![li(S0, DATA_BASE), ls(Ll, T0, 0, S0), brk(1), li(T1, 5), ls(Sc, T1, 0, S0)],
        skip_handler(),
    );
    assert_eq!(r(&m, T1), 0);
    assert_eq!(m.mem.peek_u32(DATA_BASE), 0);
}

fn run_words_with_handler(words: Vec<u32>, handler: Vec<u32>) -> Machine {
    let mut m = machine(ProgramBuilder::new(words).handler(handler).build());
    assert_eq!(m.run(10_000), RunOutcome::Halted);
    m
}

#[test]
fn unhandled_exception_messages_follow_mars() {
    let mut m = machine(ProgramBuilder::new(code![li(T0, 0x7FFF_FFFF), ri(Addi, T0, T0, 1)]).build());
    assert_eq!(m.run(10), RunOutcome::Halted);
    let e = halt_error(&m);
    let text = Halt::Error(e).to_string();
    assert!(text.starts_with("Runtime exception at 0x00400008: arithmetic overflow"), "{text}");
    assert!(text.ends_with("[Ov - arithmetic overflow]"), "{text}");
    assert!(matches!(m.drain_events().as_slice(), [MachineEvent::Halted(Halt::Error(_))]));
}

/// CP0 Cause.ExcCode, Cause.BD, EPC, BadVAddr and Status.EXL.
fn cp0_report(m: &Machine) -> (u32, bool, u32, u32, bool) {
    let c = m.cpu.cp0[13];
    ((c >> 2) & 31, c & cause::BD != 0, m.cpu.cp0[14], m.cpu.cp0[8], m.cpu.cp0[12] & status::EXL != 0)
}

#[test]
fn unhandled_exceptions_are_recorded_in_cp0() {
    // lw from a misaligned address with no handler: the halt leaves the
    // details in CP0, as in MARS (the Coprocessor 0 tab shows them).
    let mut m =
        machine(ProgramBuilder::new(code![li(T0, DATA_BASE), ls(Lw, T1, 2, T0)]).words(DATA_BASE, &[1]).build());
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert_eq!(halt_error(&m).cause, Some(ExceptionCause::AddressLoad));
    assert_eq!(cp0_report(&m), (4, false, at(2), DATA_BASE + 2, true));
    assert!(!m.cpu.ll_bit);
    // The halting step is undone like any other, CP0 included.
    assert!(m.step_back());
    assert_eq!(cp0_report(&m), (0, false, 0, 0, false));
    assert_eq!(m.status, Status::Ready);

    // Overflow: no bad address.
    let mut m = machine(ProgramBuilder::new(code![li(T0, 0x7FFF_FFFF), r3(Add, T1, T0, T0)]).build());
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert_eq!(cp0_report(&m), (12, false, at(2), 0, true));

    // In a delay slot: BD is set and EPC points at the branch.
    let mut m = machine_with(
        ProgramBuilder::new(code![li(T0, 0x7FFF_FFFF), br2(Beq, ZERO, ZERO, 2), r3(Add, T1, T0, T0), nop(), nop()])
            .build(),
        delay_slot_config(),
    );
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert_eq!(cp0_report(&m), (12, true, at(2), 0, true));

    // A fetch address error (nothing executed, nothing recorded): CP0 still
    // shows it, and step-back undoes the last real instruction with it.
    let target = at(4) + 2;
    let mut m = machine(ProgramBuilder::new(code![li(T0, target), rs_only(Jr, T0), nop(), nop()]).build());
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert_eq!(cp0_report(&m), (4, false, target, target, true));
    assert_eq!(m.history.len(), 3);
    assert!(m.step_back());
    assert_eq!((m.cpu.pc, cp0_report(&m)), (at(2), (0, false, 0, 0, false)));

    // Syscall errors are recorded too: print_string from address 0 is an
    // AdEL with BadVAddr 0 and EPC at the syscall ...
    let mut m = machine(ProgramBuilder::new(code![ri(Addiu, V0, ZERO, 4), ri(Addiu, A0, ZERO, 0), syscall()]).build());
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert_eq!(halt_error(&m).cause, Some(ExceptionCause::AddressLoad));
    assert_eq!(cp0_report(&m), (4, false, at(2), 0, true));
    assert!(m.step_back());
    assert_eq!((m.cpu.pc, cp0_report(&m)), (at(2), (0, false, 0, 0, false)));
    // ... and an invalid service is a Sys exception (no bad address).
    let mut m = machine(ProgramBuilder::new(code![ri(Addiu, A0, ZERO, 7), li(V0, 9999), syscall()]).build());
    m.cpu.cp0[8] = 0x1234;
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert_eq!(halt_error(&m).cause, Some(ExceptionCause::Syscall));
    assert_eq!(cp0_report(&m), (8, false, at(3), 0x1234, true), "BadVAddr is left alone");
    // In a delay slot BD is set and EPC is the branch.
    let mut m = machine_with(
        ProgramBuilder::new(code![li(V0, 9999), br2(Beq, ZERO, ZERO, 2), syscall(), nop(), nop()]).build(),
        delay_slot_config(),
    );
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert_eq!(cp0_report(&m), (8, true, at(2), 0, true));
}

#[test]
fn syscall_errors_halt_and_are_undoable() {
    // Service 9999 does not exist (whatever the syscall implementation).
    let mut m = machine(ProgramBuilder::new(code![li(V0, 9999), syscall(), nop()]).handler(skip_handler()).build());
    assert_eq!(m.run(10), RunOutcome::Halted);
    let e = halt_error(&m);
    assert_eq!(e.pc, at(2), "syscall errors are never vectored");
    assert_eq!(m.stats.syscalls, 1);
    assert_eq!(m.trace.last().unwrap().pc, at(2));
    assert!(m.step_back());
    assert_eq!(m.status, Status::Ready);
    assert_eq!(m.cpu.pc, at(2));
    assert_eq!(m.stats.syscalls, 0);
}

/// A named program and a check of the halt it must end with.
type HaltCase = (&'static str, Program, fn(&Halt) -> bool);

/// Every way a program can halt, with the halt it produces.
fn halting_programs() -> Vec<HaltCase> {
    vec![
        ("exit", ProgramBuilder::new(code![ri(Addiu, V0, ZERO, 10), syscall(), nop()]).build(), |h| {
            *h == Halt::Exited { code: 0 }
        }),
        (
            "exit2",
            ProgramBuilder::new(code![ri(Addiu, A0, ZERO, 7), ri(Addiu, V0, ZERO, 17), syscall(), nop()]).build(),
            |h| *h == Halt::Exited { code: 7 },
        ),
        ("dropped off", ProgramBuilder::new(code![nop(), nop()]).build(), |h| *h == Halt::DroppedOff { pc: at(2) }),
        (
            "unhandled exception",
            ProgramBuilder::new(code![li(T0, 0x7FFF_FFFF), r3(Add, T1, T0, T0)]).build(),
            |h| matches!(h, Halt::Error(e) if e.cause == Some(ExceptionCause::Overflow)),
        ),
        (
            "reserved instruction",
            ProgramBuilder::new(code![nop(), 0xFC00_0000]).build(),
            |h| matches!(h, Halt::Error(e) if e.cause == Some(ExceptionCause::ReservedInstruction)),
        ),
        (
            "syscall error",
            ProgramBuilder::new(code![li(V0, 9999), syscall()]).handler(skip_handler()).build(),
            |h| matches!(h, Halt::Error(e) if e.cause == Some(ExceptionCause::Syscall)),
        ),
        (
            "fetch error (out of range)",
            ProgramBuilder::new(code![rs_only(Jr, ZERO)]).build(),
            |h| matches!(h, Halt::Error(e) if e.cause == Some(ExceptionCause::AddressLoad) && e.pc == 0),
        ),
        (
            "fetch error (misaligned)",
            ProgramBuilder::new(code![li(T0, at(4) + 2), rs_only(Jr, T0)]).build(),
            |h| matches!(h, Halt::Error(e) if e.cause == Some(ExceptionCause::AddressLoad) && e.pc == at(4) + 2),
        ),
        (
            "non-instruction",
            ProgramBuilder::new(code![li(T0, DATA_BASE), rs_only(Jr, T0)]).handler(skip_handler()).build(),
            |h| matches!(h, Halt::Error(e) if e.cause.is_none() && e.pc == DATA_BASE),
        ),
    ]
}

fn halted_events(m: &mut Machine) -> Vec<Halt> {
    m.drain_events()
        .into_iter()
        .filter_map(|e| match e {
            MachineEvent::Halted(h) => Some(h),
            _ => None,
        })
        .collect()
}

#[test]
fn every_halt_pushes_exactly_one_halted_event() {
    for (name, program, expected) in halting_programs() {
        // Through run().
        let mut m = machine(program.clone());
        assert_eq!(m.run(100), RunOutcome::Halted, "{name}");
        let Status::Halted(halt) = m.status.clone() else { panic!("{name}: {:?}", m.status) };
        assert!(expected(&halt), "{name}: {halt:?}");
        assert_eq!(halted_events(&mut m), vec![halt.clone()], "{name}");
        assert_eq!(m.step(), StepOutcome::NotRunnable, "{name}");
        assert_eq!(m.run(10), RunOutcome::NotRunnable, "{name}");
        assert!(halted_events(&mut m).is_empty(), "{name}: halted again");

        // Through step(), and again after stepping back over the halt.
        let mut m = machine(program);
        let mut halts = 0;
        for _ in 0..100 {
            match m.step() {
                StepOutcome::Halted => halts += 1,
                StepOutcome::NotRunnable => break,
                _ => {}
            }
        }
        assert_eq!(halts, 1, "{name}");
        assert_eq!(halted_events(&mut m), vec![halt.clone()], "{name}");
        if m.step_back() {
            assert_eq!(m.run(100), RunOutcome::Halted, "{name}");
            assert_eq!(halted_events(&mut m), vec![halt], "{name}: once per halt");
        }
    }
}

// ===================================================================== interrupts

/// User code that requests software interrupt 0, then two more instructions.
fn software_interrupt_program(status_value: Option<u32>) -> ProgramBuilder {
    let mut words = Vec::new();
    if let Some(s) = status_value {
        words.extend(code![li(T0, s), cop0(Mtc0, T0, 12)]);
    }
    words.extend(code![
        li(T0, 0x100),
        cop0(Mtc0, T0, 13),     // request software interrupt 0
        ri(Addiu, T1, ZERO, 1), // the interrupt is taken before this
        ri(Addiu, T2, ZERO, 2),
    ]);
    ProgramBuilder::new(words).handler(code![
        cop0(Mfc0, K1, 13),   // Cause as seen by the handler
        cop0(Mtc0, ZERO, 13), // acknowledge: clear the software request
        ri(Addiu, S0, S0, 1), // count interrupts
        eret(),
    ])
}

#[test]
fn software_interrupt_is_taken_and_returns() {
    let mut m = machine(software_interrupt_program(None).build());
    step_n(&mut m, 3);
    assert_eq!(m.cpu.cp0[13] & cause::IP_MASK, 0x100, "Cause.IP shows the request");
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::Interrupt));
    assert_eq!(m.cpu.pc, EXCEPTION_HANDLER);
    assert_eq!(m.cpu.cp0[14], at(3), "EPC = next instruction (not yet executed)");
    assert_eq!((m.cpu.cp0[13] >> 2) & 31, 0, "ExcCode = Int");
    assert_eq!(m.stats.interrupts, 1);
    assert_eq!(m.stats.instructions, 3, "an interrupt is not an instruction");
    assert_eq!(m.trace.len(), 3, "interrupts are not traced");
    match m.drain_events().as_slice() {
        [MachineEvent::ExceptionVectored { cause: ExceptionCause::Interrupt, pc, message }] => {
            assert_eq!(*pc, at(3));
            assert!(message.contains("software interrupt 0"), "{message}");
        }
        other => panic!("unexpected events {other:?}"),
    }
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(r(&m, K1) & 0x300, 0x100);
    assert_eq!((r(&m, S0), r(&m, T1), r(&m, T2)), (1, 1, 2));
    assert_eq!(m.stats.interrupts, 1);
    assert_eq!(m.cpu.cp0[SW_INTERRUPT_LATCH], 0);

    // The interrupt step is undoable like any other.
    let mut m = machine(software_interrupt_program(None).build());
    step_n(&mut m, 3);
    let before = m.cpu;
    m.step();
    assert!(m.step_back());
    assert_eq!(m.cpu, before);
    assert_eq!(m.stats.interrupts, 0);
}

#[test]
fn interrupts_respect_ie_exl_and_mask() {
    // IE = 0, EXL = 1, IM bit 0 cleared: none of them takes the interrupt.
    for status_value in [0x0000_ff10, 0x0000_ff13, 0x0000_fe11] {
        let mut m = machine(software_interrupt_program(Some(status_value)).build());
        assert_eq!(m.run(100), RunOutcome::Halted, "Status 0x{status_value:08x}");
        assert_eq!(m.stats.interrupts, 0, "Status 0x{status_value:08x}");
        assert_eq!(r(&m, S0), 0);
    }
}

#[test]
fn interrupts_are_ignored_without_a_handler() {
    let words = code![li(T0, 0x300), cop0(Mtc0, T0, 13), nop(), nop()];
    let m = run_words(words);
    assert_eq!(m.stats.interrupts, 0);
    assert_eq!(m.cpu.cp0[13] & cause::IP_MASK, 0x300);
}

#[test]
fn writing_back_a_device_driven_cause_bit_requests_nothing() {
    // A keyboard handler that saves and restores Cause (mfc0/mtc0) while the
    // keyboard line is high, then reads the key. Bit 8 was set by the device,
    // not by a software request, so the handler runs once (as in MARS).
    let program = ProgramBuilder::new(code![
        li(S0, DATA_BASE),
        li(T0, crate::layout::RECEIVER_CONTROL),
        ri(Addiu, T1, ZERO, 2),
        ls(Sw, T1, 0, T0),       // 5: enable keyboard interrupts
        ls(Lw, T2, 0, S0),       // 6: wait until the handler sets the flag
        br2(Beq, T2, ZERO, -2),  // 7
        ri(Addiu, V0, ZERO, 10), // 8
        syscall(),               // 9: exit
    ])
    .handler(code![
        cop0(Mfc0, K0, 13),
        cop0(Mtc0, K0, 13), // write back what was read: bit 8 is the device line
        ri(Lui, K1, ZERO, 0xffff),
        ls(Lw, K1, 4, K1), // read the key: lowers the line
        ri(Lui, K1, ZERO, (DATA_BASE >> 16) as i32),
        ri(Addiu, K0, ZERO, 1),
        ls(Sw, K0, 0, K1),
        eret(),
    ])
    .build();
    let mut m = machine(program.clone());
    m.mem.devices.push_key(b'k');
    assert_eq!(m.run(10_000), RunOutcome::Halted);
    assert_eq!(m.status, Status::Halted(Halt::Exited { code: 0 }));
    assert_eq!(m.stats.interrupts, 1);
    assert_eq!(m.cpu.cp0[SW_INTERRUPT_LATCH], 0, "no software request was latched");

    // A software request made while the device line is high still sticks
    // once it is latched, and writing 0 clears it.
    let mut m = machine(program);
    m.mem.devices.push_key(b'k');
    m.mem.tick_devices();
    m.mem.devices.write(crate::layout::RECEIVER_CONTROL, 2);
    m.cpu.cp0[SW_INTERRUPT_LATCH] = cause::IP_KEYBOARD;
    let mut mem = std::mem::take(&mut m.mem);
    crate::cpu::exec::write_cp0(&mut m.cpu, &mem, 13, cause::IP_KEYBOARD | cause::IP_DISPLAY);
    assert_eq!(m.cpu.cp0[SW_INTERRUPT_LATCH], cause::IP_KEYBOARD | cause::IP_DISPLAY);
    crate::cpu::exec::write_cp0(&mut m.cpu, &mem, 13, 0);
    assert_eq!(m.cpu.cp0[SW_INTERRUPT_LATCH], 0);
    mem.devices.write(crate::layout::RECEIVER_CONTROL, 0);
    crate::cpu::exec::write_cp0(&mut m.cpu, &mem, 13, cause::IP_KEYBOARD);
    assert_eq!(m.cpu.cp0[SW_INTERRUPT_LATCH], cause::IP_KEYBOARD, "no device line: a software request");
}

// ===================================================================== run / breakpoints

fn counting_program() -> Program {
    ProgramBuilder::new(
        code![ri(Addiu, T0, ZERO, 1), ri(Addiu, T0, T0, 1), ri(Addiu, T0, T0, 1), ri(Addiu, T0, T0, 1),],
    )
    .build()
}

#[test]
fn run_stops_before_breakpoints_and_continues_from_them() {
    let mut m = machine(counting_program());
    assert!(m.toggle_breakpoint(at(2)));
    assert_eq!(m.run(100), RunOutcome::Breakpoint(at(2)));
    assert_eq!((m.cpu.pc, r(&m, T0)), (at(2), 2));
    assert_eq!(m.run(100), RunOutcome::Halted, "continuing executes the breakpoint instruction");
    assert_eq!(r(&m, T0), 4);
    assert!(!m.toggle_breakpoint(at(2)));
    assert!(m.breakpoints.is_empty());
}

#[test]
fn breakpoint_in_a_loop_hits_every_iteration() {
    let mut m = machine(
        ProgramBuilder::new(code![
            ri(Addiu, T0, ZERO, 3),
            ri(Addiu, T0, T0, -1), // 1: breakpoint
            br2(Bne, T0, ZERO, -2),
        ])
        .build(),
    );
    m.toggle_breakpoint(at(1));
    let mut hits = 0;
    loop {
        match m.run(1000) {
            RunOutcome::Breakpoint(pc) => {
                assert_eq!(pc, at(1));
                hits += 1;
            }
            RunOutcome::Halted => break,
            other => panic!("unexpected {other:?}"),
        }
    }
    assert_eq!(hits, 3, "one stop per loop iteration");
}

#[test]
fn run_budget() {
    let mut m = machine(counting_program());
    assert_eq!(m.run(0), RunOutcome::Budget);
    assert_eq!(m.run(2), RunOutcome::Budget);
    assert_eq!(m.stats.instructions, 2);
    assert_eq!(m.run(2), RunOutcome::Budget);
    assert_eq!(m.run(2), RunOutcome::Halted);
    assert_eq!(m.run(2), RunOutcome::NotRunnable);
}

// ===================================================================== history / undo

/// A loop that writes memory: ~300 steps.
fn memory_writer() -> Program {
    ProgramBuilder::new(code![
        li(S0, DATA_BASE),
        ri(Addiu, T0, ZERO, 0),
        ri(Addiu, T1, ZERO, 50),
        sh(Sll, T2, T0, 2), // 4: loop
        r3(Addu, T3, S0, T2),
        ls(Sw, T0, 0, T3),
        ls(Sb, T1, 1, T3),
        ri(Addiu, T0, T0, 1),
        br2(Bne, T0, T1, -6),
        r2(Mult, T0, T1),
        li_s(2, 1.5),
    ])
    .words(DATA_BASE, &[0xDEAD_BEEF; 64])
    .build()
}

fn memory_snapshot(m: &Machine) -> Vec<u32> {
    (0..64).map(|i| m.mem.peek_u32(DATA_BASE + 4 * i)).collect()
}

#[test]
fn stepping_back_all_the_way_restores_the_initial_state() {
    let mut m = machine(memory_writer());
    let cpu0 = m.cpu;
    let mem0 = memory_snapshot(&m);
    let mut steps = 0;
    while m.step() == StepOutcome::Executed {
        steps += 1;
    }
    assert!(steps > 300, "{steps} steps");
    assert_eq!(m.status, Status::Halted(Halt::DroppedOff { pc: at(14) }));
    let cpu_end = m.cpu;
    let mem_end = memory_snapshot(&m);
    let stats_end = m.stats;
    assert_ne!(mem_end, mem0);
    assert_eq!(m.history.len(), steps);
    assert_eq!(m.trace.len(), m.config.trace_capacity.min(steps));

    let mut undone = 0;
    while m.step_back() {
        undone += 1;
    }
    assert_eq!(undone, steps);
    assert_eq!(m.cpu, cpu0);
    assert_eq!(memory_snapshot(&m), mem0);
    assert_eq!(m.stats, Stats::default());
    assert_eq!(m.status, Status::Ready);
    assert!(m.trace.is_empty());

    // Re-running is deterministic.
    assert_eq!(m.run(10_000), RunOutcome::Halted);
    assert_eq!(m.cpu, cpu_end);
    assert_eq!(memory_snapshot(&m), mem_end);
    assert_eq!(m.stats, stats_end);
}

#[test]
fn step_back_from_halted_resumes() {
    // Unhandled exception: step back clears the error and returns to the faulting instruction.
    let mut m = machine(ProgramBuilder::new(code![li(T0, 0x7FFF_FFFF), r3(Add, T1, T0, T0)]).build());
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert!(m.step_back());
    assert_eq!(m.status, Status::Ready);
    assert_eq!(m.cpu.pc, at(2));
    assert_eq!(m.stats.exceptions, 0);

    // Dropped off: step back undoes the last instruction.
    let mut m = machine(counting_program());
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert!(m.step_back());
    assert_eq!((m.status.clone(), m.cpu.pc, r(&m, T0)), (Status::Ready, at(3), 3));
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert_eq!(r(&m, T0), 4);
}

#[test]
fn history_limit_bounds_step_back() {
    let config = MachineConfig { history_limit: 5, ..MachineConfig::default() };
    let mut m = machine_with(memory_writer(), config);
    m.run(20);
    assert_eq!(m.history.len(), 5);
    let mut undone = 0;
    while m.step_back() {
        undone += 1;
    }
    assert_eq!(undone, 5);
    assert_eq!(m.stats.instructions, 15);

    let mut m = machine_with(memory_writer(), MachineConfig { history_limit: 0, ..MachineConfig::default() });
    m.run(20);
    assert!(!m.can_step_back());
    assert_eq!(m.trace.len(), 20, "tracing works without history");

    let mut m = machine(memory_writer());
    m.run(20);
    m.set_config(MachineConfig { history_limit: 3, trace_capacity: 2, ..MachineConfig::default() });
    assert_eq!((m.history.len(), m.trace.len()), (3, 2));
}

#[test]
fn last_writes_track_the_most_recent_step() {
    let mut m = machine(
        ProgramBuilder::new(
            code![li(S0, DATA_BASE), li(T0, 0x1122_3344), ls(Sw, T0, 8, S0), ls(Sb, T0, 3, S0), nop(),],
        )
        .build(),
    );
    step_n(&mut m, 5);
    assert_eq!(m.last_writes, (0..4).map(|i| DATA_BASE + 8 + i).collect::<Vec<_>>());
    step_n(&mut m, 1);
    assert_eq!(m.last_writes, vec![DATA_BASE + 3]);
    step_n(&mut m, 1);
    assert!(m.last_writes.is_empty());
    assert!(m.step_back());
    assert!(m.step_back());
    assert_eq!(m.last_writes, vec![DATA_BASE + 3], "step-back reports the bytes it restored");
    assert_eq!(m.mem.peek_u8(DATA_BASE + 3), 0);
}

#[test]
fn abandoned_step_restores_everything() {
    // The path used when a syscall needs input: the step leaves no trace.
    let mut m = machine(ProgramBuilder::new(code![nop()]).build());
    let cpu0 = m.cpu;
    let mut rec = StepRecord::new(m.cpu, m.stats, Status::Ready);
    m.mem.begin_log();
    m.mem.store_u32(DATA_BASE, 5).unwrap();
    m.cpu.set_reg(8, 9);
    m.stats.instructions += 1;
    rec.note_console(m.console.len());
    m.console.print("partial");
    m.input.push("abc\n");
    let consumed = m.input.take_line().unwrap();
    rec.note_input(&consumed);
    rec.note_sys(&m.sys);
    m.sys.heap_ptr += 64;
    m.abandon_step(rec);
    assert_eq!(m.cpu, cpu0);
    assert_eq!(m.mem.peek_u32(DATA_BASE), 0);
    assert_eq!(m.stats, Stats::default());
    assert!(m.console.is_empty());
    assert_eq!(m.input.pending(), "abc\n");
    assert_eq!(m.sys.heap_ptr, SysState::new().heap_ptr);
    assert!(m.history.is_empty());
}

// ===================================================================== trace and statistics

#[test]
fn trace_records_describe_each_instruction() {
    let mut m = machine(
        ProgramBuilder::new(code![
            li(S0, DATA_BASE),       // 0-1
            ls(Lw, T0, 4, S0),       // 2
            br2(Beq, ZERO, ZERO, 1), // 3: taken → 5
            nop(),                   // 4
            ls(Sh, T0, 2, S0),       // 5
        ])
        .build(),
    );
    assert_eq!(m.run(100), RunOutcome::Halted);
    let t = m.trace.to_vec();
    assert_eq!(t.len(), 5);
    assert_eq!(t.iter().map(|r| r.seq).collect::<Vec<_>>(), vec![0, 1, 2, 3, 4]);
    assert_eq!(t[0].op, Some(Lui));
    assert_eq!(t[2].mem, Some(MemAccess { addr: DATA_BASE + 4, size: 4, store: false }));
    assert_eq!((t[2].pc, t[2].word, t[2].next_pc), (at(2), ls(Lw, T0, 4, S0), at(3)));
    assert!(t[3].taken && t[3].next_pc == at(5));
    assert!(!t[2].taken && !t[2].in_delay_slot && t[2].exception.is_none());
    assert_eq!(t[4].mem, Some(MemAccess { addr: DATA_BASE + 2, size: 2, store: true }));
}

#[test]
fn statistics_by_category() {
    let m = run_words(code![
        li(S0, DATA_BASE),       // 2 alu
        ls(Lw, T0, 0, S0),       // load
        ls(Sw, T0, 4, S0),       // store
        ls(Swc1, 0, 8, S0),      // store (FP)
        ls(Lwc1, 0, 8, S0),      // load (FP)
        f3(AddS, 0, 0, 0),       // fp
        br2(Beq, ZERO, ZERO, 0), // branch, taken
        br2(Bne, ZERO, ZERO, 0), // branch, not taken
        jump(J, at(10)),         // jump
        cop0(Mfc0, T1, 12),      // system: instruction only
        r2(Teq, ZERO, S0),       // trap (false): instruction only
    ]);
    let s = m.stats;
    assert_eq!(s.instructions, 12);
    assert_eq!((s.alu, s.loads, s.stores, s.fp), (2, 2, 2, 1));
    assert_eq!((s.branches, s.branches_taken, s.jumps), (2, 1, 1));
    assert_eq!((s.syscalls, s.exceptions, s.interrupts), (0, 0, 0));
}

// ===================================================================== memory edits / self-modifying code

#[test]
fn debugger_edits_to_text_are_executed() {
    let mut m = machine(ProgramBuilder::new(code![ri(Addiu, T0, ZERO, 1)]).build());
    m.mem.poke_u32(TEXT_BASE, ri(Addiu, T0, ZERO, 5));
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert_eq!(r(&m, T0), 5);
}

#[test]
fn debugger_edits_made_before_a_step_back_are_executed() {
    let program =
        || ProgramBuilder::new(code![ri(Addiu, T0, ZERO, 1), ri(Addiu, T1, ZERO, 2), ri(Addiu, T2, ZERO, 3)]).build();
    let mut m = machine(program());
    step_n(&mut m, 2);
    m.mem.poke_u32(at(1), ri(Addiu, T1, ZERO, 0x77));
    assert!(m.step_back());
    step_n(&mut m, 1);
    assert_eq!(m.mem.peek_u32(at(1)), ri(Addiu, T1, ZERO, 0x77));
    assert_eq!(r(&m, T1), 0x77, "the edited word runs, not the cached one");
}

#[test]
fn stepping_back_over_self_modified_code_restores_the_executed_instruction() {
    // target: addiu $v0, $zero, 7 is patched to addiu $v0, $zero, 42 by the
    // program; self-modifying code is then switched off, and stepping back
    // over the patch must bring the original instruction back into execution.
    let original = ri(Addiu, V0, ZERO, 7);
    let program = ProgramBuilder::new(code![
        ri(Addiu, S0, ZERO, 0), // 0
        original,               // 1: target
        br2(Bne, S0, ZERO, 7),  // 2: second time round → done
        ri(Addiu, S0, ZERO, 1), // 3
        li(T0, at(1)),          // 4-5
        li(T1, ri(Addiu, V0, ZERO, 42)),
        ls(Sw, T1, 0, T0), // 8: patch the target
        jump(J, at(1)),    // 9
        nop(),             // 10: done
    ])
    .build();
    let mut m = machine_with(program, MachineConfig { self_modifying_code: true, ..MachineConfig::default() });
    step_n(&mut m, 10);
    assert_eq!((m.cpu.pc, r(&m, S0)), (at(1), 1));
    m.set_config(MachineConfig::default());
    step_n(&mut m, 1);
    assert_eq!(r(&m, V0), 42);
    while m.step_back() {}
    assert_eq!(m.mem.peek_u32(at(1)), original);
    step_n(&mut m, 2);
    assert_eq!(r(&m, V0), 7, "the restored word runs, not the patched one");
}

fn self_modifying_program() -> Program {
    ProgramBuilder::new(code![
        li(T0, ri(Addiu, T5, ZERO, 42)),
        li(T1, at(6)),
        ls(Sw, T0, 0, T1), // 4: patch instruction 6
        nop(),
        nop(), // 6: becomes addiu $t5, $zero, 42
    ])
    .build()
}

#[test]
fn self_modifying_code() {
    let config = MachineConfig { self_modifying_code: true, ..MachineConfig::default() };
    let mut m = machine_with(self_modifying_program(), config);
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(r(&m, T5), 42);
    assert_eq!(m.status, Status::Halted(Halt::DroppedOff { pc: at(7) }), "still drops off with SMC on");
    assert_eq!(
        m.drain_events()[0],
        MachineEvent::Info(
            "self-modifying code: the instruction at 0x00400010 stored into code at 0x00400018".to_string()
        )
    );

    // Undoing the patch restores the original instruction.
    assert!(m.step_back());
    assert!(m.step_back());
    assert!(m.step_back());
    assert_eq!(m.mem.peek_u32(at(6)), 0);

    // Without self-modifying code the store faults.
    let mut m = machine(self_modifying_program());
    assert_eq!(m.run(100), RunOutcome::Halted);
    let e = halt_error(&m);
    assert_eq!((e.cause, e.pc), (Some(ExceptionCause::AddressStore), at(4)));
}

#[test]
fn self_modifying_code_can_run_freshly_written_words() {
    // Write `addiu $t5, $zero, 7` just past the program and jump there; the
    // generated code then falls through into zero words, which run as `nop`
    // up to the end of the mapped page (DESIGN 4.2).
    let config = MachineConfig { self_modifying_code: true, ..MachineConfig::default() };
    let mut m = machine_with(
        ProgramBuilder::new(code![li(T0, ri(Addiu, T5, ZERO, 7)), li(T1, at(20)), ls(Sw, T0, 0, T1), rs_only(Jr, T1),])
            .build(),
        config.clone(),
    );
    assert_eq!(m.run(10_000), RunOutcome::Halted);
    assert_eq!(r(&m, T5), 7);
    let page_end = TEXT_BASE + crate::memory::PAGE_SIZE as u32;
    assert_eq!(
        halt_error(&m).message,
        format!(
            "attempt to execute non-instruction at 0x{page_end:08x} (execution ran past the last instruction, at 0x{:08x})",
            page_end - 4
        )
    );
    assert_eq!(m.stats.instructions as u32, 7 + (page_end - at(21)) / 4, "the zero words ran as nops");

    // Switching SMC off again re-synchronises the decode cache.
    let mut m = machine_with(self_modifying_program(), config);
    m.run(5);
    m.set_config(MachineConfig::default());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(r(&m, T5), 42);
}

#[test]
fn self_modifying_code_executes_stored_nops() {
    // Store `nop; jr $ra` into the heap and call it: the zero word is an
    // instruction like any other once self-modifying code is on.
    let heap = crate::layout::HEAP_BASE;
    let program = || {
        ProgramBuilder::new(code![
            li(T0, heap),
            ls(Sw, ZERO, 0, T0), // nop
            li(T1, rs_only(Jr, RA)),
            ls(Sw, T1, 4, T0),
            rd_rs(Jalr, RA, T0),
            ri(Addiu, S1, ZERO, 77),
        ])
        .build()
    };
    let mut m = machine_with(program(), MachineConfig { self_modifying_code: true, ..MachineConfig::default() });
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(m.status, Status::Halted(Halt::DroppedOff { pc: at(8) }));
    assert_eq!(r(&m, S1), 77);
    assert_eq!(m.trace.iter().filter(|t| t.pc == heap).count(), 1, "the nop executed");

    // Without self-modifying code the heap is not executable.
    let mut m = machine(program());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(
        halt_error(&m).message,
        format!(
            "attempt to execute non-instruction at 0x{heap:08x} \
             (jumped here from 'jalr $t0' at 0x00400018, line 7, with $t0 = 0x{heap:08x})"
        )
    );
}

/// Undoing the only store to a page unmaps the page again, so with
/// self-modifying code on it is not executable any more (as before the store).
#[test]
fn stepping_back_over_a_store_unmaps_the_page_it_created() {
    let page = 0x1005_0000;
    let config = MachineConfig { self_modifying_code: true, ..MachineConfig::default() };
    let program = || ProgramBuilder::new(code![li(T0, page), ls(Sw, ZERO, 0, T0), rs_only(Jr, T0)]).build();

    // (a) A fresh run that skips the store (a debugger PC edit) cannot execute the page.
    let mut fresh = machine_with(program(), config.clone());
    let pages_before = fresh.mem.page_bases();
    step_n(&mut fresh, 2);
    fresh.cpu.set_pc(at(3));
    step_n(&mut fresh, 1);
    assert_eq!(fresh.step(), StepOutcome::Halted);
    assert!(halt_error(&fresh).message.starts_with("attempt to execute non-instruction at 0x10050000"));

    // (b) The same after executing the store and stepping back over it.
    let mut m = machine_with(program(), config);
    step_n(&mut m, 3);
    assert!(m.mem.is_mapped(page));
    assert!(m.step_back());
    assert!(!m.mem.is_mapped(page), "the page the store created is gone");
    assert_eq!(m.mem.page_bases(), pages_before);
    m.cpu.set_pc(at(3));
    step_n(&mut m, 1);
    assert_eq!(m.step(), StepOutcome::Halted, "no nop runs in the unmapped page");
    assert_eq!(halt_error(&m).pc, page);

    // Pages that existed before the step stay mapped when it is undone.
    let mut m = machine_with(program(), MachineConfig::default());
    m.mem.poke_u32(page + 8, 5);
    step_n(&mut m, 3);
    assert!(m.step_back() && m.step_back());
    assert!(m.mem.is_mapped(page));
    assert_eq!(m.mem.peek_u32(page + 8), 5);
}

#[test]
fn keys_typed_after_a_step_survive_stepping_back_over_it() {
    let rx = crate::layout::RECEIVER_CONTROL;
    let mut m = machine(ProgramBuilder::new(code![li(T0, rx), ls(Lw, T1, 0, T0), ls(Lw, T2, 4, T0), nop()]).build());
    m.mem.devices.push_key(b'x');
    step_n(&mut m, 1); // the tick delivers 'x'
    assert!(m.mem.devices.receiver_ready());
    m.mem.devices.push_key(b'y');
    step_n(&mut m, 2);
    m.mem.devices.push_key(b'z');
    step_n(&mut m, 1); // reads 'x' (the receiver data)
    assert_eq!((r(&m, T2), m.mem.devices.queued_keys()), (b'x' as u32, &b"yz"[..]));
    m.mem.devices.push_key(b'w');

    // Undo restores what the program consumed and keeps what was typed later.
    assert!(m.step_back());
    assert!(m.mem.devices.receiver_ready());
    assert_eq!(m.mem.devices.queued_keys(), b"yzw");
    while m.step_back() {}
    assert!(!m.mem.devices.receiver_ready());
    assert_eq!(m.mem.devices.queued_keys(), b"xyzw", "every typed key is queued again, in typing order");
    assert_eq!(m.mem.devices.pending_keys(), 4);
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(r(&m, T2), b'x' as u32);
}

#[test]
fn stepping_back_restores_the_trace_window() {
    let config = MachineConfig { trace_capacity: 8, ..MachineConfig::default() };
    let program = || ProgramBuilder::new(code![ri(Addiu, T0, T0, 1), jump(J, at(0))]).build();
    let mut m = machine_with(program(), config.clone());
    let mut traces = vec![m.trace.to_vec()];
    for _ in 0..20 {
        step_n(&mut m, 1);
        traces.push(m.trace.to_vec());
    }
    assert_eq!(m.trace.len(), 8);
    while let Some(expected) = traces.pop() {
        assert_eq!(m.trace.to_vec(), expected, "trace after stepping back to {} steps", traces.len());
        if !traces.is_empty() {
            assert!(m.step_back());
        }
    }

    // Only as much is kept as can be undone.
    let mut m = machine_with(program(), MachineConfig { history_limit: 3, ..config });
    m.run(50);
    for _ in 0..3 {
        assert!(m.step_back());
        assert_eq!(m.trace.len(), 8);
    }
    assert_eq!(m.trace.last().map(|t| t.seq), Some(46));
    assert!(!m.step_back());
}

// ===================================================================== input / dialogs

#[test]
fn push_input_resumes_a_console_read() {
    let mut m = machine(ProgramBuilder::new(code![nop()]).build());
    m.status = Status::WaitingForInput(IoRequest::ReadInt);
    assert_eq!(m.pending_request(), Some(&IoRequest::ReadInt));
    assert_eq!(m.step(), StepOutcome::NotRunnable);
    assert_eq!(m.run(10), RunOutcome::NotRunnable);
    m.respond_dialog(DialogResponse::Ack);
    assert!(m.dialog_response.is_none(), "a dialog answer does not satisfy a console read");
    assert!(!m.is_runnable());
    m.push_input("42\n");
    assert!(m.is_runnable());
    assert_eq!(m.input.pending(), "42\n");
    assert_eq!(m.pending_request(), None);
}

#[test]
fn respond_dialog_resumes_a_dialog() {
    let mut m = machine(ProgramBuilder::new(code![nop()]).build());
    m.status = Status::WaitingForInput(IoRequest::Confirm { message: "Sure?".into() });
    m.push_input("x");
    assert!(!m.is_runnable(), "typing does not answer a dialog");
    m.respond_dialog(DialogResponse::Confirm(ConfirmChoice::No));
    assert!(m.is_runnable());
    assert_eq!(m.dialog_response, Some(DialogResponse::Confirm(ConfirmChoice::No)));

    let mut m = machine(ProgramBuilder::new(code![nop()]).build());
    m.status = Status::WaitingForInput(IoRequest::Message { message: "hi".into(), kind: MessageKind::Information });
    m.respond_dialog(DialogResponse::Ack);
    assert!(m.is_runnable());
}

/// Everything observable about a machine (except memory generations).
#[derive(Debug, PartialEq)]
struct State {
    cpu: CpuState,
    stats: Stats,
    status: Status,
    console: String,
    input: String,
    trace: Vec<ExecRecord>,
    history: usize,
    devices: Devices,
    data: Vec<u32>,
    sys: SysState,
    last_writes: Vec<u32>,
    dialog_response: Option<DialogResponse>,
}

impl State {
    fn of(m: &Machine) -> Self {
        State {
            cpu: m.cpu,
            stats: m.stats,
            status: m.status.clone(),
            console: m.console.text().to_string(),
            input: m.input.pending(),
            trace: m.trace.to_vec(),
            history: m.history.len(),
            devices: m.mem.devices.clone(),
            data: (0..8).map(|i| m.mem.peek_u32(DATA_BASE + 4 * i)).collect(),
            sys: m.sys.clone(),
            last_writes: m.last_writes.clone(),
            dialog_response: m.dialog_response.clone(),
        }
    }
}

/// Stores to memory, writes a character to the display right before reading
/// an integer (so the transmitter counts down busy ticks across the read),
/// then inspects the transmitter: its ready bit depends on exactly how many
/// ticks happened.
fn blocking_read_program() -> Program {
    ProgramBuilder::new(code![
        li(T0, crate::layout::TRANSMITTER_DATA), // 0-1
        li(S1, DATA_BASE),                       // 2-3
        ri(Addiu, T1, ZERO, b'A' as i32),        // 4
        ls(Sw, T1, 0, S1),                       // 5
        ri(Addiu, V0, ZERO, 5),                  // 6
        ls(Sw, T1, 0, T0),                       // 7: transmitter busy for 5 ticks
        syscall(),                               // 8: read_int (blocks without input)
        r3(Addu, S0, V0, ZERO),                  // 9
        ls(Sw, S0, 4, S1),                       // 10
        ls(Lw, T2, -4, T0),                      // 11: transmitter control (4th tick since 7)
    ])
    .build()
}

#[test]
fn a_blocked_read_changes_nothing_and_resumes_like_buffered_input() {
    // Reference run: the input is there from the start. A key typed just
    // before the read reaches the receiver on the read's tick.
    let mut buffered = machine(blocking_read_program());
    buffered.push_input("42\n");
    step_n(&mut buffered, 8);
    buffered.mem.devices.push_key(b'k');
    assert_eq!(buffered.run(100), RunOutcome::Halted);

    // Same program, but the read blocks first.
    let mut m = machine(blocking_read_program());
    step_n(&mut m, 8);
    m.mem.devices.push_key(b'k');
    assert!(m.mem.devices.needs_tick(), "the blocked step ticks the devices");
    let before = State::of(&m);
    let events = m.events.len();
    assert_eq!(m.step(), StepOutcome::NeedsInput);
    let mut blocked = State::of(&m);
    assert_eq!(blocked.status, Status::WaitingForInput(IoRequest::ReadInt));
    blocked.status = Status::Ready;
    assert_eq!(blocked, before, "registers, memory, devices, stats, trace, history and console are unchanged");
    assert_eq!(m.events.len(), events);
    assert_eq!(m.mem.devices.transmitter_busy_ticks(), 5, "the blocked step's tick was undone");
    assert_eq!(m.mem.devices.queued_keys(), b"k", "the key delivered by that tick is queued again");
    assert!(!m.mem.devices.receiver_ready());
    assert_eq!(m.step(), StepOutcome::NotRunnable);
    assert_eq!(m.run(10), RunOutcome::NotRunnable);

    m.push_input("42\n");
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(State::of(&m), State::of(&buffered));
    assert_eq!(r(&m, S0), 42);
    assert_eq!(r(&m, T2), 0, "the transmitter is still busy: exactly 4 ticks since the write");
    assert_eq!(m.mem.devices.transmitter_busy_ticks(), 1);
    assert_eq!(m.mem.peek_u32(DATA_BASE + 4), 42);
    assert!(m.mem.devices.receiver_ready());
}

#[test]
fn a_blocked_dialog_changes_nothing() {
    let mut m = machine(
        ProgramBuilder::new(code![
            li(S1, DATA_BASE),
            r3(Addu, A0, S1, ZERO),
            ri(Addiu, V0, ZERO, 50),
            syscall(), // 4: ConfirmDialog
            ls(Sw, A0, 0, S1),
        ])
        .data(DATA_BASE, b"Sure?\0")
        .build(),
    );
    step_n(&mut m, 4);
    let before = State::of(&m);
    assert_eq!(m.step(), StepOutcome::NeedsInput);
    assert_eq!(m.pending_request(), Some(&IoRequest::Confirm { message: "Sure?".into() }));
    let mut blocked = State::of(&m);
    blocked.status = Status::Ready;
    assert_eq!(blocked, before);
    m.respond_dialog(DialogResponse::Confirm(ConfirmChoice::Cancel));
    assert_eq!(m.run(10), RunOutcome::Halted);
    assert_eq!(m.mem.peek_u32(DATA_BASE), 2, "Cancel = 2");
}

#[test]
fn step_back_works_while_waiting_for_input() {
    let mut m = machine(
        ProgramBuilder::new(code![
            ri(Addiu, T0, ZERO, 3),
            ri(Addiu, V0, ZERO, 5),
            syscall(), // 2: read_int
            r3(Addu, S0, V0, T0),
        ])
        .build(),
    );
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    assert_eq!(m.status, Status::WaitingForInput(IoRequest::ReadInt));
    assert_eq!((m.cpu.pc, m.history.len()), (at(2), 2));

    // Undo the instruction before the read; the machine is Ready, as it was
    // before that instruction.
    assert!(m.step_back());
    assert_eq!(m.status, Status::Ready);
    assert_eq!((m.cpu.pc, r(&m, V0), r(&m, T0)), (at(1), 0, 3));
    assert_eq!((m.stats.instructions, m.trace.len(), m.history.len()), (1, 1, 1));

    // Forward again: the read blocks again, then completes with input.
    assert_eq!(m.step(), StepOutcome::Executed);
    assert_eq!(m.step(), StepOutcome::NeedsInput);
    m.push_input("4\n");
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(r(&m, S0), 7);

    // Blocked on the very first instruction: nothing to undo, still waiting.
    let mut m = machine(ProgramBuilder::new(code![syscall()]).build());
    m.cpu.set_reg(V0 as usize, 12);
    assert_eq!(m.run(10), RunOutcome::NeedsInput);
    assert!(!m.step_back());
    assert_eq!(m.status, Status::WaitingForInput(IoRequest::ReadChar));

    // Waiting for a dialog: step back also forgets a pending answer.
    let mut m = machine(ProgramBuilder::new(code![li(A0, DATA_BASE), ri(Addiu, V0, ZERO, 55), syscall()]).build());
    assert_eq!(m.run(10), RunOutcome::NeedsInput);
    assert!(matches!(m.status, Status::WaitingForInput(IoRequest::Message { .. })));
    m.dialog_response = Some(DialogResponse::Ack);
    assert!(m.step_back());
    assert_eq!((m.status.clone(), m.cpu.pc, m.dialog_response.clone()), (Status::Ready, at(2), None));
}

#[test]
fn end_input_lets_blocked_reads_finish() {
    // read_string, then read_int: a final line without '\n' is accepted, and
    // the read after it fails instead of blocking.
    let program = || {
        ProgramBuilder::new(code![
            li(A0, DATA_BASE),
            ri(Addiu, A1, ZERO, 16),
            ri(Addiu, V0, ZERO, 8),
            syscall(), // 4: read_string
            ri(Addiu, V0, ZERO, 5),
            syscall(), // 6: read_int
        ])
        .build()
    };
    let mut m = machine(program());
    m.push_input("Ada");
    assert_eq!(m.run(100), RunOutcome::NeedsInput, "an unterminated line is not a line yet");
    m.end_input();
    assert!(m.files.stdin_eof());
    assert!(m.is_runnable());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(m.mem.read_cstring(DATA_BASE, 16).unwrap(), b"Ada\n");
    let e = halt_error(&m);
    assert_eq!(e.pc, at(6));
    assert!(e.message.contains("end of input"), "{}", e.message);

    // Ending the input does not answer a dialog, and survives a reset.
    let mut m = machine(program());
    m.status = Status::WaitingForInput(IoRequest::Confirm { message: "?".into() });
    m.end_input();
    assert!(!m.is_runnable());
    m.reset();
    assert!(m.files.stdin_eof());
    assert_eq!(m.run(100), RunOutcome::Halted, "nothing to read: read_string stores \"\" and read_int fails");
    assert_eq!(m.mem.read_cstring(DATA_BASE, 16).unwrap(), b"");
}

#[test]
fn source_location_and_current_instruction() {
    let m = machine(ProgramBuilder::new(code![ri(Addiu, T0, ZERO, 3)]).build());
    assert_eq!(m.current_instruction().map(|i| i.op), Some(Addiu));
    assert_eq!(m.source_loc_at_pc(), Some(SourceLoc::new(0, 1)));
}

// ===================================================================== error explanations

/// Assemble `src` and load it with `config`.
fn assembled(src: &str, config: MachineConfig) -> Machine {
    let opts = crate::assembler::AsmOptions { delay_slots: config.delay_slots, ..Default::default() };
    let program = crate::assembler::assemble(src, &opts).unwrap_or_else(|d| panic!("{d:?}"));
    machine_with(program, config)
}

const RETURN_FROM_MAIN: &str = "
        .text
main:   li   $t0, 5
        jr   $ra
        nop                     # the delay slot, when delay slots are on
";

#[test]
fn jumping_to_zero_says_where_the_jump_came_from() {
    for delay_slots in [false, true] {
        let mut m = assembled(RETURN_FROM_MAIN, MachineConfig { delay_slots, ..MachineConfig::default() });
        assert_eq!(m.run(100), RunOutcome::Halted);
        let e = halt_error(&m);
        assert_eq!((e.pc, e.cause, e.bad_addr), (0, Some(ExceptionCause::AddressLoad), Some(0)));
        assert_eq!(
            e.message,
            "address out of range 0x00000000 (jumped here from 'jr $ra' at 0x00400004, line 4, with $ra = 0x00000000 \
             - did main return with jr $ra instead of calling exit (syscall 10)?)",
            "delay slots {delay_slots}"
        );
        assert!(e.to_string().ends_with("[AdEL - address error on load or instruction fetch]"));
        assert_eq!(m.last_transfer(), Some(ControlTransfer { from: at(1), word: m.mem.peek_u32(at(1)), target: 0 }));
    }

    // With a kernel handler the vectored exception carries the same explanation.
    let src = format!("{RETURN_FROM_MAIN}\n.ktext 0x80000180\n li $v0, 10\n syscall\n");
    let mut m = assembled(&src, MachineConfig::default());
    assert_eq!(m.run(100), RunOutcome::Halted);
    let vectored = m.drain_events().into_iter().find_map(|e| match e {
        MachineEvent::ExceptionVectored { message, .. } => Some(message),
        _ => None,
    });
    assert!(vectored.unwrap().contains("jumped here from 'jr $ra' at 0x00400004"));
}

#[test]
fn other_bad_jumps_name_their_register_and_source() {
    // A misaligned target through a register other than $ra: no main hint.
    let src = "
        .text
main:   la   $t1, main
        addiu $t1, $t1, 2
        jalr $t1
";
    let mut m = assembled(src, MachineConfig::default());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(
        halt_error(&m).message,
        "fetch address not aligned on word boundary 0x00400002 \
         (jumped here from 'jalr $t1' at 0x0040000c, line 5, with $t1 = 0x00400002)"
    );

    // `eret` to a non-instruction reports the EPC.
    let src = "
        .text
main:   break
        .ktext 0x80000180
        la    $k0, data
        mtc0  $k0, $14
        eret
        .data
data:   .word 0
";
    let mut m = assembled(src, MachineConfig::default());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(
        halt_error(&m).message,
        "attempt to execute non-instruction at 0x10010000 \
         (returned here from 'eret' at 0x8000018c, line 7, with EPC = 0x10010000)"
    );

    // A file other than the main one is named.
    let mut program = ProgramBuilder::new(code![li(T0, DATA_BASE), rs_only(Jr, T0)]).build();
    program.files = vec![Default::default(), crate::program::SourceFile { name: "lib.asm".into(), path: None }];
    program.text[2].loc = SourceLoc::new(1, 12);
    program.text[2].source = "jr $t0".into();
    let mut m = machine(program);
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert!(
        halt_error(&m)
            .message
            .ends_with("(jumped here from 'jr $t0' at 0x00400008, line 12 of lib.asm, with $t0 = 0x10010000)")
    );
}

#[test]
fn the_last_transfer_is_undone_by_step_back() {
    let mut m = machine(ProgramBuilder::new(code![jump(J, at(2)), nop(), br2(Beq, ZERO, ZERO, 0), nop()]).build());
    assert_eq!(m.last_transfer(), None);
    step_n(&mut m, 1);
    let j = ControlTransfer { from: at(0), word: m.mem.peek_u32(at(0)), target: at(2) };
    assert_eq!(m.last_transfer(), Some(j));
    step_n(&mut m, 2); // the taken beq, then a nop
    let beq = Some((at(2), at(3)));
    assert_eq!(m.last_transfer().map(|t| (t.from, t.target)), beq, "a non-transfer step leaves it alone");
    assert!(m.step_back());
    assert_eq!(m.last_transfer().map(|t| (t.from, t.target)), beq);
    assert!(m.step_back());
    assert_eq!(m.last_transfer(), Some(j));
    assert!(m.step_back());
    assert_eq!(m.last_transfer(), None);
    step_n(&mut m, 1);
    m.reset();
    assert_eq!(m.last_transfer(), None, "a new run starts without one");
}

#[test]
fn division_by_zero_in_a_pseudo_instruction_names_the_statement() {
    for (op, delay_slots) in [("div", false), ("divu", false), ("rem", true), ("remu", false)] {
        let src = format!(".text\nmain: li $t0, 7\n li $t1, 0\n {op} $t2, $t0, $t1\n");
        let mut m = assembled(&src, MachineConfig { delay_slots, ..MachineConfig::default() });
        assert_eq!(m.run(100), RunOutcome::Halted);
        let e = halt_error(&m);
        assert_eq!(e.cause, Some(ExceptionCause::Breakpoint), "{op}: the cause is still a breakpoint");
        assert_eq!(e.message, format!("division by zero in '{op} $t2, $t0, $t1' (the divisor $t1 is 0)"));
        assert_eq!((m.cpu.cp0[13] >> 2) & 31, 9, "{op}: Bp in CP0");
    }
    // A non-zero divisor never reaches the break.
    let mut m = assembled(".text\nmain: li $t0, 7\n li $t1, 2\n div $t2, $t0, $t1\n", MachineConfig::default());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert!(matches!(m.status, Status::Halted(Halt::DroppedOff { .. })));
    assert_eq!(r(&m, T2), 3);

    // mulo/mulou report the overflow they check for.
    let src = ".text\nmain: li $t0, 0x10000\n mulo $t2, $t0, $t0\n";
    let mut m = assembled(src, MachineConfig::default());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(
        halt_error(&m).message,
        "arithmetic overflow in 'mulo $t2, $t0, $t0' (the product does not fit in a signed 32-bit register)"
    );
    let src = ".text\nmain: li $t0, 0x10000\n mulou $t2, $t0, $t0\n";
    let mut m = assembled(src, MachineConfig::default());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(
        halt_error(&m).message,
        "arithmetic overflow in 'mulou $t2, $t0, $t0' (the product does not fit in 32 bits)"
    );

    // A break the student wrote keeps the generic message, with or without a handler.
    let mut m = assembled(".text\nmain: break 3\n", MachineConfig::default());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(halt_error(&m).message, "break instruction executed (code 3)");

    // A handler sees the explained message in the vectored event.
    let src = ".text\nmain: div $t2, $t0, $zero\n.ktext 0x80000180\n li $v0, 10\n syscall\n";
    let mut m = assembled(src, MachineConfig::default());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert!(m.drain_events().iter().any(|e| matches!(e,
        MachineEvent::ExceptionVectored { cause: ExceptionCause::Breakpoint, message, .. }
            if message == "division by zero in 'div $t2, $t0, $zero' (the divisor $zero is 0)")));
}

// ===================================================================== program arguments

/// Read the NUL-terminated string at `addr` (without side effects).
fn peek_string(m: &Machine, addr: u32) -> Vec<u8> {
    (addr..).map(|a| m.mem.peek_u8(a)).take_while(|&b| b != 0).collect()
}

#[test]
fn program_arguments_are_passed_in_a0_a1_and_on_the_stack() {
    let args: Vec<String> = ["first", "two words", "wörld", "€uro", ""].iter().map(|s| s.to_string()).collect();
    let config = MachineConfig { program_args: args.clone(), ..MachineConfig::default() };
    let mut m = machine_with(ProgramBuilder::new(code![nop()]).build(), config);
    let layout = Machine::program_args_layout(&args).unwrap();
    let argc = r(&m, A0);
    let argv = r(&m, A1);
    let sp = r(&m, SP);
    assert_eq!((argc, argv, sp), (5, layout.argv, layout.sp));
    assert_eq!(sp % 8, 0, "$sp is 8-byte aligned");
    assert_eq!(argv, sp + 4);
    assert_eq!(m.mem.peek_u32(sp), 5, "argc at 0($sp), as in MARS and SPIM");
    let pointers: Vec<u32> = (0..6).map(|i| m.mem.peek_u32(argv + 4 * i)).collect();
    assert_eq!(pointers[5], 0, "argv[argc] is NULL");
    let strings: Vec<Vec<u8>> = pointers[..5].iter().map(|&p| peek_string(&m, p)).collect();
    assert_eq!(
        strings,
        vec![b"first".to_vec(), b"two words".to_vec(), b"w\xf6rld".to_vec(), b"?uro".to_vec(), Vec::new()],
        "Latin-1 bytes; characters above U+00FF become '?'"
    );
    // The strings follow one another just below the usual initial $sp.
    assert_eq!(pointers[0], layout.strings);
    let end = pointers[4] + 1;
    assert_eq!(end, crate::layout::SP_INIT);
    assert!(argv + 24 <= layout.strings, "the argv array lies below the strings");
    // The registers that are not arguments are as usual.
    let mut expected = CpuState::reset(TEXT_BASE);
    expected.set_reg(SP as usize, sp);
    expected.set_reg(A0 as usize, 5);
    expected.set_reg(A1 as usize, argv);
    assert_eq!(m.cpu, expected);

    // Reset places them again (and a run's stack use does not disturb them).
    m.cpu.set_reg(A0 as usize, 0);
    m.mem.poke_u32(sp, 0);
    m.reset();
    assert_eq!((r(&m, A0), r(&m, A1), r(&m, SP), m.mem.peek_u32(sp)), (5, argv, sp, 5));
    assert!(m.history.is_empty(), "placing the arguments is part of loading, not an undoable step");

    // Without arguments nothing changes.
    let m = machine(ProgramBuilder::new(code![nop()]).build());
    assert_eq!(m.cpu, CpuState::reset(TEXT_BASE));
    assert_eq!(Machine::program_args_layout(&[]), None);
}

#[test]
fn a_program_reads_its_arguments() {
    // Print argc, then each argument on its own line, through argv.
    let src = "
        .text
main:   move $s0, $a0           # argc
        move $s1, $a1           # argv
        li   $v0, 1
        syscall                 # print argc
        li   $a0, 10
        li   $v0, 11
        syscall
loop:   beqz $s0, done
        lw   $a0, 0($s1)
        li   $v0, 4
        syscall
        li   $a0, 10
        li   $v0, 11
        syscall
        addiu $s1, $s1, 4
        addiu $s0, $s0, -1
        b    loop
done:   addiu $sp, $sp, -8      # the stack works as usual below the arguments
        sw   $ra, 0($sp)
        li   $v0, 10
        syscall
";
    let args = vec!["alpha".to_string(), "b c".to_string()];
    let mut m = assembled(src, MachineConfig { program_args: args, ..MachineConfig::default() });
    let sp = r(&m, SP);
    assert_eq!(m.run(1000), RunOutcome::Halted);
    assert_eq!(m.console.text(), "2\nalpha\nb c\n");
    assert_eq!(m.mem.peek_u32(sp), 2, "argc is not overwritten by the program's own stack use");
}

// ===================================================================== executability

/// `is_executable` is the rule the fetch stage applies: for every address
/// tried, stepping there executes an instruction exactly when it says so.
#[test]
fn fetch_executes_exactly_what_is_executable() {
    let program = || {
        ProgramBuilder::new(code![li(T0, DATA_BASE), ls(Sw, ZERO, 0, T0), nop(), nop()])
            .handler(code![eret()])
            .words(DATA_BASE + 0x100, &[0x1234_5678])
            .build()
    };
    for smc in [false, true] {
        let config = MachineConfig { self_modifying_code: smc, ..MachineConfig::default() };
        let mut probe = machine_with(program(), config.clone());
        step_n(&mut probe, 3); // the store maps nothing new, the data page exists
        let addresses = [
            at(0),
            at(3),
            at(4),
            at(5),
            at(1024),
            DATA_BASE,
            DATA_BASE + 0x100,
            crate::layout::HEAP_BASE,
            EXCEPTION_HANDLER,
            EXCEPTION_HANDLER + 4,
            crate::layout::SP_INIT & !3,
        ];
        for addr in addresses {
            let mut m = machine_with(program(), config.clone());
            step_n(&mut m, 3);
            m.cpu.set_pc(addr);
            let executable = m.is_executable(addr);
            let executed = matches!(m.step(), StepOutcome::Executed | StepOutcome::ExceptionTaken(_));
            assert_eq!(executable, executed, "SMC {smc}: 0x{addr:08x} ({:?})", m.status);
            assert_eq!(probe.is_executable(addr), executable);
        }
    }
}

// ===================================================================== console retention

#[test]
fn step_back_over_console_output_that_passed_the_limit() {
    // print_int in a loop: 0, 1, 2, ... each followed by a newline.
    let program = ProgramBuilder::new(code![
        r3(Addu, A0, S0, ZERO),
        ri(Addiu, V0, ZERO, 1),
        syscall(),
        ri(Addiu, A0, ZERO, 10),
        ri(Addiu, V0, ZERO, 11),
        syscall(),
        ri(Addiu, S0, S0, 1),
        jump(J, at(0)),
    ])
    .build();
    let mut m = machine(program);
    m.console.set_limit(2048);
    let mut lengths = vec![m.console.len()];
    for _ in 0..8 * 1000 {
        assert_eq!(m.step(), StepOutcome::Executed);
        lengths.push(m.console.len());
    }
    let full: String = (0..1000).map(|i| format!("{i}\n")).collect();
    assert!(m.console.dropped_bytes() > 0);
    assert!(m.console.text().len() <= 2048);
    assert_eq!(m.console.len(), full.len());
    assert!(full.ends_with(m.console.text()));
    let dropped = m.console.dropped_bytes();
    // Step back all the way: the logical length follows the history exactly;
    // above the dropped point the text is exact, below it nothing is shown.
    lengths.pop();
    while m.step_back() {
        let len = lengths.pop().unwrap();
        assert_eq!(m.console.len(), len);
        if len >= dropped {
            assert_eq!(m.console.text(), &full[dropped..len]);
        } else {
            assert_eq!(m.console.text(), "");
        }
    }
    assert!(lengths.is_empty());
    assert!(m.console.is_empty());
    // Running forward again prints from the start.
    for _ in 0..16 {
        m.step();
    }
    assert_eq!(m.console.text(), "0\n1\n");
}

// ===================================================================== performance

/// Run a counting loop to completion and return the instructions/second rate.
fn measure(body: Vec<u32>, iterations: u32, config: MachineConfig) -> (f64, u64) {
    let body_len = body.len() as i32;
    let program = ProgramBuilder::new(code![
        li(S0, DATA_BASE),
        li(T1, iterations),
        body,
        ri(Addiu, T0, T0, 1),
        br2(Bne, T0, T1, -(body_len + 2)),
    ])
    .build();
    let end = program.user_text_range().unwrap().1;
    let mut m = machine_with(program, config);
    let start = std::time::Instant::now();
    while m.run(100_000) == RunOutcome::Budget {}
    let elapsed = start.elapsed().as_secs_f64();
    assert_eq!(m.status, Status::Halted(Halt::DroppedOff { pc: end }));
    (m.stats.instructions as f64 / elapsed, m.stats.instructions)
}

/// `cargo test --release -p mips-core -- --ignored --nocapture benchmark`
#[test]
#[ignore]
fn benchmark_instructions_per_second() {
    let mixed = || code![r3(Addu, T3, T3, T0), ls(Sw, T3, 0, S0), ls(Lw, T4, 0, S0), sh(Sll, T5, T4, 1)];
    let alu = || code![r3(Addu, T3, T3, T0), r3(Xor, T4, T3, T0), sh(Sll, T5, T4, 1), ri(Slti, T6, T5, 9)];
    // Prints 'a' on the MMIO display every iteration (the display text grows
    // to its 64 KiB limit; undo records must not copy it).
    let display = || code![li(S2, crate::layout::TRANSMITTER_DATA), ri(Addiu, T3, ZERO, 0x61), ls(Sw, T3, 0, S2)];
    let history_off = MachineConfig { history_limit: 0, ..MachineConfig::default() };
    for (name, body, config) in [
        ("ALU loop, history on ", alu(), MachineConfig::default()),
        ("mixed loop (1/3 memory), history on ", mixed(), MachineConfig::default()),
        ("mixed loop (1/3 memory), history off", mixed(), history_off),
        ("MMIO display loop, history on ", display(), MachineConfig::default()),
    ] {
        let (rate, n) = measure(body, 4_000_000, config);
        println!("{name}: {:.2} million instructions/s ({n} instructions)", rate / 1e6);
    }
    println!("StepRecord is {} bytes", std::mem::size_of::<StepRecord>());
}

mod debugger;
