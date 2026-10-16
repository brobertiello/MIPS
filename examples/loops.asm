# =============================================================================
#  loops.asm - for, while, do-while and nested loops
# =============================================================================
#  What this teaches
#    * A loop is a label plus a conditional branch back to it.
#    * for loop: initialise, test, body, update (counting 1..10).
#    * while loop: test first, maybe zero iterations (sum of 1..100).
#    * do-while loop: body first, then test (powers of two below 1000).
#    * Nested loops: an inner loop whose length depends on the outer counter.
#    * Counting down with bgtz.
#    * Pseudo branches such as "bgt $t0, $t1, done" expand into slt + beq/bne
#      using the assembler temporary $at; with a constant, as in
#      "bgt $t0, 10, done", a "li $at, 10" comes first.
#
#  Try this in the simulator
#    * Set a breakpoint (F9 or click the gutter) on the "add $s1, $s1, $t0"
#      line of the while loop and press F5 repeatedly: each press runs one
#      iteration, and you can watch $t0 and $s1 in the Registers tab.
#    * Compare the source line "bgt $t0, 10, for_done" with the three real
#      instructions it became in the Text Segment (addiu, slt, bne): the
#      addiu is the "li $at, 10".
#    * Slow the run speed down (toolbar) to watch the loops execute.
#
#  Settings: defaults.
# =============================================================================

        .data
s_for:     .asciiz "For loop, counting from 1 to 10:\n"
s_comma:   .asciiz ", "
s_while:   .asciiz "While loop, sum of 1..100 = "
s_do:      .asciiz "Do-while loop, powers of 2 below 1000:\n"
s_nested:  .asciiz "Nested loops:\n"
s_count:   .asciiz "Countdown: "
s_liftoff: .asciiz "Liftoff!\n"

        .text
        .globl  main
main:
        # ---- for (i = 1; i <= 10; i++) print i --------------------------------
        li      $v0, 4
        la      $a0, s_for
        syscall
        li      $t0, 1              # i = 1
for_loop:
        bgt     $t0, 10, for_done   # leave when i > 10
        li      $v0, 1              # print i
        move    $a0, $t0
        syscall
        beq     $t0, 10, for_next   # no comma after the last number
        li      $v0, 4
        la      $a0, s_comma
        syscall
for_next:
        addi    $t0, $t0, 1         # i++
        j       for_loop
for_done:
        li      $v0, 11             # newline
        li      $a0, '\n'
        syscall

        # ---- while (i <= 100) { sum += i; i++; } ------------------------------
        li      $t0, 1              # i = 1
        li      $s1, 0              # sum = 0
while_loop:
        bgt     $t0, 100, while_done
        add     $s1, $s1, $t0       # sum += i
        addi    $t0, $t0, 1         # i++
        j       while_loop
while_done:
        li      $v0, 4
        la      $a0, s_while
        syscall
        li      $v0, 1
        move    $a0, $s1            # 5050
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        # ---- do { print p; p = p * 2; } while (p < 1000) ----------------------
        li      $v0, 4
        la      $a0, s_do
        syscall
        li      $t0, 1              # p = 1
do_loop:
        li      $v0, 1              # print p
        move    $a0, $t0
        syscall
        li      $v0, 11             # followed by a space
        li      $a0, ' '
        syscall
        sll     $t0, $t0, 1         # p = p * 2 (shifting left by 1 doubles)
        blt     $t0, 1000, do_loop  # repeat while p < 1000
        li      $v0, 11
        li      $a0, '\n'
        syscall

        # ---- nested: row r (1..5) prints r stars -----------------------------
        li      $v0, 4
        la      $a0, s_nested
        syscall
        li      $t0, 1              # row = 1
outer:
        li      $t1, 0              # col = 0
inner:
        li      $v0, 11             # print '*'
        li      $a0, '*'
        syscall
        addi    $t1, $t1, 1         # col++
        blt     $t1, $t0, inner     # while col < row
        li      $v0, 11             # end of the row
        li      $a0, '\n'
        syscall
        addi    $t0, $t0, 1         # row++
        ble     $t0, 5, outer       # while row <= 5

        # ---- countdown from 5 with bgtz -------------------------------------
        li      $v0, 4
        la      $a0, s_count
        syscall
        li      $t0, 5
countdown:
        li      $v0, 1
        move    $a0, $t0
        syscall
        li      $v0, 11
        li      $a0, ' '
        syscall
        addi    $t0, $t0, -1
        bgtz    $t0, countdown      # real instruction: branch if $t0 > 0
        li      $v0, 4
        la      $a0, s_liftoff
        syscall

        li      $v0, 10             # exit
        syscall
