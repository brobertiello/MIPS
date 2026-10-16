//! Exceptions and interrupts: vectoring to a kernel handler at 0x80000180,
//! the CP0 registers it sees, resuming with eret, and halting with a runtime
//! error when no handler exists.

mod common;

use common::{End, Setup, check, expect_runtime_error, load_program, run_to_end};
use mips_core::{ExceptionCause, Halt, MachineEvent, StepOutcome};

/// A handler that records Cause, EPC, BadVAddr and Status for up to four
/// exceptions, then resumes after the faulting instruction (EPC + 4).
const RECORDING_HANDLER: &str = r#"
        .kdata
count:  .word 0
causes: .word 0, 0, 0, 0
epcs:   .word 0, 0, 0, 0
bads:   .word 0, 0, 0, 0
stats:  .word 0, 0, 0, 0
        .ktext 0x80000180
        lw    $k1, count
        sll   $k1, $k1, 2
        mfc0  $k0, $13
        sw    $k0, causes($k1)
        mfc0  $k0, $14
        sw    $k0, epcs($k1)
        mfc0  $k0, $8
        sw    $k0, bads($k1)
        mfc0  $k0, $12
        sw    $k0, stats($k1)
        lw    $k1, count
        addi  $k1, $k1, 1
        sw    $k1, count
        mfc0  $k0, $14
        addiu $k0, $k0, 4           # skip the faulting instruction
        mtc0  $k0, $14
        eret
"#;

fn with_handler(user: &str) -> String {
    format!("        .text\n{user}\n{RECORDING_HANDLER}")
}

#[test]
fn handled_exceptions_resume_after_the_faulting_instruction() {
    let src = with_handler(
        r#"
        .data
buf:    .word 0, 0
        .text
        li    $t0, 0x7fffffff       # 0x00400000, 0x00400004
        li    $t1, 7                # 0x00400008
        add   $t1, $t0, $t0         # 0x0040000c: overflow, $t1 stays 7
        la    $t2, buf              # 0x00400010, 0x00400014
        lw    $t3, 2($t2)           # 0x00400018: misaligned load
        sw    $t3, 1($t2)           # 0x0040001c: misaligned store
        teqi  $t1, 7                # 0x00400020: trap
        li    $t4, 1                # 0x00400024: still runs
        mfc0  $t5, $12              # Status after eret: EXL clear again
        "#,
    );
    check(
        &src,
        &[
            ("$t1", 7),
            ("$t3", 0),
            ("$t4", 1),
            ("$t5", 0x0000_ff11),
            ("word:count", 4),
            ("word:causes", 12 << 2),
            ("word:causes+4", 4 << 2),
            ("word:causes+8", 5 << 2),
            ("word:causes+12", 13 << 2),
            ("word:epcs", 0x0040_000c),
            ("word:epcs+4", 0x0040_0018),
            ("word:epcs+8", 0x0040_001c),
            ("word:epcs+12", 0x0040_0020),
            ("word:bads+4", 0x1001_0002),
            ("word:bads+8", 0x1001_0001),
            ("word:stats", 0x0000_ff13), // EXL (bit 1) set inside the handler
            ("word:stats+12", 0x0000_ff13),
        ],
    );
}

#[test]
fn step_reports_the_exception_and_the_machine_logs_it() {
    let src = with_handler("li $t0, 0x7fffffff\naddi $t1, $t0, 1\nnop\n");
    let mut m = load_program(&Setup::default(), &src);
    assert_eq!(m.step(), StepOutcome::Executed); // lui
    assert_eq!(m.step(), StepOutcome::Executed); // ori
    assert_eq!(m.step(), StepOutcome::ExceptionTaken(ExceptionCause::Overflow));
    assert_eq!(m.cpu.pc, 0x8000_0180, "control is in the handler");
    assert_eq!(m.cpu.cp0[14], 0x0040_0008, "EPC = the addi");
    assert_eq!(m.cpu.cp0[13] & 0x7c, 12 << 2, "Cause.ExcCode = Ov");
    assert_ne!(m.cpu.cp0[12] & 0b10, 0, "Status.EXL is set");
    assert_eq!(m.stats.exceptions, 1);
    assert!(
        m.drain_events().iter().any(|e| matches!(
            e,
            MachineEvent::ExceptionVectored { cause: ExceptionCause::Overflow, pc: 0x0040_0008, .. }
        )),
        "an ExceptionVectored event is logged"
    );
    assert_eq!(run_to_end(&mut m, 1000), End::Halted(Halt::DroppedOff { pc: 0x0040_0010 }));
    assert_eq!(m.cpu.cp0[12] & 0b10, 0, "eret cleared EXL");
}

#[test]
fn break_and_reserved_instructions_reach_the_handler() {
    let src = with_handler(".word 0xfc000000\nbreak 3\nafter: li $t0, 5\n");
    check(
        &src,
        &[
            ("word:count", 2),
            ("word:causes", 10 << 2),
            ("word:causes+4", 9 << 2),
            ("word:epcs+4", 0x0040_0004),
            ("$t0", 5),
        ],
    );
}

#[test]
fn eret_returns_to_epc_and_clears_the_link_bit() {
    check(
        r#"
        .data
cell:   .word 1
        .text
        la    $t0, cell
        ll    $t1, 0($t0)           # sets the link bit
        break                       # handler runs eret, which clears it
        sc    $t1, 0($t0)           # so the store-conditional fails
        .ktext 0x80000180
        mfc0  $k0, $14
        addiu $k0, $k0, 4
        mtc0  $k0, $14
        eret
        "#,
        &[("$t1", 0), ("word:cell", 1)],
    );
}

#[test]
fn software_interrupts_are_taken_when_enabled() {
    let m = check(
        r#"
        li    $t0, 0x100
        mtc0  $t0, $13              # raise software interrupt 0 (Cause bit 8)
        addi  $s0, $s0, 1           # runs after the handler returns
        addi  $s0, $s0, 1
        .ktext 0x80000180
        mfc0  $k0, $13
        srl   $k0, $k0, 2
        andi  $s2, $k0, 0x1f        # ExcCode 0 = interrupt
        mfc0  $s3, $14              # EPC = the instruction that will run next
        addi  $s1, $s1, 1           # count handler entries
        mtc0  $zero, $13            # acknowledge: clear the software interrupt
        eret
        "#,
        &[("$s0", 2), ("$s1", 1), ("$s2", 0), ("$s3", 0x0040_0008)],
    );
    assert_eq!(m.stats.interrupts, 1);
}

#[test]
fn interrupts_wait_while_disabled() {
    check(
        r#"
        mfc0  $t1, $12
        andi  $t1, $t1, 0xfffe      # clear Status.IE
        mtc0  $t1, $12
        li    $t0, 0x100
        mtc0  $t0, $13              # pending, but masked
        addi  $s0, $s0, 1
        ori   $t1, $t1, 1
        mtc0  $t1, $12              # enable: the interrupt arrives now
        addi  $s0, $s0, 1
        .ktext 0x80000180
        addi  $s1, $s1, 1
        move  $s2, $s0              # how far main got before the interrupt
        mtc0  $zero, $13
        eret
        "#,
        &[("$s0", 2), ("$s1", 1), ("$s2", 1)],
    );
}

#[test]
fn unhandled_exceptions_halt_with_a_runtime_error() {
    let cases: [(&str, ExceptionCause, u32); 6] = [
        ("li $t0, 0x7fffffff\nadd $t1, $t0, $t0", ExceptionCause::Overflow, 0x0040_0008),
        ("break 7", ExceptionCause::Breakpoint, 0x0040_0000),
        ("li $t0, 3\nteq $t0, $t0", ExceptionCause::Trap, 0x0040_0004),
        ("li $t0, 3\ntlti $t0, 4", ExceptionCause::Trap, 0x0040_0004),
        (".word 0xfc000000", ExceptionCause::ReservedInstruction, 0x0040_0000),
        ("lw $t0, 4($zero)", ExceptionCause::AddressLoad, 0x0040_0000),
    ];
    for (src, cause, pc) in cases {
        let (m, err) = expect_runtime_error(&Setup::default(), src);
        assert_eq!(err.cause, Some(cause), "{src}");
        assert_eq!(err.pc, pc, "{src}");
        let text = err.to_string();
        assert!(text.contains(&format!("0x{pc:08x}")), "{text}");
        assert!(text.contains(cause.mnemonic()), "{text}");
        assert!(m.is_halted());
    }
}

#[test]
fn traps_that_are_false_do_nothing() {
    check(
        r#"
        li    $t0, 3
        li    $t1, -1
        teq   $t0, $t1
        tne   $t0, $t0
        tge   $t1, $t0              # signed: -1 < 3
        tgeu  $t0, $t1              # unsigned: 3 < 0xffffffff
        tlt   $t0, $t1              # signed: 3 > -1
        tltu  $t1, $t0              # unsigned: 0xffffffff > 3
        teqi  $t0, 4
        tnei  $t0, 3
        tgei  $t0, 4
        tgeiu $t0, -1               # immediate sign-extends to 0xffffffff
        tlti  $t0, 3
        tltiu $t1, 5
        li    $s0, 1
        "#,
        &[("$s0", 1)],
    );
}

#[test]
fn trap_conditions_that_hold_raise_traps() {
    for code in ["tne $t0, $t1", "tge $t0, $t1", "tgeu $t1, $t0", "tlt $t1, $t0", "tltu $t0, $t1", "tgeiu $t1, -1"] {
        let src = format!("li $t0, 3\nli $t1, -1\n{code}\n");
        let (_, err) = expect_runtime_error(&Setup::default(), &src);
        assert_eq!(err.cause, Some(ExceptionCause::Trap), "{code}");
    }
}
