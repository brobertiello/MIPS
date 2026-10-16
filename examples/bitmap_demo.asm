# =============================================================================
#  bitmap_demo.asm - Drawing on the Bitmap Display
# =============================================================================
#  What this teaches
#    * Memory-mapped graphics: the Bitmap Display shows a block of memory as
#      a grid of coloured units. Each unit is one word holding 0x00RRGGBB
#      (red, green and blue, one byte each).
#    * Converting (x, y) coordinates to an address:
#          address = base + (y * WIDTH + x) * 4
#    * Writing functions with several arguments (set_pixel, fill_square,
#      draw_diagonals) that call each other, saving $ra and $s registers.
#
#  Try this in the simulator
#    * Open the Bitmap Display tab BEFORE running and use these settings
#      (they are the defaults): unit width 8, unit height 8, display width
#      256, display height 256, base address 0x10010000 (static data).
#      That makes a grid of 32 x 32 units = 4096 bytes.
#    * Run at a slow speed (e.g. 1000 instr/s) to watch the picture appear.
#    * Hover a unit in the display to see its coordinates, address and
#      colour; find the same word in the Memory tab.
#
#  Settings: defaults; Bitmap Display configured as described above.
# =============================================================================

        .eqv    WIDTH   32          # units per row (and rows: the grid is square)
        .eqv    LAST    31          # WIDTH - 1: the last row / column

        .data
frame:  .space  4096                # 32 * 32 units * 4 bytes: MUST be first in .data
s_done: .asciiz "Bitmap demo finished: open the Bitmap Display tab (unit 8x8, display 256x256, base 0x10010000).\n"

        .text
        .globl  main
main:
        # ---- background: one big dark-blue square covering everything -------
        li      $a0, 0              # x
        li      $a1, 0              # y
        li      $a2, WIDTH          # size
        li      $a3, 0x00203050     # colour (dark blue)
        jal     fill_square

        # ---- white border: top and bottom rows, left and right columns -------
        li      $s0, 0              # i
border_loop:
        move    $a0, $s0            # (i, 0)
        li      $a1, 0
        li      $a2, 0x00ffffff
        jal     set_pixel
        move    $a0, $s0            # (i, LAST)
        li      $a1, LAST
        li      $a2, 0x00ffffff
        jal     set_pixel
        li      $a0, 0              # (0, i)
        move    $a1, $s0
        li      $a2, 0x00ffffff
        jal     set_pixel
        li      $a0, LAST           # (LAST, i)
        move    $a1, $s0
        li      $a2, 0x00ffffff
        jal     set_pixel
        addi    $s0, $s0, 1
        blt     $s0, WIDTH, border_loop

        # ---- the two diagonals -----------------------------------------------
        li      $a0, 0x00ff0000     # red from top-left to bottom-right
        li      $a1, 0x0000ff00     # green from top-right to bottom-left
        jal     draw_diagonals

        # ---- a yellow square in the middle, drawn last so it stays on top -----
        li      $a0, 12
        li      $a1, 12
        li      $a2, 8
        li      $a3, 0x00ffff00
        jal     fill_square

        li      $v0, 4
        la      $a0, s_done
        syscall
        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# set_pixel(x $a0, y $a1, colour $a2): frame[y][x] = colour   (leaf function)
# -----------------------------------------------------------------------------
set_pixel:
        li      $t0, WIDTH
        mul     $t0, $a1, $t0       # y * WIDTH
        add     $t0, $t0, $a0       # + x
        sll     $t0, $t0, 2         # * 4 bytes per unit
        la      $t1, frame
        add     $t0, $t0, $t1       # + base address
        sw      $a2, 0($t0)
        jr      $ra

# -----------------------------------------------------------------------------
# fill_square(x $a0, y $a1, size $a2, colour $a3): fill size x size units
# whose top-left corner is (x, y). Calls set_pixel, so it saves $ra and the
# $s registers it uses.
# -----------------------------------------------------------------------------
fill_square:
        addi    $sp, $sp, -28       # push a frame for $ra and six $s registers
        sw      $ra, 24($sp)
        sw      $s0, 20($sp)
        sw      $s1, 16($sp)
        sw      $s2, 12($sp)
        sw      $s3, 8($sp)
        sw      $s4, 4($sp)
        sw      $s5, 0($sp)
        move    $s0, $a0            # left x
        move    $s1, $a1            # current y
        add     $s2, $a1, $a2       # y limit (exclusive)
        add     $s3, $a0, $a2       # x limit (exclusive)
        move    $s4, $a3            # colour
fs_row:
        bge     $s1, $s2, fs_done
        move    $s5, $s0            # x = left
fs_col:
        bge     $s5, $s3, fs_next_row
        move    $a0, $s5
        move    $a1, $s1
        move    $a2, $s4
        jal     set_pixel           # $s registers survive the call
        addi    $s5, $s5, 1
        j       fs_col
fs_next_row:
        addi    $s1, $s1, 1
        j       fs_row
fs_done:
        lw      $s5, 0($sp)         # restore in any order, then pop
        lw      $s4, 4($sp)
        lw      $s3, 8($sp)
        lw      $s2, 12($sp)
        lw      $s1, 16($sp)
        lw      $s0, 20($sp)
        lw      $ra, 24($sp)
        addi    $sp, $sp, 28
        jr      $ra

# -----------------------------------------------------------------------------
# draw_diagonals(colour1 $a0, colour2 $a1): (i, i) in colour1 and
# (i, 31 - i) in colour2 for i = 1 .. 30 (inside the border)
# -----------------------------------------------------------------------------
draw_diagonals:
        addi    $sp, $sp, -16
        sw      $ra, 12($sp)
        sw      $s0, 8($sp)
        sw      $s1, 4($sp)
        sw      $s2, 0($sp)
        move    $s1, $a0
        move    $s2, $a1
        li      $s0, 1              # i = 1
dd_loop:
        move    $a0, $s0            # (i, i)
        move    $a1, $s0
        move    $a2, $s1
        jal     set_pixel
        move    $a0, $s0            # (i, 31 - i)
        li      $a1, LAST
        sub     $a1, $a1, $s0       # 31 - i
        move    $a2, $s2
        jal     set_pixel
        addi    $s0, $s0, 1
        blt     $s0, LAST, dd_loop  # i = 1 .. 30
        lw      $s2, 0($sp)
        lw      $s1, 4($sp)
        lw      $s0, 8($sp)
        lw      $ra, 12($sp)
        addi    $sp, $sp, 16
        jr      $ra
