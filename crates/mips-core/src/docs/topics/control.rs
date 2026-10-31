//! Writing programs: pseudo-instructions, control flow, arrays and functions.

/// `pseudo-instructions`: what the assembler expands and how.
pub(super) const PSEUDO_INSTRUCTIONS: &str = r##"The MIPS instruction set is deliberately small. Many convenient operations, such as loading a 32-bit constant, copying a register or branching when one value is less than another, are not real instructions at all. The assembler accepts them as **pseudo-instructions** and translates each one into one or more real instructions. Your source stays readable, and the machine still only executes real instructions.

## Seeing the expansion

Assemble this program and look at the Listing. The SOURCE column shows what you wrote, and the BASIC column shows the real instructions it became; a pseudo-instruction that expanded to several instructions has several rows.

```
        .data
value:  .word 7
        .text
main:   li   $t0, 5            # addiu $t0, $zero, 5
        li   $t1, 0x12345678   # lui $at, 0x1234 + ori $t1, $at, 0x5678
        la   $t2, value        # lui $at, 0x1001 + ori $t2, $at, 0
        lw   $t3, value        # lui $at, 0x1001 + lw $t3, 0($at)
        move $t4, $t3          # addu $t4, $zero, $t3
        blt  $t3, $t0, small   # slt $at, $t3, $t0 + bne $at, $zero, small
        mul  $t5, $t3, 3       # addiu $at, $zero, 3 + mul $t5, $t3, $at
small:  li   $v0, 10
        syscall
```

## The $at register

Many expansions need a scratch register, and `$at` (register 1, the assembler temporary) is reserved for exactly that. Any pseudo-instruction may overwrite it, so never keep a value of your own in `$at`. Exception handlers, which can interrupt any instruction, must save and restore `$at` before using pseudo-instructions themselves.

## The most useful pseudo-instructions

- `li $rt, imm` loads any 32-bit constant: one `addiu` or `ori` when the constant fits in 16 bits, otherwise `lui` followed by `ori`.
- `la $rt, label` loads the address of a label with `lui` and `ori`. Keep the two apart: `li` takes a number and `la` an address, so `li $t0, msg` with a label `msg` is an error ("'msg' is a label (an address): use la to load its address, or lw to load the word stored there"). The same goes for the other instructions that take a number, such as `addi` and `ori`. The distance between two labels, such as `end - start`, is a number, so `li $t0, end - start` is fine.
- `move $rd, $rs` copies a register (`addu $rd, $zero, $rs`).
- `nop` does nothing (`sll $zero, $zero, 0`, the all-zero word).
- `not`, `neg` and `abs` invert, negate and take the absolute value.
- `b label` always branches; `beqz` and `bnez` compare with zero.
- `blt`, `bgt`, `ble` and `bge` compare two registers (or a register and a constant) and branch; add `u` (`bltu`, ...) for unsigned comparisons.
- `seq`, `sne`, `sge`, `sgt`, `sle` set a register to 1 or 0 depending on a comparison.
- `mul`, `div` and `rem` with three operands put a product, quotient or remainder directly in a register; `div` and `rem` also check for division by zero.
- `lw $t0, label` and `sw $t0, label` access a variable directly by name, and `lw $t0, label($t1)` indexes an array.
- `li.s` and `li.d` load floating-point constants; `l.s`, `s.s`, `l.d` and `s.d` load and store floats and doubles.
- `ulw`, `usw`, `ulh` and `ush` access words and halfwords at addresses that are not aligned.

The Reference panel lists every form with its exact expansion.

## How 32-bit constants and addresses are built

Every I-format instruction has room for only 16 bits of constant, so a 32-bit value is assembled in two halves. Write `hi(x)` for the upper 16 bits of x and `lo(x)` for the lower 16 bits. For `li $t1, 0x12345678` the assembler emits `lui $at, 0x1234`, which sets `$at` to 0x12340000, and then `ori $t1, $at, 0x5678`. `ori` zero-extends its constant, so the halves simply combine.

Loads and stores add a sign-extended offset instead, so the upper half must be adjusted when the lower half looks negative. For an address such as 0x1001800c the lower half 0x800c is sign-extended to -32756, so the assembler uses `hiadj(x)` = (x + 0x8000) >> 16 = 0x1002 for the upper half: `lui $at, 0x1002` followed by `lw $t0, -32756($at)` reaches 0x10020000 - 32756 = 0x1001800c. You never have to do this yourself, but it explains the numbers you see in the Listing.

## Comparison branches

The hardware can only branch on equality (`beq`, `bne`) or on the sign of one register (`bltz`, `bgez`, `blez`, `bgtz`). Comparing two registers takes two instructions: `slt` computes the comparison into `$at`, and `bne` or `beq` tests it.

```
# blt $s0, $s1, less   becomes:
        slt  $at, $s0, $s1     # $at = 1 if $s0 < $s1
        bne  $at, $zero, less  # branch if $at != 0
# bge $s0, $s1, more   becomes:
        slt  $at, $s0, $s1
        beq  $at, $zero, more  # branch if NOT ($s0 < $s1)
```

`bgt` and `ble` swap the operands of `slt` instead, since `a > b` is the same as `b < a`.

## Extended forms of real instructions

Some real instructions also accept operands that the hardware cannot encode, and the assembler quietly expands those forms:

- An immediate that does not fit in 16 bits, as in `addi $t0, $t0, 100000` or `andi $t0, $t1, 0xffff0000`, is built in `$at` first and the register form (`add`, `and`) is used.
- A constant in place of a register, as in `add $t0, $t1, 5` or `beq $t0, 10, label`, becomes the immediate form or goes through `$at`.
- `addi $t0, 5` with two operands means `addi $t0, $t0, 5`.
- Loads and stores with a label, `label+k`, a 32-bit address or `label($t1)` become a `lui` plus the real load or store, with `$at` as the base.

## Alternate forms that are not pseudo-instructions

A few short forms are just alternative spellings of a real instruction and work even when pseudo-instructions are disabled: `jalr $t9` (meaning `jalr $ra, $t9`), `syscall` and `break` without a code, `bc1t label` and `c.eq.s $f0, $f2` without a flag number (flag 0), `movf $t0, $t1` and `movt` without a flag number, and memory operands written `($t1)` (offset 0) or as a small constant address such as `lw $t0, 8`.

## Practising with real instructions only

**Settings > Assembler > Allow pseudo-instructions and extended forms** turns pseudo-instructions off. The assembler then reports "pseudo-instruction ... not allowed (turn on pseudo-instructions)" for each one, which is a good exercise: rewriting `li`, `la`, `move` and `blt` by hand teaches exactly how the processor works. Remember to turn it back on for normal work.

## Things to watch out for

- A pseudo-instruction may become several instructions, so it takes several steps (F7 presses) to execute, and the addresses of later instructions move accordingly.
- Breakpoints and branch targets always refer to the first instruction of an expansion.
- As in MARS, an instruction or pseudo-instruction name can also be used as a label, as in `b:` or `div:`: the colon tells the assembler that it is a label. Only register names and directives are refused. Such labels are legal but confusing (`b b` branches to the label `b`), so prefer descriptive names.
- With branch delay slots enabled, a branch at the end of an expansion has its delay slot filled by your next instruction, and branches inside an expansion get a `nop` automatically.
"##;

/// `branches-and-loops`: if, while, for and friends.
pub(super) const BRANCHES_AND_LOOPS: &str = r##"Normally instructions run one after another. Branches and jumps change that order, which is how assembly expresses decisions and repetition. There are no `if` or `while` statements: you build them from comparisons, branches and labels.

## Branches and jumps

- `beq $rs, $rt, label` branches to `label` if the two registers are equal; `bne` branches if they differ.
- `bltz`, `blez`, `bgtz` and `bgez` compare one register with zero.
- The pseudo-instructions `blt`, `ble`, `bgt` and `bge` compare two registers (signed), `bltu`, `bleu`, `bgtu` and `bgeu` compare unsigned values, and `beqz`/`bnez` test for zero. The second operand may also be a constant, as in `blt $t0, 10, loop`.
- `j label` (or the pseudo-instruction `b label`) always jumps.

If the condition is false, execution continues with the next instruction. Labels mark the places branches go to.

## If statements

The trick is to branch around the code that should not run, so the condition in assembly is usually the **opposite** of the one in the high-level code.

```
# if (x == 0) y = 1;            ($s0 = x, $s1 = y)
        bnez $s0, endif        # skip the body when x != 0
        li   $s1, 1
endif:
```

With an else part, the then part must jump over the else part when it is done:

```
# if (a < b) max = b; else max = a;     ($s0 = a, $s1 = b, $s2 = max)
        bge  $s0, $s1, else_part   # opposite of a < b
        move $s2, $s1              # then: max = b
        j    end_if
else_part:
        move $s2, $s0              # else: max = a
end_if:
```

Conditions joined with `&&` become several branches to the same label; conditions joined with `||` branch into the body as soon as one is true:

```
# if (x >= 0 && x < 10) inside = 1;     ($s0 = x, $s1 = inside)
        bltz $s0, outside          # x < 0: condition false
        bge  $s0, 10, outside      # x >= 10: condition false
        li   $s1, 1
outside:
```

## While loops

A while loop tests its condition at the top and jumps back after the body:

```
# while (n > 1) { n = n / 2; steps++; }     ($s0 = n, $s1 = steps)
while:  ble  $s0, 1, end_while     # leave when the condition is false
        sra  $s0, $s0, 1           # n = n / 2
        addi $s1, $s1, 1           # steps++
        j    while
end_while:
```

## Do-while loops

A do-while loop runs the body at least once and tests at the bottom, so it needs only one branch per iteration. This is the most efficient loop shape, and compilers turn other loops into it when they can:

```
# do { sum += i; i--; } while (i > 0);     ($s0 = sum, $t0 = i)
again:  add  $s0, $s0, $t0
        addi $t0, $t0, -1
        bgtz $t0, again
```

## For loops

A for loop is a while loop with an initialisation and an update. Counting loops usually keep the counter in a register:

```
# for (i = 0; i < 10; i++) sum += i;     ($t0 = i, $s0 = sum)
        li   $t0, 0                # i = 0
for:    bge  $t0, 10, end_for      # i < 10 ?
        add  $s0, $s0, $t0         # body
        addi $t0, $t0, 1           # i++
        j    for
end_for:
```

`break` is a jump to the label after the loop, and `continue` is a jump to the update step.

## A complete program

This program reads n and prints the sum 1 + 2 + ... + n. Step through it with F7 and watch `$t0` count up and `$s1` accumulate in the Registers panel; put a breakpoint on the `add` (F9) and press F5 repeatedly to run one iteration at a time.

```
# Read n and print 1 + 2 + ... + n
        .data
prompt: .asciiz "Enter n: "
answer: .asciiz "Sum = "
        .text
main:   li   $v0, 4
        la   $a0, prompt
        syscall
        li   $v0, 5             # read_int: the number goes to $v0
        syscall
        move $s0, $v0           # n
        li   $s1, 0             # sum = 0
        li   $t0, 1             # i = 1
loop:   bgt  $t0, $s0, done     # while (i <= n)
        add  $s1, $s1, $t0      #     sum += i
        addi $t0, $t0, 1        #     i++
        j    loop
done:   li   $v0, 4
        la   $a0, answer
        syscall
        li   $v0, 1
        move $a0, $s1
        syscall
        li   $v0, 10
        syscall
```

## Nested loops

Use a different register for each loop counter and reset the inner counter before each inner loop:

```
# for (i = 0; i < 3; i++) for (j = 0; j < 4; j++) count++;
        li   $t0, 0                # i = 0
outer:  bge  $t0, 3, outer_done
        li   $t1, 0                # j = 0, reset for every i
inner:  bge  $t1, 4, inner_done
        addi $s0, $s0, 1           # count++
        addi $t1, $t1, 1           # j++
        j    inner
inner_done:
        addi $t0, $t0, 1           # i++
        j    outer
outer_done:
```

## Signed or unsigned?

`blt` and friends compare signed numbers, so -1 is less than 0. `bltu` and friends compare unsigned numbers, so -1 (0xffffffff) is the largest value of all. Use signed comparisons for ordinary integers and unsigned ones for addresses and sizes. A single `bgeu $t0, $t1, error` checks that an index is neither negative nor too large, because a negative index looks huge when read as unsigned.

## Common mistakes

- Forgetting the `j` back to the top of a loop, so the body runs only once.
- Forgetting the jump over the else part, so both parts run.
- Testing the wrong condition: the branch must leave the loop or skip the block when the high-level condition is false.
- Off-by-one errors: check the first and the last iteration by stepping through them.
- An infinite loop: press Pause (F6), look at the highlighted line in the Code view and at the loop counter in the Registers tab.
"##;

/// `arrays-and-strings`: addressing, indexing, strings.
pub(super) const ARRAYS_AND_STRINGS: &str = r##"An array is a row of equally sized elements stored next to each other in memory. Assembly has no array type: you compute the address of each element yourself. Strings are simply arrays of bytes that end with a zero byte.

## Declaring arrays

```
        .data
primes: .word 2, 3, 5, 7, 11       # five initialised words
zeros:  .word 0:100                # 100 words, all 0
bytes:  .byte 1, 2, 3, 4           # four bytes
        .align 2                   # word-align the next item
buffer: .space 400                 # 400 bytes = room for 100 words
```

`.word` and `.half` align themselves, but `.space` does not, so put `.align 2` in front of a `.space` that will hold words.

## Element addresses

The address of element i is the base address plus i times the element size: 4 bytes for words, 2 for halfwords, 1 for bytes. Multiplying by 4 is a shift left by 2:

```
# $t2 = primes[i]          ($t0 = i)
        la   $t1, primes           # base address
        sll  $t3, $t0, 2           # byte offset = i * 4
        addu $t3, $t1, $t3         # address of primes[i]
        lw   $t2, 0($t3)
```

The assembler also accepts the shorter `lw $t2, primes($t3)` where `$t3` already holds the byte offset. Forgetting to multiply the index by 4 is the most common array bug: the address is then not a multiple of 4, and the load raises an address error.

## Looping over an array with an index

```
# Sum the elements of an array: prints 31
        .data
array:  .word 3, 1, 4, 1, 5, 9, 2, 6
length: .word 8
        .text
main:   la   $s0, array         # base address
        lw   $s1, length        # number of elements
        li   $t0, 0             # i = 0
        li   $s2, 0             # sum = 0
loop:   bge  $t0, $s1, done     # while (i < length)
        sll  $t1, $t0, 2        # byte offset = i * 4
        addu $t1, $s0, $t1      # address of array[i]
        lw   $t2, 0($t1)        # array[i]
        add  $s2, $s2, $t2      # sum += array[i]
        addi $t0, $t0, 1        # i++
        j    loop
done:   li   $v0, 1
        move $a0, $s2
        syscall
        li   $v0, 10
        syscall
```

While it runs, open the Memory tab at the data segment (the .data chip) and select a word format: the eight words of the array are at 0x10010000 to 0x1001001c, and `length` follows at 0x10010020.

## Looping with a pointer

Instead of an index, you can keep a pointer to the current element and add the element size to it each time. This saves the shift and the addition:

```
        la   $t0, array            # p = &array[0]
        addiu $t1, $t0, 32         # end = &array[8]
        li   $s2, 0
next:   beq  $t0, $t1, finished    # while (p != end)
        lw   $t2, 0($t0)           # *p
        add  $s2, $s2, $t2
        addiu $t0, $t0, 4          # p++ (one word further)
        j    next
finished:
```

## Two-dimensional arrays

A 2-D array is stored row by row (row-major order). For an array with C columns of words, element [r][c] is at `base + (r * C + c) * 4`:

```
# $t3 = matrix[r][c]     ($t0 = r, $t1 = c, 4 columns of words)
        la   $t2, matrix
        sll  $t4, $t0, 2           # r * 4 (the number of columns)
        addu $t4, $t4, $t1         # r * 4 + c
        sll  $t4, $t4, 2           # times 4 bytes per word
        addu $t4, $t2, $t4
        lw   $t3, 0($t4)
```

## Strings

A string is stored as one byte per character (its ASCII code) followed by a zero byte, the terminator. `.asciiz "Hi"` stores the three bytes 72, 105, 0. Loops over strings use `lbu` to read one character at a time and stop at the zero; `lbu` rather than `lb`, so characters above 127 are not treated as negative numbers. Characters are single bytes (Latin-1, as in MARS): accented letters such as `é` are one byte each (233); characters beyond U+00FF, such as `€`, can't be stored.

```
# strlen: $v0 = number of characters in the string at $a0
        move $v0, $zero
count:  lbu  $t0, 0($a0)           # next character
        beqz $t0, counted          # stop at the terminator
        addi $v0, $v0, 1
        addi $a0, $a0, 1           # next byte
        j    count
counted:
```

## Reading and changing a string

Service 8 (read_string) reads a line into a buffer: `$a0` is the buffer address and `$a1` its size. It stores at most size - 1 characters, including the newline, followed by a zero byte. This program converts what you type to upper case by subtracting 32 from every lower-case letter:

```
# Read a line and print it in upper case
        .data
buffer: .space 64
prompt: .asciiz "Type a word: "
        .text
main:   li   $v0, 4
        la   $a0, prompt
        syscall
        li   $v0, 8             # read_string
        la   $a0, buffer
        li   $a1, 64            # buffer size
        syscall
        la   $t0, buffer        # p = buffer
next:   lbu  $t1, 0($t0)        # c = *p
        beqz $t1, print         # stop at the terminating 0
        blt  $t1, 'a', skip     # only change 'a'..'z'
        bgt  $t1, 'z', skip
        addi $t1, $t1, -32      # 'a' - 'A' = 32
        sb   $t1, 0($t0)        # store the changed character
skip:   addi $t0, $t0, 1        # p++
        j    next
print:  li   $v0, 4
        la   $a0, buffer
        syscall
        li   $v0, 10
        syscall
```

Watch the buffer in the Memory panel with the ASCII column visible: each `sb` changes one character, and the changed bytes are highlighted.

## Common mistakes

- Using the element number as a byte offset (forgetting the multiplication by 4).
- Loading a word from a label that was declared with `.byte` or `.asciiz`, which is usually misaligned.
- Forgetting the terminator: `.ascii` does not add one, so print_string keeps printing into the next variable.
- Using `lb` for characters, which makes bytes above 127 negative.
- Running past the end of the array: check the loop condition with the last index.
"##;

/// `functions-and-the-stack`: calls, the stack, frames, recursion.
pub(super) const FUNCTIONS_AND_THE_STACK: &str = r##"Functions (also called procedures or subroutines) let you write a piece of code once and use it from many places. MIPS supports them with two instructions, `jal` to call and `jr $ra` to return, plus a set of conventions for passing arguments, returning results and saving registers on the stack.

## Calling and returning

`jal label` saves the address of the next instruction in `$ra` and jumps to the label. The function does its work and then executes `jr $ra`, which jumps back to the saved address, so execution continues right after the `jal`.

```
        .text
main:   li   $a0, 6             # argument
        jal  twice              # call: $ra = address of the next instruction
        move $a0, $v0           # continue here with the result: 12
        li   $v0, 1
        syscall
        li   $v0, 10
        syscall

# int twice(int x) { return x + x; }
twice:  add  $v0, $a0, $a0
        jr   $ra                # return to the caller
```

Step into the call with F7 and watch `$ra` in the Registers panel: it holds the address of the `move`, which is where `jr $ra` returns.

## Arguments and results

- The first four arguments go in `$a0` to `$a3`; floating-point arguments go in `$f12` and `$f14`.
- Further arguments are stored on the stack by the caller.
- Integer results come back in `$v0` (and `$v1` for a second word); floating-point results in `$f0`.
- `$s0`-`$s7`, `$sp`, `$fp` and `$gp` must have the same values when the function returns; every other register may be changed (see Registers and Calling Conventions).

## The stack

Functions need memory for things that do not fit in registers: the caller's `$ra` and saved registers, local arrays, extra arguments. That memory is the stack, an area at the top of the user address space that grows downward. `$sp` points at the last word in use. To push, move `$sp` down and store; to pop, load and move `$sp` back up:

```
# push $t0
        addiu $sp, $sp, -4
        sw    $t0, 0($sp)
# pop into $t0
        lw    $t0, 0($sp)
        addiu $sp, $sp, 4
```

Usually a function adjusts `$sp` once at the start for everything it needs (its **stack frame**) and once at the end.

## Prologue and epilogue

A function that calls other functions must save `$ra`, because the inner `jal` overwrites it. It must also save every `$s` register it uses. The code that does this at the start is the prologue, and the matching code at the end is the epilogue:

```
func:   addiu $sp, $sp, -12        # prologue: allocate a 3-word frame
        sw    $ra, 8($sp)          # save the return address
        sw    $s0, 4($sp)          # save the $s registers this function uses
        sw    $s1, 0($sp)
        # ... body: may use $s0 and $s1 and call other functions ...
        lw    $s1, 0($sp)          # epilogue: restore in reverse
        lw    $s0, 4($sp)
        lw    $ra, 8($sp)
        addiu $sp, $sp, 12         # free the frame
        jr    $ra
```

A **leaf** function, one that calls nothing, can skip saving `$ra`, and if it only uses `$t`, `$a` and `$v` registers it needs no stack frame at all.

## Recursion

A recursive function calls itself. Each call gets its own stack frame, so every level keeps its own copy of its argument and return address. Here is the classic factorial:

```
# Recursive factorial: prints 120
        .text
main:   li   $a0, 5
        jal  fact               # $v0 = fact(5)
        move $a0, $v0
        li   $v0, 1
        syscall
        li   $v0, 10
        syscall

# int fact(int n) { if (n <= 1) return 1; return n * fact(n - 1); }
fact:   addiu $sp, $sp, -8      # prologue: room for two words
        sw   $ra, 4($sp)        # save the return address
        sw   $a0, 0($sp)        # save n, needed after the recursive call
        li   $v0, 1
        ble  $a0, 1, fact_done  # base case: return 1
        addi $a0, $a0, -1
        jal  fact               # $v0 = fact(n - 1)
        lw   $a0, 0($sp)        # restore n
        mul  $v0, $a0, $v0      # n * fact(n - 1)
fact_done:
        lw   $ra, 4($sp)        # epilogue: restore the return address
        addiu $sp, $sp, 8       # free the frame
        jr   $ra
```

Put a breakpoint on `fact_done` (F9) and run (F5) a few times. In the Stack tab you can see one frame per active call, each holding a saved n and a return address, and `$sp` moving down by 8 bytes per level. Stepping back (F8) through the returns shows the frames being popped again.

## The frame pointer

Because `$sp` can move while a function runs (for example when it pushes arguments for another call), the offsets of local variables relative to `$sp` can change. Some code therefore sets `$fp` to the start of the frame in the prologue and addresses locals relative to `$fp`, which stays fixed. `$fp` is a callee-saved register, so a function that uses it must save and restore it like an `$s` register. In simple programs `$sp`-relative addressing is enough.

## Common mistakes

- Not saving `$ra` in a function that calls another function: the inner `jal` overwrites it and `jr $ra` returns to the wrong place, often looping forever.
- Popping a different amount than was pushed, so `$sp` is wrong after the return and the caller's saved values are lost.
- Expecting a `$t` register to survive a call. Keep such values in `$s` registers or save them on the stack.
- Changing an `$s` register without saving it, which breaks the caller in ways that are hard to trace.
- Using memory below `$sp` (for example the frame you just freed): that memory belongs to nobody and will be overwritten by the next call.
"##;
