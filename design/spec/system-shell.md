# Area spec · SYSTEM-SHELL — design system, themes, app shell, stage model

Status: implementation blueprint for the "LAB Workbench (Blueprint)" overhaul.
Owner area id: `SYSTEM` (change ids `SYSTEM-NN`).
Design sources (read-only): `DesignSystem.dc.html` (theme = light | dark | phosphor), `WbRunDark`, `WbRunPhosphor`,
`WbNarrow` (width = 1280 | 1024), the headers/status bars of `WbWrite` / `WbAssemble` / `WbRun` (all 28 run states),
`WbWindow kind=menus`, `WbWindow kind=welcome` (restore toasts), `WbWindow2 kind=toasts`.
Boards rendered for this spec: `scratchpad/planshots/system-shell/*.png`.

Legend used in every table: **EXISTS** (works today, file ref given) · **RESTYLE** (same behaviour, new look) ·
**RELAYOUT** (same parts, new place/structure) · **NEW** (not in the app today; "(proposed)" on the boards means NEW and in scope).

---

## 0. Decisions in one page

1. **Three stages, three docks.** The app shows exactly one *stage* at a time: `Write`, `Assemble`, `Run`.
   Each stage owns its own `egui_dock::DockState<Tab>` (plus a fourth, `run_compact`, used for Run when the window is
   narrow). Only the active stage's DockArea is drawn, so one `Panels` instance can serve tabs in several stages.
2. **The primary pane of a stage is a dock tab whose leaf has a hidden tab bar** (`Editor`, `TextSegment` = "Listing",
   `Code`). It is not closeable, not allowed in floating windows, and the shell re-asserts these invariants every frame
   (normalisation pass). Side docks are ordinary egui_dock leaves (draggable tabs, resizable 16 px gaps, may float).
3. **Tab enum is append-only: 12 → 25 variants**, no renames (serde names frozen). `Devices` shows Bitmap + Keyboard
   together; the full `Bitmap` / `Keyboard` tabs stay as *optional* Run tabs (not in the default layout, closeable,
   reachable from VIEW ▸ Go to panel and Pop out). Every tab has one *home stage* and one *home group*.
4. **Persistence moves to new keys** (`mips.wb.*`), decoded per stage, validated and repaired. The old `mips.dock` is
   never decoded into the new model and never written again (so a downgrade still finds its old layout); its presence
   triggers a one-time notice "Panel layout reset for the new Write · Assemble · Run workbench." (toast + Messages).
5. **Stage switching**: header stage tabs, `Ctrl+1/2/3` (NEW), and automatic switches tied to commands
   (F3 → Assemble when "Show the Text Segment" is on; F5/F7/F10/F11/F8/F12 → Run; "Edit source" → Write; input wait → Run).
   Navigation actions are stage-aware (aliases such as Inspector ⇄ Encoding) instead of always jumping.
6. **Tokens**: `theme::Palette` is extended with every DesignSystem token for Light (Blueprint), Dark (warm graphite)
   and Phosphor (NEW). Existing field names stay (re-pointed to the new values) so untouched panels restyle for free.
   `ThemePref` gains `Phosphor`; default stays `Dark`.
7. **Fonts**: a font hook registers IBM Plex Sans/Mono when the TTFs exist under `crates/mips-gui/assets/fonts`
   (build-script cfg), otherwise egui's defaults; weight families are always registered so code never panics.
   Glyphs missing from egui's default fonts (▾ ● ▲ ✕ ✓ ◀ ▶ ❚ ⤢ → …) are **painted** by `wb::icons`, never typed.
8. **Chrome**: menu bar + toolbar are replaced by a 56 px header (logo = app menu, stage tabs, per-stage controls,
   right group). Status bar becomes the 34 px dark "caps" bar with a coloured lead. Run adds the 30 px history bar
   (content owned by the RUN area). Notes become **toasts** (NEW) as well as the status-bar right text.
9. **Responsive**: `LayoutMode::{Wide ≥ 1360, Medium ≥ 1100, Compact < 1100}` (content width, points). Compact merges
   the Run side docks, turns the console into a 40 px drawer and moves Out/Reset/Speed/Breakpoints into `More ▾`.
10. **Cross-area ownership** (aligned with the sibling specs `windows.md`, `run-code-top.md`, `run-bottom-console.md`,
    `write-assemble.md` in this folder):
    * SYSTEM owns tokens, fonts, the `wb` kit (incl. icons and menu rows), the header (logo button, stage tabs,
      stage toolbars, right group), the status bar, the stage/dock model and persistence, and the `app.rs` frame loop
      and routing.
    * WINDOWS owns the app-menu **panel** (`menus.rs`), the notifier + toast cards (`notify.rs`, `toasts.rs`),
      window chrome (`ui/window_chrome.rs`, built on `wb`), the Reference window, session-restore toasts and every
      dialog. §7 and §9 below are the shell-side requirements those modules must meet, not a second implementation.
    * RUN owns `run_state.rs` (`RunSituation`, `classify`) and `run_controls.rs` (`RunControls`): the header renders
      `RunControls` and the status bar maps `RunSituation` to the texts of §8.2. RUN also owns `history_bar.rs`,
      `panels/code_view`, `panels/machine.rs`, `panels/devices.rs`.
    * WRITE-ASSEMBLE owns `BuildReport` (`doc.last_build`) consumed by the Assemble status line and header, and the
      Write/Assemble panels. RUN-BOTTOM-CONSOLE owns the Registers/FPU/CP0/Memory/Stack/Variables/Console/Messages panels.

---

## 1. Design tokens (theme.rs)

### 1.1 Token table (all three themes)

Hex values are exact. "cr" = contrast on that theme's `panel` (status-* on `status` bg, *-ink on the role tint).
`Palette field` = the Rust field that carries the token (**new** = field added by SYSTEM-01; existing fields keep their
names and are re-pointed).

| Token | Role | Light · Blueprint | Dark · warm graphite | Phosphor (NEW) | Palette field |
|---|---|---|---|---|---|
| canvas | window background (+ grid) | `#F3F6FA`, grid `#DCE5F0` 1 px / 24 px | `#1E1F22`, grid `#25272B` | `#050805`, scanlines | `canvas`, `grid` (new) |
| panel | docks, header, dialogs | `#FFFFFF` | `#2B2D31` | `#070B07` | `panel` (new) |
| raised | tab strips, hover, track | `#EEF2F8` | `#35373C` | `#0E1A0E` | `raised` (new) |
| field | tinted wells, running line | `#E8EEF8` | `#383A40` | `#13240F` | `field` (new) |
| input-bg | text inputs | `#FFFFFF` | `#1E1F22` | `#050805` | `input_bg` (new) |
| ink | primary text | `#10233F` 15.74 | `#F2F3F5` 12.42 | `#7CFC9A` 15.33 | `ink` (new) |
| body | paragraphs, notes | `#2C3E58` 10.84 | `#DBDEE1` 10.21 | `#6EE88B` 12.81 | `body` (new) |
| muted | captions, inactive tabs | `#4A5B74` 6.91 | `#B5BAC1` 7.07 | `#5ED27E` 10.37 | `muted` (existing) |
| faint | line numbers, comments | `#5F7088` 5.05 | `#949BA4` 4.92 | `#3FA35A` 6.22 | `faint` (new) |
| disabled | disabled controls (exempt) | `#9AABC2` 2.34 | `#6D6F78` 2.76 | `#2E6B3D` 3.10 | `disabled` (new) |
| accent | active stage, links, info | `#1F5FD1` 5.81 | `#E8915A` 5.67 | `#C8FFD4` 17.65 | `accent` (new); `info` (existing) = accent |
| on-accent | text on accent fills | `#FFFFFF` | `#1E1F22` | `#050805` | `on_accent` (new) |
| label | code labels, section titles | `#C2410C` 5.18 | `#F0B232` 7.30 | `#E6FFEC` 18.76 | `label` (new); `syn_label` = label |
| highlight | current line, changed values (fg / bg) | `#9A3412` / `#FFF1D6` | `#F0B232` / `#3A3226` | `#050805` / `#7CFC9A` | `hi_ink`, `hi_bg` (new); `changed` = hi_ink, `changed_bg` = hi_bg |
| border | fields, chips, cells | `#9AABC2` | `#4E5058` | `#2E6B3D` | `border` (new) |
| dashed | row rules, soft separators | `#B7C4D6` | `#3F4147` | `#1F4A2A` | `dashed` (new) |
| cell-border | grid cells, menu rules | `#DCE5F0` | `#3F4147` | `#1F4A2A` | `cell_border` (new) |
| frame | panel outline | 2 px `#10233F` | 1 px `#4E5058` | 1 px `#7CFC9A` | `frame: Stroke` (new) |
| rule | inner rules under headers | 1 px `#10233F` | 1 px `#3F4147` | 1 px `#2E6B3D` | `rule: Stroke` (new) |
| header-rule | header bottom / history top | 2 px `#10233F` | 1 px `#3F4147` | 1 px `#7CFC9A` | `header_rule: Stroke` (new) |
| error (fg / tint) | errors, exceptions | `#B91C1C` / `#FDECEC` | `#F2777A` / `#3D2526` | `#FF6B6B` / `#2A0E0E` | `error` (existing), `error_bg` (new) |
| error-ink | text on error tint | `#7F1D1D` 8.77 | `#FBD0D1` 10.09 | `#FF9B9B` 8.92 | `error_ink` (new) |
| ok (fg / tint) | exited, ready, RX ready | `#15803D` / `#ECFDF3` | `#6FCF97` / `#22332A` | `#7CFC9A` / `#0E1A0E` | `success` (existing) = ok, `ok_bg` (new) |
| ok-ink | text on ok tint | `#14532D` 8.64 | `#BFEFD2` 10.47 | `#7CFC9A` 13.85 | `ok_ink` (new) |
| warn (fg / tint) | warnings, exit ≠ 0 | `#B45309` / `#FFF6E5` | `#F0B232` / `#352C1A` | `#FFC857` / `#211A08` | `warning` (existing) = warn, `warn_bg` (new) |
| warn-ink | text on warn tint | `#7C2D12` 8.73 | `#F7D58A` 9.72 | `#FFD98A` 12.78 | `warn_ink` (new) |
| info (line / tint / ink) | handler, interrupt banners | `#1F5FD1` / `#E8EEF8` / `#10233F` | `#E8915A` / `#35373C` / `#F2F3F5` | `#C8FFD4` / `#0E1A0E` / `#7CFC9A` | `info` (existing), `info_bg`, `info_ink` (new) |
| status (fg / bg) | status bar | `#E8EEF8` / `#10233F` | `#DBDEE1` / `#111214` | `#050805` / `#7CFC9A` | `status_fg`, `status_bg` (new) |
| status-ok | running, exited 0 | `#7FD8A0` 9.17 | `#6FCF97` 9.86 | `#050805` 15.57 | `status_ok` (new) |
| status-warn | waiting, rewound, exit ≠ 0 | `#F0B232` 8.33 | `#F0B232` 9.92 | `#050805` 15.57 | `status_warn` (new) |
| status-error | breakpoint, stopped | `#F87171` 5.69 | `#F2777A` 6.87 | `#050805` 15.57 | `status_error` (new) |
| status-info | sleeping, handler | `#93C5FD` 8.73 | `#E8915A` 7.70 | `#050805` 15.57 | `status_info` (new) |
| breakpoint (on / off) | gutter dot | `#B91C1C` / `#9AABC2` | `#F2777A` / `#6D6F78` | `#FF6B6B` / `#2E6B3D` | `breakpoint` (existing), `breakpoint_off` (new) |
| focus | keyboard focus ring | `#1F5FD1` solid | `#F0B232` solid | `#E6FFEC` **dashed** | `focus`, `focus_dashed: bool` (new) |
| primary (fg / bg) | Continue / Run / Assemble fill | `#FFFFFF` / `#10233F` | `#1E1F22` / `#F2F3F5` | `#050805` / `#7CFC9A` | `primary_fg`, `primary_bg` (new) |
| pause (fg / bg) | Pause fill while running | `#FFFFFF` / `#C2410C` | `#1E1F22` / `#F0B232` | `#050805` / `#FFC857` | `pause_fg`, `pause_bg` (new) |
| tab-on (fg / bg) | active stage tab | `#FFFFFF` / `#1F5FD1` | `#1E1F22` / `#E8915A` | `#050805` / `#C8FFD4` | `tab_on_fg`, `tab_on_bg` (new) |
| tab-bar | active dock-tab underline | 3 px `#1F5FD1` | 3 px `#E8915A` | 3 px `#7CFC9A` | `tab_bar` (new) |
| button (bg / hover / border / width) | header & dialog buttons | `#FFFFFF` / `#EEF2F8` / `#10233F` / 2 | `#383A40` / `#404249` / `#4E5058` / 1 | `#050805` / `#0E1A0E` / `#7CFC9A` / 1 | `btn_bg`, `btn_hover`, `btn_border`, `btn_border_w` (new) |
| disabled-border | disabled control border | `#DCE5F0` | `#3F4147` | `#1F4A2A` | `disabled_border` (new) |
| key (on / off) | shortcut text inside buttons | `#4A5B74` / `#B7C4D6` | `#B5BAC1` / `#5C5E66` | `#5ED27E` / `#2E6B3D` | `key`, `key_off` (new) |
| radius (panel / button) | corners | 0 / 0 | 8 / 6 | 0 / 0 | `radius`, `btn_radius` (new, u8) |
| shadow (dialog) | dialogs | `8 8 0` ink 25 % = rgba(16,35,63,.25) | `0 8 24` black 45 % | ring 1 px `#7CFC9A` + glow 18 rgba(124,252,154,.25) | `shadow: egui::Shadow` (new) |
| shadow-menu | menus, app menu | `8 8 0` ink 18 % | `0 8 16` black 40 % | glow 14 rgba(124,252,154,.25) | `shadow_menu` (new) |
| shadow-pop | popovers, toasts | `4 4 0` ink 15 % (toasts use 25 %) | `0 4 12` black 35 % | glow 10 rgba(124,252,154,.2) | `shadow_pop` (new) |
| glow | Phosphor text glow | none | none | `0 0 4 rgba(124,252,154,.45)` — **not rendered in egui** (see 1.4) | — |
| scrim-soft (windows) | Reference backdrop | rgba(16,35,63,.20) | rgba(0,0,0,.30) | rgba(5,8,5,.45) | `scrim_soft` (new; values from windows.md §1.1) |
| scrim (windows) | Settings, Welcome, Shortcuts, Unsaved, Export sheet | rgba(16,35,63,.35) | rgba(0,0,0,.45) | rgba(5,8,5,.60) | `scrim` (new) |
| scrim-strong (windows) | syscall dialogs | rgba(16,35,63,.45) | rgba(0,0,0,.55) | rgba(5,8,5,.70) | `scrim_strong` (new) |
| on-scrim (windows) | caption printed on the scrim | `#FFFFFF` | `#F2F3F5` | `#7CFC9A` | `on_scrim` (new) |
| control-border (windows) | checkbox / radio outline (≥ 3 : 1 non-text) | 2 px `#10233F` | 1.5 px `#B5BAC1` | 1 px `#7CFC9A` | `control_border: Stroke` (new) |
| shadow-context (windows) | context menus | `6 6 0` rgba(16,35,63,.22) | = shadow-menu | = shadow-menu | `shadow_context` (new) |

Code-line state tokens (used by Editor, Listing, Run Code, Include viewer):

| Token | Light | Dark | Phosphor | Palette field |
|---|---|---|---|---|
| cur (current/next line bg, 4 px bar, ink) | `#FFF1D6`, bar `#C2410C` | `#3A3226`, bar `#F0B232` | `#7CFC9A`, bar `#E6FFEC`, **ink `#050805` (syntax colours off)** | `current_line_bg` (existing) = cur_bg; `pc_marker` (existing) = cur_bar; `cur_ink: Option<Color32>` (new) |
| run (running line bg, 4 px bar) | `#E8EEF8`, `#1F5FD1` | `#35373C`, `#E8915A` | `#0E1A0E`, `#C8FFD4` | `run_bg`, `run_bar` (new) |
| bad (error line bg, 4 px error bar) | `#FDECEC` | `#3D2526` | `#2A0E0E` | `bad_bg` (new) |
| warn line bg | `#FFF6E5` | `#352C1A` | `#211A08` | `warn_line_bg` (new) |
| changed value (outline / bg / name / value) | 2 px `#C2410C` / `#FFF1D6` / `#9A3412` / `#10233F` | 1 px `#F0B232` / `#3A3226` / `#F0B232` / `#F2F3F5` | 1 px `#7CFC9A` / `#7CFC9A` / `#050805` / `#050805` | `chg_border: Stroke`, `chg_bg`, `chg_name`, `chg_value` (new) |
| datapath CPU part (border / bg / fg) | `#1F5FD1` / `#E8EEF8` / `#10233F` | `#E8915A` / `#35373C` / `#F2F3F5` | `#7CFC9A` / `#0E1A0E` / `#7CFC9A` | `cpu_border`, `cpu_bg`, `cpu_fg` (new) |
| datapath memory part | `#C2410C` / `#FFF1D6` / `#10233F` | `#F0B232` / `#3A3226` / `#F2F3F5` | `#7CFC9A` / `#7CFC9A` / `#050805` | `mem_border`, `mem_bg`, `mem_fg` (new) |
| datapath idle part | border `#DCE5F0`, fg `#9AABC2` | `#3F4147`, `#6D6F78` | `#1F4A2A`, `#2E6B3D` | `off_border`, `off_fg` (new) |
| screen (bitmap/MMIO display) | `#10233F` / fg `#E8EEF8` | `#111214` / `#DBDEE1` | `#0E1A0E` / `#7CFC9A` | `screen`, `screen_fg` (new) |

Pipeline stage chips (`stage: [(bg, fg); 7]`, new field, order IF, ID, EX, MEM, WB, stall `**`, flushed `×`):

| | IF | ID | EX | MEM | WB | ** stall | × flushed |
|---|---|---|---|---|---|---|---|
| Light | `#E8EEF8`/`#10233F` | `#D5E1F5`/`#10233F` | `#1F5FD1`/`#FFFFFF` | `#C2410C`/`#FFFFFF` | `#10233F`/`#FFFFFF` | `#FFF1D6`/`#9A3412` | `#F3F6FA`/`#9AABC2` |
| Dark | `#35373C`/`#F2F3F5` | `#4E5058`/`#F2F3F5` | `#E8915A`/`#1E1F22` | `#F0B232`/`#1E1F22` | `#F2F3F5`/`#1E1F22` | `#3A3226`/`#F0B232` | `#25272B`/`#6D6F78` |
| Phosphor | `#0E1A0E`/`#7CFC9A` | `#1F4A2A`/`#C8FFD4` | `#7CFC9A`/`#050805` | `#C8FFD4`/`#050805` | `#E6FFEC`/`#050805` | `#211A08`/`#FFC857` | `#050805`/`#2E6B3D` |

Syntax (`syn_*`, existing fields re-pointed; new `syn_bold: [bool; 2]` = instruction, label weight 600 Light/Dark, 700 Phosphor):

| kind | Light | Dark | Phosphor | weight |
|---|---|---|---|---|
| instruction | `#1F5FD1` | `#E8915A` | `#C8FFD4` | 600 (Ph 700) |
| pseudo-op | `#0E7490` | `#F2B48A` | `#A8F5BC` | 400 |
| directive | `#7E22CE` | `#C8A2E0` | `#E6FFEC` | 400 |
| register | `#10233F` | `#F2F3F5` | `#7CFC9A` | 400 |
| number | `#15803D` | `#8FD19E` | `#7CFC9A` | 400 |
| string | `#9A3412` | `#E3C08D` | `#B8F7C6` | 400 |
| comment | `#5F7088` (= faint) | `#949BA4` | `#3FA35A` | 400 |
| label | `#C2410C` | `#F0B232` | `#E6FFEC` | 600 (Ph 700) |
| macro | `#A21CAF` | `#E39BD0` | `#A8F5BC` | 400 |

`fields: [Color32; 8]` (instruction bit-field colours, existing) — the boards draw fields as neutral cells, so keep
distinct hues for the Inspector/Encoding owners to use or drop: Light `[#B91C1C, #1F5FD1, #15803D, #B45309, #7E22CE,
#0E7490, #A21CAF, #4A5B74]`; Dark `[#F2777A, #E8915A, #6FCF97, #F0B232, #C8A2E0, #8FD19E, #E39BD0, #B5BAC1]`;
Phosphor `[#C8FFD4, #7CFC9A, #E6FFEC, #A8F5BC, #FFC857, #B8F7C6, #FF9B9B, #5ED27E]`.

### 1.2 Contrast rules (verbatim from the board, enforced by tests)

* Text tokens must reach 4.5 : 1 on panel, canvas and field. `theme_audit` already enforces this for theme.rs; extend it to these tokens.
* `faint` is for panel and canvas only. On raised, field or any tinted row (current, running, warning, error) use `muted` instead.
* Light: label, ok and warn text never sit on field; Dark: error text never sits on field. Use panel or the role's own tint.
* Phosphor's highlight is inverted: everything on it turns `#050805` and syntax colours switch off (`cur_ink = Some(#050805)`).
* Disabled text (2.3 – 3.1 : 1) is exempt, but disabled controls also lose their strong border.
* Never colour alone: breakpoints are dots, errors start with ✕, warnings with ⚠, changed values get an outline.

Known failing pairs (documented exceptions, the test must list them explicitly, nothing else may fail):
faint on raised (L 4.49, D 4.24), faint on running line (L 4.33, D 4.24), label on field (L 4.44), ok on field (L 4.30),
warn on field (L 4.31), error on field (D 4.17).

### 1.3 Theme identity & access (contract)

```rust
// theme.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThemeId { Light, Dark, Phosphor }
pub const LIGHT: Palette = …;   // Blueprint values above
pub const DARK: Palette = …;    // warm graphite values above
pub const PHOSPHOR: Palette = …;
impl ThemeId { pub fn palette(self) -> &'static Palette; pub fn from_visuals(v: &egui::Visuals) -> ThemeId }
pub fn palette(ui: &Ui) -> Palette;          // EXISTS, now = ThemeId::from_visuals(ui.visuals()).palette()
pub fn palette_ctx(ctx: &Context) -> Palette; // EXISTS, same rule on ctx.global_style()
```
`from_visuals`: `!dark_mode → Light`; `dark_mode && panel_fill == PHOSPHOR.panel → Phosphor`; else `Dark`. No global
state, so every test that only calls `ctx.set_theme(Theme::Light|Dark)` keeps working (it gets LIGHT/DARK).

### 1.4 egui Visuals built from the palette (appearance.rs, SYSTEM-02)

`appearance::visuals(id: ThemeId) -> egui::Visuals`; `apply()` installs Light visuals into the light style and
Dark **or** Phosphor visuals into the dark style (`ctx.all_styles_mut` / `ctx.set_visuals_of`).

| Visuals field | value |
|---|---|
| `dark_mode` | Light false, Dark/Phosphor true |
| `panel_fill`, `window_fill` | panel |
| `extreme_bg_color`, `text_edit_bg_color` | input-bg (Some) |
| `faint_bg_color` | raised · `code_bg_color` field |
| `window_stroke` | frame stroke (2 px ink / 1 px border / 1 px ink-green) |
| `window_corner_radius`, `menu_corner_radius` | radius (0 / 8 / 0) |
| `window_shadow` | Light `Shadow{offset:[8,8], blur:0, spread:0, color:rgba(16,35,63,64)}`; Dark `{[0,8],24,0,rgba(0,0,0,115)}`; Phosphor `{[0,0],18,0,rgba(124,252,154,64)}` |
| `popup_shadow` | shadow-menu (Light `[8,8]` 0 alpha 46; Dark `[0,8]` 16 alpha 102; Phosphor `[0,0]` 14) |
| `hyperlink_color` | accent · `warn_fg_color` warn · `error_fg_color` error |
| `weak_text_color` | `Some(muted)` |
| `selection.bg_fill` / `.stroke` | Light `#DCE5F0` / 2 px `#1F5FD1` (accent on it 4.57) · Dark `#35373C` / 2 px `#E8915A` (4.89) · Phosphor `#13240F` / 2 px `#C8FFD4` |
| `widgets.noninteractive` | bg/weak_bg panel, `bg_stroke` 1 px dashed-token colour (separators), `fg_stroke` ink, radius radius |
| `widgets.inactive` | bg/weak_bg btn_bg, `bg_stroke` btn_border_w × btn_border, fg ink, radius btn_radius, `expansion 0` |
| `widgets.hovered` | bg/weak_bg btn_hover, same stroke, fg ink, expansion 0 |
| `widgets.active` | bg/weak_bg field, same stroke, fg ink, expansion 0 |
| `widgets.open` | bg raised, same stroke |
| `text_cursor.stroke` | 2 px accent (Phosphor `#7CFC9A`) |
| `handle_shape` | Light/Phosphor `Rect{aspect_ratio:0.5}`, Dark `Circle` |
| `striped` | false |

Spacing (both styles): keep `button_padding (6,3)` from today (`appearance.rs:62`); header/toolbar controls use the
wb kit (fixed 36 px height), so global `interact_size` is not changed (protects every panel layout and test).

Phosphor extras (NEW): (a) `apply()` maps **every** text role to monospace in the dark style (see §2.2) — no font
reload; (b) a scanline overlay is painted once per frame on `Order::Foreground` over the whole content rect:
1 px horizontal lines every 3 px, `rgba(0,0,0,71)` (= 0.28), one `Mesh`, skipped when the window is not Phosphor;
(c) the CSS text glow is **not** reproduced (egui has no cheap text shadow) — accepted deviation.

---

## 2. Typography

### 2.1 Font hook (NEW, SYSTEM-03) — `crates/mips-gui/src/fonts.rs` + `crates/mips-gui/build.rs`

* Expected files (SIL OFL 1.1, copy `OFL.txt` alongside): `assets/fonts/IBMPlexSans-Regular.ttf`, `-Medium.ttf`,
  `-SemiBold.ttf`, `-Bold.ttf`, `IBMPlexMono-Regular.ttf`, `-Medium.ttf`, `-SemiBold.ttf`.
* `build.rs`: `println!("cargo::rustc-check-cfg=cfg(mips_plex_fonts)")`; if all seven files exist →
  `println!("cargo::rustc-cfg=mips_plex_fonts")`; `cargo::rerun-if-changed=assets/fonts`. (Avoids `include_bytes!`
  of missing files; keeps clippy's `unexpected_cfgs` quiet.)
* `fonts::install(ctx: &egui::Context)` builds `FontDefinitions::default()` and, under `cfg(mips_plex_fonts)`, inserts
  `FontData::from_static(include_bytes!(…))` for each file. Family table (the egui default fonts always stay as
  fallbacks at the end of every list, so symbols/emoji keep rendering):

| family | first font (Plex present) | fallback (no Plex) |
|---|---|---|
| `Proportional` | `plex-sans-400` | egui default proportional list |
| `Monospace` | `plex-mono-400` | egui default monospace list |
| `Name("sans-500")`, `Name("sans-600")`, `Name("sans-700")` | `plex-sans-500/600/700` | copy of default proportional list |
| `Name("mono-500")`, `Name("mono-600")` | `plex-mono-500/600` | copy of default monospace list |

* The named families are **always** registered (fallback copies), so `FontFamily::Name("sans-600")` never panics.
  `install()` also stores a marker `ctx.data_mut(|d| d.insert_temp(Id::new("mips-fonts"), true))`.
* Called from `MipsApp::new` (before `appearance::apply`) and from every test harness constructor that renders panels
  (`app.rs` tests `Harness::new`, `panels/registers/test_support.rs`, `panels/text_segment/test_support.rs`, …).
  Safety net: `wb::text::family(ctx, weight)` returns the named family only when the marker is present, otherwise
  `Proportional`/`Monospace` — so a harness that forgot `install` degrades instead of panicking.
* Glyph policy: Plex covers Latin-1, punctuation (— – “ ” ‘ ’ … ·) and, in Plex, arrows. egui's defaults lack
  ▾ ▸ ▴ ◀ ▶ ❚ ● ▲ ✕ ✓ ⇧ ⤢ → ← ↶ ↷ ⚡ ◐ ✔ (measured with egui 0.36.2 `has_glyph`). Therefore every glyph in that list
  is drawn with `wb::icons` (§3.2). Text strings may use `· … — – “ ” ‘ ’ × ÷ ≤ ≥ ≈ ² ³ ° ±` freely (present).
  `→` may appear in text only after Plex is bundled; until then use `wb::icons::Icon::Arrow` or "->".
  Extend `toolbar.rs::tests::ui_glyphs_render` into `wb::icons::tests::every_text_glyph_renders` listing every
  non-ASCII char used in shell strings.

### 2.2 Type roles (contract) — `wb::text`

The DesignSystem gives mock px at 1440 × 900 with body = 12.5 px and code = 13 px. In the app, sizes follow Settings
(Text size `font_size`, Code size `code_font_size`, both default 14 pt, 8–32). Each role is a ratio:

| Role (`TypeRole`) | Family / weight | Size | Extra | Colour default | Mock |
|---|---|---|---|---|---|
| `Logo` | mono 600 | 1.31 × code | — | ink | Plex Mono 600 · 17 |
| `Heading` | sans 600 | 1.28 × body | — | ink | Sans 600 · 16/22 (dialog titles) |
| `StageTab` | sans 600 | 1.04 × body | — | ink / tab-on-fg | Sans 600 · 13 |
| `Button` | sans 600 | 0.96 × body | key part = `Key` role | ink | Sans 600 · 12 + Mono key |
| `Key` | mono 400 | 0.92 × code | — | key / key-off | Mono 12 |
| `Section` | sans 700 | 0.96 × body | letter-spacing +0.1 em, CAPS | ink (or label in menus) | "CODE · HISTORY" |
| `Body` | sans 400 | 1.0 × body | line height 1.44 | body | 12.5/18 |
| `Caption` | sans 400 | 0.92 × body | line height 1.39 | muted | 11.5/16 |
| `Code` | mono 400 | 1.0 × code | row height 25/13 × code | ink | 13/25 |
| `Values` | mono 400 | 0.92 × code | row height 22/12 | ink | 12/22 |
| `Status` | mono 400 | 0.92 × code | CAPS (see §8.4) | status fg | 12 |
| `MenuGroup` | sans 700 | 0.88 × body | +0.1 em, CAPS | label | 11 |
| `MenuItem` / `MenuSubItem` | sans 400 | 1.08 / 1.0 × body | — | ink | 13.5 / 12.5 |
| `MenuKey` | mono 400 | 0.85 × code | — | faint | 11 |
| `DockTab` | sans 600 | 0.96 × body | — | ink active / muted inactive / badge colour | 12 |
| `WindowTitle` (windows) | sans 600 | 1.28 × body (tool windows 1.2, dialogs 1.12) | — | ink | 16 / 15 / 14 |
| `H1` / `H2` (windows) | sans 700 | 2.08 / 1.28 × body | — | ink | 26/32 · 16 |
| `BodyLarge` (windows) | sans 400 | 1.12 × body | line height 1.47 | body | 14–15/22 |
| `Mono` / `MonoSmall` (windows) | mono 400 | 0.96 / 0.88 × code | — | ink / faint | 12–13 · 11–11.5 |

API: `wb::text::font(ui, TypeRole) -> FontId`, `wb::text::rich(ui, TypeRole, text) -> RichText` (sets family + size +
colour), `wb::text::spaced_job(ui, TypeRole, text, color) -> LayoutJob` (applies `TextFormat::extra_letter_spacing =
0.1 × size` for Section/MenuGroup). **No `TextStyle::Name` entries are added** (a missing named style panics in egui).
egui's built-in `TextStyle`s stay as today (`appearance::text_styles`: Small 0.75×, Body, Button, Heading 1.4×,
Monospace) so existing panels and tests are unaffected.

Phosphor: `font()` returns the mono family of the same weight for every sans role ("IBM Plex Mono for every text
role"), and `appearance::text_styles` maps Body/Button/Small/Heading to `FontFamily::Monospace` in the dark style when
the theme is Phosphor.

### 2.3 Size scaling of chrome

`wb::metrics(ui) -> Metrics` derives `s = chrome_scale = clamp(font_size / 14, 0.85, 1.6)` (same name and range as
windows.md) from the current Body size and scales every
fixed chrome dimension: header 56·s, header buttons 36·s, dock tab bar 36·s, console/compact bars, history 30·s,
status 34·s, code row 25·s (code size based), menu rows 28·s / 24·s. Gutters and gaps do **not** scale (layout mode
decides them).

---

## 3. Components — the `wb` kit (NEW module `crates/mips-gui/src/wb/`, SYSTEM-05)

All components read colours only from `theme::palette(ui)`. All interactive components use `Sense::click()` (so they
are Tab-focusable) and draw the focus ring (§3.10). Files: `wb/mod.rs`, `wb/text.rs`, `wb/icons.rs`, `wb/button.rs`,
`wb/tabs.rs`, `wb/chip.rs`, `wb/banner.rs`, `wb/menu.rs`, `wb/table.rs`, `wb/input.rs`, `wb/tooltip.rs`, `wb/focus.rs`.

### 3.1 Spacing scale (px, unscaled)
2 chip padding (vertical) · 4 button and tab gaps · 6 chip padding, key gap · 8 dock padding (vertical) ·
12 dock padding, narrow gutter · 16 dock gap, card padding · 20 page gutter · 24 background grid, dialogs.
Exported as `wb::space::{S2,S4,S6,S8,S12,S16,S20,S24}`.

### 3.2 Icons (`wb::icons`)
`pub enum Icon { CaretDown, CaretRight, CaretUp, Back /*◀*/, Play /*▶*/, Pause /*❚❚*/, Stop /*■*/, Dot /*●*/,
HalfDot /*◐*/, QuarterDot /*◔*/, Triangle /*▲*/, Cross /*✕*/, Check /*✓*/, CheckRound /*✔*/, Box /*☐*/, BoxChecked,
Bolt /*⚡*/, StepOver /*⮩*/, Refresh /*↻*/, Undo /*↶ ↺*/, Redo /*↷*/, Expand /*⤢*/, Arrow /*→*/, Gear, Info /*i in circle*/,
Warn /*! in circle*/, Hourglass /*⏳*/ }`
`pub fn paint(painter: &Painter, rect: Rect, icon: Icon, color: Color32)` — vector shapes (convex polygons, circles,
line segments, 1.5–2 px strokes), sized to the rect (default 10 px for text-height icons, 16 px for the gear).
`pub fn icon_text(ui, icon, text, role) -> Response` and atom support: buttons place icons with
`egui::Atom::custom(id, vec2(10,10))` and paint into `AtomLayoutResponse::rect(id)` (egui 0.36 atoms).
The gear: circle r = 3 (of 24) + 8 rays exactly as the board SVG (`M12 2v3 M12 19v3 M2 12h3 M19 12h3 …`), stroke 2/24.

### 3.3 Buttons (`wb::button`)
Common: height 36·s (header) or 26·s (`ButtonSize::Small`, in docks/dialog rows) / 32·s (dialog footer); padding
0 10 (primary 0 14); `Button` role text; optional shortcut suffix in `Key` role separated by one space; border
`btn_border_w` × colour; radius `btn_radius`; no expansion on hover.

| Kind | bg | text | border | key colour |
|---|---|---|---|---|
| normal | btn-bg | ink | btn-border | key |
| hover | btn-hover | ink | btn-border | key |
| disabled | btn-bg | disabled | disabled-border | key-off |
| primary (Continue, Run, Assemble, Start run) | primary-bg | primary-fg | primary-bg | primary-fg |
| pause (❚❚ Pause while running) | pause-bg | pause-fg | pause-bg | pause-fg |
| success-primary ("↻ Run again" after exit 0) | ok | on-accent | ok | on-accent |
| danger-primary ("Go to first error in Write") | error | on-accent | error | on-accent |
| keyboard focus | as state + focus ring | | | |
| icon-only (gear 36×36, "?" 36×36, sans 700 15) | btn-bg | ink | btn-border | — |
| secondary (dialogs; windows.md §1.4) | panel | ink 13 | 1 px border | key |
| emphasis ("Don't save") | panel | ink 600 | 2 px ink (Dark/Phosphor: control-border) | key |
| danger-outline ("Clear all") | panel | error 12 | 1 px error | — |
| link | transparent | accent (underline on hover) | none | — |

Also in `wb::button`: `checkbox16(ui, &mut bool, label)` (16×16 box, control-border, checked = accent fill + painted
✓ in on-accent), `radio14(ui, selected, label)` (14 px circle, control-border, selected = accent fill with a 2 px panel
inset ring), `key_chip(ui, &KeyboardShortcut)` (mono 12, padding 1 6, 1 px border, canvas fill).
`wb::text::glyph_or(ctx, ch, ascii) -> Cow<str>` returns the glyph when the active fonts have it, else the ASCII
fallback (e.g. `'→' → "->"`), for arrows inside text runs.

API: `wb::button(ui, WbButton { label, icon: Option<Icon>, key: Option<&KeyboardShortcut>, kind, size, enabled,
tooltip, disabled_tooltip }) -> Response`. Disabled buttons still return hover for tooltips
(`Response::on_disabled_hover_ui`).

### 3.4 Stage tabs (segmented control, `wb::tabs::stage_tabs`)
Three segments "1 Write", "2 Assemble", "3 Run"; padding 7 12; `StageTab` role; border `btn_border_w` btn-border on
all sides, left border only on the first segment (no double borders); outer radius `btn_radius` (Dark 6); active:
bg tab-on-bg, text tab-on-fg; inactive: bg btn-bg, text ink; **greyed** (stage has nothing to show): text disabled
but still clickable (see §6.6); hover: bg btn-hover. Height 36·s. Tooltip per tab: "Write the program (Ctrl+1)",
"See the machine code and memory layout (Ctrl+2)", "Run and inspect the program (Ctrl+3)" (spec wording).

### 3.5 Dock tabs (egui_dock styling + badge contract)
Tab bar height 36·s, bar background panel, 1 px `rule` line below (egui_dock `tab_bar.hline_color`), tabs padded
0 8 (compact merged dock 0 9), `DockTab` role. Active: ink + 3 px tab-bar underline flush with the bottom of the bar
(painted by `TabViewer::on_tab_button` from the tab response rect — egui_dock's own hline is 1 px). Inactive: muted.
Badges: `pub struct TabBadge { text: Option<String> /* "5", "3" */, mark: Option<BadgeMark> }`,
`pub enum BadgeMark { Error /*● error colour*/, Warn /*▲ label colour*/, Info /*● accent*/, Partial /*◐ label*/, ErrorCross /*✕*/ , WarnTriangle /*▲ warn*/}`.
Title text = `"{title} · {text}"` when `text` is Some; the mark is painted as a 7 px icon after the text in a
reserved gap (title gets two trailing spaces), and an inactive tab with a mark takes the mark's colour
(board: "CP0 ●" in error, "Stack ▲" in label colour). Examples on the boards: `Messages · 5`, `Problems · 3`,
`Report · 3 ✕` (error colour), `Report · 5 ▲` (warn colour), `CP0 ●` (error) / `CP0 ●` (accent, in handler) /
`CP0 ◐` (edge), `Stack ▲`, `Devices ▲`.

### 3.6 Chips (`wb::chip`)
padding 2 7, radius btn_radius, 11.5·(body/12.5) px. Kinds: neutral (1 px border, panel bg, ink, 400), ok (2 px ok,
panel, ok text, 600), bad (2 px error, panel, error text, 600), selected/dropdown "Hex ▾" (1 px btn-border, raised bg,
ink, 600), link "Clear display" (no border, transparent, accent, 600).

### 3.7 Banners (code-panel strip) and notices (`wb::banner`)
Banner: full width of its panel, padding 8 14, gap 10, 12.5 px, background = role tint, **2 px bottom rule** in the
role line colour, title bold one line, text one line ending in "…", 1–3 action buttons on the right
(padding 2 8, 1 px role-line border, panel bg, ink, 600). Roles: info (info-bg / info-line / info-ink), highlight
(hi-bg / label — or hi-ink when label == hi-bg, i.e. Phosphor / hi-ink), warn (warn-bg / warn / warn-ink), error
(error-bg / error / error-ink), ok (ok-bg / ok / ok-ink), neutral "Paused" (raised / border / ink).
Notice: inside docks and dialogs, padding 5 10, **4 px left bar** in the role line colour, role tint, 12/17 px, may
wrap, bold lead-in then text. API `wb::banner(ui, Role, title, text, &[&str]) -> Option<usize /*clicked action*/>`,
`wb::notice(ui, Role, title, text)`.

### 3.8 Tables (`wb::table` helpers, used with `egui_extras::TableBuilder` or hand-drawn virtual lists)
Header: muted 600, `Caption`-size; row height 24·s (values 22·s); row rule: 1 px **dashed** `dashed` colour
(paint 3 px dash / 3 px gap, `painter.add(Shape::dashed_line(...))`); hot row bg = hi-bg; values never wrap
(truncate with "…"). Helpers: `dashed_rule(painter, y, x0, x1, color)`, `row_bg(painter, rect, RowState)` with
`RowState::{Normal, Hot, Current, Running, Warning, Error}` → fills + 4 px left bar exactly as §1.1 code-line tokens.

### 3.9 Inputs (`wb::input`)
Height 26·s, padding 0 8, Values/Code mono 12.5, radius btn_radius. normal: 1 px border, input-bg; focus: 2 px
accent border + focus ring; error: 2 px error border, note in error colour below/right; disabled: 1 px
disabled-border, raised bg, disabled text. Implemented as a `Frame` around `TextEdit::singleline(..).frame(false)`.

### 3.10 Focus ring (`wb::focus`) — NEW (replaces egui's default focus look)
2 px outline, 2 px gap, focus colour (Phosphor dashed 3/3). Shown only for keyboard focus: `wb::focus::ring(ui,
&response)` paints when `response.has_focus()` and the context flag `keyboard_nav` is set (set when a Tab / Shift+Tab /
arrow key event arrives, cleared on any pointer press — tracked once per frame in `wb::focus::track(ctx)`).
Inside a frame the ring insets 2 px so the edge never clips it. Every control that takes Tab focus shows it:
buttons, stage and dock tabs, gutter, table rows, inputs.

### 3.11 Tooltips (`wb::tooltip`)
* Standard tooltip: egui default popup frame (now themed by Visuals).
* **Dark tip** (header disabled-button explanations, board `WbRun state=histstart/histoff`): width 300, bg ink
  `#10233F` (Dark: status-bg, Phosphor: `#7CFC9A` with `#050805` text), title white 600 12/17, note `#B7C4D6`
  11.5 (Dark `#B5BAC1`), padding 8 10, 6 px arrow pointing at the control, shadow-pop. `wb::tooltip::dark(resp,
  title, note)` — implemented with an `egui::Area` (Order::Tooltip) shown while `resp.contains_pointer()`.

### 3.12 Section label (`wb::section`)
`Section` role CAPS + 0.1 em tracking, e.g. CODE, LISTING, HISTORY, INSTRUCTION MIX. 11 px label-coloured variant for
menu groups.

### 3.13 Menu rows (`wb::menu`) — used by the app menu, More ▾, Speed menu, context menus (WINDOWS builds its menu kit on it)
Row: height 28·s (sub-row 24·s), left padding 14 (sub 36), 14 px check column (accent ✓ / ☐ painted), label
`MenuItem`/`MenuSubItem` ink (disabled colour when off — greyed, not hidden), right-aligned shortcut `MenuKey` faint,
submenu arrow ▸ painted; hot (hover/keyboard) row bg field `#E8EEF8`; separator = 1 px cell-border rule on top of
the row. Panel: panel bg, frame stroke, shadow-menu, radius 0/8/0, padding 4 0.
API: `wb::menu::item(ui, MenuItem{label, key, check, enabled, sub, submenu, rule_above, tooltip, disabled_tooltip}) -> Response`.

---

## 4. App shell layout (frame structure)

### 4.1 Vertical structure (Wide, 1440 × 900 reference)

| Band | Height | Widget | Contents | Status |
|---|---|---|---|---|
| Header | 56·s | `egui::Panel::top("wb-header").exact_size(..)`, frame fill panel, margin 0 20 (Medium/Compact 0 16), bottom `header_rule` painted at `rect.bottom()` | logo/app menu, stage tabs, divider, stage controls, right group (§6) | NEW (replaces `Panel::top("mips-menu-bar")` + `Panel::top("mips-toolbar")`, app.rs:1991-1992) |
| Status bar | 34·s | `Panel::bottom("wb-status")`, fill status-bg, margin 0 20 (16), no stroke | §8 | RESTYLE+RELAYOUT of `status_bar::show` (status_bar.rs:256) |
| History bar | 30·s (Run stage only) | `Panel::bottom("wb-history")` added **after** the status bar so it sits above it; fill panel; top `header_rule` | content owned by RUN area: `panels::history::HistoryBar::ui(ui, cx)` (stub in wave 1 shows "HISTORY" + "step N · Back (F8) can undo M") | NEW |
| Body | rest | `CentralPanel` frame: fill canvas, inner margin = gutter (20 / 16 / 16) | canvas grid, active stage DockArea, leaf frames, overlays | RELAYOUT of `show_dock` (app.rs:1749) |

Body math: Write/Assemble 900 − 56 − 34 − 2·16 = 778 px of dock height (DockWrite/DockAssemble boards are 778 tall);
Run 900 − 56 − 30 − 34 − 32 = 748 (Run top 330 + gap 16 + bottom 402; code 536 + gap 16 + console 196).

### 4.2 Canvas
Paint before the DockArea, in the CentralPanel's painter: fill canvas; Light/Dark: 1 px grid lines every 24 px in
`grid` colour, aligned to the window origin (vertical + horizontal, ~100 line segments → one `Mesh`); Phosphor: no
grid (scanlines are painted on top, §1.4).

### 4.3 Dock chrome — egui_dock `Style` mapping (SYSTEM-17)
Built once per theme change in `workbench::dock_style(palette, metrics, mode) -> egui_dock::Style` (replaces
`Style::from_egui`, app.rs:1750).

| egui_dock field | value |
|---|---|
| `dock_area_padding` | None · `main_surface_border_stroke` NONE |
| `separator.width` | gap: 16 (Wide) / 12 (Medium, Compact) |
| `separator.extra` | 160 (min px per side; the shell enforces stage minimums, §5.6) |
| `separator.extra_interact_width` | 4 |
| `separator.color_idle` | `TRANSPARENT` (the canvas grid shows through the gap) |
| `separator.color_hovered` / `color_dragged` | accent at 25 % / 40 % alpha |
| `tab_bar.height` | 36·s · `bg_fill` panel · `hline_color` rule colour · `corner_radius` top corners = radius · `fill_tab_bar` true · `inner_margin` left 6 (Compact Run merged leaf: right 76 for More ▾) |
| `tab.active/inactive/focused/hovered` | `outline_color` TRANSPARENT, `bg_fill` panel, `corner_radius` 0, `text_color` ink (active/focused), muted (inactive), ink (hovered) |
| `tab.*_with_kb_focus` | same + the shell paints the focus ring |
| `tab.tab_body` | `inner_margin` 0, `stroke` NONE (frame is painted by the shell, below), `bg_fill` panel, `corner_radius` bottom = radius |
| `tab.hline_below_active_tab_name` | false (3 px bar painted in `on_tab_button`) |
| `tab.minimum_width` | None · `tab.spacing` 0 |
| `buttons.*` | close/add/collapse buttons hidden (see DockArea flags); `buttons.show_tab_bar_size = 0.0` and `show_tab_bar_hover_expand = 0.0` (no "show tab bar" triangle on the primary leaves) |
| `tab.tab_body.hidden_tab_bar_drag_height` | `Some(0.0)` (primary panes cannot be dragged by their top margin; egui_dock leaf.rs:73) |
| `overlay` | `selection_color` accent 30 %, `button_color` raised, `button_border_stroke` 1 px border, `hovered_leaf_highlight` stroke 2 px accent |

DockArea flags: `.id(Id::new(("wb-dock", stage)))`, `.show_close_buttons(true)` (only tabs for which `is_closeable` is true get a ×: optional tabs and tabs in floating windows), `.show_add_buttons(false)`,
`.show_leaf_close_all_buttons(false)`, `.show_leaf_collapse_buttons(false)`, `.hidable_tab_bars(true)`,
`.tab_context_menus(false)`, `.draggable_tabs(true)`, `.window_bounds(body_rect)`.

**Leaf frames** (NEW): after `show_inside`, for each leaf of the active stage's main surface the shell paints
`painter.rect_stroke(leaf.rect, radius, frame, StrokeKind::Inside)` (leaf rects are `LeafNode::rect`, public). For
floating dock windows the window frame comes from Visuals.

**Active dock-tab bar**: the Viewer collects, before `show`, the set of `(NodePath, active Tab)`; in
`on_tab_button(tab, response)` it paints a 3 px `tab_bar` rect at the bottom of `response.rect` when the tab is its
leaf's active tab, plus the badge mark (§3.5), plus the focus ring if keyboard-focused.

**Tab-bar accessory slot** (NEW, contract for panel owners): boards put actions at the right end of tab bars
("Load input… Copy Save… Clear" in Console, "Machine stage ⤢" / "Pop out ⤢" in the Run top dock, "● live snapshot"
in the Run bottom dock). The Viewer records the right edge of the last tab button of each leaf
(`on_tab_button` rects) and, after the DockArea, opens a child UI over `[last_tab_right + 8, bar_right − 8] ×
bar_rect` and calls `Panels::tab_bar_accessory(tab, ui, cx)` for the leaf's active tab. If the free width is < 60 px
the accessory is skipped and `cx.chrome.accessory_hidden = true` tells the panel to show its actions in its body.

### 4.4 Frame loop (app.rs `eframe::App::ui`, SYSTEM-10) — new order

1. `apply_style` (theme, fonts sizes, dock style cache) · `wb::focus::track`.
2. `handle_close_request`, `handle_dropped_files`, `handle_shortcuts` (incl. stage keys, §10).
3. `tick_run_loop`, `drain_events`, `track_waiting` (may request a stage switch, §5.7).
4. `state = ui_state(now)` (extended UiState, §15), `mode = LayoutMode::of(ctx.content_rect().width())`.
5. Header panel → `header::show(ui, &HeaderCtx{state, settings, stage, mode, …}, &mut commands)`.
6. Status bar panel → `status_bar::show(ui, &status_line)` (returns clicks: STEP → Statistics, PC → Machine tab).
7. Run stage only: history bar panel.
8. CentralPanel: canvas → `workbench.prepare(body_rect, mode)` (px anchoring, normalisation) → DockArea → leaf
   frames → accessory slots → Compact-mode overlays (console drawer, More ▾ dock button, §11).
9. Popups: app menu (WINDOWS `menus::app_menu`, anchored to the logo response), More ▾ header menu, Speed menu, Export
   menu under "Export dump…" (WINDOWS `menus::export_menu`) — `egui::Popup`/Areas, Order::Foreground.
10. Windows (`app/windows.rs`, WINDOWS-owned) · toast layer (WINDOWS, anchored to the workspace rect, §9) · Phosphor
    scanlines · drop hint.
11. `process` actions/commands → `apply_settings_changes` → `sync_breakpoint_lines` → `watch_includes` →
    `workbench.after_frame()` (detect user-resized splits) → `update_title` → `schedule_repaint` (also toast timers).

---

## 5. Stage model (workbench.rs — NEW, SYSTEM-06/07/08)

### 5.1 Types (contract)

```rust
// crates/mips-gui/src/workbench.rs
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Stage { Write, Assemble, Run }
impl Stage { pub const ALL: [Stage; 3]; pub fn number(self) -> u8 /*1..3*/; pub fn label(self) -> &'static str /*"Write"…*/ }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DockGroup { WriteMain, WriteSide, AssembleMain, AssembleSide, RunMain, RunConsole, RunTop, RunBottom }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutMode { Wide, Medium, Compact }      // ≥1360, ≥1100, <1100 content width (points)

pub struct Workbench {
    pub stage: Stage,
    pub write: StageLayout, pub assemble: StageLayout, pub run: StageLayout, pub run_compact: StageLayout,
    pub mode: LayoutMode,
    pub drawer_open: bool,             // Compact console drawer (not persisted)
    pub drawer_tab: Tab,               // Console | Messages
    pub migrated_notice: bool,         // show the one-time "layout reset" notice
}
#[derive(Clone, Serialize, Deserialize)] #[serde(default)]
pub struct StageLayout {
    pub dock: DockState<Tab>,
    pub user_sized: bool,              // a split was dragged: stop px anchoring until Reset layout
    pub hidden_groups: Vec<DockGroup>, // View ▸ Console / Machine dock / Registers dock unticked (serde as names)
}
impl Workbench {
    pub fn dock(&self) -> &DockState<Tab>;            // active stage (run_compact when Run + Compact)
    pub fn dock_mut(&mut self) -> &mut DockState<Tab>;
    pub fn layout_for(&mut self, stage: Stage) -> &mut StageLayout;
    pub fn switch(&mut self, stage: Stage);
    pub fn focus(&mut self, tab: Tab);                 // stage-aware, §5.7
    pub fn is_open(&self, tab: Tab) -> bool;           // in its home stage dock (or drawer in Compact)
    pub fn is_active(&self, tab: Tab) -> bool;         // drawn this frame
    pub fn toggle_group(&mut self, g: DockGroup);
    pub fn reset(&mut self, stage: Option<Stage>);     // None = all stages
    pub fn prepare(&mut self, body: Rect, mode: LayoutMode);
    pub fn after_frame(&mut self);
    pub fn view_toggles(&self) -> Vec<(DockGroup, &'static str, bool)>; // VIEW ▸ Console / Machine dock / Registers dock
    pub fn snapshot(&self) -> WorkbenchSnapshot;      // for the "Layout reset" Undo toast
    pub fn restore(&mut self, s: WorkbenchSnapshot);
    pub fn pop_out(&mut self, tab: Tab, body: Rect);   // Action::PopOut
}
```
`docking.rs` keeps its free functions (`is_open`, `is_active`, `focus`, `close`, `toggle`, `default_group`) but they now
take `&Workbench`/`&mut Workbench` and delegate (keeps the existing tests' shape; update call sites mechanically).

### 5.2 Tab enum (panels/mod.rs, SYSTEM-07) — final list, stable serde names

Variant names are the serialized names. The enum is **append-only**: the 12 existing variants keep their names and
order, the 13 new ones are appended (matches write-assemble.md §1.5 and run-code-top.md C-TABS); a snapshot test pins
all 25 names (§12).

| Tab (serde name) | Dock title | Menu / tooltip name | Home stage · group | Status | Panel (owner, file) |
|---|---|---|---|---|---|
| `Editor` | (bar hidden) | Editor | Write · WriteMain (primary) | EXISTS | `editor::EditorPanel` (WRITE, `panels/editor.rs`) |
| `TextSegment` | (bar hidden) | Listing | Assemble · AssembleMain (primary) | EXISTS (title only changes) | `text_segment` (ASSEMBLE) |
| `Inspector` | Inspector | Inspector | Run · RunTop | EXISTS | `inspector` (RUN) |
| `Registers` | Registers | Registers | Run · RunBottom | EXISTS (sub-tabs become dock tabs) | `registers::GprPanel` (RBC) |
| `Memory` | Memory | Memory | Run · RunBottom | EXISTS (stack view moves out) | `memory` (RBC) |
| `Console` | Console | Console | Run · RunConsole | EXISTS | `console` (RBC) |
| `Messages` | Messages · N | Messages | Run · RunConsole | EXISTS | `messages` (RBC) |
| `Symbols` | Labels & Variables | Labels & Variables | Assemble · AssembleSide | EXISTS (moved) | `symbols` (ASSEMBLE) |
| `Reference` | Reference | Reference | Write · WriteSide | EXISTS (moved) | `reference` dock view (WRITE) |
| `Pipeline` | Pipeline | Pipeline | Run · RunTop | EXISTS | `pipeline` (RUN) |
| `Bitmap` | Bitmap Display | Bitmap Display | Run · RunTop, **optional** | EXISTS (not in the default layout) | `bitmap` (RUN) |
| `Keyboard` | Keyboard & Display | Keyboard & Display | Run · RunTop, **optional** | EXISTS (not in the default layout) | `keyboard` (RUN) |
| `Outline` | Outline | Outline | Write · WriteSide | NEW | `outline::OutlinePanel` (WRITE, `panels/outline.rs`) |
| `Problems` | Problems · N | Problems | Write · WriteSide | NEW | `problems::ProblemsPanel` (WRITE, `panels/problems.rs`) |
| `Examples` | Examples | Examples | Write · WriteSide | NEW | `example_list::ExampleListPanel` (WRITE, `panels/example_list.rs`) |
| `Report` | Report · N ✕ / · N ▲ | Report | Assemble · AssembleSide | NEW | `report::ReportPanel` (ASSEMBLE, `panels/report.rs`) |
| `MemoryLayout` | Memory layout | Memory layout | Assemble · AssembleSide | NEW | `layout_map::LayoutMapPanel` (ASSEMBLE, `panels/layout_map.rs`) |
| `Encoding` | Encoding | Encoding | Assemble · AssembleSide | NEW | `encoding::EncodingPanel` (ASSEMBLE, `panels/encoding.rs`) |
| `Code` | (bar hidden) | Code | Run · RunMain (primary) | NEW | `code_view` (RUN, `panels/code_view/`) |
| `Machine` | Machine | Machine | Run · RunTop | NEW | `machine` (RUN, `panels/machine.rs`) |
| `Devices` | Devices (▲) | Devices | Run · RunTop | NEW (Bitmap + Keyboard side by side) | `devices` (RUN, `panels/devices.rs`) |
| `Fpu` | FPU | FPU | Run · RunBottom | NEW | `registers::FpuPanel` (RBC) |
| `Cp0` | CP0 (● / ◐) | CP0 | Run · RunBottom | NEW | `registers::Cp0Panel` (RBC) |
| `Stack` | Stack (▲) | Stack | Run · RunBottom | NEW | `stack::StackPanel` (RBC, `panels/stack.rs`) |
| `Variables` | Variables | Variables | Run · RunBottom | NEW | `variables::VariablesPanel` (RBC, `panels/variables.rs`) |

(RBC = run-bottom-console area.) `Tab::ALL` becomes `[Tab; 25]`. New methods: `Tab::stage()`, `Tab::group()`,
`Tab::is_primary()`, `Tab::is_optional()` (Bitmap, Keyboard: never re-added by normalisation, closeable through
`TabViewer::is_closeable`), `Tab::menu_title()`, `Tab::alias_in(stage) -> Option<Tab>` (§5.7).
`menus::tab_description` gains a sentence for each new tab (ends with "."). Module files for new panels are created as
compiling stubs by the owning areas' scaffolding packages; if an owner's stub has not landed when SYSTEM-07 merges,
SYSTEM-07 creates it under the owner's file name above. Routing never needs the Viewer to change: the Viewer calls
`Panels::tab_ui(tab, ui, cx)` (the `Panels` struct moves from app.rs:66 to `panels/mod.rs`; the `Viewer` moves from
app.rs:1927 to `workbench/viewer.rs`), whose match arms call **one named method per tab**. Until an owner replaces it,
a new tab delegates to today's panel (`Fpu`/`Cp0` → `registers.ui`, `Stack` → `memory.ui`, `Variables` →
`symbols.ui`, `Encoding` → `inspector.ui`, `Code` → `text_segment.ui`, `Devices` → `bitmap.ui` + `keyboard.ui` under a
two-segment switch, the rest a placeholder notice). Same for `Panels::badge(tab, cx) -> Option<TabBadge>` and
`Panels::tab_bar_accessory(tab, ui, cx)` (default no-op methods).

Known transitional wart: while `Fpu`/`Cp0` delegate to `registers.ui`, dragging two of them side by side draws the
same panel twice (duplicate egui ids). Acceptable until the REGISTERS area splits them (same wave).

### 5.3 Default layouts (exact)

Fractions are computed from pixels by `fraction = 1 − (R + gap/2) / size` for a right/bottom child of size `R` in a
split of total `size` (egui_dock places the separator centred on `min + size·fraction`, show/mod.rs:420).

| Stage | Tree (built with `DockState::new` + `split_*`) | Px targets Wide / Medium / Compact |
|---|---|---|
| Write | `[Editor]` ⟶ `split_right(root, f(480), [Reference, Outline, Problems, Examples])` | side 480 / 480 / 400 |
| Assemble | `[TextSegment]` ⟶ `split_right(root, f(500), [Report, Symbols, MemoryLayout, Encoding])` | side 500 / 480 / 400 |
| Run | `[Code]` ⟶ `[left,right] = split_right(root, f(560), [Machine, Pipeline, Devices, Inspector])`; `split_below(right, f(402 bottom), [Registers, Fpu, Cp0, Memory, Stack, Variables])`; `split_below(left, f(196), [Console, Messages])` | right 560 / 480 / —; top 330 / 256; console 196 / 168 |
| Run (Compact) | `[Code]` ⟶ `split_right(root, f(400), [Registers, Machine, Memory, Stack, Pipeline, Devices, Inspector, Fpu, Cp0, Variables])`; Console + Messages live in the drawer (§11.3), not in this dock | right 400 |

Primary leaves: `tab_bar_hidden = true`. Default active tab of each side leaf = its first tab. Minimums enforced by
the shell (not egui_dock): primary column ≥ 540 px, side column ≥ 380 px, Run top dock ≥ 180 px, console ≥ 96 px,
code ≥ 200 px tall; when the window cannot satisfy them (min window 960 × 600) the side column shrinks first.

### 5.4 Px anchoring (`Workbench::prepare` / `after_frame`)
egui_dock stores fractions, so a default layout would grow the side docks with the window. While
`user_sized == false`, `prepare()` rewrites the split fractions every frame from the px targets of the current
`LayoutMode` and the real body rect. `after_frame()` compares each fraction with the value written by `prepare()`;
any difference > 0.0005 means the user dragged a gap → `user_sized = true` (persisted). A double-click on a gap
(egui_dock resets that split to exactly 0.5) is treated as "restore defaults for this stage": `user_sized = false`.
View ▸ Reset layout restores defaults and `user_sized = false` for all stages.

### 5.5 Normalisation (every frame, cheap)
For the active stage dock: (1) the primary tab exists exactly once, sits alone in a leaf whose `tab_bar_hidden = true`;
any other tab dropped into that leaf is moved to its home group (`reopen`); (2) every non-primary leaf has
`tab_bar_hidden = false`; (3) primary tabs are never in a floating window (`TabViewer::allowed_in_windows` returns
false for them; `is_closeable` is false except for optional tabs (`Bitmap`, `Keyboard`) and tabs sitting in a floating window); (4) tabs whose home stage differs are removed (cannot happen via
UI, guards against bad storage); (5) non-optional tabs of the stage that are missing and whose group is not hidden are re-added to
their home group (forward compatibility: tabs added by later versions appear automatically).

### 5.6 Visibility toggles (View ▸ Console / Machine dock / Registers dock)
`toggle_group(RunConsole|RunTop|RunBottom)`: hide = remove all tabs of that group from the Run dock (remember the
active one) and push the group to `hidden_groups`; show = rebuild the leaf at its designed position: RunConsole →
`split_below(Code leaf, f(console px))`; RunTop → `split_above(RunBottom leaf, …)` or, if RunBottom is hidden too,
`split_right(Code leaf, f(side px))`; RunBottom → `split_below(RunTop leaf, …)` or `split_right(Code leaf, …)`.
`Command::ToggleTab(tab)` (EXISTS, app.rs:1538) keeps working for single tabs (used by "Go to panel", tests): it
removes/re-adds one tab in its home stage. Docked default tabs have no close buttons (boards show none), so the View
toggles, Go to panel and Reset layout are the ways to hide/restore them. `Action::PopOut(tab)` (RUN contract; "Machine
stage ⤢", "Pop out ⤢") moves a tab into a floating egui_dock window of its stage (`DockState::detach_tab(path, rect)`,
rect = 70 % of the body, centred); closing that window re-docks the tab in its home group (`TabViewer::on_close`
returns `OnCloseResponse::Ignore` and the shell re-opens it docked).

### 5.7 Navigation routing (stage-aware focus) — replaces implicit `docking::focus` jumps

Aliases (`Tab::alias_in(stage)`): `Inspector ⇄ Encoding` (Run ⇄ Assemble), `Symbols ⇄ Variables` (Assemble ⇄ Run),
`TextSegment ⇄ Code` (Assemble ⇄ Run), `Problems ⇄ Report` (Write ⇄ Assemble). `Workbench::focus(tab)`:
if `tab.stage() != self.stage` and `tab.alias_in(self.stage)` is Some → focus the alias in place; else switch to
`tab.stage()` and focus `tab` there (re-opening it if hidden). Compact + Run + (Console | Messages) → open the drawer
on that tab.

Action routing (`app.rs::handle_action`, SYSTEM-10). `GotoSource` keeps today's meaning ("show this source line
in the editor") because the sibling specs use it for "Edit source", message clicks and Labels double-clicks
(write-assemble.md §6.2, run-code-top.md §3, run-bottom-console.md §10):

| Action (EXISTS unless NEW) | Write | Assemble | Run |
|---|---|---|---|
| `Focus(tab)` | `workbench.focus(tab)` (aliases, §5.7) | same | same |
| `GotoSource(loc)` main file | Editor line (`nav.editor_line`, EXISTS) | switch → Write, Editor line | switch → Write, Editor line (see open question 13) |
| `GotoSource(loc)` included file | Included-file window (EXISTS, app.rs:1515) | same | same |
| `ShowInText(addr)` | switch → Assemble, `nav.text_addr` | `nav.text_addr` | stay; Code view honours `nav.text_addr` (scrolls to that instruction's line) |
| `ShowInMemory(addr)` | switch → Run, Memory | switch → Run, Memory | Memory |
| `ShowReference(target)` | Reference dock tab | Reference **window** (WINDOWS `reference_window.rs`, own `ReferencePanel` instance) | Reference window |
| `SwitchStage(stage)` NEW | switch | switch | switch |
| `OpenSettingsAt(SettingsFocus)` NEW (RUN contract) | `ShellWindow::Settings(Some(focus.page()))`, scroll to the option | same | same |
| `FocusConsoleInput` NEW (banner "Focus console") | switch → Run, Console, focus input (Compact: drawer) | same | same |
| `Note(NoteKind, String)` NEW (RBC/WINDOWS contract) | `Shell::note` → notifier (status note + toast policy, windows.md §4.3) | same | same |
| `RunAgain` NEW (RUN contract) | Reset then Run; switch → Run | same | same |
| `PopOut(tab)` NEW (RUN contract) | float the tab (§5.6) | same | same |
| `JumpToLatest`, `RewindTo(u64)`, `ShowInPipeline(u32)`, `SetBreakpointEnabled(u32, bool)` NEW (RUN/WINDOWS contracts) | handled in `app/run.rs` (RUN-owned); the shell only adds the variants and the match arms that forward | same | same |

Auto-switch rules (SYSTEM-10; assembly rules as specified by write-assemble.md §6.1):

| Event | Rule |
|---|---|
| Explicit Assemble (F3, menu, header) succeeds | → Assemble if `settings.show_text_after_assemble` (EXISTS setting, default true; its label says "stage 2 · Assemble here"); otherwise stay. Warnings → Report tab focused and first warning row preselected. |
| Explicit Assemble fails | → Assemble (failure view), Report focused. Replaces "focus Messages" (app.rs:813). Errors still logged to Messages. |
| Automatic assemble (before Run/Step/F9) fails | stay in the current stage; Error toast "Assembly failed: {n} error(s)" + "(see Messages)" with action "Open Messages". |
| Entering the Assemble stage with a stale or missing build (non-empty source) | assemble as if explicit (write-assemble.md §6.2, their open question Q7). |
| Run / Step / Step Over / Step Out / Run to cursor / Back / Reset / Run again executed from Write or Assemble | → Run (after a successful auto-assemble). |
| Breakpoint hit, halt, runtime error while stage == Run | stay; runtime error → console dock shows Messages (EXISTS focus, app.rs:1403, now `workbench.focus(Messages)`, which keeps Run). |
| Same events while stage is Write or Assemble | do **not** yank the user out of the editor: Info/Error toast ("Paused at breakpoint" / "Runtime error" + "(see Messages)") whose action **Show** → `SwitchStage(Run)`. Exception: in Assemble → switch to Run (the user is not typing there). |
| Program waits for console input | Run: focus Console input (EXISTS app.rs:1413); Compact: open the drawer; Write: Warning toast with the input-wait note + action **Go to console** (`FocusConsoleInput`); Assemble: switch to Run. |
| Breakpoint hit (Run) | the Code view follows the PC; no Text Segment focus (replaces app.rs:1348). |
| Startup | always Write (nothing is assembled at launch). The active stage is not persisted. |

### 5.8 Persistence and migration (persist.rs, SYSTEM-08)

Keys (eframe storage, RON): `mips.settings` (EXISTS), `mips.session` (EXISTS), `mips.breakpoints` (EXISTS),
**NEW** `mips.wb.write`, `mips.wb.assemble`, `mips.wb.run`, `mips.wb.run_compact` (each a `StageLayout`), and
`mips.wb.meta` = `WbMeta { version: u32 /*=1*/, legacy_layout_seen: bool }`. `mips.dock` (old) is **read only as a
presence check** and **never written** again (downgrading to an older build finds the layout it left).

Load (`persist::load_workbench(storage) -> (Workbench, Vec<LayoutNote>)`):
1. For each stage key: decode → on error (corrupt, unknown Tab variant from a newer build, missing) use that stage's
   default, record `LayoutNote::StageReset(stage)` (logged once to Messages as Info: "The Run layout could not be read
   and was reset."). Other stages keep their layouts.
2. Validate + repair with the normalisation rules of §5.5 (duplicates → reset stage; foreign tabs dropped; missing non-optional tabs
   re-added; primary missing → reset stage).
3. If no `mips.wb.*` key exists but `mips.dock` does and `meta.legacy_layout_seen == false`: defaults for all stages,
   `migrated_notice = true` → Info toast + Messages entry "Panel layout reset for the new Write · Assemble · Run
   workbench. View ▸ Reset layout restores it any time." then `legacy_layout_seen = true` is saved.
4. Settings: `ThemePref::Phosphor` is an added unit variant (old files decode unchanged; serde default stays Dark).
   New `Settings` fields (if any) carry `#[serde(default)]` via the struct-level `#[serde(default)]` (EXISTS).

Save (`persist::save`): writes settings, session, breakpoints and the five `mips.wb.*` keys; `user_sized` and
`hidden_groups` round-trip; floating windows are part of `DockState` and round-trip.

---

## 6. Header (header.rs NEW, toolbar.rs RESTYLE+RELAYOUT, SYSTEM-11)

### 6.1 Structure (left → right, vertically centred, gap 14 (Medium/Compact 12), padding 0 20 / 0 16)

| # | Element | Size / style | Behaviour | Status |
|---|---|---|---|---|
| 1 | **Logo = app-menu button** "MIPS/LAB" | `Logo` role, ink; closed: no frame, painted ▾ 6 px in muted after the text (affordance agreed with windows.md §2; the stage boards omit it); hover: raised fill; padding 0 10, height 40·s; **open**: ink fill (`primary-bg`), text primary-fg, caret shown — exactly as `WbWindow kind=menus` (box at x 12, y 8, 40 tall) | click / Enter / Space toggles the app menu: the header passes the logo `Response` to WINDOWS' `menus::app_menu(ui, &logo_response, &MenuCtx, &mut Vec<Command>)` (§7); tooltip "All commands and shortcuts" | NEW (replaces the menu bar, menus.rs:72) |
| 2 | **Stage tabs** `1 Write` `2 Assemble` `3 Run` | §3.4 | click → `SwitchStage`; Ctrl+1/2/3 | NEW |
| 3 | Divider | `frame` width × 30·s, frame colour | — | NEW |
| 4 | **Stage controls** (gap 4) | §6.2 – §6.4 | — | RELAYOUT of `toolbar::toolbar` (toolbar.rs:43) |
| 5 | Hint text (Write / Assemble only) | 12 px, colour per state | — | NEW |
| 6 | Speed button (Run only) | button "Speed 30/s ▾" | opens a popup menu with `SPEED_PRESETS` (run_loop.rs:31) as radio rows (`wb::menu`), labels `speed_label` (EXISTS); tooltip "How fast Run executes…" (EXISTS text, toolbar.rs:139) | RESTYLE of the ComboBox (toolbar.rs:126) |
| 7 | right group (margin-left auto, gap 4): Breakpoints button (Run only) · Settings (gear, 36×36, `aria` "Settings") · Help "?" (36×36, sans 700 15, `aria` "Help and reference") | buttons | Breakpoints N → `Action::ShowBreakpoints` (EXISTS, tooltip = `toolbar::breakpoints_tooltip()` updated wording); gear → `OpenWindow(ShellWindow::Settings(None))`; "?" → Reference window (`OpenWindow(ShellWindow::Reference(None))`, windows.md §11) | RESTYLE (breakpoint counter toolbar.rs:156; gear toolbar.rs:167) |

The file name is not in the header (boards): it lives in the window title (EXISTS), the status bar (§8) and the Write
file tabs / Run crumb (other areas).

### 6.2 Write stage controls (board `WbWrite`)

| Control | Shortcut shown | Action | Disabled when (greyed: disabled style) |
|---|---|---|---|
| `New` | — | `Action::NewFile` | never |
| `Open…` | — | `Action::OpenFile` | never |
| `Save` | `Ctrl+S` | `Action::Save` | document empty (state `empty`) |
| `↶ Undo` (icon Undo) | — | `Command::Editor(EditorCommand::Undo)` | empty, or editor reports nothing to undo |
| `↷ Redo` (icon Redo) | — | `Command::Editor(EditorCommand::Redo)` | editor reports nothing to redo (board: always greyed in samples) |
| `Find` | `Ctrl+F` | `Command::Editor(EditorCommand::Find)` | empty |
| **`Assemble`** primary | `F3` | `Action::Assemble` | empty → disabled style (bg raised, text disabled, border disabled-border) |
| hint | — | `nothing to assemble yet` (muted) when empty; otherwise none | — |

Stage tabs 2 and 3 are greyed (text `disabled`) when the document is empty.
Editor capability queries are a contract with the WRITE area: `EditorPanel::can_undo()`, `can_redo()` (§15).

### 6.3 Assemble stage controls (board `WbAssemble`, states ok / failed / stale / includemissing / warnings)

| State | Controls | Primary | Hint (colour) | Run tab |
|---|---|---|---|---|
| ok | `↻ Re-assemble F3` · `Export dump…` · `Back to edit` | `Start run F5` (primary) | "or Step F7 to begin one instruction at a time" (muted) | normal |
| warnings | same | `Start run F5` | "5 warnings — they don't block Run" (warn) — count from the last assembly | normal |
| stale (source edited since build) | same | `Re-assemble & run F5` (primary) | "running old code is not allowed" (hi-ink) | normal |
| failed / includemissing | `↻ Re-assemble F3` · `Export dump…` (disabled) · `Back to edit` | `Start run F5` disabled | "fix 3 errors first" (error) — "fix N error(s) first" | greyed |
| not assembled yet (NEW state, not on boards) | `Assemble F3` · `Export dump…` (disabled) · `Back to edit` | `Start run F5` (primary; F5 auto-assembles) | "press F3 to see the machine code" (muted, spec wording) | normal |

Actions: Re-assemble → `Action::Assemble`; Export dump… → opens the Export menu anchored under the button (same
rows as app menu FILE ▸ Export, §7.2) — WINDOWS provides `menus::export_menu(ui, &button_response, &MenuCtx, &mut
Vec<Command>)` (windows.md §14.1; the rows then open the Export preview sheet, windows.md §14.2);
Back to edit → `SwitchStage(Write)`; Start run / Re-assemble & run → `Action::Run` (auto-assembles, EXISTS).

### 6.4 Run stage controls (board `WbRun`, every state)

Order: `◀ Back F8` · `Step F7` · `Over F10` · `Out F11` · `Reset F12` · **primary** · (gap 14) `Speed … ▾` ·
right group `Breakpoints N`.

**What** each control shows (label, key, enabled, tooltip, two-line disabled tip, primary kind/style, Speed and
Breakpoints labels) comes from RUN's model `run_controls::run_controls(&UiState, &RunSituation, speed, breakpoints) ->
RunControls` (run-code-top.md §4, contract C-RUNCONTROLS); the header only renders it with `wb::button` and maps
`PrimaryStyle::{Primary, Pause, Ok}` to the button kinds primary / pause / success-primary. The table below is the
shell-side cross-check of that model against the boards (the two must agree; tests assert both).

| Run state (StatusKind+) | Back | Step | Over | Out | Reset | Primary (label, key, fill) | Speed label |
|---|---|---|---|---|---|---|---|
| Ready (just loaded / reset, nothing run) | **disabled** + dark tip | on | on | on | on | `▶ Run F5` primary | `Speed 30/s ▾` |
| Paused / PausedAtBreakpoint / Rewound / Handler / Interrupt | on | on | on | on | on | `Continue F5` primary | idem |
| Paused (F6) | on | on | on | on | on | `Continue F5` primary | idem (e.g. `Speed Max ▾`) |
| Running / Sleeping / Stepping over / Running (step out) | disabled | disabled | disabled | disabled | on | `❚❚ Pause F6` **pause** fill | idem |
| WaitingForInput | on | disabled | disabled | disabled | on | `Continue F5` primary (enabled: continuing keeps waiting) | idem |
| Finished exit 0 | on | disabled | disabled | disabled | on | `↻ Run again F5` **success-primary** (ok fill) | idem |
| Finished exit ≠ 0, dropped off, any Error halt | on | disabled | disabled | disabled | on | `↻ Run again F5` primary | idem |
| Idle (nothing assembled) | disabled | on if auto-assemble + source | on | on | disabled | `▶ Run F5` primary | idem |
| History off (limit 0) | **disabled** + dark tip | per state | | | | per state | |

* "↻ Run again" = `Action::RunAgain` (NEW, Reset then Run); "▶ Run" / "Continue" = `Action::Run`; "❚❚ Pause" =
  `Action::Pause`. Speed label `Speed {speed_short} ▾` (`speed_short()` NEW in run_loop.rs per RUN-06: "30/s",
  "1,000/s", "Max"); it shows the setting, not the effective speed during Step Over/Out.
* Disabled tooltips (EXISTS texts in `UiState::*_disabled_reason`, commands.rs) are kept as normal tooltips; Back uses
  the **dark tip** when disabled:
  - nothing run yet: title "Nothing to undo yet: no instruction has been executed." note "Back is disabled until
    something has run. Pressing F8 anyway shows the warning in the status bar."
  - history off: title "Step back is off: set a history limit above 0 in Settings." note "0 turns undo off (slightly
    faster). Each remembered step takes about 0.7 KB."
* Breakpoints button label: `Breakpoints N` (always shown in Run, also when 0 — board `running` shows "Breakpoints 0").
* Enabled flags come from `UiState::{can_run, can_pause, can_step, can_step_over, can_step_back, can_reset}` (EXISTS).

### 6.5 Responsive header (SYSTEM-16)
* **Medium** (1100 ≤ w < 1360): padding 0 16, gap 12; Speed label → `30/s ▾` (tooltip "Speed: 30 instructions per
  second"); Breakpoints → painted 9 px breakpoint dot + `1` (tooltip "Breakpoints (1)").
* **Compact** (< 1100): Out, Reset, Speed and Breakpoints move into a `More ▾` button placed after `Over` (before the
  primary, so **Continue stays last and never moves**). More ▾ menu (`wb::menu`, 196 px wide): `Step Out  F11`,
  `Reset  F12`, rule, `Speed: 30/s  ▸` (submenu with presets), `Breakpoints… (1)`. F11/F12 still work.
* Overflow fallback (large text sizes): `header::fit()` measures the controls with the current fonts; if they still do
  not fit, it moves Over, then Step into More ▾, then hides the hint text. The stage tabs, logo, primary, gear and "?"
  never move.
* Write/Assemble at Compact: hint text hidden first, then `Find`, `Redo`, `Undo` into a More ▾ (Write); `Export dump…`
  into More ▾ (Assemble).

### 6.6 Stage tab greying rules
2 Assemble greyed when the document is empty. 3 Run greyed when the document is empty or the last assembly failed
(board `WbAssembleFailed`). Greyed tabs remain clickable and show the stage's empty/failed state; tooltip adds
"— nothing assembled yet" (spec wording).

---

## 7. App menu — board `WbWindow kind=menus` (implemented by WINDOWS in `menus.rs`, windows.md §2; requirements here)

The shell owns the logo button (§6.1), `Command`/`UiState` (commands.rs) and the VIEW dock registry
(`Workbench::view_toggles() -> Vec<(DockGroup, &'static str, bool)>`); the panel itself is WINDOWS' `menus::app_menu`.
windows.md §2 and this section agree on every item except: "Go to panel ▸" and "Settings…" (kept here, removed
there — open question 9) and the "?" button (both now: Reference window).

### 7.1 Panel
Opened from the logo. `egui::Area` at (12, 52) (directly under the open logo box), Order::Foreground; width
`min(1180, content_width − 24)`; frame: panel fill, `frame` stroke, shadow-menu, radius; grid of 5 columns with
widths 1.5fr : 1fr : 1fr : 1fr : 1fr; each column padding 10 0, 1 px cell-border right rule; column title
`MenuGroup` (11 px 700 +0.1 em, label colour) padding 0 14 6; rows §3.13. Closes on: item click, Esc, click outside,
stage switch. While open, the Run shortcuts still work (they are consumed before the menu draws). Items that do not
apply right now are greyed, not hidden ("so students learn where things live").

### 7.2 Every item

| Column | Item | Shortcut | Command | Enabled rule | Status |
|---|---|---|---|---|---|
| FILE | New | Ctrl+N | `Act(NewFile)` | always | EXISTS |
| FILE | Open… | Ctrl+O | `Act(OpenFile)` | always | EXISTS |
| FILE | Open Recent ▸ | — | header row; the recent files follow as **inline sub-rows** (display name; tooltip = full path; missing file greyed with "(not found)" tooltip — EXISTS logic menus.rs:92-111), max 5 inline, then a sub-row "More recent files ▸" (submenu with the rest) and "Clear recent files" | rows enabled if file exists | RELAYOUT |
| FILE | Examples ▸ | — | nested popup: category ▸ example (EXISTS `example_categories`, menus.rs:34) | always | RELAYOUT |
| FILE | Save (rule above) | Ctrl+S | `Act(Save)` | always | EXISTS |
| FILE | Save As… | Ctrl+Shift+S (board shows "Ctrl+⇧+S"; ⇧ is not in the fonts → keep `shortcuts::text` output) | `Act(SaveAs)` | always | EXISTS |
| FILE | Export ▸ (rule above) | — | inline sub-rows in `ExportKind::MENU_GROUPS` order: "Text segment as hex words…", "Text segment as binary text…", "Text segment as raw bytes…", "Data segment dump…", "Memory range…", "Registers…", "Listing (address, code, source)…" → `Command::Export(kind)`; tooltips and disabled reasons EXISTS (menus.rs:136-149) | `can_export` / `can_export_state` | RELAYOUT |
| FILE | Exit (rule above) | Alt+F4 | `Command::Exit` | always | EXISTS (shortcut text NEW, display only — the OS handles Alt+F4 → close request → unsaved prompt, EXISTS) |
| EDIT | Undo | Ctrl+Z | `Editor(Undo)` | editor can undo | EXISTS (enabled rule NEW) |
| EDIT | Redo | Ctrl+Y | `Editor(Redo)` | editor can redo | EXISTS (enabled rule NEW) |
| EDIT | Cut (rule above) | Ctrl+X | `Editor(Cut)` NEW | editor has a selection | NEW |
| EDIT | Copy | Ctrl+C | `Editor(Copy)` NEW | selection, or focused panel text | NEW |
| EDIT | Paste | Ctrl+V | `Editor(Paste)` NEW | Write stage | NEW |
| EDIT | Find (rule above) | Ctrl+F | `Editor(Find)` | always (switches to Write) | EXISTS |
| EDIT | Replace | Ctrl+H | `Editor(Replace)` | always | EXISTS |
| EDIT | Go to line… | Ctrl+G | `Editor(GotoLine)` | always | EXISTS |
| EDIT | Toggle comment | Ctrl+/ | `Editor(ToggleComment)` | always | EXISTS |
| RUN | Assemble | F3 | `Act(Assemble)` | always | EXISTS |
| RUN | Continue (label = `run_label()`: Run / Continue / Run again) | F5 | `Act(Run)` / `Act(RunAgain)` | `can_run` (true when halted: Run again) | EXISTS |
| RUN | Pause | F6 | `Act(Pause)` | `can_pause` (board shows it greyed when paused) | EXISTS |
| RUN | Step | F7 | `Act(Step)` | `can_step` | EXISTS |
| RUN | Back | F8 | `Act(StepBack)` | `can_step_back` | EXISTS (label was "Step Back") |
| RUN | Step over | F10 | `Act(StepOver)` | `can_step_over` | EXISTS (tooltip menus.rs:196) |
| RUN | Step out | F11 | `Act(StepOut)` | `can_step_over` | EXISTS (tooltip menus.rs:206) |
| RUN | Reset | F12 | `Act(Reset)` | `can_reset` | EXISTS |
| RUN | Run to cursor (rule above) | — | `RunToCursor` | `can_run && cursor_known` | EXISTS |
| RUN | Toggle breakpoint | F9 | `ToggleBreakpointHere` | always | EXISTS (tooltip menus.rs:226) |
| RUN | Breakpoints… | — | `Act(ShowBreakpoints)` | always | EXISTS (`BREAKPOINTS_LABEL`) |
| RUN | Clear all breakpoints | — | `Act(ClearBreakpoints)` → Undo toast (§9.4) | `breakpoints > 0` | EXISTS (label changes from "Clear All Breakpoints (N)"; update `CLEAR_BREAKPOINTS_LABEL` + toolbar tooltip test) |
| RUN | Program arguments… (rule above) | — | `OpenWindow(ShellWindow::Settings(Some(SettingsPage::ProgramArguments)))` NEW | always | NEW entry point (feature EXISTS in Settings) |
| RUN | Branch delay slots (☐ / ✓) | — | `Toggle(SettingToggle::DelaySlots)` | always | EXISTS (was toolbar checkbox toolbar.rs:147 + Settings menu) |
| VIEW | Console ✓ | — | `ToggleGroup(RunConsole)` NEW | always (switches to Run) | RELAYOUT of per-tab checkboxes (menus.rs:276) |
| VIEW | Machine dock ✓ | — | `ToggleGroup(RunTop)` | always | RELAYOUT |
| VIEW | Registers dock ✓ | — | `ToggleGroup(RunBottom)` | always | RELAYOUT |
| VIEW | Go to panel ▸ (kept from today, not on the board) | — | submenu: every `Tab` grouped under "Write / Assemble / Run" headings → `Act(Focus(tab))` | always | EXISTS (menus.rs:268) |
| VIEW | Statistics… (rule above) | — | `Act(ShowStatistics)` | always | EXISTS |
| VIEW | Reset layout | — | `ResetLayout` → Undo toast | always | EXISTS |
| VIEW | Larger text (rule above) | — | `FontSize(Larger)` | below max | EXISTS |
| VIEW | Smaller text | — | `FontSize(Smaller)` | above min | EXISTS |
| VIEW | Reset text size | — | `FontSize(Reset)` | not default | EXISTS |
| VIEW | Theme ▸ (rule above) | — | inline sub-rows with ✓: Light, Dark, Follow system, Phosphor → `SetTheme` | always | EXISTS + Phosphor NEW (board label "Phosphor (proposed)"; ship as "Phosphor") |
| VIEW | Settings… (rule above; not on the board) | — | `OpenWindow(Settings)` | always | EXISTS (was Settings ▸ All settings…) |
| HELP | Getting started | — | `Act(ShowReference(Topic("getting-started")))` → Reference window/tab | always | EXISTS |
| HELP | Reference | — | Reference window (Write: Reference tab) | always | EXISTS |
| HELP | Keyboard shortcuts | — | `OpenWindow(Shortcuts)` | always | EXISTS |
| HELP | Welcome tips | — | `OpenWindow(Welcome)` | always | EXISTS (`WELCOME_TIPS_LABEL`) |
| HELP | About MIPS/LAB (rule above) | — | `OpenWindow(About)` | always | EXISTS (label was "About") |

Removed menus: the "Settings" menu (quick toggles Delay slots, Pseudo-instructions, Start at main, Auto-assemble,
Self-modifying code, Register names, Highlight changes — menus.rs:321-365): every toggle remains in the Settings
window (EXISTS) and Delay slots also in RUN; "Syscall reference" (Help) → covered by Reference ▸ Syscalls. Run ▸
Speed ▸ submenu → header Speed button / More ▾ (§6). No feature is lost.

### 7.3 "?" button
Opens the Reference window (windows.md §11; board `aria-label` "Help and reference"); the HELP column of the app menu
holds the other help entries.

### 7.4 Keyboard
Esc closes the app menu / popups. Up/Down move the hot row inside a column, Left/Right switch columns, Enter
activates (NEW; egui has no menu keyboard nav — implement with a `hot: (col, row)` state in `Shell::app_menu`).

---

## 8. Status bar (status_bar.rs REWRITE, SYSTEM-13)

### 8.1 Layout
Height 34·s; bg status-bg; `Status` role (mono 12, caps); padding 0 20 (Medium/Compact 0 16); gap 22 (20).
Left: **lead** (painted 10 px icon + space + text, in the lead's role colour; Write has no lead) → **items**
(status-fg, each `white-space: nowrap`) → **right** (margin-left auto, status-fg, single line, truncated with "…",
tooltip = full text). Implemented with `egui::Sides::new().shrink_right().truncate()` (EXISTS pattern,
status_bar.rs:259) — the left side never truncates, the right side shrinks first.

Role colours: `Fg` = status-fg · `Ok` = status-ok · `Warn` = status-warn · `Error` = status-error · `Info` =
status-info. Legend (board): Paused, Ready → statusFg · Running, Finished → status-ok · Waiting, Rewound, exit ≠ 0 →
status-warn · Breakpoint, Exception, Stopped → status-error · Sleeping, Handler, Interrupt, Stepping over → status-info.

Model (contract): `pub struct StatusLine { pub lead: Option<StatusLead>, pub items: Vec<StatusItem>, pub right:
String, pub right_is_note: bool }`, `StatusLead { icon: Icon, text: String, role: StatusRole }`, `StatusItem { text,
tooltip: Option<String>, click: Option<StatusClick /*Statistics, Machine*/> }`. Built by
`status_bar::line_for(stage, &StatusInputs) -> StatusLine` (pure function → table-driven tests).

### 8.2 Run stage — every state (strings verbatim; `{…}` = computed; "spec" = wording not on a board)

The classification is RUN's `run_state::classify(...) -> RunSituation { phase, last, overlays, step }`
(run-code-top.md §2, contract C-RUNSTATE); `status_bar::line_for` maps it to the rows below. Mapping precedence (first
match wins): `Phase::Idle` → `Finished`/`DroppedOff`/`Stopped(Stop)` → `Waiting` → `Running{goal: Over}` →
`Running{goal: Out}` → `Running{sleeping}` → `Running` → `overlays.rewound` → `last == Breakpoint` →
`overlays.handler_loop` (paused by F6) → `overlays.in_handler` (interrupt if `HandlerInfo.interrupt` is Some) →
`last == UserPause` → `Paused` → `Ready`. `overlays.history_off/full` and `back_refused` add items/notes.
`StatusKind` (EXISTS, status_bar.rs:11) and its `classify` stay for the tooltip explanations and the existing tests
until RUN's model lands; afterwards `StatusKind::from(&RunSituation)` keeps `explanation()` working.

| State (board) | Lead (icon text) · role | Items | Right (when no live note) |
|---|---|---|---|
| Idle in Run (spec) | `● NO PROGRAM` · Fg | — | `PRESS F3 TO ASSEMBLE, THEN F5 TO RUN` (spec) |
| Ready (`histstart`) | `● READY` · Fg | `PC 0x00400000` · `STEP 0` · `HISTORY 0 / 50,000` ({len} / {limit}; `HISTORY OFF` if limit 0) | `F5 RUNS · F7 STEPS ONE INSTRUCTION` (spec); after F8 the note `NOTHING TO UNDO: NO INSTRUCTION HAS BEEN EXECUTED SINCE THE PROGRAM WAS LOADED OR RESET.` |
| Paused (`paused`) | `● PAUSED` · Fg | `PC 0x00400068` · `STEP 52` · `DELAY SLOTS OFF`/`ON` (+ `HISTORY FULL` when len == limit, board `stress`) | `F5 CONTINUES · F7 STEPS ONE INSTRUCTION`; board shows the step note `STEPPED OVER THE CALL (9 INSTRUCTIONS)` |
| Paused, history off (`histoff`) | `● PAUSED` · Fg | `PC 0x00400068` · `STEP 52` · `HISTORY OFF` | note after F8: `STEP BACK IS OFF: SET A STEP-BACK HISTORY LIMIT ABOVE 0 IN SETTINGS.` |
| Paused after Step Out (`stepout`) | `● PAUSED` · Fg | `PC 0x00400068` · `STEP 52` · `DELAY SLOTS OFF` | note `RETURNED TO THE CALLER (8 INSTRUCTIONS)` |
| Paused, div by 0 (`divraw`) | `● PAUSED` · Fg | `PC 0x00400040` · `STEP 87` · `NO EXCEPTION` | note (proposed warning, RUN area) |
| Paused with F6 (`paused6`) | `❚❚ PAUSED (F6)` · Fg | `PC 0x00400068` · `STEP 507` · `SPEED MAX` (`SPEED {label caps}`) | `F5 CONTINUES · F7 STEPS ONE INSTRUCTION` |
| Running (`running`) | `▶ RUNNING` · Ok | `MAX SPEED` (or `{speed} INSTR/S`) · `STEP 812` | `F6 PAUSES · BREAKPOINTS STILL STOP IT` |
| Sleeping (`sleeping`) | `◔ SLEEPING` · Info | `PC 0x00400030` · `STEP 351` · `312 MS LEFT` | `F6 PAUSES · SLEEP TIME ISN’T COUNTED AS STEPS` |
| Stepping over (`stepover`) | `⮩ STEPPING OVER` · Info | `MAX SPEED (STEP OVER)` · `STEP 1,204,323` | `STOPS EARLY AT A BREAKPOINT · RESULT GOES TO MESSAGES` |
| Step Out running (`outmain`) | `▶ RUNNING (STEP OUT)` · Ok | `MAX SPEED (STEP OUT)` · `STEP 1,912` | from main ($ra = 0): `NO JR $RA AT THIS LEVEL, SO IT NEVER “RETURNS”`; otherwise `STOPS WHEN THE FUNCTION RETURNS · F6 PAUSES` (spec) |
| Breakpoint (`breakpoint`) | `● BREAKPOINT` · Error | `PC 0x00400050` · `STEP 48` · `1 DISABLED (LINE 42)` (only when disabled breakpoints exist — feature from the Breakpoints window extras) | `HIT 3 TIMES · F5 CONTINUES TO THE NEXT HIT` (`HIT {n} TIMES · ` only when hit counts exist) |
| Waiting for input (`input`) | `● WAITING FOR INPUT` · Warn | `PC 0x00400014` · `STEP 31` · `SYSCALL 5` | read_int/float/double `TYPE A NUMBER IN THE CONSOLE`; read_string `TYPE A LINE IN THE CONSOLE` (spec); read_char `PRESS ONE KEY IN THE CONSOLE` (spec); dialog syscalls `ANSWER THE PROGRAM’S DIALOG` (spec) |
| Rewound (`rewound`) | `◀ REWOUND` · Warn | `STEP 40 / 52` · `PC 0x0040004c` | `12 LATER STEPS ARE KEPT UNTIL YOU CHANGE SOMETHING` |
| In handler (`handler`) | `⚡ IN HANDLER · Ov` (cause mnemonic, `ExceptionCause::mnemonic`) · Info | `PC 0x800001ac` · `EXL = 1` · `STEP 214` | next instruction is `eret`: `STEP (F7) RUNS ERET AND RETURNS TO YOUR CODE`; else `STEP (F7) CONTINUES IN THE HANDLER` (spec) |
| Interrupt (`interrupt`) | `⚡ INTERRUPT · KEYBOARD` (source from Cause IP bits; `DISPLAY`/`TIMER` otherwise) · Info | `PC 0x800001b0` · `EXL = 1` · `STEP 902` | `MAIN RESUMES AT 0x00400040 AFTER ERET` (EPC) |
| Repeating exception (`stuck`) | `❚❚ PAUSED (F6) · REPEATING EXCEPTION` · Error | `PC 0x800001a8` · `PASS 1,000` · `STEP 12,004` | `FIX: ADD 4 TO EPC BEFORE ERET` |
| Finished, code 0 (`exited`) | `■ FINISHED · EXIT CODE 0` · Ok | `STEPS 1,204` · `0.04 S` (wall time of the run, 2 decimals) · `NO EXCEPTIONS` | `RESET (F12) STARTS OVER · BACK (F8) REVIEWS` |
| Finished, code ≠ 0 (`exit2`) | `■ FINISHED · EXIT CODE 3` · Warn | `STEPS 418` · `SYSCALL 17` | `RESET (F12) STARTS OVER · BACK (F8) REVIEWS` |
| Dropped off (`falloff`) | `✔ FINISHED (END OF PROGRAM)` · Ok | `STEPS 97` | `TIP: END WITH li $v0, 10 / syscall` (mixed case kept) |
| Exception, no handler (`exception`) | `✕ STOPPED · AdES (5)` (`{mnemonic} ({code})`) · Error | `PC 0x00400044` · `STEP 12` · `NO HANDLER` | `RUNTIME ERROR - SEE MESSAGES` |
| Overflow (`overflow`) | `✕ STOPPED · Ov (12)` | `PC 0x00400038` · `STEP 803` · `NO HANDLER` | `RUNTIME ERROR - SEE MESSAGES` |
| Trap (`trap`) | `✕ STOPPED · Tr (13)` | `PC 0x00400020` · `STEP 9` · `NO HANDLER` | idem |
| Break (`brk`) | `✕ STOPPED · Bp (9)` | `PC 0x0040007c` · `STEP 10` · `NO HANDLER` | idem |
| Division by zero via `div` pseudo (`divzero`) | `✕ STOPPED · Bp (9) · DIVISION BY ZERO` | `PC 0x0040003c` · `STEP 24` · `NO HANDLER` | idem |
| Store into .text (`textstore`) | `✕ STOPPED · AdES (5)` | `PC 0x00400010` · `STEP 5` · `SELF-MODIFYING CODE OFF` | idem |
| Jump to 0 (`badjump`) | `✕ STOPPED · AdEL (PC = 0)` | `PC 0x00000000` · `STEP 1,187` | `BACK (F8) RETURNS TO THE JR $RA` |
| Invalid syscall (`syscallerr`) | `✕ STOPPED · INVALID SYSCALL` | `PC 0x0040002c` · `STEP 22` · `$V0 = 99` | `BACK (F8) · FIX LINE 21 IN WRITE` (line of the instruction that last wrote $v0 when history knows it, else the syscall's line) |

Number formatting: `PC 0x{:08x}` lower-case hex; counts with `group_thousands` (EXISTS, run_loop.rs:53).
Data the builder needs beyond today's `StatusBarInfo` (status_bar.rs:171): stage, delay slots flag, run speed,
`ActiveGoal` kind + from_main, sleep remaining ms, paused-by-user flag, rewound position (RUN area), CP0 Status/Cause/EPC,
pending `IoRequest`, last log entry repeat, breakpoint hit count / disabled count (WINDOWS/RUN area, optional),
run wall time (NEW `Shell::run_started` / accumulated), `machine.stats.exceptions`.

### 8.3 Write and Assemble stages

Write (no lead; items in status-fg):

| Board state | Items | Right |
|---|---|---|
| editing (`WbWrite`) | `EDITING` · `FACT.ASM · UNSAVED` · `NOT ASSEMBLED` | `FIX 1 ERROR TO ASSEMBLE (F3)` |
| empty | `EDITING` · `UNTITLED.ASM` · `EMPTY` | `WRITE SOME CODE, THEN ASSEMBLE (F3)` |
| large | `EDITING` · `SORTING_LAB.ASM · UNSAVED` · `3 FILES` | `FIX 212 ERRORS TO ASSEMBLE — START WITH LINE 1,186` (≥ 10 errors: "— START WITH LINE {first}" replaces "(F3)") |
| hover | `EDITING` · `FACT.ASM · UNSAVED` · `NOT ASSEMBLED` | `HOVER FOR HELP · F1 OPENS THE REFERENCE` (editor hint) |
| navigate (Go to line open) | same | `ENTER GOES TO LINE 54 · ESC CLOSES` (editor hint) |
| encoding | `EDITING` · `FACT.ASM` · `CONVERTED FROM UTF-16 (LITTLE-ENDIAN)` | `CTRL+S SAVES IT AS UTF-8` |
| unsaved prompt open | `EDITING` · `FACT.ASM · UNSAVED` | `OPENING LAB2.ASM…` |
| assembled & up to date (spec) | `EDITING` · `FACT.ASM` · `ASSEMBLED` | `F3 ASSEMBLES · F1 OPENS THE REFERENCE` (spec default) |

Third item precedence: EMPTY > encoding notice > `{n} FILES` (main + includes > 1) > `NOT ASSEMBLED` / `ASSEMBLED`.
Right precedence: pending prompt (`OPENING {NAME}…`; New: `STARTING A NEW FILE…`; Exit: `CLOSING…` spec) > live note >
editor hint (`EditorPanel::status_hint()`, WRITE area) > encoding hint > errors > empty > default.
The cursor position "Ln 40, Col 9" moves to the editor footer (WRITE area); the old status bar cursor field
(status_bar.rs:300) is removed.

Assemble (lead coloured):

| Board state | Lead · role | Items | Right |
|---|---|---|---|
| ok | `● ASSEMBLED` · Ok | `FACT.ASM + MACROS.ASM` · `0 ERRORS · 1 WARNING` · `ENTRY main @ 0x00400000` | `READY · F5 RUN · F7 STEP` |
| warnings | `▲ ASSEMBLED · 5 WARNINGS` · Warn | `FACT.ASM + MACROS.ASM` · `0 ERRORS · 5 WARNINGS` · `ENTRY main @ 0x00400000` | `READY · F5 RUN · F7 STEP` |
| failed | `✕ ASSEMBLY FAILED` · Error | `FACT.ASM` · `3 ERRORS · 1 WARNING` | `FIX IN WRITE, THEN F3` |
| includemissing | `✕ ASSEMBLY FAILED` · Error | `FACT.ASM + 2 INCLUDES` · `MISSING FILE` | `LOCATE THE FILE OR FIX THE PATH, THEN F3` |
| stale | `↻ OUT OF DATE` · Warn | `FACT.ASM CHANGED (2 EDITS)` · `BUILD FROM 10:42` | `F3 RE-ASSEMBLES · F5 RE-ASSEMBLES AND RUNS` |
| never assembled (spec) | `● NOT ASSEMBLED` · Fg | `FACT.ASM` | `PRESS F3 TO ASSEMBLE` |

Files item: one or two files → names joined by ` + `; more → `{MAIN} + {n} INCLUDES`. Entry label kept in its own case
(`ENTRY main @ 0x…`); no label → `ENTRY 0x00400000`. Singular/plural: `1 WARNING`, `5 WARNINGS`, `0 ERRORS`.
Data: WRITE-ASSEMBLE's `BuildReport` in `doc.last_build` (write-assemble.md §6.1: counts, files, entry, took, time),
plus `doc.revision` vs the build revision for the stale state.

### 8.4 Casing rule and live notes
* State texts are authored in caps in code (constants), identifiers inserted verbatim (`main`, `li $v0, 10 / syscall`,
  `AdES`).
* Live notes (`Shell::note`, 6 s, EXISTS) replace the right text while alive and are shown with
  `status_caps(text)`: `to_uppercase()` of every word except exception mnemonics (`Int AdEL AdES IBE DBE Sys Bp RI CpU
  Ov Tr FPE`). Colour: status-fg (the boards never colour the right text; the toast carries the kind).
* Updated note texts (app.rs, SYSTEM-10): "Nothing to undo." → "Nothing to undo: no instruction has been executed
  since the program was loaded or reset." (history empty) / "Step back is off: set a step-back history limit above 0
  in Settings." (limit 0).

### 8.5 Interactions
* `STEP n` / `STEPS n`: click → Statistics (EXISTS, `EXECUTED_TOOLTIP` status_bar.rs:249).
* `PC 0x…`: tooltip "Next: {pc_instruction text}" (EXISTS `pc_instruction`, status_bar.rs:228 — keeps the "(end of
  program)"/"(no instruction)" rules); click → focus Machine tab.
* `HISTORY …`/`STEP`: tooltip "How many steps Step Back (F8) can undo (history limit: N)…" (EXISTS text).
* Lead: tooltip `StatusKind::explanation()` (EXISTS, extended for new kinds).
* Old status chip (`status_chip`, status_bar.rs:124) is removed from the header; keep the function only if another
  area uses it (none today besides toolbar.rs:175).

---

## 9. Toasts — boards `WbWindow2 kind=toasts`, `WbWindow kind=welcome` (implemented by WINDOWS: `notify.rs` notifier, `toasts.rs` cards, windows.md §4; requirements and shell integration here)

Shell integration (SYSTEM-10): the status bar's right text comes from `Notifier::status_note(now)`; the shell supplies
the toast anchor (`workspace_rect` and the bottom-chrome height: history 30·s + status 34·s in Run, status only
elsewhere); `schedule_repaint` also wakes at `Notifier::next_deadline`; Undo actions call
`Workbench::restore(snapshot)` (layout) and the breakpoint restore in `app.rs`; `Shell::note` becomes the wrapper
that windows.md §4.1 describes. The model below is the shell's view of the same contract (names per windows.md win).

### 9.1 Model (contract)
```rust
pub enum ToastKind { Info, Success, Warning, Error, Undo }
pub enum ToastAction { OpenMessages, Undo(UndoToken), ShowStage(Stage), GoToConsole, Dismiss }
pub struct Toast { pub id: u64, pub kind: ToastKind, pub title: String, pub text: String,
                   pub action: Option<ToastAction>, pub born: f64, pub ttl: Option<f64>, pub paused_for: f64 }
pub struct Toasts { items: VecDeque<Toast> }   // in Shell
impl Toasts { pub fn push(&mut self, now: f64, t: Toast); pub fn show(&mut self, ctx, area: Rect) -> Vec<ToastAction>; }
```
`Shell::note(kind, text)` (EXISTS) keeps setting the status-bar note **and** pushes a toast according to §9.3.
`Action::Note(kind, text)` lets panels do the same.

### 9.2 Look (tokens per theme)
Card width 380, padding 10 12, gap 10, text 12.5/18 (`Body` size; title bold), radius radius, shadow-pop (Light toasts
use `4 4 0` ink 25 %); 18 px round icon (painted glyph 11 px bold); action text bold; close ✕ (painted 10 px); 3 px
timer bar along the bottom edge (width = remaining ttl fraction) for timed kinds that have an action.

| Kind | bg | border | text | icon bg / glyph | action / close |
|---|---|---|---|---|---|
| Info | status-bg | frame width × status-bg | status-fg | status-info / `i` in status-bg | close status-info |
| Success | panel | frame width × ok | ink | ok / ✓ in on-accent | close muted |
| Warning | panel | frame width × warn | ink | warn / `!` in on-accent | close muted |
| Error | error-bg | frame width × error | error-ink | error / ✕ in on-accent | action error colour ("Open Messages"), close muted |
| Undo | status-bg | status-bg | status-fg | status-info / ↺ in status-bg | action "Undo" status-info, close status-info, timer bar status-info |

Light values (board): Info `#10233F` / `#E8EEF8` / icon `#93C5FD`; Success border `#15803D` bg `#FFFFFF`; Warning
border `#B45309`; Error border `#B91C1C` bg `#FDECEC` text `#7F1D1D`; Undo "10 s bar · Undo in #93C5FD".

### 9.3 Behaviour
* Placement: bottom-right, right margin 24, bottom = 12 px above the history bar (Run) / 16 px above the status bar
  (Write, Assemble); newest at the bottom; gap 10; **at most 3** (a 4th drops the oldest non-error toast); hovering a
  toast pauses its timer; they never cover the header controls. `egui::Area` (Order::Foreground, interactable).
* Timing: Info, Success, Warning 6 s (`NOTE_SECONDS`, EXISTS); Error **sticky until dismissed** (proposed); Undo 10 s
  with the bar; click ✕ dismisses; clicking the action runs it and dismisses.
* Which notes toast: Success, Warning, Error always. Info only for discrete user-visible events — Reset, Paused,
  Paused at breakpoint, Layout reset, Reached the cursor line, New file, Opened/Restored drafts, stage-yank messages
  (§5.7) — via `Shell::note_toast(kind, text)`; frequent infos stay in the status bar only (`Shell::note`): step
  results ("Stepped over the call (…)", "Returned to the caller (…)"), "Breakpoint set at …", "Breakpoint removed
  from …", "Run speed: …", "Running to …", "Assembled. Next: … Press F7 again …".
* Messages log: most notes are also logged (EXISTS); not "Removed N breakpoints", "Layout reset" or "Nothing to undo".
* Error toasts link to the details: action "Open Messages" → `Focus(Tab::Messages)`.

### 9.4 Undo toasts (NEW, proposed; cards by WINDOWS, restore hooks by SYSTEM-10/16)
* Clear all breakpoints → toast "Removed {n} breakpoint(s)" + **Undo** for 10 s: restores the breakpoint addresses and
  `bp_lines` captured before clearing (`UndoToken::Breakpoints(Vec<u32>, Vec<SavedBreakpoint>)`).
* View ▸ Reset layout → toast "Layout reset" + **Undo**: restores the previous `Workbench` layouts
  (`UndoToken::Layout(Box<[StageLayout; 4]>)`).

### 9.5 Session-restore toasts (board `WinWelcome`)
* Restored draft: Info-style card with ↺ glyph (no round icon), text "Restored your unsaved draft of **fact.asm**
  from 10:41 (the ● means it isn't saved yet)." action "Dismiss" (status-info). Stays until dismissed or 20 s after
  the Welcome window closes. Today this is only a Messages line (app.rs:291) → NEW toast (log line kept).
* Missing recent file: Warning card "Couldn't reopen **D:\USB\old_labs\lab2.asm** — it was removed from Recent."
  Behaviour change (NEW): on a failed reopen the path is removed from `settings.recent_files` (today only logged,
  app.rs:308).
* Bold file names: the card text is a `LayoutJob` with a bold run.

---

## 10. Keyboard shortcuts (shortcuts.rs, SYSTEM-10)

| Key | Command | Status |
|---|---|---|
| F3 | Assemble (→ Assemble stage on success when "Show the Text Segment" is on) | EXISTS (stage switch NEW) |
| F5 | Run / Continue; **when halted: Run again** (Reset + Run) | EXISTS; halted behaviour NEW (changes `UiState::can_run`) |
| F6 · F7 · F8 · F9 · F10 · F11 · F12 | Pause · Step · Back · Toggle breakpoint · Step over · Step out · Reset (all switch to Run when executing from Write/Assemble, §5.7) | EXISTS |
| Ctrl+N · Ctrl+O · Ctrl+S · Ctrl+Shift+S | New · Open · Save · Save As | EXISTS |
| Ctrl+Z / Y / F / H / G / `/` | editor: Undo / Redo / Find / Replace / Go to line / Toggle comment (switch to Write if needed) | EXISTS (editor) |
| Ctrl+X / C / V | Cut / Copy / Paste (OS-level in the editor; menu items NEW) | EXISTS (egui) |
| F1 | Help for the word under the cursor (WRITE area) | per WRITE spec |
| **Ctrl+1 / Ctrl+2 / Ctrl+3** | Switch to Write / Assemble / Run | **NEW** (`ShellKey::StageWrite/StageAssemble/StageRun`, exact-modifier match like the others) |
| Esc | Close the app menu / Help / More ▾ popups / console drawer | NEW |

`shortcuts::SHELL` grows to 16 entries; `HELP` gains a section "Stages" (rows "Switch to Write (stage 1)", "…Assemble
(stage 2)", "…Run (stage 3)"); the Help ▸ Keyboard shortcuts window (WINDOWS area) lists them. Tests
`shell_shortcuts_are_unique`, `help_lists_every_shell_shortcut_once` keep passing by construction; add
`ctrl_digits_switch_stages`. Shortcuts are ignored while a modal is open (EXISTS rule, app.rs:1671).

---

## 11. Responsive layout modes (SYSTEM-16)

### 11.1 Thresholds (content width in points; `LayoutMode::of(w)`)
| | Wide (≥ 1360) | Medium (1100–1359, board 1280 × 800) | Compact (< 1100, board 1024 × 768) |
|---|---|---|---|
| Page gutter / dock gap | 20 / 16 | 16 / 12 | 16 / 12 |
| Right dock (Run / Write / Assemble) | 560 / 480 / 500 | 480 / 480 / 480 | 400 (merged) / 400 / 400 |
| Run top dock (Machine…) | 330 | 256 | one-line Machine strip |
| Console | 196 | 168 | 40 px drawer |
| Header | full labels | `30/s ▾`, `● 1` | More ▾ (Out, Reset, Speed, Breakpoints) |
| Minimums | code 540, dock 380 | same | same; window min 960 × 600 (main.rs, EXISTS) |

### 11.2 Compact Run dock
Uses `workbench.run_compact` (§5.3). Crossing the threshold swaps the dock shown for Run (both persisted).
Focus intents for Console/Messages open the drawer; all other Run tabs live in the merged leaf.

### 11.3 Console drawer (NEW)
* Closed: 40·s px bar framed like a leaf, overlaid on the bottom of the Code leaf column (the Code panel reserves
  `cx.chrome.bottom_inset = 40·s + gap` px). Contents (12 px, gap 10, padding 0 12): painted ▴ + **Console** (bold) ·
  `last line: {last console line}` (mono, muted, ellipsized) · neutral chip `Messages · {n}` (click → drawer on
  Messages) · `input: nothing waiting` (faint) / `input: waiting for {request}` (warn).
* Open: an `egui::Area` growing upward from the bar to 60 % of the Code leaf height (min 200 px), frame + shadow-pop;
  header row = two segmented dock-style tabs (Console · Messages · n) + painted ▾ close; body = `console.ui` /
  `messages.ui`. Opens on click and **by itself when a console read waits**; closes on ▾, Esc or click on the code.

### 11.4 More ▾ in the merged dock
An overlay button "More ▾" (12 px 600, painted caret) drawn at the right end of the merged leaf's tab bar (76 px
reserved via `tab_bar.inner_margin.right`); popup lists every tab of the leaf with ✓ on the active one → set active.
Board footnote (caption under the registers): "More ▾ holds Pipeline, Devices, Inspector, FPU, CP0 and Variables. Tabs
can still be dragged out into their own window."

### 11.5 Machine strip slot
In the merged leaf, when the active tab is not Machine, the Viewer first draws `Panels::machine_strip(ui, cx)` (RUN
area; wave-1 stub draws nothing) — board: canvas-coloured band with "Next: **lw $a0, 0($sp)**  Machine ▸" and the
mini path PC → Instr → Regs → ALU → Mem → 2, dashed rule below.

### 11.6 Medium-specific notes (board 1280)
"Header uses about 1,080 of 1,280 px after Speed shortens to “30/s ▾” and Breakpoints to “● 1” (tooltips keep the
names)." Registers keep 4 columns at 11 px (REGISTERS area). Console 196 → 168, Machine 330 → 256; Code takes the rest.

---

## 12. Tests (add / update deliberately — never delete coverage silently)

New (by package):
* theme.rs: `tokens_meet_contrast` (every text token vs panel/canvas/field for all three themes; the six documented
  exceptions of §1.2 listed explicitly), `status_tokens_on_status_bg`, `ink_tokens_on_tints`,
  `palette_resolves_from_visuals` (Light/Dark/Phosphor), `phosphor_highlight_inverts`.
* appearance.rs: `visuals_follow_theme` (panel_fill, window_stroke width 2/1/1, shadow offsets), `phosphor_text_is_mono`,
  extend `themes_map` (Phosphor → `ThemePreference::Dark`), `apply_sets_context_style` for Phosphor.
* fonts.rs: `named_families_always_registered` (layout text in every family on a fresh context after `install`),
  `family_falls_back_without_install`.
* wb: `every_text_glyph_renders` (moves and extends `toolbar.rs::ui_glyphs_render`), `icons_paint_shapes`,
  `buttons_use_tokens` (kinds → fill/stroke), `focus_ring_only_for_keyboard`.
* workbench.rs: `default_layouts_hold_their_stage_tabs_once`, `px_anchoring_matches_board` (1440 × 900 → side 560 ± 1,
  top 330 ± 1, console 196 ± 1; 1280 × 800 → 480/256/168), `dragging_a_gap_marks_user_sized`,
  `primary_leaf_rejects_other_tabs`, `toggle_group_restores_position`, `focus_uses_aliases`,
  `compact_console_focus_opens_drawer`.
* persist.rs: `round_trips_every_stage`, `legacy_dock_resets_once_with_notice`, `corrupt_stage_key_resets_only_that_stage`,
  `unknown_tab_variant_resets_stage_without_panic`, `missing_new_tab_is_added`, `phosphor_theme_round_trips`,
  `old_settings_without_new_fields_load`, `tab_serde_names_are_stable` (all 25 names pinned).
* header.rs: `header_controls_fit_and_never_overlap` at 1440, 1280, 1024 and at 24 pt text, `continue_is_always_last`,
  `more_menu_below_1100`.
* status_bar.rs: table test `run_status_lines_match_the_boards` (every row of §8.2), `write_and_assemble_lines`,
  `status_caps_keeps_mnemonics`.
* menus.rs (WINDOWS-owned; the shell asks for): `every_shell_shortcut_is_in_the_menu`, `pause_is_greyed_when_paused`, `menu_fits_at_960_wide`.
* notify.rs / toasts.rs (WINDOWS-owned; the shell asks for): `at_most_three`, `errors_are_sticky`, `hover_pauses_timer`, `undo_restores_breakpoints`,
  `undo_restores_layout`.

Updated deliberately (same intent, new structure): app.rs `view_commands_change_the_dock` (ToggleTab/Focus via
workbench), `navigation_actions_focus_the_right_tab_and_fill_nav` (stage-aware expectations of §5.7),
`f3_assembles_and_reports` (failure → Assemble stage + Report instead of Messages), `edit_menu_commands_are_editor_requests`
(switches to Write), `status_bar_shows_the_editor_cursor` (cursor now in the editor footer — moved to the WRITE area's
tests), `panels_manage_their_own_scrolling` (Viewer moved to workbench/viewer.rs, iterate `Tab::ALL` of 25),
`settings_commands` (add Phosphor), `idle_execution_commands_explain_themselves` (F5 when halted now runs again),
`every_window_renders` (add the app menu, toasts and the Reference window); docking.rs tests → workbench groups;
persist.rs tests; toolbar.rs `the_breakpoint_counter_names_real_menu_items` (new label "Clear all breakpoints");
`settings_ui.rs` THEMES test (adds Phosphor); `panels/text_segment/theme_audit.rs` (apply real visuals via
`appearance::apply` for Light, Dark **and Phosphor**; keep `MIN_CONTRAST` 2.2 for painted text).

---

## 13. Feature preservation map (old UI → new place)

| Today (file:line) | After the overhaul |
|---|---|
| Menu bar File/Edit/Run/View/Settings/Help (menus.rs:72) | App menu from the logo (§7, WINDOWS panel); "?" opens the Reference window |
| File ▸ Open Recent, Clear recent files (menus.rs:92) | FILE inline sub-rows + "More recent files ▸" + "Clear recent files" |
| File ▸ Examples ▸ category (menus.rs:113) | FILE ▸ Examples ▸ (nested) + Write side dock "Examples" tab (WRITE area) |
| File ▸ Export ▸ 7 kinds (menus.rs:132) | FILE ▸ Export inline rows + Assemble header "Export dump…" popup |
| Edit menu (Undo, Redo, Find, Replace, Go to line, Toggle comment) | EDIT column (+ Cut/Copy/Paste NEW) + Write header buttons |
| Run menu incl. Run to Cursor, Breakpoints…, Clear All Breakpoints (N), Speed ▸ | RUN column; Speed → header Speed button / More ▾ |
| View ▸ Go to panel, per-tab show/hide checkboxes (menus.rs:268-285) | VIEW ▸ Go to panel ▸ (25 tabs by stage) + dock-group toggles Console / Machine dock / Registers dock + `Command::ToggleTab` |
| View ▸ Statistics…, Reset layout, Theme, text size | VIEW column (Theme + Phosphor) |
| Settings menu quick toggles + All settings… (menus.rs:321) | Settings window (gear, VIEW ▸ Settings…); Delay slots also RUN ▸ Branch delay slots |
| Help: Getting started, MIPS reference, Syscall reference, Welcome tips, Keyboard shortcuts, About | HELP column / "?" (Syscall reference → Reference ▸ Syscalls) |
| Toolbar Assemble (toolbar.rs:46) | Write primary "Assemble F3", Assemble "↻ Re-assemble F3", menu, F3 |
| Toolbar Run/Continue, Pause, Step, Step Over, Step Out, Back, Reset (toolbar.rs:55-124) | Run header controls (§6.4); also F-keys from every stage |
| Toolbar speed ComboBox (toolbar.rs:126) | Run header "Speed 30/s ▾" popup; Medium "30/s ▾"; Compact More ▾ ▸ Speed |
| Toolbar Delay slots checkbox (toolbar.rs:147) | RUN ▸ Branch delay slots; Settings ▸ Machine; status item `DELAY SLOTS ON/OFF` |
| Toolbar breakpoint counter (toolbar.rs:156) | Run header "Breakpoints N" (Medium "● N", Compact More ▾) |
| Toolbar status chip (toolbar.rs:175) | Status bar lead (§8) |
| Toolbar settings button ⛭ (toolbar.rs:167) | Header gear (all stages) |
| Status bar chip, PC + instruction, "N executed" (click → Statistics), "Undo N", note, file title, cursor | Lead; `PC …` (instruction in tooltip, click → Machine); `STEP N` (click → Statistics); HISTORY items + tooltip; right text; file name in Write items; cursor → editor footer |
| Dock: drag tabs, split, undock to windows, close tabs, Reset layout | Drag/split/undock per stage (primary panes fixed); close → View toggles; Reset layout (+ Undo toast) |
| Drop-a-file hint (app.rs:1653) | unchanged (restyled: canvas tint + accent text) |
| Window title "<file> - MIPS Assembly Simulator" (app.rs:125) | unchanged (see open question 1) |

---

## 14. Work packages (waves, files, sizes)

File ownership is exclusive within a wave. Wave 1a must merge before 1b; 1b before 2 (other areas' panel work runs in
wave 2 in parallel with SYSTEM wave 2, touching only their panel files). Wave 3 = integration.

| Wave | Id | Title | Files (exclusive) |
|---|---|---|---|
| 1a | SYSTEM-00 | Scaffolding: split `app.rs` into `app/mod.rs` + empty compiling submodules handed to other areas (`app/windows.rs` → WINDOWS, `app/run.rs` → RUN) + `app/tests.rs` (today's tests moved verbatim); create empty SYSTEM modules and register them in `main.rs` (`wb`, `workbench`, `header`, `fonts`). Other areas' new modules are declared by their own scaffolding packages (WINDOWS-03, RUN-00, …) in the same wave, so `main.rs`/`panels/mod.rs` edits must be serialised by the orchestrator (one combined scaffolding commit is simplest). | `main.rs`, `app.rs` → `app/mod.rs`, `app/windows.rs`, `app/run.rs`, `app/tests.rs`, new empty `wb/mod.rs`, `workbench/mod.rs`, `header.rs`, `fonts.rs` |
| 1a | SYSTEM-01 | Token palette (3 themes, incl. windows tokens) + ThemeId | `theme.rs` |
| 1a | SYSTEM-02 | Visuals per theme, Phosphor text mapping, chrome_scale | `appearance.rs` |
| 1a | SYSTEM-03 | Font hook (Plex, fallbacks, build cfg) | `fonts.rs`, `build.rs` (new), `crates/mips-gui/Cargo.toml` (`build = "build.rs"`), `assets/fonts/README.md` (new), `app/mod.rs` (one call in `MipsApp::new`), `app/tests.rs` (`Harness::new`) |
| 1a | SYSTEM-04 | `ThemePref::Phosphor`, `SettingsPage`, `SettingsFocus`, THEMES | `settings.rs`, `settings_ui.rs` (THEMES line + its test only) |
| 1b | SYSTEM-05 | wb component kit (icons, buttons incl. dialog kinds, checkbox/radio/key chip, stage tabs, segmented, chips, banners, notices, table helpers, inputs, focus ring, dark tooltip, menu rows, canvas grid + scanlines, `glyph_or`) | `wb/*.rs` |
| 1b | SYSTEM-06/07/08/09/17 | Stage model, Tab enum (25) + routing, persistence/migration, Action/Command/PanelCtx/UiState/Nav contracts, dock chrome style | `workbench/mod.rs`, `workbench/layout.rs`, `workbench/viewer.rs`, `docking.rs`, `panels/mod.rs` (incl. `Panels` moved from app.rs), stubs of new panel files only where the owner's scaffolding has not created them, one-line delegate methods in existing panel files, `persist.rs`, `commands.rs`, `app/mod.rs` (dock → workbench, routing), `menus.rs` / `toolbar.rs` / `status_bar.rs` (compile fixes only), test-harness `PanelCtx` constructors (`panels/registers/test_support.rs`, `panels/text_segment/test_support.rs`) |
| 2 | SYSTEM-10 | Frame loop, stage routing & auto-switch, status inputs, notifier integration, Run again, stage shortcuts | `app/mod.rs`, `shortcuts.rs` |
| 2 | SYSTEM-11 | Header + stage toolbars (renders `RunControls`) + responsive header + More ▾ | `header.rs`, `toolbar.rs` |
| 2 | SYSTEM-13 | Status bar model (`line_for`) + rendering | `status_bar.rs` |
| 2 | SYSTEM-16 | Compact Run: merged dock, console drawer, More ▾ dock overlay, machine-strip slot; px anchoring polish; pop-out | `workbench/*.rs` |
| 3 | SYSTEM-20 | Readability audit for 3 themes, DESIGN.md §9 rewrite | `panels/text_segment/theme_audit.rs`, `DESIGN.md` |

Not SYSTEM packages (owned elsewhere, consumed here): app-menu panel `menus.rs` (WINDOWS-05), notifier/toasts
`notify.rs`/`toasts.rs` (WINDOWS-02/16), session toasts + window wiring in `app/windows.rs` (WINDOWS-20),
`run_state.rs`/`run_controls.rs`/`history_bar.rs` (RUN), `BuildReport` (WRITE-ASSEMBLE).

Wave-2 call surface fixed in wave 1b (so `app/mod.rs` can call files owned by other wave-2 agents), each as a
compiling stub in 1b: `header::show(ui: &mut Ui, cx: &HeaderCtx, out: &mut Vec<Command>) -> HeaderResponse
{ logo: Response }`, `status_bar::line_for(stage: Stage, inputs: &StatusInputs) -> StatusLine`,
`status_bar::show(ui, &StatusLine) -> Option<StatusClick>`, `workbench::Workbench::{prepare, show, after_frame,
overlays, snapshot, restore, view_toggles}`; consumed from other areas: `menus::app_menu` (WINDOWS),
`notify::Notifier` (WINDOWS), `run_controls::run_controls` and `run_state::classify` (RUN), `history_bar::show` (RUN).

---

## 15. Shared contracts this area publishes / needs

Published (wave 1, consumed by every other area):
1. `theme::Palette` token fields of §1.1 (names as listed, incl. the windows tokens `scrim_soft`, `scrim`, `scrim_strong`,
   `on_scrim`, `control_border`, `shadow_context`), `ThemeId`, `palette(ui)`, `palette_ctx(ctx)`; old field names kept
   and re-pointed. (Sibling specs call it `theme::Tokens` / `tokens(ui)`: provide `pub type Tokens = Palette;` and
   `pub fn tokens(ui) -> Palette` as aliases.)
2. `wb` kit API: `wb::text::{TypeRole, font, rich, spaced_job, family, glyph_or}`, `wb::icons::{Icon, paint}` (the one
   icon module — no `ui/icons.rs`), `wb::button` (+ `checkbox16`, `radio14`, `key_chip`), `wb::tabs::{stage_tabs,
   segmented}`, `wb::chip`, `wb::banner`, `wb::notice`, `wb::table::{dashed_rule, row_bg, RowState}`, `wb::input`,
   `wb::focus::{track, ring}`, `wb::tooltip::dark`, `wb::section`, `wb::menu::item` (the menu-row kit — WINDOWS' `ui/
   menu_kit.rs` should wrap it rather than duplicate it), `wb::metrics` (`chrome_scale`), `wb::space::*`,
   `wb::canvas::{grid, scanlines}`.
3. `fonts::install(ctx)` — every test harness that renders UI calls it.
4. `Stage`, `DockGroup`, `LayoutMode`, `Workbench` (`focus`, `is_open`, `is_active`, `switch`, `view_toggles`,
   `snapshot`/`restore` for the "Layout reset" Undo toast, `pop_out`).
5. `Tab` (25 variants, append-only, serde names frozen), `Tab::{stage, group, is_primary, is_optional, title,
   menu_title, alias_in}`.
6. `Panels` in `panels/mod.rs` with `tab_ui` routing to one method per tab; optional per-panel
   `badge(&self, cx) -> Option<TabBadge>`, `tab_bar_accessory(&mut self, ui, cx)`, `machine_strip(ui, cx)`;
   `TabBadge`, `BadgeMark`.
7. `PanelCtx` gains `stage: Stage`, `mode: LayoutMode`, `ui: &UiState`, `run_view: &RunView` (type from RUN's
   `run_state.rs`), `chrome: &mut Chrome { bottom_inset: f32, accessory_hidden: bool }` and
   `fn mark_state_edited(&mut self)` (RUN/RBC contract C-PANELCTX).
8. `Action` gains `SwitchStage(Stage)`, `RunAgain`, `PopOut(Tab)`, `FocusConsoleInput`, `OpenSettingsAt(SettingsFocus)`,
   `Note(NoteKind, String)`, `JumpToLatest`, `RewindTo(u64)`, `ShowInPipeline(u32)`, `SetBreakpointEnabled(u32, bool)`
   (variants added by SYSTEM-09; non-shell semantics implemented by their owners in `app/run.rs` / `app/windows.rs`).
9. `Command` gains `ToggleGroup(DockGroup)`; `ShellWindow` becomes `{ Settings(Option<SettingsPage>), About,
   Shortcuts, Welcome, Breakpoints, Statistics, Reference(Option<RefTarget>) }` (windows.md §18.4);
   `EditorCommand` gains `Cut`, `Copy`, `Paste`.
10. `UiState` gains `stage`, `doc_empty`, `edit_can_undo`, `edit_can_redo` (names per windows.md), `asm: AsmState
    { NotAssembled, Ok { warnings }, Failed { errors, warnings, missing_include }, Stale { edits } }` (derived from
    `doc.last_build`), `history_len`, `history_limit`; `can_run()` is true when halted (Run again).
11. `settings::{SettingsPage { Machine, ProgramArguments, Assembler, Editor, Display }, SettingsFocus { …one variant
    per option a banner can point at: StepBackHistory, SelfModifyingCode, DelaySlots, ProgramArguments, … } with
    fn page()}`; `ThemePref::Phosphor`.
12. Toast anchor: `Shell::workspace_rect()` and bottom-chrome height for WINDOWS' toast layer.

Needed from other areas:
* WRITE(-ASSEMBLE): `EditorPanel::can_undo() / can_redo() / has_selection() / status_hint() -> Option<String>`,
  handling of `EditorRequest::{Cut, Copy, Paste}` (re-focus the TextEdit, then `ViewportCommand::RequestCut/
  RequestCopy/RequestPaste`), the editor footer with "Ln, Col" (replaces the status-bar cursor), an encoding note
  for the Write status item, `BuildReport` in `doc.last_build`, Listing/Report behaviour on stage entry.
* RUN: `run_state::{RunSituation, RunView, classify}`, `run_controls::{RunControls, run_controls}`,
  `history_bar::show` (30 px bar), `Panels::machine_strip`, Code view honouring `nav.text_addr` and
  `cx.chrome.bottom_inset`, breakpoint hit counts.
* WINDOWS: `menus::app_menu` (panel), `notify::Notifier` + `toasts.rs` (cards, policy, session-restore toasts),
  Settings opening on a page/focus, Reference window, Keyboard-shortcuts window listing the "Stages" section,
  Welcome dialog.
* All panel areas: replace the wave-1 delegate bodies, provide `badge()` where boards show badges (Stack ▲, Devices ▲,
  CP0 ●/◐, Problems · N, Report · N ✕/▲, Messages · N), use `wb` + tokens only (no hard-coded colours; theme_audit
  enforces).

---
## 16. Open questions

1. **App name.** The boards brand the app "MIPS/LAB" ("About MIPS/LAB"). The eframe app name passed to `run_native`
   ("MIPS Assembly Simulator", main.rs) decides the storage path — changing it would silently drop every user's
   settings, so it must stay. Should the window title change to "fact.asm — MIPS/LAB"? (Spec: keep the title; add
   `APP_BRAND = "MIPS/LAB"` for in-app text, as windows.md asks.)
2. **Local time of day** ("auto-saved draft 10:41", "BUILD FROM 10:42", "from 10:41") needs a local-time source; std has
   none. Add a small dependency (e.g. `jiff`) or show relative times ("2 min ago")? (Shared with windows.md Q3.)
3. **Info toasts**: confirm the allow-list (windows.md §4.3 table; this spec §9.3 agrees).
4. **F5 when the program has finished = Run again** (Reset + Run), as the "↻ Run again F5" button implies — today F5
   warns "The program has finished. Press Reset (F12)…". OK to change (`UiState::can_run` true when halted)?
5. **No close buttons on docked default tabs** (boards show none); hiding is per dock group via VIEW, "Go to panel" and
   pop-out windows. Acceptable, or keep per-tab close?
6. Console tab bar is 32 px on the boards vs 36 px for other docks; egui_dock has one tab-bar height. Use 36 everywhere?
7. Phosphor text glow cannot be reproduced cheaply in egui — ship without glow?
8. `Ctrl+1/2/3` for stages is not on the boards (write-assemble.md: "Ctrl/Alt shortcut if the shell adds one") —
   confirm Ctrl (alternative `Alt+1/2/3`).
9. VIEW ▸ "Settings…" and "Go to panel ▸" are kept here (the only menu route to optional tabs such as Bitmap/Keyboard),
   windows.md removes them. Keep?
10. Help ▸ Reference and "?" open the Reference **window** in every stage, while F1 in Write uses the Write side-dock
    tab — confirm (shared with write-assemble.md / windows.md).
11. Should the active stage be restored at startup (spec: always Write, because nothing is assembled at launch)?
12. Breakpoint hit counts ("HIT 3 TIMES") and disabled breakpoints ("1 DISABLED (LINE 42)") come from RUN's
    `RunView.bp_hits` and WINDOWS' breakpoint book — the status texts appear only once those land.
13. `GotoSource` in the Run stage (clicking a Messages entry or a Variables row) switches to Write, as the sibling specs
    assume. Should Run instead scroll its own Code view and keep Write for the explicit "Edit source" link?
14. Entering the Assemble stage auto-assembles a stale build (write-assemble.md §6.2 Q7) — the stage tabs then have a
    side effect; acceptable?
15. Old `mips.dock` layouts are **reset** (one-time notice), not migrated: the enum stays append-only so the old value
    still decodes, but the 3-stage model has no faithful mapping of an IDE-style layout (run-code-top.md C-TABS suggested
    "old layouts gain the new tabs"). Confirm reset.
