//! Tests of the Memory range window: resolving, ranges, prefill and its
//! notice, resolution notes, the error field, the preview, the window in
//! three themes, its first position and the 960 × 600 clamp, the glyphs, and
//! its shots (board 5-windows/WinExportRange).

use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::{self, audit};
use crate::settings::{Settings, ThemeChoice};
use eframe::egui::{Context, Event, FullOutput, PointerButton, RawInput};
use mips_core::layout::TEXT_BASE;

fn program() -> Program {
    mips_core::assemble(
        ".data\narray: .word 1, 2, 3\nbuf: .space 64\n.text\nmain: nop\n",
        &mips_core::AsmOptions::default(),
    )
    .unwrap()
}

#[test]
fn addresses_labels_registers_and_offsets() {
    let p = program();
    let cpu = CpuState::reset(TEXT_BASE);
    let r = |t: &str| resolve(t, Some(&p), &cpu);
    assert_eq!(r("0x10010000"), Ok(DATA_BASE));
    assert_eq!(r("10010004"), Ok(DATA_BASE + 4), "bare digits are hex, as in the Memory panel");
    assert_eq!(r("array"), Ok(DATA_BASE));
    assert_eq!(r("buf"), Ok(DATA_BASE + 12));
    assert_eq!(r("array+8"), Ok(DATA_BASE + 8));
    assert_eq!(r(" buf - 0x4 "), Ok(DATA_BASE + 8));
    assert_eq!(r("$sp"), Ok(SP_INIT));
    assert_eq!(r("$29-16"), Ok(SP_INIT - 16));
    assert_eq!(r("$pc"), Ok(TEXT_BASE));
    assert!(r("nowhere").unwrap_err().contains("not a label, register or address"));
    assert!(r("$t99").unwrap_err().contains("not a register"));
    assert!(r("array+x").unwrap_err().contains("not a number"));
    assert!(r("").unwrap_err().contains("Enter"));
}

#[test]
fn ranges_take_an_end_or_a_length() {
    let p = program();
    let cpu = CpuState::reset(TEXT_BASE);
    assert_eq!(resolve_range("array", "+12", Some(&p), &cpu), Ok((DATA_BASE, DATA_BASE + 12)));
    assert_eq!(resolve_range("array", "buf+64", Some(&p), &cpu), Ok((DATA_BASE, DATA_BASE + 76)));
    assert!(resolve_range("buf", "array", Some(&p), &cpu).unwrap_err().contains("must be after"));
    assert!(resolve_range("x", "+1", None, &cpu).unwrap_err().starts_with("Start:"));
    assert!(resolve_range("0", "+y", None, &cpu).unwrap_err().starts_with("End:"));
}

/// Extended in STATS-RANGE: `open_with` reports (and keeps) the prefill source.
#[test]
fn opening_prefills_from_the_memory_view_or_the_data() {
    let p = program();
    let mut d = RangeDialog::default();
    assert_eq!(d.open_with(None, Some(&p)), PrefillSource::ProgramData);
    assert!(d.open);
    let (s, e) = p.data_ranges()[0];
    assert_eq!(s, DATA_BASE);
    assert_eq!((d.start.as_str(), d.end.clone()), ("array", format!("+{}", (e - s).clamp(16, 4096))));
    assert_eq!(d.open_with(Some((0x1004_0000, 0x1004_0100)), Some(&p)), PrefillSource::MemoryTab);
    assert_eq!((d.start.as_str(), d.end.as_str()), ("0x10040000", "0x10040100"));
    let mut fresh = RangeDialog::default();
    assert_eq!(fresh.open_with(None, None), PrefillSource::Default);
    assert_eq!(fresh.end, "+256");
    assert_eq!(fresh.open_with(None, Some(&p)), PrefillSource::Kept);
    assert_eq!(fresh.prefill, Some(PrefillSource::Kept));
}

/// The prefill notice's verbatim texts, shown until a field changes.
#[test]
fn the_prefill_notice_names_its_source() {
    let p = program();
    let mut d = RangeDialog::default();
    d.open_with(Some((DATA_BASE, DATA_BASE + 256)), Some(&p));
    assert_eq!(d.prefill_notice().as_deref(), Some("Filled in from the rows the Memory tab was showing."));
    d.end = "+16".into();
    assert_eq!(d.prefill_notice(), None, "edited: no longer what was filled in");
    let mut d = RangeDialog::default();
    d.open_with(None, Some(&p));
    assert_eq!(d.prefill_notice().as_deref(), Some("Filled in with the program’s first data area (array)."));
    let mut d = RangeDialog::default();
    d.open_with(None, None);
    assert_eq!(d.prefill_notice().as_deref(), Some("Filled in with 0x10010000 +256."));
    d.open_with(None, None);
    assert_eq!(d.prefill_notice().as_deref(), Some("Your last range is kept."));
    assert_eq!(RangeDialog::default().prefill_notice(), None);
}

/// What the notes next to the fields say (WN §14.3).
#[test]
fn notes_say_what_the_fields_resolve_to() {
    let p = program();
    let cpu = CpuState::reset(TEXT_BASE);
    let start = |t: &str| start_note(t, Some(&p), &cpu).map(|n| n.text());
    let end = |t: &str| end_note(t, Some(&p), &cpu).map(|n| n.text());
    assert_eq!(start("0x10010000").as_deref(), Some("= array"), "a number at a label");
    assert_eq!(start("1001000c").as_deref(), Some("= buf"));
    assert_eq!(start("0x10010004"), None, "a number with no label");
    assert_eq!(start("buf").as_deref(), Some("= 0x1001000c"));
    assert_eq!(start("$sp-16").as_deref(), Some("= 0x7fffefec"));
    assert_eq!(start("nowhere"), None);
    assert_eq!(end("0x10010100").as_deref(), Some("exclusive"));
    assert_eq!(end("+256").as_deref(), Some("256 bytes"));
    assert_eq!(end("+4096").as_deref(), Some("4,096 bytes"));
    assert_eq!(end("+1").as_deref(), Some("1 byte"));
    assert_eq!(end("+lots"), None);
    assert_eq!(end("array+8").as_deref(), Some("= 0x10010008"));
    assert!(start_note("buf", Some(&p), &cpu).unwrap().is_mono());
    assert!(!start_note("0x10010000", Some(&p), &cpu).unwrap().is_mono());
}

/// Errors mark the field they are about: Start for "Start:", End otherwise.
#[test]
fn errors_go_to_their_field() {
    let p = program();
    let cpu = CpuState::reset(TEXT_BASE);
    let field = |s: &str, e: &str| error_field(&resolve_range(s, e, Some(&p), &cpu).unwrap_err());
    assert_eq!(field("", "+4"), RangeField::Start);
    assert_eq!(field("$t99", "+4"), RangeField::Start);
    assert_eq!(field("array", "bufer+64"), RangeField::End);
    assert_eq!(field("array", "+lots"), RangeField::End);
    assert_eq!(field("buf", "array"), RangeField::End, "the end before the start");
    assert_eq!(field("0x10010000", "$sp"), RangeField::End, "too large a span");
}

/// The preview: the header and the first 3 lines of the file, computed over
/// 64 bytes at most; raw bytes show the count and the first 16 bytes.
#[test]
fn the_preview_shows_the_first_lines_of_the_file() {
    let read = |a: u32| (a & 0xff) as u8;
    let (start, end) = (DATA_BASE, DATA_BASE + 256);
    let full = |f| match export::memory_range(start, end, f, &read).unwrap() {
        export::ExportData::Text(t) => t,
        export::ExportData::Bytes(_) => unreachable!(),
    };
    for f in [RangeFormat::HexDump, RangeFormat::Words] {
        let lines = preview_lines(start, end, f, &read);
        let expected: Vec<String> = full(f).lines().take(PREVIEW_LINES).map(str::to_string).collect();
        assert_eq!(lines, expected, "{f:?}: the same lines as the file");
    }
    assert_eq!(
        preview_lines(start, end, RangeFormat::HexDump, &read)[0],
        "# Memory 0x10010000 - 0x100100ff (256 bytes, current contents)"
    );
    // A short range has fewer lines.
    assert_eq!(preview_lines(start, start + 4, RangeFormat::HexDump, &read).len(), 2);
    let raw = preview_lines(start, end, RangeFormat::Raw, &read);
    assert_eq!(raw[0], "(binary file: the 256 bytes exactly as in memory)");
    assert_eq!(raw[1], "00 01 02 03 04 05 06 07 08 09 0a 0b 0c 0d 0e 0f …");
    assert_eq!(preview_lines(start, start + 2, RangeFormat::Raw, &read)[1], "00 01");
    // Only the first 64 bytes are read.
    let reads = std::cell::Cell::new(0u32);
    let counting = |a: u32| {
        reads.set(reads.get() + 1);
        read(a)
    };
    preview_lines(start, start + 16 * 1024 * 1024, RangeFormat::HexDump, &counting);
    assert!(reads.get() <= PREVIEW_BYTES + 16, "{} reads", reads.get());
    assert_eq!(preview_file_name("fact.asm", start, RangeFormat::HexDump), "fact_memory_10010000.txt");
    assert_eq!(preview_file_name("fact.asm", start, RangeFormat::Raw), "fact_memory_10010000.bin");
}

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1440.0, 900.0) };
const WORKSPACE: Rect = Rect { min: Pos2::new(0.0, 56.0), max: Pos2::new(1440.0, 836.0) };

/// A context in `theme` at the default text sizes, after one pass.
fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    let d = Settings::default();
    appearance::apply(&ctx, StyleKey { theme, body: d.font_size, mono: d.code_font_size });
    ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
    ctx
}

/// One frame of the window; returns the output and the request.
fn frame(
    ctx: &Context,
    d: &mut RangeDialog,
    p: &Program,
    screen: Rect,
    workspace: Rect,
    events: Vec<Event>,
) -> (FullOutput, Option<RangeRequest>) {
    let cpu = CpuState::reset(TEXT_BASE);
    let read = |a: u32| (a & 0x7f) as u8;
    let view =
        RangeView { program: Some(p), cpu: &cpu, heap_end: HEAP_BASE, read: &read, file_label: "fact.asm", workspace };
    let input = RawInput { screen_rect: Some(screen), events, ..Default::default() };
    let mut request = None;
    let mut out = ctx.run_ui(input, |ui| request = d.draw(ui.ctx(), &view));
    out.textures_delta.clear();
    (out, request)
}

/// Frames past the window's sizing pass and fade-in; returns the last one.
fn settle(ctx: &Context, d: &mut RangeDialog, p: &Program, screen: Rect, workspace: Rect) -> FullOutput {
    let mut out = frame(ctx, d, p, screen, workspace, vec![]).0;
    for _ in 0..15 {
        out = frame(ctx, d, p, screen, workspace, vec![]).0;
    }
    out
}

/// Every text drawn in `out`.
fn texts(out: &FullOutput) -> String {
    let mut all = String::new();
    for clipped in &out.shapes {
        if let egui::Shape::Text(t) = &clipped.shape {
            all.push_str(t.galley.text());
            all.push('\n');
        }
    }
    all
}

/// Deliberately changed in STATS-RANGE: `draw` takes a [`RangeView`].
#[test]
fn the_window_renders() {
    let p = program();
    let ctx = egui::Context::default();
    let mut d = RangeDialog::default();
    d.open_with(None, Some(&p));
    assert_eq!(frame(&ctx, &mut d, &p, SCREEN, WORKSPACE, vec![]).1, None);
    assert!(d.open);
}

/// Valid and invalid ranges in three themes: the texts, the preview, the
/// error notice instead, and the readability audit.
#[test]
fn the_window_is_readable_in_three_themes() {
    let p = program();
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        for valid in [true, false] {
            let ctx = themed(theme);
            let mut d = RangeDialog::default();
            d.open_with(Some((DATA_BASE, DATA_BASE + 256)), Some(&p));
            if !valid {
                d.start = "buf".into();
                d.end = "array".into();
            }
            let mut out = frame(&ctx, &mut d, &p, SCREEN, WORKSPACE, vec![]).0;
            for _ in 0..20 {
                out = frame(&ctx, &mut d, &p, SCREEN, WORKSPACE, vec![]).0;
            }
            audit::assert_readable(&ctx, &out);
            let all = texts(&out);
            for t in
                [TITLE, "Quick picks:", "FORMAT", "Hex + ASCII dump (16 bytes per line)", ".bin", "Cancel", "Export…"]
            {
                assert!(all.contains(t), "{theme:?}: {t} in {all}");
            }
            if valid {
                assert!(all.contains("0x10010000 - 0x100100ff (256 bytes)"), "{all}");
                assert!(all.contains("FIRST LINES OF") && all.contains("fact_memory_10010000.txt"), "{all}");
                assert!(all.contains("= array") && all.contains("exclusive"), "{all}");
                assert!(all.contains("Filled in from the rows the Memory tab was showing."), "{all}");
            } else {
                assert!(all.contains("The end (0x10010000) must be after the start (0x1001000c)."), "{all}");
                assert!(!all.contains("FIRST LINES OF"), "no preview while invalid");
                assert!(all.contains("= 0x1001000c"), "{all}");
            }
        }
    }
}

/// The offending field gets the 2 px error border.
#[test]
fn the_error_border_moves_to_the_offending_field() {
    let p = program();
    let ctx = themed(ThemeChoice::Light);
    let red = |out: &FullOutput| -> Vec<Rect> {
        out.shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r) if r.stroke.color == crate::theme::LIGHT.error && r.stroke.width == 2.0 => {
                    Some(r.rect)
                }
                _ => None,
            })
            .collect()
    };
    let mut d = RangeDialog::default();
    d.open_with(None, Some(&p));
    d.start = "$t99".into();
    let start_red = red(&settle(&ctx, &mut d, &p, SCREEN, WORKSPACE));
    d.start = "buf".into();
    d.end = "array".into();
    let end_red = red(&frame(&ctx, &mut d, &p, SCREEN, WORKSPACE, vec![]).0);
    assert_eq!((start_red.len(), end_red.len()), (1, 1), "{start_red:?} {end_red:?}");
    assert!(end_red[0].top() > start_red[0].bottom(), "End is the second row: {start_red:?} {end_red:?}");
    d.end = "+16".into();
    assert!(red(&frame(&ctx, &mut d, &p, SCREEN, WORKSPACE, vec![]).0).is_empty(), "valid: no error border");
}

/// Clicking a format row selects it, and Export… returns the request.
#[test]
fn a_format_row_and_export_work_by_pointer() {
    let p = program();
    let ctx = themed(ThemeChoice::Light);
    let mut d = RangeDialog::default();
    d.open_with(Some((DATA_BASE, DATA_BASE + 32)), Some(&p));
    let out = settle(&ctx, &mut d, &p, SCREEN, WORKSPACE);
    let find = |out: &FullOutput, text: &str| {
        out.shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.text() == text => Some(t.visual_bounding_rect().center()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{text} drawn"))
    };
    let click = |ctx: &Context, d: &mut RangeDialog, at: Pos2| {
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        frame(ctx, d, &p, SCREEN, WORKSPACE, vec![Event::PointerMoved(at)]);
        frame(ctx, d, &p, SCREEN, WORKSPACE, vec![press(true)]);
        frame(ctx, d, &p, SCREEN, WORKSPACE, vec![press(false)]).1
    };
    let raw = find(&out, RangeFormat::Raw.label());
    click(&ctx, &mut d, raw);
    assert_eq!(d.format, RangeFormat::Raw);
    let out = frame(&ctx, &mut d, &p, SCREEN, WORKSPACE, vec![]).0;
    assert!(texts(&out).contains("(binary file: the 32 bytes exactly as in memory)"), "{}", texts(&out));
    let export_at = find(&out, "Export…");
    let request = click(&ctx, &mut d, export_at);
    assert_eq!(request, Some(RangeRequest { start: DATA_BASE, end: DATA_BASE + 32, format: RangeFormat::Raw }));
    assert!(!d.open, "Export… closes the window");
}

/// The window opens below the header (R25) and fits a 960 × 600 window
/// with its footer on screen.
#[test]
fn the_window_opens_below_the_header_and_fits_960_by_600() {
    let p = program();
    for (screen, workspace) in [
        (SCREEN, WORKSPACE),
        (Rect::from_min_size(Pos2::ZERO, vec2(960.0, 600.0)), Rect::from_min_max(pos2(0.0, 56.0), pos2(960.0, 566.0))),
    ] {
        let ctx = themed(ThemeChoice::Light);
        let mut d = RangeDialog::default();
        d.open_with(Some((DATA_BASE, DATA_BASE + 256)), Some(&p));
        let out = settle(&ctx, &mut d, &p, screen, workspace);
        let rect = ctx.memory(|mem| mem.area_rect(Id::new("mips-export-range"))).expect("shown");
        assert!(rect.top() >= workspace.top(), "{screen:?}: below the header: {rect:?}");
        assert!(rect.bottom() <= workspace.bottom() + 1.0, "{screen:?}: above the status bar: {rect:?}");
        assert!(rect.right() <= screen.right(), "{screen:?}: {rect:?}");
        assert!(texts(&out).contains("Export…"), "the footer is shown");
        if screen == SCREEN {
            assert_eq!(rect.left_top(), pos2(240.0, 96.0), "the board's position");
            assert!((rect.width() - 600.0).abs() < 1.0, "{rect:?}");
        }
    }
}

/// The window's own strings use only glyphs the fonts have (▸ ✓ ✕ are painted).
#[test]
fn range_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let sans = egui::FontFamily::Proportional;
    let mut strings: Vec<String> = INTRO.iter().map(|(t, _)| t.to_string()).collect();
    for source in [PrefillSource::MemoryTab, PrefillSource::ProgramData, PrefillSource::Default, PrefillSource::Kept] {
        strings.push(prefill_text(source, "s_title"));
    }
    strings.extend(["Export…".to_string(), "Quick picks:".to_string(), "FIRST LINES OF".to_string()]);
    strings.push(SUBTITLE.chars().filter(|&c| crate::wb::icons::glyph_icon(c).is_none()).collect());
    for text in &strings {
        let missing = crate::wb::text::missing_glyphs(&ctx, &sans, text);
        assert!(missing.is_empty(), "{text:?}: {missing:?}");
    }
    // The raw preview's … is set in mono and falls back to the sans font.
    for c in crate::wb::text::missing_glyphs(&ctx, &egui::FontFamily::Monospace, "00 01 …") {
        assert!(crate::wb::text::missing_glyphs(&ctx, &sans, &c.to_string()).is_empty(), "{c}");
    }
    for c in ['▸', '✓', '✕'] {
        assert!(crate::wb::icons::glyph_icon(c).is_some(), "{c}");
    }
}

mod shots {
    use super::*;
    use crate::shots::out_dir;
    use crate::statistics::tests::{dismiss_toasts, fact_shot};

    /// Board 5-windows/WinExportRange: the window over the Run stage,
    /// filled in from the Memory tab's rows (valid), and the invalid range of
    /// the board's right column, in Light, Dark and Phosphor; also the raw
    /// format and a 960 × 600 window.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_stats_range_ --test-threads=1`"]
    fn shots_stats_range_export_range() {
        let dir = std::env::temp_dir().join(format!("mips-gui-range-shots-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let out = out_dir("stats_range");
        let open = |app: &mut crate::app::MipsApp| {
            let program = app.machine.program.clone();
            app.shell.windows.range_dialog.open_with(Some((DATA_BASE, DATA_BASE + 256)), program.as_deref());
            dismiss_toasts(app);
        };
        for (theme, name) in
            [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
        {
            let mut shot = fact_shot(&dir, theme, egui::vec2(1440.0, 900.0), 40);
            shot.app(open);
            shot.frames(3);
            shot.save(out.join(format!("win_export_range_{name}.png")));
            shot.app(|app| {
                let d = &mut app.shell.windows.range_dialog;
                d.start = "results".into();
                d.end = "s_title".into();
            });
            shot.frames(3);
            shot.save(out.join(format!("win_export_range_invalid_{name}.png")));
        }
        let mut shot = fact_shot(&dir, ThemeChoice::Light, egui::vec2(1440.0, 900.0), 40);
        shot.app(open);
        shot.app(|app| app.shell.windows.range_dialog.format = RangeFormat::Raw);
        shot.frames(3);
        shot.save(out.join("win_export_range_raw_light.png"));
        let mut shot = fact_shot(&dir, ThemeChoice::Light, egui::vec2(960.0, 600.0), 40);
        shot.app(open);
        shot.frames(3);
        shot.save(out.join("win_export_range_960x600.png"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
