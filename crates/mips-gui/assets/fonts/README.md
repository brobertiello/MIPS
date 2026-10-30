# Bundled fonts

The workbench uses **IBM Plex Sans** and **IBM Plex Mono** (release 1.1.0 of each,
from the `ibm-plex-sans.zip` and `ibm-plex-mono.zip` assets of
<https://github.com/IBM/plex/releases>, `fonts/complete/ttf`). These seven files are
compiled into the app:

| File | Used for |
|---|---|
| `IBMPlexSans-Regular.ttf` | proportional text (400) |
| `IBMPlexSans-Medium.ttf` | `sans-500` |
| `IBMPlexSans-SemiBold.ttf` | `sans-600` (buttons, tabs, headings) |
| `IBMPlexSans-Bold.ttf` | `sans-700` (section titles) |
| `IBMPlexMono-Regular.ttf` | code, values, status bar (400) |
| `IBMPlexMono-Medium.ttf` | `mono-500` |
| `IBMPlexMono-SemiBold.ttf` | `mono-600` (logo, bold syntax) |

IBM Plex is licensed under the SIL Open Font License 1.1 (`OFL.txt`), which allows
bundling the fonts with the application.

`build.rs` sets `cfg(mips_plex_fonts)` only when **all seven** files exist, and reruns
whenever this folder changes. Without them the app falls back to egui's built-in fonts:
the named weight families (`sans-500` … `mono-600`) are then copies of egui's
proportional and monospace fonts, so 500, 600 and 700 look like 400. Glyphs that
the fonts lack (▾ ▸ ● ✕ ✓ …) are painted by `wb::icons` either way.
