# Run stage: bottom dock and console dock

Area id: `run-bottom-console` (change ids `RBC-nn`).

This section is the implementation reference for the two docks of the **Run** stage that show machine
state and program I/O:

* **Bottom dock** (right column, under the Machine/Pipeline/Devices/Inspector dock): tabs
  **Registers · FPU · CP0 · Memory · Stack · Variables**.
* **Console dock** (left column, under the code view): tabs **Console · Messages**.

It also covers the data types behind them: the Messages log (`MessageLog` / `LogEntry`), console input
validation, and two small `mips-core` additions (call-frame tracking and undoable debugger edits).

Status tags used below:

| Tag | Meaning |
|---|---|
| **EXISTS** | Behaviour is already implemented (file:line given); keep it, only adapt to the new layout. |
| **RESTYLE** | Same structure, new colours/typography/borders. |
| **RELAYOUT** | Same data, different arrangement or widget. |
| **NEW** | Does not exist today. Items marked “(proposed)” in the boards are in scope unless listed as infeasible. |
| **TEXT** | Wording change. Strings in “quotes” are verbatim app wording from the boards; keep them exactly, including curly quotes (’ “ ”), en dashes (–), ellipses (…) and symbols. |

Pixel sizes are design px at 100 % text size (Settings › Display text size at its default). Multiply all
font sizes, row heights and fixed column widths by the shared text-scale factor (see §1.3) so that
View › Larger/Smaller text keeps working.

---

## 0. Design sources

Boards (`scratchpad/wb/project`, index in `canvas.json`). Core components: `DockRunBottom.dc.html`
(props `tab`, `state`, `pc`, `v0`, `a0`) and `DockConsole.dc.html` (props `tab`, `state`). Context:
`WbRun.dc.html` (how both docks sit in the Run stage), `WbRunDark` / `WbRunPhosphor` (themes),
`WbNarrow` (1280 / 1024 widths), `WbWindow2 kind=contextmenus` (Variables context menu),
`DesignSystem` (tokens, type, components). Reference renders:
`scratchpad/planshots/run-bottom-console/*.png`.

| Board | Mounts | What it shows |
|---|---|---|
| DockRunBottom (560×402) | tab=registers | default “paused after Step Over” state |
| DockRunBottomFpu / Cp0 / Memory / Stack / Variables | tab=… | each tab, default state |
| EdgeRunBottomRegisters | state=edge tab=registers | Decimal (signed) extremes, 11 px font, invalid edit popover |
| EdgeRunBottomFpu | state=edge tab=fpu | NaN, ±Infinity, −0.0, denormal, max, long values |
| EdgeRunBottomCp0 | state=edge tab=cp0 | interrupt pending while IE = 0 |
| EdgeRunBottomMemory | state=edge tab=memory | Binary format (one word/row), collapsed gaps, bad Go to address |
| EdgeRunBottomStack | state=edge tab=stack | runaway recursion, folded frames |
| EdgeRunBottomVariables | state=edge tab=variables | long names, huge arrays, odd bytes, missing NUL |
| DockRunBottomMemEdit / MemEditBad | state=memedit / memeditbad | word edit card valid / “does not fit in 32 bits” |
| DockRunBottomMemDouble / MemDoubleBad | state=memdouble / memdoublebad | Double format edit valid / “2,5” |
| DockRunBottomMemRunning | state=memrunning | live snapshot, “Pause the program to edit memory.” |
| WbRun states → DockRunBottom | running, exception(tab=cp0), edge(tab=stack), handler, interrupt, stuck, badjump, overflow, trap, brk, divzero, textstore, divraw, reset (histstart), stepover | register notes, bad/warn outlines, CP0 banners and notes |
| DockConsole (824×196) | state=input | read_int waiting |
| DockConsoleMessages | tab=messages | default Messages list |
| DockConsoleCapped | state=capped tab=messages | log at the 10,000-entry cap |
| EdgeConsole / EdgeConsoleMessages | state=edge | trimmed output, wrapping, control-char tokens, bad input / 1,284 messages, ×999+, long paths |
| ConsoleReadString / ReadChar / ReadFloat / Paste / NoProgram | state=readstr / readchar / readfloat / paste / noprogram | input modes |
| WbRun states → DockConsole | idle, running, exited, exception, exit2, badjump, syscallerr, falloff, sleeping, stuck, overflow, trap, brk, divzero, textstore, divraw, stepover, stepout, outmain, fresh | footers, notes, Messages contents |

Notes in the boards that describe the mock-up itself (“widest value is 11 chars — cells shrink the font,
never wrap or cut”, “today errors show on hover; this card is proposed”, “(proposed)”, “pinned
(proposed)”) are **design annotations**, not app wording; the rule they describe is specified below and
the “(proposed)” markers are dropped when implemented.

---

## 1. Shared foundations (consumed from the design-system / shell work)

### 1.1 Colour tokens

Everything in this area paints with palette tokens, never literal colours. Token names are the
DesignSystem `TH` keys in snake_case (contract **C-TOKENS**, owned by the design-system area; current
`theme::Palette` fields map as noted in the DesignSystem token table).

| Token | Light (Blueprint) | Dark (warm graphite) | Phosphor (proposed) | Used here for |
|---|---|---|---|---|
| `canvas` | #F3F6FA | #1E1F22 | #050805 | gap/fold rows in Memory/Stack |
| `panel` | #FFFFFF | #2B2D31 | #070B07 | dock body, cells, cards, popovers |
| `raised` | #EEF2F8 | #35373C | #0E1A0E | `$sp` row, disabled input bar, trimmed/cap strips |
| `field` | #E8EEF8 | #383A40 | #13240F | selected message row, “on” chips |
| `input_bg` | #FFFFFF | #1E1F22 | #050805 | text fields |
| `ink` | #10233F | #F2F3F5 | #7CFC9A | primary text, values |
| `body` | #2C3E58 | #DBDEE1 | #6EE88B | CP0 notes, cap strip text |
| `muted` | #4A5B74 | #B5BAC1 | #5ED27E | names, captions, headers, inactive tabs |
| `faint` | #5F7088 | #949BA4 | #3FA35A | timestamps, dim stack rows, idle notes (panel/canvas only) |
| `disabled` | #9AABC2 | #6D6F78 | #2E6B3D | `$zero` value, disabled labels, console placeholders |
| `accent` | #1F5FD1 | #E8915A | #C8FFD4 | links, active tab bar, valid edit outline, “on” chip border |
| `on_accent` | #FFFFFF | #1E1F22 | #050805 | text on accent fills |
| `label` | #C2410C | #F0B232 | #E6FFEC | variable names, changed outline colour, waiting-input border |
| `hi_bg` / `hi_ink` | #FFF1D6 / #9A3412 | #3A3226 / #F0B232 | #7CFC9A / #050805 | changed/hot backgrounds; stack offsets; waiting-input bar |
| `border` | #9AABC2 | #4E5058 | #2E6B3D | fields, chips, small buttons, CP0 cards |
| `dashed` | #B7C4D6 | #3F4147 | #1F4A2A | dashed row rules, input-bar top rule |
| `cell_border` | #DCE5F0 | #3F4147 | #1F4A2A | register cells, “off” CP0 chips, disabled field border |
| `frame` | 2 px #10233F | 1 px #4E5058 | 1 px #7CFC9A | dock outline, stack frame rule (ink colour, frame width) |
| `rule` | 1 px #10233F | 1 px #3F4147 | 1 px #2E6B3D | tab-bar bottom rule |
| `error` / `error_bg` / `error_ink` | #B91C1C / #FDECEC / #7F1D1D | #F2777A / #3D2526 / #FBD0D1 | #FF6B6B / #2A0E0E / #FF9B9B | bad values, invalid input, error banners and rows |
| `ok` / `ok_bg` / `ok_ink` | #15803D / #ECFDF3 / #14532D | #6FCF97 / #22332A / #BFEFD2 | #7CFC9A / #0E1A0E / #7CFC9A | live badge, valid preview, “Run” kind |
| `warn` / `warn_bg` / `warn_ink` | #B45309 / #FFF6E5 / #7C2D12 | #F0B232 / #352C1A / #F7D58A | #FFC857 / #211A08 / #FFD98A | warnings, special floats, exit≠0 |
| `info_bg` / `info_line` / `info_ink` | #E8EEF8 / #1F5FD1 / #10233F | #35373C / #E8915A / #F2F3F5 | #0E1A0E / #C8FFD4 / #7CFC9A | handler/interrupt banners |
| `chg_stroke` | 2 px #C2410C | 1 px #F0B232 | 1 px #7CFC9A | changed-value outline (width also used for bad/warn outlines) |
| `chg_bg` / `chg_name` / `chg_value` | #FFF1D6 / #9A3412 / #10233F | #3A3226 / #F0B232 / #F2F3F5 | #7CFC9A / #050805 / #050805 | changed register cell |
| `bad_bg` | #FDECEC | #3D2526 | #2A0E0E | bad register/CP0 card fill |
| `warn_line_bg` | #FFF6E5 | #352C1A | #211A08 | warn register fill |
| `tab_bar` | 3 px #1F5FD1 | 3 px #E8915A | 3 px #7CFC9A | active dock tab underline |
| `focus` | 2 px solid #1F5FD1 | 2 px solid #F0B232 | 2 px dashed #E6FFEC | keyboard focus ring |
| `shadow_pop` | 4 4 0 rgba(16,35,63,.15) | 0 4 12 rgba(0,0,0,.35) | glow (render as none) | edit popover, edit card |
| `btn_radius` / `radius` | 0 / 0 | 6 / 8 | 0 / 0 | buttons, chips, cells (cells use 4 px in Dark) |

Rules from the design system that apply here (enforce in `theme_audit`):

* Text tokens reach 4.5 : 1 on `panel`, `canvas` and `field`. `disabled` is exempt.
* `faint` only on `panel`/`canvas`. On `raised`, `field` or any tinted row (hot, selected, error,
  warning) use `muted` instead (affects Messages timestamps, Stack dim rows).
* Light: `label`, `ok` and `warn` text never on `field`. Dark: `error` text never on `field`.
* Phosphor inverts highlights: anything drawn on `hi_bg`/`chg_bg` uses `chg_value` (#050805) for text,
  and syntax colours switch off there.
* Never colour alone: changed values get an outline, errors start with ✕/✖, warnings with ⚠.
* `CP0` hot card fill in the board is #FFF7F7, which is not a token: use `bad_bg` (see Open questions).

### 1.2 Typography roles (contract **C-TYPE**)

The boards use IBM Plex Sans/Mono; until the TTFs land, roles resolve to egui's proportional/monospace
families. Weights 600/700 need the Plex SemiBold/Bold faces; until then render weight ≥ 600 as the same
face with `strong` colour (`ink`) — never fake bold by double-painting.

| Role (proposed name) | Spec | Where |
|---|---|---|
| `Role::Tab` | Sans 600 · 12 | dock tab labels |
| `Role::Button` | Sans 400 · 11.5 | small outlined tab-bar buttons (“Copy”, “Clear”) |
| `Role::Ui` | Sans 400 · 12 | notes, chip text, Variables header, Messages text |
| `Role::Caption` | Sans 400 · 11.5 / 16 | footers, CP0 notes (11.5), trimmed strip |
| `Role::Values` | Mono 400 · 12 / 22 | register cells (12, shrinks to 11/10), Stack table |
| `Role::ValuesSmall` | Mono 400 · 11.5 / 21 | Memory table, FPU table (17.5 line), Messages time/location |
| `Role::Console` | Mono 400 · 12.5 / 19 | console output |
| `Role::Input` | Mono 400 · 13 | console input field |
| `Role::CardTitle` | Sans 700 · 13 | CP0 card name; edit card title uses Sans 700 · 12 |

`Settings::code_font_size` keeps scaling every Mono role (today it sizes `TextStyle::Monospace`,
`settings.rs:67`); `Settings::font_size` scales Sans roles.

### 1.3 Shared widgets (contract **C-WIDGETS**, design-system area)

This area needs these from the shared widget module (names proposed; behaviour is what matters):

| Widget | Look | Used for |
|---|---|---|
| `small_button(ui, text)` | padding 2×8, 1 px `border`, `ink` text, `Role::Button`, `btn_radius`; hover fill `raised`; disabled: `disabled` text, `cell_border` border | Console/Messages tab-bar actions |
| `dropdown_chip(ui, text) -> menu` | padding 2×8, 1 px `ink` border, `panel` fill, `Role::Ui`, painted ▾ (don’t rely on the glyph) | “Hex ▾”, “Words ▾”, “Decimal (signed) ▾” |
| `chip(ui, text, ChipTone)` | tones: **Off** 1 px `cell_border`/`panel`; **On** 2 px `accent`/`field`; **Alert** 2 px `error`/`error_bg`, text `error`; **Selected** `ink` fill, `on_accent` text; **Outline** 1 px `ink` | jump chips, CP0 bit chips, FCC flags, Messages filters, segmented toggles |
| `seg_toggle(ui, &mut v, [(V, "Single"), (V, "Double (pairs)")])` | chips side by side, selected = Selected tone | FPU format |
| `notice_strip(ui, Tone, text, tail)` | 4 px left bar in tone colour, tone bg, 600 text in tone colour, right `tail` in `muted` 400 | Memory/Registers “Pause the program to edit …” |
| `banner(ui, Tone, text_job)` | 4 px left bar, tone bg, padding 5×10, `Role::Ui` 12/17, fg = tone ink | CP0 and Stack banners |
| `text_field(ui, &mut String, FieldState)` | 24 px high, padding 0×6/8; states **Normal** 1 px `border`; **Focus** 2 px `accent` + focus ring; **Error** 2 px `error`; **Warn** 2 px `warn`; **Waiting** 2 px `label`; **Disabled** 1 px `cell_border`, `raised` fill, `disabled` text | Go to, filters, console input, edit popover |
| `link(ui, text)` | `accent`, underline on hover (always underlined for Messages locations) | Messages locations, “Save output…”, “Show the base case”, “skip ▸” |

egui notes: build these on `egui::Frame` + `ui.allocate_exact_size` + painter; `TextEdit::frame(false)`
inside a painted rect gives full control of border width/colour per state.

### 1.4 Dock chrome contract (contract **C-DOCK**, shell area)

* **Tab bar**: bottom dock 36 px, console dock 32 px; inner padding 0×8; tab buttons padding 0×9
  (bottom) / 0×10 (console), `Role::Tab`; active `ink` + `tab_bar` underline; inactive `muted`;
  1 px `rule` under the bar; dock outlined with `frame`. If one `DockArea` cannot have two tab-bar
  heights, the shell may use one DockArea per stage region.
* **Dynamic titles**: `TabViewer::id` stays `("mips-tab", tab)` (app.rs:1934) so titles may change every
  frame. Titles come from each panel’s `tab_status()` (§2.2).
* **Trailing slot**: the shell draws, right-aligned in the tab-bar strip of the leaf whose *active* tab is
  ours, whatever the panel paints in `fn tab_bar_trailing(&mut self, ui, cx)` (§2.3). The slot is the
  strip rect from the end of the last tab button to the right edge minus 8 px; if narrower than 80 px it
  is skipped and the panel falls back to an in-panel action row.
* **Notes/toasts**: panels report transient results with `Action::Note(NoteKind, String)` (NoteKind in
  `status_bar.rs:148`) instead of their local notice lines.

---

## 2. Dock structure and tabs

### 2.1 Tab set (contract **C-TABS**; enum owned by shell in `panels/mod.rs`)

| Tab variant | Title | Panel | Status |
|---|---|---|---|
| `Tab::Registers` | Registers | `registers::GprPanel` (32 GPRs + pc/hi/lo) | EXISTS as one tab with Integer/Float/CP0 sub-tabs (registers.rs:212); **RELAYOUT**: sub-tabs become dock tabs |
| `Tab::Fpu` | FPU | `registers::FpuPanel` | **NEW** variant (content EXISTS registers.rs:566) |
| `Tab::Cp0` | CP0 | `registers::Cp0Panel` | **NEW** variant (content EXISTS registers.rs:679) |
| `Tab::Memory` | Memory | `memory::MemoryPanel` (Words/Bytes) | EXISTS; its Stack view mode moves to `Tab::Stack` |
| `Tab::Stack` | Stack | `stack::StackPanel` | **NEW** variant (content EXISTS memory/stack.rs, extended) |
| `Tab::Variables` | Variables | `variables::VariablesPanel` | **NEW** (data labels; model EXISTS symbols/vars.rs) — `Tab::Symbols` (“Labels & Variables”) stays for the Assemble stage |
| `Tab::Console` | Console | `console::ConsolePanel` | EXISTS |
| `Tab::Messages` | Messages · N | `messages::MessagesPanel` | EXISTS |

Default Run-stage grouping: bottom dock `[Registers, Fpu, Cp0, Memory, Stack, Variables]`, console dock
`[Console, Messages]`.

**Layout migration (RBC-16)**: serde loads old `mips.dock` layouts unchanged (new variants are only
added). On first load after upgrade (shell stores a layout version, e.g. `mips.dock.version = 2`):
insert `Fpu` and `Cp0` right after `Registers` in its leaf, `Stack` right after `Memory`, `Variables`
after `Stack`, each only if absent; never re-add tabs on later loads (users may close them). A layout
that fails validation still falls back to `default_layout()` (persist.rs:83). Older binaries reading a
new layout fail to deserialize the unknown variants and fall back to their default — acceptable.

### 2.2 Tab status (titles, badges) — **NEW**

Each panel exposes `fn tab_status(&self, cx: &PanelCtx) -> TabStatus` where
`TabStatus { suffix: Option<String>, tone: Tone }` and `Tone ∈ {Normal, Error, Info, Warn, Muted}`.
The shell renders `title + suffix`; when the tab is **not** active the label colour is the tone colour
(`error`, `accent`, `label`, `muted`), when active it is always `ink`.

| Tab | Suffix | Tone | Condition |
|---|---|---|---|
| CP0 | “ ●” | Error | halted with a `RuntimeError` that has a `cause` (exception without handler), or a repeating exception (`run.last_exception.repeats ≥ STUCK_REPEATS`, §5.4) |
| CP0 | “ ●” | Info | EXL = 1 and PC in .ktext (handler or interrupt being handled) |
| CP0 | “ ◐” | Muted | an interrupt is pending but masked: `(Cause.IP & Status.IM) != 0` and (`IE = 0` or `EXL = 1`), and none of the above |
| Stack | “ ▲” | Warn (`label`) | runaway-recursion banner is showing (§7.4) |
| Messages | “ · N” (+ “ ●” when the log holds ≥ 1 Error entry) | Error when it holds an Error entry, else Normal | N = `log.entries.len()` with thousands separators, e.g. “Messages · 1,284”, “Messages · 2 ●” |
| others | none | Normal | |

Glyph coverage: ● ▲ are in egui’s default fonts; ◐ ◔ ⮩ may not be. Add a unit test using
`fonts.has_glyph`; paint missing ones (◐/◔ as a 9 px circle with a filled sector, ⮩ as “↷”).

### 2.3 Tab-bar trailing items — **NEW** (needs C-DOCK)

| Leaf active tab | Trailing content (right-aligned, gap 6 px) |
|---|---|
| any bottom-dock tab while `run.live` | “● live snapshot” — 11 px, 600, `ok`; tooltip “Values refresh 4× a second while running at max speed. Pause (F6) to edit.” |
| Console | while running: “● LIVE” badge placed right after the tab buttons (padding 1×8, `ok` fill, `on_accent`-white text, 11 px 600); then right-aligned `small_button`s “Load input…”, [“⟳ name” when a file was loaded], “Copy”, “Save…”, “Clear” |
| Messages | “● LIVE” badge while running; right-aligned “Copy all”, “Clear” |

The console actions EXIST in an in-panel toolbar (console.rs:120): **RELAYOUT** into the trailing slot.
The “N lines · N bytes” size label (console.rs:175) moves into the tooltip of “Copy” and “Save…”
(“1,204 lines · 18,233 bytes of output”). Notices (“Console output saved to …”, “Queued 3 lines of input
from …”) become `Action::Note` (Success/Info/Error); the Messages log entries stay as today.

### 2.4 Live snapshot — **NEW** (needs C-RUNINFO)

While the program runs at maximum speed (`run.live == true`), bottom-dock panels refresh their values
only when `run.snapshot_gen` changes (the shell bumps it at most every 250 ms while live, every frame
otherwise). Each panel keeps a cached copy of what it paints (`CpuState` copy for registers; visible
rows for Memory/Stack; summaries for Variables) keyed by `snapshot_gen`. Editing is disabled while
`run.running` (EXISTS: `PanelCtx::can_edit_state`, mod.rs:329).

---

## 3. Registers tab (`Tab::Registers`)

Board: `DockRunBottom` (tab=registers) + states. Code today: `registers.rs:410` (`integer_tab`,
`egui::Grid` with Name/No./Value/second-format columns).

### 3.1 Layout — **RELAYOUT**

```
┌ padding 8 × 12, vertical gap 8 ───────────────────────────────────────────┐
│ [Hex ▾]  changed last step are outlined · double-click a value to edit …  │ ← header row, 12 px
│ ┌$zero   00000000┐┌$at   10010000┐┌$v0   00000001┐┌$v1   00000000┐        │ ← 4-column grid, gap 4
│ │ …                                                                │      │
│ ┌pc      00400068┐┌hi    00000000┐┌lo    00000002┐                        │ ← 9th row: pc, hi, lo
└───────────────────────────────────────────────────────────────────────────┘
```

* **Header row** (flex, gap 10, 12 px): `dropdown_chip` with the format label, then the **note**
  (`Role::Ui`, `muted`, single line, ellipsis).
* **Grid**: `repeat(cols, 1fr)`, gap 4 px. Order row-major by register number: `$zero $at $v0 $v1 / $a0
  … $a3 / $t0 … $t3 / $t4 … $t7 / $s0 … $s3 / $s4 … $s7 / $t8 $t9 $k0 $k1 / $gp $sp $fp $ra / pc hi lo`.
  Names follow `settings.reg_names` (EXISTS: `gpr_name`).
* **Cell**: flex space-between, gap 4, padding 3×6, `Role::Values` font, `white-space: nowrap`.
  Name left (`muted`), value right (`ink`; `$zero` value in `disabled`).
* **Column count** (NEW rule): `cols = clamp(floor((avail_w + 4) / (min_cell_w + 4)), 1, 4)`; at the
  1024 px layout (dock 400 px) this gives 3. `min_cell_w` = widest name + 4 + widest value text of the
  current format + 14 (padding+border) measured at the **minimum** font 10 px.
* **Font shrink** (NEW rule): use 12 px; if the widest name+value does not fit the cell, try 11, then 10.
  Never wrap or clip values. Binary (39 chars) therefore lands at 1 column.
* **Value text** per format (NEW, compact like Memory): Hex `00400068` (no `0x`, as
  `memory::model::word_cell_text`), Decimal (signed) `-2147483648`, Unsigned, Binary nibble-grouped,
  ASCII 4 chars without quotes, Float `3.1415927`.
* **Format dropdown** labels: Hex · Decimal (signed) · Decimal (unsigned) · Binary · ASCII · Float
  (display labels only; `NumFormat::label` unchanged). Writes `settings.reg_format` (EXISTS
  registers.rs:231). The menu also holds the **Highlight changes** checkbox (EXISTS registers.rs:252,
  `settings.highlight_changes`).
* Removed from view: the **No.** column and the optional **second-format column**
  (`show_secondary`, registers.rs:88). Both values stay available in the hover tooltip (register number
  in the title, every format in the grid — EXISTS `int_tooltip`, registers.rs:903).

### 3.2 Cell states — **NEW** (outline rules) / **RESTYLE**

| State | Border | Fill | Name | Value | When |
|---|---|---|---|---|---|
| normal | 1 px `cell_border` | `panel` | `muted` | `ink` | |
| zero reg | normal | normal | `muted` | `disabled` | `$zero` always |
| changed | `chg_stroke` | `chg_bg` | `chg_name` | `chg_value` | `settings.highlight_changes` and value ≠ `run.prev_cpu` (EXISTS logic registers.rs:456) |
| bad | `chg_stroke` width, `error` colour | `bad_bg` | `error` | `ink` | operand registers of the faulting instruction, and `pc`, when stopped by an exception (§3.4) |
| warn | `chg_stroke` width, `warn` colour | `warn_line_bg` | `warn` | `ink` | divide-by-zero context (RBC-19, optional) |
| hover | add 1 px inner `muted` stroke | | | | pointer over cell |
| selected for edit | 2 px `accent` | | | | while the popover is open for it |

Precedence: bad > warn > changed > normal. Cell corner radius `btn_radius` (0 Light/Phosphor, 4 px Dark).

### 3.3 Header note — **NEW** (TEXT, verbatim)

The note is chosen by the first matching rule:

| Condition | Note |
|---|---|
| no program (`machine.program.is_none()`) | “no program loaded · these are the reset values · assemble (F3) to start” (replaces registers.rs:163) |
| `run.goal` is Step Over in progress | “stepping over · live snapshot, refreshed 4× a second” |
| `run.running` | “editing is off while running” |
| stopped by an exception — see §3.4 | the context note |
| PC in .ktext and EXL = 1 | “pc is in .ktext — your exception handler” |
| program loaded, `stats.instructions == 0` | “fresh after Reset: only $gp, $sp and pc are set · nothing has run” |
| otherwise | “changed last step are outlined · double-click a value to edit while paused” |

### 3.4 Exception context (bad registers + note) — **NEW** (`registers/explain.rs`, pure)

Input: `Status::Halted(Halt::Error(RuntimeError { pc, cause, bad_addr, .. }))` (or the last vectored
exception while paused in the handler is **not** a halt — no bad marks then), the decoded instruction at
`pc`, its source line, `Machine::last_transfer()`, and register values. Output:
`RegContext { note: Option<String>, bad: Vec<RegId>, warn: Vec<RegId> }` (`RegId` = GPR n | Pc | Hi | Lo).
`pc` is always bad when a halt has a cause.

| Cause / pattern | Bad registers | Note template (example from the board) |
|---|---|---|
| Ov (`add/addi/sub`) | rd, rs, rt (or rt, rs for addi) | “{rd} kept 0x{old:08x} ({old}): an add that overflows writes nothing” → “$s2 kept 0x7233f000 (1916006400): an add that overflows writes nothing” (“a sub” for sub) |
| Tr (`teq/tne/tge/…` and immediates) | rs, rt | “{mn} compared {rs} with {rt}: {a} {op} {b}, so it trapped” → “teq compared $t1 with $zero: 0 == 0, so it trapped” (op ∈ == != >= < …; for immediates “with {imm}”) |
| Bp from a `break` written by the user | — | “break changes no registers · its code ({code}) is inside the instruction word” |
| Bp from the `div`/`divu`/`rem` pseudo-instruction’s zero check (the source line at `pc` is a 3-operand `div`/`rem` and the previous word of the expansion is `bne rX, $zero, …`) | rX | “{rX} = 0 is the divisor · the break ran before div, so HI/LO are untouched” |
| AdES/AdEL on a data access, address in .text while self-modifying code is off | base register | “{base} = 0x{addr:08x} points into .text ({label}) · the store was blocked” |
| AdES/AdEL on a misaligned data access | base register | (no note; default note stays) — BadVAddr story is told by CP0 and Memory |
| AdEL on instruction fetch after a `jr`/`jalr` (from `last_transfer`) | the jump register | “{rs} was {target}, so jr {rs} jumped to address {target}” → “$ra was 0, so jr $ra jumped to address 0” (target in decimal when < 16, else 0x…) |
| any other cause | — | default note |
| (RBC-19, optional) last executed `div`/`divu` had a zero divisor and the next `mflo/mfhi` read it | warn: hi, lo, mflo’s rd | “div by {rt} = 0 left HI and LO as they were · mflo copied the old {v}” |

### 3.5 Editing — **RELAYOUT** (inline editor → popover) + **NEW** preview

EXISTS: double-click opens an editor pre-filled with `values::edit_text` (registers.rs:320); Enter
commits via `values::parse_input` and logs “$t1 set to 0x… (n).” (registers.rs:341); Escape cancels;
clicking away commits a valid value or cancels with “Edit cancelled: …”; `$zero` refuses with
“$zero is hard-wired to 0 and cannot be changed.”; running refuses with “Pause the program to edit
registers.”; PC edits warn about alignment/reserved memory. Keep all of it.

New presentation (board `EdgeRunBottomRegisters`):

* **Popover** (`egui::Area`, `Order::Foreground`, anchored 4 px below the edited cell, left-aligned to
  it, clamped inside the dock), width 270 px, `panel` fill, 2 px border (`accent` valid / `error`
  invalid), `shadow_pop`, padding 8×10, vertical gap 6, 12 px.
  * Row 1: bold mono “{name} =” (e.g. “$t1 =”) + `text_field` (flex, 24 px, Mono 12, state Focus or
    Error).
  * Row 2 (NEW): valid → live preview in `ok`: “= 0x0000002a · signed 42 · unsigned 42” (same wording
    style as the Memory card); invalid → the parser error in `error`.
  * Row 3 (`muted`): “Enter saves · Esc cancels · Back undoes the change” — the last clause only when
    edit undo is available (RBC-01 and `history_limit > 0`); otherwise “Enter saves · Esc cancels”.
* Validation runs on every keystroke for the preview; the error text shown is the one
  `values::parse_input` returns (board sample “0x1g” isn’t a number. Try 42, -7, 0x2a, 0b101 or 'A'. —
  see Open questions for the wording difference).
* Double-clicking while running shows `notice_strip(Error, "Pause the program to edit registers.",
  "F6 pauses")` above the grid for 6 s (replaces the local notice line, registers.rs:257). Other
  success messages go to `Action::Note(Success, msg)` and the Messages log (EXISTS).
* Undo (NEW, RBC-01): commits go through `Machine::edit_register(...)` so F8 (Step Back) undoes the edit
  before undoing instructions.

### 3.6 Interactions — EXISTS unless noted

| Gesture | Effect |
|---|---|
| hover cell | tooltip: title “{name}  (register {i})”, role/usage, every format, bytes, pointer description, “Changed in the last step / run (was …)” (registers.rs:903) |
| click name part | open the register’s Reference page (`Action::ShowReference`, registers.rs:444) |
| double-click value | edit popover |
| right-click | Edit value · Copy 0x… · Copy n · Show in Memory · Show in Text Segment (registers.rs:526) — add **Show in Stack** when the value is inside the stack segment (NEW) |
| keyboard | Enter/Esc in popover; F-keys stay global |

---

## 4. FPU tab (`Tab::Fpu`)

Board: `DockRunBottomFpu`, `EdgeRunBottomFpu`. Code today: registers.rs:566 (`float_tab`).

### 4.1 Layout — **RELAYOUT**

* Padding 8×12, gap 6.
* **Header row** (12 px, gap 10): `seg_toggle` “Single” | “Double (pairs)” (NEW, replaces the third
  “Double (pair)” column), then note `muted` “raw bits + value · long values end in …, full value on
  hover”. The toggle persists in egui memory (`insert_persisted`, like `memory_double_format`,
  memory.rs:60).
* **Table**: two columns (column gap 14 px), each a list of 16 rows; left `$f0…$f15`, right
  `$f16…$f31`. Row grid `40 px name | 76 px hex | 1fr value (right-aligned, ellipsis)`,
  `Role::ValuesSmall` 11.5 px, line height 17.5 px. Name `muted`, hex `ink`, value `ink`.
* **Condition flags** row pinned to the bottom (`margin-top: auto`): bold 12 px “Condition flags”, then 8
  chips “0”…“7”; set flags read “0 ✓” in On tone (2 px `accent`, `field`), clear flags Off tone (1 px
  `border`, `panel`). Chip padding 1×6, mono.

### 4.2 Values — **NEW** annotations

| Bits | Single mode value text | Colour |
|---|---|---|
| 0x7fc00000 | “NaN (0/0)” | `warn` |
| other NaN | “NaN” | `warn` |
| 0x7f800000 / 0xff800000 | “+Infinity” / “-Infinity” | `warn` |
| 0x80000000 | “-0.0” | `ink` |
| denormal | “{value} (denormal)”, e.g. “1.4e-45 (denormal)” | `warn` |
| 0x7f7fffff | “3.4028235e38 (max)” | `ink` |
| other | `format::float_text` | `ink` |

Double mode: even rows show the pair’s double (`format::double_text`, same annotations with the f64
limits); odd rows show “↑ high half of $f{n-1}” in `muted`. Long values end in “…”; the full value is in
the tooltip (EXISTS tooltips registers.rs:622 / 655).

Changed rows (`bits ≠ prev`): row fill `hi_bg` plus a 2 px `label` left inset bar (non-colour cue);
text on it uses `chg_value` (Phosphor inversion).

### 4.3 Interactions — EXISTS

Double-click hex → edit raw bits (`RegKey::FprBits`); double-click value → edit float (Single) or double
(Double mode, even rows only; odd rows edit the pair’s double too). Same popover as §3.5 with the parsers
`parse_f32_input` / `parse_f64_input`. Click a flag chip toggles it while paused and logs “FPU condition
flag {n} set to {0|1}.” (registers.rs:603); disabled while running (tooltip “Pause the program to change
flags.”). Name click → Reference.

---

## 5. CP0 tab (`Tab::Cp0`)

Board: `DockRunBottomCp0`, `EdgeRunBottomCp0`, WbRun states exception/handler/interrupt/stuck/badjump/
overflow/trap/brk/divzero/textstore/divraw. Code today: registers.rs:679 (grid + `ui.group` bit chips).

### 5.1 Layout — **RELAYOUT**

* Padding 8×12, gap 6, overflow hidden (scroll vertically if the dock is short).
* Optional **banner** (`banner`, 12/17): tone per state (§5.3).
* Four **cards** in this order: Status ($12), Cause ($13), EPC ($14), BadVAddr ($8). Card: 1 px
  `border`, `panel`, padding 5×10. Hot card: 2 px `error`, fill `bad_bg`, value weight 700.
  * Header (baseline aligned, gap 8): name `Role::CardTitle` 13 px bold; register number 11 px `muted`
    (“$12”); value right-aligned Mono 13 “0x0000ff11” (always hex with `0x`).
  * Chips row (wrap, gap 4, mono 11, padding 0×6, margin-top 3): see §5.2.
  * Note line (11.5 px, `body`, margin-top 2): see §5.3.
* **Footer** (NEW, keeps the handler sentence of registers.rs:731): 11.5 px `muted`: with a handler
  “Exception handler at 0x80000180 (.ktext): exceptions jump there; eret returns to EPC.”, else
  “No .ktext handler: an exception stops the program with an error message; interrupts are ignored.”
  Hidden when a banner already says the same.

### 5.2 Chips — **RELAYOUT** of `bit_chips` (registers.rs:811)

| Card | Chips (label format) | Tone | Click |
|---|---|---|---|
| Status | “IE {b}”, “EXL {b}”, “UM {b}”, “IM7..0 = {hex2}” | On when bit = 1 / any IM set; Off otherwise; Alert: EXL when stopped by an exception without handler, IE when an interrupt is pending but IE = 0 | IE/EXL/UM toggle while paused (EXISTS); IM chip opens a popover with eight toggles IM7…IM0 named by `model::interrupt_line_name` (RELAYOUT of the per-bit chips) |
| Cause | “BD {b}”, then “IP7..0 = {hex2}” — or, when exactly one line is pending, “IP{n} (bit {8+n}) = 1 · {line name}” (e.g. “IP0 (bit 8) = 1 · keyboard”), then “ExcCode {n} · {mnemonic}” (e.g. “ExcCode 5 · AdES”, “ExcCode 0 · Int”) | IP On when ≠ 0; ExcCode On after any exception, Alert when the program stopped on it or it repeats (stuck) | BD toggles; IP read-only with `MIRRORED_IP_HINT` tooltip (EXISTS registers.rs:869); ExcCode tooltip = `model::exc_code_text` |
| EPC | “was 0x{epc_at_entry}” (On) when EPC ≠ the EPC recorded when the exception was taken (handler moved it); “unchanged ✕” (Alert) in the stuck state | | none |
| BadVAddr | none | | none |

Tooltips keep the old explanatory lines: “Unmasked interrupt lines (IM = 1): …”, “Pending interrupt
lines (IP = 1): …” (registers.rs:706/717) and the per-field meaning lines (`meaning_line`).

### 5.3 States: banners and notes — **NEW** (TEXT verbatim; `registers/cp0_notes.rs`, pure)

Templates take values from the machine; examples below are the board texts.

**Default** (no exception taken: EXL = 0, ExcCode = 0, EPC = 0): no banner.
Status “Interrupts enabled; not handling an exception.” (IE = 1, EXL = 0) — IE = 0 variant: “IE = 0:
interrupts are off.” · Cause “Set when an exception happens — also after a crash, so you can see why.” ·
EPC “Address of the instruction that caused the last exception.” · BadVAddr “The bad address of the last
address error (read-only).”

**Stopped by an exception, no handler** (Halted(Error) with a cause): banner Error (`error_bg`, bar
`error`, fg `error_ink`): “No exception handler (.ktext) in this program, so the exception stopped it. CP0
still records why, as MARS does.” Status hot, EXL chip Alert, note “EXL = 1: set as if entering a
handler, then the program stopped.” Cause hot, ExcCode Alert. EPC hot. BadVAddr hot only for address
errors.

| Cause | Cause note | EPC note | BadVAddr note |
|---|---|---|---|
| AdES misaligned | “Address error on store — the address wasn’t a multiple of 4.” (“…on load…” for AdEL; “2” for halfwords) | “line {n} · {source} — the instruction that faulted.” | “{base} + {off} = 0x{base_val:08x} + {off} → ends in …{last hex digit}, not a multiple of 4.” |
| AdES into .text (self-modifying off) | “Address error on store: .text is read-only while Self-modifying code is off.” | “line {n} · {source} — nothing was written.” | “{label}’s first instruction — the address the store tried to write.” (or “inside {label}+{off} — …”) |
| AdEL instruction fetch | “Address error on load — instruction fetches count as loads.” | “The bad PC itself — there is nothing to return to.” | “The address the fetch tried to read.” |
| Ov | “Arithmetic overflow: {a} + {b} = {sum} needs 33 bits.” (“−” for sub) | “line {n} · {source} — the instruction that overflowed.” | “Not used by overflow (unchanged).” |
| Tr | “Trap: the condition of {mn} was true ({a} {op} {b}).” | “line {n} · {source} — the trap that fired.” | “Not used by traps (unchanged).” |
| Bp (user break) | “Breakpoint exception from a break instruction (code {code}).” | “line {n} · break {code} — at {nearest label}.” | “Not used by break (unchanged).” |
| Bp (div pseudo zero check) | “Bp, not a divide error: the div pseudo-instruction checks the divisor and runs break.” | “line {n} · the break inside {source} ({k}th of its {m} words).” | “Not used by break (unchanged).” |
| Sys / RI / other | `exc_code_text` description | “line {n} · {source} — the instruction that faulted.” | “Not used by {mnemonic} (unchanged).” |

**Handler running** (EXL = 1, PC in .ktext, cause ≠ Int): banner Info (`info_bg`, bar `info_line`, fg
`info_ink`): “Your .ktext handler is running. EXL stays 1 until eret jumps back to EPC.” Status note
“EXL = 1 while handling — interrupts wait.” Cause: ExcCode On, note “{description} from {mnemonic} on
line {n}.” (“Arithmetic overflow from add on line 18.”). EPC: “was 0x…” chip when moved, note “Your
handler added {k}, so eret resumes after the {mnemonic}.” when moved by +4, else “eret will return to
line {n} · {source}.” BadVAddr “Not used by {cause word}.” (“Not used by overflow.”)

**Interrupt being handled** (ExcCode 0 with an IP line, PC in .ktext): banner Info: “A key arrived:
keyboard interrupt (IP0, Cause bit 8) → jumped to 0x80000180 between two instructions.” (“A key
arrived:” only for the keyboard line; other lines: “{Line name} interrupt (IP{n}, Cause bit {8+n}) →
…”). Status note “EXL = 1, so a second key waits until eret.” Cause: IP chip On (single-line form),
ExcCode On; note “ExcCode 0 means interrupt, not an error. Reading 0xffff0004 clears it.” (keyboard) EPC
“line {n} — the instruction that runs next. Interrupts don’t need +4.” BadVAddr “Not used by
interrupts.”

**Stuck** (same exception at the same EPC repeated ≥ `STUCK_REPEATS` = 1,000 —
`run.last_exception.repeats`): banner Error: “Same exception 1,000 times: eret returns to the add that
overflows, so it fires again.” (count grouped, mnemonic from EPC; “…to the {mn} that {verb}s…”). Status
note “In the handler again (pass 1,000).” Cause hot, ExcCode Alert, note “{Cause word} — again.”
(“Overflow — again.”). EPC hot, chip “unchanged ✕”, note “Still the add on line 18. Add 4 to EPC before
eret to skip it.” BadVAddr “Not used by overflow.”

**Interrupt pending but masked** (edge): banner warn-label (`hi_bg`, bar `label`, fg `hi_ink`):
“Keyboard interrupt is pending (IP0, Cause bit 8) but your code turned interrupts off (IE = 0), so it
will wait.” Status: IE chip Alert “IE 0”, note “IE = 0 — set by “mtc0 $t0, $12” on line 1,210.” when the
last `mtc0 …, $12` is found in the execution trace (`machine.trace`), else “IE = 0: interrupts are off.”
Cause: IP chip On, note “An interrupt is waiting; it is taken as soon as IE = 1.” EPC (if ≠ 0) “From the
previous exception (line {n}).” BadVAddr “No address error yet.” when 0.

**Divide by zero without exception** (RBC-19, optional): banner Warn (`warn_bg`, bar `warn`, fg
`warn_ink`): “Nothing here changed: dividing by zero with the div instruction raises no exception (as
in MARS). Only HI and LO tell the story.”

### 5.4 Interactions — EXISTS

Double-click a card value → popover editor (`RegKey::Cp0`, any NumFormat via the parser; the value
display itself is always hex). Name click → Reference (`model::cp0_reference`). Right-click value → the
same menu as GPR values. Chip toggles log “{Reg}.{FIELD} set to {v} ({Reg} = 0x…).”

---

## 6. Memory tab (`Tab::Memory`)

Boards: `DockRunBottomMemory`, `EdgeRunBottomMemory`, `DockRunBottomMemEdit/MemEditBad/MemDouble/
MemDoubleBad/MemRunning`, WbRun exception. Code today: memory.rs (toolbar 217–342, editing 456–537),
memory/grid.rs (virtual table 136, columns 231, rows 324–665), memory/model.rs.

### 6.1 Layout — **RELAYOUT**

Padding 8×12, gap 6, overflow hidden. Top to bottom:

1. **Jump chips** (wrap, gap 4, 11 px, chip padding 2×7, 1 px `ink` border): “.data”, “.extern/$gp”,
   “heap”, “$sp”, “.text”, “.kdata”, “MMIO”, plus “.ktext” **only when the program has .ktext code**
   (the board drops it; keeping it conditionally preserves the feature). Selected chip: `ink` fill,
   `on_accent` text, label gets “ ✓” (“$sp ✓”). Selection rule EXISTS (memory.rs:331: segment of the top
   row; register chips when the view follows that register). “.extern/$gp” merges the old “.extern” and
   “$gp” chips: it jumps to `$gp`; tooltip names both (“The .extern area (0x10000000), reached through
   $gp = 0x10008000 with 16-bit offsets.”). Tooltips EXIST (memory.rs:280–329).
2. **Go to row** (flex, gap 6, 12 px): label “Go to” (600) · `text_field` 120×24 Mono 12 · `dropdown_chip`
   unit (“Words ▾”: Words, Bytes — RELAYOUT of the mode buttons; Stack mode moves to the Stack tab) ·
   `dropdown_chip` format (“Hex ▾”, choices EXIST `format_choices`, memory.rs:88, incl. Double) ·
   right-aligned **note**:
   * default: “◀ page ▶” — ◀ and ▶ are buttons (page up/down; EXISTS memory.rs:267), “page” `muted`;
   * Double format: “8 bytes per value · low word first” (`muted`);
   * running: “● live snapshot” (`ok`); the field border becomes 1 px `cell_border`;
   * go-to error: short error in `error`, e.g. “✕ needs 8 hex digits or fewer”, field state Error; full
     message in the tooltip (NEW, §6.6).
3. **Notice strip** (only after a blocked edit while running, 6 s): `notice_strip(Error, "Pause the
   program to edit memory.", "F6 pauses")`.
4. **Table** (flex 1, virtualised) — §6.2.
5. **Edit card** (only while editing) — §6.4.
6. **Footer** (11.5 px `muted`, one line, ellipsis, `margin-top: auto`) — §6.5.

The Notes column (labels, “◀$sp”, grid.rs:389) is shown only when the dock is wider than the base
layout needs (≥ 640 px at 100 %); otherwise labels are in tooltips and the label corner mark
(grid.rs:216) — feature kept, space given back at 560 px.

### 6.2 Table variants

All variants: header row and rows at `Role::ValuesSmall` (11.5 px, line height 21 px); header text
`muted`, lowercase. Virtualisation EXISTS (`virtual_table`, grid.rs:136: sticky header, only visible rows
read with `peek_*`, 1 MiB window, `Nav::memory_view` published). Keep it.

**Words, Hex/Decimal/Unsigned/ASCII/Float** (default): columns `76 px address | 4 × 1fr | 112 px ascii`.
Header “address +0 +4 +8 +c ascii”. Address `muted`; the row containing `$sp` gets prefix “▸”
(“▸7fffeff4”) and row fill `raised`. Word text `word_cell_text` (EXISTS, no `0x`). Floats/decimals
right-aligned inside their cell (EXISTS `right_aligned`). If four cells at the format’s width
(`word_cell_chars`) don’t fit: first hide the ascii column (still in tooltips), then fall back to
horizontal scroll (EXISTS min-width logic).

**Words, Double**: `76 px | 2 × 1fr | 112 px`, header “address +0 (double) +8 (double) ascii”, values
left-aligned with 8 px right margin, ellipsis.

**Bytes**: EXISTS layout (16 cells, gap after 8) restyled with the same header style (“+0 … +f”).

**Words, Binary** (NEW, board `EdgeRunBottomMemory`): one word per row — `82 px address | 1fr bits |
90 px “as int” (right)`; header “address”, “binary · one word per row”, “as int”. Bits byte-grouped
“01110101 01100011 01100101 01010010” (letter-spacing ≈ 0.02 em). **Gap rows**: a run of ≥ 16 zero
words, or unmapped pages (`Memory::is_mapped`), collapses into one row: margin 2×0, padding 0×8, 1 px
dashed `border`, fill `canvas`, Sans 11.5 `muted`: “⋯ 16,380 words of zeros (0x1001000c – 0x10019ffc)” /
“⋯ 1.75 GB not in use (heap end → stack)”, right link “skip ▸” (`accent`) which scrolls past the gap.
The row model (visible rows + gaps) is cached per (`window_base`, `mem.generation()`), rebuilt lazily.

### 6.3 Cell states

| State | Look | When |
|---|---|---|
| normal | `ink` text (zero values `muted`, EXISTS `value_color`) | |
| written recently | fill `hi_bg`, text weight 700 + 1 px `label` inner outline, text `chg_value` | `fd.written(a)` (EXISTS grid.rs:100) |
| PC word in .text | fill `field` (was `current_line_bg`) | EXISTS grid.rs:459 |
| selected | 2 px `accent` outer outline (was `pc_marker`) | go-to target / last clicked (EXISTS) |
| BadVAddr (NEW) | 2 px `error` outline, text `error`, weight 700 | halted with AdEL/AdES and the cell contains `bad_addr` (the second word too when the access straddles) |
| blocked edit (NEW) | 2 px **dashed** `error` outline | the cell double-clicked while running, while the notice strip shows |
| editing | `input_bg` fill, 2 px `accent` (valid) / `error` (invalid) outline, weight 600, caret | §6.4 |
| label start | small triangle in `label` (EXISTS grid.rs:216) | |
| `$fp`/`$gp` pointers | no outlines any more (the coloured pointer outlines, grid.rs:427, are dropped); named in the tooltip and Notes column | |

### 6.4 Editing — **NEW** edit card (board MemEdit*); behaviour EXISTS memory.rs:456–537

The cell turns into the inline text field (EXISTS `show_inline_editor` over the cell rect). Below the
table an **edit card** appears: 2 px border (`accent` valid / `error` invalid), `panel`, `shadow_pop`,
padding 6×10, 12/17 px, gap 3:

* Line 1 (flex, gap 8, baseline): bold “Editing word 0x10010060” (“Editing byte …”, “Editing double
  …”) · Mono 11.5 `muted` where-text “results+8 · Hex” (`nearest_label` + offset, then format label;
  omitted label part when none) · right `muted` “Enter = apply, Esc = cancel.”
* Line 2 (600): valid → `ok` “Preview: 2 → 0x00000002 · signed 2 · unsigned 2” (Double: “Preview: 2.5 →
  0x4004000000000000 · low word 0x00000000, high word 0x40040000”; Byte: “Preview: -2 → 0xfe · signed -2
  · unsigned 254”); invalid → `error` parser message, verbatim from `values` (e.g.
  “'5000000000' does not fit in 32 bits (allowed: -2147483648 to 4294967295, or up to 0xffffffff).”,
  “'2,5' is not a number. Type a double such as 1.5, -2e-3, inf or nan.”).
* Line 3 (11.5 `muted`): valid → “On Enter, Messages logs: “{exact log line}”” (the line `commit_edit`
  would push, memory.rs:496/503/512); invalid word/byte → “Enter keeps the editor open until the value
  fits · clicking away cancels with “Edit cancelled: …””; invalid double → “Use a dot for decimals · 0x…
  (up to 16 hex digits) sets the raw 64-bit pattern”.

Commit/cancel semantics are unchanged; commits go through `Machine::edit_memory(...)` (RBC-01) so Step
Back undoes them. Double-click while running → no editor; notice strip + dashed outline (§6.1/6.3).

### 6.5 Footer texts (TEXT, verbatim where from the boards)

| Condition | Footer |
|---|---|
| default (Words) | “outlined = written recently · ▸ marks $sp · hover a word for int / float / ASCII / instruction · double-click to edit” |
| Bytes | “outlined = written recently · ▸ marks $sp · hover a byte for its values · double-click to edit” |
| Binary | “Binary doesn’t fit 4 across, so it drops to one word per row. Long empty stretches collapse into one row.” |
| Double | “8 bytes per value, low word first · hover a value for its two words · double-click to edit”; when the hovered double is a denormal made of two small ints: “{addr} holds two ints ({lo}, {hi}) — read as one double they make a tiny denormal” |
| editing | “double-click a word to edit · Enter applies · Esc cancels” |
| running | “running: a live snapshot · double-click shows the notice above, not an editor” |
| halted with AdEL/AdES and the bad word visible | “red = BadVAddr 0x7fffeffa straddles two words · word stores must start at an address ending in 0, 4, 8 or c” (“is not aligned” when it does not straddle; “halfword … an even address” for halfword accesses; access width from the instruction at EPC) |

### 6.6 Go to — EXISTS (`resolve_target`, model.rs:278) + **NEW** short errors and segment names

Accepts addresses, labels, registers, `pc` and ±offsets (EXISTS); NEW: segment names `.data .text .ktext
.kdata .extern heap mmio` (case-insensitive) resolve to their bases, so chips can write their label into
the field. Clicking a chip writes its label into the field (“$sp”, “.data”). Errors return
`GotoError { short, long }`:

| Case | short (shown in the note, prefixed “✕ ”) | long (tooltip) |
|---|---|---|
| hex with more than 8 digits | “needs 8 hex digits or fewer” | existing “Could not understand …” text |
| unknown label | “no label named '{t}'” | “There is no label named '{t}'. Label names are case-sensitive.” |
| no program | “assemble first (F3)” | existing text |
| bad register | “not a register” | existing text |
| register without `$` | “did you mean ${t}?” | existing text |
| bad offset | “bad offset '{o}'” | existing text |
| other | “not an address, label or $register” | existing text |

### 6.7 Interactions — EXISTS

Hover word/byte/double → tooltips (grid.rs:727, 565, 800); click selects; double-click edits; right-click
menus (Edit · Copy address · Copy value · Follow pointer · Show in Text Segment; grid.rs:668); PageUp /
PageDown page while the pointer is over the table and no text field has focus (memory.rs:434);
`Nav::memory_addr` jumps (memory.rs:183); `Nav::memory_view` published every frame (grid.rs:320).

---

## 7. Stack tab (`Tab::Stack`)

Boards: `DockRunBottomStack`, `EdgeRunBottomStack`, WbRun exception (tab stack). Code today:
memory/stack.rs (word list from `$sp` with offsets, `$fp` frame shading, notes, “Free space below $sp”
toggle, editing), model.rs:335 (`stack_layout`). **NEW** panel `panels/stack.rs` (+ `stack/frames.rs`,
`stack/rows.rs`) built on the shared table/edit infrastructure (RBC-03) and the core call stack (RBC-01).

### 7.1 Layout

Padding 8×12, gap 6:

1. Optional **runaway banner** (§7.4).
2. **Note** (12 px `muted`): “Words from $sp upward, grouped into call frames” (or “Newest frames first ·
   repeated frames fold” when any fold row exists). Right side (NEW, keeps the old toggle stack.rs:80):
   checkbox “free space below $sp” 11.5 px.
3. **Table** (virtualised, `Role::Values` 12 px, line height 22 px): columns `70 px offset | 92 px address
   | 92 px word | 1fr meaning`. No header row (board has none).
   * offset “$sp+0”, “$sp+4” … in `hi_ink`, weight 600; when > 9,999 “$sp+…” (exact in tooltip);
     rows below `$sp` (free space) “$sp-4” in `muted`.
   * address `muted`, 8 hex digits.
   * word `ink`, `word_cell_text` in `settings.mem_format` (Hex default); “—” when unreadable
     (misaligned `$sp`, §7.5).
   * meaning: Sans 12 px, ellipsis; colour `ink`, `faint` for dim rows (`muted` when the row is tinted),
     `accent` for fold rows.
4. **Footer** (11.5 px `muted`, ellipsis): §7.6.

### 7.2 Row model (`stack/rows.rs`, pure, unit-tested)

Built from `$sp` (word-aligned unless §7.5) up to `SP_INIT` (or `$fp` if higher, EXISTS
`stack_layout`), optionally preceded by 8 free words. Each row gets an **owner frame**:

* Frames come from `Machine::call_stack()` (oldest → newest, RBC-01). Frame *k*’s words are
  `[sp_at_call(k+1), sp_at_call(k))` (newest frame: `[$sp, sp_at_call(newest))`); words at or above
  `sp_at_call(0)` belong to **main** (the entry function: label at the program entry, else “main”).
* Without a call stack (e.g. code that never used `jal`), fall back to the `$fp` frame of today
  (stack.rs:50) and plain notes.
* The first (lowest-address) row of every owner group gets a 2 px `ink` top rule (frame width from
  `frame`); the group name is prefixed to the meaning of its rows: “fact(2) · …”.
* **Frame name**: callee label (`nearest_label(entry)`), plus “({a0})” with `$a0` at call time (signed
  decimal) when the callee reads `$a0` before writing it in its first 16 instructions (static scan).
  Tooltip lists `$a0…$a3` at call time and the call site (“called from line 39: jal fact”).
* **Slot description** (meaning after the prefix):
  * saved register: the callee’s prologue (first basic block from `entry`) is scanned for
    `addi/addiu $sp,$sp,-k` and `sw rX, off($sp)` (also `sdc1`/`swc1`) → “saved $ra → main+56 (after jal
    fact)” for code pointers (`describe_pointer` + “(after {disassembly of the linking instruction at
    value−4 / value−8 with delay slots})”), “saved $a0 = 2” for others (signed decimal);
  * otherwise EXISTS notes: “→ code: …”, “→ stack (saved $fp?)”, “→ data: label”, “free”;
  * the `SP_INIT` word: “initial $sp (main has no frame)” when main’s group is just this word, else
    “initial $sp · main”;
  * **access marker** (NEW): if the instruction at PC is a load/store whose address (base + imm) falls in
    the row, append “  ← {mn} reads this” / “  ← {mn} writes here” and fill the row `hi_bg` (“hot”).
* **Dim rows**: words outside any active frame’s saved slots in main → meaning `faint`.
* **Folding**: consecutive frames with the same entry and the same `$a0…$a3` (≥ 3 in a row) keep the
  newest expanded and collapse the rest into one row: fill `canvas`, 1 px dashed `border` top rule,
  meaning in `accent`: “▸ 31,199 more msort frames, all (a0=0, a1=0) — 499,184 bytes” (args listed are
  the ones the callee reads). Click toggles “▾ …” expanded (expanded state per fold, reset when the call
  stack shrinks below it).

The row model is cached by (`snapshot_gen`, `$sp`, call-stack length, `mem.generation()`); building it
for 31 k frames must stay under 5 ms (bench test).

### 7.3 Interactions

EXISTS (move from stack.rs): word double-click edits (shared edit card, §6.4); right-click word menu;
tooltips with “Offset from $sp/$fp”; PageUp/PageDown. NEW: click a frame’s first row → `GotoSource` of
the call site; “Show in Memory” in the context menu; Memory’s `$sp` chip no longer switches modes (it just
jumps).

### 7.4 Runaway recursion banner — NEW

Shown when the call stack is ≥ 1,000 frames deep and ≥ 95 % of the newest 1,000 frames have the same
entry and arguments. Banner warn-label (`hi_bg`, 4 px `label` bar, `hi_ink`, 12/17):
“**Possible runaway recursion** — 31,201 frames of msort, 0.5 MB deep, and lo/hi never change. Show the
base case” — template: “**Possible runaway recursion** — {depth} frames of {name}, {size} deep, and {args}
never change.” where `{args}` is the read argument registers joined with “/” (“$a0/$a1”) or “its
arguments”; size “0.5 MB” (1 decimal MB ≥ 1 MB, “{n} KB”, “{n} bytes”). The trailing link “Show the base
case” (underlined) goes to the source line of the first conditional branch in the function (scan from
`entry` until `jr $ra`); if none is found the link reads “Show {name} in the code” and goes to the entry
line. Tab badge “Stack ▲” (§2.2).

### 7.5 Exception states

`$sp` not a multiple of 4 (board WbRun exception): rows start at the exact `$sp` and step by 4 until the
next row would pass the first aligned word of the owner frame’s top; the word column shows “—”, meanings
“$sp is misaligned (ends in 6) — every word access here faults” (first row) and, for the row containing
BadVAddr, “← sw $ra tried to write here (BadVAddr)”; both rows hot. Then aligned rows continue
(“initial $sp · main”).

### 7.6 Footer (TEXT)

* default: “$sp = 7fffeff4 · $fp = 0 (not used by this program) · frames: main → fact(2)” — “$fp = {hex}”
  when non-zero; the frame chain lists at most 4 names, eliding the middle with “… →” and folding repeats
  as “msort ×31,201”.
* runaway / deep stacks (> 64 KB used): “$sp = 7ff851cc · 0.5 MB used · heap ends at 10040000 (still far
  away)” — “({n} MB left)” when the gap to `sys.heap_ptr` is under 64 MB.
* misaligned `$sp`: “$sp = 7fffeff6 · line 30 subtracted 6 instead of 8” when the last `$sp`-writing
  instruction is found in `machine.trace` (k rounded up to a multiple of 4), else “$sp = 7fffeff6 · not a
  multiple of 4”.

Empty states: no program “Assemble and run the program to see its stack.”; nothing pushed yet (`$sp =
SP_INIT`, no frames): the single `SP_INIT` row plus footer.

---

## 8. Variables tab (`Tab::Variables`)

Boards: `DockRunBottomVariables`, `EdgeRunBottomVariables`, `WinContextMenus` (right menu). Model EXISTS:
`symbols/vars.rs` (`variables` :114, `summary` :238, `elements` :310, `any_written` :378). The Assemble
stage keeps `SymbolsPanel` (“Labels & Variables”); this is a **NEW** run-stage panel
`panels/variables.rs`.

### 8.1 Layout

Padding 8×12, gap 6:

1. **Filter row** (12 px, gap 8): `text_field` 160×24 Sans 12, placeholder “Filter labels…” (same matching
   as `SymbolsPanel`: name contains, `0x…` address, `.directive`), then note `muted` ellipsis: “data labels
   shown as declared · values are live” — or “{total} labels · showing {n}” when filtered/limited (“61
   labels · showing 7”).
2. **Table** (virtualised when > 200 rows): columns `100 px name | 88 px type | 1fr value | 68 px address`,
   12 px, row height 24 px, each row with a 1 px dashed `dashed` top rule. Header “name type value address”
   Sans 600 `muted`.
   * name: Mono, `label`, 600, ellipsis, padding-right 6;
   * type: Mono, `ink`, ellipsis (`Variable::type_text`: “.asciiz”, “.word ×13”, “.space 64”);
   * value: Mono, ellipsis, padding-right 6; fill `hi_bg` when changed in the last step (EXISTS
     `any_written`); colour `warn` for warning values (§8.2), else `ink`;
   * address: Mono `muted`, 8 hex digits.
3. **Footer** (11.5 `muted`): “click a row to open it in Memory · arrays expand ▸”.

### 8.2 Value text — NEW `vars::run_summary(v, peek, symbols, max_chars) -> RunValue { text, tone, tokens }`

Additive to `vars.rs` (the Assemble stage keeps `summary`). `max_chars` = value column width / char
width.

| Kind | Text | Tone |
|---|---|---|
| word/half/byte/float/double ×1 | element text (EXISTS `element_text`), e.g. “3.1415927”, “→msg” for label pointers | `warn` for NaN/±Infinity |
| arrays | “[1, 1, 0, 0, 0, …]” — as many as fit, then “, …]”; when count ≥ 100 append “ ({count})” and “ ▸” (“[87, 92, -1, 100, 64, 71, 55, 99, …] (4,096) ▸”) | |
| .asciiz | “"Recursive factorial\n"” (EXISTS escaping); when cut: “"Enter the number … " (74 chars)” | |
| .ascii not followed by a NUL byte | “"ABCD" ⚠ no NUL — print_string would keep reading” | `warn` + row value fill `hi_bg` |
| .space all zero | “64 zero bytes” (TEXT, was “all zero (64 bytes)”) | |
| .space text buffer with control/non-ASCII bytes | “"Ana" NUL BEL "é" — 6 of 32 bytes used” (control bytes as tokens NUL, BEL, ESC …; “used” = up to the last non-zero byte) | `warn` |
| .space text buffer, clean | EXISTS quoted text | |
| .space large, sparse (size > 256, < 10 % non-zero) | “16,384 bytes · 12 non-zero” | |
| .space words/bytes | EXISTS lists | |

Control-byte tokens are painted like the console tokens (§9.3).

### 8.3 Interactions

| Gesture | Effect |
|---|---|
| click row | `Action::ShowInMemory(addr)` (focuses Memory) — EXISTS semantics of `SymbolsPanel` |
| click “▸” in a value / press Right on a selected array row | expand: child rows “[i]  value” (indent 12 px, `muted` index) for the first 256 elements, then “… {n} more — open in Memory” link; “▾” collapses |
| hover value | tooltip: full value (no ellipsis), every element up to 64 (EXISTS `variable_details`), declaration description |
| double-click row | `GotoSource(sym.loc)` (EXISTS behaviour of Labels & Variables) |
| right-click (board WinContextMenus) | header “results  0x10010058” (Mono, `muted`); items “Show in Memory”, “Go to definition (line 6)”; separator; “Copy name”, “Copy address”, “Copy value” (whole value as text, `summary` with 1 MiB limit, tooltip “Copy value: the whole array as text, e.g. [1, 1, 0, 0, 0, …].”); separator; “Watch this variable”, “Show as signed / hex / char” |
| Watch this variable (NEW) | pins the row in a “watched” group at the top (★ before the name, session-only, keyed by label name); item becomes “Stop watching” |
| Show as signed / hex / char (NEW) | submenu with the three choices for integer kinds; per-label override for the session (values like “[0x57, 0x5c]”, “['W', '\\']”) |

Empty states: no program “Assemble the program (F3) to see its variables.”; no data labels “This program
declares no data labels.”; filter matches nothing “No labels match “{query}”.”

---

## 9. Console tab (`Tab::Console`)

Boards: `DockConsole` (all console states), Edge/Read*/Paste/NoProgram, WbRun console states. Code
today: console.rs (toolbar 120, output 272, input bar 319), console/input.rs, console/lines.rs.

### 9.1 Layout — **RELAYOUT**

Console dock 824×196 at 1440 (shell owns the size; 168 px at 1280; 40 px drawer at 1024 — §12).

```
┌ tab bar 32: Console | Messages · 5 | ● LIVE ......... [Load input…][Copy][Save…][Clear] ┐
│ (trimmed strip, optional)                                                               │
│ output (padding 6×12, Mono 12.5/19, bottom-aligned, wraps)                              │
│ ┄ footer (optional, dashed top rule) ┄                                                  │
├┄┄ input bar 36 ┄┄ read_int ▸ [ field ............................ ] note (≤ 330 px) ┄┄┤
└─────────────────────────────────────────────────────────────────────────────────────────┘
```

* The in-panel toolbar is gone (actions move to the tab bar, §2.3). If the trailing slot is unavailable
  the same buttons render as a 28 px row at the top of the panel.
* Input bar: `egui::Panel::bottom` (EXISTS pattern, console.rs:108) exactly 36 px, padding 0×12, gap 8,
  1 px dashed `dashed` top rule, fill per state (§9.4). Contents: label (Mono 12 600) · field (flex,
  24 px, Mono 13, padding 0×8) · note (11.5 px, max 330 px, ellipsis, full text in tooltip). The
  “Send” button (console.rs:416) is removed (Enter sends; tooltip says so) — keep it only when the field
  is narrower than 200 px? No: removed; Enter and paste cover it (see Open questions if needed).
* The separate “Buffered input:” line with “Discard” (console.rs:328) is replaced by the note (§9.4).

### 9.2 Output area — **RELAYOUT** + **NEW** wrapping

* Padding 6×12, `Role::Console`, colour `ink`. Text is **bottom-aligned**: when the rows are shorter than
  the viewport, add top space so the last row sits just above the footer/input bar (board: flex-end).
* **Soft wrap** (NEW, replaces horizontal scrolling `TextWrapMode::Extend`, console.rs:311): wrap at the
  viewport width, breaking anywhere (`overflow-wrap: anywhere`). Implement in `LineIndex` as a
  char-count row limit: `LineIndex::set_wrap_columns(Option<usize>)` splits rows at `cols =
  floor(content_w / char_w)` characters (char-based, not bytes; Latin-1 text has 2-byte UTF-8 chars).
  Changing `cols` rebuilds the index (≤ 4 MiB scan, only on width change by ≥ 1 column). Rows keep fixed
  height, so `ScrollArea::show_rows` virtualisation still works. Keep `stick_to_bottom(true)`.
  `lines.rs` is also used by the Keyboard & Display panel (keyboard.rs:13): the change is additive (wrap
  off by default).
* **Caret** while running: a block caret “▍” (paint a 0.55 em × 1 em `ink` rect) after the last character.
* **Control characters** (NEW, replaces dropping them in `display_row`, lines.rs:309): tab still expands
  to 8-column stops; other C0 controls and DEL render as tokens: text “NUL”, “BEL”, “BS”, “VT”, “FF”,
  “ESC”, “DEL”, `0x…` for others; 10.5 px, `muted`, 1 px `border` box, padding 0×3, margin 0×1. A token
  counts as its text length for wrapping. Painted by a small run-based painter (`console/output.rs`)
  instead of `egui::Label`.
* **Repeated lines** (NEW): ≥ 5 identical consecutive rows show the first 4 and then one fold row in
  `muted` “⋯ the same line 996 more times” (click expands). Run-length is maintained incrementally next
  to `LineIndex` (only the tail run changes on append).
* **Trimmed strip** (when `console.dropped_bytes() > 0`): above the output, padding 2×12, fill `raised`,
  11.5 px `muted`: “⋯ 48,210 earlier lines trimmed (keeping the newest 4 MiB) · ” + link “Save output…” +
  “ saves the rest” — see Open questions for the board’s “(keeping the last 5,000) … keeps everything”.
  Needs `Console::dropped_lines()` (NEW, core, counts `\n` in discarded text). Today: “⋯ N earlier bytes
  not shown …” label (console.rs:276).
* **Placeholder text** (in `disabled`, bottom-aligned like output):

| Condition | Text |
|---|---|
| `Status::Idle` | “Program output appears here when you run.” |
| loaded, `stats.instructions == 0`, console empty | “Nothing printed yet — the program hasn’t run since Reset.” |
| ran, nothing printed | “The program hasn’t printed anything yet.” |
| everything shown was dropped | “(no newer output)” (EXISTS) |

* **Footer line** (inside the output area, below the text): margin-top 4, padding-top 3, 1 px dashed
  `border` top rule, Sans 12 600, ellipsis (full text in tooltip):

| Condition | Text | Colour |
|---|---|---|
| `Halt::Exited { code: 0 }` | “✔ program finished (exit code 0)” | `ok` |
| `Halt::Exited { code ≠ 0 }` | “⚠ program finished (exit code 3)” | `warn` |
| `Halt::DroppedOff` | “✔ program finished running (dropped off bottom)” | `ok` |
| `Halt::Error(e)` | “✖ {e}”, e.g. “✖ Runtime exception at 0x00400044: store address not aligned on word boundary 0x7fffeffa [AdES - address error on store]” | `error` |
| stuck (`run.last_exception.repeats ≥ STUCK_REPEATS` and the tail fold run ≥ 100) | “⚠ Same output 1,000× — the handler keeps returning to the faulting add” | `warn` |
| RBC-19 div by zero noted (optional) | “⚠ line 25 divided by 0 — no exception, HI/LO unchanged, so mflo returned the old 6” | `warn` |

The halt texts EXIST (console.rs:455; `Halt` Display, mips-core machine.rs:49) — RELAYOUT from the input
bar into the output footer.

### 9.3 Input labels

| Pending request (`InputMode`, input.rs:16) | Label |
|---|---|
| ReadInt | “read_int ▸” |
| ReadFloat | “read_float ▸” |
| ReadDouble | “read_double ▸” |
| ReadString | “read_string ▸” |
| ReadChar | “read_char ▸” |
| ReadFile (stdin) | “read (fd 0) ▸” |
| none / dialog / not loaded | “Input ▸” |

Tooltip on the label: `IoRequest::prompt()` (“Enter an integer”, …) and “The program is paused in a read
syscall until you answer.” (EXISTS console.rs:377).

### 9.4 Input bar states (fill / field / label colour / note)

| State | Bar fill | Field | Label | Field text / placeholder | Note (colour) |
|---|---|---|---|---|---|
| waiting read_int/float/double/file, no error | `hi_bg` | Waiting (2 px `label`), `input_bg` | `hi_ink` | typed text | “Enter sends · program is waiting” (`hi_ink`) |
| waiting read_string, fits | `hi_bg` | Waiting | `hi_ink` | | “Enter sends · up to {room} chars ($a1 = {n} incl. NUL)” (`hi_ink`) |
| waiting read_string, too long (live) | `hi_bg` | Warn (2 px `warn`) | `hi_ink` | “Ana María Gómez-López” | “21 chars · only 19 fit ($a1 = 20 incl. NUL) — the rest is cut” (`warn`) |
| waiting read_char | `hi_bg` | Waiting | `hi_ink` | placeholder “Press one key — it’s sent at once, no Enter needed” | “the key goes straight to $v0” (`hi_ink`) |
| invalid value after Enter | `error_bg` | Error (2 px `error`) | `error` | the rejected text | short error (`error`), e.g. “✕ Use a dot: 3.14 (a comma isn’t a decimal point)”, “✕ Not a whole number — try 42 or -7” |
| multi-line paste while waiting | `hi_bg` | Waiting | `hi_ink` | first pasted line | “pasted 4 lines · 3, 4, 5 queued for later reads ⟳” (`hi_ink`; list cut with “…” to fit) |
| idle, type-ahead, nothing queued | `panel` | Normal (1 px `border`) | `muted` | placeholder “Type ahead — used by the next read syscall” | “nothing is waiting yet” (`faint`) |
| type-ahead with queued input | `panel` | Normal | `muted` | typed text | “queued · 1 line waiting for the next read” (`muted`) |
| sleeping (syscall 32) | `panel` | Normal | `muted` | type-ahead placeholder | “◔ program is sleeping (syscall 32) · 312 ms left” (`muted`) — needs `run.sleep_left` |
| Step Over in progress | `panel` | Normal | `muted` | type-ahead placeholder | “⮩ stepping over jal msort · nothing is waiting” (`muted`) — needs `run.goal` (“⮪ stepping out of {func}”, “running to line {n}” for the other goals) |
| dialog (syscalls 50–59) pending | `panel` | Normal | `muted` | type-ahead placeholder | “answer the dialog window first” (`muted`) |
| finished (`Exited`/`DroppedOff`) | `raised` | Disabled | `disabled` | placeholder “Program finished — Reset (F12) to run again” | — |
| stopped (`Halt::Error`) | `raised` | Disabled | `disabled` | placeholder “Program stopped — Reset (F12) to run again” | — |
| no program (`Status::Idle`) | `raised` | Disabled | `disabled` | placeholder “No program loaded — assemble one first (F3)” | — |

Precedence top to bottom; “invalid value” overrides the waiting rows until the text changes (EXISTS: error
cleared on edit, console.rs:409). The queued-input note is clickable: a popover shows the queued text with
`visible_input` (↵ ⇥, first 200 chars, EXISTS console.rs:332) and a button “Discard queued input”
(EXISTS action `machine.input.clear()`, console.rs:345).

### 9.5 Validation messages — **NEW** short/long split (input.rs)

`validate` returns `Err(InputError { short, long })`; `short` goes in the note (prefixed “✕ ”), `long`
(today’s texts, input.rs:69–103) in the note’s tooltip and in error logs.

| Mode / case | short |
|---|---|
| int: empty | “Type a whole number, e.g. 42” |
| int: hex with bad digits | “Not valid hex — use 0-9 and a-f after 0x” |
| int: hex > 32 bits | “Too big for 32 bits (max 0xFFFFFFFF)” |
| int: decimal out of range | “Out of range: -2147483648 to 2147483647” |
| int: other | “Not a whole number — try 42 or -7” |
| float/double: contains a comma | “Use a dot: {text with , → .} (a comma isn’t a decimal point)” → “Use a dot: 3.14 (a comma isn’t a decimal point)” |
| float/double: empty | “Type a number, e.g. 3.14” |
| float/double: other | “Not a number — try 3.14 or -2.5e-3” |

`string_length_hint` (input.rs:108): count **characters** (one Latin-1 byte each, as `read_string` stores
them; mips-core syscalls/console.rs:194), room = max_len − 1, and return the note texts of §9.4
(the old “bytes (an accented letter …)” wording becomes wrong since the Latin-1 change; update its test).

### 9.6 Paste and file input

* Single-line paste: ordinary typing (EXISTS).
* Multi-line paste **while a read is waiting** (TEXT/behaviour change, board ConsolePaste): the first line
  goes into the field (validated live), the remaining lines are held in a panel-side queue shown in the
  note; Enter submits field + queue as one block — the same `Action::SubmitInput("2\n3\n4\n5")` that
  `block_submission` builds today (console.rs:509), so the machine sees exactly what it sees now. Esc
  clears the queue (field kept). If the first line is invalid the error state applies and nothing is sent.
* Multi-line paste while **not** waiting: submitted at once as type-ahead (EXISTS), note shows the queued
  count.
* Load input… / ⟳ reload: EXISTS (console.rs:222); results reported with `Action::Note` + Messages
  (EXISTS log line “Queued 3 lines of input from input.txt.”).
* read_char: each typed key is sent at once (EXISTS console.rs:422); Enter on empty sends “\n”.
* Focus: the field grabs focus when a read becomes pending (EXISTS console.rs:412; shell
  `focus_console_input`, app.rs:1413).

### 9.7 Console summary API (for the 1024 px drawer) — NEW

`ConsolePanel::summary(cx) -> ConsoleSummary { last_line: String, input_note: String, waiting: bool }`
— e.g. last_line “Enter n (0–12): 2”, input_note “nothing waiting” / “read_int waiting”. The shell
renders the drawer “▴ Console  last line: …  [Messages · 5]  input: …” and opens it automatically when
`waiting` (WbNarrow note).

---

## 10. Messages tab (`Tab::Messages`) and the log model

Boards: `DockConsoleMessages`, `DockConsoleCapped`, `EdgeConsoleMessages`, WbRun states. Code today:
messages.rs (toolbar 311, list 359), `panels/mod.rs:187–310` (`LogKind`, `LogEntry`, `MessageLog`).

### 10.1 Log model v2 — **NEW** fields (moved to `panels/log.rs`, re-exported from `panels/mod.rs`)

```rust
pub struct LogEntry {
    pub kind: LogKind,              // EXISTS: Info, Success, Warning, Error, Runtime
    pub text: String,               // EXISTS
    pub loc: Option<SourceLoc>,     // EXISTS
    pub repeat: u64,                // EXISTS
    pub time: Option<LogTime>,      // NEW: local wall-clock time when logged (h, m, s)
    pub source: LogSource,          // NEW: General | Assemble | Run | File | Edit (default General)
    pub label: Option<&'static str>,// NEW: kind-column override, e.g. "Exception"
    pub file: Option<Arc<str>>,     // NEW: display path when loc.file != 0
}
impl MessageLog {
    pub fn push_from(&mut self, source: LogSource, kind: LogKind, text: impl Into<String>); // NEW
    pub fn push_entry(&mut self, entry: LogEntry);       // NEW (keeps repeat/drop logic)
    pub fn reveal(&mut self, index: usize);              // NEW: ask the panel to select+expand+scroll
    pub fn take_reveal(&mut self) -> Option<usize>;      // NEW (panel side)
    pub fn error_count(&self) -> usize;                  // NEW, kept incrementally
    pub clock: fn() -> Option<LogTime>,                  // NEW: tests inject a fixed clock
}
```

All EXISTING methods keep their signatures and semantics (`push`, `push_at`, `push_repeating`, `clear`,
cap at `MAX_LOG_ENTRIES = 10_000` with batched drop and the first-entry note, mod.rs:216–301). `time`
needs local time: add `chrono` (`default-features = false, features = ["clock"]`) to mips-gui, or show
time since session start if the dependency is refused (Open questions).

Shell responsibilities (contract C-LOG): assembler summary → `push_from(Assemble, Success, …)`; halt
messages (`reports::halt_message`) → `Run`; save/export → `File`; register/memory edits → `Edit`; runtime
errors and Step Over/Out results call `reveal(index)`; the stuck diagnostic is pushed as kind Error with
`label: Some("Exception")` and text “Arithmetic overflow in add — your handler returns to the same add
every time (EPC not advanced)”.

### 10.2 Layout — **RELAYOUT**

1. **Filter row** (padding 5×12, gap 6, 11.5 px, 1 px dashed `dashed` bottom rule): chips (padding 1×8,
   1 px `ink` border) “All”, “Errors {n}”, “Warnings {n}”, “Run {n}”, and “Info {n}” only when n > 0.
   Selected chip: Selected tone (`ink` fill, `on_accent` text). “Errors n” with n > 0 has `error` border
   and text. Then (NEW placement of the EXISTING text filter, messages.rs:322) a `text_field` 140×20
   placeholder “Filter text…” with “✖” clear button. Right-aligned hint `muted` “click a location to jump
   to the line” (hidden when space is short).
2. **Cap strip** (when `log.dropped > 0`, NEW pinned rendering of `entries[0]`): padding 3×12, fill
   `raised`, 1 px dashed bottom rule, 12 px `body`: bold `muted` “Info”, the note text (EXISTS wording
   “13,000 earlier messages were dropped: the log keeps at most the newest 10,000.”), right 11 px `muted`
   “entry 1 of 9,412 · pinned”. The note row is not repeated in the list.
3. **List** (padding 2×12, virtualised, `stick_to_bottom`): row grid `64 px time | 74 px kind | 150 px
   location | 1fr text | 48 px count`, 12 px, line height 21 px, baseline aligned.

### 10.3 Row content

| Column | Content | Style |
|---|---|---|
| time | “10:42:07” | Mono `faint` (`muted` on tinted rows) |
| kind | label (below) | Sans 600, kind colour |
| location | “line 34”, “line 1,204” (grouped); included file “C:\…\include\macros.asm:88” elided **from the left** (“…lude\macros.asm:88”); none “—” | Mono `accent`, underlined, ellipsis at the start |
| text | first line of `text` (multi-line entries: lines joined by “ ⏎ ”) | Sans 12 `ink`, nowrap, ellipsis; the **selected** entry wraps (line height 17 px) and shows all lines |
| count | “×3”, “×1,000” (`group_thousands`) when `repeat > 1` | Mono 600 right, `muted`; `error` when the row is an Error |

Kind label (TEXT): Error → “Error” (`error`), with `label` override → “Exception” (`error`); Warning →
“Warning” (`warn`); Runtime → “Run” (`ok`); Info → “Info” (`muted`); Success → by source: Assemble
“Assemble”, Run “Run” (`ok`), File “File”, Edit “Edit”, General “Done” (all `muted` except Run).

Row fills: Error entries `error_bg` (“hot”); selected entry `field` (selected wins over hot); hover
`raised`. The old icon column (kind_icon, messages.rs:30) and per-kind text colours are dropped (the kind
word carries the meaning; ✕/⚠ prefixes stay in copied text).

### 10.4 Filtering — RELAYOUT (multi-toggle → single-select chips)

Chips map: Errors ← Error; Warnings ← Warning; Run ← Runtime; Info ← Info. Success entries appear only
under All (and the text filter). Click selects one chip; **Ctrl/Shift+click** toggles several (keeps the
old multi-kind filtering). Counts are total per kind (EXISTS incremental `counts`, messages.rs:251).

### 10.5 Interactions

| Gesture | Effect |
|---|---|
| click row | select it (expands to wrapped full text) and, when it has a location, `GotoSource` (EXISTS behaviour messages.rs:429) |
| click location link | `GotoSource` (same) |
| hover row | full text + “This happened {n} times in a row (the text is from the first time).” + “Click to show line {n} in the editor.” (EXISTS messages.rs:433–457) |
| right-click | “Copy message”, “Go to line {n}” (EXISTS) |
| `log.take_reveal()` | select + scroll into view + expand (NEW) |
| Copy all / Clear (tab bar) | EXISTS (messages.rs:329–346); “Copied” confirmation becomes `Action::Note(Info, "Copied {n} messages")` |

Variable row heights: only the selected entry is taller; virtualise with uniform rows plus one known extra
height (offsets after the selected index shift by `extra_h`).

Copy format (`entry_text`, messages.rs:157): keep “[error] line 3: …”; the repeat suffix becomes
“(×1,234)” (TEXT; update the test). `repeat_label` → “×1,234”. `location_label` → “line 12” /
“{path}:{line}” / “—” (update the test).

Empty states (EXISTS wording): “No messages yet. Assemble the program (F3) to see errors and warnings
here.”, “No messages match the current filters.”

---

## 11. mips-core changes

### 11.1 Call-frame tracking — NEW (RBC-01; also needed by the Code crumb “main ▸ fact(2)”)

```rust
// mips-core/src/machine/calls.rs
pub struct CallFrame {
    pub entry: u32,        // callee address (target of the linking instruction)
    pub call_site: u32,    // address of the jal/jalr/bal/bgezal/bltzal
    pub return_addr: u32,  // value written to $ra (or rd for jalr)
    pub sp_at_call: u32,   // $sp when the call executed
    pub args: [u32; 4],    // $a0..$a3 at the call
    pub kind: FrameKind,   // Call | Exception { cause } (handler entry; eret pops it)
}
impl Machine {
    pub fn call_stack(&self) -> &[CallFrame];      // oldest first; main is implicit
    pub fn call_stack_dropped(&self) -> u64;       // frames not kept because of the cap
}
```

Rules: push on every executed linking instruction that links (taken for bal-family); pop when a `jr`
lands on the top frame’s `return_addr` (pop frames above it too: handles non-local returns); exception
entry pushes `Exception`, `eret` pops the newest `Exception` frame. Cap at 1,000,000 frames (count the
rest). Reset/load clears. **Undo**: `StepRecord` gains `calls: CallDelta` (`None | Pushed |
Popped(Vec<CallFrame>)`) so `step_back` restores the stack exactly. Unit tests: recursion depth, jalr,
delay slots on/off, exceptions + eret, step back across calls.

### 11.2 Undoable debugger edits — NEW (RBC-01)

`Machine::edit_register(RegTarget, u32)`, `edit_fpr`, `edit_cp0`, `edit_memory(addr, &[u8])` push a
`StepRecord` flagged `edit: true` (cpu snapshot + memory journal, stats unchanged, no trace entry) so
`step_back` undoes the last edit first. With `history_limit = 0` they apply without a record. GUI panels
call these instead of writing `cpu` / `poke_*` directly (registers.rs:345–392, memory.rs:495–518).
Status bar “STEP n” must not count edit records (shell reads `stats.instructions`, unaffected).

### 11.3 `Console::dropped_lines()` — NEW

Count of `\n` in text discarded by the 4 MiB retention (io.rs `discard_before`), reset by `clear`.

### 11.4 Divide-by-zero note — NEW, optional (RBC-19, board marks it “PROPOSED: WARN WHEN DIV / DIVU
DIVIDE BY 0”)

`MachineEvent::Info`-style event (or `MachineEvent::Warning { pc, text }`) when `div`/`divu` executes with
a zero divisor (no exception, HI/LO unchanged, as MARS). The shell logs it as Warning with its line;
panels show §3.4 warn outlines, §5.3 banner and the §9.2 footer.

---

## 12. Narrow layouts (boards WbNarrow 1280 / 1024)

| Width | Bottom dock | Console |
|---|---|---|
| 1440 | 560 px, registers 4 columns at 12 px | 196 px |
| 1280 | 480 px; registers 4 columns at 11 px (by the §3.1 font rule); gutters 12 | 168 px |
| 1024 | merged 400 px dock with tabs “Registers · Machine · Memory · Stack · More ▾” (shell); registers 3 columns at 12 px; note shortens to “changed last step are outlined” | 40 px drawer (§9.7) |

Every panel must stay usable down to 380 px wide (minimum dock width): Memory hides ascii then scrolls,
FPU stacks its two columns into one below 420 px, Variables shrinks the value column (min 80 px), Messages
hides the hint, then the location column shrinks to 90 px.

---

## 13. Keyboard summary

| Key | Where | Effect | Status |
|---|---|---|---|
| Enter | edit popover / memory editor | apply (stays open with error if invalid) | EXISTS |
| Esc | edit popover / memory editor | cancel | EXISTS |
| click away | editors | apply if valid, else cancel with “Edit cancelled: …” | EXISTS |
| F8 | anywhere | Step Back — now also undoes the last register/memory edit | NEW behaviour (RBC-01) |
| F6 | anywhere | pause (named in “F6 pauses” notices) | EXISTS |
| PageUp / PageDown | Memory, Stack (pointer over table, no field focused) | page | EXISTS |
| Enter | console input | send (validated for numeric reads) | EXISTS |
| any key | console while read_char waits | sent at once | EXISTS |
| Esc | console input | clear paste queue | NEW |
| Ctrl/Shift+click | Messages filter chips | multi-select kinds | NEW |
| Right / Left | Variables (row selected) | expand / collapse array | NEW |

Focus: tab order follows layout; every interactive chip/button/field shows the `focus` ring.

---

## 14. Tests (update deliberately; never drop coverage)

| Test (file) | Change |
|---|---|
| registers.rs `every_tab_and_format_draws_and_hovers_without_panicking` | split per panel (Gpr/Fpu/Cp0), keep all formats + hover sweep; add narrow widths (380, 480) |
| registers.rs `cause_ip_bits_are_read_only` | click the “IP7..0 = 00” chip (no effect) and the “BD 0” chip (toggles) |
| registers.rs editing tests | unchanged logic via popover; add: preview text, edit undone by `step_back` |
| memory.rs `every_mode_and_format…`, `stack_view_edits_words`, `stack_paging…`, `jumping_leaves_the_stack_view` | Stack cases move to the Stack panel tests; `jumping_leaves_the_stack_view` becomes “$sp chip jumps” |
| memory.rs `double_format_shows_and_edits_doubles` | header now “+8 (double)”; still contains “+8”, “Double” |
| new memory tests | edit card texts (valid/invalid), go-to short errors, binary gap rows, BadVAddr outline, running notice |
| new stack tests (`stack/rows.rs`) | grouping by call frames, saved-slot detection, folding, runaway detection, misaligned `$sp`, 31 k-frame build time |
| new variables tests | `run_summary` cases of §8.2, filter, watch/show-as |
| console.rs tests | toolbar texts move to `tab_bar_trailing` (“⟳ input.txt” painted there); save/load notices assert `Action::Note`; halt footer texts; wrap and control-token rendering; paste-queue flow (field + queue, Enter submits the same block) |
| input.rs tests | `InputError { short, long }`; `string_length_hint` by characters (“héllo”, 6 → fits) |
| lines.rs tests | wrap columns (char-based), rebuild on width change, unchanged default behaviour for the Keyboard panel |
| messages.rs tests | `location_label` “line 12”, `repeat_label` “×1,234”, chips instead of toggles, selected row expands, cap strip, reveal |
| mod.rs MessageLog tests | move to log.rs unchanged; add clock injection, error_count, reveal |
| text_segment/theme_audit.rs | draw the new panels (Fpu, Cp0, Stack, Variables) and states (halted error, editing, running) in all themes |
| mips-core | call stack + undoable edits + `dropped_lines` unit tests |

---

## 15. Work packages

Waves are file-disjoint. Wave 1 lands contracts used by wave 2.

| Wave | Id | Files |
|---|---|---|
| 1 | RBC-01 core: call stack, undoable edits, dropped_lines | mips-core machine.rs, machine/calls.rs (new), history.rs, io.rs, lib.rs |
| 1 | RBC-02 log model v2 + live-snapshot helper | panels/log.rs (new), panels/live.rs (new), panels/mod.rs (re-exports only — coordinate with shell’s mod.rs contract edits) |
| 1 | RBC-03 memory infra split: shared table + edit model; Stack panel skeleton | panels/memory.rs, memory/grid.rs, memory/table.rs (new), memory/edit.rs (new), memory/stack.rs → panels/stack.rs (new) |
| 1 | RBC-04 registers infra split: Gpr/Fpu/Cp0 panel skeletons, popover editor, fault context | panels/registers.rs, registers/{gpr,fpu,cp0,popover,fault}.rs (new), registers/edit.rs |
| 2 | RBC-05 Registers grid | registers/gpr.rs, registers/explain.rs (new) |
| 2 | RBC-06 FPU | registers/fpu.rs |
| 2 | RBC-07 CP0 | registers/cp0.rs, registers/cp0_notes.rs (new), registers/model.rs |
| 2 | RBC-08 Memory restyle + edit card + go-to | panels/memory.rs, memory/grid.rs, memory/model.rs, memory/edit.rs |
| 2 | RBC-10 Stack tab | panels/stack.rs, stack/frames.rs, stack/rows.rs (new) |
| 2 | RBC-11 Variables tab | panels/variables.rs (new), symbols/vars.rs (additive) |
| 2 | RBC-12 Console | panels/console.rs, console/input.rs, console/lines.rs, console/output.rs (new) |
| 2 | RBC-14 Messages | panels/messages.rs, panels/log.rs |
| 3 | RBC-09 Memory binary layout + gaps | memory/binary.rs (new), memory/grid.rs (wiring) |
| 3 | RBC-15 tab status + trailing slot wiring | app.rs Viewer (shell file; coordinate) |
| 3 | RBC-16 layout migration | persist.rs, docking.rs, app.rs `default_layout` (shell files) |
| 3 | RBC-17 test/theme audit sweep | panels/text_segment/theme_audit.rs |
| 3 | RBC-19 div-by-zero warning (optional) | mips-core cpu exec + machine events; registers/explain.rs, cp0_notes.rs, console output footer |

---

## 16. Open questions

1. **Console trimmed strip**: the board says “48,210 earlier lines trimmed (keeping the last 5,000) · Save
   output… keeps everything”, but the console keeps the newest 4 MiB (bytes, `CONSOLE_LIMIT`) and “Save
   output…” can only save what is kept. Proposed wording: “⋯ 48,210 earlier lines trimmed (keeping the
   newest 4 MiB) · Save output… saves the rest”. Alternatively add a line limit / spill file to core.
2. **Repeat badge**: the edge board shows “×999+” for 1,071 repeats, the stuck board “×1,000”. Spec uses
   exact grouped counts (“×1,071”); confirm or define the cap.
3. **“Show 1,279 older messages…”** (edge board): the list is virtualised and scrollable, so the spec
   drops this link. Keep it as a collapsed-history affordance instead?
4. **Timestamps** need local time: OK to add `chrono` (clock feature) to mips-gui? Fallback is session
   time “+00:04:12”.
5. **Stack frame names**: the boards show parameter names (“fact(2) · saved n”, “msort(lo=0, hi=0)”, “lo/hi
   never change”), which the simulator cannot know. Spec shows register names/values (“saved $a0 = 2”,
   “all (a0=0, a1=0)”, “$a0/$a1 never change”). Acceptable? Could read `# n` style comments as a
   heuristic later.
6. **Edit undo via Back**: “Enter saves · Esc cancels · Back undoes the change” requires the core edit
   records (§11.2). Confirm this behaviour (Back would undo an edit before any instruction).
7. **Register edit error wording**: board “"0x1g" isn’t a number. Try 42, -7, 0x2a, 0b101 or 'A'.” vs the
   shared parser’s “'0x1g' is not a valid hexadecimal number.” Spec keeps the parser texts (shared with
   Memory, whose board quotes them verbatim). Change the parser’s generic message to the board’s?
8. **Success messages** get no filter chip (board shows All / Errors / Warnings / Run / Info only), so
   “show only success messages” is lost (text filter remains). OK?
9. **Paste flow** change (first line stays in the field until Enter) — confirm; the machine-visible result
   is identical.
10. **.ktext jump chip**: the board drops it; spec shows it only when the program has .ktext code.
11. **CP0 hot card fill** #FFF7F7 is not a token; spec uses `bad_bg`. Add a softer error tint token?
12. **Removed register columns**: “No.” and the second-format column move into the tooltip; the “Send”
    button in the console input bar is removed (Enter sends). Confirm these removals.
13. **Pointer outlines** for `$fp`/`$gp` in Memory (coloured boxes today) are dropped in favour of “▸ $sp”
    plus tooltips/Notes column. Confirm.
14. **Div-by-zero warning** (RBC-19) is marked proposed in the boards and needs a core event; schedule or
    defer?
