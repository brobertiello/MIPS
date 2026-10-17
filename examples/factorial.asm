# =============================================================================
#  factorial.asm - Recursion and stack frames
# =============================================================================
#  What this teaches
#    * A recursive function: fact(n) = 1 when n < 2, else n * fact(n - 1).
#    * Every call gets its own stack frame holding the saved $ra and n, so
#      the calls do not overwrite each other's data.
#    * The stack grows DOWN: "addi $sp, $sp, -8" pushes, "addi $sp, $sp, 8"
#      pops. Every push must be matched by a pop before returning.
#    * 32-bit integers overflow: 13! = 6227020800 does not fit.
#
#  Try this in the simulator
#    * Set a breakpoint on the "jal fact" inside fact, run (F5) and keep
#      pressing F5. main calls fact(n) for n = 0 to 12, and within one of
#      those calls each stop is one level deeper: $sp goes down by 8 and the
#      Memory tab's stack view shows one more frame (saved $ra and n). When
#      main moves on to the next n the recursion starts again from the top,
#      so $sp jumps back up; fact(12), the last call, stops 11 times.
#    * Then remove the breakpoint and step (F7) through the returns: $v0
#      grows 1, 2, 6, 24, ... as the frames are popped.
#    * Use Step Back (F8) to rewind a return and watch the frame reappear.
#    * Step Over (F10) on the "jal fact" in main computes a whole factorial,
#      recursion included, in one step. Inside fact, Step Out (F11) finishes
#      only the current level: it stops just after the "jal fact" of the
#      fact one level up, with $sp back at that level's frame.
#
#  Settings: defaults.
# =============================================================================

        .data
s_title: .asciiz "Recursive factorial\n"
s_bang:  .asciiz "! = "
s_limit: .asciiz "13! does not fit in 32 bits (it is 6227020800), so we stop at 12.\n"

        .text
        .globl  main
main:
        li      $v0, 4
        la      $a0, s_title
        syscall

        li      $s0, 0              # n = 0
main_loop:
        move    $a0, $s0
        jal     fact                # $v0 = n!
        move    $s1, $v0

        li      $v0, 1              # print "n! = value"
        move    $a0, $s0
        syscall
        li      $v0, 4
        la      $a0, s_bang
        syscall
        li      $v0, 1
        move    $a0, $s1
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        addi    $s0, $s0, 1
        ble     $s0, 12, main_loop  # n = 0 .. 12

        li      $v0, 4
        la      $a0, s_limit
        syscall
        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# fact(n $a0) -> $v0 = n!
#
#   stack frame (8 bytes):   4($sp) = saved $ra
#                            0($sp) = saved n ($a0)
# -----------------------------------------------------------------------------
fact:
        addi    $sp, $sp, -8        # push the frame
        sw      $ra, 4($sp)         # the recursive jal will overwrite $ra
        sw      $a0, 0($sp)         # and the recursive call changes $a0

        slti    $t0, $a0, 2         # base case: n < 2 ?
        beqz    $t0, fact_recurse
        li      $v0, 1              # 0! = 1! = 1
        addi    $sp, $sp, 8         # pop the frame before returning
        jr      $ra

fact_recurse:
        addi    $a0, $a0, -1        # argument n - 1
        jal     fact                # $v0 = (n - 1)!
        lw      $a0, 0($sp)         # get our own n back
        lw      $ra, 4($sp)         # and our own return address
        addi    $sp, $sp, 8         # pop the frame
        mul     $v0, $a0, $v0       # n * (n - 1)!
        jr      $ra
