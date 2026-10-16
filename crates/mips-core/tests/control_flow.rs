//! Control flow: branches (real and pseudo, with register and immediate
//! operands), jumps and their link addresses, recursion, delay slots, and
//! what happens when execution leaves the program.

mod common;

use common::{End, Setup, check, check_with, expect_runtime_error, load_program, run_to_end};
use mips_core::{ExceptionCause, Halt, StepOutcome};

#[test]
fn real_branches() {
    // Every "ori" that runs sets one bit, so $s0 records which branches fell through.
    check(
        r#"
        li    $t0, 5
        li    $t1, -5
        li    $s0, 0
        beq   $t0, $t0, b1          # taken
        ori   $s0, $s0, 0x1
b1:     bne   $t0, $t0, b2          # not taken
        ori   $s0, $s0, 0x2
b2:     blez  $t1, b3               # taken
        ori   $s0, $s0, 0x4
b3:     bgtz  $t1, b4               # not taken
        ori   $s0, $s0, 0x8
b4:     bltz  $zero, b5             # not taken
        ori   $s0, $s0, 0x10
b5:     bgez  $zero, b6             # taken
        ori   $s0, $s0, 0x20
b6:     blez  $zero, b7             # taken: 0 <= 0
        ori   $s0, $s0, 0x40
b7:     bgtz  $t0, b8               # taken
        ori   $s0, $s0, 0x80
b8:     bltz  $t1, b9               # taken
        ori   $s0, $s0, 0x100
b9:     bgez  $t1, b10              # not taken
        ori   $s0, $s0, 0x200
b10:    nop
        "#,
        &[("$s0", 0x2 | 0x8 | 0x10 | 0x200)],
    );
}

#[test]
fn pseudo_branches_with_registers_and_immediates() {
    check(
        r#"
        li    $t0, 5
        li    $t1, -5
        li    $s0, 0
        blt   $t1, $t0, p1          # taken
        ori   $s0, $s0, 0x1
p1:     bgt   $t1, $t0, p2          # not taken
        ori   $s0, $s0, 0x2
p2:     ble   $t0, 5, p3            # taken (immediate)
        ori   $s0, $s0, 0x4
p3:     bge   $t0, 6, p4            # not taken
        ori   $s0, $s0, 0x8
p4:     bltu  $t0, $t1, p5          # taken: 5 < 0xfffffffb unsigned
        ori   $s0, $s0, 0x10
p5:     bgtu  $t0, $t1, p6          # not taken
        ori   $s0, $s0, 0x20
p6:     beq   $t0, 5, p7            # taken (immediate)
        ori   $s0, $s0, 0x40
p7:     bne   $t1, -5, p8           # not taken
        ori   $s0, $s0, 0x80
p8:     bge   $t0, 100000, p9       # not taken (32-bit immediate)
        ori   $s0, $s0, 0x100
p9:     blt   $t1, -100000, p10     # not taken
        ori   $s0, $s0, 0x200
p10:    bleu  $t1, -1, p11          # taken: 0xfffffffb <= 0xffffffff
        ori   $s0, $s0, 0x400
p11:    bgeu  $zero, 1, p12         # not taken
        ori   $s0, $s0, 0x800
p12:    beqz  $zero, p13            # taken
        ori   $s0, $s0, 0x1000
p13:    bnez  $zero, p14            # not taken
        ori   $s0, $s0, 0x2000
p14:    b     p15                   # always taken
        ori   $s0, $s0, 0x4000
p15:    bge   $t0, $t0, p16         # taken: equal
        ori   $s0, $s0, 0x8000
p16:    ble   $t1, $t1, p17         # taken: equal
        ori   $s0, $s0, 0x10000
p17:    bgt   $t0, $t0, p18         # not taken: equal
        ori   $s0, $s0, 0x20000
p18:    nop
        "#,
        &[("$s0", 0x2 | 0x8 | 0x20 | 0x80 | 0x100 | 0x200 | 0x800 | 0x2000 | 0x20000)],
    );
}

#[test]
fn backward_branches_make_loops() {
    check(
        r#"
        li    $t0, 0                # i
        li    $t1, 0                # sum
loop:   addi  $t0, $t0, 1
        add   $t1, $t1, $t0
        blt   $t0, 100, loop
        "#,
        &[("$t0", 100), ("$t1", 5050)],
    );
}

#[test]
fn jumps_link_to_the_next_instruction() {
    // main starts at 0x00400000; the comments give each instruction's address.
    check(
        r#"
        jal   get_ra                # 0x00400000
        move  $s0, $v0              # 0x00400004  ($v0 = the $ra get_ra saw)
        la    $t0, get_ra           # 0x00400008, 0x0040000c
        jalr  $t0                   # 0x00400010  links $ra
        move  $s1, $v0              # 0x00400014
        la    $t1, get_t7           # 0x00400018, 0x0040001c
        jalr  $t7, $t1              # 0x00400020  links $t7
        move  $s2, $v0              # 0x00400024
        li    $t2, 1                # 0x00400028
        bltzal $t2, nowhere         # 0x0040002c  not taken, but links anyway
        move  $s3, $ra              # 0x00400030
        bal   get_ra                # 0x00400034  bgezal $zero: always taken
        move  $s4, $v0              # 0x00400038
        bgezal $t2, get_ra          # 0x0040003c
        move  $s5, $v0              # 0x00400040
        j     done                  # 0x00400044
nowhere:
        li    $s6, 99               # never runs
get_ra: move  $v0, $ra
        jr    $ra
get_t7: move  $v0, $t7
        jr    $t7
done:   nop
        "#,
        &[
            ("$s0", 0x0040_0004),
            ("$s1", 0x0040_0014),
            ("$s2", 0x0040_0024),
            ("$s3", 0x0040_0030),
            ("$s4", 0x0040_0038),
            ("$s5", 0x0040_0040),
            ("$s6", 0),
        ],
    );
}

#[test]
fn jump_tables_with_jr() {
    check(
        r#"
        .data
table:  .word case0, case1, case2
        .text
        li    $s0, 0                # result
        li    $t0, 2                # select case 2
        sll   $t1, $t0, 2
        lw    $t2, table($t1)
        jr    $t2
case0:  addi  $s0, $s0, 1
case1:  addi  $s0, $s0, 10
case2:  addi  $s0, $s0, 100         # falls through to the end
        "#,
        &[("$s0", 100)],
    );
}

#[test]
fn recursion_restores_the_stack() {
    check(
        r#"
        li    $a0, 10
        jal   fact
        move  $s0, $v0
        move  $s1, $sp              # must be back at its initial value
        j     end
fact:   addi  $sp, $sp, -8
        sw    $ra, 4($sp)
        sw    $a0, 0($sp)
        slti  $t0, $a0, 2
        beqz  $t0, recurse
        li    $v0, 1
        addi  $sp, $sp, 8
        jr    $ra
recurse:
        addi  $a0, $a0, -1
        jal   fact
        lw    $a0, 0($sp)
        lw    $ra, 4($sp)
        addi  $sp, $sp, 8
        mul   $v0, $a0, $v0
        jr    $ra
end:    nop
        "#,
        &[("$s0", 3_628_800), ("$s1", 0x7fff_effc)],
    );
}

#[test]
fn initial_register_state() {
    check(
        r#"
        move  $s0, $sp
        move  $s1, $gp
        mfc0  $s2, $12              # Status after reset
        move  $s3, $ra
        "#,
        &[("$s0", 0x7fff_effc), ("$s1", 0x1000_8000), ("$s2", 0x0000_ff11), ("$s3", 0)],
    );
}

#[test]
fn execution_starts_at_main_unless_disabled() {
    let src = "        li $s0, 1\nmain:   li $s1, 2\n";
    let m = check(src, &[("$s0", 0), ("$s1", 2)]);
    assert_eq!(m.stats.instructions, 1);

    let mut setup = Setup::default();
    setup.config.start_at_main = false;
    check_with(&setup, src, &[("$s0", 1), ("$s1", 2)]);
}

#[test]
fn running_off_the_end_finishes_the_program() {
    let mut m = load_program(&Setup::default(), "li $t0, 1\nli $t1, 2\n");
    assert_eq!(run_to_end(&mut m, 100), End::Halted(Halt::DroppedOff { pc: 0x0040_0008 }));
    assert_eq!(m.stats.instructions, 2);
    assert!(m.is_halted());
    assert_eq!(m.step(), StepOutcome::NotRunnable, "a halted machine does not run");
}

#[test]
fn a_program_without_code_drops_off_immediately() {
    let mut m = load_program(&Setup::default(), ".data\nx: .word 1\n");
    assert_eq!(m.step(), StepOutcome::Halted);
    assert_eq!(m.status, mips_core::Status::Halted(Halt::DroppedOff { pc: 0x0040_0000 }));
}

#[test]
fn jumping_into_data_is_an_error() {
    let (_, err) = expect_runtime_error(&Setup::default(), ".data\nd: .word 0\n.text\nla $t0, d\njr $t0\n");
    assert_eq!(err.pc, 0x1001_0000);
    assert!(err.message.contains("non-instruction"), "{err}");
}

#[test]
fn jumping_to_a_misaligned_address_is_an_address_error() {
    let (_, err) = expect_runtime_error(&Setup::default(), "la $t0, target\naddi $t0, $t0, 2\njr $t0\ntarget: nop\n");
    assert_eq!(err.cause, Some(ExceptionCause::AddressLoad));
    assert_eq!(err.bad_addr, Some(0x0040_0012));
}

#[test]
fn breakpoints_stop_run_but_not_the_first_instruction() {
    let mut m = load_program(&Setup::default(), "li $t0, 1\nli $t1, 2\nli $t2, 3\nli $t3, 4\n");
    m.toggle_breakpoint(0x0040_0008);
    assert_eq!(m.run(100), mips_core::RunOutcome::Breakpoint(0x0040_0008));
    assert_eq!(m.cpu.pc, 0x0040_0008);
    assert_eq!(common::reg(&m, "$t2"), 0, "stopped before the instruction at the breakpoint");
    // Continuing executes the instruction under the breakpoint.
    assert_eq!(run_to_end(&mut m, 100), End::Halted(Halt::DroppedOff { pc: 0x0040_0010 }));
    assert_eq!(common::reg(&m, "$t3"), 4);
}

#[test]
fn run_respects_its_budget() {
    let mut m = load_program(&Setup::default(), "loop: addi $t0, $t0, 1\nj loop\n");
    assert_eq!(m.run(10), mips_core::RunOutcome::Budget);
    assert_eq!(m.stats.instructions, 10);
    assert_eq!(common::reg(&m, "$t0"), 5);
    assert!(m.is_runnable());
}

// ---------------------------------------------------------------------------
// Branch delay slots
// ---------------------------------------------------------------------------

#[test]
fn delay_slot_instructions_always_execute() {
    check_with(
        &Setup::delay_slots(),
        r#"
        li    $t0, 0
        beq   $zero, $zero, t1      # taken
        addi  $t0, $t0, 1           # delay slot: runs
        addi  $t0, $t0, 10          # skipped
t1:     li    $t1, 0
        bne   $zero, $zero, t2      # not taken
        addi  $t1, $t1, 1           # delay slot: runs
        addi  $t1, $t1, 10          # runs (fall through)
t2:     j     t3
        li    $t2, 7                # delay slot of j
        li    $t2, 99               # skipped
t3:     nop
        "#,
        &[("$t0", 1), ("$t1", 11), ("$t2", 7)],
    );
}

#[test]
fn delay_slots_make_links_skip_the_slot() {
    check_with(
        &Setup::delay_slots(),
        r#"
        jal   get_ra                # 0x00400000, links 0x00400008
        nop                         # 0x00400004: delay slot
        move  $s0, $v0              # 0x00400008
        la    $t0, get_ra           # 0x0040000c, 0x00400010
        jalr  $t0                   # 0x00400014, links 0x0040001c
        nop
        move  $s1, $v0              # 0x0040001c
        li    $t1, 1                # 0x00400020
        bltzal $t1, nowhere         # 0x00400024: not taken, links 0x0040002c
        nop
        move  $s2, $ra              # 0x0040002c
        j     done
        nop
nowhere:
        nop
get_ra: jr    $ra
        move  $v0, $ra              # delay slot runs before the return
done:   nop
        "#,
        &[("$s0", 0x0040_0008), ("$s1", 0x0040_001c), ("$s2", 0x0040_002c)],
    );
}

#[test]
fn delay_slots_get_nops_inside_pseudo_instruction_expansions() {
    // div with a register divisor expands to "bne $t1, $zero, +1; break; ...".
    // With delay slots on, the assembler must put a nop in that bne's slot,
    // otherwise the break would run every time.
    check_with(
        &Setup::delay_slots(),
        r#"
        li    $t0, 17
        li    $t1, 5
        div   $t2, $t0, $t1
        rem   $t3, $t0, $t1
        mulo  $t4, $t0, $t1
        "#,
        &[("$t2", 3), ("$t3", 2), ("$t4", 85)],
    );
}

#[test]
fn delay_slot_loop_with_the_decrement_in_the_slot() {
    check_with(
        &Setup::delay_slots(),
        r#"
        li    $t3, 5
        li    $t2, 0
        li    $t4, 1
loop:   add   $t2, $t2, $t3
        bne   $t3, $t4, loop
        addi  $t3, $t3, -1          # delay slot: runs on every iteration
        "#,
        &[("$t2", 15), ("$t3", 0)],
    );
}

#[test]
fn delay_slot_state_is_visible_on_the_cpu() {
    let mut m = load_program(&Setup::delay_slots(), "beq $zero, $zero, t\nli $t0, 1\nli $t0, 2\nt: li $t1, 3\n");
    assert_eq!(m.step(), StepOutcome::Executed); // beq
    assert_eq!(m.cpu.pc, 0x0040_0004, "the delay slot comes next");
    assert_eq!(m.cpu.npc, 0x0040_000c, "then the branch target");
    assert!(m.cpu.in_delay_slot);
    assert_eq!(m.step(), StepOutcome::Executed); // delay slot
    assert_eq!(m.cpu.pc, 0x0040_000c);
    assert!(!m.cpu.in_delay_slot);
}

#[test]
fn without_delay_slots_branches_go_straight_to_the_target() {
    let mut m = load_program(&Setup::default(), "beq $zero, $zero, t\nli $t0, 1\nt: li $t1, 3\n");
    assert_eq!(m.step(), StepOutcome::Executed);
    assert_eq!(m.cpu.pc, 0x0040_0008);
    assert_eq!(m.cpu.npc, 0x0040_000c);
    assert!(!m.cpu.in_delay_slot);
}

#[test]
fn an_exception_in_a_delay_slot_sets_bd_and_points_epc_at_the_branch() {
    check_with(
        &Setup::delay_slots(),
        r#"
        li    $t0, 0x7fffffff       # 0x00400000, 0x00400004
        beq   $zero, $zero, target  # 0x00400008
        addi  $t1, $t0, 1           # 0x0040000c: overflow in the delay slot
        nop
target: nop

        .ktext 0x80000180
        mfc0  $k0, $13              # Cause
        mfc0  $k1, $14              # EPC
        li    $v0, 10               # stop here: resuming at EPC would repeat the branch
        syscall
        "#,
        &[("$k0", 0x8000_0030), ("$k1", 0x0040_0008)], // BD | ExcCode 12 << 2
    );
}
