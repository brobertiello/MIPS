//! First steps: using the simulator, program structure, registers, memory.

/// `getting-started`: how to use this simulator.
pub(super) const GETTING_STARTED: &str = r##"This simulator lets you write MIPS assembly programs, turn them into machine code and run them one instruction at a time while you watch the registers and memory change. It follows the conventions of MARS, the simulator used by most courses, so programs from your textbook and lecture notes work unchanged.

## Your first program

When the simulator starts, the Write stage shows a small program in the **Editor**. Replace it with this one, or open **File > Examples > Basics > Hello, World**:

```
# hello.asm - print a greeting and exit
        .data
msg:    .asciiz "Hello, MIPS!\n"

        .text
main:   li   $v0, 4          # service 4 = print_string
        la   $a0, msg        # $a0 = address of the string
        syscall              # print it
        li   $v0, 10         # service 10 = exit
        syscall
```

Everything after a `#` is a comment. `.data` and `.text` say where things go in memory, `msg:` and `main:` are labels (names for addresses), and each remaining line is one instruction. The Anatomy of a MIPS Program topic explains all of this in detail.

## The basic cycle: edit, assemble, run

- **Assemble (F3)** translates your source into machine code and shows the result in the Assemble stage. If there are mistakes, the Report tab lists them, the **Messages** tab keeps them, and the editor marks their lines; click a message to jump to its line, fix it and press F3 again. While you type, the editor already checks the source and lists what it finds in the Problems tab.
- **Run (F5)** runs the program until it ends, reaches a breakpoint or waits for input, and shows the Run stage. Output appears in the **Console** tab. Press F5 again to continue after a breakpoint; once the program has finished, F5 runs it again from the start (the button then reads Run again).
- **Pause (F6)** stops a running program so you can look at its state. It is also how you escape from an infinite loop.
- **Step (F7)** executes exactly one instruction. This is the heart of learning with a simulator: predict what the next instruction will do, press F7, and check that the registers changed the way you expected.
- **Step over (F10)** works like Step, except on a function call (`jal`, `jalr`, `bal`): it runs the whole call and stops at the instruction after it. **Step out (F11)** runs until the current function returns and stops in its caller. Both stop early at a breakpoint.
- **Back (F8)** steps back: it undoes the last instruction, restoring registers, memory and console output. You can step back many times, even after the program has finished, to find the moment something went wrong. The history bar under the Run stage shows every recorded step; drag its knob to rewind to any of them.
- **Reset (F12)** puts the program back at its first instruction with fresh registers and memory, ready to run again.

If you edit the source and then press Run or Step, the simulator assembles it again first (turn off **Settings > Assembler > Assemble automatically before Run / Step** to prevent this). When the loaded program is older than the text in the editor, the status bar says so, and the Assemble stage shows which lines changed since the build.

## Breakpoints

A breakpoint makes Run stop just before a chosen instruction executes. Press **F9** (Toggle breakpoint) to set or clear one on the current line, or click the gutter next to a line number in the Editor, the Listing or the Code view. A dot marks each breakpoint. Then press F5: the program runs at full speed and pauses when it reaches the breakpoint, and the Code view shows where it stopped, with a banner that says why and how many times that breakpoint was hit. **Run > Run to cursor** runs up to the line with the editor's text cursor, **Run > Breakpoints…** lists every breakpoint with its address, label, source line and hit count (go to one, turn it off without removing it, or remove it from there), and **Run > Clear all breakpoints** removes them all (a card at the bottom right offers Undo).

## The three stages

The window is a workbench with three stages, picked with the tabs at the top left or with Ctrl+1, Ctrl+2 and Ctrl+3: **Write** your program, **Assemble** it, **Run** it. Assembling shows the Assemble stage and running or stepping shows the Run stage by themselves, so most of the time you only press F3, F5 and F7. Each stage has a main view and docks of tabs around it. Drag a tab to move it, to split a dock or to undock it into a window of its own; **View > Reset layout** restores the original arrangement, and **View > Go to panel** brings any tab to the front, in its stage.

The menus are in one panel that opens from the MIPS/LAB logo at the top left, with the columns File, Edit, Run, View and Help. Items that cannot be used right now are greyed, and hovering over one says why.

**Write** (stage 1):

- **Editor**: your source code with syntax colouring, line numbers, breakpoint dots and error markers (hover over them to read the message, with a fix you can apply when the assembler suggests one). Hover over an instruction name to see what it does. Ctrl+F finds (regular expressions too), Ctrl+H replaces, Ctrl+G jumps to a line and Ctrl+/ turns the selected lines into comments or back. A tab shows each `.include`d file, read-only.
- **Reference**: the reference card of the instruction, register or directive at the text cursor (F1), with an Insert template button, and a search over this documentation.
- **Outline**: the program's sections and labels; click one to jump to it.
- **Problems**: the errors and warnings found while you type, with quick fixes.
- **Examples**: the example programs, by topic.

**Assemble** (stage 2):

- **Listing**: the assembled program, one row per machine instruction, showing the address, the machine code in hex, the basic (real) instruction, the line number and the source line it came from. A pseudo-instruction that became several real instructions shows each of them. The `.data` view lists the data the same way. Click a row to see its encoding.
- **Report**: what the assembly produced: errors and warnings, counts of instructions, data bytes and labels, and the instruction mix.
- **Labels & Variables**: every label in the program with its address and segment. For a variable in a data segment it also shows how it was declared (`.word`, `.byte`, `.float`, `.double`, `.asciiz`, `.space`, ...) and its value, written the way it was declared: whole numbers, floating-point numbers, characters or text.
- **Memory layout**: where the code, the data, the heap and the stack sit in memory.
- **Encoding**: the bit fields of the instruction or data word selected in the Listing.

**Run** (stage 3):

- **Code**: the program's source as it runs. The line about to execute is highlighted, every line that has run shows what it did the last time (`$sp = 7fffeff4`, `taken`, `returned $v0 = 1`), and the next line says what it is about to do. A crumb above it shows the calls in progress (`main > fact ×3`), and a banner explains unusual stops such as an exception or the end of the step-back history.
- **Registers**: the 32 general-purpose registers plus PC, HI and LO; the **FPU** tab has the 32 floating-point registers and the condition flags, and the **CP0** tab the exception registers BadVAddr, Status, Cause and EPC with their bit fields decoded. Values changed by the last step are outlined. A format selector shows values in hex, decimal and other forms; hover over a register to see its conventional use; double-click a value to change it while the program is paused (Back undoes the change).
- **Memory**: a view of memory with 16 bytes per row and an ASCII column, shown as Words or Bytes. The chips go to each region (.data, heap, stack and the others), and you can type an address, a label or a register to go to. Recently written bytes are highlighted and the addresses in $sp, $fp and $gp are marked.
- **Stack**: the words from `$sp` upward grouped into one frame per call in progress, with the saved registers named, which makes stack frames easy to read.
- **Variables**: every variable of the program with its current value, written the way it was declared. The values follow the program as it runs, so this is the easiest place to watch your variables change.
- **Machine**: the data path of the instruction about to execute (PC, instruction memory, registers, ALU and data memory), lit up by the parts it uses.
- **Pipeline**: how the instructions that just ran would flow through a classic five-stage pipeline, with stalls, forwarding and hazards explained. See the Five-Stage Pipeline topic.
- **Devices**: the **Bitmap Display**, a grid of coloured pixels drawn from memory for graphics programs, and the **Keyboard & Display**, a simulated terminal that programs talk to through memory-mapped I/O addresses instead of syscalls (see the Memory-Mapped I/O topic). Each is also a tab of its own in **View > Go to panel**.
- **Inspector**: everything about one instruction. It shows the 32 bits split into fields (op, rs, rt, rd, shamt, funct, immediate, ...) with the meaning of each, the instruction format, what the instruction does written with its actual registers, the current values of its operands, the target of a branch and whether it would be taken now, and the memory address a load or store would use. Its decoder playground turns a hex word you type into an instruction, or one line of assembly into machine code, and its Number converter mode shows a number you type (decimal, hexadecimal, binary, characters or a real number) as a 32-bit word in hexadecimal, binary, signed and unsigned decimal, as bytes in memory and as characters, with its IEEE-754 single- and double-precision encodings field by field.
- **Console**: everything your program prints. When the program reads input (read_int, read_string and similar services), type into the input line at the bottom and press Enter. The Clear and Copy buttons empty the console or copy its text, Save… writes it to a file, and Load input… queues the lines of a text file as input, one line for each read, as if you had typed them. A program that prints a lot keeps only its last 4 MiB of output on screen; a note says how much earlier text is not shown.
- **Messages**: assembler errors and warnings, plus run-time messages such as exceptions and the exit status of the program. Click a message to jump to the source line it refers to.

In a narrow window the Run stage merges its docks into one, and the Console becomes a drawer at the bottom of the Code view that opens when you click it or when the program waits for input.

## The header and the status bar

The header at the top holds the buttons of the current stage. In the Run stage they are Back, Step, Over, Out, Reset and Run (Continue when the program is paused, Run again when it has finished), followed by the Speed button and the number of breakpoints. At **Max** the program runs as fast as possible; choose a slow speed such as 2 or 5 instr/s (instructions per second) to watch a program run, with every tab updating after each instruction.

The status bar at the bottom says in capitals what the program is doing (editing, assembled, ready, running, paused, at a breakpoint, waiting for input, finished or stopped by an error), with the PC, the step count and what the keys would do next. Notable events also appear for a few seconds as cards at the bottom right, some with a button such as Undo or Open Messages. For more numbers, **View > Statistics…** shows how many instructions have run and of which kinds (arithmetic and logic, loads, stores, branches, jumps, syscalls, floating point), with percentages and the cycles per instruction of the pipeline model, which is a quick way to compare two versions of a program.

## Files and examples

- **File > New** (Ctrl+N), **File > Open…** (Ctrl+O), **File > Save** (Ctrl+S) and **File > Save As…** (Ctrl+Shift+S) work as usual, and **File > Open Recent** lists the files you used last. Source files normally end in .asm (.s and .mips are accepted too). The simulator also remembers your text between sessions, so closing the window does not lose unsaved work.
- **File > Examples** has ready-made programs grouped by category (Basics, Arrays and strings, Functions and more). Each starts with a comment that explains what it teaches and what to watch while it runs.
- **File > Export** previews and then saves the machine code (as hex words, as binary text or as raw bytes), a dump of the data (the data segments, the heap and the stack in use), or a listing with addresses, machine code and source side by side. **File > Export > Memory range…** saves any part of memory (give the start and end as addresses, labels or registers such as `$sp`), and **File > Export > Registers…** saves the value of every register. These exports show the current contents, so you can save the state of a program in the middle of a run.

## Settings

**View > Settings…** (or the gear button in the header) opens the Settings window, with the pages Machine, Program arguments, Assembler, Editor and Display, and **View > Theme** switches between the Light, Dark and Phosphor colour themes. Settings control how programs run and look: whether branch delay slots are simulated, whether execution starts at the label `main`, whether a program may modify its own code, how many steps can be undone, whether syscalls may read and write files, whether pseudo-instructions are allowed (turn them off to practise with real instructions only), the editor font and tab width, the colour theme, and whether registers are shown by name (`$t0`) or by number (`$8`).

## Program arguments

A program can receive arguments when it starts, like the command-line arguments of a C program's `main(int argc, char *argv[])`. Type them on the Program arguments page of the Settings window (**Run > Program arguments…**), separated by spaces; put quotes around an argument that contains spaces, as in `"New York" 42`. When the program starts (after F3 or F12), `$a0` holds the number of arguments (argc) and `$a1` the address of an array of pointers to the argument strings (argv), followed by a zero word. The strings and the array are stored at the top of the stack, and `$sp` starts below them, so the program's own stack does not overwrite them. With no arguments, `$a0` and `$a1` start as 0. From the command line, write the arguments after `--`: `mips-cli run program.asm -- one two`. The Debugging Tips topic has a program that prints its arguments.

## A suggested first session

- Open **File > Examples > Basics > Hello, World** and press F3. In the Listing of the Assemble stage, notice that `li` and `la` became real instructions: `li $v0, 4` is `addiu $v0, $zero, 4`, and `la` became a `lui`/`ori` pair that uses the register `$at`.
- Press F7 a few times. Watch `$v0` and `$a0` change in the Registers tab of the Run stage, and the greeting appear in the Console after the first `syscall`.
- Press F8 twice to step back, then F5 to run to the end. The status bar and the Messages tab report "Program finished normally (exit code 0)."
- Put a breakpoint on the second `syscall` with F9, press F12 to reset and F5 to run: execution stops at the breakpoint.
- Open **Help > Reference** and look up `syscall` to see the other services a program can use, then read the Anatomy of a MIPS Program topic.
"##;

/// `program-structure`: the parts of an assembly program.
pub(super) const PROGRAM_STRUCTURE: &str = r##"An assembly program is a plain text file. Each line holds at most one statement: an instruction for the processor, or a directive that tells the assembler what to do. This page explains the parts of a program and how the simulator decides where it starts and ends.

## A complete example

```
# sum.asm - add two numbers stored in memory and print the result
        .data                   # ---- data segment: variables ----
x:      .word 15                # a 32-bit variable with initial value 15
y:      .word 27
result: .word 0
msg:    .asciiz "x + y = "

        .text                   # ---- text segment: instructions ----
        .globl main
main:
        lw   $t0, x             # load x from memory into a register
        lw   $t1, y             # load y
        add  $t2, $t0, $t1      # compute in registers
        sw   $t2, result        # store the sum back to memory

        li   $v0, 4             # print the message
        la   $a0, msg
        syscall
        li   $v0, 1             # print the integer in $a0
        move $a0, $t2
        syscall

        li   $v0, 10            # exit
        syscall
```

Assemble it (F3) and run it (F5): the Console shows `x + y = 42`. Then look at the Memory panel at address 0x10010000 to find x, y and result, and at the Labels & Variables panel to see the address of every label and the current values of x, y, result and msg.

## The parts of a line

A line has up to four parts, all optional: `label: mnemonic operands # comment`.

- **Labels** end with a colon and give a name to the address of whatever follows: a variable, an array, or an instruction you want to branch to. A label may stand alone on a line, and then names the next item. Label names are case-sensitive, contain letters, digits, `_`, `.` and `$`, and may not start with a digit. A label cannot be a register name (`$t0:`) or a directive (`.data:`), and each label may be defined only once. As in MARS, a label may have the same name as an instruction (`b:` or `div:` is accepted, because the `:` makes it a label), but a name that is not also an instruction is easier to read.
- **Mnemonics** name an instruction (`add`, `lw`, `beq`) or, when they start with a dot, a directive (`.word`, `.text`). Mnemonics and directives are not case-sensitive: `ADD` works like `add`.
- **Operands** follow the mnemonic, separated by commas: registers such as `$t0` (the `$` is required), numbers, labels, and memory operands such as `4($sp)`.
- **Comments** start with `#` and run to the end of the line. Comment generously: assembly code is hard to read later without them.

## Segments: .data and .text

Programs keep instructions and data in separate areas of memory called segments. `.data` switches to the data segment, which starts at address 0x10010000; everything declared there with directives such as `.word`, `.asciiz` and `.space` becomes initial memory contents. `.text` switches to the text segment at 0x00400000, where the instructions go. You can switch back and forth as often as you like; each segment continues where it left off.

Instructions are not allowed in a data segment, and data directives other than `.word` are not allowed in a text segment. Forgetting the `.text` after your variables is a very common first error, and the assembler reports it.

## Directives you will use first

- `.word 1, 2, 3` stores 32-bit integers; `.half` and `.byte` store 16-bit and 8-bit values.
- `.asciiz "text"` stores a string followed by a zero byte, the format print_string expects; `.ascii` stores it without the zero.
- `.space 40` reserves 40 bytes of zeros, for example for a buffer or an array filled at run time.
- `.align 2` moves to the next multiple of 4 bytes (needed before `.space` that will hold words).
- `.globl main` marks `main` as global; it is customary but has no effect in a single-file program.

The Reference panel lists every directive with examples.

## Numbers, characters and strings

- Integers can be decimal (`42`, `-7`), hexadecimal (`0x2a`) or binary (`0b101010`).
- Character literals such as `'A'`, `'\n'` and `'0'` stand for their ASCII codes: `li $t0, 'A'` puts 65 into `$t0`.
- Strings use double quotes and understand the escapes `\n`, `\t`, `\0`, `\\` and `\"`. Each character takes one byte: besides ASCII, the accented letters of the Latin-1 character set (such as `'é'`, 233) are allowed, but a character outside it, such as an emoji, is an error (see System Calls and Console I/O).
- Floating-point numbers such as `3.14` or `-2.5e-3` are used with `.float`, `.double`, `li.s` and `li.d`.
- Constant expressions are evaluated by the assembler: `.word 4*10`, `.space SIZE*4` with an `.eqv` constant, or `lw $t0, array+8` for the third word of an array.
- A label stands for an address. Use it with `la`, with loads and stores, as a branch or jump target, or in `.word`. Where an instruction expects a plain number, as in `li` or `addi`, a label is an error ("'len' is a label (an address): use la to load its address, or lw to load the word stored there"), but the distance between two labels, such as `end - start`, is a number and is allowed.

## Where execution starts and how it ends

If the program has a label called `main` in the text segment, execution starts there (this can be changed in Settings); otherwise it starts at the first instruction, address 0x00400000. Execution then proceeds one instruction after another, except where branches and jumps change the order.

A program should end with the exit service: `li $v0, 10` followed by `syscall`, or service 17 to return an exit code. If execution runs past the last instruction, the simulator stops with "Program finished: execution ran past the last instruction" in the Messages panel, and the status bar shows Finished (end of program). That is harmless here, but on a real computer the processor would carry on executing whatever bytes come next, so always exit explicitly.

## Registers and memory

MIPS is a load/store architecture: arithmetic instructions only work on registers. To compute with a variable, load it into a register (`lw`), compute, and store the result back (`sw`), exactly as the example above does. The processor has 32 general-purpose registers; the Registers and Calling Conventions topic explains which ones to use for what.

## Real instructions and pseudo-instructions

Some of the instructions in the example, such as `li`, `la`, `move` and `lw $t0, x`, are pseudo-instructions: convenient forms the assembler translates into one or more real instructions. The Listing of the Assemble stage shows the real instructions next to the source line they came from. See the Pseudo-instructions topic for the details.

## Common first mistakes

- Missing `.text` before the instructions, so they land in the data segment.
- No exit syscall at the end, so the program runs into whatever follows.
- Using `.ascii` instead of `.asciiz` for a string printed with service 4, so the output continues into the next variable.
- Writing a register without the `$`, such as `add t0, t1, t2`.
- Using the same label twice, or naming a label after a register (`$t0:`).
- Writing `li $t0, msg` to get the address of a variable: `li` takes a number, so use `la $t0, msg` for the address (or `lw $t0, msg` for the word stored there).
"##;

/// `registers-and-conventions`: the register file and the software conventions.
pub(super) const REGISTERS_AND_CONVENTIONS: &str = r##"A MIPS processor has 32 general-purpose registers, each holding 32 bits, plus a few special registers. Registers are the only place where arithmetic happens, so choosing and tracking registers is a large part of writing assembly. The hardware treats almost all registers the same; the names describe a software convention that every function agrees to follow, so that code written by different people works together.

## The general-purpose registers

Every register has a number from `$0` to `$31` and a conventional name. Both forms work in your code (`$8` and `$t0` are the same register), and Settings chooses which form the panels show.

- `$zero` ($0) always reads as 0; writing to it has no effect. It is used constantly: `move` is `addu $rd, $zero, $rs`, and `beq $t0, $zero, label` tests for zero.
- `$at` ($1) is the assembler temporary. Pseudo-instructions use it behind your back, so never keep a value of your own in it.
- `$v0`-`$v1` ($2-$3) hold the values a function returns. `$v0` also selects the service for `syscall` and receives the result of input services.
- `$a0`-`$a3` ($4-$7) hold the first four arguments of a function or of a syscall.
- `$t0`-`$t9` ($8-$15, $24-$25) are temporaries for short-lived values. A function you call may change them.
- `$s0`-`$s7` ($16-$23) are saved registers for values that must survive function calls. A function that uses one must restore its old value before returning.
- `$k0`-`$k1` ($26-$27) are reserved for the exception handler, which may change them at any moment.
- `$gp` ($28) is the global pointer, initialised to 0x10008000 so global variables nearby can be reached with one instruction.
- `$sp` ($29) is the stack pointer, the address of the top of the stack; it starts at 0x7fffeffc.
- `$fp` ($30) is the frame pointer (also written `$s8`), optionally used to address local variables.
- `$ra` ($31) holds the return address written by `jal`; `jr $ra` returns to the caller.

## Special registers

- **PC**, the program counter, holds the address of the next instruction. You cannot name it in instructions; branches and jumps change it.
- **HI** and **LO** receive the results of multiplication and division: `mult` leaves the 64-bit product in HI:LO, and `div` leaves the quotient in LO and the remainder in HI. Read them with `mfhi` and `mflo`.
- The floating-point unit has its own 32 registers, `$f0`-`$f31`, and eight condition flags (see Floating-Point Arithmetic).
- Coprocessor 0 has the registers used for exceptions: BadVAddr, Status, Cause and EPC (see Exceptions and Interrupts).

## Caller-saved and callee-saved registers

When one function calls another, both use the same registers, so they need an agreement about who may change what. The MIPS convention splits the registers into two groups.

- **Callee-saved (preserved)**: `$s0`-`$s7`, `$sp`, `$fp` and `$gp`. A function may use them only if it saves their old values first (usually on the stack) and restores them before it returns. The caller can therefore rely on them keeping their values across a `jal`.
- **Caller-saved (not preserved)**: `$t0`-`$t9`, `$a0`-`$a3`, `$v0`-`$v1` and `$ra`. A called function may change them freely. If the caller still needs one of these values after the call, the caller must save it before the `jal` and reload it afterwards.

In practice: keep values you need across calls in `$s` registers, use `$t` registers for quick calculations between calls, and remember that every `jal` overwrites `$ra`.

## Who saves what

| Registers | Kept across calls? | Who saves them |
| --- | --- | --- |
| `$s0`-`$s7`, `$sp`, `$fp`, `$gp` | yes | the function you called (callee), if it changes them |
| `$t0`-`$t9` | no | you (the caller), if you still need them |
| `$a0`-`$a3`, `$v0`-`$v1` | no | you (the caller): arguments in, results out |
| `$ra` | no | you (the caller): every `jal` overwrites it, so a function that calls another saves it first |

## Example: both sides of the agreement

```
# Calling convention demo: prints 64
        .text
main:   li   $s0, 10            # $s0 survives calls: square must preserve it
        li   $t0, 5             # $t0 does not: the caller saves it if needed
        addiu $sp, $sp, -4
        sw   $t0, 0($sp)        # caller saves $t0 before the call
        li   $a0, 7             # the argument goes in $a0
        jal  square             # the result comes back in $v0
        lw   $t0, 0($sp)        # caller restores $t0
        addiu $sp, $sp, 4
        add  $a0, $v0, $t0      # 49 + 5
        add  $a0, $a0, $s0      # + 10 = 64
        li   $v0, 1
        syscall
        li   $v0, 10
        syscall

# square(n) returns n * n. It uses $s0, so it saves and restores it.
square: addiu $sp, $sp, -4
        sw   $s0, 0($sp)        # callee saves $s0 before using it
        mul  $s0, $a0, $a0
        move $v0, $s0
        lw   $s0, 0($sp)        # callee restores $s0
        addiu $sp, $sp, 4
        jr   $ra
```

Step through it with F7 and watch the Registers tab: `$s0` changes inside `square` but is 10 again when the program is back in `main`. In the Stack tab you can see the saved values appear just below the original `$sp`.

## Tips

- Hover over a register in the Registers panel to see its conventional use.
- Values that changed during the last step are highlighted, which makes it easy to see what an instruction did.
- Writing to `$zero` is allowed but has no effect, which is occasionally useful to discard a result.
- The convention is not enforced by the hardware: breaking it does not cause an error, just bugs that appear far from their cause. Following it strictly from the start saves a lot of debugging.
"##;

/// `memory-layout`: the memory map, alignment and byte order.
pub(super) const MEMORY_LAYOUT: &str = r##"Memory is one long array of bytes, numbered by 32-bit addresses from 0x00000000 to 0xffffffff. Programs divide it into regions with different purposes. This simulator uses the same memory map as MARS, so addresses you see in course material match.

## The memory map

- `0x00000000`-`0x003fffff`: reserved. Any access here is an error, which conveniently catches null pointers.
- `0x00400000`-`0x0fffffff`: the **text segment**, where your instructions are placed (`.text`). It cannot be written unless self-modifying code is enabled in Settings.
- `0x10000000`-`0x1000ffff`: the **.extern** area for global variables declared with `.extern`. The global pointer `$gp` starts at 0x10008000, in the middle of it.
- `0x10010000`-`0x1003ffff`: the **data segment** (`.data`), for variables, arrays and strings.
- `0x10040000` upward: the **heap**, memory handed out at run time by the sbrk syscall (service 9).
- Up to `0x7fffffff`: the **stack**, which grows downward from `$sp` = 0x7fffeffc.
- `0x80000000`-`0x8fffffff`: the **kernel text** (`.ktext`); the exception handler lives at 0x80000180.
- `0x90000000`-`0xfffeffff`: the **kernel data** (`.kdata`).
- `0xffff0000`-`0xffffffff`: **memory-mapped I/O**, where device registers such as the keyboard and display appear.

The Memory tab has a chip for each region. As in MARS, user programs are not prevented from reading kernel memory.

## Bytes, halfwords and words

Every address names one byte. A halfword is 2 bytes and a word is 4 bytes; a word at address A occupies A, A+1, A+2 and A+3. Consecutive words in an array are therefore 4 addresses apart, which is why array indexes are multiplied by 4 (see Arrays and Strings).

## Alignment

Loads and stores must be aligned: a word address must be a multiple of 4, a halfword address a multiple of 2, and a double a multiple of 8. A misaligned access raises an Address Error exception, and BadVAddr shows the bad address. The assembler helps by aligning `.half`, `.word`, `.float` and `.double` automatically, so labels in front of them get aligned addresses:

```
        .data
a:      .byte 1           # 0x10010000
w:      .word 2           # 0x10010004 (moved up from 0x10010001)
c:      .half 3           # 0x10010008
s:      .asciiz "hi"      # 0x1001000a: 'h', 'i', 0
d:      .word 4           # 0x10010010 (moved up from 0x1001000d)
```

`.space` and `.byte` are not aligned automatically: put `.align 2` in front of a `.space` buffer that will hold words.

## Byte order: little-endian

When a word is stored, its four bytes go into four consecutive addresses. This simulator, like MARS on a PC, is **little-endian**: the least significant byte goes to the lowest address. The word 0x11223344 stored at 0x10010000 puts 0x44 at 0x10010000, 0x33 at 0x10010001, 0x22 at 0x10010002 and 0x11 at 0x10010003. The Memory panel's word columns show whole words, while the byte view and the ASCII column show the individual bytes in address order.

## The stack

The stack holds saved registers, return addresses and local variables of functions. It starts at 0x7fffeffc and grows toward lower addresses: to push a word, subtract 4 from `$sp` and store at `0($sp)`; to pop, load from `0($sp)` and add 4. The Functions and the Stack topic shows complete examples, and the Stack tab of the Run stage lists the words above `$sp`, grouped into one frame per call.

## The heap

Memory that is needed only at run time, such as an array whose size the user types in, comes from the heap. Service 9 (sbrk) takes a size in bytes in `$a0` and returns the address of a fresh block in `$v0`. The first block starts at 0x10040000, and each request is rounded up to a multiple of 4 so blocks stay aligned:

```
# Allocate an array of 10 words on the heap and fill it with 0..9
        .text
main:   li   $a0, 40            # 10 words = 40 bytes
        li   $v0, 9             # sbrk
        syscall                 # $v0 = address of the block (0x10040000 the first time)
        move $s0, $v0
        li   $t0, 0             # i = 0
fill:   sll  $t1, $t0, 2        # byte offset = i * 4
        addu $t1, $s0, $t1      # address of block[i]
        sw   $t0, 0($t1)        # block[i] = i
        addi $t0, $t0, 1
        blt  $t0, 10, fill
        li   $v0, 10
        syscall
```

Run it and press the heap chip in the Memory tab to see the ten words.

## Global variables near $gp

`$gp` points into the middle of the .extern area, so any variable within 32 KiB of it can be accessed with a single instruction such as `lw $t0, -32768($gp)` instead of a two-instruction pseudo-instruction. Variables declared with `.extern name size` are placed there.

## Unmapped memory

Memory that the program has never written reads as zero. The simulator only stores the parts of memory that have been used, so programs can use addresses anywhere in the map without wasting space.
"##;
