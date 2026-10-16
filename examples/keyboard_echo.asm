# =============================================================================
#  keyboard_echo.asm - Memory-mapped I/O by polling the keyboard and display
# =============================================================================
#  What this teaches
#    * Devices can be controlled by ordinary loads and stores to special
#      addresses (memory-mapped I/O):
#        0xffff0000  receiver control     bit 0 = a key is ready
#        0xffff0004  receiver data        the key's ASCII code (reading it
#                                         clears the ready bit)
#        0xffff0008  transmitter control  bit 0 = display ready for a char
#        0xffff000c  transmitter data     write a char here to display it
#    * Polling (busy waiting): loop reading a control register until its
#      ready bit is 1, then transfer the data.
#    * The display is slow: after each character the transmitter is busy
#      for a few instructions, so we must wait for it as well.
#
#  Try this in the simulator
#    * Open the "Keyboard & Display" tab, run (F5) and click in its key
#      capture area. Every key you type appears in the display area.
#      Press Enter on an empty line to stop.
#    * Pause (F6) while the program waits and step (F7): it is spinning in
#      wait_key, reading 0xffff0000 over and over.
#    * Watch the control registers' bits change in the Keyboard & Display tab.
#    * interrupts.asm does the same job without busy waiting.
#
#  Settings: defaults.
# =============================================================================

        .data
s_intro: .asciiz "Keyboard echo: type in the Keyboard & Display tab. Press Enter on an empty line to stop.\n"
s_typed: .asciiz "You typed "
s_chars: .asciiz " characters on "
s_lines: .asciiz " lines.\n"

        .text
        .globl  main
main:
        li      $v0, 4
        la      $a0, s_intro
        syscall

        lui     $s7, 0xffff         # $s7 = 0xffff0000, base of the device registers
        li      $s0, 0              # characters typed (not counting Enter)
        li      $s1, 0              # lines typed
        li      $s2, 1              # 1 while at the start of a line

wait_key:
        lw      $t0, 0($s7)         # receiver control
        andi    $t0, $t0, 1         # ready bit
        beqz    $t0, wait_key       # no key yet: keep polling
        lw      $t1, 4($s7)         # receiver data: the key (clears ready)
        andi    $t1, $t1, 0xff

wait_display:
        lw      $t0, 8($s7)         # transmitter control
        andi    $t0, $t0, 1         # ready bit
        beqz    $t0, wait_display   # display still busy with the last char
        sw      $t1, 12($s7)        # transmitter data: show the key

        beq     $t1, '\n', got_enter
        addi    $s0, $s0, 1         # an ordinary character
        li      $s2, 0              # no longer at the start of a line
        j       wait_key

got_enter:
        bnez    $s2, finished       # Enter on an empty line: stop
        addi    $s1, $s1, 1         # one more complete line
        li      $s2, 1
        j       wait_key

finished:
        li      $v0, 4              # "You typed C characters on L lines."
        la      $a0, s_typed
        syscall
        li      $v0, 1
        move    $a0, $s0
        syscall
        li      $v0, 4
        la      $a0, s_chars
        syscall
        li      $v0, 1
        move    $a0, $s1
        syscall
        li      $v0, 4
        la      $a0, s_lines
        syscall

        li      $v0, 10             # exit
        syscall
