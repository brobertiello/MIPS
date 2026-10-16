# =============================================================================
#  exception_handler.asm - Handling exceptions in a kernel handler
# =============================================================================
#  What this teaches
#    * When an instruction fails (overflow, bad address, trap, break, ...)
#      the CPU raises an EXCEPTION. If the program contains code at
#      0x80000180 (.ktext), the CPU jumps there instead of stopping, with:
#        EPC      (CP0 $14) = address of the instruction that failed
#        Cause    (CP0 $13) = the exception code in bits 2..6
#        BadVAddr (CP0 $8)  = the offending address, for address errors
#        Status   (CP0 $12) = EXL (bit 1) set while the handler runs
#    * The failing instruction does NOT change its destination register.
#    * The handler here reports the exception and then resumes at EPC + 4,
#      skipping the faulting instruction. eret returns to EPC and clears EXL.
#    * A table of string addresses (.word labels) turns a code into a name.
#    * Without a handler the same instructions would stop the program with
#      a runtime error: delete the kernel part (from .kdata to the end) and
#      run it again to compare.
#
#  Try this in the simulator
#    * Run (F5): the Messages tab notes every exception that was handled.
#    * Set a breakpoint on the "addi" that overflows, then step (F7) once:
#      execution continues at 0x80000180. Look at EPC, Cause and BadVAddr in
#      the Coprocessor 0 view of the Registers tab, and at the Status EXL bit.
#    * Step until the eret and watch the PC return to the instruction after
#      the one that failed.
#
#  Settings: defaults.
# =============================================================================

        .data
value:    .word   0x12345678
s_ovf:    .asciiz "1) addi 0x7fffffff + 1 overflows a signed 32-bit integer\n"
s_after:  .asciiz "   back in main: $t2 = "
s_kept:   .asciiz " (the failed addi did not change it)\n"
s_align:  .asciiz "2) lw from an address that is not a multiple of 4\n"
s_null:   .asciiz "3) sw to address 0 (reserved memory)\n"
s_trap:   .asciiz "4) teq $zero, $zero: a trap whose condition is true\n"
s_break:  .asciiz "5) break 7\n"
s_end:    .asciiz "All five exceptions were handled and the program kept running.\n"

        .text
        .globl  main
main:
        # ---- 1. arithmetic overflow ------------------------------------------
        li      $v0, 4
        la      $a0, s_ovf
        syscall
        li      $t0, 0x7fffffff     # the largest positive 32-bit integer
        li      $t2, 99             # a marker value
        addi    $t2, $t0, 1         # overflow! the exception leaves $t2 = 99
        li      $v0, 4
        la      $a0, s_after
        syscall
        li      $v0, 1
        move    $a0, $t2
        syscall
        li      $v0, 4
        la      $a0, s_kept
        syscall

        # ---- 2. address error on load --------------------------------------
        li      $v0, 4
        la      $a0, s_align
        syscall
        la      $t3, value
        lw      $t4, 1($t3)         # 0x10010001 is not word-aligned

        # ---- 3. address error on store ---------------------------------------
        li      $v0, 4
        la      $a0, s_null
        syscall
        sw      $t0, 0($zero)       # addresses below 0x00400000 are reserved

        # ---- 4. trap --------------------------------------------------------
        li      $v0, 4
        la      $a0, s_trap
        syscall
        teq     $zero, $zero        # trap if equal: always true here

        # ---- 5. break -------------------------------------------------------
        li      $v0, 4
        la      $a0, s_break
        syscall
        break   7                   # raises a Breakpoint exception, code 7

        li      $v0, 4
        la      $a0, s_end
        syscall
        li      $v0, 10             # exit
        syscall

# =============================================================================
#  Kernel data and the exception handler
# =============================================================================
        .kdata
save_v0:  .word   0
save_a0:  .word   0
k_head:   .asciiz "   [kernel] exception "
k_at:     .asciiz " at EPC = "
k_bad:    .asciiz "   [kernel] bad address (BadVAddr) = "
k_open:   .asciiz " ("
k_close:  .asciiz ")"
k_nl:     .asciiz "\n"
n_int:    .asciiz "Int: interrupt"
n_adel:   .asciiz "AdEL: address error on load"
n_ades:   .asciiz "AdES: address error on store"
n_sys:    .asciiz "Sys: syscall"
n_bp:     .asciiz "Bp: break instruction"
n_ri:     .asciiz "RI: reserved instruction"
n_ov:     .asciiz "Ov: arithmetic overflow"
n_tr:     .asciiz "Tr: trap"
n_other:  .asciiz "other"
# names[code] = address of the name of exception code 0..15
names:    .word   n_int, n_other, n_other, n_other, n_adel, n_ades, n_other, n_other
          .word   n_sys, n_bp, n_ri, n_other, n_ov, n_tr, n_other, n_other

        .ktext  0x80000180
handler:
        move    $k1, $at            # save $at first: the pseudo-instructions below use it
        sw      $v0, save_v0        # save the registers the handler changes
        sw      $a0, save_a0

        # ---- "[kernel] exception <code> (<name>) at EPC = 0x........" -------
        li      $v0, 4
        la      $a0, k_head
        syscall
        mfc0    $k0, $13            # Cause
        srl     $k0, $k0, 2
        andi    $k0, $k0, 0x1f      # ExcCode
        li      $v0, 1
        move    $a0, $k0
        syscall
        li      $v0, 4
        la      $a0, k_open
        syscall
        sll     $k0, $k0, 2         # look the name up in the table
        lw      $a0, names($k0)
        li      $v0, 4
        syscall
        li      $v0, 4
        la      $a0, k_close
        syscall
        li      $v0, 4
        la      $a0, k_at
        syscall
        mfc0    $a0, $14            # EPC: the instruction that failed
        li      $v0, 34
        syscall
        li      $v0, 4
        la      $a0, k_nl
        syscall

        # ---- address errors (codes 4 and 5) also report BadVAddr -------------
        mfc0    $k0, $13
        srl     $k0, $k0, 2
        andi    $k0, $k0, 0x1f
        blt     $k0, 4, skip_bad
        bgt     $k0, 5, skip_bad
        li      $v0, 4
        la      $a0, k_bad
        syscall
        mfc0    $a0, $8             # BadVAddr
        li      $v0, 34
        syscall
        li      $v0, 4
        la      $a0, k_nl
        syscall
skip_bad:

        # ---- resume after the faulting instruction -----------------------------
        mfc0    $k0, $14
        addiu   $k0, $k0, 4         # EPC + 4
        mtc0    $k0, $14

        lw      $v0, save_v0        # restore the program's registers
        lw      $a0, save_a0
        move    $at, $k1
        eret                        # jump to EPC, clear Status.EXL
