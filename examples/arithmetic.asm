# =============================================================================
#  arithmetic.asm - Integer arithmetic
# =============================================================================
#  What this teaches
#    * Loading variables from memory (lw) into registers.
#    * add / addi / sub / mul, and how div leaves its results in two special
#      registers: LO (quotient) and HI (remainder), read with mflo / mfhi.
#    * Integer division truncates toward zero, so -17 / 5 = -3 and
#      -17 % 5 = -2.
#    * mult produces a 64-bit product in HI:LO; mul keeps only the low half.
#    * One 32-bit pattern can be printed as signed, unsigned or hex.
#    * Values needed after a function call are kept in $s registers, and
#      HI / LO are copied out before calling: a function may change the $t
#      registers, HI and LO (see functions.asm).
#
#  Try this in the simulator
#    * Step (F7) to the "div" instruction and watch HI and LO at the bottom of
#      the Integer registers tab.
#    * Switch the register value format between hex and decimal to see the
#      same numbers in both forms.
#    * Select "mult" in the Text Segment and open the Instruction Inspector to
#      see how its machine code splits into op / rs / rt / rd / shamt / funct.
#
#  Settings: defaults.
# =============================================================================

        .data
a_val:  .word   17
b_val:  .word   5

s_head: .asciiz "Integer arithmetic with a = 17 and b = 5\n"
s_add:  .asciiz "a + b        = "
s_sub:  .asciiz "a - b        = "
s_addi: .asciiz "a + (-20)    = "
s_mul:  .asciiz "a * b        = "
s_div:  .asciiz "a / b        = "
s_rem:  .asciiz "a % b        = "
s_ndiv: .asciiz "-a / b       = "
s_nrem: .asciiz "-a % b       = "
s_expr: .asciiz "(a+b)*(a-b)  = "
s_big:  .asciiz "\n100000 * 100000 = 10000000000 needs more than 32 bits.\nmult puts the 64-bit product in HI (upper half) and LO (lower half):\n"
s_hi:   .asciiz "HI = "
s_lo:   .asciiz "LO = "
s_mul32: .asciiz "mul keeps only LO: "
s_bits: .asciiz "\nThe bit pattern 0xffffffff read three ways:\n"
s_sgn:  .asciiz "signed   (service 1):  "
s_uns:  .asciiz "unsigned (service 36): "
s_hex:  .asciiz "hex      (service 34): "

        .text
        .globl  main
main:
        lw      $s0, a_val          # $s0 = a = 17 (load a word from memory)
        lw      $s1, b_val          # $s1 = b = 5

        li      $v0, 4              # print the heading
        la      $a0, s_head
        syscall

        # ---- addition and subtraction ---------------------------------------
        add     $a1, $s0, $s1       # a + b
        la      $a0, s_add
        jal     print_line          # prints the label in $a0, value in $a1

        sub     $a1, $s0, $s1       # a - b
        la      $a0, s_sub
        jal     print_line

        addi    $a1, $s0, -20       # immediates may be negative
        la      $a0, s_addi
        jal     print_line

        # ---- multiplication -------------------------------------------------
        mul     $a1, $s0, $s1       # a * b (low 32 bits of the product)
        la      $a0, s_mul
        jal     print_line

        # ---- division: quotient in LO, remainder in HI ----------------------
        div     $s0, $s1            # LO = a / b, HI = a % b
        mflo    $s2                 # copy the quotient out of LO
        mfhi    $s3                 # and the remainder out of HI, before any
                                    # call: a function may change HI and LO
        la      $a0, s_div
        move    $a1, $s2
        jal     print_line
        la      $a0, s_rem
        move    $a1, $s3
        jal     print_line

        neg     $t0, $s0            # $t0 = -a (pseudo: sub $t0, $zero, $s0)
        div     $t0, $s1            # truncates toward zero
        mflo    $s2                 # -17 / 5 = -3
        mfhi    $s3                 # the remainder takes the dividend's sign: -2
        la      $a0, s_ndiv
        move    $a1, $s2
        jal     print_line
        la      $a0, s_nrem
        move    $a1, $s3
        jal     print_line

        # ---- a small expression: (a + b) * (a - b) ---------------------------
        add     $t0, $s0, $s1       # t0 = a + b
        sub     $t1, $s0, $s1       # t1 = a - b
        mul     $a1, $t0, $t1       # a1 = t0 * t1
        la      $a0, s_expr
        jal     print_line

        # ---- 64-bit products with mult --------------------------------------
        li      $v0, 4
        la      $a0, s_big
        syscall
        li      $s2, 100000         # does not fit in 16 bits: li becomes lui + ori
        mult    $s2, $s2            # HI:LO = 100000 * 100000
        mfhi    $s3                 # copy both halves out before calling
        mflo    $s4
        la      $a0, s_hi
        move    $a1, $s3
        jal     print_hex_line
        la      $a0, s_lo
        move    $a1, $s4
        jal     print_hex_line
        mul     $a1, $s2, $s2       # only the low 32 bits survive
        la      $a0, s_mul32
        jal     print_line

        # ---- one bit pattern, three interpretations -------------------------
        li      $v0, 4
        la      $a0, s_bits
        syscall
        li      $s2, -1             # all 32 bits set: 0xffffffff

        li      $v0, 4
        la      $a0, s_sgn
        syscall
        li      $v0, 1              # print_int treats it as signed
        move    $a0, $s2
        syscall
        jal     print_newline

        li      $v0, 4
        la      $a0, s_uns
        syscall
        li      $v0, 36             # print_unsigned
        move    $a0, $s2
        syscall
        jal     print_newline

        li      $v0, 4
        la      $a0, s_hex
        syscall
        li      $v0, 34             # print_hex
        move    $a0, $s2
        syscall
        jal     print_newline

        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# print_line: print the string at $a0, then the signed integer in $a1, then a
# newline. A tiny helper so main stays readable (functions.asm explains jal/jr).
# -----------------------------------------------------------------------------
print_line:
        li      $v0, 4              # print the label (its address is in $a0)
        syscall
        move    $a0, $a1            # print the value
        li      $v0, 1
        syscall
        li      $v0, 11             # print_char '\n'
        li      $a0, '\n'
        syscall
        jr      $ra                 # return to the caller

# print_hex_line: like print_line, but prints $a1 in hexadecimal (service 34).
print_hex_line:
        li      $v0, 4
        syscall
        move    $a0, $a1
        li      $v0, 34
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra

# print_newline: print a single '\n'.
print_newline:
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra
