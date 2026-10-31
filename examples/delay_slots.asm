# =============================================================================
#  delay_slots.asm - Branch delay slots (as on real MIPS hardware)
# =============================================================================
#  What this teaches
#    * On a real MIPS pipeline the instruction right after a branch or jump
#      (its "delay slot") has already been fetched, so it ALWAYS executes,
#      whether or not the branch is taken.
#    * jal and jalr therefore link to their own address + 8: returning must
#      skip the delay slot, which already ran.
#    * Compilers fill delay slots with useful work: setting up an argument
#      before a call, or computing a return value right before jr $ra.
#    * The classic bug: forgetting that the instruction after "jr $ra" runs.
#    * Most course programs (and MARS by default) assume delay slots are
#      OFF; this program checks the setting first.
#
#  Required settings
#    * Turn ON delay slots: Settings > Machine > Branch delay slots, or
#      RUN > Branch delay slots in the app menu (changing it reassembles the
#      program), then run (F5). From the command line:
#        mips-cli run examples/delay_slots.asm --delay-slots
#    * With delay slots off the program explains this and exits with code 1.
#
#  Try this in the simulator
#    * Step (F7) through part 1 and watch the PC in the Text Segment: after
#      the taken beq, the next highlighted instruction is the delay slot,
#      and only then does execution reach the branch target.
#    * The Pipeline tab shows the delay-slot instruction filling the slot
#      that would otherwise be squashed.
#
#  Settings: delay slots ON.
# =============================================================================

        .data
s_off:   .ascii  "Delay slots are OFF. Turn on Settings > Machine > Branch delay slots\n"
         .asciiz "(or RUN > Branch delay slots) and run again. From the command line, add --delay-slots.\n"
s_on:    .asciiz "Delay slots are ON: the instruction after a branch or jump always executes.\n"
s_1:     .asciiz "1) Taken branch: $t0 = "
s_1b:    .asciiz " (the delay-slot addi ran, the one after it was skipped)\n"
s_2:     .asciiz "2) jal stored $ra        = "
s_2b:    .asciiz "   address of after_call = "
s_2c:    .asciiz "   jal links to its own address + 8, past its delay slot.\n"
s_3:     .asciiz "3) 5 + 4 + 3 + 2 + 1 with the decrement in the delay slot = "
s_4:     .asciiz "4) add_one(41) = "
s_4b:    .asciiz " (argument set in the delay slot of jal, result computed in the delay slot of jr)\n"
s_5:     .asciiz "5) buggy_double(5) = "
s_5b:    .asciiz " instead of 10: the instruction after its jr ran in the delay slot.\n"
nl:      .asciiz "\n"

        .text
        .globl  main
main:
        # ======================================================================
        # 0. Detect the setting: the addi in the delay slot runs only when
        #    delay slots are on.
        # ======================================================================
        li      $t0, 0
        beq     $zero, $zero, check # always taken
        addi    $t0, $t0, 1         # delay slot
check:
        bnez    $t0, slots_on
        nop                         # delay slot (does nothing)
        la      $a0, s_off
        jal     print_str
        nop
        li      $v0, 17             # exit2 with code 1: wrong setting
        li      $a0, 1
        syscall
slots_on:
        la      $a0, s_on
        jal     print_str
        nop                         # every jal below has a nop in its delay slot

        # ======================================================================
        # 1. A taken branch still executes its delay slot
        # ======================================================================
        li      $t0, 0
        beq     $zero, $zero, part1_done
        addi    $t0, $t0, 1         # delay slot: runs
        addi    $t0, $t0, 100       # skipped by the branch
part1_done:
        la      $a0, s_1
        move    $a1, $t0            # 1
        jal     print_labeled
        nop
        la      $a0, s_1b
        jal     print_str
        nop

        # ======================================================================
        # 2. jal links to PC + 8
        # ======================================================================
        jal     get_ra              # returns the $ra it received
        nop                         # delay slot of the jal
after_call:
        move    $s0, $v0
        la      $a0, s_2
        move    $a1, $s0
        jal     print_hex_labeled
        nop
        la      $a0, s_2b
        la      $a1, after_call     # the same address
        jal     print_hex_labeled
        nop
        la      $a0, s_2c
        jal     print_str
        nop

        # ======================================================================
        # 3. A loop whose decrement lives in the delay slot of its branch
        # ======================================================================
        li      $t3, 5              # i = 5
        li      $t2, 0              # sum = 0
        li      $t4, 1
sum_loop:
        add     $t2, $t2, $t3       # sum += i
        bne     $t3, $t4, sum_loop  # repeat while i != 1 ...
        addi    $t3, $t3, -1        # ... and i-- runs in the delay slot every time
        la      $a0, s_3
        move    $a1, $t2            # 15
        jal     print_labeled
        nop
        la      $a0, nl
        jal     print_str
        nop

        # ======================================================================
        # 4. Useful delay slots around a call
        # ======================================================================
        jal     add_one
        li      $a0, 41             # delay slot: the argument is ready in time
        move    $s1, $v0
        la      $a0, s_4
        move    $a1, $s1            # 42
        jal     print_labeled
        nop
        la      $a0, s_4b
        jal     print_str
        nop

        # ======================================================================
        # 5. The classic bug
        # ======================================================================
        li      $a0, 5
        jal     buggy_double
        nop
        move    $s1, $v0
        la      $a0, s_5
        move    $a1, $s1            # 110, not 10
        jal     print_labeled
        nop
        la      $a0, s_5b
        jal     print_str
        nop

        li      $v0, 10             # exit
        syscall

# ---- functions -------------------------------------------------------------------
# get_ra() -> $v0 = the return address this call received
get_ra:
        jr      $ra
        move    $v0, $ra            # delay slot: runs before the return completes

# add_one(n $a0) -> $v0 = n + 1
add_one:
        jr      $ra
        addi    $v0, $a0, 1         # delay slot: the result is computed on the way out

# buggy_double(n $a0) -> meant to return 2 * n
buggy_double:
        sll     $v0, $a0, 1         # $v0 = 2 * n
        jr      $ra
        addi    $v0, $v0, 100       # meant as the start of other code, but it is in the delay slot!

# print_str(s $a0)
print_str:
        li      $v0, 4
        syscall
        jr      $ra
        nop

# print_labeled(label $a0, value $a1): label then decimal value
print_labeled:
        li      $v0, 4
        syscall
        move    $a0, $a1
        li      $v0, 1
        syscall
        jr      $ra
        nop

# print_hex_labeled(label $a0, value $a1): label, hex value, newline
print_hex_labeled:
        li      $v0, 4
        syscall
        move    $a0, $a1
        li      $v0, 34
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra
        nop
