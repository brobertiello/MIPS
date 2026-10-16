//! Integer instruction semantics: arithmetic, logic, shifts, comparisons,
//! multiply/divide with HI/LO, bit manipulation and conditional moves,
//! including the pseudo-instruction forms of DESIGN.md section 5.5.

mod common;

use common::{Setup, check, expect_runtime_error};
use mips_core::ExceptionCause;

#[test]
fn add_and_subtract() {
    check(
        r#"
        li    $t0, 7
        li    $t1, -3
        add   $t2, $t0, $t1         # 4
        sub   $t3, $t1, $t0         # -10
        addu  $t4, $t0, $t1         # 4
        subu  $t5, $zero, $t0       # -7
        addi  $t6, $t0, -10         # -3
        addiu $t7, $zero, -1        # sign-extended: 0xffffffff
        li    $s0, 0x7fffffff
        addu  $s1, $s0, $s0         # wraps, never traps
        addiu $s2, $s0, 1           # wraps, never traps
        subu  $s3, $zero, $s2       # 0 - 0x80000000 wraps to 0x80000000
        neg   $s4, $t0              # -7
        negu  $s5, $t1              # 3
        "#,
        &[
            ("$t2", 4),
            ("$t3", -10),
            ("$t4", 4),
            ("$t5", -7),
            ("$t6", -3),
            ("$t7", -1),
            ("$s1", 0xffff_fffe),
            ("$s2", 0x8000_0000),
            ("$s3", 0x8000_0000),
            ("$s4", -7),
            ("$s5", 3),
        ],
    );
}

#[test]
fn li_and_la_forms() {
    check(
        r#"
        .data
        .word 0
here:   .word 0
        .text
        li    $t0, 32767            # addiu
        li    $t1, -32768           # addiu
        li    $t2, 65535            # ori (zero-extended)
        li    $t3, 0x12345678       # lui + ori
        li    $t4, 0xffffffff
        li    $t5, 'A'
        li    $t6, -100000
        li    $t7, 0x8000           # 32768 needs ori, not addiu
        la    $s0, here
        la    $s1, here+8
        la    $s2, 8($s0)
        la    $s3, ($s0)
        la    $s4, 100000($s0)      # offset too big for 16 bits
        la    $s5, 1234             # same as li
        "#,
        &[
            ("$t0", 32767),
            ("$t1", -32768),
            ("$t2", 65535),
            ("$t3", 0x1234_5678),
            ("$t4", -1),
            ("$t5", 65),
            ("$t6", -100000),
            ("$t7", 0x8000),
            ("$s0", 0x1001_0004),
            ("$s1", 0x1001_000c),
            ("$s2", 0x1001_000c),
            ("$s3", 0x1001_0004),
            ("$s4", 0x1002_86a4),
            ("$s5", 1234),
        ],
    );
}

#[test]
fn immediate_pseudo_forms() {
    check(
        r#"
        li    $t0, 10
        addi  $t1, $t0, 100000      # li32 $at + add
        addiu $t2, $t0, -70000      # li32 $at + addu
        andi  $t3, $t0, 0x1000f     # out of range: li32 $at + and
        ori   $t4, $t0, 0x10000     # li32 $at + or
        xori  $t5, $t0, -1          # negative: li32 $at + xor
        slti  $t6, $t0, 100000      # li32 $at + slt
        sltiu $t7, $t0, 0x80000     # li32 $at + sltu
        add   $s0, $t0, 5           # addi
        sub   $s1, $t0, 3           # addi -3
        subu  $s2, $t0, 100000      # li $at + subu
        and   $s3, $t0, 6           # andi
        or    $s4, $t0, 5           # ori
        xor   $s5, $t0, 15          # xori
        nor   $s6, $t0, 5           # always li $at + nor
        slt   $s7, $t0, 11          # slti
        sltu  $t8, $t0, 10          # sltiu
        subi  $t9, $t0, 20          # addi -20
        subiu $v1, $t0, 100000      # li32 $at + subu
        addi  $t0, 5                # two-operand form: $t0 = $t0 + 5
        andi  $a0, $t1, 0xff        # 100010 & 0xff
        "#,
        &[
            ("$t1", 100_010),
            ("$t2", -69_990),
            ("$t3", 10),
            ("$t4", 0x1000a),
            ("$t5", -11),
            ("$t6", 1),
            ("$t7", 1),
            ("$s0", 15),
            ("$s1", 7),
            ("$s2", -99_990),
            ("$s3", 2),
            ("$s4", 15),
            ("$s5", 5),
            ("$s6", -16),
            ("$s7", 1),
            ("$t8", 0),
            ("$t9", -10),
            ("$v1", -99_990),
            ("$t0", 15),
            ("$a0", 100_010 & 0xff),
        ],
    );
}

#[test]
fn logical_operations() {
    check(
        r#"
        li    $t0, 0x0f0f1234
        li    $t1, 0x00ff00ff
        and   $t2, $t0, $t1
        or    $t3, $t0, $t1
        xor   $t4, $t0, $t1
        nor   $t5, $t0, $t1
        andi  $t6, $t0, 0xff00      # immediates are zero-extended
        ori   $t7, $zero, 0xffff
        xori  $s0, $t0, 0xffff
        lui   $s1, 0xabcd
        not   $s2, $t0
        "#,
        &[
            ("$t2", 0x000f_0034),
            ("$t3", 0x0fff_12ff),
            ("$t4", 0x0ff0_12cb),
            ("$t5", 0xf000_ed00),
            ("$t6", 0x0000_1200),
            ("$t7", 0x0000_ffff),
            ("$s0", 0x0f0f_edcb),
            ("$s1", 0xabcd_0000),
            ("$s2", 0xf0f0_edcb),
        ],
    );
}

#[test]
fn shifts_and_rotates() {
    check(
        r#"
        li    $t0, 0x80000011
        sll   $t1, $t0, 4
        srl   $t2, $t0, 4           # zeros shift in
        sra   $t3, $t0, 4           # copies of the sign bit shift in
        li    $t4, 33               # variable shifts use the low 5 bits only
        sllv  $t5, $t0, $t4
        srlv  $t6, $t0, $t4
        srav  $t7, $t0, $t4
        rotr  $s0, $t0, 4
        li    $t9, 8
        rotrv $s1, $t0, $t9
        ror   $s2, $t0, 1
        rol   $s3, $t0, 4
        rol   $s4, $t0, $t9
        ror   $s5, $t0, $t9
        sll   $s6, $t0, 0
        "#,
        &[
            ("$t1", 0x0000_0110),
            ("$t2", 0x0800_0001),
            ("$t3", 0xf800_0001),
            ("$t5", 0x0000_0022),
            ("$t6", 0x4000_0008),
            ("$t7", 0xc000_0008),
            ("$s0", 0x1800_0001),
            ("$s1", 0x1180_0000),
            ("$s2", 0xc000_0008),
            ("$s3", 0x0000_0118),
            ("$s4", 0x0000_1180),
            ("$s5", 0x1180_0000),
            ("$s6", 0x8000_0011),
        ],
    );
}

#[test]
fn set_on_compare() {
    check(
        r#"
        li    $t0, -1
        li    $t1, 1
        slt   $t2, $t0, $t1         # signed: -1 < 1
        sltu  $t3, $t0, $t1         # unsigned: 0xffffffff > 1
        slti  $t4, $t0, 0
        sltiu $t5, $t1, -1          # immediate sign-extends to 0xffffffff
        sltiu $t6, $t0, 5
        seq   $t7, $t1, 1
        sne   $s0, $t0, $t1
        sge   $s1, $t0, $t1
        sgeu  $s2, $t0, $t1
        sgt   $s3, $t1, $t0
        sgtu  $s4, $t1, $t0
        sle   $s5, $t0, -1
        sleu  $s6, $t1, 0
        seq   $s7, $t0, $t1
        sne   $t8, $t1, 1
        sgt   $t9, $t1, 100000      # immediate needs lui + ori
        "#,
        &[
            ("$t2", 1),
            ("$t3", 0),
            ("$t4", 1),
            ("$t5", 1),
            ("$t6", 0),
            ("$t7", 1),
            ("$s0", 1),
            ("$s1", 0),
            ("$s2", 1),
            ("$s3", 1),
            ("$s4", 0),
            ("$s5", 1),
            ("$s6", 0),
            ("$s7", 0),
            ("$t8", 0),
            ("$t9", 0),
        ],
    );
}

#[test]
fn multiply_and_divide_use_hi_and_lo() {
    check(
        r#"
        li    $t0, -2
        li    $t1, 3
        mult  $t0, $t1              # -6 as 64 bits
        mfhi  $s0
        mflo  $s1
        li    $t2, -1               # 0xffffffff
        li    $t3, 2
        multu $t2, $t3              # 0x1_fffffffe
        mfhi  $s2
        mflo  $s3
        li    $t4, 7
        li    $t5, -2
        div   $t4, $t5              # quotient truncates toward zero
        mflo  $s4
        mfhi  $s5
        li    $t6, -7
        li    $t7, 2
        div   $t6, $t7              # the remainder has the dividend's sign
        mflo  $s6
        mfhi  $s7
        divu  $t2, $t3              # 0xffffffff / 2
        mflo  $t8
        mfhi  $t9
        "#,
        &[
            ("$s0", -1),
            ("$s1", -6),
            ("$s2", 1),
            ("$s3", 0xffff_fffe),
            ("$s4", -3),
            ("$s5", 1),
            ("$s6", -3),
            ("$s7", -1),
            ("$t8", 0x7fff_ffff),
            ("$t9", 1),
        ],
    );
}

#[test]
fn hi_lo_accumulate_and_special_cases() {
    check(
        r#"
        li    $t0, 5
        li    $t1, 6
        mthi  $zero
        mtlo  $zero
        madd  $t0, $t1              # HI:LO = 30
        madd  $t0, $t1              # 60
        msub  $t0, $t0              # 60 - 25 = 35
        mflo  $s0
        mfhi  $s1
        li    $t3, -1
        maddu $t3, $t3              # += 0xfffffffe_00000001
        mfhi  $s2
        mflo  $s3
        mthi  $t0                   # HI = 5
        mtlo  $t1                   # LO = 6
        mul   $s4, $t0, $t1         # mul leaves HI and LO alone
        mfhi  $s5
        mflo  $s6
        div   $t0, $zero            # divide by zero: no exception, HI/LO unchanged
        mfhi  $s7
        mflo  $t8
        li    $t4, 0x80000000
        li    $t5, -1
        div   $t4, $t5              # the one overflowing division
        mflo  $t9
        mfhi  $v1
        mthi  $zero
        mtlo  $zero
        msubu $t1, $t1              # 0 - 36 as unsigned 64-bit
        mfhi  $a0
        mflo  $a1
        "#,
        &[
            ("$s0", 35),
            ("$s1", 0),
            ("$s2", 0xffff_fffe),
            ("$s3", 0x24),
            ("$s4", 30),
            ("$s5", 5),
            ("$s6", 6),
            ("$s7", 5),
            ("$t8", 6),
            ("$t9", 0x8000_0000),
            ("$v1", 0),
            ("$a0", -1),
            ("$a1", -36),
        ],
    );
}

#[test]
fn multiply_and_divide_pseudo_instructions() {
    check(
        r#"
        li    $t0, 17
        li    $t1, 5
        div   $s0, $t0, $t1         # bne/break guard + div + mflo
        rem   $s1, $t0, $t1
        div   $s2, $t0, 4           # li $at + div + mflo
        rem   $s3, $t0, -5
        divu  $s4, $t0, $t1
        remu  $s5, $t0, 3
        li    $t2, -17
        rem   $s6, $t2, 5
        div   $s7, $t2, 5
        mul   $t3, $t0, 1000        # li $at + mul
        mulu  $t4, $t0, $t1         # multu + mflo
        mulo  $t5, $t0, $t1         # overflow-checked: fine here
        mulou $t6, $t0, 3
        abs   $t7, $t2
        li    $t8, 0x80000000
        abs   $t9, $t8              # abs of the most negative number wraps
        "#,
        &[
            ("$s0", 3),
            ("$s1", 2),
            ("$s2", 4),
            ("$s3", 2),
            ("$s4", 3),
            ("$s5", 2),
            ("$s6", -2),
            ("$s7", -3),
            ("$t3", 17_000),
            ("$t4", 85),
            ("$t5", 85),
            ("$t6", 51),
            ("$t7", 17),
            ("$t9", 0x8000_0000),
        ],
    );
}

#[test]
fn bit_manipulation() {
    check(
        r#"
        li    $t0, 1
        clz   $s0, $t0
        clz   $s1, $zero
        li    $t1, 0xffff0000
        clo   $s2, $t1
        li    $t2, 0x80
        seb   $s3, $t2
        li    $t3, 0x8000
        seh   $s4, $t3
        li    $t4, 0x11223344
        wsbh  $s5, $t4
        ext   $s6, $t4, 4, 8        # bits 4..11
        li    $s7, -1
        ins   $s7, $zero, 8, 8      # clear bits 8..15
        li    $t5, 0xab
        li    $t6, 0
        ins   $t6, $t5, 28, 4       # the low 4 bits of $t5 into bits 28..31
        ext   $t7, $t4, 0, 32       # the whole register
        "#,
        &[
            ("$s0", 31),
            ("$s1", 32),
            ("$s2", 16),
            ("$s3", 0xffff_ff80),
            ("$s4", 0xffff_8000),
            ("$s5", 0x2211_4433),
            ("$s6", 0x34),
            ("$s7", 0xffff_00ff),
            ("$t6", 0xb000_0000),
            ("$t7", 0x1122_3344),
        ],
    );
}

#[test]
fn conditional_moves() {
    check(
        r#"
        li    $t0, 5
        li    $t1, 9
        li    $s0, 1
        li    $s1, 1
        movn  $s0, $t0, $t1         # $t1 != 0: move
        movz  $s1, $t0, $t1         # $t1 != 0: keep
        movz  $s2, $t1, $zero       # condition register is zero: move
        movn  $s3, $t1, $zero       # keep
        "#,
        &[("$s0", 5), ("$s1", 1), ("$s2", 9), ("$s3", 0)],
    );
}

#[test]
fn constant_expressions_and_eqv() {
    check(
        r#"
        .eqv  SIZE 10
        li    $t0, 'a'
        li    $t1, '\n'
        li    $t2, SIZE * 4 + 2
        li    $t3, (1 << 4) | 3
        li    $t4, -SIZE
        li    $t5, 0b1010
        li    $t6, ~0
        li    $t7, 0x10 ^ 0x01
        li    $s0, 7 & 3
        li    $s1, 256 >> 4
        li    $s2, '\\'
        li    $s3, 17 % 5
        li    $s4, 100 / 7
        li    $s5, '\''
        li    $s6, '\0'
        addi  $s7, $zero, SIZE
        "#,
        &[
            ("$t0", 97),
            ("$t1", 10),
            ("$t2", 42),
            ("$t3", 19),
            ("$t4", -10),
            ("$t5", 10),
            ("$t6", -1),
            ("$t7", 0x11),
            ("$s0", 3),
            ("$s1", 16),
            ("$s2", 92),
            ("$s3", 2),
            ("$s4", 14),
            ("$s5", 39),
            ("$s6", 0),
            ("$s7", 10),
        ],
    );
}

#[test]
fn macros_rename_local_labels_per_expansion() {
    check(
        r#"
        .macro inc_to(%reg, %limit)
again:  addi  %reg, %reg, 1
        blt   %reg, %limit, again
        .end_macro

        .macro twice(%reg)
        inc_to(%reg, 3)
        inc_to(%reg, 6)
        .end_macro

        li    $t0, 0
        inc_to($t0, 5)
        li    $t1, 3
        inc_to $t1, 10              # invocation without parentheses
        li    $t2, 0
        twice($t2)                  # a macro using another macro
        "#,
        &[("$t0", 5), ("$t1", 10), ("$t2", 6)],
    );
}

#[test]
fn signed_overflow_traps_and_keeps_the_destination() {
    for (src, pc) in [
        ("li $t0, 0x7fffffff\nli $t1, 1\nli $t2, 77\nadd $t2, $t0, $t1", 0x0040_0010),
        ("li $t0, 0x80000000\nli $t1, 1\nli $t2, 77\nsub $t2, $t0, $t1", 0x0040_0010),
        ("li $t0, 0x7fffffff\nli $t2, 77\naddi $t2, $t0, 1", 0x0040_000c),
        ("li $t0, 0x80000000\nli $t2, 77\naddi $t2, $t0, -1", 0x0040_000c),
    ] {
        let (m, err) = expect_runtime_error(&Setup::default(), src);
        assert_eq!(err.cause, Some(ExceptionCause::Overflow), "{src}");
        assert_eq!(err.pc, pc, "{src}");
        assert_eq!(common::reg(&m, "$t2"), 77, "the destination must not change: {src}");
        let addr = format!("0x{pc:08x}");
        assert!(err.to_string().contains(&addr), "the message should name {addr}: {err}");
    }
}

#[test]
fn division_pseudo_instructions_check_for_zero() {
    let (_, err) = expect_runtime_error(&Setup::default(), "li $t0, 5\ndiv $t1, $t0, $zero");
    assert_eq!(err.cause, Some(ExceptionCause::Breakpoint), "the guard executes break");
    let (_, err) = expect_runtime_error(&Setup::default(), "li $t0, 5\nrem $t1, $t0, $zero");
    assert_eq!(err.cause, Some(ExceptionCause::Breakpoint));
}

#[test]
fn mulo_detects_overflow() {
    let (_, err) = expect_runtime_error(&Setup::default(), "li $t0, 0x10000\nmulo $t1, $t0, $t0");
    assert_eq!(err.cause, Some(ExceptionCause::Breakpoint));
    let (_, err) = expect_runtime_error(&Setup::default(), "li $t0, 0x10000\nmulou $t1, $t0, $t0");
    assert_eq!(err.cause, Some(ExceptionCause::Breakpoint));
}

#[test]
fn pseudo_instructions_can_be_disabled() {
    let opts = mips_core::AsmOptions { allow_pseudo: false, ..mips_core::AsmOptions::default() };
    let errors = mips_core::assemble("li $t0, 5\naddiu $t1, $zero, 3\nmove $t2, $t1\n", &opts)
        .expect_err("li and move are pseudo-instructions");
    let lines: Vec<u32> = errors.iter().filter(|d| d.is_error()).map(|d| d.loc.line).collect();
    assert_eq!(lines, vec![1, 3], "both pseudo-instructions are reported, the real one is accepted: {errors:?}");
    assert!(errors.iter().all(|d| d.message.contains("not allowed")), "{errors:?}");

    let ok = mips_core::assemble("addiu $t1, $zero, 3\nlw $t0, ($sp)\nsyscall\n", &opts);
    assert!(ok.is_ok(), "real instructions and their alternate forms are always allowed: {ok:?}");
}
