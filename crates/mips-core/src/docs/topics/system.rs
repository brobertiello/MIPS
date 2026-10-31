//! The system level: exceptions, devices, the pipeline, delay slots, debugging.

/// `exceptions-and-interrupts`: CP0, handlers, eret, interrupts.
pub(super) const EXCEPTIONS_AND_INTERRUPTS: &str = r##"An exception is an event that interrupts the normal flow of a program. Some are caused by the instruction being executed, such as an arithmetic overflow or a misaligned address; others, called interrupts, come from devices such as the keyboard. In both cases the processor stops what it was doing and jumps to a fixed address where the operating system keeps its exception handler. This page shows what happens and how to write a handler of your own.

## Without a handler

Most programs do not have a handler. Then the simulator stops the program at the faulting instruction and reports the problem in the Messages panel, for example "Runtime exception at 0x00400010: arithmetic overflow in add: ... [Ov - arithmetic overflow]": the address of the faulting instruction, what went wrong, and the cause in brackets. The Code view highlights the instruction with a banner that explains the stop, the CP0 tab shows the details, and you can step back (F8) to see how the program got there.

## Exception causes

The cause is recorded as a number, the ExcCode, in the Cause register:

- 0 **Int**: an interrupt from a device or a software interrupt.
- 4 **AdEL**: address error on a load or an instruction fetch (misaligned, or below 0x00400000).
- 5 **AdES**: address error on a store (misaligned, reserved memory, or the text segment).
- 8 **Sys**: syscall; in this simulator, as in MARS, syscalls are handled directly and never reach a handler.
- 9 **Bp**: a `break` instruction.
- 10 **RI**: reserved instruction, a word that is not a valid instruction.
- 12 **Ov**: arithmetic overflow in `add`, `addi` or `sub`.
- 13 **Tr**: a trap instruction such as `teq` found its condition true.

## What the processor does

When an exception happens and the program has a handler, the processor:

- stores the cause in Cause bits 6..2 (ExcCode), and sets Cause bit 31 (BD) if the instruction was in a branch delay slot;
- stores the address of the faulting instruction in EPC (the branch's address if it was in a delay slot);
- stores the bad address in BadVAddr for address errors;
- sets the EXL bit in Status, which blocks further interrupts while the handler runs;
- jumps to the handler at 0x80000180.

The faulting instruction has no effect: an overflowing `add` does not change its destination register. The handler ends with `eret`, which jumps back to the address in EPC and clears EXL.

## The coprocessor 0 registers

The exception state lives in coprocessor 0 and is read with `mfc0` and written with `mtc0`. The registers are named by number: `$8` BadVAddr, `$12` Status, `$13` Cause and `$14` EPC.

```
Status ($12)   bits 15..8: IM7..IM0 (interrupt mask)   bit 4: UM   bit 1: EXL   bit 0: IE
Cause  ($13)   bit 31: BD   bits 15..8: IP7..IP0 (pending interrupts)   bits 6..2: ExcCode
EPC    ($14)   address of the faulting (or interrupted) instruction
BadVAddr ($8)  address that caused the last address error
```

To get the ExcCode: `mfc0 $k0, $13`, then `srl $k0, $k0, 2` and `andi $k0, $k0, 0x1f`. The CP0 tab shows all these fields decoded.

## Writing a handler

- Put the handler in the kernel text segment at the exception address: `.ktext 0x80000180`.
- The handler can interrupt the program at any point, so it must not destroy any register the program uses. Only `$k0` and `$k1` are reserved for it; save every other register it needs (for example in `.kdata`) and restore it before returning. Pseudo-instructions use `$at`, so save `$at` first if you use them.
- Read Cause to find out what happened and decide what to do: print a message, skip the faulting instruction, or end the program with syscall 10.
- To skip the faulting instruction, add 4 to EPC before `eret`; otherwise `eret` re-executes it and the same exception happens again.
- With delay slots on, check Cause bit 31 (BD) first. If it is 1, the faulting instruction was in a branch delay slot and EPC points at the branch: EPC + 4 would re-execute the faulting instruction outside the delay slot and then ignore the branch. To skip it, resume at the branch target instead (or at EPC + 8 if the branch is not taken).

## Example: catching errors and continuing

```
# An exception handler that reports the problem and skips the faulting instruction
        .text
main:   li   $t0, 0x7fffffff
        addi $t1, $t0, 1        # overflow: the handler runs, then execution continues
        lw   $t2, 1($zero)      # address error: misaligned and in reserved memory
        li   $v0, 4
        la   $a0, back
        syscall
        li   $v0, 10
        syscall

        .data
back:   .asciiz "Back in main\n"

        .kdata
kmsg:   .asciiz "Exception caught, code "
save_v0: .word 0
save_a0: .word 0

        .ktext 0x80000180
        move  $k1, $at          # save $at first: the pseudo-instructions below change it
        sw    $v0, save_v0      # save the registers the handler uses
        sw    $a0, save_a0
        li    $v0, 4            # print the message
        la    $a0, kmsg
        syscall
        mfc0  $k0, $13          # Cause register
        srl   $a0, $k0, 2
        andi  $a0, $a0, 0x1f    # ExcCode: 12 = overflow, 4 = address error on load
        li    $v0, 1
        syscall
        li    $a0, '\n'
        li    $v0, 11
        syscall
        mfc0  $k0, $14          # EPC = address of the faulting instruction
        addiu $k0, $k0, 4       # resume at the next instruction
        mtc0  $k0, $14
        lw    $v0, save_v0      # restore the registers
        lw    $a0, save_a0
        move  $at, $k1
        eret
```

The console shows "Exception caught, code 12", then "Exception caught, code 4", then "Back in main". Step through it with F7: after the `addi`, the PC jumps to 0x80000180, and the CP0 tab shows Cause, EPC and (after the `lw`) BadVAddr = 0x00000001.

## Interrupts

An interrupt is requested by a device rather than by an instruction, and is taken between two instructions. The processor takes an interrupt only when all of these hold:

- the program has an exception handler;
- Status bit 0 (IE, interrupt enable) is 1 and Status bit 1 (EXL) is 0;
- the interrupt line is pending in Cause and unmasked in Status: bit 8 is the keyboard, bit 9 the display.

The keyboard requests an interrupt while a key is waiting and its interrupt-enable bit (bit 1 of 0xffff0000) is set; the display requests one when it becomes ready again and bit 1 of 0xffff0008 is set. A program can also request a software interrupt by setting Cause bit 8 or 9 with `mtc0` (writing back a bit that a device is driving at that moment does not count as a request). Status starts as 0x0000ff11 (interrupts enabled, all lines unmasked), so enabling the device is usually all that is needed.

An interrupt sets ExcCode to 0, and EPC holds the address of the instruction that has **not** run yet. The handler must therefore return to EPC unchanged; adding 4 would skip an instruction.

## Example: keyboard interrupts

Run this program, then type into the key area of the **Keyboard & Display** panel. Each key interrupts the main loop: the handler stores the key in `key` and turns keyboard interrupts off, and the main loop prints the key and turns them on again. Press q to quit.

```
# Keyboard interrupts: keys typed in the Keyboard & Display panel are echoed; q quits
        .data
key:    .word 0                 # the handler stores each key here (address 0x10010000)

        .text
main:   lui  $t0, 0xffff        # $t0 = 0xffff0000 (receiver control)
        li   $t1, 2             # bit 1 = interrupt enable
        sw   $t1, 0($t0)        # the keyboard now interrupts when a key arrives
wait:   lw   $t2, key           # has the handler stored a key?
        beqz $t2, wait
        sw   $zero, key         # consume it first,
        sw   $t1, 0($t0)        # then let the keyboard interrupt again
        li   $v0, 11            # echo the key on the console
        move $a0, $t2
        syscall
        bne  $t2, 'q', wait     # repeat until q
        li   $v0, 10
        syscall

        .ktext 0x80000180
        mfc0  $k0, $13          # Cause
        andi  $k0, $k0, 0x7c    # the ExcCode field (bits 6..2)
        bnez  $k0, not_irq      # non-zero: an exception, not an interrupt
        lui   $k0, 0xffff
        lw    $k1, 4($k0)       # read the key (this also clears the request)
        sw    $zero, 0($k0)     # no more keyboard interrupts until main has taken it
        lui   $k0, 0x1001       # the address of key (first word of .data)
        sw    $k1, 0($k0)
        eret                    # interrupt: return to the interrupted instruction
not_irq:
        mfc0  $k0, $14          # exception: skip the faulting instruction
        addiu $k0, $k0, 4
        mtc0  $k0, $14
        eret
```

Switching the keyboard interrupt off until the main loop has taken the key is what keeps keys from getting lost. The keyboard hands over the next waiting key as soon as the previous one has been read, so without it a burst of typing (or keys typed while the program was paused) would interrupt again at once and overwrite `key` before the main loop had printed it. While interrupts are off, further keys simply wait in the keyboard. The main loop clears `key` before it turns interrupts back on: in the other order, a key arriving between the two stores would be erased.

This handler uses only `$k0` and `$k1` and no pseudo-instructions, so it cannot disturb the main program even though an interrupt may arrive between any two of its instructions, including the two halves of a pseudo-instruction that uses `$at`.

## Traps and break

Programs can raise exceptions on purpose. Trap instructions (`teq`, `tne`, `tlt`, `tge` and their unsigned and immediate forms) raise a Trap exception when their condition holds, which is a cheap way to check assumptions. `break` raises a Breakpoint exception; the `div` and `rem` pseudo-instructions use it to report division by zero.
"##;

/// `memory-mapped-io`: keyboard & display registers, polling, the bitmap display.
pub(super) const MEMORY_MAPPED_IO: &str = r##"Syscalls are convenient, but real hardware has no operating system services built in. Programs talk to devices through **memory-mapped I/O**: each device has registers that appear at fixed memory addresses, and ordinary loads and stores to those addresses read the device's status or tell it what to do. The simulator has two such devices: the keyboard and display terminal of MARS (the **Keyboard & Display** panel) and a pixel display (the **Bitmap Display** panel).

## The keyboard and display registers

The terminal uses four word-sized registers at the top of memory:

- `0xffff0000` receiver control: bit 0 is **ready** (1 while a typed key is waiting; read-only) and bit 1 is **interrupt enable**.
- `0xffff0004` receiver data: the low byte is the waiting key. Reading it takes the key and clears the ready bit.
- `0xffff0008` transmitter control: bit 0 is **ready** (1 when the display can accept a character; read-only) and bit 1 is **interrupt enable**.
- `0xffff000c` transmitter data: writing a byte displays that character. Writing a form feed (12) clears the display.

The Keyboard & Display panel shows the display output, a key area where your typing is sent to the program (Enter sends a newline), the current control bits and the number of keys waiting. Its help text repeats the four addresses. A convenient way to reach the registers is to load the base address once with `lui $s0, 0xffff` and use offsets 0, 4, 8 and 12.

## Polling

The simplest way to use a device is polling: read its control register in a loop until the ready bit is 1, then transfer the data. The display needs a few instructions to process each character and is not ready in the meantime, so a program must also poll before every write, just as it would on real hardware.

```
# Echo keys from the keyboard to the display until q is typed
        .text
main:   lui  $s0, 0xffff        # $s0 = 0xffff0000, base of the device registers
poll:   lw   $t0, 0($s0)        # receiver control
        andi $t0, $t0, 1        # ready bit
        beqz $t0, poll          # wait for a key
        lw   $t1, 4($s0)        # receiver data: the key
wait_tx:
        lw   $t0, 8($s0)        # transmitter control
        andi $t0, $t0, 1
        beqz $t0, wait_tx       # wait until the display is ready
        sw   $t1, 12($s0)       # display the character
        bne  $t1, 'q', poll     # repeat until q
        li   $v0, 10
        syscall
```

Run it (F5), click into the key area of the Devices tab (or of the Keyboard & Display tab) and type. From the command line, give the keys with `--keys`, as in `mips-cli run echo.asm --keys "hello q"`: the characters the program writes to the display appear on standard output, in order with its console output. Polling is simple but wastes time: the processor spends almost all of it spinning in the `poll` loop. Run the program at a slow speed to watch this in the Code view.

## Interrupt-driven I/O

Instead of polling, a program can set the interrupt-enable bit of a device and let the device interrupt it when it is ready. The processor then jumps to the exception handler, which services the device and returns. The Exceptions and Interrupts topic has a complete keyboard interrupt example.

## The bitmap display

The Bitmap Display (in the Run stage's Devices tab, or a tab of its own from **View > Go to panel**) draws a rectangle of memory as coloured pixels. Its settings are:

- the **unit size**: how many screen pixels wide and high each memory word is drawn (8 by 8 by default);
- the **display size** in screen pixels (256 by 256 by default);
- the **base address** of the top-left unit: the static data segment 0x10010000 (the default), `$gp` 0x10008000, the heap 0x10040000, the MMIO area 0xffff0000, or any address you type.

Each unit is one word holding a colour as 0x00RRGGBB: red 0x00ff0000, green 0x0000ff00, blue 0x000000ff, yellow 0x00ffff00, white 0x00ffffff, black 0. Units are stored row by row, so with W units per row (the display width divided by the unit width) the unit at column x and row y is at `base + (y * W + x) * 4`. With the default settings W is 32, and the whole display uses 32 times 32 words, 4 KiB of memory. Hover over the display to see the coordinates, address and colour of a unit.

```
# Draw a red diagonal line on the Bitmap Display
# Default settings: units 8 x 8, display 256 x 256, base address 0x10010000
        .text
main:   lui  $s0, 0x1001        # $s0 = 0x10010000, the top-left unit
        li   $s1, 32            # units per row (256 / 8)
        li   $s2, 0x00ff0000    # red
        li   $t0, 0             # i = 0
loop:   mul  $t1, $t0, $s1      # row * units per row
        add  $t1, $t1, $t0      # + column (the same as the row on the diagonal)
        sll  $t1, $t1, 2        # each unit is one word
        addu $t1, $s0, $t1
        sw   $s2, 0($t1)        # colour the unit
        addi $t0, $t0, 1
        blt  $t0, $s1, loop
        li   $v0, 10
        syscall
```

When the display uses the static data segment, your `.data` variables share that memory and appear as coloured units, and drawing overwrites them. Either reserve the display memory with a `.space` at the start of `.data` (4096 bytes for the default size) and put your variables after it, or point the display at the heap.

For animations, draw a frame, pause with service 32 (sleep) for a few milliseconds, and draw the next one. The display updates whenever the memory it shows changes, also while you step with F7.
"##;

/// `pipelining`: the classic five-stage pipeline and its hazards.
pub(super) const PIPELINING: &str = r##"The simulator executes one whole instruction per step, which is the easiest way to understand what each instruction does. Real MIPS processors are faster because they overlap instructions in a **pipeline**, like a laundry that washes one load while drying the previous one. The Pipeline panel shows how the instructions your program executed would flow through the classic five-stage pipeline of the textbooks, so you can see the speed-up and the problems that come with it.

## The five stages

- **IF** (instruction fetch): read the instruction from memory at the PC.
- **ID** (instruction decode): decode it and read its source registers.
- **EX** (execute): the ALU computes the result or the memory address.
- **MEM** (memory access): loads read and stores write data memory.
- **WB** (write back): the result is written into the destination register.

Each stage takes one clock cycle, and a new instruction can enter the pipeline every cycle. One instruction still takes five cycles from start to finish, but once the pipeline is full one instruction completes per cycle, so the ideal CPI (cycles per instruction) is 1:

```
cycle               1    2    3    4    5    6    7
add $t0, $t1, $t2   IF   ID   EX   MEM  WB
sub $t3, $t4, $t5        IF   ID   EX   MEM  WB
or  $t6, $t7, $s0             IF   ID   EX   MEM  WB
```

The register file is written in the first half of a cycle and read in the second half, so an instruction in ID can read a value being written by an instruction in WB in the same cycle.

## Data hazards and forwarding

A data hazard occurs when an instruction needs a result that an earlier instruction has not written back yet. In `add $t0, $t1, $t2` followed by `sub $t3, $t0, $t4`, the `sub` reads `$t0` in its ID stage, before the `add` has reached WB. Without help, the `sub` must wait (stall) until the value is in the register file.

**Forwarding** (also called bypassing) avoids most of these stalls: the result is passed directly from the end of the EX or MEM stage of the earlier instruction to the input of the EX stage of the later one. With forwarding, ALU instructions can use the result of the previous instruction without any delay. The Pipeline panel draws each forwarding path and names the register it carries.

## The load-use hazard

A load only has its value at the end of the MEM stage, one cycle too late for an instruction that uses it immediately. Even with forwarding the pipeline must stall for one cycle:

```
cycle               1    2    3    4    5    6    7    8
lw  $t0, 0($a0)     IF   ID   EX   MEM  WB
add $t1, $t0, $t2        IF   ID   ID   EX   MEM  WB         <- 1 stall
sub $t3, $t1, $t4             IF   IF   ID   EX   MEM  WB
```

The repeated ID shows the stall: the `add` waits one cycle and the value of `$t0` is forwarded from MEM to EX. Compilers avoid this by placing an independent instruction between a load and its use.

## Control hazards

A branch is decided only after the next instruction has already been fetched. The model predicts that branches are not taken and keeps fetching sequentially; when a branch is taken, the wrongly fetched instructions are squashed (flushed). In this model a branch is resolved in the ID stage, costing 1 squashed slot when taken, or, if you switch the branch stage to EX, 2 slots. Jumps cost the same as taken branches.

Resolving branches early in ID creates a new data hazard: the branch compares registers in ID, so it needs its operands earlier than an ALU instruction would. A branch that uses the result of the immediately preceding ALU instruction stalls 1 cycle, and one that uses the result of a preceding load stalls 2 cycles.

With branch delay slots enabled (see Branch Delay Slots), the instruction after the branch is always executed, so it fills the first slot instead of being squashed.

## Without forwarding

Turning forwarding off in the Pipeline panel shows how much it helps: every instruction that needs a result must wait in ID until the producing instruction reaches WB. Back-to-back dependent instructions then stall for 2 cycles each.

## Reading the Pipeline panel

- The diagram shows the most recently executed instructions as rows and clock cycles as columns, with the stage each instruction is in, stalls and squashed slots marked.
- The current cycle snapshot shows which instruction is in each of the five stages.
- The hazard list explains each stall and flush: which instructions, which register, and why.
- The statistics show the total cycles, instructions, CPI, stalls and flushes.
- Toggles switch forwarding on and off and choose whether branches are resolved in ID or in EX, so you can compare the same program under different designs.

The pipeline view is a timing model computed from the instructions that actually ran: it never changes what your program does, only how long it would take.

## Reordering code to avoid stalls

```
# Before: each loaded value is used immediately (two load-use stalls)
        lw   $t0, 0($a0)
        add  $s0, $s0, $t0
        lw   $t1, 4($a0)
        add  $s0, $s0, $t1
# After: the second load fills the gap (no stalls)
        lw   $t0, 0($a0)
        lw   $t1, 4($a0)
        add  $s0, $s0, $t0
        add  $s0, $s0, $t1
```

Both versions compute the same sum, but the second needs two fewer cycles. Try this program in the simulator, then look at the Pipeline panel with forwarding on and off and with both branch stages:

```
# Pipeline hazards to explore in the Pipeline panel
        .data
values: .word 1, 2, 3, 4
        .text
main:   la   $a0, values
        li   $s0, 0
        lw   $t0, 0($a0)        # load ...
        add  $s0, $s0, $t0      # ... used at once: load-use stall
        lw   $t1, 4($a0)
        lw   $t2, 8($a0)        # an independent load fills the gap
        add  $s0, $s0, $t1      # no stall
        add  $s0, $s0, $t2      # ALU to ALU forwarding, no stall
        beq  $s0, $zero, skip   # needs $s0 from the add just before it: stall in ID
        addi $s0, $s0, 1
skip:   li   $v0, 10
        syscall
```
"##;

/// `delay-slots`: branch delay slots and how to enable them.
pub(super) const DELAY_SLOTS: &str = r##"On the original MIPS processors, the instruction immediately after a branch or jump is **always** executed, whether or not the branch is taken. That position is called the branch delay slot. It exists because of the pipeline: by the time a branch has been decided, the next instruction has already been fetched, and executing it instead of throwing it away keeps the pipeline busy.

## Delay slots in this simulator

Like MARS, the simulator does not simulate delay slots by default: a taken branch or jump takes effect immediately, which is how most courses teach MIPS at first. To see how real MIPS hardware behaves, turn them on with **Run > Branch delay slots** in the app menu (under the MIPS/LAB logo), or in the Settings window (**Settings > Machine > Branch delay slots**). Changing the setting reassembles and resets the loaded program, and the menu item's check mark always shows the current mode.

With delay slots enabled:

- After any branch or jump, taken or not, the next instruction executes before control moves on.
- A taken branch therefore runs the delay-slot instruction first and then continues at the target.
- `jal`, `jalr`, `bltzal` and `bgezal` save PC + 8 in the return register, so the function returns to the instruction after the delay slot instead of executing the delay slot a second time.
- `eret` has no delay slot.
- Pseudo-instructions that contain an internal branch (for example `div` with three registers, or `mulo`) get a `nop` inserted after it automatically.

## Seeing the difference

```
# Run this twice: with delay slots off (the default) and on
        .text
main:   li   $t0, 0
        li   $t1, 3
loop:   addi $t0, $t0, 1
        bne  $t0, $t1, loop
        addi $t2, $t2, 10       # the delay slot of bne
        li   $v0, 1
        move $a0, $t2
        syscall                 # prints 10 with delay slots off, 30 with them on
        li   $v0, 10
        syscall
```

With delay slots off, the loop runs three times and the `addi $t2` runs once, after the loop. With delay slots on, the `addi $t2` is in the delay slot of `bne`, so it runs every time the `bne` runs: three times. Step through both versions and watch the highlighted line in the Code view.

## Filling delay slots

Code written for delay slots puts an instruction in each slot. The safe choice is `nop`, but a useful instruction makes the program faster. The instruction must be one that should run whether or not the branch is taken, typically one moved from before the branch (as long as the branch condition does not depend on it):

```
# With delay slots on: sum the words from $a0 up to $a1
loop:   lw   $t1, 0($a0)
        addi $a0, $a0, 4
        bne  $a0, $a1, loop
        add  $s0, $s0, $t1      # delay slot: runs on every iteration, including the last
```

For a function call, the slot often holds the last argument setup:

```
        jal  print_value
        move $a0, $s0           # delay slot: executes before print_value starts
        # print_value returns here, to the jal address + 8
```

## Pitfalls

- Never put a branch or jump in a delay slot; the result is undefined on real hardware.
- When delay slots are on, code written for the default mode can misbehave: the instruction after every branch now runs one extra time. Add a `nop` after each branch and jump when converting such code.
- An exception in a delay-slot instruction sets the BD bit in Cause, and EPC points at the branch, so that `eret` re-executes the branch and its delay slot together. A handler that wants to skip the faulting instruction must therefore not simply add 4 to EPC (see Exceptions and Interrupts).
- The Pipeline panel shows the delay-slot instruction filling the first slot after a taken branch, instead of a squashed slot.
"##;

/// `debugging-tips`: a debugging workflow and common bugs.
pub(super) const DEBUGGING_TIPS: &str = r##"Assembly programs rarely work the first time, and the bugs are often small: a wrong register, a missing multiplication by 4, a forgotten `$ra`. The simulator was built to make these mistakes visible. This page collects a debugging workflow and the most common bugs with their symptoms.

## Read the assembler messages

When assembling (F3) fails, the Messages panel lists every error with its line, and the editor marks the lines; click a message to jump there. Typical messages and their causes:

- An unknown instruction usually means a typo (`addd`); the message suggests the closest instruction name. With pseudo-instructions turned off (**Settings > Assembler > Allow pseudo-instructions and extended forms**), a pseudo-instruction such as `li` or `blt` is reported as "pseudo-instruction ... not allowed (turn on pseudo-instructions)" instead.
- Wrong operands: too few or too many operands, a missing `$` on a register, or a register where a constant is expected.
- A label where a number is expected: `li $t1, len` or `addi $t2, $zero, len` with a label `len` is reported as "'len' is a label (an address): use la to load its address, or lw to load the word stored there". The difference of two labels, such as `end - start`, is a number and is fine.
- A value out of range: for example a shift amount above 31 (`sll $t0, $t1, 32`), or, with pseudo-instructions turned off, an `andi` constant outside 0 to 65535. (With pseudo-instructions on, a constant that does not fit is built in `$at` instead, so `andi $t0, $t1, -1` is not an error.)
- An undefined label: misspelled, or wrong capitalisation (labels are case-sensitive).
- A duplicate label: the same name defined twice.
- An instruction in the data segment: the `.text` directive is missing.

Fix the first error first: later errors are sometimes caused by earlier ones.

## Understand run-time errors

When the program stops with an error, the message gives the address of the faulting instruction, what went wrong and the cause, as in "Runtime exception at 0x00400024: fetch address not aligned on word boundary 0x10010002 [AdEL - address error on load or instruction fetch]" (like MARS, the message calls a load a fetch). The Code view shows that instruction highlighted with the source line around it. For address errors, the message and BadVAddr in the CP0 tab show the bad address: a value that is not a multiple of 4 suggests a missing multiplication of an index, and "address out of range 0x00000004" or another small value suggests an uninitialised pointer.

## Step, predict, check

- **Step (F7)** one instruction at a time. Before each step, predict what will change; afterwards, the changed registers are highlighted in the Registers panel and changed memory is highlighted in the Memory panel. The first time a prediction is wrong, you have found the bug or a misunderstanding.
- **Step over (F10)** on a `jal` (or another call such as `jalr` or `bal`) runs the whole function call and stops at the instruction after it, so you can skip functions you already trust. On any other instruction it is the same as Step. A recursive call is run to the end too: Step over stops only when the call it started has returned.
- **Step out (F11)** runs until the function you are in returns, and stops in the caller just after its `jal`. Use it when you have stepped into a function and seen enough. In `main`, which no `jal` called, it runs on like Run.
- Breakpoints still work with Step over and Step out: if the program reaches a breakpoint before the call returns, it stops there.
- **Back (F8)** undoes steps. If a register suddenly holds a strange value, step back until it changes back, and you are at the instruction that wrote it.
- **Breakpoints (F9)** let you run quickly (F5) to the interesting part instead of stepping through everything before it. **Run > Run to cursor** (or Run to here in the Code view's right-click menu) does the same without leaving a breakpoint behind.
- **Pause (F6)** stops a program that runs too long, for example an infinite loop; the Code view then shows where it was.
- A slow run speed from the Speed button of the Run stage (for example 5 instructions per second) lets you watch a loop run while every panel updates.

## Use the panels

- Registers: hover over a value to see it as signed, unsigned, hex and float at once. Switch to decimal when you are thinking about counters, to hex when you are thinking about addresses.
- Memory: jump to your data with the .data chip or by typing a label, and use the Stack tab to check stack frames: every saved `$ra` should be a text-segment address such as 0x004000xx.
- Labels & Variables: confirm where each label really is, and read your variables the way you declared them: the current values of a `.word` array as integers, a `.asciiz` string as text, a `.float` or `.double` as a number. A data label that is not a multiple of 4 cannot be used with `lw`.
- Inspector: check exactly what an instruction does with the current values, which address a load will read and whether a branch will be taken.
- Console: your program's output, and where it reads input; the status bar says Waiting for input when the program is waiting for you.

## Print debugging

Sometimes it is quicker to print values while the program runs. A macro keeps this to one line per value; it saves and restores the registers it uses so it does not disturb the program:

```
# show(%reg): print a register in hex followed by a newline
        .macro show(%reg)
        addiu $sp, $sp, -8
        sw   $a0, 0($sp)
        sw   $v0, 4($sp)
        move $a0, %reg
        li   $v0, 34            # print_hex
        syscall
        li   $a0, '\n'
        li   $v0, 11            # print_char
        syscall
        lw   $a0, 0($sp)
        lw   $v0, 4($sp)
        addiu $sp, $sp, 8
        .end_macro

        .text
main:   li   $t0, 0x1234
        show($t0)               # prints 0x00001234
        sll  $t0, $t0, 4
        show($t0)               # prints 0x00012340
        li   $v0, 10
        syscall
```

(Do not use it to show `$sp` itself, which it changes while it runs.)

## Testing with the same input every time

A bug that appears only for some inputs is easier to chase when every run gets the same input.

- Program arguments: type them on the Program arguments page of the Settings window (**Run > Program arguments…**), separated by spaces, with quotes around an argument that contains spaces. Each run then starts with the number of arguments in `$a0` (argc) and the address of an array of pointers to the argument strings in `$a1` (argv), the array ending with a zero word.
- Console input: the Console's Load input… button reads a text file and hands its lines to the program as if you had typed them, and Save… keeps the output of a run so you can compare it with the next one.
- Random numbers: a fixed seed in the Settings window makes services 40 to 44 produce the same numbers every run.

This program prints its arguments, one per line. Give it the arguments `one "two words" 3` and step through it with the Memory panel at `$a1` to see the pointer array:

```
# Print the program arguments, one per line
        .text
main:   move $s0, $a0           # argc: how many arguments
        move $s1, $a1           # argv: address of the first pointer
next:   beqz $s0, done
        lw   $a0, 0($s1)        # argv[i]: address of one argument string
        li   $v0, 4             # print_string
        syscall
        li   $a0, '\n'
        li   $v0, 11            # print_char
        syscall
        addiu $s1, $s1, 4       # next pointer
        addiu $s0, $s0, -1
        b    next
done:   li   $v0, 10
        syscall
```

## Common bugs and their symptoms

- **Index not multiplied by 4**: address error on load or store, or reading the wrong element. Use `sll $t1, $t0, 2` before adding the index to the base.
- **$ra not saved**: a function that calls another function returns to the wrong place, often looping forever. Save `$ra` on the stack in every non-leaf function.
- **Temporary registers across calls**: a `$t` register changes "by itself" after a `jal` or a syscall. Keep the value in an `$s` register or save it.
- **Unbalanced stack**: `$sp` is different after a function returns, and saved values come back wrong. Every push needs a matching pop.
- **Missing exit**: the program runs past its last instruction into other code, or stops with "Program finished: execution ran past the last instruction". End with `li $v0, 10` and `syscall`.
- **`lb` instead of `lbu`**: characters above 127 become negative numbers.
- **Missing string terminator**: print_string prints garbage after your text. Use `.asciiz`, not `.ascii`.
- **Misaligned data**: an address error on a label that follows `.byte` or `.space` data. Put `.align 2` before it.
- **Signed versus unsigned**: `blt` with a value above 0x7fffffff treats it as negative. Use `bltu` for addresses and sizes.
- **Overflow**: an "arithmetic overflow" error from `add` or `addi`. Use `addu`/`addiu` if wrap-around is intended, otherwise check the values.
- **Division by zero**: the `div` instruction leaves HI and LO unchanged, so the program silently continues with old values. Check the divisor first (the three-operand `div` pseudo-instruction does this with `break`).
- **Off-by-one loops**: one iteration too many or too few. Step through the first and the last iteration and check the counter each time.
- **Overwriting $at or $k0/$k1**: values kept there change unexpectedly, because pseudo-instructions and exception handlers use them.
- **Reading input into the wrong register**: read_int returns its value in `$v0`, which the next syscall overwrites. Move it to another register immediately.

## When you are stuck

Reduce the problem: copy the failing part into a new file with just enough data to run it, and step through it. Write down what each register should contain at each step and compare with the Registers panel. Look up every instruction you are not completely sure about in the Reference panel: the operation line states exactly what it does, and the notes list its pitfalls.
"##;
