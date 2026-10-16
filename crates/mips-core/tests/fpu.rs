//! Coprocessor 1: single and double arithmetic, moves, conversions and their
//! rounding rules, compares with condition flags, FP branches and
//! conditional moves, and FP loads/stores.

mod common;

use common::{Setup, check, check_f32, check_f64, expect_runtime_error};
use mips_core::ExceptionCause;

#[test]
fn single_precision_arithmetic() {
    check_f32(
        r#"
        li.s   $f0, 1.5
        li.s   $f1, 2.25
        add.s  $f2, $f0, $f1
        sub.s  $f3, $f0, $f1
        mul.s  $f4, $f0, $f1
        div.s  $f5, $f1, $f0
        sqrt.s $f6, $f1
        abs.s  $f7, $f3
        neg.s  $f8, $f0
        mov.s  $f9, $f1
        li.s   $f10, 1.0
        li.s   $f11, 0.0
        div.s  $f12, $f10, $f11     # no FP exceptions: +infinity
        sub.s  $f13, $f12, $f12     # infinity - infinity = NaN
        neg.s  $f14, $f11           # -0.0
        "#,
        &[
            ("$f2", 3.75),
            ("$f3", -0.75),
            ("$f4", 3.375),
            ("$f5", 1.5),
            ("$f6", 1.5),
            ("$f7", 0.75),
            ("$f8", -1.5),
            ("$f9", 2.25),
            ("$f12", f32::INFINITY),
            ("$f13", f32::NAN),
            ("$f14", -0.0),
        ],
    );
}

#[test]
fn single_precision_rounds_to_24_bits() {
    check_f32(
        r#"
        li.s   $f0, 0.1
        li.s   $f1, 0.2
        add.s  $f2, $f0, $f1
        li.s   $f3, 16777216.0      # 2^24
        li.s   $f4, 1.0
        add.s  $f5, $f3, $f4        # 2^24 + 1 is not representable
        "#,
        &[("$f2", 0.1f32 + 0.2f32), ("$f5", 16_777_216.0)],
    );
}

#[test]
fn double_precision_arithmetic() {
    check_f64(
        r#"
        li.d   $f0, 1.5
        li.d   $f2, 0.25
        add.d  $f4, $f0, $f2
        sub.d  $f6, $f2, $f0
        mul.d  $f8, $f0, $f2
        div.d  $f10, $f0, $f2
        sqrt.d $f12, $f2
        abs.d  $f14, $f6
        neg.d  $f16, $f0
        mov.d  $f18, $f2
        li.d   $f20, 0.1
        li.d   $f22, 0.2
        add.d  $f24, $f20, $f22
        "#,
        &[
            ("$f4", 1.75),
            ("$f6", -1.25),
            ("$f8", 0.375),
            ("$f10", 6.0),
            ("$f12", 0.5),
            ("$f14", 1.25),
            ("$f16", -1.5),
            ("$f18", 0.25),
            ("$f24", 0.1 + 0.2),
        ],
    );
}

#[test]
fn doubles_use_even_odd_register_pairs() {
    check(
        r#"
        li.d    $f2, 1.5            # 0x3ff80000_00000000
        mfc1    $s0, $f2            # low word
        mfc1    $s1, $f3            # high word
        mfc1.d  $t0, $f2            # $t0 = low, $t1 = high
        li      $t2, 0
        li      $t3, 0x40000000     # high word of 2.0
        mtc1.d  $t2, $f4
        li      $t4, 0x3fc00000     # 1.5f
        mtc1    $t4, $f6
        mov.s   $f7, $f6
        mfc1    $s2, $f7
        "#,
        &[
            ("$s0", 0),
            ("$s1", 0x3ff8_0000),
            ("$t0", 0),
            ("$t1", 0x3ff8_0000),
            ("$f4", 0),
            ("$f5", 0x4000_0000),
            ("$s2", 0x3fc0_0000),
        ],
    );
}

#[test]
fn conversions_between_integers_and_floating_point() {
    check(
        r#"
        li        $t0, -7
        mtc1      $t0, $f0
        cvt.s.w   $f1, $f0          # -7.0f = 0xc0e00000
        cvt.d.w   $f2, $f0          # -7.0 = 0xc01c0000_00000000
        li.s      $f4, 2.5
        cvt.d.s   $f6, $f4          # 2.5 = 0x40040000_00000000
        li.d      $f8, 3.75
        cvt.s.d   $f10, $f8         # 3.75f = 0x40700000
        li.s      $f12, -2.7
        trunc.w.s $f13, $f12        # toward zero: -2
        round.w.s $f14, $f12        # nearest: -3
        ceil.w.s  $f15, $f12        # up: -2
        floor.w.s $f16, $f12        # down: -3
        li.s      $f17, 2.5
        round.w.s $f18, $f17        # ties go to even: 2
        li.s      $f19, 3.5
        round.w.s $f20, $f19        # 4
        li.s      $f21, -2.5
        round.w.s $f22, $f21        # -2
        li.s      $f23, 7.0
        cvt.w.s   $f24, $f23        # 7
        li.d      $f26, 1.0e10
        cvt.w.d   $f28, $f26        # out of range: 0x7fffffff
        li.d      $f30, -9.99
        trunc.w.d $f25, $f30        # -9
        floor.w.d $f27, $f30        # -10
        "#,
        &[
            ("$f1", 0xc0e0_0000),
            ("$f2", 0),
            ("$f3", 0xc01c_0000),
            ("$f6", 0),
            ("$f7", 0x4004_0000),
            ("$f10", 0x4070_0000),
            ("$f13", -2),
            ("$f14", -3),
            ("$f15", -2),
            ("$f16", -3),
            ("$f18", 2),
            ("$f20", 4),
            ("$f22", -2),
            ("$f24", 7),
            ("$f28", 0x7fff_ffff),
            ("$f25", -9),
            ("$f27", -10),
        ],
    );
}

#[test]
fn invalid_conversions_produce_the_default_result() {
    check(
        r#"
        li.s      $f0, nan
        cvt.w.s   $f1, $f0
        li.s      $f2, inf
        trunc.w.s $f3, $f2
        neg.s     $f4, $f2          # -infinity
        floor.w.s $f5, $f4
        li.d      $f6, nan
        round.w.d $f8, $f6
        li.s      $f10, 3.0e9       # too big for a 32-bit integer
        ceil.w.s  $f11, $f10
        "#,
        &[
            ("$f1", 0x7fff_ffff),
            ("$f3", 0x7fff_ffff),
            ("$f5", 0x7fff_ffff),
            ("$f8", 0x7fff_ffff),
            ("$f11", 0x7fff_ffff),
        ],
    );
}

#[test]
fn compares_set_condition_flags_for_branches_and_moves() {
    check(
        r#"
        li.s    $f0, 1.0
        li.s    $f1, 2.0
        li      $s0, 0
        c.lt.s  $f0, $f1            # flag 0 = true
        bc1f    n1                  # not taken
        ori     $s0, $s0, 1
n1:     c.eq.s  2, $f0, $f1         # flag 2 = false
        bc1t    2, n2               # not taken
        ori     $s0, $s0, 2
n2:     c.le.s  3, $f1, $f1         # flag 3 = true
        bc1t    3, n3               # taken
        ori     $s0, $s0, 4
n3:     li.d    $f2, 1.0
        li.d    $f4, nan
        c.eq.d  $f4, $f4            # NaN equals nothing: flag 0 = false
        bc1t    n4                  # not taken
        ori     $s0, $s0, 8
n4:     c.lt.d  1, $f2, $f4         # comparisons with NaN are false
        c.le.d  4, $f2, $f2         # flag 4 = true
        bc1f    4, n5               # not taken
        ori     $s0, $s0, 16
n5:     li      $s1, 10
        li      $s2, 20
        movt    $s1, $s2, 4         # flag 4 true: move
        movf    $s3, $s2, 1         # flag 1 false: move
        movt    $s4, $s2            # flag 0 false: keep 0
        li.s    $f6, 5.0
        li.s    $f7, 6.0
        movt.s  $f7, $f6, 4         # flag 4 true: $f7 = 5.0
        movf.s  $f8, $f6, 4         # flag 4 true: keep 0
        movz.s  $f9, $f6, $zero     # GPR is zero: move
        movn.s  $f10, $f6, $zero    # keep 0
        li.d    $f12, 2.5
        movn.d  $f14, $f12, $s2     # $s2 != 0: move the pair
        "#,
        &[
            ("$s0", 1 | 2 | 8 | 16),
            ("fcc", 0b11000),
            ("$s1", 20),
            ("$s3", 20),
            ("$s4", 0),
            ("$f7", 0x40a0_0000),
            ("$f8", 0),
            ("$f9", 0x40a0_0000),
            ("$f10", 0),
            ("$f14", 0),
            ("$f15", 0x4004_0000),
        ],
    );
}

#[test]
fn fp_loads_and_stores() {
    check(
        r#"
        .data
fval:   .float  1.25
dval:   .double -2.5
fout:   .space  4
        .align  3
dout:   .space  8
        .text
        l.s     $f0, fval
        l.d     $f2, dval
        la      $t0, fout
        swc1    $f0, 0($t0)
        s.d     $f2, dout
        lw      $s0, fout
        lw      $s1, dout
        lw      $s2, dout+4
        mfc1    $s3, $f3
        lwc1    $f4, 0($t0)
        ldc1    $f6, dout
        la      $t1, dval
        ldc1    $f8, 0($t1)
        s.s     $f0, fout
        l.s     $f10, fout
        "#,
        &[
            ("$f0", 0x3fa0_0000),
            ("$s0", 0x3fa0_0000),
            ("$s1", 0),
            ("$s2", 0xc004_0000),
            ("$s3", 0xc004_0000),
            ("$f4", 0x3fa0_0000),
            ("$f6", 0),
            ("$f7", 0xc004_0000),
            ("$f9", 0xc004_0000),
            ("$f10", 0x3fa0_0000),
        ],
    );
}

#[test]
fn a_raw_double_instruction_on_an_odd_register_is_reserved() {
    // add.d $f0, $f1, $f2 cannot be written in assembly (the assembler
    // insists on even registers), so build its machine code directly:
    // COP1 fmt=D ft=2 fs=1 fd=0 funct=0.
    let word = (0x11u32 << 26) | (0x11 << 21) | (2 << 16) | (1 << 11);
    let src = format!(".text\n.word 0x{word:08x}\n");
    let (_, err) = expect_runtime_error(&Setup::default(), &src);
    assert_eq!(err.cause, Some(ExceptionCause::ReservedInstruction));
    assert_eq!(err.pc, 0x0040_0000);

    let errors = mips_core::assemble("add.d $f0, $f1, $f2\n", &mips_core::AsmOptions::default())
        .expect_err("odd double register");
    assert_eq!(errors[0].loc.line, 1);
}
