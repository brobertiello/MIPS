# Write & Assemble stages: implementation spec

Area: **write-assemble**. Covers stage 1 (Write) and stage 2 (Assemble) of the LAB workbench: the editor pane, the Write side dock (Reference, Outline, Problems, Examples), the Assemble listing pane (with its failure view), the Assemble side dock (Report, Labels & Variables, Memory layout, Encoding), the assemble flow, include handling and the Reference browser content.

Design sources (canvas pages `wb`, `states`, `more`, `windows`):

| Board | Component and props | What it shows |
|---|---|---|
| WbWrite | `WbWrite state=editing` | editor with find bar, error popover, Reference dock |
| WbWriteEmpty | `state=empty` | File ▸ New: blank document, start chooser |
| WbWriteUnsaved | `state=unsaved` | unsaved-changes prompt over the editor |
| WbWriteLarge | `state=large` | 1,856 lines, 1,283 problems, regex error, overview ruler |
| WbWriteHover | `state=hover` | hover card on `lw` |
| WbWriteNavigate | `state=navigate` | go-to-line bar, F1-on-label notice, gutter tooltip, Outline dock |
| WbWriteEncoding | `state=encoding` | UTF-16 conversion notice, Messages popover |
| DockWrite (+Outline/Problems/Examples) | `DockWrite tab=… state=normal/empty/edge` | Write dock tabs |
| EdgeWriteReference/Outline/Problems | `state=edge` | no results, directive and register cards, 298 labels, 1,283 grouped problems |
| WbAssemble | `WbAssemble state=ok` | listing and Report |
| WbAssembleFailed / Stale / IncludeMissing / Warnings | `state=failed/stale/includemissing/warnings` | the other assemble outcomes |
| DockAssemble (+Labels/Layout/Encoding/Warnings) | `DockAssemble tab=… state=…` | Assemble dock tabs |
| EdgeAssembleReport/Labels/Layout/Encoding, FailedAssembleLabels | `state=edge/failed` | large program, long names, data word, failed attempt |
| WinInclude, WinReference, WinContextMenus, WinSettingsAssembler, WinSettingsEditor, WinToasts | `WbWindow`/`WbWindow2 kind=…` | windows that touch this area (chrome belongs to the windows area) |

Rendered references: `scratchpad/planshots/write-assemble/*.png`.

## 0. Conventions

* **px = egui points** (1:1 at 100 % scale). All sizes come from the 1440×900 boards.
* **Status legend** used on every item:
  * **EXISTS**: the feature is implemented today. File references are given. It keeps its behaviour.
  * **RESTYLE**: same structure, new tokens and fonts.
  * **RELAYOUT**: same feature, moved or restructured.
  * **NEW**: not in the app today. In scope unless the open questions (§12) say otherwise.
  * **CORE**: needs a change in `mips-core`.
* **Colours are token names** (§1.1). A hex value without a token is given only when the design uses a one-off value, and the derived token is defined there.
* **"PROPOSED" tags in the mockups are design annotations.** They mark features that are new in this overhaul and are **never rendered** in the app. The same applies to grey annotation text such as "(proposed check — the assembler has no such warning yet)". Drop that text and implement the feature.
* **App wording.** Where a mockup quotes the app's real messages (assembler diagnostics, `files.rs` open warnings, `reports.rs` log lines, editor notices), those strings stay exactly as they are in code. Mockup paraphrases of assembler errors (e.g. "Unknown label “fac” — did you mean “fact”?") are illustrations. The UI shows the assembler's message verbatim, e.g. `label 'fac' is not defined - did you mean 'fact'?`. Strings marked **verbatim** below are new UI copy and must be used exactly.
* Numbers ≥ 1,000 shown to the user use thousands separators (`run_loop::group_thousands`), including editor line numbers (NEW).

## 1. Foundations consumed (shared contracts, owned by the foundation/theme/shell areas)

### 1.1 Colour tokens used by this area

Light / Dark / Phosphor values from `DesignSystem.dc.html`. Token names are the contract names this spec uses (snake_case Palette v2 fields).

| token | Light | Dark | Phosphor | used for |
|---|---|---|---|---|
| canvas | #F3F6FA + 24 px grid #DCE5F0 | #1E1F22 + grid #25272B | #050805 scanlines | window background behind panes |
| panel | #FFFFFF | #2B2D31 | #070B07 | pane and dock fill, cards |
| raised | #EEF2F8 | #35373C | #0E1A0E | find/goto bars, inactive file tabs, code chips, bar tracks |
| field | #E8EEF8 | #383A40 | #13240F | used-segment fill, opcode field box, active toggle |
| input_bg | #FFFFFF | #1E1F22 | #050805 | text inputs |
| ink | #10233F | #F2F3F5 | #7CFC9A | primary text |
| body | #2C3E58 | #DBDEE1 | #6EE88B | paragraphs, card text, fix lines |
| muted | #4A5B74 | #B5BAC1 | #5ED27E | captions, inactive tabs, notes |
| faint | #5F7088 | #949BA4 | #3FA35A | line numbers, comments, bit ranges (**panel/canvas only**) |
| disabled | #9AABC2 | #6D6F78 | #2E6B3D | disabled controls, "—" stats, expansion source text |
| accent | #1F5FD1 | #E8915A | #C8FFD4 | active stage, links, focus border, mix bars, basic column |
| on_accent | #FFFFFF | #1E1F22 | #050805 | text on accent fills |
| label | #C2410C | #F0B232 | #E6FFEC | code labels, eyebrow headings, dirty dot |
| hi_bg / hi_ink | #FFF1D6 / #9A3412 | #3A3226 / #F0B232 | #7CFC9A / #050805 | caret line, selected listing row, stale strip, tips |
| border | #9AABC2 | #4E5058 | #2E6B3D | chips, cards, inputs |
| dashed | #B7C4D6 | #3F4147 | #1F4A2A | row rules, soft separators |
| cell_border | #DCE5F0 | #3F4147 | #1F4A2A | disabled button border, ruler edge |
| frame | 2 px #10233F | 1 px #4E5058, radius 8 | 1 px #7CFC9A | pane outlines |
| error / error_bg / error_ink | #B91C1C / #FDECEC / #7F1D1D | #F2777A / #3D2526 / #FBD0D1 | #FF6B6B / #2A0E0E / #FF9B9B | errors |
| ok / ok_bg / ok_ink | #15803D / #ECFDF3 / #14532D | #6FCF97 / #22332A / #BFEFD2 | #7CFC9A / #0E1A0E / #7CFC9A | success |
| warn / warn_bg / warn_ink | #B45309 / #FFF6E5 / #7C2D12 | #F0B232 / #352C1A / #F7D58A | #FFC857 / #211A08 / #FFD98A | warnings |
| info_bg / info_line / info_ink | #E8EEF8 / #1F5FD1 / #10233F | #35373C / #E8915A / #F2F3F5 | #0E1A0E / #C8FFD4 / #7CFC9A | info notices |
| status_bg / status_fg | #10233F / #E8EEF8 | #111214 / #DBDEE1 | #7CFC9A / #050805 | status bar (shell) |
| status_ok / status_err / status_warn | #7FD8A0 / #F87171 / #F0B232 | #6FCF97 / #F2777A / #F0B232 | #050805 ×3 | status lead text |
| bp | #B91C1C | #F2777A | #FF6B6B | breakpoint dot |
| focus | #1F5FD1 solid | #F0B232 solid | #E6FFEC dashed | focus ring |
| primary_bg / primary_fg | #10233F / #FFFFFF | #F2F3F5 / #1E1F22 | #7CFC9A / #050805 | primary header button, Re-assemble chips |
| cur_bg / cur_bar / cur_ink | #FFF1D6 / #C2410C / none | #3A3226 / #F0B232 / none | #7CFC9A / #E6FFEC / #050805 | PC line |
| bad_bg | #FDECEC | #3D2526 | #2A0E0E | error line tint |
| syn.ins / pseudo / dir / reg / num / str / com / lab / mac | #1F5FD1 / #0E7490 / #7E22CE / #10233F / #15803D / #9A3412 / #5F7088 / #C2410C / #A21CAF | #E8915A / #F2B48A / #C8A2E0 / #F2F3F5 / #8FD19E / #E3C08D / #949BA4 / #F0B232 / #E39BD0 | #C8FFD4 / #A8F5BC / #E6FFEC / #7CFC9A / #7CFC9A / #B8F7C6 / #3FA35A / #E6FFEC / #A8F5BC | syntax. Weight 600 for ins and lab (Phosphor 700) |
| shadow / shadow_menu / shadow_pop | 8 8 0 ink 25 % / 8 8 0 ink 18 % / 4 4 0 ink 15 % | 0 8 24 black 45 % / 0 8 16 black 40 % / 0 4 12 black 35 % | glow | popovers |

**Derived tokens this area needs** (the theme area should add them):

| token | Light | Dark | Phosphor | derivation / use |
|---|---|---|---|---|
| token_hover_bg | #D5E1F5 | #4E5058 | #1F4A2A | pipeline stage `ID` fill. Background of the hovered code token (1 px accent outline) |
| expansion_bg | #F7F9FC | #303236 | #0B130B | raised blended 50 % over panel. Listing rows of a multi-word pseudo-instruction |
| on_error | #FFFFFF | #1E1F22 | #050805 | text on error fills (failure icon, "Go to first error" button) |
| on_primary_muted | #C9D6EA | #4E5058 | #0E1A0E | secondary text on primary fills (start-chooser card) |
| bp_ghost | bp @ 40 % over panel (#E8A9A9) | same rule | same rule | breakpoint preview while hovering the gutter |

**Contrast rules** (DesignSystem rules; extend `theme_audit` to check them):

* `faint` text never sits on raised, field or tinted rows. On those, line numbers and comments switch to `muted`.
* Light: `label`, `ok` and `warn` text never sit on `field`.
* Phosphor `hi_bg` and `cur_bg` are inverted fills. Every glyph on them becomes `hi_ink`/`cur_ink` (#050805). In the editor, syntax-coloured text is never put on an inverted fill. Where `cur_ink` is set (Phosphor), the editor caret line uses `raised`, and the PC line uses `raised` plus the 4 px `cur_bar`. Listing and outline rows that use `hi_bg` paint all their text in `hi_ink`.

### 1.2 Type roles (foundation contract `TypeRole`)

The designs use IBM Plex Sans and Plex Mono. Use the font-loading hook and fall back to the egui defaults (Proportional/Monospace). Letter spacing uses `TextFormat::extra_letter_spacing`. Line heights use `TextFormat::line_height`.

| role | font | size / line | weight | extra | used for |
|---|---|---|---|---|---|
| Section | Sans | 12 | 700 | +0.1 em, caps | "LISTING", "MESSAGES" |
| Eyebrow | Sans | 11 | 600 | +0.08 em, caps, colour `label` or `muted` | "UNDER CURSOR · LINE 40", "RECENT FILES", "INSTRUCTION MIX", "BASICS", "DATA · …" |
| DockTab | Sans | 12 | 600 | | dock tab labels |
| Button | Sans 12/600 + key in Mono 12/400 `muted` | 12 | 600 | | header controls, chips with actions |
| Body | Sans | 12.5 / 18 | 400 | | notices, cards, tooltips |
| Body13 | Sans | 13 / 19–20 | 400 | | card descriptions, problem text, start-chooser rows |
| Caption | Sans | 11.5 / 16 | 400 | | stat keys, outline notes, layout notes |
| Micro | Sans | 11 | 400 | | stat chips, mix labels |
| Code | Mono | code size (default 14 pt; design 13 px) / ×1.615 | 400 | | editor (21 px rows at 13 px) |
| CodeS | Mono | code size −0.5 / 21 | 400 | | listing rows (12.5 / 21) |
| Value | Mono | 12 | 400 | | tables (labels, addresses) |
| Stat | Mono | 20 | 600 | | report numbers |
| Title | Sans | 20 | 700 | | failure title |
| StartTitle | Sans | 22 | 700 | | "Start a program" |
| CardTitle | Sans | 15 | 700 | | report status card |
| MnemonicXL | Mono | 20 | 700 | | reference card mnemonic |
| BasicL / HexXL | Mono | 18 / 22 | 700 / 400 (+0.04 em) | | encoding tab |

Editor row height = `code_size × 1.615` (21 px at 13, 23 px at 14). The `Highlighter` sets it on every section with `TextFormat::line_height`.

### 1.3 UI kit widgets (foundation contract)

This area uses these shared widgets. Each item below says how this area uses it.

* `btn(ui, label, key: Option<&str>, kind: Primary|Secondary|Danger|Accent, enabled, disabled_reason)`: 36 px tall in the header and 28–34 px in panes. Secondary: `btn_bg` with a `btn_border` of `btn_border_w`. Disabled: `disabled` text and `cell_border` border; hovering shows the reason.
* `chip(ui, text, selected)` and `segmented(ui, &[..], &mut idx)`: padding 2/8 (2/10 for segments), 1 px `ink` border. When selected, fill `ink` (`primary_bg`) with text `primary_fg`.
* `notice_strip(ui, NoticeKind, icon, text, actions) -> Option<usize>`: §3.3.4.
* `card(ui, accent: Option<Color32>)`: 1 px `border` plus an optional 4 px left accent.
* `eyebrow(ui, text, color)`, `link(ui, text)` (accent, underlined, pointer cursor).
* `popover_frame(stroke_color)`: `panel` fill, 2 px stroke, hard shadow (`egui::Frame::shadow` with blur 0).
* `bit_fields(ui, &[FieldBox { bits, name, value, tone }], widths)`: field boxes shared with the Run inspector (§5.4.4).

### 1.4 Stage model (shell contract)

`Stage { Write, Assemble, Run }`. The shell owns the header (stage tabs, controls, hint), the status bar and the per-stage dock layout. This area supplies:

* Pure **header and status models** per stage: `write_stage::header(..)`, `write_stage::status(..)`, `assemble_stage::header(..)`, `assemble_stage::status(..)`. They return `StageHeader` and `StatusLine` (§1.6). The shell renders them.
* **Panels** for the Write and Assemble docks (§1.5).
* **Routing rules** for stage switches (§6).

### 1.5 Tabs, panels, actions and nav

**Tab enum, append-only** (old `mips.dock` layouts stay decodable; no renames). These are added:

| new `Tab` | title (dynamic) | panel struct (new file) | stage dock |
|---|---|---|---|
| `Outline` | "Outline" | `panels::outline::OutlinePanel` (`panels/outline.rs`) | Write |
| `Problems` | "Problems" / "Problems · 3" / "Problems · 1,283" | `panels::problems::ProblemsPanel` (`panels/problems.rs`) | Write |
| `Examples` | "Examples" | `panels::example_list::ExampleListPanel` (`panels/example_list.rs`) | Write |
| `Report` | "Report" / "Report · 3 ✕" / "Report · 5 ▲" | `panels::report::ReportPanel` (`panels/report.rs`) | Assemble |
| `MemoryLayout` | "Memory layout" | `panels::layout_map::LayoutMapPanel` (`panels/layout_map.rs`) | Assemble |
| `Encoding` | "Encoding" | `panels::encoding::EncodingPanel` (`panels/encoding.rs`) | Assemble |

Existing tabs used by these stages: `Editor` (centre of Write), `TextSegment` (centre of Assemble, title becomes "Listing"), `Reference` (Write dock; it now renders the compact `ReferenceDock`), `Symbols` ("Labels & Variables", Assemble dock).

The default dock for each stage:

* Write: centre `[Editor]`, right `[Reference, Outline, Problems, Examples]`.
* Assemble: centre `[TextSegment]`, right `[Report, Symbols, MemoryLayout, Encoding]`.

Dynamic titles need `TabViewer::title` to read counts from `doc.problems()` and `doc.last_build` (§2). Each new panel follows the panel contract: `new()` and `ui(&mut self, ui, cx: &mut PanelCtx)`.

**Action additions**, append-only in `panels/mod.rs`:

* `SetStage(Stage)`
* `LocateInclude(SourceLoc)`: show an open-file dialog to locate a missing include (§7.3).
* `ShowExportMenu`: the "Export dump…" buttons open the windows-area export menu.
* `OpenReferenceWindow(RefTarget)`: Help ▸ Reference window.

**Nav additions:**

* `listing_selection: Option<ListingSelection { addr: u32, kind: Code | Data }>`: written every frame by the listing. The Encoding tab reads it without consuming it, like `memory_view`.
* `editor_insert: Option<String>`: insert at the caret, as one undo step. Used by Reference "Insert template".
* `problems_focus: Option<SourceLoc>`: the Problems tab scrolls to and flashes this entry.
* `listing_segment: Option<ListingSegment>`: Memory layout and Labels can switch the listing's segment.

**Settings additions** (`#[serde(default)]`, in shell-owned `settings.rs`):

* `live_check: bool = true` ("Check as you type").
* `lint_hints: bool = true` ("Extra checks: unused labels, delay slots, $k0/$k1").
* `listing_show_expansions: bool = true`.

`TextSegmentPanel.show_binary` stays panel state, as today.

### 1.6 Model structs supplied to the shell

```rust
pub struct StageHeader { pub controls: Vec<HeaderControl>, pub primary: HeaderControl, pub hint: Option<(String, Tone)> }
pub struct HeaderControl { pub label: String, pub key: Option<&'static str>, pub enabled: bool,
                           pub disabled_reason: Option<String>, pub command: Command }
pub struct StatusLine { pub lead: Option<(String, Tone)>, pub items: Vec<String>, pub right: String }
pub enum Tone { Normal, Muted, Ok, Warn, Error, Info, HiInk }
```

## 2. Data model (wave 1, owned by this area)

### 2.1 `Document` additions (`document.rs`, all `Default`)

```rust
pub encoding: TextEncoding,            // how the file was stored (files::SourceText.encoding)
pub lossy: bool,                       // bytes were replaced with U+FFFD on open
pub crlf: bool,                        // mirror of the shell's LineEnding, for the footer and save note
pub opened_at: Option<SystemTime>,
pub saved_at: Option<SystemTime>,      // last successful save (or open)
pub saved_text: Option<Arc<str>>,      // text at last open/save, for "6 unsaved edits"
pub assembled_text: Option<Arc<str>>,  // text at last successful assemble, for the stale banner
pub last_build: Option<Arc<BuildReport>>,
pub live: LiveState,                   // as-you-type results (§2.3)
pub encoding_notice_dismissed: bool,
```

Helpers:

* `unsaved_edits()`: the number of changed hunks between `saved_text` and `text`. Cached per `revision`.
* `stale_hunks()`: hunks between `assembled_text` and `text`. Returns `Vec<Range<u32>>` of 1-based new-text lines.
* `problems() -> ProblemView`: the diagnostics to show while writing (§2.4).

`text_diff.rs` (NEW, pure) provides `line_hunks(old, new) -> Vec<Hunk { old: Range<u32>, new: Range<u32> }>`. It trims the common prefix and suffix, then runs a Myers O((N+M)·D) diff on the middle with a cap of D ≤ 2,000; past the cap it reports one hunk covering the middle. It is tested with 0/1/many hunks, CRLF-normalised text and a 50k-line file in under 20 ms.

**Definition of an "edit"** (for "6 unsaved edits" and "(2 edits)"): one hunk of consecutive changed lines. Per-keystroke `revision` counts are not used. Mockup "lines 18 and 42" means the first new-text line of each hunk.

### 2.2 `BuildReport` (`build_report.rs`, NEW, pure, tested)

The shell creates one after **every** assemble, explicit or automatic, success or failure, and stores it in `doc.last_build` (§6.1).

```rust
pub struct BuildReport {
    pub when: SystemTime, pub took: Duration, pub revision: u64,
    pub file_name: String, pub files: Vec<SourceFile>,            // index = SourceLoc::file
    pub outcome: Outcome,                                         // Ok | Failed
    pub diagnostics: Vec<Diagnostic>,                             // sorted (assembler order)
    pub program: Option<Arc<Program>>,                            // Ok only (same Arc that was loaded)
    pub symbols: Vec<Symbol>, pub data_items: Vec<DataItem>,      // also on failure (CORE, §2.6)
    pub stats: BuildStats, pub mix: [(MixKind, usize); 5],
    pub errors: Vec<ErrorEntry>,                                  // classified (below)
    pub include_failures: Vec<IncludeFailure>,                    // missing/unreadable/circular includes
}
pub struct BuildStats { instructions: usize, data_bytes: usize, labels: usize, pseudo_ops: usize,
                        real_from_pseudo: usize, procedures: usize, includes: usize,
                        first_error_line: Option<SourceLoc>, text_range: Option<(u32,u32)>,
                        ktext_words: usize, pseudo_mnemonics: Vec<String> /* by frequency, ≤3 */ }
```

* **instructions** = `program.instruction_count()`. **data_bytes** = `program.data_size()`. **labels** = `symbols.len()`.
* **pseudo_ops** = statements (`expansion_index == 0`) whose `text_segment::model::source_kind` is `Pseudo`. **real_from_pseudo** = the words those statements produced. These feed the note "11 pseudo-instructions (la, li, move) became 13 real ones."
* **procedures** = distinct targets of `jal`/`jalr`-with-label/`bal`/`bgezal`/`bltzal` that are symbols, found by decoding `program.text`.
* **includes** = `files.len() - 1`.
* **MixKind**: `ArithLogic` (Arithmetic, MulDiv, Logical, Shift, Compare, CondMove, BitManip), `LoadStore` (Load, Store), `BranchJump` (Branch, Jump), `Syscall` (System, Trap), `Float` (FpArith, FpConvert and the other FP categories). It counts decoded `program.text` words through `Op::category()`.
* **ErrorEntry** `{ diag_index, kind: Error | FollowOn, quick_fix: Option<QuickFix>, action: ErrorAction }`:
  * **FollowOn rule** (GUI heuristic, unit-tested): there is an `IncludeFailure` in file F at line L, and the error is in file F after line L, and its message matches `^unknown instruction '` or `^label '…' is not defined`. Follow-on errors are listed after real errors. The failure view explains them as "{name} is undefined only because its include failed — fix error {n} first" (verbatim pattern).
  * **ErrorAction**: `Fix(QuickFix)` → chip "Fix: use {x}". `Locate` (missing include) → "Locate file…". `OpenFile(path)` (error inside an included file) → "Open {name}". Otherwise `GoToLine` → "Go to line".
* **IncludeFailure**: messages starting `cannot read included file '`, `circular '.include'`, `too many included files`. Path, loc and the "looked in" folder (the doc dir joined with the include's parent) feed the caret hint.
* **QuickFix** (`quickfix.rs`, NEW, pure): parse `did you mean (the register |the directive )?'(X)'` from the message. Replace the token at `ops::diagnostic_span(line, column)` with X. Offer it only when the span token differs from X and X has no spaces. **Fix all N** = the same (message, replacement) appears N > 1 times. Applied as one undo step through `editor::edits::apply_edits` (§11).

### 2.3 Live checking (`live_check.rs`, NEW)

`LiveChecker` is owned by the shell. Each frame (in every stage) the shell calls `tick(&mut self, doc: &mut Document, opts: &AsmOptions, enabled: bool, now: f64) -> Option<Duration /*repaint after*/>`.

* **Debounce:** 350 ms after the last change of `doc.revision`. Never while `run.running`.
* **Work:** `assemble_report(text, opts)` on a `std::thread` worker. Only one job runs at a time. A newer revision queued while a job runs replaces the queued one. Results carry the revision they were computed for.
* **`LiveState`:** `{ revision, diagnostics, files, symbols, took, pending: bool }`. Stored in `doc.live`. A result for an older revision is still shown (no flicker) and replaced when the newer one lands.
* **After an explicit or automatic assemble** of revision R, the shell copies that report into `doc.live` (revision R) so no duplicate job runs.
* **Tests:** a `LiveChecker::new_inline()` constructor runs jobs synchronously. A debounce test uses a fake clock.
* **`enabled = settings.live_check`.** When off, `doc.problems()` falls back to the last build's diagnostics (today's behaviour).

### 2.4 Problems and lints

`ProblemView` (from `doc.problems()`) merges the following and sorts by (file, line, column):

* **Assembler diagnostics:** `doc.live.diagnostics` when live checking is on and `doc.live.revision > 0`, else `doc.diagnostics` (last assemble). Today's `doc.diagnostics` is kept for compatibility.
* **Lints** from `lints.rs` (NEW, pure, `settings.lint_hints`). Each lint has a `LintKind`:
  * `UnusedLabel`: a `.data` label (from `highlight::collect_names` plus section tracking) that never appears as a `LabelRef` token. Text (verbatim pattern): `“{name}” is declared but never used`. Fix line: `Remove it, or ignore this warning`. Shown in Problems **and** in the Assemble Report.
  * `DelaySlot`: only when `machine.delay_slots == false`. A branch or jump statement whose next statement is not `nop`. Text (verbatim pattern): `Delay-slot check: if delay slots are turned on, line {n} would also run when this branch is taken.` Fix line: `Add a nop after it to behave the same in both modes`. Shown **only in Problems**. All occurrences are grouped into one card (×N) to limit noise.
  * `KernelRegister`: a write to `$k0`/`$k1` outside `.ktext`. Text: `{reg} belongs to the exception handler — the handler may overwrite it at any time.` Also feeds the register card in the Reference dock (§4.5.2).
* **Counting:**
  * Write footer and Problems chips: errors = assembler errors. Warnings = assembler warnings + every lint shown there.
  * Assemble Report: errors = assembler errors. Warnings = assembler warnings + `UnusedLabel` lints.
  * The **visual "warnings" outcome** (Report · N ▲, the warning strip, the header hint) applies only when **assembler** warnings > 0. Lints alone keep the "ok" look (WbAssemble ok shows "0 errors · 1 warning" with a green ✓).

### 2.5 Outline model (`panels/outline/model.rs`, NEW, pure)

Built from the document text and `DocNames` (not from assembling). It is cached per `doc.revision` and walks lines with `classify_line`.

* **Sections** in source order: `.data`, `.text`, `.ktext`, `.kdata`, then each `.include` file as its own branch (from `doc.live.files`, or the last build's files).
* **Items:**

| kind | icon (painted) | colour | detail text |
|---|---|---|---|
| data label | ▪ | `label` | `{directive}` or `{directive} ×{count}` (e.g. ".word ×13", ".space 64") |
| entry | ▶ | `label` | `entry` + ` · calls {a, b}` + ` · syscalls 4/5/1/10` (calls = jal targets in its body; syscall numbers from `li $v0, N` before `syscall`) |
| procedure (jal target) | ƒ | `label` | `recursive` when it calls itself, `leaf` when it calls nothing, + ` · saves $ra, $a0` (registers stored with `sw` to `($sp)` in its body) |
| local label | · | `faint` | `local label` |
| duplicate | ✕ | `error` | `duplicate — already defined on line {n}`, row `bad_bg` |
| macro | ◇ | `label` | `macro ({params})` |
| folded group | ▸ | `muted` | `{n} more data labels` / `{n} more procedures` / `{n} local labels ({first 3}…)` + `collapsed` |

* **Body extent:** a procedure body runs from its label to the next procedure or entry label.
* **Folding:** more than 20 local labels in a section fold into one row. More than 50 data labels fold after the first 3. Clicking expands the group.
* **Section note** (11.5 muted): `.data` → "{n} labels · {bytes}" (bytes from the last build when available, else omitted). `.text` → "{n} procedures" (+ " · {m} local labels"). `.ktext` → "exception handler". Include → ".include · {n} macros" or "{n} labels".
* **Missing `.ktext`:** show a `.ktext` section with one muted row: icon ⚠ (`muted`) **"no handler"**, detail "exceptions stop the program", line "—". This replaces the mockup's "default trap handler (built in)". The simulator has no built-in handler (`Program::has_exception_handler`).

### 2.6 CORE change: symbols on failed assembly

`mips_core::assembler::AsmReport` gains `pub symbols: Vec<Symbol>` and `pub data_items: Vec<DataItem>`, filled from `passes::Output` on success **and** failure. `passes::run` already builds them. Both construction sites are in `assembler/mod.rs` only. Add a test that a program with one undefined label still reports the other labels with their addresses. The CLI is unaffected because it only reads `program`/`diagnostics`.

## 3. Write stage: layout

### 3.1 Grid (1440×900 board)

```
header 56 (shell) ───────────────────────────────────────────────────────────────
body: padding 16 top/bottom, 20 left/right; columns [editor: minmax(0,1fr)] gap 16 [dock: 480]
  ┌ Editor pane (frame, panel) ─────────────────┐  ┌ Write dock (frame, panel) ─┐
  │ file tab strip ............... 34           │  │ dock tab bar ....... 36    │
  │ find bar | go-to bar (optional) 36          │  │ tab body, padding 12/14    │
  │ notice strips (optional) ...... auto        │  │                            │
  │ code area (padding 4 0) ....... flex        │  │                            │
  │ footer ........................ 28          │  │                            │
  └─────────────────────────────────────────────┘  └────────────────────────────┘
status bar 34 (shell) ───────────────────────────────────────────────────────────
```

* Pane separators: below the tab strip `1px ink` (Dark: `1px dashed`→`rule` token #3F4147). Bars: `1px dashed dashed`. Above the footer: `1px ink` (Dark `rule`).
* **Responsive** (window width W, page gutter g = 20 at W ≥ 1440, else 16; gap = 16, else 12):
  * dock width = clamp(W − 2g − gap − 540, 380, 480).
  * Editor minimum is 540. Below 960 W (the main.rs minimum) nothing changes further.
  * If the docks are egui_dock splits, these are the default fractions. User drags persist per stage.
* **RELAYOUT.** Today the editor is a dock tab with its own toolbar (`editor.rs::toolbar`). That toolbar is removed (§3.3.8 says where each control goes).

### 3.2 Header and status for Write (models from `write_stage.rs`, NEW)

**Header controls**, in order:

| label | key | enabled | command |
|---|---|---|---|
| New | — | always | `Act(NewFile)` |
| Open… | — | always | `Act(OpenFile)` |
| Save | Ctrl+S | doc not empty | `Act(Save)` |
| ↶ Undo | — | doc not empty and not running | `Editor(Undo)` |
| ↷ Redo | — | there is something to redo | `Editor(Redo)` |
| Find | Ctrl+F | doc not empty | `Editor(Find)` |

* **Primary:** `Assemble F3` (`primary_bg`/`primary_fg`).
* **Disabled** when the document is blank (`text.trim().is_empty()`). Disabled style: `raised` fill, `disabled` text, `cell_border` border. Hint `nothing to assemble yet` (muted).
* Stage tabs "2 Assemble" and "3 Run" show `disabled` text when the doc is blank (shell renders; `write_stage` exposes `assemble_available()`).
* Redo needs an editor query: `EditorPanel::can_redo(ctx) -> bool` (reads the `TextEditState` undoer).

**Status line** (verbatim; `{FILE}` = upper-case display name, `{n}` grouped):

| condition | items | right |
|---|---|---|
| default, not assembled, no errors | `EDITING`, `{FILE}` (+ ` · UNSAVED` if dirty), `NOT ASSEMBLED` | `PRESS F3 TO ASSEMBLE` |
| errors present | same | `FIX 1 ERROR TO ASSEMBLE (F3)` / `FIX {n} ERRORS TO ASSEMBLE — START WITH LINE {first}` (when n ≥ 10) |
| blank document | `EDITING`, `UNTITLED.ASM`, `EMPTY` | `WRITE SOME CODE, THEN ASSEMBLE (F3)` |
| includes present | add `{k} FILES` (k = 1 + includes) as third item instead of `NOT ASSEMBLED` when k > 1 | — |
| assembled and up to date | `EDITING`, `{FILE}`, `ASSEMBLED {hh:mm}` | `F5 RUN · F7 STEP` |
| assembled, then edited | `EDITING`, `{FILE} · UNSAVED`, `CHANGED SINCE {hh:mm}` | `F3 RE-ASSEMBLES` |
| go-to bar open | — | `ENTER GOES TO LINE {n} · ESC CLOSES` (n = parsed clamped line, else last line) |
| pointer over a token with help | — | `HOVER FOR HELP · F1 OPENS THE REFERENCE` |
| unsaved prompt open for Open/New/Example | — | `OPENING {NAME}…` / `CREATING A NEW FILE…` / `OPENING THE EXAMPLE…` |
| converted encoding notice visible | 3rd item `CONVERTED FROM {ENCODING DESCRIBE, upper}` | `CTRL+S SAVES IT AS UTF-8` |
| program running (editing locked) | `EDITING LOCKED` | `PAUSE (F6) TO EDIT` |

The status bar has no lead chip in Write. The first item renders in `status_fg`.

### 3.3 Editor pane

#### 3.3.1 File tab strip (34 px), NEW (RELAYOUT of the dock tab title)

* **Tabs** (`max-width 190`, padding 0/12, gap 6, `border-right 1px border`, Body 12.5):
  * **Main document:** active fill `panel`, `inset 0 -3px 0 accent` bar, 600 `ink`. Inactive fill `raised`, 400 `muted`. Label = display name. When dirty, a dirty dot **●** in `label` follows the name.
  * **Each included file** (from `doc.live.files[1..]`, else `doc.last_build.files[1..]`): label `{name} · included, read-only`. Shorten to `{name} · read-only` when more than 2 includes. Ellipsis on overflow.
  * **Overflow:** when the tabs exceed the width, show `+{n} more include ▾` (muted, padding 0/12). It opens a menu of the hidden includes.
* **Clicking an include tab** shows that file read-only in the code area (§7.1) without changing the document. Clicking the main tab returns. Tooltip: the full path.
* **Save note** (right, 12 muted, padding 0/14), first match wins:
  1. Never saved: `not saved yet`.
  2. Converted encoding (doc.encoding ≠ Utf8) and not saved since open: `opened {hh:mm}` + ` · CRLF kept` if `crlf` + ` · saves as UTF-8`.
  3. Dirty, draft persisted by session save: `auto-saved draft {hh:mm} · Ctrl+S to save`. The shell provides `draft_saved_at`, the time of the last `eframe::App::save` that stored the text.
  4. Dirty otherwise: `{n} unsaved edit(s)` (n = `unsaved_edits()`).
  5. Clean: `saved {hh:mm}` (or `auto-saved {hh:mm}` when the last save was session-only).
* **egui:** a horizontal `ui.allocate_ui_with_layout` strip with one `Sense::click` rect per tab. Paint the fill and the bottom bar with `painter.rect_filled`. Labels use `Label::truncate()`.

#### 3.3.2 Find / replace bar (36 px, one row), EXISTS (`editor.rs::find_bar`), RELAYOUT and RESTYLE

Background `raised`. `border-bottom 1px dashed dashed`. Padding 0/12, gap 8, Body 12. Left to right:

1. **"Find"** (600).
2. **Query input:** 150×24, Mono 12. Border 2 px `accent` when focused, 2 px `error` when the regex is invalid, else 1 px `border`.
3. **Counter** (existing `search::counter_text`): `muted`. `error` when there are no matches or the regex is invalid. Invalid regex text (verbatim pattern): `✕ regex: {short reason}`, e.g. `✕ regex: unclosed “(”`.
4. **Toggles** (chip, 1 px `border`; on = 1 px `accent` + `field` fill): `Aa` (match case, EXISTS), `W` (whole word, EXISTS, kept although the mockup omits it), `.*` (regex, NEW, §12 Q4).
5. **⏶ ⏷** prev/next (EXISTS, small icon buttons, kept).
6. **"Replace"** (600, margin-left 10) + input 130×24, 1 px `border`, placeholder `with…`.
7. **Links** `Replace` · `All` (accent). They are disabled with the existing reasons (`No matches to replace.` / `LOCKED_HINT`).
8. **Right:** tip `Esc closes · Ctrl+G go to line` (muted), then ✖ (EXISTS close button, muted).

The replace field is **always visible** now. **Ctrl+H** opens the bar with the replace field focused (today Ctrl+H toggles a second row). Enter, Shift+Enter and Esc keep their existing behaviour. With regex on, `search::find_all` uses `regex-lite` (new dependency, §12 Q4). Replace-all is still one undo step.

#### 3.3.3 Go-to-line bar (36 px), EXISTS (`goto_bar`), RESTYLE plus a live hint

Same frame as the find bar. Left to right:

* **"Go to line"** (600).
* **Input:** 70×24, 2 px `accent`, Mono 12, placeholder `1-{lines}`.
* **`Go`** chip (1 px `ink`, 600, padding 1/8).
* **Status text** (muted): `The file has {lines} lines.`
* **Live hint** (NEW, `hi_ink`), shown while the typed number exceeds the line count: `{n} is past the end — Go jumps to line {lines}`.
* **Errors** replace the status text in `error`. These are the existing `ops::parse_line_number` messages: `Type a line number.`, `Line numbers start at 1.`, `"{s}" is not a line number.`
* **✖** close.

The mockup's right-hand `“0” → Line numbers start at 1.` is an annotation, not UI. Enter jumps (existing clamp), and the bar closes. Esc closes.

#### 3.3.4 Notice strips, EXISTS (`banners`, `banner()`), RESTYLE

These replace the rounded `banner()` frames. Each strip:

* Full width, padding 7/12, gap 10, Body 12.5/18, `border-bottom 1px {line}`.
* Icon: an 18×18 square filled `{line}` with a glyph (11/700, `on_accent`).
* Text: flex.
* Action buttons: padding 3/10, 1 px `{line}` border, `panel` fill, 600, no wrap.

| notice | kind (bg / line / fg) | icon | text | actions | lifetime |
|---|---|---|---|---|---|
| F1/Ctrl+click notices (EXISTS, `set_notice`, wording unchanged e.g. "fact is a label defined on line 30: here is its definition. F1 on an instruction, directive or register opens its Reference page.") | info_bg / info_line / info_ink | i | as today | — | 6 s (`NOTICE_SECONDS`) |
| Running lock (EXISTS) | info | i | `The program is running, so the source is read-only. Pause (F6) to edit it.` | `Pause` | while running |
| Stale while paused (EXISTS; shown only when a program is loaded, `doc.needs_assemble()` and status ≠ Ready) | warn_bg / warn / warn_ink | ! | `Source changed since last assemble: the simulator is still running the previous version.` | `Assemble (F3)` | until assembled |
| Encoding converted (NEW in editor; text = `files::SourceText::open_warning` first sentence) | warn | ! | e.g. `fact.asm was saved as UTF-16 (little-endian); it was converted and will be saved as UTF-8.` | `Save as UTF-8 now` (→ `Action::Save`), ✖ | until saved or dismissed |
| Lossy bytes (NEW in editor) | warn | ! | `{name} contains bytes that are not valid UTF-8 text; they are shown as \u{FFFD}. Saving will write them that way.` | ✖ | until dismissed |
| Included file view (§7.1) | info | i | `{name} is included by {main} (line {n}). It is read-only here — open it to edit it.` | `Open {name}` (→ `OpenPath`), `Back to {main}` | while viewing |

`Document.encoding`, `lossy` and `crlf` are set by the shell in `open_path` and `restore_session` from `SourceText` (shell integration, §11 WA-25).

#### 3.3.5 Code area: EXISTS (`code_area`), RESTYLE plus NEW decorations

Split `code_area` out of `editor.rs` into `editor/code_view.rs`, with `editor/gutter.rs` and `editor/ruler.rs`. Keep the architecture: a `ScrollArea::both` with a non-wrapping `TextEdit`, the gutter painted on top at the viewport's left, and tints behind through a reserved `Shape::Noop` slot.

**Row geometry:** padding-top 4. Row height from §1.2. Text starts after the gutter. `padding-right 22`, which reserves the long-line marker column.

**Gutter** (RELAYOUT: three columns become two):

| column | width | content |
|---|---|---|
| marker | 18 | One marker per row. Priority: breakpoint ● (10 px circle, `bp`) > PC arrow (existing triangle, `cur_bar`) > error ✕ (`error`, painted 8 px cross) > warning ▲ (`warn`, 8 px triangle) > hover ghost ● (`bp_ghost`, only on breakable lines, existing rule). |
| numbers | 32 (≤ 999 lines) / 50 (≥ 1,000; grouped "1,184") | right-aligned, padding-right 14. `faint` on plain rows, `muted` on tinted rows, `ink` 600 on the caret row. |

* No vertical rule. The gutter fill is `panel`.
* Paint all markers as shapes, not glyphs (font coverage).
* Click toggles a breakpoint (EXISTS, `Action::ToggleBreakpointAtLine`).
* Hovering shows the gutter tooltip (EXISTS `gutter_tooltip`, texts unchanged; restyled per §3.3.7). Pointer cursor: hand.

**Row tints** (behind the text, full row width from the gutter's right edge):

| row | fill | extra |
|---|---|---|
| PC line (program loaded, not Idle) | `cur_bg` (Phosphor: `raised`) | inset 4 px `cur_bar` at the row's left edge (left of the numbers) |
| line with an error | `bad_bg` | — |
| line with only warnings | none | squiggle only (RESTYLE: today warnings tint) |
| caret line (editor focused) | `hi_bg` (Phosphor: `raised`) | — |

**Syntax colours:** `syn.*` tokens (§1.1). Instructions and labels are weight 600 (bold `FontId` from the foundation font hook; skip if unavailable). On tinted rows, `syn.com` and line numbers switch to `muted`. `Highlighter::layout` takes `tinted: &BTreeSet<usize>` and the line cache key includes the flag.

**Squiggles:** EXISTS (`paint_squiggle`). Colour `error`/`warn`, 1 px.

**Search matches:** RESTYLE. All matches get a `hi_bg` fill. The current match gets a `hi_bg` fill + 1 px `accent` outline. Radius 0 in Light/Phosphor, 2 in Dark.

**Hovered token** (NEW): the token under the pointer that has help gets a `token_hover_bg` fill + 1 px `accent` outline around the token rect (`col_x` range × row). It is painted behind the text.

**Long-line marker** (NEW): when a row's text extends past the viewport's right edge minus 22, paint `→` (`disabled` colour, 12 px) right-aligned in the last 14 px of that row. Clicking it scrolls right to the end of the line.

**Overview ruler** (NEW; shown when the document has more lines than fit in the viewport, or any problem):

* A 14 px strip at the right edge of the code area. Fill `canvas`, `border-left 1px cell_border`.
* **Thumb:** fill `border` (#9AABC2), inset 2 px, height = viewport/content (min 6 px).
* **Ticks:** 3 px tall, inset 3 px, at `line/total` for every error (`error`) and warning (`warn`).
* The egui vertical scrollbar is hidden (`ScrollArea::scroll_bar_visibility(AlwaysHidden)` for y only). The ruler takes over its role: drag the thumb to scroll, click the track to jump, click a tick to go to that problem's line.
* The horizontal bar stays as in egui.

**Not in scope:** code folding (the WbWriteLarge "8 lines folded" row). The `TextEdit` must show the buffer verbatim (§12 Q3). Column alignment in the mockups shows well-formatted source. The editor never reformats text.

#### 3.3.6 Error popover and quick fixes (NEW)

* **When shown:** the editor has focus, the caret is inside an **error** span (`ops::diagnostic_span`), no selection, and no key was pressed for 400 ms.
* **Position:** anchored below the span (8 px gap). Width 360, max 440.
* **Frame:** `popover_frame(error)` (2 px `error`, `shadow_pop`), padding 8/10, Body 12.5/18.
* **Content:**
  * Line 1: the assembler message in `error` 600 (verbatim). When a quick fix exists, follow it with ` (line {n})` naming where the suggestion is defined, if it is a label.
  * Buttons row (gap 6): `Change to {x}` (primary fill `primary_bg`/`primary_fg`, padding 2/8) when a QuickFix exists. Always `Show in Problems` (1 px `border`, padding 2/8): switches the dock to Problems and sets `nav.problems_focus`.
* **Dismiss:** Esc (only when no bar is open; the bar's Esc wins), caret leaves the span, or typing.
* **egui:** `egui::Area::new(id).order(Order::Foreground).fixed_pos(...)`, constrained to the pane rect.

The **hover tooltip** for diagnostics (EXISTS `help_tooltip`) shows the same message lines at the top of the hover card (§3.3.7).

#### 3.3.7 Hover card (EXISTS `help_tooltip` + `help.rs`), RESTYLE plus NEW sections

* **Anchor:** the hovered token's rect. It opens below the line, or above when there is no room. It does not follow the pointer.
* **Size and frame:** width 456 (max 60 % of the pane width). `popover_frame(ink)` with `shadow_menu` (Light 6 6 0 ink 20 %). Padding 10/12, gap 6, Body 12.5/18.
* **Hover delay:** egui default. No card while a mouse button is down (EXISTS).

`Help` is restructured into typed sections (`help.rs`, keeping the data sources):

| section | style | source |
|---|---|---|
| diagnostics (if any) | `✖ Error: …` / `⚠ Warning: …` in `error`/`warn` (EXISTS `severity_style`), dashed separator after | `DiagMark` |
| title row | name Mono 14 700 + ` — {summary}` (`body`) | `title`, `summary` |
| syntax | Mono 12.5, `raised` fill, padding 3/8 | `syntax_template` / pseudo forms / directive syntax |
| kind line | 11.5 `faint` (e.g. `Load · I-type`) | category · format |
| description | Body | `docs` description |
| operation | Mono 12 chip on `raised`, padding 2/8 | `InstrDoc.operation` |
| **on this line** (NEW) | `muted` label `on this line` + Mono 12 600 chip (`hi_bg` fill, `hi_ink` text): operation with placeholders replaced by the line's operands, e.g. `$a0 = MEM32[$sp + 0]` | `help::instantiate_operation(op, &operands)`: parse the line's operands (commas, `offset(base)`), map them by `op.syntax()` order to `{rd} {rs} {rt} {imm} {sa} {fd} {fs} {ft} {label}`. Omit the row if parsing fails. |
| notes | Body, `body` colour | `notes` |
| hints | 11.5 `muted` | existing `HelpLine::Hint` |
| footer (NEW) | dashed top border, padding-top 6, 11.5 `muted`. **Bold `ink`** keys: `F1 opens {name} in the Reference` · `Ctrl+click a label jumps to it` | instruction, pseudo, directive and register targets. For labels/macros/.eqv: `Ctrl+click jumps to line {n}` |

#### 3.3.8 Footer (28 px), RELAYOUT of the toolbar's right side

* **Frame:** `border-top 1px ink`, padding 0/14, gap 18, 12 `muted`, no wrap.
* **Left items:**
  * `Ln {l}, Col {c}` (EXISTS `cursor_line_col`; grouped numbers).
  * `MIPS32 assembly`.
  * `Tab = {tab_width} spaces`.
  * `Ctrl+/ comment · F1 reference` (only when width allows).
* **Optional items** (shown when true, before the last item):
  * `{lines} lines · {size} KB` when lines ≥ 1,000.
  * `CRLF line endings` when `crlf`.
  * `Latin-1` when any string literal contains a char > U+007F. Tooltip: `Strings are stored one byte per character (Latin-1, as in MARS); characters above U+00FF can't be stored.`
  * `pointer on {token}` while hovering a help token.
* **Right:**
  * `{n} error(s)` (`error` 600) and `{n} warning(s)` (`warn` 600) from §2.4. They are clickable and switch the dock to Problems.
  * `Follow PC` checkbox (EXISTS, moved from the toolbar), shown only while a program is loaded and not Idle.

Where the old toolbar controls go:

* Find, Replace, Go to line → header Find, Edit menu, Ctrl+F/H/G, context menu.
* Comment → Edit menu, Ctrl+/, context menu.
* Undo, Redo → header.
* Follow PC → footer.
* Lines count → footer.

`EditorRequest` stays the API (EXISTS).

#### 3.3.9 Empty document: start chooser (NEW)

**Shown when** `doc.text.trim().is_empty()` and the program is not running.

**Layout:**

* Row 1 is the editable line with the `TextEdit` hint text `# Type MIPS here, or pick a starting point below` (`disabled` colour, Code font). This replaces today's hint "Type MIPS assembly here, or open an example from the File menu.". The `TextEdit` is one row tall here.
* Below it, in the remaining area, a block centred vertically and horizontally, 600 wide (max: pane − 48), gap 14:
  1. **`Start a program`** (StartTitle).
  2. **Three cards** in a grid (3 columns, gap 10). Each card: 2 px `ink` border, padding 12, gap 4, title 14/700, desc 12. Clickable with a hover fill (`raised`; card 1 keeps its primary fill).

     | card | fill | title / desc | action |
     |---|---|---|---|
     | 1 | `primary_bg`, text `primary_fg`, desc `on_primary_muted` | `Blank program` / `.data / .text / main skeleton` | inserts `files::NEW_FILE_TEMPLATE` as one undo step |
     | 2 | `panel` | `Open file…` / `.asm or .s, Ctrl+O` | `Action::OpenFile` |
     | 3 | `panel` | `From an example` / `{N} examples, basics → advanced` (N = `EXAMPLES.len()`, first/last category lower-cased) | switches the dock to Examples |

  3. **Eyebrow `RECENT FILES`** (`muted`, margin-top 6). Hidden when the list is empty.
  4. **Up to 5 rows** from `settings.recent_files`:
     * Row: padding 7/0, `border-top 1px dashed dashed`, Body13. Grid `[minmax(0,1fr) 160]`.
     * Left: **name** bold + space + parent folder (12 `muted`, ellipsis; home-relative when under the user's home, e.g. `Documents\CS-2200\labs\lab5`).
     * Right (12, right-aligned): `today {hh:mm}` / `yesterday` / `{Mon d}` from the file's mtime.
     * Missing file (checked once when the chooser appears): meta `not found — remove?` in `error`, row opacity 0.7 (`ui.multiply_opacity`). Clicking `remove?` removes it from `cx.settings.recent_files`.
     * Clicking a row → `Action::OpenPath`.
  5. **Footer:** `You can also drop a .asm or .s file anywhere in this window.` (12 `muted`). Dropping is EXISTS (`handle_dropped_files`).

**Behaviour change (File ▸ New):** creates an **empty** untitled document. The template moves to the "Blank program" card. `PendingOp::New` (unsaved prompt) is unchanged. The log line in `new_document` stays. The app test `new_document` must assert the empty text (§10).

#### 3.3.10 Context menu (EXISTS `context_menu`), RESTYLE plus additions

Existing items are kept in order:

* `Toggle breakpoint on line {n}`
* `Look up {x} in Reference`
* `Go to definition of {x} (line {n})`
* separator
* `Toggle comment Ctrl+/`
* `Find… Ctrl+F`
* `Replace… Ctrl+H`
* `Go to line… Ctrl+G`

NEW items, after the definition item, when the right-clicked line has a diagnostic:

* `Quick fix: change to {x}` (when a QuickFix exists).
* `Show in Problems`.

Menu style is shell-owned (WinContextMenus): 13 px rows, mono header line, shortcut text right-aligned in `muted`.

#### 3.3.11 Unsaved-changes prompt (EXISTS `dialogs::unsaved_prompt`; owned by the windows area)

This area only provides the data `doc.unsaved_edits()` and `doc.saved_at`. Mockup copy (verbatim) for that owner:

* Title: `Save changes to {name}?`
* Body: `You’re opening {other}. {name} has {n} unsaved edits since {hh:mm}.`
* Note (12.5 `muted`): `If you don’t save, the edits are gone. Cancel (Esc) keeps {name} open.`
* Buttons: `Cancel` / `Don’t save` / `Save & open`.

The code pane under the modal draws at 0.6 opacity.

### 3.4 Write states (what changes)

| state | editor pane | dock | header / status |
|---|---|---|---|
| editing | find bar open, caret line, error line tinted + popover, warning squiggle | Reference (normal) | Assemble enabled. Status per §3.2 with errors |
| empty | start chooser, tab `untitled.asm`, note `not saved yet`, footer without counts | Reference empty state | Save/Undo/Redo/Find/Assemble disabled, hint `nothing to assemble yet` |
| unsaved | code at 0.6 opacity + modal | unchanged | status right `OPENING LAB2.ASM…` |
| large | 3 tabs + `+1 more include ▾`, regex error, 50 px numbers, long-line arrows, overview ruler | Problems (edge, grouped) | status right `FIX 212 ERRORS TO ASSEMBLE — START WITH LINE 1,186` |
| hover | hovered token highlight + hover card | unchanged | footer `pointer on lw`, `F1 → Reference`. Status right `HOVER FOR HELP · F1 OPENS THE REFERENCE` |
| navigate | go-to bar, F1 info notice, gutter ghost dot + tooltip, caret on line 30 | Outline with the caret's procedure hot | status right `ENTER GOES TO LINE 54 · ESC CLOSES` |
| encoding | warn notice + `Save as UTF-8 now`, note `opened 10:58 · CRLF kept · saves as UTF-8`, footer `CRLF line endings` | Reference empty | status per §3.2 |
| running | lock notice. Text read-only (EXISTS), PC line tinted with bar | unchanged | status `EDITING LOCKED` |
| paused, stale | warn notice "Source changed since last assemble…" | unchanged | — |

The **Messages popover** shown in WbWriteEncoding ("MESSAGES · files opened this session") is **not built**. The same entries stay in the Messages tab (console dock, Run stage). The open/assemble toasts carry an `Open Messages` action (shell toast contract). See §12 Q12.

## 4. Write dock

The dock tab bar is 36 px high, padding 0/8, with a `border-bottom 1px ink` (`rule`). Tabs have padding 0/10 (DockTab role). The active tab is `ink` with a 3 px `accent` bottom bar. Inactive tabs are `muted` with a transparent bar. This is styled by the shell's dock style.

Each body has padding 12/14, a vertical gap of 10–12, and a vertical `ScrollArea` when its content overflows.

### 4.1 Reference tab: `ReferenceDock` (NEW `panels/reference/dock.rs`; uses `RefIndex` EXISTS)

**Search:**

* Input: 30 px high, Body 13, placeholder `Search instructions, syscalls, directives…`. Border 1 px `border`, or 2 px `accent` when focused or holding a query.
* Category chips below it (gap 4, 11.5): `All` · `Instructions` · `Pseudo` · `Syscalls` · `Directives`. Single-select; the selected chip is filled `ink` with `primary_fg` text. They map to `index::Group` (Instructions = the instruction groups).

**States:**

1. **Card (normal).** The token at the editor caret resolves to a target.
   * **Caret tracking:** the dock follows the caret on every frame. `editor::caret_target(ctx, doc) -> Option<(HelpTarget, line)>` is a new `pub(crate)` function that reuses the `reference_at_caret` logic without side effects.
   * **Eyebrow** (`label`): `UNDER CURSOR · LINE {n}`, with ` · DIRECTIVE` / ` · REGISTER` / ` · PSEUDO` / ` · SYSCALL` appended for those kinds.
   * **Card:** 2 px `ink` border, padding 12/14, gap 8.
     * Header row: MnemonicXL name, then Body13 `muted` meta. For example: `Load Word · I-type · opcode 0x23` (summary · format · opcode from assembling `doc.example`'s first line → `field_layout` → op field), `Directive · no machine code`, `register {n} · {usage}`.
     * Syntax box: Mono 13 on `raised`, padding 6/8.
     * Description: Body13 19.
     * **Encoding strip** for real instructions: Mono 11, grid of field boxes weighted by bit widths (6/5/5/16 for I-type, 6/5/5/5/5/6 for R, 6/26 for J), 1 px `ink` borders. The opcode cell shows its bits on `field`. The other cells show field names, with `offset (signed 16)` / `imm (signed 16)` for the immediate.
     * `Example` (bold) + Mono example + ` — {comment}` (12.5 `body`).
     * `Watch out` (bold) + notes (12.5 `warn`), shown when `notes` is non-empty.
     * `See also: a · b · c · d · Insert template` (12 `accent` links). See-also lists up to 4 ops from the same `Category`, nearest in table order. **Insert template** (NEW) sets `nav.editor_insert = syntax_template(op)` and focuses the editor.
   * **Register card:** 1 px `border`, padding 10/14, Body13.
     * Content: **`$k0`** (Mono bold) + ` register 26 · {usage}` (`muted`).
     * If the `KernelRegister` lint fired: an extra `warn` line `Your code writes {reg} on line {n} — the handler may overwrite it at any time.`
2. **Results list** (below the card, or alone when searching).
   * Eyebrow `RESULTS FOR “{q}”` (`muted`, margin-top 4) when the query is non-empty. With an empty query and a card shown, the list shows the same category instead, eyebrow `MORE IN {CATEGORY}`.
   * Rows: grid `70 | 1fr | 60`, padding 6/0, `border-top 1px dashed dashed`, Body 12.5. Columns: op (Mono bold), description (`body`), kind (11 `muted`, right: `I-type`/`R-type`/`J-type`/`FPU`/`pseudo`/`syscall {n}`/`directive`).
   * Clicking a row shows its card, the eyebrow becomes `REFERENCE`, and a `← back to cursor` link appears (`accent`, 12) that resumes caret following.
   * Enter in the search box opens the best match (EXISTS behaviour in `ReferencePanel`).
3. **Empty** (no target at the caret and no query).
   * Dashed box: 1 px dashed `border`, padding 16, centred Body13 `body`, text `Put the cursor on an instruction, register or directive` / `and its reference card appears here.`
   * Eyebrow `BROWSE`.
   * Rows: grid `1fr 60 16`, padding 7/0, dashed top rule, Body13 → **name** + ` {examples}` (12 `muted`) | count (12 `muted`, right) | `›`. Rows, with counts from `RefIndex`:
     * `Arithmetic & logic` `add, sub, and, sll…`
     * `Load & store` `lw, sb, lui…`
     * `Branches & jumps` `beq, j, jal, jr…`
     * `Floating point` `add.s, cvt.w.d…`
     * `Pseudo-instructions` `li, la, move, blt…`
     * `Syscalls` `print_int, read_string…`
     * `Directives` `.word, .asciiz, .align…`
   * Clicking a row selects the matching chip and lists its entries.
4. **No results** (query with zero matches).
   * Box: 1 px `border`, padding 12/14, Body13.
   * Content: **`No results for “{q}”`**, then `That instruction isn’t part of MIPS32. Did you mean`. Suggestion chips follow (Mono 12.5, 1 px `accent` border, `accent` text, padding 1/8): up to 3 closest mnemonics by edit distance ≤ 2 from all ops, pseudos and directives. Clicking a chip searches for it.
   * Foreign-mnemonic note (12 `muted`) from a small table in `dock.rs`, for example:
     * `lwz`/`stw`/`addis` → `{q} is PowerPC — a common mix-up from other courses.`
     * `mov`/`jmp`/`cmp`/`push`/`pop` → `{q} is x86 — a common mix-up from other courses.`
     * `ldr`/`str`/`b`/`bl` → `{q} is ARM — a common mix-up from other courses.`

**F1 routing (contract):** in the Write stage with this dock visible, `Action::ShowReference(target)` switches the dock to Reference and pins that target as the card, as if a result had been clicked. Otherwise it opens the Reference window (§8). The full two-pane browser stays reachable from Help ▸ Reference and from `?` in the header.

### 4.2 Outline tab: `OutlinePanel` (NEW)

* **Top row:**
  * Note (12.5 `muted`, ellipsis): `Sections, labels and procedures in {file} — click to jump`. For more than 200 lines it becomes `{file} · {lines} lines · {labels} labels`.
  * Filter input (110×24, 1 px `border`, placeholder `Filter…`) on the right, shown when there are more than 30 labels.
* **Each section:**
  * Header: padding 6/0, `border-bottom 2px ink` (Dark: `frame`). Name Mono 13 bold + note 11.5 `muted`.
  * Item rows: grid `20 | 1fr | 76`, padding 5/0/5/4, `border-bottom 1px dashed dashed`, Body 12.5.
    * Icon from the §2.5 table, painted.
    * **Name** (Mono bold, `ink`, or `label` when hot). Detail follows in `muted`. Ellipsis; the full name is in the tooltip.
    * Line (Mono 11.5 `muted`, right): `line {n}` for files under 1,000 lines, otherwise `{n}` grouped. Include items use `{file initial}:{n}` (e.g. `m:4`).
  * **Hot row:** the procedure (or data label) containing the caret gets a `hi_bg` fill and its name in `label` (Phosphor: everything `hi_ink`).
  * **Bad row:** `bad_bg`.
* **Footer box** (1 px dashed `border`, padding 8/10, 12 `body`), verbatim:
  * Normal: `.include files appear as their own branch · labels used but never defined are flagged in Problems`.
  * When folding or truncation happens: `Long names are cut with … — hover for the full name. Local labels are folded once there are more than 20.`
* **Empty** (no sections or labels): dashed box, padding 18/16, centred Body13. Text: `No sections or labels yet.` / `Write .data, .text or name: and they’ll be listed here.` (the directive and `name:` in Mono).
* **Interaction:**
  * Click → `Action::GotoSource(loc)`: the editor for file 0, the include tab/window for includes.
  * Double-click a procedure → also selects its label text.
  * Folded rows expand or collapse.
  * Up/Down move a keyboard selection when the panel has focus, and Enter jumps.
* **egui:** a vertical `ScrollArea` with `show_rows` when there are more than 200 rows (fixed row height 25).

### 4.3 Problems tab: `ProblemsPanel` (NEW)

* **Header row** (gap 6, 12 px):
  * Chip `{n} error(s)`: 1 px `error` border, `error` text, 600.
  * Chip `{n} warning(s)`: 1 px `warn` border, `warn` text, 600.
  * Both chips toggle a filter.
  * Right (`muted`): `checked as you type` (or `from the last assemble ({hh:mm})` when live checking is off). When the list is grouped, the right side is `grouped by message ▾` instead: a menu with `Group by message` / `Source order`.
* **Grouping:** automatic when there are more than 50 problems. Group key = (severity, message with quoted names kept). Identical messages group together (×N).
* **Tip** (when errors ≥ 10). Fill `hi_bg`, `border-left 4px label`, padding 8/10, Body 12.5/18, `hi_ink`. Text (verbatim): `Start with the **first** error — one typo often causes dozens of follow-on errors below it.`
* **Card per problem or group:**
  * Frame: 1 px `border` + 4 px left `{kind colour}`, padding 8/10, gap 4.
  * Row 1 (12 px):
    * **Kind label:** `Error`/`Warning` (bold, colour). Lints use `Warning` as well.
    * **Location link** (Mono, `accent`, underlined, ellipsis): `line {n}`, `line {n} (first)` for the first error, `lines {a} – {b}` for groups, `{file}:{n}` for includes, or `{file}:{n} · used on {k} lines` when one included-file line is reported at many uses.
    * **Count** right-aligned (Mono 600, kind colour): `×{n}` (`×999+` cap not needed).
  * Row 2: the message, Body13/18, `overflow-wrap: anywhere`. The assembler text is verbatim.
  * Row 3: the source line, Mono 12 on `raised`, padding 4/8, ellipsis (trimmed).
  * Row 4: the fix line, 12 `body`. It is a link when actionable:
    * `Quick fix: change to {x}`
    * `Fix all {n} at once`
    * `Open {file}:{n}`
    * lint fix lines from §2.4
    * otherwise omitted.
* **Footer** (12):
  * Normal (`muted`): `Errors block Assemble; warnings don’t. Delay-slot hints appear only here, while you write.`
  * Grouped (`hi_ink`): `Showing {g} groups ({n} problems). Only the first 50 per group are listed — fix the first error and re-check.` (Each group expands to at most 50 locations.)
* **Empty:** box with 2 px `ok` border, padding 18/16, centred Body13. Content: `✓` (26 px, `ok`, painted), **`No problems`** (`ink`), `Checked as you type. Errors and warnings will show up here.`
* **Interaction:**
  * The location link or a card click → editor goto line with the diagnostic span selected (`nav.editor_line` + column; extend `consume_nav` to select the span when a column is known).
  * `nav.problems_focus` scrolls to the card and flashes it with a `hi_bg` fade over 1.5 s.
* **egui:** cards in a `ScrollArea`, with a 300-card cap per render; groups make the cap unreachable in practice.

### 4.4 Examples tab: `ExampleListPanel` (NEW; data EXISTS `examples::EXAMPLES` and the File ▸ Examples menu)

* **Top line** (12.5 `muted`): see §12 Q1. The default for the single-document app is `Opens a copy of the example — you’ll be asked to save your changes first.` The mockup's `Open a copy in a new editor tab — your file is untouched` applies only if multi-document support is approved.
* **Groups** in `EXAMPLES` order by `category`. Eyebrow (`label`, padding 4/0) shows the category upper-cased: `BASICS`, `ARRAYS AND STRINGS`, `FUNCTIONS`, `FLOATING POINT`, `SYSTEM CALLS`, `DEVICES`, `ADVANCED`.
* **Rows:** grid `1fr 84`, padding 6/0, `border-top 1px dashed dashed`.
  * Left: **title** (13 bold) + ` {description first clause}` (12 `muted`, ellipsis; full text in the tooltip).
  * Right: tags (11 `muted`). Tags are derived: the first `syscall`/`MMIO`/`FPU`/`CP0`/`jal/jr`/`lw/sw`/`branch` keyword found in the source, computed once.
* **Click** → `Action::OpenExample(i)`. This goes through the unsaved prompt, as EXISTS.

## 5. Assemble stage

### 5.1 Grid

* Same frame as Write. Dock width is 500 (responsive: clamp(W − 2g − gap − 588, 380, 500)).
* The listing pane has a minimum width of 588. Below 1280 W the BASIC column narrows to 180.

### 5.2 Header and status (models from `assemble_stage.rs`, NEW)

**Header controls:**

* `↻ Re-assemble F3` → `Act(Assemble)`.
* `Export dump…` → `Act(ShowExportMenu)`. Disabled when the build failed. Reason: `Nothing to export: the program didn't assemble.`
* `Back to edit` → `Act(SetStage(Write))`.

**Primary and hint:**

| outcome | primary | hint (tone) |
|---|---|---|
| ok | `Start run F5` → `Act(Run)` | `or Step F7 to begin one instruction at a time` (Muted) |
| warnings | `Start run F5` | `{n} warnings — they don’t block Run` (Warn) |
| stale and `auto_assemble` on | `Re-assemble & run F5` | `running old code is not allowed` (HiInk) |
| stale and `auto_assemble` off | `Run old build F5` | `auto-assemble is off — F3 re-assembles` (HiInk), §12 Q8 |
| failed / include missing | `Start run` disabled | `fix {n} error(s) first` (Error) |

* Stage tab "3 Run" is `disabled` when the build failed.
* With no build at all (the Assemble stage was entered without assembling), the stage auto-assembles on entry. See §6.

**Status line:**

| outcome | lead (tone) | items | right |
|---|---|---|---|
| ok | `● ASSEMBLED` (status_ok) | `{FILE}` (+ ` + {INCLUDE}` for one include, or ` + {k} INCLUDES`), `0 ERRORS · {n} WARNING(S)`, `ENTRY {label} @ 0x{entry:08x}` (label case kept, e.g. `main`) | `READY · F5 RUN · F7 STEP` |
| warnings | `▲ ASSEMBLED · {n} WARNINGS` (status_warn) | same | same |
| stale | `↻ OUT OF DATE` (status_warn) | `{FILE} CHANGED ({k} EDIT(S))` or `{INCLUDE} CHANGED ON DISK`, `BUILD FROM {hh:mm}` | `F3 RE-ASSEMBLES · F5 RE-ASSEMBLES AND RUNS` (auto-assemble on) / `F3 RE-ASSEMBLES` (off) |
| failed | `✕ ASSEMBLY FAILED` (status_err) | `{FILE}`, `{n} ERRORS · {m} WARNING(S)` | `FIX IN WRITE, THEN F3` |
| include missing | `✕ ASSEMBLY FAILED` | `{FILE} + {k} INCLUDES`, `MISSING FILE` | `LOCATE THE FILE OR FIX THE PATH, THEN F3` |

### 5.3 Listing pane: `TextSegmentPanel` (EXISTS `panels/text_segment.rs`), RELAYOUT and RESTYLE

The Tab title becomes `Listing` (only `Tab::title` changes; the serialized name stays `TextSegment`).

#### 5.3.1 Header strip (34 px)

`border-bottom 1px ink`, padding 0/12, gap 10, 12 px. Left to right:

* **`LISTING`** (Section role). Hovering shows the existing legend (`legend_ui`, EXISTS; update the column list).
* **Segment control** `.text | .data | .ktext` (segmented, padding 2/10). NEW:
  * `.data` shows the data-word view (§5.3.5).
  * `.ktext` shows kernel words only. It is disabled when there are no kernel words, with tooltip `No .ktext in this program — exceptions stop the program.`
  * `.text` shows user words.
  * Today both sections are shown under headers. With **Follow PC** on, the control follows the PC into `.ktext` when the PC enters it.
* **`☑ Show pseudo expansions`** chip (1 px `border`) → `settings.listing_show_expansions`. NEW. When off, the continuation words of a multi-word statement (`expansion_index > 0`) are hidden, and the first word's CODE cell gets a `+{n}` badge (11 `muted`).
* **`Hex ▾`** chip, a menu with `Hex` / `Hex + binary`. This maps to the EXISTS `show_binary` (the "Binary" checkbox is RELAYOUT).
* **Right** (`muted`): `click a row to see its encoding · gutter sets breakpoints`.
* **Shown only while a program is loaded and not Idle** (all EXISTS, RELAYOUT; inserted before the right hint, which hides when there is no room):
  * `Follow PC` checkbox.
  * `Go to PC` button.
  * The address/label go-to box (100 px, placeholder `address or label`).
  * Its note line under the strip (`note`, `error`/`info`).

#### 5.3.2 Banners (under the strip; at most one, the first match wins)

| banner | frame | content | actions |
|---|---|---|---|
| **Stale** (`doc.needs_assemble()` and a program is loaded). NEW wording; replaces the toolbar's `⚠ Source changed` | `hi_bg`, `border-bottom 2px label`, padding 10/14, 13 `hi_ink` | **`This listing is out of date.`** + `You edited {file} after assembling (line {a} / lines {a} and {b} / lines {a}, {b} and {k} more). Addresses below may no longer match your code.` Include variant: `{include} changed on disk after assembling. Addresses below may no longer match your code.` | `Re-assemble F3` (`primary_bg` fill, padding 4/10, 600) |
| **Warnings** (outcome warnings and not stale). NEW | `warn_bg`, `border-bottom 2px warn`, padding 9/14, 13 `warn_ink`, no wrap | 20×20 `warn` square with `▲` (`on_accent`) + **`Assembled with {n} warning(s).`** + `They don’t block Run — but check line {l} first.` (l = first warning whose line produced code, else the first warning) | `Review in Report` (2 px `warn` border, `warn_ink`, 600) → Report tab; `Run anyway F5` (`primary_bg`) → `Act(Run)` |

While stale, the table body draws at **opacity 0.45** (`ui.multiply_opacity(0.45)`). Interaction stays enabled.

#### 5.3.3 Columns and rows (RELAYOUT of `draw_table`; keep `egui_extras::TableBuilder` virtualisation)

* **Column header row:** 11 600 +0.06 em `muted`, padding 3/0, `border-bottom 1px dashed dashed`. No striping (RESTYLE: `striped(false)`).

| col | width | header | content (CodeS 12.5/21) |
|---|---|---|---|
| gutter | 24 | — | Breakpoint 10 px circle (`bp`). PC arrow (EXISTS, `cur_bar`). ▲ (`warn`, 11 Sans) on the first word of a line with an assembler warning. Click toggles the breakpoint (EXISTS). |
| ADDRESS | 92 | ADDRESS | `{addr:08x}` `muted` |
| CODE | 92 | CODE | `{word:08x}` `ink`. The self-modified highlight (EXISTS `code_tooltip`, `changed` colour) is kept. |
| BINARY | 280 | BINARY | only with `Hex + binary` (EXISTS `bin32`) |
| BASIC | 220 (180 narrow) | BASIC | disassembly in `accent` (EXISTS DisasmOptions with symbols) |
| LINE | 40 | LINE (right, pr 10) | source line `faint` (`muted` on tinted rows). Empty for continuation words. Include lines show `{file}:{n}` (EXISTS `loc_text`). |
| SOURCE | flex | SOURCE | `**{label}:**` (bold, `label`) + space + source (`ink`). Continuation words show `↳ ({mnemonic}, part {k})` |

* **RELAYOUT:** the separate **Label** column is removed. Its content moves into SOURCE (UI-structure test update).
* **Row styles:**
  * Multi-word expansions (`expansion_len > 1`): all words get the `expansion_bg` fill, and the SOURCE text is in `disabled`.
  * **Selected:** `hi_bg` + inset 4 px `label` bar, all text `hi_ink` in Phosphor.
  * **PC row** (program not Idle): `cur_bg` + inset 4 px `cur_bar`.
  * **Selected while a program is not Idle:** `field` + inset 2 px `accent`.
  * The flash for navigation (EXISTS `FLASH_SECONDS`) fades `hi_bg`.
* **Interactions** (all EXISTS):
  * Click selects (now also feeds the Encoding tab through `nav.listing_selection`).
  * Double-click → source.
  * Context menu, matching WinContextMenus, with greyed reasons as today: header line `0x{addr} {basic}`, then `Inspect this instruction` / `Set|Clear breakpoint F9` / `Run to here` / `Go to source line {n}` / `Show in Memory` / `Reference: {mn}` / separator / `Copy address` / `Copy machine code` / `Copy basic instruction` / `Copy source`.
  * Up/Down move the selection.
  * F9 toggles the selected row.
* Optional NEW `Show in Pipeline` (Run area, §12 Q15).

#### 5.3.4 Footer (28 px)

`border-top 1px ink`, padding 0/14, gap 18, 12 `muted`.

| outcome | left items | right |
|---|---|---|
| ok | `.text 0x{start:08x}–0x{end:08x}` (the user text range, end exclusive), `{n} words` (+ ` + {k} kernel words`), `delay slots off · no nops inserted` / `delay slots on · branches run the next instruction` | `selected: 0x{addr:08x} → Encoding tab` (nothing selected: `select a row to see its encoding`) |
| warnings | same, third item `▲ {n} warnings · lines {l1}, {l2}, …` (max 6 then `…`) | `selected: 0x{addr} → line {n}` |
| stale | `.text …`, `{n} words · from {hh:mm}` | `out of date` |
| failed | `no machine code`, `{n} errors · {m} warning(s)` | `errors are listed in source order` |
| include missing | `no machine code`, `{n} errors · {k} follow-on` | `include problems are listed first` |
| `.data` view | `.data 0x{start}–0x{end}`, `{bytes} bytes in {n} declarations` | same selection text |

#### 5.3.5 `.data` view (NEW, `text_segment/data_model.rs`)

A pure model built per program from `program.data_items` and the initial bytes in `program.data` chunks. One row per 4-byte word inside each declaration:

* **ADDRESS** = word address.
* **CODE** = initial word (little-endian from chunks).
* **BASIC** = the declaration form for that word:
  * `.word 87`
  * `.half 1, 2`
  * `.byte 1, 2, 3, 0`
  * `.ascii "Recu"` (quoted, escaped, `symbols::vars::quoted`)
  * `.float 3.1415927`
  * `.double 1.79…e308 (low word)` / `(high word)`
  * `.space` runs of zero words collapse into a single row `.space {n} (zeros)` spanning the run.
* **LINE** = the declaration's line.
* **SOURCE** = `{label}:` on the first word + the declaration's source text. Read from `doc.text` for file 0, or from the include file text (shared cache with the include viewer).

Click selects. `nav.listing_selection = Data(addr)`.

#### 5.3.6 Failure view (NEW, `text_segment/failure.rs`): replaces the table when `last_build.outcome == Failed`

* **Layout:** padding 22/28, gap 16, `ScrollArea`.
* **Header:**
  * 40×40 `error` square with a painted ✕ (`on_error`, 22 px).
  * Title (Title role): `{file} didn’t assemble`, or `{file} didn’t assemble — an include is missing` when `include_failures` is non-empty.
  * Sub (13 `muted`): `{n} error(s) · nothing was loaded into memory` / `{n} error(s) + {k} follow-on · nothing was loaded into memory`. The mockup's `· your last good build (10:42) is untouched` is dropped while failure still unloads the program (§12 Q2).
* **Error cards** (up to 20, then a line `…and {n} more — see Problems in Write`, which is a link that switches to Write and Problems). Each card has a 1 px `border` and a 4 px left `error` border:
  * **Head row** (padding 8/12, Body13, baseline-aligned, gap 10):
    * `Error {i}` / `Follow-on` (bold `error`).
    * Location link (Mono, `accent`, underlined): `line {n}` / `{file}:{n}`.
    * The message (verbatim).
    * Right: the action chip (padding 2/8, 1 px `ink`, 12/600): `Fix: use {x}` / `Locate file…` / `Open {file}` / `Go to line`.
  * **Code block:** fill `canvas`, padding 6/12/8, Mono 13/19, preformatted.
    * Line 1: `{n} │ {source line}` (gutter numbers right-aligned to the widest number).
    * Line 2: `{spaces} │ {spaces}{^ × span}`, the carets under `diagnostic_span`, in `error` 700. Then a space and a hint:
      * the message part after ` - ` (e.g. `did you mean 'fact'?`);
      * for a missing include: `looked in {dir}\ (next to {file})`;
      * for follow-on: `defined in {include path}`.
* Order: errors in source order. With include failures, those are listed first ("include problems are listed first"), and follow-on errors last.
* **Bottom row** (margin-top auto, gap 10, 13):
  * `Go to first error in Write` (`error` fill, `on_error`, 600, padding 8/14) → `SetStage(Write)` + `GotoSource(first error)`.
  * `or press F3 again after fixing — Write shows the same errors as you type` (`muted`).
* **Actions:**
  * `Fix: use {x}` applies the QuickFix to the document. It does not re-assemble and stays on Assemble. The banner and status then show the stale state ("changed since").
  * `Locate file…` → `Action::LocateInclude(loc)`.
  * `Open {file}` → `Action::OpenPath(path)` (unsaved prompt).
  * `Go to line` → as the bottom button but for that error.

### 5.4 Assemble dock

Tab labels: `Report` (+ ` · {n} ✕` failed in `error` / ` · {n} ▲` warnings in `warn`), `Labels & Variables`, `Memory layout`, `Encoding`.

**Dock-wide stale strip** (all tabs, NEW): `hi_bg`, `border-bottom 1px label`, padding 6/12, 12 `hi_ink`. Content: **`Out of date`** + `source changed since {hh:mm} ({k} edit(s))` (include variant `{include} changed on disk`), then right a `Re-assemble F3` chip (`primary_bg`, padding 1/8, 600).

#### 5.4.1 Report tab: `ReportPanel` (NEW; data from `doc.last_build`)

Padding 14, gap 12.

1. **Status card:**
   * Frame: 2 px `{c}` border, `{bg}` fill, padding 10/12, gap 10.
   * Content: icon 20 px `{c}` (painted ✓ ↻ ✕ ▲), CardTitle **title**, sub 12 `muted`.

   | outcome | c / bg | title (verbatim pattern) | sub |
   |---|---|---|---|
   | ok | ok / panel | `Assembled {file}` (+ ` + {k} includes` when k > 1, ` + {include}` when 1) | `{hh:mm:ss} · {e} errors · {w} warning(s) · took {ms} ms` |
   | warnings | warn / warn_bg | `Assembled {file} — with {n} warnings` | `{hh:mm:ss} · 0 errors · {n} warnings · Run is enabled` |
   | stale | warn / panel | `Assembled {file} — out of date` | `From {hh:mm:ss} · the editor has newer changes` (include: `· {include} changed on disk`) |
   | failed | error / error_bg | `Assembly failed` | `{hh:mm:ss} · {n} errors · {w} warning(s) · nothing was loaded` / `… · {n} errors + {k} follow-on · nothing was loaded` |
2. **Stats grid**, 3×2, gap 8:
   * Cell: 1 px `border`, padding 8/10. Value in Stat role (colour per cell, ellipsis). Key in 11.5 `muted`. Singular/plural keys.

   | outcome | cells |
   |---|---|
   | ok / stale | instructions · data bytes · labels · pseudo-ops · procedures · include(s) |
   | warnings | instructions · data bytes · labels · **warnings** (`warn`) · procedures · include(s) |
   | failed | `—` instructions (`disabled`) · `—` data bytes (`disabled`) · **errors** (`error`) · warning(s) (`warn`, `muted` when 0) · first error line (`error`) · include(s) |
3. **INSTRUCTION MIX** (eyebrow `muted`, gap 5). Only for ok and stale.
   * Five rows: grid `110 | 1fr | 44`, gap 8, 12 px.
   * Labels: `Arithmetic / logic`, `Load / store`, `Branch / jump`, `Syscall`, `Floating point`.
   * Bar: track 10 px `raised`, fill `accent`, width `max(1 %, n/max)`.
   * Count: Mono, right-aligned, grouped.
4. **Messages head** (eyebrow `muted`): `MESSAGES` (ok/stale), `FIX THESE FIRST` (failed), `WARNINGS · THE PROGRAM STILL RUNS` (warnings).
5. **Message cards:**
   * Frame: 1 px `border` + 4 px left `{kind colour}`, padding 8/10, Body 12.5/18.
   * Content: **Kind** (bold, colour) + location link (Mono `accent`, underlined) + text. Optional right `×{n}` (Mono 600).
   * Kinds:
     * `Error` / `Follow-on` (`error`).
     * `Warning` (`warn`, assembler warnings verbatim + `UnusedLabel` lints).
     * `Note` (`muted`): `{p} pseudo-instructions ({m1}, {m2}, {m3}) became {r} real ones. Toggle “Show pseudo expansions” in the listing.` For more than 1,000: `{p} pseudo-instructions expanded to {r} real ones.`
     * `Messages` (`muted`), only for the warnings outcome: `“{reports::assemble_success text}”`.
   * Grouping identical warnings (×N, location `lines {a}–{b}`) when there are more than 20.
   * Card click → location (Write, editor line).
6. **CTA row** (margin-top auto, gap 8):
   * **Primary**, flex 1, padding 9/0, 13/600:
     * ok/warnings: `Run ▸  (F5)` (`accent` fill, `on_accent`) → `Act(Run)`.
     * stale: `Re-assemble & run ▸  (F5)` (`accent`) → `Act(Run)` (auto-assembles when on).
     * failed: `Go to first error in Write` (`error` fill, `on_error`).
   * **Side:** `Export dump…`: padding 9/12, 1 px `ink` border, 13 → `ShowExportMenu`. Disabled when failed (`cell_border` border, `disabled` text).

#### 5.4.2 Labels & Variables tab: `SymbolsPanel` (EXISTS `panels/symbols.rs`), RELAYOUT for the Assemble stage

The existing panel is a single sortable `TableBuilder` with a kind filter and live values. In the Assemble stage it renders the **static build view**. If the run area also uses `Tab::Symbols`, see §12 Q10.

**Filter row:**

* Filter input (flex, 28 px high, 1 px `border`, Body 12.5, placeholder `Filter symbols…`). Matching is EXISTS `view::matches_query`: `0x` address, `.word` type and so on.
* `Sort: address ▾` chip (1 px `ink`, 12). Its menu lists the existing `SortKey`s.

**Failed-attempt notice** (outcome failed and `last_build.symbols` non-empty, CORE §2.6): `error_bg`, `border-left 4px error`, padding 7/10, 12.5 `error_ink`. Text (verbatim): `From the failed attempt — addresses are provisional and may change once it assembles.`

**DATA section:**

* Eyebrow (`label`): `DATA · .data at 0x10010000`, with ` · {n} symbols` inserted after `DATA` when there are more than 20.
* Grid `138 | 96 | 1fr | 72`, 12 px, line 25, every cell with a `border-top 1px dashed dashed`.
* Columns:
  * **name** (Mono 600 `label`, ellipsis, tooltip with the full name).
  * **type** (Mono `ink`, EXISTS `Variable::type_text`, e.g. `.word ×13`).
  * **initial value** (Mono, ellipsis; EXISTS `vars::summary` over a peek into the *initial* data chunks instead of live memory; `.space` → `(zeros)`).
  * **address** (Mono `muted`, right, `{addr:08x}`).

**CODE section:**

* Eyebrow: `CODE · .text at 0x00400000` (+ ` · {n} symbols`).
* Grid `170 | 1fr | 72`.
* Columns:
  * **name** (Mono 600 `ink`; `.globl` symbols prefixed `◆ ` painted).
  * **references** (Sans 12 `body`), from a NEW pure analysis `symbols/refs.rs` over decoded `program.text`:
    * `entry point` (= the entry symbol)
    * `called from {a, b}` (jal sources' enclosing procedures, max 3 then `+{n}`)
    * `called ×{n} (recursive)` (when it calls itself)
    * `jump target ×{n}`
    * `branch target ×{n}`
    * `not referenced` (`muted`)
    * The warnings outcome adds `· not .globl (line {n} says {name})` for a `.globl` typo warning.
  * **address**.
* **Undefined labels** (failed): rows from messages `label '{x}' is not defined…`. Name `{x} ?` in `error`. References `used on line {n} · never defined` (`error`), or `used on line {n} · its include is missing` for follow-on. Address `———` in `error`.
* **More than 200 rows:** the lists virtualise (`TableBuilder` body). With fewer than 200 and more than 6 per section, they show the first 6 plus a `… {n} more` / `type to filter` row (`muted`) that expands on click.

**Footer** (margin-top auto, 12 `muted`), verbatim:

* `Click a symbol to highlight it in the listing · ⇧-click to open it in Memory when running · .globl symbols marked ◆`
* With truncation: `Names longer than the column are cut with … and shown in full on hover. Lists over 200 symbols are virtualised.`

**Interaction:**

* Click a code symbol → `ShowInText(addr)` (listing reveals and flashes, EXISTS `GoTo::Reveal`).
* Click a data symbol → `nav.listing_segment = Data` + `ShowInText(addr)` (the listing data view reveals it).
* Shift+click → `ShowInMemory(addr)`, enabled only when status is not Idle. Otherwise a toast: `Run or step the program first: memory is filled when it starts.`
* Double-click → source (EXISTS).
* Context menu: EXISTS `RowEvent::Copy`.

**Empty** (no build): EXISTS `empty_state`, text `Assemble the program (F3) to see its labels.`

#### 5.4.3 Memory layout tab: `LayoutMapPanel` (NEW)

* **Intro** (12.5 `muted`, margin-bottom 4): `Where everything lands in the 32-bit address space (not to scale)`.
* **Rows**, top-down by descending address. Grid `86 | 1fr`, gap 10:
  * Address cell: Mono 11.5 `muted`, padding-top 4.
  * Box: padding 4/10, fixed height. Top line: **name** 12.5 bold + right `use` (Mono 11.5). Under it: `note` (11.5, ellipsis).
* **Box styles:**
  * unused: 1 px dashed `border`, `panel` fill, use colour `faint`, note `muted`.
  * used: 2 px `ink` (Dark: `frame`) with `{fill}`, use colour `hi_ink`, note `muted`.
  * conflict: 2 px `warn`, `warn_bg`, use `warn`, note `hi_ink`.

| addr | name | h | used when | note (verbatim patterns) | use | fill when used |
|---|---|---|---|---|---|---|
| ffff0000 | `MMIO` | 40 | text has `lui …, 0xffff` | `keyboard & display registers` | `not used` / `used` | field |
| 90000000 | `.kdata` | 36 | kdata bytes > 0 | `kernel data` / `handler save area` | `{bytes}` | raised |
| 80000000 | `.ktext` | 40 | kernel words > 0 | `exception handler code` / `your custom handler ({file})` (file when the handler lives in an include). No handler: `no handler — exceptions stop the program` | `{bytes}` / `not used` | raised |
| 7fffeffc | `stack ↓` | 52 | always | `grows down from $sp` | `at run time` | hi_bg |
| 10040000 | `heap ↑` | 40 | after a run: `machine.sys.heap_ptr > HEAP_BASE` | `sbrk (syscall 9) grows up` | `not used` / `{bytes}` (after running) | field |
| 10010000 | `.data` | 56 | data bytes > 0 | `your labels: {first} … {last}` (large: `{bytes} B — {pct}% of the space before the heap`) | `{bytes}` | field |
| 10008000 | `$gp / .extern` | 36 | `.extern` items | `global pointer region` | `{bytes}` | field |
| 00400000 | `.text` | 56 | always if code | `your code: {up to 3 procedures}` / `{n} procedures in {k} files` | `{bytes} · {n} instr` | field |

* `{bytes}` format: `208 B`, `32.1 KB` (1 decimal), `0 B`.
* **Conflict rule:** `settings.bitmap.base_address` falls inside the `.data` range of the program. The MMIO row (where the mockup puts it) switches to the conflict style with note `bitmap display base 0x{base:08x} overlaps your .data!` and use `conflict`.
* **Footer** (12 `muted`, margin-top 6), verbatim: `Addresses follow the standard MARS layout — the same jump buttons appear in the Run stage’s Memory tab.`
* **Failed:** dashed box, padding 24/16, centred Body13 `body`. Text: `The memory layout appears once the program assembles.` / (`muted`) `Fix the errors in the Report tab first.`
* **Click** a used `.text`/`.data`/`.ktext` box → `nav.listing_segment`. Click `stack`/`heap`/`MMIO` → `ShowInMemory(base)` when not Idle.
* The mockup's run-time note `deepest recursion seen: 13 frames (msort)` is optional and needs a Run-area stack tracker API (§12 Q16).
* **egui:** simple `Frame`s with `painter.rect_stroke`. Dashed borders use `Shape::dashed_line` on the four edges.

#### 5.4.4 Encoding tab: `EncodingPanel` (NEW; reads `nav.listing_selection`, `last_build.program`)

**Code word selected:**

1. Eyebrow (`label`): `SELECTED IN LISTING · 0x{addr:08x}`.
2. Row (baseline, gap 12): BasicL disassembly (EXISTS `isa::disassemble` with symbols) + `source line {n}` (12 `muted`).
3. HexXL `0x{word:08x}`.
4. **Field boxes** (`bit_fields` widget, shared contract), from `isa::field_layout(instr)`:
   * Columns proportional to bit widths. Each box: 2 px `ink` border, collapsed with −2 px overlap, padding 6/2, centred.
   * Content per box: bits Mono 12 +0.06 em; name Sans 11 `muted`; value Mono 13/600 (the `meaning`, e.g. `lw`, `$sp`, `$a0`, `0`).
   * Fills: the op field `field`; the destination register field (rt for loads and I-type ALU ops, rd for R-type) `hi_bg`; others `panel`.
   * A bit-range row under it (Mono 10.5 `faint`): `31–26`, `25–21`…
5. **Info box** (1 px `border`, padding 10/12, Body13/20, gap 2):
   * **Format** `{format label}` (e.g. `I-type (immediate)`).
   * **Means** `{operation instantiated}` using `help::instantiate_operation`, rendered with `←` and `memory[ … ]` per the mockup when the op is a load/store.
   * **Little-endian bytes** `{b0 b1 b2 b3}` (Mono).
6. When the word is part of a multi-word statement: eyebrow `FROM A PSEUDO-INSTRUCTION` (`muted`) + dashed box (Mono 12.5/20, preformatted):
   ```
   {source}   (line {n})
   → {basic word 1}
   → {basic word 2}
   ```
   The current word's line uses `ink` 600. The other lines use `body`. The mockup shows this box under a non-pseudo selection as an example only; it is shown only for expansions.

**Data word selected** (`.data` view):

1. Eyebrow: `SELECTED IN LISTING · 0x{addr:08x} · DATA`.
2. BasicL declaration (e.g. `.word -1`) + `{label}[{index}] · line {n}` (12 `muted`; label shortened to 14 chars + `…`).
3. Note box (`raised`, padding 8/12, Body 12.5/18), verbatim: `This word is **data**, not an instruction — it never runs unless the PC lands here by mistake.`
4. Views grid `120 | 1fr`, 13/26, dashed top rules. Rows:
   * `hex`
   * `signed int`
   * `unsigned` (grouped)
   * `float` (EXISTS `format::float_text`; NaN → `NaN (quiet)`/`(signalling)`)
   * `ASCII` (Latin-1 chars, then `(Latin-1 0x{b} ×{n})` when all bytes are equal)
   * `as instruction`: `isa::decode` text or `not a valid MIPS32 instruction`.

**Optional, file-level** (shown under either view when the build has expansions of 3 words or more): eyebrow `LONGEST EXPANSIONS IN THIS FILE` + a dashed box with the longest one (same format as item 6).

**No selection:** muted centred text `Click a row in the listing to see how it is encoded.`

**Failed:** dashed box. Text: `No machine code yet.` / (`muted`) `Once it assembles, the Inspector in the Run stage can decode any hex word.`

The mockup's "Branch too far" card shows an assembler error, which appears in Report and Problems. It is not an Encoding feature.

### 5.5 Assemble states (what changes)

| state | listing pane | dock | header / status |
|---|---|---|---|
| ok | table, selected row | Report ok (stats, mix, messages, `Run ▸ (F5)`) | `Start run F5`, hint muted. `● ASSEMBLED` |
| warnings | warnings strip, ▲ in the gutter, warning row selected after assemble (first warning) | Report `· 5 ▲`, warn card, `WARNINGS · THE PROGRAM STILL RUNS` list, no mix | hint `5 warnings — they don’t block Run`. Lead `▲ ASSEMBLED · 5 WARNINGS` |
| stale | stale banner, table at 0.45 opacity | stale strip on all tabs, Report stale card, CTA `Re-assemble & run ▸ (F5)` | primary `Re-assemble & run F5`. `↻ OUT OF DATE` |
| failed | failure view | Report failed, Labels provisional notice + `fac ?`, Layout/Encoding empty states | `Export dump…` disabled, primary disabled, Run tab disabled. `✕ ASSEMBLY FAILED` |
| include missing | failure view with include title, Locate file…, follow-on card | Report `2 errors + 1 follow-on`, stats `0 warnings` muted and `2 includes` | status `MISSING FILE` |
| large (edge) | virtualised table | Report big numbers grouped (`4,112`), grouped warning ×1,071, Labels with counts and virtualisation, Layout conflict | — |

## 6. Assemble flow and stage routing (`app.rs`, shell-owned; this area specifies it)

### 6.1 `MipsApp::assemble(ctx, explicit)` (EXISTS), with changes

* Time the call: `let t = Instant::now(); let report = assemble_report(..); let took = t.elapsed();`
* Build `BuildReport::from(report, took, revision, file_name, SystemTime::now())`. Store it in `doc.last_build`. Copy the diagnostics into `doc.live` for the same revision.
* **Success:**
  * Everything EXISTS stays: log lines (`reports::assemble_success`, warning lines with locations), breakpoint restore, `assembled_revision`, `record_includes`, `nav.text_addr = pc`, note "Assembled successfully".
  * NEW: `doc.assembled_text = Some(text.into())`.
  * **Stage routing replaces `docking::focus(TextSegment)`:** if `explicit && settings.show_text_after_assemble`, the stage becomes Assemble. When warnings exist, also preselect the first warning's row (`nav.text_addr`) and the Report tab.
* **Failure:**
  * EXISTS stays: unload (§12 Q2), `nav.editor_line = first error`, log lines.
  * **Stage routing replaces `docking::focus(Messages)`:** when explicit, the stage becomes Assemble, which shows the failure view, and the Report tab is focused. When automatic (Run/Step/F9), stay in the current stage and show the error toast `Assembly failed: {n} error(s) (see Messages)` (EXISTS note text) with the shell toast action `Open Messages`.
* The settings label for `show_text_after_assemble` (windows area, WinSettingsAssembler) reads: `Show the Text Segment` / `After Assemble (F3) succeeds, switch to the machine-code listing (stage 2 · Assemble here), as MARS does.`

### 6.2 Stage switch rules this area relies on

* **Entering Assemble** (stage tab, Ctrl/Alt shortcut if the shell adds one): if `doc.last_build` is `None` or older than `doc.revision` and the doc is not blank, assemble (auto, as `explicit = true` for routing purposes, so failures show the failure view). Show stale only when auto-assemble is off.
  * Open question Q7: the default here is to re-assemble on entry when stale, which matches F3. The stale state is then reached only when edits happen while staying on Assemble (Fix chips), when an include changes on disk, or when auto-assemble is off.
* `GotoSource(file 0)` and `Focus(Tab::Editor)` → Write stage.
* `ShowInText` → Assemble stage (unless already in Run, where the shell decides).
* `Action::Run`/`Step`… → Run stage (shell).

### 6.3 Shortcuts (all preserved)

| key | where | action | status |
|---|---|---|---|
| F3 | global | assemble (+ routing §6.1) | EXISTS |
| F5 / F7 / F10 / F11 / F8 / F12 / F6 | global | run controls (auto-assemble if on) | EXISTS |
| F9 | editor focused → caret line. Listing in front → selected row | toggle breakpoint | EXISTS |
| Ctrl+N / Ctrl+O / Ctrl+S / Ctrl+Shift+S | global | files | EXISTS |
| Ctrl+Z / Ctrl+Y | editor | undo / redo | EXISTS |
| Ctrl+F / Ctrl+H / Ctrl+G | editor, bars | find / replace (focus replace field) / go to line | EXISTS (Ctrl+H RELAYOUT) |
| Ctrl+/ | editor | toggle comment | EXISTS |
| Tab / Shift+Tab / Enter | editor | indent / unindent / auto-indent | EXISTS |
| Enter / Shift+Enter | find field | next / previous match | EXISTS |
| Esc | bars / popover | close bar, else dismiss popover | EXISTS + NEW |
| F1 | editor | reference card in the dock (Write), or window. On a label/macro/.eqv → jump to its definition with an info notice | EXISTS (routing NEW) |
| Ctrl+click | editor | go to definition | EXISTS |
| Up / Down | listing (pointer over it), Outline/Problems (focused) | move selection | EXISTS / NEW |
| Enter | Outline/Problems focused row | jump | NEW |

No new global shortcut is introduced. Quick fixes are mouse- and menu-driven.

## 7. Include handling

### 7.1 Include tabs in the editor (NEW)

* Clicking an include tab replaces the code area with a **read-only view** of that file. The view uses the refactored include body (§7.2): the same gutter and line height as the editor, breakpoints clickable (`ToggleBreakpointAtLine(loc file=k)`), diagnostics for that file, and the PC line when paused.
* The find bar works over that file (read-only, no Replace).
* An info notice explains it is read-only (§3.3.4).
* The footer shows that file's line/col.
* Switching back restores the main editor's caret and scroll (stored per tab).
* `GotoSource(loc file≠0)` while in the Write stage opens the include tab at that line. In Run it still opens the Included-file window (EXISTS).

### 7.2 Included-file window (EXISTS `include_viewer.rs`), RESTYLE plus refactor

* **Refactor:** split into `include_viewer/body.rs` (`pub fn include_body(ui, IncludeBodyCtx) -> Vec<ViewerEvent>`, shared with §7.1) and the window. Replace the private highlighter `highlight_line` with the editor's `highlight::classify_line` + `color_for` (one highlighter instead of two; §12 "two syntax highlighters").
* **Window (WinInclude):**
  * Width 700. Frame 2 px `ink` with `shadow` (window chrome comes from the windows area).
  * Header 42 px, padding 0/14, `border-bottom 1px ink`: **name** (14 bold) + chip `included · read-only` (12, `raised` fill, `muted`, padding 1/8); right `Follow PC` checkbox (EXISTS) + ✕.
  * **Changed-on-disk strip** (EXISTS detection `doc.changed_includes()`): `hi_bg`, `border-bottom 1px label`, padding 8/14, 12.5 `hi_ink`. Content: **`Changed on disk`** + `{name} was edited after assembling — the code below may not match what’s running.` + `Re-assemble F3` (`primary_bg` chip).
  * Lines: Mono 13 / 25.
    * Gutter: 26 px, holding the breakpoint (filled `bp`, or a hollow 2 px `border` ring on hover).
    * Numbers: 32 px right `faint`, padding-right 14.
    * Hover hint at the right (12 `muted`): `hover · click the gutter to add a breakpoint`.
    * PC line: `cur_bg` + 4 px `cur_bar`.
  * Footer: padding 8/14, `border-top 1px dashed dashed`, 12 `muted`. Text (verbatim pattern): `The PC is in {file} (line {n}), not in this file · the gutter sets breakpoints here too · to edit, open {name} in Write`. When the PC is in this file: `The PC is on line {n} of this file · the gutter sets breakpoints here too`.

### 7.3 Missing include: "Locate file…" (NEW)

1. `Action::LocateInclude(loc)`: the shell shows `rfd` open with the ASM filter, starting in the doc directory.
2. On pick, rewrite the `.include "…"` string on that line to the path relative to the doc directory (forward slashes), using the editor's one-undo-step edit helper.
3. Re-assemble automatically.
4. Log `Updated the .include on line {n} to "{rel}".` (Info).

If the doc is untitled, use the absolute path and log `Save the program to use a relative path.`

## 8. Reference window: Help ▸ Reference (`ReferencePanel` EXISTS → renamed `ReferenceBrowser`), RESTYLE

The current two-pane browser becomes the content of the Reference window. Window chrome and hosting (`ShellWindow::Reference`) come from the windows area. The content, per WinReference:

* **Header** (48 px, padding 0/16, gap 14, `border-bottom 1px ink`):
  * **`Reference`** (16 bold).
  * Segmented `Topics | Instructions | Pseudo | Directives | Syscalls` (padding 4/12, 12.5, 1 px `ink` borders collapsed; selected `primary_bg`/`primary_fg`). It filters the nav list to that `Group` set; Registers and Exceptions go under Topics, as an open question for the windows area.
  * Search input (260×30, right, placeholder `Search everything…`). The existing search and scores stay.
  * ✕.
* **Body:** grid `270 | 1fr`.
  * **Left list:** `border-right 1px cell_border`, padding 8/0. Rows 33 px, padding 0/14, 13 px: number (Mono 11 `faint`, width 22) + title. The selected row gets a `field` fill, an inset 3 px `accent` left bar and weight 600. This replaces today's collapsing groups when a segment other than "All" is chosen. Back/Forward (EXISTS) move into the window header as `‹ ›` icon buttons.
  * **Page:** padding 22/34, gap 12, Sans 14/22 `body`.
    * Breadcrumb (12 `muted`): `Topics ▸ {i} of {n}`.
    * Title 26/700 `ink` (line 32).
    * Code blocks (EXISTS markdown renderer): `primary_bg` fill (`#10233F`), `status_fg` text, Mono 13/20, padding 12/16, preformatted, syntax colours mapped to the dark variants.
    * Tables (EXISTS): 13/28 rows, `border-top 1px cell_border`.
    * Footer buttons:
      * `Open the example: {title}` (`accent` fill, 600, padding 7/14) when the topic maps to an example. NEW mapping: topic id → example `file_name`, a table in `reference/pages.rs`.
      * `Next: {next topic title} ›` (1 px `border`, padding 7/14).

## 9. Persistence and migration

* **No new storage keys.**
  * New `Settings` fields use serde defaults (§1.5).
  * New `Tab` variants are appended. Old `mips.dock` layouts deserialize unchanged; per-stage dock migration is the shell's job.
* **Old layouts that contain `Tab::Reference` or `Tab::Symbols`:** these keep their names. Only their rendering changes in the Write/Assemble stage docks.
* **`Document` new fields are not persisted.** `Session` is unchanged.
  * On restore, set `opened_at = now`. Set `saved_text = text` when the restored doc is clean and on disk, else `None` (counts show `unsaved edits` from the draft).
  * Set `encoding` from the reread file when the session reopens from disk.
* **`settings.recent_files`:** unchanged. "remove?" edits the list.

## 10. Tests

**UI-structure tests that change deliberately** (update; don't delete coverage):

* `panels/editor/ui_tests.rs`:
  * `toolbar_comment_request_uses_the_selection` drives `EditorRequest::ToggleComment` (the toolbar is gone).
  * `goto_line_bar` adds the past-end hint assertion.
  * `running_program_locks_editing` and `stale_program_and_follow_pc` check the notice strip texts (unchanged wording) and Follow PC in the footer.
  * `renders_an_empty_document` asserts the start chooser.
  * New: the regex counter error, the find bar replace field always present, and Ctrl+H focusing replace.
* `panels/text_segment.rs`:
  * `shows_all_columns` (Label column merged into SOURCE).
  * `renders_without_a_program` (empty text unchanged).
  * New: segment switching, expansion toggle, stale opacity flag, warnings strip, failure view render.
* `panels/symbols.rs`: `empty_states`, `lists_filters_and_sorts` (two sections), plus new refs text tests.
* `app.rs`:
  * `f3_assembles_and_reports`, `assembly_errors_name_included_files` and `view_commands_change_the_dock`: the stage replaces `docking::focus(TextSegment/Messages)`.
  * `new_document`: empty text.
  * `starts_with_an_example_and_sets_the_title`.
* `panels/reference.rs`: tests keep the browser API (renamed type). Add dock tests.

**New pure tests:**

* `text_diff` hunks and the performance bound.
* `BuildReport` stats, mix, follow-on classification, include failures and quick-fix extraction (`did you mean`, `the register`, `the directive`) on real assembler output.
* `lints` (unused, delay slot grouping, `$k0`).
* `LiveChecker` debounce and "latest wins" (inline mode).
* The outline model: sections, procedures, recursion, folding, duplicate, missing `.ktext`.
* `problems` grouping and counts (§2.4 rules).
* The layout map rows and conflict detection.
* The listing data-row model (`.space` collapse, `.double` halves, strings).
* Encoding destination field choice and data-word views.
* Reference dock: caret target resolution, did-you-mean suggestions, foreign-mnemonic notes, category counts.
* Example tags.
* `instantiate_operation` on lw/sw/add/beq/j/li.
* `mips-core`: `AsmReport.symbols` on failure.
* `theme_audit`: the pairs in §1.1 (`faint` on panel only, `hi_ink` on `hi_bg`, `on_error` on `error`, `warn_ink` on `warn_bg`, `error_ink` on `error_bg`, syntax colours on panel and `hi_bg`, comments `muted` on tinted rows).
* **Glyph coverage test** (like `toolbar::ui_glyphs_render`) for every text glyph used here: `· → ↳ … × ▾ ↻ ↶ ↷ ✓ ✕ ▲ ▸ ◆ ‹ ›` with the default fonts. Shapes are painted where coverage is missing.

## 11. Change list (ids, files, waves)

Waves assume the foundation wave (tokens, type roles, UI kit, Stage, Tab/Action/Nav/Settings additions) lands first. Within a wave the file sets are disjoint.

| id | wave | title | files |
|---|---|---|---|
| WA-01 | 1 | Document and build model, plus the shared edit helper | `document.rs`, `build_report.rs` (new), `text_diff.rs` (new), `quickfix.rs` (new), `panels/editor/edits.rs` (new), `panels/editor.rs` (one line: `pub(crate) mod edits;`) |
| WA-02 | 1 | CORE: symbols on failure | `mips-core/src/assembler/mod.rs` (+ test file) |
| WA-03 | 3 | Live checker (also runs `lints::run` on each result; `Lint` type from WA-01) | `live_check.rs` (new) |
| WA-04 | 2 | Lints | `lints.rs` (new) |
| WA-05 | 2 | Hover help sections and card | `panels/editor/help.rs`, `panels/editor/hover.rs` (new) |
| WA-06 | 2 | Editor code view (gutter, tints, line height, ruler, long-line marks, hover highlight, popover, start chooser) | `panels/editor.rs`, `panels/editor/code_view.rs` (new), `gutter.rs` (new), `ruler.rs` (new), `start.rs` (new), `popover.rs` (new), `panels/editor/highlight.rs`, `panels/editor/ui_tests.rs`, `panels/editor/test_harness.rs` |
| WA-07 | 3 | Editor chrome (file tabs, find/goto bars, notices, footer, toolbar removal, regex, include tab view, hover card wiring) | `panels/editor.rs`, `panels/editor/chrome.rs` (new), `panels/editor/code_view.rs`, `panels/editor/search.rs`, `panels/editor/ops.rs`, `panels/editor/ui_tests.rs`, `crates/mips-gui/Cargo.toml` (regex-lite) |
| WA-08 | 2 | Problems tab | `panels/problems.rs` (new) |
| WA-09 | 2 | Outline tab | `panels/outline.rs` (new), `panels/outline/model.rs` (new) |
| WA-10 | 2 | Examples tab | `panels/example_list.rs` (new), `examples.rs` (tags helper) |
| WA-11 | 2 | Reference dock | `panels/reference/dock.rs` (new), `panels/reference/index.rs` |
| WA-12 | 2 | Reference browser window content | `panels/reference.rs`, `panels/reference/pages.rs`, `panels/reference/widgets.rs`, `panels/reference/markdown.rs` |
| WA-13 | 2 | Listing relayout | `panels/text_segment.rs`, `panels/text_segment/model.rs`, `panels/text_segment/data_model.rs` (new), `panels/text_segment/theme_audit.rs`, `panels/text_segment/test_support.rs` |
| WA-14 | 3 | Failure view | `panels/text_segment/failure.rs` (new), `panels/text_segment.rs` (call site) |
| WA-15 | 2 | Report tab | `panels/report.rs` (new) |
| WA-16 | 2 | Labels & Variables (assemble view) | `panels/symbols.rs`, `panels/symbols/view.rs`, `panels/symbols/refs.rs` (new) |
| WA-17 | 2 | Memory layout tab | `panels/layout_map.rs` (new) |
| WA-18 | 2 | Encoding tab | `panels/encoding.rs` (new) |
| WA-19 | 2 | Include viewer refactor and restyle | `include_viewer.rs` → `include_viewer/mod.rs`, `include_viewer/body.rs` (new) |
| WA-20 | 2 | Stage models (header/status) | `write_stage.rs` (new), `assemble_stage.rs` (new) |
| WA-21 | 4 | Shell integration (owned by the shell; specified here) | `app.rs`, `panels/mod.rs` (dispatch only) |

**Wiring order** (each worktree must compile on its own):

* `Lint`, `LiveState`, `BuildReport` and `ProblemView` types come from WA-01. WA-04 produces lints, WA-03 (wave 3) runs them, and WA-08/WA-09 read `doc.problems()`. Before WA-03 merges, `problems()` returns the last build's diagnostics only.
* WA-06 keeps calling today's `help_tooltip`. WA-07 (wave 3) switches the call to `hover::card` from WA-05.
* WA-13 renders a placeholder "didn't assemble" line until WA-14 adds the failure view.

**Shared edit helper.** `editor::edits::apply_edits(ctx: &egui::Context, doc: &mut Document, edits: &[TextEditOp { line: u32, chars: Range<usize>, replacement: String }]) -> Selection` lands in WA-01 (wave 1). It applies the edits back to front as **one** undo step and moves today's private `replace_document_text` logic there. The editor (WA-06/07), Problems (WA-08), the failure view (WA-14), the Reference "Insert template" (via `nav.editor_insert`, consumed by the editor) and Locate-file (WA-21) all use it.

## 12. Open questions

1. **Multiple documents.** Examples says "Open a copy in a new editor tab — your file is untouched", which implies multi-document editing. The app has one `Document`. The default here is single-document, with Examples going through the unsaved prompt and the top line reworded. Approve, or schedule multi-doc separately?
2. **Failed assembly keeps the old build?** The mockup says "your last good build (10:42) is untouched", but the app unloads on failure, and the tests `breakpoints_stay_on_their_lines_through_failed_assemblies_and_restarts` rely on that. The default keeps unloading and drops the clause.
3. **Code folding** (WbWriteLarge) is out of scope with `TextEdit`. Confirm it is deferred.
4. **Regex search** needs a new dependency (`regex-lite`, pinned to an exact old version). Approve, or hide the `.*` toggle?
5. **Local time** ("10:42:07", "today 10:41") needs a local-time source. std has UTC only. Someone must add e.g. `time` with `local-offset` or `chrono` with `clock`, and own `clock.rs`. Until then show elapsed times (`2 min ago`).
6. **Delay-slot lint noise:** it fires for most branches in student code. The default groups it into one card and it is off when delay slots are on. Keep it, or ship only unused-label and `$k0` lints?
7. **Entering stage 2 while stale:** re-assemble automatically (like F3; the default) or show the stale listing?
8. **Stale and auto-assemble off:** the mockup says "running old code is not allowed". Today's behaviour runs the old build with a warning. The default keeps today's behaviour with `Run old build F5`.
9. **"Edits" = changed-line hunks** (not keystrokes) for "6 unsaved edits", "(2 edits)" and the stale banner. Confirm.
10. **`Tab::Symbols` in both stages:** Assemble "Labels & Variables" is static. The Run bottom dock "Variables" is live. Same panel instance with a stage mode, or a new `Tab::Variables` for the run area?
11. **F1 target:** the Write dock card (default) vs the Reference window. The hover footer says "F1 opens lw in the Reference".
12. **Messages popover** in Write (WbWriteEncoding) is not built. Toasts get "Open Messages". Confirm.
13. **"Insert template"** in the reference card inserts `syntax_template` at the caret. Confirm the wording and behaviour.
14. **"Locate file…" rewrites the `.include` path** in the user's source. Confirm that editing source automatically is acceptable (it is one undo step).
15. **"Show in Pipeline"** in the listing context menu (proposed) needs a Run-area pipeline API. Skip for now?
16. **Memory layout run-time notes** ("deepest recursion seen") need a stack-depth API from the Run area. Optional.
17. **Window ownership:** the Reference window and the Included-file window content are specified here. Their chrome belongs to the windows area. Confirm the split so the two areas do not both edit `include_viewer.rs` / `reference.rs`.
