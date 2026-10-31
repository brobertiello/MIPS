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
crates/mips-gui/             the Workbench app: module map in §9.2
design/                      boards, mockups, specs and PLAN.md (§9)
docs/screenshots/            README screenshots (rendered by src/docs_shots.rs)
```

The agent names above are those of the first build. The GUI was rebuilt in
the Workbench overhaul (`design/spec/PLAN.md`, waves 0–11); its ownership
was per package and is recorded in the plan (§3 "Module ownership", §5).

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
Entry = `Program::entry_point(config.start_at_main)`. With
`config.program_args` non-empty, `load`/`reset` then place the arguments and
set `$sp`, `$a0`, `$a1` (§4.7); without arguments the registers are as above.

### 4.2 Fetch
* PC not word-aligned or below `0x00400000` → AdEL exception (BadVAddr = PC;
  messages as in §3).
* An address is *executable* (`Machine::is_executable(addr)`, machine/goals.rs,
  the one implementation of this rule, used by the fetch stage and by the
  views) if the program has a `TextEntry` there, or self-modifying code is on
  and its memory page is mapped (in any segment; a zero word executes as
  `nop`), except that an all-zero word at the end of the user text counts as
  never written, so execution still drops off the end. Fetch checks it first
  and only then reads the decode cache or memory; the GUI's status bar,
  Code view and Inspector use it to tell whether the next step will execute the
  word at the PC (alignment and range faults are separate). The decode cache
  is refreshed when memory is edited from outside (debugger pokes) and when
  step-back restores code bytes.
* If not executable: if PC equals the end of the user text (one past the last
  `.text` word; or `TEXT_BASE` for an empty program) → `Halt::DroppedOff`;
  otherwise halt with a runtime error "attempt to execute non-instruction at 0x…"
  (never vectored). When a taken branch, jump or `eret` led to the address,
  the message says where from, e.g. "attempt to execute non-instruction at
  0x10010000 (jumped here from 'jr $t0' at 0x00400008, line 3, with $t0 =
  0x10010000)" (`eret`: "returned here from 'eret' at … with EPC = 0x…");
  when execution ran on from the previous word it says "(execution ran past
  the last instruction, at 0x…)", adding " - end the exception handler with
  eret" in `.ktext`. Fetch address errors (first bullet) carry the same note;
  a `jr $ra` to address 0 adds " - did main return with jr $ra instead of
  calling exit (syscall 10)?". The last control transfer is
  `Machine::last_transfer()` (`ControlTransfer { from, word, target }`,
  undone by step-back); the CLI prints "  jumped here from line N: …" under
  such an error.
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
  `lwl $t0,3(a)`). `lwr` with `addr & 3 != 0` reads only bytes `addr&3..3`
  of the word, so on a device register it has no side effect (§6.1); `lwl`
  always includes byte 0.
* `ll` loads and sets `ll_bit`; `sc` stores only if `ll_bit` is set and writes 1
  to `rt` on success, else 0. A successful `sc` consumes the link (clears
  `ll_bit`), so a second `sc` without a new `ll` fails; a failing `sc` still
  checks alignment (AdES). Exceptions, interrupts and `eret` clear `ll_bit`.
  (MARS has no link bit: its `sc` always succeeds.)
* Traps (`teq` … `tnei`): condition true → Trap exception.
* `break` → Breakpoint exception (message "break instruction executed (code
  N)"). A `break` that belongs to the expansion of `div`/`divu`/`rem`/`remu`
  with a register divisor reports "division by zero in 'div $t2, $t0, $t1'
  (the divisor $t1 is 0)", and one in `mulo`/`mulou` reports "arithmetic
  overflow in 'mulo …' (the product does not fit in a signed 32-bit
  register)" / "(… does not fit in 32 bits)"; the cause stays Bp.
* `syscall` → `syscalls::handle` (see §6); syscall errors always halt (never
  vectored) and record CP0 like any unhandled exception (§4.6: ExcCode, BD,
  EPC = the syscall, BadVAddr for address errors, EXL).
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
  MARS, see §3). CP0 is still updated as for a handled exception (this
  includes syscall errors; Cause ExcCode/BD, EPC, BadVAddr for address
  errors, Status.EXL; `ll_bit` cleared)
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
  when non-empty, `load()`/`reset()` place them as MARS and SPIM do: the
  strings (Latin-1 bytes, a character above U+00FF becoming `'?'`, each
  NUL-terminated, in order) end just below `0x7fffeffc`; below them `$sp`
  (8-byte aligned) points at a word holding argc, followed at `$sp+4` by the
  argv array (argc string pointers and a NULL word); `$a0` = argc, `$a1` =
  argv. `Machine::program_args_layout(args)` gives the addresses. The whole
  area is above the program's own stack. Without arguments `$a0`/`$a1` are 0
  and `$sp = 0x7fffeffc` as usual. These writes bypass the undo journal
  (`load_image`), like the program image. `config::split_program_args(line)`
  splits a typed line (blanks separate; `"…"` or `'…'` group, `""` is an
  empty argument; backslashes are literal except directly before a quote,
  Windows-style, so `C:\data\in.txt` needs no escaping; an unterminated quote
  is an `Err`), and `join_program_args` turns a list back into such a line.
  GUI: the Program arguments page of the Settings window (§9.5); CLI:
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
  (`Memory::rollback`, which also removes the memory pages the step created
  unless they hold non-zero bytes again, so what self-modifying code can
  execute is as before), syscall state, console length (logical, see §6.2),
  the last control transfer, push consumed input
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
  `Goal::Return { addr: pc + 4 (pc + 8 with delay slots), sp: $sp }` (the
  delay-slot mode of the current run, `delay_slots_active()`, which can differ
  from `config.delay_slots` until the next reset), else
  `None` and Step Over is a plain `step()`. `step_out_goal() -> Goal` is
  `Goal::Out { depth: 0 }`. A front end calls `goal_reached(&mut goal)`
  before executing each instruction (exactly once per instruction that
  executes: an interrupt taken instead, or a syscall that waits for input and
  runs again later, must not advance it) and stops *before* that instruction
  when it returns true. `Return` is reached when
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
* **Debugger edits** (`edit_registers(&[(RegTarget, u32)])`,
  `edit_memory(addr, &[u8])`): one undo record each, marked as an edit, so
  step-back undoes the newest edit before any instruction. They change
  neither the statistics, the trace nor the status; with `history_limit` 0
  nothing is recorded. `edit_memory` writes any address (device registers
  with their side effects, which step-back also undoes); edited code is what
  executes next.
* **Call stack** (`machine/call_stack.rs`): `call_stack() -> &[CallFrame]`
  (`entry`, `call_site`, `return_addr`, `sp_at_call`, `args` = `$a0..$a3`,
  `kind: Call | Exception { cause }`; `main` is implicit). A linking
  instruction that links pushes a `Call` frame, entering the exception
  handler pushes an `Exception` frame; `jr` to `target` pops the newest call
  frame with `return_addr == target` and `sp_at_call <= $sp` (and everything
  above it: the `Goal::Return` rule, so a deeper recursive activation never
  pops a shallower one), `eret` pops the newest exception frame. With delay
  slots on, the change happens when control reaches the target, after the
  delay slot. At most `CALL_STACK_CAP` (1,000,000) frames are kept, the rest
  counted in `call_stack_dropped()`. `deepest_call() -> Option<DeepestCall
  { depth, entry }>` is the high-water mark since load/reset (step-back does
  not lower it). Every change is part of the step's undo record
  (`CallDelta`), so step-back restores the stack exactly.
* **Execution counts**: `exec_count(addr)` and `exec_counts()` count how often
  each instruction of the program ran since load/reset (a `Vec<u64>` indexed
  by the code map; an instruction that raised an exception counts, an
  interrupt taken instead does not); step-back takes executions back.
* **Dialog replay** (syscalls 50–59): stepping back over a dialog syscall
  keeps its answer (`replay_answers()`); executing it again reuses the answer
  instead of asking, as long as it fits the dialog shown (an answer that does
  not fit means the run went another way, and every kept answer is dropped).
  `clear_dialog_replay()` drops them; the GUI calls it on a debugger edit.
* **Division by zero**: `div`/`divu` by zero raises no exception (HI and LO
  unchanged, as in MARS) but pushes `MachineEvent::DivByZero { pc }` (never
  `Info`, so the CLI, which ignores it, prints what it always did), and
  `last_div_by_zero()` returns that PC until HI or LO is written again, the
  program is loaded or reset, or step-back undoes the division.
* **Preview** (`machine/preview.rs`): `preview_next() -> Option<Preview>`
  says what the instruction at the PC will do (registers written with their
  values, the memory access, whether a branch is taken, the next PC, the
  exception it raises, the syscall service) without changing anything
  observable: it follows `step()` on copies of the registers and devices and
  a scratch memory; loads read the real memory.
* Defaults (`MachineConfig`): `history_limit` 50,000 steps (measured about
  750 bytes each, the 704-byte record plus the trace entry step-back
  restores, up to about 810 bytes for MMIO steps: about 38 MB when full, i.e.
  roughly 0.75 KB × `history_limit`; 0 disables undo; the GUI caps the
  setting at 1,000,000), `trace_capacity` 512, `key_queue_cap` `None` (§6.1).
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

Unknown instructions: suggestions use edit distance with adjacent swaps
(optimal string alignment), keep at least half the characters, and consider
only instructions with a form that accepts the operands written (count and
kinds); a word that is a directive without its '.' (`word`, `asciiz`, `data`)
suggests that directive in every segment; `name label:` → "labels can't
contain spaces"; words from other assemblers get MIPS advice (exit/halt/end,
ret, call/bl, push/pop, inc/dec, mov, jmp, bra/br, cmp/test, jz/jnz, je…jle,
shl/sal/shr/sar, int, ldr/str/lea, sum, mod, print, read). Operand errors
point at the offending token ("unmatched ')'", a second '(register)', swapped
`mtc1`/`mfc1` operands).

### 5.1 Lexical
* Comments start with `#`. Statements end at end of line (no `;`
  separators). `;`, `//` and `/*` are errors whose message says comments
  start with '#'.
* Labels: `name:` (identifier `[A-Za-z_.$][A-Za-z0-9_.$]*`, case-sensitive),
  several per line allowed, may stand alone on a line. A label may start with
  `$` if it is not a register name (operands then refer to it by that name).
  As in MARS, a label may be named after an instruction or pseudo mnemonic
  in any case (`b:`, `B:`, `abs:`, `div:`): the ':' makes the definition
  unambiguous and operands refer to it by name (`lw $t0, B($t1)`, `jal abs`,
  `b b`); in a macro body a statement's mnemonic is not renamed along with a
  local label of the same name. A label may not be a register name ("'$t0'
  is a register name and can't be used as a label"), a directive or an
  `.eqv` name. Duplicates → error. A name that starts with a digit and is
  followed by ':' (`1loop:`) → "labels can't start with a digit ('1loop:');
  start the name with a letter or '_'".
* Like MARS, commas between operands may be omitted where unambiguous
  (`add $t0 $t1 $t2`, `.word 1 2 3`). In a statement written without commas,
  a `+`/`-` written against a number but separated by whitespace from a
  preceding literal that starts its value (alone, after unary signs, or after
  the ':' of `v:n`) starts a new value (`.word 1 -2` is two words, as in
  MARS). After a binary operator it continues the expression (`10 * 2 -1` =
  19, `5 - 2 -1` = 2); `1 - 2`, `1-2` and `label -2` stay expressions; and
  once a statement separates its operands with commas nothing is split
  (`sw $ra, 32 -4($sp)` = `28($sp)`, `.word 1, 10 -1` = 1, 9). `.eqv` substitutes
  text, as in MARS, so with `.eqv SIZE 10` the line `.word SIZE -1` is two
  words (10, -1); write `SIZE - 1` or `(SIZE) -1` for 9.
* Mnemonics and directives are case-insensitive. Registers: see
  `isa::registers::parse_gpr/parse_fpr/parse_cp0` (`$` required).
* Integers: decimal, `0x` hex, `0b` binary, leading `-`/`+`; character
  literals `'a'`, `'\n'`, `'\t'`, `'\r'`, `'\0'`, `'\\'`, `'\''`, `'"'`.
  Hex literals up to `0xffffffff` are accepted where 32-bit values are. A
  decimal literal beyond the 64-bit range is accepted where floating-point
  values are (`.double 10000000000000000000`); elsewhere it is "number … is
  too large".
* Floats (`.float`, `.double`, `li.s`, `li.d`): `1.5`, `-2.0e-3`, `3`, `inf`, `nan`.
  A literal outside the single (`.float`, `li.s`) or double (`.double`,
  `li.d`) range is an error; only `inf`/`-inf` give Infinity.
* Strings: `"..."` with escapes `\n \t \r \0 \\ \" \'` and `\xHH`.
  **Characters are bytes in Latin-1**, as in MARS: every character of a
  string or character literal is stored as one byte (U+0000..U+00FF;
  `"café"` is 4 bytes and `'é'` is 0xE9 = 233 in both); a character above
  U+00FF in a string or character literal is an assembly error. `.include`
  file names may contain any character. (Run-time text follows the same
  rule, §6.2.)
* Source encoding: the front ends decode files with
  `syscalls::decode_text` (UTF-8, a BOM dropped; UTF-16 with a byte-order
  mark is converted, with a note), and the assembler reads `.include`d files
  the same way, warning "'f.asm' is saved as UTF-16 (little-endian); it was
  converted (save it as UTF-8)" or, for bytes that are not valid UTF-8, "'f.asm'
  is not valid UTF-8 text; unreadable bytes were replaced (save it as
  UTF-8)". A source file (main or `.include`d) whose text contains NUL
  characters or starts with a UTF-16 byte-order mark read as text (U+FFFE,
  'ÿþ', 'þÿ') — UTF-16 without a mark, or text decoded wrongly — gives the
  single error "this file looks like UTF-16 text; save it as UTF-8 or ASCII"
  at line 1 of that file.
* Constant expressions: `+ - * / % << >> & | ^ ~`, unary `-`, parentheses,
  over integers, char literals, `.eqv` names, and labels (labels evaluate to
  their address in pass 2). Any operand that mentions a label is sized with
  the long (full 32-bit) expansion in pass 1.
* **A label is an address, not an integer immediate.** A label, or a label
  plus/minus a constant, where an integer immediate is expected is an error:
  "'len' is a label (an address): use la to load its address, or lw to load
  the word stored there" (for `label + k`: "'len + 4' is an address (it uses
  the label 'len'): …"). This covers `li`, the immediates of I-type
  instructions (`addi`, `ori`, `lui`, `slti`, traps, …) and of their pseudo
  forms (`addi $rt, imm`, `add $rd, $rs, imm`, `subi`,
  `mul/mulo/div/rem/seq…sleu $rd, $rs, imm`,
  `beq/bne/blt…bgeu $rs, imm, label`), shift/rotate amounts, syscall/break
  codes, cc, pos/size. A difference of labels (`end - start`,
  `(end - start) / 4`) is a constant and allowed, as is a label
  transformed by another operator (`label >> 16`, `label & 0xffff`). Labels
  stay allowed where addresses belong: `la`, load/store addresses,
  branch/jump targets, `.word`. The check runs in pass 2, so an undefined
  name is reported as 'label … is not defined'.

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
| `.include "file"` | insert file contents (path relative to the including file / `base_dir`); the file is named in `Program::files` by its path relative to the main file's folder, written with `/` (`a/util.asm`, `../lib/io.asm`; the full path on another drive) |
| `.set …` | accepted and ignored (e.g. `.set noreorder`) |

Automatic alignment: `.half` → 2, `.word`/`.float` → 4, `.double` → 8 bytes.
Labels defined since the last emitted byte bind to the aligned address.
In `.text`/`.ktext` only instructions and `.word` (raw instruction words,
emitted as `TextEntry`s) are allowed; other data directives there → error.
Instructions in a data segment → error. Unknown directive → error;
directives from other assemblers get advice instead of a near miss:
`.int`/`.long` → `.word`, `.short` → `.half`, `.quad`/`.dword` → two
`.word`s, `.balign`/`.p2align` → `.align n` (2ⁿ bytes), `.skip`/`.zero`/
`.fill` → `.space`, `.equ` → `.eqv NAME value`, `.string` → `.asciiz`,
`.bss`/`.rodata` → `.data`.
`.ent`, `.end`, `.frame`, `.mask`, `.fmask`, `.type`, `.size`, `.section`
→ ignored with a warning (also when their operands contain characters the
lexer rejects, e.g. `.type main, @function`); they are listed by
`ignored_directive_names()`, not by `directive_names()`. A directive written
as a label (`.data:`, `.globl: main`) is an error ("… is a directive, not a
label - remove the ':' after it"), reported once. When the rest of the line
is the directive's operands the line is then handled as that directive
(`.globl: main` = `.globl main`, `.eqv: X 5`, `.macro: m` opens a macro,
`.end_macro:` closes it); when another statement follows (`.text: nop`) a
segment directive still switches segment, so no follow-up errors are
reported.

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
registers (`Op::even_fpr_mask`), else error. A branch or jump whose target
is given by a label, or cannot be reached, and lies outside .text/.ktext →
"branch target 'd' (0x10010000) is in the .data segment, not in code -
branches and jumps must go to instructions in .text (or .ktext)" (instead of
the range/region error); a numeric target that can be encoded is accepted as
written. `syscall n` with a nonzero constant code → warning "the code operand
of 'syscall' does not choose the service (the simulator ignores it): put the
service number in $v0 first, e.g. 'li $v0, n' followed by 'syscall'".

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

`$at` conflicts: when an expansion uses `$at` as its scratch register, `$at`
can't also be an operand the expansion still needs → "'op' can't use '$at'
here: its expansion needs $at as a scratch register - use another register"
(for a base register: "… can't use '$at' as the base register here: with
this offset …"). This applies to the base register of a long address (any
load/store, `la`, `ulw/usw/ulh/ush`, `ld/sd`, `l.s…s.d` with a label, a
32-bit address or an offset outside 16 bits), a stored or merged `$at` with a
long address (`sb/sh/sw/swl/swr/sc/lwl/lwr`), an `sd` pair containing `$at`
(`sd $at`, `sd $zero`) once an access is long, `ld $at` followed by a long
access, the source register of every `li $at, imm` + R-form expansion
(`addi/ori/… $rt, $at, big`, `add…nor $rd, $at, imm`, `subi`,
`mul/mulu/mulo/mulou/div/rem/seq…sleu $rd, $at, imm`,
`beq/bne/blt…bgeu $at, imm, label`), `abs` with `$at` as either operand,
`rol $rd, $at, $rs`,
and `mulo` with `$rd` = `$at`.

`pseudo_mnemonics()` must list exactly the pseudo mnemonics accepted. With
`allow_pseudo = false`, any pseudo-instruction or extended form except `nop`
→ error "pseudo-instruction … not allowed (turn on pseudo-instructions)";
every message that says pseudo-instructions would help contains the words
"turn on pseudo-instructions" (e.g. "… build the value in a register with
lui and ori, or turn on pseudo-instructions", "offset … does not fit in 16
bits (-32768 to 32767); turn on pseudo-instructions to use 32-bit
addresses"), so front ends can recognise them (the CLI then notes that
`--no-pseudo` is on).

### 5.6 Output
`Program` (program.rs): `files[0]` is the main file; `text` sorted by address,
one `TextEntry` per word with `source` = the statement text (labels and
comment removed, whitespace collapsed, operands separated by `", "`, after
`.eqv`/macro substitution) and `expansion_index/len`; `data` chunks;
`symbols` sorted by address then name (labels only, including `.extern`);
`data_items` (below); `diagnostics` = warnings.

`data_items`: one `DataItem { addr, kind: DataKind, size, labels, loc }` per
data declaration in `.data`/`.kdata`/`.extern`, sorted by address (stable,
so `.space 0` keeps its order): every `.byte`, `.half`, `.word`, `.float`,
`.double`, `.ascii`, `.asciiz` (`.asciz`), `.space` and `.extern` statement
(`.word` in `.text` is code and is not listed). `addr` is after automatic
alignment, `size` the bytes the statement occupies (for `.asciiz` including
every NUL; for `.space`/`.extern` the reserved bytes, which have no `data`
chunk), `labels` the labels bound to `addr` by this declaration (possibly
none; including labels on preceding lines; for `.extern`, its symbol), `loc`
the statement's location. `Program::data_item_at(addr)` finds
the declaration containing an address, and `Program::data_ranges()` returns
the merged `[start, end)` ranges covered by declarations and data chunks
(initialised data *and* `.space`/`.extern` areas). Views that show variables
"as declared" (the GUI's Labels & Variables and Variables tabs, §9.6) and
data exports (§9.5) are built on these, reading the *current* bytes from memory.

`assemble(src, opts)` returns the `Program` or every diagnostic (errors and
warnings, sorted by location). `assemble_report(src, opts)` returns an
`AsmReport { program: Option<Program>, diagnostics, files, symbols,
data_items }`: the same, plus the source-file list (index =
`SourceLoc::file`), every label and every data declaration even when
assembly failed (then the addresses are provisional), so front ends can name
`.include`d files in error messages and show the labels of a failed attempt.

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
| 8 | read_string | `$a0` buffer, `$a1` = n: consume one line; store at most n−1 bytes (one Latin-1 byte per character), including the `'\n'` if the whole line fits, then NUL. n = 1 → only NUL; n < 1 → nothing |
| 9 | sbrk | `$a0` bytes (≥ 0, else error) → `$v0` = old heap pointer; heap pointer advances by `$a0` rounded up to a multiple of 4 (error if it would pass the stack region, `HEAP_LIMIT`) |
| 10 | exit | `Exit(0)` |
| 11 | print_char | low byte of `$a0` |
| 12 | read_char | next input char → `$v0` as its Latin-1 code 0–255 (`'?'` = 63 for a character above U+00FF) (request `ReadChar`) |
| 13 | open | `$a0` path, `$a1` flags (0 read, 1 write/create/truncate, 9 append/create) → fd ≥ 3 or −1 (at most 29 files open). Relative paths resolve against `config.working_dir`. `config.file_io = false` → −1. A successful open pushes `MachineEvent::Info("open: opened \"<absolute path>\" for reading\|writing\|appending (file descriptor N)")` (`std::path::absolute` of the resolved path) |
| 14 | read | `$a0` fd, `$a1` buf, `$a2` max → bytes read, 0 at EOF, −1 on error. fd 0 reads console input up to and including `'\n'` or `max` characters, one Latin-1 byte each, so a 1-byte buffer receives one character per call and nothing is lost (`ReadFile`) |
| 15 | write | `$a0` fd, `$a1` buf, `$a2` len (≤ 16 MiB, else error) → bytes written or −1; fd 1 and 2 print to the console, one Latin-1 character per byte |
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
| 51 | InputDialogInt | `$a0` msg → `$a0` value, `$a1` status (0 OK, −1 unparsable, −2 cancel, −3 empty). The answer is parsed like Java's `Integer.parseInt` (`syscalls::parse_dialog_int`): an optional + or − and decimal digits only, in i32 range; blanks and `0x` are unparsable (`" 42 "` and `"0x1F"` → −1), unlike read_int |
| 52 | InputDialogFloat | → `$f0`, `$a1` status |
| 53 | InputDialogDouble | → `$f0/$f1`, `$a1` status |
| 54 | InputDialogString | `$a0` msg, `$a1` buf, `$a2` max → `$a1` status (0 OK, −2 cancel, −3 empty, −4 when it has more than max−1 characters: truncated to max−1); stores the string (one Latin-1 byte per character, `'?'` above U+00FF) + NUL (no newline) |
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
explaining why; a successful open pushes one naming the absolute path; file
effects are not undoable.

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
  next queued key into it and sets ready. The queue is unbounded unless
  `MachineConfig::key_queue_cap` is `Some(n)` (the GUI's opt-in setting uses
  `Devices::KEY_QUEUE_CAP` = 16): then a key typed while `n` keys wait is
  lost and counted in `dropped_keys()`; the key already in the receiver does
  not count toward the cap (`queued_keys()` lists the waiting ones).
* `interrupt_lines()`: bit 8 while (rx ready && rx IE); bit 9 when the
  transmitter became ready while tx IE is set, until the program next writes
  the transmitter data or control register.
* Only an access that includes byte 0 of a register has side effects (MARS
  reacts to the register's own address): `sb`/`sh` to `0xffff000d`–`0xffff000f`
  only change the stored value (nothing is printed, the transmitter stays
  ready), and reading bytes 1–3 of receiver data (`lb`/`lh`/`lwr`) does not
  consume the key.
* `Devices::capture_output(true)` records every character written to the
  display (Latin-1 bytes, form feeds included) for `take_output()` /
  `has_output()`, so a front end can stream the display (the CLI copies it to
  standard output). The record is not undone, is ignored by `==`, and a
  device reset (load/reset) turns capturing off.
* The undo record of a display write stores only the display length (or the
  old buffer on a form feed / trim), never a copy of the whole text.

### 6.2 Text encoding and the console
* **Latin-1.** Characters are bytes, as in MARS (§5.1). `print_string` (4),
  `print_char` (11), `write` (15) to fd 1–2 and the dialog services decode
  each byte as one Latin-1 character (byte 0xe9 shows `é`). Console input
  consumed by `read_string` (8), `read_char` (12) and `read` (14) on fd 0,
  and the answer of InputDialogString (54), is encoded to Latin-1, one byte
  per character; a character above U+00FF becomes `'?'` (63)
  (`syscalls::text_to_bytes`; `bytes_to_text` is the reverse). The echo of
  consumed input shows the text as typed. Program arguments are stored the
  same way (§4.7). Files are read and written as raw bytes.
* **Console retention.** `io::Console` keeps at most 4 MiB of text
  (`CONSOLE_LIMIT`; `Console::set_limit`, at least 1 KiB, `usize::MAX` keeps
  everything). Beyond that the oldest text is dropped, keeping the newest
  three quarters and starting at a line; `dropped_bytes()` counts it.
  `len()` and `truncate()` work on the logical length (dropped + retained),
  so the lengths in undo records stay valid and undo is exact above the
  dropped point; truncating below it clears the retained text and continues
  from that length. `is_empty()` is logical too (`len() == 0`); whether text
  is shown is `text().is_empty()`. `text_since(pos)` is the text printed since
  logical position `pos`, and `discard_before(pos)` drops text a streaming
  front end has already copied (`len()` unchanged). `dropped_lines()` counts
  the lines in the dropped bytes. The GUI's Console says "⋯ N earlier lines
  trimmed (keeping the newest 4 MiB)" with a Save output… link (PLAN D39).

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
  Step over F10, Step out F11, step back F8, breakpoints F9, the stages and tabs including
  Labels & Variables, program arguments), `program-structure`,
  `registers-and-conventions`, `memory-layout`, `instruction-formats`,
  `number-representation`, `pseudo-instructions`, `branches-and-loops`,
  `functions-and-the-stack`, `arrays-and-strings`, `syscalls-and-io`,
  `floating-point`, `exceptions-and-interrupts`, `memory-mapped-io`,
  `pipelining`, `delay-slots`, `macros-and-eqv`, `debugging-tips` (Step
  Over/Step Out, Labels & Variables, program arguments, the assembler
  messages students meet). Menu paths in topics are bold and must exist
  (`MENU_PATHS` in the docs tests is a snapshot of the app menu's File,
  Edit, Run, View and Help columns, plus "Settings > page > row" paths of
  the Settings window); topics name the workbench's stages and tabs
  (Listing, Code view, Registers / FPU / CP0, Stack, Variables, Inspector).
* The markdown subset of topics (`Topic`) has pipe tables: a header row, a
  `| --- |` separator and rows with as many cells, after a blank line and
  followed by one (`registers-and-conventions` has the "Who saves what"
  table; the GUI's Reference renders tables, PLAN D53).

---

## 8. Pipeline model (PIPELINE agent)

`isa/usage.rs`: `reg_usage(&Instr) -> RegUsage { reads, writes }` over a `Reg`
enum (`Gpr`, `Fpr`, `Hi`, `Lo`, `Fcc`); `$zero` is never a dependency. The
destination of a conditional move (`movn`/`movz`/`movf`/`movt` and their
`.fmt` forms) is not a read: a false condition just suppresses the write.
`pipeline/`: `simulate(&[ExecRecord], &PipelineConfig) -> PipelineTimeline`;
`simulate_from(records, config, first_cycle)` numbers the same timeline from
a later cycle. The Pipeline tab numbers the replayed trace window from its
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
The GUI's Pipeline tab (Run stage) draws the classic instruction × cycle
diagram for the last N trace records in a compact, paged layout, with the
hazard of the selected row in a sentence, a legend and a CPI foot, and
toggles for forwarding and branch stage (`settings.pipeline`). The machine's `config.delay_slots` decides delay slots.

---

## 9. GUI (the MIPS/LAB Workbench)

The desktop app is a single window built with egui 0.36.2 and egui_dock
0.21.1. Its in-app name is **MIPS/LAB** (`header::APP_BRAND`); the eframe app
name and the OS window title stay "MIPS Assembly Simulator" (`"{file} - MIPS
Assembly Simulator"`), because the storage path depends on the app name. The
window opens at 1440 × 900 and cannot be made smaller than 960 × 600.

The design is in `design/` (boards in `design/screens/`, mockup sources in
`design/mockups/`). The implementation spec is `design/spec/` (system-shell,
write-assemble, run-code-top, run-bottom-console, windows) and the plan that
built it is `design/spec/PLAN.md`; where they disagree, the plan wins (its
decisions D1–D66, the errata of §1.1 and the rulings of §9). This section
describes the result.

### 9.1 Stage model

The window is a **workbench** with three stages, `workbench::Stage { Write,
Assemble, Run }`, chosen with the segmented stage tabs in the header or
Ctrl+1 / Ctrl+2 / Ctrl+3. The app always starts in Write (the stage is not
stored). Every stage has its own `egui_dock` tree (`StageLayout`) with one
**primary** pane (`workbench::layout::primary`) and docks of tabs
(`DockGroup`):

| Stage | Primary | Docks (default order) |
|---|---|---|
| Write | Editor | side: Reference · Outline · Problems · Examples |
| Assemble | Listing (`Tab::TextSegment`) | side: Report · Labels & Variables (`Tab::Symbols`) · Memory layout · Encoding |
| Run | Code | console: Console · Messages; top: Machine · Pipeline · Devices · Inspector; bottom: Registers · FPU · CP0 · Memory · Stack · Variables |

Bitmap Display and Keyboard & Display are optional Run tabs (both are also
drawn inside Devices): they open from View ▸ Go to panel and can be closed.
`Tab` has 25 variants, append-only, with frozen serde names; each knows its
stage, group, title and whether it is primary or optional.

* **Layout modes** (`LayoutMode::of(content width)`): **Wide** ≥ 1360 pt,
  **Medium** ≥ 1100, **Compact** below. Gutters 20 / 16 / 16 px, gaps
  16 / 12 / 12 px. Each split is anchored to a px target until the user
  drags it (`StageLayout.user_sized`): side docks 480 (Write), 500
  (Assemble), 560 (Run) in Wide, 480 in Medium, 400 in Compact; the Run top
  dock 330 / 256 px and the console 196 / 168 px. Minimums: main view 540,
  side dock 380 (below about 964 px the main view gives way), Run top 180,
  console 96, Code above it 200 (`workbench/layout.rs`).
* **Compact Run** (`DockKind::RUN_COMPACT`, its own stored tree): one merged
  right dock (Registers, Machine, Memory, Stack, Pipeline, Devices,
  Inspector, FPU, CP0, Variables) whose tabs that do not fit go into
  **More ▾**, a caption under it, and the **Machine strip** (a one-line
  data path, `Panels::machine_strip`) above the registers. Console and
  Messages live in the **console drawer** (`workbench/drawer.rs`): a 40 px
  bar over the bottom of the Code column (the Code view keeps
  `chrome.bottom_inset` free) with the console's last line, a Messages chip
  and what the input waits for; open, it grows to 60 % of the column (at
  least 200 px). It opens on a click and by itself when a console read
  waits (`Workbench::set_input_waiting`); ▾, Esc or a click on the code
  closes it.
* **Normalisation** (`layout::normalize`, every frame for the active stage
  and after loading): the primary exists once, alone in a leaf without a
  tab bar, and never floats; every other leaf shows its tab bar; tabs of
  another stage are dropped; missing non-optional tabs come back to their
  home leaf unless their group is hidden (View ▸ Console / Machine dock /
  Registers dock, `hidden_groups`) or the tab was hidden with
  `Command::ToggleTab` (`hidden_tabs`). A tree that cannot be repaired is
  reset to its default.
* **Dock chrome** (`workbench/viewer.rs`, SS §4.3): 36 px tab bars for every
  dock, tabs sized to their text (`fill_tab_bar = false`), no close button
  on docked default tabs (only on optional tabs and floating windows), a tab
  **badge** from `Panels::badge` (`Problems · 2`, `Report · 1 ✕`, `Stack ▲`,
  `CP0 ●`, `Messages · 5`, in the badge's tone on inactive tabs and in ink
  on the active one) and a **tab-bar accessory** drawn per leaf at the right
  end of the bar (`Panels::tab_bar_accessory`, e.g. the Console's Load
  input… / Copy / Save… / Clear, the Machine tab's "Machine stage ⤢"),
  hidden when it does not fit (`Chrome.accessory_hidden`). The DockArea id
  is `("wb-dock", stage, compact)`.
* **Pop-out** (`Action::PopOut(tab)`, `Workbench::pop_out`): the tab moves to
  a floating egui_dock window inside the workspace; closing that window puts
  the tab back in its home leaf.
* **Navigation** is stage-aware (SS §5.7, `app/mod.rs::handle_action`):
  * a run command (Run, Run to, Step, Step over/out, Back, Reset, Run again)
    given in Write or Assemble shows Run once it did something (after a
    successful automatic assembly);
  * an explicit F3 that succeeds shows Assemble when "Show the Text Segment"
    (Settings ▸ Assembler) is on, with the Report in front when there are
    warnings; a failed F3 shows Assemble with the Report; automatic
    assemblies never switch;
  * entering Assemble with a stale or missing build assembles first when the
    source is not blank and auto-assemble is on (D14);
  * `MipsApp::after_stop` handles every stop: in Run a breakpoint brings the
    Code view forward, a runtime error the Messages tab, an input wait the
    console input (in Compact the drawer); in Assemble it first shows Run;
    in Write it never leaves the editor, and the notice is a card with
    **Show** (or **Go to console**) instead (D66);
  * `GotoSource` from Run or Assemble shows Write and the editor line (D13);
    `ShowInText` reveals the address in place (Listing or Code view);
  * `ShowReference` / F1 in Write opens the Write dock's Reference card; in
    Assemble and Run, and from Help ▸ Reference / Getting started and the
    header's "?", the Reference window (D10);
  * Ctrl+F, Ctrl+H, Ctrl+G and Ctrl+/ in Assemble or Run switch to Write and
    send the editor request (D62);
  * stage tabs are greyed, with the reason as a tooltip, when there is
    nothing to show: Assemble while the document is blank, Run while it is
    blank or the last assembly failed (`header::stage_greying`).

### 9.2 Crate layout and module map

mips-gui is the library `mips_gui` plus the thin binary `mips-sim`
(`main.rs` calls `mips_gui::run`). Every module is `pub mod` in `lib.rs` and
every item one module uses from another is `pub`, so a published API never
needs an edit in its parent and an item nothing uses yet never trips
`dead_code`. The compiler therefore cannot see dead code on its own: the
**dead-code sweep** (PLAN §0.2) temporarily turns every `pub mod` in
`lib.rs` into `mod`, runs `cargo check -p mips-gui --lib` and removes what
it reports (or moves test-only helpers under `#[cfg(test)]`), then restores
`lib.rs`. `#[allow(dead_code)]` is never used.

| Area | Modules |
|---|---|
| Shell | `app/mod.rs` (`MipsApp`, shell state, frame loop, action/command dispatch with stage routing, `after_assemble`, `after_stop`); child files extend `impl MipsApp` by concern: `app/run.rs` (running, stepping, rewind/replay, input, events, run-view upkeep), `app/assemble.rs` (assembling, stale warnings, watching `.include`d files), `app/files.rs` (new/open/save, examples, recent files, session restore, drop), `app/breakpoints.rs` (the only place breakpoints are toggled; enable/disable, clear with Undo, per-file memory), `app/export.rs` (export flow), `app/windows.rs` (every window's state, drawing and events) |
| Workbench | `workbench/mod.rs` (`Stage`, `DockGroup`, `LayoutMode`, `StageLayout`, `Workbench`: focus, switch, view toggles, snapshot/restore, pop-out, show), `layout.rs` (default trees, px targets, normalisation), `viewer.rs` (egui_dock `TabViewer`, chrome, badges, accessories), `drawer.rs` (console drawer); `docking.rs` (focus/close helpers over the workbench) |
| Chrome | `header.rs` (the 56 px header and its fit), `toolbar.rs` (the Breakpoints tooltip only), `status_bar.rs` + `status_bar/run.rs` (the caps status bar and the Run-state table), `history_bar.rs` (the 30 px history bar), `menus.rs` + `menus/nav.rs` (app menu, Export menu, keyboard navigation), `notify.rs` (notifier and toast policy), `toasts.rs` (cards) |
| Stage models | `write_stage.rs`, `assemble_stage.rs` (header controls, status line, stale strip; pure functions of `header::StageInputs`), `run_state.rs` (`RunView`, `RunSituation`, `classify`), `run_controls.rs` (the Run header buttons), `run_loop.rs` (execution on the UI thread, speeds) |
| Build data | `document.rs` (the document, unsaved and stale hunks, problems, live results), `build_report.rs` (`BuildReport` of the last assembly, problems and lints shared by Write and Assemble), `live_check.rs` (assembling on a worker thread while typing), `lints.rs`, `quickfix.rs`, `text_diff.rs` (Myers line diff), `reports.rs` (message wording) |
| Panels | `panels/mod.rs` (`Tab`, `Panels::tab_ui` routing, `PanelCtx`, `Chrome`, `Action`, `Nav`, `RunInfo`, the per-panel hooks `badge` / `tab_bar_accessory` / `machine_strip`); Write: `editor/` (code area, gutter, highlighter, ruler, hover card, popovers, search, start chooser, Messages popover, file and include tabs), `reference/` (browser, dock card, markdown with tables), `outline/`, `problems.rs`, `example_list.rs`; Assemble: `text_segment/` (Listing, `.data` view, failure view), `report.rs`, `symbols/` (Labels & Variables), `layout_map.rs` (Memory layout), `encoding.rs`; Run: `code_view/` (rows, story banner and crumb, hint engine), `machine/`, `pipeline/`, `devices.rs` (+ `bitmap.rs`, `keyboard.rs`), `inspector/`, `registers/` (GPR grid, FPU, CP0 cards and notes, edit popover), `memory/` (table, edit card, binary rows), `stack/`, `variables.rs`, `console/`, `messages.rs` + `log.rs`; shared: `live.rs` (live snapshots) |
| Windows | `dialogs/` (syscall dialogs 50–59, unsaved prompt, Welcome, Keyboard shortcuts, About), `settings_ui/` (Settings), `reference_window.rs`, `breakpoint_list/` (`BreakpointBook`, `BreakpointStore`, Breakpoints window), `statistics.rs`, `range_dialog.rs` (Memory range), `export_sheet.rs` (export preview), `include_viewer/` (Included file window and the shared include body) |
| Design system | `theme.rs` (tokens), `appearance.rs` (egui visuals), `fonts.rs` + `build.rs` (font hook), `clock.rs` (local time), `wb/` (the kit, §9.3) |
| Other | `commands.rs` (`Command`, `UiState`, `AsmState`), `shortcuts.rs`, `settings.rs`, `persist.rs`, `files.rs`, `export.rs`, `format.rs`, `args.rs`, `examples.rs`, `icon.rs` |
| Tests only | `panels/testing/` (the shared panel harnesses, `TestCtx`, the readability `audit`, `scenarios`), `app/tests/` (the app `Harness`), `theme_audit/` (three-theme render audits), `shots.rs` (headless screenshots), `docs_shots.rs` (README screenshots) |

Panels are structs with `new()` and `ui(&mut self, ui, cx: &mut PanelCtx)`.
They read the machine and document directly for local concerns (editing a
register while paused) and push an `Action` for anything the shell
coordinates; one-shot navigation requests go through `Nav` (`editor_line`,
`text_addr`, `memory_addr`, `reference`, `pipeline_select`, `stack_addr`,
`open_messages_popover`, …). Every Run surface reads `cx.run_view`
(`RunView`: the last stop, the newest recorded step, breakpoint ticks, the
goal in progress, the repeating exception, `live`, and `snapshot_gen`,
which changes only when observable state changes and at most `SNAPSHOT_HZ`
(4) times a second while running, D65), so caches are keyed by it and never
rebuilt on a plain repaint.

### 9.3 Tokens, themes, fonts and the kit

* **Tokens** (`theme.rs`): `Palette` holds every semantic colour, stroke and
  shadow (surfaces `canvas`, `panel`, `raised`, `field`; inks `ink`, `muted`,
  `faint`, `label`; `accent`, `ok`, `warn`, `error` and their tints;
  highlight fills `cur_bg`, `hi_bg`, `changed_bg`, `bad_bg`; syntax colours;
  window tokens `scrim_soft`, `scrim`, `scrim_strong`, `on_scrim`,
  `control_border`, `shadow_context`; …) for three themes: **Light**
  (Blueprint), **Dark** (warm graphite) and **Phosphor** (green on black;
  highlight fills are inverted, so text on them uses `cur_ink` / `hi_ink`
  #050805 with syntax colours off, `wb::table::row_ink`). Code gets colours
  only from `theme::palette(ui)` (alias `tokens`, `Tokens`) and
  `palette_ctx(ctx)`; `ThemeId::from_visuals` tells the theme of a style. No
  `Color32` literal exists outside `theme.rs`.
* **Contrast**: every text token reaches 4.5 : 1 against its theme's panel,
  canvas and field (`faint` only against panel and canvas), except six
  documented pairs that the placement rules keep off screen (`faint` only on
  panel and canvas; Light `label` / `ok` / `warn` never on field; Dark
  `error` never on field). Theme tests check the tokens.
  `panels::testing::audit::assert_readable` checks painted frames: every
  text run reaches `MIN_CONTRAST` 2.2 : 1 against what is under it (D63),
  and the placement rules by token identity; disabled text and dimmed
  regions are exempt. Every surface's tests render it in all three themes
  through the audit (`theme_audit/` covers the kit, the workbench chrome,
  each stage, the windows and a glyph sweep).
* **Visuals** (`appearance.rs`): one egui `Style` per theme built from the
  palette (widget fills and strokes, selection, the dark `wb::tooltip`
  look), applied with the text sizes when the settings change.
  `ctx.set_theme` selects Light or Dark egui visuals; Phosphor is the Dark
  slot with the Phosphor palette. The canvas grid is drawn behind the docks
  (`wb::canvas::grid`); Phosphor adds a 120 px vignette and scanlines drawn
  above every layer, modals included (`wb::canvas::scanlines`). The CSS
  text glow of the boards is not rendered (D7).
* **Storing Phosphor** (D60): `ThemePref` keeps its three serialized
  variants (Light, Dark, System). Phosphor is stored as `theme: Dark` plus
  `Settings.phosphor: true` (serde default false), so an older build reads
  the file as Dark instead of failing to decode the settings. Code uses
  `ThemeChoice { Light, Dark, System, Phosphor }` through
  `Settings::theme_choice()` / `set_theme_choice()` and
  `Command::SetTheme(ThemeChoice)`. View ▸ Theme and the Settings ▸ Display
  theme cards (System as a split Light/Dark card) set it.
* **Fonts** (`fonts.rs`, `build.rs`): `fonts::install(ctx)` runs before the
  first pass (and in every test harness that renders) and registers named
  families for the weights the type roles use (`sans-500`, `sans-600`,
  `sans-700`, `mono-500`, `mono-600`). `build.rs` sets
  `cfg(mips_plex_fonts)` only when all seven files of `fonts::PLEX_FILES`
  are in `crates/mips-gui/assets/fonts` (Plex Sans 400/500/600/700 and Plex
  Mono 400/500/600, release 1.1.0, with `OFL.txt`), and reruns when that
  folder changes. They are bundled, so the app renders IBM Plex. To change
  or re-add them, put the seven TTFs in that folder (the README there lists
  the files and their roles); without them the named families are copies of
  egui's fonts, so the weights look like 400. Glyphs the fonts lack
  (▾ ▸ ● ▲ ✕ ✓ ◀ ▶ ❚ ⤢ → ← ⮩ ⮪ ◐ ⏳ ⇧ …) are never typed: `wb::icons`
  paints them, and running text uses `wb::text::label_with_glyphs`;
  `wb::text::missing_glyphs` finds unsupported characters in a test.
* **Sizes**: board px are at the default 14 pt. Chrome scales with
  `wb::metrics::chrome_scale` = `clamp(font_size / 14, 0.85, 1.6)`; at 14 pt
  text is 1.12 × the board px, so every fixed width that holds text goes
  through `wb::metrics::text_w(ui, px, mono)`.
* **The `wb` kit** (`wb/`): `text` (type roles `TypeRole`, `rich`,
  `label_with_glyphs`), `icons` (`Icon`, painted glyphs), `button` (Primary,
  Secondary, Ghost, Pause, Ok, Mini, dialog kinds, `checkbox16`, `radio14`,
  `key_chip`), `tabs` (`stage_tabs`, `segmented`), `chip` (`ChipKind`),
  `banner` and notices (`wb::Role` tinted strips, `wb::Tone` text colours),
  `table` (row fills and states, `dashed_rule`, `row_ink`), `input`
  (`text_field_h`), `focus` (the focus ring, `track` once per frame),
  `tooltip`, `section`, `menu` (menu rows for the app menu, More ▾, the Speed
  menu and context menus), `window` (`ModalSpec`, `MODAL_ORDER`,
  `tool_window`, `tool_window_resizing`), `bitfields` (the shared field-box
  widget of Encoding and Inspector), `canvas` (grid, scanlines), `metrics`,
  `space` (spacing scale) and `gallery` (a test-only page of every
  component). Widgets restyle one `Ui` with `*ui.visuals_mut() = …`, never
  `ui.set_visuals`.

### 9.4 Header, status bar, history bar

* **Header** (`header.rs`, 56 px): the MIPS/LAB logo (opens the app menu),
  the stage tabs, a divider, the stage's controls, a hint, and on the right
  Breakpoints (Run), Settings (gear) and Help ("?", the Reference window).
  * Write: New, Open…, Save, Undo, Redo, Find, **Assemble F3**, and a hint.
  * Assemble (`assemble_stage::header`): Assemble / Re-assemble F3, Export
    dump…, Back to edit and the primary (Start run F5; with a stale build,
    Re-assemble & run F5, or Run old build F5 when auto-assemble is off,
    D22), and a hint ("or Step F7 to begin one instruction at a time", the
    warning count, or why an old build runs).
  * Run (`run_controls::run_controls`, output frozen): ◀ Back F8, Step F7,
    Over F10, Out F11, Reset F12, the primary (▶ Run F5, Continue F5,
    ❚❚ Pause F6, or ↻ Run again F5 once halted, D4), `Speed {n}/s ▾` (presets
    1, 2, 5, 10, 30, 100, 1,000, 10,000 instr/s and Max) and
    `Breakpoints {n}`. Disabled buttons say why on hover.
  * The header fits its width (`header::fit`): it measures every part with
    the active fonts and takes the first arrangement that fits, starting
    from the layout mode's (Medium shortens Speed and Breakpoints; Compact
    moves Out, Reset, Speed and Breakpoints into **More ▾**; then hints and
    labels shorten). Controls never overlap, down to 960 px at 24 pt.
* **Status bar** (`status_bar.rs`, 34 px × scale, caps): a lead (coloured
  dot and state word), items and a right-hand hint, built per stage by
  `status_bar::line_for`. Write: EDITING, the file, NOT ASSEMBLED or CHANGED
  SINCE {hh:mm} (the build the source changed since), and the next key.
  Assemble: ASSEMBLED / FAILED / STALE with the error and warning counts
  (the Report's count: assembler warnings plus unused labels; R92) and the
  entry point. Run: the SS §8.2 table (`status_bar/run.rs`), e.g. PAUSED ·
  PC · STEP n · DELAY SLOTS OFF, BREAKPOINT … HIT 6 TIMES · F5 CONTINUES TO
  THE NEXT HIT, RUNNING, WAITING FOR INPUT, FINISHED, EXCEPTION, REWOUND.
  The newest notice shows on the right for a few seconds. In Run, STEP n
  opens Statistics and the PC focuses the Machine tab.
* **History bar** (`history_bar.rs`, Run only, 30 px): the recorded steps
  on a track, the knob at the current step, the recorded future hatched
  after a rewind, a tick per breakpoint hit, and a label (`step 175 · ticks
  = breakpoint hits · drag to rewind`). Pressing or dragging rewinds
  (`Action::RewindTo`, at most one seek per frame); the rewound banner's
  "Jump to latest" (`Action::JumpToLatest`) goes back to the newest step.

### 9.5 App menu, toasts and windows

* **App menu** (`menus.rs`, under the logo): one panel with five columns,
  FILE · EDIT · RUN · VIEW · HELP, holding every command with its shortcut
  (`Ctrl+⇧+S` with a painted ⇧). Items that do not apply are greyed, not
  hidden, and say why on hover. FILE: New, Open…, Open Recent (inline, More…,
  Clear recent files; a missing file is greyed and removed from Recent when
  opening it fails), Examples ▸ by category, Save, Save As…, Export ▸ (seven
  exports in three groups), Exit. EDIT: Undo, Redo, Cut, Copy, Paste, Find,
  Replace, Go to line…, Toggle comment (outside Write they act on the editor
  and switch to Write, D58). RUN: Assemble, Run / Continue / Run again,
  Pause, Step, Back, Step over, Step out, Reset, Run to cursor, Toggle
  breakpoint, Breakpoints…, Clear all breakpoints, Program arguments…,
  Branch delay slots. VIEW: Console / Machine dock / Registers dock, Go to
  panel ▸ (every tab, grouped by stage), Statistics…, Reset layout, Larger /
  Smaller / Reset text size, Theme ▸ (Light, Dark, Follow system, Phosphor),
  Settings…. HELP: Getting started, Reference, Keyboard shortcuts, Welcome
  tips, About MIPS/LAB. Keyboard: Up/Down within a column, Left/Right between
  columns (Right enters a submenu), Enter, Esc. The menu bar, the toolbar
  row and the Settings quick-toggle menu of the first build are gone (D9).
* **Notifications** (`notify.rs`, `toasts.rs`): every note the shell gives
  goes through `Notifier::note`, which updates the status bar and, by the
  policy of D3 / WN §4.3, may show a card. Success, Warning and Error notes
  become cards (a few routine warnings stay in the status bar); Info only
  for discrete events (New file, Paused, Reset, Reached the cursor line,
  Paused at breakpoint, Layout reset, session restore, stage yanks). Cards
  stack bottom-right over the workspace, newest at the bottom, at most 3
  (a fourth drops the oldest non-error card); Info, Success and Warning
  cards live 6 s, **errors stay until dismissed** (a later successful
  assembly dismisses "Assembly failed"), Undo cards 10 s with a timer bar,
  session-restore cards 10 s; hovering pauses the timer, and cards under a
  modal or the Reference window are held with their timers paused. A card
  equal to the newest one restarts it. Actions: **Open Messages** (in Write
  the editor's "files opened this session" popover, D25; elsewhere the
  Messages tab), **Undo** (Clear all breakpoints, Reset layout, Restore
  defaults), **Show** (a stage), **Go to console**, **Dismiss**. The toast
  layer is `Order::Middle`, kept on top of that order every frame, so it is
  above the docks and tool windows and below menus, popovers and modals.
* **Windows** (`app/windows.rs`; every window's `show` takes one
  `dialogs::WindowCtx` and returns its own events). Modals (`wb::window`,
  `MODAL_ORDER` = `Order::Tooltip`, on a scrim) block the shell's shortcuts
  (`modal_open()`, D61): the unsaved-changes prompt (Save / Don't save /
  Cancel on New, Open, Examples and Exit; it counts the changed lines),
  the syscall dialogs, Settings (`Order::Foreground` so its dropdowns draw
  above it), Welcome, Keyboard shortcuts, About and the Export sheet. The
  Reference window (soft scrim) and the tool windows (Breakpoints,
  Statistics, Included file, Memory range) keep every shortcut live. Every
  window opens inside the workspace, below the header.
  * **Settings** (`settings_ui/`): a 900 × 700 modal with the pages Machine,
    Program arguments, Assembler, Editor and Display, with previews (an argv
    table, the editor, the theme cards, a pseudo-instruction expansion on
    hover); it can open on a page and option (`Action::OpenSettingsAt`),
    says when a change reassembles or resets the program, and Restore
    defaults (keeping recent files and the Welcome toggle) offers Undo.
    Program arguments are one line split by `config::split_program_args`
    (§4.7) and shown with `join_program_args`. The Step-back history hint
    says each step costs about 0.75 KB (§4.7). The Machine page has the
    opt-in keyboard queue cap (16 keys, D31).
  * **Reference window** (`reference_window.rs`, 1160 × 770): the
    Reference browser (search, topics, instructions by category,
    pseudo-instructions, directives, syscalls, registers, exceptions,
    rendered markdown with tables) with history buttons; Esc clears the
    search, then closes.
  * **Breakpoints** (`breakpoint_list/window.rs`): every breakpoint with an
    enable dot, address, label + offset, source line, statement and hit
    count; the row of the current stop is hot; Disable all; Clear all with
    Undo; it resizes vertically only.
  * **Statistics** (`statistics.rs`): instructions executed and the
    instruction mix (ALU, loads, stores, branches, jumps, syscalls, floating
    point, other) with percentages and bars, branches taken, memory
    accesses, exceptions and interrupts (live, restored by step-back), and
    the pipeline model's cycles and CPI over the trace window with a bar
    splitting the cycles into issue, fill, stalls and flushed slots; Copy as
    text.
  * **Export** (`export_sheet.rs`): File ▸ Export, the Export menu and the
    Report's "Export dump…" open a preview sheet before the Save dialog: the
    seven exports (text segment as hex words / binary text / raw bytes; data
    segment dump; Memory range…; Registers…; listing), a preview of the file
    and a stale banner with "Assemble F3" when the loaded program is older
    than the source. Exporting never reassembles or resets: it uses the
    loaded program; with none loaded, the program-only exports assemble a
    copy of the source without loading it; memory and register exports need
    a loaded program. The data dump covers every data declaration
    (`Program::data_ranges()`) plus the heap allocated with sbrk and the
    stack in use; the register dump has GPRs, PC, HI, LO, FPRs as float and
    double pairs, the FP condition flags and CP0 with decoded fields.
  * **Memory range** (`range_dialog.rs`): start and end as an address (bare
    digits are hex), a label or a `$register`, optionally ± an offset; the
    end may be `+length`; prefilled from the rows the Memory tab shows
    (`nav.memory_view`); quick picks, radio formats (hex + ASCII dump, words,
    raw bytes), errors on the offending field and a preview.
  * **Included file** (`include_viewer/`): a read-only view of an
    `.include`d file (line numbers, the editor's highlighter, the PC line,
    breakpoints toggled from its gutter, that file's diagnostics, Follow
    PC), opened by a `GotoSource` into an included file outside Write and
    when execution stops in one. The same body draws the editor's read-only
    include tabs.
  * **Syscall dialogs** (50–59): modal windows for `IoRequest` dialog kinds,
    answered with `machine.respond_dialog`; while typing, a hint predicts
    the `$a1` status the syscall will return, using the syscalls' own
    parsers (`parse_dialog_int`, `parse_f32`, `parse_f64`; for 54 the length
    in characters, one Latin-1 byte each). Answers are replayed after
    step-back (§4.7).
  * **Welcome** on first run (toggle "Show tips when the simulator starts"
    in Settings ▸ Display; Help ▸ Welcome tips reopens it), **Keyboard shortcuts** (every shortcut, including the
    Stages section and the editor's keys; its Licenses link opens About),
    **About MIPS/LAB**.

### 9.6 The stages' surfaces

* **Write**. The Editor (`panels/editor/`) is an `egui::TextEdit` with a
  syntax-highlighting layouter (mnemonics, pseudo mnemonics, directives,
  registers, numbers, strings, chars, comments, labels, macro params;
  colours from the palette), cached by revision; an identifier directly
  followed by ':' is a label definition even when it is a mnemonic (§5.1).
  Around it: file tabs (the main file, then read-only tabs for each
  `.include`d file), a gutter with line numbers, breakpoint dots
  (`ToggleBreakpointAtLine`), the PC line and diagnostic marks, squiggles
  under the token a diagnostic points at, an overview ruler, a long-line
  marker, a single-row find/replace with match case, whole word and
  regular expressions (`regex-lite`), go to line with a hint, Tab inserts
  spaces, auto-indent, Ctrl+/ toggles `#` comments, and a footer (Ln, Col,
  MIPS32 assembly, tab width, problem count). Hovering a word shows a hover
  card (the docs summary, the register's conventional use and a
  "preserved" verdict only when `RegisterDoc::convention()` gives one,
  plus "on this line" diagnostics); clicking a squiggle opens the error
  popover with its quick fix. F1 opens the Reference card of the word at
  the caret; on a label, macro or `.eqv` constant the program defines it
  jumps to the definition. A blank document shows a start chooser (a
  template or an example to start from). Problems come from `doc.problems()`: the last
  assembly of this revision or the live check, which assembles the text on
  a worker thread 350 ms after the last change and runs the lints
  (`live_check.rs`, `lints.rs`: unused data labels, the delay-slot check as
  one grouped card while delay slots are off, `$k0`/`$k1` writes outside
  `.ktext`). Quick fixes come from "did you mean" in assembler messages
  (`quickfix.rs`) and apply as one undo step. The dock: **Reference** (the
  card for the caret's word, pinned by F1, with Insert template and
  did-you-mean), **Outline** (sections and labels; the one holding the
  caret is hot), **Problems** (cards with locations and fixes), **Examples**
  (opened through the unsaved prompt as a copy, D17). Every change calls
  `doc.mark_edited()`; `nav.editor_line` scrolls to a line.
* **Assemble**. The **Listing** (`panels/text_segment/`): `.text`, `.data`
  and (when the program has kernel text) `.ktext` segments; ADDRESS, CODE,
  BASIC, LINE, SOURCE columns; pseudo-instruction parts shown or folded
  ("Show pseudo expansions"); Hex / binary code; a stale banner and the
  dock-wide stale strip when the source changed since the build (with the
  changed-line hunks of `text_diff.rs`); a warnings strip; a footer; the
  failure view after a failed assembly (with Locate file… for a missing
  include). Selecting a row drives **Encoding** (bit fields, format,
  operation with this line's operands, little-endian bytes, the whole
  expansion; a data word read six ways). **Report** (`build_report.rs`):
  the status card, counts (instructions, data bytes, labels, pseudo-ops,
  procedures, includes), the instruction mix, message cards (folded after
  the last whole card, "… and N more messages · Show all") and the call to
  action. **Labels & Variables** (`Tab::Symbols`): every label with
  address, type, value, segment, global and line; type is `code` for text
  labels, else the declaration at its address from `Program::data_items`
  (§5.6: `.word ×3`, `.asciiz`, `.double`, `.space 32`); values are read
  as declared (integers, `→name` for a word holding a label's address,
  floats, quoted strings, `.space` as text, words or hex); a failed attempt
  shows its labels from `AsmReport::symbols`. **Memory layout**: the eight
  regions (MMIO, .kdata, .ktext, stack, heap, .data, $gp / .extern, .text)
  with addresses and notes, the handler line ("no handler — exceptions stop
  the program", D29), bitmap overlaps and "deepest recursion seen: {n}
  frames ({label})" (D28). A failed assembly keeps the last good build
  loaded (D18): `doc.kept_build_at` makes the failure view and the Report
  say "your last good build ({hh:mm}) is untouched".
* **Run**. The **Code view** (`panels/code_view/`): the source of the
  loaded build (snapshotted at assembly), the PC row, breakpoints in the
  gutter, per-line hints of what each line did the last time it ran and
  `next →` for the PC line (from `Machine::preview_next`), `(last time)`
  for older values, a counts mode (`exec_count`), a crumb (`main ▸ fact ×3 ▸
  line 89`) and at most one story banner from the run situation (paused at
  a breakpoint with Disable / Remove, exception with no handler, handler
  loop after 100 repeats, bad jump, rewound, end of history, silent
  division by zero, …); follow-PC scrolling, a context menu (Inspect this
  instruction, Set / Clear breakpoint, Run to here, Show in Memory, Show in
  Pipeline, copy address / machine code / basic instruction / source).
  **Machine**: the data path of the next instruction (PC → Instr → Regs →
  ALU → Data mem, lit by what it uses), the write-back bracket, an alert,
  and the memory segments with the bus line at the bottom; each part links
  to its Reference topic. **Pipeline**: a compact timeline with a pager, the
  hazard sentence and a CPI foot; Show in Pipeline selects the newest row
  with a PC (D27). **Devices**: the bitmap display and the keyboard &
  display side by side (settings mode for unit, display size and base;
  chips `{n} keys queued`, or with the cap `{n} / 16 queued` and `RX overrun
  · {n} keys lost`; an overlap warning when the display overlaps program
  data). **Inspector**: the card of the selected or current instruction
  (fields, format, operation, operand values, branch target and whether it
  is taken, memory address), the decoder playground and the Number
  converter. **Registers** (a 4-column grid with change, bad and warning
  outlines and notes, edit popover), **FPU** (singles, doubles of even
  pairs, condition flags), **CP0** (banner, BadVAddr / Status / Cause / EPC
  cards with bit chips and state notes; badge ● or ◐), **Memory** (Words /
  Bytes / Words + Binary views, jump chips, Go to with format, the edit
  card, recent writes, `$sp`/`$fp`/`$gp` and label notes, BadVAddr outline;
  writes `nav.memory_view`), **Stack** (the words from `$sp` up, grouped
  into frames from the core call stack with the saved slots named, repeated
  frames folded, a runaway-recursion banner at ≥ 1,000 frames; badge ▲),
  **Variables** (the program's data labels as declared with live values,
  expansion, Watch and Show as, D24), **Console** (wrapped output with
  control-character tokens and folded repeats, the trimmed strip, the input
  bar with type-ahead, its prompt and validation for ReadInt / ReadFloat /
  ReadDouble, single-key ReadChar, a multi-line paste queue, D45; Load
  input… with ⟳, Copy, Save…, Clear; a footer with the halt status) and
  **Messages** (the log with kind chips, time, kind and location columns,
  grouped repeats `×N`, at most 10,000 entries with a cap strip, click →
  `GotoSource`). Values changed by the last step are outlined; while
  paused, registers and memory can be edited (`Machine::edit_registers`
  / `edit_memory`), and Back undoes the edit.

### 9.7 Run model

* **Run loop** (`run_loop.rs`, on the UI thread): at Max speed
  `Machine::run(10_000)` repeatedly for about 12 ms per frame, then
  `request_repaint()`; at a paced speed it credits `dt × speed` and steps
  one instruction at a time (`request_repaint_after`). A `sleep` syscall
  pauses for its duration. Breakpoints are checked before every instruction
  except the first of a command. Step over / Step out (§4.7 goals) run at
  maximum speed whatever the speed setting, check `goal_reached` before
  every executed instruction, and stop at breakpoints, input waits and
  halts; Pause, Back and Reset cancel them. Machine events are drained into
  the Messages log every frame (`DivByZero` as a Warning).
* **Run situation** (`run_state.rs`): `classify` turns the machine, the run
  view and the loop into `RunSituation { phase, last, overlays, step }`
  once per frame (`Phase`: Idle, Ready, Running { goal, sleeping },
  Waiting, Paused, Finished { code, exit2 }, DroppedOff, Stopped(Stop);
  `LastStop`: why the machine is where it is; overlays: in the exception
  handler, a handler loop, rewound, …); the header, the status bar,
  the Code view's banner and crumb, the Machine tab and the console read
  it. `HANDLER_LOOP_MIN` = 100 repeats of the same exception (= RB's
  `STUCK_REPEATS`, D59); the stuck-handler diagnostic is logged once the run
  stops.
* **Rewind and replay** (`app/run.rs`): the newest step reached is a
  high-water mark. Back and history-bar seeks move behind it ("rewound");
  Step, Continue and forward seeks replay the same recorded future (dialog
  answers included). Seeks ignore breakpoints and stop before file syscalls
  13–16 with "Replay stopped before a file syscall — Step (F7) runs it
  again." (D32, D33). A load, reset, assembly or debugger edit drops the
  recorded future (`on_timeline_reset`, `on_state_edited`).
* **Run again** (D4): F5 on a halted program is Reset + Run
  (`UiState::can_run()` is true when halted).
* **Breakpoints** (`app/breakpoints.rs`, `breakpoint_list.rs`) are kept by
  source line (file, line, word of the expansion): across reassembly, also
  after a failed one; when another file is opened (remembered per file
  path, at most 50 files); and across restarts (in the session). The
  `BreakpointBook` is the single source: enabled breakpoints go to the
  machine, disabled ones are kept apart (never stop execution) and stored
  too; hit counts are counted per address, cleared on load, assemble and
  Reset, and not rewound by Back (D12). Clear all breakpoints also forgets
  the remembered lines, with Undo.
* **Assembling** (`app/assemble.rs`): `assemble_report(&doc.text, &AsmOptions
  { allow_pseudo, delay_slots, file_name, base_dir })`; the `BuildReport`
  goes to `doc.last_build` after every assembly, success or failure. On
  success `machine.set_config(..)` (with `working_dir = doc.dir()`),
  `machine.load(..)`, the breakpoints map back to addresses and the Code
  view's sources are captured; on failure the last good build stays loaded
  (D18). Run and Step assemble first when the source changed and
  auto-assemble is on. `.include`d files have their modification times
  recorded; when one changes on disk (checked about once a second while a
  program is loaded, and before Run, Step, Reset, F9 and exports) the
  program counts as out of date and a warning is logged once.
* **Files** (`app/files.rs`, `files.rs`): rfd dialogs (`*.asm *.s *.mips`),
  the unsaved prompt on New / Open / Examples / Exit (the close request is
  intercepted with `ViewportCommand::CancelClose`), recent files, dropped
  files (with a drop hint), the window title with the file and a modified
  marker. Files are decoded with `syscalls::decode_text` (UTF-8 with or
  without a BOM, or UTF-16 with one, converted with a logged warning; text
  that looks like UTF-16 without a mark or is not valid UTF-8 is logged
  too); the line ending found (LF or CRLF) is kept when saving.

### 9.8 Persistence

eframe storage keys (`persist.rs`). Every stored struct uses serde defaults,
so older files load and newer fields start at their default.

| Key | Holds |
|---|---|
| `mips.settings` | `Settings` (theme + `phosphor` (D60), text sizes, `MachineConfig` incl. `key_queue_cap`, assembler options, formats, speed, bitmap and pipeline options, recent files, `live_check`, `lint_hints`, `listing_show_expansions`, `show_welcome`, …) |
| `mips.session` | `Session`: the file path, the text when it is not safely on disk (untitled or unsaved) with `dirty` and `draft_at`, the example name, the line ending, `breakpoints` and `disabled_breakpoints` by source line |
| `mips.breakpoints` | `BreakpointStore`: breakpoints per file path (at most 50 files), with `disabled` |
| `mips.wb.write`, `mips.wb.assemble`, `mips.wb.run`, `mips.wb.run_compact` | one `StageLayout` each: the `DockState<Tab>`, `user_sized`, `hidden_groups`, `hidden_tabs` (field-level defaults; no struct-level default) |
| `mips.wb.meta` | `WbMeta { version: WB_LAYOUT_VERSION (1), legacy_layout_seen }` |

* Each stage layout decodes on its own: a missing one (while others are
  stored) or one that fails to decode or cannot be repaired by the
  normalisation gets its default, with a one-time `StageReset` note.
* **Legacy `mips.dock`**: the old single-dock layout is only checked for
  presence and never written again. When no `mips.wb.*` key exists but
  `mips.dock` does, every stage gets its default and the one-time note
  "Panel layout reset for the new Write · Assemble · Run workbench. View ▸
  Reset layout restores it any time." is shown (D15). `mips.dock` is left
  untouched, so an older build still finds its layout.
* On start the session is restored: the file is reopened (a card says so;
  if it is gone, a card says why and the path leaves Recent), or the
  unsaved draft is restored with a card ("from {hh:mm}"). Restore cards are
  held while Welcome is open and live 10 s after it closes.

### 9.9 Keyboard shortcuts (`shortcuts.rs`)

| Keys | Action |
|---|---|
| F3 | Assemble |
| F5 | Run / Continue; Run again when the program has finished (D4) |
| F6 | Pause |
| F7 | Step |
| F8 | Back (step back) |
| F9 | Toggle breakpoint (editor line in Write, selected row in the Listing or Code view, else the PC) |
| F10 / F11 | Step over / Step out |
| F12 | Reset |
| Ctrl+1 / Ctrl+2 / Ctrl+3 | Show Write / Assemble / Run (D8) |
| Ctrl+N, Ctrl+O, Ctrl+S, Ctrl+Shift+S | New, Open, Save, Save as |
| Ctrl+F, Ctrl+H, Ctrl+G, Ctrl+/ | Find, Replace, Go to line, Toggle comment (from any stage: they switch to Write, D62) |
| Ctrl+Z / Ctrl+Y, Ctrl+X / C / V | Editor undo / redo, cut / copy / paste |
| F1 | Reference for the word at the caret (Write dock card; the Reference window elsewhere, D10) |

The shell's shortcuts (`shortcuts::SHELL`) match their modifiers exactly
(Shift+F5 is not Run) and are consumed before the panels draw. Modals block
them (D61); the Reference window and the tool windows do not. Help ▸
Keyboard shortcuts lists everything, including a Stages section and the
editor's own keys.

### 9.10 Tests and screenshots

* Shared, frozen harnesses: `panels/testing/` (`TestCtx`, the panel
  harnesses `paint`, `regs`, `editor`, `reference`, `audit`, `scenarios`)
  and the app `Harness` in `app/tests/mod.rs` (`Harness::new()` starts with
  Welcome closed; `with_welcome()` opens it). Pure logic (classifiers,
  stage models, text builders) has table-driven tests.
* Performance checks never assert wall-clock time in the normal run; they
  are `#[ignore]` benches that print numbers (`large_documents_stay_fast`
  stays a normal test). The core benchmark (§4.7) must stay ≥ 5 M
  instructions/s.
* **Shots** (`shots.rs`, test-only): `Shot` renders the real `MipsApp`
  headlessly with egui_kittest + wgpu at 1 px per point and saves PNGs to
  `target/shots/<package>/`. Shot tests are `#[ignore]` and named
  `shots_<package>_…`; run them one at a time (wgpu crashes when they run
  in parallel): `cargo test -p mips-gui --lib -- --ignored shots_<package>_
  --test-threads=1`. `docs_shots.rs` renders the README screenshots
  (`shots_docs_*`), which are copied into `docs/screenshots/`.
* The gate for every change: `cargo build --workspace`, `cargo test
  --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo fmt --all -- --check`.

### 9.11 Core additions for the workbench

The overhaul added to mips-core only what the GUI needs to show, without
changing execution results or the CLI's output (details in §4.7, §5.6, §6):

* the shadow **call stack** (`call_stack`, `CallFrame`, `FrameKind`,
  `call_stack_dropped`) and **deepest call** (`deepest_call`, `DeepestCall`);
* **execution counts** (`exec_count`, `exec_counts`);
* a side-effect-free **preview** of the next instruction (`preview_next`,
  `Preview`, `RegSlot`, `MemPreview`);
* **undoable debugger edits** (`edit_registers` with `RegTarget`,
  `edit_memory`);
* **dialog replay** after step-back (`replay_answers`,
  `clear_dialog_replay`);
* the **division-by-zero event** `MachineEvent::DivByZero { pc }` and
  `last_div_by_zero()` (D49);
* the opt-in **keyboard queue cap** (`MachineConfig::key_queue_cap`,
  `Devices::KEY_QUEUE_CAP` = 16, `dropped_keys`, `queued_keys`; D31);
* the console's **dropped lines** count (`Console::dropped_lines`);
* the assembler's **symbols and data items on failure**
  (`AsmReport::{symbols, data_items}`);
* **pipe tables** in the docs markdown and the "Who saves what" table (D53).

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
  [--no-pseudo] [--no-echo] [-q|--quiet] [-- ARG...]`; input from
  `--input`/`--input-file` or stdin, dialogs on stdin/stderr; exit code =
  program exit code, 2 assembly error, 3 runtime error, 4 step limit (64
  usage, 66 unreadable file, 74 I/O error). Undo history is off
  (`history_limit: 0`). `mips-cli --help` describes everything below.
  * **Program arguments**: everything after `--` becomes
    `MachineConfig::program_args` (§4.7: `$a0` = argc, `$a1` = argv),
    uninterpreted; with no file before `--`, the first argument after it is
    the file (`run -- -odd.asm`). A second positional argument without `--`
    is an error that points to `--`.
  * **Standard output** carries the console output and the text the program
    writes to the MMIO display (`0xffff000c`; a form feed is passed on as
    byte 0x0c), in the order written, each Latin-1 byte as its character
    (UTF-8). The CLI steps the machine itself (`Machine::step` in a loop; no
    slower than `run`) and after every step takes the console text printed
    since the last step by logical position (`Console::text_since`), then
    lets the console drop it (`discard_before`). It sets
    `Console::set_limit(usize::MAX)` after `load`, so nothing is trimmed
    before it is taken (one write syscall can print up to 16 MiB, more than
    the usual 4 MiB) and memory stays bounded by one step's output. Display
    text comes from `Devices::capture_output(true)` / `take_output()` (§6.1);
    one step changes the console or the display, never both. Output is
    buffered in 64 KiB chunks and flushed per 1,000,000-step burst, before
    every line on stderr, before reading input and before a sleep.
  * **Notes** on stderr for `MachineEvent`s ([exception] / [interrupt] /
    [info], e.g. the absolute path of every file opened) come right after the
    step that caused them, starting on a fresh line when stdout and stderr
    share a terminal (so do trace lines and dialog prompts). Consecutive
    identical notes are printed 3 times, then counted; one line "... happened
    N more times (not shown)" sums them up when a different note arrives or
    the run ends. After 100 repeats of the same exception with at most one
    user-mode step in between, a note explains that the handler must add 4
    to EPC before eret (for an interrupt: acknowledge the device). `-q` hides
    assembler warnings and all notes (errors are still printed). A runtime
    error is followed by "  at line N: <source>", or, for an address without
    an instruction that a jump led to, "  jumped here from line N: <source>"
    (`Machine::last_transfer`). Hints never name GUI menus (§2); the CLI names
    its own flags ("note: --self-modifying turns on self-modifying code",
    "note: --no-pseudo is on; remove it to allow pseudo-instructions" for any
    error that says "turn on pseudo-instructions").
  * **Keys**: `--keys TEXT` (escapes as for `--input`; one Latin-1 byte per
    character) is queued with `devices.push_key` after load, as if typed in
    the GUI's Keyboard & Display (§6.1). At the step limit, a program that
    polled the keyboard (loads from 0xffff0000–0xffff0007 in the trace) with
    no key left gets a note naming `--keys`.
  * **Input** is handed to the machine one line at a time (`--input` escapes
    `\n`, `\t`, `\\`, `\r` dropped; CRLF → LF; a final line without newline
    gets one; `--input-file` is used as is, without `\n` escapes); consumed
    input is echoed into the transcript unless it is typed live at a
    terminal (no `--input`/`--input-file` and stdin is a terminal) or
    `--no-echo` is given. When the input is exhausted the CLI calls
    `machine.end_input()` (§6 "End of input"), so reads see end of input
    instead of blocking. Input lines (stdin, `--input-file`) that are not
    valid UTF-8 are read as Latin-1 (one character per byte), with one note.
  * **Text files**: source files and `--input-file` are read with
    `mips_core::syscalls::decode_text`: UTF-8 (a BOM is dropped) or, with a
    UTF-16 LE/BE byte-order mark, converted from UTF-16 with a note; invalid
    UTF-8 in a source is replaced with a warning (none for text with NUL
    characters: the assembler reports UTF-16 text itself, and such a line is
    not quoted). In diagnostics and runtime locations, `.include`d files are
    named by their path relative to the main file's folder (`a/util.asm`,
    §5.2).
  * `mips-cli asm <file.asm> [--format hex|bin|listing] [--delay-slots] [--no-pseudo]`
    prints machine code. `hex`/`bin` are a memory image of
    user `.text` from 0x00400000: line i is the word at 0x00400000 + 4i;
    gaps, including one before the first instruction, are filled with zero
    words and a note on stderr names them. The image is streamed (bounded
    memory), and a warning names a fill of more than 1 MiB.
