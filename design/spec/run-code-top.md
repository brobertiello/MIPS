# Run stage · Code view, run controls, history bar and top dock

Area id: **run-code-top** (change ids `RUN-xx`, core changes `RUNCORE-xx`).

Design sources (project `wb/project`, see `canvas.json`): `WbRun.dc.html` (28 states,
wrappers `WbRun*.dc.html`), `DockRunTop.dc.html` (tabs machine / pipeline / devices /
inspector × 13 states, wrappers `DockRunTop*.dc.html`, `EdgeRunTop*.dc.html`),
`DesignSystem.dc.html` (tokens, type, code-row states), `WbRunDark` / `WbRunPhosphor`,
`WbNarrow` (1280 / 1024). Reference renders: `scratchpad/planshots/run-code-top/*.png`.

Status tags used below: **EXISTS** (works today, keep behaviour; file ref given),
**RESTYLE** (same widget, new look), **RELAYOUT** (same features, new arrangement),
**NEW** (does not exist today), **CHANGE** (behaviour changes).

Out of scope here (other areas): the header chrome itself (logo, stage tabs, settings/help
buttons, *rendering* of the run buttons), the status bar text, the console dock, the
bottom dock (registers/FPU/CP0/memory/stack/variables), the Assemble stage listing, all
windows/dialogs. This area supplies **models** those areas consume where the design ties
them to run state (run controls, run situation, history).

---

## 0. Summary of what this area builds

| # | Piece | Today | Target |
|---|---|---|---|
| 1 | Run **CODE view** (source listing with live value hints, banners, crumbs) | NEW (today only the per-word Text Segment table, `panels/text_segment.rs`) | `panels/code_view.rs` + `panels/code_view/*` |
| 2 | **Run situation** model (one classification of the ~28 run states shared by code view, status bar, console, docks) | partial (`status_bar::StatusKind`, `RunInfo`) | `run_state.rs` NEW |
| 3 | **Run controls** model (labels, keys, enablement, tooltips, primary-button kind per state) | partial (`commands::UiState`, `toolbar.rs`) | `run_controls.rs` NEW (rendered by the shell header) |
| 4 | **History bar** (step scrubber, breakpoint-hit ticks, recorded future) | NEW | `history_bar.rs` NEW |
| 5 | Top dock **Machine** tab (data path, write-back loop, memory segments) + narrow **Machine strip** | NEW | `panels/machine.rs` + `panels/machine/*` |
| 6 | Top dock **Pipeline** tab (compact 560×330 layout) | EXISTS `panels/pipeline.rs` (+ `details.rs`, `diagram.rs`, `text.rs`) | RELAYOUT + RESTYLE + small NEW bits |
| 7 | Top dock **Devices** tab (bitmap + keyboard side by side, settings mode, focused-keys mode) | EXISTS as two tabs `panels/bitmap.rs`, `panels/keyboard.rs` | `panels/devices.rs` NEW (reuses both), RESTYLE |
| 8 | Top dock **Inspector** tab (card + playground + converter) | EXISTS `panels/inspector.rs` (+ `analysis.rs`, `converter.rs`, `playground.rs`, `fields.rs`) | RELAYOUT + RESTYLE + small NEW bits |
| 9 | Run handling in the shell (Run again, rewind/replay, breakpoint hits, handler-loop detection, snapshot clock) | EXISTS in `app.rs` lines ~877–1440 | moved to `app/run.rs` (RUN-00) and extended |
| 10 | mips-core: shadow call stack, per-instruction execution counts, side-effect-free preview of the next instruction | NEW | `mips-core/src/machine/{call_stack,preview}.rs`, `machine.rs`, `history.rs` |

---

## 1. Tokens and typography used by this area

All colours come from the theme token set of `DesignSystem.dc.html` (shared contract
**C-TOKENS**, owned by the design-system area; accessor assumed `theme::tokens(ui) -> &Tokens`,
field names = design token names in snake_case). Never hard-code hex in widgets.

| Token (`Tokens` field) | Light (Blueprint) | Dark | Phosphor (proposed) | Used here for |
|---|---|---|---|---|
| `canvas` | `#F3F6FA` + 24 px grid `#DCE5F0` | `#1E1F22` + grid `#25272B` | `#050805` scanlines | page behind panels |
| `panel` | `#FFFFFF` | `#2B2D31` | `#070B07` | code panel, docks, chip fills |
| `raised` | `#EEF2F8` | `#35373C` | `#0E1A0E` | history track, effect box, selected code row, neutral banner |
| `field` | `#E8EEF8` | `#383A40` | `#13240F` | running row, cpu boxes, op field |
| `input_bg` | `#FFFFFF` | `#1E1F22` | `#050805` | text inputs |
| `ink` | `#10233F` | `#F2F3F5` | `#7CFC9A` | primary text, frames (light), operands |
| `body` | `#2C3E58` | `#DBDEE1` | `#6EE88B` | notes, hazard sentence |
| `muted` | `#4A5B74` | `#B5BAC1` | `#5ED27E` | crumb, captions, inactive tabs, line numbers on tinted rows |
| `faint` | `#5F7088` | `#949BA4` | `#3FA35A` | line numbers, comments, hints (panel only) |
| `disabled` | `#9AABC2` | `#6D6F78` | `#2E6B3D` | disabled buttons, off machine parts, dim hints |
| `accent` | `#1F5FD1` | `#E8915A` | `#C8FFD4` | links, active tab bar, running bar, ticks |
| `on_accent` | `#FFFFFF` | `#1E1F22` | `#050805` | text on accent fills |
| `label` | `#C2410C` | `#F0B232` | `#E6FFEC` | code labels, section labels (DECODE), history knob |
| `hi_bg` / `hi_ink` | `#FFF1D6` / `#9A3412` | `#3A3226` / `#F0B232` | `#7CFC9A` / `#050805` | current line, hot segment/field, changed option |
| `border` | `#9AABC2` | `#4E5058` | `#2E6B3D` | chips, inputs, segments |
| `dashed` | `#B7C4D6` | `#3F4147` | `#1F4A2A` | dashed rules |
| `cell_border` | `#DCE5F0` | `#3F4147` | `#1F4A2A` | disabled borders, off-arrow, hatch |
| `frame` (width, colour) | 2 px `#10233F` | 1 px `#4E5058` | 1 px `#7CFC9A` | panel outline |
| `rule` | 1 px `#10233F` | 1 px `#3F4147` | 1 px `#2E6B3D` | header/tab-bar bottom rule |
| `radius` / `btn_radius` | 0 / 0 | 8 / 6 | 0 / 0 | panel and button corners |
| `error` / `error_bg` / `error_ink` | `#B91C1C` / `#FDECEC` / `#7F1D1D` | `#F2777A` / `#3D2526` / `#FBD0D1` | `#FF6B6B` / `#2A0E0E` / `#FF9B9B` | error banners/rows/boxes |
| `ok` / `ok_bg` / `ok_ink` | `#15803D` / `#ECFDF3` / `#14532D` | `#6FCF97` / `#22332A` / `#BFEFD2` | `#7CFC9A` / `#0E1A0E` / `#7CFC9A` | finished banners, RX ready |
| `warn` / `warn_bg` / `warn_ink` | `#B45309` / `#FFF6E5` / `#7C2D12` | `#F0B232` / `#352C1A` / `#F7D58A` | `#FFC857` / `#211A08` / `#FFD98A` | warning banners/rows, dropped notice |
| `info_bg` / `info_line` / `info_ink` | `#E8EEF8` / `#1F5FD1` / `#10233F` | `#35373C` / `#E8915A` / `#F2F3F5` | `#0E1A0E` / `#C8FFD4` / `#7CFC9A` | handler / interrupt / step-over banners |
| `bp` / `bp_off` | `#B91C1C` / `#9AABC2` | `#F2777A` / `#6D6F78` | `#FF6B6B` / `#2E6B3D` | gutter dots |
| `focus` (+style) | `#1F5FD1` solid | `#F0B232` solid | `#E6FFEC` dashed | 2 px focus ring |
| `primary_bg` / `primary_fg` | `#10233F` / `#FFFFFF` | `#F2F3F5` / `#1E1F22` | `#7CFC9A` / `#050805` | Continue / Run / Run again |
| `pause_bg` / `pause_fg` | `#C2410C` / `#FFFFFF` | `#F0B232` / `#1E1F22` | `#FFC857` / `#050805` | Pause |
| `cpu_border` / `cpu_bg` / `cpu_fg` | `#1F5FD1` / `#E8EEF8` / `#10233F` | `#E8915A` / `#35373C` / `#F2F3F5` | `#7CFC9A` / `#0E1A0E` / `#7CFC9A` | machine CPU parts |
| `mem_border` / `mem_bg` / `mem_fg` | `#C2410C` / `#FFF1D6` / `#10233F` | `#F0B232` / `#3A3226` / `#F2F3F5` | `#7CFC9A` / `#7CFC9A` / `#050805` | machine memory parts, write-back loop |
| `off_border` / `off_fg` | `#DCE5F0` / `#9AABC2` | `#3F4147` / `#6D6F78` | `#1F4A2A` / `#2E6B3D` | unused machine parts |
| `cur_bg` / `cur_bar` / `cur_ink` | `#FFF1D6` / `#C2410C` / (none) | `#3A3226` / `#F0B232` / (none) | `#7CFC9A` / `#E6FFEC` / `#050805` | current (next) code row |
| `run_bg` / `run_bar` | `#E8EEF8` / `#1F5FD1` | `#35373C` / `#E8915A` | `#0E1A0E` / `#C8FFD4` | running code row |
| `bad_bg` | `#FDECEC` | `#3D2526` | `#2A0E0E` | faulting code row |
| `warn_line_bg` | `#FFF6E5` | `#352C1A` | `#211A08` | warning code row |
| `syn.{ins,pseudo,dir,reg,num,str,com,lab,mac}` | `#1F5FD1 #0E7490 #7E22CE #10233F #15803D #9A3412 #5F7088 #C2410C #A21CAF` | `#E8915A #F2B48A #C8A2E0 #F2F3F5 #8FD19E #E3C08D #949BA4 #F0B232 #E39BD0` | `#C8FFD4 #A8F5BC #E6FFEC #7CFC9A #7CFC9A #B8F7C6 #3FA35A #E6FFEC #A8F5BC` | code columns; `syn_w` ins/lab = 600 (700 Phosphor) |
| `stage.{IF,ID,EX,MEM,WB,ST,FL}` (bg/fg) | IF `#E8EEF8/#10233F` ID `#D5E1F5/#10233F` EX `#1F5FD1/#FFFFFF` MEM `#C2410C/#FFFFFF` WB `#10233F/#FFFFFF` ST(`**`) `#FFF1D6/#9A3412` FL(`×`) `#F3F6FA/#9AABC2` | IF `#35373C/#F2F3F5` ID `#4E5058/#F2F3F5` EX `#E8915A/#1E1F22` MEM `#F0B232/#1E1F22` WB `#F2F3F5/#1E1F22` ST `#3A3226/#F0B232` FL `#25272B/#6D6F78` | IF `#0E1A0E/#7CFC9A` ID `#1F4A2A/#C8FFD4` EX `#7CFC9A/#050805` MEM `#C8FFD4/#050805` WB `#E6FFEC/#050805` ST `#211A08/#FFC857` FL `#050805/#2E6B3D` | pipeline cells |
| `screen` / `screen_fg` | `#10233F` / `#E8EEF8` | `#111214` / `#DBDEE1` | `#0E1A0E` / `#7CFC9A` | keyboard & display screen |
| `shadow_pop` | `4 4 0 rgba(16,35,63,.15)` | `0 4 12 rgba(0,0,0,.35)` | glow | menus/tooltips in this area |

Rules carried from the design system (enforce in this area): `faint` only on `panel`/`canvas` —
on any tinted row (cur, run, warn, bad) line numbers and comments switch to `muted`.
Phosphor: on `cur_*` rows every glyph is `cur_ink` and syntax colours switch off. Never colour
alone: breakpoints are dots, error hints start with `✕`, warning hints with `⚠`.

Colours seen in `DockRunTop` that are not tokens map as: `#F7F9FC` (focused key-capture
fill) → `canvas`; `#BDEBCB` (hovered converter bit) → `ok_bg` + 2 px `ink` border;
`#166534` (RX ready chip text) → `ok_ink`; `#D5E1F5` → `stage.ID.bg`.

**Typography roles** (shared contract **C-TYPE**, owned by the design-system/appearance area; sizes
are design px at 1.0 scale and scale with `settings.font_size / 14` for Sans and
`settings.code_font_size / 13` for Mono; fallback to egui default fonts until the IBM Plex TTFs land):

| Role | Spec | Where in this area |
|---|---|---|
| `Section` | Sans 700 · 12 · letter-spacing +0.1 em | `CODE`, `HISTORY` |
| `SectionSmall` | Sans 700 · 12 (11 for DECODE/ASSEMBLE) · +0.08 em | `BITMAP DISPLAY`, `KEYBOARD & DISPLAY · ffff0000`, `DECODE`, `ASSEMBLE` |
| `Tab` | Sans 600 · 12 | dock tabs |
| `Button` | Sans 600 · 12 + key in Mono 400 · 12 | run controls, banner action chips |
| `Body` | Sans 400 · 12.5 / 18 | banners, notes, crumb (12), machine lead (12) |
| `Caption` | Sans 400 · 11.5 / 16 | strip, chips (11), devices notes (11/16) |
| `Code` | Mono 400 · 13 / 25 | code rows |
| `Values` | Mono 400 · 12 / 22 | history label, effect box, machine values (11) |
| `CodeHint` | Mono · 12, weight per row kind (400/600/700) | right-hand hint column |
| `Display` | Mono 600 · 18 | Inspector instruction title |
| `Grid` | Mono 600 · 10.5 | pipeline cells / cycle numbers |

Weights 600/700 need separate font families (`plex-sans-600`, `plex-sans-700`,
`plex-mono-600`) registered by the font hook; until then render with the regular family
(egui `RichText::strong()` only changes colour, so do **not** rely on it for weight).
Every symbol this area paints must stay in the font fallback chain (Plex first, then
egui's Ubuntu/Hack/NotoEmoji/emoji-icon). Glyphs used: `◀ ▶ ▾ ▴ ▸ ❚ ↻ ⮩ ◔ ⏳ ⚡ ■ ✔ ✕ ⚠ ▲ ● → ← ↺ ↵ ⤢ … · ×  ² ³ ¹ − ÷ ≥ ▓ ✓`.
`run_controls` paints its button icons (back triangle, pause bars, circular arrow, play
triangle) as vector shapes instead of glyphs. Extend `toolbar::tests::ui_glyphs_render`
(or a new test in this area) to every glyph in the list above.

---

## 2. Run situation model (`run_state.rs`, NEW — RUN-01, shared contract C-RUNSTATE)

One pure classification of "where the run is", computed once per frame by the shell and
handed to panels. The code view, history bar, run controls, top dock, status bar (shell),
console dock and CP0 notes (bottom dock) all read it, so the 28 design states stay
consistent.

```rust
// crates/mips-gui/src/run_state.rs
pub enum Phase {
    Idle,                                    // no program loaded
    Ready,                                   // loaded or reset, step 0
    Running { goal: Option<StepKind>, sleeping: Option<Duration> },
    Waiting(IoRequest),                      // console read or dialog (syscalls 50–59)
    Paused,                                  // Status::Ready, step > 0, not running
    Finished { code: i32, exit2: bool },     // syscall 10 / 17
    DroppedOff,                              // ran past the last instruction
    Stopped(Stop),                           // Halt::Error
}
pub enum Stop {                              // derived from RuntimeError + context
    MemFault { cause: ExceptionCause, pc: u32, addr: u32, align: u32, text_store: bool },
    Overflow { pc: u32 },
    Trap { pc: u32 },
    Break { pc: u32, code: u32, in_div: bool },          // in_div: break inside a div/divu/rem pseudo expansion
    ReservedInstruction { pc: u32 },
    BadJump { from: Option<ControlTransfer>, target: u32 }, // fetch AdEL / non-instruction / PC outside code
    InvalidSyscall { pc: u32, service: u32 },
    Other { pc: u32, message: String },
}
pub enum LastStop {                          // why the machine is paused where it is (shell-maintained)
    Loaded, Step, StepBack, Seek,
    UserPause { during: Option<StepKind> },  // F6
    Breakpoint { addr: u32, hit: u32 },
    RunTo { addr: u32 },
    GoalDone { kind: StepKind, from: u32, count: u64, callee: Option<u32> },
}
pub struct Overlays {
    pub in_handler: Option<HandlerInfo>,     // Status.EXL = 1 and PC in .ktext
    pub handler_loop: Option<u64>,           // same (cause, EPC) exception taken ≥ HANDLER_LOOP_MIN times in a row
    pub rewound: Option<(u64, u64)>,         // (current step, newest recorded step) when current < newest
    pub history_off: bool,                   // history limit == 0
    pub history_full: bool,                  // history.len() == limit
    pub back_refused: Option<BackRefusal>,   // F8 pressed with nothing to undo / history off (until next command)
    pub silent_div_zero: Option<u32>,        // PROPOSED: addr of a div/divu that divided by 0 and whose HI/LO are still stale
}
pub struct HandlerInfo { pub cause: ExceptionCause, pub epc: u32, pub interrupt: Option<IrqSource> }
pub enum IrqSource { Keyboard { key: u8 }, Display }
pub struct RunSituation { pub phase: Phase, pub last: LastStop, pub overlays: Overlays, pub step: u64 }

pub fn classify(machine: &Machine, view: &RunView, runner: &RunLoop, now: Instant) -> RunSituation;
pub const HANDLER_LOOP_MIN: u64 = 100;
```

`RunView` (same file) is the shell-maintained state the classification needs and the
panels read through `PanelCtx` (contract **C-PANELCTX**: shell adds `pub run_view: &'a RunView`
to `PanelCtx`):

```rust
pub struct RunView {
    pub last: LastStop,
    pub newest_step: u64,                  // high-water mark of stats.instructions in this timeline
    pub bp_hits: BTreeMap<u32, u32>,       // addr → hits since load/reset (shared with Breakpoints window)
    pub hit_steps: Vec<(u64, u32)>,        // (step, addr) of every breakpoint stop, newest last, capped 10,000
    pub exception_repeat: Option<(ExceptionCause, u32, u64)>, // (cause, pc, consecutive count)
    pub goal: Option<ActiveGoal>,          // copy of runner.goal while a Step Over/Out runs
    pub sleep_left: Option<Duration>,
    pub speed: u32,                        // effective speed (0 = max; goal runs are 0)
    pub snapshot_gen: u64,                 // bumped when panels should refresh (see §2.1)
    pub back_refused: Option<BackRefusal>,
    pub sources: Arc<SourceSnapshot>,      // source text of every file of the loaded program (§3.9)
}
pub struct SourceSnapshot { pub files: Vec<Option<Arc<str>>> } // index = SourceLoc::file
```

### 2.1 Snapshot clock (NEW, RUN-01)

Design: "Running at max speed — this is a snapshot, refreshed 4× a second (below 60 steps/s it
animates every step)". Constants in `run_state.rs`: `SNAPSHOT_HZ = 4.0`,
`ANIMATE_BELOW = 60` (instructions/s). The shell bumps `snapshot_gen` every frame while
paused or when `speed in 1..60`, and at most every 250 ms while running at ≥ 60/s or Max
(goal runs count as Max). Code view, Machine, Inspector and Pipeline cache their computed
content keyed by `snapshot_gen` (Pipeline already throttles at 0.25 s: `RUNNING_REFRESH_SECS`
in `panels/pipeline.rs` — switch it to `snapshot_gen`). Shared with the bottom dock ("live
snapshot") — contract **C-SNAPSHOT**.

### 2.2 The 28 design states mapped

| Board (`WbRun state=`) | Phase | LastStop / overlay |
|---|---|---|
| `paused` (default) | Paused | GoalDone{Over} or Step |
| `running` | Running{goal:None} | — |
| `breakpoint` | Paused | Breakpoint{addr,hit} |
| `exception` | Stopped(MemFault AdES) | — |
| `exited` | Finished{code:0} | — |
| `rewound` | Paused | overlay rewound |
| `stress` | Paused | overlay history_full (1,856-line file, 31k frames) |
| `input` | Waiting(ReadInt) | — |
| `paused6` | Paused | UserPause{during:None} |
| `sleeping` | Running{sleeping:Some} | — |
| `handler` | Paused | overlay in_handler (Ov) |
| `interrupt` | Paused | overlay in_handler (Int, Keyboard{key}) |
| `stuck` | Paused | UserPause + overlay handler_loop |
| `exit2` | Finished{code:3, exit2:true} | — |
| `badjump` | Stopped(BadJump) | — |
| `syscallerr` | Stopped(InvalidSyscall) | — |
| `falloff` | DroppedOff | — |
| `overflow` | Stopped(Overflow) | — |
| `trap` | Stopped(Trap) | — |
| `brk` | Stopped(Break{in_div:false}) | — |
| `divzero` | Stopped(Break{in_div:true}) | — |
| `divraw` (proposed) | Paused | overlay silent_div_zero |
| `textstore` | Stopped(MemFault AdES, text_store) | — |
| `histstart` | Ready | overlay back_refused = NothingToUndo |
| `histoff` | Paused | overlay history_off + back_refused = HistoryOff |
| `stepover` | Running{goal:Some(Over)} | — |
| `stepout` | Paused | GoalDone{Out,count,callee} |
| `outmain` | Running{goal:Some(Out)} with `$ra == 0` at start | — |

`classify` is pure and gets one table-driven unit test per row (build the machine state
with `mips_core::assemble` + `Machine::step`, as `run_loop.rs` tests do).

---

## 3. CODE view (`panels/code_view.rs` + `panels/code_view/`, NEW — RUN-02 … RUN-05)

Replaces the Text Segment as the main view of the Run stage. The per-word table
(`panels/text_segment.rs`, `Tab::TextSegment`) stays as is (it becomes the Assemble stage
LISTING, owned by the assemble area); this area keeps reusing its pure helpers in
`text_segment/model.rs` (`label_offset_text`, `split_mnemonic`, `loc_text`, `resolve_address`,
`adjacent_entry`) and its `test_support::Harness` without changing them.

Module layout (all new files, file-disjoint from everything else):

* `code_view.rs` — `CodeViewPanel { selected: Option<SourceLoc>, reveal: Option<(SourceLoc, f64)>, shown_file: u16, scroll: …, cache: … }`, `ui(&mut self, ui, cx)`, `selected_loc()`.
* `code_view/lines.rs` — per-file line model built from the source snapshot: for each source line, parsed columns (labels, mnemonic, operands, comment), its `TextEntry` index range, kind (code / directive / label-only / comment / blank). Built once per (program `Arc`, snapshot).
* `code_view/story.rs` — pure: crumb, banner, row-kind overrides and history label for a `RunSituation` (the text catalogue of §3.3–§3.6). Unit-tested against every verbatim string below.
* `code_view/hints.rs` — pure-ish hint engine over `machine.history`, `machine.trace`, `machine.preview_next()`, `machine.exec_count()` (§3.7).
* `code_view/paint.rs` — row painting (custom painter, no widgets per cell).
* `code_view/tests.rs`.

The view is a self-contained widget that draws its own header, so the shell can host it
either as a dock tab (`Tab::Code`, tab bar hidden for a single-tab leaf) or as the Run
stage's fixed central panel (contract **C-TABS**, §9).

### 3.1 Layout (1440 × 900 reference)

```
┌ CODE panel: panel bg, frame (2 px ink / 1 px border + radius 8 dark), fills left column above console ┐
│ header  pad 8/14 · Section "CODE" · gap 10 · crumb (Body 12, muted, ellipsis) ·  right: hint + link  │
│ ─ rule (1 px) ─────────────────────────────────────────────────────────────────────────────────────── │
│ banner (optional) pad 8/14 · bg tint · bottom border 2 px line colour · Body 12.5 · actions right    │
│ rows  pad-top 6 · Code 13/25 · virtualised                                                            │
│  [gutter 26][line no. 32|50 + pad 14][label 86][mnemonic 54][operands 230][comment flex][hint auto]  │
└──────────────────────────────────────────────────────────────────────────────────────────────────────┘
```

* Position (shell layout, contract **C-STAGE-LAYOUT**): page gutter 20 px, dock gap 16 px,
  left column = `1fr`, right column = 560 px (480 at 1280 wide, merged 400 at 1024); the CODE
  panel takes the height left above the 196 px console (168 at 1280; 40 px drawer at 1024).
* Header right text: `click the gutter for a breakpoint · ` (muted) + link `Edit source`
  (accent, underlined on hover). Drop the first part when the panel is narrower than 700 px
  (design 1024 board keeps only `Edit source`).
* Column widths scale by `code_font_size / 13`. At panel width < 640 px the operand column
  shrinks to 180 px (1024 board). Line-number column: 32 px for ≤ 3 digits, else measured
  from the widest formatted number (`1,213` → 50 px); numbers use thousands separators
  (`group_thousands`) and are right-aligned with 14 px right padding.
* Hint column: right-aligned, `margin: 0 14 0 10`, measured first; the comment column gets
  what is left (ellipsis `…`). Operands ellipsize at their 230 px (padding-right 8).
* Label column: label colour, weight `syn_w.lab`. A label longer than 86 px overflows to the
  right on a line with no mnemonic (`merge_sorted_halves_into_buffer:` on its own line);
  on a line with a mnemonic it is elided with `…` (full name in the row tooltip).
* Row height = 25 px at 13 px (`code_font_size + 12`, rounded).

**egui:** `egui::ScrollArea::vertical().auto_shrink([false,false]).show_rows(ui, row_h, n, …)`;
per row `ui.allocate_exact_size(vec2(w,row_h), Sense::click())`, paint with `ui.painter()`:
background `rect_filled`, 4 px inset bar `rect_filled(Rect::from_min_size(left_top, vec2(4,row_h)))`,
breakpoint `circle_filled(r = 5)`, text via `LayoutJob` with
`TextWrapping { max_width, max_rows: 1, break_anywhere: true, overflow_character: Some('…') }`
laid out once per row with `ui.fonts_mut(|f| f.layout_job(job))`. Cache the laid-out galleys
for visible rows keyed by (snapshot_gen, theme, font size, width). The banner and header are an
`egui::Frame` with `fill` + a painted bottom line (`painter.hline`, 2 px banner / 1 px header).

### 3.2 Which lines are shown

* The view shows **one source file**: the file of the *focus line* (below), else the file
  last shown, else file 0. Lines come from the **source snapshot** (§3.9), not from
  `doc.text` (which may have changed since assembly).
* Focus line per phase: Paused / Ready / Waiting / Running → line of the PC; Finished(exit)
  → line of the exit `syscall` (PC − 4, `syscall` row); DroppedOff → line of the last
  executed instruction; Stopped(other) → line of `RuntimeError.pc`; Stopped(BadJump) → line of
  `last_transfer().from` (the `jr`); PC outside any source line (data, 0) → the same rule as
  BadJump.
* Follow: after every stop (step, pause, breakpoint, goal done, seek, halt) scroll so the
  focus line is visible with ≥ 3 rows of context above and below; centre it when it was not
  visible (`ScrollArea::vertical_scroll_offset`). The user may scroll freely while paused; the
  view re-follows on the next stop. While running, follow at snapshot rate (§2.1).
* Revealing another line (banner action `Show line 18`, `Show main`, Breakpoints window
  "Show", `Action::ShowInText` while the Run stage is visible): switch to that file if needed,
  scroll it to the centre and tint it with `accent` at 30 % fading over 1.5 s (same as
  `FLASH_SECONDS` in `text_segment.rs`). The next stop returns to the focus line's file.
* Empty states (NEW wording): no program → centred muted `Assemble the program (F3) to run it
  here.`; program with no instructions → existing text `The program has no instructions yet.
  Write some code after a .text directive and assemble (F3).`; a file whose text could not be
  captured → the rows are built from `TextEntry::source` (one row per statement, line numbers
  from `loc`), with a `warn` banner `{file} could not be read · showing the assembled
  statements instead`.

### 3.3 Header crumb

Grammar: `{file} · {frames} ▸ line {n}{ · tail}` in `muted`, ellipsis at the left edge of the
right-hand header text. `{file}` = `Program.files[i].name`. `{frames}` = the shadow call stack
(RUNCORE-01), outermost first, joined with ` ▸ `:

* Outermost frame = the label at the program's entry point (normally `main`); a frame =
  `{callee label}({a0})` where `a0` = `$a0` at entry as signed decimal when `|a0| < 100,000`,
  else `{callee label}` alone (no args shown); runs of ≥ 3 consecutive frames with the same
  callee collapse to `{label} ×{count}` (`msort ×31,201`).
* In an exception handler: frames are replaced by `⚡ exception handler (.ktext)` (exceptions)
  or `⚡ interrupt ▸ {label at PC}` (interrupts).

Per-state crumbs (verbatim design examples → template):

| State | Design text | Template |
|---|---|---|
| paused | `fact.asm · main ▸ fact(2) ▸ line 40` | base grammar |
| running / sleeping-at-Max | `fact.asm · running — values appear when paused` | `{file} · running — values appear when paused` |
| sleeping (paced) | `blink.asm · main ▸ loop ▸ line 19 · syscall 32 (sleep)` | `… · syscall {n} ({service_name})` (frames use the innermost label for loops: see note) |
| breakpoint | `fact.asm · main ▸ fact(2) ▸ fact(1) ▸ line 34` | base |
| exception (mem fault) | `fact.asm · main ▸ fact(3) ▸ line 31 · stopped by an exception` | `· stopped by an exception` |
| overflow | `fact.asm · main ▸ line 25 · 5th round · stopped by an exception` | `· stopped by an exception` (the "5th round" part is illustrative; omit) |
| trap | `… · n = 13 · stopped by a trap` | `· stopped by a trap` |
| brk | `fact.asm · main ▸ too_big ▸ line 45 · beq on line 19 jumped here (n = 13)` | `· {mnemonic} on line {n} jumped here` when `last_transfer()` landed on this line, else `· stopped by a break instruction` |
| divzero | `fact.asm · main ▸ line 25 · n = 0 · stopped inside div` | `· stopped inside {div mnemonic}` |
| textstore | `fact_patch.asm · main ▸ line 13 · Self-modifying code is off` | `· Self-modifying code is off` |
| exited (code 0) | `fact.asm · finished · numbers show how many times each line ran` | verbatim |
| exit2 | `fact.asm · finished at too_big ▸ line 50` | `{file} · finished at {label containing the exit} ▸ line {n}` |
| falloff | `fact.asm · finished after line 60` | `{file} · finished after line {n}` |
| badjump | `fact.asm · stopped after line 58 · PC = 0x00000000` | `{file} · stopped after line {n} · PC = {pc:#010x}` |
| syscallerr | `fact.asm · main ▸ line 22 · syscall` | `· syscall` |
| rewound | `… ▸ line 33 · viewing the past` | `· viewing the past` |
| input | `fact.asm · main ▸ line 16 · syscall 5 (read_int)` | `· syscall {n} ({service_name})` |
| handler | `traps.asm · ⚡ exception handler (.ktext) ▸ line 70 · from add on line 18` | `· from {mnemonic at EPC} on line {EPC line}` |
| interrupt | `traps.asm · ⚡ interrupt ▸ kbd_int ▸ line 71 · main was at line 16` | `· {function of EPC} was at line {EPC line}` |
| stuck | `traps.asm · ⚡ exception handler · pass 1,000` | `{file} · ⚡ exception handler · pass {count}` |
| divraw | `fact.asm · main ▸ line 27 · n = 0 · no exception happened` | `· no exception happened` |
| histstart | `fact.asm · main ▸ line 12 · just reset — nothing has run yet` | `· just reset — nothing has run yet` |
| histoff | `… ▸ line 40 · step-back history is off` | `· step-back history is off` |
| stepover | `sorting_lab.asm · main ▸ line 29 · stepping over jal msort` | `· stepping over {call text}` |
| stepout | `fact.asm · main ▸ fact(2) ▸ line 40 · back from fact(1)` | `· back from {callee}({a0})` |
| outmain | `fact.asm · F11 pressed in main (line 12, $ra = 0) — running like Continue` | `{file} · F11 pressed in {fn} (line {n}, $ra = 0) — running like Continue` |
| stress | `sorting_lab.asm · main ▸ msort ×31,201 ▸ merge_sorted_halves_into_buffer ▸ line 1,205` | base with collapse |

Note: labels that are loop targets (`loop:`, `ask:`) are not frames; frames come only from
the shadow call stack. The sleeping example (`main ▸ loop`) is satisfied by appending the
nearest label at or above the PC when it differs from the innermost frame's callee
(`model::label_offset`), styled the same.

### 3.4 Banner catalogue

Tones (`bg / bottom line / text`): **error** `error_bg / error / error_ink`; **ok**
`ok_bg / ok / ok_ink`; **warn** `warn_bg / warn / warn_ink`; **hi** `hi_bg / label / hi_ink`;
**info** `info_bg / info_line / info_ink`; **neutral** `raised / disabled / ink`.
Layout: title bold, nowrap; text ellipsis (full text in tooltip); actions right-aligned as
chips (`pad 2/8`, 1 px border in the line colour, `panel` fill, `ink` text, Button weight 600).
At most one banner; precedence = order of this table.

| # | Situation | Tone | Title (verbatim / template) | Text (verbatim / template) | Actions → behaviour |
|---|---|---|---|---|---|
| B1 | Stopped(MemFault, text_store) | error | `Store into .text blocked (AdES)` | `{addr:#010x} is in .text, which is read-only` | `◀ Back` → `Action::StepBack`; `Settings ▸ Self-modifying code` → open Settings at that option (C-SETTINGS-PAGE) |
| B2 | Stopped(MemFault) | error | `{Description} ({Mn})` e.g. `Address error on store (AdES)` | alignment: `{mn} needs a multiple of {align} — {base reg} + {offset} = {addr:#010x}` (design: `sw needs a multiple of 4 — $sp + 4 = 0x7fffeffa`); below `.text`: `{addr:#010x} is below .text (reserved)` | `◀ Back`; `Explain` → `ShowReference(Topic("exceptions-and-interrupts"))` |
| B3 | Stopped(Overflow) | error | `Arithmetic overflow (Ov)` | `{exact result} needs 33 bits as a signed value · {dest reg} was not changed · {unsigned twin} would wrap` (design: `2395008000 needs 33 bits as a signed value · $s2 was not changed · addu would wrap`) | `◀ Back`; `Explain` |
| B4 | Stopped(Trap) | error | `Trap (Tr)` | `{instr text} fired: {a} {op} {b} · a trap is an assertion that stops the program` (`op`: teq `==`, tne `!=`, tge `>=`, tgeu `>=`, tlt `<`, tltu `<`; design adds `(n = 13 is too big)` — omit) | `◀ Back`; `Explain` |
| B5 | Stopped(Break, in_div) | error | `Division by zero` | `{div source text} runs break when the divisor is 0 — so Cause says Bp (9), not a divide error` | `◀ Back`; `Explain` → `ShowReference(Pseudo("div"))` |
| B6 | Stopped(Break) | error | `Break instruction (Bp)` | `break instruction executed (code {code}) · break stops the program on purpose` | `◀ Back`; `Show line {n}` (n = line of `last_transfer().from` when it jumped here) else `Explain` |
| B7 | Stopped(ReservedInstruction) | error | `Reserved instruction (RI)` | `{word:#010x} is not a MIPS32 instruction` | `◀ Back`; `Explain` |
| B8 | Stopped(InvalidSyscall) | error | `Unknown syscall {n}` | `$v0 must hold a service number — line {blame line} sets {n}` (design appends `(print_int is 1)`; omit unless a single obvious service is meant) | `◀ Back`; `Syscall list` → `ShowReference(Topic("syscalls-and-io"))` |
| B9 | Stopped(BadJump) | error | `Address error (AdEL) at {target:#010x}` | target 0 via `jr $ra`: `main ended with jr $ra but $ra was 0 — end with li $v0, 10 / syscall`; else `{jump text} jumped to {target:#010x}, which is not code` | `◀ Back`; `Explain` |
| B10 | Stopped(Other) | error | `Runtime error` | `RuntimeError.message` | `◀ Back`; `Explain` |
| B11 | Finished{code:0} | ok | `Program finished` | `exit code 0 · {steps} steps{ · {fn} ran {n}×}` (design: `exit code 0 · 1,204 steps · fact ran 78×: 12 base, 66 recursive`; `{fn}` = most-entered function other than the entry function, from exec counts; the `: 12 base, …` breakdown is illustrative — omit) | `Back to review` → `StepBack`; `Statistics` → `ShowStatistics` |
| B12 | Finished{code≠0} | warn | `Finished with exit code {code}` | `syscall 17 (exit2) · a non-zero code usually means “something went wrong”` | `Back to review` |
| B13 | DroppedOff | ok | `Program finished` | `it dropped off the bottom — no syscall 10, so the simulator stopped after the last line` | `Back to review` |
| B14 | overlay handler_loop | error | `Handler loop` | `same exception ×{count} — EPC never moves past the {mnemonic at EPC}` | `◀ Back`; `Explain` |
| B15 | overlay rewound | hi | `Rewound to step {cur} of {newest}` | `Step/Continue replay · editing anything drops the {newest−cur} later steps` | `Jump to latest` → `Action::JumpToLatest` (NEW) |
| B16 | Running{goal:Over} | info | `Stepping over the call…` | `line {n}: {call text} runs at max speed until it returns · F6, F8 or F12 stops it` | `❚❚ Pause (F6)` → `Action::Pause` |
| B17 | Running{goal:Out} with `$ra==0` | info | `Step Out from main runs like Continue` | `$ra was 0 at F11: nothing called main · stops at exit, a breakpoint or F6` | `❚❚ Pause (F6)` |
| B18 | Waiting (console) | hi | `Waiting for input` | read_int `type a whole number in the console and press Enter`; read_float/double `type a number (with a point, e.g. 2.5) in the console and press Enter`; read_string `type a line of text in the console and press Enter (at most {max_len−1} characters are kept)`; read_char `press one key in the console (no Enter needed)`; fd-0 read `type a line in the console and press Enter` | `Focus console` → `Action::FocusConsoleInput` (NEW; wraps `focus_console_input`) |
| B19 | Waiting (dialog 50–59) | hi | `Waiting for your answer` | `the program opened a dialog ({service name}) — answer it to continue` | — |
| B20 | Paused, last = Breakpoint | error | `Paused at breakpoint` | `line {n} · {ordinal(hit)} hit{ · {mn} won’t be taken ({reg} = {v}) / {mn} will be taken}` (design: `line 34 · 3rd hit · beq won’t be taken ($t0 = 1) — base case next`; the `— …` tail is illustrative) | `Disable` → `Action::SetBreakpointEnabled(addr,false)` (C-BREAKPOINTS); `Remove` → `ToggleBreakpoint(addr)` |
| B21 | Paused, last = GoalDone{Out} | ok | `Returned to the caller ({count} instructions)` | `{callee}({a0}) ran to its jr $ra · stopped after the jal on line {n} · logged in Messages` | `◀ Back to {callee}({a0})` → `StepBack` |
| B22 | overlay in_handler (exception) | info | `Exception handler` | `your .ktext code is handling {article+description} from line {EPC line}` (design: `… handling an overflow from line 18`) | `Show line {n}` → reveal EPC line |
| B23 | overlay in_handler (interrupt) | info | `Keyboard interrupt` / `Display interrupt` | keyboard: `key “{c}” arrived — your handler runs, then eret resumes {fn}`; display: `the display is ready — your handler runs, then eret resumes {fn}` | `Show {fn}` → reveal EPC line |
| B24 | overlay silent_div_zero (PROPOSED) | warn | `Division by zero` | `div by 0 raised nothing, HI/LO kept (as in MARS) · {mflo/mfhi} read an old {value}` | `Explain` → `ShowReference(Instruction(Op::Div))` |
| B25 | Paused, last = UserPause | neutral | `Paused` | `you pressed F6 · Continue (F5) resumes at the same speed` | `Run to cursor` → run to the selected code line (`Action::RunTo(first addr)`); shown only when a line is selected |
| B26 | back_refused = NothingToUndo | warn | `Nothing to undo` | `no instruction has been executed since the program was loaded or reset — step (F7) or run (F5) first` | `Step (F7)` → `Action::Step` |
| B27 | back_refused = HistoryOff | warn | `Step back is off` | `Settings ▸ Machine ▸ Step-back history is 0 steps, so nothing is recorded · 50,000 is the default` | `Open Settings` → Settings at Machine page |

B26/B27 appear only after F8 / Back was pressed with nothing to undo (they replace no other
banner and disappear on the next command or after 10 s). B20 shows only while the PC is still
at the breakpoint (same rule as `StatusKind::PausedAtBreakpoint`). B24 is a proposal: ship
behind the core event of RUNCORE-06; if that is deferred, omit B24.

### 3.5 Row kinds

| Kind | bg | left bar | hint colour / weight | line no. & comment |
|---|---|---|---|---|
| normal | none | none | `faint` / 400 (`disabled` when dim) | `faint` |
| cur (next to execute / waiting) | `cur_bg` | inset 4 px `cur_bar` | `hi_ink` / 700 | `muted` (Phosphor: everything `cur_ink`) |
| run (PC while running, sleeping syscall, call being stepped over) | `run_bg` | 4 px `run_bar` | `accent` / 700 | `muted` |
| bad (faulting instruction) | `bad_bg` | 4 px `error` | `error` / 700, hint starts `✕` | `muted` |
| warn (blame line, non-zero exit, silent ÷0) | `warn_line_bg` | none | `warn` / 600, `⚠` where the design has it | `muted` |
| selected (user's cursor line) NEW | `raised` (on tinted kinds: 1 px `accent` outline instead) | — | unchanged | unchanged |
| revealed (flash) | `accent` 30 % → 0 over 1.5 s | — | unchanged | unchanged |

Gutter: 10 px dot centred in 26 px, `bp` for an enabled breakpoint on the line's first word,
`bp_off` for a disabled one (C-BREAKPOINTS). Hover over an empty gutter cell: 1.5 px ring in
`bp` at 70 % (as today in `text_segment.rs`). Columns: mnemonic colour by kind (`syn.ins`
real instruction, `syn.pseudo` pseudo, `syn.dir` directive, `syn.mac` macro call; weight
`syn_w.ins`), operands `syn.reg` (strings `syn.str`), comment `faint`/`muted`, label `syn.lab`.

### 3.6 Per-state row content (design data → rules)

| State | Rows that change |
|---|---|
| paused | PC line `cur`, hint `next → {preview}` (`next → $a0 = 2`); executed lines show their last value hint |
| running (≥ 60/s) | PC line `run`, hint `▶ running`; no value hints ("values appear when paused") |
| running (< 60/s) / sleeping | live hints; sleeping PC line `run` with `◔ sleeping · {ms} ms left` (from `RunView::sleep_left`) |
| breakpoint | PC line `cur`, `next → not taken` / `next → taken`; disabled breakpoints drawn `bp_off` |
| exception (mem fault) | fault line `bad` `✕ {addr hex8} not a multiple of {align}`; blame line `warn` `{reg} = {v}  ⚠ not a multiple of {align}` (design: `$sp = 7fffeff6  ⚠ was -6, not -8` — intent cannot be inferred; use the generic text) |
| exited (code 0) | **counts mode**: every executed line shows `×{count}` (`exec_count`, grouped); no cur row |
| rewound | as paused at the rewound step |
| stress | as paused; long operands/comments ellipsize; label-only line overflows |
| input | PC (syscall) line `cur`, `⏳ waiting for {service_name}`; lines after the PC executed in an earlier pass get ` (last time)` |
| paused6 | as paused |
| handler | `cur` on the PC; hints include `$k1 = 12 (Ov)` style: when an `andi …, 0x1f` follows `srl …, 2` of a value read with `mfc0 $13`, append ` ({ExcCode mnemonic})` (optional nicety) |
| interrupt | `cur` with `next → $t9 = 0x61 'a'` (char suffix for byte loads / loads from `0xffff0004` when printable) |
| stuck | `eret` line `bad` `→ {epc:08x} again · pass {count}`; `mtc0 $k0, $14` hint `EPC ← {v} (unchanged)` when the value equals the old EPC |
| exit2 | exit syscall line `warn` `■ exit({code})` |
| badjump | the `jr` line `bad` `$ra = 0 → jumped to 0x00000000` (`{reg} = {v} → jumped to {target:#010x}`) |
| syscallerr | syscall line `bad` `✕ no syscall service {n}`; blame line (last writer of `$v0`) `warn` `$v0 = {n}` |
| falloff | last line keeps its value hint; no highlight |
| overflow | `bad` `✕ {a} + {b} > 2³¹−1` (`−` for sub, `< −2³¹` for negative overflow) |
| trap | `bad` `✕ trap: {a} {op} {b}` |
| brk | `bad` `✕ break {code} · stopped` |
| divzero | `bad` `✕ divisor {reg} is 0 → break` |
| textstore | `bad` `✕ {addr:#010x} is in .text (read-only)`; a line whose code word is the store target gets `unchanged` |
| divraw (proposed) | `div` line `warn` `⚠ ÷ 0 · HI, LO unchanged`; following `mflo`/`mfhi` `warn` `{rd} = {v} ← stale LO` |
| histstart | PC line `cur`, `next → …`; no other hints |
| histoff | as paused |
| stepover | call line `run` `⮩ in {callee} · {count} instructions so far` (count from `RunView::goal.start_count`); return line normal `stops here when {callee} returns`; other hints frozen from when the command started |
| stepout | as paused; the `jr $ra` line shows `→ returned to line {n}` |
| outmain | PC line `run` `▶ running` |

### 3.7 Hint engine (`code_view/hints.rs`, NEW — RUN-04)

Input per frame: visible lines → their text-entry ranges. Output per line:
`Hint { text, kind_override }`. Cache keyed by `(snapshot_gen, stats.instructions,
history.len(), visible range)`; recompute at most once per snapshot.

**Last-execution lookup:** scan `machine.history.iter().rev()` (newest first) until every
visible address is found or `HINT_SCAN_LIMIT = 50_000` records were visited. Record *k* holds
the CPU **before** step *k* (`StepRecord::cpu`, `cpu.pc` = executed address); the CPU **after**
is record *k+1*'s `cpu` (or `machine.cpu` for the newest). With history off, only the trace
(`machine.trace`, 512 records, no register values) is available → branch/store/count hints
only; register hints are omitted.

For a multi-word pseudo line use the **last** word's record (the line's net effect).

| Instruction | Hint |
|---|---|
| writes a GPR | `{reg} = {fmt(v)}` |
| writes FPR / pair | `{reg} = {float/double text}` |
| writes HI/LO | `LO = {fmt}, HI = {fmt}` |
| store | `mem ← {fmt(stored value masked to size)}` |
| conditional branch | `taken` / `not taken` (trace `taken` flag, else `analysis::condition` on the before-CPU) |
| linking call | `returned $v0 = {fmt}` once a later record executed the return address with `$sp ≥` the call's `$sp`; else `⮩ in {callee}` |
| `jr $ra` | `→ returned to line {n}` when the target has a source line in this file, else `→ {target:#010x}` |
| `mtc0` | `{cp0 name} ← {hex8}` |
| `eret` | `→ back to {epc:#010x}` |
| syscall | by service (`$v0` before): 1/2/3 `printed {v}`; 4 `printed "{s}"` if ≤ 12 chars else `printed`; 11 `printed '{c}'`; 5/6/7 `read {v}`; 8 `read "{s}"`; 12 `read '{c}'`; 9 `$v0 = {hex8}`; 10 `■ exit`; 17 `■ exit({code})`; 32 `slept {ms} ms`; others: register diff of `$v0`/`$a0`, else none |
| j / b / nop / directive | none |

`fmt(v)` (design examples `$sp = 7fffeff4`, `$t0 = 0`, `$s0 = 4096`, `$k0 = 00000030`,
`mem ← 2`, `mem ← 00400038`): **8-digit lowercase hex without `0x`** when the register is
`$sp $fp $gp $ra` or a CP0 value or the producing op is `lui`/`mfc0`/`la` expansion, or
`|v as i32| ≥ 65,536`; otherwise **signed decimal**.

**Next-instruction preview** (current row, phase Paused/Ready): `next → {effect}` from
`Machine::preview_next()` (RUNCORE-03), same formatting (`next → $a0 = 2`,
`next → not taken`, `next → back to 0x0040004c`, `next → $t9 = 0x61 'a'`,
`next → prints “{s}”` for print_string ≤ 20 chars, `next → read_int (waits for input)` for read
syscalls).

**`(last time)` suffix:** a line located after the PC line in the same function whose hint
comes from a record older than the most recent execution of the function's entry → append
` (last time)` (design `$s1 = 1 (last time)`).

**Counts mode** (Finished{code:0} and DroppedOff when the user toggles it — default on for
Finished(0)): `×{group_thousands(exec_count(first word))}`; lines never executed get no hint.

**Blame line** (warn kind): for MemFault the last record that wrote the base register; for
InvalidSyscall the last writer of `$v0`; for Overflow none (the operands are shown in the bad
hint).

### 3.8 Interactions and keyboard

| Input | Behaviour | Status |
|---|---|---|
| Click gutter | `Action::ToggleBreakpointAtLine(loc)`; on a line without code shows the existing `reports::no_code_on_line` note | EXISTS (action in `app.rs::toggle_breakpoint_at_line`) |
| Click row | select the line (cursor); if it has code, `nav.inspect_addr = first addr` (pins the Inspector, as today) | RELAYOUT of `text_segment.rs` behaviour |
| Double-click row | `Action::GotoSource(loc)` (Write stage / include viewer) | EXISTS |
| `Edit source` link | `GotoSource(selected line or focus line)` | NEW |
| Right-click row | context menu (design `WinContextMenus` code row): title `{addr:#010x}  {basic}` mono muted; `Inspect this instruction` · `Set/Clear breakpoint  F9` · `Run to here` · `Go to source line {n}` · `Show in Memory` · `Reference: {mn}` · ─ · `Copy address` · `Copy machine code` · `Copy basic instruction` · `Copy source` · ─ · `Show in Pipeline` (NEW, proposed: focus Pipeline and select the newest timeline row with that PC); lines without code: only `Go to source line`, `Copy source` | EXISTS in `text_segment.rs` (copy the item list) + NEW item |
| Hover row | tooltip: per word `{addr:#010x}  {word:08x}  {basic}`; pseudo lines list every word; elided label/operands/comment in full | NEW (content from `code_tooltip`/`basic_tooltip`) |
| Up / Down (pointer over view, no text focus) | move the selection to the previous/next line with code | EXISTS (`keyboard_navigation`) |
| Enter | inspect the selected line (`Action::Focus(Tab::Inspector)` + pin) | NEW |
| F9 | when the Run stage is visible and a line is selected → toggle at that line; else unchanged chain in `toggle_breakpoint_here` | CHANGE (`app.rs::toggle_breakpoint_here`, add the code-view branch before the Text Segment branch) |
| Run › Run to cursor | in the Run stage uses the selected code line, else the editor cursor | CHANGE (`run_to_cursor`) |
| Banner chips | see §3.4 | NEW |

`CodeViewPanel::selected_loc() -> Option<SourceLoc>` is the accessor the shell uses.

### 3.9 Source snapshot (NEW — type in RUN-01, capture in RUN-09)

`SourceSnapshot { files: Vec<Option<Arc<str>>> }` (index = `SourceLoc::file`) captured in
`assemble()` right after `assemble_report` succeeds: file 0 = `doc.text` as assembled; included
files read with `files::read_source(path)` (Latin-1/UTF-16 handling as the include viewer).
Stored in `RunView::sources`. Contract with the shell (**C-SOURCES**): `assemble()` (shell
code in `app.rs`) calls `run::capture_sources(&report, &self.doc)`; this is the only line this
area needs in `assemble()`.

---

## 4. Run controls model (`run_controls.rs`, NEW — RUN-06, contract C-RUNCONTROLS)

The shell header renders the buttons (design: height 36, `pad 0 10` (primary `0 14`), border
`btn_border_w` `btn_border`, radius `btn_radius`, Button type, key in Mono 400 `key_color`,
gap 4); this module decides **what** they show.

```rust
pub struct RunControls { pub back: Ctl, pub step: Ctl, pub over: Ctl, pub out: Ctl, pub reset: Ctl,
                         pub primary: Primary, pub speed: String, pub breakpoints: String }
pub struct Ctl { pub label: &'static str, pub key: &'static str, pub enabled: bool,
                 pub tip: String, pub disabled_tip: Option<(String, String)> /* title, note */, pub action: Action }
pub struct Primary { pub kind: PrimaryKind /* Run | Continue | Pause | RunAgain */, pub style: PrimaryStyle /* Primary | Pause | Ok */,
                     pub label: &'static str, pub key: &'static str, pub action: Action }
pub fn run_controls(ui: &UiState, sit: &RunSituation, speed: u32, breakpoints: usize) -> RunControls;
```

| Control | Label | Key | Enabled (existing `UiState` rule) | Action |
|---|---|---|---|---|
| Back | `◀ Back` | F8 | `can_step_back()` | StepBack |
| Step | `Step` | F7 | `can_step()` | Step |
| Over | `Over` | F10 | `can_step_over()` | StepOver |
| Out | `Out` | F11 | `can_step_over()` | StepOut |
| Reset | `Reset` | F12 | `can_reset()` | Reset |
| Speed | `Speed {Max | n/s} ▾` (`30/s`, `1,000/s`; NEW `speed_short()` next to `speed_label` in `run_loop.rs`) | — | always | opens the existing preset list (`SPEED_PRESETS`) |
| Breakpoints | `Breakpoints {total}` (enabled + disabled) | — | always | `ShowBreakpoints` |

The Speed label shows the **setting**, not the effective speed: during Step Over/Out the run goes
at Max but the button still reads `Speed 30/s ▾` (design `stepover`, `outmain`). Per design state,
disabled controls are: running / sleeping / stepover / outmain → Back, Step, Over, Out (Reset stays
enabled); input → Step, Over, Out; every halted state → Step, Over, Out; histstart and histoff →
Back only; all paused states → none. These all follow from the existing `UiState` rules.

Primary per phase (design `primary` / `pkey`):

| Phase | Label | Key | Style |
|---|---|---|---|
| Idle, Ready | `▶ Run` | F5 | primary |
| Paused, Waiting | `Continue` | F5 | primary |
| Running (any, incl. goal, sleeping) | `❚❚ Pause` | F6 | pause |
| Finished{code:0} | `↻ Run again` | F5 | **ok** (`ok` fill, `panel` text — Light `#FFFFFF` on `#15803D`, Dark `#1E1F22` on `#6FCF97`) |
| Finished{code≠0}, DroppedOff, Stopped | `↻ Run again` | F5 | primary |

Disabled tooltips are the existing reasons from `commands.rs`, with the design's second line
(tooltip component: `ink` fill, `on_accent` text, 300 px wide, pad 8/10, Body 12/17 title 600,
note Caption `#B7C4D6`→`dashed`, `shadow_pop`, 6 px arrow nub):

* Back, nothing to undo — title `Nothing to undo yet: no instruction has been executed.` (exists
  in `step_back_disabled_reason`), note `Back is disabled until something has run. Pressing F8
  anyway shows the warning in the status bar.` (NEW)
* Back, history off — title `Step back is off: set a history limit above 0 in Settings.` (exists),
  note `0 turns undo off (slightly faster). Each remembered step takes about 0.7 KB.` (NEW)

**`Action::RunAgain`** (NEW, CHANGE): `reset()` then `start_run()`. Bound to the primary
button when halted and to **F5 while halted** (today F5 then only shows the note
`The program has finished. Press Reset (F12) to run it again.`). `Action::Run` itself keeps
its current behaviour (tests in `app.rs` rely on it). Narrow 1024: Out, Reset, Speed,
Breakpoints move into `More ▾` (shell); F11/F12 keep working.

---

## 5. History bar (`history_bar.rs`, NEW — RUN-07)

Placed by the shell between the Run stage body and the status bar (contract C-STAGE-LAYOUT).

* Height 30, `panel` fill, top border 2 px `frame` colour (1 px dark), pad 0 20, gap 12.
* `HISTORY` (Section role) · track (flex, 12 px tall, `raised`) · label (Values role, Mono 12, nowrap).
* Track maps steps `[first, end]` where `first = stats.instructions − history.len()`,
  `end = max(newest_step, first + 1)`. Knob: 4 × 20 px (`top −4`, `bottom −4`) at the current
  step, colour `label` (`disabled` when history is off or nothing is recorded); recorded future
  (`cur < newest`) hatched from the knob to the right: 45° stripes `cell_border` 4 px /
  `raised` 4 px (paint 1 px lines every 8 px, clipped); history off: the whole track hatched.
  Ticks: 2 px `accent` lines at each `hit_steps` entry inside the range.
* Label (verbatim design examples → rules):

| Situation | Label |
|---|---|
| Running / goal / sleeping | `recording · {N} steps`; sleeping adds ` (sleep adds none)`; when N > limit adds ` (Back keeps the newest {limit})` |
| Paused, has ticks | `step {N} · ticks = breakpoint hits · drag to rewind` (at a breakpoint: `step {N} · ticks = breakpoint hits`) |
| Paused, no ticks | `step {N} · drag to rewind` |
| Paused, history full | `step {N} · history full, oldest dropped` |
| Paused in handler | `step {N} · Back steps out of the handler too` |
| Paused after Step Out | `step {N} · Back undoes the {count} steps one at a time` |
| Paused, silent ÷0 (proposed) | `step {N} · nothing went wrong as far as the CPU knows` |
| Rewound | `step {cur} / {newest} · ▓ = recorded future` |
| Ready (step 0) | `step 0 · nothing recorded yet · keeps up to {limit}` |
| History off | `not recording · limit 0 steps` |
| Finished(0) | `{N} steps recorded · drag to review any of them` |
| Finished(≠0) | `{N} steps recorded · drag to review` |
| Stopped(err) | `{N} steps recorded · Back (F8) returns to the {mn}` (`the check` when the fault is a `break` inside a div expansion; BadJump `Back returns to the jr`; TextStore `Back (F8), turn the setting on, then Continue`); InvalidSyscall / DroppedOff: `{N} steps recorded` |

* Interaction: press/drag on the track (`Sense::click_and_drag`) → `Action::RewindTo(step)`
  (NEW) while dragging, throttled to one seek per frame; hover shows a ghost knob and tooltip
  `step {n}`. Not interactive while running (tooltip `Pause (F6) to rewind`) or with history
  off (tooltip = the history-off note). The shell performs the seek (§8).

---

## 6. Top dock frame (RESTYLE; tab strip is a shared component)

560 × 330 at 1440 (480 × 256 at 1280; at 1024 the right docks merge, §7.6).

* Frame: `panel`, `frame`, `radius`.
* Tab strip (shared dock-tab component, contract **C-DOCKTABS**): height 36, pad 0 8, bottom
  `rule`; tabs pad 0 10, Tab role, active `ink` + 3 px `accent` underline, inactive `muted` +
  transparent underline. Tabs: `Machine` · `Pipeline` · `Devices` · `Inspector`.
  Badges appended to labels: `▲` (in `label` colour) = warning — Devices shows `Devices ▲`
  while the bitmap overlaps initialised `.data` or the key queue overran (§7.3).
  Right end link (accent, Sans 500 12): `Machine stage ⤢` on Machine, `Pop out ⤢` elsewhere →
  `Action::PopOut(tab)` (NEW; shell moves the tab into an egui_dock window surface,
  `DockState::add_window`).
* Strip under the tabs (optional, hidden on Devices): pad 4/12, bottom border 1 px, Caption,
  ellipsis:
  * running at ≥ 60/s (incl. goal runs): `Running at max speed — this is a snapshot, refreshed 4× a
    second (below 60 steps/s it animates every step)` (`Running at {n}/s — …` for paced speeds
    ≥ 60); tone `raised / border / muted`.
  * Stopped(MemFault): `Stopped by an exception · details in CP0 · Back undoes the faulting step`; tone error.
  * Stopped(BadJump): `Stopped · Back (F8) returns to the {jump text}` (`… the jr $ra`); tone error.
* No automatic switching of the active top tab on state changes (the design boards show
  various tabs only to illustrate them).

---

## 7. Top dock tabs

### 7.1 Machine (`panels/machine.rs` + `machine/model.rs`, NEW — RUN-10)

Pure model `machine::model::build(machine, sit, preview) -> MachineModel`
(unit-tested), painted by `machine.rs`. Content box pad 12/14, column gap 10:

1. **Lead line** (Body 12 `muted`, ellipsis): `{lead} ` + `{inst}` (Mono 600, `ink`, or `error`
   when faulted) + ` — {tail}`.
2. **Path**: five boxes (flex 1, min 0, gap 4) with `→` arrows (700, `accent`; `off_border`
   colour before an off box). Box: 2 px border, pad 6/4, centred, Caption 11/15; name Sans 700
   12; value Mono. Kinds: cpu (`cpu_border/cpu_bg/cpu_fg`), mem (`mem_*`), bad
   (`error/error_bg/error`), off (`off_border/panel/off_fg`).
3. **Write-back loop** (when the next instruction writes a GPR, paused only): a bracket
   (2 px `mem_border`, open top, 14 px tall, from the centre of `Regs` to the centre of the last
   active box, drawn 6 px into the path row) and caption `↺ write back {reg} ← {v}` (Body 12,
   600, `hi_ink`, centred).
4. **Alert** (optional): 2 px `error` border, `error_bg`, pad 6/10, Body 12/17 `error_ink`.
5. **Segment strip** (pushed to the bottom): six boxes, flex `1 1 1 2 1 1`, gap 4, Caption 11,
   pad 5/6: `.text` `.data` `heap` `free` `stack` `MMIO`. Normal 1 px `border` + `panel`;
   hot 2 px `label` + `hi_bg`; bad 2 px `error` + `error_bg`. Suffixes ` ←` (access goes here),
   ` ← PC` (PC is here), ` ✕` (blocked).
6. **Bus line** (Body 12 `muted`): left `{bus}`, right `Hover a part for its reference`.

Rules (per instruction class, from `inspector::analysis::{usage, mem_access, condition, flow}`
and `Machine::preview_next()`):

| Box | Value |
|---|---|
| PC | `…{last 4 hex}`; bad with full `xxxx xxxx` when the PC is not executable (`Machine::is_executable`) |
| Instr | word as 8 hex; `— none —` bad when nothing is fetched; bad when it does not decode |
| Regs | GPR sources read, space separated (`$sp`, `$sp $ra`); off `—` when none. For `mfc0/mtc0/eret` the box is renamed `CP0` with the CP0 register (`EPC · EXL` for eret), mem kind |
| ALU | operation glyph: address `+{offset}` (`+0`; faulted `+4 = …effa`), compare `< {imm} ?` / `== ?` / `!= ?`, `+`, `−`, `&`, `|`, `^`, `<<`, `>>`, `×`, `÷`; off for jumps, syscall, eret, nop |
| Data mem | load `→ {v}`, store `← {v}` (mem kind), fault `✕ {AdEL/AdES}` bad, none `—` off |

States (verbatim design text):

| State | Lead / inst / tail | Path | Loop · alert | Segments | Bus |
|---|---|---|---|---|---|
| normal (paused) | `Next:` `lw $a0, 0($sp)` `the parts it uses light up` | PC `…0068`, Instr `8fa40000`, Regs `$sp`, ALU `+0`, Data mem `→ 2` (mem) | `↺ write back $a0 ← 2` | `stack ←` hot | `Bus: address 7fffefd4 (stack) → data 2` |
| running (snapshot) | `Snapshot:` `slti $t0, $a0, 2` `no memory access` | values from the snapshot, Data mem off | none (no loop while running) | `.text` hot | `Bus: idle` |
| exception (mem fault) | `Faulted:` `sw $ra, 4($sp)` (error) `the address check failed before memory` | ALU bad `+4 = …effa`, Data mem bad `✕ AdES` | alert `Store blocked: 0x7fffeffa is not word-aligned. Nothing was written; the CPU will jump to the handler at 0x80000180.` — with **no** handler the second sentence becomes `Nothing was written, and with no exception handler the program stopped.` | `stack ✕` bad | `Bus: no transfer (blocked)` |
| edge (PC in data) | `PC is in` `.data` (error) `the CPU is about to run your data as code` | PC bad `1001 0004`, Instr bad `ffffffff`, rest off | alert `jr $ra jumped to 0x10010004 — $ra held a data address. Running this word raises a Reserved Instruction exception.` | `.data ← PC` bad | `Last jump: jr $ra at 0x00401f40 (line 1,288)` (from `last_transfer()`) |
| badjump | `Stopped:` `jr $ra` (error) `with $ra = 0` | PC bad `0000 0000`, Instr bad `— none —`, rest off | alert `Fetching from address 0 raised AdEL — it’s below .text. main ended with jr $ra, but nothing called main, so $ra was 0. End with li $v0, 10 / syscall.` | `0 ← PC` bad prepended, MMIO dropped | `Last jump: jr $ra at 0x00400090 (line 58)` |
| halted | `Stopped after` (exits) / `Stopped at` (errors) + inst (`syscall (exit)`, `syscall 17 (exit2)`, `the last instruction`, `syscall ($v0 = 99)`, `add $s2, $s2, $v0`, `teq $t1, $zero`, `break 1`, `break (inside div $s1, $v0, $s0)`, `sw $t1, 0($t0)`) + `nothing more will be fetched` | PC off `…0094`, all others off `—` | none | plain | `Bus: idle · Reset (F12) runs it again` |
| ktext | `Next:` `eret` `jumps to EPC and clears EXL` | PC `…01ac`, Instr `42000018`, `CP0` `EPC · EXL` (mem), ALU off, Data mem off | none | `.ktext ← PC` hot replaces MMIO | `Bus: idle` |

Memory faults use the "exception" presentation; all other halts use "halted".
Hover tooltips (NEW; "Hover a part for its reference"): PC `Program counter: the address of the
next instruction ({pc:#010x}).`; Instr `Instruction memory: the word fetched at the PC, split into
fields in the Inspector.`; Regs `Register file: reads up to two source registers; the result is
written back at the end.`; ALU `Arithmetic/logic unit: {what it computes}. Loads and stores add the
offset to the base register here.`; Data mem `Data memory: loads read here and stores write here;
other instructions skip it.`; CP0 `Coprocessor 0: exception state (Status, Cause, EPC, BadVAddr).`;
segment `{name}: {start:#010x}–{end:#010x}` + the `layout::Segment` description. Click a part →
`ShowReference(Topic(...))` (`instruction-formats` for Instr/ALU, `registers-and-conventions` for
Regs, `memory-layout` for Data mem and segments, `exceptions-and-interrupts` for CP0).
`Machine stage ⤢` pops the tab out (§6); the popped window draws the same view scaled
(boxes min 120 px).

Height adaptation (1280 board: 256 px tall): below 280 px drop the right half of the bus line
and render the alert as a `⚠` chip with the alert text as tooltip.

### 7.2 Pipeline (EXISTS `panels/pipeline.rs`, `pipeline/{details,diagram,text}.rs` — RELAYOUT/RESTYLE, RUN-11)

Compact layout when the panel is narrower than `SIDE_BY_SIDE_MIN_WIDTH` (880, existing) —
which is the docked case; the side-by-side layout stays for popped-out/wide panels.
Content pad 8/14, gap 5:

1. **Options row** (Caption 11, nowrap) — design `pipeopts` row is canonical:
   `[☐/☑] Forwarding` (12 px box, 1 px `ink` border, checked = `ink` fill + `✓` `on_accent`) ·
   `Branches resolve in` + segmented `ID | EX` (1 px `ink` border, pad 1/7, active `ink` fill
   `on_accent` text) · `Rows` + mono number box (DragValue, `hi_bg` fill when ≠ 16) ·
   `Delay slots: on/off` (`muted`) · right: `Legend` toggle (1 px `border`) + `(?)` (`muted`,
   tooltip = existing `ABOUT`). All EXISTS (toolbar in `pipeline.rs`); RESTYLE only.
2. Optional notice `▲ {k} older rows above (Rows = {rows}) — scroll up` (Caption `muted`) when the
   diagram scrolls vertically and rows are hidden above. NEW.
3. **Grid**: label column 116 px (124 with the compact row height) + 10 cycle columns
   (`minmax(0,1fr)`, gap 2), Grid role, centred. Header row: `cycle` (Sans, `muted`) then cycle
   numbers (`muted`); when numbers do not fit, label only the first and last column as
   `…{last 3 digits}` (`…391 … …400`). Cells: pad 3/0 (1/0 compact), stage colours
   `stage.*`, `**` stall = `stage.ST`, `×` squash = `stage.FL`. Row label: Mono, ellipsis;
   newest/selected row 700; squashed rows `disabled` + strike-through, text `(squashed)`; delay
   slot suffix `  (delay slot)` (EXISTS as suffix in `row_label`).
   **Paging** (NEW): `◀ cycles {a}–{b} ▶` (accent) at the right of the header row pages by 10
   columns; default window ends at the newest cycle; `◀`/`▶` disabled at the ends. Column width
   = (width − label) / 10, min 26 px (fewer columns if narrower). Horizontal drag/scroll still
   pans (EXISTS in `diagram.rs`).
4. **Hazard sentence** (Body 11.5/16 `body`, NEW): one or two sentences for the selected cycle
   (default newest) built from the existing per-cycle `forwards` and `notes` used by
   `details::snapshot`. Templates (design): `{branch} → {n} flush.` / `{branch} resolves in {ID|EX},
   so only the {n} instruction fetched after it is squashed.` / `Next, {consumer} gets {reg} by
   forwarding — no stall.` / `Load-use: {consumer} waits {n} cycle for {reg}; {branch} (in ID)
   waits {m} more for {reg2}.` / `data hazard on {reg}: forwarding is off, so {consumer} must read
   {reg} from the register file in ID, after {producer} writes it back in WB (cycle {c}).` /
   `Branches in EX: {branch} squashes the {n} instructions fetched after it.` Empty → nothing.
5. **Stats row** (Caption 11.5, label `muted`, value Mono bold): `Instructions {n}` `Cycles {n}`
   `CPI {x.xx}` (warn when > 1.00 else ok) `Stalls {n}` (warn when > 0) `Flushed {n}` (error when
   > 0) `Forwarded {n}` (accent when > 0, `muted` when 0). EXISTS (`details::stats`), RESTYLE.
6. **Window line** (Caption 11 `muted`): `showing {n} instr, cycles {a}-{b}: {s} stalls, {f} flushed`
   — EXISTS verbatim (`details.rs`). (Design's dashed-border italic `note: …` is board commentary; do not
   render.)
7. **CPI foot** (NEW, Caption 11 `muted`): `CPI leaves out the 4 fill cycles: ({cycles} - 4) /
   {instructions} = {steady} · with them {cpi}` (today only in the CPI tooltip).
8. **Dropped notice**: existing `dropped_notice()` text (`Older instructions dropped: #0-#87 are not
   in this timeline; cycle 89 = fetch of #88`) now as a strip: `warn_bg`, 3 px left border `warn`,
   `warn` text, pad 3/8, ellipsis. RESTYLE.
9. Below (scroll): the existing snapshot (`details::snapshot`), hazard list (`hazard_list`) and
   `about` collapsible — unchanged features, RESTYLE only (collapsed by default in the dock).

### 7.3 Devices (`panels/devices.rs` NEW, reusing `panels/bitmap.rs` and `panels/keyboard.rs` — RUN-12)

A new tab `Tab::Devices` (contract C-TABS) that shows both MMIO devices side by side. The full
`Tab::Bitmap` and `Tab::Keyboard` panels stay available (View menu, Pop out) with all their
features; `Panels` keeps one `BitmapPanel` and one `KeyboardPanel` which the Devices tab borrows
(`devices.ui(ui, cx, &mut panels.bitmap, &mut panels.keyboard)`), so the key history ("Sent:")
and texture are shared. Refactor `bitmap.rs`/`keyboard.rs` into reusable pieces
(`BitmapPanel::{config_controls, paint_display(rect), hover_info}`,
`KeyboardPanel::{capture_area(compact), screen(rect), chips}`) without changing the existing
tabs' behaviour (their tests must keep passing).

**Normal** (grid `200px | 1fr`, gap 14, pad 12/14):
* Left: `BITMAP DISPLAY` (SectionSmall); the display scaled to fit 160 × 160 (nearest
  filter, 1 px `ink` frame; 2 px `error` when overlapping); note (Caption 11/16 `muted`, three
  clickable lines): `base 0x10010000 ▾` · `unit 16×16 · display 256×256 ▾` · `hover a pixel: (5,3) ·
  0x100100d4 · #F59E0B` (live while hovering; EXISTS as the hover tooltip — keep the tooltip too).
  Clicking either `▾` line opens **settings mode**.
* Right: `KEYBOARD & DISPLAY · ffff0000`; screen (`screen` fill, `screen_fg`, Mono 12/18, pad 8,
  76 px tall, wraps anywhere, shows the last lines of `devices.display_text()`, scrolled to the end);
  label `Type keys for the program` (12, 600); key-capture area styled as an input (28 px, 1 px
  `border`, Mono 12) with placeholder `keys go to 0xffff0004 one at a time` (NEW text; same
  widget id `KeyboardPanel::capture_id()` and capture logic as today); chips (Caption 11, wrap,
  gap 6): `RX ready` (ok: 2 px `ok` border, `ok_ink`, 600) or `RX empty`; `RX IE off`/`RX IE on`;
  `TX ready`/`TX busy`; `{n} keys queued` (`{n} / {cap} queued` when capped); link chip `Clear
  display` (accent, no border). Chip tooltips carry the register table that the full Keyboard tab
  shows (address, value, bit meaning — texts from `keyboard::registers`).

**Overlap / overrun edge** (NEW): bitmap range `[base, last]` overlaps a `Program::data_items`
entry whose kind is not `.space` → frame 2 px `error`, note in `error`:
`⚠ base 0x10010000 is also where\nyour .data lives — the noise on top\nis your strings drawn as pixels.\nMove it to 0x10040000 (heap) ▾` (last line clickable: sets base to the heap preset)
and the tab badge `Devices ▲`. Key overrun (RUNCORE-05) → chip `RX overrun · {n} keys lost`
(error chip) and badge. (A `.space` buffer at the base is the intended MARS pattern and does not warn.)

**Settings mode** (`devconfig`; grid `258px | 1fr`, pad 10/14):
* Left: `BITMAP DISPLAY · SETTINGS` (click → back to normal; Esc too); grid `52 62 12 62` px:
  `Unit` [`16 ▾`] `×` [`16 ▾`], `Display` [`256 ▾`] `×` [`256 ▾`] (existing `size_combo`s, Mono,
  1 px `ink` border, pad 2/6); `Base` combo (open: 2 px `accent` border, `field` fill, `▴`) listing
  `BASE_PRESETS` (`✓` on the current one, hovered row `accent` fill `on_accent` text, Mono for
  addresses) + `Custom address…`; the hovered preset's `help` in a tooltip card (`screen` fill,
  Caption 11/15, e.g. `Start of the heap: the first block returned by sbrk (syscall 9).`). EXISTS
  (`config_bar`), RELAYOUT.
* Right: `Grid` toggle (on: `ink` fill, `on_accent`) and `Defaults` (1 px `ink`) — EXISTS; the
  preview 160 × 160 with 1 px cell lines (`inset -1 -1 0 rgba(ink,.18)` → paint
  `cell_border` lines); info line (Caption 11 `muted`) = existing `info_line` text
  (`16 × 16 units = 256 words (1 KiB) · 0x10010000 – 0x100103ff (.data)`).

**Focused keys / custom base error** (`devkeys`; grid `196px | 1fr`, pad 10/14):
* Left: display 128 px; `Base` combo `Custom 0x10010000 ▾`; custom input 96 × 22 (2 px `error`
  border on error) + `Set`; error (Caption 11 `error`) = existing `parse_base_address` message
  (`⚠ 0x10010002 is not word-aligned: the base address must be a multiple of 4.`). EXISTS, RELAYOUT.
* Right: header; toolbar `Copy` · `Clear display` · `|` · `Pending keys: {n}` (accent 700 when > 0)
  — EXISTS (`KeyboardPanel::toolbar`); screen 62 px; `Keyboard` label; focused capture area: 2 px
  `accent` border, `canvas` fill, pad 5/8: `Typing goes to the program — press Esc or click
  elsewhere to stop.` (Caption `accent`) and `Sent: 1 2 ↵ 4 5 ↵` (Mono 11.5 `muted`) — EXISTS
  texts; last-key line `Last key: Enter (newline) = 10 = 0x0a` + NEW ` · “{queued keys}” still waiting`
  when keys are queued (labels via `key_label`); chips.

Running: no strip on this tab; the display refresh rate stays as today (`RUNNING_REFRESH_SECS`
0.05 in `bitmap.rs`).

### 7.4 Inspector (EXISTS `panels/inspector.rs` + `inspector/*` — RELAYOUT/RESTYLE, RUN-13)

Content pad 10/14, gap 8. **Mode row**: segmented `Instruction | Decoder playground | Number
converter` (1 px `ink` borders collapsed, pad 4/10, 12 px; active `ink` fill `on_accent`
text) — EXISTS as `selectable_value`s, RESTYLE (shared segmented widget, C-WIDGETS). Right side:
Instruction mode `☑/☐ Follow PC` (EXISTS) preceded by the existing `◀ ▶` prev/next buttons and a
`⌕` button that opens the existing address/label box in a popup (RELAYOUT: these three are not
in the design but must stay); playground/converter: `works without a program` (Caption `muted`, NEW).

**Instruction card** (NEW layout over existing data), then the existing sections below:
1. Title: instruction (Display role, `accent`; `error` when faulted) + meta (Body 12 `muted`):
   `{addr:#010x} · {label+off} · {Format} · {Category}` + ` · snapshot` (running ≥ 60/s),
   ` · faulted` (the PC of a memory-fault halt), ` · pinned` (Follow PC off and PC elsewhere).
   Design: `0x00400068 · fact+40 · I-type · Load`.
2. Field grid: widths proportional to bit counts (I `6/5/5/16`, R `6/5/5/5/5/6`, J `6/26`, FP
   variants from `isa::FieldSpan`), 1 px `ink` collapsed borders, pad 4/0, bits Mono 11 + name line
   Sans `muted` (`op lw`, `rs $sp`, `rt $a0`, `offset 0`). Fills: opcode `field`; immediate/offset/
   target `hi_bg` ("hot"); faulting field `error_bg` with `error` name. Hover = existing
   `analysis::field_help` text. (Detailed `fields::encoding_view` stays in the Encoding section.)
3. Effect box (Values Mono 12, pad 6/8, `raised`, `ink` or `error`): `docs::render_operation_with(…)`
   + live values: `$a0 ← memory[$sp + 0] = memory[0x7fffefd4] = 2`; ALU `$t0 ← ($a0 < 2) ? 1 : 0`;
   fault `memory[0x7fffeff6 + 4] = memory[0x7fffeffa] ✕ not a multiple of 4`; pinned: template only
   (`$a0 ← memory[$sp + 0]`).
4. Note (Body 12/18 `body`): `docs::instr_doc(op).summary` + live caveat (alignment →
   `Address must be a multiple of {n}, or the CPU raises AdEL.`). Running: `Following the PC while
   running at max speed shows a snapshot 4× a second.`; faulted: `{Mn} word needs an aligned address,
   so the CPU raised {AdES} (ExcCode {5}) and wrote nothing.`; pinned: `Follow PC is off, so this keeps
   showing the {mn} you picked. The PC is at {pc:#010x}: tick Follow PC to inspect that instead.`
5. Links (accent 600 12): `Go to source` · `Show in memory` · `Reference: {mn}` (+ existing
   `Show in Text Segment`, renamed `Show in listing`) · right `machine code {word:#010x}` (`muted` 400).
6. Below: existing collapsible sections `Encoding`, `What it does`, `With the current registers`
   (EXISTS, RESTYLE; default closed in the docked size, open when popped out).

**Decoder playground** (EXISTS `playground.rs`, RELAYOUT):
* `DECODE` (SectionSmall 11, `label`, 62 px) · `Word` input (104 px, 2 px `accent` when focused)
  · `at address` input (96 px) · `targets use this address` (Caption `faint`); line
  `{word:#010x}  =  {binary}` (Mono 11.5 `muted`); result line `jal 0x00400040` (Mono 600 13
  `accent`) `J-type · Jump` (`muted`) `Jump and link (call a function)`; field grid as the card.
* Dashed rule; `ASSEMBLE` row: input (flex) + `main = 0x00400000` (Caption `faint`); pseudo note
  `Pseudo-instruction: the assembler expands it into {n} real instructions.` (accent 12); rows
  (`14 86 86 1fr auto`, dashed top rule, Mono 11.5): `▸ {addr} {word} {asm}` + button `Decode this
  word above` (EXISTS).
* Invalid word (`edge`): `Word` input with hint `hex, decimal or binary · up to 32 bits`; error box
  (2 px `error`, `error_bg`, Body 12.5/18 `error_ink`): **`Not a MIPS32 instruction.`** `Opcode
  {bits} is unused, so running it raises a Reserved Instruction exception (RI, ExcCode 10).`;
  field grid with the opcode cell in 2 px `error` (`op ?`) and the rest `fields can’t be named
  without a valid opcode`; interpretation grid (110 px label columns): `signed int` / `unsigned` /
  `float` / `ASCII` (`ü NUL NUL NUL`, control bytes as names). NEW: decimal input
  (`parse_word` accepts decimal when the text has no prefix and is not 8 hex / 32 binary digits —
  ambiguity rule: an all-digit string of ≤ 10 digits is decimal unless it has a leading `0x`/`0b`),
  the interpretation grid, the opcode-based RI explanation, and the over-long message `Only 32 bits
  fit — that’s {n}. Did you mean {low 32 bits:#010x}?` (replaces `Too many digits: …` in
  `parse_digits`; update its test).

**Number converter** (EXISTS `converter.rs`, RESTYLE): row `Value` input (150 px) · `read as`
combo (`Auto ▾`, existing `ReadAs`) · hint `Auto: a point or e → real number` (Caption `faint`);
`IEEE-754 single precision (32 bits)` (12, 700) + ` · .float, lwc1, add.s · bias 127` (11 `muted`);
field legend `s` (`label`) `exponent` (`accent`) `fraction` (`ok`) over a 32-cell bit strip
(`1fr` × 32, gap 2, Mono 11, cells 1 px border in the field colour, fills `hi_bg`/`field`/`ok_bg`;
hovered bit 2 px `ink` + tooltip `Bit {n} ({field}). Click to flip it.` — EXISTS in `bit_strip`);
rows grid (128 px labels, Caption 11.5): `Sign` `Exponent` `Fraction (mantissa)` `Kind` `Value`
(EXISTS `f32_rows`); `Stored value, exactly: …` (Mono 11.5); rounding note in `warn`
(EXISTS `rounding_note`); dashed rule + `IEEE-754 double precision (64 bits) · 0x3fb999999999999a`
+ ` · scroll ↓` header, then the existing double section.

### 7.5 Running behaviour of the dock

While running at ≥ 60/s every tab except Devices renders from the snapshot (§2.1) and shows the
strip; Inspector meta gets ` · snapshot`; Machine uses lead `Snapshot:` and no loop.

### 7.6 Narrow 1024 — Machine strip (NEW, `machine.rs::strip()`, RUN-10)

When the shell merges the right docks (1024 board), it draws `MachineStrip` on top of the merged
dock: line 1 `Next: {inst}` (Body 12, inst Mono 600) + right link `Machine ▸` (accent; focuses the
Machine tab inside `More ▾`); line 2 mini path: five 1 px-bordered boxes `PC → Instr → Regs → ALU →
{Mem → 2}` (Caption 11), active boxes `cpu_bg`, the memory box `mem_bg`. Same model as §7.1.

---

## 8. Shell integration (run handling) — `app/run.rs` (RUN-00, RUN-09)

**RUN-00 (infra, wave 0, mechanical):** move the run-handling `impl MipsApp` block out of
`app.rs` into a child module file `crates/mips-gui/src/app/run.rs` (`mod run;` in `app.rs`; a
child module can use the private fields of `MipsApp`): `describe_pc`, `stop_running`,
`start_run`, `pause`, `follow_included_stop`, `goal_step`, `start_goal_run`, `finish_goal`, `step`,
`do_step`, `step_back`, `reset`, `toggle_breakpoint*`, `run_to_cursor`, `submit_input`,
`resume_after_input`, `tick_run_loop`, `drain_events`, `report_halt`, `focus_console_input`,
`announce_input_wait`, `track_waiting`. No behaviour change; all `app.rs` tests stay where they
are. This makes the run logic file-disjoint from the shell's own `app.rs` work.
RUN-00 also adds, once, every module declaration this area needs, with compiling stub files, so
that no wave-1 package of this area touches a shared file: in `main.rs` `mod run_state; mod
run_controls; mod history_bar;`, in `panels/mod.rs` `pub mod code_view; pub mod machine; pub mod
devices;`, in `app.rs` `mod run;`. (`main.rs` and `panels/mod.rs` are otherwise shell-owned.)

**RUN-09 (behaviour, wave 1):**
* Maintain `RunView` (§2): set `last` in each command; `bp_hits`/`hit_steps` on
  `RunOutcome::Breakpoint` (not for run-to-cursor targets); clear both on load/reset/assemble;
  `exception_repeat` from `MachineEvent::ExceptionVectored` (same `(cause, pc)` consecutive →
  count+1, anything else resets); `goal`, `sleep_left` (`runner.sleep_until − now`), `speed`
  (`runner.effective_speed`); `snapshot_gen` per §2.1; `back_refused` when `step_back` refuses
  (cleared by the next command).
* `newest_step = max(newest_step, stats.instructions)` after every execution; **dropped** (set
  to the current step, `hit_steps` after it removed) on: assemble, load, reset, a register/memory
  edit (contract **C-STATE-EDIT**: panels that write machine state call
  `cx.mark_state_edited()`; shell sets a flag), settings changes that reassemble.
* `Action::RewindTo(step)` / `Action::JumpToLatest` (NEW): stop running; if `step < cur` call
  `machine.step_back()` `cur − step` times; if `cur < step ≤ newest_step` replay by calling
  `machine.step()` up to `step − cur` times, **ignoring breakpoints and sleeps**, stopping early on
  `NeedsInput`/halt; cap 50,000 steps per frame (continue next frame); then `last = Seek`,
  `nav.text_addr = pc`. Replay is deterministic because step-back pushes consumed console input
  back (`InputBuffer::unread`), restores RNG/syscall state and re-queues device keys (DESIGN §4.7).
  Dialog answers (syscalls 50–59) are asked again during replay unless RUNCORE-04 lands.
* Step / Continue while rewound simply execute (they replay the same future); the banner B15
  disappears once `cur == newest`.
* `Action::RunAgain` (§4); `Action::FocusConsoleInput`; `Action::SetBreakpointEnabled` is handled
  by the breakpoint-model owner (C-BREAKPOINTS) — this area only emits it.
* After a breakpoint stop: today `docking::focus(Tab::TextSegment)`; CHANGE: focus the Run stage /
  code view instead (`Action::ShowInText` keeps working by revealing in the code view when the Run
  stage is active, in the listing otherwise).
* `follow_included_stop` (auto-opens the Included-file window when the PC enters an included
  file): CHANGE — skip it while the Run stage is visible (the code view already shows that file).

---

## 9. Shared contracts this area needs (must land in an earlier wave)

| Id | Contract | Owner (suggested) |
|---|---|---|
| C-TOKENS | `theme::Tokens` with every token in §1 for Light/Dark/Phosphor; `theme::tokens(ui)` | design-system / theme |
| C-TYPE | Typography roles (`TypeRole` → `FontId` + weight family + letter spacing) and the font-loading hook with egui-default fallbacks | appearance |
| C-WIDGETS | shared widgets: segmented control, chip (normal/ok/bad/link), banner frame, dark tooltip card with note line, section label | design-system |
| C-DOCKTABS | dock tab strip: 36 px, 3 px underline, label badges (`●` error / `▲` warning) via a `TabViewer` hook, right-end link slot (`Machine stage ⤢` / `Pop out ⤢`) | shell |
| C-TABS | `Tab` additions `Code`, `Machine`, `Devices` (keep `TextSegment`, `Bitmap`, `Keyboard`); persistence migration of `mips.dock` (unknown variants → default layout; old layouts gain the new tabs in the Run stage) | shell / persist |
| C-STAGE-LAYOUT | Run stage layout: code panel + console (left), top dock [Machine, Pipeline, Devices, Inspector] 560×330 and bottom dock (right), history bar 30 px, status bar 34 px; 1280 / 1024 variants (Machine strip at 1024) | shell |
| C-PANELCTX | `PanelCtx.run_view: &RunView` and `PanelCtx::mark_state_edited()` | shell (`panels/mod.rs`) |
| C-ACTIONS | `Action::{RunAgain, JumpToLatest, RewindTo(u64), FocusConsoleInput, PopOut(Tab), ShowInPipeline(u32), SetBreakpointEnabled(u32,bool), OpenSettingsAt(SettingsFocus)}` | shell (`panels/mod.rs`) |
| C-RUNSTATE | `run_state::{RunSituation, Phase, Stop, LastStop, Overlays, RunView, classify, SNAPSHOT_HZ, ANIMATE_BELOW}` — consumed by status bar, console dock, bottom dock | **this area** (wave 0) |
| C-RUNCONTROLS | `run_controls::run_controls()` model rendered by the header | **this area** (wave 0 types) |
| C-SNAPSHOT | `RunView::snapshot_gen` semantics (refresh 4×/s at ≥ 60/s) | **this area** |
| C-BREAKPOINTS | breakpoint model with `enabled` flag and hit counts (`machine.breakpoints` = enabled set; disabled set + hits kept GUI-side, saved with `SavedBreakpoint`) | windows / breakpoints-window area |
| C-SETTINGS-PAGE | open Settings at a page/option (`Machine ▸ Step-back history`, `Self-modifying code`) | settings area |
| C-SOURCES | `assemble()` calls `run::capture_sources(&report, &doc)` | shell |
| C-STATE-EDIT | registers/FPU/CP0/memory edit paths call `cx.mark_state_edited()` | bottom-dock area |
| C-CORE | `Machine::call_stack()`, `Machine::exec_count(addr)`, `Machine::preview_next()` (RUNCORE-01..03) | **this area** (mips-core, wave 0) |

---

## 10. mips-core changes (wave 0, file set: `machine.rs`, `history.rs`, new `machine/call_stack.rs`, `machine/preview.rs`, `machine/tests.rs`, `mmio.rs`)

* **RUNCORE-01 Shadow call stack** (NEW): `pub struct Frame { pub callee: u32, pub call_site: u32,
  pub return_addr: u32, pub sp: u32, pub args: [u32; 4] }`; `Machine::call_stack(&self) -> &[Frame]`.
  Push on every executed linking instruction (`Op::links()`), with `args` = `$a0..$a3` and `sp` =
  `$sp` at the call; pop when `jr $ra` lands on a frame's `return_addr` with `$sp ≥ frame.sp`
  (pop through matching frames, as `Goal::Return` does); exceptions/eret do not touch it. Undo: the
  `StepRecord` gets `call: Option<CallUndo>` (pushed or popped frames) — step-back restores
  exactly. Cleared by load/reset. Cap 1,000,000 frames (then stop pushing and set
  `call_stack_truncated`). Cost: one branch per step in the common case; keep ≥ 5 M instr/s
  (`benchmark` test).
* **RUNCORE-02 Execution counts** (NEW): `Vec<u32>` indexed like the `CodeMap` (text entries);
  `Machine::exec_count(addr) -> u64`, `Machine::exec_counts() -> impl Iterator<(u32,u64)>`;
  incremented in `finish_step` for an assembled address, decremented by `step_back`; cleared by
  load/reset. Also useful for the Statistics window.
* **RUNCORE-03 Preview** (NEW): `Machine::preview_next(&mut self) -> Option<Preview>` with
  `Preview { writes: Vec<(RegSlot, u32)>, mem: Option<(u32 addr, u8 size, bool store, u64 value)>,
  taken: Option<bool>, next_pc: u32, exception: Option<ExceptionCause>, syscall: Option<u32> }`.
  Implementation: decode at the PC; stores and loads from the MMIO region are **computed** (no
  execution); everything else runs `cpu::exec::execute` on a **clone of `CpuState`** against the
  real memory (no stores happen on these paths; assert `mem.generation()` unchanged in debug);
  syscall → `syscall: Some($v0)` only. No observable change to the machine.
* **RUNCORE-04 Replay dialog answers** (optional): keep the consumed `DialogResponse` in the
  `StepRecord`; `step_back` moves it to a `replay_answers` stack consumed by the next dialog
  syscall; any `respond_dialog`/`push_input` that differs clears it.
* **RUNCORE-05 Key queue cap** (optional, design `16 / 16 queued`, `RX overrun · 3 keys lost`):
  `Devices::KEY_QUEUE_CAP = 16`; `push_key` beyond it drops the key and counts
  `Devices::dropped_keys()` (reset by `clear_queued_keys`/load). Behaviour change for programs that
  never read keys — decide in open questions.
* **RUNCORE-06 Silent division by zero** (proposed): push `MachineEvent::Info("div by zero at
  {pc}: HI and LO unchanged (no exception, as in MARS)")` once per execution of `div`/`divu` with
  divisor 0 (no semantic change). Enables B24 and the console/messages proposal.

---

## 11. Tests (keep coverage; add these)

* `run_state`: one test per row of §2.2 (`classify`), snapshot clock throttling.
* `code_view::story`: every verbatim crumb/banner/history string in §3.3, §3.4, §5 (table-driven,
  built from small assembled programs: fact, traps with `.ktext`, blink with sleep, exit2,
  overflow, trap, break, div-by-zero, text store, bad jump, invalid syscall, fall-off).
* `code_view::hints`: `fmt` hex/decimal rule, last-execution lookup, `returned $v0`, `(last time)`,
  counts mode, blame line, preview `next →` texts.
* `code_view::lines`: parsing labels/mnemonic/operands/comments incl. strings with `#`, multiple
  labels, directives, macro calls, CRLF, tabs.
* Code view UI (Harness from `text_segment/test_support.rs`): renders without a program, with an
  empty program, every PC position; gutter click → `ToggleBreakpointAtLine`; row click selects and
  pins Inspector; double-click → `GotoSource`; Up/Down; context-menu items → actions.
* `run_controls`: primary label/key/style and enablement per phase; disabled tooltips (two lines).
* `history_bar`: label per situation; seek mapping (x → step) including history full/off.
* `machine::model`: every state row of §7.1.
* Pipeline: hazard sentence templates; cycle pager; existing `render` tests updated for the compact
  layout (deliberately; keep the string assertions that still apply).
* Devices: overlap detection (`.asciiz` overlaps → warn; `.space` → no warn); chips; existing bitmap
  and keyboard tests unchanged.
* Inspector: card texts (normal/running/faulted/pinned); playground decimal input, 33-bit message,
  interpretation grid; update `assembling_and_stepping_keep_the_inspector_following_the_pc` if the
  `next to execute` heading text moves into the card meta (keep an equivalent assertion).
* App (`app.rs` tests): `RunAgain` from every halted state; F5 when halted; rewind/replay round
  trip (console output and registers identical after JumpToLatest); breakpoint hits counted;
  handler-loop count; `mark_state_edited` drops the future.
* Core: call stack push/pop/undo incl. recursion and `jr $ra` without a call; exec counts with
  step-back; `preview_next` equals the effect of `step()` for a corpus of instructions (property
  test over the examples), and never changes memory generation; benchmark unchanged.
* Glyph coverage test for every glyph in §1.

---

## 12. Change list (implementation order)

Wave 0 (contracts, single agent or strictly sequential): RUN-00, RUN-01 (incl. the
`SourceSnapshot` type), RUN-06, RUNCORE-01..03. Wave 1 (parallel, file-disjoint): RUN-02, RUN-03,
RUN-04, RUN-05 (each its own code-view file), RUN-07, RUN-09 (`app/run.rs`, `run_loop.rs`), RUN-10,
RUN-11, RUN-12, RUN-13; RUNCORE-04..06 (mips-core, after wave 0). Wave 2: shell wiring of tabs,
header, history bar placement (other areas) + deliberate test updates.

| Id | Title | Kind | Files | Size |
|---|---|---|---|---|
| RUN-00 | Extract run handling into `app/run.rs`; declare all new modules with stubs | infra | `app.rs`, `app/run.rs` (new), `main.rs`, `panels/mod.rs`, stub files | M |
| RUN-01 | Run situation model, RunView, snapshot clock | new-feature | `run_state.rs` (new) | M |
| RUN-02 | Code view panel shell (header, crumb slot, banner slot, virtualised rows, follow, reveal, selection, keyboard, context menu) | new-feature | `panels/code_view.rs`, `panels/code_view/paint.rs` | XL |
| RUN-03 | Source line model (uses `SourceSnapshot`, defined by RUN-01) | new-feature | `panels/code_view/lines.rs` | M |
| RUN-04 | Hint engine | new-feature | `panels/code_view/hints.rs` | L |
| RUN-05 | Story texts: crumbs, banners, row overrides, history labels | new-feature | `panels/code_view/story.rs`, `panels/code_view/tests.rs` | L |
| RUN-06 | Run controls model (+ `speed_short`) | new-feature | `run_controls.rs` (new), `run_loop.rs` | S |
| RUN-07 | History bar widget | new-feature | `history_bar.rs` (new) | M |
| RUN-09 | Run handling: RunView upkeep, RunAgain, rewind/replay, hits, handler loop, source capture, breakpoint focus change | behavior-change | `app/run.rs`, `run_loop.rs` | L |
| RUN-10 | Machine tab + Machine strip | new-feature | `panels/machine.rs`, `panels/machine/model.rs` (new) | L |
| RUN-11 | Pipeline compact layout, pager, hazard sentence, CPI foot, restyle | relayout | `panels/pipeline.rs`, `panels/pipeline/{details,diagram,text}.rs` | M |
| RUN-12 | Devices tab (bitmap + keyboard), overlap warning, settings/keys modes | new-feature | `panels/devices.rs` (new), `panels/bitmap.rs`, `panels/bitmap/geometry.rs`, `panels/keyboard.rs`, `panels/keyboard/keys.rs` | L |
| RUN-13 | Inspector card, mode row, playground decimal/RI explanation, converter restyle | relayout | `panels/inspector.rs`, `panels/inspector/{analysis,converter,playground,fields}.rs` | M |
| RUNCORE-01 | Shadow call stack | new-feature | `mips-core/src/machine/call_stack.rs` (new), `machine.rs`, `history.rs` | M |
| RUNCORE-02 | Per-instruction execution counts | new-feature | `mips-core/src/machine.rs`, `machine/code_map.rs` | S |
| RUNCORE-03 | Side-effect-free preview of the next instruction | new-feature | `mips-core/src/machine/preview.rs` (new), `cpu/exec.rs` (visibility) | M |
| RUNCORE-04 | Replay dialog answers after step-back (optional) | behavior-change | `mips-core/src/history.rs`, `machine.rs`, `syscalls/*` | S |
| RUNCORE-05 | Key queue cap + overrun counter (optional) | behavior-change | `mips-core/src/mmio.rs` | S |
| RUNCORE-06 | Event for silent div by zero (proposed) | new-feature | `mips-core/src/cpu/exec.rs`, `machine.rs` | S |

---

## 13. Open questions

1. F5 while halted: make it `Run again` (design label) or keep the current warning note? (Spec: Run again.)
2. Text Segment ownership: confirm that `panels/text_segment.rs` moves to the Assemble-listing area and that the Run stage no longer shows it by default (keep `Tab::TextSegment` for persistence and View menu).
3. Crumb arguments `fact(2)`: `$a0` at entry is a heuristic (no arity information). Acceptable, or show names only?
4. Bounded keyboard queue (16) changes device behaviour for programs that never read keys — adopt RUNCORE-05?
5. Rewind replay re-asks syscall dialogs and re-runs file syscalls (13–16): acceptable, or block "Jump to latest" across them?
6. Should the history bar allow seeking forward past breakpoints silently (spec: yes, seeks ignore breakpoints; Step/Continue respect them)?
7. "Disable breakpoint" requires the breakpoint model change owned by the windows area — confirm wave placement.
8. `showing … 1 stalls` pluralisation is kept verbatim (design note); fix it to `1 stall`?
9. "Machine stage ⤢": just a pop-out of the Machine tab (spec), or a separate full-window view?
10. Devices settings mode exit: title click + Esc (spec) — the design shows no explicit close control.
