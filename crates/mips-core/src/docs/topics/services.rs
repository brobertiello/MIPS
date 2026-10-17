//! Services and conveniences: syscalls, the FPU, macros.

/// `syscalls-and-io`: console I/O and the other syscall services.
pub(super) const SYSCALLS_AND_IO: &str = r##"A program running on a real computer asks the operating system to do things it cannot do itself, such as printing text, reading the keyboard or opening files. In MIPS this request is the `syscall` instruction, and the simulator plays the role of the operating system. The services and their numbers are the same as in MARS.

## How to make a system call

- Put the service number in `$v0`.
- Put the arguments in the registers the service expects, usually `$a0` to `$a3` (or `$f12` for floating-point values).
- Execute `syscall`.
- Read the results, usually from `$v0` (or `$f0` for floating-point values).

```
        li   $v0, 1             # service 1: print_int
        li   $a0, 42            # the value to print
        syscall                 # prints 42
```

Every service is described in the Reference panel under Syscalls. A service number that does not exist stops the program with an error message.

## Printing

- Service 1 prints `$a0` as a signed integer, 36 as an unsigned integer, 34 in hexadecimal (`0x0000002a`) and 35 in binary (32 digits).
- Service 4 prints the zero-terminated string whose address is in `$a0`; declare strings with `.asciiz`.
- Service 11 prints the character in the low byte of `$a0`, for example `li $a0, '\n'` for a newline.
- Services 2 and 3 print the float in `$f12` or the double in `$f12`/`$f13`.

Nothing adds a newline automatically: print one yourself with service 11, or end your strings with `\n`.

## Characters are bytes

As in MARS, every character is one byte, in the Latin-1 character set: the 128 ASCII characters plus 128 more, such as the accented letters é, ü and ñ. `.ascii` and `.asciiz` store one byte for each character of the string, and a character literal such as `'é'` is a number from 0 to 255 (here 233). A character outside Latin-1, such as € or an emoji, in a string or a character literal is an assembly error, because it does not fit in a byte.

- Output: print_string (4), print_char (11) and writes to file descriptors 1 and 2 show each byte as its Latin-1 character, so printing the byte 233 shows é.
- Input: what you type for read_string (8), read_char (12) or a read from file descriptor 0 reaches the program as Latin-1 bytes, one per character; a character outside Latin-1 arrives as `?` (63).

```
# Characters are bytes: prints é twice
        .data
word:   .asciiz "é"             # one byte (233) and the terminating 0
        .text
main:   li   $v0, 4             # print_string
        la   $a0, word
        syscall                 # prints é
        li   $a0, 0xe9          # 233, the Latin-1 code of 'é'
        li   $v0, 11            # print_char
        syscall                 # prints é
        li   $v0, 10
        syscall
```

In the Memory panel the string is the single byte 0xe9 followed by 0x00.

## Reading input

- Service 5 reads an integer into `$v0`, service 6 a float into `$f0`, and service 7 a double into `$f0`/`$f1`.
- Service 8 reads a line of text into the buffer at `$a0` with size `$a1` (it stores at most size - 1 characters including the newline, then a zero byte).
- Service 12 reads a single character into `$v0`.

When the program reaches an input syscall it waits, and the status bar says Waiting for input. Type into the input line of the **Console** panel and press Enter; for service 12 a single key press is enough. The text you type is echoed in the console so the transcript stays readable (Echo console input in the Settings window turns this off). Input you type before the program asks for it is kept and used by the next read. While the program waits for a number, the Console checks what you type and explains the problem instead of sending something that is not a number; a line typed ahead that is not a valid integer stops the program with "invalid integer input" when service 5 reads it.

## A complete interactive program

```
# Read two integers and print their sum
        .data
ask1:   .asciiz "First number: "
ask2:   .asciiz "Second number: "
says:   .asciiz "The sum is "
        .text
main:   li   $v0, 4             # print_string
        la   $a0, ask1
        syscall
        li   $v0, 5             # read_int -> $v0
        syscall
        move $s0, $v0           # keep it: the next syscall overwrites $v0
        li   $v0, 4
        la   $a0, ask2
        syscall
        li   $v0, 5
        syscall
        move $s1, $v0
        li   $v0, 4
        la   $a0, says
        syscall
        add  $a0, $s0, $s1
        li   $v0, 1             # print_int
        syscall
        li   $v0, 11            # print_char
        li   $a0, '\n'
        syscall
        li   $v0, 10            # exit
        syscall
```

Notice the `move $s0, $v0` right after each read: `$v0` is needed again for the next service number, so the result has to be moved somewhere safe first.

## Ending the program

Service 10 (exit) ends the program normally. Service 17 (exit2) ends it with the exit code in `$a0`, which the simulator reports when the program finishes; by convention 0 means success.

## Memory, time and random numbers

- Service 9 (sbrk) allocates `$a0` bytes on the heap and returns the address in `$v0` (see The Memory Map).
- Service 30 returns the current time in milliseconds (low word in `$a0`, high word in `$a1`), and service 32 pauses for `$a0` milliseconds, which is handy for animations.
- Services 40 to 44 provide random numbers. Each generator is identified by a number in `$a0`; service 40 seeds it with `$a1`, 41 returns a random integer in `$a0`, 42 an integer from 0 to `$a1` - 1, and 43 and 44 a float or double from 0 up to 1 in `$f0`.

```
# Roll a die: print a random number from 1 to 6
        li   $v0, 42            # random_int_range
        li   $a0, 0             # generator 0
        li   $a1, 6             # upper bound (exclusive)
        syscall                 # $a0 = 0..5
        addi $a0, $a0, 1        # 1..6
        li   $v0, 1
        syscall
```

Seeding a generator with a fixed value (service 40) makes the sequence repeatable, which helps when you are debugging; a seed can also be set in Settings.

## Dialog windows

Services 50 to 59 use dialog windows instead of the console: 50 asks a yes/no/cancel question, 51 to 54 ask for an integer, float, double or string, and 55 to 59 show a message, optionally followed by a value. The input dialogs return a status in `$a1` (0 means OK) which you should check before using the value.

```
        .data
question: .asciiz "How old are you?"
        .text
main:   li   $v0, 51            # InputDialogInt
        la   $a0, question
        syscall                 # $a0 = value, $a1 = status
        bnez $a1, no_answer     # cancelled, empty or not a number
        li   $v0, 56            # MessageDialogInt: message + integer
        move $a1, $a0
        la   $a0, question
        syscall
no_answer:
        li   $v0, 10
        syscall
```

## Files

Services 13 to 16 open, read, write and close files. Open takes the file name in `$a0` and flags in `$a1` (0 to read, 1 to write and create, 9 to append) and returns a file descriptor in `$v0`, or -1 on failure. Relative file names are resolved against the folder of your saved source file; for a program that has not been saved yet (for example one opened from **File > Examples**, or an example pasted into a new editor), against the simulator's working directory, the folder it was started from. mips-cli resolves them against the current directory. File access can be disabled in Settings.

```
# Write a line to out.txt
        .data
fname:  .asciiz "out.txt"
line:   .asciiz "Written by MIPS\n"
        .text
main:   li   $v0, 13            # open
        la   $a0, fname
        li   $a1, 1             # 1 = write (create or truncate)
        syscall
        move $s0, $v0           # the file descriptor, or -1
        bltz $s0, failed        # always check for errors
        li   $v0, 15            # write
        move $a0, $s0
        la   $a1, line
        li   $a2, 16            # number of bytes to write
        syscall
        li   $v0, 16            # close
        move $a0, $s0
        syscall
failed: li   $v0, 10
        syscall
```

Reading works the same way with flags 0 and service 14, which returns the number of bytes read (0 at the end of the file). File descriptors 0, 1 and 2 are the console: reading descriptor 0 reads console input, and writing descriptors 1 or 2 prints to the console.

## Things to remember

- Syscalls change `$v0` and sometimes `$a0`, `$a1` or `$f0`: do not keep values you need in those registers across a syscall.
- Strings for service 4 need the zero terminator that `.asciiz` adds.
- Syscall errors always stop the program; they are not exceptions an exception handler can catch.
"##;

/// `floating-point`: the FPU, single and double precision.
pub(super) const FLOATING_POINT: &str = r##"Integers cannot represent fractions such as 3.75 or very large values such as 6.02e23. For those, MIPS has a floating-point unit (FPU), called coprocessor 1, with its own registers and instructions. It follows the IEEE-754 standard used by practically every computer.

## The FPU registers

The FPU has 32 registers, `$f0` to `$f31`, each 32 bits, shown on the Floating point tab of the Registers panel.

- A **single-precision** value (a float, about 7 significant digits) fits in one register.
- A **double-precision** value (a double, about 16 significant digits) needs 64 bits and occupies an even/odd pair, for example `$f2` and `$f3`. Double instructions always name the even register.
- By convention `$f0` (and `$f0`/`$f1` for doubles) holds function results, `$f12` and `$f14` hold arguments, `$f4`-`$f11` and `$f16`-`$f19` are temporaries, and `$f20`-`$f31` must be preserved by functions.
- Eight condition flags (0 to 7) hold the results of comparisons.

## How a float is stored

A single-precision number has 1 sign bit, an 8-bit exponent stored with a bias of 127, and a 23-bit fraction; the value is (-1) to the power sign, times 1.fraction in binary, times 2 to the power (exponent - 127). For example 1.5 is 1.1 in binary times 2 to the power 0, so the sign is 0, the exponent field is 127 (0111 1111) and the fraction is 100...0, giving the word 0x3fc00000. Doubles use an 11-bit exponent with a bias of 1023 and a 52-bit fraction. Special patterns represent zero, plus and minus Infinity, and NaN ("not a number", for example the result of 0/0). The Number converter mode of the Instruction Inspector takes a real number such as 0.1 and shows its sign, exponent and fraction bits, and the value that is really stored (0.1 is not stored exactly).

## Getting values into the FPU

- Load a constant from memory with `l.s` (or `lwc1`) for floats and `l.d` (or `ldc1`) for doubles: `l.s $f0, pi` where `pi: .float 3.14159`.
- Load a constant directly with the pseudo-instructions `li.s $f0, 2.5` and `li.d $f2, 2.5`.
- Read one from the user with service 6 (float into `$f0`) or 7 (double into `$f0`/`$f1`).
- Store results with `s.s`/`swc1` and `s.d`/`sdc1`.
- A double in memory needs an address that is a multiple of 8 (`.double` aligns its values automatically); otherwise `ldc1`/`sdc1` raise an address error. The initial `$sp`, 0x7fffeffc, is only a multiple of 4, so save a double on the stack as two words, one `swc1` per register of the pair (for example `swc1 $f20, 0($sp)` and `swc1 $f21, 4($sp)`), rather than with `sdc1`.

## Arithmetic

Each operation exists in a `.s` (single) and a `.d` (double) version: `add.s`, `sub.s`, `mul.s`, `div.s`, `sqrt.s`, `abs.s`, `neg.s` and `mov.s`, and the same with `.d`. Operands of an instruction must have the same precision. There are no immediate forms, so constants must first be loaded into a register. No exceptions are raised: dividing by zero gives Infinity, and invalid operations give NaN.

## Moving between integer and FP registers

`mtc1 $t0, $f0` copies the 32 bits of `$t0` into `$f0` and `mfc1 $t0, $f0` copies them back; neither converts anything. To convert between integers and floats, move the bits and then use a conversion instruction:

```
# float f = (float) i;            ($t0 = i)
        mtc1    $t0, $f0           # integer bits into the FPU
        cvt.s.w $f0, $f0           # convert word (integer) to single
# int i = (int) f;               ($f2 = f)
        cvt.w.s $f4, $f2           # convert single to word (rounds toward zero)
        mfc1    $t1, $f4           # integer back into a general register
```

`cvt.d.s` and `cvt.s.d` convert between single and double. For a particular rounding when converting to an integer use `round.w.s` (to nearest), `trunc.w.s` (toward zero), `ceil.w.s` (up) or `floor.w.s` (down).

## Comparing and branching

FP comparisons set a condition flag instead of a register: `c.eq.s`, `c.lt.s` and `c.le.s` (and the `.d` versions) set flag 0 to true or false, and `bc1t label` or `bc1f label` branch on it. There is no "greater than" comparison; swap the operands instead.

```
        li.s   $f0, 2.5
        li.s   $f1, 3.0
        c.lt.s $f0, $f1             # flag 0 = (2.5 < 3.0), true
        bc1t   less                 # taken
        # ... code for f0 >= f1 ...
less:
```

A flag number can be given explicitly to keep several results, as in `c.lt.s 2, $f0, $f1` with `bc1t 2, label`. A comparison involving NaN is always false.

## Printing

Service 2 prints the float in `$f12` and service 3 the double in `$f12`/`$f13`, so move the result there first (`mov.s $f12, $f0`). Numbers are printed like Java does: `1.0`, `0.1`, `123.456`, and in exponent form such as `1.0E10` when very large or small.

## A complete program

```
# Area of a circle: read the radius and print pi * r * r
        .data
pi:     .double 3.141592653589793
prompt: .asciiz "Radius: "
answer: .asciiz "Area = "
        .text
main:   li   $v0, 4
        la   $a0, prompt
        syscall
        li   $v0, 7             # read_double -> $f0/$f1
        syscall
        l.d  $f2, pi            # $f2/$f3 = pi
        mul.d $f4, $f0, $f0     # r * r
        mul.d $f12, $f4, $f2    # pi * r * r, in $f12 for printing
        li   $v0, 4
        la   $a0, answer
        syscall
        li   $v0, 3             # print_double($f12)
        syscall
        li   $v0, 10
        syscall
```

Step through it and watch the Floating point tab: the double registers are shown as pairs, with each register's raw bits next to its value.

## Rounding surprises

Most decimal fractions cannot be stored exactly in binary, so floating-point results are often very slightly off: 0.1 + 0.2 is not exactly 0.3. Never test floats for exact equality after a calculation; instead check whether the difference is smaller than a tolerance:

```
# if (abs(a - b) < 0.0001) ...      ($f0 = a, $f2 = b)
        sub.s  $f4, $f0, $f2
        abs.s  $f4, $f4
        li.s   $f6, 0.0001
        c.lt.s $f4, $f6
        bc1t   close_enough
```

Single precision also runs out of digits quickly: integers above 16777216 (2 to the power 24) cannot all be represented as floats. Use doubles when precision matters.
"##;

/// `macros-and-eqv`: .eqv constants, macros and .include.
pub(super) const MACROS_AND_EQV: &str = r##"As programs grow, the same few lines appear again and again: printing a string, exiting, saving registers. The assembler offers three features to avoid repetition: `.eqv` gives names to constants, `.macro` defines your own instructions, and `.include` reuses code from another file. All three work at assembly time, before the program runs.

## Named constants with .eqv

`.eqv NAME text` tells the assembler to replace every later occurrence of NAME with the text. Use it to give meaning to magic numbers:

```
        .eqv SYS_PRINT_INT 1
        .eqv SYS_EXIT      10
        .eqv SIZE          20

        .data
array:  .space SIZE             # replaced by: .space 20
        .text
main:   li   $v0, SYS_PRINT_INT
        li   $a0, SIZE
        syscall                 # prints 20
        li   $v0, SYS_EXIT
        syscall
```

The replacement is purely textual, much like `#define` in C, and happens before the line is assembled. A name can be defined only once. Use names that cannot be mistaken for anything else; capital letters are customary.

## Defining a macro

A macro is a named group of lines with optional parameters. Wherever you use its name, the assembler inserts the lines, replacing each parameter (a name starting with `%`) by the argument you gave:

```
        .macro print_str(%label)
        li   $v0, 4
        la   $a0, %label
        syscall
        .end_macro
```

After this definition, `print_str(msg)` in your program is assembled as the three lines with `%label` replaced by `msg`. Parameters can be written with or without parentheses, both in the definition and in the use: `.macro add3 %d, %a, %b` and `add3 $t0, $t1, $t2` work too. A macro without parameters is used by its name alone. Macros must be defined before they are used.

## A complete example

```
        .eqv  SYS_PRINT_INT    1
        .eqv  SYS_PRINT_STRING 4
        .eqv  SYS_EXIT         10

        .macro print_str(%label)
        li   $v0, SYS_PRINT_STRING
        la   $a0, %label
        syscall
        .end_macro

        .macro print_int(%reg)
        li   $v0, SYS_PRINT_INT
        move $a0, %reg
        syscall
        .end_macro

        .macro done
        li   $v0, SYS_EXIT
        syscall
        .end_macro

        # Count %reg from 0 up to %limit. The label inside is renamed in
        # every expansion, so the macro can be used more than once.
        .macro count_to(%reg, %limit)
        li   %reg, 0
again:  addi %reg, %reg, 1
        blt  %reg, %limit, again
        .end_macro

        .data
msg:    .asciiz "Counted to "
        .text
main:   count_to($t0, 5)
        print_str(msg)
        print_int($t0)
        count_to($t1, 3)        # a second expansion gets its own label
        done
```

Assemble it and look at the Text Segment: each use of a macro has been replaced by its lines, with parameters substituted, and each of those instructions carries the line number of the macro call it came from. The label `again` became a different label in each expansion (here `again_M0` and `again_M3`: the number counts every macro expansion in the program, including the `print_str` and `print_int` uses in between), so the two loops do not get mixed up. If an error occurs inside a macro, the message says which macro expansion it came from.

## Macros calling macros, and overloading

A macro body can use other macros that are already defined (up to 32 levels deep). Several macros may share a name if they have different numbers of parameters, and the assembler picks the one that matches:

```
        .macro print(%reg)          # print an integer register
        li   $v0, 1
        move $a0, %reg
        syscall
        .end_macro

        .macro print(%reg, %char)   # print an integer and then a character
        print(%reg)
        li   $v0, 11
        li   $a0, %char
        syscall
        .end_macro
```

## Macros or functions?

- A macro is copied into the program at every use, so it costs no call or return but makes the program bigger. It is best for short, frequently used sequences such as printing or exiting.
- A function exists once in memory and is called with `jal`. It needs the calling conventions (arguments in `$a` registers, saving `$ra`), but it can be recursive and keeps the program small.
- Macros silently change the registers they use (`$v0` and `$a0` in the examples above). Document which registers each macro overwrites.

## Including other files

`.include "file.asm"` inserts the whole contents of another source file at that point, as if you had typed it there. A common pattern is a file of macros and constants shared by all your programs:

```
# macros.asm - shared definitions
        .eqv  SYS_EXIT 10
        .macro done
        li   $v0, SYS_EXIT
        syscall
        .end_macro
```

```
# program.asm
        .include "macros.asm"
        .text
main:
        # ... the program ...
        done
```

The file name is relative to the folder of the file containing the `.include`, so save your program before assembling it. Errors in an included file are reported with that file's name and line number.
"##;
