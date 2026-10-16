# =============================================================================
#  hello.asm - Hello, World!
# =============================================================================
#  What this teaches
#    * The two halves of every program: .data (strings and variables) and
#      .text (the instructions).
#    * Printing a string with the print_string system call (service 4).
#    * Ending a program cleanly with the exit system call (service 10).
#
#  Try this in the simulator
#    1. Press F3 (Assemble). The Text Segment tab lists every instruction with
#       its address, its machine code in hex and its readable ("basic") form.
#       "li" and "la" are pseudo-instructions: "la" becomes two real
#       instructions (lui + ori) that build a 32-bit address.
#    2. Press F7 (Step) a few times and watch the Registers tab: $v0 and $a0
#       change, and the changed register is highlighted.
#    3. Open the Memory tab at .data (0x10010000): the string's bytes are
#       shown both as hex numbers and as ASCII characters.
#    4. The text appears in the Console tab when the first syscall runs.
#
#  Settings: defaults.
# =============================================================================

        .data
greeting:
        .asciiz "Hello, World!\n"   # .asciiz stores the text plus a 0 byte (NUL)

        .text
        .globl  main
main:
        li      $v0, 4              # $v0 = 4 selects the print_string service
        la      $a0, greeting       # $a0 = address of the first character
        syscall                     # ask the "operating system" to print it

        li      $v0, 10             # service 10 = exit
        syscall                     # the program stops here
