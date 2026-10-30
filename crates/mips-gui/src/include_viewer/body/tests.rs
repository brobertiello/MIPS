//! Tests of the shared include body: breakpoint states, the PC line,
//! diagnostics, find matches, clicks, scrolling, the one highlighter and
//! readability in three themes.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::{self, audit, paint};
use crate::settings::{Settings, ThemeChoice};
use crate::theme::{DARK, LIGHT, PHOSPHOR, palette_ctx};
use eframe::egui::{Context, Event, FullOutput, PointerButton, RawInput, Shape, epaint};
use mips_core::layout::TEXT_BASE;
use mips_core::program::SourceFile;

/// One pass of `ctx` with `f` (textures dropped).
fn run(ctx: &Context, input: RawInput, f: impl FnMut(&mut egui::Ui)) -> FullOutput {
    let mut out = ctx.run_ui(input, f);
    out.textures_delta.clear();
    out
}

/// The included file the sample program is moved into (21 lines; code on
/// lines 5–16 as in `paint::sample_program`).
const LIB: &str = "# lib.asm: helpers\n.text\n.globl main\n\nmain: li $t0, 5\nla $a0, msg\nlw $t1, 0($a0)\n\
                   sb $t1, 3($a0)\nloop: addi $t0, $t0, -1\nbne $t0, $zero, loop\njal func\n\
                   add.d $f0, $f2, $f4\nsyscall\n.word 0xffffffff\n\nfunc: jr $ra  # back\n\n\n\n\
                   mfc0 $k0, $13\neret";

/// The sample program with every word moved into included file 1, `lib.asm`;
/// breakpoints: line 9 enabled (from `loaded_machine`), line 11 disabled.
fn included_machine() -> (Machine, BreakpointBook) {
    let mut program = paint::sample_program();
    program.files.push(SourceFile { name: "lib.asm".into(), path: None });
    for e in &mut program.text {
        e.loc.file = 1;
    }
    let machine = paint::loaded_machine(program);
    let mut book = BreakpointBook::default();
    book.disabled_addrs.insert(TEXT_BASE + 4 * 7);
    (machine, book)
}

fn diags() -> Vec<Diagnostic> {
    vec![
        Diagnostic::error(SourceLoc::new(1, 6), "first problem"),
        Diagnostic { severity: Severity::Warning, ..Diagnostic::error(SourceLoc::new(1, 7), "a warning") },
        Diagnostic::error(SourceLoc::new(0, 8), "in the main file"),
    ]
}

/// A context with the app's fonts in `theme` that has run one pass.
fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    set_theme(&ctx, theme);
    let _ = run(&ctx, RawInput::default(), |_| {});
    ctx
}

fn set_theme(ctx: &Context, theme: ThemeChoice) {
    let d = Settings::default();
    appearance::apply(ctx, StyleKey { theme, body: d.font_size, mono: d.code_font_size });
}

const SCREEN: egui::Vec2 = egui::vec2(700.0, 420.0);

/// One frame of the body over the whole screen.
#[allow(clippy::too_many_arguments)]
fn frame(
    ctx: &Context,
    events: Vec<Event>,
    machine: &Machine,
    book: &BreakpointBook,
    text: &str,
    pc_line: Option<u32>,
    scroll_to: Option<u32>,
    highlights: &[(u32, Range<usize>)],
    current: Option<(u32, Range<usize>)>,
    scroll: &mut IncludeScroll,
) -> (FullOutput, Vec<ViewerEvent>) {
    let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)), events, ..Default::default() };
    let diags = diags();
    let mut out = Vec::new();
    let output = run(ctx, input, |ui| {
        out = include_body(
            ui,
            IncludeBodyCtx {
                file: 1,
                name: "lib.asm",
                text,
                diags: &diags,
                breakpoints: book,
                machine,
                pc_line,
                scroll_to,
                highlights,
                current: current.clone(),
                scroll,
            },
        );
    });
    (output, out)
}

/// Every shape of a frame, flattened, with its clip rect.
fn shapes(out: &FullOutput) -> Vec<Shape> {
    fn walk(shape: &Shape, into: &mut Vec<Shape>) {
        if let Shape::Vec(v) = shape {
            for s in v {
                walk(s, into);
            }
        } else {
            into.push(shape.clone());
        }
    }
    let mut all = Vec::new();
    for c in &out.shapes {
        walk(&c.shape, &mut all);
    }
    all
}

/// The painted text shapes whose text is exactly `needle`.
fn texts<'a>(all: &'a [Shape], needle: &str) -> Vec<&'a epaint::TextShape> {
    all.iter()
        .filter_map(|s| match s {
            Shape::Text(t) if t.galley.text() == needle => Some(t),
            _ => None,
        })
        .collect()
}

/// The colour of a one-section text shape.
fn text_color(t: &epaint::TextShape) -> Color32 {
    t.override_text_color.unwrap_or(t.galley.job.sections[0].format.color)
}

/// The y centre of 1-based `line` in a body drawn at the top of the screen
/// (measured in a context of its own: a pass in the body's context would
/// drop the widgets the next frame hit-tests against).
fn row_y(_ctx: &Context, line: u32) -> f32 {
    let probe = themed(ThemeChoice::Light);
    let mut y = 0.0;
    let _ = run(&probe, RawInput::default(), |ui| {
        let g = Geometry::of(ui);
        y = ui.min_rect().top() + g.pad_y + (line as f32 - 0.5) * g.row_h;
    });
    y
}

#[test]
fn breakpoints_come_from_the_program_or_from_the_book_by_name() {
    let (machine, book) = included_machine();
    let lines = breakpoint_lines(1, "lib.asm", &machine, &book);
    assert_eq!(lines, HashMap::from([(9, true), (11, false)]));
    assert_eq!(code_lines(1, "lib.asm", &machine).map(|c| c.contains(&5) && !c.contains(&4)), Some(true));
    // Another file of the same index (a failed build's list): the book's lines by name.
    let mut book = BreakpointBook::default();
    book.lines.push(crate::breakpoint_list::SavedBreakpoint { file: Some("other.asm".into()), line: 3, word: 0 });
    book.lines.push(crate::breakpoint_list::SavedBreakpoint { file: None, line: 4, word: 0 });
    book.disabled.push(crate::breakpoint_list::SavedBreakpoint { file: Some("other.asm".into()), line: 5, word: 0 });
    assert_eq!(breakpoint_lines(1, "other.asm", &machine, &book), HashMap::from([(3, true), (5, false)]));
    assert_eq!(code_lines(1, "other.asm", &machine), None, "unknown: every line may hold a breakpoint");
    // No program at all.
    let empty = Machine::new(mips_core::MachineConfig::default());
    assert_eq!(breakpoint_lines(1, "other.asm", &empty, &book), HashMap::from([(3, true), (5, false)]));
}

#[test]
fn diagnostics_are_per_line_with_the_worst_severity() {
    let mut all = diags();
    all.push(Diagnostic { severity: Severity::Warning, ..Diagnostic::error(SourceLoc::new(1, 6), "and a warning") });
    let lines = line_diags(1, &all);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[&6].severity, Severity::Error);
    assert_eq!(lines[&6].messages, ["first problem", "and a warning"]);
    assert_eq!(lines[&7].severity, Severity::Warning);
    assert!(!lines.contains_key(&8), "the main file's diagnostics stay out");
}

/// The body colours code with the editor's highlighter: every run of a line
/// has the colour the editor gives its token, and the old private
/// highlighter is gone (one highlighter in the app).
#[test]
fn code_is_coloured_by_the_editors_highlighter() {
    let ctx = themed(ThemeChoice::Light);
    let names = highlight::collect_names(LIB);
    for p in [&LIGHT, &DARK, &PHOSPHOR] {
        let style = CodeStyle::plain(&FontId::monospace(13.0));
        for line in LIB.split('\n').chain(["msg: .asciiz \"a # b\"", ".macro print_int(%r)", "  move $a0, %r", ""]) {
            let job = line_job(line, &names, &style, p, RowLook::Plain, &[]);
            let tokens = highlight::classify_line(line, Some(&names));
            // Byte by byte: egui merges neighbouring runs of one format.
            let mut expected = vec![Color32::TRANSPARENT; line.len()];
            for t in &tokens {
                for c in &mut expected[t.range.clone()] {
                    *c = highlight::color_for(t.kind, p, p.ink);
                }
            }
            let mut got = vec![Color32::TRANSPARENT; job.text.len()];
            for s in &job.sections {
                for c in &mut got[s.byte_range.start.0..s.byte_range.end.0] {
                    *c = s.format.color;
                }
            }
            assert_eq!(got, expected, "{line:?}");
        }
    }
    let _ = ctx;
    // The include viewer has no highlighter of its own any more.
    let needle = ["fn ", "highlight_line"].concat();
    assert!(!include_str!("../mod.rs").contains(&needle));
    assert!(!include_str!("../body.rs").contains(&needle));
}

#[test]
fn find_matches_and_the_pc_line_take_their_inks() {
    let names = DocNames::default();
    let style = CodeStyle::plain(&FontId::monospace(13.0));
    let line = "loop: addi $t0, $t0, -1";
    for p in [&LIGHT, &DARK, &PHOSPHOR] {
        let job = line_job(line, &names, &style, p, RowLook::Plain, &[6..10, 12..14]);
        let hits: Vec<&str> = job
            .sections
            .iter()
            .filter(|s| s.format.background == p.hi_bg)
            .map(|s| &job.text[s.byte_range.start.0..s.byte_range.end.0])
            .collect();
        assert_eq!(hits, ["addi", "t0"], "matches split tokens at their edges");
        assert_eq!(job.text, line);
        if p.is_phosphor() {
            assert!(job.sections.iter().filter(|s| s.format.background == p.hi_bg).all(|s| s.format.color == p.hi_ink));
        }
        // The PC line: comments muted; on Phosphor every run in cur_ink.
        let job = line_job("jr $ra  # back", &names, &style, p, RowLook::Pc, &[]);
        let comment = job.sections.last().unwrap();
        match p.cur_ink {
            Some(ink) => assert!(job.sections.iter().all(|s| s.format.color == ink)),
            None => assert_eq!(comment.format.color, p.muted),
        }
    }
}

/// Board WinInclude: the PC line on `cur_bg` with the 4 px `cur_bar` and
/// "next →"; a filled `bp` dot, a `bp_off` ring for a disabled breakpoint;
/// numbers `faint`, in the error / warning colour on lines with diagnostics.
#[test]
fn rows_show_breakpoints_the_pc_line_and_diagnostics() {
    let (machine, book) = included_machine();
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let ctx = themed(theme);
        let p = palette_ctx(&ctx);
        let mut scroll = IncludeScroll::default();
        let (out, events) = frame(&ctx, vec![], &machine, &book, LIB, Some(5), None, &[], None, &mut scroll);
        assert!(events.is_empty());
        let all = shapes(&out);
        let cur_rows =
            all.iter().filter(|s| matches!(s, Shape::Rect(r) if r.fill == p.cur_bg && r.rect.width() > 600.0)).count();
        assert_eq!(cur_rows, 1, "{theme:?}: one PC row across the body");
        assert!(
            all.iter()
                .any(|s| matches!(s, Shape::Rect(r) if r.fill == p.cur_bar && (r.rect.width() - 4.0).abs() < 0.5))
        );
        assert_eq!(texts(&all, "next ").len() + texts(&all, "next  ").len(), 1, "{theme:?}: the next → hint");
        let dots: Vec<&epaint::CircleShape> = all
            .iter()
            .filter_map(|s| match s {
                Shape::Circle(c) => Some(c),
                _ => None,
            })
            .collect();
        assert_eq!(dots.iter().filter(|c| c.fill == p.bp).count(), 1, "{theme:?}: the enabled breakpoint");
        assert_eq!(dots.iter().filter(|c| c.stroke.color == p.bp_off).count(), 1, "{theme:?}: the disabled one");
        let number = |n: &str| text_color(texts(&all, n)[0]);
        assert_eq!(number("6"), p.error, "{theme:?}");
        assert_eq!(number("7"), p.warn, "{theme:?}");
        assert_eq!(number("8"), p.faint, "{theme:?}");
        assert_eq!(number("5"), p.cur_ink.unwrap_or(p.muted), "{theme:?}: tinted row");
        audit::assert_readable(&ctx, &out);
    }
}

/// Hovering a code line shows the ghost dot (`panel` in a `border` ring), a
/// `canvas` row and the hint; every theme stays readable.
#[test]
fn hovering_a_row_shows_the_ghost_and_the_hint() {
    let (machine, book) = included_machine();
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let ctx = themed(theme);
        let p = palette_ctx(&ctx);
        let mut scroll = IncludeScroll::default();
        let pos = Pos2::new(300.0, row_y(&ctx, 10));
        let hover = || vec![Event::PointerMoved(pos)];
        frame(&ctx, hover(), &machine, &book, LIB, None, None, &[], None, &mut scroll);
        let (out, _) = frame(&ctx, hover(), &machine, &book, LIB, None, None, &[], None, &mut scroll);
        let all = shapes(&out);
        assert!(!texts(&all, ADD_HINT).is_empty(), "{theme:?}: the hint");
        assert!(all.iter().any(|s| matches!(s, Shape::Rect(r) if r.fill == p.canvas && r.rect.width() > 600.0)));
        assert!(all.iter().any(|s| matches!(s, Shape::Circle(c) if c.fill == p.panel && c.stroke.color == p.border)));
        audit::assert_readable(&ctx, &out);
        // A comment line holds no code: no ghost, no hint.
        let pos = Pos2::new(300.0, row_y(&ctx, 1));
        frame(&ctx, vec![Event::PointerMoved(pos)], &machine, &book, LIB, None, None, &[], None, &mut scroll);
        let (out, _) =
            frame(&ctx, vec![Event::PointerMoved(pos)], &machine, &book, LIB, None, None, &[], None, &mut scroll);
        assert!(texts(&shapes(&out), ADD_HINT).is_empty(), "{theme:?}");
    }
}

fn click(pos: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    vec![Event::PointerMoved(pos), button(true), button(false)]
}

#[test]
fn the_gutter_toggles_breakpoints_and_the_code_places_the_caret() {
    let (machine, book) = included_machine();
    let ctx = themed(ThemeChoice::Light);
    let mut scroll = IncludeScroll::default();
    frame(&ctx, vec![], &machine, &book, LIB, None, None, &[], None, &mut scroll);
    // The dot and the number both belong to the gutter.
    for x in [12.0, 50.0] {
        let pos = Pos2::new(x, row_y(&ctx, 10));
        frame(&ctx, vec![Event::PointerMoved(pos)], &machine, &book, LIB, None, None, &[], None, &mut scroll);
        let (_, events) =
            frame(&ctx, click(Pos2::new(x, row_y(&ctx, 10))), &machine, &book, LIB, None, None, &[], None, &mut scroll);
        assert_eq!(events, [ViewerEvent::ToggleBreakpoint(SourceLoc::new(1, 10))], "x = {x}");
    }
    let pos = Pos2::new(300.0, row_y(&ctx, 12));
    frame(&ctx, vec![Event::PointerMoved(pos)], &machine, &book, LIB, None, None, &[], None, &mut scroll);
    let (_, events) = frame(&ctx, click(pos), &machine, &book, LIB, None, None, &[], None, &mut scroll);
    assert!(events.is_empty());
    assert_eq!(scroll.caret_line, Some(12));
    // The caret's number is set in ink.
    let (out, _) = frame(&ctx, vec![], &machine, &book, LIB, None, None, &[], None, &mut scroll);
    assert_eq!(text_color(texts(&shapes(&out), "12")[0]), LIGHT.ink);
}

#[test]
fn scroll_to_brings_a_line_into_view_and_the_offset_is_kept() {
    let (machine, book) = included_machine();
    let ctx = themed(ThemeChoice::Light);
    let long: String = (1..=400).map(|i| format!("# line {i}\n")).collect();
    let mut scroll = IncludeScroll::default();
    frame(&ctx, vec![], &machine, &book, &long, None, Some(300), &[], None, &mut scroll);
    let (out, _) = frame(&ctx, vec![], &machine, &book, &long, None, None, &[], None, &mut scroll);
    assert!(scroll.offset.y > 0.0);
    let all = shapes(&out);
    assert!(!texts(&all, "300").is_empty(), "line 300 is shown");
    assert!(texts(&all, "1").is_empty(), "line 1 is scrolled away");
    // Only the visible rows are laid out.
    assert!(all.iter().filter(|s| matches!(s, Shape::Text(_))).count() < 80);
}

#[test]
fn the_current_match_is_outlined_in_accent() {
    let (machine, book) = included_machine();
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let ctx = themed(theme);
        let p = palette_ctx(&ctx);
        let mut scroll = IncludeScroll::default();
        let hits = [(9, 6..10), (10, 0..3)];
        let (out, _) = frame(&ctx, vec![], &machine, &book, LIB, None, None, &hits, Some((9, 6..10)), &mut scroll);
        let all = shapes(&out);
        let outlined = all
            .iter()
            .filter(|s| matches!(s, Shape::Rect(r) if r.stroke.color == p.accent && r.rect.width() < 60.0))
            .count();
        assert_eq!(outlined, 1, "{theme:?}");
        audit::assert_readable(&ctx, &out);
    }
}

/// The body's own strings use only glyphs the fonts have (→ is painted).
#[test]
fn body_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        for s in [ADD_HINT, REMOVE_HINT, "next"] {
            assert!(crate::wb::text::missing_glyphs(&ctx, &family, s).is_empty(), "{s}");
        }
    }
    assert!(crate::wb::icons::glyph_icon('→').is_some(), "the arrow of next → is painted");
}
