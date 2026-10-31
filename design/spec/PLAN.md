# MIPS/LAB Workbench overhaul: implementation plan

Repository: `C:\Users\brand\Developer\MIPS` (workspace `mips-core`, `mips-cli`, `mips-gui`; binary `mips-sim`).
Inputs: the five area specs (`system-shell.md`, `write-assemble.md`, `run-code-top.md`, `run-bottom-console.md`,
`windows.md`) and the design under `design/` (mockups, rendered screens, tools). Package SCAFFOLD copies the specs and
this plan into `design/spec/`, so every worktree can read them at repo-relative paths.

Spec shorthands used everywhere below: **SS** = `design/spec/system-shell.md`, **WA** = `write-assemble.md`,
**RC** = `run-code-top.md`, **RB** = `run-bottom-console.md`, **WN** = `windows.md`. `SS §5.3` means section 5.3 of
system-shell.md. If `design/spec/` is missing, read the same files from
`C:\Users\brand\AppData\Local\Temp\claude\C--Users-brand-Developer-MIPS\75c3aa3a-7a21-47d1-8d34-c15b9ee9c712\scratchpad\spec\`.
Where this plan and a spec disagree, this plan wins; §1.1 lists the spec errata.

Boards: `design/screens/<page>/<Board>.png` with pages `1-wb`, `2-system`, `3-states`, `4-more`, `5-windows`
(index: `design/screens/index.json`). A state that has no PNG can be rendered from `design/mockups/*.dc.html` with
`design/tools/rt_render.js` and headless Chrome (see `design/README.md`). Read the board PNGs for every surface you
build; the CSS inside the `.dc.html` sources gives exact colours, sizes and paddings.

Revision 2 of this plan applies the review in `PLAN-critique.md`. The main structural changes:

* The old single foundation package F0 is split into SCAFFOLD (wave 0), CONTRACTS (wave 1), six parallel packages
  (wave 2) and the shell packages (wave 3).
* mips-gui becomes a library plus a thin binary, with every module public, so contract items published early never
  trip `dead_code` (§0 rule 10).
* Every API a later package publishes is pre-declared by CONTRACTS (C20), so consumers compile from day one.
* INTEGRATION, POLISH and DOCS run in separate waves, and POLISH is split by area.

---

## 0. Rules for every package

1. **Waves run in order 0 → 11.** The packages of one wave run in parallel, each in its own git worktree cut from the
   merge of the previous wave. Inside a wave the packages are **file-disjoint**: a package edits only its `ownsFiles`,
   plus the exact registrations listed in its `mayTouchShared`. If you need anything else, stop and write a
   *contract change request* in your final report instead of editing. A package may create new files only as
   children of a module file it owns (for example `panels/stack/foo.rs`, declared from `panels/stack.rs`).

   **Cross-owner test fixups:** if an intended change of your package breaks an existing test in a file you do not
   own (typically `app/tests/*.rs`), do not edit that file. List the test, the reason and the new expected value in
   your final report. The gate then passes "except the listed cross-owner fixups". The orchestrator applies those
   one-line assertion updates right after the wave merge and re-runs the gate.

   **Deviations** from this plan go into your final report and commit message, never into this file; DOCS (wave 11)
   collects them into §9.
2. **Contracts (§3) are frozen after wave 1.** CONTRACTS declares every public item of §3 with stub bodies,
   including the APIs that later packages publish (C20) and the app hooks (C21). Owners fill in bodies and may add
   items. Nobody renames, removes or changes a listed signature. The only exception is INTEGRATION (wave 9), which
   lists every change it makes.
3. **No new dependencies after wave 2.** Only SCAFFOLD (the `[lib]` section) and TOKENS (the build script, `chrono`,
   `regex-lite`) edit `Cargo.toml`, `Cargo.lock` and `build.rs`.
4. **Preserve features, shortcuts and persistence.** Every existing feature stays reachable (SS §13 is the
   preservation map). Every shortcut in `shortcuts.rs` keeps working. Storage stays compatible (serde defaults, SS §5.8,
   WN §15, D60). Update UI-structure tests deliberately: replace an assertion with its new equivalent, and never delete
   coverage silently. Say in the commit message which tests changed and why.
5. **Tokens and kit only.** Colours come from `theme::palette(ui)` (alias `tokens`), and text roles from `wb::text`.
   Glyphs missing from egui's default fonts (▾ ▸ ● ▲ ✕ ✓ ◀ ▶ ❚ ⤢ → ← ⮩ ◐ ◔ ⏳ …, SS §2.1, WN §1.3) are painted with
   `wb::icons`, never typed. Inside running text ("Run ▸ (F5)", "⋯ 16,380 words…") use
   `wb::text::label_with_glyphs`. No hard-coded `Color32` outside `theme.rs`. Each package adds a glyph test for the
   literal non-ASCII characters its own strings use (`wb::text::missing_glyphs`).
6. **Verbatim copy.** Strings the specs mark verbatim are app copy: keep curly quotes, en dashes and ellipses.
   `(proposed)` / `PROPOSED` tags and the grey annotation text on the boards are never rendered. Numbers ≥ 1,000 shown
   to the user use `run_loop::group_thousands`.
7. **Sizes.** Design px are at the default text size. Scale chrome with `wb::metrics` (`s = clamp(font_size/14, 0.85,
   1.6)`) and text with the `wb::text` roles. At the default 14 pt, text is 1.12 × the board px, so every fixed width
   that holds text (column widths, field widths, label columns) goes through `wb::metrics::text_w(ui, px, mono)`.
   Everything must stay usable at the 960 × 600 minimum window and in the 1280 and 1024 layouts (boards
   `2-system/SysNarrow1280.png`, `SysNarrow1024.png`).
8. **Three themes.** Check every surface you build in Light, Dark and Phosphor (`ctx.set_theme` + `appearance::apply`
   in a harness). Phosphor highlight fills are inverted (`cur_ink`/`hi_ink` = #050805, syntax colours off on them).
9. **Commit** in your worktree with a message that describes the package, ending with the attribution line the
   orchestrator gives you. Do not push.
10. **Visibility and dead code (D64).** mips-gui is the library `mips_gui` plus the thin binary `mips-sim`. Every
    module is declared `pub mod`, and every item that another module uses is `pub`. A published API therefore never
    needs an edit in its parent file, and a published item that nothing uses yet never raises `dead_code`. Never add
    `#[allow(dead_code)]`, `#[expect(dead_code)]` (it becomes an `unfulfilled_lint_expectations` error once the item
    is used) or crate-level lint allows. The sweep of §0.2 finds dead code.
11. **Shared test harnesses are frozen.** `panels/testing/` (the four panel harnesses, `TestCtx`, `audit`,
    `scenarios`) and the app `Harness` API in `app/tests/mod.rs` are changed only by the owners and in the waves listed
    in §3 C19. Never change a shared harness API; put new helpers in your own test module.
12. **Readability audit.** From wave 3 on, every package's three-theme render tests call
    `panels::testing::audit::assert_readable` (C19) on the frame output. Fix every problem it reports in your own
    files, and report problems in other files.
13. **Performance checks never assert wall-clock time in the normal test profile.** Write timing checks as
    `#[ignore]` benches that print their numbers, and report the numbers (§7).
14. **See what you build (shots).** `crates/mips-gui/src/shots.rs` (built by SCAFFOLD M6, `#[cfg(test)]`, API frozen
    like the harnesses of rule 11) renders the real `MipsApp` headlessly with egui_kittest + wgpu and writes PNGs.
    Every package that changes visible UI adds `#[ignore]` tests named `shots_<package>_…` in its own test module.
    Those tests render each board it implements, at the board's size and in the board's state, to
    `shots::out_dir("<package>")`, which is `target/shots/<package>/` and is never committed. Look at your PNGs
    next to `design/screens/<page>/<Board>.png` with the Read tool, and fix visible differences in layout, colour,
    spacing and text before you commit. Your final report lists each board compared and any difference you left in
    place, with the reason. Run shots with `cargo test -p mips-gui -- --ignored shots_`. The normal gate never runs
    them. Fonts are egui's defaults until the IBM Plex files land, so compare everything except letterforms and
    exact text widths.

### 0.1 Gate (every package, and again after every wave merge)

```
cargo build --workspace
cargo test --workspace                      # count ≥ count before the package (deliberate replacements listed)
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
git diff --name-only <wave-base>            # ⊆ ownsFiles ∪ mayTouchShared
```
Packages that change mips-core execution (CORE-A, and CORE-B if it touches `cpu/exec.rs` beyond visibility) also run
`cargo test --release -p mips-core -- --ignored benchmark` before their first change (the baseline) and at the end.
The result may be at most 10 % slower than the baseline and must stay ≥ 5 M instructions/s.
Packages that change visible UI also do a smoke run (`cargo run -p mips-gui --bin mips-sim`): open an example,
assemble, step, run, switch stages, switch theme, resize to 1024 px, and check the boards they implement.

### 0.2 Dead-code sweep

Every module is public, so the compiler cannot see unused items on its own. To find them:

1. In the working tree only, change every `pub mod` in `crates/mips-gui/src/lib.rs` to `mod` (keep `pub fn run`).
2. Run `cargo check -p mips-gui --lib` and collect the `never used` / `never constructed` / `never read` warnings.
3. Remove each item that is really dead, or move test-only helpers under `#[cfg(test)]`.
4. Restore `lib.rs` before committing; the change to it is never committed.

INTEGRATION runs the sweep for its files (wave 9), and SWEEP runs it for the whole crate (wave 11).

---

## 1. Decisions on the specs' open questions

These defaults let implementation start; each one can be reversed later. Packages implement exactly these.

| # | Question (spec refs) | Decision |
|---|---|---|
| D1 | Brand and window title (SS Q1, WN Q1) | Keep the eframe app name and OS title `"{file} - MIPS Assembly Simulator"` (the storage path depends on it). `APP_BRAND = "MIPS/LAB"` (const in `header.rs`) for in-app text: logo, About, Welcome, unsaved prompt, menu. |
| D2 | Local time of day (SS Q2, WA Q5, RB Q4, WN Q3) | TOKENS adds `chrono` (exact pin, `default-features = false, features = ["clock", "std"]`) behind `clock.rs`. When the local offset is unknown, callers fall back to `clock::ago` ("2 min ago"). |
| D3 | Toast policy (SS Q3, WN Q5) | The WN §4.3 table. Error toasts are sticky until dismissed. Info toasts only for: New file, Paused, Reset, Reached the cursor line, Paused at breakpoint, the include-line explanation, Layout reset, session-restore toasts, stage-yank toasts. |
| D4 | F5 when halted (SS Q4, RC Q1) | `↻ Run again` = Reset + Run. `UiState::can_run()` is true when halted (SHELL, wave 3). |
| D5 | Close buttons (SS Q5) | None on docked default tabs. Optional tabs (Bitmap, Keyboard) and tabs in floating windows are closeable. Hiding uses the VIEW group toggles, Go to panel and Reset layout. |
| D6 | Console tab-bar height (SS Q6, RB §1.4) | 36 px for every dock. |
| D7 | Phosphor text glow (SS Q7) | Not rendered (deferred, see §6). Scanlines are rendered. |
| D8 | Stage shortcuts (SS Q8) | Ctrl+1 / Ctrl+2 / Ctrl+3 (exact modifiers). |
| D9 | Menu items (SS Q9, WN Q8) | Keep VIEW ▸ Go to panel ▸ (the only route to the optional tabs) and VIEW ▸ Settings…. Remove the Settings quick-toggle menu, Run ▸ Speed and Help ▸ Syscall reference (the features stay elsewhere). |
| D10 | Reference routing (SS Q10, WA Q11, WN §11) | `ShowReference` / F1 in the Write stage → Write dock Reference tab, card pinned. In Assemble and Run → Reference window. Help ▸ Reference, Help ▸ Getting started and the header "?" → Reference window in every stage. |
| D11 | Startup stage (SS Q11) | Always Write; the stage is not persisted. |
| D12 | Breakpoint hits and disabled breakpoints (SS Q12, RC Q7, WN Q7) | `BreakpointBook` (CONTRACTS type, §3 C16) is the single source. Hits are counted from wave 1 on, cleared on load, assemble and Reset, and not rewound by Back. Enable/disable lands in BREAKPOINTS (wave 8); texts that need it appear once the data exists. |
| D13 | GotoSource from Run (SS Q13) | Switches to Write and shows the editor line. In-place reveal in the Run code view uses `ShowInText`. |
| D14 | Entering Assemble with a stale or missing build (SS Q14, WA Q7) | Assemble on entry when the source is not blank and `settings.auto_assemble` is on (routed like an explicit F3). Otherwise show the stale state. |
| D15 | Old `mips.dock` layouts (SS Q15, RC C-TABS, RB RBC-16) | Reset with the one-time notice of SS §5.8. RBC-16's insert-migration is dropped. `mips.dock` is never written again. |
| D16 | Ownership of menus, toasts and shared windows (SS Q16, WA Q17, WN Q10) | WINDOWS packages implement `menus.rs`, `notify.rs`, `toasts.rs` and every window. The Included-file window and the editor include body are one package (INCLUDE = WA-19 + WINDOWS-12); the Reference window is one package (REFWIN = WA-12 + WINDOWS-17). |
| D17 | Multi-document editing (WA Q1) | Single document. Examples opens through the unsaved prompt; top line `Opens a copy of the example — you’ll be asked to save your changes first.` |
| D18 | Failed assembly (WA Q2) | **Keeps the last good build.** A failed assembly no longer unloads a program that is already loaded. `doc.kept_build_at` records when that build was made; the failure view and the Report say `· your last good build ({hh:mm}) is untouched`; with auto-assemble off the Assemble primary is `Run old build F5` (as D22). With nothing loaded the text stays `· nothing was loaded into memory`. WA-MODEL updates `breakpoints_stay_on_their_lines_through_failed_assemblies_and_restarts` deliberately. |
| D19 | Code folding (WA Q3) | Deferred. |
| D20 | Regex search (WA Q4) | `regex-lite` (exact pin), added by TOKENS and used by W-CHROME. |
| D21 | Delay-slot lint (WA Q6) | Kept: one grouped card, only while delay slots are off, behind `settings.lint_hints`. |
| D22 | Stale build with auto-assemble off (WA Q8) | Today's behaviour: primary `Run old build F5`. |
| D23 | "Edits" (WA Q9, WN §7) | One edit = one changed-line hunk. `Document::unsaved_edits() -> Option<u64>` (None when unknown) feeds both the file-tab note and the unsaved prompt. |
| D24 | Symbols vs Variables (WA Q10, RB §2.1) | New `Tab::Variables` (Run, live values). `Tab::Symbols` = Assemble "Labels & Variables" (static build view). |
| D25 | Messages popover in Write (WA Q12) | **Built** (W-CHROME). `Open Messages` on a toast while in Write opens the editor-pane popover "MESSAGES · files opened this session" (`nav.open_messages_popover`, routed by INTEGRATION); in other stages it focuses the Messages tab. |
| D26 | Insert template; Locate file rewrites `.include` (WA Q13, Q14) | Both included, each one undo step. |
| D27 | Show in Pipeline (WA Q15, RC §3.8, WN §3) | Included: `Action::ShowInPipeline(addr)` → `nav.pipeline_select`; Pipeline selects the newest timeline row with that PC. A menu item in the Listing and the Code view (disabled with `This instruction has not run yet.`). |
| D28 | Memory layout "deepest recursion seen" (WA Q16) | **Built.** `Machine::deepest_call()` (CORE-A) feeds the stack-row note `deepest recursion seen: {n} frames ({label})` (A-REPORT). |
| D29 | Built-in trap handler wording (WA Q18) | `no handler — exceptions stop the program`. |
| D30 | Crumb arguments `fact(2)` (RC Q3) | `$a0` at entry when abs < 100,000, as RC §3.3. |
| D31 | Key queue cap 16 (RC Q4, RUNCORE-05) | **Opt-in.** `MachineConfig.key_queue_cap` defaults to `None`, which keeps today's unbounded queue; the Settings ▸ Machine row sets `Some(16)`. With the cap on, the Devices chips read `{n} / 16 queued` and `RX overrun · {n} keys lost`; with it off, `{n} keys queued`. |
| D32 | Replay side effects (RC Q5) | RUNCORE-04 included (dialog answers replay). Seeks and Jump to latest stop **before** file syscalls 13–16 with the note `Replay stopped before a file syscall — Step (F7) runs it again.`; Step/Continue run them normally. |
| D33 | Seeks and breakpoints (RC Q6) | Seeks ignore breakpoints; Step/Continue respect them. |
| D34 | `showing … 1 stalls` (RC Q8) | Kept verbatim. |
| D35 | `Machine stage ⤢` (RC Q9) | = `Action::PopOut(Tab::Machine)`. |
| D36 | Devices settings mode exit (RC Q10) | Title click and Esc. |
| D37 | Story-specific board texts (RC Q11, RB Q5) | Generic templates; register names/values instead of source parameter names. |
| D38 | Auto-switching the top dock tab (RC Q12) | Never. |
| D39 | Console trimmed strip (RB Q1) | `⋯ {n} earlier lines trimmed (keeping the newest 4 MiB) · ` + link `Save output…` + ` saves the rest`. |
| D40 | Repeat badges (RB Q2) | Exact grouped counts (`×1,071`), no cap. |
| D41 | "Show 1,279 older messages…" (RB Q3) | Dropped (the list is virtualised). |
| D42 | Back undoes debugger edits (RB Q6) | Yes, through CORE-A edit records. |
| D43 | Register edit error wording (RB Q7) | Keep the shared parser texts. |
| D44 | Success filter chip (RB Q8) | None (All + the text filter cover it). |
| D45 | Multi-line paste while a read waits (RB Q9) | First line in the field, the rest queued; Enter submits the same block as today. |
| D46 | `.ktext` memory chip (RB Q10) | Only when the program has kernel text. |
| D47 | CP0 hot card fill (RB Q11) | `bad_bg`. |
| D48 | Removed columns and buttons (RB Q12, Q13) | Register `No.` and second-format columns, console `Send`, `$fp`/`$gp` pointer outlines removed; the information stays in tooltips/notes. |
| D49 | Silent division by zero (RB Q14, RUNCORE-06, banner B24) | Included, as the dedicated event `MachineEvent::DivByZero { pc }` (not `Info`). mips-cli ignores it, so CLI output is unchanged. The GUI logs it as a Warning and uses `Machine::last_div_by_zero()` for overlays and notes, never text matching. |
| D50 | Default sample (WN Q2) | Keep `hello.asm`; the Welcome copy adapts. |
| D51 | Settings window (WN Q4) | Modal. |
| D52 | Export preview sheet (WN Q6) | Always shown; no skip preference. |
| D53 | Reference tables (WN Q9) | **Built** (REFWIN). The docs markdown subset gains pipe tables (mips-core `docs`), the calling-convention topic gets the "Who saves what" table, and the Reference renderer draws tables. |
| D54 | Context-menu additions (WN Q10) | Implemented by the owning panel packages: Listing (A-LISTING) and Code view (R-CODE) get Show in Pipeline; Variables (B-VARS) gets Watch / Show as. Labels & Variables (Assemble) gets kit styling only. |
| D55 | Derived window tokens (WN Q11) | The WN §1.1 values, as already listed in SS §1.1. |
| D56 | Follow-system theme card (WN Q12) | Split Light/Dark swatch. |
| D57 | Included-file footer (WN Q13) | `to edit, open {name} in Write` (WA §7.2). |
| D58 | Edit ▸ Cut/Copy/Paste outside Write (WN Q14) | Act on the editor and switch to Write first. Cut/Copy need an editor selection; Paste is always enabled. |
| D59 | Handler-loop threshold (RC `HANDLER_LOOP_MIN`, RB `STUCK_REPEATS`) | One value, 100. `STUCK_REPEATS` is an alias. |
| D60 | Storing Phosphor (SS §5.8 rule 4) | `ThemePref` keeps its three serialized variants. Phosphor is stored as `Settings.phosphor: bool` (serde default false) next to `theme: Dark`, so an older build reads the file as Dark instead of failing to decode every setting. Code uses `ThemeChoice { Light, Dark, System, Phosphor }` through `Settings::theme_choice()` / `set_theme_choice()`; `Command::SetTheme(ThemeChoice)`. |
| D61 | Which windows block shortcuts | `modal_open()` = the unsaved prompt, the syscall dialogs, Settings, Welcome, Shortcuts, About and the Export sheet. The Reference window (soft scrim) and the tool windows (Breakpoints, Statistics, Included file, Memory range) keep every shortcut live. The app test `Harness::new()` starts with Welcome closed; `Harness::with_welcome()` opens it. |
| D62 | Editor shortcuts outside Write | Ctrl+F, Ctrl+H, Ctrl+G and Ctrl+/ (`shortcuts::EDITOR_KEYS`) pressed in Assemble or Run switch to Write and send the `EditorRequest`. In Write the editor handles them itself, as today. F1 follows D10. |
| D63 | Readability threshold | `MIN_CONTRAST` stays 2.2 for every painted text run (SS §12); disabled text and dimmed regions are exempt. The 4.5 : 1 rule is enforced on the tokens (theme tests) and through the DS placement rules, which the audit checks by token identity. |
| D64 | Crate layout | mips-gui becomes the library `mips_gui` plus the binary `mips-sim` (§0 rule 10). |
| D65 | `snapshot_gen` | Changes only when observable state changes: instruction count, history length, memory generation, a debugger edit, load or reset, or the breakpoint book. While live, it changes at most `SNAPSHOT_HZ` times per second. It never changes on a plain repaint. |
| D66 | Breakpoint-stop focus | `MipsApp::after_stop` (C21, SHELL) focuses the Run code view on a breakpoint stop only while the Run stage is shown. Elsewhere the SS §5.7 notices apply: never a yank from Write to Run, never TextSegment. |

### 1.1 Spec errata (this plan overrides the specs here)

* **SS §4.3 tab bar.** `tab_bar.fill_tab_bar = false` and `tab.minimum_width = None`. With `true`, egui_dock 0.21.1
  makes every tab `available_width / tabs.len()` wide (leaf.rs:291, :1107), so no accessory ever fits. Tabs are sized
  to their text, as on the boards.
* **SS §4.3 accessory slot.** Drawn per leaf from inside `TabViewer::ui`: egui_dock calls `on_tab_button` for the bar
  before the body (leaf.rs:587 before :1399), and the leaf clip covers the bar. `Chrome.accessory_hidden` and
  `bottom_inset` are set per tab just before `Panels::tab_ui` and reset after it (C8). The DockArea id is
  `("wb-dock", stage, compact)`.
* **SS §5.1 `StageLayout`.** No struct-level `#[serde(default)]`, because `DockState` has no stage-independent
  default. `user_sized`, `hidden_groups` and the new `hidden_tabs` have field-level defaults. A stage whose `dock` fails
  to decode gets its default (SS §5.8 rule 1). `Workbench` also has `show` and `set_input_waiting` (C6); `overlays` is
  folded into `show`.
* **SS §5.6.** `Command::ToggleTab(tab)` hides a tab through `StageLayout.hidden_tabs`, which normalisation rule 5
  respects. Focus, Go to panel and Reset layout clear it.
* **SS §2.1.** `fonts::installed` reads the live font definitions; `install` runs only before the first pass.
* **SS §1.4 / §5.8 rule 4.** Phosphor is stored per D60.
* **SS §12.** `write_and_assemble_lines` is written by SHELL-HEADER against `write_stage` / `assemble_stage`;
  SHELL-STATUS only tests the dispatch. `MIN_CONTRAST` per D63.
* **RC §2.1.** `snapshot_gen` per D65.
* **RC RUNCORE-06, RB C-RUNINFO.** The event is `MachineEvent::DivByZero { pc }` (D49).
* **WA §3.3 module name.** The editor's code area is `panels/editor/code_area.rs`. The name `code_view.rs` would clash
  with the Run `panels/code_view.rs`.
* **WA §5.3.6, §5.4.1 failure sub-lines and WA §6.1 unload rule.** Per D18.
* **WA Q12, WA Q16, RC Q4, WN Q9.** Per D25, D28, D31 and D53.

---

## 2. How the specs were reconciled

* **Call stack**: one core type `mips_core::CallFrame` (RB §11.1 shape, with `kind`). RC's `Frame { callee, sp }` =
  `entry`, `sp_at_call`. Exception frames exist (`FrameKind::Exception`); call-only consumers filter on `kind`.
* **RunInfo vs RunView**: `panels::RunInfo` keeps its four fields. Everything new (RB C-RUNINFO, RC `RunView`) lives on
  `run_state::RunView`, reachable as `cx.run_view`. RB's `run.live` → `cx.run_view.live`, `run.snapshot_gen` →
  `cx.run_view.snapshot_gen`, `run.goal` → `cx.run_view.goal`, `run.last_exception` → `cx.run_view.last_exception`,
  `run.sleep_left` → `cx.run_view.sleep_left`.
* **Tab titles and tab-bar items**: SS `TabBadge`/`BadgeMark` via `badge()` replace RB `tab_status()` and the WA dynamic
  titles. SS `tab_bar_accessory()` replaces RB `tab_bar_trailing()` and RC's right-end link slot.
* **Tones**: `wb::Tone` (text colours) and `wb::Role` (tinted strips) replace WA `Tone`, RB `Tone`/`ChipTone` and the RC
  banner tones. Chips use `wb::chip::ChipKind`.
* **Action names**: WA `SetStage` → `SwitchStage`. WA `ShowExportMenu` → panels emit `OpenExportSheet(None)`; the
  header opens `menus::export_menu` itself. WA `OpenReferenceWindow(RefTarget)` → `OpenReferenceWindow(Option<RefTarget>)`.
* **Header/status models**: WA's `write_stage`/`assemble_stage` return `header::StageHeader` and
  `status_bar::StatusLine` (SS shape). The header renders them; `status_bar::line_for` dispatches per stage. Their input
  `StageInputs` carries precomputed document values (C13), so header and status tests never depend on `Document`.
* **One kit**: window chrome (WN §1.4) is `wb::window`, the menu kit (WN §3) is `wb::menu`, icons are `wb::icons`
  (no `ui/` directory), and the shared field-box widget (WA §1.3 `bit_fields`) is `wb::bitfields`.
* **Hit counts** live in `BreakpointBook.hits` (WN §9). `RunView.hit_steps` keeps only the history-bar ticks (RC §5).
* **Persistence**: SS §5.8 keys `mips.wb.{write,assemble,run,run_compact,meta}`; WN's
  `Session.disabled_breakpoints` / `BreakpointStore.disabled` with serde defaults; Phosphor per D60. No other new keys.
* **Crate**: library + binary with public modules (D64, §0 rule 10).
* **`app.rs`** is split by SCAFFOLD into `app/{mod,run,assemble,files,breakpoints,export,windows}.rs` and the tests into
  `app/tests/{mod,shell,layout,run,assemble,files,breakpoints,windows}.rs` (SYSTEM-00 + RUN-00 + WINDOWS-03), so that
  each later package owns one shell file. The methods that cross those files are the hooks of C21.
* **Window plumbing**: every window's `show` takes `&mut dialogs::WindowCtx` (§3 C15) and returns its own event type.
  CONTRACTS writes all event handling in `app/windows.rs`, so window packages never edit it.
* **theme_audit** moves to `src/theme_audit/` (SCAFFOLD). `mod.rs` belongs to TOKENS (wave 2) and POLISH-KIT
  (wave 10); each other POLISH package owns one child file.

---

## 3. Contracts (declared by CONTRACTS in wave 1, frozen afterwards)

Signatures are exact. CONTRACTS declares every item below with a body. A body marked *stub → OWNER* is transitional,
and that owner replaces it in the wave the ownership table (end of §3) gives. Everything else CONTRACTS implements
fully. All items are `pub` in `pub mod`s (§0 rule 10). C17 (mips-core) is declared by SCAFFOLD.

### 3.0 Files created by SCAFFOLD (wave 0)

SCAFFOLD creates every file below (and its `pub mod` line), so no later package ever edits a parent file to register
a module. "moved" files carry today's code; every other file starts as an empty module with a `//!` line. `(test)`
marks `#[cfg(test)]` modules.

| Directory | Files |
|---|---|
| `crates/mips-gui/src/` | `lib.rs`, `header.rs`, `write_stage.rs`, `assemble_stage.rs`, `notify.rs`, `toasts.rs`, `run_state.rs`, `run_controls.rs`, `history_bar.rs`, `build_report.rs`, `text_diff.rs`, `quickfix.rs`, `lints.rs`, `live_check.rs`, `clock.rs`, `fonts.rs`, `export_sheet.rs`, `reference_window.rs` |
| `crates/mips-gui/src/app/` | `mod.rs` (moved), `run.rs` (moved), `assemble.rs` (moved), `files.rs` (moved), `breakpoints.rs` (moved), `export.rs` (moved), `windows.rs` (moved) |
| `crates/mips-gui/src/app/tests/` | `mod.rs` (test, moved), `shell.rs` (test, moved), `layout.rs` (test, moved), `run.rs` (test, moved), `assemble.rs` (test, moved), `files.rs` (test, moved), `breakpoints.rs` (test, moved), `windows.rs` (test, moved) |
| `crates/mips-gui/src/dialogs/` | `mod.rs` (moved), `syscall.rs` (moved), `unsaved.rs` (moved), `welcome.rs` (moved), `help.rs` (moved) |
| `crates/mips-gui/src/include_viewer/` | `mod.rs` (moved), `body.rs` |
| `crates/mips-gui/src/theme_audit/` | `mod.rs` (test, moved), `write_assemble.rs` (test), `run.rs` (test), `windows.rs` (test) |
| `crates/mips-gui/src/wb/` | `mod.rs`, `banner.rs`, `bitfields.rs`, `button.rs`, `canvas.rs`, `chip.rs`, `focus.rs`, `icons.rs`, `input.rs`, `menu.rs`, `metrics.rs`, `space.rs`, `table.rs`, `tabs.rs`, `text.rs`, `tooltip.rs`, `window.rs` |
| `crates/mips-gui/src/workbench/` | `mod.rs`, `layout.rs`, `viewer.rs` (moved Viewer), `drawer.rs` |
| `crates/mips-gui/src/panels/` | `log.rs` (moved), `live.rs`, `outline.rs`, `problems.rs`, `example_list.rs`, `report.rs`, `layout_map.rs`, `encoding.rs`, `code_view.rs`, `machine.rs`, `devices.rs`, `stack.rs`, `variables.rs` |
| `crates/mips-gui/src/panels/testing/` | `mod.rs` (test), `paint.rs` (test, moved), `regs.rs` (test, moved), `editor.rs` (test, moved), `reference.rs` (test, moved), `audit.rs` (test), `scenarios.rs` (test) |
| `crates/mips-gui/src/panels/editor/` | `code_area.rs`, `gutter.rs`, `ruler.rs`, `start.rs`, `popover.rs`, `chrome.rs`, `edits.rs`, `hover.rs`, `messages_popover.rs` |
| `crates/mips-gui/src/panels/code_view/` | `hints.rs`, `story.rs`, `lines.rs`, `paint.rs`, `tests.rs` (test), `ui_tests.rs` (test) |
| `crates/mips-gui/src/panels/machine/` | `model.rs` |
| `crates/mips-gui/src/panels/outline/` | `model.rs` |
| `crates/mips-gui/src/panels/stack/` | `frames.rs`, `rows.rs` |
| `crates/mips-gui/src/panels/registers/` | `gpr.rs`, `fpu.rs`, `cp0.rs`, `cp0_notes.rs`, `popover.rs`, `fault.rs`, `explain.rs` |
| `crates/mips-gui/src/panels/memory/` | `table.rs`, `edit.rs`, `binary.rs` |
| `crates/mips-gui/src/panels/text_segment/` | `data_model.rs`, `failure.rs` |
| `crates/mips-gui/src/panels/symbols/` | `refs.rs` |
| `crates/mips-gui/src/panels/console/` | `output.rs` |
| `crates/mips-gui/src/panels/reference/` | `dock.rs` |
| `crates/mips-core/src/machine/` | `call_stack.rs`, `preview.rs` |

Removed by SCAFFOLD: `app.rs`, `dialogs.rs`, `include_viewer.rs`, `panels/text_segment/theme_audit.rs` (all moved).
The old harness files (`panels/{text_segment,registers}/test_support.rs`, `panels/editor/test_harness.rs`,
`panels/reference/test_support.rs`) stay as one-line re-exports of `panels::testing`.

### C1 `theme.rs` — tokens (SS §1.1–1.3; values for all three themes in SS §1.1, WA §1.1 derived table)

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeId { Light, Dark, Phosphor }
impl ThemeId {
    pub fn palette(self) -> &'static Palette;
    pub fn from_visuals(v: &egui::Visuals) -> ThemeId; // !dark_mode → Light; panel_fill == PHOSPHOR.panel → Phosphor; else Dark
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipeStage { If, Id, Ex, Mem, Wb, Stall, Flushed }
#[derive(Clone, Copy, Debug)]
pub struct Syn { pub ins: Color32, pub pseudo: Color32, pub dir: Color32, pub reg: Color32, pub num: Color32,
                 pub string: Color32, pub com: Color32, pub lab: Color32, pub mac: Color32 }
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub id: ThemeId,
    // surfaces
    pub canvas: Color32, pub grid: Color32, pub panel: Color32, pub raised: Color32, pub field: Color32, pub input_bg: Color32,
    // text
    pub ink: Color32, pub body: Color32, pub muted: Color32, pub faint: Color32, pub disabled: Color32,
    // accent and highlight
    pub accent: Color32, pub on_accent: Color32, pub label: Color32, pub hi_bg: Color32, pub hi_ink: Color32,
    // lines
    pub border: Color32, pub dashed: Color32, pub cell_border: Color32, pub disabled_border: Color32,
    pub frame: Stroke, pub rule: Stroke, pub header_rule: Stroke, pub control_border: Stroke,
    // roles
    pub error: Color32, pub error_bg: Color32, pub error_ink: Color32, pub on_error: Color32,
    pub ok: Color32, pub ok_bg: Color32, pub ok_ink: Color32,
    pub warn: Color32, pub warn_bg: Color32, pub warn_ink: Color32,
    pub info_bg: Color32, pub info_line: Color32, pub info_ink: Color32,
    // status bar
    pub status_bg: Color32, pub status_fg: Color32, pub status_ok: Color32, pub status_warn: Color32,
    pub status_error: Color32, pub status_info: Color32,
    // breakpoints and focus
    pub bp: Color32, pub bp_off: Color32, pub bp_ghost: Color32, pub focus: Color32, pub focus_dashed: bool,
    // buttons and tabs
    pub primary_bg: Color32, pub primary_fg: Color32, pub on_primary_muted: Color32, pub pause_bg: Color32, pub pause_fg: Color32,
    pub tab_on_bg: Color32, pub tab_on_fg: Color32, pub tab_bar: Color32,
    pub btn_bg: Color32, pub btn_hover: Color32, pub btn_border: Color32, pub btn_border_w: f32, pub key: Color32, pub key_off: Color32,
    // code-line states
    pub cur_bg: Color32, pub cur_bar: Color32, pub cur_ink: Option<Color32>, pub run_bg: Color32, pub run_bar: Color32,
    pub bad_bg: Color32, pub warn_line_bg: Color32, pub token_hover_bg: Color32, pub expansion_bg: Color32,
    // changed values
    pub chg_stroke: Stroke, pub chg_bg: Color32, pub chg_name: Color32, pub chg_value: Color32,
    // datapath
    pub cpu_border: Color32, pub cpu_bg: Color32, pub cpu_fg: Color32, pub mem_border: Color32, pub mem_bg: Color32,
    pub mem_fg: Color32, pub off_border: Color32, pub off_fg: Color32,
    // device screen
    pub screen: Color32, pub screen_fg: Color32,
    // geometry and depth
    pub radius: u8, pub btn_radius: u8,
    pub shadow: egui::Shadow, pub shadow_menu: egui::Shadow, pub shadow_pop: egui::Shadow, pub shadow_context: egui::Shadow,
    pub scrim_soft: Color32, pub scrim: Color32, pub scrim_strong: Color32, pub on_scrim: Color32,
    // syntax and data colours
    pub syn: Syn, pub syn_strong_weight: u16, // 600 Light/Dark, 700 Phosphor (instructions and labels)
    pub stage: [(Color32, Color32); 7],         // index = PipeStage as usize, (bg, fg)
    pub fields: [Color32; 8],
    // legacy aliases: identical values, kept so untouched code restyles for free; new code uses the canonical names
    pub current_line_bg: Color32 /* = cur_bg */, pub pc_marker: Color32 /* = cur_bar */,
    pub changed: Color32 /* = hi_ink */, pub changed_bg: Color32 /* = hi_bg */, pub breakpoint: Color32 /* = bp */,
    pub warning: Color32 /* = warn */, pub success: Color32 /* = ok */, pub info: Color32 /* = accent */,
    pub syn_instruction: Color32, pub syn_pseudo: Color32, pub syn_directive: Color32, pub syn_register: Color32,
    pub syn_number: Color32, pub syn_string: Color32, pub syn_comment: Color32, pub syn_label: Color32, pub syn_macro: Color32,
}
impl Palette { pub fn stage(&self, s: PipeStage) -> (Color32, Color32); pub fn is_phosphor(&self) -> bool; }
pub const LIGHT: Palette; pub const DARK: Palette; pub const PHOSPHOR: Palette;
pub type Tokens = Palette;
pub fn palette(ui: &Ui) -> Palette;        // ThemeId::from_visuals(ui.visuals()).palette()
pub fn palette_ctx(ctx: &Context) -> Palette;
pub fn tokens(ui: &Ui) -> Palette;         // = palette
```
Name map for the other specs: `status_err` → `status_error`; `breakpoint`/`breakpoint_off` → `bp`/`bp_off`;
`syn.str` → `syn.string`; `syn_w` → `syn_strong_weight`; `chg_border` → `chg_stroke`; `stage.IF` →
`stage(PipeStage::If)`; `frame (width, colour)` → `frame: Stroke`; tab underline width = `wb::metrics::TAB_BAR_W` (3).

### C2 `appearance.rs` (SS §1.4)
```rust
pub fn visuals(id: ThemeId) -> egui::Visuals;
pub fn theme_id(choice: ThemeChoice, ctx: &egui::Context) -> ThemeId;   // System follows ctx.system_theme()
pub fn apply(/* existing signature kept */);   // Light visuals → light style; Dark or Phosphor → dark style;
                                                // Phosphor maps Body/Button/Small/Heading to Monospace
```

### C3 `fonts.rs` + `build.rs` (SS §2.1)
```rust
pub const SANS_500: &str = "sans-500"; pub const SANS_600: &str = "sans-600"; pub const SANS_700: &str = "sans-700";
pub const MONO_500: &str = "mono-500"; pub const MONO_600: &str = "mono-600";
pub const PLEX_BUNDLED: bool = cfg!(mips_plex_fonts);
pub fn install(ctx: &egui::Context);       // ctx.set_fonts with the named families (Plex, or fallback copies of egui's fonts)
pub fn installed(ctx: &egui::Context) -> bool; // true only when the LIVE font definitions bind every named family
```
* `install` runs only before the first pass (`MipsApp::new`, harness setup), never mid-pass. `Context::set_fonts`
  takes effect at the next pass (egui context.rs:2104), and laying out a `FontFamily::Name` before then panics
  ("is not bound to any fonts", epaint fonts.rs:1025). That is why `installed` reads
  `ctx.fonts(|f| f.definitions().families…)` and never a marker.
* `build.rs` emits `cargo::rustc-check-cfg=cfg(mips_plex_fonts)` and `cargo::rerun-if-changed=assets/fonts`. It sets
  `cargo::rustc-cfg=mips_plex_fonts` only when all seven TTFs exist.
* Without Plex, the fallback copies make weights 500, 600 and 700 look identical, so bold syntax and headers lose their
  weight until the TTFs are added. This is accepted.
* Every test harness that renders UI calls `fonts::install` (via `panels::testing`, C19).

### C4 `clock.rs` (D2)
```rust
pub fn hh_mm(t: SystemTime) -> Option<String>;                    // "10:42" local; None if the offset is unknown
pub fn hh_mm_ss(t: SystemTime) -> Option<String>;                 // "10:42:07"
pub fn local_hms(t: SystemTime) -> Option<(u8, u8, u8)>;
pub fn day_label(t: SystemTime, now: SystemTime) -> Option<String>; // "today 10:41" | "yesterday" | "Mar 3"
pub fn ago(t: SystemTime, now: SystemTime) -> String;              // "just now" | "2 min ago" | "3 h ago" | "2 days ago"
```

### C5 `wb` — the design-system kit (SS §2–3, WN §1.4, WN §3, WA §1.3, RB §1.3, RC §1)

```rust
// wb/mod.rs
pub mod banner; pub mod bitfields; pub mod button; pub mod canvas; pub mod chip; pub mod focus; pub mod icons;
pub mod input; pub mod menu; pub mod metrics; pub mod space; pub mod table; pub mod tabs; pub mod text;
pub mod tooltip; pub mod window;
pub use icons::Icon; pub use metrics::{metrics, Metrics}; pub use text::TypeRole;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tone { Normal, Body, Muted, Faint, Disabled, Accent, Label, Ok, Warn, Error, Hi }
impl Tone { pub fn color(self, p: &Palette) -> Color32; }  // Normal = ink, Hi = hi_ink, Ok/Warn/Error = ok/warn/error
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Role { Info, Hi, Warn, Error, Ok, Neutral }         // tinted strips; table in SS §3.7
pub struct RoleColors { pub bg: Color32, pub line: Color32, pub ink: Color32 }
impl Role { pub fn colors(self, p: &Palette) -> RoleColors; }
pub fn panel_frame(p: &Palette) -> egui::Frame;                       // panel fill, frame stroke, radius
pub fn popover_frame(p: &Palette, stroke: Color32) -> egui::Frame;    // panel fill, 2 px stroke, shadow_pop
pub fn card<R>(ui: &mut Ui, accent: Option<Color32>, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<R>; // 1 px border + 4 px left accent
pub fn section(ui: &mut Ui, text: &str) -> Response;                  // Section role, caps, +0.1 em
pub fn eyebrow(ui: &mut Ui, text: &str, tone: Tone) -> Response;      // Eyebrow role, caps, +0.08 em

// wb/text.rs — sans size = mock px / 12.5 × Settings.font_size; mono size = mock px / 13 × Settings.code_font_size
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TypeRole {
    Logo, Heading, StageTab, Button, Key, Section, Body, Caption, Code, Values, Status,          // SS §2.2
    MenuGroup, MenuItem, MenuSubItem, MenuKey, DockTab,
    WindowTitle, ToolTitle, DialogTitle, H1, H2, BodyLarge, Mono, MonoSmall,                    // WN §1.2
    Eyebrow, Body13, Micro, CodeSmall, Stat, Title, StartTitle, ReportTitle, MnemonicXL, BasicL, HexXL, // WA §1.2
    SectionSmall, CodeHint, Display, Grid, ValuesSmall, Console, Input, CardTitle, Ui, SmallButton,      // RC §1, RB §1.2
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weight { Regular, Medium, SemiBold, Bold }
#[derive(Clone, Copy, Debug)]
pub struct RoleSpec { pub mono: bool, pub weight: Weight, pub mock_px: f32, pub line_height: Option<f32>, pub tracking_em: f32, pub caps: bool }
pub fn spec(role: TypeRole) -> RoleSpec;
pub fn font(ui: &Ui, role: TypeRole) -> FontId;
pub fn font_ctx(ctx: &Context, role: TypeRole) -> FontId;
pub fn family(ctx: &Context, mono: bool, weight: Weight) -> FontFamily; // named family only if fonts::installed
pub fn rich(ui: &Ui, role: TypeRole, text: impl Into<String>) -> RichText;
pub fn job(ui: &Ui, role: TypeRole, text: &str, color: Color32) -> LayoutJob;   // tracking, line height, caps
pub fn append(job: &mut LayoutJob, ui: &Ui, role: TypeRole, text: &str, color: Color32);
pub fn row_height(ui: &Ui, role: TypeRole) -> f32;
pub fn glyph_or<'a>(ctx: &Context, ch: char, ascii: &'a str) -> Cow<'a, str>;
pub fn missing_glyphs(ctx: &Context, family: &FontFamily, text: &str) -> Vec<char>;
pub fn label_with_glyphs(ui: &mut Ui, role: TypeRole, text: &str, color: Color32) -> Response;
// lays `text` out with a placeholder for every char icons::glyph_icon knows and paints those glyphs as icons
// ("Run ▸ (F5)", "⋯ 16,380 words…", "✔ program finished", "⚠ …"); the one way to put glyphs inside running text
// ReportTitle = WA "CardTitle" (Sans 700 15); CardTitle = RB (Sans 700 13); Ui = RB Role::Ui (Sans 12);
// SmallButton = RB Role::Button (Sans 11.5). Phosphor: every sans role uses the mono family of the same weight.

// wb/icons.rs — vector painters (SS §3.2, WN §1.3)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon { CaretDown, CaretUp, CaretRight, CaretLeft, ChevronLeft, ChevronRight, Back, Play, Pause, Stop,
    Dot, Ring, HalfDot, QuarterDot, Triangle, TriangleDown, Cross, Check, CheckRound, Box, BoxChecked, Bolt,
    StepOver, StepOut, Refresh, Undo, Redo, Expand, ArrowRight, ArrowLeft, ArrowUp, ArrowDown, Return, Gear,
    Info, Warn, Question, Hourglass, Pencil, Diamond, DiamondOutline, Square, Function, Search, Ellipsis }
pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32);
pub fn disc(painter: &Painter, center: Pos2, radius: f32, bg: Color32, icon: Icon, fg: Color32);
pub fn inline(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> Response;
pub fn icon_label(ui: &mut Ui, icon: Icon, text: &str, role: TypeRole, color: Color32) -> Response;
pub fn glyph_icon(ch: char) -> Option<Icon>;   // ▾ ▸ ◂ ● ○ ◐ ◔ ▲ ▼ ✕ ✖ ✓ ✔ ◀ ▶ ❚ ⤢ → ← ↑ ↓ ⮩ ↺ ↻ ↶ ↷ ⚙ ⚠ ⏳ ✎ ◆ ◇ ■ ƒ ⌕ ⋯ ★

// wb/button.rs (SS §3.3, WN §1.4)
pub enum ButtonKind { Normal, Primary, Pause, SuccessPrimary, DangerPrimary, Accent, Secondary, Emphasis, DangerOutline, Link, IconOnly }
pub enum ButtonSize { Header, Footer, Small, Mini }            // 36 / 32 / 26 / 22 × s
pub enum DisabledTip<'a> { Plain(&'a str), Dark { title: &'a str, note: &'a str } }
pub struct WbButton<'a> { pub label: &'a str, pub icon: Option<Icon>, pub key: Option<&'a str>, pub kind: ButtonKind,
    pub size: ButtonSize, pub enabled: bool, pub tooltip: Option<&'a str>, pub disabled_tip: Option<DisabledTip<'a>>,
    pub min_width: Option<f32> }
impl<'a> WbButton<'a> {
    pub fn new(label: &'a str) -> Self;
    pub fn icon(self, i: Icon) -> Self; pub fn key(self, k: &'a str) -> Self; pub fn kind(self, k: ButtonKind) -> Self;
    pub fn size(self, s: ButtonSize) -> Self; pub fn enabled(self, e: bool) -> Self; pub fn tooltip(self, t: &'a str) -> Self;
    pub fn disabled_tip(self, t: DisabledTip<'a>) -> Self; pub fn min_width(self, w: f32) -> Self;
    pub fn measure(&self, ui: &Ui) -> f32;
    pub fn show(self, ui: &mut Ui) -> Response;   // focusable, focus ring, disabled still hoverable
}
pub fn checkbox16(ui: &mut Ui, value: &mut bool, label: &str) -> Response;
pub fn radio14(ui: &mut Ui, selected: bool, label: &str) -> Response;
pub fn key_chip(ui: &mut Ui, text: &str) -> Response;
pub fn link(ui: &mut Ui, text: &str) -> Response;
pub fn small_button(ui: &mut Ui, text: &str, enabled: bool) -> Response;

// wb/tabs.rs (SS §3.4)
pub fn stage_tabs(ui: &mut Ui, active: Stage, greyed: [bool; 3], tips: [&str; 3]) -> Option<Stage>;
pub enum SegStyle { Ink, Primary, Chip }
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, Option<&str>)], style: SegStyle) -> Response;
// third tuple field: Some(reason) = disabled segment with that tooltip

// wb/chip.rs (SS §3.6, RB §1.3)
pub enum ChipKind { Neutral, Ok, Bad, Warn, Selected, Dropdown, Link, On, Off, Alert, Outline }
pub fn chip(ui: &mut Ui, text: &str, kind: ChipKind) -> Response;
pub fn toggle_chip(ui: &mut Ui, on: &mut bool, text: &str) -> Response;
pub fn dropdown_chip<R>(ui: &mut Ui, id_salt: impl std::hash::Hash, text: &str, add: impl FnOnce(&mut Ui) -> R) -> (Response, Option<R>);

// wb/banner.rs (SS §3.7, WA §3.3.4, RB §1.3)
pub fn banner(ui: &mut Ui, role: Role, title: &str, text: &str, actions: &[&str]) -> Option<usize>; // 2 px bottom rule
pub fn notice(ui: &mut Ui, role: Role, title: Option<&str>, text: &str) -> Response;                // 4 px left bar, wraps
pub fn notice_strip(ui: &mut Ui, role: Role, icon: Option<Icon>, text: &str, actions: &[&str]) -> Option<usize>; // 18 px icon square
pub fn notice_tail(ui: &mut Ui, role: Role, text: &str, tail: &str) -> Response;                     // "Pause the program…  F6 pauses"

// wb/menu.rs (SS §3.13, WN §3)
pub fn menu_frame(p: &Palette) -> egui::Frame; pub fn context_frame(p: &Palette) -> egui::Frame;
pub struct MenuItem<'a> { pub label: &'a str, pub key: Option<&'a str>, pub check: Option<bool>, pub enabled: bool,
    pub sub: bool, pub submenu: bool, pub rule_above: bool, pub hot: bool, pub tooltip: Option<&'a str>,
    pub disabled_tooltip: Option<&'a str> }
impl<'a> MenuItem<'a> { pub fn new(label: &'a str) -> Self; /* builder setters named after the fields */ }
pub fn item(ui: &mut Ui, item: MenuItem<'_>) -> Response;
pub fn title(ui: &mut Ui, text: &str);        // mono faint header line + bottom rule
pub fn group_title(ui: &mut Ui, text: &str);  // MenuGroup role, label colour
pub fn rule(ui: &mut Ui);
pub fn context_menu(response: &Response, min_width: f32, add: impl FnOnce(&mut Ui));

// wb/table.rs (SS §3.8)
pub enum RowState { Normal, Hot, Selected, Current, Running, Warning, Error, Expansion }
pub fn row_bg(painter: &Painter, rect: Rect, state: RowState, p: &Palette);   // fills + 4 px bars per SS §1.1
pub fn dashed_rule(painter: &Painter, y: f32, x: egui::Rangef, color: Color32);
pub fn dashed_rect(painter: &Painter, rect: Rect, stroke: Stroke);
pub fn header_cell(ui: &mut Ui, text: &str) -> Response;

// wb/input.rs (SS §3.9, RB §1.3)
pub enum FieldState { Normal, Focus, Error, Warn, Waiting, Disabled }
pub struct Field<'a> { pub text: &'a mut String, pub id_salt: egui::Id, pub width: Option<f32>, pub hint: &'a str,
    pub state: FieldState, pub role: TypeRole }
pub fn text_field(ui: &mut Ui, field: Field<'_>) -> Response;  // Normal shows Focus styling while focused

// wb/focus.rs (SS §3.10)
pub fn track(ctx: &Context); pub fn keyboard_nav(ctx: &Context) -> bool;
pub fn ring(ui: &Ui, response: &Response); pub fn ring_rect(painter: &Painter, rect: Rect, p: &Palette);

// wb/tooltip.rs (SS §3.11)
pub fn dark(response: &Response, title: &str, note: &str);

// wb/metrics.rs, wb/space.rs, wb/canvas.rs (SS §2.3, §3.1, §4.2)
pub struct Metrics { pub s: f32, pub header_h: f32, pub button_h: f32, pub footer_button_h: f32, pub small_button_h: f32,
    pub tab_bar_h: f32, pub history_h: f32, pub status_h: f32, pub drawer_h: f32, pub code_row_h: f32,
    pub menu_row_h: f32, pub menu_sub_row_h: f32 }
pub fn chrome_scale(font_size: f32) -> f32;   // clamp(font_size / 14, 0.85, 1.6)
pub fn metrics(ui: &Ui) -> Metrics; pub fn metrics_ctx(ctx: &Context) -> Metrics;
pub fn text_w(ui: &Ui, px: f32, mono: bool) -> f32; // board px of a text-holding width → points:
                                                    // px × font_size / 12.5 (sans) or px × code_font_size / 13 (mono)
pub const TAB_BAR_W: f32 = 3.0;
pub const S2: f32 = 2.0; /* … */ pub const S24: f32 = 24.0;   // wb::space
pub fn grid(painter: &Painter, rect: Rect, p: &Palette); pub fn scanlines(ctx: &Context, rect: Rect); // wb::canvas

// wb/window.rs — window chrome (WN §1.4)
pub enum Scrim { Soft, Normal, Strong }
pub enum CloseReason { None, Esc, Backdrop, CloseButton }
pub struct ModalSpec<'a> { pub id: egui::Id, pub title: &'a str, pub subtitle: Option<&'a str>, pub size: Vec2,
    pub scrim: Scrim, pub caption_above: Option<&'a str>, pub close_on_backdrop: bool, pub title_h: f32 }
pub fn modal<R>(ctx: &Context, spec: ModalSpec<'_>, title_extras: impl FnOnce(&mut Ui), body: impl FnOnce(&mut Ui) -> R) -> (Option<R>, CloseReason);
pub enum ToolAnchor { Center, At(Pos2), BelowRightOf(Rect, Vec2) }
pub struct ToolSpec<'a> { pub id: egui::Id, pub title: &'a str, pub subtitle: Option<&'a str>, pub width: f32,
    pub anchor: ToolAnchor, pub resizable: bool, pub title_h: f32 }
pub fn tool_window<R>(ctx: &Context, open: &mut bool, spec: ToolSpec<'_>, title_extras: impl FnOnce(&mut Ui), body: impl FnOnce(&mut Ui) -> R) -> Option<R>;
pub fn section_title(ui: &mut Ui, text: &str, tone: Tone);
pub fn footer(ui: &mut Ui, add: impl FnOnce(&mut Ui));
pub fn clamp_window(ctx: &Context, size: Vec2) -> Vec2;

// wb/bitfields.rs (WA §5.4.4, RC §7.4)
pub enum FieldTone { Plain, Op, Hot, Dest, Bad }
pub struct FieldBox<'a> { pub bits: &'a str, pub name: &'a str, pub value: &'a str, pub width_bits: u8, pub tone: FieldTone, pub tooltip: Option<&'a str> }
pub struct BitFieldsStyle { pub show_bits: bool, pub show_ranges: bool, pub compact: bool }
pub fn bit_fields(ui: &mut Ui, boxes: &[FieldBox<'_>], style: BitFieldsStyle) -> Vec<Response>;
```

### C6 `workbench/` — stage model (SS §5)
```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Stage { Write, Assemble, Run }
impl Stage { pub const ALL: [Stage; 3]; pub fn number(self) -> u8; pub fn label(self) -> &'static str; }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DockGroup { WriteMain, WriteSide, AssembleMain, AssembleSide, RunMain, RunConsole, RunTop, RunBottom }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutMode { Wide, Medium, Compact }   // ≥ 1360, ≥ 1100, < 1100 points of content width
impl LayoutMode { pub fn of(content_width: f32) -> LayoutMode; pub fn gutter(self) -> f32; pub fn gap(self) -> f32; }
#[derive(Clone, Serialize, Deserialize)]           // no struct-level serde(default): DockState has no stage-free default
pub struct StageLayout { pub dock: DockState<Tab>,  // required; a stage whose dock fails to decode gets its default (SS §5.8)
    #[serde(default)] pub user_sized: bool,
    #[serde(default)] pub hidden_groups: Vec<DockGroup>,
    #[serde(default)] pub hidden_tabs: Vec<Tab> }    // ToggleTab-hidden tabs; normalisation never re-adds them
#[derive(Clone)]
pub struct WorkbenchSnapshot { pub write: StageLayout, pub assemble: StageLayout, pub run: StageLayout, pub run_compact: StageLayout }
pub struct Workbench { pub stage: Stage, pub write: StageLayout, pub assemble: StageLayout, pub run: StageLayout,
    pub run_compact: StageLayout, pub mode: LayoutMode, pub drawer_open: bool, pub drawer_tab: Tab, pub migrated_notice: bool }
impl Workbench {
    pub fn new() -> Self;                                  // default layouts of SS §5.3, stage = Write
    pub fn dock(&self) -> &DockState<Tab>; pub fn dock_mut(&mut self) -> &mut DockState<Tab>;
    pub fn layout_for(&mut self, stage: Stage) -> &mut StageLayout;
    pub fn switch(&mut self, stage: Stage);
    pub fn focus(&mut self, tab: Tab);                     // stage-aware with aliases (SS §5.7); clears tab from hidden_tabs
    pub fn is_open(&self, tab: Tab) -> bool; pub fn is_active(&self, tab: Tab) -> bool;
    pub fn toggle_tab(&mut self, tab: Tab);                // hide: remove + push to hidden_tabs; show: re-add in its home group
    pub fn toggle_group(&mut self, g: DockGroup);
    pub fn view_toggles(&self) -> Vec<(DockGroup, &'static str, bool)>;  // Console / Machine dock / Registers dock
    pub fn reset(&mut self, stage: Option<Stage>);         // also clears hidden_groups, hidden_tabs, user_sized
    pub fn snapshot(&self) -> WorkbenchSnapshot; pub fn restore(&mut self, s: WorkbenchSnapshot);
    pub fn pop_out(&mut self, tab: Tab, body: Rect);
    pub fn prepare(&mut self, body: Rect, mode: LayoutMode);  // px anchoring + normalisation
    pub fn show(&mut self, ui: &mut Ui, panels: &mut Panels, cx: &mut PanelCtx);
        // the ONE call the shell makes for the body: canvas grid, DockArea (id ("wb-dock", stage, compact), SS §4.3 flags,
        // dock_style with fill_tab_bar = false), leaf frames, the per-tab Chrome protocol and accessories (C8), and in
        // Compact the console drawer, the More ▾ overlay, the machine-strip slot and the merged-dock caption
    pub fn set_input_waiting(&mut self, waiting: bool);    // the shell calls it every frame; Compact opens the drawer on a rising edge
    pub fn after_frame(&mut self);
}
```
* `workbench/viewer.rs`: the TabViewer, dock style, leaf frames, 3 px tab bar, badges and the accessory slot.
* `workbench/layout.rs`: default trees and px targets.
* `workbench/drawer.rs`: the Compact console drawer. It is internal to `workbench/` and drawn from `show`, so it has
  no public contract.
* `docking.rs` keeps its free functions, delegating to `Workbench`.

Owners: CONTRACTS ships a transitional single-dock Workbench (today's dock and `mips.dock` persistence, same API
semantics); WORKBENCH-BASE (wave 2) replaces it with the per-stage model and persistence; WORKBENCH (wave 7) adds
anchoring, Medium/Compact, the drawer, More ▾ and the caption.

```rust
// persist.rs (CONTRACTS wraps today's mips.dock code → WORKBENCH-BASE implements SS §5.8)
#[derive(Clone, Debug, PartialEq)] pub enum LayoutNote { StageReset(Stage), LegacyReset }
pub fn load_workbench(storage: Option<&dyn eframe::Storage>) -> (Workbench, Vec<LayoutNote>); // the shell logs the notes
pub fn save_workbench(storage: &mut dyn eframe::Storage, wb: &Workbench);
```

### C7 `panels/mod.rs` — tabs (SS §5.2)
```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Tab { Editor, TextSegment, Inspector, Registers, Memory, Console, Messages, Symbols, Reference, Pipeline,
    Bitmap, Keyboard, Outline, Problems, Examples, Report, MemoryLayout, Encoding, Code, Machine, Devices, Fpu, Cp0,
    Stack, Variables }   // append-only; serde names frozen by test tab_serde_names_are_stable
impl Tab {
    pub const ALL: [Tab; 25];
    pub fn title(self) -> &'static str;      // TextSegment → "Listing", Inspector → "Inspector", Fpu → "FPU", Cp0 → "CP0", MemoryLayout → "Memory layout"
    pub fn menu_title(self) -> &'static str;
    pub fn stage(self) -> Stage; pub fn group(self) -> DockGroup;
    pub fn is_primary(self) -> bool;         // Editor, TextSegment, Code
    pub fn is_optional(self) -> bool;        // Bitmap, Keyboard
    pub fn alias_in(self, stage: Stage) -> Option<Tab>; // Inspector⇄Encoding, Symbols⇄Variables, TextSegment⇄Code, Problems⇄Report
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabBadge { pub text: Option<String>, pub mark: Option<BadgeMark> }   // title = "{title} · {text}" + painted mark
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeMark { Error, Warn, Info, Partial, ErrorCross, WarnTriangle }
```

### C8 Panels, PanelCtx, Action, Nav (`panels/mod.rs`)
```rust
pub struct Panels {
    pub editor: editor::EditorPanel, pub text_segment: text_segment::TextSegmentPanel, pub inspector: inspector::InspectorPanel,
    pub registers: registers::RegistersPanel, pub memory: memory::MemoryPanel, pub stack: stack::StackPanel,
    pub variables: variables::VariablesPanel, pub console: console::ConsolePanel, pub messages: messages::MessagesPanel,
    pub symbols: symbols::SymbolsPanel, pub reference: reference::dock::ReferenceDock, pub pipeline: pipeline::PipelinePanel,
    pub bitmap: bitmap::BitmapPanel, pub keyboard: keyboard::KeyboardPanel, pub outline: outline::OutlinePanel,
    pub problems: problems::ProblemsPanel, pub examples: example_list::ExampleListPanel, pub report: report::ReportPanel,
    pub layout_map: layout_map::LayoutMapPanel, pub encoding: encoding::EncodingPanel, pub code_view: code_view::CodeViewPanel,
    pub machine: machine::MachinePanel, pub devices: devices::DevicesPanel,
}
impl Panels {
    pub fn new() -> Self;
    pub fn tab_ui(&mut self, tab: Tab, ui: &mut Ui, cx: &mut PanelCtx);     // one named call per tab (C18)
    pub fn badge(&self, tab: Tab, cx: &PanelCtx) -> Option<TabBadge>;
    pub fn tab_bar_accessory(&mut self, tab: Tab, ui: &mut Ui, cx: &mut PanelCtx);
    pub fn machine_strip(&mut self, ui: &mut Ui, cx: &mut PanelCtx);
}
#[derive(Clone, Debug, Default)]
pub struct Chrome { pub bottom_inset: f32, pub accessory_hidden: bool, pub state_edited: bool }
// bottom_inset and accessory_hidden are PER TAB: the Viewer sets them just before Panels::tab_ui for that tab and
// resets them right after it. state_edited is per frame: any panel may set it; the shell reads and clears it after show.
pub struct PanelCtx<'a> {
    pub machine: &'a mut Machine, pub doc: &'a mut Document, pub settings: &'a mut Settings, pub log: &'a mut MessageLog,
    pub run: &'a RunInfo, pub nav: &'a mut Nav, pub actions: &'a mut Vec<Action>,
    pub stage: Stage, pub mode: LayoutMode, pub ui: &'a UiState, pub run_view: &'a RunView,
    pub breakpoints: &'a BreakpointBook, pub chrome: &'a mut Chrome,
}
impl PanelCtx<'_> {
    pub fn act(&mut self, a: Action); pub fn can_edit_state(&self) -> bool;
    pub fn mark_state_edited(&mut self);                        // sets chrome.state_edited (drops the recorded future)
    pub fn note(&mut self, kind: NoteKind, text: impl Into<String>); // pushes Action::Note
}
// Action: existing variants unchanged, plus
    SwitchStage(Stage), RunAgain, JumpToLatest, RewindTo(u64), FocusConsoleInput, PopOut(Tab),
    ShowInPipeline(u32), ShowInStack(u32), SetBreakpointEnabled(u32, bool), OpenSettingsAt(SettingsFocus),
    Note(NoteKind, String), LocateInclude(SourceLoc), OpenExportSheet(Option<ExportKind>),
    OpenReferenceWindow(Option<RefTarget>),
// Nav: existing fields unchanged, plus
    pub listing_selection: Option<ListingSelection>, // written every frame by the Listing; read, not consumed
    pub listing_segment: Option<ListingSegment>,     // consumed by the Listing
    pub editor_insert: Option<String>,               // consumed by the editor, one undo step
    pub editor_select: Option<EditorSelect>,         // consumed by the editor: go to line and select a span
    pub problems_focus: Option<SourceLoc>,           // consumed by Problems (scroll + flash)
    pub pipeline_select: Option<u32>,                // consumed by Pipeline (newest row with this PC)
    pub stack_addr: Option<u32>,                     // consumed by Stack
    pub open_messages_popover: bool,                 // set by the shell (D25), consumed by the editor (W-CHROME)
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct ListingSelection { pub addr: u32, pub kind: ListingKind }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum ListingKind { Code, Data }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum ListingSegment { Text, Data, KText }
#[derive(Clone, Debug, PartialEq, Eq)] pub struct EditorSelect { pub loc: SourceLoc, pub column: u32, pub len: u32 }
```
**Per-tab Chrome protocol** (errata §1.1). The Viewer runs it inside `Workbench::show`:

1. In `on_tab_button`, which egui_dock calls for every tab of a leaf before that leaf's body, record the leaf's bar
   rect and the right edge of its last tab.
2. In `TabViewer::ui` for the leaf's active tab, compute the free width `[last_tab_right + 8, bar_right − 8]`.
3. Set `cx.chrome.accessory_hidden = free < 60` and `cx.chrome.bottom_inset` (the drawer bar height over the Code
   leaf in Compact, else 0).
4. When not hidden, draw `Panels::tab_bar_accessory(tab, …)` into the slot through a child Ui; the leaf clip covers
   the bar.
5. Call `Panels::tab_ui(tab, …)`, then reset both fields to their defaults.

After `show` returns, the shell reads `chrome.state_edited`, calls `on_state_edited()` (C21; it drops the recorded
future), and clears the flag.

`RunInfo` is unchanged. `panels/live.rs`: `pub struct LiveSnapshot<T> { … }` with
`fn get_or_update(&mut self, gen: u64, f: impl FnOnce() -> T) -> &T`.

```rust
// panels/log.rs (types moved unchanged by SCAFFOLD; CONTRACTS adds these, B-MESSAGES implements the rest of RB §10)
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct LogTime { pub h: u8, pub m: u8, pub s: u8 }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)] pub enum LogSource { #[default] General, Assemble, Run, File, Edit }
// LogEntry gains: pub time: Option<LogTime>, pub source: LogSource, pub label: Option<&'static str>, pub file: Option<Arc<str>>
impl MessageLog { pub fn push_from(&mut self, source: LogSource, kind: LogKind, text: impl Into<String>); }
```

### C9 `commands.rs`
```rust
pub enum Command { /* existing */ Act(Action), Exit, Export(ExportKind), ResetLayout, ToggleTab(Tab), OpenWindow(ShellWindow),
    Editor(EditorCommand), ToggleBreakpointHere, RunToCursor, SetTheme(ThemeChoice) /* was ThemePref, D60 */,
    FontSize(FontChange), ClearRecent, SetSpeed(u32), Toggle(SettingToggle), /* new */ ToggleGroup(DockGroup) }
#[derive(Clone, Debug, PartialEq)]   // no longer Copy (RefTarget)
pub enum ShellWindow { Settings(Option<SettingsPage>), About, Shortcuts, Welcome, Breakpoints, Statistics, Reference(Option<RefTarget>) }
pub enum EditorCommand { Undo, Redo, Cut, Copy, Paste, Find, Replace, GotoLine, ToggleComment }  // ALL: [_; 9]; labels "Find", "Replace" (no …)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsmState { NotAssembled, Ok { warnings: usize }, Failed { errors: usize, warnings: usize, missing_include: bool }, Stale { edits: usize } }
// UiState gains: pub stage: Stage, pub doc_empty: bool, pub edit_can_undo: bool, pub edit_can_redo: bool,
//   pub edit_has_selection: bool, pub asm: AsmState, pub history_len: usize, pub history_limit: usize, pub breakpoints: usize
// run_label(): "Run" | "Continue" | "Run again". can_run() becomes true when halted in SHELL (wave 3, D4);
// CONTRACTS keeps today's semantics.

// shortcuts.rs (CONTRACTS declares; SHELL wires, D62)
pub const EDITOR_KEYS: [(KeyboardShortcut, EditorCommand); 4];  // Ctrl+F Find, Ctrl+H Replace, Ctrl+G GotoLine, Ctrl+/ ToggleComment
// ShellKey gains StageWrite, StageAssemble, StageRun (Ctrl+1/2/3, exact modifiers; SHELL). EDITOR_KEYS are not in SHELL,
// so "every SHELL shortcut is listed once" tests are unaffected; the shell consumes them only outside Write.
```

### C10 `settings.rs`
```rust
pub enum ThemePref { Dark, Light, System }             // UNCHANGED: still three serialized variants (D60)
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeChoice { Light, Dark, System, Phosphor }   // what menus, the Settings cards and appearance use
// Settings gains #[serde(default)] pub phosphor: bool (Phosphor = theme: Dark + phosphor: true, so an older build reads Dark)
impl Settings { pub fn theme_choice(&self) -> ThemeChoice; pub fn set_theme_choice(&mut self, c: ThemeChoice); }
pub enum SettingsPage { Machine, ProgramArguments, Assembler, Editor, Display }
pub enum SettingsFocus { DelaySlots, StartAtMain, SelfModifyingCode, RandomSeed, StepBackHistory, PipelineTrace,
    FileIo, EchoInput, ProgramArguments, AllowPseudo, AutoAssemble, ShowTextAfterAssemble, ClearLogOnAssemble,
    LiveCheck, LintHints, TextSize, CodeSize, TabWidth, LineNumbers, Theme, RegNames, HighlightChanges,
    RegisterFormat, MemoryFormat, ShowWelcome, KeyQueueCap }
// mips-core MachineConfig gains key_queue_cap: Option<usize> (serde default None; CORE-A, D31); Settings.machine carries it
impl SettingsFocus { pub fn page(self) -> SettingsPage; }
// Settings gains (serde default): pub live_check: bool = true, pub lint_hints: bool = true, pub listing_show_expansions: bool = true
// settings_ui::LoadedState gains: pub last_reassemble_reason: Option<String>
```

### C11 Run model — `run_state.rs`, `run_controls.rs`, `history_bar.rs` (RC §2, §4, §5)
```rust
// run_state.rs
pub const SNAPSHOT_HZ: f64 = 4.0; pub const ANIMATE_BELOW: u32 = 60;
pub const HANDLER_LOOP_MIN: u64 = 100; pub const STUCK_REPEATS: u64 = HANDLER_LOOP_MIN;
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum GoalKind { Over, Out, RunTo }
#[derive(Clone, Debug, PartialEq)] pub enum Phase { Idle, Ready, Running { goal: Option<GoalKind>, sleeping: Option<Duration> },
    Waiting(IoRequest), Paused, Finished { code: i32, exit2: bool }, DroppedOff, Stopped(Stop) }
#[derive(Clone, Debug, PartialEq)] pub enum Stop {
    MemFault { cause: ExceptionCause, pc: u32, addr: u32, align: u32, text_store: bool }, Overflow { pc: u32 }, Trap { pc: u32 },
    Break { pc: u32, code: u32, in_div: bool }, ReservedInstruction { pc: u32 },
    BadJump { from: Option<ControlTransfer>, target: u32 }, InvalidSyscall { pc: u32, service: u32 }, Other { pc: u32, message: String } }
#[derive(Clone, Debug, PartialEq)] pub enum LastStop { Loaded, Step, StepBack, Seek, UserPause { during: Option<GoalKind> },
    Breakpoint { addr: u32, hit: u32 }, RunTo { addr: u32 }, GoalDone { kind: GoalKind, from: u32, count: u64, callee: Option<u32> } }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum BackRefusal { NothingToUndo, HistoryOff }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum IrqSource { Keyboard { key: u8 }, Display }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct HandlerInfo { pub cause: ExceptionCause, pub epc: u32, pub interrupt: Option<IrqSource> }
#[derive(Clone, Debug, Default, PartialEq)] pub struct Overlays { pub in_handler: Option<HandlerInfo>, pub handler_loop: Option<u64>,
    pub rewound: Option<(u64, u64)>, pub history_off: bool, pub history_full: bool, pub back_refused: Option<BackRefusal>,
    pub silent_div_zero: Option<u32> }
#[derive(Clone, Debug, PartialEq)] pub struct RunSituation { pub phase: Phase, pub last: LastStop, pub overlays: Overlays, pub step: u64 }
#[derive(Clone, Debug, PartialEq)] pub struct GoalInfo { pub kind: GoalKind, pub from: u32, pub from_text: String,
    pub func: Option<String>, pub start_count: u64, pub from_main: bool }
#[derive(Clone, Copy, Debug, PartialEq)] pub struct ExceptionInfo { pub cause: ExceptionCause, pub pc: u32, pub repeats: u64, pub handled: bool }
#[derive(Clone, Debug, Default)] pub struct SourceSnapshot { pub files: Vec<Option<Arc<str>>> }
#[derive(Clone, Debug)] pub struct RunView {
    pub situation: RunSituation,       // computed once per frame by the shell (classify)
    pub last: LastStop, pub newest_step: u64, pub hit_steps: Vec<(u64, u32)>,
    pub last_exception: Option<ExceptionInfo>, pub goal: Option<GoalInfo>, pub sleep_left: Option<Duration>,
    pub speed: u32, pub live: bool, pub snapshot_gen: u64, pub back_refused: Option<BackRefusal>,
    pub sources: Arc<SourceSnapshot>, pub run_wall: Duration }
impl Default for RunView;
pub fn classify(machine: &Machine, view: &RunView, runner: &RunLoop, now: Instant) -> RunSituation;
    // CONTRACTS minimal → HOOKS basic phases (wave 2) → RUN-MODEL every RC §2.2 row and the overlays (wave 3)

// snapshot_gen (D65): the cache key of every live view (code-view galleys, HintEngine, Stack rows, Machine preview,
// LiveSnapshot). It changes ONLY when observable state changes: machine.stats.instructions, history length,
// mem.generation(), a debugger edit (chrome.state_edited), load/reset, or the BreakpointBook (total, disabled, hits).
// While run_view.live it changes at most SNAPSHOT_HZ times per second. A repaint (mouse move) while paused never
// changes it. CONTRACTS implements the rule unthrottled; RUN-MODEL adds the live throttle.

// run_controls.rs (HOOKS implements fully per RC §4 in wave 2; its output is frozen afterwards)
pub struct Ctl { pub label: &'static str, pub key: &'static str, pub enabled: bool, pub tip: String,
                 pub disabled_tip: Option<(String, String)>, pub action: Action }
pub enum PrimaryKind { Run, Continue, Pause, RunAgain }
pub enum PrimaryStyle { Primary, Pause, Ok }
pub struct Primary { pub kind: PrimaryKind, pub style: PrimaryStyle, pub label: &'static str, pub key: &'static str, pub action: Action }
pub struct RunControls { pub back: Ctl, pub step: Ctl, pub over: Ctl, pub out: Ctl, pub reset: Ctl, pub primary: Primary,
                         pub speed: String, pub breakpoints: String }
pub fn run_controls(ui: &UiState, sit: &RunSituation, speed: u32, breakpoints: usize) -> RunControls;
// run_loop.rs gains: pub fn speed_short(speed: u32) -> String   // "30/s", "1,000/s", "Max"

// history_bar.rs (stub → HOOKS label only → R-STORY)
pub struct HistoryBarCtx<'a> { pub machine: &'a Machine, pub run_view: &'a RunView, pub settings: &'a Settings }
pub fn show(ui: &mut Ui, cx: &HistoryBarCtx) -> Option<Action>;   // returns RewindTo(step) while dragging
```

### C12 Document and build model (WA §2)
```rust
// document.rs — new fields (Default, not persisted)
pub encoding: TextEncoding, pub lossy: bool, pub crlf: bool, pub opened_at: Option<SystemTime>, pub saved_at: Option<SystemTime>,
pub draft_saved_at: Option<SystemTime>, pub saved_text: Option<Arc<str>>, pub assembled_text: Option<Arc<str>>,
pub last_build: Option<Arc<BuildReport>>, pub live: LiveState, pub encoding_notice_dismissed: bool,
pub kept_build_at: Option<SystemTime>,   // D18: a failed assembly kept this older build loaded (None = nothing kept)
// methods (stub → WA-MODEL)
pub fn unsaved_edits(&self) -> Option<u64>;          // changed-line hunks vs saved_text (D23)
pub fn stale_hunks(&self) -> Vec<Range<u32>>;        // 1-based new-text line ranges vs assembled_text
pub fn dirty_since(&self) -> Option<SystemTime>;
pub fn problems(&self) -> Arc<ProblemView>;          // WA §2.4 merge + counting rules
// build_report.rs — data types (CONTRACTS); BuildReport::build(..) and the classifiers (stub → WA-MODEL)
pub struct BuildReport { pub when: SystemTime, pub took: Duration, pub revision: u64, pub file_name: String,
    pub files: Vec<SourceFile>, pub outcome: Outcome, pub diagnostics: Vec<Diagnostic>, pub program: Option<Arc<Program>>,
    pub symbols: Vec<Symbol>, pub data_items: Vec<DataItem>, pub stats: BuildStats, pub mix: [(MixKind, usize); 5],
    pub errors: Vec<ErrorEntry>, pub include_failures: Vec<IncludeFailure> }
pub enum Outcome { Ok, Failed }
pub struct BuildStats { pub instructions: usize, pub data_bytes: usize, pub labels: usize, pub pseudo_ops: usize,
    pub real_from_pseudo: usize, pub procedures: usize, pub includes: usize, pub first_error_line: Option<SourceLoc>,
    pub text_range: Option<(u32, u32)>, pub ktext_words: usize, pub pseudo_mnemonics: Vec<String> }
pub enum MixKind { ArithLogic, LoadStore, BranchJump, Syscall, Float }
pub struct ErrorEntry { pub diag_index: usize, pub kind: ErrorKind, pub quick_fix: Option<QuickFix>, pub action: ErrorAction }
pub enum ErrorKind { Error, FollowOn }
pub enum ErrorAction { Fix(QuickFix), Locate, OpenFile(PathBuf), GoToLine }
pub struct IncludeFailure { pub loc: SourceLoc, pub path: String, pub looked_in: Option<PathBuf>, pub message: String }
pub struct QuickFix { pub loc: SourceLoc, pub chars: Range<usize>, pub replacement: String, pub count: usize }
pub struct Lint { pub kind: LintKind, pub loc: SourceLoc, pub text: String, pub fix: Option<String> }
pub enum LintKind { UnusedLabel, DelaySlot, KernelRegister }
pub struct LiveState { pub revision: u64, pub diagnostics: Vec<Diagnostic>, pub files: Vec<SourceFile>,
    pub symbols: Vec<Symbol>, pub lints: Vec<Lint>, pub took: Duration, pub pending: bool }
pub struct Problem { pub severity: Severity, pub loc: SourceLoc, pub column: Option<u32>, pub text: String,
    pub source_line: String, pub fix: Option<ProblemFix>, pub lint: Option<LintKind> }
pub enum ProblemFix { Quick(QuickFix), FixAll(QuickFix), OpenFile(SourceLoc), Text(String) }
pub struct ProblemView { pub problems: Vec<Problem>, pub errors: usize, pub warnings: usize, pub from_live: bool,
    pub checked_at: Option<SystemTime> }
// panels/editor/edits.rs (stub → WA-MODEL)
pub struct TextEditOp { pub line: u32, pub chars: Range<usize>, pub replacement: String }
pub fn apply_edits(ctx: &egui::Context, doc: &mut Document, edits: &[TextEditOp]) -> Option<Selection>; // one undo step
// app/mod.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AssembleOutcome { pub explicit: bool, pub ok: bool, pub errors: usize, pub warnings: usize, pub missing_include: bool }
```
(`Severity`, `Diagnostic`, `Symbol`, `DataItem`, `SourceFile`, `Program` are the existing mips-core types; `Selection`
is the editor's existing selection type.) The functions of `text_diff.rs`, `quickfix.rs`, `lints.rs` and
`live_check.rs` are pre-declared in C20 and implemented by WA-MODEL (WA §2.1–2.4).

### C13 Header, status bar, stage models (SS §6, §8; WA §3.2, §5.2)
```rust
// header.rs
pub const APP_BRAND: &str = "MIPS/LAB";
pub enum HeaderAction { Cmd(Command), ExportMenu }
pub struct HeaderControl { pub label: String, pub icon: Option<Icon>, pub key: Option<String>, pub enabled: bool,
    pub tooltip: Option<String>, pub disabled_reason: Option<String>, pub action: HeaderAction, pub kind: ButtonKind }
pub struct StageHeader { pub controls: Vec<HeaderControl>, pub primary: HeaderControl, pub hint: Option<(String, Tone)> }
pub struct StageInputs<'a> { pub doc: &'a Document, pub settings: &'a Settings, pub machine: &'a Machine, pub ui: &'a UiState,
    pub run_view: &'a RunView, pub breakpoints: &'a BreakpointBook, pub note: Option<&'a Note>, pub editor_hint: Option<String>,
    pub pending_prompt: Option<String>, pub file_label: String, pub now: SystemTime,
    // precomputed by the shell (MipsApp::stage_inputs) from the Document methods, so header/status code and tests never
    // call Document methods (WA-MODEL implements them in parallel with SHELL-HEADER / SHELL-STATUS):
    pub unsaved_edits: Option<u64>,          // "{n} unsaved edits"
    pub dirty_since: Option<SystemTime>,     // "CHANGED SINCE {hh:mm}"
    pub stale_edits: Option<usize>,          // "({k} edits)" = doc.stale_hunks().len() when stale
    pub problem_counts: (usize, usize),      // (errors, warnings) from doc.problems()
    pub kept_build_at: Option<SystemTime> }  // D18
pub struct HeaderCtx<'a> { pub inputs: &'a StageInputs<'a>, pub stage: Stage, pub mode: LayoutMode, pub greyed: [bool; 3],
    pub write: &'a StageHeader, pub assemble: &'a StageHeader, pub run: &'a RunControls, pub menu: &'a MenuCtx<'a> }
#[derive(Clone, Copy, Debug, Default)]
pub struct HeaderAnchors { pub breakpoints: Option<Rect>, pub gear: Option<Rect>, pub help: Option<Rect> }
pub struct HeaderResponse { pub logo: Response, pub anchors: HeaderAnchors }   // anchors feed WindowCtx (C15)
pub fn show(ui: &mut Ui, cx: &HeaderCtx, out: &mut Vec<Command>) -> HeaderResponse; // calls menus::app_menu / export_menu
// write_stage.rs / assemble_stage.rs (CONTRACTS transitional → SHELL-HEADER)
pub fn header(inputs: &StageInputs) -> StageHeader;
pub fn status(inputs: &StageInputs) -> StatusLine;
pub fn assemble_available(doc: &Document) -> bool;        // write_stage
pub fn run_available(doc: &Document) -> bool;             // assemble_stage
pub fn stale_strip(ui: &mut Ui, cx: &mut PanelCtx) -> bool; // assemble_stage: WA §5.4 dock-wide stale strip (stub → SHELL-HEADER)
// status_bar.rs (existing Note, NoteKind, StatusKind, NOTE_SECONDS kept)
pub enum StatusRole { Fg, Ok, Warn, Error, Info }
pub enum StatusClick { Statistics, Machine }
pub struct StatusLead { pub icon: Icon, pub text: String, pub role: StatusRole }
pub struct StatusItem { pub text: String, pub tooltip: Option<String>, pub click: Option<StatusClick> }
pub struct StatusLine { pub lead: Option<StatusLead>, pub items: Vec<StatusItem>, pub right: String,
    pub right_tooltip: Option<String>, pub right_is_note: bool }
pub fn line_for(stage: Stage, inputs: &StageInputs) -> StatusLine;  // Run table SS §8.2 (CONTRACTS transitional → SHELL-STATUS)
pub fn show(ui: &mut Ui, line: &StatusLine) -> Option<StatusClick>;
// show_legacy(ui, &StatusBarInfo) = today's show, renamed by CONTRACTS; used until SHELL switches; INTEGRATION deletes it
pub fn status_caps(text: &str) -> String;                          // keeps exception mnemonics
// menus.rs (CONTRACTS transitional, SHELL adjustments → MENU)
pub struct MenuCtx<'a> { pub state: &'a UiState, pub settings: &'a Settings, pub workbench: &'a Workbench, pub breakpoints: usize }
pub fn app_menu(ui: &mut Ui, logo: &Response, cx: &MenuCtx, out: &mut Vec<Command>);
pub fn export_menu(ui: &mut Ui, anchor: &Response, cx: &MenuCtx, out: &mut Vec<Command>);
pub fn tab_description(tab: Tab) -> &'static str;                 // sentence for all 25 tabs
```

### C14 Notifications — `notify.rs`, `toasts.rs` (WN §4, SS §9)
```rust
pub use crate::status_bar::NoteKind as NoticeKind;
pub enum Surface { StatusOnly, Toast }
#[derive(Clone)] pub enum UndoToken { Breakpoints(Box<BreakpointBook>), Layout(Box<WorkbenchSnapshot>), Settings(Box<Settings>) }
#[derive(Clone)] pub enum NoticeAction { OpenMessages, Undo(UndoToken), Dismiss, Assemble, ShowStage(Stage), GoToConsole }
pub enum Ttl { Default, Secs(f64), Sticky }
pub struct NoticeBuilder { pub kind: NoticeKind, pub title: String, pub detail: String, pub surface: Surface,
    pub action: Option<NoticeAction>, pub ttl: Ttl, pub bold: Vec<Range<usize>> /* byte ranges of `detail` */, pub icon: Option<Icon> }
impl NoticeBuilder { pub fn new(kind: NoticeKind, title: impl Into<String>) -> Self; pub fn detail(self, d: impl Into<String>) -> Self;
    pub fn toast(self) -> Self; pub fn status_only(self) -> Self; pub fn action(self, a: NoticeAction) -> Self; pub fn ttl(self, t: Ttl) -> Self;
    pub fn bold(self, r: Range<usize>) -> Self; pub fn icon(self, i: Icon) -> Self; }
pub struct Notice { pub id: u64, pub kind: NoticeKind, pub title: String, pub detail: String, pub surface: Surface,
    pub action: Option<NoticeAction>, pub ttl: Option<f64>, pub remaining: f64, pub created: f64, pub bold: Vec<Range<usize>>, pub icon: Option<Icon> }
pub struct Notifier { /* private */ }
impl Notifier {
    pub fn note(&mut self, now: f64, kind: NoticeKind, text: &str) -> u64;  // applies the D3/WN §4.3 policy (surface, title/detail split, actions)
    pub fn push(&mut self, now: f64, n: NoticeBuilder) -> u64;
    pub fn status_note(&self, now: f64) -> Option<Note>;
    pub fn toasts(&self) -> &[Notice];
    pub fn tick(&mut self, now: f64, hovered: Option<u64>);
    pub fn dismiss(&mut self, id: u64); pub fn trigger(&mut self, id: u64);
    pub fn take_triggered(&mut self) -> Vec<NoticeAction>;
    pub fn next_deadline(&self, now: f64) -> Option<f64>;
}
// toasts.rs (stub → NOTIFY)
pub struct ToastAnchor { pub workspace: Rect, pub bottom_chrome: f32, pub gap: f32 }
pub fn show(ctx: &egui::Context, notifier: &mut Notifier, anchor: ToastAnchor, now: f64);
```
CONTRACTS implements `Notifier` minimally (status notes, no cards, policy-free); NOTIFY implements the full rules.

### C15 Window plumbing (`dialogs/mod.rs`, WN §17)
```rust
pub struct WindowCtx<'a> { pub machine: &'a mut Machine, pub doc: &'a mut Document, pub settings: &'a mut Settings,
    pub log: &'a mut MessageLog, pub ui: &'a UiState, pub run_view: &'a RunView, pub breakpoints: &'a BreakpointBook,
    pub notifier: &'a mut Notifier, pub stage: Stage, pub workspace: Rect, pub now: f64, pub loaded: &'a LoadedState<'a>,
    pub actions: &'a mut Vec<Action>, pub commands: &'a mut Vec<Command>,
    pub file_label: &'a str,          // the document's display name: the example name (shell.example_name) or the file name
    pub example: Option<&'a str>,     // Some(example name) while the document is an unsaved example copy
    pub anchors: HeaderAnchors }      // header button rects (C13); the Breakpoints window anchors under its button
// dialogs/unsaved.rs
pub struct PromptCtx<'a> { pub file_label: &'a str, pub untitled: bool, pub edits: Option<u64>, pub saved_at: Option<SystemTime>,
    pub now: SystemTime }
pub struct PromptTexts { pub title: String, pub sentence: String, pub consequence: String, pub primary: String }
pub fn prompt_texts(op: &PendingOp, cx: &PromptCtx) -> PromptTexts; // stub → DIALOGS-A (CONTRACTS: today's PendingOp::verb texts)
```
Each window keeps its own open state and exposes `show(&mut self, ctx: &egui::Context, wcx: &mut WindowCtx) -> <Event>`.
`app/windows.rs` (CONTRACTS) handles every event. The event types after CONTRACTS:

* `settings_ui::SettingsUi::{open(Option<SettingsPage>, Option<SettingsFocus>), show}`.
* `dialogs::syscall`: the existing answers.
* `dialogs::unsaved::PromptChoice`, with `prompt_texts` above.
* `dialogs::welcome::WelcomeChoice { OpenExamples, Start, GettingStarted, OpenExample(usize), Reference }`. The last
  three are legacy and stop being emitted in DIALOGS-B.
* `dialogs::help::{about_window, shortcuts_window}`.
* `breakpoint_list::BreakpointEvent { Remove(u32), ClearAll, Show { addr, loc }, SetEnabled(u32, bool), SetAllEnabled(bool) }`.
* `include_viewer::ViewerEvent { ToggleBreakpoint(SourceLoc), Assemble }`.
* `statistics::StatisticsWindow::show(ctx, wcx)`.
* `range_dialog::RangeDialog::open_with(view, program) -> PrefillSource { MemoryTab, ProgramData, Default, Kept }`, with
  the events `RangeRequest`.
* `export_sheet::ExportSheet::open(Option<ExportKind>)` and
  `ExportSheetEvent { Save { kind: ExportKind, file_name: String }, ChooseRange, Assemble, Cancel }`. The CONTRACTS
  stub emits `Save` with the default file name at once, which is today's flow.
* `reference_window::ReferenceWindow::open(Option<RefTarget>)` and `ReferenceWindowEvent { OpenExample(usize), Close }`.
  The CONTRACTS stub hosts a `ReferenceBrowser` in an `egui::Window`.

`app/windows.rs` forwards `BreakpointEvent` to `app/breakpoints.rs::handle_breakpoint_event`, and `ExportSheetEvent` /
`RangeRequest` to `app/export.rs::handle_export_event` / `export_range`, so BREAKPOINTS and EXPORT never edit
`app/windows.rs`. Every other event is handled in `app/windows.rs` itself.

**Modal rule (D61).** `fn modal_open(&self) -> bool` is true while the unsaved prompt, a syscall dialog, Settings,
Welcome, Shortcuts, About or the Export sheet is open; the shell then consumes no shortcut. The Reference window (soft
scrim) and the tool windows (Breakpoints, Statistics, Included file, Memory range) never block shortcuts: F-keys, F9 and
Ctrl+1/2/3 stay live under them. SHELL widens today's `modal_open` (unsaved prompt + dialog syscalls) in wave 3. Welcome
opens at startup by default, so the app test `Harness::new()` closes it and `Harness::with_welcome()` keeps it open.

### C16 `breakpoint_list::BreakpointBook` (WN §9)
```rust
#[derive(Clone, Debug, Default)]
pub struct BreakpointBook { pub lines: Vec<SavedBreakpoint>, pub addrs: BTreeSet<u32>, pub disabled: Vec<SavedBreakpoint>,
    pub disabled_addrs: BTreeSet<u32>, pub hits: HashMap<u32, u32> }   // replaces Shell.bp_lines / bp_addrs
impl BreakpointBook {
    pub fn total(&self) -> usize; pub fn is_disabled(&self, addr: u32) -> bool; pub fn hits(&self, addr: u32) -> u32;
    pub fn disabled_count(&self) -> usize; pub fn first_disabled_line(&self) -> Option<SourceLoc>;
    pub fn record_hit(&mut self, addr: u32); pub fn clear_hits(&mut self);
}
```
CONTRACTS wires `record_hit` (on `RunOutcome::Breakpoint`) and `clear_hits` (load, assemble, Reset). Enable/disable
belongs to BREAKPOINTS (wave 8). Session capture and restore go only through the C21 hooks `breakpoints_into_session`
and `breakpoints_from_session`.

### C17 mips-core API (types and stubs by SCAFFOLD; behaviour by CORE-A / CORE-B in wave 2)
```rust
// machine/call_stack.rs (re-exported from lib.rs)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CallFrame { pub entry: u32, pub call_site: u32, pub return_addr: u32, pub sp_at_call: u32, pub args: [u32; 4], pub kind: FrameKind }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum FrameKind { Call, Exception { cause: ExceptionCause } }
impl Machine { pub fn call_stack(&self) -> &[CallFrame];  /* oldest first; main implicit */ pub fn call_stack_dropped(&self) -> u64; }
// machine/preview.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum RegSlot { Gpr(u8), Fpr(u8), Hi, Lo, Cp0(u8), Fcc(u8) }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct MemPreview { pub addr: u32, pub size: u8, pub store: bool, pub value: u64 }
#[derive(Clone, Debug, PartialEq)] pub struct Preview { pub writes: Vec<(RegSlot, u32)>, pub mem: Option<MemPreview>,
    pub taken: Option<bool>, pub next_pc: u32, pub exception: Option<ExceptionCause>, pub syscall: Option<u32> }
impl Machine { pub fn preview_next(&mut self) -> Option<Preview>; }      // never changes observable state
// machine.rs
impl Machine {
    pub fn exec_count(&self, addr: u32) -> u64; pub fn exec_counts(&self) -> impl Iterator<Item = (u32, u64)> + '_;
    pub fn edit_registers(&mut self, edits: &[(RegTarget, u32)]);  // one undoable record (no record when history_limit = 0)
    pub fn edit_memory(&mut self, addr: u32, bytes: &[u8]);       // idem
    pub fn last_div_by_zero(&self) -> Option<u32>;
    pub fn deepest_call(&self) -> Option<DeepestCall>;             // added by CORE-A (D28)
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum RegTarget { Gpr(u8), Pc, Hi, Lo, Fpr(u8), Fcc(u8), Cp0(u8) }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub struct DeepestCall { pub depth: usize, pub entry: u32 }   // CORE-A
pub enum MachineEvent { /* existing */ ExceptionVectored { .. }, Halted(Halt), Info(String),
    DivByZero { pc: u32 } }   // SCAFFOLD declares (with a `=> continue` arm in mips-cli); CORE-A emits; never Info (D49)
// mmio.rs and config.rs (CORE-A, D31)
impl Devices { pub const KEY_QUEUE_CAP: usize = 16; pub fn dropped_keys(&self) -> u64; }
// MachineConfig gains key_queue_cap: Option<usize> (struct-level serde default; None = today's unbounded queue)
// io.rs
impl Console { pub fn dropped_lines(&self) -> u64; }
// assembler/mod.rs (CORE-B, WA-02)
pub struct AsmReport { /* existing */ pub symbols: Vec<Symbol>, pub data_items: Vec<DataItem> }  // filled on success and failure
```
SCAFFOLD stubs: `call_stack` → `&[]`, `preview_next` → `None`, `exec_count` → 0, `edit_*` write directly,
`dropped_lines` → 0, `last_div_by_zero` → `None`. CORE-A adds `deepest_call`, the key-queue cap and its config field
itself (their GUI consumers come in waves 6 and 7); CORE-B adds the `AsmReport` fields (consumed by WA-MODEL in wave 3).
Execution counts are stored as `u64`.

### C18 Per-panel hooks (CONTRACTS adds defaults to every panel; owners fill them)
Every panel struct has `new()`, `ui(&mut self, ui, cx: &mut PanelCtx)`, `badge(&self, cx: &PanelCtx) -> Option<TabBadge>`
(default `None`) and `tab_bar_accessory(&mut self, ui, cx)` (default no-op). Special signatures:

* `RegistersPanel::{gpr_ui, fpu_ui, cp0_ui}(&mut self, ui, cx)` and `RegistersPanel::badge(&self, tab: Tab, cx)`.
* `DevicesPanel::ui(&mut self, ui, cx, bitmap: &mut BitmapPanel, keyboard: &mut KeyboardPanel)`.
* `ConsolePanel::summary(&self, cx: &PanelCtx) -> ConsoleSummary { last_line: String, input_note: String, waiting: bool }`.
* `CodeViewPanel::selected_loc(&self) -> Option<SourceLoc>` and `CodeViewPanel::select_loc(&mut self, loc: Option<SourceLoc>)`
  (selects and reveals; used by tests and programmatic selection).
* `MachinePanel::strip(&mut self, ui, cx)`.
* `EditorPanel::{can_undo(&self, ctx) -> bool, can_redo(&self, ctx) -> bool, has_selection(&self, ctx) -> bool, status_hint(&self) -> Option<String>}`.
* `editor::caret_target(ctx: &egui::Context, doc: &Document) -> Option<(HelpTarget, u32)>`.
* `EditorRequest` gains `Cut, Copy, Paste`: refocus the TextEdit, then send `ViewportCommand::RequestCut/RequestCopy/RequestPaste`.

Bodies, in order:

* CONTRACTS: a one-line placeholder notice in the 13 new panels, and defaults everywhere else.
* HOOKS (wave 2), transitional bodies:
  * `CodeViewPanel` wraps its own `TextSegmentPanel` (`selected_loc` / `select_loc` map the inner selection).
  * `VariablesPanel` wraps a `SymbolsPanel`.
  * `EncodingPanel` wraps an `InspectorPanel`.
  * `StackPanel` wraps a `MemoryPanel` in its stack view.
  * `DevicesPanel` shows a Bitmap | Keyboard segmented switch over the shared panels.
  * The editor hooks and `caret_target`.

`ReferenceDock` wraps a `ReferenceBrowser` (SCAFFOLD). The six new Write/Assemble tabs show their placeholder until
their owners replace it. No feature is lost in between.

### C19 Test support (`panels/testing/`, all `#[cfg(test)]`)
```rust
// panels/testing/mod.rs (CONTRACTS)
pub struct TestCtx { pub machine: Machine, pub doc: Document, pub settings: Settings, pub log: MessageLog, pub run: RunInfo,
    pub nav: Nav, pub actions: Vec<Action>, pub ui: UiState, pub run_view: RunView, pub breakpoints: BreakpointBook,
    pub chrome: Chrome }
impl TestCtx { pub fn new() -> Self; pub fn cx(&mut self) -> PanelCtx<'_>; }
pub fn install(ctx: &egui::Context);             // fonts::install + appearance::apply; every harness calls it
// paint.rs     Harness (from text_segment), sample_program, loaded_machine            (SCAFFOLD, moved)
// regs.rs      Harness (from registers), sample_program, press, type_text              (SCAFFOLD, moved)
// editor.rs    Harness (from editor), key, click                                       (SCAFFOLD, moved)
// reference.rs Harness (from reference), key, text                                     (SCAFFOLD, moved)
// audit.rs (TOKENS, wave 2; POLISH-KIT may fix it in wave 10)
pub const MIN_CONTRAST: f32 = 2.2;               // D63: floor for every painted text run
#[derive(Clone, Debug, Default)] pub struct AuditOptions { pub dimmed: Vec<Rect> }   // dimmed-by-design regions are exempt
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuditRule { Contrast, FaintOffPanel, LightRoleOnField, DarkErrorOnField, PhosphorHighlight }
#[derive(Clone, Debug)] pub struct AuditProblem { pub rule: AuditRule, pub text: String, pub rect: Rect,
    pub color: Color32, pub fill: Color32, pub contrast: f32 }
pub fn audit(ctx: &egui::Context, output: &egui::FullOutput, opts: &AuditOptions) -> Vec<AuditProblem>;
pub fn assert_readable(ctx: &egui::Context, output: &egui::FullOutput);   // panics with one line per problem
// scenarios.rs (INTEGRATION, wave 9)
pub enum Scenario { /* busy states, see INTEGRATION */ }
pub fn scenario(s: Scenario) -> TestCtx;
```
How `audit` works: it walks the clipped shapes in paint order. For every text run it takes the topmost filled shape
under the run's rect as the fill. Text in the `disabled` token and text inside `opts.dimmed` are exempt. Otherwise it
checks:

* the contrast floor `MIN_CONTRAST`;
* the DS placement rules of SS §1.2, by token identity against the active palette (`ThemeId::from_visuals`):
  * `faint` only on panel or canvas;
  * in Light, `label` / `ok` / `warn` never on field;
  * in Dark, `error` never on field;
  * Phosphor highlight fills carry only #050805 text.

The six documented token exceptions of SS §1.2 are allowed.

The shared harnesses are frozen (§0 rule 11). The app `Harness` (`app/tests/mod.rs`) is owned by SCAFFOLD (move),
CONTRACTS, SHELL (wave 3: `new()` closes Welcome, adds `with_welcome()`) and INTEGRATION (wave 9).

### C20 APIs published by later packages (pre-declared by CONTRACTS with stub bodies; signatures frozen)

CONTRACTS writes each item below in the publisher's file with a trivial body (`// stub → OWNER`), so every consumer
compiles from wave 1 on, even in the publisher's own wave. The test `contracts_are_reachable` names every item.
```rust
// text_diff.rs, quickfix.rs, build_report.rs, lints.rs, live_check.rs — WA-MODEL (3) → W-EDITOR, W-DOCK, A-LISTING (4), A-REPORT, A-LABELS-ENC (6)
#[derive(Clone, Debug, PartialEq, Eq)] pub struct Hunk { pub old: Range<u32>, pub new: Range<u32> }
pub fn line_hunks(old: &str, new: &str) -> Vec<Hunk>;
pub fn extract(message: &str, line_text: &str, loc: SourceLoc, column: Option<u32>) -> Option<QuickFix>;   // quickfix
pub fn fix_all(fixes: &[QuickFix]) -> Vec<QuickFix>;                                                      // quickfix
impl BuildReport { pub fn build(report: &AsmReport, program: Option<Arc<Program>>, took: Duration, revision: u64,
    file_name: &str, when: SystemTime, doc_dir: Option<&Path>) -> BuildReport; }
pub fn run(text: &str, names: &DocNames, program: Option<&Program>, delay_slots: bool, enabled: bool) -> Vec<Lint>;   // lints
pub struct LiveChecker { /* private */ }
impl LiveChecker { pub fn new() -> Self; pub fn new_inline() -> Self;
    pub fn tick(&mut self, doc: &mut Document, opts: &AsmOptions, enabled: bool, now: f64) -> Option<Duration>; }

// assemble_stage.rs — SHELL-HEADER (3) → A-REPORT, A-LABELS-ENC (6)
pub fn stale_strip(ui: &mut Ui, cx: &mut PanelCtx) -> bool;     // (also listed in C13)

// panels/code_view/story.rs, hints.rs — R-STORY (4) → R-CODE (5), R-MACHINE (6), R-PIPE-INSP (7)
pub struct StoryCtx<'a> { pub machine: &'a Machine, pub situation: &'a RunSituation, pub run_view: &'a RunView,
    pub breakpoints: &'a BreakpointBook, pub settings: &'a Settings }
pub fn crumb(cx: &StoryCtx) -> String; pub fn focus_line(cx: &StoryCtx) -> Option<SourceLoc>;
pub struct BannerSpec { pub role: wb::Role, pub title: String, pub text: String, pub actions: Vec<(String, Action)> }
pub fn banner(cx: &StoryCtx) -> Option<BannerSpec>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum RowKind { Normal, Cur, Run, Bad, Warn }
pub struct RowOverride { pub loc: SourceLoc, pub kind: RowKind, pub hint: Option<String> }
pub fn row_overrides(cx: &StoryCtx) -> Vec<RowOverride>;
pub fn history_label(cx: &StoryCtx) -> String;
pub fn top_strip(cx: &StoryCtx) -> Option<(wb::Role, String)>;
pub struct LineSpan { pub loc: SourceLoc, pub entries: Range<usize> }                                    // hints
pub struct Hint { pub text: String, pub kind: Option<RowKind>, pub strong: bool }                         // hints
pub struct HintEngine { /* private */ }                                                                  // hints
impl HintEngine { pub fn new() -> Self; pub fn hints(&mut self, machine: &Machine, cx: &StoryCtx, preview: Option<&Preview>,
    visible: &[LineSpan]) -> &HashMap<SourceLoc, Hint>; }
pub fn fmt_value(reg: Option<RegSlot>, value: u32, producer: Option<Op>) -> String;                     // hints

// panels/registers/{cp0,popover,fault}.rs — B-REGS (4; cp0::badge body by B-CP0) → B-CP0 (5)
pub fn badge(cx: &PanelCtx) -> Option<TabBadge>;                                                       // registers::cp0
pub struct EditPopover { pub target: RegTarget, pub name: String, pub text: String, pub anchor: Rect, pub error: Option<String> }
impl EditPopover { pub fn new(target: RegTarget, name: impl Into<String>, current: u32, anchor: Rect) -> Self; }
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum PopoverOutcome { Open, Saved(u32), Cancelled }
pub fn show(ui: &mut Ui, pop: &mut EditPopover, cx: &mut PanelCtx) -> PopoverOutcome;   // registers::popover; commits via
                                                                                        // edit_registers + mark_state_edited
pub struct FaultContext { pub pc: u32, pub instruction: Option<String>, pub loc: Option<SourceLoc>, pub operands: Vec<u8>,
    pub width: Option<u8>, pub base_offset: Option<(u8, i32)>, pub bad_vaddr: Option<u32>,
    pub last_transfer: Option<ControlTransfer>, pub div_pseudo: bool }
impl FaultContext { pub fn from_machine(machine: &Machine) -> Option<FaultContext>; }                    // registers::fault

// panels/memory/edit.rs — B-MEMORY (4) → B-STACK (5). (memory/table.rs holds the extracted virtual table; B-STACK owns
// memory.rs and memory/table.rs in wave 5, so the table has no pre-declared signature.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum MemEditKey { Word(u32), Byte(u32), Double(u32) }
#[derive(Clone, Debug)] pub struct MemEdit { pub key: MemEditKey, pub text: String, pub error: Option<String> }
#[derive(Clone, Debug, PartialEq)] pub struct MemEditPreview { pub bytes: Vec<u8>, pub text: String, pub log_line: String }
impl MemEdit { pub fn new(key: MemEditKey, machine: &Machine) -> Self; pub fn validate(&self) -> Result<MemEditPreview, String>;
    pub fn commit(&self, cx: &mut PanelCtx) -> Result<(), String>; }   // edit_memory + mark_state_edited + the log line
#[derive(Clone, Copy, Debug, PartialEq, Eq)] pub enum EditCardOutcome { Open, Saved, Cancelled }
pub fn edit_card(ui: &mut Ui, edit: &mut MemEdit, where_text: &str) -> EditCardOutcome;

// panels/editor/help.rs, hover.rs — W-HELP (5) → W-CHROME, A-LABELS-ENC (6)
pub fn instantiate_operation(op: Op, operands: &[&str]) -> Option<String>;                               // editor::help
pub fn parse_operands(line: &str) -> Vec<String>;                                                       // editor::help
pub fn card(ui: &mut Ui, help: &Help, diags: &[(Severity, &str)], anchor: Rect, pane: Rect) -> Response;  // editor::hover

// include_viewer/body.rs — INCLUDE (5) → W-CHROME (6)
#[derive(Clone, Debug, Default)] pub struct IncludeScroll { pub offset: Vec2, pub caret_line: Option<u32> }
pub struct IncludeBodyCtx<'a> { pub file: u16, pub name: &'a str, pub text: &'a str, pub diags: &'a [Diagnostic],
    pub breakpoints: &'a BreakpointBook, pub machine: &'a Machine, pub pc_line: Option<u32>, pub scroll_to: Option<u32>,
    pub highlights: &'a [(u32, Range<usize>)],          // find matches (line, byte range) — W-CHROME's read-only find
    pub current: Option<(u32, Range<usize>)>,          // the current match, outlined
    pub scroll: &'a mut IncludeScroll }                // caret and scroll state, one per include tab
pub fn include_body(ui: &mut Ui, cx: IncludeBodyCtx<'_>) -> Vec<ViewerEvent>;

// dialogs/welcome.rs — DIALOGS-B (8) → INTEGRATION (9)
pub fn restored_draft_notice(name: &str, time: Option<String>) -> NoticeBuilder;
pub fn reopen_failed_notice(path: &str, err: Option<&str>) -> NoticeBuilder;
```

### C21 App hooks (`impl MipsApp` methods, `pub(in crate::app)`; declared by CONTRACTS)

`app.rs` is split by concern, and different packages own the files in the same wave, so the calls between them are
fixed here. Each hook lives in exactly one file.

| Hook | File (owner in wave 3 → later) | Called from | Contract |
|---|---|---|---|
| `after_assemble(&mut self, ctx, outcome: AssembleOutcome)` | `app/mod.rs` (SHELL → INTEGRATION) | end of `assemble()` | All stage/tab routing after an assemble (SS §5.7). `assemble()` itself never focuses a tab. |
| `after_stop(&mut self, ctx, ev: StopEvent)` with `pub enum StopEvent { Breakpoint { addr: u32 }, Halted, RuntimeError, InputWait }` | `app/mod.rs` (SHELL → INTEGRATION) | `app/run.rs` wherever a run stops (breakpoint, halt, runtime error) or starts waiting for input | All stage, tab and notice reactions to stops (SS §5.7 auto-switch table, D66). CONTRACTS moves today's focus calls (TextSegment on a breakpoint, Messages on a runtime error, Console input on a wait) into it; `app/run.rs` never focuses a tab. |
| `stage_inputs(&self, now) -> StageInputs` | `app/mod.rs` (SHELL) | frame loop | Precomputes the C13 document values. |
| `assemble(&mut self, ctx, explicit: bool) -> bool` | `app/assemble.rs` (WA-MODEL → INTEGRATION) | commands, auto-assemble | Calls `on_timeline_reset()` and `after_assemble()`; keeps the last good build (D18). |
| `tick_live_check(&mut self, ctx)`, `locate_include(&mut self, ctx, loc)` | `app/assemble.rs` | frame loop, `Action::LocateInclude` | WA-MODEL. |
| `update_run_view(&mut self, now)` | `app/run.rs` (RUN-MODEL → INTEGRATION) | frame loop, once per frame | Classify + `snapshot_gen` (D65). |
| `on_timeline_reset(&mut self)` | `app/run.rs` | `assemble()`, `after_load` / `replace_document`, `reset()`, the reassembling branch of `apply_settings_changes` | Drops the recorded future. |
| `on_state_edited(&mut self)` | `app/run.rs` | frame loop, after `Workbench::show` when `chrome.state_edited` | Drops the recorded future. |
| `cursor_loc(&self) -> Option<SourceLoc>` | `app/run.rs` | `toggle_breakpoint_here`, `run_to_cursor` | Run stage: `panels.code_view.selected_loc()` if Some, else the editor cursor (RUN-MODEL); CONTRACTS: the editor cursor. |
| `run_again`, `jump_to_latest`, `rewind_to(step)`, `capture_sources()` | `app/run.rs` | `handle_action`, `assemble()` | RUN-MODEL. |
| `toggle_breakpoint`, `toggle_breakpoint_at_line`, `toggle_breakpoint_here` | `app/breakpoints.rs` (BREAKPOINTS in wave 8) | commands, gutters, F9 | Only here. |
| `set_breakpoint_enabled(addr, on)`, `handle_breakpoint_event(ev)`, `restore_breakpoints(book)` | `app/breakpoints.rs` | `handle_action`, `app/windows.rs`, the undo dispatcher | BREAKPOINTS. |
| `breakpoints_into_session(&self, s: &mut Session)`, `breakpoints_from_session(&mut self, s: &Session)` | `app/breakpoints.rs` | eframe `save` (`app/mod.rs`), `restore_session` (`app/files.rs`) | The only way session data touches breakpoints (disabled set: BREAKPOINTS). |
| `handle_export_event(ev)`, `export_range(req)` | `app/export.rs` (EXPORT in wave 8) | `app/windows.rs` | EXPORT. |
| `show_windows(&mut self, ctx)`, `modal_open(&self) -> bool` | `app/windows.rs` (SHELL → INTEGRATION) | frame loop, shortcuts | D61. |

### Module ownership after the foundation

| File(s) | Created by | Owners (wave) |
|---|---|---|
| `lib.rs`, `main.rs` | SCAFFOLD (0) | CONTRACTS (1), INTEGRATION (9, `main.rs`), SWEEP (11) |
| `app/mod.rs`, `app/windows.rs`, `commands.rs`, `shortcuts.rs`, `app/tests/{mod,shell,windows}.rs` | SCAFFOLD (0); `commands.rs`, `shortcuts.rs` existing | CONTRACTS (1), SHELL (3), INTEGRATION (9), POLISH-SHELL (10) |
| `dialogs/mod.rs` | SCAFFOLD (0) | CONTRACTS (1), INTEGRATION (9), POLISH-SHELL (10) |
| `app/run.rs`, `run_state.rs`, `run_loop.rs`, `run_controls.rs`, `app/tests/run.rs` | SCAFFOLD (0); `run_loop.rs` existing | CONTRACTS (1), HOOKS (2, not the app files), RUN-MODEL (3), INTEGRATION (9) |
| `app/assemble.rs`, `app/files.rs`, `document.rs`, `build_report.rs`, `text_diff.rs`, `quickfix.rs`, `lints.rs`, `live_check.rs`, `editor/edits.rs`, `app/tests/{assemble,files}.rs` | SCAFFOLD (0); `document.rs` existing | CONTRACTS (1), WA-MODEL (3), INTEGRATION (9) for the app and document files |
| `header.rs`, `toolbar.rs`, `write_stage.rs`, `assemble_stage.rs` | SCAFFOLD (0); `toolbar.rs` existing | CONTRACTS (1), SHELL-HEADER (3), INTEGRATION (9), POLISH-SHELL (10) |
| `status_bar.rs` | existing | CONTRACTS (1), SHELL-STATUS (3), INTEGRATION (9), POLISH-SHELL (10) |
| `workbench/*`, `docking.rs` | SCAFFOLD (0) | CONTRACTS (1), WORKBENCH-BASE (2), WORKBENCH (7), POLISH-KIT (10) |
| `persist.rs` | existing | CONTRACTS (1), WORKBENCH-BASE (2), BREAKPOINTS (8), INTEGRATION (9) |
| `app/tests/layout.rs` | SCAFFOLD (0) | WORKBENCH-BASE (2), WORKBENCH (7) |
| `breakpoint_list.rs`, `app/breakpoints.rs`, `app/tests/breakpoints.rs` | SCAFFOLD (0); `breakpoint_list.rs` existing | CONTRACTS (1), WA-MODEL (3, the test file only), BREAKPOINTS (8), INTEGRATION (9) |
| `app/export.rs`, `export.rs`, `export_sheet.rs` | SCAFFOLD (0); `export.rs` existing | CONTRACTS (1), EXPORT (8) |
| `notify.rs`, `toasts.rs` | SCAFFOLD (0) | CONTRACTS (1), NOTIFY (5), INTEGRATION (9) |
| `menus.rs` | existing | CONTRACTS (1), SHELL (3), MENU (6), POLISH-SHELL (10) |
| `theme.rs`, `appearance.rs`, `fonts.rs`, `clock.rs`, `theme_audit/mod.rs`, `panels/testing/audit.rs` | SCAFFOLD (0); `theme.rs`, `appearance.rs` existing | CONTRACTS (1), TOKENS (2), POLISH-KIT (10, not `clock.rs`) |
| `wb/*` | SCAFFOLD (0) | CONTRACTS (1), KIT (2), POLISH-KIT (10) |
| `panels/mod.rs`, `panels/live.rs`, `panels/testing/{mod,paint,regs,editor,reference}.rs` | SCAFFOLD (0) | CONTRACTS (1), then frozen (POLISH-KIT may touch `panels/mod.rs` and `live.rs` in 10) |
| `panels/testing/scenarios.rs` | SCAFFOLD (0) | INTEGRATION (9) |
| `history_bar.rs`, `panels/code_view/{hints,story,tests}.rs` | SCAFFOLD (0) | CONTRACTS (1), HOOKS (2, `history_bar.rs`), R-STORY (4), POLISH-RUN (10) |
| `panels/code_view.rs`, `code_view/{lines,paint,ui_tests}.rs` | SCAFFOLD (0) | CONTRACTS (1), HOOKS (2, `code_view.rs`), R-CODE (5), POLISH-RUN (10) |
| every other panel file | existing or SCAFFOLD (0) | the panel packages of waves 2–8 (see §5), then POLISH-WRITE / POLISH-RUN (10) |
| `crates/mips-core/src/**` | existing | SCAFFOLD (0, stubs), CORE-A / CORE-B (2), REFWIN (8, `docs/{mod,tests}.rs`, `docs/topics/basics.rs`), SWEEP (11) |

---

## 4. Waves at a glance

| Wave | Goal | Packages (parallel) |
|---|---|---|
| 0 | Scaffold: library crate, module split, shared harnesses, empty modules, core type stubs | SCAFFOLD |
| 1 | Contracts: every §3 item compiles with transitional bodies; no visible change | CONTRACTS |
| 2 | Foundation bodies: tokens and fonts, wb kit, core engines, run controls and transitional panels, per-stage workbench | TOKENS, KIT, CORE-A, CORE-B, HOOKS, WORKBENCH-BASE |
| 3 | Workbench shell, header, status bar; Write/Assemble data layer; run model | SHELL, SHELL-HEADER, SHELL-STATUS, WA-MODEL, RUN-MODEL |
| 4 | First panels (editor, Write dock, listing, run story, registers, memory) | W-EDITOR, W-DOCK, A-LISTING, R-STORY, B-REGS, B-MEMORY |
| 5 | Panels on wave 4 (hover help, include body, Run code view, CP0, Stack); notifications | W-HELP, INCLUDE, R-CODE, B-CP0, B-STACK, NOTIFY |
| 6 | Editor chrome + Messages popover, Assemble dock, Machine, Messages, app menu | W-CHROME, A-REPORT, A-LABELS-ENC, R-MACHINE, B-MESSAGES, MENU |
| 7 | Remaining Run tabs, console, compact layout engine, Settings | R-PIPE-INSP, R-DEVICES, B-VARS, B-CONSOLE, WORKBENCH, SETTINGS |
| 8 | Windows and dialogs | DIALOGS-A, DIALOGS-B, BREAKPOINTS, STATS-RANGE, EXPORT, REFWIN |
| 9 | Integration: routing, notifications, log sources, restore toasts, audit scenarios | INTEGRATION |
| 10 | Polish by area: three-theme audit, narrow windows, consistency | POLISH-KIT, POLISH-WRITE, POLISH-RUN, POLISH-SHELL |
| 11 | Release: dead-code sweep, docs | SWEEP, DOCS |

Critical chains:

* SCAFFOLD → CONTRACTS → everything.
* CORE-A / CORE-B (2) → RUN-MODEL (3) → R-STORY (4) → R-CODE (5).
* WA-MODEL (3) → W-EDITOR (4) → W-HELP, INCLUDE (5) → W-CHROME (6).
* WA-MODEL (3) → A-LISTING (4) → A-REPORT, A-LABELS-ENC (6).
* B-REGS (4) → B-CP0 (5).
* B-MEMORY (4) → B-STACK (5).
* WORKBENCH-BASE (2) → SHELL (3) → WORKBENCH (7).
* Everything (8) → INTEGRATION (9) → POLISH-* (10) → SWEEP, DOCS (11).

Same-wave dependencies only go through frozen contracts:

* Wave 2: KIT, TOKENS and WORKBENCH-BASE compile against CONTRACTS' signatures. KIT tests compare against palette
  fields, never values.
* Wave 3: SHELL calls SHELL-HEADER / SHELL-STATUS functions by signature only; their tests build every input by hand.
  WA-MODEL and RUN-MODEL fill hooks that SHELL calls.

Test hazards resolved by ordering: CORE-A and CORE-B land before RUN-MODEL's division-by-zero tests (wave 2 before
wave 3); HOOKS freezes the `run_controls()` output before SHELL-HEADER tests the header.

---

## 5. Packages

### Wave 0

Scaffold: library crate, module split, shared test harnesses and empty modules, so that every later package owns its own files. No behaviour change.

#### SCAFFOLD — Scaffold: library crate, app/dialogs split, shared test harnesses, empty modules, core type stubs (no behaviour change)

* **Change ids:** SYSTEM-00, RUN-00, WINDOWS-03, RBC-02 (move only)
* **Owns:** `crates/mips-gui/Cargo.toml`, `crates/mips-gui/src`, `crates/mips-core/src/machine.rs`, `crates/mips-core/src/machine/call_stack.rs`, `crates/mips-core/src/machine/preview.rs`, `crates/mips-core/src/io.rs`, `crates/mips-core/src/lib.rs`, `crates/mips-cli/src/run.rs`, `design/spec`
* **May touch (registration only):** nothing

**Brief.** You are the only wave-0 agent. Restructure the GUI crate so that every later package owns its own files, without changing any behaviour. Read PLAN.md §0, §1 (D64), §2, §3.0 (the file list), §3 C17 and C19, and SS §14. All 1,185 tests must pass at the end; only their use paths may change. Run the gate (PLAN §0.1) and commit after each milestone.

M0 Docs. Done by the orchestrator: design/spec/ already holds the five specs, PLAN.md and PLAN-critique.md. SCAFFOLD may also edit the Cargo.lock entries that M6 needs.

M1 Library crate (PLAN §0 rule 10, D64). Create crates/mips-gui/src/lib.rs. It declares every top-level module as pub mod and exposes pub fn run() -> eframe::Result, which holds today's main body (NativeOptions, title, app id, icon, sizes, and run_native with the same app name). main.rs keeps the windows_subsystem attribute and becomes fn main() -> eframe::Result { mips_gui::run() }. Cargo.toml gains [lib] name = "mips_gui", path = "src/lib.rs" next to the existing [[bin]]; add no dependency. Make every module declaration in mips-gui pub mod, including the nested ones: editor::{help, highlight, ops, search, test_harness}, inspector::{analysis, converter, fields, playground}, memory::{grid, model, stack}, pipeline::{details, diagram, text}, symbols::{vars, view}, reference::{pages, test_support}, registers::{edit, model, values, test_support}, text_segment::{model, test_support} and so on. Only #[cfg(test)] mod tests blocks stay private; test-support modules become #[cfg(test)] pub mod. Make pub every item that another module uses (pub(crate) becomes pub; editor's DiagMark becomes pub). Fix in code every warning the export causes, never with an allow attribute: for clippy::new_without_default add impl Default delegating to new(); for len_without_is_empty add is_empty; for private_interfaces make the named type pub. Add no #[allow(dead_code)], no #[expect(dead_code)] and no crate-level lint allow.

M2 Splits (verbatim moves). Split app.rs into these files. app/mod.rs: MipsApp, Shell, the frame loop, handle_action / handle_command, ui_state, apply_settings_changes and the eframe::App impl. app/run.rs: the RC §8 RUN-00 list (describe_pc … track_waiting, including tick_run_loop, drain_events, report_halt, reset, step / back / over / out and run_to_cursor). app/assemble.rs: assemble, asm_options, recording and watching includes, and stale warnings. app/files.rs: new, open, save, save as, restore_session, replace_document, after_load, examples, recent files, the close request and dropped files. app/breakpoints.rs: sync_breakpoint_lines, clear_breakpoints, remember / restore, toggle_breakpoint, toggle_breakpoint_at_line and toggle_breakpoint_here (breakpoint toggles live only in this file). app/export.rs: the export flow and save_export. app/windows.rs: WindowsState with every window flag and state, show_windows and modal_open. Moved methods are pub(in crate::app), so the moved tests compile unchanged.

Split the test module verbatim into app/tests/{mod.rs (Harness + helpers), shell.rs, layout.rs, run.rs, assemble.rs, files.rs, breakpoints.rs, windows.rs}, by topic. These placements are fixed, because later packages own the tests by file:
- shell.rs: navigation_actions_focus_the_right_tab_and_fill_nav, f3_assembles_and_reports, edit_menu_commands_are_editor_requests, editor_shortcuts_are_left_for_the_editor, settings_commands, idle_execution_commands_explain_themselves, status_bar_shows_the_editor_cursor, status_bar_says_when_the_program_has_ended, title_format, panels_construct, starts_with_an_example_and_sets_the_title.
- layout.rs: view_commands_change_the_dock, panels_manage_their_own_scrolling.
- windows.rs: every_window_renders, unsaved_changes_prompt_before_new_file, close_request_with_unsaved_changes_is_intercepted, exit_without_changes_closes_immediately, included_files_are_shown_and_their_changes_noticed.
- breakpoints.rs: breakpoints_stay_on_their_lines_through_failed_assemblies_and_restarts, breakpoints_are_remembered_per_file, line_breakpoints_assemble_first_and_explain_empty_lines.
- The other tests go to the file of their topic.

Further moves. dialogs.rs becomes dialogs/{mod,syscall,unsaved,welcome,help}.rs, with their tests. LogKind, LogEntry, MessageLog, RepeatKey, MAX_LOG_ENTRIES and their tests move to panels/log.rs (pub use log::*; in panels/mod.rs). panels/text_segment/theme_audit.rs becomes src/theme_audit/mod.rs (#[cfg(test)], same tests), with empty children write_assemble.rs, run.rs and windows.rs. include_viewer.rs becomes include_viewer/mod.rs. Rename ReferencePanel to ReferenceBrowser and add panels/reference/dock.rs with pub struct ReferenceDock, which wraps a ReferenceBrowser with the same behaviour. Move Panels from app.rs into panels/mod.rs, and the TabViewer impl (Viewer) into workbench/viewer.rs (re-exported from workbench/mod.rs).

M3 Shared test harnesses (C19). Move the four panel harnesses verbatim into panels/testing/ (#[cfg(test)]):
- paint.rs from text_segment/test_support.rs (Harness, sample_program, loaded_machine).
- regs.rs from registers/test_support.rs (Harness, sample_program, press, type_text).
- editor.rs from editor/test_harness.rs (Harness, key, click).
- reference.rs from reference/test_support.rs (Harness, key, text).

panels/testing/mod.rs declares these modules. Each old file becomes a one-line re-export (pub use crate::panels::testing::paint::*; and so on), so every test compiles unchanged. Create empty panels/testing/audit.rs and scenarios.rs; they are filled in waves 2 and 9. These files are frozen afterwards (PLAN §0 rule 11).

M4 Empty modules. Create every file of PLAN §3.0 that does not exist yet. Each gets a one-line //! doc comment and its pub mod line in the parent (cfg(test) where §3.0 says so), and nothing else. CONTRACTS (wave 1) adds the contract items.

M5 mips-core type stubs (C17, no behaviour change). Add machine/call_stack.rs (CallFrame, FrameKind) and machine/preview.rs (RegSlot, MemPreview, Preview), declared from machine.rs and re-exported from lib.rs. Add RegTarget. Add these stub methods: Machine::call_stack returns &[], call_stack_dropped returns 0, preview_next returns None, exec_count returns 0, exec_counts is empty, last_div_by_zero returns None, and edit_registers / edit_memory write directly. Add Console::dropped_lines returning 0. Declare MachineEvent::DivByZero { pc: u32 }, which nothing emits yet. Give it a MachineEvent::DivByZero { .. } => continue arm in mips-cli run.rs (CLI output unchanged) and an empty arm in the GUI's drain_events.

M6 Shots harness (PLAN §0 rule 14; orchestrator addition).
- Add these dev-dependencies and nothing else; the Cargo.lock diff should only add what they need:
  - `egui_kittest = { version = "=0.36.2", features = ["eframe", "wgpu"] }`
  - `image = { version = "0.25", default-features = false, features = ["png"] }`
- Create `crates/mips-gui/src/shots.rs`, declared `#[cfg(test)] pub mod shots;` in lib.rs. Its API is frozen after this wave, and only these items are public:
  ```rust
  pub struct Shot { /* egui_kittest::Harness<'static, MipsApp>, built with .wgpu().with_size(..).build_eframe(..) */ }
  impl Shot {
      pub fn new(width: f32, height: f32) -> Self;                       // a fresh MipsApp as the app test Harness builds it (no Welcome, no stored state), pixels_per_point 1
      pub fn app(&mut self, f: impl FnOnce(&mut MipsApp)) -> &mut Self;  // set up state directly (settings, theme, document, machine), then run frames until idle
      pub fn example(&mut self, name: &str) -> &mut Self;                // open a bundled example the way the Examples menu does
      pub fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) -> &mut Self; // press + release, then run frames
      pub fn type_text(&mut self, text: &str) -> &mut Self;
      pub fn click(&mut self, pos: egui::Pos2) -> &mut Self;
      pub fn hover(&mut self, pos: egui::Pos2) -> &mut Self;
      pub fn frames(&mut self, n: usize) -> &mut Self;
      pub fn image(&mut self) -> image::RgbaImage;
      pub fn save(&mut self, path: impl AsRef<std::path::Path>) -> &mut Self; // creates the parent dirs and writes a PNG
  }
  pub fn out_dir(package: &str) -> std::path::PathBuf; // <workspace root>/target/shots/<package>
  ```
- Add one `#[ignore]` test, `shots_scaffold_smoke`:
  - Render `fact.asm`, assembled and stepped 52 times, at 1440×900 in Light and in Dark, to `out_dir("scaffold")`.
  - Assert that each image is not a single colour.
  - Read the PNGs yourself.
- If wgpu can't get an adapter on this machine, `Shot::new` panics with a clear message, and you say so in your report.

Gate:
- The 1,185 tests pass.
- Clippy is clean with `-D warnings`.
- `cargo test -p mips-gui -- --ignored shots_scaffold` writes the two PNGs.
- The app behaves exactly as before. Smoke run: open an example, assemble, step, run, and open every window.

**Acceptance.**

* PLAN §0.1 gate passes; test count = 1,185 (only use paths changed)
* mips-gui builds as the library mips_gui plus the binary mips-sim; main.rs only calls mips_gui::run()
* Every module declaration in mips-gui is pub mod (except #[cfg(test)] mod tests); the crate has no allow/expect(dead_code) and no crate-level lint allow
* Every file of PLAN §3.0 exists and is declared; app.rs, dialogs.rs, include_viewer.rs and panels/text_segment/theme_audit.rs no longer exist
* The four panel harnesses live in panels/testing/; the old test-support files only re-export them
* design/spec/ contains the five specs and PLAN.md
* Smoke run: behaviour identical to 89a0a50

### Wave 1

Contracts: every public type and signature of §3 compiles, including the APIs later packages publish, with transitional bodies. The app still looks and behaves as before.

#### CONTRACTS — Contracts: every public type and signature of §3 compiling, with transitional bodies and no visible change

* **Change ids:** SYSTEM-04, SYSTEM-07, SYSTEM-09, RUN-01 (types), WA-01 (types), WINDOWS-02 (types), SYSTEM-06 (types)
* **Owns:** `crates/mips-gui/src`
* **May touch (registration only):** nothing

**Brief.** You are the only wave-1 agent. Write every public item of PLAN §3 (C1–C21) with its exact signature, so that every later package compiles against it. Give each item a transitional body that keeps today's behaviour and look. §3 is your specification; read PLAN.md fully first. Also read SS §1.3, §5.1–5.2, §15, WN §17, RC §2.1 and §4, RB §2, and WA §2.1–2.2. Do not implement what later packages own beyond the transitional bodies described here; prefer simple, correct code. Mark every stub body // stub → <PACKAGE-ID>. Work in milestones; run the gate (PLAN §0.1) and commit after each.

M1 Theme surface (C1–C4, C10).

- theme.rs: ThemeId, PipeStage, Syn, the full Palette struct with every C1 field, palette() / palette_ctx() / tokens(), and Palette::{stage, is_phosphor}. LIGHT and DARK keep today's values for existing fields; every new field takes the nearest existing token; PHOSPHOR is DARK with id Phosphor. TOKENS (wave 2) sets the exact values.
- appearance.rs: visuals(id) and theme_id(choice, ctx), delegating to today's code.
- fonts.rs: the constants, PLEX_BUNDLED = false, install as a no-op and installed returning false.
- clock.rs: the C4 signatures, with bodies returning None or "just now".
- settings.rs per C10 and D60: ThemeChoice, Settings.phosphor, theme_choice() / set_theme_choice(), SettingsPage, SettingsFocus with page(), and live_check, lint_hints and listing_show_expansions with serde defaults.
- Command::SetTheme takes a ThemeChoice; settings_ui's THEMES lists the four choices; update settings_commands and the THEMES test deliberately; add LoadedState.last_reassemble_reason.

M2 Kit surface (C5). Every wb module and public item, with its exact signature. Bodies are the simplest egui equivalent: WbButton::show is ui.add_enabled with a Button showing the label and key text, icons::paint draws nothing, banner and notice are labels, modal and tool_window are egui::Window, text::font is the closest egui TextStyle font, metrics come from chrome_scale, and text_w is px × the font-size ratio.

M3 Stage-model surface (C6). Stage, DockGroup, LayoutMode (of, gutter and gap are real), StageLayout (serde exactly as C6), WorkbenchSnapshot, and a transitional Workbench that keeps today's single DockState and today's mips.dock persistence:
- dock() / dock_mut() return that one dock in every stage.
- switch sets the stage.
- focus(tab) sets stage = tab.stage(), unless tab.alias_in(stage) is Some, then calls docking::focus.
- is_open / is_active / toggle_tab go through docking.rs.
- toggle_group, view_toggles, reset, snapshot, restore and pop_out are minimal.
- show() draws today's DockArea with the Viewer that SCAFFOLD moved, and follows the per-tab Chrome protocol of C8.
- prepare, after_frame and set_input_waiting are no-ops.

persist::{load_workbench, save_workbench} wrap today's mips.dock code. docking::default_group places the 13 new tabs next to their nearest existing group, so Go to panel can open them. Add transitional View ▸ Stage ▸ Write / Assemble / Run rows in menus.rs (Action::SwitchStage), so that later waves reach every stage before the header exists. Write menus::tab_description for all 25 tabs.

M4 Panels surface (C7, C8, C18, C19).

- Tab with 25 variants and every method; titles, stages, groups and aliases are real data tables.
- TabBadge, BadgeMark, Chrome, the extended PanelCtx and its methods, and the Action and Nav additions (with ListingSelection, ListingKind, ListingSegment, EditorSelect).
- panels/live.rs: LiveSnapshot, complete.
- The C8 log extensions: LogTime, LogSource, the new LogEntry fields defaulting to None / General, and push_from, which sets the source.
- Panels with the new panel fields; tab_ui routes all 25 tabs with one named call each; badge, tab_bar_accessory and machine_strip dispatch.
- The 13 new panel structs with new / ui / badge / tab_bar_accessory and a one-line placeholder notice as body; the C18 hook methods with default bodies (None, no-op or false) on every panel.
- panels/testing/mod.rs: TestCtx. Every harness builds its PanelCtx through it and calls fonts::install and appearance::apply.
- handle_action gets a match arm for every new Action. SwitchStage calls workbench.switch; the others forward to the C21 hooks or log a "not available yet" Info.

M5 Run and build surface (C9, C11, C12).

- commands.rs per C9: ShellWindow is no longer Copy; EditorCommand gains Cut / Copy / Paste with labels; AsmState; EDITOR_KEYS. app/mod.rs::ui_state fills the UiState fields from today's state. can_run and run_label keep today's semantics (SHELL changes them in wave 3).
- run_state.rs: the types, RunView::default, and a classify that returns a minimal Phase. app/run.rs::update_run_view stores the situation every frame and maintains snapshot_gen by the observable-state rule of C11 and D65, without a throttle.
- run_controls.rs: the types, and run_controls() returning today's enablement with plain labels (HOOKS completes it).
- history_bar.rs: show() draws nothing.
- document.rs: the fields, including kept_build_at, and stub methods returning None, empty or Arc::default. build_report.rs: the data types.
- Add AssembleOutcome, and MipsApp::after_assemble in app/mod.rs. after_assemble takes over today's post-assemble focus logic, moved out of assemble(); assemble() calls it.

M6 Shell surface (C13–C16).

- header.rs, write_stage.rs, assemble_stage.rs and status_bar.rs: their types and functions, with transitional bodies. header::show renders a usable transitional header: a logo button opening menus::app_menu, three selectable stage tabs emitting SwitchStage, then today's toolbar::toolbar row. It returns HeaderResponse with anchors. The stage models are minimal; stale_strip returns false. status_bar::line_for maps today's StatusKind / StatusBarInfo data to a StatusLine. Rename the old status_bar::show to show_legacy, which today's frame loop keeps using, and add the new show(ui, &StatusLine). menus::app_menu shows today's six menus as submenus under the logo; export_menu lists the export rows.
- notify.rs: every C14 type and a minimal Notifier (status notes only: no cards, no policy); Shell::note goes through it. toasts.rs: show() draws nothing.
- dialogs/mod.rs: WindowCtx (including file_label, example and anchors) and PromptCtx. Every window's show takes &mut WindowCtx and returns its event type, and app/windows.rs handles every event (C15 forwarding). The export_sheet.rs stub emits Save with the default file name at once, which is today's flow. The reference_window.rs stub hosts a ReferenceBrowser in an egui::Window.
- BreakpointBook (C16) replaces Shell.bp_lines / bp_addrs with identical behaviour. New, with tests: record_hit on RunOutcome::Breakpoint, and clear_hits on load, assemble and Reset. breakpoints_into_session / breakpoints_from_session hold today's session code; eframe save and restore_session call them.

M7 Pre-declared APIs and hooks (C20, C21).

- Every C20 item with its exact signature in its publisher's file, with a trivial body.
- Every C21 app hook with today's behaviour or a no-op, called from the places C21 lists: on_timeline_reset from assemble, the load paths, reset and the reassembling branch of apply_settings_changes; cursor_loc from toggle_breakpoint_here and run_to_cursor; after_stop from every stop and input-wait site in app/run.rs, holding today's focus calls (TextSegment on a breakpoint, Messages on a runtime error, the console input on a wait), which leave app/run.rs.
- In panels/testing/mod.rs, the compile-only test contracts_are_reachable, which names every public path of C1–C20 (let _ = path; or use … as _;); the C21 hooks are covered by their call sites.
- In panels/mod.rs, tab_serde_names_are_stable, which pins the 25 serde names in order.

Preserve every feature, shortcut and window id. The frame loop still draws today's menu bar, toolbar, status bar and single dock (SHELL replaces them in wave 3). Storage is unchanged: mips.dock is still read and written until WORKBENCH-BASE.

**Acceptance.**

* PLAN §0.1 gate passes; test count ≥ 1,185 plus the new tests; every changed test listed in the commit message
* Every public item of PLAN §3 C1–C21 exists with the exact signature; contracts_are_reachable compiles
* tab_serde_names_are_stable pins the 25 names in the frozen order
* The app looks and behaves as at the end of wave 0 (menu bar, toolbar, status bar, single dock, mips.dock), plus the View ▸ Stage rows and breakpoint hit counting
* Every stub body is marked // stub → <owner> with the owning package id
* No Color32 literal outside theme.rs in new code; no TextStyle::Name entries

### Wave 2

Foundation bodies in parallel: tokens, fonts and the audit helper; the wb kit; the core engines; run controls, editor hooks and transitional panels; the per-stage workbench with persistence.

#### TOKENS — Tokens, appearance, font hook, clock and the readability-audit helper

* **Change ids:** SYSTEM-01, SYSTEM-02, SYSTEM-03, SYSTEM-20 (audit helper)
* **Owns:** `Cargo.lock`, `crates/mips-gui/Cargo.toml`, `crates/mips-gui/build.rs`, `crates/mips-gui/assets/fonts/README.md`, `crates/mips-gui/src/theme.rs`, `crates/mips-gui/src/appearance.rs`, `crates/mips-gui/src/fonts.rs`, `crates/mips-gui/src/clock.rs`, `crates/mips-gui/src/panels/testing/audit.rs`, `crates/mips-gui/src/theme_audit/mod.rs`
* **May touch (registration only):** nothing

**Brief.** Give the theme surface its real values and behaviour. The signatures are frozen (PLAN §3 C1–C4, and C19 for the audit). Read SS §1 (all), §2.1 and §12 (theme / appearance / fonts tests), WA §1.1 (derived tokens), WN §1.1, and PLAN D2, D7, D60, D63. Boards: 2-system/SysDesignLight.png, SysDesignDark.png, SysDesignPhosphor.png, SysRunDark.png, SysRunPhosphor.png.

- theme.rs: the exact Light / Dark / Phosphor values of SS §1.1 for every C1 field: window tokens, stage chips, syntax, datapath, and the derived WA tokens token_hover_bg, expansion_bg, on_error, on_primary_muted and bp_ghost. Each legacy alias equals its canonical field. Tests: tokens_meet_contrast (the six documented exceptions of SS §1.2 listed explicitly), status_tokens_on_status_bg, ink_tokens_on_tints, palette_resolves_from_visuals, phosphor_highlight_inverts.
- appearance.rs per SS §1.4: visuals(id), theme_id(choice, ctx) and apply. Light visuals get the light style; Dark and Phosphor get the dark style; Phosphor maps Body, Button, Small and Heading to Monospace. Tests: visuals_follow_theme, phosphor_text_is_mono, themes_map (Phosphor → ThemePreference::Dark), apply_sets_context_style.
- Font hook (C3, SS §2.1, errata §1.1). Cargo.toml gets build = "build.rs". build.rs emits cargo::rustc-check-cfg=cfg(mips_plex_fonts) and cargo::rerun-if-changed=assets/fonts, and sets cargo::rustc-cfg=mips_plex_fonts only when all seven TTFs exist. Write assets/fonts/README.md (file names, SIL OFL). install(ctx) registers the named families with ctx.set_fonts: Plex when bundled, otherwise fallback copies of egui's fonts. installed(ctx) reads the live font definitions (ctx.fonts(|f| f.definitions()…) contains every named family), never a marker. Document on install that it must run before the first pass (MipsApp::new, harness setup): set_fonts applies only from the next pass, and laying out a named family before then panics. Note in a doc comment that, without Plex, the fallback copies make weights 500 / 600 / 700 look alike. Tests: named_families_always_registered, family_falls_back_without_install, installed_is_false_until_the_next_pass.
- Dependencies and clock: add chrono (default-features = false, features ["clock", "std"]) and regex-lite, each pinned with = to an exact version at least two weeks old. Write clock.rs per C4, with tests that use a fixed-offset helper.
- panels/testing/audit.rs (C19): audit(ctx, &FullOutput, &AuditOptions) -> Vec<AuditProblem>. It walks the clipped shapes in paint order and, for each text run, finds the topmost filled rect under it, then checks:
  - the contrast against MIN_CONTRAST (2.2), with disabled text and AuditOptions.dimmed regions exempt;
  - the DS placement rules of SS §1.2, by comparing colours with the active palette's tokens: faint only on panel or canvas; in Light, label / ok / warn never on field; in Dark, error never on field; Phosphor highlight fills carry only #050805 text;
  - the six documented exceptions, which are allowed.

  assert_readable(ctx, &FullOutput) panics with one line per problem. Unit-test every rule with hand-built shapes.

- theme_audit/mod.rs: apply the real visuals with appearance::apply for Light, Dark and Phosphor, install the fonts, and use audit() for the panels it already covers.

Colour values exist only in theme.rs. KIT builds wb in parallel against these field names.

**Acceptance.**

* PLAN §0.1 gate passes
* cargo build succeeds with and without the Plex cfg (cfg only set when all seven TTFs exist); build.rs reruns when assets/fonts changes
* Every token of SS §1.1 has its exact value in all three themes; contrast tests pass with only the six documented exceptions
* audit() unit tests cover every rule; theme_audit runs in Light, Dark and Phosphor
* chrono and regex-lite pinned with =; no other dependency added

#### KIT — wb design-system kit

* **Change ids:** SYSTEM-05, WINDOWS-01, WINDOWS-04, WINDOWS-19
* **Owns:** `crates/mips-gui/src/wb`
* **May touch (registration only):** nothing

**Brief.** Implement every wb item of PLAN §3 C5. CONTRACTS froze the signatures. Read SS §2.2–2.3 and §3 (all), WN §1.2–1.4 and §3, WA §1.2–1.3, RB §1.2–1.3, and RC §1. Boards: 2-system/SysDesignLight.png, SysDesignDark.png, SysDesignPhosphor.png, 5-windows/WbWindow.png, WinToasts.png, WinSettings.png.

- text: the C5 roles. Sans size = mock px / 12.5 × font_size; mono size = mock px / 13 × code_font_size, with the sizes read from the text styles that appearance::apply installs. Tracking via extra_letter_spacing; caps; Phosphor uses the mono family for every role. family() returns a named family only when fonts::installed. Also glyph_or and missing_glyphs. label_with_glyphs lays the text out with a placeholder space for every char that glyph_icon knows and paints those glyphs with icons, so "Run ▸ (F5)", "⋯ 16,380 words" and "✔ program finished" render without Plex.
- icons: vector painters for every Icon, sized to the rect; disc, inline, icon_label; glyph_icon(char) covering ▾ ▸ ◂ ● ○ ◐ ◔ ▲ ▼ ✕ ✖ ✓ ✔ ◀ ▶ ❚ ⤢ → ← ↑ ↓ ⮩ ↺ ↻ ↶ ↷ ⚙ ⚠ ⏳ ✎ ◆ ◇ ■ ƒ ⌕ ⋯ ★.
- Controls: button (every kind, including the dark two-line disabled tip, and measure), checkbox16, radio14, key_chip, link, small_button; tabs (stage_tabs, segmented); chip, toggle_chip, dropdown_chip; banner, notice, notice_strip, notice_tail.
- Structure: menu rows and frames, context_menu; table helpers (row_bg fills + 4 px bars, dashed rules and rects, header_cell); text_field states; focus (track, keyboard_nav, and ring, shown only for keyboard focus); tooltip::dark; metrics (including text_w), space, canvas (grid, Phosphor scanlines).
- Window chrome: modal with scrim, caption above, and Esc / backdrop / ✕ reasons; tool_window with an in-frame title bar; section_title, footer, clamp_window; bitfields.

Tests: every_text_glyph_renders (extends toolbar's ui_glyphs_render; SHELL-HEADER deletes the old test in wave 3), icons_paint_shapes, glyph_icon_covers_the_spec_glyphs, label_with_glyphs_paints_known_glyphs, buttons_use_tokens, focus_ring_only_for_keyboard, window clamp / scale / render in three themes, text_w_scales_with_the_font_sizes.

TOKENS sets the palette values in parallel, so tests compare against palette fields (p.accent, p.field, …), never against literal colours. Do not edit files outside wb/.

**Acceptance.**

* PLAN §0.1 gate passes
* Every C5 item behaves as SS §3 and WN §1.4 describe; no Color32 literal in wb/
* The listed tests pass in Light, Dark and Phosphor

#### CORE-A — mips-core: call stack, exec counts, undoable edits, dialog replay, division-by-zero event, deepest call, opt-in key queue cap

* **Change ids:** RUNCORE-01, RUNCORE-02, RUNCORE-04, RUNCORE-05 (opt-in), RUNCORE-06, RBC-01 (call frames, undoable edits), RBC-19 (core part), WA Q16 (deepest call)
* **Owns:** `crates/mips-core/src/machine.rs`, `crates/mips-core/src/machine/call_stack.rs`, `crates/mips-core/src/machine/code_map.rs`, `crates/mips-core/src/machine/goals.rs`, `crates/mips-core/src/machine/tests.rs`, `crates/mips-core/src/machine/test_support.rs`, `crates/mips-core/src/history.rs`, `crates/mips-core/src/syscalls/dialogs.rs`, `crates/mips-core/src/syscalls/mod.rs`, `crates/mips-core/src/lib.rs`, `crates/mips-core/src/mmio.rs`, `crates/mips-core/src/config.rs`
* **May touch (registration only):** nothing

**Brief.** Replace the SCAFFOLD stubs of PLAN §3 C17 with real behaviour; signatures are frozen. Read RC §10, RB §11.1–11.2, §11.4, DESIGN.md §4.7 (stepping and undo), and PLAN D28, D31, D32, D42, D49. Before changing anything, record the benchmark baseline with cargo test --release -p mips-core -- --ignored benchmark and put the printed figure in your report (PLAN §0.1).

1. Call stack (machine/call_stack.rs). Push a CallFrame { entry = target, call_site, return_addr = value written to $ra or rd, sp_at_call = $sp, args = $a0..$a3, kind: Call } on every executed linking instruction that actually links (jal, jalr, bal; bgezal/bltzal only when taken; with delay slots on, at the point the link is written). On a return (jr rs) pop the newest Call frame whose return_addr == target and whose sp_at_call <= current $sp, together with every frame above it (handles non-local returns and recursion, same rule as Goal::Return). Exception entry pushes FrameKind::Exception { cause } (entry = handler address, return_addr = EPC); eret pops the newest Exception frame and anything above it. Cap 1,000,000 frames; count the rest in call_stack_dropped(). Cleared by load and reset. StepRecord gains a call delta (None | Pushed | Popped(Vec<CallFrame>)) so step_back restores the stack exactly.
2. Execution counts: Vec<u64> indexed like the CodeMap text entries (u32 would overflow after about 14 minutes of a tight loop at 5 M/s), incremented when a step completes at an assembled address, decremented by step_back, cleared by load/reset; exec_count(addr), exec_counts(). No HashMap on the hot path.
3. Undoable debugger edits: edit_registers(&[(RegTarget, u32)]) and edit_memory(addr, bytes) apply the change and push a StepRecord flagged as an edit (cpu snapshot + memory journal; stats and trace untouched) so step_back undoes the newest edit first; with history_limit = 0 they apply without a record. stats.instructions never counts edits.
4. Dialog replay (RUNCORE-04): keep the consumed DialogResponse in the StepRecord; step_back pushes it on a replay stack; the next dialog syscall consumes it without raising an IoRequest; a respond_dialog/push_input that differs clears the stack.
5. Silent division by zero (RUNCORE-06): when div/divu executes with divisor 0 (no exception, HI/LO unchanged as MARS), emit MachineEvent::DivByZero { pc } (declared by SCAFFOLD; never MachineEvent::Info, so mips-cli, which ignores the variant, prints exactly what it prints today) once per execution, and record the address for last_div_by_zero() until HI/LO are written again, a reset, or step_back past it. Detect it in machine.rs before executing (do not edit cpu/exec.rs, owned by CORE-B).
6. Deepest call (D28): Machine::deepest_call() -> Option<DeepestCall { depth, entry }>, the high-water mark of Call frames since load or reset (not lowered by step_back), with the entry address of the innermost frame at the moment it was reached.
7. Key queue cap (RUNCORE-05, opt-in, D31): MachineConfig.key_queue_cap: Option<usize>, serde default None, which keeps today's unbounded queue; Devices::KEY_QUEUE_CAP = 16. With Some(n), push_key beyond n keys drops the key and counts it in Devices::dropped_keys(), which clear_queued_keys, load and reset set back to 0. Machine applies the config on load, reset and set_config. mips-cli builds its MachineConfig with ..Default::default(), so it is unaffected.

Tests (machine/tests.rs): recursion depth and exact frames for factorial, jalr, bal-family taken/not taken, delay slots on/off, exceptions + eret, jr $ra without a call, step back across calls restores frames; exec counts with step-back symmetry and reset; edits undone by step_back before instructions, no record at limit 0, step counts unaffected; dialog replay after step_back; DivByZero emitted once per execution and never as Info; deepest_call for factorial and a mutual recursion; the key cap off leaves behaviour unchanged, the cap on drops and counts. Keep the 5 M instructions/s benchmark and recheck the ~0.7 KB/step history figure (report it).

**Acceptance.**

* PLAN §0.1 gate passes; cargo test -p mips-core adds the listed tests
* Benchmark (cargo test --release -p mips-core -- --ignored benchmark) at most 10 % slower than the recorded baseline and still ≥ 5 M instructions/s; both numbers in the report
* call_stack()/exec_count()/edit_*()/last_div_by_zero()/deepest_call()/dropped_keys() behave as specified; no signature in PLAN §3 C17 changed
* mips-cli builds and its tests and output are unchanged

#### CORE-B — mips-core: side-effect-free preview of the next instruction, console dropped lines, assembler symbols on failure

* **Change ids:** RUNCORE-03, RBC-01 (Console::dropped_lines), WA-02
* **Owns:** `crates/mips-core/src/machine/preview.rs`, `crates/mips-core/src/cpu/exec.rs`, `crates/mips-core/src/cpu/exec/fpu.rs`, `crates/mips-core/src/cpu/mod.rs`, `crates/mips-core/src/io.rs`, `crates/mips-core/src/assembler/mod.rs`, `crates/mips-core/src/assembler/tests/errors.rs`
* **May touch (registration only):** nothing

**Brief.** Implement Machine::preview_next and Console::dropped_lines with the frozen signatures of PLAN §3 C17. Read RC §10 (RUNCORE-03), RC §3.7 (how hints use the preview) and RB §11.3.

preview_next(&mut self) -> Option<Preview> in machine/preview.rs (a child module of machine, so it may read Machine's private fields; do not edit machine.rs, owned by CORE-A this wave): decode the word at the PC (None when nothing executable). Stores and loads from the MMIO region are computed, never executed (address, size, value; loads read with peek). Every other instruction runs cpu::exec::execute on a clone of CpuState against the real memory, on paths that never write (debug_assert that mem.generation() is unchanged). Fill writes (GPR, FPR pair halves, HI/LO, CP0, FCC), mem, taken for conditional branches, next_pc (delay slots respected), exception (e.g. overflow, misaligned access, trap) and syscall = Some($v0) for syscall without running it. No observable change to the machine (status, stats, console, devices, history, trace). Adjust only visibility in cpu/exec.rs, cpu/exec/fpu.rs, cpu/mod.rs if needed.

Console::dropped_lines(): count of newline characters in text discarded by the 4 MiB retention (discard_before), reset by clear.

Tests: property test over every program in examples/ (step up to a few thousand instructions, skipping steps that need input): before each step, preview_next() equals the effect of step() (register writes, memory access, taken, next PC, exception) and memory generation is unchanged; targeted tests for lw/sw/sb misaligned, add overflow, beq taken/not, jal with delay slots on, mtc0/eret, div, lwc1/swc1/ldc1, syscall; dropped_lines counting across several discards and after clear.

AsmReport (WA-02): add symbols: Vec<Symbol> and data_items: Vec<DataItem>, filled from passes::Output on success and on failure, with a test in assembler/tests/errors.rs. WA-MODEL (wave 3) uses them in BuildReport::build.

Benchmark: if you change cpu/exec.rs beyond visibility, run cargo test --release -p mips-core -- --ignored benchmark before and after; at most 10 % slower (PLAN §0.1).

**Acceptance.**

* PLAN §0.1 gate passes
* Property test runs over all example programs and passes
* preview_next never mutates the machine (status/stats/console/devices/history/trace/generation asserted in tests)
* No change to files outside ownsFiles (machine.rs untouched)
* AsmReport.symbols and data_items are filled on success and failure (test)

#### HOOKS — Run controls, basic run classifier, editor hooks and transitional panel bodies

* **Change ids:** RUN-06, RUN-01 (basic classify), SYSTEM-09 (hook bodies)
* **Owns:** `crates/mips-gui/src/run_controls.rs`, `crates/mips-gui/src/run_state.rs`, `crates/mips-gui/src/run_loop.rs`, `crates/mips-gui/src/history_bar.rs`, `crates/mips-gui/src/panels/editor.rs`, `crates/mips-gui/src/panels/code_view.rs`, `crates/mips-gui/src/panels/variables.rs`, `crates/mips-gui/src/panels/encoding.rs`, `crates/mips-gui/src/panels/stack.rs`, `crates/mips-gui/src/panels/devices.rs`, `crates/mips-gui/src/panels/registers.rs`, `crates/mips-gui/src/panels/console.rs`
* **May touch (registration only):** nothing

**Brief.** Fill in the behaviour behind the contracts that the shell and the transitional UI need first. The signatures are frozen (PLAN §3). Read RC §2.2, §4 (all) and §5, SS §15 (needed from other areas), WA §3.2 (editor hooks), and PLAN D4.

- run_controls.rs, complete per RC §4: labels, keys and styles per phase; enablement; two-line disabled tips; speed and breakpoint texts; the primary (Run / Continue / Pause / Run again) per RunSituation. Table tests. Also run_loop::speed_short ("30/s", "1,000/s", "Max"). From the wave-2 merge on, the output of run_controls() is frozen: RUN-MODEL and SHELL-HEADER rely on it.
- run_state::classify, basic: Idle, Ready, Running{goal, sleeping}, Waiting(IoRequest), Paused, Finished{code, exit2}, DroppedOff, and Stopped with the obvious Stop kinds (MemFault, Overflow, Trap, Break, ReservedInstruction, InvalidSyscall, else Other). Leave overlays at their defaults; RUN-MODEL completes them in wave 3. One test per phase.
- history_bar::show draws only the HISTORY label and the step label of the 30 px bar. R-STORY implements it in wave 4.
- EditorPanel hooks (C18): can_undo / can_redo from the TextEdit undoer state, has_selection, and status_hint returning None. editor::caret_target reuses reference_at_caret's lookup without its side effects. EditorRequest::{Cut, Copy, Paste} refocus the TextEdit, then send ViewportCommand::RequestCut / RequestCopy / RequestPaste. Test each.
- Transitional panel bodies (C18), with no feature lost:
  - CodeViewPanel wraps its own TextSegmentPanel; selected_loc / select_loc map the inner selection to and from its SourceLoc.
  - VariablesPanel wraps a SymbolsPanel.
  - EncodingPanel wraps an InspectorPanel.
  - StackPanel wraps a MemoryPanel in its stack view.
  - DevicesPanel shows a Bitmap | Keyboard segmented switch over the shared panels.
  - RegistersPanel::{gpr_ui, fpu_ui, cp0_ui} select the sub-view and hide the inner switcher; badge(tab, cx) returns None.
  - ConsolePanel::summary comes from the console's last line and input state.

Tests: a run_controls table over every RC §4 row, classify per phase, the editor hooks, a select_loc round trip, and each wrapper rendering in a TestCtx.

**Acceptance.**

* PLAN §0.1 gate passes
* run_controls() matches every RC §4 row (table test); its output is frozen from here on
* Every transitional panel renders through Panels::tab_ui; Go to panel opens all 25 tabs
* Editor hooks report undo / redo / selection correctly; Cut / Copy / Paste requests reach the TextEdit
* CodeViewPanel::select_loc / selected_loc round-trip

#### WORKBENCH-BASE — Per-stage docks, normalisation, focus, viewer and dock chrome, persistence and migration

* **Change ids:** SYSTEM-06, SYSTEM-08, SYSTEM-17, RBC-15, RBC-16 (superseded by SYSTEM-08)
* **Owns:** `crates/mips-gui/src/workbench`, `crates/mips-gui/src/docking.rs`, `crates/mips-gui/src/persist.rs`, `crates/mips-gui/src/app/tests/layout.rs`
* **May touch (registration only):** nothing

**Brief.** Replace CONTRACTS' single-dock Workbench with the per-stage model behind the frozen API of PLAN §3 C6. Read SS §4.1–4.3 (with the errata of PLAN §1.1), §5 (all), §12 (workbench and persist tests) and §13, RB §2.2–2.3, RC §6, and PLAN D5, D6, D11, D15. Boards: 1-wb/WbWrite.png, WbAssemble.png, WbRun.png, DockWrite.png, DockAssemble.png, DockRunTop.png, DockRunBottom.png, DockConsole.png.

- workbench/mod.rs + layout.rs:
  - per-stage DockStates; the default trees of SS §5.3, with fractions computed from the Wide px targets for the body rect at creation;
  - switch; focus with aliases (SS §5.7; focus removes the tab from hidden_tabs); is_open / is_active;
  - toggle_tab: hiding removes the tab and pushes it to hidden_tabs; showing re-adds it in its home group;
  - toggle_group and view_toggles (SS §5.6); reset (clears hidden_groups, hidden_tabs and user_sized); snapshot / restore; a basic pop_out (detach into a floating window at 70 % of the body);
  - normalisation of SS §5.5 every frame for the active stage, skipping tabs in hidden_tabs or in hidden groups.
- workbench show(ui, panels, cx) (C6):
  - paint wb::canvas::grid behind the dock;
  - draw the DockArea: id ("wb-dock", stage, compact), the flags of SS §4.3, and dock_style from tokens with fill_tab_bar = false and minimum_width = None;
  - draw the leaf frames;
  - run the per-tab Chrome protocol of C8 (RBC-15). In on_tab_button, record each leaf's last tab right edge and paint the 3 px active bar, the badge marks (Panels::badge → title "{title} · {text}" + painted BadgeMark) and the keyboard focus ring. Before each Panels::tab_ui call, set cx.chrome.accessory_hidden (free width < 60 px) and bottom_inset, and draw Panels::tab_bar_accessory into the bar slot from inside TabViewer::ui (the leaf clip covers the bar). Reset both after the tab;
  - primary leaves hide their tab bar; allowed_in_windows and is_closeable follow D5;
  - Compact / Medium layouts, the drawer, More ▾, anchoring and the merged-dock caption belong to WORKBENCH (wave 7). Draw the Wide trees at every width for now.
- docking.rs: the free functions take &Workbench / &mut Workbench and delegate. Update their tests to workbench groups.
- persist.rs per SS §5.8 and the C6 serde rules:
  - keys mips.wb.{write,assemble,run,run_compact,meta};
  - per-stage decode: a stage that fails to decode (corrupt, unknown Tab, missing dock) gets its default and a LayoutNote;
  - repair through normalisation;
  - legacy mips.dock → defaults + the one-time notice, returned to the shell, which logs it; mips.dock is never written again.

  Tests: round_trips_every_stage, legacy_dock_resets_once_with_notice, corrupt_stage_key_resets_only_that_stage, unknown_tab_variant_resets_stage_without_panic, missing_new_tab_is_added, hidden_tabs_round_trip, phosphor_choice_round_trips_and_reads_as_dark (D60: the RON holds theme: Dark and phosphor: true), old_settings_without_new_fields_load.

- app/tests/layout.rs: update view_commands_change_the_dock deliberately (ToggleTab hides a tab, which stays hidden across frames; Focus shows it again) and panels_manage_their_own_scrolling (the Viewer lives in workbench/viewer.rs; iterate Tab::ALL). Add default_layouts_hold_their_stage_tabs_once, primary_leaf_rejects_other_tabs, focus_uses_aliases, toggle_tab_survives_normalisation, accessory_hidden_is_per_leaf, run_and_compact_trees_use_distinct_ids.

**Acceptance.**

* PLAN §0.1 gate passes
* After the wave merge, the three stages show the SS §5.3 default trees at 1440 × 900 (reach the stages via View ▸ Stage)
* ToggleTab hides a tab until Focus, Go to panel or Reset layout shows it again
* Old storage with mips.dock loads with the one-time notice; mips.dock is never written
* The accessory slot and accessory_hidden work per leaf (test)

### Wave 3

The Workbench shell (frame loop, routing, header, status bar), the Write/Assemble data layer and the run model.

#### SHELL — Shell frame loop, stage routing and auto-switch, shortcuts, modal rules, deliberate test updates

* **Change ids:** SYSTEM-10 (frame loop, routing, auto-switch), SYSTEM-11 (frame wiring), SYSTEM-13 (frame wiring)
* **Owns:** `crates/mips-gui/src/app/mod.rs`, `crates/mips-gui/src/app/windows.rs`, `crates/mips-gui/src/commands.rs`, `crates/mips-gui/src/shortcuts.rs`, `crates/mips-gui/src/menus.rs`, `crates/mips-gui/src/app/tests/mod.rs`, `crates/mips-gui/src/app/tests/shell.rs`, `crates/mips-gui/src/app/tests/windows.rs`
* **May touch (registration only):** nothing

**Brief.** Switch the app to the Workbench shell (SS §4.4) and implement stage routing. The contracts are frozen (PLAN §3). SHELL-HEADER and SHELL-STATUS build header.rs, status_bar.rs, write_stage.rs and assemble_stage.rs in parallel: call only their C13 functions, and do not assert their output in your tests. Read SS §4 (all), §5.7, §8.5, §9.3–9.4, §10, §12 (updated tests) and §13, WN §17, and PLAN D3, D4, D8, D10, D11, D13, D14, D58, D61, D62.

- Frame loop, in the SS §4.4 order:
  - Remove the menu-bar and toolbar panels.
  - Header: Panel::top calling header::show(ui, &HeaderCtx, &mut commands), with StageInputs filled by MipsApp::stage_inputs(). It precomputes unsaved_edits, dirty_since, stale_edits, problem_counts and kept_build_at from the Document methods (C13). Keep HeaderResponse.anchors for WindowCtx.
  - Status bar: Panel::bottom with status_bar::show(ui, &status_bar::line_for(stage, &inputs)). STEP opens Statistics; PC focuses Machine.
  - The Run-stage history bar panel (history_bar::show).
  - CentralPanel: workbench.prepare(body, mode), then exactly one workbench.show(ui, &mut panels, &mut cx). After it, read and clear chrome.state_edited and call on_state_edited().
  - Then popups and windows; toasts::show anchored to the workspace rect and the bottom chrome; Phosphor scanlines (wb::canvas::scanlines); the drop hint, restyled with wb (SS §13).
  - Then workbench.after_frame(). schedule_repaint includes notifier.next_deadline. Call workbench.set_input_waiting(waiting) every frame.
- handle_action routing per SS §5.7, with D10, D13 and D14:
  - Focus, GotoSource (main file → Write + editor line; included file → Included-file window), ShowInText, ShowInMemory, ShowReference (Write → dock card; other stages → Reference window), SwitchStage (entering Assemble assembles per D14), OpenSettingsAt, FocusConsoleInput, Note → notifier, PopOut, ShowInPipeline / ShowInStack (nav + focus), OpenExportSheet, OpenReferenceWindow.
  - RunAgain, and F5 when halted (D4: UiState::can_run is true when halted; run_label is "Run again").
  - JumpToLatest, RewindTo, SetBreakpointEnabled and LocateInclude forward to their C21 hooks.
- after_assemble (C21):
  - explicit success → Assemble if show_text_after_assemble, with Report focused when there are warnings;
  - explicit failure → Assemble + Report;
  - automatic failure → stay, with an Error notice carrying Open Messages.

  Run commands from Write or Assemble → Run.

- after_stop (C21), called from app/run.rs, owns every reaction to a stop or an input wait (SS §5.7, D66): breakpoint, halt or runtime error in Run → stay (breakpoint: focus Code; runtime error: focus Messages, which keeps Run); in Write → a notice with Show (NoticeAction::ShowStage(Run)); in Assemble → switch to Run. Input wait in Run → focus the console input (Compact: the drawer opens through set_input_waiting); in Write → a Warning notice with Go to console (FocusConsoleInput); in Assemble → switch to Run. Notices go through NoticeBuilder and the notifier; the cards arrive with NOTIFY. Never focus TextSegment on a stop.
- Undo dispatcher for NoticeAction::Undo tokens: layout → Workbench::restore; breakpoints → restore_breakpoints (C21); settings → replace the settings, then apply_settings_changes.
- shortcuts.rs: ShellKey::StageWrite / StageAssemble / StageRun on Ctrl+1/2/3 (exact modifiers), with a HELP section Stages. EDITOR_KEYS (C9: Ctrl+F, Ctrl+H, Ctrl+G, Ctrl+/) are consumed by the shell only when the stage is not Write: it switches to Write, then sends EditorRequest::{Find, Replace, GotoLine, ToggleComment}. In Write the editor keeps handling them, so editor_shortcuts_are_left_for_the_editor stays green.
- Modal rule (C15, D61): modal_open() covers the unsaved prompt, the syscall dialogs, Settings, Welcome, Shortcuts, About and the Export sheet. The Reference window and the tool windows never block shortcuts. Harness::new() closes Welcome; add Harness::with_welcome() for the tests that need it.
- menus.rs (transitional until MENU): app_menu gains Theme ▸ Light / Dark / Follow system / Phosphor (ThemeChoice), the VIEW group toggles from Workbench::view_toggles (Command::ToggleGroup), and Edit ▸ Cut / Copy / Paste with the D58 rules (switch to Write first). Drop the View ▸ Stage rows, since the stage tabs exist now. export_menu rows emit Command::Export.
- Window plumbing: fill WindowCtx.file_label (example name or file name), example and anchors every frame.

Tests updated deliberately (same intent, new structure; list them in the commit message):
- navigation_actions_focus_the_right_tab_and_fill_nav: the SS §5.7 table in all three stages.
- f3_assembles_and_reports: failure → Assemble + Report.
- edit_menu_commands_are_editor_requests: switches to Write.
- settings_commands.
- idle_execution_commands_explain_themselves: F5 when halted runs again.
- every_window_renders: the app menu, the Reference window and the toast layer.
- status_bar_shows_the_editor_cursor: asserts the editor's own cursor line and column, because the cursor leaves the status bar.

New tests: ctrl_digits_switch_stages, editor_shortcuts_work_from_every_stage, modal_windows_block_shortcuts_but_reference_does_not, stage_routing_follows_the_table, auto_switch_rules (including breakpoint_stop_focuses_code_only_in_run and stops_in_write_notify_instead_of_switching), f5_when_halted_runs_again.

**Acceptance.**

* PLAN §0.1 gate passes; every changed test listed in the commit message
* No menu bar or toolbar panel remains; app/mod.rs calls workbench.show exactly once per frame
* Every SS §5.7 routing row and auto-switch rule has a test; Ctrl+1/2/3 switch stages; Ctrl+F/H/G and Ctrl+/ work from every stage
* F5 when halted runs again; modal_open follows the C15 rule; Harness::new() starts without Welcome
* Smoke run on the merged wave: stages switch by tabs and Ctrl+1/2/3; all 25 tabs render in their stage; themes switch; every window opens

#### SHELL-HEADER — Header (full), stage toolbars, Write/Assemble header and status models, Assemble stale strip

* **Change ids:** SYSTEM-11, WA-20
* **Owns:** `crates/mips-gui/src/header.rs`, `crates/mips-gui/src/toolbar.rs`, `crates/mips-gui/src/write_stage.rs`, `crates/mips-gui/src/assemble_stage.rs`
* **May touch (registration only):** nothing

**Brief.** Finish the 56 px header and the pure Write/Assemble models. Contracts: PLAN §3 C13 (frozen), wb kit C5, run_controls C11. Read SS §6 (all), §3.3–3.4, §3.11, WA §3.2, §5.2, §5.4 (dock-wide stale strip), RC §4, PLAN D1, D10, D14, D18, D22. SHELL wires header::show into the frame loop in parallel, and WA-MODEL and RUN-MODEL change the Document and the run model in parallel: build every test input (StageInputs with its precomputed fields, RunControls, RunSituation) by hand, and never call Document methods or run_controls() in tests. Boards: 1-wb/WbWrite.png, WbAssemble.png, WbRun.png, 3-states/WbWriteEmpty.png, WbAssembleFailed.png, WbAssembleStale.png, 4-more/WbAssembleWarnings.png, WbAssembleIncludeMissing.png, WbRunHistStart.png, WbRunHistOff.png (dark tip), 2-system/SysNarrow1280.png, SysNarrow1024.png, 5-windows/WbWindow.png (open logo).

- write_stage.rs: header(inputs) with New, Open…, Save Ctrl+S, ↶ Undo, ↷ Redo, Find Ctrl+F (painted icons) and primary Assemble F3; enable rules of WA §3.2 (blank doc disables Save/Undo/Find/Assemble, hint nothing to assemble yet); status(inputs) with the full WA §3.2 status table and SS §8.3 precedence (EDITING, {FILE} · UNSAVED, NOT ASSEMBLED / ASSEMBLED {hh:mm} / CHANGED SINCE {hh:mm}, {k} FILES, EMPTY, encoding item, editor hints, pending prompt OPENING {NAME}…, EDITING LOCKED); assemble_available.
- assemble_stage.rs: header per WA §5.2 (Re-assemble F3, Export dump… = HeaderAction::ExportMenu disabled when failed, Back to edit, primary Start run / Re-assemble & run / Run old build / disabled per outcome with hint and Tone; a failed build with inputs.kept_build_at and auto-assemble off gives Run old build F5 per D18 and D22); status per WA §5.2 and SS §8.3 (● ASSEMBLED, ▲ ASSEMBLED · N WARNINGS, ↻ OUT OF DATE, ✕ ASSEMBLY FAILED, MISSING FILE, never assembled); run_available; plus pub fn stale_strip(ui: &mut Ui, cx: &mut PanelCtx) -> bool drawing the WA §5.4 dock-wide strip (Out of date + source changed since {hh:mm} ({k} edits) or include variant + Re-assemble F3 chip emitting Action::Assemble), used by the Assemble dock panels in wave 6. Times via clock::hh_mm with clock::ago fallback.
- header.rs: logo button (closed with painted caret, hover raised, open = primary fill) handing its Response to menus::app_menu; stage tabs with greying and tooltips (Ctrl+N); divider; stage controls rendered with wb::button from StageHeader / RunControls (primary, pause, success-primary fills; dark two-line tip on disabled Back); hint text with tone; Speed button popup (radio rows over SPEED_PRESETS, label Speed {speed_short} ▾, setting not effective speed); right group Breakpoints N (Run), gear (Settings), ? (Reference window); HeaderResponse.anchors carries the rects of Breakpoints, gear and ? (C13), so the Breakpoints window can anchor under its button. Responsive SS §6.5: Medium short labels (30/s ▾, painted dot + N), Compact More ▾ (Step Out F11, Reset F12, rule, Speed ▸ submenu, Breakpoints… (N)) placed before the primary so Continue stays last; header::fit() measures with the active fonts and moves Over then Step into More ▾, then hides the hint; Write/Assemble compact rules. Keyboard focus ring on every control.
- toolbar.rs: keep reusable helpers and tooltips used by the header; keep or move its tests (the_breakpoint_counter_names_real_menu_items stays valid); delete ui_glyphs_render, which KIT's every_text_glyph_renders replaces.

Tests: write_and_assemble_lines (every row of SS §8.3 through write_stage::status / assemble_stage::status), header_controls_fit_and_never_overlap at 1440, 1280, 1024 and at 24 pt text, continue_is_always_last, more_menu_below_1100, stage tab greying; table tests for write_stage::status/header and assemble_stage::status/header covering every state row of WA §3.2/§5.2 with verbatim strings; glyph test for the strings used.

Render the header of every stage, at every width, in Light, Dark and Phosphor.

**Acceptance.**

* PLAN §0.1 gate passes
* Header matches WbWrite/WbAssemble/WbRun boards at 1440 and SysNarrow1280/1024 (smoke run screenshots compared by eye)
* Continue/primary is the last control at every width; no overlap at 24 pt text
* Only ownsFiles changed
* All tests use hand-built StageInputs / RunControls; HeaderResponse.anchors is filled
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### SHELL-STATUS — Status bar: full Run-state table and rendering

* **Change ids:** SYSTEM-13
* **Owns:** `crates/mips-gui/src/status_bar.rs`
* **May touch (registration only):** nothing

**Brief.** Implement status_bar::line_for and show (PLAN §3 C13, frozen). Read SS §8 (all), RC §2.2, PLAN D12, D59. Boards: every WbRun state PNG in 1-wb, 3-states and 4-more (WbRun*.png), 2-system/SysDesign*.png (STATUS legend), SysRunDark.png, SysRunPhosphor.png.

- line_for(Stage::Run, inputs) maps inputs.run_view.situation to the rows of SS §8.2 verbatim, with the SS precedence (Idle → Finished/DroppedOff/Stopped → Waiting → Running goal Over → goal Out → sleeping → Running → rewound → Breakpoint → handler_loop → in_handler (interrupt) → UserPause → Paused → Ready); items: PC 0x{:08x}, STEP n (click Statistics), HISTORY len / limit or HISTORY OFF/FULL, DELAY SLOTS ON/OFF, SPEED…, ms left, EXL = 1, PASS n, STEPS n, wall time 0.04 S from run_view.run_wall, NO EXCEPTIONS, NO HANDLER, SELF-MODIFYING CODE OFF, $V0 = n, 1 DISABLED (LINE n) and HIT n TIMES from the BreakpointBook when data exists; right text per row, replaced by a live note (status_caps keeps exception mnemonics Int AdEL AdES IBE DBE Sys Bp RI CpU Ov Tr FPE). line_for(Write|Assemble) calls write_stage::status / assemble_stage::status (implemented by SHELL-HEADER in parallel; call only the frozen signatures, and test only that line_for dispatches to them, never their rows). Leave CONTRACTS' show_legacy in place (INTEGRATION deletes it).
- show(ui, line): 34·s bar, status_bg, Status role caps, padding 0 20 (16 below Wide), gap 22 (20); lead = painted icon + text in the role colour (Fg/Ok/Warn/Error/Info → status_* tokens); items in status_fg; right side truncates first (egui::Sides shrink_right + truncate), tooltip = full text; returns StatusClick::Statistics for STEP and ::Machine for PC (tooltip Next: {pc_instruction} keeps the end-of-program rules); lead tooltip = StatusKind explanation (implement StatusKind::from(&RunSituation) so explanation() keeps working).

Tests: run_status_lines_match_the_boards — one case per SS §8.2 row built from constructed RunSituation/RunView/BreakpointBook values (no dependency on RUN-MODEL's classifier); status_caps_keeps_mnemonics; existing StatusKind tests kept; render test in three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Every SS §8.2 row has a table test with the verbatim strings
* Status bar colours match the STATUS legend in all three themes
* Only status_bar.rs changed
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### WA-MODEL — Write/Assemble data layer: build report, diff, quick fixes, lints, live checking, shell hooks

* **Change ids:** WA-01, WA-03, WA-04, WA-21 (assemble/open/save hooks), WA-25 (encoding fields on open and restore), D18 (keep the last good build)
* **Owns:** `crates/mips-gui/src/document.rs`, `crates/mips-gui/src/build_report.rs`, `crates/mips-gui/src/text_diff.rs`, `crates/mips-gui/src/quickfix.rs`, `crates/mips-gui/src/lints.rs`, `crates/mips-gui/src/live_check.rs`, `crates/mips-gui/src/panels/editor/edits.rs`, `crates/mips-gui/src/panels/editor.rs`, `crates/mips-gui/src/app/assemble.rs`, `crates/mips-gui/src/app/files.rs`, `crates/mips-gui/src/app/tests/assemble.rs`, `crates/mips-gui/src/app/tests/files.rs`, `crates/mips-gui/src/app/tests/breakpoints.rs`
* **May touch (registration only):** nothing

**Brief.** Implement the data layer that every Write/Assemble panel reads. Types are frozen in PLAN §3 C12; fill the stubs and add the functions below. Read WA §2 (all), §6.1, §7.3, §9, §10, PLAN D14, D18, D21, D22, D23, D26. SHELL, SHELL-HEADER, SHELL-STATUS and RUN-MODEL run in parallel: stage routing after an assemble stays in MipsApp::after_assemble (SHELL), and you must not change it.

- text_diff.rs: pub struct Hunk { pub old: Range<u32>, pub new: Range<u32> }; pub fn line_hunks(old: &str, new: &str) -> Vec<Hunk> (prefix/suffix trim, Myers on the middle with D ≤ 2,000, one hunk past the cap, CRLF-normalised). Tests: 0/1/many hunks, CRLF, the D cap (one hunk past 2,000 edits). The 50 k-line timing (target < 20 ms in release) is an #[ignore] bench that prints its number (PLAN §7).
- quickfix.rs: pub fn extract(message: &str, line_text: &str, loc: SourceLoc, column: Option<u32>) -> Option<QuickFix> parsing did you mean (the register |the directive )?'X' over ops::diagnostic_span; pub fn fix_all(fixes: &[QuickFix]) -> Vec<QuickFix> (same message and replacement, count > 1). Offer only when the span differs from X and X has no spaces.
- build_report.rs: impl BuildReport { pub fn build(report: &AsmReport, program: Option<Arc<Program>>, took: Duration, revision: u64, file_name: &str, when: SystemTime, doc_dir: Option<&Path>) -> BuildReport } with stats, instruction mix by Op::category, procedures from decoded jal targets, FollowOn rule, include failures with looked-in folder, quick fixes and ErrorAction exactly as WA §2.2. Uses AsmReport.symbols/data_items (filled by CORE-B in wave 2).
- lints.rs: pub fn run(text: &str, names: &DocNames, program: Option<&Program>, delay_slots: bool, enabled: bool) -> Vec<Lint> with the three lints and verbatim texts of WA §2.4 (D21).
- live_check.rs: pub struct LiveChecker; new(), new_inline() (synchronous, for tests), tick(&mut self, doc: &mut Document, opts: &AsmOptions, enabled: bool, now: f64) -> Option<Duration>: 350 ms debounce after the last revision change, std::thread worker, one job at a time, latest revision wins, results tagged with their revision, lints run on each result, older result stays visible until replaced. The shell passes enabled = settings.live_check && program not running.
- document.rs: unsaved_edits, stale_hunks, dirty_since, problems (cached per revision; merge + counting rules WA §2.4: Write footer/Problems count lints as warnings; the visual 'warnings' outcome only for assembler warnings).
- panels/editor/edits.rs: apply_edits applies several TextEditOps back to front as one undo step (moves today's replace_document_text logic). In panels/editor.rs only: route existing replace calls through apply_edits, consume nav.editor_insert (insert at caret, one undo step, focus) and nav.editor_select (go to line, select the span). Do not restyle the editor (W-EDITOR, wave 4).
- app/assemble.rs: time assemble_report; build the BuildReport into doc.last_build after every assemble (explicit or automatic, success or failure); copy diagnostics into doc.live for that revision; set doc.assembled_text on success; with warnings, preselect the first warning row (nav.text_addr) (stage and tab routing stay in after_assemble, SHELL); keep the after_assemble and on_timeline_reset calls CONTRACTS placed in assemble(); implement tick_live_check (called by the frame loop) and Action::LocateInclude (rfd open with the ASM filter in the doc folder, rewrite the .include path relative with forward slashes via apply_edits, re-assemble, log Updated the .include on line {n} to “{rel}”. / Save the program to use a relative path.).
- app/files.rs: open_path, restore_session and save set doc.encoding, lossy, crlf, opened_at, saved_at, saved_text (WA §9, WA-25); draft_saved_at is set by the shell's eframe save (SHELL). Log open, save and encoding notes with MessageLog::push_from(LogSource::File, …) (C8), so the Write-stage Messages popover (W-CHROME) has entries.
- Keep the last good build (D18) in app/assemble.rs: a failed assembly, explicit or automatic, no longer unloads a program that is already loaded. Set doc.kept_build_at to the time of the build that stays loaded (None when nothing was loaded); a successful assembly clears it. Breakpoint lines are kept; their addresses keep resolving against the kept build until the next successful assembly. Update breakpoints_stay_on_their_lines_through_failed_assemblies_and_restarts (app/tests/breakpoints.rs) deliberately to these semantics, and add failed_assembly_keeps_the_loaded_build.

Tests: every pure test of WA §10 for text_diff, build_report (stats, mix, follow-on, include failures, quick fixes on real assembler output), lints, LiveChecker (debounce with fake clock, latest wins, inline mode), problems counts; app tests in app/tests/assemble.rs and files.rs: report stored after F3 success/failure and auto-assemble, live copy avoids a duplicate job, stale hunks after an edit, Locate file rewrite as one undo step, encoding fields after opening a UTF-16 file.

**Acceptance.**

* PLAN §0.1 gate passes
* doc.last_build is set after every assemble path; doc.problems() returns live results when live checking is on, else the last build's
* LiveChecker never blocks the UI thread; large file (1,856 lines) check runs on the worker
* assembly_errors_name_included_files still passes; f3_assembles_and_reports (SHELL's file) needs no fixup from this package
* A failed assembly keeps an already loaded program (D18), and doc.kept_build_at says since when

#### RUN-MODEL — Run situation classifier and run handling (RunView upkeep, rewind/replay, Run again, sources)

* **Change ids:** RUN-01, RUN-09
* **Owns:** `crates/mips-gui/src/run_state.rs`, `crates/mips-gui/src/run_loop.rs`, `crates/mips-gui/src/run_controls.rs`, `crates/mips-gui/src/app/run.rs`, `crates/mips-gui/src/app/tests/run.rs`
* **May touch (registration only):** nothing

**Brief.** Make run_state::classify and RunView real; they drive the status bar, header, code view, history bar and bottom-dock notes. Types are frozen in PLAN §3 C11. Read RC §2 (all), §8 (RUN-09), §3.9, RB §2.4, PLAN D4, D12, D32, D33, D49, D59, D65, D66. Do not change the output of run_controls() (HOOKS froze it; SHELL-HEADER's tests in parallel build RunControls by hand).

1. classify(machine, view, runner, now) -> RunSituation covering every row of RC §2.2: Phase (Idle, Ready, Running{goal, sleeping}, Waiting(IoRequest), Paused, Finished{code, exit2}, DroppedOff, Stopped(Stop)) with Stop derived from the RuntimeError and context (MemFault with align and text_store, Overflow, Trap, Break{in_div: break inside a div/divu/rem expansion}, ReservedInstruction, BadJump from last_transfer, InvalidSyscall, Other); LastStop from view.last; Overlays: in_handler (EXL = 1 and PC in .ktext, interrupt source from Cause IP bits), handler_loop (same (cause, pc) ≥ HANDLER_LOOP_MIN), rewound, history_off, history_full, back_refused, silent_div_zero (machine.last_div_by_zero()).
2. RunView upkeep in app/run.rs: update_run_view (called each frame by the frame loop) stores the situation; set last in every command; newest_step high-water mark; hit_steps (cap 10,000) on breakpoint stops (hits themselves are counted in BreakpointBook since CONTRACTS); last_exception from MachineEvent::ExceptionVectored (same cause and pc → repeats + 1); goal: GoalInfo from ActiveGoal (from_text = disassembly of the call, e.g. jal msort; func; start_count; from_main when $ra = 0); sleep_left; speed (effective); live = running at ≥ ANIMATE_BELOW, Max or a goal run; snapshot_gen keeps the observable-state rule of D65 that CONTRACTS implemented (it never changes on a plain repaint while paused) and gains the live throttle: while live it changes at most SNAPSHOT_HZ times per second; back_refused when step_back refuses (cleared by the next command or after 10 s); run_wall (accumulated run time). In drain_events, handle MachineEvent::DivByZero { pc }: push_repeating a Warning div by zero at 0x{pc:08x}: HI and LO unchanged (no exception, as in MARS) at its source line (repeats merge); overlays.silent_div_zero comes from machine.last_div_by_zero(), never from matching log text.
3. Implement on_timeline_reset() (C21; CONTRACTS already calls it from assemble, the load paths, reset and the reassembling branch of apply_settings_changes) and on_state_edited() (the shell calls it after the dock when a panel set chrome.state_edited): both drop the recorded future (newest_step = current, later hit_steps removed).
4. Action::RewindTo(step) / JumpToLatest: stop running; backwards via step_back; forwards by replaying machine.step() ignoring breakpoints and sleeps, stopping on input wait, halt, or before a file syscall 13–16 with the note Replay stopped before a file syscall — Step (F7) runs it again. (D32); at most 50,000 steps per frame (continue next frame); then last = Seek and nav.text_addr = pc. Step/Continue while rewound execute normally.
5. RunAgain (Reset + Run) polished per RC §4; capture_sources(&report, &doc): file 0 = text as assembled, includes via files::read_source, stored in view.sources (called from the assemble path through the C21 hook); never focus a tab from app/run.rs: every reaction to a stop goes through after_stop (C21, SHELL; D66); skip follow_included_stop while the Run stage is visible; cursor_loc() (C21) returns panels.code_view.selected_loc() in the Run stage when it is Some, else the editor cursor; toggle_breakpoint_here (app/breakpoints.rs) and run_to_cursor both use it, so F9 and Run to cursor follow the code-view selection in Run.
6. run_loop.rs: expose what RunView needs (effective speed, sleep deadline); keep SPEED_PRESETS and speed_label/speed_short.

Tests: one classify test per RC §2.2 row built from small assembled programs (fact, traps with .ktext, sleep, exit2, overflow, trap, break, div-by-zero, text store, bad jump, invalid syscall, fall-off); snapshot throttling; app tests in app/tests/run.rs: RunAgain from every halted state through Action::RunAgain (the F5 mapping is SHELL's, D4), rewind/replay round trip (registers and console output identical after JumpToLatest), replay stops before a file syscall, hit_steps recorded, handler-loop count, mark_state_edited drops the future, f9_and_run_to_cursor_use_the_code_view_selection_in_run (select a row with CodeViewPanel::select_loc, C18, and drive it with Command::ToggleBreakpointHere / Command::RunToCursor, not key presses), div_by_zero_event_logs_one_merged_warning, snapshot_gen_is_stable_while_paused.

**Acceptance.**

* PLAN §0.1 gate passes
* Every RC §2.2 state has a passing classify test
* Rewind round trip test passes; seeks ignore breakpoints, Step/Continue respect them
* No edits outside ownsFiles (app/mod.rs untouched; the hooks were placed by CONTRACTS)
* run_controls() output unchanged (HOOKS' table test passes unmodified)
* F9 and Run to cursor use the code-view selection in Run (test)

### Wave 4

First panels on the new kit and models: editor code view, Write dock tabs, Assemble listing and failure view, Run story/hints/history bar, Registers/FPU and Memory.

#### W-EDITOR — Editor code view: gutter, tints, highlighter, ruler, long lines, error popover, start chooser

* **Change ids:** WA-06
* **Owns:** `crates/mips-gui/src/panels/editor.rs`, `crates/mips-gui/src/panels/editor/code_area.rs`, `crates/mips-gui/src/panels/editor/gutter.rs`, `crates/mips-gui/src/panels/editor/ruler.rs`, `crates/mips-gui/src/panels/editor/start.rs`, `crates/mips-gui/src/panels/editor/popover.rs`, `crates/mips-gui/src/panels/editor/highlight.rs`, `crates/mips-gui/src/panels/editor/ui_tests.rs`
* **May touch (registration only):** `crates/mips-gui/src/app/files.rs (new_document creates an empty document)`, `crates/mips-gui/src/app/tests/files.rs (new_document test asserts empty text)`

**Brief.** Restyle and extend the editor's code area (WA-06). Read WA §1.1–1.3, §3.1, §3.3.5, §3.3.6, §3.3.9, §3.3.10, §3.4, §10 (editor tests), PLAN D17, D19. Boards: 1-wb/WbWrite.png, 3-states/WbWriteEmpty.png, WbWriteLarge.png, 4-more/WbWriteNavigate.png, WbWriteHover.png, 2-system/SysDesign*.png (code line states).

- Extract code_area into editor/code_area.rs (errata §1.1) keeping the non-wrapping TextEdit in ScrollArea::both, the gutter overlay and the behind-text tint slot (Shape::Noop).
- Gutter (gutter.rs): 18 px marker column (painted: breakpoint dot bp > PC triangle cur_bar > error cross > warning triangle > hover ghost bp_ghost on breakable lines; disabled breakpoints from cx.breakpoints drawn as a bp_off ring) + numbers column 32 px, or 50 px with thousands separators from 1,000 lines (widths through wb::metrics::text_w); faint on plain rows, muted on tinted rows, ink 600 on the caret row; click toggles (Action::ToggleBreakpointAtLine); tooltips unchanged.
- Row tints: PC line cur_bg + 4 px cur_bar (Phosphor: raised); error lines bad_bg; warnings untinted (squiggle only); caret line hi_bg (Phosphor raised). Syntax via syn.* tokens with syn_strong_weight for instructions/labels, line height code size × 1.615, comments muted on tinted rows (highlighter cache key includes the tint flag). Keep the pub signatures of highlight.rs used elsewhere (classify_line, color_for, collect_names, DocNames, Token, TokenKind); add new functions for tinted layout.
- Search matches hi_bg, current match + 1 px accent outline; hovered help token token_hover_bg + accent outline; long-line → marker (painted) in the right 14 px, click scrolls to line end; overview ruler (ruler.rs) replacing the vertical scrollbar (thumb, error/warn ticks, click/drag/tick jump; horizontal bar unchanged; scroll_to_rect still works). In egui 0.36 ScrollArea::scroll_bar_visibility applies to both axes, so set it to AlwaysHidden and draw the horizontal bar yourself from the scroll state (or position the ruler over scroll_bar_rect).
- Error popover (popover.rs) WA §3.3.6: after 400 ms idle with the caret in an error span: assembler message in error 600, Change to {x} (QuickFix via quickfix::extract / problems, applied with editor::edits::apply_edits), Show in Problems (focus Problems + nav.problems_focus); Esc dismisses.
- Start chooser (start.rs) WA §3.3.9 for a blank document: hint text, Start a program, three cards (Blank program inserts files::NEW_FILE_TEMPLATE as one undo step; Open file…; From an example → Focus(Tab::Examples)), RECENT FILES with day labels (clock::day_label) and not found — remove?, drop hint. File ▸ New now creates an empty untitled document (app/files.rs new_document; update its app test).
- Context menu via wb::menu kit with the existing items plus Quick fix: change to {x} and Show in Problems on lines with diagnostics.
- Keep calling the existing help_tooltip (W-CHROME switches to the hover card in wave 6). Keep the existing toolbar for now (W-CHROME removes it).

Tests: update renders_an_empty_document (start chooser), running/stale tests unchanged; add gutter priority, numbers width at 1,000 lines, ruler click mapping, popover quick-fix applies one undo step, new_document empty; large_documents_stay_fast must pass; render in three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* large_documents_stay_fast passes
* Editor matches WbWrite/WbWriteLarge/WbWriteEmpty boards (gutter, tints, ruler, start chooser) in a smoke run
* Public highlight.rs signatures unchanged (Outline and the include viewer compile untouched)
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### W-DOCK — Write dock: Problems, Outline, Examples tabs

* **Change ids:** WA-08, WA-09, WA-10
* **Owns:** `crates/mips-gui/src/panels/problems.rs`, `crates/mips-gui/src/panels/outline.rs`, `crates/mips-gui/src/panels/outline/model.rs`, `crates/mips-gui/src/panels/example_list.rs`, `crates/mips-gui/src/examples.rs`
* **May touch (registration only):** nothing

**Brief.** Replace the CONTRACTS placeholders of Tab::Problems, Tab::Outline and Tab::Examples. Read WA §2.4, §2.5, §4 (intro), §4.2, §4.3, §4.4, §10, PLAN D17, D21. Boards: 1-wb/DockWrite.png, DockWriteOutline.png, DockWriteProblems.png, DockWriteExamples.png, 3-states/EdgeWriteOutline.png, EdgeWriteProblems.png, 4-more/WbWriteNavigate.png.

- ProblemsPanel (problems.rs) WA §4.3: header chips {n} error(s)/{n} warning(s) as filter toggles, right text checked as you type / from the last assemble ({hh:mm}) / grouped by message ▾ menu; grouping above 50 problems (×N, lines a – b, footer verbatim, 50 locations per group); tip box when errors ≥ 10; cards with 4 px kind bar, kind label, location link, verbatim message, source line on raised, actionable fix line (Quick fix: change to {x}, Fix all {n} at once, Open {file}:{n}, lint fix text) applied with editor::edits::apply_edits; empty state ✓ No problems; footer verbatim; click → nav.editor_select (line + span) and Focus(Editor); nav.problems_focus scrolls and flashes (1.5 s hi_bg fade); 300-card cap; badge() → TabBadge { text: count, mark: Error when errors > 0 } (title Problems · N).
- OutlinePanel (outline.rs + outline/model.rs) WA §2.5, §4.2: pure model from doc text + DocNames cached per revision (sections, data labels with directive ×count, entry with calls/syscalls, procedures recursive/leaf with saves, local labels, duplicates on bad_bg, macros, folded groups, missing .ktext row no handler — exceptions stop the program); filter above 30 labels; hot row containing the caret; footer box verbatim; empty state; click → GotoSource; Up/Down/Enter keyboard; show_rows above 200 rows. Painted icons.
- ExampleListPanel (example_list.rs) WA §4.4 + examples::tags(&Example) -> &'static str computed once; top line per D17; category eyebrows; click → Action::OpenExample(i).
- Use wb kit, tokens and wb::menu for any menu.

Tests: outline model (sections, procedures, recursion, folding, duplicate, missing .ktext), problems grouping and counts (WA §2.4 rules), fix actions as one undo step, example tags; render each tab in three themes and at 380 px width; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Three tabs match their DockWrite boards and edge boards in a smoke run
* Problems tab title shows Problems · N via badge()
* No edits outside ownsFiles
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### A-LISTING — Assemble listing: segments, expansions, banners, columns, footer, .data view, failure view

* **Change ids:** WA-13, WA-14, WINDOWS-18 (listing context menu)
* **Owns:** `crates/mips-gui/src/panels/text_segment.rs`, `crates/mips-gui/src/panels/text_segment/model.rs`, `crates/mips-gui/src/panels/text_segment/data_model.rs`, `crates/mips-gui/src/panels/text_segment/failure.rs`
* **May touch (registration only):** nothing

**Brief.** Relayout the Text Segment panel as the Assemble stage Listing (WA-13) and add the failure view (WA-14). Read WA §5.1, §5.3 (all), §5.5, §10, WN §3 (code row menu), PLAN D18, D27, D29. Boards: 1-wb/WbAssemble.png, 3-states/WbAssembleFailed.png, WbAssembleStale.png, 4-more/WbAssembleWarnings.png, WbAssembleIncludeMissing.png, 3-states/EdgeAssembleEncoding.png, 5-windows/WinContextMenus.png.

- 34 px header strip: LISTING (legend on hover), segmented .text | .data | .ktext (.ktext disabled with No .ktext in this program — exceptions stop the program.; Follow PC follows into .ktext), Show pseudo expansions chip (settings.listing_show_expansions; hidden continuation words, +N badge), Hex ▾ menu (Hex / Hex + binary = show_binary), right hint; Follow PC, Go to PC and the go-to box only while a program is loaded and not Idle.
- Banners: stale (hi_bg, 2 px label rule, verbatim text with changed lines from doc.stale_hunks(), Re-assemble F3), table at 0.45 opacity; warnings strip (Assembled with N warnings. … Review in Report → Focus(Report), Run anyway F5 → Action::Run).
- Columns gutter 24 | ADDRESS 92 | CODE 92 | [BINARY 280] | BASIC 220 (180 narrow) | LINE 40 | SOURCE flex, text widths through wb::metrics::text_w; label merged into SOURCE as a bold label prefix; no striping; row styles expansion_bg, selected hi_bg + 4 px label bar, PC cur_bg + cur_bar, selected while not Idle field + 2 px accent, flash; ▲ on warning lines; bp_off dots for disabled breakpoints (cx.breakpoints).
- Footer per outcome (WA §5.3.4). Write nav.listing_selection every frame (Code or Data); consume nav.listing_segment.
- .data view (data_model.rs, pure): one row per word, .space zero runs collapsed, strings quoted, .double halves, source from doc text or include text.
- Failure view (failure.rs) WA §5.3.6 from doc.last_build: header square, title/sub patterns (sub ends · your last good build ({hh:mm}) is untouched when doc.kept_build_at is Some, else · nothing was loaded into memory, D18), up to 20 error cards (Error i / Follow-on, location link, verbatim message, action chip Fix: use x / Locate file… / Open {file} / Go to line), code block with carets under diagnostic_span and the hint, include problems first and follow-on last, …and N more link (Write + Problems), bottom row Go to first error in Write (SwitchStage(Write) + GotoSource). Fix chips apply apply_edits without re-assembling.
- Context menu via wb::menu: title {addr}  {basic}, existing items, F9 key on Set/Clear breakpoint, Run to here tooltip Run to here: run until the PC reaches this instruction, then pause., and Show in Pipeline (Action::ShowInPipeline(addr); disabled This instruction has not run yet. when the address is not in machine.trace).
- Keep the pub helpers in text_segment/model.rs (label_offset_text, split_mnemonic, loc_text, resolve_address, adjacent_entry, source_kind) unchanged: R-STORY uses them in parallel. The shared harness lives in panels/testing (frozen, §0 rule 11).

Tests: update shows_all_columns (label merged) and renders_without_a_program; add segment switching, expansion toggle, stale opacity flag, warnings strip, data-row model (.space collapse, .double halves, strings), failure view render with include-missing ordering, listing_selection written; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Listing and failure view match WbAssemble, WbAssembleFailed, WbAssembleStale, WbAssembleWarnings, WbAssembleIncludeMissing in a smoke run
* Public helpers of text_segment/model.rs unchanged
* No edits outside ownsFiles
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### R-STORY — Run story texts, hint engine and history bar

* **Change ids:** RUN-04, RUN-05, RUN-07
* **Owns:** `crates/mips-gui/src/panels/code_view/hints.rs`, `crates/mips-gui/src/panels/code_view/story.rs`, `crates/mips-gui/src/panels/code_view/tests.rs`, `crates/mips-gui/src/history_bar.rs`
* **May touch (registration only):** nothing

**Brief.** Build the pure text engines of the Run code view and the history bar widget. CONTRACTS pre-declared this API (C20) with stub bodies; implement it without changing a signature (R-CODE in wave 5, R-MACHINE in wave 6 and R-PIPE-INSP in wave 7 consume it):

  pub struct StoryCtx<'a> { pub machine: &'a Machine, pub situation: &'a RunSituation, pub run_view: &'a RunView, pub breakpoints: &'a BreakpointBook, pub settings: &'a Settings }

  pub fn crumb(cx: &StoryCtx) -> String;  pub fn focus_line(cx: &StoryCtx) -> Option<SourceLoc>;

  pub struct BannerSpec { pub role: wb::Role, pub title: String, pub text: String, pub actions: Vec<(String, Action)> }  pub fn banner(cx: &StoryCtx) -> Option<BannerSpec>;

  pub enum RowKind { Normal, Cur, Run, Bad, Warn }  pub struct RowOverride { pub loc: SourceLoc, pub kind: RowKind, pub hint: Option<String> }  pub fn row_overrides(cx: &StoryCtx) -> Vec<RowOverride>;

  pub fn history_label(cx: &StoryCtx) -> String;  pub fn top_strip(cx: &StoryCtx) -> Option<(wb::Role, String)> (RC §6 strip text);

  (hints.rs) pub struct LineSpan { pub loc: SourceLoc, pub entries: Range<usize> }  pub struct Hint { pub text: String, pub kind: Option<RowKind>, pub strong: bool }  pub struct HintEngine;  impl HintEngine { pub fn new() -> Self; pub fn hints(&mut self, machine: &Machine, cx: &StoryCtx, preview: Option<&Preview>, visible: &[LineSpan]) -> &HashMap<SourceLoc, Hint> }  pub fn fmt_value(reg: Option<RegSlot>, value: u32, producer: Option<Op>) -> String;

Read RC §3.3 (crumbs), §3.4 (banners B1–B27 incl. B24, precedence), §3.5–3.7 (row kinds, per-state rows, hint engine), §5 (history bar), §6 (top strip), §11, PLAN D30, D33, D37, D49. Boards: every WbRun*.png (1-wb, 3-states, 4-more).

- story.rs: crumb grammar {file} · {frames} ▸ line {n}{ · tail} from machine.call_stack() (Call frames only; name(a0) with |a0| < 100,000; runs ≥ 3 collapse to name ×N; handler/interrupt forms; per-state tails), focus line per phase (RC §3.2), the single banner with its verbatim/template texts and actions mapped to Actions (StepBack, ShowReference topics, ShowStatistics, JumpToLatest, FocusConsoleInput, Pause, SetBreakpointEnabled, ToggleBreakpoint, Step, OpenSettingsAt(SettingsFocus::StepBackHistory / SelfModifyingCode), RunTo), row overrides per state (RC §3.6), history labels (RC §5 table). Omit illustrative parts per D37.
- hints.rs: last-execution lookup over machine.history newest-first (HINT_SCAN_LIMIT 50,000; before/after CPU rule; last word of pseudo lines), hint table by instruction class, fmt_value rule (8-digit hex for $sp $fp $gp $ra, CP0, lui/mfc0/la, or |v| ≥ 65,536, else signed decimal), next → preview texts from Preview (CORE-B), counts mode ×n from exec_count (Finished code 0), (last time) suffix, blame line, trace-only fallback with history off, silent ÷0 rows; cache keyed by (snapshot_gen, step, history len, visible range).
- history_bar.rs: implement show(ui, &HistoryBarCtx) per RC §5 (30 px, HISTORY label, raised track mapping [first, end], knob, hatched recorded future, hit ticks from run_view.hit_steps, label from story::history_label, drag/click → Action::RewindTo(step) once per frame, ghost knob tooltip, not interactive while running or with history off).

Tests (code_view/tests.rs): every verbatim crumb, banner and history string of RC §3.3, §3.4, §5 table-driven from small assembled programs (fact, traps with .ktext, sleep, exit2, overflow, trap, break, div-by-zero, text store, bad jump, invalid syscall, fall-off, rewound, stuck); hints: fmt rule, last-execution lookup, returned $v0, (last time), counts mode, blame line, preview texts; history bar x→step mapping incl. history full/off.

**Acceptance.**

* PLAN §0.1 gate passes
* C20 signatures unchanged (R-CODE, R-MACHINE and R-PIPE-INSP depend on them)
* Every RC §3.4 banner B1–B27 has a test (B24 behind last_div_by_zero)
* History bar drag emits RewindTo and renders hatch/ticks in three themes
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### B-REGS — Registers split, register grid, FPU tab, edit popover, fault context

* **Change ids:** RBC-04, RBC-05, RBC-06, RBC-19 (register notes)
* **Owns:** `crates/mips-gui/src/panels/registers.rs`, `crates/mips-gui/src/panels/registers/gpr.rs`, `crates/mips-gui/src/panels/registers/fpu.rs`, `crates/mips-gui/src/panels/registers/cp0.rs`, `crates/mips-gui/src/panels/registers/cp0_notes.rs`, `crates/mips-gui/src/panels/registers/popover.rs`, `crates/mips-gui/src/panels/registers/fault.rs`, `crates/mips-gui/src/panels/registers/explain.rs`, `crates/mips-gui/src/panels/registers/edit.rs`, `crates/mips-gui/src/panels/registers/values.rs`, `crates/mips-gui/src/panels/registers/model.rs`
* **May touch (registration only):** nothing

**Brief.** Split the registers panel into GPR, FPU and CP0 views behind RegistersPanel's frozen methods (gpr_ui, fpu_ui, cp0_ui, badge(tab, cx)) and restyle GPR and FPU. Read RB §1, §2.2–2.4, §3 (all), §4 (all), §5.1 (layout only), §14, PLAN D42, D43, D47, D48, D49. Boards: 1-wb/DockRunBottom.png, DockRunBottomFpu.png, 3-states/EdgeRunBottomRegisters.png, EdgeRunBottomFpu.png, 4-more/WbRunOverflow.png, WbRunTrap.png, WbRunBreak.png, WbRunDivZero.png, WbRunDivSilent.png, WbRunTextStore.png, WbRunBadJump.png, WbRunHandler.png, WbRunHistStart.png, WbRunStepOver.png, 2-system/SysNarrow1024.png.

- Infra (RBC-04): GprPanel/FpuPanel/Cp0Panel in gpr.rs/fpu.rs/cp0.rs (move integer_tab/float_tab/cp0_tab code; cp0.rs keeps today's CP0 view unchanged, B-CP0 restyles it next wave) inside RegistersPanel; shared View/RegKey/begin_edit/commit in registers.rs committing through machine.edit_registers + cx.mark_state_edited(); popover.rs edit popover behind the C20 API (registers::popover::{EditPopover, PopoverOutcome, show}; Area, 270 px, 2 px accent/error, shadow_pop, {name} = field, live preview = 0x… · signed … · unsigned … in ok or parser error, Enter saves · Esc cancels · Back undoes the change (last clause only with history > 0)); fault.rs FaultContext::from_machine (C20) from Halt::Error (instruction at pc, source line, operand registers, width, base + offset, BadVAddr, last_transfer, div-pseudo detection), pure and tested. cp0_notes.rs and cp0::badge exist as C20 stubs: leave them for B-CP0; RegistersPanel::badge(Tab::Cp0) delegates to cp0::badge.
- GPR grid (RBC-05) RB §3.1–3.4: format dropdown_chip (+ Highlight changes), custom-painted cells (cols = clamp(floor((w+4)/(min+4)),1,4); font 12→11→10 so values never wrap), states normal/zero/changed/bad/warn/hover/selected with precedence, header note table verbatim, explain.rs RegContext notes (Ov, Tr, Bp user/div pseudo, text store, bad jump, div-by-zero warn via machine.last_div_by_zero()); tooltips, name → Reference, context menu with wb::menu + Show in Stack (Action::ShowInStack) when the value is in the stack segment; notice_tail Pause the program to edit registers. / F6 pauses for 6 s; values cached with LiveSnapshot keyed by run_view.snapshot_gen while live; tab_bar_accessory draws ● live snapshot (ok, 11 px 600, tooltip verbatim) while run_view.live for all three register tabs.
- FPU (RBC-06) RB §4: Single | Double (pairs) seg toggle persisted in egui memory, two 16-row columns (single column below 420 px), annotated special values, changed rows hi_bg + label bar, condition flag chips toggling while paused (log text unchanged), popover edits for bits/single/double.
- Do not change pub signatures in registers/values.rs (B-MEMORY uses them in parallel). memory.rs tests use the shared panels::testing::regs harness: never change it (§0 rule 11).

Tests: split every_tab_and_format_draws_and_hovers_without_panicking per panel incl. widths 380/480; cause_ip_bits_are_read_only kept (on the CP0 view); editing tests via popover + preview text + edit undone by step_back; explain notes table; FPU annotations; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* GPR grid shows 4 columns at 560 px, 3 at 400 px, 1 in Binary, without clipping
* Register edits are undone by Back (F8) and drop the recorded future
* values.rs pub API unchanged; popover and FaultContext keep their C20 signatures
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### B-MEMORY — Memory tab restyle, shared table and edit card, Stack panel skeleton

* **Change ids:** RBC-03, RBC-08
* **Owns:** `crates/mips-gui/src/panels/memory.rs`, `crates/mips-gui/src/panels/memory/grid.rs`, `crates/mips-gui/src/panels/memory/table.rs`, `crates/mips-gui/src/panels/memory/edit.rs`, `crates/mips-gui/src/panels/memory/model.rs`, `crates/mips-gui/src/panels/memory/stack.rs`, `crates/mips-gui/src/panels/memory/binary.rs`, `crates/mips-gui/src/panels/stack.rs`
* **May touch (registration only):** nothing

**Brief.** Split the memory infrastructure, move the stack view into the Stack tab, and restyle Memory. Read RB §1, §2.3–2.4, §6 (all), §7.3, §14, PLAN D42, D46, D48. Boards: 1-wb/DockRunBottomMemory.png, 4-more/DockRunBottomMemEdit.png, DockRunBottomMemEditBad.png, DockRunBottomMemDouble.png, DockRunBottomMemDoubleBad.png, DockRunBottomMemRunning.png, 3-states/WbRunException.png.

- Infra (RBC-03): extract virtual_table, Metrics, FrameData, cell painters and word menus/tooltips from memory/grid.rs into memory/table.rs (pub; the module exists since SCAFFOLD); extract editing into memory/edit.rs behind the C20 API (MemEditKey, MemEdit::{new, validate, commit}, MemEditPreview, edit_card, EditCardOutcome) with the exact preview and log lines of RB §6.4; commits through machine.edit_memory + cx.mark_state_edited(). Move memory/stack.rs into StackPanel in panels/stack.rs with today's behaviour (offsets, $fp shading, free-space toggle, editing via MemEdit, PageUp/Down), consume nav.stack_addr, remove ViewMode::Stack from Memory (the $sp chip just jumps). memory/binary.rs exists (empty) for B-STACK (wave 5).
- Memory restyle (RBC-08) RB §6.1–6.7: jump chips (.ktext only with kernel text, .extern/$gp merged, selected ✓ painted), Go to row with 120 px field, Words ▾ and format dropdown_chips, right note (◀ page ▶ / Double note / ● live snapshot / ✕ short error), resolve_target returns GotoError { short, long } and accepts segment names; notice strip after a blocked double-click while running (dashed error outline on that cell); table variants (Words, Double, Bytes) with lowercase headers, $sp row ▸ + raised, Notes column only ≥ 640 px, ascii hidden before horizontal scroll; cell states written/PC/selected/BadVAddr/blocked/editing; $fp/$gp outlines dropped; edit card below the table; footers verbatim; LiveSnapshot keyed by snapshot_gen; tab_bar_accessory ● live snapshot; keep Nav::memory_view publication and every tooltip/menu (wb::menu kit).
- Keep the existing pub APIs of memory/model.rs used outside the module.

Tests: stack tests move to stack.rs (jumping_leaves_the_stack_view becomes $sp chip jumps); double_format test header +8 (double); new: edit card texts valid/invalid, go-to short errors and segment names, BadVAddr outline, running notice, edit undone by step_back; three themes; widths 380/560/640; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Memory matches DockRunBottomMemory/MemEdit*/MemDouble*/MemRunning boards in a smoke run
* Stack tab shows today's stack view with editing; Memory has no Stack mode
* Nav::memory_view still published (export range prefill works)
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

### Wave 5

Panels that build on wave 2 (hover help and Reference dock, include body, Run code view, CP0, Stack) plus the notification system.

#### W-HELP — Hover help sections, hover card, Reference dock card

* **Change ids:** WA-05, WA-11
* **Owns:** `crates/mips-gui/src/panels/editor/help.rs`, `crates/mips-gui/src/panels/editor/hover.rs`, `crates/mips-gui/src/panels/reference/dock.rs`, `crates/mips-gui/src/panels/reference/index.rs`
* **May touch (registration only):** nothing

**Brief.** Restructure hover help into typed sections with an anchored card, and build the Write-dock Reference card. Read WA §3.3.7, §4.1 (all states), §2.4 (KernelRegister lint), §10, PLAN D10, D26. Boards: 4-more/WbWriteHover.png, 1-wb/DockWrite.png (reference), 3-states/EdgeWriteReference.png, 1-wb/WbWrite.png.

- help.rs: Help gains typed sections (title, summary, syntax, kind line category · format, description, operation, notes, hints, footer target) from today's sources; keep the existing Help fields/functions that editor.rs's help_tooltip still uses so the editor compiles unchanged (W-CHROME switches to the card in wave 6 and deletes help_tooltip; POLISH-WRITE removes leftover compat items in help.rs in wave 10). Implement the C20 stubs pub fn instantiate_operation(op: Op, operands: &[&str]) -> Option<String> mapping {rd} {rs} {rt} {imm} {sa} {fd} {fs} {ft} {label} by op.syntax() order and parsing offset(base) (e.g. $a0 = MEM32[$sp + 0]); and pub fn parse_operands(line: &str) -> Vec<String>.
- hover.rs: the C20 stub pub fn card(ui: &mut Ui, help: &Help, diags: &[(Severity, &str)], anchor: Rect, pane: Rect) -> Response drawing the 456 px card (2 px ink frame via wb::popover_frame, shadow_menu, padding 10/12; diagnostics first; title row; syntax box on raised; faint kind line; operation chip; on this line chip in hi_bg/hi_ink from instantiate_operation; notes; hints; dashed footer with bold keys F1 opens {name} in the Reference · Ctrl+click a label jumps to it, or Ctrl+click jumps to line {n} for labels/macros/.eqv); anchored below the token rect, above when no room; never follows the pointer.
- reference/dock.rs ReferenceDock (replaces the SCAFFOLD wrapper): search box + single-select chips All/Instructions/Pseudo/Syscalls/Directives; follows the editor caret via editor::caret_target (HOOKS) every frame; states card (instruction card with MnemonicXL, meta incl. opcode from assembling the doc example, syntax box, description, encoding strip with wb::bitfields, Example, Watch out notes, See also + Insert template → nav.editor_insert), directive and register cards (KernelRegister lint warn line from doc.problems()), results list (RESULTS FOR “q” / MORE IN {CATEGORY}, ← back to cursor), empty BROWSE list with counts, no-results did-you-mean chips (edit distance ≤ 2) and the foreign-mnemonic table (PowerPC/x86/ARM). F1 pinning: when nav.reference is set while in the Write stage (SHELL routes ShowReference there per D10) show that target as a pinned card.
- reference/index.rs: category counts and group filters (additive; keep the API used by panels/reference.rs, owned by REFWIN in wave 8).

Tests: instantiate_operation on lw/sw/add/beq/j/li; dock caret target resolution, did-you-mean suggestions, foreign notes, category counts, Insert template sets nav.editor_insert; hover card renders in three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* panels/editor.rs not modified; the editor still compiles and its tests pass
* Reference dock matches DockWrite and EdgeWriteReference boards in a smoke run
* instantiate_operation tests pass
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### INCLUDE — Included-file body and window (shared body, one highlighter, restyled window)

* **Change ids:** WA-19, WINDOWS-12
* **Owns:** `crates/mips-gui/src/include_viewer/mod.rs`, `crates/mips-gui/src/include_viewer/body.rs`
* **May touch (registration only):** nothing

**Brief.** Fill include_viewer/body.rs (C20 stub) next to include_viewer/mod.rs (both created by SCAFFOLD), share the body with the editor's include tabs (W-CHROME, wave 6), and restyle the window. Read WA §7.1–7.2, WN §10, PLAN D16, D57. Board: 5-windows/WinInclude.png.

- body.rs implements the C20 signatures IncludeBodyCtx (file, name, text, diags, breakpoints, machine, pc_line, scroll_to, highlights: &[(u32, Range<usize>)] for find matches, current: Option<(u32, Range<usize>)> for the current match, scroll: &mut IncludeScroll for caret and scroll state per include tab), IncludeScroll and include_body(ui, cx) -> Vec<ViewerEvent>: find highlights in hi_bg with the current one outlined in accent, Mono 13/25 rows, 26 px gutter (filled bp dot; disabled bp_off outline; hover ring in border with canvas row fill and the right hint hover · click the gutter to add a breakpoint), 32 px faint numbers coloured by diagnostics (hover = message), syntax colours from the editor highlighter (highlight::classify_line + color_for — remove the private highlight_line so there is one highlighter), PC line cur_bg + 4 px cur_bar with next → hint (painted arrow).
- mod.rs window via wb::window::tool_window: id mips-include-viewer, 700 wide, title bar 42 with file name, included · read-only chip (hover = today's read-only explanation), file combo (> 1 include), Follow PC checkbox (checkbox16), close; changed-on-disk strip (hi_bg, 1 px label rule, Changed on disk + text + Re-assemble F3 chip → ViewerEvent::Assemble); path in the name tooltip; footer variants (PC elsewhere / here / not running) ending in to edit, open {name} in Write; unreadable file → error notice. Keep reload-on-change, follow-PC logic and window position memory.
- Show takes &mut WindowCtx (C15) and returns events handled in app/windows.rs (ToggleBreakpoint, Assemble).

Tests: existing include tests keep passing (app tests in app/tests/windows.rs are not yours; do not change event semantics); add body render tests (breakpoint dot states, PC line, diagnostics colour), highlighter parity with the editor; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Only one MIPS highlighter remains (include viewer uses the editor's)
* Window matches WinInclude in a smoke run; Re-assemble chip assembles
* include_body and IncludeBodyCtx keep their C20 signatures (W-CHROME uses them in wave 6)
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### R-CODE — Run stage CODE view (rows, columns, follow, selection, menu)

* **Change ids:** RUN-02, RUN-03, WINDOWS-18 (code-row menu)
* **Owns:** `crates/mips-gui/src/panels/code_view.rs`, `crates/mips-gui/src/panels/code_view/lines.rs`, `crates/mips-gui/src/panels/code_view/paint.rs`, `crates/mips-gui/src/panels/code_view/ui_tests.rs`
* **May touch (registration only):** nothing

**Brief.** Replace the HOOKS fallback (wrapped TextSegmentPanel) with the source-based Run CODE view. Read RC §3.1–3.2, §3.5, §3.8, §3.9, §1 (rules), WN §3 (code row menu), PLAN D27, D33, D35. Boards: 1-wb/WbRun.png and every WbRun*.png in 3-states and 4-more, 2-system/SysRunDark.png, SysRunPhosphor.png, SysNarrow1280.png, SysNarrow1024.png, 5-windows/WinContextMenus.png.

- lines.rs: per-file line model built once per (program Arc, sources snapshot): labels, mnemonic (real/pseudo/directive/macro), operands, comment (# inside strings, escapes, CRLF, tabs), TextEntry index range per line, line kind; fallback rows from TextEntry::source when a file's text is missing (warn banner {file} could not be read · showing the assembled statements instead). Produce code_view::hints::LineSpan for the visible range.
- code_view.rs CodeViewPanel: header (Section CODE, muted crumb from story::crumb, right click the gutter for a breakpoint · + Edit source link, hint dropped below 700 px); banner from story::banner rendered with wb::banner (actions push the BannerSpec actions); rows with ScrollArea::show_rows + painter (paint.rs), columns gutter 26 / line no 32|50 / label 86 / mnemonic 54 / operands 230 (180 below 640 px) / comment flex / hint right, scaled by code_font_size/13; row kinds cur/run/bad/warn/selected/revealed from story::row_overrides + hints (HintEngine) with Phosphor inversion; breakpoint dots bp / bp_off (cx.breakpoints) and hover ring; galley cache keyed by (snapshot_gen, theme, font size, width).
- Behaviour: shows the focus line's file (story::focus_line), follows with 3 rows of context after each stop and at snapshot rate while running, reveal + 1.5 s accent flash for nav.text_addr (ShowInText while Run is visible) and banner Show line actions; empty states (Assemble the program (F3) to run it here., no instructions text); reserves cx.chrome.bottom_inset at the bottom (compact drawer).
- Interactions RC §3.8: gutter → ToggleBreakpointAtLine; click selects (selected_loc(), nav.inspect_addr); select_loc(Some(loc)) selects and reveals that row (C18; RUN-MODEL's F9 test uses it); double-click and Edit source → GotoSource; Up/Down; Enter → Focus(Inspector); hover tooltip with words/machine code/basic and elided text; context menu via wb::menu with title {addr}  {basic}, Inspect, Set/Clear breakpoint F9, Run to here, Go to source line, Show in Memory, Reference: mn, copy items, Show in Pipeline (disabled This instruction has not run yet. when not in the trace).

Tests (ui_tests.rs, using panels::testing::paint::Harness and panels::testing::TestCtx): renders without a program, with an empty program, at every PC position; gutter click, row click selection + inspect pin, double-click GotoSource, Up/Down, menu items → actions; lines.rs parsing cases (strings with #, multiple labels, directives, macro calls, CRLF, tabs); 1,800-line file stays responsive; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Run stage shows the source-based code view matching WbRun boards (paused, running, breakpoint, exception, exited counts mode, rewound, input) in a smoke run
* selected_loc() returns the clicked row and select_loc() sets it (RUN-MODEL's f9_and_run_to_cursor_use_the_code_view_selection_in_run keeps passing)
* No edits outside ownsFiles (story/hints API used as published by R-STORY)
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### B-CP0 — CP0 tab: banner, four register cards, bit chips, state notes

* **Change ids:** RBC-07, RBC-19 (CP0 banner)
* **Owns:** `crates/mips-gui/src/panels/registers/cp0.rs`, `crates/mips-gui/src/panels/registers/cp0_notes.rs`, `crates/mips-gui/src/panels/registers/model.rs`
* **May touch (registration only):** nothing

**Brief.** Restyle the CP0 view (moved into registers/cp0.rs by B-REGS) and add its notes. Read RB §5 (all), §2.2 (CP0 badge), §14, PLAN D47, D49, D59. Boards: 1-wb/DockRunBottomCp0.png, 3-states/EdgeRunBottomCp0.png, WbRunException.png, 4-more/WbRunHandler.png, WbRunInterrupt.png, WbRunStuck.png, WbRunBadJump.png, WbRunOverflow.png, WbRunTrap.png, WbRunBreak.png, WbRunDivZero.png, WbRunTextStore.png, WbRunDivSilent.png.

- cp0.rs: optional banner (wb::notice-style tinted strip per state), four cards Status ($12), Cause ($13), EPC ($14), BadVAddr ($8) with header (name CardTitle, muted number, right Mono 0x value), hot card = 2 px error + bad_bg + value 700; chips IE/EXL/UM/IM7..0 (IM opens an 8-toggle popover named by model::interrupt_line_name), BD, IP7..0 or the single-line IP{n} (bit {8+n}) = 1 · {line}, ExcCode n · Mn, EPC chips was 0x… / unchanged ✕, tones On/Off/Alert (wb::chip); toggles while paused log the existing text; value popover edit via registers::popover (C20; commits through machine.edit_registers + mark_state_edited); name → Reference; tooltips keep the old explanatory lines; footer handler sentence (hidden when a banner says the same). Fill the C20 stub pub fn badge(cx) -> Option<TabBadge>: ● Error when stopped by an exception or stuck, ● Info in a handler/interrupt, ◐ Partial when an interrupt is pending but masked.
- cp0_notes.rs (pure): banner tone/text and per-card notes for default, exception without handler (cause table incl. misaligned AdES arithmetic, text store, fetch AdEL, Ov sum, Tr comparison, user break, div-pseudo break), handler running, interrupt, stuck (run_view.last_exception.repeats ≥ STUCK_REPEATS), interrupt pending but masked (last mtc0 …, $12 found in machine.trace), silent division by zero (warn banner) — all verbatim from RB §5.3.

Tests: cp0_notes table for every state; chips and toggles (cause_ip_bits_are_read_only stays green); badge states; three themes; glyph test (◐ painted).

**Acceptance.**

* PLAN §0.1 gate passes
* CP0 matches DockRunBottomCp0, EdgeRunBottomCp0 and the exception/handler/interrupt/stuck boards in a smoke run
* Tab title shows CP0 ● / ◐ through badge()
* Only the three owned files changed
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### B-STACK — Stack tab with call frames, folding, runaway banner; Memory binary rows

* **Change ids:** RBC-10, RBC-09
* **Owns:** `crates/mips-gui/src/panels/stack.rs`, `crates/mips-gui/src/panels/stack/frames.rs`, `crates/mips-gui/src/panels/stack/rows.rs`, `crates/mips-gui/src/panels/memory/binary.rs`, `crates/mips-gui/src/panels/memory/grid.rs`, `crates/mips-gui/src/panels/memory.rs`, `crates/mips-gui/src/panels/memory/table.rs`
* **May touch (registration only):** nothing

**Brief.** Turn the Stack skeleton (B-MEMORY) into the frame-aware Stack tab and add Memory's Binary layout. Read RB §7 (all), §6.2 (Words, Binary), §6.5 (Binary footer), §14, PLAN D37. Boards: 1-wb/DockRunBottomStack.png, 3-states/EdgeRunBottomStack.png, WbRunException.png (stack), 3-states/EdgeRunBottomMemory.png, WbRunStress.png.

- stack/rows.rs (pure): row model from $sp up to SP_INIT (or $fp), optional 8 free words; owner frame per word from machine.call_stack() (Call frames; fallback today's $fp frame when there are none); 2 px ink rule on each frame's first row; frame name label + ({a0}) when the callee reads $a0 before writing it (static scan, first 16 instructions); saved-slot meanings from a prologue scan (saved $ra → main+56 (after jal fact), saved $a0 = 2, initial $sp (main has no frame)); access marker ← {mn} reads this / writes here with hot fill; dim rows; folding of ≥ 3 identical frames (▸ 31,199 more msort frames, all (a0=0, a1=0) — 499,184 bytes, click toggles); misaligned $sp rows; cached by (snapshot_gen, $sp, call-stack length, mem generation); for 31 k frames an #[ignore] bench prints the build time (target < 5 ms in release) and a normal test asserts the folded row count.
- stack/frames.rs: frame naming, prologue scan, base-case branch search (first conditional branch until jr $ra) for the runaway link.
- stack.rs StackPanel: note + free space below $sp checkbox, table 70 offset | 92 address | 92 word | 1fr meaning (Values role), runaway banner (≥ 1,000 deep, ≥ 95 % identical: Possible runaway recursion — … + Show the base case link → GotoSource), footers verbatim (RB §7.6), empty states, editing via memory::edit (MemEdit, edit_card; C20), word menu, tooltips, PageUp/Down, frame first-row click → GotoSource(call site), consume nav.stack_addr; badge() → Stack ▲ (WarnTriangle, label colour) while the runaway banner shows; tab_bar_accessory ● live snapshot while live.
- memory/binary.rs + grid.rs wiring (RBC-09), with memory.rs (format and paging, jump_to, the ◀ page ▶ note and the Binary footer of RB §6.5) and memory/table.rs (virtual_table must support non-uniform rows: gap rows and one word per row), which you own in this wave: Words + Binary format draws one word per row (82 address | byte-grouped bits | 90 as int), header texts, gap rows for ≥ 16 zero words or unmapped pages (⋯ 16,380 words of zeros (0x… – 0x…) / ⋯ 1.75 GB not in use (heap end → stack), skip ▸), row model cached by (window base, mem generation), footer text.

Tests: rows grouping by frames, saved-slot detection, folding, runaway detection, misaligned $sp, 31 k-frame build time; binary gap rows and skip mapping; stack tests moved by B-MEMORY still pass; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Stack matches DockRunBottomStack and EdgeRunBottomStack in a smoke run (factorial and a runaway recursion program)
* The #[ignore] 31 k-frame bench reports < 5 ms in release (number in the report)
* Binary memory format shows one word per row with collapsed gaps
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### NOTIFY — Notifier rules and toast cards

* **Change ids:** WINDOWS-02, WINDOWS-16
* **Owns:** `crates/mips-gui/src/notify.rs`, `crates/mips-gui/src/toasts.rs`
* **May touch (registration only):** nothing

**Brief.** Implement the notification model and the toast layer behind the frozen API of PLAN §3 C14 (CONTRACTS shipped a minimal status-only Notifier; SHELL's frame loop already calls toasts::show and processes take_triggered). Read WN §4 (all), SS §9 (all), PLAN D3. Boards: 5-windows/WinToasts.png, WinWelcome.png (restore toasts).

- notify.rs: Notifier::note(now, kind, text) applies the WN §4.3 policy table (D3 allow-list for Info toasts; Success/Warning/Error always toast; StatusOnly for step results, breakpoint set/removed, run speed, running to, assembled-next hints, input-wait announcements), splits title/detail at the first ': ' or a trailing (see Messages), adds Open Messages to errors that say see Messages; push(builder); status_note(now) = newest notice within NOTE_SECONDS rendered as status_bar::Note with text title + ' ' + detail; lifetimes: Info/Success/Warning 6 s, Error sticky, Undo 10 s, restore toasts 10 s; tick with hover pause; at most 3 visible, a 4th drops the oldest non-error; dedupe identical newest (restart its timer); dismiss/trigger/take_triggered; next_deadline.
- toasts.rs: show(ctx, notifier, anchor, now) draws cards in an egui::Area (Order::Foreground, id mips-toasts) anchored bottom-right of anchor.workspace, 24 px from the right, anchor.gap above anchor.bottom_chrome; width min(380, workspace − 48), newest at the bottom, gap 10; card styles per kind from tokens (WN §4.2, SS §9.2: Info/Undo on status_bg, Success/Warning on panel with coloured 2 px/1 px border, Error on error_bg), 18 px icon disc with painted glyph, bold title + detail with bold ranges, action link, painted ✕, 3 px timer bar for Undo, 150 ms fade/slide, hover pauses; clicks call trigger/dismiss.

Tests: lifetimes 6/10/sticky, hover pause, max 3 with error priority, dedupe, undo expiry, status_note is the newest, one policy test per WN §4.3 row (including title/detail splits), headless render of every kind in Light/Dark/Phosphor; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Toasts appear bottom-right above the status/history bars, stack ≤ 3, errors stay until dismissed (smoke run: assembly error, Clear breakpoints placeholder via a test, Reset)
* Status-bar note text unchanged for existing app tests (they still pass)
* Only notify.rs and toasts.rs changed
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

### Wave 6

Editor chrome (with the Write-stage Messages popover), the Assemble dock (Report, Memory layout, Labels, Encoding), the Machine tab, Messages and the app menu.

#### W-CHROME — Editor chrome: file tabs, include tabs, find/replace with regex, go-to hint, notices, footer, hover card wiring, Messages popover

* **Change ids:** WA-07
* **Owns:** `crates/mips-gui/src/panels/editor.rs`, `crates/mips-gui/src/panels/editor/chrome.rs`, `crates/mips-gui/src/panels/editor/code_area.rs`, `crates/mips-gui/src/panels/editor/search.rs`, `crates/mips-gui/src/panels/editor/ops.rs`, `crates/mips-gui/src/panels/editor/ui_tests.rs`, `crates/mips-gui/src/panels/editor/messages_popover.rs`
* **May touch (registration only):** nothing

**Brief.** Finish the editor pane chrome (WA-07). Read WA §3.1, §3.2 (hints the editor reports), §3.3.1–3.3.4, §3.3.8, §3.4, §7.1, §10, SS §8.3 (status hints), PLAN D20, D25. Boards: 1-wb/WbWrite.png, 3-states/WbWriteLarge.png, WbWriteEmpty.png, 4-more/WbWriteNavigate.png, WbWriteEncoding.png, WbWriteHover.png, 3-states/WbWriteUnsaved.png.

- Remove the in-panel toolbar (Find/Undo/Redo live in the header, Comment in the menu and Ctrl+/, Ln/Col and lines in the footer, Follow PC in the footer).
- chrome.rs: 34 px file tab strip (main tab with dirty ● painted in label colour; include tabs {name} · included, read-only / · read-only, overflow +N more include ▾ menu, tooltips with full paths) and the save note (not saved yet / opened {hh:mm} · CRLF kept · saves as UTF-8 / auto-saved draft {hh:mm} · Ctrl+S to save / {n} unsaved edits / saved {hh:mm}); clicking an include tab shows that file read-only through include_viewer::body::include_body (INCLUDE, wave 5) with breakpoints, diagnostics and PC line, the find bar works read-only there (IncludeBodyCtx.highlights / current), and switching back restores caret and scroll (one IncludeScroll per include tab); GotoSource for file ≠ 0 arriving as nav.editor_line opens that include tab at the line. Single-row find/replace bar (36 px, raised): Find input 150 with focus/error borders, counter (✕ regex: {reason}), Aa / W / .* toggles (regex via regex-lite), prev/next, always-visible Replace input + Replace · All links with existing disabled reasons, tip Esc closes · Ctrl+G go to line, close; Ctrl+H focuses the replace field; replace-all stays one undo step. Go-to bar with the live past-the-end hint and existing errors. Notice strips via wb::banner::notice_strip for F1 notices, running lock (Pause), stale while paused (Assemble (F3)), encoding converted (Save as UTF-8 now, dismiss), lossy bytes, include read-only (Open {name}, Back to {main}). 28 px footer (Ln/Col grouped, MIPS32 assembly, Tab = n spaces, shortcuts hint when wide, optional lines/size, CRLF, Latin-1 with tooltip, pointer on {token}; right: clickable error/warning counts → Focus(Problems), Follow PC only while a program is loaded and not Idle).
- Wire the hover card: replace help_tooltip with editor::hover::card (W-HELP; diagnostics passed as (Severity, &str) pairs) anchored to the token rect; delete the old tooltip path.
- EditorPanel::status_hint() returns HOVER FOR HELP · F1 OPENS THE REFERENCE / ENTER GOES TO LINE {n} · ESC CLOSES per SS §8.3; can_redo exact.

Tests: rewrite toolbar tests to use EditorRequest (toolbar_comment_request_uses_the_selection), goto_line_bar asserts the past-end hint, running_program_locks_editing and stale_program_and_follow_pc check notice strips and footer Follow PC, regex counter error, replace field always present, Ctrl+H focuses replace, include tab read-only view and switch-back state, save-note variants; large_documents_stay_fast; three themes; glyph test.

- Messages popover (D25, board 4-more/WbWriteEncoding.png) in messages_popover.rs: when nav.open_messages_popover is set (the shell sets it when a toast's Open Messages is clicked in Write; consume it), show a 590 px panel anchored bottom-right in the editor pane (wb::popover_frame, shadow_menu): header MESSAGES + files opened this session + painted ✕; up to 6 newest MessageLog entries with source LogSource::File (if there are none, the 6 newest of any source), each row a painted kind icon + text + an optional code line on raised; dashed row rules; a link Open all messages → Focus(Messages). Esc, ✕ or a click outside closes it. B-MESSAGES changes log.rs in parallel: read only the C8 fields (kind, text, source, file) and the existing iteration API. Tests: popover opens from the nav flag, shows File entries first, closes on Esc; three themes.

**Acceptance.**

* PLAN §0.1 gate passes incl. large_documents_stay_fast
* Editor pane matches WbWrite, WbWriteLarge (3 tabs + more, regex error, 50 px numbers, ruler) and WbWriteEncoding in a smoke run
* No editor toolbar remains; every former toolbar feature is reachable (header, menu, footer, shortcuts)
* Hover card replaces the old tooltip
* The Messages popover opens in Write from nav.open_messages_popover and matches WbWriteEncoding
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### A-REPORT — Assemble dock: Report and Memory layout tabs

* **Change ids:** WA-15, WA-17
* **Owns:** `crates/mips-gui/src/panels/report.rs`, `crates/mips-gui/src/panels/layout_map.rs`
* **May touch (registration only):** nothing

**Brief.** Replace the CONTRACTS placeholders of Tab::Report and Tab::MemoryLayout. Read WA §5.4 (stale strip), §5.4.1, §5.4.3, §5.5, §10, PLAN D18, D28, D29. Boards: 1-wb/DockAssemble.png, DockAssembleLayout.png, 3-states/EdgeAssembleReport.png, EdgeAssembleLayout.png, 4-more/DockAssembleWarnings.png, WbAssembleIncludeMissing.png, 3-states/WbAssembleFailed.png, WbAssembleStale.png.

- report.rs ReportPanel from doc.last_build: dock-wide stale strip via assemble_stage::stale_strip (SHELL-HEADER); status card in four variants (ok, warnings, stale, failed) with verbatim title/sub patterns (the failed sub ends · your last good build ({hh:mm}) is untouched when doc.kept_build_at is Some, D18) and {hh:mm:ss} via clock (fallback ago), took {ms} ms; 3×2 stats grid per outcome (Stat role, colours, singular/plural); INSTRUCTION MIX bars for ok and stale; messages head (MESSAGES / FIX THESE FIRST / WARNINGS · THE PROGRAM STILL RUNS); message cards (Error, Follow-on, Warning incl. UnusedLabel lints, Note pseudo-instruction text, Messages assemble_success text), grouping above 20; card click → GotoSource; CTA row (Run ▸ (F5) accent / Re-assemble & run ▸ (F5) / Go to first error in Write in error fill, and Export dump… → Action::OpenExportSheet(None), disabled when failed). badge(): Report · N ✕ (ErrorCross, error colour) when failed, Report · N ▲ (WarnTriangle) when assembler warnings.
- layout_map.rs LayoutMapPanel: stale strip; intro; eight rows top-down with address column and fixed-height boxes in unused/used/conflict styles; texts per WA §5.4.3 (B / KB formatting, no handler — exceptions stop the program, heap usage after a run from machine.sys.heap_ptr, the stack-row note deepest recursion seen: {n} frames ({label}) after a run with machine.deepest_call() depth ≥ 2 (label = the program symbol at entry, else 0x…; D28), bitmap base overlapping .data conflict on the MMIO row); footer verbatim; failed state; click used .text/.data/.ktext → nav.listing_segment + Focus(TextSegment); stack/heap/MMIO → ShowInMemory when not Idle. Dashed borders via wb::table::dashed_rect.

Tests: report stats/mix/messages per outcome, badge texts, layout rows and conflict detection, failed states; three themes; 380 px width; glyph test.

More tests: the kept-build sub line, the deepest-recursion note (fact program after a run; absent before a run).

**Acceptance.**

* PLAN §0.1 gate passes
* Report and Memory layout match their DockAssemble boards (ok, warnings, stale, failed, include missing, edge) in a smoke run
* Report tab title shows the ✕ / ▲ badge
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### A-LABELS-ENC — Assemble dock: Labels & Variables (static) and Encoding tabs

* **Change ids:** WA-16, WA-18, WINDOWS-18 (Labels menu styling)
* **Owns:** `crates/mips-gui/src/panels/symbols.rs`, `crates/mips-gui/src/panels/symbols/view.rs`, `crates/mips-gui/src/panels/symbols/refs.rs`, `crates/mips-gui/src/panels/encoding.rs`
* **May touch (registration only):** nothing

**Brief.** Relayout Labels & Variables as the static Assemble view and build the Encoding tab (replacing the HOOKS Inspector wrapper). Read WA §5.4.2, §5.4.4, §5.5, §10, WN §3 (variables row menu: kit styling here; Watch/Show as belong to the Run Variables tab, PLAN D24, D54). Boards: 1-wb/DockAssembleLabels.png, DockAssembleEncoding.png, 3-states/EdgeAssembleLabels.png, FailedAssembleLabels.png, EdgeAssembleEncoding.png.

- symbols.rs + symbols/view.rs: stale strip (assemble_stage::stale_strip); filter input + Sort: address ▾ chip (existing SortKey); failed-attempt notice from last_build.symbols (verbatim); DATA section (eyebrow with .data base and counts; grid 138|96|1fr|72; initial value via vars::summary over the initial data chunks — read-only use of symbols/vars.rs, do not edit it); CODE section (◆ painted for .globl, references from refs.rs, address); undefined labels on failure ({x} ?, used on line n · never defined / its include is missing, ——— in error); first 6 + … {n} more when under 200 rows, virtualised above 200; footers verbatim; click code → ShowInText, click data → nav.listing_segment = Data + ShowInText, Shift+click → ShowInMemory when not Idle else the toast text via cx.note, double-click → source; context menu via wb::menu (Show in Text Segment for code labels, Show in Memory, Go to definition (line n), Copy name/address/value with the Copy value tooltip). The old live-value columns leave this panel (the Run Variables tab replaces them in wave 7; between waves the Run Variables fallback shows this static view — acceptable).
- symbols/refs.rs (pure): references over decoded program.text: entry point, called from a, b (+n), called ×n (recursive), jump target ×n, branch target ×n, not referenced, .globl typo note.
- encoding.rs EncodingPanel reading nav.listing_selection and last_build.program: code word view (eyebrow, BasicL disassembly + source line, HexXL word, wb::bitfields boxes from isa::field_layout with op field on field and destination register on hi_bg, bit ranges, info box Format / Means via help::instantiate_operation (W-HELP) with ← and memory[…] / Little-endian bytes, FROM A PSEUDO-INSTRUCTION box for expansions); data word view (declaration + label[index] · line, note box verbatim, views grid hex/signed/unsigned/float/ASCII/as instruction); optional LONGEST EXPANSIONS IN THIS FILE; no-selection and failed states verbatim; stale strip.

Tests: update empty_states and lists_filters_and_sorts (two sections), refs text tests, encoding destination-field choice and data-word views, failed-attempt labels; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Labels and Encoding match DockAssembleLabels, FailedAssembleLabels, DockAssembleEncoding, EdgeAssembleEncoding in a smoke run
* symbols/vars.rs untouched
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### R-MACHINE — Machine tab (data path, write-back, alert, segments, bus) and narrow Machine strip

* **Change ids:** RUN-10
* **Owns:** `crates/mips-gui/src/panels/machine.rs`, `crates/mips-gui/src/panels/machine/model.rs`
* **May touch (registration only):** nothing

**Brief.** Replace the CONTRACTS placeholder of Tab::Machine and fill MachinePanel::strip. Read RC §6 (top dock frame, strip, links), §7.1, §7.5, §7.6, §11, PLAN D35, D38. Boards: 1-wb/DockRunTop.png, 3-states/EdgeRunTopMachine.png, WbRunException.png, WbRunRunning.png, 4-more/WbRunBadJump.png, WbRunHandler.png, 2-system/SysNarrow1024.png, SysNarrow1280.png.

- machine/model.rs (pure): build(machine, situation, preview: Option<&Preview>) -> MachineModel with lead/inst/tail, five path boxes (PC, Instr, Regs or CP0, ALU, Data mem) with kinds cpu/mem/bad/off and values per instruction class (inspector::analysis usage/mem_access/condition/flow — read its existing pub API only), write-back loop text, alert texts (with/without a .ktext handler), six segment boxes (.text .data heap free stack MMIO, hot/bad suffixes ←, ← PC, ✕; .ktext replaces MMIO when the PC is in it; 0 ← PC prepended for bad jumps), bus line (address/data, idle, blocked, Last jump: … (line n) from last_transfer). Verbatim texts for every state of RC §7.1 (normal, running snapshot, exception, edge PC in data, badjump, halted variants, ktext).
- machine.rs MachinePanel: content per RC §7.1 (path boxes with arrows, write-back bracket, alert, segment strip pushed to the bottom, bus line + Hover a part for its reference), hover tooltips and click → ShowReference(Topic(...)); height adaptation below 280 px (alert as a ⚠ chip); top strip under the tabs from code_view::story::top_strip (R-STORY, wave 4) via wb::banner styling; tab_bar_accessory link Machine stage ⤢ → Action::PopOut(Tab::Machine); preview from machine.preview_next() cached per snapshot_gen; strip(ui, cx): Next: {inst} + Machine ▸ link (Focus Machine) + mini path (RC §7.6).

Tests: model per RC §7.1 state from small programs (preview real since CORE-B); strip render; three themes; heights 256/330; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Machine tab matches DockRunTop machine states and EdgeRunTopMachine in a smoke run
* Machine stage ⤢ pops the tab out
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### B-MESSAGES — Messages log v2 and Messages tab

* **Change ids:** RBC-02, RBC-14
* **Owns:** `crates/mips-gui/src/panels/log.rs`, `crates/mips-gui/src/panels/messages.rs`
* **May touch (registration only):** nothing

**Brief.** Extend the log model (moved to panels/log.rs by SCAFFOLD; CONTRACTS declared LogTime, LogSource, the new LogEntry fields and push_from, C8) and relayout the Messages tab. W-CHROME reads the log in parallel through the C8 fields only. Read RB §10 (all), §2.2–2.3 (Messages badge and tab-bar items), §14, PLAN D2, D40, D41, D44. Boards: 1-wb/DockConsoleMessages.png, 4-more/DockConsoleCapped.png, 3-states/EdgeConsoleMessages.png, and the WbRun boards with the Messages tab.

- log.rs: keep the C8 fields of LogEntry (time: Option<LogTime { h, m, s }>, source: LogSource { General, Assemble, Run, File, Edit }, label: Option<&'static str>, file: Option<Arc<str>>) and push_from; add push_entry(entry), reveal(index)/take_reveal(), error_count() (kept incrementally, fixed on drop/clear), clock: fn() -> Option<LogTime> (default via clock::local_hms; tests inject). All existing methods keep signatures and semantics (cap 10,000 with the drop note). Move/extend the tests. (The shell's push sites start passing sources in INTEGRATION.)
- messages.rs: filter row (chips All / Errors n / Warnings n / Run n / Info n when n > 0, single-select with Ctrl/Shift multi-select, Errors red when n > 0; text filter 140×20 with ✖; hint), cap strip pinned when log.dropped > 0 (entry 1 of N · pinned), rows 64 time | 74 kind | 150 location | 1fr text | 48 count (kind words Error/Exception/Warning/Run/Info/Assemble/File/Edit/Done, location line n grouped or left-elided include path or —, error rows error_bg, selected row field and wrapped with variable height — show_rows needs uniform rows, so virtualise by hand: uniform height for every row except the selected one, whose measured height is added to a prefix offset, and a binary search for the first visible row), take_reveal selects/scrolls/expands, click → GotoSource, tooltips and context menu (wb::menu) kept, copy format (×1,234), location_label line 12, repeat_label ×1,234; tab_bar_accessory: ● LIVE badge while running + Copy all / Clear (small_button), Copied → cx.note(Info, Copied {n} messages); badge() → Messages · N (+ ● Error mark when the log holds an error).

Tests (with the shared panels::testing::editor harness; never change it): MessageLog tests moved unchanged + clock injection, error_count, reveal; messages tests updated (location_label, repeat_label, chips instead of toggles, selected row expands, cap strip, reveal); three themes; narrow 380 px (hint hidden, location 90 px); glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Messages matches DockConsoleMessages, DockConsoleCapped, EdgeConsoleMessages in a smoke run
* Existing MessageLog semantics unchanged (cap, repeats, clear)
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### MENU — App menu (logo mega-menu) and Export menu

* **Change ids:** WINDOWS-05, WINDOWS-04 (adoption)
* **Owns:** `crates/mips-gui/src/menus.rs`
* **May touch (registration only):** `crates/mips-gui/src/toolbar.rs (#[cfg(test)] assertions that name menu label constants only)`

**Brief.** Replace the transitional app_menu (CONTRACTS, SHELL) with the five-column mega-menu, and finish export_menu. Read WN §2 (all), WN §14.1, SS §7 (all), PLAN D9, D58. Boards: 5-windows/WbWindow.png (menus), WinExportMenu.png.

- app_menu(ui, logo, cx, out): egui::Popup::menu from the logo response (id mips-app-menu, gap 4, width min(1180, screen − 24), CloseOnClick, frame wb::menu::menu_frame); five columns FILE/EDIT/RUN/VIEW/HELP at 1.5:1:1:1:1 with column rules and MenuGroup titles; rows via wb::menu::item (28/24 px, check column, right-aligned keys from shortcuts::text, greyed not hidden with disabled reasons). Every item and enable rule of WN §2 and SS §7.2 with D9: FILE (New, Open…, Open Recent inline ≤ 5 + More… + Clear recent files / No recent files, Examples submenu, Save, Save As…, Export inline rows in ExportKind::MENU_GROUPS order → Command::Export(kind), Exit Alt+F4), EDIT (Undo, Redo, Cut, Copy, Paste, Find, Replace, Go to line…, Toggle comment; enable rules from UiState incl. edit_has_selection, D58), RUN (Assemble, Run/Continue/Run again via run_label, Pause, Step, Back, Step over, Step out, Reset, Run to cursor, Toggle breakpoint F9, Breakpoints…, Clear all breakpoints, Program arguments… → OpenWindow(Settings(Some(ProgramArguments))), Branch delay slots check), VIEW (Console / Machine dock / Registers dock from Workbench::view_toggles → Command::ToggleGroup, Go to panel ▸ with every Tab grouped by stage, Statistics…, Reset layout, text size rows, Theme with Light/Dark/Follow system/Phosphor (Command::SetTheme(ThemeChoice), D60), Settings…), HELP (Getting started, Reference, Keyboard shortcuts, Welcome tips, About MIPS/LAB). Remove the Settings quick-toggle menu, Run ▸ Speed and Help ▸ Syscall reference. Keyboard: Up/Down within a column, Left/Right between columns, Enter activates, Esc closes. Constants CLEAR_BREAKPOINTS_LABEL = Clear all breakpoints, BREAKPOINTS_LABEL = Breakpoints…, labels Back, Step over, Step out (update the toolbar.rs test assertion that names them if needed).
- export_menu(ui, anchor, cx, out): popup of the seven export rows (same rules) for the Assemble header's Export dump….
- tab_description sentences stay for all 25 tabs.

Tests: keep existing menus tests; add every_shell_shortcut_is_in_the_menu (every SHELL shortcut except ShellKey::Stage*, which the header stage tabs carry with their Ctrl+1/2/3 tooltips; the EDITOR_KEYS appear in EDIT), app_menu_offers_every_export_once, disabled_items_are_greyed_not_hidden, pause_is_greyed_when_paused, menu_fits_at_960_wide, keyboard navigation; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* App menu matches WbWindow kind=menus and WinExportMenu in a smoke run, at 1440 and 960 px wide
* Every SHELL shortcut except the stage keys, and every ExportKind, appears exactly once
* No menu bar panel remains (SHELL removed it)
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

### Wave 7

Remaining Run tabs (Pipeline, Inspector, Devices, Variables), the console, the compact/medium layout engine and the Settings window.

#### R-PIPE-INSP — Pipeline compact dock layout and Inspector card/playground/converter

* **Change ids:** RUN-11, RUN-13, RC §7.5 (Inspector top strip)
* **Owns:** `crates/mips-gui/src/panels/pipeline.rs`, `crates/mips-gui/src/panels/pipeline/details.rs`, `crates/mips-gui/src/panels/pipeline/diagram.rs`, `crates/mips-gui/src/panels/pipeline/text.rs`, `crates/mips-gui/src/panels/inspector.rs`, `crates/mips-gui/src/panels/inspector/analysis.rs`, `crates/mips-gui/src/panels/inspector/converter.rs`, `crates/mips-gui/src/panels/inspector/playground.rs`, `crates/mips-gui/src/panels/inspector/fields.rs`
* **May touch (registration only):** nothing

**Brief.** Relayout and restyle the Pipeline and Inspector tabs. Read RC §6, §7.2, §7.4, §7.5, §11, PLAN D27, D34, D38. Boards: 1-wb/DockRunTopPipeline.png, DockRunTopInspector.png, 3-states/EdgeRunTopPipeline.png, EdgeRunTopInspector.png, 4-more/DockRunTopPipelineOptions.png, DockRunTopPipelineDropped.png, DockRunTopDecoder.png, DockRunTopConverter.png, 2-system/SysDesign*.png (stage chips).

- Pipeline (below SIDE_BY_SIDE_MIN_WIDTH): options row (Forwarding checkbox, Branches resolve in ID|EX segmented, Rows box tinted when ≠ 16, Delay slots: on/off, Legend toggle, (?) tooltip = ABOUT); older-rows notice; 10-column grid with label column 116/124, stage tokens via palette.stage(PipeStage::…), ** stall, × squash, squashed rows struck and dim, newest bold, abbreviated cycle header; pager ◀ cycles a–b ▶ (default newest); hazard sentence templates (RC §7.2 item 4) from per-cycle forwards/notes; stats row with tone colours; existing window line verbatim (D34); CPI foot; dropped notice strip; snapshot/hazard list/about collapsed below; refresh keyed by run_view.snapshot_gen (replace RUNNING_REFRESH_SECS); consume nav.pipeline_select (select the newest timeline row with that PC, scroll to it); top strip from code_view::story::top_strip; tab_bar_accessory Pop out ⤢ → PopOut(Tab::Pipeline). Side-by-side layout unchanged for wide/popped-out panels.
- Inspector: the top strip from code_view::story::top_strip under the tab bar in every mode (RC §7.5); segmented mode row (Instruction | Decoder playground | Number converter); right side Follow PC + existing ◀ ▶ and a ⌕ popup for the address box (instruction mode) or works without a program; instruction card (Display-role title, meta with · snapshot / · faulted / · pinned, proportional wb::bitfields grid with op/hot/bad tones and field_help tooltips, effect box with live values (may use machine.preview_next()), note texts verbatim, links Go to source · Show in memory · Reference: mn · Show in listing · machine code 0x…), existing collapsible sections below (closed when docked); playground layout (DECODE/ASSEMBLE, decimal input rule of RC §7.4, RI explanation box, interpretation grid, Only 32 bits fit — that’s {n}. Did you mean 0x…? replacing Too many digits); converter restyle; tab_bar_accessory Pop out ⤢. Keep the inspector::analysis pub API used by panels/machine/model.rs (R-MACHINE) unchanged; add new helpers alongside.

Tests: update pipeline render tests deliberately (keep string assertions that still apply), hazard sentence templates, pager, pipeline_select; inspector card texts (normal/running/faulted/pinned), playground decimal input, 33-bit message, interpretation grid, parse_digits test updated; assembling_and_stepping_keep_the_inspector_following_the_pc keeps an equivalent assertion; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Pipeline and Inspector match their DockRunTop/Edge/option/decoder/converter boards in a smoke run
* Show in Pipeline from the listing/code view selects the row
* panels/machine/model.rs still compiles unchanged
* The Inspector shows the RC §7.5 top strip in every mode
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### R-DEVICES — Devices tab (bitmap + keyboard side by side), overlap warning, settings and keys modes

* **Change ids:** RUN-12
* **Owns:** `crates/mips-gui/src/panels/devices.rs`, `crates/mips-gui/src/panels/bitmap.rs`, `crates/mips-gui/src/panels/bitmap/geometry.rs`, `crates/mips-gui/src/panels/keyboard.rs`, `crates/mips-gui/src/panels/keyboard/keys.rs`
* **May touch (registration only):** nothing

**Brief.** Replace the HOOKS Bitmap | Keyboard switch with the Devices tab. Signature frozen: DevicesPanel::ui(ui, cx, bitmap, keyboard). Read RC §7.3, §6, §11, PLAN D31, D36, D38. Boards: 1-wb/DockRunTopDevices.png, 3-states/EdgeRunTopDevices.png, 4-more/DockRunTopDevicesConfig.png, DockRunTopDevicesKeys.png.

- Refactor bitmap.rs and keyboard.rs into reusable pieces (BitmapPanel::{config_controls, paint_display(rect), hover_info}, KeyboardPanel::{capture_area(compact), screen(rect), chips}) while their standalone tabs (optional Bitmap / Keyboard) keep working unchanged with their tests; texture and Sent: history are shared because Devices borrows the same panels; KeyboardPanel::capture_id() unchanged. Devices and a standalone Bitmap or Keyboard tab can be visible in the same frame: salt every egui id inside BitmapPanel and KeyboardPanel with the host (Devices or standalone), update the bitmap texture at most once per frame (frame-number guard), and give keyboard capture focus to the visible host, Devices first.
- Normal mode (grid 200 | 1fr): BITMAP DISPLAY 160 px display (nearest filter, 1 px ink frame, 2 px error when overlapping), three clickable note lines (base ▾, unit/display ▾, live hover pixel line; keep the hover tooltip); KEYBOARD & DISPLAY · ffff0000 screen (screen/screen_fg, Mono 12/18, 76 px, last lines), Type keys for the program capture area styled as an input with placeholder keys go to 0xffff0004 one at a time, chips RX ready/empty, RX IE on/off, TX ready/busy, {n} keys queued, or with settings.machine.key_queue_cap set {n} / 16 queued plus an RX overrun · {n} keys lost chip from Devices::dropped_keys() (D31), Clear display link; chip tooltips carry the register table.
- Overlap (geometry.rs): bitmap range intersects a non-.space Program::data_items entry → error frame, the warning note with clickable Move it to 0x10040000 (heap) ▾ (sets the heap preset), badge() → Devices ▲ (WarnTriangle).
- Settings mode (from a ▾ note; title click or Esc returns): unit/display combos, base preset menu with ✓ and the hovered help card, Grid/Defaults, grid preview, info line (existing texts). Keys/custom-base mode: display 128, custom input with the existing alignment error, focused capture area texts, Last key … + · “{queued}” still waiting.
- No strip on this tab; display refresh unchanged; tab_bar_accessory Pop out ⤢.
- Use console/lines.rs only through its existing API (B-CONSOLE changes it additively in parallel).

Tests: overlap detection (.asciiz overlaps → warn; .space → no warn), chips, modes switch and Esc, existing bitmap and keyboard tests unchanged; three themes; glyph test.

More tests: key cap chips with the cap on and off; Devices and the standalone Bitmap tab drawn in one frame without id clashes or a second texture upload.

**Acceptance.**

* PLAN §0.1 gate passes; existing bitmap/keyboard tests pass unchanged
* Devices matches DockRunTopDevices, EdgeRunTopDevices, DockRunTopDevicesConfig, DockRunTopDevicesKeys in a smoke run (keyboard_echo and a bitmap example)
* Standalone Bitmap and Keyboard tabs still work via Go to panel
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### B-VARS — Run Variables tab with live values, expansion, Watch and Show as

* **Change ids:** RBC-11, WINDOWS-18 (Variables menu)
* **Owns:** `crates/mips-gui/src/panels/variables.rs`, `crates/mips-gui/src/panels/symbols/vars.rs`
* **May touch (registration only):** nothing

**Brief.** Replace the HOOKS SymbolsPanel wrapper of Tab::Variables with the Run-stage Variables panel. Read RB §8 (all), §2.3–2.4, WN §3 (variables row menu), PLAN D24, D54. Boards: 1-wb/DockRunBottomVariables.png, 3-states/EdgeRunBottomVariables.png, 5-windows/WinContextMenus.png.

- symbols/vars.rs: additive pub fn run_summary(v: &Variable, peek: …, symbols: …, max_chars: usize) -> RunValue { text, tone, tokens } covering every row of RB §8.2 (arrays with ( count) ▸, cut strings (n chars), 64 zero bytes, .ascii without NUL warning, text buffers with control tokens and used bytes, sparse large .space, NaN/Inf warn). Do not change existing functions (summary is used by Labels & Variables).
- variables.rs VariablesPanel: filter field 160 (Filter labels…) + note (data labels shown as declared · values are live / {total} labels · showing {n}); table 100 name | 88 type | 1fr value | 68 address, 24 px rows, dashed rules, changed value hi_bg, warn tone, control tokens painted like the console; footer verbatim; empty states verbatim; click → ShowInMemory; ▸ / Right expands the first 256 elements (Left collapses) with … {n} more — open in Memory; hover full value; double-click → GotoSource; context menu via wb::menu (title {name}  {addr}, Show in Memory, Go to definition (line n), Copy name/address/value with tooltip, Watch this variable (★ watched group at the top, session-only, item becomes Stop watching), Show as signed / hex / char submenu with per-label session override); LiveSnapshot keyed by snapshot_gen while live; tab_bar_accessory ● live snapshot.

Tests: run_summary cases of RB §8.2, filter, watch/show-as, expansion; three themes; 380 px width (value column min 80); glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Variables matches DockRunBottomVariables and EdgeRunBottomVariables in a smoke run
* symbols/vars.rs changes are additive (existing tests and Labels & Variables unchanged)
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### B-CONSOLE — Console: tab-bar actions, wrapped output with tokens and folding, footer, input bar states, paste queue, summary

* **Change ids:** RBC-12, RBC-19 (console footer)
* **Owns:** `crates/mips-gui/src/panels/console.rs`, `crates/mips-gui/src/panels/console/input.rs`, `crates/mips-gui/src/panels/console/lines.rs`, `crates/mips-gui/src/panels/console/output.rs`
* **May touch (registration only):** nothing

**Brief.** Relayout the Console tab. Read RB §9 (all), §2.3, §2.4, §14, PLAN D39, D45, D48, D49. Boards: 1-wb/DockConsole.png, 3-states/EdgeConsole.png, 4-more/ConsoleReadString.png, ConsoleReadChar.png, ConsoleReadFloat.png, ConsolePaste.png, ConsoleNoProgram.png, and the WbRun boards' console (idle, running, exited, exception, exit2, badjump, syscallerr, falloff, sleeping, stuck, stepover, divraw).

- tab_bar_accessory: ● LIVE badge while running, then Load input…, ⟳ {name} when a file was loaded, Copy, Save…, Clear (wb::button::small_button); size label moves into the Copy/Save… tooltips; notices become cx.note(...) (Messages entries unchanged); when cx.chrome.accessory_hidden the same buttons render as a 28 px row at the top.
- Output: Console role 12.5/19, bottom-aligned, soft wrap via an additive LineIndex::set_wrap_columns(Option<usize>) (char-based; default None keeps the Keyboard panel unchanged), block caret while running, control characters as painted tokens (output.rs run painter), ≥ 5 identical rows fold to ⋯ the same line N more times (click expands), trimmed strip with Console::dropped_lines (D39 wording, Save output… link), placeholders verbatim, footer line (✔ program finished (exit code 0), ⚠ … exit code n, ✔ … dropped off bottom, ✖ {RuntimeError}, stuck ⚠ Same output 1,000× — …, div-by-zero ⚠ line n divided by 0 — … when machine.last_div_by_zero() and an mflo/mfhi read it).
- Input bar 36 px: labels read_int ▸ … Input ▸, the full state table of RB §9.4 (fills, field states via wb::input::FieldState, notes verbatim incl. sleeping via run_view.sleep_left and step-over via run_view.goal), Send button removed; input.rs InputError { short, long } per RB §9.5 and string_length_hint by Latin-1 characters; multi-line paste while waiting: first line in the field + queued rest shown in the note, Enter submits the same block as today (Action::SubmitInput), Esc clears the queue, queued-note popover with Discard queued input.
- ConsolePanel::summary(cx) (frozen signature) returns last line, input note and waiting for the compact drawer.

Tests: toolbar texts move to the accessory (⟳ input.txt), save/load notices assert Action::Note, halt footer texts, wrap and control-token rendering, folding, paste-queue flow (same submitted block), InputError short/long, string_length_hint by characters, lines.rs wrap columns with unchanged default; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes; Keyboard panel tests unchanged
* Console matches DockConsole, EdgeConsole and the Console* read-mode boards in a smoke run
* Machine-visible input is identical to today for typed, pasted and file input
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### WORKBENCH — Layout engine: px anchoring, Medium/Compact layouts, console drawer, More ▾, machine strip, pop-out re-dock

* **Change ids:** SYSTEM-16, SYSTEM-06 (anchoring), SYSTEM-17 (pop-out, hit-testing)
* **Owns:** `crates/mips-gui/src/workbench/mod.rs`, `crates/mips-gui/src/workbench/layout.rs`, `crates/mips-gui/src/workbench/viewer.rs`, `crates/mips-gui/src/workbench/drawer.rs`, `crates/mips-gui/src/docking.rs`, `crates/mips-gui/src/app/tests/layout.rs`
* **May touch (registration only):** nothing

**Brief.** Finish the workbench behind the frozen API of PLAN §3 C6 (WORKBENCH-BASE built the per-stage docks, normalisation, the viewer, the per-tab Chrome protocol and persistence in wave 2; keep all of that). Read SS §4.1–4.3, §5.3–5.7, §11 (all), §12 (workbench tests), RB §9.7, RC §7.6, PLAN D5, D6. Boards: 2-system/SysNarrow1280.png, SysNarrow1024.png, 1-wb/WbWrite.png, WbAssemble.png, WbRun.png.

- Px anchoring (prepare/after_frame): while !user_sized, rewrite split fractions every frame from the px targets of the current LayoutMode (fraction = 1 − (R + gap/2)/size); a difference > 0.0005 after the frame marks user_sized (persisted); a double-click reset (fraction exactly 0.5) restores defaults for that stage; Reset layout clears user_sized everywhere. Minimums: primary ≥ 540, side ≥ 380, Run top ≥ 180, console ≥ 96, code ≥ 200; the side column shrinks first.
- toggle_group rebuilds hidden leaves at their designed positions (SS §5.6); pop_out detaches into a floating window (70 % of the body) and closing that window re-docks the tab in its home group.
- Medium (1100–1359) and Compact (< 1100) px targets and gutters/gaps (SS §11.1); Run in Compact swaps to run_compact (merged 400 px leaf, both persisted); drawer.rs (internal to workbench/, drawn from Workbench::show) console drawer (SS §11.3: 40·s bar over the bottom of the Code leaf, code reserves cx.chrome.bottom_inset, summary from ConsolePanel::summary and the Messages count, opens upward to 60 % as an Area with Console/Messages segmented tabs, auto-opens when a console read waits (Workbench::set_input_waiting, called by the shell every frame), closes on ▾/Esc/click on code); focus(Console|Messages) in Compact opens the drawer; More ▾ overlay button at the right of the merged leaf's tab bar listing its tabs; machine strip slot: when the merged leaf's active tab is not Machine, draw Panels::machine_strip above it; footnote caption under the merged dock.
- Viewer polish: accessory slot hit-testing over the tab-bar drag region, badge marks and 3 px bar exact, keyboard focus ring on dock tabs.

Tests (app/tests/layout.rs and workbench unit tests): px_anchoring_matches_board (1440 × 900 → side 560 ± 1, top 330 ± 1, console 196 ± 1; 1280 × 800 → 480/256/168), dragging_a_gap_marks_user_sized, toggle_group_restores_position, compact_console_focus_opens_drawer, drawer_opens_when_input_waits, pop_out_redocks_on_close, compact_tree_switches_with_the_mode; WORKBENCH-BASE's tests keep passing.

Render the drawer, More ▾, the machine strip and the caption in Light, Dark and Phosphor.

**Acceptance.**

* PLAN §0.1 gate passes
* At 1440, 1280 and 1024 wide the three stages match WbWrite/WbAssemble/WbRun and SysNarrow1280/1024 geometry within a few px
* Dragging a gap sticks and survives restart; Reset layout restores defaults
* Console drawer opens on its own when a read waits in Compact
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### SETTINGS — Settings window: 900×700 modal with five pages and previews

* **Change ids:** WINDOWS-06
* **Owns:** `crates/mips-gui/src/settings_ui.rs`, `crates/mips-gui/src/args.rs`
* **May touch (registration only):** nothing

**Brief.** Relayout the Settings window. Read WN §5 (all), §1.4–1.5, WA §1.5 (new settings rows) and §6.1 (Show the Text Segment wording), PLAN D51, D56. Boards: 5-windows/WinSettings.png, WinSettingsArgs.png, WinSettingsAssembler.png, WinSettingsEditor.png, WinSettingsDisplay.png.

- Modal via wb::window::modal (scrim, 900×700 clamped, title Settings + subtitle changes apply immediately and are remembered, Esc/✕ close, backdrop does not); SettingsUi::open(page, focus) (frozen) opens on that page and scrolls/flashes the focused row; reopening without a page shows the last page this session.
- Nav 190 (Machine, Program arguments, Assembler, Editor, Display; active field + 4 px accent bar; Up/Down keys) with Restore defaults link pinned at the bottom: existing restore_defaults behaviour + Undo toast (wcx.notifier.push with NoticeAction::Undo(UndoToken::Settings(previous))).
- Rows 26 | flex | 200 with checkbox16, label + help, right control chips (DragValue, combo chips, 80 px slider chips, links Machine › / Display ›), whole label area toggles, existing hover texts kept.
- Pages exactly per WN §5.1–5.5: Machine (change notice from wcx.loaded.last_reassemble_reason, EXECUTION, HISTORY with the memory-cost help, INPUT & OUTPUT with the new row Limit the keyboard queue to 16 keys (machine.key_queue_cap Some(16) / None; help Real hardware drops keys when the program reads too slowly. Off: every key waits its turn.; D31); Run speed row removed), Program arguments (intro, field with error state, new unclosed-quote wording in args.rs, HOW THE PROGRAM WILL SEE THEM table from Machine::program_args_layout, different-arguments notice), Assembler (ASSEMBLING, AFTER ASSEMBLING with the WA wording for Show the Text Segment, new rows Check as you type (live_check) and Extra checks: unused labels, delay slots, $k0/$k1 (lint_hints), SET ON OTHER PAGES links, pseudo-off hover preview cached per program Arc), Editor (text/code size slider chips, tab width, line numbers, Show pseudo expansions in the listing (listing_show_expansions), live PREVIEW using the editor highlighter with tab dots and line 33 highlighted), Display (theme cards per ThemeChoice, D60: Light/Dark/Follow system (split swatch)/Phosphor with token swatches and · selected, VALUES, STARTUP, footnote).

Tests: keep restore_keeps_recent_files, history_limit_shows_its_memory_cost, the_args_field_keeps_the_users_quoting_until_changed_elsewhere; replace the_window_renders_the_program_arguments with a test rendering every page; add every_setting_is_on_a_page (every user-facing Settings/MachineConfig field except run_speed, bitmap, pipeline, recent_files, machine.working_dir on exactly one page), open_at_focus_selects_page, restore_defaults_pushes_undo; update args an_unclosed_quote_is_reported; theme cards cover all four choices and Phosphor stores theme: Dark + phosphor: true; the key-queue row maps to key_queue_cap; three themes; 960×600 clamp; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Every Settings page matches its WinSettings* board in a smoke run, also at 960×600
* OpenSettingsAt from a code banner (e.g. Step-back history) lands on the right page and row
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

### Wave 8

Every window and dialog on the new chrome: syscall dialogs, unsaved prompt, Welcome, shortcuts / About, Breakpoints (enable/disable, hits, persistence), Statistics, memory range, Export preview sheet, Reference window with topic tables.

#### DIALOGS-A — Syscall dialogs 50–59 and the unsaved-changes prompt

* **Change ids:** WINDOWS-07, WINDOWS-08
* **Owns:** `crates/mips-gui/src/dialogs/syscall.rs`, `crates/mips-gui/src/dialogs/unsaved.rs`
* **May touch (registration only):** nothing

**Brief.** Restyle the syscall dialogs and the unsaved prompt on wb::window::modal. Read WN §1.4–1.5, §7, §8, WA §3.3.11, PLAN D1, D23. Boards: 5-windows/WinConfirm.png, WinInputDialog.png, WinMessage.png, WinUnsavedExit.png, 3-states/WbWriteUnsaved.png.

- syscall.rs (behaviour unchanged: answers, Esc = escape_response, hint prediction): modal with scrim_strong, width 500, caption above the dialog on the scrim in on_scrim (The program is paused until you answer · Run controls are disabled while this is open), backdrop does nothing; title bar (Program question / Program input / Program message) + tag syscall {n} · {Name} from $v0 read when the request first appears (fallbacks per WN §8); 34 px icon discs by request/MessageKind (painted); message in BodyLarge (MessageValue value in mono 600); input field 32 px with accent/warn borders; hint row with status chip $a1 → {status} + sentence; footer buttons Cancel · No · Yes / Cancel · OK / OK with existing hover texts; legend strip per service (WN §8 table). New API input_hint(req, text) -> Option<InputHint { status: i32, sentence: String, problem: bool }> with the WN §8 sentences; arrows via wb::text::glyph_or; dialog_tag added.
- unsaved.rs: prompt_texts(op, &PromptCtx) -> PromptTexts (PromptCtx per C15: file_label, untitled, edits, saved_at, now) { title, sentence, consequence, primary } replacing PendingOp::verb, covering Exit / New / OpenPath / OpenExample × saved / untitled × edits known / unknown (WN §7 table; edits from doc.unsaved_edits(), time from clock::hh_mm, dropped gracefully when unknown; APP_BRAND in the Exit sentence); modal 480 with scrim, Cancel (secondary) · Don’t save (emphasis) · primary verb; focus starts on the primary; resolve_prompt behaviour unchanged.

Tests: titles_and_escape and hints_explain_status_codes updated deliberately (assert status and key phrases), hints_predict_the_status_the_syscall_returns reads .status, pending_op_verbs replaced by a table test over all ops × saved/untitled × known/unknown edits; render every dialog kind in three themes; glyph test (− only in proportional runs).

**Acceptance.**

* PLAN §0.1 gate passes
* Dialogs match WinConfirm, WinInputDialog, WinMessage, WinUnsavedExit and WbWriteUnsaved in a smoke run
* App tests unsaved_changes_prompt_before_new_file and close_request_with_unsaved_changes_is_intercepted pass unchanged
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### DIALOGS-B — Welcome window, session-restore toast builders, Keyboard shortcuts and About

* **Change ids:** WINDOWS-09, WINDOWS-10
* **Owns:** `crates/mips-gui/src/dialogs/welcome.rs`, `crates/mips-gui/src/dialogs/help.rs`, `crates/mips-gui/src/shortcuts.rs`
* **May touch (registration only):** nothing

**Brief.** Relayout Welcome, Keyboard shortcuts and About. Read WN §6, §4.4, §12, SS §10, §9.5, PLAN D1, D8, D50. Boards: 5-windows/WinWelcome.png, WinShortcuts.png.

- welcome.rs: modal 640 with scrim; header MIPS/LAB (Logo 20) + Welcome — a sample program is already loaded / Welcome back — {name} is open; three step cards (1 · WRITE / 2 · ASSEMBLE / 3 · RUN, texts adapted to the loaded example from wcx.example and wcx.file_label, D50); three tips with › bullets; footer Show at startup checkbox16 (reopen hint tooltip) + Open an example… (emits WelcomeChoice::OpenExamples) + primary Start with {file} (WelcomeChoice::Start). Stop emitting the legacy WelcomeChoice variants (app/windows.rs still handles them until INTEGRATION). WELCOME_TIPS becomes WELCOME_STEPS: [Step; 3] + WELCOME_TIPS: [&str; 3]; update message_kinds_have_labels deliberately. Session-restore toast builders for INTEGRATION: pub fn restored_draft_notice(name: &str, time: Option<String>) -> NoticeBuilder (Info, painted ↺ icon, bold name, Dismiss action, 10 s; text Restored your unsaved draft of {name} from {hh:mm} (the ● means it isn’t saved yet).) and pub fn reopen_failed_notice(path: &str, err: Option<&str>) -> NoticeBuilder (Warning; Couldn’t reopen {path} — it was removed from Recent. / Couldn’t reopen {path}: {err}.).
- help.rs: Keyboard shortcuts modal 860 (three columns RUN / FILE & EDIT / HELP with label-coloured section titles and header_rule, 30 px rows, key chips with shortcuts::text, combined Ctrl+Z / Y row, F1 row, Text size row with a menu chip, a Stages group listing Ctrl+1/2/3; footer About MIPS/LAB + description + Licenses link); About modal 480 (logo, version, existing paragraphs, Written in Rust with egui., LICENSES section with the Plex line only when fonts::PLEX_BUNDLED, Close).
- shortcuts.rs: HELP becomes HelpRow { keys: &'static [KeyboardShortcut], label: &'static str } in sections RUN / FILE & EDIT / HELP / STAGES with today's long texts as hover; add pub const HELP_WORD (F1); keep every SHELL const, ShellKey and stage keys; keep help_lists_every_shell_shortcut_once (iterate keys) and formats_shortcuts.

Tests: welcome layout and choices, restore notice builders, shortcuts sections cover every shell shortcut once, About with and without bundled fonts; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Welcome and Shortcuts match WinWelcome and WinShortcuts in a smoke run
* Every existing shortcut still works and is listed exactly once
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### BREAKPOINTS — Breakpoints window with enable/disable, hits, Disable all, hot row, Clear-all undo; persistence fields

* **Change ids:** WINDOWS-11
* **Owns:** `crates/mips-gui/src/breakpoint_list.rs`, `crates/mips-gui/src/persist.rs`, `crates/mips-gui/src/app/breakpoints.rs`, `crates/mips-gui/src/app/tests/breakpoints.rs`
* **May touch (registration only):** nothing

**Brief.** Implement disabled breakpoints in the BreakpointBook (type frozen in PLAN §3 C16) and the new Breakpoints window. Read WN §9 (all), §4.3 (Clear all undo), WN §15, RC §3.4 B20, SS §8.2 (breakpoint row), PLAN D12. Boards: 5-windows/WinBreakpoints.png, 3-states/WbRunBreakpoint.png.

- Model (breakpoint_list.rs + app/breakpoints.rs): disabling removes the address from machine.breakpoints and moves its line to disabled (+ disabled_addrs resolved after each assembly with to_addresses); enabling reverses; F9 / gutter on a disabled line removes it (a disabled breakpoint counts as present); Action::SetBreakpointEnabled(addr, on) and BreakpointEvent::SetEnabled / SetAllEnabled handled in app/breakpoints.rs (CONTRACTS stubs); ClearAll also clears disabled and pushes an Undo toast (NoticeBuilder Undo, Removed {n} breakpoint(s), NoticeAction::Undo(UndoToken::Breakpoints(previous book))) and restore_breakpoints (C21), used by the shell's undo dispatcher, restores lines, addresses and the disabled set; hits keep the wave-1 semantics (counted on breakpoint stops, cleared on load/assemble/Reset, not rewound).
- Window via wb::window::tool_window (id mips-breakpoints, 760 wide, vertical resize only, anchored under the header Breakpoints button via wcx.anchors.breakpoints): title Breakpoints · {n}, Disable all / Enable all (secondary small) and Clear all (danger outline), hidden when empty; header row ON · ADDRESS · WHERE · FILE : LINE · STATEMENT · HITS; rows 34 px with dashed rules, whole row → Show, ON dot toggles (tooltips verbatim), address mono muted, WHERE label+offset, FILE : LINE link (main file uses wcx.file_label), statement with (word k of n), HITS or —, painted ✕ remove; disabled rows at 60 % opacity except ON; hot row hi_bg when paused at it; footer hint click a row to jump · F9 toggles at the cursor; empty and pending states verbatim.
- persist.rs: Session.disabled_breakpoints: Vec<SavedBreakpoint> and BreakpointStore.disabled with #[serde(default)]; old stores load with nothing disabled; do not touch the mips.wb.* layout code. Session capture and restore go only through breakpoints_into_session / breakpoints_from_session in app/breakpoints.rs (C21; eframe save and restore_session already call them): fill both for the disabled set.

Tests: rows_describe_each_breakpoint extended (file : line, hits), disable_enable_round_trip, hits_count_stops_and_reset_clears, clear_all_can_be_undone, disabled_breakpoints_persist (serde round trip + old-format load), disabled_breakpoints_survive_restart (app test: save through eframe save, restore into a fresh app, the line is still disabled), F9 on a disabled line removes it; window renders with disabled rows in three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Disabling a breakpoint stops execution from halting there and draws bp_off dots in the editor, listing and code view (their gutters already read cx.breakpoints)
* Clear all can be undone from the toast within 10 s
* Old mips.session / mips.breakpoints data load unchanged
* disabled_breakpoints_survive_restart passes end to end through the app
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### STATS-RANGE — Statistics window with cycle bar; Export memory range window

* **Change ids:** WINDOWS-13, WINDOWS-14
* **Owns:** `crates/mips-gui/src/statistics.rs`, `crates/mips-gui/src/range_dialog.rs`
* **May touch (registration only):** nothing

**Brief.** Restyle Statistics and relayout the memory-range export window on wb::window::tool_window. Read WN §13, §14.3, §1.4, PLAN §3 C15 (PrefillSource, RangeRequest unchanged). Boards: 5-windows/WinStatistics.png, WinExportRange.png.

- statistics.rs (id mips-statistics, 560 wide, not resizable): title Statistics + subtitle live while running · Back (F8) takes counts back; total row ({total} mono 30 + instructions executed + since {file} was loaded or reset using wcx.file_label); empty text kept; mix table (KIND / COUNT / SHARE / bar) with category colours mapped to tokens (WN §1.1), zero rows disabled, tooltips kept; more grid (Branches taken, Memory accesses, Exceptions, Interrupts with hints); PIPELINE MODEL section with the existing lines + NEW cycle bar (issue, fill, stalls, flushed segments and legend) using a new PipelineSummary::fill_cycles(); footer Copy as text (report_text unchanged) + captions. Live refresh unchanged.
- range_dialog.rs (id mips-export-range, 600 wide): subtitle File ▸ Export ▸ Memory range…; Start/End grid with resolution notes (= label, = 0x…, exclusive, {n} bytes); prefill info notice by PrefillSource (verbatim texts); quick-pick chips; FORMAT radio list (radio14, label, extension) replacing the combo; result line ✓ 0x… - 0x… ({n} bytes) in accent or error notice with the 2 px error border moved to the offending field (Start: → Start, End: → End, range/span → End); FIRST LINES OF {file} preview (first 3 lines of export::memory_range for the current range, computation capped to 64 bytes; raw shows the byte count + first 16 bytes); Export… disabled while invalid. Existing resolve/resolve_range/open_with logic and messages verbatim.

Tests: keep the four statistics tests + cycle_breakdown_adds_up (issue + fill + stalls + squashed == cycles for the LOOP program); range tests for error-field mapping, prefill source, preview lines; three themes; 960×600 clamp; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Windows match WinStatistics and WinExportRange in a smoke run
* Exports produced by the range window are byte-identical to before
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### EXPORT — Export preview sheet

* **Change ids:** WINDOWS-15
* **Owns:** `crates/mips-gui/src/export_sheet.rs`, `crates/mips-gui/src/export.rs`, `crates/mips-gui/src/app/export.rs`
* **May touch (registration only):** nothing

**Brief.** Replace the CONTRACTS pass-through ExportSheet (it emitted Save immediately) with the real preview sheet. Command::Export(kind), the header Export dump… menu and Action::OpenExportSheet already route to ExportSheet::open (CONTRACTS, SHELL). Read WN §14.1–14.2, §1.4, PLAN D52. Boards: 5-windows/WinExportSheet.png, WinExportMenu.png, 3-states/WbAssembleStale.png.

- export_sheet.rs: modal 1040×772 (clamped) with scrim, id mips-export-sheet, title Export; stale banner when a program is loaded and doc.needs_assemble() (texts from reports::stale_export_warning without its leading clause, Assemble F3 chip → ExportSheetEvent::Assemble, sheet stays open and refreshes); left list 320 grouped PROGRAM IMAGE / MACHINE STATE · AS IT IS NOW / LISTING with label + new ExportKind::short_description(), selection fill + 4 px accent bar, disabled kinds with the existing reasons; right preview: file name + meta ({filter} (*.{ext}) · {size} · {lines} lines · after {n} instructions), mono well with the first lines that fit and … {k} more lines in the file / end of file, raw bytes rendering, Memory range placeholder Choose the range next, export errors as an error notice with the primary disabled; footer File name field (prefilled default_file_name, extension auto-appended), hint, Cancel, primary Save… / Choose range…; Esc/✕ cancel.
- export.rs: short_description(), preview helpers first_lines(n), line_count (bounded), describe_size; never assemble or load (existing rule).
- app/export.rs: handle ExportSheetEvent (Save { kind, file_name } → existing save_export with the chosen name in the rfd dialog; ChooseRange → open the range window; Assemble → explicit assemble; Cancel), cache preview data per (kind, program Arc ptr, executed count, stale flag); success/failure notes and Messages entries unchanged (Exported {file} + {size} bytes toast via the notifier policy).

Tests: preview helpers (first lines, counts, size text), each kind's preview in a headless render, disabled kinds with reasons, stale banner wording for state vs program exports, cache invalidation; three themes; glyph test.

**Acceptance.**

* PLAN §0.1 gate passes
* Every export kind opens the sheet first and saves byte-identical files to before
* Sheet matches WinExportSheet in a smoke run, including the stale banner
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

#### REFWIN — Reference window (Help ▸ Reference), Reference browser content, topic tables

* **Change ids:** WINDOWS-17, WA-12, WN Q9 (topic tables)
* **Owns:** `crates/mips-gui/src/reference_window.rs`, `crates/mips-gui/src/panels/reference.rs`, `crates/mips-gui/src/panels/reference/pages.rs`, `crates/mips-gui/src/panels/reference/widgets.rs`, `crates/mips-gui/src/panels/reference/markdown.rs`, `crates/mips-gui/src/panels/reference/highlight.rs`, `crates/mips-gui/src/panels/reference/isa_info.rs`, `crates/mips-gui/src/panels/reference/test_support.rs`, `crates/mips-core/src/docs/mod.rs`, `crates/mips-core/src/docs/tests.rs`, `crates/mips-core/src/docs/topics/basics.rs`
* **May touch (registration only):** nothing

**Brief.** Build the Reference window around ReferenceBrowser (renamed by SCAFFOLD). The Write-dock card (reference/dock.rs, index.rs) belongs to W-HELP and is not yours; use index.rs through its existing API. Read WN §11, WA §8, PLAN D10, D53. Board: 5-windows/WinReference.png.

- reference_window.rs: ReferenceWindow::open(Option<RefTarget>) (frozen) shows a modal (scrim_soft, 1160×770 clamped, id mips-reference-window, Esc closes after first clearing a non-empty search, backdrop closes); title bar 48: Reference + segmented Topics | Instructions | Pseudo | Directives | Syscalls (primary_bg selected) + search 260×30 Search everything… + ‹ › history buttons + ✕; returns ReferenceWindowEvent::OpenExample(i) (closes; goes through the unsaved prompt, handled in app/windows.rs) or Close.
- panels/reference.rs + pages.rs + widgets.rs + markdown.rs + highlight.rs: ReferenceBrowser content per WA §8 / WN §11: nav 270 (Topics numbered 1–19 from mips_core::docs::topics(); other tabs grouped entries with mnemonic + summary; one flat match list while searching with tab match counts; Enter opens the best match), selected row field + accent bar + 600; page with breadcrumb {Tab} ▸ {i} of {n} (+ ‹ Back link), H1 title, markdown body in BodyLarge with code blocks on screen/screen_fg (syntax mapped to dark variants), ## headings H2, lists; actions Open the example: {title} (TOPIC_EXAMPLES table of WN §11; test every mapped id and file exists) and Next: {topic} ›. Tables (D53): extend the docs markdown subset with pipe tables (a header row, a | --- | separator row, body rows; inline code and bold allowed in cells): update the Topic doc comment in mips-core docs/mod.rs and validate_markdown in docs/tests.rs (accept well-formed tables, reject ragged ones), add the Who saves what table (register · saved by · preserved across jal) to the calling-convention section of docs/topics/basics.rs, and render tables in panels/reference/markdown.rs (header row in the Section role, dashed row rules, mono cells for code). mips-cli does not render topics, so its output is unchanged. Keep Back/Forward (Alt+←/Alt+→) and search scoring.

Tests: existing browser tests keep passing with the renamed type; renders each tab; search flat list; TOPIC_EXAMPLES ids and files exist; Esc clears search first; three themes; glyph test.

More tests: docs tables validate (well-formed accepted, ragged rejected); the Who saves what table renders in three themes.

**Acceptance.**

* PLAN §0.1 gate passes
* Help ▸ Reference, Getting started and the header ? open the window matching WinReference in a smoke run
* reference/dock.rs and reference/index.rs untouched
* The calling-convention topic shows the Who saves what table; cargo test -p mips-core passes with the new validation
* Three-theme render tests call panels::testing::audit::assert_readable (PLAN §0 rule 12)

### Wave 9

Integration: complete shell routing and notifications, log sources and restore toasts; remove transitional shell code; build the audit scenarios for wave 10.

#### INTEGRATION — Shell integration: routing, auto-switch toasts, notifier wiring, log sources, restore toasts, transitional cleanup

* **Change ids:** SYSTEM-10 (completion), WA-21, WINDOWS-20, C-LOG push sites
* **Owns:** `crates/mips-gui/src/app/mod.rs`, `crates/mips-gui/src/app/windows.rs`, `crates/mips-gui/src/app/files.rs`, `crates/mips-gui/src/app/assemble.rs`, `crates/mips-gui/src/app/run.rs`, `crates/mips-gui/src/app/export.rs`, `crates/mips-gui/src/app/breakpoints.rs`, `crates/mips-gui/src/app/tests`, `crates/mips-gui/src/commands.rs`, `crates/mips-gui/src/main.rs`, `crates/mips-gui/src/header.rs`, `crates/mips-gui/src/toolbar.rs`, `crates/mips-gui/src/status_bar.rs`, `crates/mips-gui/src/write_stage.rs`, `crates/mips-gui/src/assemble_stage.rs`, `crates/mips-gui/src/dialogs/mod.rs`, `crates/mips-gui/src/notify.rs`, `crates/mips-gui/src/toasts.rs`, `crates/mips-gui/src/run_state.rs`, `crates/mips-gui/src/run_loop.rs`, `crates/mips-gui/src/run_controls.rs`, `crates/mips-gui/src/shortcuts.rs`, `crates/mips-gui/src/persist.rs`, `crates/mips-gui/src/settings.rs`, `crates/mips-gui/src/document.rs`, `crates/mips-gui/src/panels/testing/scenarios.rs`
* **May touch (registration only):** nothing

**Brief.** Finish the shell so every feature built in waves 1–8 is wired end to end, and remove transitional code. POLISH runs after you (wave 10), so you may change contracts here, including new Action variants or Nav fields, if a real integration need requires it; list each change in your final report and commit message (DOCS copies them into PLAN §9). Read SS §4.4, §5.7 (routing and auto-switch tables), §8.4, §9, §10, §12 (updated tests), WA §6, §7.1, WN §4.3–4.4, §16, §17, RB §10.1 (shell push sites), RC §8, PLAN D3, D10, D13, D14, D25, D58, D61.

- Auto-switch rules of SS §5.7 (SHELL wired them in wave 3; verify and finish them now that the NOTIFY cards exist): stop events (breakpoint, halt, runtime error) while in Write → Info/Error toast with action Show (NoticeAction::ShowStage(Run)); in Assemble → switch to Run; input wait in Write → Warning toast with Go to console (FocusConsoleInput), in Compact Run → open the drawer, in Assemble → switch to Run; explicit F3 with warnings focuses Report (after_assemble) and the listing preselects the first warning (WA-MODEL).
- Notifier wiring: every note() call site picks its surface via Notifier::note (policy in notify.rs); NoticeAction::OpenMessages opens the Write-stage Messages popover (nav.open_messages_popover, D25) while in Write and focuses the Messages tab elsewhere; title/detail splits verified; Undo toasts for Reset layout (UndoToken::Layout with Workbench::snapshot) next to the existing Clear breakpoints and Restore defaults ones; Back-refusal notes per SS §8.4; repaint deadlines.
- Session restore (app/files.rs): push dialogs::welcome::restored_draft_notice / reopen_failed_notice and remove a NotFound path from settings.recent_files.
- Log sources (RB §10.1): assembler summary push_from(Assemble, Success); halt messages Run; save/export File; register/memory edits Edit; reveal(index) for runtime errors and Step Over/Out results; stuck diagnostic as Error with label Exception and the RB text.
- Routing: GotoSource for an included file in Write → editor include tab (nav.editor_line; W-CHROME consumes it), in Run → Included-file window; ShowReference per D10; Edit ▸ Cut/Copy/Paste switch to Write and act on the editor with the D58 enable rules; verify the D61 modal rule now that every window is on its final chrome (modal_open covers Settings, Welcome, Shortcuts, About, Unsaved, syscall and the Export sheet; the Reference window and tool windows keep shortcuts live).
- Cleanup in your files: delete transitional code no longer used (legacy WelcomeChoice handling, status_bar::show_legacy and the StatusKind paths superseded by line_for, unused toolbar helpers, stub forwarding that owners replaced, the transitional header pieces); run the dead-code sweep of PLAN §0.2 for your files; keep every test meaningful. Transitional code in panel, wb and theme files is removed by the POLISH packages (wave 10) and SWEEP (wave 11).
- panels/testing/scenarios.rs (C19): pub enum Scenario and pub fn scenario(s: Scenario) -> TestCtx for the busy states the POLISH packages audit: Write editing / empty / large / encoding; Assemble ok / warnings / stale / failed / include missing; Run paused / running live / waiting for input / each stop kind / handler / stuck / rewound / capped log / compact drawer open. Each scenario builds a real machine, document and RunView (no hand-faked colours); a test renders every scenario once.
- Tests (app/tests/*): every_window_renders opens every ShellWindow incl. Reference, Export sheet for each kind, Breakpoints with disabled rows and toasts of each kind; toasts_follow_the_surface_policy; navigation_actions_focus_the_right_tab_and_fill_nav covers the SS §5.7 table in all three stages; F-keys and Ctrl+1/2/3 from every stage; stage-yank toasts; restore toasts; log sources; apply any cross-owner test fixups reported by waves 1–8 that the orchestrator has not applied yet.

**Acceptance.**

* PLAN §0.1 gate passes; test count ≥ previous
* Full smoke run of the SS §5.7 tables: every action in Write, Assemble and Run lands where the table says
* No transitional code left in owned files (the §0.2 sweep over them reports nothing; no #[allow(dead_code)] added)
* Every contract change listed in the final report
* panels::testing::scenarios covers every state listed in the brief and each renders

### Wave 10

Polish in four file-disjoint areas: three-theme readability audit, narrow windows and consistency.

#### POLISH-KIT — Polish: tokens, kit, workbench chrome and panel routing

* **Change ids:** SYSTEM-20 (audit), RBC-17 (kit part), narrow-window and consistency sweep
* **Owns:** `crates/mips-gui/src/theme.rs`, `crates/mips-gui/src/appearance.rs`, `crates/mips-gui/src/fonts.rs`, `crates/mips-gui/src/wb`, `crates/mips-gui/src/workbench`, `crates/mips-gui/src/docking.rs`, `crates/mips-gui/src/panels/mod.rs`, `crates/mips-gui/src/panels/live.rs`, `crates/mips-gui/src/panels/testing/audit.rs`, `crates/mips-gui/src/theme_audit/mod.rs`
* **May touch (registration only):** nothing

**Brief.** Audit and fix the shared layers (tokens, wb kit, workbench chrome) for readability, consistency and narrow windows. Three other POLISH packages run in parallel on the other areas: do not touch their files, and report any issue you find there in your final report (the orchestrator turns it into a follow-up). Read SS §1.2 (contrast rules), §11 and §12 (theme_audit), WA §1.1 (contrast rules) and §10 (theme_audit pairs), RC §1 (rules), RB §1.1 (rules), §12 (narrow layouts) and §14 (theme-audit row), WN §1.3 (glyph policy), and PLAN D63. Read the boards of every surface you check.

- theme_audit/mod.rs: audit the kit (every wb widget in every state) and the workbench chrome (dock tabs with badges and accessories, drawer, More ▾, machine strip, floating windows) in Light, Dark and Phosphor, with panels::testing::scenarios and panels::testing::audit. Fix audit.rs itself if it misjudges a case, and say so in your report.
- Glyph sweep: one test that scans the GUI sources (std::fs from CARGO_MANIFEST_DIR) for literal non-ASCII chars inside string literals. Each must render in its family or be known to wb::text::glyph_icon.
- Narrow: the workbench at 1440, 1280, 1024 and 960 px wide and at 24 pt text. Write and Assemble docks stay ≥ 380; the Run compact merged dock is 400 wide with More ▾ and the machine strip; the header never overlaps.
- Consistency in owned files: the keyboard focus ring on dock tabs and on every kit control; Phosphor mono everywhere; row heights and paddings per role; no Color32 literal outside theme.rs.
- Legacy palette aliases: keep the fields. The other POLISH packages remove their uses in parallel, and SWEEP deletes the unused aliases in wave 11.

Tests: kit and workbench audits in three themes, the glyph sweep, narrow workbench tests. Every fix comes with a regression test.

**Acceptance.**

* PLAN §0.1 gate passes
* The kit and workbench audits pass in Light, Dark and Phosphor with only the documented exceptions
* The glyph sweep passes over the whole GUI crate
* Smoke run at 1024 and 960 px and at 24 pt shows no clipped or overlapping workbench chrome

#### POLISH-WRITE — Polish: Write and Assemble surfaces

* **Change ids:** SYSTEM-20 (audit), narrow-window and consistency sweep
* **Owns:** `crates/mips-gui/src/panels/editor.rs`, `crates/mips-gui/src/panels/editor`, `crates/mips-gui/src/panels/problems.rs`, `crates/mips-gui/src/panels/outline.rs`, `crates/mips-gui/src/panels/outline`, `crates/mips-gui/src/panels/example_list.rs`, `crates/mips-gui/src/panels/reference.rs`, `crates/mips-gui/src/panels/reference`, `crates/mips-gui/src/panels/text_segment.rs`, `crates/mips-gui/src/panels/text_segment`, `crates/mips-gui/src/panels/report.rs`, `crates/mips-gui/src/panels/layout_map.rs`, `crates/mips-gui/src/panels/symbols.rs`, `crates/mips-gui/src/panels/symbols`, `crates/mips-gui/src/panels/encoding.rs`, `crates/mips-gui/src/include_viewer`, `crates/mips-gui/src/theme_audit/write_assemble.rs`
* **May touch (registration only):** nothing

**Brief.** Audit and fix the Write and Assemble surfaces (editor, Write dock, Listing, Assemble dock, Included-file window) for readability, consistency and narrow windows. Three other POLISH packages run in parallel on the other areas: do not touch their files, and report any issue you find there in your final report (the orchestrator turns it into a follow-up). Read SS §1.2 (contrast rules), §11 and §12 (theme_audit), WA §1.1 (contrast rules) and §10 (theme_audit pairs), RC §1 (rules), RB §1.1 (rules), §12 (narrow layouts) and §14 (theme-audit row), WN §1.3 (glyph policy), and PLAN D63. Read the boards of every surface you check.

- theme_audit/write_assemble.rs: audit every Write and Assemble tab and the Included-file window in Light, Dark and Phosphor, in the panels::testing::scenarios states editing, empty, large, hover, navigate, encoding, stale, failed, warnings and include missing.
- Narrow: dock tabs at 380 px, the editor at 540 px, the whole stage at 1024 and 960 px wide and at 24 pt text.
- Consistency: every context menu uses wb::menu (title rows, 28 px rows, F-key hints); chips, buttons and inputs come from wb; widths that hold text use wb::metrics::text_w; glyphs in running text use wb::text::label_with_glyphs; the keyboard focus ring shows on every interactive control.
- Replace every legacy palette alias in owned files with its canonical token. Remove the help.rs compat items left by W-HELP / W-CHROME once nothing uses them.

Tests: the audits above, narrow-width render tests per surface. Every fix comes with a regression test.

**Acceptance.**

* PLAN §0.1 gate passes
* Audits pass for every Write and Assemble tab and the Included-file window in three themes
* No legacy palette alias is used in owned files; every context menu uses wb::menu
* Smoke run at 1024 and 960 px and at 24 pt shows no clipped or overlapping controls in Write and Assemble

#### POLISH-RUN — Polish: Run surfaces

* **Change ids:** SYSTEM-20 (audit), RBC-17, narrow-window and consistency sweep
* **Owns:** `crates/mips-gui/src/panels/code_view.rs`, `crates/mips-gui/src/panels/code_view`, `crates/mips-gui/src/panels/machine.rs`, `crates/mips-gui/src/panels/machine`, `crates/mips-gui/src/panels/pipeline.rs`, `crates/mips-gui/src/panels/pipeline`, `crates/mips-gui/src/panels/inspector.rs`, `crates/mips-gui/src/panels/inspector`, `crates/mips-gui/src/panels/devices.rs`, `crates/mips-gui/src/panels/bitmap.rs`, `crates/mips-gui/src/panels/bitmap`, `crates/mips-gui/src/panels/keyboard.rs`, `crates/mips-gui/src/panels/keyboard`, `crates/mips-gui/src/panels/registers.rs`, `crates/mips-gui/src/panels/registers`, `crates/mips-gui/src/panels/memory.rs`, `crates/mips-gui/src/panels/memory`, `crates/mips-gui/src/panels/stack.rs`, `crates/mips-gui/src/panels/stack`, `crates/mips-gui/src/panels/variables.rs`, `crates/mips-gui/src/panels/console.rs`, `crates/mips-gui/src/panels/console`, `crates/mips-gui/src/panels/messages.rs`, `crates/mips-gui/src/panels/log.rs`, `crates/mips-gui/src/history_bar.rs`, `crates/mips-gui/src/theme_audit/run.rs`
* **May touch (registration only):** nothing

**Brief.** Audit and fix the Run surfaces (code view, history bar, Machine, Pipeline, Inspector, Devices, Registers, FPU, CP0, Memory, Stack, Variables, Console, Messages) for readability, consistency and narrow windows. Three other POLISH packages run in parallel on the other areas: do not touch their files, and report any issue you find there in your final report (the orchestrator turns it into a follow-up). Read SS §1.2 (contrast rules), §11 and §12 (theme_audit), WA §1.1 (contrast rules) and §10 (theme_audit pairs), RC §1 (rules), RB §1.1 (rules), §12 (narrow layouts) and §14 (theme-audit row), WN §1.3 (glyph policy), and PLAN D63. Read the boards of every surface you check.

- theme_audit/run.rs: audit every Run tab and the history bar in Light, Dark and Phosphor, in the panels::testing::scenarios states paused, running live, waiting for input, every stop kind, handler, stuck, rewound, capped log and compact drawer open.
- Narrow, with the RB §12 minimums: Memory hides ascii, then scrolls; FPU uses a single column below 420; the Variables value column keeps 80; Messages hides its hint, then shrinks the location column to 90; Registers shows 3 columns at 1024. Also check the code view at 1024 and 960 px wide and at 24 pt.
- Consistency: every context menu uses wb::menu; chips, buttons and inputs come from wb; widths that hold text use text_w; glyphs in running text use label_with_glyphs; the focus ring shows on every control.
- Replace every legacy palette alias in owned files with its canonical token.

Tests: the audits above, narrow-width render tests per tab. Every fix comes with a regression test.

**Acceptance.**

* PLAN §0.1 gate passes
* Audits pass for every Run tab and the history bar in three themes
* The RB §12 narrow minimums hold (tests); no legacy palette alias is used in owned files
* Smoke run at 1024 and 960 px and at 24 pt shows no clipped or overlapping controls in Run

#### POLISH-SHELL — Polish: header, status bar, menus, toasts and every window

* **Change ids:** SYSTEM-20 (audit), narrow-window and consistency sweep
* **Owns:** `crates/mips-gui/src/app`, `crates/mips-gui/src/header.rs`, `crates/mips-gui/src/status_bar.rs`, `crates/mips-gui/src/toolbar.rs`, `crates/mips-gui/src/menus.rs`, `crates/mips-gui/src/notify.rs`, `crates/mips-gui/src/toasts.rs`, `crates/mips-gui/src/write_stage.rs`, `crates/mips-gui/src/assemble_stage.rs`, `crates/mips-gui/src/settings_ui.rs`, `crates/mips-gui/src/dialogs`, `crates/mips-gui/src/breakpoint_list.rs`, `crates/mips-gui/src/statistics.rs`, `crates/mips-gui/src/range_dialog.rs`, `crates/mips-gui/src/export_sheet.rs`, `crates/mips-gui/src/reference_window.rs`, `crates/mips-gui/src/theme_audit/windows.rs`
* **May touch (registration only):** nothing

**Brief.** Audit and fix the shell and windows (header, status bar, history-bar placement, app and export menus, toasts, Settings, Welcome, Shortcuts, About, syscall dialogs, unsaved prompt, Breakpoints, Statistics, Memory range, Export sheet, Reference window) for readability, consistency and narrow windows. Three other POLISH packages run in parallel on the other areas: do not touch their files, and report any issue you find there in your final report (the orchestrator turns it into a follow-up). Read SS §1.2 (contrast rules), §11 and §12 (theme_audit), WA §1.1 (contrast rules) and §10 (theme_audit pairs), RC §1 (rules), RB §1.1 (rules), §12 (narrow layouts) and §14 (theme-audit row), WN §1.3 (glyph policy), and PLAN D63. Read the boards of every surface you check.

- theme_audit/windows.rs: audit the header and status bar in every stage, both menus, every toast kind and every window and dialog in Light, Dark and Phosphor (scenarios from panels::testing::scenarios).
- Narrow: the header at 1440, 1280, 1024 and 960 px wide and at 24 pt text (Continue stays last, nothing overlaps); every window clamps at 960 × 600.
- Consistency: the focus ring on every control; Esc and backdrop behaviour per WN §1.4; window title bars, footers and button kinds from wb::window and wb::button; text_w and label_with_glyphs as in the other areas.
- Replace every legacy palette alias in owned files with its canonical token.

Tests: the audits above, narrow header tests, a 960 × 600 clamp test per window. Every fix comes with a regression test.

**Acceptance.**

* PLAN §0.1 gate passes
* Audits pass for the header, status bar, menus, toasts and every window in three themes
* Every window fits at 960 × 600; the header never overlaps at 960 px or 24 pt
* No legacy palette alias is used in owned files

### Wave 11

Release: dead-code sweep and final docs.

#### SWEEP — Dead-code sweep and legacy alias removal

* **Change ids:** cleanup
* **Owns:** `crates/mips-gui/src`, `crates/mips-core/src`, `crates/mips-cli/src`
* **May touch (registration only):** nothing

**Brief.** Remove what the overhaul left unused, without changing behaviour. DOCS runs in parallel and owns only documentation files.

- Run the dead-code sweep of PLAN §0.2 over mips-gui. Remove each genuinely dead item, or make test-only helpers #[cfg(test)]. Restore lib.rs before committing.
- Delete the legacy palette alias fields of theme.rs that nothing references (grep).
- Find every remaining "// stub →" marker. Each must have been replaced by its owner: list any that remain, with the file and the owner, as findings in your report instead of deleting behaviour.
- Check mips-core and mips-cli with cargo clippy --all-targets for warnings.

Do not change visible behaviour, the intent of tests, or public contracts beyond deleting unused items.

**Acceptance.**

* PLAN §0.1 gate passes
* The §0.2 sweep reports no dead item in mips-gui
* No "// stub →" marker remains, or each one is listed in the report with its owner
* Test count unchanged, except tests deleted together with dead code (listed)

#### DOCS — DESIGN.md §9 rewrite, README update with screenshots, release check

* **Change ids:** SYSTEM-20 (docs)
* **Owns:** `DESIGN.md`, `README.md`, `docs/screenshots`, `design/README.md`, `design/spec/PLAN.md`
* **May touch (registration only):** nothing

**Brief.** Document the shipped overhaul and verify the release. SWEEP runs in parallel and only deletes unused code. Read the final code, PLAN.md (decisions, §6 included/deferred, §9 status log), SS §15, and the current DESIGN.md §9 and README.

- DESIGN.md §9 rewrite to match the code: stage model (Write · Assemble · Run, per-stage docks, primary panes, LayoutMode thresholds, compact drawer), module map and ownership (app/* split, wb kit, workbench, panels with their tabs, run_state/run_controls, build_report/live_check/lints, notify/toasts, windows), crate layout (library mips_gui + binary mips-sim, public modules, the dead-code sweep), tokens and themes (Light/Dark/Phosphor and how Phosphor is stored, contrast rules and the audit helper, font hook and how to add the Plex TTFs), header/status/menus/toasts behaviour, persistence keys (mips.wb.*, legacy mips.dock policy, new serde-default fields), shortcuts incl. Ctrl+1/2/3 and F5 Run again, core additions (call stack, exec counts, deepest call, preview, undoable edits, dialog replay, the DivByZero event, the opt-in key queue cap, docs tables). Update other DESIGN.md sections only where the core changes require it (§4.7 stepping/undo).
- README.md: update Features (workbench stages, themes, new panels, history bar, toasts), Keyboard shortcuts table (Ctrl+1/2/3, F5 Run again), and add a Screenshots section with real captures stored in docs/screenshots/: Write, Assemble, Run (paused) at 1440×900 in Light, Dark and Phosphor, plus Run at 1024×768. Capture them from the release build (cargo build --release; run mips-sim with an example, use an OS screenshot script kept in your scratchpad, not in the repo). If capturing is impossible in the environment, link the design renders under design/screens/ labelled as design mockups and say so in PLAN §9.
- design/README.md: note that spec/ now holds the implementation spec and plan.
- PLAN.md §9: summarise final status, deviations and deferred items.
- Release check: full gate (PLAN §0.1) on the final tree, cargo build --release, smoke run of the three stages in three themes, fresh-profile start and start with an old storage (layout notice once).

**Acceptance.**

* PLAN §0.1 gate passes on the final tree; cargo build --release succeeds
* DESIGN.md §9 and README describe the shipped behaviour (no references to the removed menu bar/toolbar)
* README has a Screenshots section with images that exist in the repo (or the documented fallback)
* PLAN §9 lists final deviations and deferred items

---

## 6. "(proposed)" features: included or deferred

The brief puts every "(proposed)" feature in scope unless it is clearly infeasible. Revision 2 moves D18, D25, D28,
D31 (opt-in) and D53 from deferred to included.

Included (in scope, package in brackets):

| Feature | Package |
|---|---|
| Phosphor theme, scanlines, theme cards, VIEW ▸ Theme ▸ Phosphor (stored per D60) | CONTRACTS, TOKENS, KIT, SETTINGS, MENU |
| IBM Plex font hook with egui-default fallback (TTFs added later under `assets/fonts`) | TOKENS |
| Stage workbench, header, caps status bar, Ctrl+1/2/3, Run again, editor shortcuts from every stage | WORKBENCH-BASE, SHELL, SHELL-HEADER, SHELL-STATUS, RUN-MODEL |
| Toasts, sticky error toasts, Undo toasts (Clear breakpoints, Reset layout, Restore defaults), session-restore toasts, removing a missing file from Recent | NOTIFY, SHELL, BREAKPOINTS, SETTINGS, DIALOGS-B, INTEGRATION |
| Compact 1024 layout: merged dock, console drawer, More ▾, machine strip | WORKBENCH, SHELL-HEADER, R-MACHINE |
| Live checking as you type; lints (unused data labels, delay-slot check, `$k0/$k1`) | WA-MODEL |
| Failed assembly keeps the last good build ("your last good build ({hh:mm}) is untouched") | WA-MODEL, SHELL-HEADER, A-LISTING, A-REPORT |
| Quick fixes, error popover, hover card with "on this line", overview ruler, long-line marker, start chooser | W-EDITOR, W-HELP, W-CHROME |
| File tabs with read-only include tabs, single-row find/replace, regex search, go-to hint, editor footer | W-CHROME |
| Write-stage Messages popover ("files opened this session") | W-CHROME, INTEGRATION |
| Problems, Outline, Examples, Reference dock card (Insert template, did-you-mean) | W-DOCK, W-HELP |
| Listing segments and `.data` view, pseudo-expansion toggle, stale banner, warnings strip, failure view, Locate file… | A-LISTING, WA-MODEL |
| Report, Memory layout (with "deepest recursion seen"), Encoding tabs; failed-attempt labels | A-REPORT, A-LABELS-ENC, CORE-A |
| Run code view with value hints, crumbs, banners, counts mode, `(last time)` | R-STORY, R-CODE |
| History bar with drag-to-rewind, recorded future, Jump to latest, breakpoint ticks | R-STORY, RUN-MODEL |
| Shadow call stack, execution counts, deepest call, next-instruction preview, undoable debugger edits, dialog-answer replay | CORE-A, CORE-B |
| Machine tab and strip; Pipeline pager, hazard sentence, CPI foot; Devices tab with overlap warning; Inspector card and top strip, decimal input, RI explanation | R-MACHINE, R-PIPE-INSP, R-DEVICES |
| Keyboard queue cap 16 with `RX overrun · n keys lost` (opt-in setting, D31) | CORE-A, SETTINGS, R-DEVICES |
| Registers grid with change/bad/warn outlines and notes; FPU annotations; CP0 cards, banners, notes | B-REGS, B-CP0 |
| Memory edit card, short go-to errors, Binary rows with collapsed gaps, BadVAddr outline | B-MEMORY, B-STACK |
| Stack frames, folding, runaway-recursion banner; Variables tab with Watch and Show as | B-STACK, B-VARS |
| Console wrapping, control-character tokens, repeat folding, footer, paste queue; Messages chips, cap strip, time/kind/location columns | B-CONSOLE, B-MESSAGES |
| Silent division-by-zero warning (dedicated core event; register/CP0/console/code notes) | CORE-A, RUN-MODEL, B-REGS, B-CP0, B-CONSOLE, R-STORY |
| Show in Pipeline context item | A-LISTING, R-CODE, R-PIPE-INSP |
| Breakpoint enable dots, hit counts, Disable all, hot row, disabled breakpoints persisted | BREAKPOINTS (+ hit counting since CONTRACTS) |
| Settings pages: argv preview table, pseudo-off hover preview, editor preview, reassemble notice, key-queue row | SETTINGS |
| Export preview sheet; memory-range preview, radio formats, field errors; statistics cycle bar | EXPORT, STATS-RANGE |
| Reference window; tables in Reference topics ("Who saves what") | REFWIN |
| Edit ▸ Cut / Copy / Paste menu items | CONTRACTS, HOOKS, SHELL, MENU |

Deferred (not built in this overhaul):

| Feature | Reason |
|---|---|
| Code folding (WbWriteLarge "8 lines folded") | `egui::TextEdit` must show the buffer verbatim; folding needs a custom text editor. |
| Multi-document editing ("Open a copy in a new editor tab") | The app has one `Document`; a multi-document model is a separate project (D17). |
| Phosphor CSS text glow | egui has no cheap text shadow; scanlines are kept (D7). |
| Bundled IBM Plex TTF files | The font files are not in the repo yet; the hook falls back to egui fonts and picks them up when they are added. |
| Story-specific board texts (`— base case next`, `(n = 13 is too big)`, parameter names) | Not derivable from the program; generic templates are used (D37). |

The orchestrator should confirm the remaining five deferrals with the user before wave 4. The plan does not depend
on them.

---

## 7. Merge protocol and test strategy

* The orchestrator creates each wave's worktrees from the merged result of the previous wave. Packages commit; the
  orchestrator merges them in the listed order and resolves nothing by hand (file-disjointness keeps merges clean),
  then runs the §0.1 gate on the merged tree. A failing gate is fixed by a short follow-up task, given to the owner of
  the failing file, before the next wave starts.
* Waves 0 and 1 are single packages; review their result against §3 (every item present, `contracts_are_reachable`
  green, behaviour unchanged) before starting wave 2, because every later package builds on them.
* Test count starts at 1,185. Each package reports the count before and after, and lists every test it replaced.
* UI tests use the shared, frozen harnesses (`panels::testing::{TestCtx, paint, regs, editor, reference}` and the app
  `Harness`). Every new surface is rendered in Light, Dark and Phosphor through `panels::testing::audit` (§0 rule 12),
  and at narrow widths where the spec defines behaviour.
* Pure logic (classifiers, models, text builders) lives in separate modules with table-driven tests: `run_state`,
  `code_view::story`, `code_view::hints`, `machine::model`, `registers::explain`, `registers::cp0_notes`,
  `stack::rows`, `outline::model`, `build_report`, `lints`, `quickfix`, `text_diff`, `notify`, `status_bar::line_for`,
  `write_stage`, `assemble_stage`.
* Tests never depend on a parallel package's stub: a package tests its own functions with hand-built inputs, and
  consumes same-wave work only through the frozen signatures (§4).
* Performance guards (§0 rule 13):

  | Guard | Kind | Run by |
  |---|---|---|
  | `large_documents_stay_fast` (editor) | existing test, unchanged | every gate |
  | Core benchmark ≥ 5 M instructions/s and ≤ 10 % slower than the baseline | `#[ignore]` bench, `cargo test --release -p mips-core -- --ignored benchmark` | CORE-A, CORE-B (when `cpu/exec.rs` changes), SWEEP |
  | Stack rows for 31 k frames < 5 ms | `#[ignore]` bench, number reported | B-STACK |
  | `text_diff` on 50 k lines < 20 ms | `#[ignore]` bench, number reported | WA-MODEL |
  | Live check off the UI thread | normal test (worker thread asserted, no timing) | WA-MODEL |
  | `snapshot_gen` stable while paused | normal test | RUN-MODEL |

---

## 8. Risks and mitigations

| Risk | Mitigation |
|---|---|
| The foundation is large | It is split into SCAFFOLD (mechanical, wave 0), CONTRACTS (declarations, wave 1), six parallel packages (wave 2) and the shell packages (wave 3). Each has milestones with a green gate and a commit. |
| `dead_code` from contracts published before their consumers | Library crate with public modules (§0 rule 10); the dead-code sweep (§0.2) runs in waves 9 and 11. |
| Contract drift between parallel packages | Contracts frozen after wave 1, including the pre-declared C20 APIs and the C21 hooks; consumers use only those signatures; contract changes go through the orchestrator. |
| Tests written against a parallel package's stub | StageInputs carries precomputed values; core work lands in wave 2 before its GUI consumers; `run_controls()` output is frozen in wave 2; §7 rule on hand-built inputs. |
| egui_dock invariants (primary panes, px anchoring) fight user drags | Normalisation re-asserted every frame (respecting `hidden_tabs` and hidden groups); `user_sized` stops anchoring; tests `dragging_a_gap_marks_user_sized`, `toggle_tab_survives_normalisation`. |
| Tab-bar accessories never fit | `fill_tab_bar = false` (errata §1.1); per-tab Chrome protocol; test `accessory_hidden_is_per_leaf`. |
| Caches rebuilt on every repaint | `snapshot_gen` per D65; test `snapshot_gen_is_stable_while_paused`. |
| Users lose custom layouts on upgrade | One-time notice; Reset layout restores defaults; `mips.dock` left untouched for downgrades (D15). |
| Settings lost on downgrade after choosing Phosphor | Phosphor stored as `theme: Dark` + `phosphor: true` (D60). |
| Shortcuts swallowed by windows | The D61 modal rule; Welcome closed in `Harness::new()`; test `modal_windows_block_shortcuts_but_reference_does_not`. |
| Glyph coverage without Plex | `wb::icons` paints every missing glyph; `label_with_glyphs` for running text; per-package `missing_glyphs` tests; the POLISH-KIT glyph sweep. |
| Text clipping at the default 14 pt (text 1.12 × board px) | `wb::metrics::text_w` for every width that holds text (§0 rule 7). |
| Hot-path cost of call stack / exec counts | Push/pop only on link/jr/eret; a `Vec<u64>` indexed by the code map; benchmark against a recorded baseline in CORE-A. |
| Rewind replay side effects (dialogs, files) | Dialog replay (RUNCORE-04); seeks stop before file syscalls (D32). |
| Keeping the last good build after a failed assembly confuses the Run stage | Stale notices already exist for an out-of-date build (D22); `kept_build_at` drives explicit texts; the breakpoint test is updated deliberately (D18). |
| Intermediate waves show transitional UI (fallback panels, placeholder notices) | Acceptable between waves; no wave removes a feature (View ▸ Stage rows from wave 1, real stage tabs from wave 3); POLISH and SWEEP remove transitional code. |
| Hard-coded colours or faint-on-tint text slip in | Tokens-only rule; the audit helper ships in wave 2 and is mandatory in every three-theme test from wave 3 on; the POLISH packages audit every surface in wave 10. |
| `app/*` behaviour scattered across packages | SCAFFOLD splits `app.rs` by concern; C21 fixes every cross-file hook and its single home; INTEGRATION owns the rest in wave 9. |

---

## 9. Status log

Packages report deviations from this plan (what, why, which contract) and cross-owner test fixups in their final
report and commit message, not in this file. The orchestrator keeps the list between waves; DOCS (wave 11) copies it
here with the final state.

### 9.1 Orchestrator rulings after waves 0–1 (binding for every later package)

| # | Ruling |
|---|---|
| R1 | **Toolchain.** The installed toolchain is rustc/clippy/rustfmt **1.97.1**, not 1.95. The gate runs on 1.97.1. |
| R2 | **C21 concrete parameters are frozen as CONTRACTS wrote them:** `after_stop(ctx, StopEvent)`, `after_assemble(ctx, AssembleOutcome)`, `handle_export_event(ctx, frame, ev)`, `export_as(ctx, frame, kind, Option<String>)`, `handle_breakpoint_event(ctx, ev)`, `set_breakpoint_enabled(ctx, addr, on)`, `run_again(ctx)`, `jump_to_latest(ctx)`, `rewind_to(ctx, step)`, `locate_include(ctx, loc)`, `capture_sources(&AsmReport)`, `show_windows(ctx, frame)`. The code in `crates/mips-gui/src/app/**` is the reference when the C21 table abbreviates. |
| R3 | **Visibility.** `MipsApp::stage_inputs` and `restore_breakpoints` are `pub` (rule 10, D64), not `pub(in crate::app)`. Struct fields may stay private while only the parent module and its children read them. An owner makes a field `pub` once a module outside that subtree needs it. |
| R4 | **C15 window show.** `IncludeViewer::show(&mut self, ctx, &mut WindowCtx) -> Vec<ViewerEvent>` like every window; the body is `IncludeViewer::draw(ctx, &ViewerCtx)`. `doc.last_build` is filled after every assembly, success or failure. |
| R5 | **Export tests.** SCAFFOLD put the 4 export tests in `app/tests/files.rs` (owned by WA-MODEL). EXPORT (wave 8) may edit those 4 tests only. |
| R6 | **Stubs to fill.** `wb::text::missing_glyphs` reports nothing until KIT fills it, so glyph tests check nothing before wave 2 merges. KIT makes it real. `ThemeId::from_visuals` detects Phosphor once TOKENS gives PHOSPHOR its own panel colour. `Scenario` and `audit()` are TOKENS / INTEGRATION. |
| R7 | **Workbench delegation.** `docking.rs` still delegates Workbench → docking. WORKBENCH-BASE inverts it per C6 and updates its own transitional test `transitional_workbench_routes_through_one_dock`. |
| R8 | **Log glyphs.** The `LegacyReset` note in `app/mod.rs` reads "View › Reset layout". SHELL makes it "View ▸ Reset layout" (SS §5.8) and paints the glyph via `wb::text::label_with_glyphs`. |
| R9 | **Already visible after wave 1:** dock titles "Listing" and "Inspector", Edit ▸ Find / Replace, Settings ▸ Theme ▸ Phosphor (looks like Dark until TOKENS), View ▸ Stage, and 13 new tabs with one-line placeholders. File ▸ Export goes through the ExportSheet stub. |
| R10 | **Known pre-existing issue.** At 1024 px wide, the editor toolbar's "Follow PC" overlaps the "37 lines" label. The POLISH packages fix it if the redesigned toolbar still shows it. |

### 9.2 Orchestrator rulings after wave 2

| # | Ruling |
|---|---|
| R11 | **Dependencies are final.** The orchestrator added `chrono = "=0.4.45"` (features `clock`, `std`) and `regex-lite = "=0.1.9"` (D2, D20). `clock::local_offset` now reads the OS time zone, so `hh_mm`, `day_label` and the other local functions return `Some`. Rule 3 applies: no new dependencies from here on. |
| R12 | **C5 `wb::icons::Icon::Star`** (for `glyph_icon('★')`) is accepted into the contract. |
| R13 | `run_loop::tests::short_sleeps_do_not_end_the_frame_at_max_speed` is `#[ignore]` (rule 13: it asserts a 12 ms wall-clock budget and failed under parallel load). |
| R14 | **Test-only or private items that later packages need.** Each owner makes its item usable outside tests in its own wave: `TextSegmentPanel::select` (A-LISTING, wave 4, for R-CODE), `highlight::collect_names` (W-EDITOR, wave 4, for W-HELP / caret_target), `MemoryPanel::set_mode` and the fields `memory/stack.rs` reads (B-MEMORY, wave 4, for B-STACK). |
| R15 | **Dialog replay.** RUN-MODEL's `on_state_edited` also calls `Machine::clear_dialog_replay()`: a debugger edit drops the recorded future, so the replayed dialog answers go with it. |
| R16 | **Delay slots.** With delay slots on, the call stack changes after the delay slot of a `jal` or `jr`, not in the jump step itself (CORE-A). R-STORY and B-STACK describe frames accordingly. A key already in the keyboard receiver does not count toward the queue cap: Devices shows `queued_keys().len()` and "RX overrun · {n} keys lost" uses `dropped_keys()`. |
| R17 | **History size.** A step record is about 750 B. SETTINGS sets `HISTORY_BYTES_PER_STEP` to 750 and the hint to "about 0.75 KB" (and updates its own test); DOCS updates DESIGN.md §4.7. |
| R18 | **Kit usage.** Restyle one ui with `*ui.visuals_mut() = …`, never `ui.set_visuals(…)` (it reaches the global style). Dialog fields use `wb::input::text_field_h(ui, field, DIALOG_FIELD_H)`. On Phosphor current and hot rows, text uses `wb::table::row_ink`. Any test that calls `wb::text::missing_glyphs` first runs one `ctx.run_ui` pass after `testing::install`. |
| R19 | **Phosphor readability defects** listed in `theme_audit` `KNOWN_ELSEWHERE` are bugs for their owners to fix in their own waves: Listing PC row green on green (A-LISTING), editor current line text on `cur_bg` (W-EDITOR), changed values without `changed_bg` (B-MEMORY, A-LABELS-ENC), Reference code blocks on `field` (REFWIN). POLISH-KIT empties the list in wave 10. |
| R20 | **Shell wiring owed by wave 3.** SHELL calls `wb::focus::track(ctx)` once per frame, `wb::canvas::grid` before the dock and `wb::canvas::scanlines` after the windows, checks how scanlines layer against popups, and adds the run-command auto-switch to Run (F5 in Write shows Run). SHELL-HEADER deletes `toolbar::tests::ui_glyphs_render` (KIT's `every_text_glyph_renders` covers it). |
| R21 | **Layout migration.** WORKBENCH-BASE's `mips.dock` → `mips.wb.*` migration resets a stored layout once on the first launch (D15, LegacyReset note). This is expected. |
| R22 | INTEGRATION adds the CORE-A and CORE-B items (`Machine::deepest_call`, `DeepestCall`, `Devices::{KEY_QUEUE_CAP, dropped_keys}`, `MachineConfig::key_queue_cap`, `AsmReport::{symbols, data_items}`) to `contracts_are_reachable`. |
| R23 | **IBM Plex is bundled** (the user approved it): Plex Sans 400/500/600/700 and Plex Mono 400/500/600 1.1.0 with `OFL.txt` are in `crates/mips-gui/assets/fonts`, so `cfg(mips_plex_fonts)` is on, the weights render, and shots show the real letterforms. Packages from wave 4 on compare glyph shapes and widths with the boards too. Wave 3 worktrees were cut before this; the wave-3 integrator re-runs the gate with the fonts. |

### 9.3 Orchestrator rulings after wave 3

| # | Ruling |
|---|---|
| R24 | **Run shots one at a time:** `cargo test -p mips-gui --lib -- --ignored shots_<id> --test-threads=1`. wgpu segfaults when many shot tests run in parallel. |
| R25 | **Windows open below the header.** Every window's default position lies inside the workspace rect, not over the 56 px header and logo (today Statistics, Breakpoints and the range dialog open at (16,16)). Each window owner (INCLUDE, SETTINGS, DIALOGS-A/B, BREAKPOINTS, STATS-RANGE, EXPORT, REFWIN) checks this in its shots; INTEGRATION checks the rest. |
| R26 | **The header has about 2 px of slack** at 960 px and 24 pt with Plex (Write; Assemble 4.4, Run 3). A package that changes header strings, header widgets or kit button metrics runs `header::tests` and must keep `header_controls_fit_and_never_overlap` green without shrinking the header again. |
| R27 | **"CHANGED SINCE {hh:mm}"** in Write's status means the time of the build the source changed since, like the Assemble strip's "source changed since {hh:mm}" and "BUILD FROM {hh:mm}". `dirty_since` is only the fallback. Done by the orchestrator. |
| R28 | **INTEGRATION** (owner of `app/mod.rs`, `app/run.rs`, `app/files.rs` in wave 9): `asm_state()` says Failed when `doc.last_build` failed even though a build is kept (D18); `follow_included_stop` indexes `machine.program.files`, not the failed build's file list; the status prompt passes "opening {name}" for OpenPath and OpenExample; the drop hint gets the SS §13 restyle; `status_bar::show_legacy`, `transitional_line` and `status_chip` are deleted once unused. |
| R29 | **Notices.** NOTIFY (wave 5) and INTEGRATION remove the duplicate notices: a stop in Write gives the app/run.rs note plus the after_stop toast, and an automatic assembly failure gives the assemble.rs note plus the after_assemble toast; keep the toast with the action. `toasts::show` reports the hovered card so the timer pauses (`notifier.tick(time, hovered)`). D25 routing of Open Messages in Write goes to `nav.open_messages_popover` once W-CHROME consumes it. |
| R30 | **R-STORY** ignores the `handler_loop` overlay while the run is rewound (`last_exception` is not rewound). |
| R31 | **W-EDITOR and W-DOCK** read `doc.problems()` (live checking), not `doc.diagnostics`, for squiggles, gutter marks and the Problems tab. The gutter marks one delay-slot warning per line. |
| R32 | **POLISH-KIT**: a disabled Primary, Pause or SuccessPrimary button uses the `raised` fill with `disabled_border` (SS §6.2); the Phosphor 120 px vignette is drawn; the ⮩ step-over icon follows the board. |
| R33 | **Optional contract changes are declined** to avoid churn: no `StatusLead.tooltip`, the LiveChecker stays in `Document`, `BuildReport::build` keeps its signature (callers use `.with_source(text)`). |

### 9.4 Orchestrator rulings after wave 4

| # | Ruling |
|---|---|
| R34 | **C20 `MemEdit::with_format(key, &Machine, NumFormat)`** (B-MEMORY) is accepted into the contract; `new(key, machine)` keeps today's format default. |
| R35 | `panels::editor::ui_tests::typing_in_a_large_file_after_an_idle_frame_is_fast` is `#[ignore]` (rule 13: 100 ms wall-clock assert, failed under parallel load). |
| R36 | **R-CODE** (wave 5) uses R-STORY's `story::banner_with_selection`, `HintEngine::hints`, `focus_line`, `crumb` and `row_overrides`, and caches the banner by `snapshot_gen` (uncached history scans cost 1-2 ms per frame). |
| R37 | **B-CP0** (wave 5) fills `cp0::badge` and `cp0_notes.rs` (still stubs; the CP0 view is the old one moved over). |
| R38 | **W-CHROME** (wave 6) removes the old editor toolbar (including its "1 lines" label), find and go-to bars, banners and `help_tooltip` from `editor.rs`; `code_area.rs` already passes `help::Help` and the hovered `DiagMark`s to the hover-card call site. |
| R39 | **MENU** updates `menus::tab_description(Tab::Memory)` (no stack view any more; that is the Stack tab). |
| R40 | **POLISH-KIT** aligns the kit with the boards: `dropdown_chip` uses the panel fill, an ink border and regular weight; chip text 11 px; painted ▲ and → sized as on the boards; popover Mini buttons regular weight; and it removes the `KNOWN_ELSEWHERE` entries that no longer match (W-EDITOR cur_bg, A-LISTING text segment, B-MEMORY changed values). |
| R41 | **INTEGRATION**: the Step Over crumb counts one frame too few when stepping over a recursive call from inside the same recursion; `GoalInfo` records the call depth. |

### 9.5 Orchestrator rulings after wave 5

| # | Ruling |
|---|---|
| R42 | **NOTIFY deviations accepted:** the Error card's ✕ is `muted` (board and SS §9.2 win over WN §4.2); the timer bar is drawn on Undo cards only; Success and Warning action links use `accent`; restore cards live 10 s; cards are 426 px (rule 7). |
| R43 | **Modals draw above toasts** (WN §4.2). **DIALOGS-A / DIALOGS-B** (wave 8) open their modals at an `egui::Order` above the toast layer; **INTEGRATION** (wave 9) checks every modal (Welcome, prompts, Settings) and adds a test. |
| R44 | **INTEGRATION**: a sticky "Assembly failed" card is dismissed when a later assembly succeeds or another document becomes current. Also R29's leftover duplicate `note()` calls and the explicit `Ttl` on Layout reset are removed. |
| R45 | **Full-app shots dismiss toasts before capturing** (via `notifier.toasts()` + `dismiss`), unless the shot is about toasts. New shots from wave 6 on do this; **POLISH-RUN** retakes `b_stack/*_full` and `b_cp0/exception`, **POLISH-WRITE** retakes `w_help/dock_card_*`. |
| R46 | **WORKBENCH** (wave 7), `workbench/viewer.rs`: the tab badge mark has a space before it (`Stack ▲`, `CP0 ●`) and is drawn in ink on the active tab, in its tone on inactive tabs (RB §2.2). |
| R47 | **W-CHROME** (wave 6): `code_area.rs` calls `hover::card(ui, &help, &diags, token_rect, pane_rect)` instead of `help_tooltip`, building the help with `help::help_for_line` so "on this line" appears; the include tabs host `include_body` with one `IncludeScroll` per tab. |
| R48 | **NOTIFY follow-ups:** **BREAKPOINTS** (wave 8) pushes the Clear-breakpoints Undo card itself; **DIALOGS-B** (wave 8) builds the restore toasts with `.icon(...)` and the Dismiss action. |
| R49 | **POLISH-KIT** (wave 10), in addition to R32 and R40: Alert/Off chip text colours as on the CP0 boards; a counter-clockwise `Icon::Undo` (↺) for the Undo disc; `wb::banner` shows the full text as a tooltip when it is cut with "…"; `tool_window` draws the boards' hard 8/8 px offset shadow (ink 22 %); the painted Play icon sized as on WbRunRunning. |
| R50 | **POLISH-WRITE** (wave 10) may edit `panels/reference/index.rs`: equal-score prefix matches sort alphabetically (`l` → lb, lbu, lh, lui, lw …). It also fixes the hover card's one-frame stale placement (measure before placing). |
| R51 | **POLISH-RUN** (wave 10): the handler crumb must not be elided by the header hint at 1440 px. |
| R52 | No right-click in the frozen Shot API; context menus are covered by `ui_tests` (declined change). |
| R53 | **SWEEP** (wave 11): `StackModel::frame_reads`, `Row::value`, `BinaryView::model` become private or `pub(crate)` if still unused outside their package. |

### 9.6 Orchestrator rulings after wave 6

| # | Ruling |
|---|---|
| R54 | **Write-back bracket** (R-MACHINE): the boards win; **POLISH-RUN** starts the bracket at 30 % of the Regs box width (RC §7.1 is amended). POLISH-RUN also enforces the 120 px minimum box width in the popped-out Machine window. |
| R55 | **Failed sub-lines**: the Report keeps "· nothing was loaded" (WA §5.4.1) and the Listing keeps "· nothing was loaded into memory" (D18); both are verbatim from their specs. |
| R56 | **Report outcome**: the spec's outcome rule wins over the edge board (a build with warnings shows the warnings outcome). |
| R57 | **INTEGRATION** (wave 9): the shell sets `nav.open_messages_popover` when a toast's Open Messages is clicked in Write, and routes `GotoSource` with file ≠ 0 in Write to `nav.editor_line`. Messages push sites pass sources and labels (`push_from` / `push_entry`) and call `log.reveal(index)` for runtime errors and Step Over/Out results; the stuck diagnostic is kind Error with label "Exception". |
| R58 | **WORKBENCH** (wave 7), besides R46: the inactive Messages tab title turns `error` when the log holds an error; the Compact slot calls `Panels::machine_strip` (it draws its own background and dashed rule); the 1280 px top dock height is reduced to the boards' value; tab labels keep their padding from the dock's right border (the Assemble "Encoding" tab touches it). |
| R59 | **POLISH-SHELL** (wave 10) may edit `menus.rs`, `header.rs`, `status_bar*`, `run_controls.rs` and `settings_ui.rs` labels: `menus::tab_description(Tab::Symbols)` no longer says "current value"; Back / Step Over / Step Out labels everywhere reuse `menus::{BACK_LABEL, STEP_OVER_LABEL, STEP_OUT_LABEL}`; the app menu at 960 px must not cut labels with "…" (narrower columns or wrap to fewer columns). |
| R60 | **POLISH-KIT**, besides R49: remove the stale `KNOWN_ELSEWHERE` entry (Phosphor, "labels", changed); `wb::menu::item` gives hovered greyed rows the `field` fill; add a painted ⇧ (U+21E7) icon. |
| R61 | **POLISH-WRITE**, besides R50: the caret-line tint stays visible while focus is in the find or go-to field; painted ↓/↑ in the Memory layout as on the board; the Mono location-link underline sits at the board's offset; the Labels footer's trailing ◆ must not wrap onto its own line. |
| R62 | **SWEEP**: `search::find_all` (tests only) and `search::replace_all` (unused) are removed or made `#[cfg(test)]`; the `messages.rs` test-only pub helpers (`KindTone`, `RowFill`, `tone_color`, `kind_tone`, `one_line`, `LIVE`) become `pub(crate)` or private. |

### 9.7 Orchestrator rulings after wave 7

| # | Ruling |
|---|---|
| R63 | **Devices ▲ badge** (R-DEVICES): shown for an overlap only when the program also addresses the display (`layout_map::draws_on_bitmap`), the same rule as the Memory layout's bitmap conflict; the tab body still warns on any overlap. Confirmed. |
| R64 | **Variables note** (B-VARS): the counted form "{total} labels · showing {n}" appears only while a filter is typed (RB §8.1); the edge board's note with an empty filter is not followed. |
| R65 | **Console actions** (B-CONSOLE): Load input… is disabled with no program or after a halt; Copy, Save… and Clear are disabled with no output (tooltips say why). The trimmed strip keeps the D39 wording. **POLISH-SHELL** makes the Step Out glyph the same everywhere (menu, header, console). |
| R66 | **POLISH-KIT**, besides R49/R60: `ChipKind::Link` uses weight 400; `wb::input::text_field_h` uses 10 px padding plus a 2 px border (WN §5.2). **POLISH-RUN** then replaces the hand-painted link chip in `keyboard.rs` with the kit chip. |
| R67 | **POLISH-RUN**, besides R51/R54: removes the large empty band between the datapath and the memory-map strip in the Machine tab at 1440; may revisit the Pipeline pager (board's "◀ cycles a–b ▶" text if it fits), the Inspector "machine code" link wrap at 560 px and the Phosphor Inspector nav wrap; at 1024 px the Variables name/type columns shrink before the value column reaches its minimum. |
| R68 | **SWEEP**: fold the old `shots_workbench_base_*` in `workbench/viewer.rs` into `workbench/shots.rs`; replace `pipeline/compact.rs` `paint_label`'s `too_many_arguments` allow with a small struct. |
| R69 | The blurred bitmap display in shots is kittest's `predictable_texture_filtering`; the app uses `TextureOptions::NEAREST`. Known artifact, no change. |
| R70 | **INTEGRATION**: fill `LoadedState::last_reassemble_reason` from `apply_settings_changes`; the Run stage focuses Pipeline on `Action::ShowInPipeline`; check the Settings Restore-defaults Undo toast against the modal layer (R43). The final real-app check covers WORKBENCH's list: drag a gap and restart, Reset layout at 1280, narrow to 1024 while a read waits, close a popped-out window. |
| R71 | **DOCS / owners**: R17 leftovers — `run_controls.rs` `BACK_HISTORY_OFF_NOTE` ("about 0.7 KB") is fixed by POLISH-SHELL; `wb/gallery.rs`'s board string by POLISH-KIT. |

### 9.8 Orchestrator rulings after wave 8

| # | Ruling |
|---|---|
| R72 | **Contract addition (C5, additive):** `wb::window::ModalSpec` gains `order: egui::Order` (default: the modal order above toasts, `Order::Tooltip`), `close_button: bool` (default true) and `auto_height: bool` (default false). **INTEGRATION** (wave 9) may edit `wb/window.rs` for this and moves the Export sheet, the Reference window and Settings above the toast layer, completing R43. POLISH-KIT may later move the syscall shell, Welcome, Shortcuts and About back onto the kit modal (optional). |
| R73 | **POLISH-KIT**: Secondary footer buttons use weight 600 (WN §8); footer buttons are 34 px tall as on the boards; `ToolSpec` can resize in one direction only (Breakpoints resizes vertically). |
| R74 | **POLISH-SHELL**: Phosphor scanlines draw above every layer, Tooltip-order modals included. Also: Statistics widens with `text_w` so its footer caption fits; the Phosphor cycle-bar issue and flushed colours are told apart. |
| R75 | **INTEGRATION**: `restore_session` pushes `restored_draft_notice` / `reopen_failed_notice` (and removes the path from Recent on NotFound). Restore cards are held while Welcome is open; their 10 s lifetime starts when Welcome closes (SS §9.5). The legacy `WelcomeChoice` variants are removed from `app/windows.rs`; Licenses opens About through `windows.show_about`. |
| R76 | **INTEGRATION**: `app/export.rs` uses `range_dialog::preview_file_name` for the suggested save name; `replace_document` loads the new file's disabled breakpoints at once (not at the next `sync_breakpoint_lines`). |
| R77 | **POLISH-KIT**, besides R40/R49/R60/R66: prune the stale `KNOWN_ELSEWHERE` "reference" code-on-field entries in `theme_audit`. |

### 9.9 Orchestrator rulings after wave 9

| # | Ruling |
|---|---|
| R78 | **Layer orders** (INTEGRATION deviation, accepted; WN §4.2 amended): the toast layer is `toasts::LAYER_ORDER = Order::Middle`, kept on top of Middle each frame; modals use `wb::window::MODAL_ORDER = Order::Tooltip`, except Settings, which stays at `Order::Foreground` so its dropdown popups draw above it. |
| R79 | **Restore cards under Welcome** (accepted): cards are held, not hidden, while a modal or the Reference window is open; their timers pause (`Notifier::hold_timers`) and they stay under the scrim. The WinWelcome board's undimmed cards are not followed. |
| R80 | **Stuck-handler diagnostic** (accepted): logged once the run stops (pause or halt), so the repeated exception stays one counted entry. |
| R81 | **Contract changes made by INTEGRATION** (recorded). Added: `ModalSpec.{order, close_button, auto_height}`, `MODAL_ORDER`; `GoalInfo.call_depth`; `Notifier::hold_timers`; `toasts::LAYER_ORDER`; `persist::Session.draft_at` (serde default); `MipsApp::notify` returns the notice id; `app::run::{STUCK_LABEL, stuck_diagnostic}`; `app::files::DROP_HINT`; `panels::testing::scenarios::{Scenario::ALL/stage/size/mode/name, ScenarioApp, scenario_app}`. Removed: `status_bar::{show_legacy, StatusBarInfo, transitional_line, status_chip}`, `StatusKind::{label, color}`, `NoteKind::color`, `PcInstruction::tooltip`, `toolbar::toolbar`, `dialogs::DIALOG_WIDTH`, `app::greyed_stages`. `toolbar::icons`, `Document::{live_checker, set_live_checker}` are `#[cfg(test)]`. |
| R82 | **POLISH-SHELL** finishes R75: `dialogs::help::shortcuts_window` reports a Licenses click (e.g. returns `Option<ShortcutsEvent>`), and POLISH-SHELL may edit `app/windows.rs` to open About through `windows.show_about` (no second About modal via a temp flag). |
| R83 | **SWEEP** (wave 11) may edit any owner's files and tests to remove unused contract items: `Command::ToggleTab`; `ShellWindow::{Breakpoints, Statistics}`; `SettingToggle::{Pseudo, StartAtMain, AutoAssemble, SelfModifying, RegNames, HighlightChanges}`; `WindowCtx.{commands, anchors}`; `StageInputs.unsaved_edits`; `HeaderAnchors.{gear, help}`; `HeaderLayout.{parts, fit, tight}` (test-only readers); `Ttl::Sticky`; legacy `WelcomeChoice::{GettingStarted, OpenExample, Reference}`; plus R53, R62, R68. |
| R84 | **DOCS** (wave 11) may edit `crates/mips-core/src/docs/topics/*.rs` texts: `system.rs` (~line 347) still names the toolbar Delay slots checkbox and "Settings > Delay slots"; the path is now Settings > Machine > Branch delay slots (or RUN > Branch delay slots in the app menu). |
| R85 | **POLISH-RUN**: recheck the Step Over crumb (now from `GoalInfo.call_depth`, R41) on the WbRunStepOver board with a recursive call. |

### 9.10 Orchestrator rulings after wave 10

| # | Ruling |
|---|---|
| R86 | **960 px layout** (POLISH-KIT, accepted; SS §5.3 amended): at 960 × 600 the side docks keep `SIDE_MIN` 380 and the main view gives way (536 px editor). |
| R87 | **Machine segment strip**: the boards win over R67's reading — the strip sits at the bottom of the Machine tab (`margin-top: auto`, RC §7.1 item 5), and the free space is between the path and the strip. FINISH does it. |
| R88 | Accepted: R73 is `wb::window::tool_window_resizing(..., Vec2b, ...)`; R49's ↺ is the new `Icon::UndoRound` (`Icon::Undo` stays ↶ for the Write header). |
| R89 | **FINISH** (wave 10b, one package, runs alone after wave 10 and before SWEEP/DOCS). It may edit any file in `crates/mips-gui` and other owners' tests where an item needs it. Acceptance list: (1) **one warning count**: the listing strip, header hint, Report, status bar and Problems all show the same number; `BuildState::Ok{warnings}` counts what the Report counts (assembler warnings plus lint warnings), and the status bar never shows two counts; add a test over the `assemble_warnings` scenario; (2) the toast Undo disc uses `Icon::UndoRound`; (3) the Breakpoints window resizes vertically only (`tool_window_resizing(Vec2b::new(false, true))`); (4) shortcuts render `Ctrl+⇧+S` with the painted `Icon::Shift` in the app menu and the Shortcuts window (R60; `shortcuts.rs` may change); (5) R87; (6) at 960 × 600 and 24 pt the Run CODE annotation column never overlaps the operands (elide or drop annotations when there is no room) and the logo keeps its gap from the stage tabs; (7) the Report's Messages list shows its last card fully above the CTA footer; (8) prose tooltips and docs comments say "Step over (F10)" / "Step out (F11)" as the labels do (R59); (9) at 1024 px and 24 pt the Assemble listing keeps SOURCE readable (other columns and the Hex ▾ chip give way first). Shots: `shots_finish_*`. |
| R90 | **SWEEP**, besides R53/R62/R68/R83: `app::paint_scanlines` becomes a plain `wb::canvas::scanlines` call (remove `KIT_SCANLINE_LAYER` and the stale doc); remove the Run-stage branches and the "transitional Code view" doc in `text_segment.rs`; `panels/reference/pages.rs` uses `wb::text` roles; remove dead `BRANCH_ID_TIP` / `BRANCH_EX_TIP` and `reference::widgets::copy_button` if unused; drop the redundant `#[cfg(test)] mod shots;` in `theme_audit/windows.rs`. |
| R91 | **DOCS**: the RB spec's ⮫ for "stepping out of" becomes ⮪, as the code uses. |

### 9.11 Orchestrator rulings after FINISH

| # | Ruling |
|---|---|
| R92 | **Warning counts** (FINISH, accepted): every Assemble/Run surface (listing strip and footer, header hint, Report and its badge, status lead and counts, Messages line) shows the Report's count (assembler warnings plus unused labels). Write's Problems also counts the write-only lints (the grouped delay-slot card, `$k0`/`$k1` writes), as WA §2.4 and DockWriteProblems say, so it may show more. The "warnings" look (warn hint, ▲ lead, listing strip, Report ▲ badge) still needs an assembler warning (`assemble_stage::warned`); lints alone show green ● ASSEMBLED with the count. |
| R93 | **Report fold** (accepted): in the unscrolled view a list taller than the room folds after the last whole card with "… and N more messages · Show all", remembered per build. |
| R94 | **DOCS**, besides R84/R91: `mips-core` docs topics (`basics.rs` ~31, `system.rs` ~428-430) and the core tests that quote them say "Step over (F10)" / "Step out (F11)". The RC B17 banner text stays verbatim. |
| R95 | **SWEEP**, besides R90: check `assemble_stage::report_warnings` and the helpers FINISH replaced for dead code. |

### 9.12 Final status (DOCS, wave 11)

**Status.** Waves 0–10, FINISH (wave 10b) and the wave-11 packages SWEEP
(dead-code sweep, in parallel) and DOCS (this section) complete the
overhaul. Every package of §5 was built; §6's included features are in the
app. Tests: 1,185 when the plan started, 2,355 at the FINISH merge
(`47f6676`), 2,355 on the DOCS branch (DOCS adds only `#[ignore]` shot
tests; SWEEP may delete tests together with dead code and reports its own
count). The §0.1 gate and `cargo build --release` pass on the DOCS branch;
the orchestrator re-runs them on the merged tree.

**Documentation.** `DESIGN.md` §9 is rewritten for the shipped workbench
(stage model, module map, crate layout and the dead-code sweep, tokens and
themes, header / status bar / menus / toasts / windows, persistence,
shortcuts, run model, core additions); §1, §4.7 (history ≈ 0.75 KB per step,
R17; debugger edits, call stack, execution counts, dialog replay, division
by zero, preview), §5.6, §6.1, §6.2, §7 and §8 follow the core changes. The
README describes the workbench and has a Screenshots section. The in-app
Reference topics name the workbench (stages, tabs, the app menu, the
Settings pages) instead of the removed toolbar and menu bar; their
`MENU_PATHS` snapshot now lists the app menu and "Settings > page > row"
paths (R84, R94). The RB spec's ⮫ is ⮪ (R91).

**Screenshots** (deviation from the DOCS brief, as the orchestrator
directed): `docs/screenshots/*.png` are rendered from the real `MipsApp`
headlessly through the shots harness (`crates/mips-gui/src/docs_shots.rs`,
`shots_docs_*`: egui_kittest + wgpu, IBM Plex bundled), not captured from a
release-build window with an OS screenshot script, because a real window
reads and autosaves the user's stored settings. They show `factorial.asm`
in Write, Assemble and Run (paused at a breakpoint on the recursive call,
three calls deep) at 1440 × 900 in Light, Dark and Phosphor, plus Run at
1024 × 768. The design renders under `design/screens/` stay the design
reference.

**Release check.** Done by DOCS: the full gate and `cargo build --release`.
The orchestrator then ran the release build in a real window (with the
stored `app.ron` backed up and restored byte for byte afterwards):
- **Old storage:** Welcome over factorial.asm and the one-time "Panel layout
  reset" card and status note.
- **Three stages:** Write, explicit Assemble (F3), Run with six F7 steps
  (story notes, console output, changed registers, history bar).
- **Three themes:** Dark, Light (Run) and Phosphor (Assemble, scanlines).
- **Settings:** the modal blocks the stage tabs underneath.
- **Close:** a clean WM_CLOSE exit.
- **Fresh profile:** hello.asm, Welcome, Dark, no layout notice.

One fix came out of it: on first start the OS placed the 1440×900 window
partly under the taskbar on a 1080 px screen, so `NativeOptions.centered`
is now set (later starts restore the saved position). Not exercised by
hand: drag-resizing dock gaps, Reset layout at 1280, narrowing to 1024 while
a read waits, and closing a popped-out window (R70). Shots and app tests
cover them.

**Contract changes after wave 1** (all additive unless marked; from the
rulings above): `wb::icons::Icon::Star` (R12), `Icon::Shift` (R60),
`Icon::UndoRound` (R88); `MemEdit::with_format` (R34);
`wb::window::ModalSpec.{order, close_button, auto_height}` and
`MODAL_ORDER` (R72); `wb::window::tool_window_resizing(.., Vec2b, ..)`
(R73, R88); INTEGRATION's list in R81 (added `GoalInfo.call_depth`,
`Notifier::hold_timers`, `toasts::LAYER_ORDER`, `persist::Session.draft_at`,
`MipsApp::notify` returning the notice id, `app::run::{STUCK_LABEL,
stuck_diagnostic}`, `app::files::DROP_HINT`, the `scenarios` helpers;
**removed** `status_bar::{show_legacy, StatusBarInfo, transitional_line,
status_chip}`, `StatusKind::{label, color}`, `NoteKind::color`,
`PcInstruction::tooltip`, `toolbar::toolbar`, `dialogs::DIALOG_WIDTH`,
`app::greyed_stages`); `dialogs::help::shortcuts_window` reporting a
Licenses click (R82); `MipsApp::stage_inputs` and `restore_breakpoints`
`pub` (R3); the C21 parameters as CONTRACTS wrote them (R2). SWEEP removes
the unused contract items R83 lists (`Command::ToggleTab`,
`ShellWindow::{Breakpoints, Statistics}`, six `SettingToggle` variants,
`WindowCtx.{commands, anchors}`, `StageInputs.unsaved_edits`,
`HeaderAnchors.{gear, help}`, `HeaderLayout.{parts, fit, tight}`,
`Ttl::Sticky`, the legacy `WelcomeChoice` variants) plus R53, R62, R68, R90
and R95; its report is the record of what it actually removed. Declined:
`StatusLead.tooltip`, moving the LiveChecker, a new `BuildReport::build`
signature (R33); right-click in the Shot API (R52).

**Deviations from the specs and boards** (accepted):

| Area | Deviation | Ruling / package |
|---|---|---|
| Toolchain | Rust 1.97.1, not 1.95 (`rust-version` stays 1.95) | R1 |
| Timing tests | Two wall-clock tests are `#[ignore]` benches | R13, R35 |
| Call stack | With delay slots on, frames change after the delay slot of `jal` / `jr` | R16, CORE-A |
| History | A step costs about 750 B; the Settings hint says about 0.75 KB | R17 |
| Windows | Every window opens inside the workspace, below the header | R25 |
| Toasts | Error card ✕ is `muted`; timer bar only on Undo cards; Success / Warning links use `accent`; restore cards 10 s; cards 426 px at 14 pt | R42, NOTIFY |
| Layers | Toast layer `Order::Middle`; modals `Order::Tooltip`, Settings `Order::Foreground` (WN §4.2 amended) | R43, R72, R78 |
| Restore cards | Held under Welcome with paused timers (the WinWelcome board's undimmed cards are not followed) | R79 |
| Stuck handler | The diagnostic is logged once the run stops | R80 |
| Machine tab | Write-back bracket starts at 30 % of the Regs box; segment strip at the bottom | R54, R87 |
| Failure sub-lines | Report "· nothing was loaded", Listing "· nothing was loaded into memory" | R55 |
| Report | Outcome rule over the edge board; folds after the last whole card ("… and N more messages · Show all") | R56, R93 |
| Devices | ▲ badge only when the program also addresses the display; the Memory layout's bitmap conflict also needs a literal display address | R63, A-REPORT |
| Variables | Counted note only while a filter is typed | R64 |
| Console | Load input… / Copy / Save… / Clear disabled with reasons; D39 trimmed wording | R65 |
| 960 px | Side docks keep 380 px; the main view gives way (SS §5.3 amended) | R86 |
| Warning counts | Assemble / Run surfaces show the Report's count; Write's Problems also counts write-only lints; lints alone keep the green ASSEMBLED look | R89, R92 |
| Status bar | Dialog waits read "DIALOG OPEN" / "ANSWER THE DIALOG TO CONTINUE" (board wording); the silent division row reads "DIV BY ZERO AT 0x…: HI AND LO UNCHANGED" | SHELL-STATUS |
| Messages | Line join is a painted ↵ (no bundled font has ⏎); a selected error row keeps `error_bg`; no badge while the log is empty | B-MESSAGES |
| App menu | Closes on a click outside, not on any click (a greyed row keeps it open) | MENU |
| Pipeline | The footer's right caption is drawn only when it fits (else a tooltip) | R-PIPE-INSP |
| Reference | The chip row also has Topics (as the boards show) | W-HELP |
| Memory | Rows stay 16-byte aligned; the edited row is raised as on the boards | B-MEMORY |
| Shots | Blurred bitmap in shots is kittest's texture filtering; the app uses NEAREST | R69 |
| Phosphor | No CSS text glow (scanlines and vignette are drawn) | D7 |

The decisions of §1 that differ from the specs (D1–D66, e.g. D9's removal
of the Settings quick-toggle menu, Run ▸ Speed and Help ▸ Syscall reference;
D15's layout reset; D18's kept build; D37's generic story texts; D41, D44,
D48's dropped rows and columns) are the plan's and are not repeated here.

**Deferred** (not built):

| Feature | Reason |
|---|---|
| Code folding (WbWriteLarge "8 lines folded") | `egui::TextEdit` shows the buffer verbatim; folding needs a custom editor (D19) |
| Multi-document editing | One `Document`; a multi-document model is a separate project (D17) |
| Phosphor CSS text glow | No cheap text shadow in egui (D7) |
| Story-specific board texts (`— base case next`, parameter names) | Not derivable from the program; generic templates are used (D37) |

The fifth deferral of §6, the IBM Plex TTFs, was resolved: the fonts are
bundled (R23).

**Follow-ups found by DOCS** (outside its files, not changed):
`mips-core/src/docs/exceptions.rs` advice still says "the Coprocessor 0
tab" and "the machine code column of the Text Segment", and
`docs/directives.rs` says "the Labels & Variables panel" (the topics now
say CP0 tab, Listing, tab); the Settings ▸ Assembler row is still labelled
"Show the Text Segment" and the Labels & Variables context menu "Show in
Text Segment" (the tab is titled Listing).

---

## 10. Review resolution (PLAN-critique.md → revision 2)

| # | Finding | Resolution |
|---|---|---|
| 1 | `dead_code` from early contracts | Library + thin binary, every module `pub mod` (§0 rule 10, D64, SCAFFOLD M1); dead-code sweep §0.2 (INTEGRATION, SWEEP). |
| 2 | F0 too large | Split into SCAFFOLD (0), CONTRACTS (1), TOKENS / KIT / CORE-A / CORE-B / HOOKS / WORKBENCH-BASE (2), SHELL (3). |
| 3 | Private modules block consumers | Every module public; `DiagMark` pub and `hover::card` takes `(Severity, &str)`; SCAFFOLD creates every module file (§3.0); `contracts_are_reachable`. |
| 4 | No `Workbench::show` | C6 `show` + `set_input_waiting`; the drawer is internal; the shell makes one call. |
| 5 | `fill_tab_bar` | `false`, `minimum_width = None` (errata §1.1). |
| 6 | `accessory_hidden` contract | Per-tab Chrome protocol (C8). |
| 7 | Normalisation undoes ToggleTab | `StageLayout.hidden_tabs` (C6). |
| 8 | No future-drop hooks | C21 `on_timeline_reset` / `on_state_edited`, placed by CONTRACTS. |
| 9 | Tests against parallel stubs | `StageInputs` precomputed values (C13); CORE-A / CORE-B in wave 2 before RUN-MODEL. |
| 10 | Shared harnesses edited in parallel | `panels/testing/` consolidated by SCAFFOLD and frozen (§0 rule 11, C19). |
| 11 | B-STACK lacks memory files | B-STACK owns `memory.rs` and `memory/table.rs` in wave 5. |
| 12 | `snapshot_gen` per frame | D65, C11; test `snapshot_gen_is_stable_while_paused`. |
| 13 | INTEGRATION ∥ POLISH | INTEGRATION (9), POLISH (10), SWEEP + DOCS (11). |
| 14 | POLISH too large, late audit | Audit helper in wave 2 (TOKENS), mandatory from wave 3 (§0 rule 12); POLISH split in four; `MIN_CONTRAST` = 2.2 (D63). |
| 15 | Editor shortcuts outside Write | `EDITOR_KEYS` (C9, D62), SHELL, test `editor_shortcuts_work_from_every_stage`. |
| 16 | Feasible deferrals | D18, D25, D28, D31 (opt-in) and D53 are built (§6). |
| 17 | Disabled breakpoints not persisted end to end | C21 session hooks; BREAKPOINTS test `disabled_breakpoints_survive_restart`. |
| 18 | F9 in Run has no owner | C21 `cursor_loc` (RUN-MODEL), toggles only in `app/breakpoints.rs`, `select_loc` (C18). |
| 19 | Missing window data | `WindowCtx.{file_label, example, anchors}`, `PromptCtx`, `HeaderAnchors` (C13, C15). |
| 20 | Wider `modal_open` | D61 rule; `Harness::new()` closes Welcome. |
| 21 | `IncludeBodyCtx` gaps | `highlights`, `current`, `scroll: &mut IncludeScroll` (C20). |
| 22 | Menu test vs design | Stage keys excluded from `every_shell_shortcut_is_in_the_menu` (MENU). |
| 23 | Font marker | `installed` reads live definitions; install before the first pass; `rerun-if-changed` (C3). |
| 24 | Text 12 % larger than fixed widths | `wb::metrics::text_w` (C5, §0 rule 7). |
| 25 | Ruler vs scrollbar visibility | Note in W-EDITOR. |
| 26 | Variable-height Messages rows | Manual virtualisation in B-MESSAGES. |
| 27 | Flaky / unenforced performance guards | `#[ignore]` benches; core benchmark against a baseline in the gate (§0.1, §7). |
| 28 | `u32` counts overflow | `Vec<u64>` (CORE-A). |
| 29 | CLI output changes | `MachineEvent::DivByZero` (D49); CLI ignores it; GUI uses `last_div_by_zero()`. |
| 30 | Breakpoint focus yanks Write | D66; C21 `after_stop` (SHELL). |
| 31 | Phosphor breaks downgrades | D60 (`phosphor: bool`). |
| 32 | DockArea id | `("wb-dock", stage, compact)`. |
| 33 | `StageLayout` serde default | Field-level defaults only (C6). |
| 34 | Moved methods private | `pub(in crate::app)` (SCAFFOLD M2). |
| 35 | Unmapped ids | RBC-15 → WORKBENCH-BASE; WA-25 → WA-MODEL; Inspector top strip → R-PIPE-INSP; drop hint → SHELL. |
| 36 | Glyphs in running text | `wb::text::label_with_glyphs`, `icons::glyph_icon` (C5). |
| 37 | Two "code view" modules | `panels/editor/code_area.rs`. |
| 38 | `run_controls()` changed in parallel | Output frozen after HOOKS (wave 2); SHELL-HEADER builds `RunControls` by hand. |
| 39 | Bitmap / Keyboard drawn twice | Host-salted ids, one texture upload per frame (R-DEVICES). |
