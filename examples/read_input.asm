# =============================================================================
#  read_input.asm - Reading a string and an integer from the keyboard
# =============================================================================
#  What this teaches
#    * read_string (service 8): $a0 = buffer address, $a1 = buffer size. It
#      stores at most size-1 characters, INCLUDING the newline you typed,
#      followed by a 0 byte.
#    * Scanning a string byte by byte (lb) to replace that newline with 0.
#    * read_int (service 5): the number comes back in $v0.
#    * Keeping a value in a saved register ($s0) while other syscalls run.
#
#  Try this in the simulator
#    * Run (F5). When the program waits, the Console's input line is enabled
#      and shows what kind of input is expected. Type your name, press Enter,
#      then type your age.
#    * Open the Memory tab at .data (0x10010000) and find the "name" buffer
#      (see the Labels & Variables tab for its address and its text). Step (F7)
#      through the strip loop and watch the '\n' byte (0x0a) turn into 0x00.
#    * Step back (F8) over the read_string syscall: the text you typed goes
#      back into the input buffer and can be read again.
#
#  Settings: defaults.
# =============================================================================

        .data
ask_name:  .asciiz "What is your name? "
ask_age:   .asciiz "How old are you? "
s_hello:   .asciiz "Hello, "
s_excl:    .asciiz "!\n"
s_next:    .asciiz "Next year you will be "
s_dot:     .asciiz ".\n"
name:      .space  32               # room for 31 characters + the 0 byte

        .text
        .globl  main
main:
        # ---- ask for the name ----------------------------------------------
        li      $v0, 4              # print_string
        la      $a0, ask_name
        syscall

        li      $v0, 8              # read_string
        la      $a0, name           # $a0 = where to store the text
        li      $a1, 32             # $a1 = size of the buffer in bytes
        syscall

        # ---- remove the trailing newline -------------------------------------
        la      $t0, name           # $t0 walks through the string
strip:
        lb      $t1, 0($t0)         # $t1 = current character
        beqz    $t1, strip_done     # reached the 0 byte: no newline to remove
        beq     $t1, '\n', found_nl # pseudo-instruction: compare with a constant
        addi    $t0, $t0, 1         # advance to the next character
        j       strip
found_nl:
        sb      $zero, 0($t0)       # overwrite the '\n' with 0 (end of string)
strip_done:

        # ---- ask for the age -------------------------------------------------
        li      $v0, 4
        la      $a0, ask_age
        syscall

        li      $v0, 5              # read_int: the value arrives in $v0
        syscall
        move    $s0, $v0            # keep it safe in a saved register

        # ---- "Hello, <name>!" --------------------------------------------------
        li      $v0, 4
        la      $a0, s_hello
        syscall
        li      $v0, 4
        la      $a0, name           # the name, now without its newline
        syscall
        li      $v0, 4
        la      $a0, s_excl
        syscall

        # ---- "Next year you will be <age + 1>." -------------------------------
        li      $v0, 4
        la      $a0, s_next
        syscall
        addi    $a0, $s0, 1         # age + 1
        li      $v0, 1              # print_int
        syscall
        li      $v0, 4
        la      $a0, s_dot
        syscall

        li      $v0, 10             # exit
        syscall
