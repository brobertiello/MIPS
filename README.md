# MIPS Assembly Simulator

A teaching-focused MIPS32 assembly simulator written in Rust. It is a desktop
IDE where you write a program, assemble it, and step through it one instruction
at a time (forwards *and backwards*), watching registers, memory, the console
and the pipeline change as you go. A full instruction reference is built in.

Syntax, memory layout and system calls are compatible with **MARS**, so
programs and course material written for MARS run unchanged.

## Features

**Editing and assembling**
- Code editor with MIPS syntax highlighting, line numbers, breakpoints in the
  gutter, inline error markers, find/replace, go to line and comment toggling.
- Two-pass assembler with the MARS pseudo-instructions (`li`, `la`, `move`,
  `blt`, `mul`, `rem`, `ulw`, …), all common directives (`.data`, `.text`,
  `.ktext`, `.kdata`, `.word`, `.asciiz`, `.space`, `.align`, `.extern`,
  `.eqv`, `.macro`, `.include`, …) and clear, beginner-friendly error messages.
- Instructions: MIPS32 integer arithmetic, logic, shifts, compares,
  conditional moves, multiply and divide with HI/LO, branches, jumps, loads
  and stores (including `lwl`, `lwr`, `ll` and `sc`), traps, `syscall` and
  `break`; selected MIPS32 Release 2 instructions (`rotr`, `rotrv`, `seb`,
  `seh`, `wsbh`, `ext`, `ins`); single- and double-precision floating point
  (`add.s`, `sub.s`, `mul.s`, `div.s`, `sqrt.s`, `abs.s`, `neg.s`, `mov.s` and
  their double-precision forms such as `add.d`, the conditional moves,
  conversions such as `cvt.d.s`, `round.w`, `trunc.w`, `ceil.w` and
  `floor.w`, the `c.eq`, `c.lt` and `c.le` compares, `bc1t`/`bc1f`,
  `lwc1`/`swc1`/`ldc1`/`sdc1`, `mfc1`/`mtc1`); and the coprocessor 0 subset
  that exception handlers use: `mfc0`/`mtc0` on BadVAddr, Status, Cause and
  EPC, and `eret`.
- Not simulated: the branch-likely instructions (`beql`, `bnel`, …), `sync`,
  `pref`, `cache`, `wait`, the TLB and debug instructions, `cfc1`/`ctc1`,
  `mfhc1`/`mthc1`, the other FP compare conditions (`c.un.s`, `c.olt.s`, …)
  and fused or indexed FP instructions such as `madd.s` and `lwxc1`.

**Running and debugging**
- Run, pause, single-step, **step over** a function call (F10), **step out**
  of the current function (F11), **step back** (undo up to 50,000 instructions
  by default; change the limit with "Step-back history" in Settings ▸ All
  settings… ▸ Execution), run to cursor, breakpoints (listed in Run ▸
  Breakpoints…), and an adjustable run speed (1 instruction/s up to full
  speed).
- Program arguments, as in MARS: type them in the Settings window (or give
  them after `--` on the command line) and the program starts with argc in
  `$a0` and argv in `$a1`.
- Exceptions and interrupts through coprocessor 0, with kernel exception
  handlers in `.ktext` and `eret`.
- Optional branch delay slots (off by default, as in MARS).
- All MARS system calls: console and dialog I/O, files, heap (`sbrk`), time,
  sleep, random numbers. The MIDI services (31 and 33) are accepted but make
  no sound.

**Seeing what the machine is doing**
- **Text Segment**: every instruction with its address, machine code, basic
  (disassembled) form and original source line.
- **Instruction Inspector**: colour-coded bit fields of the current
  instruction, what it does in plain words, and the live values of its
  operands, plus a decoder playground and a number converter.
- **Registers**: general purpose, floating point and CP0, in hex, decimal,
  unsigned, binary, ASCII or float, with changed values highlighted.
- **Memory**: hex viewer for every segment with ASCII, recent writes
  highlighted, labels, `$sp`/`$fp`/`$gp` markers and a stack view.
- **Labels & Variables**: every label, and every variable shown the way it
  was declared (`.word` as integers, `.asciiz` as text, `.double` as a
  number, ...) with its current value while the program runs.
- **Console** with program input, Save… and Load input…; **View ▸
  Statistics…** for the instruction mix; **File ▸ Export** for machine code,
  listings, data, any memory range and the registers.
- **Pipeline**: the classic 5-stage diagram for the instructions you just ran,
  showing hazards, stalls and forwarding.
- **Bitmap Display** and **Keyboard & Display** memory-mapped devices.
- **Reference**: every instruction, pseudo-instruction, directive, syscall and
  register, plus tutorials from getting started to exceptions, interrupts and
  pipelining.

## Getting started

You need Rust 1.95 or newer (`rustup` from <https://rustup.rs>).

Run the desktop app:

```bash
cargo run --release -p mips-gui
```

Then pick **File ▸ Examples** or type a program, and press **F3** to assemble,
**F7** to step, **F8** to step back and **F5** to run.

Run a program from the command line (handy for scripting and grading):

```bash
cargo run --release -p mips-cli -- run examples/hello.asm
```

`mips-cli run --help` lists the options: console input with `--input` or
`--input-file`, keys for the memory-mapped keyboard with `--keys` (what the
program writes to the memory-mapped display appears on standard output, in
order with the console output), and program arguments after `--`, as in
`mips-cli run prog.asm -- one "two words"`.

Run the test suite:

```bash
cargo test --workspace
```

## Keyboard shortcuts

| Key | Action | Key | Action |
|---|---|---|---|
| F3 | Assemble | Ctrl+N | New file |
| F5 | Run / continue | Ctrl+O | Open |
| F6 | Pause | Ctrl+S | Save |
| F7 | Step | Ctrl+Shift+S | Save as |
| F8 | Step back | Ctrl+F / Ctrl+H | Find / replace |
| F9 | Toggle breakpoint | Ctrl+G | Go to line |
| F10 | Step over | Ctrl+/ | Toggle comment |
| F11 | Step out | F12 | Reset |

## A first program

```mips
        .data
msg:    .asciiz "Hello, World!\n"

        .text
main:   li   $v0, 4          # syscall 4: print string
        la   $a0, msg        # address of the string
        syscall
        li   $v0, 10         # syscall 10: exit
        syscall
```

## Project layout

```
crates/mips-core   assembler, CPU, memory, syscalls, devices, docs, pipeline model (no GUI)
crates/mips-gui    the desktop app (egui), binary "mips-sim"
crates/mips-cli    command-line runner, binary "mips-cli"
examples/          example programs (also available from File ▸ Examples)
DESIGN.md          architecture and exact semantics
```

## Compatibility notes

- Memory map, syscall numbers and pseudo-instruction expansions follow MARS 4.5.
- Little-endian memory, as in MARS.
- Execution starts at the `main` label when one exists (configurable), otherwise
  at the start of `.text`.
- Division by zero does not raise an exception (HI and LO are left unchanged),
  matching MARS.
- Characters are bytes in Latin-1, as in MARS: `.asciiz "café"` stores one
  byte per character, and a character outside Latin-1 (such as an emoji) is
  an assembly error.
- Labels may be named after instructions (`b:`, `div:`), as in MARS. A label
  used where a number is expected (`li $t0, label`) is an error that points
  to `la`.
