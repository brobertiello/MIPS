# MIPS Assembly Simulator

A teaching-focused MIPS32 assembly simulator written in Rust. The desktop app,
**MIPS/LAB**, is a workbench with three stages: **Write** a program,
**Assemble** it, and **Run** it one instruction at a time (forwards *and
backwards*), watching registers, memory, the stack, the console and the
pipeline change as you go. A full instruction reference is built in.

Syntax, memory layout and system calls are compatible with **MARS**, so
programs and course material written for MARS run unchanged.

![The Run stage paused at a breakpoint, three calls deep in the recursive factorial example](docs/screenshots/run-light.png)

## Features

**The workbench**
- Three stages, picked with the tabs in the header or Ctrl+1 / Ctrl+2 /
  Ctrl+3. F3 shows Assemble and the run commands show Run by themselves, so a
  session is mostly F3, F5 and F7. Each stage has a main view (Editor, Listing,
  Code) and docks of tabs around it that can be dragged, split, undocked into
  their own window, hidden from the View menu and put back with View ▸ Reset
  layout. The layout of every stage is remembered.
- A header with the stage's buttons (in Run: Back, Step, Over, Out, Reset,
  Run / Continue / ↻ Run again, Speed and Breakpoints) and a status bar that
  says in words and colour what the program is doing and what the keys do
  next. Every menu item lives in one app menu under the MIPS/LAB logo, greyed
  with a reason when it cannot be used yet.
- Toast cards for the moments that matter (assembly failed, paused at a
  breakpoint, program finished, layout reset), with Undo for clearing
  breakpoints, resetting the layout and restoring default settings.
- Three themes: **Light**, **Dark** and **Phosphor** (a green-on-black
  terminal look with scanlines), or follow the system. Text is IBM Plex Sans
  and IBM Plex Mono (bundled). Larger and smaller text from the View menu.
- Narrower windows get Medium and Compact layouts: at 1024 px the Run stage
  merges its docks into one (with More ▾) and the console becomes a drawer
  that opens by itself when the program waits for input. The smallest window
  is 960 × 600.

**Write and Assemble**
- Code editor with MIPS syntax highlighting, line numbers, breakpoints in the
  gutter, an overview ruler, hover help for every instruction, register and
  directive, find/replace (regular expressions too), go to line and comment
  toggling. `.include`d files open as read-only tabs next to the main file.
- Live checking while you type: errors and warnings are underlined and listed
  in the **Problems** tab with one-click quick fixes ("did you mean `fact`?"),
  plus lints for unused data labels, code that would change with branch delay
  slots on, and `$k0`/`$k1` writes outside the kernel. The Write dock also has
  an **Outline** of sections and labels, the **Examples**, and a **Reference**
  card for the word at the caret (F1) with an Insert template button.
- The Assemble stage shows the **Listing** (address, machine code, basic
  instruction and source, per segment, with or without the parts of each
  pseudo-instruction), a **Report** of the build (counts, instruction mix,
  every message), **Labels & Variables**, the **Memory layout** of the program
  (including the deepest recursion seen) and the **Encoding** of the selected
  word field by field. A failed assembly keeps the last good build loaded.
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
  by default; change the limit with "Step-back history" in Settings ▸ Machine),
  run to cursor, and an adjustable run speed (1 instruction/s up to full
  speed). F5 on a finished program runs it again.
- A **history bar** under the Run stage: drag it to rewind to any recorded
  step; stepping forward again replays the same run (dialog answers included)
  until you change something.
- Breakpoints in the gutter of the Editor, Listing and Code view, with hit
  counts; the Breakpoints window (Run ▸ Breakpoints…) lists them and turns
  them off without removing them. Breakpoints are remembered per file.
- Edit registers and memory while paused; Back undoes the edit like a step.
- Program arguments, as in MARS: type them in the Settings window (or give
  them after `--` on the command line) and the program starts with argc in
  `$a0` and argv in `$a1`.
- Exceptions and interrupts through coprocessor 0, with kernel exception
  handlers in `.ktext` and `eret`.
- Optional branch delay slots (off by default, as in MARS).
- All MARS system calls: console and dialog I/O, files, heap (`sbrk`), time,
  sleep, random numbers. The MIDI services (31 and 33) are accepted but make
  no sound.

**Seeing what the machine is doing** (the Run stage)
- **Code**: the source as it runs, with the line about to execute, what every
  line did the last time it ran (`$sp = 7fffeff4`, `taken`, `returned $v0 =
  1`), a crumb of the calls in progress (`main ▸ fact ×3`) and a banner that
  explains unusual stops: an exception with no handler, a bad jump, a stuck
  handler, the end of the step-back history, a silent division by zero.
- **Machine**: the data path of the next instruction (PC, instruction,
  registers, ALU, data memory), lit up by the parts it uses, with the value
  it writes back.
- **Pipeline**: the classic 5-stage diagram for the instructions you just ran,
  showing hazards, stalls and forwarding, with the cycles per instruction.
- **Devices**: the memory-mapped **Bitmap Display** and **Keyboard & Display**
  side by side (each also available as a tab of its own).
- **Inspector**: colour-coded bit fields of the current instruction, what it
  does in plain words, and the live values of its operands, plus a decoder
  playground and a number converter.
- **Registers**, **FPU** and **CP0**: in hex, decimal, unsigned, binary, ASCII
  or float, with changed values outlined, bad values explained, and the CP0
  registers as decoded cards.
- **Memory**: hex viewer for every segment with ASCII, recent writes
  highlighted, labels and `$sp`/`$fp`/`$gp` markers, and an edit card.
- **Stack**: the words from `$sp` up, grouped into one frame per call in
  progress (from a call stack the simulator keeps), with runaway recursion
  folded and flagged.
- **Variables**: every variable shown the way it was declared (`.word` as
  integers, `.asciiz` as text, `.double` as a number, ...) with its current
  value; watch a variable or show it in another format.
- **Console** with program input, type-ahead, pasting several lines, Save…
  and Load input…; **Messages** with filters for errors, warnings and
  run-time events.
- **View ▸ Statistics…** for the instruction mix; **File ▸ Export** for
  machine code, listings, data, any memory range and the registers, each
  previewed before saving.
- **Reference** (Help ▸ Reference, F1): every instruction, pseudo-instruction,
  directive, syscall and register, plus tutorials from getting started to
  exceptions, interrupts and pipelining.

## Screenshots

Captured from the app itself (rendered headlessly at 1440 × 900 with the
bundled `factorial.asm` example; see `crates/mips-gui/src/docs_shots.rs`).

| | Light | Dark | Phosphor |
|---|---|---|---|
| **Write** | [![Write, Light](docs/screenshots/write-light.png)](docs/screenshots/write-light.png) | [![Write, Dark](docs/screenshots/write-dark.png)](docs/screenshots/write-dark.png) | [![Write, Phosphor](docs/screenshots/write-phosphor.png)](docs/screenshots/write-phosphor.png) |
| **Assemble** | [![Assemble, Light](docs/screenshots/assemble-light.png)](docs/screenshots/assemble-light.png) | [![Assemble, Dark](docs/screenshots/assemble-dark.png)](docs/screenshots/assemble-dark.png) | [![Assemble, Phosphor](docs/screenshots/assemble-phosphor.png)](docs/screenshots/assemble-phosphor.png) |
| **Run** (paused) | [![Run, Light](docs/screenshots/run-light.png)](docs/screenshots/run-light.png) | [![Run, Dark](docs/screenshots/run-dark.png)](docs/screenshots/run-dark.png) | [![Run, Phosphor](docs/screenshots/run-phosphor.png)](docs/screenshots/run-phosphor.png) |

- **Write**: the editor at `fact`, with the delay-slot lint underlined and the
  Reference tab of the side dock.
- **Assemble**: after F3, the Listing and the Report, with a breakpoint on
  the recursive `jal fact` and its row selected.
- **Run**: paused at that breakpoint for the sixth time, three calls deep;
  every line shows what it did, and the history bar marks each breakpoint hit.

The Run stage at 1024 × 768 (Compact layout: one merged dock with More ▾,
and the console as a drawer under the code):

![Run stage at 1024 × 768](docs/screenshots/run-light-1024.png)

## Install

On Windows, download `MIPS-Assembly-Simulator-<version>-setup.exe` from the
[GitHub Releases page](https://github.com/brobertiello/MIPS/releases) and run
it. It installs per user, without admin rights, into
`%LOCALAPPDATA%\Programs\MIPS Assembly Simulator`, with a Start menu
shortcut, an optional desktop shortcut, the command-line runner `mips-cli.exe`
and the example programs. Uninstall it from **Settings ▸ Apps**. Your settings
are kept in `%APPDATA%\mips-assembly-simulator`.

To build the installer yourself, install [Inno Setup 6](https://jrsoftware.org/isinfo.php),
then run:

```powershell
powershell -ExecutionPolicy Bypass -File packaging/windows/build-installer.ps1
```

The installer is written to `target/installer/`.

## Getting started

### Build from source

You need Rust 1.95 or newer (`rustup` from <https://rustup.rs>).

Run the desktop app:

```bash
cargo run --release -p mips-gui
```

Then open an example from the app menu under the **MIPS/LAB** logo (**File ▸
Examples**) or from the Examples tab of the Write stage, or type a program, and
press **F3** to assemble, **F7** to step, **F8** to step back and **F5** to
run. Help ▸ Getting started is a short tour.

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
| F3 | Assemble | Ctrl+1 | Write stage |
| F5 | Run / continue (Run again once finished) | Ctrl+2 | Assemble stage |
| F6 | Pause | Ctrl+3 | Run stage |
| F7 | Step | Ctrl+N | New file |
| F8 | Step back | Ctrl+O | Open |
| F9 | Toggle breakpoint | Ctrl+S | Save |
| F10 | Step over | Ctrl+Shift+S | Save as |
| F11 | Step out | Ctrl+F / Ctrl+H | Find / replace (from any stage) |
| F12 | Reset | Ctrl+G | Go to line (from any stage) |
| F1 | Reference for the word at the caret | Ctrl+/ | Toggle comment |

Help ▸ Keyboard shortcuts lists them all, including the editor's own keys.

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
crates/mips-gui    the desktop app (egui): library "mips_gui" + binary "mips-sim"
crates/mips-cli    command-line runner, binary "mips-cli"
examples/          example programs (also available from File ▸ Examples)
docs/screenshots/  the screenshots above
design/            the workbench design: boards, mockups, specs and the plan
packaging/windows/ Inno Setup installer script and build-installer.ps1
DESIGN.md          architecture and exact semantics
CHANGELOG.md       release notes
LICENSE            MIT license
```

## Compatibility notes

- Memory map, syscall numbers and pseudo-instruction expansions follow MARS 4.5.
- Little-endian memory, as in MARS.
- Execution starts at the `main` label when one exists (configurable), otherwise
  at the start of `.text`.
- Division by zero does not raise an exception (HI and LO are left unchanged),
  matching MARS. The desktop app points it out with a warning in the Run
  stage; the command line stays silent, as before.
- Characters are bytes in Latin-1, as in MARS: `.asciiz "café"` stores one
  byte per character, and a character outside Latin-1 (such as an emoji) is
  an assembly error.
- Labels may be named after instructions (`b:`, `div:`), as in MARS. A label
  used where a number is expected (`li $t0, label`) is an error that points
  to `la`.

## License

MIT; see [LICENSE](LICENSE). The bundled IBM Plex fonts are under the SIL Open
Font License 1.1 ([crates/mips-gui/assets/fonts/OFL.txt](crates/mips-gui/assets/fonts/OFL.txt)).
