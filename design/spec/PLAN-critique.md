# PLAN.md critique

I checked the plan against the five specs, the repo at `89a0a50`, and the egui 0.36.2 / egui_dock 0.21.1 sources in the cargo registry. The explicit `Owns` lists are disjoint within every wave; I checked this with a script. The problems are in hidden dependencies, in contract gaps, and in assumptions about egui and the toolchain.

Severity: **blocker** means a gate or merge will fail as written. **major** means a feature, test or contract gets lost or broken, or a package cannot finish inside its files. **minor** means a fix in the brief or the contract is enough.

---

## Blockers

1. **blocker: The clippy gate fails at F0 with `dead_code` warnings.**
   `mips-gui` is a binary-only crate: `main.rs` declares every module and there is no `lib.rs`. In a binary crate, `pub` items that are never used still raise `dead_code`. F0 publishes hundreds of contract items that nothing uses until later waves:
   - Action variants and Nav fields
   - RunView, Phase and Stop members
   - the BuildReport, LiveState and Document fields
   - the wb kit functions and the Notifier methods
   - the stub modules

   The repo has no `allow(dead_code)` today. `cargo clippy --all-targets -D warnings` (§0.1) therefore fails on F0 and on every wave until the consumers land. INTEGRATION's acceptance also says "no #[allow(dead_code)] added".
   **Fix (pick one):**
   - Turn mips-gui into a library plus a thin binary. `lib.rs` holds `pub mod …` and `main.rs` calls `mips_gui::run()`. Exported `pub` items no longer warn. This is the cleanest option.
   - Or have F0 put `#![allow(dead_code)]` at the top of each contract and stub module. Keep a list of those modules in the plan, and add removing them to the wave-7 acceptance.

   Do not use `#[expect(dead_code)]`: once a later wave uses the item, the `unfulfilled_lint_expectations` warning fails `-D warnings` in that wave instead.

2. **blocker: F0 is far too large for one agent.**
   F0 alone has to do all of this:
   - split app.rs (3,123 lines) into 7 files and its tests into 8
   - split dialogs.rs and move the log types
   - build 3 complete palettes, appearance, fonts with build.rs, and clock
   - build the complete wb kit: 16 modules, 45 vector icons, 11 button kinds, modal and tool-window chrome, menus, tables, inputs and the focus ring
   - write every contract type and 13 new panel stubs, and add hooks to about 20 existing panels
   - write the run_state types and run_controls (complete, with tests)
   - write the BreakpointBook and the WindowCtx rewiring of every window
   - add the mips-core stubs plus WA-02
   - build the full Workbench: per-stage docks, normalisation, aliases, toggles, pop-out and the viewer
   - write persistence with migration and 7 tests
   - build the transitional header, status bar and menus, the full SS §5.7 routing and the auto-switch rules
   - update the tests and do a smoke run

   That is likely 15–25k changed lines in sequence. Milestone commits do not fix context exhaustion.
   **Fix:** split wave 0 into sub-waves, each with its own gate:
   - **0a SCAFFOLD (mechanical, no behaviour change):** the app/, dialogs/ and log splits; move Panels and the Viewer. Create every new file of §3 as a compiling empty stub and add all `mod` lines to `main.rs`, `panels/mod.rs` and the parent modules.
   - **0b, four parallel file-disjoint packages:**
     - TOKENS: theme.rs, appearance.rs, fonts.rs, build.rs, clock.rs and Cargo.toml.
     - KIT: `wb/*`.
     - CORE-STUBS: the mips-core files.
     - TYPES: commands.rs, the `panels/mod.rs` contracts, the run_state/run_controls/build_report/document fields, the notify types, dialogs/mod.rs WindowCtx, and the panel hook defaults.
   - **0c WORKBENCH-BASE:** `workbench/*`, docking.rs and persist.rs.
   - **0d SHELL:** app/mod.rs, header, status bar, menus, routing, shortcuts, and the deliberate test updates.

3. **blocker: Private modules block cross-package consumers inside their own wave.**
   Today these modules are private:
   - in `editor.rs`: `mod help; mod highlight; mod ops;` (lines 14–17)
   - in `inspector.rs`: `mod analysis;` (line 12)
   - in `symbols.rs`: `mod vars;` (line 13)

   Each case below needs a file that another package owns in the same wave, or that no package owns in that wave:
   - **Wave 2:** W-DOCK (Outline) needs `editor::highlight::{DocNames, collect_names}`, and A-LISTING (failure view carets) needs `editor::ops::diagnostic_span`. W-EDITOR owns `editor.rs` in that wave.
   - **Wave 3:** INCLUDE and R-CODE need `editor::highlight`. Nobody owns `editor.rs` in wave 3.
   - **Wave 4:** A-LABELS-ENC needs `editor::help::instantiate_operation`, but W-CHROME owns `editor.rs` in wave 4. R-MACHINE needs `inspector::analysis`, and nobody owns `inspector.rs` in wave 4.
   - **Wave 5:** B-VARS needs `symbols::vars`, and nobody owns `symbols.rs` in wave 5. SETTINGS needs `editor::highlight` for its editor preview.
   - **R-MACHINE and R-PIPE-INSP** need `code_view::{story, hints}`. Their visibility is decided by F0 in `code_view.rs`, and the plan does not specify it.
   - **W-HELP:** `hover::card(…, diags: &[&DiagMark], …)`. `DiagMark` is a private struct in `editor.rs:111`, so a `pub` function that takes it raises the `private_interfaces` warning, which fails `-D warnings`. W-HELP may not edit `editor.rs`.

   **Fix:** F0 declares these modules `pub(crate)`:
   - `editor::{help, highlight, ops, edits, hover}`
   - `inspector::analysis`
   - `symbols::{vars, view}`
   - `code_view::{story, hints, lines}`
   - `registers::{popover, values, model}`

   Also:
   - make `DiagMark` `pub(crate)`, or change the card's parameter to `&[(Severity, &str)]`
   - require B-MEMORY to declare `memory::{table, edit}` as `pub(crate)`
   - add an F0 compile-only test, `contracts_are_reachable`, that `use`s every path in the C20 table

## Major

4. **major: C6 has no `Workbench::show`, so WORKBENCH cannot build what it owns.**
   SS §14 lists `Workbench::{prepare, show, after_frame, overlays, …}`. The plan's C6 dropped `show` and `overlays`. The DockArea call, its flags and style, the leaf frames, the accessory slot, the compact drawer Area, the More ▾ overlay and the merged-dock footnote caption are therefore all drawn by `app/mod.rs`. INTEGRATION owns that file, and WORKBENCH (wave 5) may not edit it. `drawer.rs` also has no signature.
   **Fix:** add to C6:
   ```rust
   pub fn show(&mut self, ui: &mut Ui, panels: &mut Panels, cx: &mut PanelCtx);
   pub fn set_input_waiting(&mut self, waiting: bool);
   ```
   `show` draws the DockArea, the leaf frames, the accessories, the drawer, More ▾ and the caption. `set_input_waiting` lets the drawer open by itself when a read waits. `app/mod.rs` makes exactly one call.

5. **major: egui_dock's `fill_tab_bar` leaves no room for the tab-bar accessory slot.**
   F0 copies SS §4.3, which sets `tab_bar.fill_tab_bar = true`. In egui_dock 0.21.1 this makes each tab `available_width / tabs.len()` wide (`leaf.rs:291` and `:1107`), so the tabs fill the whole bar. "Last tab right edge … bar right − 8" is then always below 60 px, so every accessory is hidden. The boards (for example DockConsole) show tabs sized to their text, with the actions on the right.
   **Fix:** set `fill_tab_bar = false` and `minimum_width = None`, and correct SS §4.3.

6. **major: The `Chrome.accessory_hidden` contract is broken.**
   It is one bool for all leaves. The slot is placed after the DockArea, and the shell then "resets Chrome for the next frame", so a panel never sees the value set for it. Two leaves would also overwrite each other.
   **Fix:** egui_dock calls `on_tab_button` while drawing the tab bar, before the body (`leaf.rs:587` before `:1399`). So:
   - the Viewer computes the free width of each leaf in `on_tab_button`
   - it sets `cx.chrome.accessory_hidden` and `bottom_inset` just before each `Panels::tab_ui` call
   - it draws the accessory from `TabViewer::ui`; the leaf clip rect covers the tab bar
   - it resets the values after each tab

7. **major: Normalisation undoes `ToggleTab` and the closing of single tabs.**
   `StageLayout` has only `hidden_groups`. Normalisation rule 5 re-adds every missing non-optional tab each frame, so `Command::ToggleTab(Tab::Pipeline)` is undone on the next frame. The existing `view_commands_change_the_dock` test asserts that the tab stays closed. Unticking a tab in Go to panel has the same problem.
   **Fix:** add `hidden_tabs: Vec<Tab>` with `#[serde(default)]` to `StageLayout` in C6. Normalisation skips those tabs, and Focus and Reset layout clear the list.

8. **major: RUN-MODEL has no hooks to drop the recorded future.**
   RUN-MODEL must drop the future on these events, but owns none of the files that handle them:

   | Event | Where it is handled | Owner in wave 1 |
   |---|---|---|
   | assemble, load (`after_load`/`replace_document`) | `app/assemble.rs`, `app/files.rs` | WA-MODEL |
   | settings changes that reassemble | `apply_settings_changes` in `app/mod.rs` | nobody |

   F0's M7 places no such hook, yet the RUN-MODEL brief says "hooks were placed by F0".
   **Fix:** F0 adds a stub `fn on_timeline_reset(&mut self)` in `app/run.rs` and calls it from `assemble()`, the load paths, `reset()` and the reassemble branch of `apply_settings_changes`. Alternatively, RUN-MODEL detects these events in `update_run_view` from a (program `Arc` pointer, reset counter) pair. State which one.

9. **major: Wave-1 packages test against stubs that a parallel package replaces.**
   - (a) SHELL-HEADER's table tests for `write_stage::status`/`header` and `assemble_stage::*` read four Document methods. These are F0 stubs until WA-MODEL implements them in parallel:
     - `unsaved_edits` ("{n} unsaved edits")
     - `stale_hunks` ("({k} edits)")
     - `dirty_since` ("CHANGED SINCE {hh:mm}")
     - `problems`

     Tests written against the stubs break when the waves merge.
   - (b) RUN-MODEL's `divraw` classify test and its "log the silent div-by-zero as a Warning" step need CORE-A's event and `last_div_by_zero()`. These are also built in parallel; the F0 stub returns `None`.

   **Fix:**
   - (a) Make `StageInputs` carry precomputed values (`unsaved_edits: Option<u64>`, `dirty_since`, `stale_edits`, `problem_counts`) that the shell fills in, so the SHELL-HEADER tests build them directly.
   - (b) Run CORE-A and CORE-B as wave 0.5, since they depend on nothing in the GUI. Alternatively, move the `divraw` test to wave 2.

10. **major: Packages change shared test harnesses that a parallel package's tests use.**
    - `memory.rs` tests use `registers::test_support::{Harness, press, type_text}`. B-REGS owns that file and B-MEMORY runs in parallel (wave 2).
    - `messages.rs` tests use `editor::test_harness`. W-CHROME owns that file and B-MESSAGES runs in parallel (wave 4).
    - `panels/testing.rs` has no owner after F0, so nobody may add helpers to it.

    **Fix:**
    - F0 moves all shared harness code into `panels/testing.rs`: `Harness`, `press`, `type_text`, `click`, `key`, `text`, `loaded_machine` and `sample_program`.
    - It freezes that file as part of C19. The per-panel `test_support` files become re-exports.
    - The briefs say: never change a shared harness API, and put new helpers in local test modules.

11. **major: B-STACK cannot build the Binary layout from its own files.**
    The Binary layout (RBC-09) needs changes in two files that nobody owns in wave 3:
    - `memory.rs`: format and paging, `jump_to`, the ◀ page ▶ note and the Binary footer of RB §6.5
    - `memory/table.rs`: `virtual_table` assumes uniform rows, one address step per row, and gap rows break that

    B-MEMORY extracted `table.rs` in wave 2.
    **Fix:** add `panels/memory.rs` and `panels/memory/table.rs` to B-STACK's `ownsFiles`. No other wave-3 package touches them.

12. **major: `snapshot_gen` changes every frame while paused, which defeats every cache keyed on it.**
    C11 and RC §2.1 bump `snapshot_gen` every frame unless the program runs live. While paused, every repaint (each mouse move) therefore rebuilds:
    - the code-view galleys
    - `HintEngine`'s 50,000-entry history scan
    - the Stack row model for 31k frames
    - the Machine preview and every `LiveSnapshot`

    **Fix:** change `snapshot_gen` only when observable state changes: `stats.instructions`, history length, `mem.generation()`, debugger edits, load or reset, or breakpoints. While live, change it at most at `SNAPSHOT_HZ`.

13. **major: INTEGRATION and POLISH cannot run in parallel in wave 7.**
    - INTEGRATION may change contracts, but POLISH owns all of `panels/`. That includes `panels/mod.rs`, where `Action`, `Nav`, `PanelCtx` and `Tab` live. POLISH also owns `wb/`, `workbench/` and `menus.rs`.
    - INTEGRATION therefore cannot add an `Action` variant or a `Nav` field, and any contract change breaks POLISH-owned files at merge.
    - POLISH also deletes "legacy palette aliases once nothing references them", while INTEGRATION's `header.rs`, `status_bar.rs` and `app/*` may still use them.

    **Fix:** sequence them: INTEGRATION in wave 7, POLISH in wave 8, DOCS in wave 9. Alternatively, give `panels/mod.rs` and `commands.rs` to INTEGRATION and forbid removing the aliases inside wave 7.

14. **major: POLISH is too large, and the contrast audit comes too late.**
    POLISH has to:
    - run a real-background contrast audit with the DS rules on every panel and window in three themes
    - do a glyph sweep
    - check narrow layouts at 4 widths and at 24 pt
    - make about 60 files consistent, and fix everything it finds

    Today's `theme_audit` compares text only against `panel_fill`, `extreme_bg_color` and `window_fill`. It does not look at the real fill under each text run. Because the audit is first enforced in wave 7, the violations from waves 2–6 all reach one agent.
    **Fix:**
    - F0 ships `panels::testing::audit(ctx, &FullOutput) -> Vec<Problem>`. It walks the shape stack to find the fill under each text run, checks the contrast, and applies the faint/muted and field rules.
    - From wave 2 on, every package calls it in its "three themes" test.
    - Split POLISH by directory: POLISH-KIT (theme, wb, workbench, theme_audit), POLISH-WRITE/ASSEMBLE, POLISH-RUN, POLISH-WINDOWS.
    - Write the `MIN_CONTRAST` threshold into the brief: 2.2 (today's value, per SS §12) or 4.5.

15. **major: Editor shortcuts stop working outside the Write stage.**
    `EditorPanel::ui` consumes Ctrl+F/H/G itself (`editor.rs:393–395`) and handles F1 and Ctrl+/ when focused. After the overhaul the editor is drawn only in Write, so in Assemble and Run these keys do nothing. SS §10 says they "switch to Write if needed", but no package implements that; INTEGRATION covers only Cut, Copy and Paste from the menu. This breaks rule §0.4.
    **Fix:**
    - F0 adds `ShellKey::{Find, Replace, GotoLine, ToggleComment}`. When the stage is not Write, the shell handles them: switch to Write, then send an `EditorRequest`.
    - Add the test `editor_shortcuts_work_from_every_stage`.

16. **major: Several deferrals go against the brief.**
    The brief says "(proposed) features are in scope unless clearly infeasible". These are all feasible:
    - D25: Messages popover in Write (`WbWrite.dc.html:128`, marked PROPOSED). It is a plain popover.
    - D28: "deepest recursion seen". CORE-A already maintains the call stack, so it only needs a max-depth high-water mark.
    - D53: tables in Reference topics. Needs a markdown table rule in mips-core docs and a renderer.
    - D31: key queue cap. Can be opt-in through a setting.
    - D18: "last good build untouched".

    **Fix:** add them to packages:
    - `max_call_depth` in CORE-A
    - the docs-format change in wave-1 core, plus the renderer in REFWIN
    - the popover in W-CHROME
    - the opt-in cap in CORE-A plus R-DEVICES

    Or get explicit sign-off from the user for each deferral and record it in §6.

17. **major: Disabled breakpoints are never persisted end to end.**
    `Session.disabled_breakpoints` would be captured in `eframe::App::save` (`app/mod.rs`; see `app.rs:2009–2023`) and restored in `restore_session` (`app/files.rs`). BREAKPOINTS owns neither file in wave 6, and INTEGRATION's brief does not mention them. Only the serde round trip gets tested.
    **Fix:** F0 routes session capture and restore through `app/breakpoints.rs`:
    ```rust
    fn breakpoints_into_session(&mut self, s: &mut Session);
    fn breakpoints_from_session(&mut self, s: &Session);
    ```
    Then BREAKPOINTS adds the app test `disabled_breakpoints_survive_restart`.

18. **major: F9 in the Run stage has no owner.**
    R-CODE's acceptance says "`selected_loc()` feeds F9 and Run to cursor in the Run stage", but R-CODE owns no app file. RUN-MODEL changes only `run_to_cursor`. F0's M1 lists `toggle_breakpoint*` both under `app/run.rs` (the RC RUN-00 list) and under `app/breakpoints.rs`.
    **Fix:**
    - Put `toggle_breakpoint_here` in exactly one file.
    - Assign "F9 uses `code_view.selected_loc()` in Run" to RUN-MODEL, with a test.
    - Remove that clause from R-CODE's acceptance.

19. **major: `WindowCtx` and the header contract are missing data that windows need.**
    - The document's display name: an example's name lives in `shell.example_name` (`app.rs:335`), not in `Document`. Statistics ("since {file}…"), Breakpoints (main FILE : LINE), Welcome ("Start with {file}", texts adapted to the example) and the unsaved prompt all need it.
    - `PromptCtx` has no fields defined.
    - The Breakpoints window must anchor under the header "Breakpoints N" button, but `HeaderResponse` returns only the logo.

    **Fix:**
    - Add to `WindowCtx`: `file_label: &str`, `example: Option<&str>`, and `anchors: HeaderAnchors { breakpoints, gear, help: Option<Rect> }`. `HeaderResponse` returns those rects.
    - Define `PromptCtx { file_label, untitled, edits: Option<u64>, saved_at: Option<SystemTime>, now }` in C15.

20. **major: A wider `modal_open()` changes shortcut behaviour and breaks app tests.**
    Today `modal_open()` covers only the unsaved prompt and dialog syscalls (`app.rs:1628`). C15 extends it to Welcome, Settings, Shortcuts, About and Reference:
    - Welcome opens at startup by default, so F-keys are swallowed until it is closed.
    - Many app tests use `Harness::new()` with Welcome open: `view_commands_change_the_dock`, `settings_commands`, `idle_execution_commands_explain_themselves`, `every_window_renders` and others.
    - The Reference window becomes modal, so stepping while it is open no longer works.

    **Fix:**
    - `Harness::new()` closes Welcome; tests that need it use an explicit `with_welcome()`.
    - Decide per window whether the run keys stay live; for example, Reference with a soft scrim keeps them.
    - Write the rule into C15.

## Minor

21. **minor: `IncludeBodyCtx` (frozen after wave 3) lacks what W-CHROME needs.**
    It has no find highlights, no current match, and no caret or scroll state. W-CHROME needs these in wave 4 for "the find bar works read-only there" and "switching back restores caret and scroll".
    **Fix:** add `highlights: &[(u32, Range<usize>)]`, `current: Option<(u32, Range<usize>)>` and `scroll: &mut IncludeScroll` to the INCLUDE brief now.

22. **minor: The menu test contradicts the design.**
    `SHELL` grows to 16 entries with Ctrl+1/2/3, but the app-menu design has no stage rows. MENU's acceptance ("every SHELL shortcut appears exactly once" and `every_shell_shortcut_is_in_the_menu`) can then never pass.
    **Fix:** exclude `ShellKey::Stage*` from the test, or add Write/Assemble/Run rows under VIEW.

23. **minor: The font marker can say "installed" before the fonts are active.**
    `fonts::installed()` checks a marker that `install` sets at once. But `Context::set_fonts` takes effect only at the next pass (`egui context.rs:2104`). Laying out a `FontFamily::Name` in the same pass panics (`epaint fonts.rs:1025`, "is not bound to any fonts").
    **Fix:**
    - `installed()` checks the live font definitions for the named family.
    - Forbid calling `install` mid-pass.
    - The plan's M2 lacks `cargo::rerun-if-changed=assets/fonts` (SS §2.1 has it); add it.
    - Note that the fallback copies of Ubuntu-Light make weights 500, 600 and 700 look identical. Without Plex, bold syntax and headers lose their weight.

24. **minor: Text is 12% larger than the boards while fixed widths stay at board px.**
    At the default 14 pt, the type roles scale mock px by ×1.12 (14/12.5). But the chrome scale stays 1 and most fixed column widths stay at mock px. Examples: the listing's 92 px ADDRESS, Memory's 76 px address, Variables' 100/88/68. Only R-CODE scales its columns. This risks clipping and undermines "matches board within a few px".
    **Fix:** add one helper in C5, `wb::metrics::text_w(px, mono)`. It returns px × `font_size/12.5` (sans) or × `code_font_size/13` (mono). All widths that hold text use it.

25. **minor: The overview ruler cannot hide only the vertical bar.**
    In egui 0.36, `ScrollArea::scroll_bar_visibility` applies to both axes. "Ruler replaces the vertical bar, horizontal bar unchanged" therefore needs AlwaysHidden plus a custom horizontal bar, or `scroll_bar_rect`.
    **Fix:** say so in the W-EDITOR brief.

26. **minor: Messages "selected row wraps, variable height" conflicts with `show_rows`.**
    The list uses `show_rows` today (`messages.rs:379`), which needs uniform rows.
    **Fix:** specify manual virtualisation with prefix offsets, or `egui_extras` heterogeneous rows.

27. **minor: Performance guards are flaky or not enforced.**
    - The 31k-frame Stack build in under 5 ms and `text_diff` on 50k lines in under 20 ms are wall-clock asserts in the debug test profile.
    - The "5 M instr/s" benchmark is `#[ignore]` and only prints (`machine/tests.rs:1961–1981`). The gate never runs it.

    **Fix:**
    - Make the timing checks ignored benches, or use generous relative thresholds.
    - Add `cargo test --release -p mips-core -- --ignored benchmark` to CORE-A's gate and compare against a baseline recorded before the change (for example, at most 10% slower).

28. **minor: Execution counts can overflow.**
    `Vec<u32>` counts overflow after 4.29 billion runs of one instruction: about 14 minutes of a tight loop at 5 M/s. The API already returns `u64`.
    **Fix:** store `u64`, or use `saturating_add`.

29. **minor: RUNCORE-06 changes the CLI's output.**
    It pushes `MachineEvent::Info` for every division by zero, and mips-cli prints every Info note (`run.rs:485`). The GUI would also have to recognise the event by matching the text "div by zero at".
    **Fix:**
    - Use `machine.last_div_by_zero()` in the GUI instead of matching text.
    - Decide whether the CLI should print the note. If not, add `mips-cli/src/run.rs` to CORE-A's files.

30. **minor: RUN-MODEL's breakpoint-stop focus yanks the user out of Write.**
    "Focus `Tab::Code` after a breakpoint stop" goes through `Workbench::focus`, which switches the stage. That contradicts SS §5.7 (in Write, show a toast instead).
    **Fix:** focus Code only when `stage == Run`, and leave the other stages to INTEGRATION.

31. **minor: A downgrade loses all settings after choosing Phosphor.**
    With `theme: Phosphor` saved, an older build fails to decode the whole `Settings` and resets everything, while D15 takes care to keep `mips.dock` for downgrades.
    **Fix:** accept and document this, or store Phosphor as an extra `theme_variant` field with `#[serde(default)]`.

32. **minor: The DockArea id does not separate the Run and compact Run trees.**
    The id is `("wb-dock", stage)`, but Run swaps between the `run` and `run_compact` trees. egui_dock state keyed by that id can then refer to nodes of the other tree.
    **Fix:** include the compact flag in the id.

33. **minor: `StageLayout` cannot derive its serde default.**
    `#[serde(default)]` on the struct needs `Default`, and `DockState<Tab>` has no stage-independent default.
    **Fix:** state the behaviour: an empty DockState repaired by normalisation, or a custom deserialiser that knows the stage.

34. **minor: Methods moved into `app/*` child modules become private to those modules.**
    After the M1 split, `app/mod.rs`, the sibling modules and `app::tests::*` cannot call them.
    **Fix:** M1 marks them `pub(in crate::app)`, so tests moved verbatim still compile.

35. **minor: Some change ids and features are mapped wrongly or not at all.**
    - RBC-15 (tab status and trailing slot) lives in `workbench/viewer.rs` (F0 and WORKBENCH), not in INTEGRATION.
    - WA-25 (encoding fields set on open and restore) is not listed, though the WA-MODEL `app/files.rs` bullet covers it.
    - The Inspector's top strip (RC §7.5: every tab except Devices shows it) is missing from R-PIPE-INSP's Inspector bullet.
    - The drop-hint restyle (SS §13) has no owner.

    **Fix:** map each of these explicitly.

36. **minor: There is no helper for glyphs inside running text.**
    The specs put glyphs mid-string: "Run ▸ (F5)", "skip ▸", "⋯ 16,380 words…", "✔ program finished", "⚠ …". The rule is "paint, never type", but C5 has only `icon_label` (an icon followed by text). About 30 packages would each reinvent this.
    **Fix:** add `wb::text::label_with_glyphs(ui, role, text, color)`. It lays out the text with placeholders and paints the known glyphs with `wb::icons`.

37. **minor: Two different modules are both called "code view".**
    `panels/editor/code_view.rs` (W-EDITOR, W-CHROME) and `panels/code_view.rs` (R-CODE) invite confusion in briefs and reports.
    **Fix:** rename the editor's file to `editor/code_area.rs`.

38. **minor: A parallel package may change behaviour that SHELL-HEADER's tests depend on.**
    RUN-MODEL owns `run_controls.rs` in wave 1, while SHELL-HEADER's `continue_is_always_last` and fit tests depend on its output.
    **Fix:** RUN-MODEL must not change the output of `run_controls()`, or SHELL-HEADER's tests use hand-built `RunControls` values.

39. **minor: The same Bitmap or Keyboard panel can be drawn twice in one frame.**
    If Devices and an optional Bitmap or Keyboard tab end up in different leaves or windows, both draw the same `BitmapPanel` or `KeyboardPanel`. That gives duplicate egui ids and a double texture update.
    **Fix:** use a distinct `id_salt` per host. Alternatively, have normalisation keep the optional tabs in Devices' leaf.
