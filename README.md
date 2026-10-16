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
- Two-pass assembler: every MIPS32 integer, floating-point (CP1) and CP0
  instruction, the MARS pseudo-instructions (`li`, `la`, `move`, `blt`, `mul`,
  `rem`, `ulw`, …), all common directives (`.data`, `.text`, `.ktext`,
  `.kdata`, `.word`, `.asciiz`, `.space`, `.align`, `.extern`, `.eqv`,
  `.macro`, `.include`, …) and clear, beginner-friendly error messages.

**Running and debugging**
- Run, pause, single-step, **step back** (undo any number of instructions),
  run to cursor, breakpoints, and an adjustable run speed (1 instruction/s up
  to full speed).
- Exceptions and interrupts through coprocessor 0, with kernel exception
  handlers in `.ktext` and `eret`.
- Optional branch delay slots (off by default, as in MARS).
- All MARS system calls: console and dialog I/O, files, heap (`sbrk`), time,
  sleep, random numbers.

**Seeing what the machine is doing**
- **Text Segment**: every instruction with its address, machine code, basic
  (disassembled) form and original source line.
- **Instruction Inspector**: colour-coded bit fields of the current
  instruction, what it does in plain words, and the live values of its operands.
- **Registers**: general purpose, floating point and CP0, in hex, decimal,
  unsigned, binary, ASCII or float, with changed values highlighted.
- **Memory**: hex viewer for every segment with ASCII, recent writes
  highlighted, labels, `$sp`/`$fp`/`$gp` markers and a stack view.
- **Pipeline**: the classic 5-stage diagram for the instructions you just ran,
  showing hazards, stalls and forwarding.
- **Bitmap Display** and **Keyboard & Display** memory-mapped devices.
- **Reference**: every instruction, pseudo-instruction, directive, syscall and
  register, plus tutorials from "your first program" to interrupts and pipelining.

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
| F12 | Reset | Ctrl+/ | Toggle comment |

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
