//! Debugger state the machine keeps (PLAN CORE-A): the call stack, execution
//! counts, undoable debugger edits, dialog replay after step-back, the
//! division-by-zero event, the deepest call and the opt-in key queue cap.

use super::{RETURN_FROM_MAIN, r, skip_handler, software_interrupt_program, step_n};
use crate::assembler::{AsmOptions, assemble};
use crate::config::MachineConfig;
use crate::exceptions::ExceptionCause;
use crate::history::CallDelta;
use crate::io::{ConfirmChoice, DialogResponse, IoRequest};
use crate::isa::Op::*;
use crate::layout::{DATA_BASE, EXCEPTION_HANDLER, SP_INIT, TRANSMITTER_DATA};
use crate::machine::call_stack::CALL_STACK_CAP;
use crate::machine::test_support::reg::*;
use crate::machine::test_support::*;
use crate::machine::{
    CallFrame, DeepestCall, FrameKind, Halt, Machine, MachineEvent, RegTarget, RunOutcome, Status, StepOutcome,
};
use crate::mmio::Devices;
use crate::program::Program;
use std::path::PathBuf;

/// Assemble `src` (delay slots as in `config`) and load it with `config`.
fn assembled(src: &str, config: MachineConfig) -> Machine {
    let opts = AsmOptions { delay_slots: config.delay_slots, ..Default::default() };
    let program = assemble(src, &opts).unwrap_or_else(|d| panic!("{d:?}"));
    machine_with(program, config)
}

/// The address of `name` in the loaded program.
fn label(m: &Machine, name: &str) -> u32 {
    m.program.as_ref().and_then(|p| p.symbol(name)).unwrap_or_else(|| panic!("no label {name}")).addr
}

/// Step until the PC reaches `addr`.
fn step_to(m: &mut Machine, addr: u32) {
    for _ in 0..100_000 {
        if m.cpu.pc == addr {
            return;
        }
        assert!(matches!(m.step(), StepOutcome::Executed | StepOutcome::ExceptionTaken(_)), "{:?}", m.status);
    }
    panic!("never reached 0x{addr:08x}");
}

fn call(entry: u32, call_site: u32, return_addr: u32, sp_at_call: u32, a0: u32) -> CallFrame {
    CallFrame { entry, call_site, return_addr, sp_at_call, args: [a0, 0, 0, 0], kind: FrameKind::Call }
}

/// The debugger state step-back promises to restore.
#[derive(Clone, Debug, PartialEq)]
struct DebugState {
    pc: u32,
    calls: Vec<CallFrame>,
    dropped: u64,
    counts: Vec<(u32, u64)>,
    div_by_zero: Option<u32>,
}

impl DebugState {
    fn of(m: &Machine) -> Self {
        Self {
            pc: m.cpu.pc,
            calls: m.call_stack().to_vec(),
            dropped: m.call_stack_dropped(),
            counts: m.exec_counts().collect(),
            div_by_zero: m.last_div_by_zero(),
        }
    }
}

/// Step until the program stops, recording the state before every step;
/// then step back all the way, checking each recorded state again.
fn check_step_back_symmetry(m: &mut Machine) {
    let mut states = vec![DebugState::of(m)];
    while matches!(m.step(), StepOutcome::Executed | StepOutcome::ExceptionTaken(_) | StepOutcome::Halted) {
        states.push(DebugState::of(m));
        if m.is_halted() {
            break;
        }
        assert!(states.len() < 100_000);
    }
    let end = states.pop().unwrap();
    assert_eq!(DebugState::of(m), end);
    while let Some(state) = states.pop() {
        assert!(m.step_back(), "{} steps left", states.len() + 1);
        assert_eq!(DebugState::of(m), state, "after stepping back to step {}", states.len());
    }
    assert!(!m.step_back());
}

// ===================================================================== call stack

/// 3! by recursion: frames for fact(3), fact(2), fact(1), fact(0).
const FACT: &str = "
        .text
main:   li   $a0, 3
call0:  jal  fact
        move $s0, $v0
        li   $v0, 10
        syscall
fact:   addi $sp, $sp, -8
        sw   $ra, 4($sp)
        sw   $a0, 0($sp)
        li   $v0, 1
        blez $a0, done
        addi $a0, $a0, -1
call1:  jal  fact
        lw   $a0, 0($sp)
        mul  $v0, $v0, $a0
done:   lw   $ra, 4($sp)
        addi $sp, $sp, 8
        jr   $ra
";

#[test]
fn call_stack_follows_a_recursive_factorial() {
    let mut m = assembled(FACT, MachineConfig::default());
    let (fact, call0, call1, done) = (label(&m, "fact"), label(&m, "call0"), label(&m, "call1"), label(&m, "done"));
    assert!(m.call_stack().is_empty(), "main is implicit");
    let mut depth = 0;
    let mut at_base_case = None;
    while m.status == Status::Ready {
        if m.cpu.pc == done && at_base_case.is_none() {
            at_base_case = Some(m.call_stack().to_vec());
        }
        let op = m.current_instruction().map(|i| i.op);
        m.step();
        match op {
            Some(Jal) => depth += 1,
            Some(Jr) => depth -= 1,
            _ => {}
        }
        assert_eq!(m.call_stack().len(), depth, "after {op:?} at 0x{:08x}", m.cpu.pc);
    }
    let frame = |site: u32, level: u32, n: u32| call(fact, site, site + 4, SP_INIT - 8 * level, n);
    assert_eq!(
        at_base_case.unwrap(),
        vec![frame(call0, 0, 3), frame(call1, 1, 2), frame(call1, 2, 1), frame(call1, 3, 0)],
        "oldest first, each with $sp and $a0 at the call"
    );
    assert_eq!(r(&m, S0), 6);
    assert!(m.call_stack().is_empty() && m.call_stack_dropped() == 0);
    assert_eq!(m.deepest_call(), Some(DeepestCall { depth: 4, entry: fact }));

    // A reset starts afresh.
    m.reset();
    assert!(m.call_stack().is_empty());
    assert_eq!(m.deepest_call(), None);
}

#[test]
fn stepping_back_across_calls_restores_the_frames() {
    let mut m = assembled(FACT, MachineConfig::default());
    check_step_back_symmetry(&mut m);
    assert_eq!(m.deepest_call().map(|d| d.depth), Some(4), "step-back never lowers the deepest call");
    // Forward again: the same run.
    assert_eq!(m.run(10_000), RunOutcome::Halted);
    assert_eq!(r(&m, S0), 6);
    assert!(m.call_stack().is_empty());

    let mut m = assembled(DELAY_CALLS, delay_slot_config());
    check_step_back_symmetry(&mut m);
}

#[test]
fn jalr_links_through_its_destination_register() {
    let mut m = machine(
        ProgramBuilder::new(code![
            li(T9, at(5)),          // 0-1
            rd_rs(Jalr, S1, T9),    // 2: call at(5), $s1 = at(3)
            ri(Addiu, T0, ZERO, 1), // 3
            jump(J, at(6)),         // 4: to the end
            rs_only(Jr, S1),        // 5: return through $s1
        ])
        .build(),
    );
    step_n(&mut m, 3);
    assert_eq!(m.call_stack(), &[call(at(5), at(2), at(3), SP_INIT, 0)]);
    step_n(&mut m, 1);
    assert_eq!(m.cpu.pc, at(3));
    assert!(m.call_stack().is_empty(), "jr $s1 returned to the frame's return address");
    assert!(matches!(m.history.last().map(|r| &r.calls), Some(CallDelta::Popped(f)) if f.entry == at(5)));
}

#[test]
fn linking_branches_push_only_when_taken() {
    let mut m = machine(
        ProgramBuilder::new(code![
            ri(Addiu, T0, ZERO, -1), // 0
            br1(Bgezal, T0, 5),      // 1: not taken (but links)
            br1(Bltzal, ZERO, 4),    // 2: not taken
            br1(Bltzal, T0, 3),      // 3: taken → 7
            br1(Bgezal, ZERO, 2),    // 4: `bal`, taken → 7
            jump(J, at(9)),          // 5: to the end
            nop(),                   // 6
            rs_only(Jr, RA),         // 7
            nop(),                   // 8
        ])
        .build(),
    );
    step_n(&mut m, 2);
    assert_eq!(r(&m, RA), at(2), "bgezal linked although not taken");
    assert!(m.call_stack().is_empty());
    step_n(&mut m, 1);
    assert!(m.call_stack().is_empty());
    step_n(&mut m, 1);
    assert_eq!(m.call_stack(), &[call(at(7), at(3), at(4), SP_INIT, 0)]);
    step_n(&mut m, 1);
    assert!(m.call_stack().is_empty());
    step_n(&mut m, 1);
    assert_eq!(m.call_stack(), &[call(at(7), at(4), at(5), SP_INIT, 0)]);
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert!(m.call_stack().is_empty());
}

/// Delay slots on: the argument is set in the jal's delay slot and `$sp` is
/// restored in the jr's delay slot.
const DELAY_CALLS: &str = "
        .text
main:   li    $a0, 5
call:   jal   inc
        li    $a0, 41           # delay slot: the argument
back:   move  $s0, $v0
        li    $v0, 10
        syscall
inc:    addiu $sp, $sp, -8
        sw    $ra, 4($sp)
        addiu $v0, $a0, 1
        lw    $ra, 4($sp)
ret:    jr    $ra
        addiu $sp, $sp, 8       # delay slot: restores $sp
";

#[test]
fn with_delay_slots_calls_and_returns_take_effect_after_the_slot() {
    let mut m = assembled(DELAY_CALLS, delay_slot_config());
    let (call_site, back, inc, ret) = (label(&m, "call"), label(&m, "back"), label(&m, "inc"), label(&m, "ret"));
    assert_eq!(back, call_site + 8);
    step_n(&mut m, 2); // li, jal
    assert_eq!(m.cpu.pc, call_site + 4, "in the delay slot");
    assert!(m.call_stack().is_empty(), "the delay slot still runs in the caller");
    step_n(&mut m, 1); // li $a0, 41
    assert_eq!(m.cpu.pc, inc);
    assert_eq!(m.call_stack(), &[call(inc, call_site, back, SP_INIT, 41)], "the callee's argument, from the slot");
    assert_eq!(m.history.last().map(|r| &r.calls), Some(&CallDelta::Pushed));
    step_to(&mut m, ret);
    step_n(&mut m, 1); // jr $ra
    assert_eq!(m.call_stack().len(), 1, "still in the callee while its jr's delay slot runs");
    step_n(&mut m, 1); // addiu $sp, $sp, 8
    assert_eq!(m.cpu.pc, back);
    assert!(m.call_stack().is_empty(), "returned once the slot restored $sp");
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(r(&m, S0), 42);
    assert_eq!(m.deepest_call(), Some(DeepestCall { depth: 1, entry: inc }));
}

#[test]
fn an_interrupt_in_the_delay_slot_of_a_call_leaves_no_stale_frame() {
    // Delay slots on; a key typed right after the jal interrupts its delay
    // slot, so the handler returns to the jal (EPC, with Cause.BD), which
    // runs again.
    let program = ProgramBuilder::new(code![
        li(T0, crate::layout::RECEIVER_CONTROL), // 0-1
        ri(Addiu, T1, ZERO, 2),                  // 2
        ls(Sw, T1, 0, T0),                       // 3: keyboard interrupts on
        jump(Jal, at(8)),                        // 4
        nop(),                                   // 5: delay slot (interrupted)
        jump(J, at(11)),                         // 6: to the end
        nop(),                                   // 7
        rs_only(Jr, RA),                         // 8: the callee
        nop(),                                   // 9
        nop(),                                   // 10
    ])
    .handler(code![li(K0, crate::layout::RECEIVER_DATA), ls(Lw, K1, 0, K0), eret()])
    .build();
    let mut m = machine_with(program, delay_slot_config());
    step_n(&mut m, 5);
    assert_eq!(m.cpu.pc, at(5));
    m.mem.devices.push_key(b'k');
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::Interrupt));
    assert_eq!(m.cpu.cp0[14], at(4), "EPC = the jal");
    assert_eq!(m.call_stack().len(), 1);
    assert_eq!(m.call_stack()[0].kind, FrameKind::Exception { cause: ExceptionCause::Interrupt });
    step_n(&mut m, 4); // the handler, ending with eret
    assert_eq!(m.cpu.pc, at(4));
    assert!(m.call_stack().is_empty());
    step_n(&mut m, 2); // the jal again, and its delay slot
    assert_eq!(m.call_stack(), &[call(at(8), at(4), at(6), SP_INIT, 0)]);
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert!(m.call_stack().is_empty(), "{:?}", m.call_stack());
    assert_eq!(m.deepest_call().map(|d| d.depth), Some(1));
}

#[test]
fn without_delay_slots_the_same_calls_link_to_pc_plus_4() {
    let mut m = assembled(FACT, MachineConfig::default());
    let call0 = label(&m, "call0");
    step_n(&mut m, 2);
    assert_eq!(m.call_stack()[0].return_addr, call0 + 4);
}

#[test]
fn every_example_returns_from_every_call_it_makes() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for (name, delay_slots) in [("delay_slots", true), ("functions", false), ("fibonacci", false), ("factorial", false)]
    {
        let src = std::fs::read_to_string(dir.join(format!("{name}.asm"))).unwrap();
        let opts = AsmOptions {
            delay_slots,
            file_name: format!("{name}.asm"),
            base_dir: Some(dir.clone()),
            ..Default::default()
        };
        let program = assemble(&src, &opts).unwrap_or_else(|d| panic!("{name}: {d:?}"));
        let mut m = machine_with(program, MachineConfig { delay_slots, file_io: false, ..Default::default() });
        m.push_input("10\n10\n10\n");
        let outcome = m.run(5_000_000);
        assert_eq!(outcome, RunOutcome::Halted, "{name}: {:?}", m.status);
        assert!(matches!(m.status, Status::Halted(Halt::Exited { .. })), "{name}: {:?}", m.status);
        assert!(m.call_stack().is_empty(), "{name}: frames left at exit: {:?}", m.call_stack());
        assert!(m.deepest_call().is_some(), "{name} makes calls");
    }
}

/// Every example, with delay slots off and on: run up to `STEPS` steps (with
/// a no-op HI edit now and then, which still ends a division-by-zero mark),
/// then step back all the way; the call stack, execution counts and
/// division-by-zero mark come back exactly, step by step.
#[test]
fn stepping_back_through_every_example_restores_the_debugger_state() {
    const STEPS: usize = 20_000;
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".asm"))
        .collect();
    names.sort();
    assert!(names.len() > 10, "{names:?}");
    let mut frames_seen = 0;
    for name in &names {
        let src = std::fs::read_to_string(dir.join(name)).unwrap();
        for delay_slots in [false, true] {
            let opts =
                AsmOptions { delay_slots, file_name: name.clone(), base_dir: Some(dir.clone()), ..Default::default() };
            let Ok(program) = assemble(&src, &opts) else { continue };
            let config = MachineConfig { delay_slots, file_io: false, random_seed: Some(1), ..Default::default() };
            let mut m = machine_with(program, config);
            m.push_input("10\n7\nabc\n3\n");
            for &k in b"ab\n" {
                m.mem.devices.push_key(k);
            }
            let mut states = vec![DebugState::of(&m)];
            for i in 0..STEPS {
                if i % 997 == 996 {
                    m.edit_registers(&[(RegTarget::Hi, m.cpu.hi)]);
                    states.push(DebugState::of(&m));
                }
                // Halts that execute nothing and input waits record nothing.
                let recorded = m.history.len();
                let outcome = m.step();
                if m.history.len() > recorded {
                    frames_seen += m.call_stack().len();
                    states.push(DebugState::of(&m));
                }
                if !matches!(outcome, StepOutcome::Executed | StepOutcome::ExceptionTaken(_) | StepOutcome::Sleep(_)) {
                    break;
                }
            }
            let end = states.pop().unwrap();
            assert_eq!(DebugState::of(&m), end, "{name} (delay slots {delay_slots})");
            while let Some(state) = states.pop() {
                assert!(m.step_back(), "{name} (delay slots {delay_slots}): {} steps left", states.len() + 1);
                assert_eq!(DebugState::of(&m), state, "{name} (delay slots {delay_slots}), step {}", states.len());
            }
            assert!(!m.step_back(), "{name} (delay slots {delay_slots})");
        }
    }
    assert!(frames_seen > 0, "the examples make calls");
}

#[test]
fn exceptions_push_a_frame_that_eret_pops() {
    let mut m = machine(
        ProgramBuilder::new(code![
            li(T0, 0x7FFF_FFFF),    // 0-1
            r3(Add, T1, T0, T0),    // 2: overflow
            ri(Addiu, S0, ZERO, 1), // 3
        ])
        .handler(skip_handler())
        .build(),
    );
    step_n(&mut m, 2);
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::Overflow));
    let exception = CallFrame {
        entry: EXCEPTION_HANDLER,
        call_site: at(2),
        return_addr: at(2),
        sp_at_call: SP_INIT,
        args: [0; 4],
        kind: FrameKind::Exception { cause: ExceptionCause::Overflow },
    };
    assert_eq!(m.call_stack(), &[exception]);
    assert_eq!(m.deepest_call(), None, "an exception frame is not a call");
    step_n(&mut m, 3); // mfc0, addiu, mtc0
    assert_eq!(m.call_stack().len(), 1);
    step_n(&mut m, 1); // eret
    assert!(m.call_stack().is_empty());
    assert!(m.step_back());
    assert_eq!(m.call_stack(), &[exception], "step-back puts the frame back");
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert!(m.call_stack().is_empty());

    // Interrupts too.
    let mut m = machine(software_interrupt_program(None).build());
    step_n(&mut m, 3);
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::Interrupt));
    let frame = m.call_stack()[0];
    assert_eq!((frame.entry, frame.call_site, frame.return_addr), (EXCEPTION_HANDLER, at(3), at(3)));
    assert_eq!(frame.kind, FrameKind::Exception { cause: ExceptionCause::Interrupt });
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert!(m.call_stack().is_empty());

    // Without a handler the program halts and nothing is pushed.
    let mut m = machine(ProgramBuilder::new(code![li(T0, 0x7FFF_FFFF), r3(Add, T1, T0, T0)]).build());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert!(m.call_stack().is_empty());
}

#[test]
fn eret_pops_its_exception_frame_and_every_frame_above_it() {
    let handler = code![
        cop0(Mfc0, K0, 14),
        ri(Addiu, K0, K0, 4),
        cop0(Mtc0, K0, 14),
        jump(Jal, EXCEPTION_HANDLER + 20), // the handler calls a routine...
        nop(),
        eret(), // ...that returns from the exception itself
    ];
    let mut m = machine(ProgramBuilder::new(code![brk(0), ri(Addiu, S0, ZERO, 1)]).handler(handler).build());
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::Breakpoint));
    step_n(&mut m, 4);
    let kinds: Vec<FrameKind> = m.call_stack().iter().map(|f| f.kind).collect();
    assert_eq!(kinds, [FrameKind::Exception { cause: ExceptionCause::Breakpoint }, FrameKind::Call]);
    step_n(&mut m, 1); // eret
    assert_eq!(m.cpu.pc, at(1));
    assert!(m.call_stack().is_empty());
    assert!(matches!(m.history.last().map(|r| &r.calls), Some(CallDelta::PoppedMany(f)) if f.len() == 2));
    assert!(m.step_back());
    assert_eq!(m.call_stack().len(), 2);
}

#[test]
fn returns_that_match_no_frame_change_nothing() {
    // `jr $ra` from main, which no call entered.
    let mut m = assembled(RETURN_FROM_MAIN, MachineConfig::default());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert!(m.call_stack().is_empty());

    // A jump table (`jr $t0`) inside a call leaves the frame alone.
    let mut m = machine(
        ProgramBuilder::new(code![
            jump(Jal, at(3)), // 0: frame returning to 1
            jump(J, at(8)),   // 1: to the end
            nop(),            // 2
            li(T0, at(6)),    // 3-4
            rs_only(Jr, T0),  // 5: a jump, not a return
            rs_only(Jr, RA),  // 6: the return
            nop(),            // 7
        ])
        .build(),
    );
    step_n(&mut m, 3);
    assert_eq!(m.cpu.pc, at(5));
    step_n(&mut m, 1);
    assert_eq!(m.call_stack().len(), 1, "jr $t0 matched no frame");
    step_n(&mut m, 1);
    assert!(m.call_stack().is_empty());

    // A return with a smaller $sp than at the call (a deeper activation
    // returning to the same address) does not pop the frame.
    let mut m = machine(
        ProgramBuilder::new(code![
            jump(Jal, at(3)),      // 0: frame returning to 1, $sp = SP_INIT
            jump(J, at(6)),        // 1: to the end
            nop(),                 // 2
            ri(Addiu, SP, SP, -8), // 3
            rs_only(Jr, RA),       // 4: to 1 with $sp = SP_INIT - 8
            nop(),                 // 5
        ])
        .build(),
    );
    step_n(&mut m, 3);
    assert_eq!(m.cpu.pc, at(1));
    assert_eq!(m.call_stack().len(), 1);
}

#[test]
fn a_non_local_return_pops_every_frame_above_its_target() {
    let mut m = machine(
        ProgramBuilder::new(code![
            jump(Jal, at(4)),       // 0: A, returning to 1
            ri(Addiu, S0, ZERO, 7), // 1
            jump(J, at(11)),        // 2: to the end
            nop(),                  // 3
            jump(Jal, at(6)),       // 4: A calls B, returning to 5
            nop(),                  // 5
            li(T0, at(1)),          // 6-7: B returns straight to A's caller
            rs_only(Jr, T0),        // 8
            nop(),                  // 9
            nop(),                  // 10
        ])
        .build(),
    );
    step_n(&mut m, 4);
    assert_eq!(m.call_stack().iter().map(|f| f.entry).collect::<Vec<_>>(), [at(4), at(6)]);
    let before = m.call_stack().to_vec();
    step_n(&mut m, 1);
    assert_eq!(m.cpu.pc, at(1));
    assert!(m.call_stack().is_empty(), "both frames popped");
    assert!(m.step_back());
    assert_eq!(m.call_stack(), before.as_slice());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(r(&m, S0), 7);
}

#[test]
fn returns_pop_frames_with_the_history_off() {
    let config = MachineConfig { history_limit: 0, ..MachineConfig::default() };
    let mut m = assembled(FACT, config);
    assert_eq!(m.run(10_000), RunOutcome::Halted);
    assert!(m.call_stack().is_empty());
    assert_eq!(m.deepest_call().map(|d| d.depth), Some(4));
}

#[test]
fn the_call_stack_keeps_at_most_its_cap_and_counts_the_rest() {
    // `jal` to itself: one more frame every step.
    let config = MachineConfig { history_limit: 8, trace_capacity: 4, ..MachineConfig::default() };
    let mut m = machine_with(ProgramBuilder::new(code![jump(Jal, at(0))]).build(), config);
    assert_eq!(m.run(CALL_STACK_CAP as u64 + 5), RunOutcome::Budget);
    assert_eq!(m.call_stack().len(), CALL_STACK_CAP);
    assert_eq!(m.call_stack_dropped(), 5);
    assert_eq!(m.deepest_call().map(|d| d.depth), Some(CALL_STACK_CAP));
    for dropped in (0..5).rev() {
        assert!(m.step_back());
        assert_eq!((m.call_stack().len(), m.call_stack_dropped()), (CALL_STACK_CAP, dropped));
    }
    assert!(m.step_back());
    assert_eq!((m.call_stack().len(), m.call_stack_dropped()), (CALL_STACK_CAP - 1, 0));
    m.reset();
    assert_eq!((m.call_stack().len(), m.call_stack_dropped()), (0, 0));
}

// ===================================================================== deepest call

/// is_even(3) → is_odd(2) → is_even(1) → is_odd(0).
const MUTUAL: &str = "
        .text
main:   li   $a0, 3
        jal  is_even
        move $s0, $v0
        li   $v0, 10
        syscall
is_even: addi $sp, $sp, -8
        sw   $ra, 4($sp)
        beqz $a0, even_yes
        addi $a0, $a0, -1
        jal  is_odd
        j    even_out
even_yes: li $v0, 1
even_out: lw $ra, 4($sp)
        addi $sp, $sp, 8
        jr   $ra
is_odd: addi $sp, $sp, -8
        sw   $ra, 4($sp)
        beqz $a0, odd_no
        addi $a0, $a0, -1
        jal  is_even
        j    odd_out
odd_no: li   $v0, 0
odd_out: lw  $ra, 4($sp)
        addi $sp, $sp, 8
        jr   $ra
";

#[test]
fn deepest_call_records_the_high_water_mark() {
    let mut m = assembled(MUTUAL, MachineConfig::default());
    let is_odd = label(&m, "is_odd");
    assert_eq!(m.deepest_call(), None);
    assert_eq!(m.run(10_000), RunOutcome::Halted);
    assert_eq!(r(&m, S0), 0, "3 is odd");
    assert_eq!(m.deepest_call(), Some(DeepestCall { depth: 4, entry: is_odd }), "is_odd(0) was innermost");
    while m.step_back() {}
    assert_eq!(m.deepest_call(), Some(DeepestCall { depth: 4, entry: is_odd }), "not lowered by step-back");
    m.reset();
    assert_eq!(m.deepest_call(), None);

    let mut m = assembled(FACT, MachineConfig::default());
    let fact = label(&m, "fact");
    m.run(10_000);
    assert_eq!(m.deepest_call(), Some(DeepestCall { depth: 4, entry: fact }));
}

// ===================================================================== execution counts

fn loop_program() -> Program {
    ProgramBuilder::new(code![
        ri(Addiu, T0, ZERO, 0), // 0
        ri(Addiu, T1, ZERO, 3), // 1
        ri(Addiu, T0, T0, 1),   // 2: loop
        br2(Bne, T0, T1, -2),   // 3
        nop(),                  // 4
    ])
    .build()
}

#[test]
fn execution_counts_follow_steps_and_step_back() {
    let mut m = machine(loop_program());
    assert_eq!(m.exec_counts().count(), 0);
    assert_eq!(m.run(100), RunOutcome::Halted);
    let expected = vec![(at(0), 1), (at(1), 1), (at(2), 3), (at(3), 3), (at(4), 1)];
    assert_eq!(m.exec_counts().collect::<Vec<_>>(), expected);
    assert_eq!(m.exec_counts().map(|(_, n)| n).sum::<u64>(), m.stats.instructions);
    assert_eq!(m.exec_count(at(2)), 3);
    assert_eq!(m.exec_count(at(5)), 0, "past the program");
    assert_eq!(m.exec_count(DATA_BASE), 0);
    for offset in 1..4 {
        assert_eq!(m.exec_count(at(2) + offset), 0, "not an instruction address");
    }

    // Step-back takes executions back; stepping forward again adds them.
    assert!(m.step_back() && m.step_back());
    assert_eq!((m.exec_count(at(4)), m.exec_count(at(3))), (0, 2));
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(m.exec_counts().collect::<Vec<_>>(), expected);

    m.reset();
    assert_eq!(m.exec_counts().count(), 0);
    assert_eq!(m.exec_count(at(2)), 0);

    // With the history off the counts are the same.
    let mut m = machine_with(loop_program(), MachineConfig { history_limit: 0, ..MachineConfig::default() });
    m.run(100);
    assert_eq!(m.exec_counts().collect::<Vec<_>>(), expected);
}

#[test]
fn execution_counts_include_faulting_instructions_but_not_interrupts() {
    // A faulting instruction counts as executed, like `stats.instructions`.
    let mut m = machine(ProgramBuilder::new(code![li(T0, 0x7FFF_FFFF), r3(Add, T1, T0, T0)]).build());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(m.exec_count(at(2)), 1);

    // An interrupt is not an instruction; the handler's instructions count.
    let mut m = machine(software_interrupt_program(None).build());
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(m.stats.interrupts, 1);
    assert_eq!(m.exec_counts().map(|(_, n)| n).sum::<u64>(), m.stats.instructions);
    assert_eq!(m.exec_count(EXCEPTION_HANDLER), 1);
    assert_eq!(m.exec_count(at(3)), 1, "the interrupted instruction ran once, after eret");
}

// ===================================================================== debugger edits

#[test]
fn register_edits_are_undone_before_instructions() {
    let mut m = machine(ProgramBuilder::new(code![ri(Addiu, T0, ZERO, 1), ri(Addiu, T1, ZERO, 2), nop()]).build());
    step_n(&mut m, 1);
    let (stats, trace) = (m.stats, m.trace.len());
    m.edit_registers(&[(RegTarget::Gpr(T0 as u8), 99), (RegTarget::Hi, 5), (RegTarget::Fpr(3), 0x4000_0000)]);
    assert_eq!((r(&m, T0), m.cpu.hi, m.cpu.fpr[3]), (99, 5, 0x4000_0000));
    assert_eq!(m.history.len(), 2, "one record for the whole edit");
    assert!(m.history.last().unwrap().edit);
    assert_eq!((m.stats, m.trace.len()), (stats, trace), "an edit is not a step");
    assert_eq!(m.stats.instructions, 1);

    // The edit runs into the next step...
    step_n(&mut m, 1);
    assert_eq!(r(&m, T0), 99);
    // ...and step-back undoes the step, then the edit, then the instruction.
    assert!(m.step_back());
    assert_eq!((m.cpu.pc, r(&m, T0), m.stats.instructions), (at(1), 99, 1));
    assert!(m.step_back());
    assert_eq!((m.cpu.pc, r(&m, T0), m.cpu.hi, m.cpu.fpr[3]), (at(1), 1, 0, 0));
    assert_eq!((m.stats, m.trace.len()), (stats, trace));
    assert!(m.step_back());
    assert_eq!((m.cpu.pc, r(&m, T0)), (at(0), 0));
    assert!(!m.step_back());
}

#[test]
fn edits_leave_the_status_alone() {
    let mut m = machine(ProgramBuilder::new(code![nop()]).build());
    assert_eq!(m.run(10), RunOutcome::Halted);
    let status = m.status.clone();
    m.edit_registers(&[(RegTarget::Pc, at(0))]);
    assert_eq!((m.status.clone(), m.cpu.pc), (status.clone(), at(0)));
    assert!(m.step_back());
    assert_eq!((m.status.clone(), m.cpu.pc), (status, at(1)), "undoing the edit keeps the machine halted");
}

#[test]
fn edits_make_no_record_with_the_history_off() {
    let config = MachineConfig { history_limit: 0, ..MachineConfig::default() };
    let mut m = machine_with(ProgramBuilder::new(code![nop()]).build(), config);
    m.edit_registers(&[(RegTarget::Gpr(T0 as u8), 7), (RegTarget::Lo, 3), (RegTarget::Fcc(2), 1)]);
    m.edit_memory(DATA_BASE, &[1, 2, 3]);
    assert_eq!((r(&m, T0), m.cpu.lo, m.cpu.fcc(2)), (7, 3, true));
    assert_eq!(m.mem.peek_u32(DATA_BASE), 0x0003_0201);
    assert!(!m.can_step_back());
}

#[test]
fn memory_edits_are_undoable() {
    let mut m = machine(ProgramBuilder::new(code![ri(Addiu, T0, ZERO, 1), ri(Addiu, T1, ZERO, 2)]).build());
    assert!(!m.mem.is_mapped(DATA_BASE));
    let generation = m.mem.generation();
    m.edit_memory(DATA_BASE + 2, &[0xAA, 0xBB]);
    assert_eq!(m.mem.peek_u32(DATA_BASE), 0xBBAA_0000);
    assert!(m.mem.generation() > generation, "views see the change");
    assert!(m.step_back());
    assert_eq!(m.mem.peek_u32(DATA_BASE), 0);
    assert!(!m.mem.is_mapped(DATA_BASE), "the page the edit created is gone again");

    // Edited code is what executes; undoing the edit restores the original.
    step_n(&mut m, 1);
    m.edit_memory(at(1), &ri(Addiu, T1, ZERO, 7).to_le_bytes());
    step_n(&mut m, 1);
    assert_eq!(r(&m, T1), 7);
    assert!(m.step_back() && m.step_back());
    assert_eq!(m.mem.peek_u32(at(1)), ri(Addiu, T1, ZERO, 2));
    step_n(&mut m, 1);
    assert_eq!(r(&m, T1), 2);

    // Device registers: writing the transmitter prints, undo removes it.
    let mut m = machine(ProgramBuilder::new(code![nop()]).build());
    m.edit_memory(TRANSMITTER_DATA, b"Z");
    assert_eq!(m.mem.devices.display_text(), "Z");
    assert!(m.step_back());
    assert_eq!(m.mem.devices.display_text(), "");
    assert!(m.mem.devices.transmitter_ready());
}

// ===================================================================== dialog replay

/// InputDialogInt, ConfirmDialog, then a MessageDialog.
fn dialog_program() -> Program {
    ProgramBuilder::new(code![
        li(A0, DATA_BASE),       // 0-1
        ri(Addiu, V0, ZERO, 51), // 2
        syscall(),               // 3: InputDialogInt
        r3(Addu, S0, A0, ZERO),  // 4
        li(A0, DATA_BASE),       // 5-6
        ri(Addiu, V0, ZERO, 50), // 7
        syscall(),               // 8: ConfirmDialog
        r3(Addu, S1, A0, ZERO),  // 9
        li(A0, DATA_BASE),       // 10-11
        ri(Addiu, A1, ZERO, 1),  // 12
        ri(Addiu, V0, ZERO, 55), // 13
        syscall(),               // 14: MessageDialog
        ri(Addiu, S2, ZERO, 1),  // 15
    ])
    .data(DATA_BASE, b"Q?\0")
    .build()
}

/// Run `dialog_program` answering 42, No and OK; returns the machine.
fn answered_dialogs() -> Machine {
    let mut m = machine(dialog_program());
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    m.respond_dialog(DialogResponse::Input(Some("42".into())));
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    m.respond_dialog(DialogResponse::Confirm(ConfirmChoice::No));
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    m.respond_dialog(DialogResponse::Ack);
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!((r(&m, S0), r(&m, S1), r(&m, S2)), (42, 1, 1));
    m
}

#[test]
fn stepping_back_over_dialogs_replays_their_answers() {
    let mut m = answered_dialogs();
    assert!(m.replay_answers().is_empty());
    while m.step_back() {}
    assert_eq!(
        m.replay_answers(),
        &[DialogResponse::Ack, DialogResponse::Confirm(ConfirmChoice::No), DialogResponse::Input(Some("42".into()))],
        "the next answer needed last"
    );
    // Forward again without being asked.
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!((r(&m, S0), r(&m, S1), r(&m, S2)), (42, 1, 1));
    assert!(m.replay_answers().is_empty());

    // Stepping back over one dialog and forward again replays just that one.
    let mut m = answered_dialogs();
    step_back_to(&mut m, at(8));
    assert_eq!(m.replay_answers().len(), 2);
    assert_eq!(m.step(), StepOutcome::Executed, "the confirm dialog takes its old answer");
    assert_eq!(r(&m, A0), 1);
    // A reset forgets the answers.
    m.reset();
    assert!(m.replay_answers().is_empty());
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
}

/// Step back until the PC is `addr`.
fn step_back_to(m: &mut Machine, addr: u32) {
    while m.cpu.pc != addr {
        assert!(m.step_back(), "never got back to 0x{addr:08x}");
    }
}

#[test]
fn new_answers_or_input_drop_the_replay() {
    // New console input means the run has gone another way.
    let mut m = answered_dialogs();
    step_back_to(&mut m, at(3));
    assert_eq!(m.replay_answers().len(), 3);
    m.push_input("");
    assert_eq!(m.replay_answers().len(), 3, "no text, no change");
    m.push_input("7\n");
    assert!(m.replay_answers().is_empty());
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    assert!(matches!(m.pending_request(), Some(IoRequest::InputInt { .. })));

    // An answer that differs from the next replayed one drops them all; an
    // equal one takes its place.
    let mut m = answered_dialogs();
    step_back_to(&mut m, at(3));
    m.status = Status::WaitingForInput(IoRequest::InputInt { message: "Q?".into() });
    m.respond_dialog(DialogResponse::Input(Some("42".into())));
    assert_eq!(m.replay_answers().len(), 2, "the same answer: the replay continues");
    m.status = Status::WaitingForInput(IoRequest::Confirm { message: "Q?".into() });
    m.respond_dialog(DialogResponse::Confirm(ConfirmChoice::Yes));
    assert!(m.replay_answers().is_empty(), "a different answer");

    // A dialog of another kind than the next answer asks the user.
    let mut m = answered_dialogs();
    step_back_to(&mut m, at(3));
    m.edit_registers(&[(RegTarget::Gpr(V0 as u8), 50)]); // ConfirmDialog instead of InputDialogInt
    assert_eq!(m.step(), StepOutcome::NeedsInput);
    assert!(matches!(m.pending_request(), Some(IoRequest::Confirm { .. })));
    assert!(m.replay_answers().is_empty());

    // The answers can also be dropped on purpose.
    let mut m = answered_dialogs();
    step_back_to(&mut m, at(3));
    m.clear_dialog_replay();
    assert_eq!(m.step(), StepOutcome::NeedsInput);
}

// ===================================================================== division by zero

#[test]
fn division_by_zero_is_reported_once_per_execution() {
    let mut m = machine(
        ProgramBuilder::new(code![
            ri(Addiu, T1, ZERO, 7), // 0
            r2(Mult, T1, T1),       // 1: HI:LO = 49
            r2(Div, T1, ZERO),      // 2: by zero
            r2(Divu, T1, ZERO),     // 3: by zero
            mf(Mflo, T2),           // 4: reads LO, writes neither
            r2(Mult, T1, T1),       // 5: writes HI/LO
            r2(Div, T1, ZERO),      // 6: by zero
            nop(),                  // 7
        ])
        .build(),
    );
    step_n(&mut m, 2);
    m.drain_events();
    let marks: Vec<Option<u32>> = (2..8)
        .map(|_| {
            m.step();
            m.last_div_by_zero()
        })
        .collect();
    assert_eq!(marks, [Some(at(2)), Some(at(3)), Some(at(3)), None, Some(at(6)), Some(at(6))]);
    assert_eq!((m.cpu.hi, m.cpu.lo, r(&m, T2)), (0, 49, 49), "HI and LO unchanged, as in MARS");
    let events = m.drain_events();
    let div_events: Vec<&MachineEvent> =
        events.iter().filter(|e| matches!(e, MachineEvent::DivByZero { .. })).collect();
    assert_eq!(
        div_events,
        [
            &MachineEvent::DivByZero { pc: at(2) },
            &MachineEvent::DivByZero { pc: at(3) },
            &MachineEvent::DivByZero { pc: at(6) }
        ]
    );
    assert!(!events.iter().any(|e| matches!(e, MachineEvent::Info(_))), "never an Info message: {events:?}");

    // Step-back restores the mark of each earlier step.
    for expected in [Some(at(6)), Some(at(6)), None, Some(at(3)), Some(at(3)), Some(at(2))] {
        assert_eq!(m.last_div_by_zero(), expected, "at 0x{:08x}", m.cpu.pc);
        assert!(m.step_back());
    }
    assert_eq!(m.cpu.pc, at(2));
    assert_eq!(m.last_div_by_zero(), None);

    // A loop dividing by zero reports every execution.
    let mut m = machine(
        ProgramBuilder::new(code![
            ri(Addiu, T0, ZERO, 3), // 0
            r2(Div, T1, ZERO),      // 1
            ri(Addiu, T0, T0, -1),  // 2
            br2(Bne, T0, ZERO, -3), // 3
        ])
        .build(),
    );
    assert_eq!(m.run(100), RunOutcome::Halted);
    assert_eq!(
        m.drain_events().iter().filter(|e| matches!(e, MachineEvent::DivByZero { pc } if *pc == at(1))).count(),
        3
    );
    assert_eq!(m.last_div_by_zero(), Some(at(1)));
    m.reset();
    assert_eq!(m.last_div_by_zero(), None);
}

#[test]
fn editing_hi_or_lo_ends_the_division_by_zero_mark() {
    let mut m = machine(ProgramBuilder::new(code![r2(Div, T1, ZERO), nop()]).build());
    step_n(&mut m, 1);
    assert_eq!(m.last_div_by_zero(), Some(at(0)));
    m.edit_registers(&[(RegTarget::Gpr(T0 as u8), 1)]);
    assert_eq!(m.last_div_by_zero(), Some(at(0)), "other registers do not matter");
    m.edit_registers(&[(RegTarget::Lo, 1)]);
    assert_eq!(m.last_div_by_zero(), None);
    assert!(m.step_back());
    assert_eq!(m.last_div_by_zero(), Some(at(0)), "undoing the edit restores the mark");
}

// ===================================================================== key queue cap

#[test]
fn the_key_queue_is_unbounded_unless_the_cap_is_on() {
    let mut m = machine(ProgramBuilder::new(code![nop()]).build());
    for i in 0..100u8 {
        m.mem.devices.push_key(i);
    }
    assert_eq!((m.mem.devices.queued_keys().len(), m.mem.devices.dropped_keys()), (100, 0));
    assert_eq!(m.mem.devices.key_queue_cap(), None);

    let config = MachineConfig { key_queue_cap: Some(Devices::KEY_QUEUE_CAP), ..MachineConfig::default() };
    let mut m = machine_with(ProgramBuilder::new(code![nop(), nop()]).build(), config);
    for i in 0..20u8 {
        m.mem.devices.push_key(b'a' + i);
    }
    assert_eq!(m.mem.devices.queued_keys(), b"abcdefghijklmnop", "the first 16 keys are kept");
    assert_eq!(m.mem.devices.dropped_keys(), 4);
    // Once a key reaches the receiver there is room for one more.
    step_n(&mut m, 1);
    assert!(m.mem.devices.receiver_ready());
    m.mem.devices.push_key(b'q');
    m.mem.devices.push_key(b'r');
    assert_eq!((m.mem.devices.queued_keys().len(), m.mem.devices.dropped_keys()), (16, 5));
    m.mem.devices.clear_queued_keys();
    assert_eq!((m.mem.devices.queued_keys().len(), m.mem.devices.dropped_keys()), (0, 0));

    // Reset clears the count and keeps the cap; set_config changes it at once.
    for _ in 0..20 {
        m.mem.devices.push_key(b'x');
    }
    m.reset();
    assert_eq!((m.mem.devices.queued_keys().len(), m.mem.devices.dropped_keys()), (0, 0));
    assert_eq!(m.mem.devices.key_queue_cap(), Some(16));
    m.set_config(MachineConfig { key_queue_cap: None, ..m.config.clone() });
    for _ in 0..20 {
        m.mem.devices.push_key(b'x');
    }
    assert_eq!((m.mem.devices.queued_keys().len(), m.mem.devices.dropped_keys()), (20, 0));
}
