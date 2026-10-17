# =============================================================================
#  conditionals.asm - if / else, else-if chains, conditional moves, switch
# =============================================================================
#  What this teaches
#    * if / else with branches that jump OVER the code that should not run.
#    * Testing a bit (andi ... 1) to decide even / odd.
#    * else-if chains using pseudo branches with constants (bge $t0, 90, ...).
#    * A branch-free maximum using slt + movn (conditional move).
#    * A switch statement implemented with a jump table: an array of code
#      addresses in .data, indexed by the case number, followed by jr.
#    * Using an unsigned compare (bgeu) to reject both negative and too-large
#      case numbers with a single test.
#
#  Try this in the simulator
#    * In the Labels & Variables tab, look at jump_table in .data: its words
#      hold the addresses of case_0 .. case_3 (compare with the Text Segment).
#    * Step (F7) through the switch and watch $t2 receive a code address just
#      before "jr $t2" jumps there.
#    * Watch $at in the Registers tab: pseudo branches with constants use it.
#
#  Settings: defaults.
# =============================================================================

        .data
numbers:    .word   42, -7, 0, 15
scores:     .word   95, 83, 71, 65, 42
cases:      .word   0, 1, 2, 3, 7, -1

s_is:       .asciiz " is "
s_pos:      .asciiz "positive"
s_neg:      .asciiz "negative"
s_zero:     .asciiz "zero"
s_even:     .asciiz " and even\n"
s_odd:      .asciiz " and odd\n"
s_score:    .asciiz "Score "
s_arrow:    .asciiz " -> grade "
s_arrow_sw: .asciiz " -> "
s_max1:     .asciiz "max(17, 42) with a branch = "
s_max2:     .asciiz "max(-3, -8) without a branch = "
s_switch:   .asciiz "switch: "
s_c0:       .asciiz "zero\n"
s_c1:       .asciiz "one\n"
s_c2:       .asciiz "two\n"
s_c3:       .asciiz "three\n"
s_cdef:     .asciiz "something else (default case)\n"

jump_table: .word   case_0, case_1, case_2, case_3   # addresses of code!

        .text
        .globl  main
main:
        # ======================================================================
        # Part 1: sign and parity of each number
        # ======================================================================
        la      $s0, numbers        # $s0 = pointer to the current number
        li      $s1, 4              # $s1 = how many numbers are left
sign_loop:
        lw      $s2, 0($s0)         # $s2 = the number to classify
        li      $v0, 1              # print it
        move    $a0, $s2
        syscall
        li      $v0, 4
        la      $a0, s_is
        syscall

        # if (n > 0) "positive" else if (n < 0) "negative" else "zero"
        la      $a0, s_pos          # guess "positive"
        bgtz    $s2, sign_print     # n > 0: guess was right
        la      $a0, s_neg          # otherwise try "negative"
        bltz    $s2, sign_print     # n < 0
        la      $a0, s_zero         # neither: it is zero
sign_print:
        li      $v0, 4
        syscall

        # if ((n & 1) == 0) "even" else "odd" -- works for negatives too
        andi    $t0, $s2, 1         # keep only the lowest bit
        la      $a0, s_odd
        bnez    $t0, parity_print   # lowest bit 1: odd
        la      $a0, s_even
parity_print:
        li      $v0, 4
        syscall

        addi    $s0, $s0, 4         # next word (4 bytes further)
        addi    $s1, $s1, -1
        bnez    $s1, sign_loop

        # ======================================================================
        # Part 2: an else-if chain that turns scores into letter grades
        # ======================================================================
        la      $s0, scores
        li      $s1, 5
grade_loop:
        lw      $s2, 0($s0)
        li      $v0, 4
        la      $a0, s_score
        syscall
        li      $v0, 1
        move    $a0, $s2
        syscall
        li      $v0, 4
        la      $a0, s_arrow
        syscall

        bge     $s2, 90, grade_a    # if (score >= 90) A
        bge     $s2, 80, grade_b    # else if (score >= 80) B
        bge     $s2, 70, grade_c    # else if (score >= 70) C
        bge     $s2, 60, grade_d    # else if (score >= 60) D
        li      $a0, 'F'            # else F
        j       grade_print
grade_a:
        li      $a0, 'A'
        j       grade_print
grade_b:
        li      $a0, 'B'
        j       grade_print
grade_c:
        li      $a0, 'C'
        j       grade_print
grade_d:
        li      $a0, 'D'
grade_print:
        li      $v0, 11             # print the letter
        syscall
        li      $a0, '\n'
        syscall                     # $v0 is still 11

        addi    $s0, $s0, 4
        addi    $s1, $s1, -1
        bnez    $s1, grade_loop

        # ======================================================================
        # Part 3: maximum of two numbers, with and without a branch
        # ======================================================================
        li      $t0, 17
        li      $t1, 42
        move    $t2, $t0            # max = a
        bge     $t0, $t1, max_done  # if (a >= b) keep it
        move    $t2, $t1            # else max = b
max_done:
        li      $v0, 4
        la      $a0, s_max1
        syscall
        li      $v0, 1
        move    $a0, $t2
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        li      $t0, -3
        li      $t1, -8
        slt     $t3, $t0, $t1       # $t3 = 1 if a < b
        move    $t2, $t0            # max = a ...
        movn    $t2, $t1, $t3       # ... replaced by b when $t3 != 0
        li      $v0, 4
        la      $a0, s_max2
        syscall
        li      $v0, 1
        move    $a0, $t2
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        # ======================================================================
        # Part 4: switch (n) { case 0..3: ... default: ... } via a jump table
        # ======================================================================
        la      $s0, cases
        li      $s1, 6
switch_loop:
        lw      $s2, 0($s0)         # n = the case to try
        li      $v0, 4
        la      $a0, s_switch
        syscall
        li      $v0, 1
        move    $a0, $s2
        syscall
        li      $v0, 4
        la      $a0, s_arrow_sw
        syscall

        la      $a0, s_cdef         # default message
        bgeu    $s2, 4, switch_end  # n >= 4 unsigned: -1 is 0xffffffff, so it goes here too
        sll     $t1, $s2, 2         # byte offset = n * 4
        lw      $t2, jump_table($t1)  # $t2 = address of the code for case n
        jr      $t2                 # jump there
case_0:
        la      $a0, s_c0
        j       switch_end          # "break"
case_1:
        la      $a0, s_c1
        j       switch_end
case_2:
        la      $a0, s_c2
        j       switch_end
case_3:
        la      $a0, s_c3
switch_end:
        li      $v0, 4
        syscall

        addi    $s0, $s0, 4
        addi    $s1, $s1, -1
        bnez    $s1, switch_loop

        li      $v0, 10             # exit
        syscall
