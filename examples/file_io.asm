# =============================================================================
#  file_io.asm - Writing and reading a file (services 13 to 16)
# =============================================================================
#  What this teaches
#    * open (13): $a0 = file name, $a1 = flags (0 = read, 1 = write: create
#      or truncate, 9 = append: create or add to the end). Returns a file
#      descriptor in $v0, or a negative number if the file cannot be opened.
#      ALWAYS check it before using the descriptor.
#    * write (15): $a0 = descriptor, $a1 = buffer, $a2 = number of bytes.
#      Returns the number of bytes written.
#    * read (14): $a0 = descriptor, $a1 = buffer, $a2 = maximum bytes.
#      Returns the number of bytes read (0 at the end of the file). The data
#      is NOT NUL-terminated: add the 0 byte yourself before printing it.
#    * close (16): $a0 = descriptor. Close every file you open.
#
#  Try this in the simulator
#    * Run it, then look for "mips_file_demo.txt" next to this program: the
#      name is relative, so the file goes in the folder of the saved source
#      file. An example opened from File > Examples has not been saved yet,
#      so it has no folder and the file goes to the simulator's working
#      directory (usually the folder it was started from) instead: save the
#      example first with File > Save As... to choose where the file goes.
#      mips-cli uses the current directory.
#    * Watch $v0 after each file syscall and the "buffer" in the Memory tab
#      (ASCII view) after the read.
#
#  Settings: file I/O must be enabled (on by default; it is the "File I/O
#  syscalls" row of Settings > All settings... > Execution). The program
#  creates or overwrites mips_file_demo.txt.
# =============================================================================

        .data
file_name: .asciiz "mips_file_demo.txt"
missing:   .asciiz "no_such_file_here.txt"
part1:     .asciiz "Line 1: written by MIPS\nLine 2: syscalls 13-16\n"
part2:     .asciiz "Line 3: appended\n"
buffer:    .space  128

s_wrote:   .asciiz "Wrote "
s_bytes:   .asciiz " bytes\n"
s_append:  .asciiz "Appended "
s_read:    .asciiz "Read "
s_back:    .asciiz " bytes back:\n"
s_missing: .asciiz "Opening a file that does not exist returned "
s_failed:  .asciiz "Could not open mips_file_demo.txt (is file I/O enabled?)\n"

        .text
        .globl  main
main:
        # ---- create the file and write two lines --------------------------------
        la      $a0, file_name
        li      $a1, 1              # write: create or truncate
        jal     open_file           # $v0 = descriptor
        move    $s0, $v0

        la      $a0, part1
        jal     strlen              # how many bytes to write
        move    $a2, $v0
        li      $v0, 15             # write
        move    $a0, $s0
        la      $a1, part1
        syscall
        move    $s1, $v0            # bytes written

        li      $v0, 16             # close
        move    $a0, $s0
        syscall

        la      $a0, s_wrote
        move    $a1, $s1
        jal     print_count

        # ---- open again in append mode and add a third line ---------------------
        la      $a0, file_name
        li      $a1, 9              # append
        jal     open_file
        move    $s0, $v0

        la      $a0, part2
        jal     strlen
        move    $a2, $v0
        li      $v0, 15
        move    $a0, $s0
        la      $a1, part2
        syscall
        move    $s1, $v0

        li      $v0, 16
        move    $a0, $s0
        syscall

        la      $a0, s_append
        move    $a1, $s1
        jal     print_count

        # ---- read the whole file back ----------------------------------------
        la      $a0, file_name
        li      $a1, 0              # read
        jal     open_file
        move    $s0, $v0

        li      $v0, 14             # read
        move    $a0, $s0
        la      $a1, buffer
        li      $a2, 127            # leave room for the 0 byte we add
        syscall
        move    $s1, $v0            # bytes read

        li      $v0, 16
        move    $a0, $s0
        syscall

        bltz    $s1, exit           # a read error: nothing to show
        la      $t0, buffer         # terminate the text so print_string works
        add     $t0, $t0, $s1
        sb      $zero, 0($t0)

        li      $v0, 4              # "Read N bytes back:" and the contents
        la      $a0, s_read
        syscall
        li      $v0, 1
        move    $a0, $s1
        syscall
        li      $v0, 4
        la      $a0, s_back
        syscall
        li      $v0, 4
        la      $a0, buffer
        syscall

        # ---- a failure: open returns a negative descriptor ------------------
        li      $v0, 13
        la      $a0, missing
        li      $a1, 0
        li      $a2, 0
        syscall
        move    $s1, $v0
        li      $v0, 4
        la      $a0, s_missing
        syscall
        li      $v0, 1
        move    $a0, $s1
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

exit:
        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# open_file(name $a0, flags $a1) -> $v0 = descriptor; stops the program with a
# message if the file cannot be opened.
# -----------------------------------------------------------------------------
open_file:
        li      $a2, 0              # mode (ignored)
        li      $v0, 13             # open
        syscall
        bltz    $v0, open_failed
        jr      $ra
open_failed:
        li      $v0, 4
        la      $a0, s_failed
        syscall
        li      $v0, 17             # exit2 with code 1: report the failure
        li      $a0, 1
        syscall

# strlen(s $a0) -> $v0
strlen:
        move    $v0, $zero
strlen_loop:
        lbu     $t0, 0($a0)
        beqz    $t0, strlen_done
        addi    $v0, $v0, 1
        addi    $a0, $a0, 1
        j       strlen_loop
strlen_done:
        jr      $ra

# print_count(label $a0, n $a1): "label n bytes\n"
print_count:
        li      $v0, 4
        syscall
        li      $v0, 1
        move    $a0, $a1
        syscall
        li      $v0, 4
        la      $a0, s_bytes
        syscall
        jr      $ra
