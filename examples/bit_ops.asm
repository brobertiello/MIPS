# =============================================================================
#  bit_ops.asm - Logical operations, shifts, rotates and bit tricks
# =============================================================================
#  What this teaches
#    * and / or / xor / nor with registers and with 16-bit immediates
#      (andi / ori / xori zero-extend their immediate).
#    * Masks: keep bits with and, set them with or, flip them with xor,
#      clear them with and + an inverted mask.
#    * Shifts: sll (multiply by 2^n), srl (unsigned divide) and sra (keeps
#      the sign bit), and rotates with ror / rol.
#    * Extracting and inserting bit fields, with shift + mask and with the
#      MIPS32 Release 2 instructions ext / ins (not available in MARS 4.5).
#    * Counting set bits in a loop, clz (count leading zeros), the
#      "x & (x - 1)" power-of-two test and the xor swap. Bit tricks compute
#      x - 1 with addiu, which never traps (addi would, for 0x80000000).
#    * Printing in hex (service 34) and binary (service 35).
#
#  Try this in the simulator
#    * Set the register format to binary (Registers tab) and step (F7)
#      through the program: you can see exactly which bits each instruction
#      changes.
#    * Select an "andi" in the Text Segment and look at the Inspector: the
#      immediate field holds the mask.
#
#  Settings: defaults.
# =============================================================================

        .data
s_value:  .asciiz "value              = "
s_binary: .asciiz "value in binary    = "
s_and:    .asciiz "value & 0x0000ffff = "
s_or:     .asciiz "value | 0xff000000 = "
s_xor:    .asciiz "value ^ 0xffffffff = "
s_nor:    .asciiz "nor(value, 0)      = "
s_sll:    .asciiz "value << 4         = "
s_srl:    .asciiz "value >> 4 (srl)   = "
s_neg:    .asciiz "0x80000000 srl 4   = "
s_sra:    .asciiz "0x80000000 sra 4   = "
s_ror:    .asciiz "value ror 8        = "
s_rol:    .asciiz "value rol 8        = "
s_field:  .asciiz "bits 8..15 (shift) = "
s_ext:    .asciiz "bits 8..15 (ext)   = "
s_ins:    .asciiz "ins 0xab at bit 0  = "
s_set:    .asciiz "set bit 31         = "
s_clear:  .asciiz "clear bit 4        = "
s_flip:   .asciiz "toggle bit 0       = "
s_test:   .asciiz "bit 3 is "
s_on:     .asciiz "set\n"
s_off:    .asciiz "clear\n"
s_pop:    .asciiz "number of 1 bits   = "
s_clz:    .asciiz "clz(0x00010000)    = "
s_pow1:   .asciiz "64 is a power of two? "
s_pow2:   .asciiz "96 is a power of two? "
s_yes:    .asciiz "yes\n"
s_no:     .asciiz "no\n"
s_swap:   .asciiz "xor swap: a = "
s_b:      .asciiz ", b = "

        .text
        .globl  main
main:
        li      $s0, 0x12345678     # the value we play with

        la      $a0, s_value
        move    $a1, $s0
        jal     print_hex_line

        li      $v0, 4              # binary view of the same bits
        la      $a0, s_binary
        syscall
        li      $v0, 35             # print_binary: all 32 digits
        move    $a0, $s0
        syscall
        jal     newline

        # ---- logical operations ----------------------------------------------
        andi    $a1, $s0, 0xffff    # keep the low 16 bits
        la      $a0, s_and
        jal     print_hex_line

        li      $t0, 0xff000000     # masks wider than 16 bits need a register
        or      $a1, $s0, $t0       # force the top byte to 1s
        la      $a0, s_or
        jal     print_hex_line

        li      $t0, -1             # 0xffffffff
        xor     $a1, $s0, $t0       # flip every bit
        la      $a0, s_xor
        jal     print_hex_line

        nor     $a1, $s0, $zero     # nor with 0 is "not" (same as above)
        la      $a0, s_nor
        jal     print_hex_line

        # ---- shifts ---------------------------------------------------------
        sll     $a1, $s0, 4         # shift left 4 = multiply by 16
        la      $a0, s_sll
        jal     print_hex_line

        srl     $a1, $s0, 4         # shift right 4, filling with zeros
        la      $a0, s_srl
        jal     print_hex_line

        li      $s1, 0x80000000     # only the sign bit set (in $s1: it is still
                                    # needed after the call below)
        srl     $a1, $s1, 4         # logical: zeros come in
        la      $a0, s_neg
        jal     print_hex_line
        sra     $a1, $s1, 4         # arithmetic: copies of the sign bit come in
        la      $a0, s_sra
        jal     print_hex_line

        ror     $a1, $s0, 8         # rotate right: bits leaving on the right
        la      $a0, s_ror          # come back on the left
        jal     print_hex_line
        rol     $a1, $s0, 8         # rotate left
        la      $a0, s_rol
        jal     print_hex_line

        # ---- bit fields ------------------------------------------------------
        srl     $a1, $s0, 8         # move bits 8..15 down to 0..7
        andi    $a1, $a1, 0xff      # and keep only them
        la      $a0, s_field
        jal     print_hex_line

        ext     $a1, $s0, 8, 8      # the same in one instruction (pos 8, size 8)
        la      $a0, s_ext
        jal     print_hex_line

        move    $a1, $s0
        li      $t2, 0xab
        ins     $a1, $t2, 0, 8      # replace bits 0..7 with 0xab
        la      $a0, s_ins
        jal     print_hex_line

        # ---- single bits -------------------------------------------------------
        li      $t3, 0x80000000
        or      $a1, $s0, $t3       # set bit 31
        la      $a0, s_set
        jal     print_hex_line

        li      $t3, 0xffffffef     # every bit except bit 4
        and     $a1, $s0, $t3       # clear bit 4
        la      $a0, s_clear
        jal     print_hex_line

        xori    $a1, $s0, 1         # toggle bit 0
        la      $a0, s_flip
        jal     print_hex_line

        li      $v0, 4              # test bit 3: (value >> 3) & 1
        la      $a0, s_test
        syscall
        srl     $t4, $s0, 3
        andi    $t4, $t4, 1
        la      $a0, s_on
        bnez    $t4, test_print
        la      $a0, s_off
test_print:
        li      $v0, 4
        syscall

        # ---- population count: clear the lowest set bit until nothing is left
        move    $t5, $s0
        li      $t6, 0              # count
pop_loop:
        beqz    $t5, pop_done
        addiu   $t7, $t5, -1        # x - 1 flips the lowest set bit and below
                                    # (addiu: addi would trap on 0x80000000 - 1)
        and     $t5, $t5, $t7       # x & (x - 1) removes the lowest set bit
        addi    $t6, $t6, 1
        j       pop_loop
pop_done:
        la      $a0, s_pop
        move    $a1, $t6
        jal     print_int_line

        li      $t0, 0x00010000
        clz     $a1, $t0            # leading zeros before the first 1
        la      $a0, s_clz
        jal     print_int_line

        # ---- power-of-two test: x != 0 and (x & (x - 1)) == 0 ----------------
        la      $a0, s_pow1
        li      $a1, 64
        jal     print_is_power
        la      $a0, s_pow2
        li      $a1, 96
        jal     print_is_power

        # ---- xor swap: exchange two registers without a temporary -----------
        li      $t0, 111
        li      $t1, 222
        xor     $t0, $t0, $t1
        xor     $t1, $t0, $t1       # t1 = original t0
        xor     $t0, $t0, $t1       # t0 = original t1
        li      $v0, 4
        la      $a0, s_swap
        syscall
        li      $v0, 1
        move    $a0, $t0
        syscall
        li      $v0, 4
        la      $a0, s_b
        syscall
        li      $v0, 1
        move    $a0, $t1
        syscall
        jal     newline

        li      $v0, 10             # exit
        syscall

# ---- helpers --------------------------------------------------------------------
# print_hex_line(label $a0, value $a1)
print_hex_line:
        li      $v0, 4
        syscall
        li      $v0, 34
        move    $a0, $a1
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra

# print_int_line(label $a0, value $a1)
print_int_line:
        li      $v0, 4
        syscall
        li      $v0, 1
        move    $a0, $a1
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra

# print_is_power(label $a0, x $a1): prints the label and "yes" or "no"
print_is_power:
        li      $v0, 4
        syscall
        la      $a0, s_no
        beqz    $a1, pow_print      # 0 is not a power of two
        addiu   $t0, $a1, -1        # x - 1, wrapping around (works for 0x80000000)
        and     $t0, $a1, $t0
        bnez    $t0, pow_print
        la      $a0, s_yes
pow_print:
        li      $v0, 4
        syscall
        jr      $ra

# newline()
newline:
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra
