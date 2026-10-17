# =============================================================================
#  macros.asm - .eqv constants and .macro definitions
# =============================================================================
#  What this teaches
#    * .eqv NAME text: every later use of NAME is replaced by text. Use it
#      to give syscall numbers and other constants readable names.
#    * .macro name(%a, %b) ... .end_macro defines a macro. Each use is
#      replaced by a copy of the body with the parameters substituted, so a
#      macro is NOT a function call: there is no jal, no $ra, no stack.
#    * Labels inside a macro are renamed for every expansion (here
#      rep_loop_M14 and rep_loop_M16: the number counts every macro
#      expansion in the program), so the same macro can be used many times.
#    * A macro can switch to .data to create a string on the spot.
#    * Macros can be overloaded by their number of parameters, and one macro
#      may use another.
#    * Pitfall: a macro may silently change registers (here $t9, $v0, $a0).
#
#  Try this in the simulator
#    * Assemble (F3) and compare the source with the Text Segment: every
#      macro use became several real instructions, all pointing back to the
#      line where the macro was used.
#    * The Labels & Variables tab shows the renamed labels created by the
#      expansions (str_M0, str_M1, ..., max_done_M2, ..., rep_loop_M14, ...),
#      and the text of each string that print_str put in .data.
#
#  Settings: defaults (pseudo-instructions enabled).
# =============================================================================

        # ---- named constants ----------------------------------------------------
        .eqv    SYS_PRINT_INT     1
        .eqv    SYS_PRINT_STRING  4
        .eqv    SYS_EXIT          10
        .eqv    SYS_PRINT_CHAR    11
        .eqv    COUNT             5

        # ---- print the integer held in a register ---------------------------
        .macro  print_int(%reg)
        li      $v0, SYS_PRINT_INT
        move    $a0, %reg
        syscall
        .end_macro

        # ---- print a string literal: the macro stores it in .data itself ----
        .macro  print_str(%text)
        .data
str:    .asciiz %text
        .text
        li      $v0, SYS_PRINT_STRING
        la      $a0, str
        syscall
        .end_macro

        # ---- print a newline (a macro without parameters) ------------------
        .macro  newline
        li      $v0, SYS_PRINT_CHAR
        li      $a0, '\n'
        syscall
        .end_macro

        # ---- print a character %n times: the label is renamed per use -------
        .macro  repeat_char(%char, %n)
        li      $t9, %n
rep_loop:
        li      $v0, SYS_PRINT_CHAR
        li      $a0, %char
        syscall
        addi    $t9, $t9, -1
        bgtz    $t9, rep_loop
        .end_macro

        # ---- %dst = the larger of two registers ------------------------------
        .macro  max(%dst, %a, %b)
        move    %dst, %a
        bge     %a, %b, max_done
        move    %dst, %b
max_done:
        .end_macro

        # ---- overload with three sources: built from the two-source version --
        .macro  max(%dst, %a, %b, %c)
        max(%dst, %a, %b)
        max(%dst, %dst, %c)
        .end_macro

        # ---- end the program ---------------------------------------------------
        .macro  done
        li      $v0, SYS_EXIT
        syscall
        .end_macro

        .text
        .globl  main
main:
        print_str("Macros and .eqv demo\n")

        li      $s0, 17
        li      $s1, 42
        li      $s2, 99

        print_str("max of 17 and 42 = ")
        max($t0, $s0, $s1)          # two-source version
        print_int($t0)
        newline

        print_str("largest of 17 and 42 and 99 = ")
        max($t0, $s0, $s1, $s2)     # three-source version
        print_int($t0)
        newline

        print_str("COUNT is ")
        li      $t1, COUNT          # .eqv works in ordinary instructions too
        print_int($t1)
        newline

        repeat_char('*', COUNT)     # *****
        newline
        repeat_char('=', 12)        # ============
        newline

        done
