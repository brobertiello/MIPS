//! How the machine sees things: number representation, instruction encoding,
//! and the notation used in the instruction reference.

/// `number-representation`: binary, hex, two's complement, extension, overflow.
pub(super) const NUMBER_REPRESENTATION: &str = r##"Everything inside the computer is a pattern of bits. The same 32 bits can mean a positive number, a negative number, a character, a float or an instruction; it is the instruction that uses them which decides. Understanding the common encodings explains why MIPS has signed and unsigned versions of so many instructions.

## Bits, bytes and words

- A **bit** is 0 or 1. Bits in a register are numbered from 0 (the least significant, on the right) to 31 (the most significant, on the left).
- A **byte** is 8 bits and can hold 256 different values. Memory addresses count bytes.
- A **halfword** is 16 bits, and a **word** is 32 bits: the size of a register and of an instruction.

## Binary and hexadecimal

In binary each position is worth twice the one to its right: 1101 is 8 + 4 + 0 + 1 = 13. Long binary numbers are hard to read, so programmers use hexadecimal (base 16), where each digit stands for exactly four bits:

```
binary  hex  decimal        binary  hex  decimal
0000    0    0              1000    8    8
0001    1    1              1001    9    9
0010    2    2              1010    a    10
0011    3    3              1011    b    11
0100    4    4              1100    c    12
0101    5    5              1101    d    13
0110    6    6              1110    e    14
0111    7    7              1111    f    15
```

To convert hex to binary, replace each digit by its four bits: 0x2a is 0010 1010, which is 32 + 8 + 2 = 42. A 32-bit word is always exactly 8 hex digits, which is why addresses look like 0x10010000. In your programs you can write the same number as `42`, `0x2a` or `0b101010`.

## Unsigned integers

Read as an unsigned number, a word is simply its binary value, from 0 to 4294967295 (2 to the power 32, minus 1). Addresses are unsigned.

## Signed integers: two's complement

For signed numbers MIPS uses two's complement: bit 31 counts as minus 2147483648 instead of plus, so the range is -2147483648 to 2147483647. A number is negative exactly when its top bit is 1. To negate a number, invert all its bits and add 1:

```
  6 = 0000 0000 0000 0000 0000 0000 0000 0110 = 0x00000006
      1111 1111 1111 1111 1111 1111 1111 1001   (all bits inverted)
 -6 = 1111 1111 1111 1111 1111 1111 1111 1010 = 0xfffffffa   (plus 1)
 -1 = 1111 1111 1111 1111 1111 1111 1111 1111 = 0xffffffff
```

The pattern 0xfffffffa is -6 as a signed number and 4294967290 as an unsigned one. Two's complement is popular because addition and subtraction work the same way for signed and unsigned numbers: the hardware needs only one adder.

## Same bits, different instructions

Because the bits do not say how to read them, the instruction does:

- `slt` compares as signed and `sltu` as unsigned: with `$t0` = 0xffffffff, `slt` sees -1 < 1, while `sltu` sees 4294967295 > 1.
- `div`/`divu` and `mult`/`multu` divide and multiply as signed or unsigned numbers.
- `lb`/`lh` sign-extend the loaded value while `lbu`/`lhu` zero-extend it.
- `sra` keeps the sign when shifting right, `srl` shifts in zeros.
- The pseudo-instructions `blt`, `bgt`, `ble`, `bge` compare as signed; `bltu`, `bgtu`, `bleu`, `bgeu` as unsigned.
- `add`, `addi` and `sub` differ from `addu`, `addiu` and `subu` only in overflow checking, not in the result.

## Sign extension and zero extension

Immediates in instructions are 16 bits and memory bytes are 8 bits, but registers are 32 bits, so values must be widened. **Sign extension** copies the top bit into all the new bits, which keeps the signed value: 0xfff0 becomes 0xfffffff0, still -16. **Zero extension** fills the new bits with 0, which keeps the unsigned value: 0xfff0 becomes 0x0000fff0, 65520. Arithmetic immediates (`addi`, `addiu`, `slti`, `sltiu`), load/store offsets and branch offsets are sign-extended; logical immediates (`andi`, `ori`, `xori`) and `lbu`/`lhu` are zero-extended.

```
        li   $t0, 0
        addi $t1, $t0, -16      # sign-extended: $t1 = 0xfffffff0 (-16)
        ori  $t2, $t0, 0xfff0   # zero-extended: $t2 = 0x0000fff0 (65520)
```

## Overflow

A sum that does not fit in 32 bits overflows. For unsigned numbers this means a carry out of bit 31, and the result wraps around: 0xffffffff + 1 = 0. For signed numbers it means the sign came out wrong: 0x7fffffff + 1 gives 0x80000000, which is -2147483648, although two positive numbers were added. The instructions `add`, `addi` and `sub` detect signed overflow and raise an exception (the program stops with "arithmetic overflow" unless it has an exception handler); `addu`, `addiu` and `subu` never check and simply wrap around. Multiplying two 32-bit numbers can need 64 bits, which is why `mult` produces its result in the HI:LO register pair.

## Shifts multiply and divide by powers of two

Shifting left by n bits multiplies by 2 to the power n: `sll $t0, $t0, 3` multiplies by 8, faster than `mul`. Shifting right divides: `srl` for unsigned numbers and `sra` for signed ones. Note that `sra` rounds toward minus infinity (-7 shifted right by 1 is -4), while `div` truncates toward zero (-7 / 2 is -3).

## Characters

Characters are stored as their ASCII codes, one byte each. 'A' is 65 (0x41), 'a' is 97 (0x61), '0' is 48 (0x30), a space is 32 and a newline is 10. Upper- and lower-case letters differ by exactly 32 (bit 5), and a digit character minus '0' gives its value: `addi $t0, $t0, -48` turns '7' into 7. The assembler accepts character literals, so you can write `li $t1, 'a'` or `addi $t0, $t0, -'0'`.

## Byte order

A word occupies four bytes of memory. This simulator is little-endian: the least significant byte is stored at the lowest address, so the word 0x11223344 appears in memory as the bytes 44 33 22 11. This matters when you access the same memory both as words and as bytes.

## Seeing representations in the simulator

The format selector in the Registers and Memory panels switches between hexadecimal, signed decimal, unsigned decimal, float and ASCII, and hovering over a value shows all of them at once. The Instruction Inspector shows every bit of an instruction, and its Number converter mode shows any number you type in every base at once, as bytes and as characters. Your program can print the same value in different ways too:

```
# Print -6 in four different ways
        .text
main:   li   $s0, -6
        li   $v0, 1             # print_int: -6
        move $a0, $s0
        syscall
        li   $v0, 11            # print_char: newline
        li   $a0, '\n'
        syscall
        li   $v0, 34            # print_hex: 0xfffffffa
        move $a0, $s0
        syscall
        li   $v0, 11
        li   $a0, '\n'
        syscall
        li   $v0, 35            # print_binary: 11111111111111111111111111111010
        move $a0, $s0
        syscall
        li   $v0, 11
        li   $a0, '\n'
        syscall
        li   $v0, 36            # print_unsigned: 4294967290
        move $a0, $s0
        syscall
        li   $v0, 10
        syscall
```
"##;

/// `instruction-formats`: R, I and J formats and how instructions are encoded.
pub(super) const INSTRUCTION_FORMATS: &str = r##"Every MIPS instruction is exactly 32 bits long, and its bits are divided into fields in one of a few fixed layouts called formats. Fixed formats make the hardware simple and fast, and knowing them explains limits such as 16-bit constants. The Instruction Inspector draws these fields for any instruction in your program.

## The R-format (register)

```
 31    26 25   21 20   16 15   11 10    6 5      0
+--------+-------+-------+-------+-------+--------+
|   op   |  rs   |  rt   |  rd   | shamt | funct  |
| 6 bits | 5 bits| 5 bits| 5 bits| 5 bits| 6 bits |
+--------+-------+-------+-------+-------+--------+
```

R-format instructions operate on registers only: arithmetic and logic (`add`, `and`, `slt`), shifts (`sll`, `srav`), `jr`, `mult`, `syscall` and more. The op field is 0 for most of them, and the funct field selects the operation. `rs` and `rt` are the source registers, `rd` the destination, and `shamt` the shift amount used by constant shifts.

Encoding `add $t0, $t1, $t2`: op = 0, rs = `$t1` = 9, rt = `$t2` = 10, rd = `$t0` = 8, shamt = 0 and funct = 0x20 (add).

```
op     rs    rt    rd    shamt funct
000000 01001 01010 01000 00000 100000
= 0000 0001 0010 1010 0100 0000 0010 0000
= 0x012a4020
```

Notice that the destination comes first in assembly but in the middle of the machine word. Similarly `sll $t0, $t1, 2` puts the source in rt, the destination in rd and 2 in shamt, giving 0x00094080.

## The I-format (immediate)

```
 31    26 25   21 20   16 15                    0
+--------+-------+-------+------------------------+
|   op   |  rs   |  rt   |       immediate        |
| 6 bits | 5 bits| 5 bits|        16 bits         |
+--------+-------+-------+------------------------+
```

I-format instructions carry a 16-bit constant. They are used for arithmetic with a constant (`addi`, `ori`, `slti`), for loads and stores, where the immediate is the offset added to the base register `rs`, and for conditional branches, where it is the branch distance. For arithmetic and loads, `rt` is the destination; for stores it is the register whose value is stored.

- `addi $t0, $zero, 5`: op = 8, rs = 0, rt = 8, immediate = 5, giving 0x20080005.
- `lw $t0, 4($sp)`: op = 0x23, rs = `$sp` = 29, rt = 8, immediate = 4, giving 0x8fa80004.
- `lw $t0, -4($fp)`: the offset -4 is stored in two's complement as 0xfffc and sign-extended when used.

## Branch offsets

A branch does not store the target address; it stores how many instructions to skip, counted from the instruction after the branch (PC + 4). The CPU computes `target = PC + 4 + offset * 4`, where the offset is sign-extended. The assembler does this arithmetic for you:

```
0x00400008   beq  $t0, $zero, done   # offset = (0x00400018 - 0x0040000c) / 4 = 3
0x0040000c   ...
0x00400010   ...
0x00400014   ...
0x00400018   done:
```

Because the offset has 16 bits, a branch reaches about 32768 instructions (128 KiB) in either direction, which is plenty for loops and if statements.

## The J-format (jump)

```
 31    26 25                                    0
+--------+--------------------------------------+
|   op   |                target                |
| 6 bits |                26 bits               |
+--------+--------------------------------------+
```

`j` (op 2) and `jal` (op 3) store the target address divided by 4 (instructions are always at multiples of 4, so the two low bits are not needed). The upper 4 bits of the target are taken from PC + 4, so a jump reaches anywhere within the same 256 MB region. For example `jal 0x00400000` stores 0x00400000 / 4 = 0x00100000 and encodes as 0x0c100000. To jump anywhere at all, put the address in a register and use `jr`.

## Floating-point formats

Floating-point instructions use op = 0x11 (coprocessor 1). In the FR-format the fields are op, fmt, ft, fs, fd and funct, where fmt says whether the operands are single (0x10), double (0x11) or word (0x14) values. `add.s $f0, $f1, $f2` encodes as 0x46020800. FP branches (`bc1t`, `bc1f`) use an FI-format with a condition flag number and a 16-bit offset.

## Opcode families

- op 0 (SPECIAL): R-format integer instructions; funct decides.
- op 1 (REGIMM): `bltz`, `bgez`, `bltzal`, `bgezal` and the immediate traps; the rt field decides.
- op 2 and 3: `j` and `jal`.
- op 4 to 15: `beq`, `bne`, `blez`, `bgtz`, then `addi`, `addiu`, `slti`, `sltiu`, `andi`, `ori`, `xori`, `lui`.
- op 0x10 and 0x11: coprocessor 0 (`mfc0`, `mtc0`, `eret`) and the FPU.
- op 0x1c (SPECIAL2) and 0x1f (SPECIAL3): newer instructions such as `mul`, `madd`, `clz`, `ext`, `ins` and `seb`.
- op 0x20 to 0x3d: loads and stores.

## Why constants are limited to 16 bits

After the opcode and two register numbers only 16 bits are left in an I-format word, so `addi` and friends cannot hold a 32-bit constant. Large constants are built in two steps: `lui` loads the upper 16 bits and `ori` fills in the lower 16. The `li` and `la` pseudo-instructions do this automatically, using `$at` as a scratch register.

## Decoding by hand

To decode 0x8fa80004, write it in binary and split it at the field boundaries: 100011 11101 01000 0000000000000100. The op field 100011 (0x23) is `lw`, so this is I-format: rs = 11101 = 29 = `$sp`, rt = 01000 = 8 = `$t0` and immediate = 4. The instruction is `lw $t0, 4($sp)`.

## Try it in the simulator

Assemble this program and compare the machine code column of the Text Segment with the comments. Click each row to see its fields in the Instruction Inspector, and use the inspector's decoder playground to decode words or encode lines of your own.

```
        .text
main:   add  $t0, $t1, $t2      # R-format: 0x012a4020
        sll  $t0, $t1, 2        # R-format with a shift amount: 0x00094080
        addi $t0, $zero, 5      # I-format: 0x20080005
        lw   $t1, 4($sp)        # I-format load: 0x8fa90004
        beq  $t0, $zero, done   # I-format branch, offset 1: 0x11000001
        jal  done               # J-format: 0x0c100006
done:   li   $v0, 10            # addiu $v0, $zero, 10: 0x2402000a
        syscall                 # 0x0000000c
```
"##;

/// `reference-notation`: how to read the instruction and pseudo-instruction pages.
pub(super) const REFERENCE_NOTATION: &str = r##"The Reference panel has a page for every real instruction, every pseudo-instruction form, every directive, syscall, register and exception. This page explains how to read them, in particular the compact notation used for the Operation of an instruction.

## The parts of an instruction page

- The **syntax** line shows the operands in order, for example `add $rd, $rs, $rt` or `lw $rt, offset($rs)`.
- The **format** (R, I, J, ...) and the **encoding fields** show how the instruction is stored in 32 bits (see Instruction Formats and Machine Code).
- The **description** explains what the instruction is for in plain words.
- The **operation** states exactly what it does, in the notation described below.
- The **example** is a short, commented piece of code you can copy into the editor.
- The **notes** list exceptions the instruction can raise, the effect of delay slots and common pitfalls.

## Operand names

- `$rd` is the destination register of an R-format instruction, `$rs` and `$rt` are source registers; in I-format instructions `$rt` is usually the destination.
- `imm` is a 16-bit constant, `offset($rs)` a memory operand (the address is `$rs` plus the offset), `sa` a shift amount from 0 to 31, and `label` a branch or jump target.
- `$fd`, `$fs` and `$ft` are floating-point registers; `cc` is a floating-point condition flag number from 0 to 7; `pos` and `size` describe a bit field for `ext` and `ins`.

## Operation notation

- `=` stores a value: `$rd = $rs + $rt`. Statements happen in order: the Reference page puts each one on its own line, and the Instruction Inspector separates them with `;`.
- Register values are signed 32-bit integers unless written `unsigned(...)`, so `<` is a signed comparison and `unsigned($rs) < unsigned($rt)` an unsigned one.
- `+ - * / %` are arithmetic (`/` truncates toward zero, `%` is the remainder); `& | ^ ~` are bitwise AND, OR, XOR and NOT; `<<` and `>>` are shifts. A right shift of a signed value copies the sign bit; `unsigned(x) >> n` shifts in zeros.
- `MEM8[a]`, `MEM16[a]`, `MEM32[a]` and `MEM64[a]` are the 1, 2, 4 or 8 bytes of memory at address `a`.
- `sign_extend(...)` and `zero_extend(...)` widen a smaller value to 32 bits (see Binary, Hexadecimal and Two's Complement).
- `x[7:0]` means bits 7 down to 0 of `x`, and `:` between fields joins them, most significant first. `HI:LO` is the 64-bit value formed by the HI and LO registers.
- `PC` is the address of the instruction itself, so `PC + 4` is the next one; `PC = label` means execution continues at the label.
- `FCC[n]` is floating-point condition flag `n`; `LLbit` is the hidden flag used by `ll` and `sc`; `CP0 $12 (Status)` is a coprocessor-0 register.
- `rotate_right(x, n)` rotates the bits of `x` right by `n` places.

## The operation with real operands

The Instruction Inspector shows the operation of the selected instruction with its actual registers and constants filled in, and the current register values next to it. Branch targets appear as addresses, negative offsets as subtractions, and zero-extended constants in hex:

```
Reference:  lw $rt, offset($rs)          $rt = MEM32[$rs + imm]
Inspector:  lw $t0, -8($fp)              $t0 = MEM32[$fp - 8]

Reference:  beq $rs, $rt, label          if ($rs == $rt) PC = label
Inspector:  beq $t0, $zero, 0x00400020   if ($t0 == $zero) PC = 0x00400020

Reference:  ori $rt, $rs, imm            $rt = $rs | imm
Inspector:  ori $t0, $t0, 255            $t0 = $t0 | 0x00ff
```

In the operation, `imm` stands for the 16-bit constant of the instruction, which is the offset in a memory operand.

## Pseudo-instruction pages

A pseudo-instruction page shows one operand form and the real instructions it becomes. In expansions, `hi(x)` and `lo(x)` are the upper and lower 16 bits of a 32-bit value `x`, and `hiadj(x)` is the upper half adjusted by 0x8000 so that adding the sign-extended lower half gives `x` back. `li $at, imm` stands for the one- or two-instruction expansion of `li`, `$rt+1` is the register after `$rt`, and a branch to `+1` skips the next instruction. Lines starting with `#` say when the following lines are used.

## Syscall, register and exception pages

Syscall pages list the service number to put in `$v0`, the argument registers, the result registers and any special cases. Register pages give the number, the conventional use and whether a function must preserve the register. Exception pages describe what raises each exception cause and how to track down the mistake behind it.
"##;
