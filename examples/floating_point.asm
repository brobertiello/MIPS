# =============================================================================
#  floating_point.asm - Single and double precision with coprocessor 1
# =============================================================================
#  What this teaches
#    * The FPU has its own registers $f0..$f31. A float uses one register; a
#      double uses an even/odd PAIR ($f2 + $f3), named by the even one.
#    * Loading constants: l.s / l.d from .float / .double data, or li.s.
#    * Arithmetic: add.s, mul.s, div.d, sqrt.s / sqrt.d, ...
#    * Printing: print_float (service 2) prints $f12, print_double
#      (service 3) prints the pair $f12/$f13.
#    * Floating point is approximate: 0.1 + 0.2 is not exactly 0.3.
#    * Conversions: cvt.s.w (int -> float), cvt.d.s (float -> double, which
#      shows that the float 0.1 is not exactly 0.1), and the four ways to
#      turn a float into an integer: trunc, round (half to even), ceil, floor.
#      mtc1 / mfc1 copy raw bits between integer and FP registers.
#    * Comparisons set a condition flag (c.lt.s) that the branch bc1t tests.
#    * Like the $s registers, $f20..$f31 keep their values across a call;
#      a function may change $f0..$f19.
#
#  Try this in the simulator
#    * Open the Registers tab's "Floating point" view: each register shows
#      its raw hex bits and its value as a float; even registers also show
#      the double formed with the next register.
#    * Step over "cvt.s.w $f4, $f4": the bits change completely although the
#      value (7) stays the same, because integers and floats are encoded
#      differently.
#    * Watch condition flag 0 change when "c.lt.s" executes.
#
#  Settings: defaults.
# =============================================================================

        .data
pi:       .float  3.14159265
radius:   .float  2.5
tenth_f:  .float  0.1
fifth_f:  .float  0.2
tenth_d:  .double 0.1
fifth_d:  .double 0.2
two_d:    .double 2.0
celsius:  .double 37.0
nine_d:   .double 9.0
five_d:   .double 5.0
thirty2:  .double 32.0
values:   .float  7.9, 2.5, 3.5, -2.5

s_single: .asciiz "Single precision (32-bit float):\n"
s_radius: .asciiz "  radius        = "
s_area:   .asciiz "  area          = "
s_circ:   .asciiz "  circumference = "
s_sum_s:  .asciiz "  0.1 + 0.2     = "
s_sqrt_s: .asciiz "  sqrt(2)       = "
s_double: .asciiz "Double precision (64-bit double):\n"
s_sum_d:  .asciiz "  0.1 + 0.2     = "
s_sqrt_d: .asciiz "  sqrt(2)       = "
s_temp:   .asciiz "  37 C in F     = "
s_conv:   .asciiz "Conversions:\n"
s_itof:   .asciiz "  int 7 -> float  = "
s_ftod:   .asciiz "  0.1f -> double  = "
s_trunc:  .asciiz "  trunc(7.9)      = "
s_round1: .asciiz "  round(2.5)      = "
s_round2: .asciiz "  round(3.5)      = "
s_ceil:   .asciiz "  ceil(-2.5)      = "
s_floor:  .asciiz "  floor(-2.5)     = "
s_bits:   .asciiz "  bits of 2.5f    = "
s_cmp:    .asciiz "Comparison: 2.5 < pi is "
s_true:   .asciiz "true\n"
s_false:  .asciiz "false\n"

        .text
        .globl  main
main:
        # ======================================================================
        # Single precision
        # ======================================================================
        la      $a0, s_single
        jal     print_str

        # pi, r and 2.0 are needed after the calls below, so they live in
        # $f20..$f22, which a function must not change (like $s registers).
        l.s     $f20, pi            # $f20 = pi
        l.s     $f21, radius        # $f21 = r = 2.5
        li.s    $f22, 2.0           # $f22 = 2.0: li.s needs no .float in .data

        la      $a0, s_radius
        mov.s   $f12, $f21          # print_float prints $f12
        jal     print_float_line

        mul.s   $f4, $f21, $f21     # r * r
        mul.s   $f4, $f4, $f20      # area = pi * r * r
        la      $a0, s_area
        mov.s   $f12, $f4
        jal     print_float_line

        mul.s   $f4, $f22, $f20     # 2 * pi
        mul.s   $f4, $f4, $f21      # circumference = 2 * pi * r
        la      $a0, s_circ
        mov.s   $f12, $f4
        jal     print_float_line

        l.s     $f5, tenth_f
        l.s     $f6, fifth_f
        add.s   $f12, $f5, $f6      # 0.1 + 0.2 rounded to 24 bits of precision
        la      $a0, s_sum_s
        jal     print_float_line

        sqrt.s  $f12, $f22          # sqrt(2.0)
        la      $a0, s_sqrt_s
        jal     print_float_line

        # ======================================================================
        # Double precision: registers are used in even/odd pairs
        # ======================================================================
        la      $a0, s_double
        jal     print_str

        l.d     $f20, tenth_d       # $f20/$f21 = 0.1
        l.d     $f22, fifth_d       # $f22/$f23 = 0.2
        add.d   $f12, $f20, $f22    # not exactly 0.3!
        la      $a0, s_sum_d
        jal     print_double_line

        l.d     $f24, two_d
        sqrt.d  $f12, $f24
        la      $a0, s_sqrt_d
        jal     print_double_line

        l.d     $f24, celsius       # F = C * 9 / 5 + 32
        l.d     $f26, nine_d
        mul.d   $f12, $f24, $f26
        l.d     $f26, five_d
        div.d   $f12, $f12, $f26
        l.d     $f26, thirty2
        add.d   $f12, $f12, $f26
        la      $a0, s_temp
        jal     print_double_line

        # ======================================================================
        # Conversions between integers and floating point
        # ======================================================================
        la      $a0, s_conv
        jal     print_str

        li      $t0, 7
        mtc1    $t0, $f4            # copy the integer's BITS into $f4
        cvt.s.w $f4, $f4            # convert that 32-bit integer to a float (7.0)
        la      $a0, s_itof
        mov.s   $f12, $f4
        jal     print_float_line

        l.s     $f6, tenth_f        # the float nearest to 0.1 ...
        cvt.d.s $f12, $f6           # ... converted exactly to a double, which
        la      $a0, s_ftod         # prints enough digits to show the error
        jal     print_double_line

        la      $s0, values         # 7.9, 2.5, 3.5, -2.5
        l.s     $f6, 0($s0)
        trunc.w.s $f8, $f6          # toward zero: 7
        mfc1    $a1, $f8            # integer result back to a GPR
        la      $a0, s_trunc
        jal     print_int_line

        l.s     $f6, 4($s0)
        round.w.s $f8, $f6          # 2.5 rounds to the even neighbour: 2
        mfc1    $a1, $f8
        la      $a0, s_round1
        jal     print_int_line

        l.s     $f6, 8($s0)
        round.w.s $f8, $f6          # 3.5 rounds to the even neighbour: 4
        mfc1    $a1, $f8
        la      $a0, s_round2
        jal     print_int_line

        l.s     $f6, 12($s0)
        ceil.w.s $f8, $f6           # up, toward +infinity: -2
        mfc1    $a1, $f8
        la      $a0, s_ceil
        jal     print_int_line

        l.s     $f6, 12($s0)        # -2.5 again: the call may have changed $f6
        floor.w.s $f8, $f6          # down, toward -infinity: -3
        mfc1    $a1, $f8
        la      $a0, s_floor
        jal     print_int_line

        l.s     $f6, radius         # the IEEE-754 bits of 2.5f
        mfc1    $a1, $f6
        la      $a0, s_bits
        jal     print_hex_line

        # ======================================================================
        # Comparison: c.lt.s sets condition flag 0, bc1t branches on it
        # ======================================================================
        la      $a0, s_cmp
        jal     print_str
        l.s     $f1, radius
        l.s     $f0, pi
        c.lt.s  $f1, $f0            # flag 0 = (2.5 < pi)
        la      $a0, s_true
        bc1t    cmp_print           # branch if flag 0 is true
        la      $a0, s_false
cmp_print:
        jal     print_str

        li      $v0, 10             # exit
        syscall

# ---- small printing helpers --------------------------------------------------
# print_str(s $a0)
print_str:
        li      $v0, 4
        syscall
        jr      $ra

# print_float_line(label $a0, value $f12): "label value\n"
print_float_line:
        li      $v0, 4
        syscall
        li      $v0, 2              # print_float prints $f12
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra

# print_double_line(label $a0, value $f12/$f13): "label value\n"
print_double_line:
        li      $v0, 4
        syscall
        li      $v0, 3              # print_double prints $f12/$f13
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra

# print_int_line(label $a0, value $a1): "label value\n"
print_int_line:
        li      $v0, 4
        syscall
        li      $v0, 1
        move    $a0, $a1
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra

# print_hex_line(label $a0, value $a1): "label 0x........\n"
print_hex_line:
        li      $v0, 4
        syscall
        li      $v0, 34
        move    $a0, $a1
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra
