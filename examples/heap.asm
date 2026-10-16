# =============================================================================
#  heap.asm - Dynamic memory with sbrk (service 9)
# =============================================================================
#  What this teaches
#    * sbrk ($v0 = 9, $a0 = number of bytes) hands out a fresh block of heap
#      memory and returns its address in $v0. The heap starts at 0x10040000
#      and grows upward; requests are rounded up to a multiple of 4 bytes.
#    * Using a heap block as an array whose size is chosen at run time.
#    * Building a linked list: each node is 8 bytes, the value at offset 0
#      and the address of the next node at offset 4 (0 = end of list).
#    * Following pointers ("p = p->next") to walk the list.
#
#  Try this in the simulator
#    * Click the "heap" button in the Memory tab (0x10040000) and step (F7):
#      the squares appear first, then the list nodes.
#    * Every node's second word holds the ADDRESS of another node. Hover it
#      in the Memory tab, then jump to that address to follow the chain.
#    * Step back (F8) over an sbrk syscall: the heap pointer is restored, so
#      running forward again hands out the same address.
#
#  Settings: defaults.
# =============================================================================

        .data
s_sbrk:   .asciiz "sbrk("
s_ret:    .asciiz ") returned "
s_squares: .asciiz "Squares stored on the heap:"
s_list:   .asciiz "Linked list: "
s_arrow:  .asciiz " -> "
s_null:   .asciiz "null\n"
s_head:   .asciiz "The head node is at "
s_round:  .asciiz "5 bytes were rounded up to 8, so the next block starts 8 bytes later.\n"

        .text
        .globl  main
main:
        # ======================================================================
        # 1. A dynamic array of 8 words
        # ======================================================================
        li      $s0, 8              # number of elements, chosen at run time
        sll     $a0, $s0, 2         # bytes = n * 4
        jal     alloc               # $v0 = address of the new block
        move    $s1, $v0

        li      $t0, 0              # i = 0
fill_loop:
        addi    $t1, $t0, 1         # value = (i + 1) squared
        mul     $t1, $t1, $t1
        sll     $t2, $t0, 2         # offset = i * 4
        add     $t2, $s1, $t2       # address = base + offset
        sw      $t1, 0($t2)
        addi    $t0, $t0, 1
        blt     $t0, $s0, fill_loop

        li      $v0, 4
        la      $a0, s_squares
        syscall
        li      $t0, 0
print_loop:
        li      $v0, 11
        li      $a0, ' '
        syscall
        sll     $t2, $t0, 2
        add     $t2, $s1, $t2
        lw      $a0, 0($t2)
        li      $v0, 1
        syscall
        addi    $t0, $t0, 1
        blt     $t0, $s0, print_loop
        li      $v0, 11
        li      $a0, '\n'
        syscall

        # ======================================================================
        # 2. A linked list built by pushing 10, 20, 30, 40 on the front
        # ======================================================================
        li      $s2, 0              # head = null
        li      $s3, 10             # value to insert
build_loop:
        li      $a0, 8              # one node = 8 bytes
        jal     alloc
        sw      $s3, 0($v0)         # node->value = value
        sw      $s2, 4($v0)         # node->next = old head
        move    $s2, $v0            # head = node
        addi    $s3, $s3, 10
        ble     $s3, 40, build_loop

        li      $v0, 4
        la      $a0, s_list
        syscall
        move    $t0, $s2            # p = head
walk_loop:
        beqz    $t0, walk_done      # p == null: end of the list
        li      $v0, 1
        lw      $a0, 0($t0)         # p->value
        syscall
        li      $v0, 4
        la      $a0, s_arrow
        syscall
        lw      $t0, 4($t0)         # p = p->next
        j       walk_loop
walk_done:
        li      $v0, 4
        la      $a0, s_null
        syscall

        li      $v0, 4              # where is the head node?
        la      $a0, s_head
        syscall
        li      $v0, 34
        move    $a0, $s2
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        # ======================================================================
        # 3. sbrk rounds odd sizes up to a multiple of 4
        # ======================================================================
        li      $a0, 5
        jal     alloc
        li      $a0, 1
        jal     alloc
        li      $v0, 4
        la      $a0, s_round
        syscall

        li      $v0, 10             # exit
        syscall

# -----------------------------------------------------------------------------
# alloc(bytes $a0) -> $v0 = address of a new heap block.
# Calls sbrk and reports "sbrk(n) returned 0x........".
# -----------------------------------------------------------------------------
alloc:
        move    $t9, $a0            # remember the size for the report
        li      $v0, 9              # sbrk
        syscall
        move    $t8, $v0            # the block's address

        li      $v0, 4
        la      $a0, s_sbrk
        syscall
        li      $v0, 1
        move    $a0, $t9
        syscall
        li      $v0, 4
        la      $a0, s_ret
        syscall
        li      $v0, 34             # print the address in hex
        move    $a0, $t8
        syscall
        li      $v0, 11
        li      $a0, '\n'
        syscall

        move    $v0, $t8            # return the address
        jr      $ra
