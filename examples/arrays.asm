# =============================================================================
#  arrays.asm - Arrays of words: indexing, traversal, statistics, 2-D arrays
# =============================================================================
#  What this teaches
#    * An array is consecutive words in memory; element i is at
#      base + i * 4 (each word is 4 bytes).
#    * Two ways to walk an array: an index (i * 4 computed with sll) or a
#      pointer that moves 4 bytes at a time.
#    * Computing sum, minimum, maximum, average and a count in one pass.
#    * Reversing an array in place with two pointers.
#    * A 2-D array (matrix) stored row by row: element [r][c] is at
#      base + (r * columns + c) * 4.
#
#  Try this in the simulator
#    * Open the Memory tab at .data (0x10010000) with the decimal format: the
#      first ten words are the array. Run, and watch "Reversed" rewrite them
#      (recently written bytes are highlighted).
#    * Hover a word in the Memory tab to see it as signed, unsigned and hex.
#    * The Labels & Variables tab shows where "numbers" and "matrix" were
#      placed and their current values: once the reversal loop has run, the
#      ten numbers of "numbers" are listed in the opposite order. Step Over
#      (F10) on a "jal print_labeled" runs that whole call as one step.
#
#  Settings: defaults.
# =============================================================================

        .data
numbers: .word  34, -5, 72, 18, 0, 91, -23, 56, 7, 40
count:   .word  10

matrix:  .word  1, 2, 3, 4          # row 0
         .word  5, 6, 7, 8          # row 1
         .word  9, 10, 11, 12       # row 2
rows:    .word  3
cols:    .word  4

s_array: .asciiz "Array:   "
s_elem:  .asciiz "numbers[3] = "
s_sum:   .asciiz "Sum     = "
s_min:   .asciiz "Minimum = "
s_max:   .asciiz "Maximum = "
s_avg:   .asciiz "Average = "
s_even:  .asciiz "Evens   = "
s_rev:   .asciiz "Reversed:"
s_rows:  .asciiz "Matrix row sums:"
s_m21:   .asciiz "matrix[2][1] = "

        .text
        .globl  main
main:
        # ---- print the array --------------------------------------------------
        li      $v0, 4
        la      $a0, s_array
        syscall
        la      $a0, numbers
        lw      $a1, count
        jal     print_array

        # ---- direct indexing: numbers[3] -------------------------------------
        li      $t0, 3              # index i = 3
        sll     $t0, $t0, 2         # byte offset = i * 4
        lw      $a1, numbers($t0)   # load from (address of numbers) + offset
        la      $a0, s_elem
        jal     print_labeled

        # ---- one pass: sum, min, max, number of even values ------------------
        la      $t0, numbers        # pointer to the current element
        lw      $t1, count          # elements left
        li      $s0, 0              # sum
        lw      $s1, 0($t0)         # min = first element
        lw      $s2, 0($t0)         # max = first element
        li      $s3, 0              # evens
stats_loop:
        lw      $t2, 0($t0)         # x = *pointer
        add     $s0, $s0, $t2       # sum += x
        bge     $t2, $s1, not_min   # if (x < min) min = x
        move    $s1, $t2
not_min:
        ble     $t2, $s2, not_max   # if (x > max) max = x
        move    $s2, $t2
not_max:
        andi    $t3, $t2, 1         # lowest bit 0 means even
        bnez    $t3, not_even
        addi    $s3, $s3, 1
not_even:
        addi    $t0, $t0, 4         # pointer++ (one word)
        addi    $t1, $t1, -1
        bgtz    $t1, stats_loop

        la      $a0, s_sum
        move    $a1, $s0
        jal     print_labeled
        la      $a0, s_min
        move    $a1, $s1
        jal     print_labeled
        la      $a0, s_max
        move    $a1, $s2
        jal     print_labeled
        lw      $t1, count
        div     $s0, $t1            # integer average = sum / count
        mflo    $a1
        la      $a0, s_avg
        jal     print_labeled
        la      $a0, s_even
        move    $a1, $s3
        jal     print_labeled

        # ---- reverse in place: swap the ends and move both pointers inward ---
        la      $t0, numbers        # left = &numbers[0]
        lw      $t1, count
        addi    $t1, $t1, -1
        sll     $t1, $t1, 2
        add     $t1, $t0, $t1       # right = &numbers[count - 1]
rev_loop:
        bge     $t0, $t1, rev_done  # stop when the pointers meet or cross
        lw      $t2, 0($t0)         # swap *left and *right
        lw      $t3, 0($t1)
        sw      $t3, 0($t0)
        sw      $t2, 0($t1)
        addi    $t0, $t0, 4         # left++
        addi    $t1, $t1, -4        # right--
        j       rev_loop
rev_done:
        li      $v0, 4
        la      $a0, s_rev
        syscall
        la      $a0, numbers
        lw      $a1, count
        jal     print_array

        # ---- 2-D array: sum each row of the 3 x 4 matrix --------------------
        li      $v0, 4
        la      $a0, s_rows
        syscall
        lw      $s4, rows
        lw      $s5, cols
        li      $s6, 0              # r = 0
row_loop:
        li      $s7, 0              # row sum
        li      $t5, 0              # c = 0
col_loop:
        mul     $t6, $s6, $s5       # r * cols
        add     $t6, $t6, $t5       # r * cols + c
        sll     $t6, $t6, 2         # ... * 4 bytes
        lw      $t7, matrix($t6)    # matrix[r][c]
        add     $s7, $s7, $t7
        addi    $t5, $t5, 1
        blt     $t5, $s5, col_loop
        li      $v0, 11             # print ' ' and the row sum
        li      $a0, ' '
        syscall
        li      $v0, 1
        move    $a0, $s7
        syscall
        addi    $s6, $s6, 1
        blt     $s6, $s4, row_loop
        li      $v0, 11
        li      $a0, '\n'
        syscall

        li      $t0, 2              # matrix[2][1]
        mul     $t0, $t0, $s5       # 2 * cols
        addi    $t0, $t0, 1         # + 1
        sll     $t0, $t0, 2         # * 4
        lw      $a1, matrix($t0)
        la      $a0, s_m21
        jal     print_labeled

        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# print_array(address $a0, length $a1): prints " x" for every element, then '\n'.
# -----------------------------------------------------------------------------
print_array:
        move    $t0, $a0            # $a0 is needed for syscalls, so copy it
        move    $t1, $a1
pa_loop:
        blez    $t1, pa_done
        li      $v0, 11             # a space before each number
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

# print_labeled(label $a0, value $a1): prints the label, the value and '\n'.
print_labeled:
        li      $v0, 4
        syscall
        li      $v0, 1
        move    $a0, $a1
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra
