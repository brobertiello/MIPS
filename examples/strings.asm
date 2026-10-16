# =============================================================================
#  strings.asm - Working with NUL-terminated strings
# =============================================================================
#  What this teaches
#    * A string is a sequence of bytes ending with a 0 byte (NUL); .asciiz
#      adds that byte for you.
#    * Loading and storing single bytes with lb / lbu / sb.
#    * Classic string functions written by hand: length, upper-case copy,
#      reverse copy, counting characters, and comparing two strings.
#    * Characters are just numbers: 'a' - 'A' = 32, so upper-casing a letter
#      means subtracting 32.
#
#  Try this in the simulator
#    * Set the Memory tab to show ASCII and look at .data: every character
#      of "Hello, MIPS World" is one byte, followed by a 00 byte.
#    * Step into "to_upper" (F7) and watch the buffer called "upper" fill
#      in, one byte per iteration.
#    * Look at how "lbu" (load byte unsigned) differs from "lb" in the
#      Reference tab.
#
#  Settings: defaults.
# =============================================================================

        .data
text:      .asciiz "Hello, MIPS World"
word1:     .asciiz "apple"
word2:     .asciiz "apricot"
upper:     .space  64               # destination buffers
reversed:  .space  64

s_orig:    .asciiz "Original:  "
s_len:     .asciiz "Length:    "
s_upper:   .asciiz "Uppercase: "
s_rev:     .asciiz "Reversed:  "
s_vowels:  .asciiz "Vowels:    "
s_lcount:  .asciiz "'l' count: "
s_cmp:     .asciiz "strcmp(apple, apricot) = "
s_first:   .asciiz " (apple comes first)\n"
s_second:  .asciiz " (apricot comes first)\n"
s_same:    .asciiz " (they are equal)\n"
vowels:    .asciiz "aeiouAEIOU"

        .text
        .globl  main
main:
        # ---- original text and its length -------------------------------------
        la      $a0, s_orig
        la      $a1, text
        jal     print_two_strings

        la      $a0, text
        jal     strlen              # $v0 = length
        move    $s0, $v0            # keep it: reverse needs it
        li      $v0, 4
        la      $a0, s_len
        syscall
        li      $v0, 1
        move    $a0, $s0
        syscall
        jal     newline

        # ---- upper-case copy ---------------------------------------------------
        la      $a0, text
        la      $a1, upper
        jal     to_upper
        la      $a0, s_upper
        la      $a1, upper
        jal     print_two_strings

        # ---- reversed copy -----------------------------------------------------
        la      $a0, text
        la      $a1, reversed
        move    $a2, $s0
        jal     reverse
        la      $a0, s_rev
        la      $a1, reversed
        jal     print_two_strings

        # ---- count vowels: for every vowel, count how often it appears -------
        li      $s1, 0              # total
        la      $s2, vowels         # pointer into "aeiouAEIOU"
vowel_loop:
        lbu     $a1, 0($s2)         # the vowel to count
        beqz    $a1, vowel_done
        la      $a0, text
        jal     count_char
        add     $s1, $s1, $v0
        addi    $s2, $s2, 1
        j       vowel_loop
vowel_done:
        li      $v0, 4
        la      $a0, s_vowels
        syscall
        li      $v0, 1
        move    $a0, $s1
        syscall
        jal     newline

        # ---- count one character ----------------------------------------------
        la      $a0, text
        li      $a1, 'l'
        jal     count_char
        move    $s1, $v0
        li      $v0, 4
        la      $a0, s_lcount
        syscall
        li      $v0, 1
        move    $a0, $s1
        syscall
        jal     newline

        # ---- compare two strings --------------------------------------------
        la      $a0, word1
        la      $a1, word2
        jal     strcmp
        move    $s1, $v0
        li      $v0, 4
        la      $a0, s_cmp
        syscall
        li      $v0, 1
        move    $a0, $s1
        syscall
        la      $a0, s_first        # pick the explanation
        bltz    $s1, cmp_print
        la      $a0, s_second
        bgtz    $s1, cmp_print
        la      $a0, s_same
cmp_print:
        li      $v0, 4
        syscall

        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# strlen(s $a0) -> $v0 = number of bytes before the NUL
# -----------------------------------------------------------------------------
strlen:
        li      $v0, 0
strlen_loop:
        lbu     $t0, 0($a0)         # next character
        beqz    $t0, strlen_done    # NUL ends the string
        addi    $v0, $v0, 1
        addi    $a0, $a0, 1
        j       strlen_loop
strlen_done:
        jr      $ra

# -----------------------------------------------------------------------------
# to_upper(src $a0, dst $a1): copy src to dst, turning a..z into A..Z
# -----------------------------------------------------------------------------
to_upper:
        lbu     $t0, 0($a0)
        blt     $t0, 'a', tu_store  # not a lower-case letter: copy as is
        bgt     $t0, 'z', tu_store
        addi    $t0, $t0, -32       # 'a' (97) - 32 = 'A' (65)
tu_store:
        sb      $t0, 0($a1)         # copy (this also copies the final NUL)
        beqz    $t0, tu_done
        addi    $a0, $a0, 1
        addi    $a1, $a1, 1
        j       to_upper
tu_done:
        jr      $ra

# -----------------------------------------------------------------------------
# reverse(src $a0, dst $a1, length $a2): dst = src backwards, NUL-terminated
# -----------------------------------------------------------------------------
reverse:
        add     $t0, $a0, $a2       # $t0 = one past the last character
rev_loop:
        beq     $t0, $a0, rev_done  # copied everything?
        addi    $t0, $t0, -1        # step back one character
        lbu     $t1, 0($t0)
        sb      $t1, 0($a1)
        addi    $a1, $a1, 1
        j       rev_loop
rev_done:
        sb      $zero, 0($a1)       # terminate the copy
        jr      $ra

# -----------------------------------------------------------------------------
# count_char(s $a0, c $a1) -> $v0 = how many times c occurs in s
# -----------------------------------------------------------------------------
count_char:
        li      $v0, 0
cc_loop:
        lbu     $t0, 0($a0)
        beqz    $t0, cc_done
        bne     $t0, $a1, cc_next
        addi    $v0, $v0, 1
cc_next:
        addi    $a0, $a0, 1
        j       cc_loop
cc_done:
        jr      $ra

# -----------------------------------------------------------------------------
# strcmp(a $a0, b $a1) -> $v0 < 0, 0 or > 0 (difference of the first
# characters that differ), like the C library function
# -----------------------------------------------------------------------------
strcmp:
        lbu     $t0, 0($a0)
        lbu     $t1, 0($a1)
        bne     $t0, $t1, strcmp_diff
        beqz    $t0, strcmp_diff    # both ended at the same time: equal
        addi    $a0, $a0, 1
        addi    $a1, $a1, 1
        j       strcmp
strcmp_diff:
        sub     $v0, $t0, $t1
        jr      $ra

# print_two_strings(a $a0, b $a1): print a, then b, then a newline.
# It calls another function, so it must save $ra on the stack first.
print_two_strings:
        addi    $sp, $sp, -4
        sw      $ra, 0($sp)
        li      $v0, 4
        syscall
        move    $a0, $a1
        syscall                     # $v0 is still 4
        jal     newline
        lw      $ra, 0($sp)
        addi    $sp, $sp, 4
        jr      $ra

# newline(): print '\n'.
newline:
        li      $v0, 11
        li      $a0, '\n'
        syscall
        jr      $ra
