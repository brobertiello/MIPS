# MIPS Assembly Simulator — Design & Implementation Contract

A teaching-oriented MIPS32 simulator written in Rust: an IDE-style desktop app
(egui) for writing, assembling, stepping through and inspecting MIPS programs,
with a built-in reference. Syntax, memory map and syscalls follow **MARS**
(the simulator most courses use) so existing course material works unchanged.

This document is the contract between modules. Where it specifies behaviour,
implement exactly that; where it is silent, follow MARS, then the MIPS32
architecture manual, and note the choice in a comment.

---

## 1. Workspace layout and ownership

```
Cargo.toml                    workspace (shared)
DESIGN.md, README.md          shared
examples/*.asm                example programs ................ EXAMPLES agent
crates/mips-core/             engine, no GUI deps
  src/lib.rs                  shared
  src/isa/{mod,codec,disasm,registers}.rs   shared (real, done)
  src/isa/usage.rs            register read/write sets ........ PIPELINE agent
  src/layout.rs, exceptions.rs, program.rs, trace.rs,
  src/config.rs, memory.rs, io.rs           shared (real, done)
  src/cpu/mod.rs              shared (CpuState — real, done; EXEC agent may add methods)
  src/cpu/exec.rs (+ new files under src/cpu/) ................. EXEC agent
  src/machine.rs, src/history.rs ............................... EXEC agent
  src/syscalls/** , src/mmio.rs ................................ SYSCALL agent
  src/assembler/** ............................................. ASSEMBLER agent
  src/docs/** .................................................. DOCS agent
  src/pipeline/** .............................................. PIPELINE agent
  tests/** (integration tests) ................................. EXAMPLES agent
crates/mips-cli/** ............................................. EXAMPLES agent
crates/mips-gui/
  src/main.rs, document.rs, format.rs, theme.rs, panels/mod.rs   shared (real, done)
  src/app.rs, settings.rs (+ new shell files) .................. SHELL agent
  src/examples.rs .............................................. EXAMPLES agent
  src/panels/editor.rs, messages.rs ............................ EDITOR agent
  src/panels/text_segment.rs, inspector.rs, symbols.rs ......... EXECVIEW agent
  src/panels/registers.rs, memory.rs ........................... STATE agent
  src/panels/pipeline.rs ....................................... PIPELINE agent
  src/panels/reference.rs, console.rs, bitmap.rs, keyboard.rs .. DEVICES agent
```

**Rules for every implementer**

1. Only create/modify files you own. You may add new files inside directories
   you own (declare them from a file you own). Shared files are read-only to
   you: if one has a bug or lacks something you need, work around it and list
   the change you need in your final report (`shared_change_requests`).
2. Keep every public signature in the stubs you replace (other modules compile
   against them). You may add items.
3. No new crate dependencies (Cargo.toml files are shared). Available: `serde`
   everywhere; `eframe`/`egui` 0.36.2, `egui_extras` 0.36.2, `egui_dock` 0.21.1,
   `rfd` 0.17 in mips-gui. Use std for everything else (e.g. write your own
   tiny PRNG).
4. Everything must build with `cargo build --workspace` and pass
   `cargo test --workspace` with zero errors. Avoid warnings in your files.
5. Write unit tests for non-GUI logic.
6. Code style: rustfmt with the repo's `rustfmt.toml`. Run `rustfmt` only on
   your own files (`rustfmt --edition 2024 <file>`), never `cargo fmt` on the
   workspace.
7. **egui 0.36 API differs from older versions you may remember.** Verify every
   API against the sources in
   `C:\Users\brand\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\egui-0.36.2\`
   (also `eframe-0.36.2`, `egui_extras-0.36.2`, `egui_dock-0.21.1`, `epaint-0.36.2`).
   Known differences: `eframe::App` has `fn ui(&mut self, ui: &mut egui::Ui, frame)`
   (not `update(ctx)`); panels are `egui::Panel::top/bottom/left/right(id).show(ui, ..)`
   and `egui::CentralPanel::default().show(ui, ..)`; menus use
   `egui::MenuBar::new().ui(ui, ..)`; `ctx.global_style()`. Grep before you guess.
8. Commit your work in your worktree when done.

---

## 2. Architecture overview

```
 source text ──► assembler::assemble ──► Program ──► Machine::load
                                                    │
     GUI / CLI ◄── Machine { cpu, mem(+devices), console, input, sys, files,
                             history, trace, stats, status, breakpoints, events }
                     step()/run()/step_back()/push_input()/respond_dialog()
                     step_over_goal()/step_out_goal()/goal_reached()/is_executable()
```

**Messages for students.** Every message the engine produces for the
program's user (runtime errors, halt messages, `MachineEvent::Info` notes,
syscall errors) is shown by both front ends, so it never names a GUI menu
path such as "Settings > Self-modifying code": it names the setting or the
fix instead ("turn on self-modifying code"), and the CLI's help maps settings
to flags. Front ends may add their own hints (GUI tooltips, CLI help) that
name their own menus or flags.

* `isa` — instruction table `OPS` (real instructions only), `encode`, `decode`,
  `disassemble`, `field_layout`, register names. **Done.**
* `assembler` — text → `Program` (`program.rs`). Pseudo-instructions, macros,
  `.eqv`, `.include`.
* `machine` + `cpu::exec` — fetch/decode/execute, exceptions, interrupts,
  delay slots, undo history, trace, breakpoints.
* `syscalls` + `mmio` — MARS syscall services; keyboard/display device.
* `memory` — sparse little-endian memory, checked/unchecked accessors, undo
  journal. **Done.**
* `docs` — reference content for the GUI.
* `pipeline` — 5-stage timing model over the trace (for visualisation only;
  execution itself is functional, one instruction per step).

---

## 3. Memory map (layout.rs)

| Segment  | Range                     | Notes |
|----------|---------------------------|-------|
| reserved | `0x00000000-0x003fffff`   | any access → AdEL/AdES |
| .text    | `0x00400000-0x0fffffff`   | code; stores need *self-modifying code* |
| .extern  | `0x10000000-0x1000ffff`   | `.extern` symbols; `$gp` = `0x10008000` |
| .data    | `0x10010000-0x1003ffff`   | default data |
| heap     | `0x10040000-...`          | `sbrk` grows up |
| stack    | `... 0x7fffffff`          | `$sp` = `0x7fffeffc`, grows down |
| .ktext   | `0x80000000-0x8fffffff`   | exception handler at `0x80000180` |
| .kdata   | `0x90000000-0xfffeffff`   | |
| MMIO     | `0xffff0000-0xffffffff`   | keyboard/display regs at `0xffff0000-0xffff000f` |

Little-endian. Loads/stores must be naturally aligned (else AdEL/AdES with
BadVAddr). There are no privilege checks (user code may touch kernel segments),
as in MARS.

Address-error messages (MARS wording; `word` becomes `halfword` for 2-byte and
`doubleword` for 8-byte accesses; hints never name a GUI menu path, since the
CLI uses flags):
* misaligned load or instruction fetch: "fetch address not aligned on word boundary 0x10010002"
* misaligned store: "store address not aligned on word boundary 0x10010002"
* address below `0x00400000`: "address out of range 0x00000000"
* store into `.text`/`.ktext` with self-modifying code off: "store to text
  segment address 0x00400000 is not allowed (turn on self-modifying code)"

---

## 4. CPU semantics (EXEC agent)

### 4.1 State and reset
`CpuState::reset(entry)`: all GPRs 0 except `$sp=0x7fffeffc`, `$gp=0x10008000`;
`pc=entry`, `npc=entry+4`; CP0 Status = `0x0000ff11`; everything else 0.
Entry = `Program::entry_point(config.start_at_main)`.

### 4.2 Fetch
* PC not word-aligned or below `0x00400000` → AdEL exception (BadVAddr = PC;
  messages as in §3).
* An address is *executable* if the program has a `TextEntry` there, or
  self-modifying code is on and its memory page is mapped (in any segment; a
  zero word executes as `nop`), except that an all-zero word at the end of the
  user text counts as never written, so execution still drops off the end.
  `Machine::is_executable(addr)` (machine/goals.rs) implements this rule and
  is the single source of truth: fetch uses it, and so do the GUI's status
  bar and Instruction Inspector when they tell whether the next step will
  execute the word at the PC (alignment and range faults are separate).
  Instructions come from a decode cache that is refreshed when memory is
  edited from outside (debugger pokes) and when step-back restores code bytes.
* If not executable: if PC equals the end of the user text (one past the last
  `.text` word; or `TEXT_BASE` for an empty program) → `Halt::DroppedOff`;
  otherwise halt with a runtime error "attempt to execute non-instruction at 0x…"
  (never vectored).
* Word that does not decode → Reserved Instruction exception.

### 4.3 Control flow and delay slots
The CPU keeps `pc` and `npc` (address after `pc`).
* **Delay slots off (default):** taken branch/jump → `pc = target`,
  `npc = target+4`. Otherwise `pc = npc`, `npc += 4`. Linking instructions
  (`jal`, `jalr`, `bltzal`, `bgezal`) write `pc+4`.
* **Delay slots on:** taken → `pc = npc` (the delay slot), `npc = target`.
  Not taken → `pc = npc`, `npc += 4`. Linking writes `pc+8`. The instruction
  following *any* branch/jump (taken or not) executes with `in_delay_slot = true`.
* `bltzal`/`bgezal` link even when not taken (MIPS32).
* Branch target = `pc + 4 + (simm << 2)`; `j`/`jal` target =
  `((pc+4) & 0xf0000000) | (target << 2)`; `jr`/`jalr` target = register.
  `jr`/`jalr` to a misaligned address raises AdEL when fetched.

### 4.4 Integer instructions (notable rules)
* `add`, `addi`, `sub` trap on signed overflow (Overflow exception, destination
  unchanged); `addu`, `addiu`, `subu` never trap. `addiu` sign-extends.
* `andi`, `ori`, `xori` zero-extend; `lui rt, imm` → `imm << 16`.
* `slti` compares signed; `sltiu` sign-extends the immediate then compares unsigned.
* Shifts use `sa` or the low 5 bits of `rs`. `rotr`/`rotrv` rotate right.
* `mult`/`multu` → 64-bit product in HI:LO; `mul` (SPECIAL2) writes the low 32
  bits to `rd` (HI/LO unchanged... MIPS32 says UNPREDICTABLE; we leave them unchanged).
  `madd/maddu/msub/msubu` accumulate into HI:LO.
* `div`/`divu`: LO = quotient (truncating), HI = remainder. Division by zero:
  no exception, HI and LO unchanged (MARS). `div` of `0x80000000 / -1`: LO =
  `0x80000000`, HI = 0.
* `clz`/`clo` count leading zeros/ones of `rs`. `seb`/`seh` sign-extend
  byte/halfword of `rt`; `wsbh` swaps bytes within halfwords; `ext`/`ins` per MIPS32r2.
* `movn`/`movz` conditional on `rt`; `movf`/`movt` conditional on FP flag `cc`.
* Loads sign/zero-extend as named. `lwl`/`lwr`/`swl`/`swr` follow the
  **little-endian** MIPS32 definitions (so `ulw $t0, 0(a)` = `lwr $t0,0(a)` +
  `lwl $t0,3(a)`).
* `ll` loads and sets `ll_bit`; `sc` stores only if `ll_bit` is set and writes 1
  to `rt` on success, else 0. A successful `sc` consumes the link (clears
  `ll_bit`), so a second `sc` without a new `ll` fails; a failing `sc` still
  checks alignment (AdES). Exceptions, interrupts and `eret` clear `ll_bit`.
  (MARS has no link bit: its `sc` always succeeds.)
* Traps (`teq` … `tnei`): condition true → Trap exception.
* `break` → Breakpoint exception (message "break instruction executed (code N)").
* `syscall` → `syscalls::handle` (see §6); syscall errors always halt.
* `mfc0 rt, $n`: read CP0 reg n (unmodelled regs read 0). `mtc0 rt, $n`: write
  Status (12), EPC (14) fully; Cause (13) only bits 8–9 (software interrupts);
  BadVAddr (8) is read-only; other numbers are ignored. The software bits are
  latched in `cpu.cp0[22]` (CP0 22 is implementation-dependent and otherwise
  unmodelled: programs read it as 0 and cannot write it), so undo restores
  them with the rest of `CpuState`.
* `eret`: `pc = EPC`, `npc = EPC+4`, clear Status.EXL and `ll_bit`. No delay slot.

### 4.5 FPU
* IEEE-754 binary32/binary64 via Rust `f32`/`f64`. Doubles occupy even/odd
  pairs, low word in the even register. A double operand naming an odd
  register (only possible via raw `.word`) → Reserved Instruction.
* `round.w` rounds half to even; `trunc.w` toward zero; `ceil.w`; `floor.w`.
  `cvt.w.s`/`cvt.w.d` truncate toward zero, as MARS does (Java `(int)` cast;
  real MIPS would use the FCSR rounding mode, which is not modelled).
  `cvt.w.*`/`round.w.*` etc. with NaN, ±∞ or out-of-range results produce
  `0x7fffffff` (MIPS default "invalid" result).
* `c.eq/c.lt/c.le.{s,d} cc, fs, ft` set flag `cc` (false if either is NaN).
* `bc1t/bc1f cc, label` branch on flag `cc`. `movf.fmt/movt.fmt` on flag;
  `movz.fmt/movn.fmt` on GPR `rt`.
* `mtc1 rt, fs` / `mfc1 rt, fs` move raw bits. `lwc1/swc1` 32-bit, `ldc1/sdc1`
  64-bit (address must be 8-byte aligned; low word at the lower address, into
  the even register).
* No FP exceptions are raised. Arithmetic and conversion results that are NaN
  are stored as the canonical quiet NaN `0x7fc00000` (single) /
  `0x7ff8000000000000` (double), the values MARS shows (Java
  `floatToIntBits`), so results do not depend on the host FPU;
  `mov`/`abs`/`neg`/`mtc1`/`lwc1` keep raw bits.

### 4.6 Exceptions and interrupts
When an instruction raises an exception (an `Exception` value, see
`exceptions.rs`):
* **If the program has a kernel handler** (`Program::has_exception_handler()`,
  i.e. code assembled at `0x80000180`): set Cause.ExcCode, Cause.BD =
  `in_delay_slot`, EPC = `pc` (or `pc-4` when in a delay slot), BadVAddr for
  address errors, Status.EXL = 1; `pc = 0x80000180`; clear `ll_bit`; push
  `MachineEvent::ExceptionVectored`; `step()` returns `ExceptionTaken(cause)`.
  The faulting instruction's destination is not written.
* **Otherwise**: halt with `Halt::Error(RuntimeError)`, displayed as
  "Runtime exception at 0x<pc>: <message> [<MNEMONIC> - <description>]", e.g.
  "Runtime exception at 0x00400010: fetch address not aligned on word boundary
  0x10010002 [AdEL - address error on load or instruction fetch]" (messages as
  MARS, see §3). CP0 is still updated as for a handled exception (Cause
  ExcCode/BD, EPC, BadVAddr for address errors, Status.EXL; `ll_bit` cleared)
  but the PC is not changed, as MARS does, so the Coprocessor 0 tab explains
  the crash. Step-back restores CP0 with the rest of the state.

**Interrupts.** Before each step, Cause.IP7..2 (bits 10..15) and the
keyboard/display bits (8, 9) mirror `mem.devices.interrupt_lines()`
(software bits 8–9 latched by `mtc0` in `cp0[22]` are ORed in). Writing back a
Cause bit 8/9 that is currently driven by a device does not create a software
interrupt request. If a handler exists,
Status.IE = 1, Status.EXL = 0 and `(Cause.IP & Status.IM) != 0`, the step
takes the interrupt instead of executing an instruction: ExcCode = 0, EPC =
`pc` (BD rules as above), EXL = 1, `pc = 0x80000180`; `stats.interrupts += 1`;
returns `ExceptionTaken(Interrupt)`. Without a handler interrupts are ignored.

### 4.7 Stepping, undo and run (Machine API in machine.rs)
* `load(program)` / `reset()`: clear memory and reset the devices, copy text
  and data, `CpuState::reset(entry)`, fresh `SysState` (heap pointer, no
  random generators; generators are seeded from `config.random_seed` on first
  use, else from the clock, so unseeded runs differ), `files.close_all()`,
  clear console, input, history, trace, stats, `last_writes` and
  `dialog_response`; status `Ready`. Breakpoints are kept (those no longer on
  an instruction are dropped). `delay_slots`/`start_at_main`/`program_args`
  take effect here.
* **Program arguments** (MARS-compatible; `MachineConfig::program_args`):
  when non-empty, `load()`/`reset()` copy the strings (Latin-1 bytes, each
  NUL-terminated, in order) just below the initial stack pointer, then the
  NULL-terminated argv pointer array (word-aligned) below them, preceded by a
  word holding argc (as MARS and SPIM do); `$sp` points at the argc word and
  is 8-byte aligned, `$a0 = argc`, `$a1 = argv` (`$sp + 4`). The whole area
  is above the program's own stack. Without arguments `$a0`/`$a1` are 0 and
  `$sp = 0x7fffeffc` as usual. These writes bypass the undo journal, like the
  program image. GUI: the "Program arguments" field of the Settings window
  (split like a shell command line: spaces separate, quotes group); CLI:
  everything after `--` (§10).
* `step()`: if not `Ready` → `NotRunnable`. Otherwise: snapshot a
  `StepRecord { cpu, stats, status }`, `mem.begin_log()`, tick devices,
  check interrupts, fetch/decode/execute, `mem.end_log()` into the record,
  update `last_writes` (byte addresses), push an `ExecRecord` to the trace
  (instructions only, not interrupts), update `stats`, push the record to
  history (if `history_limit > 0`). A syscall that returns `NeedsInput` rolls
  the step back completely (`mem.end_log()` + `Memory::rollback`, which also
  undoes the step's device tick; registers incl. the Cause mirror, stats,
  console, input), sets `Status::WaitingForInput(req)`, records nothing
  (trace, history and `last_writes` unchanged) and returns `NeedsInput`; the
  syscall runs again, with a new tick, once input arrives, so the result is
  identical to having had the input buffered from the start.
* Halts: every halt (exit, exit2, dropping off, unhandled exception or
  reserved instruction, syscall error, fetch error, non-instruction) pushes
  exactly one `MachineEvent::Halted`. Halts that execute nothing (dropping
  off, non-instruction, fetch error without handler) are rolled back like a
  blocked syscall and not recorded, so the next step-back also undoes the
  last executed instruction.
* `step_back()`: pop a record and restore CPU, stats, status, memory/devices
  (`Memory::rollback`), syscall state, console length, push consumed input
  back (`InputBuffer::unread`), pop the trace entry (records it pushed out of
  the trace ring come back, for as many steps as the history holds), clear
  `dialog_response`. Keys typed into the keyboard device that had not reached
  the program stay queued, behind the keys the undone steps delivered.
  Works from `Halted` and from `WaitingForInput` (it undoes the step before
  the blocked one; status becomes what it was then, i.e. `Ready`).
* `run(n)`: repeat `step()` up to `n` times; before each step except the
  first, stop with `Breakpoint(pc)` if `pc` has a breakpoint. Return the first
  non-`Executed`/`ExceptionTaken` outcome mapped to `RunOutcome`.
* **Step Over / Step Out** (machine/goals.rs). `step_over_goal() ->
  Option<Goal>`: when the instruction at the PC is a call (any linking
  instruction: `jal`, `jalr`, `bal`/`bgezal`/`bltzal`) it returns
  `Goal::Return { addr: pc + 4 (pc + 8 with delay slots), sp: $sp }`, else
  `None` and Step Over is a plain `step()`. `step_out_goal() -> Goal` is
  `Goal::Out { depth: 0 }`. A front end calls `goal_reached(&mut goal)`
  before executing each instruction (exactly once per instruction) and stops
  *before* that instruction when it returns true. `Return` is reached when
  `pc == addr`, not in a delay slot, and `$sp >= sp` (a deeper recursive
  activation returning to the same address has a smaller `$sp` and does not
  stop). `Out` counts linking instructions (+1) and `jr $ra` (−1); the
  `jr $ra` at depth 0 turns it into a `Return` goal for its target, so
  execution stops in the caller just after the call, with the frame popped
  (in `main`, which no call entered, Step Out runs on like Run). Breakpoints
  still stop these commands (checked as in `run`, before every instruction
  except the first), and so do halts and input waits; the GUI binds them to
  F10 (Step Over) and F11 (Step Out).
* `push_input(text)`: append to `input`; if waiting on a console read, become
  `Ready`. `respond_dialog(r)`: store in `dialog_response`, become `Ready`.
  `end_input()`: `files.set_stdin_eof(true)` (no more input will arrive, see
  §6) and, if waiting on a console read, become `Ready`; batch front ends
  (the CLI) call it when their input is exhausted.
* Defaults (`MachineConfig`): `history_limit` 50,000 steps (measured ~0.7 KB
  each, up to ~0.8 KB for MMIO steps: ≈35–40 MB when full; 0 disables undo;
  the GUI caps the setting at 1,000,000), `trace_capacity` 512.
* Performance target: ≥ 5 million simple instructions/second in release
  builds with history on (`cargo test --release -p mips-core --lib --
  --ignored --nocapture benchmark`).

---

## 5. Assembler (ASSEMBLER agent)

Public API is in `assembler/mod.rs` (`assemble`, `AsmOptions`,
`pseudo_mnemonics`, `directive_names`). Two passes: pass 1 parses, expands
macros/`.eqv`, sizes every statement and assigns addresses; pass 2 evaluates
operands and encodes with `isa::encode`. Report **all** errors (continue after
a bad statement), sorted by location, each with line and (when possible) column.

### 5.1 Lexical
* Comments start with `#`. Statements end at end of line (no `;` separators).
* Labels: `name:` (identifier `[A-Za-z_.$][A-Za-z0-9_.$]*`, case-sensitive),
  several per line allowed, may stand alone on a line. A label may start with
  `$` if it is not a register name (operands then refer to it by that name).
  A label may not be a register name ("'$t0' is a register name and can't be
  used as a label"), a directive or an `.eqv` name. As in MARS, a label may be
  named after an instruction or pseudo-instruction mnemonic in any case
  (`b:`, `B:`, `abs:`, `div:`, `A:`): the `:` makes it a label, and operands
  refer to it by that name (`b b` branches to the label `b`). Duplicates →
  error.
* Like MARS, commas between operands may be omitted where unambiguous
  (`add $t0 $t1 $t2`, `.word 1 2 3`). A `+`/`-` written against a number but
  separated by whitespace from a preceding literal starts a new value
  (`.word 1 -2` is two words, as in MARS); `1 - 2`, `1-2` and `label -2` stay
  expressions.
* Mnemonics and directives are case-insensitive. Registers: see
  `isa::registers::parse_gpr/parse_fpr/parse_cp0` (`$` required).
* Integers: decimal, `0x` hex, `0b` binary, leading `-`/`+`; character
  literals `'a'`, `'\n'`, `'\t'`, `'\r'`, `'\0'`, `'\\'`, `'\''`, `'"'`.
  Hex literals up to `0xffffffff` are accepted where 32-bit values are.
* **Characters are bytes in Latin-1**, as in MARS: a character literal is
  its code 0..255 (`'é'` = 233) and `.ascii`/`.asciiz` store one byte per
  character. A character above U+00FF in a string or character literal is an
  assembly error. (Run-time text follows the same rule, §6.2.)
* Floats (`.float`, `.double`, `li.s`, `li.d`): `1.5`, `-2.0e-3`, `3`, `inf`, `nan`.
  A literal outside the single (`.float`, `li.s`) or double (`.double`,
  `li.d`) range is an error; only `inf`/`-inf` give Infinity.
* Strings: `"..."` with escapes `\n \t \r \0 \\ \" \'` and `\xHH`.
* Constant expressions: `+ - * / % << >> & | ^ ~`, unary `-`, parentheses,
  over integers, char literals, `.eqv` names, and labels (labels evaluate to
  their address in pass 2). Any operand that mentions a label is sized with
  the long (full 32-bit) expansion in pass 1.
* **A label is an address, not an integer immediate.** Where an instruction
  expects an integer immediate (`li $t1, len`, `addi $t2, $zero, label`,
  `ori … label`, and the extended forms of §5.5), an expression whose value
  is an address is an error: "'len' is a label (an address): use la to load
  its address, or lw to load the word stored there". A difference of two
  labels (`end - start`) is a constant and stays allowed. Labels remain
  valid where an address is meant: `la`, load/store address operands, branch
  and jump targets, and data directives (`.word label`).

### 5.2 Directives
| Directive | Meaning |
|---|---|
| `.text [addr]` | switch to user text (default `0x00400000`; resumes where it left off) |
| `.data [addr]` | switch to data (default `0x10010000`) |
| `.ktext [addr]` | kernel text (default `0x80000000`) |
| `.kdata [addr]` | kernel data (default `0x90000000`) |
| `.word v, …` | 32-bit values; values may be labels/expressions; `v:n` repeats `v` n times |
| `.half v, …` | 16-bit (range −32768..65535) |
| `.byte v, …` | 8-bit (range −128..255), char literals allowed |
| `.float f, …` / `.double f, …` | IEEE values (`v:n` allowed) |
| `.ascii "s", …` | bytes, no terminator |
| `.asciiz "s", …` | bytes + NUL after each string (`.asciz` is an alias) |
| `.space n` | n zero bytes |
| `.align n` | align to 2ⁿ (n = 0..3). `.align 0` turns off automatic alignment until the next segment directive. In `.text`/`.ktext` the padding is `nop` words (`TextEntry`s with word 0) |
| `.globl sym, …` / `.global` | mark global (warn if never defined) |
| `.extern sym size` | reserve `size` bytes (≥ 1) in `.extern` (word aligned, from `0x10000000`; error when the 64 KiB area is full) and define `sym` as a **global** label |
| `.eqv NAME text` | token substitution of `NAME` by `text` from here on (redefinition → error) |
| `.macro name [(]%a, %b[)]` … `.end_macro` | macro definition (see 5.4) |
| `.include "file"` | insert file contents (path relative to the including file / `base_dir`) |
| `.set …` | accepted and ignored (e.g. `.set noreorder`) |

Automatic alignment: `.half` → 2, `.word`/`.float` → 4, `.double` → 8 bytes.
Labels defined since the last emitted byte bind to the aligned address.
In `.text`/`.ktext` only instructions and `.word` (raw instruction words,
emitted as `TextEntry`s) are allowed; other data directives there → error.
Instructions in a data segment → error. Unknown directive → error.
`.ent`, `.end`, `.frame`, `.mask`, `.fmask`, `.type`, `.size`, `.section`
→ ignored with a warning (also when their operands contain characters the
lexer rejects, e.g. `.type main, @function`); they are listed by
`ignored_directive_names()`, not by `directive_names()`. A directive written
as a label (`.data:`) is an error ("… is a directive, not a label - remove the
':' after it"); a segment directive written that way still switches segment,
so no follow-up errors are reported.

**Limits** (exceeding one is an error, so runaway macros or huge programs
cannot hang the app): macro nesting depth 32; at most 250,000 lines produced
by all macro expansions together; at most 64 MiB of initialised data
(`.space` does not count) and 4 MiB of code per program.

### 5.3 Real instructions
Operands follow `isa::Syntax` for each op. Immediate ranges: `ImmKind::Signed`
−32768..32767, `ImmKind::Unsigned` 0..65535, `sa`/`pos` 0..31, `size` 1..32
(with `pos+size ≤ 32`), cc 0..7, syscall/break code 0..0xfffff. Branch
displacement must fit 16 bits (in words) and `j`/`jal` targets must be in the
same 256 MB region, else error. Double-precision operands must be even
registers (`Op::even_fpr_mask`), else error.

Accepted **alternate forms of real instructions** (allowed even when pseudo-
instructions are disabled):
`jalr $rs` (= `jalr $ra, $rs`), `bc1t label`/`bc1f label` (cc 0),
`c.eq.s $fs, $ft` etc. (cc 0), `movf $rd, $rs` / `movt` (cc 0),
`movf.s $fd, $fs` etc. (cc 0), `syscall`/`break` without code,
`lw $t0, ($t1)` (offset 0), `lw $t0, 8` (absolute address that fits 16 bits:
base `$zero`). `nop` is also accepted with pseudo-instructions off: it is the
word 0 (`sll $zero, $zero, 0`), a basic instruction in MARS.

### 5.4 Macros
MARS semantics. `.macro name` (no params), `.macro name(%a, %b)` or
`.macro name %a, %b`. Invoked as `name(x, y)` or `name x, y`. Parameters are
substituted textually inside the body. Labels defined in the body are renamed
per expansion to `label_M<n>` (n = global expansion counter) along with their
uses inside the body. Macros may call other macros (depth limit 32); they may
be overloaded by parameter count. A macro must be defined before use.
Expanded statements get the `SourceLoc` of the invocation line; error messages
inside expansions say "in expansion of macro `name`".

### 5.5 Pseudo-instructions
`$at` is the scratch register. `hi(x)`/`lo(x)` = upper/lower 16 bits of x;
`hiadj(x)` = `(x + 0x8000) >> 16` (for a following sign-extended offset);
`li32 $at, x` = `lui $at, hi(x)` + `ori $at, $at, lo(x)`. `li $r, imm` means
the `li` expansion below. With delay slots enabled, every *internal* branch in
an expansion is followed by a `nop`, and offsets account for it.

| Pseudo | Expansion |
|---|---|
| `nop` | `sll $zero, $zero, 0` |
| `move $rd, $rs` | `addu $rd, $zero, $rs` |
| `li $rt, imm` | fits −32768..32767: `addiu $rt, $zero, imm`; fits 0..65535: `ori $rt, $zero, imm`; else `lui $at, hi(imm)` + `ori $rt, $at, lo(imm)` |
| `la $rt, label[+k]` | `lui $at, hi(a)` + `ori $rt, $at, lo(a)` |
| `la $rt, imm($rs)` / `la $rt, ($rs)` | `addi $rt, $rs, imm` (if 16-bit), else `li32 $at, imm` + `add $rt, $rs, $at` |
| `la $rt, label[+k]($rs)` | `li32 $at, a` + `add $rt, $rs, $at` |
| `la $rt, imm` | same as `li` |
| `li.s $fd, f` | `li32 $at, bits(f)` + `mtc1 $at, $fd` |
| `li.d $fd, d` | `li32 $at, low(d)` + `mtc1 $at, $fd` + `li32 $at, high(d)` + `mtc1 $at, $fd+1` |
| `neg $rd, $rs` / `negu` | `sub $rd, $zero, $rs` / `subu …` |
| `not $rd, $rs` | `nor $rd, $rs, $zero` |
| `abs $rd, $rs` | `sra $at, $rs, 31` + `xor $rd, $at, $rs` + `subu $rd, $rd, $at` |
| `addi/addiu/slti/sltiu $rt, $rs, imm` out of 16-bit signed range | `li32 $at, imm` + `add/addu/slt/sltu $rt, $rs, $at` |
| `andi/ori/xori $rt, $rs, imm` out of 0..65535 | `li32 $at, imm` + `and/or/xor $rt, $rs, $at` |
| `addi/addiu/andi/ori/xori/subi/subiu $rt, imm` (2 operands) | same as `op $rt, $rt, imm` |
| `subi $rt, $rs, imm` / `subiu` | `addi`/`addiu $rt, $rs, -imm` if `-imm` fits, else `li32 $at, imm` + `sub`/`subu` |
| `add/addu/sub/subu/and/or/xor/nor/slt/sltu $rd, $rs, imm` | `add`→`addi`, `addu`→`addiu`, `sub`→`addi -imm`, `subu`→`addiu -imm`, `and/or/xor`→`andi/ori/xori`, `slt`→`slti`, `sltu`→`sltiu` when the immediate fits; otherwise (and always for `nor`) `li $at, imm` + R-form with `$at` |
| `mul $rd, $rs, imm` | `li $at, imm` + `mul $rd, $rs, $at` |
| `mulu $rd, $rs, $rt\|imm` | (`li $at, imm` +) `multu $rs, $rt` + `mflo $rd` |
| `mulo $rd, $rs, $rt\|imm` | (`li $at, imm`) `mult $rs, $rt` + `mfhi $at` + `mflo $rd` + `sra $rd, $rd, 31` + `beq $at, $rd, +1` + `break` + `mflo $rd` |
| `mulou $rd, $rs, $rt\|imm` | (`li $at, imm`) `multu $rs, $rt` + `mfhi $at` + `beq $at, $zero, +1` + `break` + `mflo $rd` |
| `div $rd, $rs, $rt` / `divu` | `bne $rt, $zero, +1` + `break` + `div $rs, $rt` + `mflo $rd` |
| `div $rd, $rs, imm` / `divu` | `li $at, imm` + `div $rs, $at` + `mflo $rd` (imm 0 → error) |
| `rem $rd, $rs, $rt` / `remu` | `bne $rt, $zero, +1` + `break` + `div`/`divu $rs, $rt` + `mfhi $rd` |
| `rem $rd, $rs, imm` / `remu` | `li $at, imm` + `div`/`divu $rs, $at` + `mfhi $rd` |
| `seq $rd, $rs, $rt` | `subu $rd, $rs, $rt` + `sltiu $rd, $rd, 1` |
| `sne $rd, $rs, $rt` | `subu $rd, $rs, $rt` + `sltu $rd, $zero, $rd` |
| `sge` / `sgeu` | `slt`/`sltu $rd, $rs, $rt` + `xori $rd, $rd, 1` |
| `sgt` / `sgtu` | `slt`/`sltu $rd, $rt, $rs` |
| `sle` / `sleu` | `slt`/`sltu $rd, $rt, $rs` + `xori $rd, $rd, 1` |
| `seq…sleu $rd, $rs, imm` | `li $at, imm` + the register form with `$at` as `$rt` |
| `b label` | `beq $zero, $zero, label` |
| `bal label` | `bgezal $zero, label` |
| `beqz $rs, label` / `bnez` | `beq`/`bne $rs, $zero, label` |
| `beq/bne $rs, imm, label` | `li $at, imm` + `beq`/`bne $rs, $at, label` |
| `blt $rs, $rt, label` / `bltu` | `slt`/`sltu $at, $rs, $rt` + `bne $at, $zero, label` |
| `bgt` / `bgtu` | `slt`/`sltu $at, $rt, $rs` + `bne $at, $zero, label` |
| `ble` / `bleu` | `slt`/`sltu $at, $rt, $rs` + `beq $at, $zero, label` |
| `bge` / `bgeu` | `slt`/`sltu $at, $rs, $rt` + `beq $at, $zero, label` |
| `blt…bgeu $rs, imm, label` | `li $at, imm` + the register form with `$at` as `$rt` |
| `rol $rd, $rt, $rs` | `subu $at, $zero, $rs` + `rotrv $rd, $rt, $at` |
| `rol $rd, $rt, sa` | `rotr $rd, $rt, (32-sa) & 31` |
| `ror $rd, $rt, $rs` / `ror $rd, $rt, sa` | `rotrv` / `rotr` |
| load/store `op $rt, addr` (all of `lb lbu lh lhu lw lwl lwr ll sb sh sw swl swr sc lwc1 swc1 ldc1 sdc1`) | `imm16($rs)`: real; `imm32` / `label[+k]`: `lui $at, hiadj(a)` + `op $rt, lo(a)($at)`; `imm32($rs)` / `label[+k]($rs)`: `lui $at, hiadj(a)` + `addu $at, $at, $rs` + `op $rt, lo(a)($at)` |
| `l.s / s.s / l.d / s.d $ft, addr` | aliases of `lwc1 / swc1 / ldc1 / sdc1` (all address forms) |
| `ulw $rt, addr` | `lwr $rt, 0(b)` + `lwl $rt, 3(b)` (b = addr; for label/imm32 forms first `la $at, addr` and use `0($at)`/`3($at)`; if b is `$rt`, first `addiu $at, b, off` and use `0($at)`/`3($at)`; `$rt` = `$at` when the address needs `$at` → error) |
| `usw $rt, addr` | `swr $rt, 0(b)` + `swl $rt, 3(b)` (`$rt` = `$at` with a label/imm32/large-offset address → error) |
| `ulh $rt, addr` / `ulhu` | `lb`/`lbu $at, 1(b)` + `lbu $rt, 0(b)` + `sll $at, $at, 8` + `or $rt, $rt, $at` (if b is `$at`, load `$rt` first; `$rt` = `$at` → error) |
| `ush $rt, addr` | `sb $rt, 0(b)` + `rotr $rt, $rt, 8` + `sb $rt, 1(b)` + `rotr $rt, $rt, 24` (if b is `$rt`, rotating would move the base: `sb $rt, 0(b)` + `srl $at, $rt, 8` + `sb $at, 1(b)`; `$rt` = `$at` with base `$at` → error) |
| `ld $rt, addr` / `sd` | two `lw`/`sw`: `$rt` from `addr`, `$rt+1` from `addr+4` (if base = `$rt`, load `$rt+1` first; `$rt` = `$ra` → error) |
| `mfc1.d $rt, $fs` / `mtc1.d` | `mfc1 $rt, $fs` + `mfc1 $rt+1, $fs+1` (fs even) |

`pseudo_mnemonics()` must list exactly the pseudo mnemonics accepted. With
`allow_pseudo = false`, any pseudo-instruction or extended form except `nop`
→ error "pseudo-instruction … not allowed (turn on pseudo-instructions)".

### 5.6 Output
`Program` (program.rs): `files[0]` is the main file; `text` sorted by address,
one `TextEntry` per word with `source` = the statement text (labels and
comment removed, whitespace collapsed, operands separated by `", "`, after
`.eqv`/macro substitution) and `expansion_index/len`; `data` chunks;
`symbols` sorted by address then name (labels only, including `.extern`);
`data_items` (below); `diagnostics` = warnings.

`data_items`: one `DataItem { addr, kind: DataKind, size, labels, loc }` per
data declaration in `.data`/`.kdata`/`.extern`, sorted by address: every
`.byte`, `.half`, `.word`, `.float`, `.double`, `.ascii`, `.asciiz`
(`.asciz`), `.space` and `.extern` statement. `addr` is after automatic
alignment, `size` the bytes the statement occupies (for `.asciiz` including
every NUL; for `.space`/`.extern` the reserved bytes, which have no `data`
chunk), `labels` the labels bound to `addr` by this declaration (possibly
none), `loc` the statement's location. `Program::data_item_at(addr)` finds
the declaration containing an address, and `Program::data_ranges()` returns
the merged `[start, end)` ranges covered by declarations and data chunks
(initialised data *and* `.space`/`.extern` areas). Views that show variables
"as declared" (the GUI's Labels & Variables panel, §9.3) and data exports
(§9.1) are built on these, reading the *current* bytes from memory.

`assemble(src, opts)` returns the `Program` or every diagnostic (errors and
warnings, sorted by location). `assemble_report(src, opts)` returns an
`AsmReport { program: Option<Program>, diagnostics, files }`: the same, plus
the source-file list (index = `SourceLoc::file`) even when assembly failed,
so front ends can name `.include`d files in error messages.

---

## 6. Syscalls (SYSCALL agent)

Service in `$v0`. Unless stated, results go in `$v0`. Console output via
`m.console` (call `rec.note_console(m.console.len())` first). Consumed input
via `rec.note_input(..)`; echo consumed console input into the console when
`config.echo_input` (the echoed text is part of the console length restored on
undo). Syscall state changes via `rec.note_sys(&m.sys)` first. A syscall that
needs input must return `NeedsInput(req)` **before changing anything**.

| # | Name | Behaviour |
|---|---|---|
| 1 | print_int | print `$a0` as signed decimal |
| 2 | print_float | print `$f12` (single) — Java `Float.toString` style (see below) |
| 3 | print_double | print `$f12/$f13` (double) — Java `Double.toString` style |
| 4 | print_string | print NUL-terminated string at `$a0` (error if not terminated within 1 MiB or address invalid) |
| 5 | read_int | read a line; trimmed decimal (optional sign) or `0x` hex → `$v0`; invalid → runtime error "invalid integer input" |
| 6 | read_float | read a line → `$f0` |
| 7 | read_double | read a line → `$f0/$f1` |
| 8 | read_string | `$a0` buffer, `$a1` = n: consume one line; store at most n−1 chars, including the `'\n'` if it fits, then NUL. n = 1 → only NUL; n < 1 → nothing |
| 9 | sbrk | `$a0` bytes (≥ 0, else error) → `$v0` = old heap pointer; heap pointer advances by `$a0` rounded up to a multiple of 4 (error if it would pass the stack region, `HEAP_LIMIT`) |
| 10 | exit | `Exit(0)` |
| 11 | print_char | low byte of `$a0` |
| 12 | read_char | next input char → `$v0` (request `ReadChar`) |
| 13 | open | `$a0` path, `$a1` flags (0 read, 1 write/create/truncate, 9 append/create) → fd ≥ 3 or −1 (at most 29 files open). Relative paths resolve against `config.working_dir`. `config.file_io = false` → −1 |
| 14 | read | `$a0` fd, `$a1` buf, `$a2` max → bytes read, 0 at EOF, −1 on error. fd 0 reads console input up to and including `'\n'` or `max` bytes (`ReadFile`) |
| 15 | write | `$a0` fd, `$a1` buf, `$a2` len (≤ 16 MiB, else error) → bytes written or −1; fd 1 and 2 print to the console |
| 16 | close | `$a0` fd |
| 17 | exit2 | `Exit($a0)` |
| 30 | time | ms since Unix epoch: low word → `$a0`, high → `$a1` |
| 31 | midi out | no sound; returns immediately |
| 32 | sleep | `Sleep($a0 ms)` |
| 33 | midi out sync | no sound; `Sleep($a1 ms)` (duration; 1000 ms when negative, as MARS) |
| 34 | print hex | `$a0` as `0x%08x` |
| 35 | print binary | `$a0` as 32 binary digits |
| 36 | print unsigned | `$a0` as unsigned decimal |
| 40 | set seed | generator `$a0`, seed `$a1` |
| 41 | random int | generator `$a0` → `$a0` (any 32-bit) |
| 42 | random int range | generator `$a0`, upper `$a1` (> 0, else error) → `$a0` in `[0, $a1)` |
| 43 | random float | → `$f0` in [0, 1) |
| 44 | random double | → `$f0/$f1` in [0, 1) |
| 50 | ConfirmDialog | `$a0` msg → `$a0` = 0 yes, 1 no, 2 cancel |
| 51 | InputDialogInt | `$a0` msg → `$a0` value, `$a1` status (0 OK, −1 unparsable, −2 cancel, −3 empty) |
| 52 | InputDialogFloat | → `$f0`, `$a1` status |
| 53 | InputDialogDouble | → `$f0/$f1`, `$a1` status |
| 54 | InputDialogString | `$a0` msg, `$a1` buf, `$a2` max → `$a1` status (0 OK, −2 cancel, −3 empty, −4 too long: truncated to max−1) ; stores string + NUL (no newline) |
| 55 | MessageDialog | `$a0` msg, `$a1` kind (0 error, 1 info, 2 warning, 3 question, else plain) |
| 56–59 | MessageDialogInt/Float/Double/String | `$a0` msg + value in `$a1` (int) / `$f12` (float) / `$f12` (double) / `$a1` (string address) |

Anything else → error "invalid or unimplemented syscall service N".
Text services follow §6.2 (Latin-1 bytes).
Random generators: one per id, independent, a bit-exact `java.util.Random`
(48-bit LCG) so a program seeded with syscall 40 prints the same numbers as
in MARS. An unseeded generator is seeded on first use from
`config.random_seed` (mixed with the id) or, without a seed, from clock
entropy captured when the `SysState` was created (each load/reset). They are
held in `SysState` so undo restores them.

File-syscall failures return −1 (as MARS) and push a `MachineEvent::Info`
explaining why; file effects are not undoable.

**End of input** (`FileTable::set_stdin_eof(true)`, normally via
`Machine::end_input()`; the GUI never sets it): console reads no longer wait.
A final line without `'\n'` counts as a line; `read` on fd 0 returns 0;
`read_string` stores an empty string; `read_int`/`read_float`/`read_double`/
`read_char` halt with "…: end of input reached (no more input to read)".

**Java-style float text** (`2`/`3`/`57`/`58`): NaN → `NaN`, ±∞ → `Infinity`
/`-Infinity`; if `1e-3 ≤ |x| < 1e7` print shortest round-trip decimal with
at least one digit after the point (`1.0`, `0.1`, `123.456`); otherwise
`d.dddE±n` style with shortest digits (`1.0E7`, `1.234E-5`, `-3.4028235E38`).
Zero → `0.0` / `-0.0`. Among decimals of the shortest length the closest is
printed, with exact ties going to the even last digit, as Java does
(`1234567.25f` → `1234567.2`). Reading floats (6, 7, 52, 53) also accepts Java
hexadecimal literals such as `0x1.8p1`. For 51–53 a status of −3 means a
zero-length answer only; an answer of blanks gives −1.

### 6.1 Keyboard & display MMIO (mmio.rs)
* `0xffff0000` receiver control: bit 0 ready (read-only), bit 1 interrupt enable (rw).
* `0xffff0004` receiver data: low byte = key; reading clears ready.
* `0xffff0008` transmitter control: bit 0 ready (read-only), bit 1 interrupt enable (rw).
* `0xffff000c` transmitter data: writing the low byte appends that char
  (Latin-1) to the display (`'\x0c'` form feed clears it) and makes the
  transmitter not-ready for 5 instructions (ticks). A char written while the
  transmitter is busy is still shown (MARS would drop the pending one) and
  restarts the delay. The display keeps the most recent text only (at most
  64 KiB).
* Typed keys queue (`push_key`); when the receiver is empty, a tick moves the
  next queued key into it and sets ready.
* `interrupt_lines()`: bit 8 while (rx ready && rx IE); bit 9 when the
  transmitter became ready while tx IE is set, until the program next writes
  the transmitter data or control register.
* Only an access that includes byte 0 of a register has side effects (MARS
  reacts to the register's own address): `sb`/`sh` to `0xffff000d`–`0xffff000f`
  only change the stored value (nothing is printed, the transmitter stays
  ready), and reading bytes 1–3 of receiver data does not consume the key.
* The undo record of a display write stores only the display length (or the
  old buffer on a form feed / trim), never a copy of the whole text.

### 6.2 Text encoding and the console
* **Latin-1.** Characters are bytes, as in MARS (§5.1). `print_string` (4),
  `print_char` (11), `write` (15) to fd 1–2 and the dialog services decode
  each byte as one Latin-1 character (byte 0xe9 shows `é`). Console input
  consumed by `read_string` (8), `read_char` (12) and `read` (14) on fd 0,
  and the answer of InputDialogString (54), is encoded to Latin-1, one byte
  per character; a character above U+00FF becomes `'?'` (63). Program
  arguments are stored the same way (§4.7). Files are read and written as
  raw bytes.
* **Console retention.** `io::Console` keeps at most 4 MiB of text; when
  more is written the oldest text is dropped (`dropped_bytes() -> usize`
  says how much). `Console::len()` and `truncate()` work on the *logical*
  length (dropped + retained), so undo (which restores a length) stays exact;
  truncating below the dropped point clears the retained text. Front ends
  show a note "N earlier bytes not shown" above the retained text.

---

## 7. Docs (DOCS agent)

Fill every function in `docs/mod.rs`. Required coverage (unit-test it):
* `instr_doc(op)` for **every** `Op` (`doc.op == op`), with all fields filled.
  `operation` uses the placeholders listed in the stub and must be correct.
  `render_operation` substitutes register names (`$t0`, `$f2`), immediates
  (decimal; hex for unsigned), `{label}` → target address `0x…`.
* `pseudo_docs()`: every form in §5.5 (one entry per distinct operand form),
  using exactly those expansions.
* `directive_docs()`: every directive in §5.2.
* `syscall_docs()`: every service in §6.
* `gpr_docs()` (32 GPRs + hi, lo, pc), `fpr_docs()`, `cp0_docs()` with bit layouts.
* `gpr_docs()` etc. give each register's conventional use; `preserved` is
  true when the value survives a call, and `RegisterDoc::convention()` is
  `Some(true)` (callee-saved), `Some(false)` (caller-saved) or `None` for
  registers outside the convention (`$zero`, `$k0`, `$k1`, `pc`, CP0): views
  show no "preserved" verdict for `None`.
* `topics()`: at least these ids, written for beginners with examples:
  `getting-started` (using this simulator: edit, assemble F3, run F5, step F7,
  Step Over F10, Step Out F11, step back F8, breakpoints F9, panels including
  Labels & Variables, program arguments), `program-structure`,
  `registers-and-conventions`, `memory-layout`, `instruction-formats`,
  `number-representation`, `pseudo-instructions`, `branches-and-loops`,
  `functions-and-the-stack`, `arrays-and-strings`, `syscalls-and-io`,
  `floating-point`, `exceptions-and-interrupts`, `memory-mapped-io`,
  `pipelining`, `delay-slots`, `macros-and-eqv`, `debugging-tips` (Step
  Over/Step Out, Labels & Variables, program arguments, the assembler
  messages students meet). Menu paths in topics are bold and must exist
  (`MENU_PATHS` in the docs tests is a snapshot of the menus).

---

## 8. Pipeline model (PIPELINE agent)

`isa/usage.rs`: `reg_usage(&Instr) -> RegUsage { reads, writes }` over a `Reg`
enum (`Gpr`, `Fpr`, `Hi`, `Lo`, `Fcc`); `$zero` is never a dependency. The
destination of a conditional move (`movn`/`movz`/`movf`/`movt` and their
`.fmt` forms) is not a read: a false condition just suppresses the write.
`pipeline/`: `simulate(&[ExecRecord], &PipelineConfig) -> PipelineTimeline`;
`simulate_from(records, config, first_cycle)` numbers the same timeline from
a later cycle. The Pipeline panel numbers the replayed trace window from its
oldest record's `seq + 1` and says when older instructions were dropped from
the trace.
Classic textbook 5-stage pipeline (IF ID EX MEM WB), one instruction issued per
cycle from the executed stream, register file written in the first half of a
cycle and read in the second:
* Forwarding on: ALU→ALU no stall; load-use 1 stall; a branch resolved in ID
  that needs a value from the immediately preceding ALU instruction stalls 1,
  from a preceding load stalls 2.
* Forwarding off: the consumer reads its registers in its last ID cycle, which
  may not precede the producer's WB.
* The hazard detection unit sits in ID: a stalled instruction is held in ID
  and each stall cycle sends a bubble into EX (load-use likewise); branches
  resolved in ID resolve in their last ID cycle.
* Control: predict not-taken; a taken branch/jump costs 1 squashed slot when
  resolved in ID, 2 when resolved in EX (`branch_in_id`). With delay slots on,
  the delay-slot instruction fills the first slot.
* Report per-instruction stage cycles, stalls, squashed slots, forwarding
  paths (from-stage → to-stage, register), hazard descriptions, totals
  (cycles, CPI, stalls, flushes).
The GUI panel draws the classic instruction × cycle diagram for the last N
trace records, a "this cycle" snapshot of the 5 stages, hazard list, legend
and statistics, with toggles for forwarding and branch stage
(`settings.pipeline`). The machine's `config.delay_slots` decides delay slots.

---

## 9. GUI

Single window, IDE-style, built with egui + egui_dock (tabs can be dragged,
split, undocked). Default layout (`app::default_layout`): left = Editor |
Text Segment, below it Console | Messages | Pipeline; right = Registers, then
Memory | Labels & Variables, then Instruction Inspector | Reference | Bitmap
Display | Keyboard & Display.

### 9.1 Shell (SHELL agent): app.rs, settings.rs, new files (e.g. `toolbar.rs`, `dialogs.rs`, `export.rs`, `settings_ui.rs`)
* **Menu bar**: File (New, Open…, Open Recent ▸, Examples ▸ by category,
  Save, Save As…, Export ▸ [text segment as hex / binary text / raw bytes,
  data segment dump, listing, Memory range…, Registers…], Exit); Edit
  (Undo/Redo via editor, Find, Replace, Go to line); Run (Assemble F3,
  Run/Continue F5, Pause F6, Step F7, Step Over F10, Step Out F11, Step Back
  F8, Reset F12, Toggle Breakpoint F9, Run to Cursor, Breakpoints…, Clear All
  Breakpoints, Speed ▸); View (toggle/focus each panel, Statistics…, Reset
  layout, theme, font size +/−); Settings (common toggles, All settings…);
  Help (Getting started, Reference, Keyboard shortcuts, About).
  * Run ▸ Breakpoints… opens a window listing every breakpoint (address,
    label, source line) with go-to and remove.
  * View ▸ Statistics… opens a window with the instruction counts of
    `machine.stats` by category, with percentages, and the pipeline model's
    cycles per instruction.
  * Data exports (data segment dump) cover `Program::data_ranges()` (plus
    the heap allocated with sbrk and the stack in use) and read the
    *current* bytes from memory, so `.space` buffers and values written at
    run time are included; Export ▸ Memory range… saves any address range
    (bounds given as addresses, labels or registers; prefilled with the rows
    the Memory panel shows) as a hex + ASCII dump, words or raw bytes, and
    Export ▸ Registers… the current value of every register. The state
    exports need an assembled program.
* **Toolbar** under the menu: Assemble, Run, Pause, Step, Step Over, Step
  Out, Step Back, Reset, speed control (presets 1, 2, 5, 10, 30, 100, 1 000,
  10 000 instr/s, Max), delay-slot indicator/toggle, breakpoint counter
  (click → Breakpoints window), current status chip.
* **Status bar**: status (Idle / Ready / Running / Paused at breakpoint /
  Waiting for input / Finished (exit code) / Error) colour-coded, PC, current
  instruction (disassembled; whether the PC holds something the CPU will
  execute is decided by `Machine::is_executable`, §4.2), instruction count,
  history depth, file name + modified marker, cursor line:col if available.
* **Step Over / Step Out** (F10 / F11) use the goals of §4.7: the run loop
  checks `goal_reached` before each instruction and breakpoints as Run does;
  Step Over on a non-call is a plain Step.
* **Run loop**: runs on the UI thread. Max speed: `run(10_000)` repeatedly for
  ≈12 ms per frame then `request_repaint()`. Slower speeds: accumulate
  `dt × speed` and step that many, `request_repaint_after`. Handle
  `Breakpoint` (pause, log, focus Text Segment), `NeedsInput` (stay "running"
  but blocked; focus Console or show dialog; resume on input), `Sleep(ms)`
  (resume after ms), `Halted` (stop, log result). Drain `machine.events` into
  the message log every frame. Before each step/run burst copy `machine.cpu`
  into `RunInfo::prev_cpu` and reset `recent_writes`; after, extend
  `recent_writes` from `machine.last_writes`.
* **Assemble**: `assemble(&doc.text, &AsmOptions{allow_pseudo, delay_slots,
  file_name, base_dir: doc.dir()})`; on success `machine.set_config(..)` (with
  `working_dir = doc.dir()`), `machine.load(Arc::new(program))`, set
  `doc.assembled_revision`, log success (instruction & data counts) and
  warnings; on failure set `doc.diagnostics`, log each error with its
  location, focus Messages. Run/Step auto-assemble when `doc.needs_assemble()`
  and `settings.auto_assemble`.
* **Files**: rfd dialogs (filter `*.asm *.s *.mips`), unsaved-changes prompt
  (Save / Don't save / Cancel) on New/Open/Example/Exit (intercept close via
  `ViewportCommand::CancelClose`), recent files, window title shows file and
  modified marker. Save the source text and dock layout across sessions
  (eframe storage: settings, layout, last file path, unsaved draft text).
* **Syscall dialogs** (50–59): modal windows for `IoRequest` dialog kinds;
  answer with `machine.respond_dialog`.
* **Settings window**: machine (delay slots, start at main, self-modifying
  code, history limit, file I/O, **Program arguments**: a one-line field
  split like a shell command line, spaces separate and quotes group, stored
  in `MachineConfig::program_args` and passed at the next assemble/reset,
  §4.7), assembler (allow pseudo), editor (font sizes, tab width, line
  numbers), display (theme, register names, change highlighting).
* **Welcome window** on first run with quick-start tips (toggle in settings).
* Keyboard shortcuts as listed above (F3, F5–F12) plus Ctrl+N/O/S,
  Ctrl+Shift+S, Ctrl+F, Ctrl+H, Ctrl+G, Ctrl+/ (toggle comment, handled by
  the editor).
* Apply theme and font sizes (body + monospace) to the egui style.

### 9.2 Editor & Messages (EDITOR agent)
* `egui::TextEdit::multiline` with a syntax-highlighting layouter (mnemonics,
  pseudo mnemonics, directives, registers, numbers, strings, chars, comments,
  labels, macro params; colours from `theme::Palette`), cached by revision.
* Gutter with line numbers, breakpoint dots (click → `ToggleBreakpointAtLine`),
  current-PC line marker/highlight (when the program is loaded from this
  document and the PC maps to file 0), error/warning markers with tooltips
  from `doc.diagnostics`.
* Find/replace bar (Ctrl+F / Ctrl+H; next/prev, match case, replace, replace
  all), go to line (Ctrl+G), auto-indent, Tab inserts spaces, Ctrl+/ toggles
  `#` comments. Hover a mnemonic → tooltip with its summary from `docs`.
* Banner "Source changed since last assemble" when a program is loaded and
  `doc.needs_assemble()`.
* Consume `nav.editor_line` (scroll to it, place the cursor).
* Call `doc.mark_edited()` on every change.
* Messages panel: entries coloured by kind with icons, click → `GotoSource`,
  filter by kind, clear, copy all; auto-scroll on new entries. Repeated
  runtime events (the same exception cause at the same PC, or the same
  runtime note) are one entry with an "x N" count; the log keeps the newest
  10,000 entries and says how many older ones were dropped.

### 9.3 Text segment, Inspector, Labels (EXECVIEW agent)
* Text segment: virtualised table (`egui_extras::TableBuilder` or
  `ScrollArea::show_rows`) of all `program.text` entries (user then kernel,
  with section headers): breakpoint toggle, label (if one is defined at the
  address), address, machine code (hex; optional binary column), basic
  (disassembly with label names for targets; register names per
  `settings.reg_names`), source (line number + statement; continuation words
  of an expansion are indented/marked). Current PC row highlighted with an
  arrow, auto-scroll when it moves (toggle "follow PC"). Click selects (sets
  `nav.inspect_addr`), double-click → `GotoSource`, context menu (toggle
  breakpoint, run to here, show in memory, show source, reference for this
  instruction). Consumes `nav.text_addr`. Placeholder text when nothing is assembled.
* Inspector: for `nav.inspect_addr` (or the current PC when "follow PC"):
  address, hex, binary, disassembly, format (R/I/J/…), a coloured bit-field
  diagram from `isa::field_layout` (name, bit range, binary, value, meaning),
  docs summary + `render_operation`, live operand values from the registers,
  branch target and whether it would be taken now, memory address for
  loads/stores. Whether the word at the PC will execute (or the next step
  halts with "dropped off the end" / "attempt to execute non-instruction")
  comes from `Machine::is_executable` (§4.2). Plus a **decoder playground**:
  type a hex word → decode, or type one assembly line → assemble (via
  `assemble` in a scratch program) and show its encoding(s); and a **Number
  converter** mode that shows a typed number in the other bases (decimal,
  hexadecimal, binary).
* **Labels & Variables** (tab title; `Tab::Symbols`): filterable table of
  symbols (name, address, segment, global, line); click → `ShowInText` /
  `ShowInMemory` by segment; double-click → `GotoSource`. Every data label
  also shows its declaration from `Program::data_items` (§5.6): the declared
  type (`.word`, `.asciiz`, `.double`, `.space`, …) and the **current**
  value(s) read from live memory, decoded in readable form the way they were
  declared: integers for `.byte`/`.half`/`.word`, floats for `.float`,
  doubles for `.double`, text (Latin-1, §6.2) for `.ascii`/`.asciiz`, and
  characters where useful. Values follow the program while it runs.

### 9.4 Registers & Memory (STATE agent)
* Registers: tabs **Integer** (32 GPRs: number, name, value; plus PC, HI, LO),
  **Floating point** (`$f0..$f31` raw hex + float; doubles for even pairs;
  condition flags 0–7), **Coprocessor 0** (BadVAddr, Status, Cause, EPC with
  decoded bit fields: IE, EXL, UM, IM bits; BD, IP bits, ExcCode + name).
  Value format selector (`settings.reg_format`); changed values (vs
  `run.prev_cpu`) highlighted; double-click to edit when not running
  (`format::parse_value`); tooltips with all formats and the register's
  conventional use (`docs::gpr_docs`).
* Memory: segment quick-jump buttons (.data, .extern/$gp, heap, stack/$sp,
  .text, .kdata, MMIO), go-to box (address or label), virtualised rows of
  16 bytes over a large window (page up/down), word columns in
  `settings.mem_format` (hex/decimal/unsigned/float/ASCII) or byte view, ASCII
  column, recently written bytes highlighted (`run.recent_writes`,
  `machine.last_writes`), markers for `$sp`, `$fp`, `$gp` and labelled
  addresses, hover tooltip (int/unsigned/float/ASCII/disassembly), click to
  edit a word when not running. A **stack view** mode lists words from `$sp`
  upward with offsets (`$sp+0`, `$sp+4`, …) and `$fp`. Consumes `nav.memory_addr`.

### 9.5 Reference, Console, Bitmap, Keyboard (DEVICES agent)
* Reference: search box + navigation list (Topics, Instructions by category,
  Pseudo-instructions, Directives, Syscalls, Registers, Exceptions) and a
  detail view; renders the lightweight markdown of topics; instruction pages
  show syntax, format, encoding fields, operation, example, notes; "copy
  example" button. Consumes `nav.reference`.
* Console: monospace output (`machine.console`, efficiently rendered, auto
  scroll), an input line (enabled when a program is loaded; Enter →
  `SubmitInput`; shows `IoRequest::prompt()` and validates ints/floats when the
  machine waits on `ReadInt`/`ReadFloat`/`ReadDouble`; in `ReadChar` mode a
  single key submits), "Clear", "Copy", "Save…" (write the console text to
  a file) and "Load input…" (read a text file and hand its text to the
  program as console input) buttons, a footer showing halt status. When
  the console has dropped old text (§6.2) a note "N earlier bytes not shown"
  heads the output.
* Bitmap display: MARS-style; settings `settings.bitmap` (unit size, display
  size, base address presets: static data `0x10010000`, `$gp` `0x10008000`,
  heap `0x10040000`, MMIO `0xffff0000`, custom); each unit = word
  `0x00RRGGBB`; texture refreshed when `machine.mem.generation()` changes;
  nearest-neighbour scaling to fit; hover shows unit coordinates, address, colour.
* Keyboard & display: display area (`devices.display_text()`), a key-capture
  area that sends typed characters to `devices.push_key` (Enter → `'\n'`),
  live receiver/transmitter control bits, pending-key count, clear display,
  short help explaining the four addresses.

---

## 10. Examples, tests, CLI (EXAMPLES agent)

* `examples/*.asm`: well-commented programs (header comment explaining what
  it teaches and what to watch in the simulator): hello, arithmetic,
  read_input, loops, conditionals, arrays, strings, functions, factorial
  (recursion & stack frames), fibonacci, bubble_sort, floating_point, heap
  (sbrk), macros (`.macro`/`.eqv`), bit_ops, random (40–42), dialogs
  (50–59), file_io, bitmap_demo, keyboard_echo (MMIO polling),
  exception_handler (kernel handler for overflow/address error + `eret`),
  interrupts (keyboard interrupt handler), delay_slots (needs delay slots on),
  pipeline_hazards.
* `crates/mips-gui/src/examples.rs`: embed them all with
  `include_str!("../../../examples/<file>")`.
* `crates/mips-core/tests/`: integration tests that assemble and run each
  non-interactive example and compare console output (feed input where
  needed), plus focused semantic tests (each instruction category, pseudo
  expansions, exceptions/handlers, delay slots, undo round-trips: run N
  steps, step back N, state equals the initial state). Hints in the example
  headers are tested against the simulator (breakpoint lines, renamed macro
  labels, Step Over/Step Out behaviour, dialog status messages).
* `mips-cli`: `mips-cli run <file.asm> [--delay-slots] [--no-main]
  [--max-steps N (default 50_000_000)] [--input TEXT | --input-file PATH]
  [--keys TEXT] [--seed N] [--regs] [--stats] [--trace] [--self-modifying]
  [--no-pseudo] [--no-echo] [-q|--quiet] [-- ARG...]`; console output to
  stdout, input from `--input`/`--input-file` or stdin, dialogs on
  stdin/stderr; exit code = program exit code, 2 assembly error, 3 runtime
  error, 4 step limit (64 usage, 66 unreadable file, 74 I/O error).
  Everything after `--` is passed to the program as its arguments
  (`MachineConfig::program_args`, §4.7), uninterpreted.
  `--keys TEXT` (escapes `\n`, `\t`, `\\`) queues those keys into the
  keyboard device (§6.1) at the start, as if typed in the Keyboard & Display
  panel. Text the program writes to the MMIO display (`0xffff000c`) is
  streamed to stdout as it appears, in order with the console output.
  Input is handed to the machine one line at a time (CRLF → LF; a final line
  without newline gets one); consumed input is echoed into the transcript
  unless it is typed live at a terminal (no `--input`/`--input-file` and
  stdin is a terminal) or `--no-echo` is given. When the input is exhausted
  the CLI calls `machine.end_input()` (§6 "End of input"), so reads see end of
  input instead of blocking. Undo history is off (`history_limit: 0`).
  `mips-cli asm <file.asm> [--format hex|bin|listing] [--delay-slots]
  [--no-pseudo]` prints machine code (`hex`/`bin` are a memory image of user
  `.text`: gaps are filled with zero words and a note on stderr names them).
  `mips-cli --help`.
