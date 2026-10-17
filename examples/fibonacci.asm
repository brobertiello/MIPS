# =============================================================================
#  fibonacci.asm - The Fibonacci sequence, iteratively and recursively
# =============================================================================
#  What this teaches
#    * An iterative loop keeps only the last two values: a, b = b, a + b.
#    * A recursive version that calls itself twice per level, saving $ra,
#      n and the first partial result on the stack.
#    * Why naive recursion is slow: fib(10) needs 177 calls. A global
#      counter in .data (incremented with lw / addi / sw) measures it.
#
#  Try this in the simulator
#    * Run (F5) and look at the instruction count in the status bar: the
#      recursive part executes far more instructions than the loop.
#    * Watch the "calls" word in the Labels & Variables tab (or in the Memory tab)
#      count up while you step through fib.
#    * Set a breakpoint on "move $v0, $a0", the first instruction after the
#      fib_base label (a line with only a label cannot hold a breakpoint),
#      and run: the stack view shows how deep the recursion is at each stop.
#
#  Settings: defaults.
# =============================================================================

        .data
calls:   .word  0                   # how many times fib was called
s_iter:  .asciiz "First 20 Fibonacci numbers (iterative):\n"
s_rec:   .asciiz "Recursive fib(10) = "
s_calls: .asciiz "The recursive version made "
s_calls2: .asciiz " calls.\n"

        .text
        .globl  main
main:
        # ---- iterative: print fib(0) .. fib(19) ---------------------------------
        li      $v0, 4
        la      $a0, s_iter
        syscall
        li      $t0, 0              # a = fib(i)
        li      $t1, 1              # b = fib(i + 1)
        li      $t2, 0              # i = 0
iter_loop:
        beqz    $t2, no_space       # a space between numbers, not before the first
        li      $v0, 11
        li      $a0, ' '
        syscall
no_space:
        li      $v0, 1              # print a
        move    $a0, $t0
        syscall
        add     $t3, $t0, $t1       # next = a + b
        move    $t0, $t1            # a = b
        move    $t1, $t3            # b = next
        addi    $t2, $t2, 1
        blt     $t2, 20, iter_loop
        li      $v0, 11
        li      $a0, '\n'
        syscall

        # ---- recursive: fib(10) ---------------------------------------------
        li      $a0, 10
        jal     fib
        move    $s0, $v0
        li      $v0, 4
        la      $a0, s_rec
        syscall
        li      $v0, 1
        move    $a0, $s0
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        li      $v0, 4
        la      $a0, s_calls
        syscall
        li      $v0, 1
        lw      $a0, calls
        syscall
        li      $v0, 4
        la      $a0, s_calls2
        syscall

        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# fib(n $a0) -> $v0 = fib(n), with fib(0) = 0 and fib(1) = 1
#
#   stack frame (12 bytes):  8($sp) = fib(n - 1) while computing fib(n - 2)
#                            4($sp) = n
#                            0($sp) = saved $ra
# -----------------------------------------------------------------------------
fib:
        lw      $t0, calls          # calls = calls + 1
        addi    $t0, $t0, 1
        sw      $t0, calls          # store to a label: pseudo-instruction

        bgt     $a0, 1, fib_recurse
fib_base:
        move    $v0, $a0            # fib(0) = 0, fib(1) = 1
        jr      $ra

fib_recurse:
        addi    $sp, $sp, -12
        sw      $ra, 0($sp)
        sw      $a0, 4($sp)

        addi    $a0, $a0, -1
        jal     fib                 # fib(n - 1)
        sw      $v0, 8($sp)         # save it: the next call overwrites $v0

        lw      $a0, 4($sp)
        addi    $a0, $a0, -2
        jal     fib                 # fib(n - 2)

        lw      $t0, 8($sp)
        add     $v0, $t0, $v0       # fib(n - 1) + fib(n - 2)
        lw      $ra, 0($sp)
        addi    $sp, $sp, 12
        jr      $ra
