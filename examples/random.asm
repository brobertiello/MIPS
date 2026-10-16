# =============================================================================
#  random.asm - Random numbers (services 40, 41, 42 and 43)
# =============================================================================
#  What this teaches
#    * set_seed (40): $a0 = generator id, $a1 = seed. The same seed always
#      gives the same sequence, which makes programs repeatable and easy to
#      debug. Remove the seeding code to get different numbers every run.
#    * random_int_range (42): $a0 = generator id, $a1 = upper bound; the
#      result in $a0 is in [0, bound), so add 1 for a die roll of 1..6.
#    * random_int (41): any 32-bit value. random_float (43): $f0 in [0, 1).
#    * Counting results in an array (a histogram) indexed by the value.
#
#  Try this in the simulator
#    * Run (F5) twice: the output is identical because of the fixed seed.
#      Change the seed (the "li $a1, 2024" line), assemble and run again.
#    * Watch the "counts" array in the Memory tab fill up while the dice
#      roll (show it in decimal).
#
#  Settings: defaults.
# =============================================================================

        .data
counts:   .word  0, 0, 0, 0, 0, 0   # how often each face 1..6 came up
s_title:  .asciiz "Rolling a six-sided die 20 times:\n"
s_face:   .asciiz "  "
s_colon:  .asciiz ": "
s_int:    .asciiz "A random 32-bit integer: "
s_float:  .asciiz "A random float in [0, 1): "

        .text
        .globl  main
main:
        # ---- seed generator 0 so every run produces the same numbers --------
        li      $v0, 40             # set_seed
        li      $a0, 0              # generator id 0
        li      $a1, 2024           # the seed
        syscall

        li      $v0, 4
        la      $a0, s_title
        syscall

        li      $s0, 0              # rolls made
roll_loop:
        li      $v0, 42             # random_int_range
        li      $a0, 0              # generator 0
        li      $a1, 6              # result in 0..5
        syscall
        addi    $s1, $a0, 1         # die face 1..6

        sll     $t0, $a0, 2         # counts[face - 1]++
        lw      $t1, counts($t0)
        addi    $t1, $t1, 1
        sw      $t1, counts($t0)

        li      $v0, 1              # print the roll
        move    $a0, $s1
        syscall
        li      $v0, 11
        li      $a0, ' '
        syscall

        addi    $s0, $s0, 1
        blt     $s0, 20, roll_loop
        li      $v0, 11
        li      $a0, '\n'
        syscall

        # ---- histogram: one '#' per roll -------------------------------------
        li      $s0, 1              # face = 1
hist_loop:
        li      $v0, 4
        la      $a0, s_face
        syscall
        li      $v0, 1
        move    $a0, $s0
        syscall
        li      $v0, 4
        la      $a0, s_colon
        syscall
        addi    $t0, $s0, -1
        sll     $t0, $t0, 2
        lw      $s1, counts($t0)    # how many times this face came up
hash_loop:
        blez    $s1, hash_done
        li      $v0, 11
        li      $a0, '#'
        syscall
        addi    $s1, $s1, -1
        j       hash_loop
hash_done:
        li      $v0, 11
        li      $a0, '\n'
        syscall
        addi    $s0, $s0, 1
        ble     $s0, 6, hist_loop

        # ---- other kinds of random values ------------------------------------
        li      $v0, 4
        la      $a0, s_int
        syscall
        li      $v0, 41             # random_int
        li      $a0, 0
        syscall
        li      $v0, 34             # print it in hex ($a0 holds the result)
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        li      $v0, 4
        la      $a0, s_float
        syscall
        li      $v0, 43             # random_float -> $f0
        li      $a0, 0
        syscall
        mov.s   $f12, $f0
        li      $v0, 2              # print_float
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        li      $v0, 10             # exit
        syscall
