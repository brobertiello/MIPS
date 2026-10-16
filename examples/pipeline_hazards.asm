# =============================================================================
#  pipeline_hazards.asm - Data and control hazards in a 5-stage pipeline
# =============================================================================
#  What this teaches
#    * In the classic pipeline (IF ID EX MEM WB) up to five instructions are
#      in flight at once. When an instruction needs a result that an
#      earlier one has not produced yet, we have a DATA HAZARD.
#    * Forwarding (bypassing) passes ALU results straight to the next
#      instruction, so most dependencies cost nothing...
#    * ...except a LOAD followed immediately by a use of the loaded value
#      (load-use hazard): the value only exists after MEM, so the pipeline
#      must stall one cycle.
#    * A branch decided in ID that depends on the instruction right before
#      it also stalls, and a taken branch squashes the instruction fetched
#      after it (a CONTROL hazard).
#    * Reordering independent instructions ("scheduling") removes the
#      stalls without changing the result: both loops below compute 39.
#
#  Try this in the simulator
#    * Open the Pipeline tab and step (F7) through the "naive" loop: the
#      diagram shows a bubble after each lw, and the hazard list explains
#      why. Then step through the "scheduled" loop: no load-use stalls.
#    * Compare the cycle count and CPI in the pipeline statistics after each
#      loop, then turn forwarding OFF in the Pipeline tab and compare again:
#      every dependency now waits for write-back.
#    * Toggle "branch resolved in ID / EX" to see the cost of taken branches
#      change.
#
#  Settings: defaults (delay slots off).
# =============================================================================

        .data
array:    .word   3, 1, 4, 1, 5, 9, 2, 6, 5, 3
s_naive:  .asciiz "Naive loop:     sum = "
s_sched:  .asciiz "Scheduled loop: sum = "
s_chain:  .asciiz "ALU chain:      result = "

        .text
        .globl  main
main:
        # ======================================================================
        # Version 1: naive order - every lw is used by the very next instruction
        # ======================================================================
        la      $t0, array          # pointer
        li      $t1, 10             # elements left
        li      $t2, 0              # sum
naive:
        lw      $t3, 0($t0)         # load the element ...
        add     $t2, $t2, $t3       # ... and use it at once: load-use stall
        addi    $t0, $t0, 4
        addi    $t1, $t1, -1        # computed right before the branch ...
        bnez    $t1, naive          # ... that needs it in ID: another stall
        la      $a0, s_naive
        move    $a1, $t2
        jal     print_labeled

        # ======================================================================
        # Version 2: scheduled - independent work fills the gaps
        # ======================================================================
        la      $t0, array
        li      $t1, 10
        li      $t2, 0
scheduled:
        lw      $t3, 0($t0)         # load the element
        addi    $t1, $t1, -1        # independent: gives the load time to finish
        addi    $t0, $t0, 4         # independent as well
        add     $t2, $t2, $t3       # the loaded value is ready (forwarded)
        bnez    $t1, scheduled      # $t1 was computed three instructions ago
        la      $a0, s_sched
        move    $a1, $t2
        jal     print_labeled

        # ======================================================================
        # A chain of dependent ALU instructions: forwarding makes it stall-free
        # ======================================================================
        li      $s0, 1
        add     $s1, $s0, $s0       # 2   needs $s0 from the previous instruction
        add     $s2, $s1, $s1       # 4   EX -> EX forwarding of $s1
        add     $s3, $s2, $s1       # 6   forwarding from EX and from MEM
        la      $a0, s_chain
        move    $a1, $s3
        jal     print_labeled

        li      $v0, 10             # exit
        syscall

# print_labeled(label $a0, value $a1): "label value\n"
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
