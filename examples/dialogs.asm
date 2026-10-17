# =============================================================================
#  dialogs.asm - Dialog boxes (services 50 to 59)
# =============================================================================
#  What this teaches
#    * Input dialogs return a value AND a status code in $a1:
#        0 = OK, -1 = could not parse the number, -2 = Cancel pressed,
#        -3 = OK pressed with an empty field, -4 = text too long (truncated).
#      A robust program checks the status before using the value, and this
#      one answers each status with its own message.
#        51 InputDialogInt     -> $a0 = value
#        52 InputDialogFloat   -> $f0 = value
#        53 InputDialogDouble  -> $f0/$f1 = value
#        54 InputDialogString  -> text stored at $a1 (no newline), max $a2
#    * 50 ConfirmDialog returns $a0 = 0 (Yes), 1 (No) or 2 (Cancel).
#    * 55 MessageDialog shows $a0 with an icon chosen by $a1 (0 error,
#      1 information, 2 warning, 3 question, anything else plain).
#    * 56 to 59 show a message followed by a value: an integer ($a1), a float
#      ($f12), a double ($f12/$f13) or another string (address in $a1).
#
#  Try this in the simulator
#    * Run (F5) and answer the dialogs. Then run again and press Cancel,
#      leave fields empty or type letters where a number is expected: each
#      of these gives a different message, so you can see every error path.
#    * After each dialog closes, look at $a0, $a1 and $f0 in the Registers
#      tab to see exactly what the service returned.
#
#  Settings: defaults. (From the command line, mips-cli asks the questions
#  on the terminal instead of showing windows.)
# =============================================================================

        .data
name:            .space  32             # filled in by InputDialogString
default_name:    .asciiz "stranger"
ask_name:        .asciiz "What is your name?"
ask_age:         .asciiz "How old are you?"
ask_like:        .asciiz "Do you enjoy assembly programming?"
ask_temp:        .asciiz "Enter a temperature in degrees Celsius:"
ask_height:      .asciiz "How tall are you, in meters?"
msg_bad_age:     .asciiz "That was not a whole number, so I will assume you are 20."
msg_age_cancel:  .asciiz "You pressed Cancel, so I will assume you are 20."
msg_age_empty:   .asciiz "You left the field empty, so I will assume you are 20."
msg_skip_bad:    .asciiz "That was not a number, so I will skip this question."
msg_skip_cancel: .asciiz "You pressed Cancel, so I will skip this question."
msg_skip_empty:  .asciiz "You left the field empty, so I will skip this question."
msg_next:        .asciiz "Next year you will be "
msg_great:       .asciiz "Great! Keep stepping through programs."
msg_soon:        .asciiz "Give it time: it grows on you."
msg_cancel:      .asciiz "No answer is an answer too."
msg_fahr:        .asciiz "In Fahrenheit that is "
msg_feet:        .asciiz "In feet that is "
msg_bye:         .asciiz "Goodbye, "
s_done:          .asciiz "Dialog demo finished. Name: "
s_age:           .asciiz ", age: "
nine:            .float  9.0
five:            .float  5.0
thirty_two:      .float  32.0
feet_per_m:      .double 3.28084

        .text
        .globl  main
main:
        # ---- 54: ask for a string ------------------------------------------
        li      $v0, 54             # InputDialogString
        la      $a0, ask_name       # the prompt
        la      $a1, name           # where to store the answer
        li      $a2, 32             # buffer size
        syscall
        la      $s0, name           # $s0 = the name to use
        beqz    $a1, have_name      # status 0: OK
        beq     $a1, -4, have_name  # -4: too long, but the start was kept
        la      $s0, default_name   # cancelled or empty
have_name:

        # ---- 51: ask for an integer, with a message for each status ----------
        li      $v0, 51             # InputDialogInt
        la      $a0, ask_age
        syscall
        move    $s1, $a0            # the age (valid only if status is 0)
        beqz    $a1, have_age       # status 0: OK
        la      $a0, msg_bad_age    # -1: could not parse the number
        beq     $a1, -1, age_warning
        la      $a0, msg_age_cancel # -2: Cancel pressed
        beq     $a1, -2, age_warning
        la      $a0, msg_age_empty  # -3: OK pressed with an empty field
age_warning:
        li      $v0, 55             # MessageDialog with a warning icon
        li      $a1, 2
        syscall
        li      $s1, 20
have_age:

        # ---- 56: show a message with an integer ------------------------------
        li      $v0, 56             # MessageDialogInt
        la      $a0, msg_next
        addi    $a1, $s1, 1         # age + 1
        syscall

        # ---- 50: yes / no / cancel, then 55 with a matching icon ---------------
        li      $v0, 50             # ConfirmDialog
        la      $a0, ask_like
        syscall
        beq     $a0, 0, said_yes
        beq     $a0, 1, said_no
        la      $a0, msg_cancel     # 2 = Cancel
        li      $a1, 4              # plain message (no icon)
        j       show_reply
said_yes:
        la      $a0, msg_great
        li      $a1, 1              # information icon
        j       show_reply
said_no:
        la      $a0, msg_soon
        li      $a1, 2              # warning icon
show_reply:
        li      $v0, 55             # MessageDialog
        syscall

        # ---- 52 + 57: read a float, show a float --------------------------------
        li      $v0, 52             # InputDialogFloat -> $f0
        la      $a0, ask_temp
        syscall
        beqz    $a1, have_temp      # status 0: OK
        jal     explain_skip        # say why there is no number ($a1 = status)
        j       temp_done
have_temp:
        l.s     $f1, nine           # F = C * 9 / 5 + 32
        mul.s   $f12, $f0, $f1
        l.s     $f1, five
        div.s   $f12, $f12, $f1
        l.s     $f1, thirty_two
        add.s   $f12, $f12, $f1
        li      $v0, 57             # MessageDialogFloat shows $f12
        la      $a0, msg_fahr
        syscall
temp_done:

        # ---- 53 + 58: read a double, show a double -------------------------
        li      $v0, 53             # InputDialogDouble -> $f0/$f1
        la      $a0, ask_height
        syscall
        beqz    $a1, have_height    # status 0: OK
        jal     explain_skip
        j       height_done
have_height:
        l.d     $f2, feet_per_m
        mul.d   $f12, $f0, $f2      # meters * 3.28084
        li      $v0, 58             # MessageDialogDouble shows $f12/$f13
        la      $a0, msg_feet
        syscall
height_done:

        # ---- 59: a message followed by another string --------------------------
        li      $v0, 59             # MessageDialogString
        la      $a0, msg_bye
        move    $a1, $s0            # address of the name
        syscall

        # ---- a summary in the console as well ----------------------------------
        li      $v0, 4
        la      $a0, s_done
        syscall
        li      $v0, 4
        move    $a0, $s0
        syscall
        li      $v0, 4
        la      $a0, s_age
        syscall
        li      $v0, 1
        move    $a0, $s1
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# explain_skip: tell the user why a question is skipped. $a1 = the status of an
# input dialog that gave no number: -1 (not a number), -2 (Cancel) or -3 (empty).
# A leaf function: it changes only $v0, $a0 and $a1.
# -----------------------------------------------------------------------------
explain_skip:
        la      $a0, msg_skip_bad   # -1: could not parse the number
        beq     $a1, -1, show_skip
        la      $a0, msg_skip_cancel # -2: Cancel pressed
        beq     $a1, -2, show_skip
        la      $a0, msg_skip_empty # -3: OK pressed with an empty field
show_skip:
        li      $v0, 55             # MessageDialog with an information icon
        li      $a1, 1
        syscall
        jr      $ra
