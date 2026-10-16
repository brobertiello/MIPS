# =============================================================================
#  bubble_sort.asm - Sorting an array in place
# =============================================================================
#  What this teaches
#    * Nested loops over an array with pointer arithmetic.
#    * Comparing neighbours and swapping them with lw / sw.
#    * Optimising with a "swapped" flag: stop as soon as a pass makes no
#      swaps, and shrink the range after every pass (the largest remaining
#      value has "bubbled" to the end).
#    * Functions that take an array address and a length, and return two
#      results ($v0 and $v1).
#
#  Try this in the simulator
#    * Show the Memory tab at .data in decimal: the first ten words are the
#      array. Run slowly (speed 30 or 100 instr/s) and watch the values
#      move; recently written words are highlighted.
#    * Put a breakpoint on "sw $t3, 0($t0)" (the swap) and press F5 to run
#      from one swap to the next.
#    * Compare the swap count with the number of "inversions" in the input:
#      bubble sort performs exactly one swap per inversion.
#
#  Settings: defaults.
# =============================================================================

        .data
array:    .word  64, 25, 12, 22, 11, 90, 3, 47, 58, 31
length:   .word  10
s_before: .asciiz "Before:"
s_after:  .asciiz "After: "
s_passes: .asciiz "Passes: "
s_swaps:  .asciiz ", swaps: "

        .text
        .globl  main
main:
        li      $v0, 4
        la      $a0, s_before
        syscall
        la      $a0, array
        lw      $a1, length
        jal     print_array

        la      $a0, array
        lw      $a1, length
        jal     bubble_sort         # $v0 = passes, $v1 = swaps
        move    $s0, $v0
        move    $s1, $v1

        li      $v0, 4
        la      $a0, s_after
        syscall
        la      $a0, array
        lw      $a1, length
        jal     print_array

        li      $v0, 4              # "Passes: P, swaps: S"
        la      $a0, s_passes
        syscall
        li      $v0, 1
        move    $a0, $s0
        syscall
        li      $v0, 4
        la      $a0, s_swaps
        syscall
        li      $v0, 1
        move    $a0, $s1
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# bubble_sort(array $a0, n $a1) -> $v0 = passes made, $v1 = swaps made
# Sorts the n words at $a0 into ascending order. A leaf function: it only
# uses $t registers, so it needs no stack frame.
# -----------------------------------------------------------------------------
bubble_sort:
        li      $v0, 0              # passes = 0
        li      $v1, 0              # swaps = 0
        addi    $t9, $a1, -1        # $t9 = comparisons in this pass (n - 1)
bs_pass:
        blez    $t9, bs_done        # nothing left to compare
        addi    $v0, $v0, 1         # passes++
        li      $t8, 0              # swapped = false
        move    $t0, $a0            # $t0 = &array[0]
        move    $t1, $t9            # comparisons left in this pass
bs_inner:
        lw      $t2, 0($t0)         # left neighbour
        lw      $t3, 4($t0)         # right neighbour
        ble     $t2, $t3, bs_no_swap
        sw      $t3, 0($t0)         # out of order: swap them
        sw      $t2, 4($t0)
        li      $t8, 1              # swapped = true
        addi    $v1, $v1, 1         # swaps++
bs_no_swap:
        addi    $t0, $t0, 4         # move one element to the right
        addi    $t1, $t1, -1
        bgtz    $t1, bs_inner
        beqz    $t8, bs_done        # no swaps in a whole pass: sorted
        addi    $t9, $t9, -1        # the last element is now in place
        j       bs_pass
bs_done:
        jr      $ra

# -----------------------------------------------------------------------------
# print_array(array $a0, n $a1): print " x" for each element, then '\n'
# -----------------------------------------------------------------------------
print_array:
        move    $t0, $a0
        move    $t1, $a1
pa_loop:
        blez    $t1, pa_done
        li      $v0, 11
        li      $a0, ' '
        syscall
        li      $v0, 1
        lw      $a0, 0($t0)
        syscall
        addi    $t0, $t0, 4
        addi    $t1, $t1, -1
        j       pa_loop
pa_done:
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra
