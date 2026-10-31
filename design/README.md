# MIPS/LAB Workbench: UI design

This folder holds the design for the GUI overhaul. It covers every screen, dock tab, window and edge-case state of the simulator, drawn as mockups. The mockups use real data from the canonical example `fact.asm` and the app's own wording.

- **`screens/`** holds a PNG of every board, grouped by canvas page. `screens/index.json` maps each PNG to its title and the component state it shows.
- **`mockups/`** holds the board sources (`*.dc.html`) and `canvas.json`, the board index with positions, sizes, titles and pages.
- **`tools/`** has the scripts that render and check the mockups.
- **`spec/`** holds the implementation spec, one file per area (`system-shell`, `write-assemble`, `run-code-top`, `run-bottom-console`, `windows`), and `PLAN.md`, the wave-by-wave implementation plan, with its review in `PLAN-critique.md`. Where the plan and a spec disagree, the plan wins (its §1.1 errata and the orchestrator rulings in §9). The overhaul is implemented: `PLAN.md` §9 ends with the final status, the deviations from the specs and the deferred items, and `DESIGN.md` §9 at the repository root describes the GUI as shipped.

The interactive canvas lives at <https://claude.ai/artifact/3cnnYApxGfg5sMhU6aDjKg>. It is private to the owner unless shared from its Share menu.

## The design in brief

The window is a **Workbench** with three stages, picked from tabs in the header:

| Stage | Main area | Docks |
|---|---|---|
| **1 Write** | Source editor with gutter breakpoints, hover help, go-to-line and F1 reference | Outline · Problems · Reference · Examples |
| **2 Assemble** | Assembled listing (address, machine code, source) | Report · Labels · Layout · Encoding |
| **3 Run** | Code view with the PC, breakpoints, per-line values and a step-back history bar | Top: Machine · Pipeline · Devices · Inspector. Bottom: Registers · FPU · CP0 · Memory · Stack · Variables. Console: Console · Messages |

A status bar shows the run state in words and colour. Banners above the code explain unusual states, such as an exception with no handler, a bad jump, a stuck handler, or the end of step-back history.

There are three themes: **Light** (Blueprint), **Dark** and **Phosphor**. Phosphor was proposed by the design and is now built (without the CSS text glow). The design-system boards specify every token for each theme, with WCAG contrast figures. Text uses IBM Plex Sans; code uses IBM Plex Mono.

Some items are labelled **(proposed)** on a board, such as the Phosphor theme, the breakpoint enable toggle and hit counts, and the export preview sheet. They were new features when the boards were drawn; the overhaul built almost all of them (`PLAN.md` §6 lists what was included and the five items that were deferred, such as code folding). The grey annotation text and the proposed tags are never rendered in the app. Real screenshots of the shipped app are in `docs/screenshots/`.

## Canvas pages

| Folder | Page | Boards | What it shows |
|---|---|---:|---|
| `screens/1-wb` | Workbench | 23 | The three stages and every dock sub-tab |
| `screens/2-system` | Design system & themes | 7 | Tokens, type and components in Light, Dark and Phosphor; Run in Dark and Phosphor; 1280 and 1024 px windows |
| `screens/3-states` | States & edge cases | 32 | Running, breakpoint, exception, exited, rewound and stress states; empty, unsaved and large files; edge cases for each dock |
| `screens/4-more` | More run states | 43 | Every way a program ends, exceptions with no handler, handlers and interrupts, step-back limits, Step Over/Out, Memory editing, editor aids, Devices/Inspector/Pipeline options |
| `screens/5-windows` | Menus, dialogs & windows | 21 | App menu, welcome, every Settings page, Breakpoints, Reference, Shortcuts, syscall dialogs, Statistics, Export, unsaved-changes prompts, context menus, toasts |

The canvas also has three older exploration pages: Run layouts, Blueprint Lab and Explorations. Their sources are not in this folder.

## Working with the mockups

Each core component takes a `state`, `tab` or `kind` property and switches its data in `renderVals()`. Wrapper boards such as `WbRunTrap.dc.html` mount one core component with fixed properties. The core components are:

- the stages: `WbWrite`, `WbAssemble`, `WbRun`
- the docks: `DockWrite`, `DockAssemble`, `DockRunTop`, `DockRunBottom`, `DockConsole`
- the windows: `WbWindow`, `WbWindow2`
- `DesignSystem`, `WbRunDark`, `WbRunPhosphor` and `WbNarrow`

```bash
node design/tools/check.js design/mockups
```

This checks every component and state combination. Each state must render, every `{{hole}}` must resolve, and every `dc-import` must name a real component and state.

```bash
node design/tools/render_all.js
```

This re-renders `screens/` with headless Chrome (set `CHROME` to override the path). You need to be online, because the mockups load the Plex fonts from Google Fonts. You can also pass an output folder, a page id and a name filter, for example `node design/tools/render_all.js out more WbRunT`.
