# =============================================================================
#  interrupts.asm - A keyboard interrupt handler
# =============================================================================
#  What this teaches
#    * Instead of polling (see keyboard_echo.asm), a device can INTERRUPT the
#      program. The CPU then stops what it is doing and jumps to the kernel
#      handler at 0x80000180 (code in .ktext), with:
#        Cause (CP0 $13)  ExcCode (bits 2..6) = 0 for an interrupt, and the
#                         pending-interrupt bits (bit 8 = keyboard)
#        EPC   (CP0 $14)  the address where the program will continue
#        Status(CP0 $12)  EXL (bit 1) set, so no new interrupt arrives while
#                         the handler runs
#    * Interrupts need three switches: the device's interrupt-enable bit
#      (bit 1 of 0xffff0000), the CPU's global enable Status.IE (bit 0) and
#      the mask bit for that line, Status.IM (bit 8 for the keyboard).
#    * A handler must save every register it changes (it may use $k0/$k1
#      freely), must not change EPC for an interrupt, and returns with eret.
#    * The main program never checks the keyboard: it just counts, and a
#      flag in memory tells it when to stop.
#
#  Try this in the simulator
#    * Open the "Keyboard & Display" tab, run (F5) and type into its key
#      capture area. Each key is printed in the Console by the handler.
#      Press Enter to stop.
#    * Set a breakpoint on the first instruction of the handler (in the
#      Text Segment's kernel section), then type a key: execution stops in
#      the handler. Look at Cause, EPC and Status in the Coprocessor 0 view
#      of the Registers tab, then step through to the eret.
#
#  Settings: defaults.
# =============================================================================

        .data
key_count: .word 0                  # written by the handler
done_flag: .word 0                  # set to 1 by the handler when Enter is typed
s_intro:   .asciiz "Interrupt demo: type in the Keyboard & Display tab and press Enter to stop.\nEchoed by the interrupt handler: "
s_result:  .asciiz "The handler received "
s_keys:    .asciiz " keys (Enter included) while main was busy counting.\n"

        .text
        .globl  main
main:
        li      $v0, 4
        la      $a0, s_intro
        syscall

        # ---- 1. let the keyboard raise interrupts (receiver control bit 1) ----
        lui     $s7, 0xffff         # $s7 = 0xffff0000
        li      $t0, 2
        sw      $t0, 0($s7)

        # ---- 2. let the CPU accept them: Status.IE (bit 0) and IM bit 8 -------
        mfc0    $t0, $12            # read Status
        ori     $t0, $t0, 0x0101    # set bit 8 and bit 0
        mtc0    $t0, $12            # write it back

        # ---- 3. do "useful work" until the handler says we are done -------------
        li      $s0, 0
spin:
        addiu   $s0, $s0, 1         # count (the interrupts happen in between);
                                    # addiu wraps around instead of trapping
        lw      $t1, done_flag
        beqz    $t1, spin

        sw      $zero, 0($s7)       # keyboard interrupts off again

        li      $v0, 4              # report how many keys the handler saw
        la      $a0, s_result
        syscall
        li      $v0, 1
        lw      $a0, key_count
        syscall
        li      $v0, 4
        la      $a0, s_keys
        syscall

        li      $v0, 10             # exit
        syscall

# =============================================================================
#  Kernel data and the exception / interrupt handler
# =============================================================================
        .kdata
save_v0:   .word 0                  # the handler saves registers here
save_a0:   .word 0

        .ktext  0x80000180
handler:
        move    $k1, $at            # save $at first: the pseudo-instructions below use it
        sw      $v0, save_v0
        sw      $a0, save_a0

        mfc0    $k0, $13            # Cause
        srl     $a0, $k0, 2
        andi    $a0, $a0, 0x1f      # ExcCode
        bnez    $a0, not_interrupt  # non-zero: an exception, not an interrupt

        andi    $a0, $k0, 0x0100    # Cause bit 8: is the keyboard asking?
        beqz    $a0, handler_return

        lui     $k0, 0xffff
        lw      $a0, 4($k0)         # read the key; this clears the request
        andi    $a0, $a0, 0xff
        li      $v0, 11             # echo it to the console
        syscall

        lw      $v0, key_count      # key_count++
        addi    $v0, $v0, 1
        sw      $v0, key_count

        bne     $a0, '\n', handler_return
        li      $v0, 1              # Enter: tell main to stop
        sw      $v0, done_flag
        j       handler_return

not_interrupt:
        mfc0    $k0, $14            # an exception: skip the faulting instruction
        addiu   $k0, $k0, 4         # (for interrupts EPC must NOT change)
        mtc0    $k0, $14

handler_return:
        lw      $v0, save_v0        # restore everything we changed
        lw      $a0, save_a0
        move    $at, $k1
        eret                        # return to EPC and clear Status.EXL
