# Windows, dialogs, menus and notifications

Part of the "LAB" Workbench overhaul spec (Blueprint style). This section covers every
floating surface of the GUI: the app menu (logo ▾), context menus, toasts and the status
note, and every window — Settings (5 pages), Welcome, Unsaved changes, the syscall dialogs
(50–59), Breakpoints, Included file, Reference, Keyboard shortcuts / About, Statistics,
Export (menu, preview sheet, memory range).

Design sources (`scratchpad/wb/project`): `WbWindow.dc.html` (kinds `menus welcome settings
settingsargs breakpoints include reference shortcuts confirm inputdlg message`) and
`WbWindow2.dc.html` (kinds `statistics exportmenu exportsheet exportrange unsavedexit
settingsassembler settingseditor settingsdisplay contextmenus toasts`), boards on the
"Menus, dialogs & windows" page (`Win*.dc.html`), tokens in `DesignSystem.dc.html`.
The boards are drawn in **Light (Blueprint)** only; Dark and Phosphor values below come
from the design-system token table.

Conventions in this document

* **Status** of each item: **EXISTS** (file:line today, unchanged in behaviour),
  **RESTYLE** (same structure, new look), **RELAYOUT** (new structure / placement),
  **NEW** (does not exist; marked "(proposed)" in the designs — in scope).
* Sizes are **design px** at the default text size (Settings ▸ Editor ▸ Text size = 14 pt).
  Multiply every fixed width/inset by `chrome_scale = clamp(font_size / 14, 0.85, 1.6)`.
  Row heights are *minimums*: compute them from the font height + the stated padding so
  that larger text never clips (egui renders Body at 14 px where the mock uses 12.5 px).
* Colours are given as **token names** (shared theme contract, see §1.1) with the Light
  hex the board uses. Never hard-code a hex in window code.
* Text in "quotes" is app wording, verbatim. `{braces}` are substitutions. Design
  annotations that explain the mock (e.g. "proposed additions: …", "these mockups show
  Light") are **not** app text and are called out where they appear.
* "(design note)" marks text on a board that is commentary, not UI.

---------------------------------------------------------------------------------------

## 0. Scope, ownership, what changes

| Surface | Today | Overhaul |
|---|---|---|
| Menu bar File/Edit/Run/View/Settings/Help | `menus.rs:72` `egui::MenuBar` in a top panel (`app.rs:1991`) | **RELAYOUT**: one mega-menu popup opened from the `MIPS/LAB ▾` logo (header owned by Shell). Menu bar panel removed. |
| Context menus | plain `response.context_menu` in `panels/text_segment.rs:722`, `panels/symbols.rs:410`, `panels/editor.rs:1228`, `panels/messages.rs:458`, `panels/registers.rs`, `panels/memory/grid.rs` | **RESTYLE** via a shared menu kit; content additions (NEW) in the code-row and Variables menus. |
| Status-bar note (6 s) | `status_bar.rs:137-167`, `app.rs:351 note()` | **EXISTS** (kept, rendered by Shell's status bar) + **NEW** toast cards for selected notes. |
| Settings | `settings_ui.rs:114` resizable `egui::Window`, one long scroll with 4 sections | **RELAYOUT**: 900×700 modal, left nav with 5 pages. New: argv preview table, theme cards, editor preview, pseudo-off hover preview, change notice. |
| Welcome | `dialogs.rs:321` | **RELAYOUT** (3 steps + 3 tips, new buttons) + **NEW** session-restore toasts. |
| Unsaved changes | `dialogs.rs:254` | **RESTYLE + text-change** (title, sentence per command, verb button, edit count/time). |
| Syscall dialogs 50–59 | `dialogs.rs:115` `SyscallDialog` | **RESTYLE** (icon, tag, status hint chip, legend strip, scrim caption). |
| Breakpoints | `breakpoint_list.rs:173` | **RELAYOUT** + **NEW** enable dot, hit counts, Disable all, hot row. |
| Included file | `include_viewer.rs:255` | **RESTYLE** (title bar chip, changed-on-disk banner with Re-assemble, footer). |
| Reference (Help ▸ Reference) | dock tab `panels/reference.rs` | **NEW** window layout (the dock tab stays, owned by the Write area). |
| Keyboard shortcuts / About | `dialogs.rs:413` / `dialogs.rs:386` | **RELAYOUT** (3 columns, key chips, About footer); About window **RESTYLE**. |
| Statistics | `statistics.rs:180` | **RESTYLE** + **NEW** cycle-breakdown bar. |
| Export | menu `menus.rs:132`; straight to the Save dialog (`app.rs:585-660`) | menu **RESTYLE**; **NEW** preview sheet before the Save dialog; memory range **RELAYOUT** (`range_dialog.rs:116`) with radio formats, field errors and a preview. |

States every surface must render (each is covered in its section; use this as the test
checklist):

| Surface | States |
|---|---|
| App menu | idle (nothing loaded: state exports greyed), assembled, running (Pause enabled, Step/Back greyed), finished, no recent files / missing recent file / > 5 recent files, delay slots on/off, each theme selected |
| Context menus | code row with/without breakpoint, runnable / not runnable (Run to here greyed), not an instruction, not yet executed (Show in Pipeline greyed); variable row: data label, code label, array |
| Toasts | Info, Success, Warning, Error (sticky, Open Messages), Undo (timer running, hovered/paused), 3-card stack with overflow, session restored, reopen failed |
| Settings | 5 pages; Machine with change notice; seed off/on; history 0; args valid / unclosed quote / loaded program has other args / no args; pseudo hover preview (n lines / none / no program); editor preview with/without line numbers; theme cards each selected; window clamped at 960×600 |
| Welcome | default example loaded, user file restored |
| Unsaved | Exit / New / Open / Example × saved file / untitled × edit count known / unknown |
| Syscall dialogs | 50, 51, 52, 53, 54 (empty, valid, invalid, too long, beyond Latin-1), 55 × 5 kinds, 56–59 |
| Breakpoints | empty, pending from last session, enabled + disabled rows, hot row, row without instruction, included-file row, long statement (ellipsis), all disabled (Enable all) |
| Included file | normal, PC in this file, PC elsewhere, changed on disk, several included files, unreadable file |
| Reference | each tab, topic page with/without example, searching (matches / none), history back |
| Shortcuts / About | default; About with/without bundled fonts |
| Statistics | empty (0 instructions), running (live), with pipeline trace, empty trace |
| Export sheet | each kind selected; stale banner (state / program wording); disabled kinds (nothing loaded); export error; Memory range placeholder |
| Memory range | prefilled from Memory tab / program data / default / kept; valid each format; each error message on the right field |

Windows area owns: `menus.rs`, `dialogs.rs` (split into `dialogs/`), `settings_ui.rs`,
`statistics.rs`, `range_dialog.rs`, `include_viewer.rs`, `breakpoint_list.rs`, new
`export_sheet.rs`, `reference_window.rs`, `toasts.rs`, `notify.rs`, `ui/window_chrome.rs`,
`ui/menu_kit.rs`, `ui/icons.rs` (if the design-system area does not already provide one),
and the window-state part of the shell (`show_windows`, see §17).

---------------------------------------------------------------------------------------

## 1. Foundations shared by every window

### 1.1 Tokens used here (shared theme contract)

Token names follow `DesignSystem.dc.html`. "New (windows)" rows are window-specific values
this area needs added to the theme contract.

| Token | Role here | Light (Blueprint) | Dark | Phosphor |
|---|---|---|---|---|
| `canvas` | legend strips, key-chip fill, preview wells | `#F3F6FA` | `#1E1F22` | `#050805` |
| `panel` | every window / menu / toast fill | `#FFFFFF` | `#2B2D31` | `#070B07` |
| `raised` | hover fill of close button, bar tracks, disabled button fill, read-only chip | `#EEF2F8` | `#35373C` | `#0E1A0E` |
| `field` | selected nav row, menu hover row, info notice tint | `#E8EEF8` | `#383A40` | `#13240F` |
| `input_bg` | text fields | `#FFFFFF` | `#1E1F22` | `#050805` |
| `ink` | titles, primary text | `#10233F` | `#F2F3F5` | `#7CFC9A` |
| `body` | paragraphs | `#2C3E58` | `#DBDEE1` | `#6EE88B` |
| `muted` | subtitles, help text, section titles (Settings), close glyph | `#4A5B74` | `#B5BAC1` | `#5ED27E` |
| `faint` | line numbers, key text in menus, hints (panel bg only) | `#5F7088` | `#949BA4` | `#3FA35A` |
| `disabled` | greyed menu items / buttons | `#9AABC2` | `#6D6F78` | `#2E6B3D` |
| `accent` | primary buttons, links, active nav bar, checked boxes | `#1F5FD1` | `#E8915A` | `#C8FFD4` |
| `on_accent` | text/glyph on accent and on coloured icon discs | `#FFFFFF` | `#1E1F22` | `#050805` |
| `label` | menu column titles, shortcut/statistics section titles, label names | `#C2410C` | `#F0B232` | `#E6FFEC` |
| `hi_bg` / `hi_ink` | highlight notice, current line, hot breakpoint row | `#FFF1D6` / `#9A3412` | `#3A3226` / `#F0B232` | `#7CFC9A` / `#050805` |
| `border` | field and secondary-button borders, chips | `#9AABC2` | `#4E5058` | `#2E6B3D` |
| `dashed` | footer top rule, header-row bottom rule | `#B7C4D6` | `#3F4147` | `#1F4A2A` |
| `cell_border` | dashed row rules, nav/column separators, menu rules | `#DCE5F0` | `#3F4147` | `#1F4A2A` |
| `frame` | window outline (width + colour) | 2 px `#10233F` | 1 px `#4E5058` | 1 px `#7CFC9A` |
| `rule` | title-bar bottom rule (1 px) | `#10233F` | `#3F4147` | `#2E6B3D` |
| `header_rule` | section-title underline | 2 px `#10233F` | 1 px `#3F4147` | 1 px `#7CFC9A` |
| `radius` / `btn_radius` | windows / buttons, fields, toasts | 0 / 0 | 8 / 6 | 0 / 0 |
| `error` / `error_bg` / `error_ink` | errors | `#B91C1C` / `#FDECEC` / `#7F1D1D` | `#F2777A` / `#3D2526` / `#FBD0D1` | `#FF6B6B` / `#2A0E0E` / `#FF9B9B` |
| `ok` / `ok_bg` / `ok_ink` | success | `#15803D` / `#ECFDF3` / `#14532D` | `#6FCF97` / `#22332A` / `#BFEFD2` | `#7CFC9A` / `#0E1A0E` / `#7CFC9A` |
| `warn` / `warn_bg` / `warn_ink` | warnings | `#B45309` / `#FFF6E5` / `#7C2D12` | `#F0B232` / `#352C1A` / `#F7D58A` | `#FFC857` / `#211A08` / `#FFD98A` |
| `info_bg` / `info_line` / `info_ink` | info notice | `#E8EEF8` / `#1F5FD1` / `#10233F` | `#35373C` / `#E8915A` / `#F2F3F5` | `#0E1A0E` / `#C8FFD4` / `#7CFC9A` |
| `status_bg` / `status_fg` / `status_info` | Info toast, Undo toast | `#10233F` / `#E8EEF8` / `#93C5FD` | `#111214` / `#DBDEE1` / `#E8915A` | `#7CFC9A` / `#050805` / `#050805` |
| `breakpoint` / `bp_off` | breakpoint dot / disabled dot border | `#B91C1C` / `#9AABC2` | `#F2777A` / `#6D6F78` | `#FF6B6B` / `#2E6B3D` |
| `focus` | focus ring (2 px, 2 px gap) | `#1F5FD1` | `#F0B232` | `#E6FFEC` dashed |
| `primary_bg` / `primary_fg` | selected segmented tab (Reference), "Re-assemble F3" chip, open logo button | `#10233F` / `#FFFFFF` | `#F2F3F5` / `#1E1F22` | `#7CFC9A` / `#050805` |
| `screen` / `screen_fg` | code blocks in the Reference window | `#10233F` / `#E8EEF8` | `#111214` / `#DBDEE1` | `#0E1A0E` / `#7CFC9A` |
| syntax `syn_*` | Included file window, editor preview | DS "CODE SYNTAX" | | |
| **New (windows)** `scrim_soft` | Reference backdrop | ink @ 0.20 = `rgba(16,35,63,.20)` | `rgba(0,0,0,.30)` | `rgba(5,8,5,.45)` |
| **New** `scrim` | Settings, Welcome, Shortcuts, Unsaved, Export sheet | `rgba(16,35,63,.35)` | `rgba(0,0,0,.45)` | `rgba(5,8,5,.60)` |
| **New** `scrim_strong` | syscall dialogs | `rgba(16,35,63,.45)` | `rgba(0,0,0,.55)` | `rgba(5,8,5,.70)` |
| **New** `on_scrim` | caption printed on the scrim | `#FFFFFF` | `#F2F3F5` | `#7CFC9A` |
| **New** `control_border` | checkbox / radio outline (≥ 3:1 non-text contrast) | 2 px `#10233F` | 1.5 px `#B5BAC1` | 1 px `#7CFC9A` |
| `shadow` (dialog) | windows | offset 8,8 blur 0 `rgba(16,35,63,.25)` | offset 0,8 blur 24 `rgba(0,0,0,.45)` | offset 0,0 blur 18 `rgba(124,252,154,.25)` |
| `shadow_menu` | app menu, Export-menu popups | 8,8,0 `.18` | 0,8,16 `rgba(0,0,0,.40)` | 0,0,14 `rgba(124,252,154,.25)` |
| **New** `shadow_context` | context menus | 6,6,0 `rgba(16,35,63,.22)` | = `shadow_menu` | = `shadow_menu` |
| `shadow_pop` (toast) | toasts, tooltips-as-cards | 4,4,0 `rgba(16,35,63,.25)` | 0,4,12 `rgba(0,0,0,.35)` | 0,0,10 `rgba(124,252,154,.20)` |

Category colours used as data colours (Statistics mix, cycle bar) map to tokens: ALU
`accent`, Loads `ok`, Stores `warn`, Branches `label`, Jumps `error`, Syscalls `ink`,
Floating point `faint`, Other `disabled`; cycle bar: issue `accent`, fill `disabled`,
stalls `warn`, flushed `label`.

egui mapping: `Frame::new().fill(panel).stroke(Stroke::new(frame_w, frame_c))
.corner_radius(radius).shadow(Shadow { offset: [8, 8], blur: 0, spread: 0, color })`
(`epaint::Shadow` has `offset: [i8;2], blur: u8, spread: u8`).

### 1.2 Typography roles (shared typography contract)

Plex fonts may be missing (font-loading hook falls back to egui defaults). Use role helpers,
never raw sizes. Bold/semibold use the Plex weight families when loaded, else `.strong()`.

| Role | Mock spec | Used for |
|---|---|---|
| `logo` | Plex Mono 600 · 17 (20 in Welcome) | "MIPS/LAB" |
| `window_title` | Sans 600–700 · 16 (15 tool windows, 14 dialogs) | title bars |
| `h1` | Sans 700 · 26/32 | Reference topic title |
| `h2` | Sans 700 · 16 | Reference sub-heading, Unsaved title |
| `section` | Sans 700 · 11 · +0.1em letter spacing, caps | "EXECUTION", "FILE", "RUN" … |
| `body` | Sans 400 · 13–13.5/19–20 | dialog sentences, row labels (600) |
| `body_lg` | Sans 400 · 14–15/22 | syscall message, Reference paragraphs |
| `caption` | Sans 400 · 12/17 | help lines, subtitles, footers |
| `mono` | Plex Mono 400 · 12–13 | values, keys, addresses, code |
| `mono_small` | Plex Mono 400 · 11–11.5 | key text in menus, previews, legend |

Letter spacing: egui has no tracking; emulate `section` with `TextFormat::extra_letter_spacing`
(`LayoutJob`), 0.1 em = 1.1 px at 11 px.

### 1.3 Glyph policy (egui default fonts are missing many symbols)

Checked against egui 0.36 default fonts (`Fonts::has_glyph`, proportional / monospace):
missing in **both**: `✕ ✓ ▸ ▾ ▴ ← → ● ⇧ ✎ ❚ ▶ ◀ ⓘ ▲ ▼ ↗`; missing in **monospace**
only: `· — – ’ “ ” − × … • ↺ › ≈ «»`; present: `↺ › · — − × ≈ … • ○ ⟲ ☐ ⏸ ⏵ ⏺ 🗙`.

Rules:
* Close `✕`, check `✓`, chevrons `▸ ▾`, the breakpoint dot, radio and checkbox marks, the
  pencil of the input dialog and the undo arrow are **painted** (`ui/icons.rs`: `paint_cross`,
  `paint_check`, `paint_chevron(dir)`, `paint_dot(filled)`, `paint_pencil`, `paint_undo`).
* Arrows in text (`←`, `→`) go through `glyph_or(ctx, '←', "<-")` (shared typography
  contract) so they degrade to ASCII when Plex is absent; never put non-ASCII punctuation in
  monospace runs without `glyph_or`.
* `Ctrl+⇧+S` in the boards is shorthand: show `shortcuts::text()` output (`Ctrl+Shift+S` on
  Windows/Linux, native symbols on macOS).
* Extend the glyph test (`toolbar.rs` `ui_glyphs_render`) with every literal non-ASCII char
  used by window code, for both font families it is drawn in.

### 1.4 Window chrome (NEW shared kit `ui/window_chrome.rs`)

Two kinds of windows.

**Modal** — `egui::Modal::new(id).backdrop_color(scrim*).frame(Frame::NONE)`; the content
closure draws the window frame itself (so a caption can be drawn above it on the scrim).
Blocks the app, traps focus, Esc = cancel/close (`ModalResponse::should_close()` also
covers backdrop clicks — honour backdrop click only where stated). While any modal is open
the shell does not consume its shortcuts (`modal_open()` today, `app.rs:1628`, extended to
every modal below). Modals: Settings, Welcome, Keyboard shortcuts, About, Reference, Unsaved
changes, syscall dialogs, Export sheet.

**Tool window** — `egui::Window::new(title).id(..).title_bar(false).frame(window_frame)
.resizable(per window).collapsible(false).movable(true)`; the kit draws the title bar inside
so it matches the modals. egui drags a window by any non-interactive part of it, so keep the
title row's background non-interactive (only its buttons sense clicks) and it works as the
drag handle. No scrim, does not block. Esc closes the window when it (or a child) has
keyboard focus. Tool windows: Breakpoints, Included file, Statistics, Export memory range.

Anatomy (all values design px, × `chrome_scale`):

| Part | Spec |
|---|---|
| Frame | fill `panel`, stroke `frame`, radius `radius`, shadow `shadow` (dialogs/windows) |
| Title bar | height 48 (Settings, Reference, Export sheet), 46 (Shortcuts), 44 (Breakpoints, Statistics, Memory range), 42 (Included file); padding x 14–18; bottom rule 1 px `rule`. Content: title (`window_title`, `ink`), optional subtitle (`caption`, `muted`, margin-left 10–12, ellipsis), right-aligned extras, then the close button. |
| Close button | 24×24 hit area, painted ✕ 10×10 (stroke 1.5 px `muted`); hover fill `raised`; tooltip "Close (Esc)". |
| Section title | `section` role, colour `muted` (Settings, Memory range FORMAT) or `label` (Shortcuts, Statistics, app menu, Export sheet); padding-bottom 4; underline `header_rule`. |
| Row rule | 1 px dashed `cell_border` (`Shape::dashed_line(.., Stroke::new(1.0, c), 3.0, 3.0)`). |
| Footer | padding 10–12 × 16–18, top rule 1 px dashed `dashed`, buttons right-aligned, gap 8. |
| Primary button | fill `accent`, text `on_accent` 600 13, border 2 px `accent`, padding 7–8 × 14–16. |
| Secondary button | fill `panel`, border 1 px `border`, text `ink` 13. |
| Emphasis button ("Don't save") | fill `panel`, border 2 px `ink` (Dark/Phosphor: `control_border`), text 600. |
| Danger outline ("Clear all") | border 1 px `error`, text `error` 12, padding 3 × 10. |
| Disabled button | fill `raised`, text `disabled`, border 1 px `cell_border`; hover shows the reason (`on_disabled_hover_text`). |
| Link | `accent` text, underline on hover (always underlined for "file : line" links). |
| Text field | height ≥ 30 (32–34 in dialogs), fill `input_bg`, border 1 px `border`, `mono`; focused: 2 px `accent` + focus ring; error: 2 px `error`; warning: 2 px `warn`; disabled: fill `raised`, text `disabled`, border `cell_border`. |
| Checkbox | 16×16 box, `control_border`, checked fill `accent` + painted check in `on_accent`. |
| Radio | 14 px circle (12 px in theme cards), `control_border`; selected: fill `accent` with a 2 px `panel` inset ring. |
| Notice | 4 px left bar + tint, padding 6–8 × 10–12, `caption`/`body` size: highlight (`hi_bg`, bar `label`, text `hi_ink`), info (`info_bg`/`info_line`/`info_ink`), warn (`warn_bg`/`warn`/`warn_ink`), error (`error_bg`/`error`/`error_ink`). |
| Key chip | `mono` 12, padding 1 × 6, border 1 px `border`, fill `canvas`. |
| Focus ring | 2 px `focus` outline, 2 px gap, inset 2 px inside frames (shared contract). |

Sizing: `clamp_window(size, ctx) = size.min(ctx.content_rect().size() - vec2(48, 48))`;
every window's scrolling region (`ScrollArea`) takes the remaining height, so at the
smallest window (960×600, `main.rs`) nothing is cut off. Default positions are given as
"centered" (modals) or anchors (tool windows); tool windows remember their position (egui
memory, persisted by eframe) — keep each window's `Id` stable.

Kit API (proposed, `ui/window_chrome.rs`):

```rust
pub enum Scrim { Soft, Normal, Strong }
pub struct ModalSpec<'a> { pub id: Id, pub title: &'a str, pub subtitle: Option<&'a str>,
    pub size: Vec2 /* design px */, pub scrim: Scrim, pub caption_above: Option<&'a str>,
    pub close_on_backdrop: bool }
pub fn modal<R>(ctx: &Context, spec: ModalSpec, title_extras: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui) -> R) -> (Option<R>, CloseReason /* None|Esc|Backdrop|CloseButton */);
pub struct ToolSpec<'a> { pub id: Id, pub title: &'a str, pub subtitle: Option<&'a str>,
    pub width: f32, pub anchor: ToolAnchor, pub resizable: bool }
pub fn tool_window<R>(ctx: &Context, open: &mut bool, spec: ToolSpec,
    title_extras: impl FnOnce(&mut Ui), body: impl FnOnce(&mut Ui) -> R) -> Option<R>;
pub fn section_title(ui: &mut Ui, text: &str, color: SectionColor);
pub fn footer(ui: &mut Ui, add: impl FnOnce(&mut Ui));
pub fn dashed_rule(ui: &Ui, y: f32, x: Rangef);
pub fn notice(ui: &mut Ui, kind: NoticeTint, title: Option<&str>, text: &str);
pub fn clamp_window(ctx: &Context, size: Vec2) -> Vec2;
```

### 1.5 Keyboard rules for all windows

* Esc: closes the top-most modal (= Cancel in prompts and syscall dialogs, today's
  `escape_response`, `dialogs.rs:32`); otherwise closes the focused tool window.
* Enter: activates the focused button; in single-field dialogs it is the primary action
  (syscall input: OK, `dialogs.rs:162` today).
* Tab / Shift+Tab cycle focusable controls; every focusable control shows the focus ring.
* While a modal is open: shell shortcuts (F3, F5–F12, Ctrl+N/O/S, Ctrl+Shift+S) are not
  consumed (extend `modal_open()`).
* All existing shortcuts stay (see `shortcuts.rs`); this area adds none except the
  documented `F1` row in the shortcuts window (handled by the editor today, `panels/editor.rs:409`).

---------------------------------------------------------------------------------------

## 2. App menu (logo ▾) — RELAYOUT

Board: `WinMenus` (WbWindow `menus`), `WinExportMenu`.

Replaces the menu bar (`menus.rs:72`, panel `mips-menu-bar` `app.rs:1991`). The Shell header
draws the logo button; this area provides `menus::app_menu(ui, &logo_response, &MenuCtx,
&mut Vec<Command>)`.

**Logo button (Shell)** — closed: "MIPS/LAB" `logo` role + painted ▾ 6 px; open: fill
`primary_bg`, text `primary_fg`, height 40, padding 0 × 10, at x 12 / y 8 (inside the 56 px
header). Focusable; Enter/Space opens. Tooltip "All commands and shortcuts".

**Panel** — `egui::Popup::menu(&logo_response).id("mips-app-menu").gap(4)
.width(min(1180, screen_w − 24)).frame(menu_frame).close_behavior(CloseOnClick)` where
`menu_frame` = fill `panel`, stroke `frame`, shadow `shadow_menu`, inner margin 0.
Five columns in one row: widths ∝ 1.5 : 1 : 1 : 1 : 1 (FILE 295, others 221 at 1180);
each column padding 10 × 0, right border 1 px `cell_border` (none on the last).

Column title: `section` role, colour `label`, padding 0 14 6.

Item row: height 28 (sub-item 24), padding-left 14 (sub-item 36), padding-right 14,
font 13.5 (sub-item 12.5) `ink`; left check column 14 px (painted ✓ or ☐ box in `accent`);
label (ellipsis, full text in tooltip); shortcut text right-aligned `mono_small` `faint`.
Hover: fill `field`. Disabled: text `disabled`, still hoverable, `on_disabled_hover_text`
gives the reason ("greyed, not hidden"). Rule: 1 px `cell_border` on the top edge of the
item that starts a group (no extra spacing). Clicking an enabled item closes the panel.

Columns and items (left to right). "rule" = group separator above the item.

**FILE**
| Item | Key | Action | Enabled / notes |
|---|---|---|---|
| New | Ctrl+N | `Action::NewFile` | always |
| Open… | Ctrl+O | `Action::OpenFile` | always |
| Open Recent | ▸ (painted, `faint`) | header only (not clickable) | followed by up to 5 recent files as sub-items (display name, tooltip = full path; missing file greyed, hover "{path} (not found)"), then sub-item "More…" (submenu with all, only when > 5) and "Clear recent files" (`Command::ClearRecent`, greyed when empty). With none: one greyed sub-item "No recent files". |
| Examples | ▸ | submenu (`SubMenuButton`) by category → example (tooltip = description) → `Action::OpenExample(i)` | EXISTS logic `menus.rs:113` |
| Save (rule) | Ctrl+S | `Action::Save` | always |
| Save As… | Ctrl+Shift+S | `Action::SaveAs` | always |
| Export (rule) | ▾ | header only | followed by the 7 exports as sub-items in `ExportKind::MENU_GROUPS` order, rule above "Data segment dump…" and above "Listing (address, code, source)…". Labels = `ExportKind::menu_label()` (`export.rs:69`). Enabled: program-image + listing → `can_export()`; state exports → `can_export_state()`. Disabled reasons verbatim: empty editor "Write a program first."; state exports "Assemble the program (F3) first; this exports its current state." Click → opens the Export sheet (§14.2) with that kind selected (`Command::Export(kind)`). |
| Exit (rule) | Alt+F4 (macOS ⌘Q; shown only, the OS sends the close request) | `Command::Exit` | always |

**EDIT** — Undo Ctrl+Z · Redo Ctrl+Y · (rule) Cut Ctrl+X · Copy Ctrl+C · Paste Ctrl+V ·
(rule) Find Ctrl+F · Replace Ctrl+H · Go to line… Ctrl+G · Toggle comment Ctrl+/.
Undo/Redo greyed when the editor has nothing to undo/redo (needs `UiState.edit_can_undo /
edit_can_redo`, editor contract). Cut/Copy/Paste are **NEW** menu items → `EditorCommand::
{Cut, Copy, Paste}` (editor contract; implemented by focusing the editor and sending
`ViewportCommand::RequestCut/RequestCopy/RequestPaste`). Labels: "Find", "Replace" (the
design drops today's "…" on these two — keep `EditorCommand::label()` as the single source
and change it there), tooltips from `EditorCommand::tooltip()` (`commands.rs:102`).

**RUN**
| Item | Key | Action | Enabled |
|---|---|---|---|
| Assemble | F3 | `Action::Assemble` | always |
| Continue / Run (`st.run_label()`) | F5 | `Action::Run` | `can_run()`, reason `run_disabled_reason()` |
| Pause | F6 | `Action::Pause` | `can_pause()` |
| Step | F7 | `Action::Step` | `can_step()`, reason `step_disabled_reason()` |
| Back | F8 | `Action::StepBack` | `can_step_back()`, reason `step_back_disabled_reason()` |
| Step over | F10 | `Action::StepOver` | `can_step_over()`; tooltip as today `menus.rs:195` |
| Step out | F11 | `Action::StepOut` | `can_step_over()`; tooltip as today |
| Reset | F12 | `Action::Reset` | `can_reset()` |
| Run to cursor (rule) | — | `Command::RunToCursor` | `can_run() && cursor_known`; reasons as today `menus.rs:236` |
| Toggle breakpoint | F9 | `Command::ToggleBreakpointHere` | always; tooltip as today |
| Breakpoints… | — | `Command::OpenWindow(Breakpoints)` | always |
| Clear all breakpoints | — | `Action::ClearBreakpoints` | `breakpoints > 0` (count no longer in the label; the header button shows it) |
| Program arguments… (rule) | — | `OpenWindow(Settings(ProgramArguments))` | always |
| Branch delay slots | check ☐/✓ | `Command::Toggle(DelaySlots)` | always |

`menus.rs` constants change deliberately: `CLEAR_BREAKPOINTS_LABEL = "Clear all breakpoints"`,
`BREAKPOINTS_LABEL = "Breakpoints…"`, labels "Back", "Step over", "Step out" (sentence case).
Update the tooltip test in `toolbar.rs` (`the_breakpoint_counter_names_real_menu_items`) or
its successor in the Shell header.

**VIEW** — dock toggles with ✓ (open) / ☐ (closed): "Console", "Machine dock", "Registers
dock" (list comes from the Shell's dock registry — contract), (rule) "Statistics…"
(`Action::ShowStatistics`; tooltip `menus.rs:290`), "Reset layout" (`Command::ResetLayout`;
tooltip "Put every panel back where it started."), (rule) "Larger text", "Smaller text",
"Reset text size" (`Command::FontSize`), (rule) "Theme" header with sub-items "Light",
"Dark", "Follow system", "Phosphor" (✓ on the current; `Command::SetTheme`; Phosphor needs
`ThemePref::Phosphor` from the design-system area — hide the item until it exists).

**HELP** — "Getting started" (Reference window at topic `getting-started`), "Reference"
(Reference window, Topics tab), "Keyboard shortcuts", "Welcome tips"
(`WELCOME_TIPS_LABEL`, `menus.rs:20`), (rule) "About MIPS/LAB".

Removed from the menus (features stay reachable — confirm in open questions): the Settings
menu quick toggles (all in the Settings window; Branch delay slots stays in RUN), Run ▸
Speed (header Speed ▾), View ▸ Go to panel / per-tab checkboxes (stage and dock tabs),
Help ▸ Syscall reference (Reference window ▸ Syscalls tab).

Design note on the board (not UI): "the header has no room for a menu bar…".

egui: build the five columns with `ui.horizontal_top` and fixed-width child `Ui`s
(`ui.allocate_ui_with_layout(vec2(w, 0), Layout::top_down(Align::Min), …)`), paint the
separators with `painter.vline`. Rows: `ui.allocate_exact_size(vec2(w, h), Sense::click())`
+ custom paint (gives exact heights, the check column and right-aligned keys). Sub-menus
(Examples, More…): `egui::containers::menu::SubMenuButton`.

---------------------------------------------------------------------------------------

## 3. Context menus — RESTYLE (+ NEW items)

Board: `WinContextMenus` (WbWindow2 `contextmenus`).

**Menu kit (NEW `ui/menu_kit.rs`, shared, wave 1)** used by every `context_menu`:
frame fill `panel`, stroke `frame`, shadow `shadow_context`, inner margin 4 × 0, min width
260 (code row 310, variables 292 — width = max(min, widest item)).
* `menu_title(ui, text)`: padding 4 12 6, `mono` 12 `faint`, ellipsis, bottom rule 1 px
  `cell_border`.
* `menu_item(ui, label, key: Option<&str>, enabled, disabled_reason) -> Response`: height 28,
  padding 0 × 12, 13 `ink`, key `mono_small` `faint` right; hover fill `field`; disabled
  `disabled` text + reason on hover.
* `menu_rule(ui)`: the next item gets a 1 px `cell_border` top edge.
Apply via `Popup::context_menu(&response).frame(context_frame()).show(..)` instead of
`response.context_menu(..)`.

**Code row menu** (Assemble listing rows = `panels/text_segment.rs:722` today; also the Run
stage code view): title `{addr hex8}  {basic instruction}` (e.g. "0x00400050  beq $t0,
$zero, recurse"; non-instruction: "(not an instruction)").
1. Inspect this instruction — EXISTS
2. Set breakpoint / Clear breakpoint — key **F9** shown (NEW key hint) — EXISTS
3. Run to here — tooltip "Run to here: run until the PC reaches this instruction, then
   pause." (text-change; today "Run until the PC reaches this instruction, then pause.");
   disabled reason "The program is not runnable. Assemble or reset it (F12) first." — EXISTS
4. Go to source line {loc} — EXISTS
5. Show in Memory — EXISTS
6. Reference: {mnemonic} — EXISTS (opens the Reference per the routing contract)
7. (rule) Copy address · Copy machine code · Copy basic instruction · Copy source — EXISTS
8. (rule) **Show in Pipeline** — NEW: focuses the Pipeline tab with the instruction's most
   recent trace row selected; disabled reason "This instruction has not run yet." when it is
   not in the trace window.

**Variables (Labels & Variables) row menu** (`panels/symbols.rs:410`): title `{name}  {addr}`
(e.g. "results  0x10010058").
1. Show in Text Segment (code labels only) — EXISTS (not on the board, keep)
2. Show in Memory — EXISTS
3. Go to definition (line {n}) — EXISTS
4. (rule) Copy name · Copy address · Copy value — EXISTS; Copy value tooltip "Copy value: the
   whole array as text, e.g. [1, 1, 0, 0, 0, …]." (NEW tooltip)
5. (rule) **Watch this variable** — NEW (pins the variable to the top of the Variables tab
   and highlights it when it changes; Run-area feature, see contracts)
6. **Show as signed / hex / char** — NEW (per-variable display format, submenu with three
   radio items; Run-area feature)

Other context menus (editor `editor.rs:1233`, messages `messages.rs:458`, registers
`registers.rs:468`, memory `memory/grid.rs:487/538/650`) get only the kit styling (title row
where they have one, row heights, rules). Owners of those files apply the kit.

---------------------------------------------------------------------------------------

## 4. Notifications: status note + toasts

Board: `WinToasts` (WbWindow2 `toasts`), `WinWelcome` (restore toasts).

### 4.1 Model (NEW `notify.rs`, shared contract, wave 1)

```rust
pub enum NoticeKind { Info, Success, Warning, Error }          // = today's NoteKind
pub enum Surface { StatusOnly, Toast }
pub enum NoticeAction { OpenMessages, Undo(UndoToken), Dismiss, Assemble }
pub struct Notice { pub id: u64, pub kind: NoticeKind, pub title: String, pub detail: String,
    pub surface: Surface, pub action: Option<NoticeAction>, pub ttl: Option<f64>, // None = sticky
    pub remaining: f64, pub created: f64 }
pub struct Notifier { /* queue */ }
impl Notifier {
    pub fn push(&mut self, now: f64, n: NoticeBuilder) -> u64;
    pub fn status_note(&self, now: f64) -> Option<status_bar::Note>; // newest, any surface
    pub fn toasts(&self) -> &[Notice];          // visible cards, oldest first
    pub fn tick(&mut self, now: f64, hovered: Option<u64>); // expiry; hovered card paused
    pub fn dismiss(&mut self, id: u64);
    pub fn take_triggered(&mut self) -> Vec<NoticeAction>;
    pub fn next_deadline(&self, now: f64) -> Option<f64>;    // for request_repaint_after
}
```

* The status bar keeps showing the newest notice for `NOTE_SECONDS` (6 s, `status_bar.rs:167`)
  exactly as today (Shell's status bar renders it; text = `title + " " + detail`).
  `status_bar::Note` / `NoteKind` stay (re-exported) so existing tests keep compiling.
* `MipsApp::note(ctx, kind, text)` (`app.rs:351`) becomes a thin wrapper over
  `notify(kind, title, detail, surface)`; call sites listed in §4.3 pick the surface.
* Toasts are also logged in Messages where they are today (no change to `MessageLog` calls).

### 4.2 Toast card (NEW `toasts.rs`)

Layer: `egui::Area::new(Id::new("mips-toasts")).order(Order::Foreground)
.anchor(Align2::RIGHT_BOTTOM, vec2(-24, -gap_from_bottom))`, where `gap_from_bottom` =
height of the bottom chrome under the workspace (history bar 30 + status bar 34 on Run,
status bar 34 elsewhere) + 12 (Run) / 16 (Write, Assemble) — Shell supplies the workspace
rect (contract). Width 380 (min(380, workspace_w − 48)). Stack: newest at the bottom, gap 10,
at most 3 visible; a 4th removes the oldest non-error card (errors stay; with 3 errors the
oldest error is dropped). Modals draw above the toast layer.

Card: padding 10 × 12, gap 10, `body` 12.5/18, radius `btn_radius`, shadow `shadow_pop`,
border 2 px (Light) / 1 px (Dark, Phosphor). Layout: icon disc 18 px (glyph 11 px 700) ·
text (**title** bold + " " + detail regular, wraps) · action link (700, `nowrap`) · painted
✕ (8 px, hit area 20). Undo cards: 3 px timer bar along the bottom edge, width ∝ remaining.

| Kind | Fill | Border | Text | Icon disc / glyph | Action + ✕ colour | Lifetime |
|---|---|---|---|---|---|---|
| Info | `status_bg` | `status_bg` | `status_fg` | `status_info` / "i" in `status_bg` | `status_info` | 6 s |
| Success | `panel` | `ok` | `ink` | `ok` / painted ✓ in `on_accent` | ✕ `muted` | 6 s |
| Warning | `panel` | `warn` | `ink` | `warn` / "!" in `on_accent` | ✕ `muted` | 6 s |
| Error | `error_bg` | `error` | `error_ink` | `error` / painted ✕ in `on_accent` | "Open Messages" + ✕ in `error` | sticky until dismissed (NEW; today 6 s) |
| With Undo (NEW) | `status_bg` | `status_bg` | `status_fg` | `status_info` / painted ↺ | "Undo" + ✕ in `status_info`; timer bar `status_info` | 10 s |

Behaviour: hovering a card pauses its timer; ✕ dismisses; clicking the action runs it and
dismisses; Undo after expiry is impossible (the card is gone). A new notice equal to the
newest card (same kind + title + detail) restarts that card's timer instead of stacking.
Fade/slide in 150 ms (`ctx.animate_bool_with_time`). Repaint: `request_repaint_after` to the
next deadline (extends `schedule_repaint`, `app.rs:1913`).

Specimen texts (board): Info "**Paused at breakpoint** fact.asm line 34 · hit 3 times";
Success "**Exported fact_text.hex** 342 bytes"; Warning "**Nothing to export yet:** assemble
(F3) and run the program first."; Error "**Assembly failed: 3 errors** (see Messages)" +
"Open Messages"; Undo "**Removed 4 breakpoints**" + "Undo".

### 4.3 Which notes become cards (policy; every note still updates the status bar)

| Call site (app.rs today) | Text | Surface |
|---|---|---|
| 415 `clear_breakpoints` | "Removed {n} breakpoint(s)" | **Undo** (restores lines + addresses + disabled set) |
| 1536 `ResetLayout` | "Layout reset" | **Undo** (restores the previous dock state) |
| 423 | "New file" | Info |
| 943 | "Paused" | Info |
| 1166 | "Reset" | Info |
| 1337 | "Reached the cursor line" | Info |
| 1345 | **"Paused at breakpoint"** + "{file} line {n} · hit {k} time(s)" (NEW detail) | Info |
| 1526 | "That is line {n} of {name} (an .include'd file)." | Info |
| 439, 463, 537, 650, 793 | "Opened {name}", "Example: {title}", "Saved {name}", **"Exported {file}"** + "{size} bytes", "Assembled successfully" | Success |
| 1408 (halt, success) | exit text | Success / Warning (as today's kind) |
| every `NoteKind::Warning` call (588, 613, 691, 718, 724, 863, 901, 909, 984, 989, 1080, 1085, 1111, 1128, 1135, 1155, 1178, 1201, 1248, 1255, 1264, 1271, 1275, 1282, 1357) | unchanged; split at the first ": " into title/detail ("Nothing to export yet:" / "assemble (F3) …") | Warning |
| 444, 454, 545, 657, 699, 815, 1405 | "Could not open {name}", "That example does not exist.", **"Save failed"** + "(see Messages)", **"Export failed"** + "(see Messages)", "Fix the assembly errors before exporting.", **"Assembly failed: {n} error(s)"** + "(see Messages)", **"Runtime error"** + "(see Messages)" | Error, action "Open Messages" where the text says "see Messages" |
| 924, 978, 1035, 1050, 1054, 1074, 1176, 1181, 1218, 1426, 1557 | "Running to …", "Assembled. Next: …", step-over/out progress, "Stepped over the call ({n})", "Returned to the caller ({n})", "Breakpoint set/removed …", input-wait announcement, "Run speed: …" | StatusOnly |

Text changes: "Save failed - see Messages" → title "Save failed" detail "(see Messages)" (same
for Export failed / Runtime error); the status bar shows "Save failed (see Messages)".
Update the tests that match these strings (`app.rs` tests at 2362, 2485, 2675, 2791 match
other notes and stay valid).

### 4.4 Session-restore toasts (NEW, Welcome board)

At startup (`restore_session`, `app.rs:270`), in addition to the Messages entries:
* draft restored (`s.dirty`): Info card, painted ↺ icon, "Restored your unsaved draft of
  **{name}** from {hh:mm} (the {dirty-marker} means it isn’t saved yet)." with action
  "Dismiss" instead of ✕; lifetime 10 s. Without a clock: "…draft of **{name}** (the ● means
  it isn’t saved yet)." `{dirty-marker}` = the glyph the Write area uses on the file tab.
* reopen failed (`Err(e)` branch): Warning card "Couldn’t reopen **{full path}** — it was
  removed from Recent." Behaviour change: on `NotFound` also remove the path from
  `settings.recent_files` (as `open_path` already does, `app.rs:445`). Other errors: "Couldn’t
  reopen **{path}**: {describe_io_error}." (no removal).

---------------------------------------------------------------------------------------

## 5. Settings window — RELAYOUT

Boards: `WinSettings` (Machine), `WinSettingsArgs`, `WinSettingsAssembler`,
`WinSettingsEditor`, `WinSettingsDisplay`. Code: `settings_ui.rs` (whole file), `args.rs`
(error text), `appearance.rs` constants (read only).

Opened by: header gear button, Run ▸ Program arguments… (page Program arguments), links in
other pages ("Machine ›", "Display ›"), Statistics/other hints. `ShellWindow::Settings(page)`;
reopening without a page shows the last page used in this session (default Machine).

**Window**: modal, `scrim`, 900×700 (clamped), centered; Esc / ✕ close; backdrop click does
not close. Title bar 48: "Settings" (`window_title` 16) + subtitle "changes apply
immediately and are remembered" (`caption` `muted`, margin-left 12) + ✕.
Body: two columns — nav 190 | content (rest), separated by 1 px `cell_border`.

**Nav** (padding 10 × 0): items "Machine", "Program arguments", "Assembler", "Editor",
"Display"; each padding 9 × 18, 13.5; active: weight 700, fill `field`, 4 px `accent` bar on
the left edge (painted inset). Keyboard: Up/Down move between items when the nav has focus.
Bottom of nav (pinned, padding 0 × 18, ~18 from the bottom): link "Restore defaults" (12,
`accent`) — behaviour EXISTS (`restore_defaults`, `settings_ui.rs:49`, keeps recent files and
the welcome toggle) + **NEW** Undo toast "Settings restored to defaults" (10 s) holding the
previous `Settings`.

**Content** (padding 16 × 22, groups separated by 14, vertical `ScrollArea` when needed):
group = section title (`section`, `muted`, underline `header_rule`) + rows.
Row: three columns 26 | flexible | 200, gap 8, padding 7 × 0, bottom rule dashed
`cell_border`. Col 1: checkbox (hidden for non-boolean rows). Col 2: label (13.5, 600, `ink`)
+ help (12/17, `muted`, wraps). Col 3 (right-aligned): the control — value field chip
(`mono` 12.5, padding 3 × 8, 1 px `border`), slider, combo chip, or link ("Machine ›",
`accent`, no border). The whole label area toggles the checkbox (`Sense::click`), and the
existing hover texts stay on each row.

### 5.1 Machine page

Change notice (**NEW**, top of the page, highlight notice): after a setting that reassembles
(delay slots, start at main, self-modifying) changed while a program was loaded:
"**Delay slots turned on.** The program was re-assembled and reset so it runs under the new
rule." (variants "Delay slots turned off.", "Start at main turned on/off.") — shown until the
window closes. Driven by the same detection as `apply_settings_changes` (`app.rs:1595`);
contract: the Shell passes `last_reassemble_reason: Option<String>` in `LoadedState`.

EXECUTION
| ☐ | Label | Help | Control | Setting |
|---|---|---|---|---|
| ☐ | Branch delay slots | The instruction after a branch or jump always runs, like real MIPS. Off by default, as in MARS. Changing it reassembles the program. | — | `machine.delay_slots` |
| ☑ | Start at main | Begin at the main label instead of the first line of .text. | — | `machine.start_at_main` |
| ☐ | Allow self-modifying code | Let the program store into .text (otherwise that’s an error). | — | `machine.self_modifying_code` |
| ☐ | Fixed random seed | Random syscalls give the same numbers every run. | chip "seed {n}" — `DragValue` 0..=4 000 000 000 with prefix "seed "; text `disabled` and not editable while unchecked | `machine.random_seed` (checking sets `Some(previous or 1)`, as today) |

HISTORY
| Label | Help | Control |
|---|---|---|
| Step-back history | "0 turns Back off. About 0.7 KB per step — ≈ {mem} at this size." (`{mem}` = `history_memory_text(limit)` without "about ", e.g. "35 MB"; for 0: "0 turns Back off. About 0.7 KB per step.") Hover keeps `history_hint` (`settings_ui.rs:38`). | `DragValue` 0..=1 000 000, speed 1000, suffix " steps", thousands separators ("50,000 steps") |
| Pipeline trace | Executed instructions the Pipeline tab keeps (0–100,000). | `DragValue` 0..=100 000, speed 10 ("512") |

INPUT & OUTPUT
| ☐ | Label | Help | Setting |
|---|---|---|---|
| ☑ | File syscalls (13–16) | Let programs open, read and write files on this computer. (hover keeps today's long text, `settings_ui.rs:223`) | `machine.file_io` |
| ☑ | Echo input in the console | Show what you type for read syscalls in the output. | `machine.echo_input` |
| ☐ | Clear the console on Reset | (no help line) | `clear_console_on_reset` |

"Run speed" (today `settings_ui.rs:266`) is not on any page — Speed lives in the header's
Speed ▾ (Shell). Keep `Settings::run_speed`.

### 5.2 Program arguments page

* Intro (`body` 13/19, `body` colour): "Given to the program like a command line. Before main
  runs, **$a0** = argc and **$a1** = the address of argv (an array of string pointers on the
  stack)."
* Label "Arguments" (13, 600) above the field.
* Field: full width, height 34, `mono` 14, hint text "e.g. data.txt 10 \"two words\""; error
  state 2 px `error` border. Behaviour EXISTS (`program_args_row`, `settings_ui.rs:166`; the
  typed line is kept until it splits, `SettingsUi::sync_args`).
* Error line (12.5, `error`, painted ✕ prefix) — **text-change** in `args.rs:18`:
  "Unclosed quote — add a closing {q} after {tail}. Until then the previous arguments are
  kept." where `{q}` is the opening quote char and `{tail}` the text after it (trimmed, ≤ 24
  chars, "…" when cut). Update `args.rs` test `an_unclosed_quote_is_reported`.
* Table title: "HOW THE PROGRAM WILL SEE THEM" (+ " (LAST VALID)" while the field has an
  error) — `section` `muted`, margin-top 6, no underline.
* Table (NEW, replaces `describe_args`' one-liner): 3 columns 110 | 110 | rest, `mono` 12.5,
  row height 24, top rule dashed `cell_border` per row:
  * "argc" (`label`, 600) · "$a0" (`muted`) · `{argc}`
  * "argv[i]" (`label`, 600) · `{addr hex8}` (`muted`) · `"{arg}"` (quoted, `ink`)
  Addresses from `Machine::program_args_layout(&args)` (`mips-core machine.rs:560`):
  `argv[0]` string at `layout.strings`, each next at previous + chars + 1. With no
  arguments: one row "argc · $a0 · 0" and the caption "No arguments: $a0 and $a1 start at 0."
* Notice (highlight) when the loaded program started with other arguments
  (`LoadedState::program_args`, EXISTS logic `settings_ui.rs:185`): "The program now loaded
  started with different arguments ({first arg or ‘none’}). Reset (F12) to run it with these."

### 5.3 Assembler page

ASSEMBLING
| ☐ | Label | Help | Setting |
|---|---|---|---|
| ☑ | Allow pseudo-instructions and extended forms | li, la, move and blt expand into real instructions. Turn this off to practise writing only real MIPS instructions. Changing it reassembles the program. | `allow_pseudo` |
| ☑ | Assemble automatically before Run / Step | When the source changed since the last assemble, Run and Step assemble it first. | `auto_assemble` |

AFTER ASSEMBLING
| ☐ | Label | Help | Setting |
|---|---|---|---|
| ☑ | Show the Text Segment | After Assemble (F3) succeeds, switch to the machine-code listing (stage 2 · Assemble here), as MARS does. | `show_text_after_assemble` |
| ☑ | Clear old messages when assembling | Start each assembly with an empty Messages tab, so old errors don’t linger. | `clear_log_on_assemble` |

SET ON OTHER PAGES (no checkbox; control = link)
| Label | Help | Link |
|---|---|---|
| Branch delay slots | Changes how branches and jumps assemble; changing it reassembles. | "Machine ›" → page Machine |
| Register names in listings | $t0 or $8 in the Text Segment, Inspector and exported listings. | "Display ›" → page Display |

Pseudo-off preview (**NEW**, "hover preview"): while the pointer hovers the pseudo row and
the setting is ON and a program is loaded, show a highlight notice below the groups:
"**Before you switch pseudo-instructions off**" / "{n} lines of {file} would become errors:
{mnemonic ×count, …}. Changing the setting re-assembles the program (and resets a run)."
Count = source statements (`TextEntry` with `expansion_index == 0`, main file and includes)
whose mnemonic is a pseudo-instruction (`pseudo_mnemonics()`) or whose `expansion_len > 1`
(extended forms); group by lower-case mnemonic, order by count desc. Zero → "No line of
{file} uses a pseudo-instruction." Cache per program `Arc` pointer. (The board's "PROPOSED ·
HOVER PREVIEW" tag is not UI.)

### 5.4 Editor page

TEXT SIZE
| Label | Help | Control |
|---|---|---|
| Text size | Size of menus, labels and buttons (8–32 pt). | slider chip: 80 px rail (2 px `ink`) + 8 px knob, value "{n} pt" (`mono`) — `egui::Slider` with `show_value(false)`, `spacing.slider_rail_height = 2`, `slider_width = 80`, inside a 1 px `border` frame; range `MIN_FONT_SIZE..=MAX_FONT_SIZE` step 1 |
| Code size | The monospace font used for code, values and the console (8–32 pt). | same, `code_font_size` |

EDITING
| ☐ | Label | Help | Control |
|---|---|---|---|
| — | Tab width | Number of spaces inserted when you press Tab in the editor (1–16). | `DragValue` 1..=16 chip |
| ☑ | Show line numbers | Numbers in the editor’s left margin, next to the breakpoint gutter. | `show_line_numbers` |

PREVIEW (**NEW**): section title "PREVIEW" + right-aligned caption "{code} pt code · two Tabs
= {2×tab} spaces (·)". Box: 1 px `border`, fill `input_bg`, padding 6 × 0, `mono` at the
*current* code size, line height ≈ 1.7× (24 at 14 pt). Five lines (numbers 30–34, 40 px
right-aligned `faint`, padding-right 14), syntax colours from the theme, leading Tabs rendered
as `tab_width` middle dots in `faint` per Tab, line 33 with `hi_bg` fill:
```
30  fact:   addi $sp, $sp, -8     # push frame
31  ⇥⇥sw   $ra, 4($sp)
32  ⇥⇥sw   $a0, 0($sp)
33  ⇥⇥slti $t0, $a0, 2      # n < 2 ?
34  ⇥⇥beq  $t0, $zero, recurse
```
(⇥ = one Tab.) Line numbers hidden when Show line numbers is off. Caption below (12,
`muted`): "Also on the keyboard: View ▸ Larger text / Smaller text / Reset text size change
both sizes together." (`▸` painted or `›`.) Use the editor's highlighter (shared) for the
colours.

### 5.5 Display page

THEME (**RELAYOUT**, cards instead of radio row): 4 cards in a row, gap 10, padding-top 10.
Card: border 1 px `border` (selected: 2 px `accent`), padding 8, gap 6; swatch 46 px tall
(1 px `border`, padding 6, three bars 6 px tall at 70% / 45% / 58% width); then radio (12 px)
+ name (13, bold); then note (11.5, `muted`, ellipsis). Click / Space selects
(`Command::SetTheme` semantics via `settings.theme`).

| Card | Swatch (bg / bar1 / bar2 / bar3) | Note |
|---|---|---|
| Light | Light `canvas` / `ink` / `accent` / `label` (`#F3F6FA #10233F #1F5FD1 #C2410C`) | "Blueprint" |
| Dark | Dark `canvas` / `ink` / `accent` / `label` (`#1E1F22 #F2F3F5 #E8915A #F0B232`) | "the app’s default" |
| Follow system | left half Light swatch, right half Dark swatch | "as {Windows / macOS / your system} is set" (`ctx.os()`) |
| Phosphor (needs `ThemePref::Phosphor`) | Phosphor `canvas` / `ink` / `accent` / `label` | "new theme" |
The selected card appends " · selected" to its note. Swatch colours must come from the theme
token tables (never hard-coded), so they track the themes.

VALUES
| ☐ | Label | Help | Control / setting |
|---|---|---|---|
| ☑ | Show names ($t0) instead of numbers ($8) | Affects disassembly in the Text Segment, Inspector and listings. | `reg_names` |
| ☑ | Highlight values changed by the last step or run | Registers, memory and variables that just changed get an orange outline. (Dark/Phosphor: "…get an outline.") | `highlight_changes` |
| — | Register values | Hex, Decimal, Unsigned, Binary, ASCII or Float. | combo chip "Hex ▾" — `format_combo` EXISTS `settings_ui.rs:68` |
| — | Memory values | The same choices plus Double, as in the Memory tab. | `mem_format_combo` EXISTS `settings_ui.rs:78` |

STARTUP
| ☐ | Label | Help | Setting |
|---|---|---|---|
| ☑ | Show tips when the simulator starts | The Welcome window. Help ▸ Welcome tips opens it any time. | `show_welcome` |

Footnote (12/18, `muted`): "The default theme is **Dark**. The Registers and Memory tabs keep
their own format menus — these set what they start with." (The board's "these mockups show
Light (Blueprint)" is commentary.)

Tests: keep `restore_keeps_recent_files`, `history_limit_shows_its_memory_cost`,
`the_args_field_keeps_the_users_quoting_until_changed_elsewhere`; replace
`the_window_renders_the_program_arguments` with a test that renders every page; add
`every_setting_is_on_a_page` (a `SettingsField` enum per row, asserting every user-facing
`Settings`/`MachineConfig` field except `run_speed`, `bitmap`, `pipeline`, `recent_files`,
`machine.working_dir` appears on exactly one page); `theme_list_covers_all` adapts to cards.

---------------------------------------------------------------------------------------

## 6. Welcome window — RELAYOUT

Board: `WinWelcome`. Code: `dialogs.rs:285-383` (`WelcomeChoice`, `WELCOME_TIPS`,
`welcome_window`) → `dialogs/welcome.rs`.

Modal, `scrim`, 640 wide (height = content), centered; Esc closes; backdrop click does not.
* Header (padding 18 22 10, baseline-aligned): "MIPS/LAB" (`logo` 20) + "Welcome — a sample
  program is already loaded" (14, `muted`). When the restored session is the user's own file
  (not the default example): "Welcome back — {name} is open".
* Steps: 3 cards in a grid (gap 10, padding 0 22 14); card 1 px `border`, padding 10, gap 4:
  step label (`mono` 12, 600, `label`), title (13.5, bold), description (12/17, `muted`):
  1. "1 · WRITE" — "Read the code" — "{file}: {example description} Hover any instruction for
     help." (e.g. "hello.asm: Print a string with syscall 4 and exit with syscall 10. Hover
     any instruction for help."; for a non-example document: "{file} is open in the editor.
     Hover any instruction for help.")
  2. "2 · ASSEMBLE" — "Press F3" — "See each line become machine code and where it lands in
     memory."
  3. "3 · RUN" — "Step with F7" — "Watch registers, the stack and the datapath change. F8
     steps back."
* Tips (13, gap 6, bullet "›" in `accent`), padding 0 22 14:
  "Click the gutter next to a line number to add a breakpoint." ·
  "Press F1 on any instruction, register or directive to open its reference." ·
  "Settings ▸ Machine turns on branch delay slots when your course needs them."
* Footer (padding 12 × 22, top rule dashed `dashed`): checkbox "Show at startup" (`muted`,
  hover `reopen_hint()` "You can reopen it any time from Help › Welcome tips.", EXISTS) →
  `settings.show_welcome`; right: secondary "Open an example…" (→ Write stage, Examples side
  tab — contract `Action::ShowExamples`; fallback `Examples` submenu of the app menu) and
  primary "Start with {file}" (closes; → Write stage).
* `WelcomeChoice` becomes `{ OpenExamples, Start }`; "Getting started guide" and
  "Instruction reference" buttons go (Help ▸ Getting started / Reference remain).
* `WELCOME_TIPS` (6 entries today) → `WELCOME_STEPS: [Step; 3]` + `WELCOME_TIPS: [&str; 3]`;
  update `message_kinds_have_labels` (`dialogs.rs:572`) deliberately.

---------------------------------------------------------------------------------------

## 7. Unsaved-changes prompt — RESTYLE + text-change

Boards: `WinUnsavedExit` (Exit + New / Example / untitled variants), `WbWriteUnsaved` (Open).
Code: `dialogs.rs:222-281` (`PendingOp`, `PromptChoice`, `unsaved_prompt`) → `dialogs/unsaved.rs`;
`app.rs:482-528` (request/resolve, unchanged logic).

Modal, `scrim`, 480 wide, centered. Esc = Cancel (EXISTS). Backdrop click = nothing.
* Title (padding 14 × 18, bottom rule 1 px `rule`, 16, 700): "Save changes to {file}?"
  (`{file}` = `display_name()`, e.g. "untitled.asm" for a never-saved document).
* Body (padding 14 × 18, gap 10): sentence (13.5/20, `body`, file names bold `ink`) +
  consequence (12.5, `muted`).
* Footer (padding 12 × 18, dashed top rule, right-aligned, gap 8): "Cancel" (secondary) ·
  "Don’t save" (emphasis) · primary (verb). Focus starts on the primary; Enter activates the
  focused button.

| `PendingOp` | Sentence | Consequence | Primary |
|---|---|---|---|
| Exit | "You’re quitting MIPS/LAB. {file} has {edits} since {time}." | "If you don’t save, the edits are gone — the draft isn’t brought back next time. Cancel (Esc) keeps the window open." | "Save & quit" |
| New | "You’re starting a new program from the template. {file} has {edits}." | "If you don’t save, the edits are gone. Cancel (Esc) keeps {file} open." | "Save & start new" |
| OpenPath(p) | "You’re opening **{p name}**. {file} has {edits} since {time}." | same as New | "Save & open" |
| OpenExample(i) | "You’re opening the example “{title}”. It replaces what’s in the editor." | same as New | "Save & open example" |
| (any, document never saved) | as above | + "Saving asks for a file name first; cancelling that cancels the whole command." | "Save as & {verb}…" (quit / start new / open / open example) |

`{edits}` = "{n} unsaved edit(s)" from `Document::unsaved_edits()` (contract); when unknown
(e.g. restored draft): "unsaved changes" and the " since {time}" part is dropped; `{time}` =
local "HH:MM" of the first unsaved edit (`clock::hh_mm`, contract) — dropped when no clock.
Behaviour EXISTS: Save → `save()` then the op (`resolve_prompt`); Save on untitled runs Save
As and cancelling it cancels the op; Don't save on Exit sets `discard_draft` (`app.rs:521`).
Replace `PendingOp::verb()` with `prompt_texts(op, &PromptCtx) -> PromptTexts { title,
sentence, consequence, primary }`; replace test `pending_op_verbs` with a table test over all
ops × saved/untitled × edits known/unknown. `app.rs` tests `unsaved_changes_prompt_before_new_file`,
`close_request_with_unsaved_changes_is_intercepted` stay.

---------------------------------------------------------------------------------------

## 8. Syscall dialogs (50–59) — RESTYLE

Boards: `WinConfirm` (50), `WinInputDialog` (54), `WinMessage` (56 + icon kinds of 55).
Code: `dialogs.rs:14-218` → `dialogs/syscall.rs`. Behaviour (answers, Esc mapping, hint
prediction) EXISTS and must not change; `hints_predict_the_status_the_syscall_returns`
(`dialogs.rs:499`) must keep passing.

Modal, `scrim_strong`, width 500, centered. Caption on the scrim, 30 px above the dialog's
top edge, 12, 600, `on_scrim`: "The program is paused until you answer · Run controls are
disabled while this is open". Backdrop click does nothing; Esc = `escape_response`.

* Title bar (padding 10 × 16, bottom rule 1 px `rule`, baseline): title (14, bold) + right
  tag (`mono_small` 11.5, `muted`) "syscall {n} · {Name}".
* Body (padding 18 × 16, gap 14): icon disc 34 px (glyph 18 px 700 `on_accent`) + column:
  message (`body_lg` 15/22, wraps; MessageValue: message then value in `mono` 600) and, for
  input dialogs, the field + hint.
* Field: height 32, `mono` 14, full width; border 2 px `accent` while focused and valid,
  2 px `warn` when the hint predicts a non-zero status (after something was typed).
* Hint row (12.5, gap 8, baseline): status chip `mono` 600 "$a1 → {status}" + sentence. Colour
  `warn` for a problem, `muted` for advice/OK.
* Footer (padding 10 × 16, dashed top rule, right-aligned gap 8): buttons padding 7 × 16, 13,
  600: secondary(ies) then primary.
* Legend strip (padding 8 × 16, fill `canvas`, `mono_small` 12, `muted`).

| Request | Title | Tag | Icon (disc / glyph) | Buttons (left→right, primary last) | Legend |
|---|---|---|---|---|---|
| Confirm (50) | "Program question" | "syscall 50 · ConfirmDialog" | `accent` / "?" | Cancel · No · **Yes** | "$a0 ← 0 Yes · 1 No · 2 Cancel" |
| InputInt (51) | "Program input" | "syscall 51 · InputDialogInt" | `accent` / painted pencil | Cancel · **OK** | "$a0 ← the number · $a1 ← 0 OK · −1 not a number · −2 Cancel · −3 empty" |
| InputFloat (52) | "Program input" | "syscall 52 · InputDialogFloat" | idem | idem | "$f0 ← the number · $a1 ← 0 OK · −1 not a number · −2 Cancel · −3 empty" |
| InputDouble (53) | "Program input" | "syscall 53 · InputDialogDouble" | idem | idem | same as 52 |
| InputString (54) | "Program input" | "syscall 54 · InputDialogString" | idem | idem | "$a1 ← 0 OK · −2 Cancel · −3 empty · −4 cut short" |
| Message (55) | "Program message" | "syscall 55 · MessageDialog" | by kind: Error `error`/painted ✕, Information `ok`/"i", Warning `warn`/"!", Question `accent`/"?", Plain: no disc | **OK** | "$a1 picks the icon: 0 error · 1 info · 2 warning · 3 question · other: none" |
| MessageValue (56–59) | "Program message" | "syscall {56..59} · MessageDialog{Int,Float,Double,String}" | `ok` / "i" | **OK** | 56 "message + the integer in $a1"; 57 "message + the float in $f12"; 58 "message + the double in $f12"; 59 "message + the string at $a1" |

Service number: read `$v0` (`machine.cpu.gpr[2]`) when the request first appears (cache in
`SyscallDialog` with the request) — no mips-core change; if `$v0` is not in the variant's range,
use the variant's default (50, 51…, 55, 56) and for MessageValue the tag "syscalls 56–59 ·
MessageDialog". `←`/`→` via `glyph_or` ("<-"/"->"); minus as `−` (U+2212, proportional font
only; in mono runs use ASCII "-").
Button hover texts EXIST ("The program receives 0 in $a0.", …, `dialogs.rs:136-175`) — keep.

Input hint (text-change; the *prediction* logic stays). New API:
`input_hint(req, text) -> Option<InputHint { status: i32, sentence: String, problem: bool }>`:
| Case | Status | Sentence |
|---|---|---|
| nothing typed yet | −3 | "Nothing typed yet: the program would get −3 (empty)." (advice, `muted`) |
| typed, valid | 0 | "Enter or OK sends it to the program." (`muted`) |
| empty after typing | −3 | "Empty: the program gets −3." (problem) |
| int not decimal | −1 | "Not a whole number in decimal (digits with an optional sign; no spaces or 0x)." |
| float/double invalid | −1 | "Not a valid number." |
| string too long | −4 | "{n} characters, but the buffer holds {room} (+ NUL). The end will be cut." + " A character beyond Latin-1, such as €, is stored as ?." when applicable |
Update `hints_explain_status_codes` to assert on `status` and key phrases; `hinted_status`
in the prediction test reads `.status` instead of parsing the text.

`dialog_title` changes (test `titles_and_escape` updated deliberately); add `dialog_tag`.

---------------------------------------------------------------------------------------

## 9. Breakpoints window — RELAYOUT + NEW

Board: `WinBreakpoints` (over Run · breakpoint). Code: `breakpoint_list.rs:100-264` (rows,
events, window), `app.rs:1800-1829` (events), `app.rs:387-416` (sync/clear), `persist.rs`.

Tool window (no scrim), width 760, resizable vertically only (rows scroll; max list height
60% of the screen). Default anchor: top = header bottom + 8, right edge = window right − 80
(under the header "Breakpoints N" button). Opened by the header button, Run ▸ Breakpoints…
(`Action::ShowBreakpoints`); Esc closes when focused.

* Title bar 44: "Breakpoints · {n}" (15, bold; n = enabled + disabled) · right: "Disable all"
  (secondary small: padding 3 × 10, 1 px `border`, 12) — label "Enable all" when every
  breakpoint is disabled — · "Clear all" (danger outline) · ✕ (margin-left 6). Both buttons
  hidden when the list is empty.
* Header row (padding 6 × 14, `section` style but 0.06 em, `muted`, bottom rule dashed
  `dashed`): ON · ADDRESS · WHERE · FILE : LINE · STATEMENT · HITS (right-aligned) · (blank).
  Column widths: 34 · 86 · 104 · 160 · rest · 48 · 30 (`egui_extras::TableBuilder`, exact
  widths, `Column::remainder()` for STATEMENT).
* Row: height 34, padding 0 × 14, 12.5, bottom rule dashed `cell_border`; whole row clickable
  (`Sense::click`, hover fill `raised`) → `BreakpointEvent::Show` (EXISTS: editor line + Text
  Segment; included file → Included file window).
  * ON: 12 px circle, 2 px `breakpoint` border, filled `breakpoint` when enabled, `panel` when
    disabled; click toggles (NEW `BreakpointEvent::SetEnabled(addr, bool)`); tooltip
    "Turn this breakpoint off without removing it." / "Turn this breakpoint back on."
  * ADDRESS: `mono` `muted`, 8 hex digits, no 0x ("00400050").
  * WHERE: `mono` `label`, `label_offset()` ("fact+16"; EXISTS `breakpoint_list.rs:114`).
  * FILE : LINE: link (underlined `accent`, ellipsis) "{file} : {line}" — main file uses the
    document display name ("fact.asm : 34"), included files their name; no instruction:
    "(no instruction)" in `muted`, not a link.
  * STATEMENT: `mono` `ink`, ellipsis; expansion words keep the "(word k of n)" suffix (EXISTS).
  * HITS: `mono`, right; "—" when no program is loaded.
  * ✕: painted, `muted` (hover `error`), tooltip "Remove this breakpoint." → `Remove(addr)`.
  * Disabled row: everything at 60% opacity (`ui.set_opacity(0.6)` on the row except ON).
  * Hot row: fill `hi_bg` when the PC is stopped at this breakpoint
    (`runner.paused_at_breakpoint == Some(addr)`).
* Footer hint (padding 10 × 14, 12, `muted`): "click a row to jump · F9 toggles at the cursor"
  (the board's "proposed additions: …" sentence is commentary).
* Empty state (margin 0 14 14, 1 px dashed `border` box, padding 10 × 12, 12.5, `muted`):
  "No breakpoints yet. Click the gutter next to a line number, or press F9 on a line."; when
  breakpoints wait for an assembly (EXISTS `breakpoint_list.rs:190`): "{n} breakpoint(s) from
  last time will be set again when you assemble the program (F3)." above it.

Model changes (NEW, GUI-only — mips-core keeps a plain `BTreeSet<u32>` of *enabled* ones):
* `BreakpointBook` (in `breakpoint_list.rs`) replaces `Shell.bp_lines / bp_addrs` (`app.rs:169-173`):
  `lines` (enabled, by line), `disabled: Vec<SavedBreakpoint>`, `disabled_addrs: BTreeSet<u32>`
  (resolved after each assembly with `to_addresses`), `hits: HashMap<u32, u32>`.
  Disabling removes the address from `machine.breakpoints` and moves the line to `disabled`;
  enabling reverses it. F9 / gutter on a disabled line removes it (toggle semantics: a
  disabled breakpoint counts as "present").
* Hits: +1 each time execution stops at the address (`RunOutcome::Breakpoint(addr)`,
  `run_loop.rs:415` → shell). Cleared on load, assemble and Reset; not rewound by Back (F8)
  — documented in the tooltip of HITS: "Times execution stopped here since the program was
  loaded or reset."
* "Disable all"/"Enable all": `BreakpointEvent::SetAllEnabled(bool)`.
* "Clear all": EXISTS (`ClearAll` → `clear_breakpoints`), now also clears `disabled`, and
  pushes the Undo toast (§4.3) carrying the previous `BreakpointBook`.
* Persistence (serde defaults, no migration needed): `Session.disabled_breakpoints:
  Vec<SavedBreakpoint>` and `BreakpointStore.disabled: Vec<(PathBuf, Vec<SavedBreakpoint>)>`
  (`#[serde(default)]`). Old stores load with nothing disabled.
* Exposed read-only to panels (contract): disabled addresses (code gutters draw a `bp_off`
  dot), hit count per address (Run banner "3rd hit"), disabled count + first disabled line
  (status bar "1 DISABLED (LINE 42)").

Tests: extend `rows_describe_each_breakpoint` (file : line format, hits), add
`disable_enable_round_trip`, `hits_count_stops_and_reset_clears`, `clear_all_can_be_undone`,
`disabled_breakpoints_persist` (serde round trip + old-format load).

---------------------------------------------------------------------------------------

## 10. Included file window — RESTYLE

Board: `WinInclude`. Code: `include_viewer.rs:216-430`.

Tool window, width 700, resizable (default height ≈ 14 code lines + chrome), default anchor
over the code panel (x 120, y 150 at 1440×900). Behaviour EXISTS (follow PC, reload on disk
change every 1 s, gutter toggles breakpoints, diagnostics on line numbers).
* Title bar 42: file name (14, bold) · chip "included · read-only" (12, padding 1 × 8, fill
  `raised`, `muted`; hover = today's read-only explanation `include_viewer.rs:319`) · file combo
  (only with > 1 included file, EXISTS) · right: checkbox "Follow PC" (12.5, EXISTS) · ✕.
  (Window id stays `mips-include-viewer`; today's title "Included file: {name}" → just the name.)
* Changed-on-disk banner (when the file is in `cx.stale`): padding 8 × 14, fill `hi_bg`,
  bottom rule 1 px `label`, 12.5 `hi_ink`: "**Changed on disk**" + "{name} was edited after
  assembling — the code below may not match what’s running." + right chip "Re-assemble F3"
  (fill `primary_bg`, `primary_fg`, 600, padding 2 × 8) → `Action::Assemble`. Replaces the
  warning label at `include_viewer.rs:327`.
* Path line (today `include_viewer.rs:326`) moves into the file-name tooltip.
* Code (padding 6 × 0, `mono` 13, row height = font + 12 ≈ 25): gutter 26 (dot 10 px:
  enabled `breakpoint` fill; disabled `bp_off` outline; hover ghost: `panel` fill + 2 px
  `border` outline and row fill `canvas`), line number 32 px right-aligned `faint` (error /
  warning colour when the line has a diagnostic, hover = message, EXISTS), code with syntax
  colours (comments `syn_com`). PC line: fill `hi_bg` + 4 px `label` left bar; right hint
  "next →" (12, 700, `hi_ink`; `glyph_or`). Remove today's PC arrow column (`include_viewer.rs:407`).
* Footer (padding 8 × 14, dashed top rule, 12, `muted`):
  PC elsewhere: "The PC is in {main file} (line {n}), not in this file · the gutter sets
  breakpoints here too · to edit, open {name} in another editor"; PC here: "The PC is on line
  {n} of this file · …"; no program running: "The gutter sets breakpoints here too · to edit,
  open {name} in another editor". (Board text "open macros.asm in Write" applies only if the
  Write area adds read-only include tabs — contract.)
* Errors (unreadable / unknown path) EXIST — render as an error notice inside the body.

---------------------------------------------------------------------------------------

## 11. Reference window (Help ▸ Reference) — NEW

Board: `WinReference` (over Write). Code: NEW `reference_window.rs`, reusing
`panels/reference/{index,pages,markdown,highlight,widgets}.rs` (make the needed items
`pub(crate)`: `RefIndex`, `Page`, `Entry`, `Group`, page renderers, `BrowserState` or an
equivalent shared struct). The Reference dock tab (Write side dock) stays with the Write area.

Modal, `scrim_soft`, 1160×770 (clamped), centered; Esc closes (first Esc clears a non-empty
search); backdrop click closes.
* Title bar 48: "Reference" (16, bold) · segmented tabs "Topics" "Instructions" "Pseudo"
  "Directives" "Syscalls" (each padding 4 × 12, 12.5, 1 px `ink` border, borders collapsed;
  selected fill `primary_bg` text `primary_fg`) · search field (margin-left auto, 260×30, 1 px
  `border`, placeholder "Search everything…", 13 Sans) · ✕.
* Body: nav 270 | content, separated by 1 px `cell_border`.
  * Nav (padding 8 × 0, scroll): rows height 33, padding 0 × 14, gap 8, 13: number column 22 px
    (`mono_small` 11 `faint`) + label; selected row fill `field`, 4 px `accent` bar, 700.
    Topics tab: the 19 topics of `mips_core::docs::topics()` numbered 1–19. Other tabs: entries
    grouped under `section` titles (instruction categories / directive groups / syscall ranges),
    row = mnemonic (`mono` 600) + summary (`muted`, ellipsis), no number column.
    While searching: one flat list of matches across all tabs (tab chips show match counts),
    Enter opens the best match (EXISTS `named_match`).
  * Content (padding 22 × 34, gap 12, `body_lg` 14/22 `body`, vertical scroll): breadcrumb
    (12, `muted`) "{Tab} ▸ {i} of {n}" (+ "‹ Back" link when history exists — keeps today's
    Back/Forward, Alt+←/Alt+→); title `h1`; markdown body (EXISTS renderer) with: inline code
    `mono`; fenced code blocks fill `screen`, text `screen_fg`, `mono` 13/20, padding 12 × 16;
    `##` headings `h2`; lists. (The board's "Who saves what" table needs table support in the
    docs markdown — out of scope here; see open questions.)
  * Action row (gap 10, margin-top 4): primary "Open the example: {title}" when the topic maps
    to an example (`TOPIC_EXAMPLES`, below) → `Action::OpenExample(i)` (goes through the
    unsaved prompt) and closes the window; secondary "Next: {next topic} ›" (last topic: none).

`TOPIC_EXAMPLES` (GUI table, `reference_window.rs`): getting-started → hello.asm;
program-structure → hello.asm; registers-and-conventions → functions.asm; binary-and-hex →
bit_ops.asm; pseudo-instructions → arithmetic.asm; branches-and-loops → loops.asm;
arrays-and-strings → arrays.asm; functions-and-the-stack → factorial.asm; syscalls-and-io →
read_input.asm; floating-point → floating_point.asm; macros-and-eqv → macros.asm;
exceptions-and-interrupts → exception_handler.asm; mmio → keyboard_echo.asm; pipelining →
pipeline_hazards.asm; delay-slots → delay_slots.asm; others none. (Use topic ids from
`mips-core/src/docs/topics.rs`; test that every mapped id and file exists.)

Routing (contract with Write/Shell): Help ▸ Getting started / Reference / header "?" open
this window; `RefTarget`s from F1 and from Write/Assemble panels go to the Write dock tab;
`RefTarget`s raised while in the Run stage (e.g. code-row "Reference: beq") open this window
at that page.

---------------------------------------------------------------------------------------

## 12. Keyboard shortcuts + About — RELAYOUT / RESTYLE

Board: `WinShortcuts`. Code: `dialogs.rs:386-443` → `dialogs/help.rs`; `shortcuts.rs:98-139`.

**Keyboard shortcuts**: modal, `scrim`, width 860, centered; Esc / ✕ / backdrop close.
* Title bar 46: "Keyboard shortcuts" (16, bold) · ✕.
* Body (padding 14 × 18): 3 columns, gap 22. Column: section title (`label` colour,
  `header_rule`) + rows (height 30, dashed bottom rule, 13 action text, key chip right).
  * RUN: Assemble F3 · Continue F5 · Pause F6 · Step F7 · Step back F8 · Toggle breakpoint F9
    · Step over F10 · Step out F11 · Reset F12
  * FILE & EDIT: New Ctrl+N · Open Ctrl+O · Save Ctrl+S · Save as Ctrl+Shift+S · Undo / Redo
    "Ctrl+Z / Y" · Find Ctrl+F · Replace Ctrl+H · Go to line Ctrl+G · Comment line Ctrl+/
  * HELP: "Help for the word under the cursor" F1 · "Text size: View ▸ Larger / Smaller"
    chip "menu"
  Key text = `shortcuts::text()`; combined rows join two shortcuts sharing modifiers as
  "{mods}+{k1} / {k2}".
* Footer (padding 12 × 18, dashed top rule, 12.5 `muted`): "About MIPS/LAB" (`mono` 600 `ink`)
  · "A MIPS32 simulator for teaching · integer, FPU, CP0, pipeline view · built with Rust +
  egui" · right link "Licenses" (opens About).
* `shortcuts::HELP` restructure: `HelpRow { keys: &'static [KeyboardShortcut], label: &str }`,
  sections "RUN", "FILE & EDIT", "HELP"; add `pub const HELP_WORD = F1` (editor keeps handling
  it). Keep test `help_lists_every_shell_shortcut_once` (iterate `keys`), `formats_shortcuts`.
  Today's long descriptions become the rows' hover text.

**About** (Help ▸ About MIPS/LAB, footer "Licenses"): modal, `scrim`, width 480: title bar
"About MIPS/LAB" · body: "MIPS/LAB" `logo` 20 + "Version {CARGO_PKG_VERSION}" (`muted`), today's
two paragraphs (`dialogs.rs:397-406`), "Written in Rust with egui." (`muted`), then a
"LICENSES" section: "IBM Plex Sans and IBM Plex Mono — SIL Open Font License 1.1" (only when
the fonts are bundled), "egui, eframe, egui_extras, egui_dock — MIT or Apache-2.0", "rfd — MIT".
Footer: primary "Close".

---------------------------------------------------------------------------------------

## 13. Statistics window — RESTYLE + NEW cycle bar

Board: `WinStatistics`. Code: `statistics.rs:152-316`.

Tool window, width 560, not resizable (height = content), default anchor x 250 / y 88 (left
of the right dock). Opened by View ▸ Statistics… and by clicking the STEP count in the status
bar (Shell; tooltip `EXECUTED_TOOLTIP`, `status_bar.rs:249`, EXISTS). Live while running
(EXISTS refresh `RUNNING_REFRESH_SECS`).
* Title bar 44: "Statistics" (15) + subtitle "live while running · Back (F8) takes counts back"
  · ✕.
* Total row (padding 12 18 8, baseline): `{total}` (`mono` 30/36, 600) · "instructions
  executed" (14) · right "since {file} was loaded or reset" (12, `muted`). Empty: below it
  "Run or step the program to see its instruction mix." (EXISTS).
* Mix table (margin 0 × 18): header 124 | 64 | 70 | rest, gap 12 — "KIND", "COUNT" (right),
  "SHARE" (right), (bar) — 11, 700, 0.08 em, `muted`, underline `header_rule`. Rows height 27,
  dashed rule, 13: 9×9 swatch + label (tooltip = `MixRow::tip`, EXISTS) · count `mono` right
  (thousands) · share `mono` right "{:.1}%" · bar: 10 px track `raised`, fill = category colour
  (§1.1) width ∝ share. Zero rows: text `disabled`.
* More grid (margin 10 18 0): 136 | 212 | rest, line 26, dashed rules: key (13) · value
  (`mono` 12.5) · hint (11.5 `faint`, ellipsis): "Branches taken" "{t} of {b} ({p}%)" "a taken
  branch makes a pipeline discard what it fetched"; "Memory accesses" "{n} ({p}% of
  instructions)" "loads + stores"; "Exceptions" "{n}" "overflow, address error, trap, …";
  "Interrupts" "{n}" "device or software interrupts taken". (Tooltips EXIST.)
* Pipeline model (margin 14 18 0, padding-top 10, top rule `header_rule`, gap 4): title
  "PIPELINE MODEL" (`section`, `label`); line 13.5 "Last {n} instructions: {c} cycles, CPI
  {cpi:.2} ({steady:.2} without the 4 fill cycles)." (EXISTS); line 12.5 `muted` "{s} stalls,
  {f} flushed slots; {options}." (EXISTS). **NEW** cycle bar: "{c} cycles" (11 `muted`) + bar
  (height 14, 1 px `ink` border) with four segments ∝ issue = instructions, fill = cycles −
  instructions − stalls − squashed (normally 4), stalls, flushed; legend (11.5 `muted`, 9 px
  swatches): "{n} issue", "{fill} fill", "{s} stalls", "{f} flushed". Empty trace: "No
  instructions in the trace yet." (EXISTS).
* Footer (margin-top 14, padding 10 × 18, dashed top rule, 12 `muted`): secondary "Copy as
  text" (EXISTS → `report_text`) + "copies these statistics as plain text" + right "model
  options live in the Pipeline tab". (The board's "shown on the right" refers to the specimen.)
* Add `PipelineSummary::fill_cycles()` and a test that issue + fill + stalls + squashed ==
  cycles for the LOOP program; keep the existing four tests.

---------------------------------------------------------------------------------------

## 14. Export

### 14.1 File ▸ Export in the app menu — RESTYLE (see §2)

Board `WinExportMenu`: with an empty or unassembled editor the state exports are greyed with
the hover reasons; nothing else changes. The board's "WHAT A CLICK DOES" / "WHEN EACH EXPORT
IS AVAILABLE" panels are documentation, not UI. Availability (EXISTS, `commands.rs:270-277`,
`app.rs:681`): empty editor → all greyed "Write a program first."; not assembled → program
image + listing enabled (they assemble a copy, never loading it), state exports greyed;
assembled → all enabled ("as it is now" for state exports).

### 14.2 Export preview sheet — NEW (`export_sheet.rs`)

Board: `WinExportSheet` (over Assemble · stale). Flow change: `Command::Export(kind)` opens
this sheet (kind pre-selected) instead of going straight to the Save dialog. "Save…" then
runs today's `save_export` (rfd Save dialog titled "Export", `app.rs:635`) with the chosen
file name; success/failure notes and Messages entries EXIST.

Modal, `scrim`, 1040×772 (clamped), centered; Esc / ✕ cancel.
* Title bar 48: "Export" (16, bold) · ✕. (Board's "PROPOSED" tag and grey explanation are
  commentary.)
* Stale banner (only when a program is loaded and `doc.needs_assemble()`): padding 9 × 18,
  fill `warn_bg`, bottom rule 1 px `warn`, 12.5/18 `warn_ink`; icon disc 18 px `warn` "!" ·
  "**Source changed since assembling.** {text}" · right chip "Assemble F3" (1 px `warn` border,
  `panel` fill, `ink`, 600) → `Action::Assemble` (sheet stays open, preview refreshes). Texts =
  `reports::stale_export_warning` without its leading clause: state exports "The export shows
  the loaded (previously assembled) program as it is now. Press F3 to assemble your changes
  (that resets the program)."; program exports "The export uses the loaded (previously
  assembled) program. Press F3 first if your changes should be in it." The Messages warning on
  save EXISTS.
* Body: list 320 | preview, separated by 1 px `cell_border`.
  * List (padding 8 × 0, scroll): group titles (padding 8 18 4, `section`, `label`): "PROGRAM
    IMAGE" (TextHex, TextBinary, TextRaw), "MACHINE STATE · AS IT IS NOW" (DataDump,
    MemoryRange, Registers), "LISTING" (Listing). Item (padding 7 × 18, gap 2): label 13.5
    (selected 700, else 500; label = `menu_label()` without "…" except "Memory range…") +
    description 12/16 `muted`, max 2 lines; selected fill `field` + 4 px `accent` bar. Disabled
    items (same rules as the menu) greyed with the reason on hover. Descriptions:
    TextHex "One 32-bit word per line in hexadecimal (e.g. 3c011001); gaps filled with zeros."
    · TextBinary "One word per line, written as 32 binary digits." · TextRaw "4 bytes per
    instruction, little-endian, exactly as it sits in memory." · DataDump ".data, .extern,
    .kdata (.space included), heap and stack in use — current contents." · MemoryRange "Any
    part of memory as it is now: addresses, labels or registers such as $sp." · Registers
    "Integer, HI/LO/PC, floating point and CP0 — in hexadecimal and decimal." · Listing
    "Address, machine code, basic instruction and source line per word, then the data."
    (Add `ExportKind::short_description()`; keep `tooltip()` as hover.)
  * Preview (padding 14 × 20, gap 10): header row: file name (`mono` 14, bold) + meta (12.5,
    `muted`, ellipsis) "{filter_name} (*.{ext}) · {size} · {lines} lines" — size "{n} bytes"
    below 1 KB else "about {x.y} KB"; state exports append " · after {executed} instructions";
    raw binary omits lines. Well: flex, fill `canvas`, 1 px `border`, padding 10 × 12, `mono`
    11.5/18, `ScrollArea::both` showing the first N lines that fit (no wrap), then (12 Sans
    `faint`) "… {k} more lines in the file" or "end of file". Raw bytes: first line "(binary
    file — shown as bytes, lowest address first)", blank line, then rows "{offset hex4}:  {16
    bytes}" (max 8 rows) and "… {k} more bytes in the file".
    MemoryRange: dashed `border` box, centered: "**Choose the range next**" (15) + "Memory
    range… opens its own window: start and end as addresses, labels or registers (0x10010000,
    results+8, $sp-16), then the format." (13.5/20 `body`).
    Errors from `export_data` (e.g. "The program has no data …") replace the well with an error
    notice; primary disabled with that reason.
* Footer (height 58, padding 0 × 18, dashed top rule, gap 10, 13): "File name" (600) + field
  (240×30, `mono` 13, prefilled `default_file_name(stem)`; extension auto-appended if missing,
  EXISTS `with_default_extension`) + hint (12 `muted`, ellipsis) "Save… opens the system Save
  dialog · nothing is re-assembled or reset" (range: "the range window opens next") · right:
  "Cancel" (secondary) + primary "Save…" (range: "Choose range…" → closes the sheet and opens
  §14.3).
* Preview data: compute `export_data(kind)` once per (kind, program Arc ptr, executed count,
  stale flag) and cache; never assemble/load (EXISTS rule `app.rs:672-680`). Large outputs:
  build the preview lazily from the `ExportData` (`lines().take(n)`), count lines with a
  bounded scan.

### 14.3 Export memory range window — RELAYOUT (`range_dialog.rs`)

Board: `WinExportRange` (valid + invalid). Tool window (no scrim), width 600, not resizable,
default anchor x 240 / y 96. Behaviour EXISTS (resolve, quick picks, prefill, `RangeRequest`).
* Title bar 44: "Export memory range" (15) + subtitle "File ▸ Export ▸ Memory range…" · ✕.
* Body (padding 14 × 16, gap 12):
  * Intro (13/19 `body`, examples in `mono`): EXISTS text (`range_dialog.rs:138`).
  * Grid 70 | 260 | rest, gap 8 × 12: "Start" (600) + field (30 high, `mono` 13) + resolution
    note (12 `muted`): when the input is a number and a label sits there "= {label}"; when the
    input is a label/register/expression "= 0x{addr}"; "End" row: same, note "exclusive" for a
    plain address, "= 0x{addr}" for an expression, "{n} bytes" for "+n".
  * Prefill notice (info notice, 12.5): source-specific — Memory tab: "Filled in from the rows
    the Memory tab was showing."; program data: "Filled in with the program’s first data area
    ({label})."; default: "Filled in with 0x10010000 +256."; kept: "Your last range is kept."
    (`open_with` returns the source; NEW `PrefillSource`).
  * Quick picks (12): "Quick picks:" `muted` + chips ".data", "heap", "stack" (padding 2 × 9, 1 px
    `ink` border, `mono`; tooltips EXIST).
  * FORMAT (section title `muted` + `header_rule`): **radio list** replacing today's combo —
    rows height 32, dashed rules: radio 14 + label (13; selected 600) + extension (`mono` 12
    `muted`, right) ".txt" / ".txt" / ".bin" (`RangeFormat::label/extension`, EXISTS).
  * Result line: valid → painted ✓ + "0x{s} - 0x{e−1} ({n} bytes)" (`mono` 13, 600, `accent`);
    invalid → error notice "✕ {message}" (painted ✕) and the offending field gets the 2 px
    `error` border: messages starting "Start:" → Start, "End:" → End, range/span errors → End.
    Messages EXIST verbatim (`range_dialog.rs:29-71`, `export.rs:476-485`), e.g. "The end
    (0x10010000) must be after the start (0x10010058)."
  * Preview (**NEW**): "FIRST LINES OF" (`section` `muted`) + file name (`mono` 11.5, 600, the
    name the save dialog will suggest) + box (fill `canvas`, 1 px `border`, padding 8 × 10,
    `mono` 11/17, height 4 lines): header + first 3 lines of `export::memory_range(...)` for
    the current range and format (cap the computation to the first 64 bytes); raw: "(binary
    file: the {n} bytes exactly as in memory)" + first 16 bytes. Hidden while invalid.
* Footer (padding 10 × 16, dashed top rule, right): "Cancel" + primary "Export…" (disabled
  while invalid: disabled-button style).
* Source changed: export still runs; the Messages warning EXISTS (`app.rs:617`).

---------------------------------------------------------------------------------------

## 15. Persistence and upgrade safety

* No new storage keys. New fields are additive with `#[serde(default)]`:
  `Session.disabled_breakpoints`, `BreakpointStore.disabled`. Old `mips.session` /
  `mips.breakpoints` load unchanged (nothing disabled). Add a test that a JSON/RON string in
  today's format still deserialises.
* `Settings`: no new fields from this area (Phosphor theme value comes from the design-system
  area and must keep `ThemePref` deserialising old values).
* Window positions: egui memory (persisted by eframe) keyed by window `Id`; keep today's ids
  (`mips-settings-window`, `mips-breakpoints`, `mips-statistics`, `mips-include-viewer`,
  `mips-export-range`, `mips-welcome`, `mips-about`, `mips-shortcuts`, `mips-syscall-dialog`,
  `mips-unsaved-prompt`); new: `mips-reference-window`, `mips-export-sheet`, `mips-app-menu`,
  `mips-toasts`. Converting a Window to a Modal ignores old stored positions (harmless).
* Session-restore NotFound now also removes the file from Recent (§4.4).

## 16. Tests (deliberate updates, no silent coverage loss)

| Test | Change |
|---|---|
| `app.rs every_window_renders` (2140) | open every `ShellWindow` incl. Reference, Export sheet (each kind), Breakpoints with disabled rows, toasts of each kind; keep the syscall loop |
| `app.rs` tests matching note texts (2362, 2485, 2675, 2791, 3093, 3118) | keep (status note unchanged); add `toasts_follow_the_surface_policy` |
| `dialogs titles_and_escape`, `hints_explain_status_codes`, `pending_op_verbs`, `message_kinds_have_labels` | updated as described in §6–§8 |
| `dialogs hints_predict_the_status_the_syscall_returns` | unchanged contract, reads `.status` |
| `settings_ui` tests | §5 list |
| `breakpoint_list` tests | §9 list |
| `statistics` tests | + `cycle_breakdown_adds_up` |
| `range_dialog` tests | + error-field mapping, prefill source, preview lines |
| `menus` tests | keep; + `app_menu_lists_every_shell_shortcut`, `app_menu_offers_every_export_once`, `disabled_items_are_greyed_not_hidden` |
| `shortcuts` tests | adapt to `HelpRow.keys` |
| `toolbar ui_glyphs_render` (or a new `windows_glyphs_render`) | add every glyph used by window code; assert painted icons for missing ones |
| `notify` / `toasts` | new unit tests: lifetimes 6/10/sticky, hover pause, max 3 with error priority, dedupe, undo expiry, `status_note` = newest |
| `args an_unclosed_quote_is_reported` | new wording |
| egui_kittest | where practical, query by AccessKit label ("Save & quit", "Disable all") instead of internal flags |

---------------------------------------------------------------------------------------

## 17. Work packages and waves

File-disjoint within a wave. "Shell" = the area that owns `app.rs`, the header, status bar
and dock model; it is expected to split `app.rs` in wave 1 so that window plumbing lives in
`app/windows.rs` (owned here).

* **Wave 1 (contracts / infra)**: WINDOWS-01 chrome kit, WINDOWS-02 notifier model,
  WINDOWS-03 `dialogs/` split + `WindowsState` extraction + **stub files and `mod` lines in
  `main.rs` for every new module of this area** (`notify.rs`, `toasts.rs`, `export_sheet.rs`,
  `reference_window.rs`, `ui/window_chrome.rs`, `ui/menu_kit.rs`, `ui/icons.rs`) so that wave-2
  packages never touch `main.rs`, WINDOWS-04 menu kit, WINDOWS-19 painted icons (if not
  provided by the design-system area).
* **Wave 2 (features, disjoint files)**: WINDOWS-05 app menu (`menus.rs`), WINDOWS-06
  Settings (`settings_ui.rs`, `args.rs`), WINDOWS-07 syscall dialogs (`dialogs/syscall.rs`),
  WINDOWS-08 unsaved prompt (`dialogs/unsaved.rs`), WINDOWS-09 welcome (`dialogs/welcome.rs`),
  WINDOWS-10 shortcuts + about (`dialogs/help.rs`, `shortcuts.rs`), WINDOWS-11 breakpoints
  (`breakpoint_list.rs`, `persist.rs`), WINDOWS-12 included file (`include_viewer.rs`),
  WINDOWS-13 statistics (`statistics.rs`), WINDOWS-14 memory range (`range_dialog.rs`),
  WINDOWS-15 export sheet (`export_sheet.rs`, `export.rs` helpers), WINDOWS-16 toasts layer
  (`toasts.rs`), WINDOWS-17 reference window (`reference_window.rs`).
* **Wave 3 (integration)**: WINDOWS-20 wiring in `app/windows.rs` + Shell hooks (note call
  sites, export flow, breakpoint book, session toasts, modal_open), WINDOWS-18 context-menu
  content in panel files (coordinate with their owners).

---------------------------------------------------------------------------------------

## 18. Shared contracts this area needs

1. **Theme tokens** (`theme::Tokens`, per theme Light/Dark/Phosphor) with every name in
   §1.1, including the new `scrim_soft/scrim/scrim_strong`, `on_scrim`, `control_border`,
   `shadow_context`, and egui `Shadow` values per theme.
2. **Typography roles** (§1.2) with Plex weight families + fallback, `extra_letter_spacing`
   support, and `glyph_or(ctx, char, ascii_fallback)`.
3. **Basic widgets** (if the design-system area owns them): button roles (Primary,
   Secondary, Emphasis, DangerOutline, Link, Disabled-with-reason), checkbox16, radio14,
   field with states, chip, key chip, notice tints, focus ring.
4. **Commands**: `ShellWindow::{Settings(Option<SettingsPage>), About, Shortcuts, Welcome,
   Breakpoints, Statistics, Reference(Option<RefTarget>)}`, `SettingsPage`,
   `Command::Export(kind)` now opens the sheet, `EditorCommand::{Cut, Copy, Paste}`,
   `UiState.{edit_can_undo, edit_can_redo}`.
5. **Notifier** (`notify.rs`, from WINDOWS-02): Shell's status bar renders
   `status_note()`; all `note()` call sites go through it.
6. **Shell header hooks**: logo button `Response` for the app menu; "Breakpoints N" button,
   gear (Settings), "?" (Reference window); `workspace_rect()` / bottom-chrome height for the
   toast anchor; `modal_open()` consulted before consuming shortcuts.
7. **Dock model**: list of user-toggleable docks (label, open) for VIEW; "Reset layout"
   returns the previous layout (Undo); `Action::ShowExamples` (Write ▸ Examples tab); focus
   target for "Open Messages" (Console dock ▸ Messages tab).
8. **Breakpoint book** read access for panels (`disabled_addrs`, `hits(addr)`,
   `disabled_count`, first disabled line) and a hit-recording hook from the run loop.
9. **Document**: `unsaved_edits() -> Option<u64>` (revision − saved_revision),
   `dirty_since() -> Option<SystemTime>`; **clock**: `hh_mm(SystemTime) -> Option<String>`
   (local time; needs a dependency — open question).
10. **Reference module API**: `pub(crate)` index/page/render items for the window; routing rule
   for `RefTarget` (dock tab vs window) shared with the Write area.
11. **Brand constant** `APP_BRAND = "MIPS/LAB"` (welcome, about, prompts, app menu).
12. **ThemePref::Phosphor** (design-system area) for the menu and the Display cards.
13. **Run-area features** behind new context-menu items: "Show in Pipeline" (select trace
   row), "Watch this variable", per-variable "Show as signed / hex / char".
14. **Editor highlighter** reusable for the Settings ▸ Editor preview (and ideally the
   Included file window, replacing its private highlighter — one highlighter, see risks).

## 19. Open questions

1. Brand: should the OS window title and About change from "MIPS Assembly Simulator" to
   "MIPS/LAB" everywhere (`app.rs:122`)?
2. Default sample: the boards assume fact.asm; the app loads hello.asm (`examples.rs:181`).
   Switch the default to factorial.asm, or keep hello.asm and adapt the Welcome copy (spec
   assumes adapt)?
3. Local time ("since 10:38", "from 10:41") needs a time-zone source (e.g. `chrono` with
   `clock`, or `jiff`). Add a dependency, or drop the times?
4. Settings as a modal (design dims the app) blocks dock interaction while open; acceptable,
   or keep it a non-modal tool window with the same chrome?
5. Toast policy (§4.3): confirm which Info notes get cards; confirm sticky Error toasts.
6. Export sheet always interposes before the Save dialog — add a "skip preview" preference?
7. Breakpoint hit counts are not rewound by Back (F8) — acceptable?
8. Removing the Settings menu quick toggles, Run ▸ Speed, View ▸ Go to panel and Help ▸
   Syscall reference from the menus (features remain elsewhere) — confirm.
9. The Reference board shows a table ("Who saves what") the docs markdown cannot express
   (`docs/mod.rs:129` "No tables"). Extend the docs format (mips-core content) or drop tables?
10. Context-menu additions live in panel files owned by other areas (text_segment, symbols,
   Run code view) and depend on Run-area features (watch list, per-variable format) — who
   implements, and in which wave?
11. Dark/Phosphor scrim, `on_scrim`, `control_border`, `shadow_context` values are derived
   here (not in the design system) — confirm with the design-system owner.
12. Follow-system theme card swatch: split Light/Dark (spec) vs the board's light-grey swatch.
13. Should the Included file footer say "open … in Write" (requires read-only include tabs in
   the Write stage) or "in another editor" (today's capability)?
