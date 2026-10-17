# =============================================================================
#  functions.asm - Calling conventions: jal, jr, arguments, the stack
# =============================================================================
#  What this teaches
#    * jal saves the return address in $ra and jumps; jr $ra returns.
#    * Arguments go in $a0..$a3, the result comes back in $v0.
#    * Leaf functions (that call nobody) can skip the stack entirely.
#    * Non-leaf functions must save $ra (and any $s registers they use) in a
#      stack frame, because their own jal overwrites $ra.
#    * $s0..$s7 are "callee-saved": a function may use them only if it puts
#      the old values back. $t0..$t9 may be destroyed by any call.
#    * Passing addresses (pointers) so a function can change the caller's
#      variables (swap).
#
#  Try this in the simulator
#    * Set a breakpoint inside sum_of_squares (on its "jal square") and run:
#      look at $ra, then step into square and watch $ra change.
#    * Switch the Memory tab to its stack view while inside sum_of_squares to
#      see the saved $ra, $s0 and $s1 at $sp+0, $sp+4 and $sp+8.
#    * Step back (F8) over a "jr $ra" to return into the function again.
#    * Step Over (F10) on a "jal" in main runs the whole call at once and
#      stops on the next line of main; Step Out (F11) inside a function runs
#      to its "jr $ra" and stops in the caller, just after the "jal".
#
#  Settings: defaults.
# =============================================================================

        .data
x:          .word   1
y:          .word   2
s_square:   .asciiz "square(7) = "
s_sumsq:    .asciiz "sum_of_squares(3, 4) = "
s_max3:     .asciiz "max3(12, 45, 27) = "
s_before:   .asciiz "before swap: x = "
s_after:    .asciiz "after swap:  x = "
s_y:        .asciiz ", y = "
s_saved:    .asciiz "$s0 survived all the calls: "
nl:         .asciiz "\n"

        .text
        .globl  main
main:
        # main ends with the exit syscall instead of "jr $ra", so it does not
        # need to save its own $ra.
        li      $s0, 2024           # a value we expect to survive every call

        # ---- a leaf function ---------------------------------------------------
        li      $a0, 7
        jal     square              # $v0 = 49
        la      $a0, s_square
        move    $a1, $v0
        jal     print_labeled_int

        # ---- a non-leaf function -----------------------------------------------
        li      $a0, 3
        li      $a1, 4
        jal     sum_of_squares      # $v0 = 3*3 + 4*4 = 25
        la      $a0, s_sumsq
        move    $a1, $v0
        jal     print_labeled_int

        # ---- three arguments ---------------------------------------------------
        li      $a0, 12
        li      $a1, 45
        li      $a2, 27
        jal     max3                # $v0 = 45
        la      $a0, s_max3
        move    $a1, $v0
        jal     print_labeled_int

        # ---- passing addresses ---------------------------------------------------
        la      $a0, s_before
        jal     print_xy
        la      $a0, x              # pass the ADDRESSES of x and y
        la      $a1, y
        jal     swap
        la      $a0, s_after
        jal     print_xy

        # ---- $s0 was preserved by every function -----------------------------
        la      $a0, s_saved
        move    $a1, $s0
        jal     print_labeled_int

        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# square(n $a0) -> $v0 = n * n            (leaf: no stack frame needed)
# -----------------------------------------------------------------------------
square:
        mul     $v0, $a0, $a0
        jr      $ra

# -----------------------------------------------------------------------------
# sum_of_squares(a $a0, b $a1) -> $v0 = a*a + b*b
# Non-leaf: it calls square twice, so it saves $ra. It keeps b and the
# partial sum in $s0 / $s1 across the calls, so it saves those too.
#
#   stack frame (12 bytes):   8($sp) = saved $s1
#                             4($sp) = saved $s0
#                             0($sp) = saved $ra
# -----------------------------------------------------------------------------
sum_of_squares:
        addi    $sp, $sp, -12       # push a 12-byte frame
        sw      $ra, 0($sp)
        sw      $s0, 4($sp)
        sw      $s1, 8($sp)

        move    $s0, $a1            # remember b (square may change $a1)
        jal     square              # $v0 = a * a   ($a0 already holds a)
        move    $s1, $v0            # partial sum
        move    $a0, $s0
        jal     square              # $v0 = b * b
        add     $v0, $s1, $v0       # result = a*a + b*b

        lw      $ra, 0($sp)         # restore everything we saved ...
        lw      $s0, 4($sp)
        lw      $s1, 8($sp)
        addi    $sp, $sp, 12        # ... and pop the frame
        jr      $ra

# -----------------------------------------------------------------------------
# max3(a $a0, b $a1, c $a2) -> $v0 = the largest of the three
# -----------------------------------------------------------------------------
max3:
        move    $v0, $a0            # best = a
        bge     $v0, $a1, max3_c    # if (b > best) best = b
        move    $v0, $a1
max3_c:
        bge     $v0, $a2, max3_done # if (c > best) best = c
        move    $v0, $a2
max3_done:
        jr      $ra

# -----------------------------------------------------------------------------
# swap(px $a0, py $a1): exchange the words at the two addresses
# -----------------------------------------------------------------------------
swap:
        lw      $t0, 0($a0)         # t0 = *px
        lw      $t1, 0($a1)         # t1 = *py
        sw      $t1, 0($a0)         # *px = t1
        sw      $t0, 0($a1)         # *py = t0
        jr      $ra

# -----------------------------------------------------------------------------
# print_labeled_int(label $a0, value $a1): print "label value\n"
# -----------------------------------------------------------------------------
print_labeled_int:
        li      $v0, 4
        syscall
        li      $v0, 1
        move    $a0, $a1
        syscall
        li      $v0, 4
        la      $a0, nl
        syscall
        jr      $ra

# -----------------------------------------------------------------------------
# print_xy(label $a0): print "label <x>, y = <y>\n" (reads the variables)
# -----------------------------------------------------------------------------
print_xy:
        li      $v0, 4
        syscall                     # the label
        li      $v0, 1
        lw      $a0, x
        syscall
        li      $v0, 4
        la      $a0, s_y
        syscall
        li      $v0, 1
        lw      $a0, y
        syscall
        li      $v0, 4
        la      $a0, nl
        syscall
        jr      $ra
