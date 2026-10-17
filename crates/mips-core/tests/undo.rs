//! Step-back (undo history): running N steps and stepping back N times must
//! restore exactly the earlier state - registers, memory, devices, console,
//! input, syscall state, statistics and status.

mod common;

use common::{End, Setup, load_program, memory_image, run_to_end};
use mips_core::cpu::CpuState;
use mips_core::machine::Status;
use mips_core::mmio::Devices;
use mips_core::syscalls::SysState;
use mips_core::trace::Stats;
use mips_core::{Machine, MachineConfig, StepOutcome};
use std::collections::BTreeMap;

/// Everything step-back promises to restore.
#[derive(Clone, Debug, PartialEq)]
struct Snapshot {
    cpu: CpuState,
    stats: Stats,
    status: Status,
    console: String,
    pending_input: String,
    sys: SysState,
    devices: Devices,
    memory: BTreeMap<u32, u8>,
    /// Mapped pages: step-back also unmaps the pages a step created.
    pages: Vec<u32>,
    trace_len: usize,
}

impl Snapshot {
    fn of(m: &Machine) -> Self {
        Self {
            cpu: m.cpu,
            stats: m.stats,
            status: m.status.clone(),
            console: m.console.text().to_string(),
            pending_input: m.input.pending(),
            sys: m.sys.clone(),
            devices: m.mem.devices.clone(),
            memory: memory_image(m),
            pages: m.mem.page_bases(),
            trace_len: m.trace.len(),
        }
    }

    /// Names of the parts that differ, with details, for readable failures.
    fn differences(&self, other: &Snapshot) -> Vec<String> {
        let mut out = Vec::new();
        if self.cpu != other.cpu {
            let mut d = Vec::new();
            for i in 0..32 {
                if self.cpu.gpr[i] != other.cpu.gpr[i] {
                    d.push(format!("${}: 0x{:08x} vs 0x{:08x}", i, self.cpu.gpr[i], other.cpu.gpr[i]));
                }
            }
            for (name, a, b) in [
                ("pc", self.cpu.pc, other.cpu.pc),
                ("npc", self.cpu.npc, other.cpu.npc),
                ("hi", self.cpu.hi, other.cpu.hi),
                ("lo", self.cpu.lo, other.cpu.lo),
            ] {
                if a != b {
                    d.push(format!("{name}: 0x{a:08x} vs 0x{b:08x}"));
                }
            }
            if self.cpu.cp0 != other.cpu.cp0 {
                d.push("cp0 registers".into());
            }
            if self.cpu.fpr != other.cpu.fpr || self.cpu.fcc != other.cpu.fcc {
                d.push("FP registers or flags".into());
            }
            if self.cpu.in_delay_slot != other.cpu.in_delay_slot || self.cpu.ll_bit != other.cpu.ll_bit {
                d.push("delay-slot or link bit".into());
            }
            out.push(format!("cpu ({})", d.join(", ")));
        }
        if self.stats != other.stats {
            out.push(format!("stats: {:?} vs {:?}", self.stats, other.stats));
        }
        if self.status != other.status {
            out.push(format!("status: {:?} vs {:?}", self.status, other.status));
        }
        if self.console != other.console {
            out.push(format!("console: {:?} vs {:?}", self.console, other.console));
        }
        if self.pending_input != other.pending_input {
            out.push(format!("input: {:?} vs {:?}", self.pending_input, other.pending_input));
        }
        if self.sys != other.sys {
            out.push(format!("syscall state: {:?} vs {:?}", self.sys, other.sys));
        }
        if self.devices != other.devices {
            out.push(format!("devices: {:?} vs {:?}", self.devices, other.devices));
        }
        if self.memory != other.memory {
            let changed: Vec<String> = self
                .memory
                .keys()
                .chain(other.memory.keys())
                .filter(|a| self.memory.get(a) != other.memory.get(a))
                .take(8)
                .map(|a| format!("0x{a:08x}"))
                .collect();
            out.push(format!("memory at {}", changed.join(", ")));
        }
        if self.pages != other.pages {
            let hex = |pages: &[u32]| pages.iter().map(|p| format!("0x{p:08x}")).collect::<Vec<_>>().join(" ");
            out.push(format!("mapped pages: [{}] vs [{}]", hex(&self.pages), hex(&other.pages)));
        }
        if self.trace_len != other.trace_len {
            out.push(format!("trace length: {} vs {}", self.trace_len, other.trace_len));
        }
        out
    }
}

/// A program touching every kind of undoable state: console input and
/// output, data memory, the heap pointer, FP registers and flags, HI/LO, the
/// random generator, an MMIO device and a handled exception.
const UNDO_PROGRAM: &str = r#"
        .data
buf:    .space  16
msg:    .asciiz "hi\n"
        .text
main:   li      $v0, 5              # read_int: consumes and echoes "6\n"
        syscall
        move    $s0, $v0
        la      $t0, buf
        sw      $s0, 0($t0)
        sb      $s0, 5($t0)
        li      $v0, 4
        la      $a0, msg
        syscall
        li      $a0, 12
        li      $v0, 9              # sbrk moves the heap pointer
        syscall
        sw      $s0, 0($v0)
        li.s    $f0, 1.5
        mul.s   $f1, $f0, $f0
        c.lt.s  $f0, $f1
        mult    $s0, $s0
        mflo    $s1
        li      $v0, 40             # seed and draw a random number
        li      $a0, 0
        li      $a1, 7
        syscall
        li      $v0, 42
        li      $a0, 0
        li      $a1, 100
        syscall
        move    $s2, $a0
        lui     $t1, 0xffff
        li      $t2, 'X'
        sw      $t2, 12($t1)        # write a character to the MMIO display
        li      $t3, 0x7fffffff
        addi    $t4, $t3, 1         # overflow, handled below
        li      $v0, 1
        move    $a0, $s1
        syscall
        li      $v0, 10
        syscall
        .ktext  0x80000180
        mfc0    $k0, $14
        addiu   $k0, $k0, 4
        mtc0    $k0, $14
        eret
"#;

/// Step one instruction at a time until the program halts, recording the
/// state before the first step and after every step.
fn record_all_states(m: &mut Machine) -> Vec<Snapshot> {
    let mut states = vec![Snapshot::of(m)];
    loop {
        let outcome = m.step();
        match outcome {
            StepOutcome::Executed | StepOutcome::ExceptionTaken(_) | StepOutcome::Sleep(_) => {}
            StepOutcome::Halted => {
                states.push(Snapshot::of(m));
                return states;
            }
            other => panic!("unexpected step outcome {other:?} after {} steps\n{}", states.len(), common::describe(m)),
        }
        states.push(Snapshot::of(m));
        assert!(states.len() < 100_000, "the program did not halt");
    }
}

fn step_back_through(m: &mut Machine, states: &[Snapshot]) {
    for (i, expected) in states.iter().enumerate().rev().skip(1) {
        assert!(m.step_back(), "step back to state {i} of {}", states.len() - 1);
        let now = Snapshot::of(m);
        if now != *expected {
            panic!(
                "after stepping back to state {i}, these differ (now vs expected):\n  {}",
                now.differences(expected).join("\n  ")
            );
        }
    }
    assert!(!m.can_step_back());
    assert!(!m.step_back(), "nothing left to undo");
}

#[test]
fn stepping_back_restores_every_earlier_state() {
    let mut m = load_program(&Setup::default().with_input("6\n"), UNDO_PROGRAM);
    let states = record_all_states(&mut m);
    assert!(m.is_halted());
    assert_eq!(m.console.text(), "6\nhi\n36");
    assert_eq!(m.mem.devices.display_text(), "X");
    step_back_through(&mut m, &states);
    assert_eq!(m.status, Status::Ready);
    assert_eq!(m.input.pending(), "6\n", "consumed input went back into the buffer");
}

#[test]
fn run_n_then_step_back_n_returns_to_the_start() {
    for n in [1u64, 2, 5, 17, 40] {
        let mut m = load_program(&Setup::default().with_input("6\n"), UNDO_PROGRAM);
        let start = Snapshot::of(&m);
        let before = m.stats.instructions;
        let _ = m.run(n);
        let executed = m.history.len();
        assert!(executed as u64 >= (m.stats.instructions - before), "every executed instruction is recorded");
        for _ in 0..executed {
            assert!(m.step_back());
        }
        let now = Snapshot::of(&m);
        assert!(
            now == start,
            "run({n}) + {executed} step-backs differ from the start:\n  {}",
            now.differences(&start).join("\n  ")
        );
    }
}

#[test]
fn replaying_after_step_back_gives_the_same_result() {
    let mut m = load_program(&Setup::default().with_input("6\n"), UNDO_PROGRAM);
    assert_eq!(run_to_end(&mut m, 10_000), End::Halted(mips_core::Halt::Exited { code: 0 }));
    let first = Snapshot::of(&m);
    while m.step_back() {}
    assert_eq!(run_to_end(&mut m, 10_000), End::Halted(mips_core::Halt::Exited { code: 0 }));
    let second = Snapshot::of(&m);
    assert!(first == second, "replay differs:\n  {}", second.differences(&first).join("\n  "));
}

#[test]
fn stepping_back_from_a_halt_makes_the_machine_runnable_again() {
    let mut m = load_program(&Setup::default(), "li $t0, 1\nli $v0, 10\nsyscall\n");
    assert_eq!(run_to_end(&mut m, 100), End::Halted(mips_core::Halt::Exited { code: 0 }));
    assert!(m.step_back());
    assert!(m.is_runnable());
    assert_eq!(m.cpu.pc, 0x0040_0008, "back on the exit syscall");
    assert_eq!(m.step(), StepOutcome::Halted);
}

#[test]
fn history_is_bounded_by_the_configured_limit() {
    let setup = Setup { config: MachineConfig { history_limit: 3, ..Setup::default().config }, ..Setup::default() };
    let mut m = load_program(&setup, "loop: addi $t0, $t0, 1\nj loop\n");
    assert_eq!(m.run(10), mips_core::RunOutcome::Budget);
    assert_eq!(m.history.len(), 3);
    for _ in 0..3 {
        assert!(m.step_back());
    }
    assert!(!m.step_back(), "older steps were forgotten");
    assert_eq!(m.stats.instructions, 7);
}

#[test]
fn history_can_be_disabled() {
    let setup = Setup { config: MachineConfig { history_limit: 0, ..Setup::default().config }, ..Setup::default() };
    let mut m = load_program(&setup, "li $t0, 1\nli $t1, 2\n");
    assert_eq!(m.step(), StepOutcome::Executed);
    assert!(!m.can_step_back());
    assert!(!m.step_back());
    assert_eq!(common::reg(&m, "$t0"), 1);
}

#[test]
fn a_blocked_read_is_not_recorded() {
    let mut m = load_program(&Setup::default(), "li $t0, 3\nli $v0, 5\nsyscall\n");
    assert_eq!(run_to_end(&mut m, 100), End::Blocked(mips_core::IoRequest::ReadInt));
    assert_eq!(m.history.len(), 2, "only the two li instructions executed");
    m.push_input("9\n");
    assert_eq!(m.step(), StepOutcome::Executed);
    assert_eq!(common::reg(&m, "$v0"), 9);
    assert!(m.step_back());
    assert_eq!(m.input.pending(), "9\n", "the line is unread");
    assert_eq!(m.console.text(), "", "and its echo removed");
    assert_eq!(common::reg(&m, "$v0"), 5);
}

#[test]
fn keyboard_interrupts_are_undone_with_the_device_state() {
    let src =
        std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/interrupts.asm"))
            .expect("interrupts example");
    let mut m = load_program(&Setup::default(), &src);
    for b in b"ok\n" {
        m.mem.devices.push_key(*b);
    }
    let states = record_all_states(&mut m);
    assert_eq!(m.stats.interrupts, 3);
    assert!(m.console.text().contains("Echoed by the interrupt handler: ok\n"));
    step_back_through(&mut m, &states);
    assert_eq!(m.mem.devices.pending_keys(), 3, "the keys are back in the queue");
}
