//! Tests of the Memory layout tab (WA §5.4.3, §10): the rows and their
//! texts, byte formatting, the bitmap conflict, kernel and MMIO rows, the
//! heap and the deepest-recursion note after a run (D28), the failed state,
//! clicks, three themes, 380 px and glyphs.

use super::*;
use crate::examples::EXAMPLES;
use crate::panels::report::tests::{
    THEMES, assembled, click_text, fact, fact_failed, find, fits, frame, texts, themed,
};
use crate::panels::testing::{TestCtx, audit};
use crate::run_state::Phase;
use crate::settings::ThemeChoice;
use eframe::egui::FontFamily;
use mips_core::assembler::{AsmOptions, assemble};
use mips_core::{Machine, MachineConfig};

fn program(src: &str) -> Program {
    assemble(src, &AsmOptions::default()).unwrap_or_else(|e| panic!("assembles: {e:?}"))
}

fn example(name: &str) -> &'static str {
    EXAMPLES.iter().find(|e| e.file_name == name).expect("example").source
}

/// (address, name, use, note, style) of each row.
fn table(rows: &[LayoutRow]) -> Vec<(u32, &str, &str, &str, BoxStyle)> {
    rows.iter().map(|r| (r.addr, r.name, r.use_text.as_str(), r.note.as_str(), r.style)).collect()
}

fn row<'a>(rows: &'a [LayoutRow], name: &str) -> &'a LayoutRow {
    rows.iter().find(|r| r.name == name).unwrap_or_else(|| panic!("no {name} row"))
}

#[test]
fn rows_of_the_factorial_example() {
    let p = program(fact());
    let rows = rows(&p, &LayoutInputs::default());
    let words = p.text.len();
    let data: usize = p.data.iter().map(|c| c.bytes.len()).sum();
    let text_use = format!("{} B \u{b7} {words} instr", words * 4);
    let data_use = format!("{data} B");
    assert_eq!(
        table(&rows),
        [
            (0xffff_0000, "MMIO", "not used", "keyboard & display registers", BoxStyle::Unused),
            (0x9000_0000, ".kdata", "0 B", "kernel data", BoxStyle::Unused),
            (0x8000_0000, ".ktext", "not used", NO_HANDLER, BoxStyle::Unused),
            (0x7fff_effc, "stack \u{2193}", "at run time", "grows down from $sp", BoxStyle::Used),
            (0x1004_0000, "heap \u{2191}", "not used", "sbrk (syscall 9) grows up", BoxStyle::Unused),
            (0x1001_0000, ".data", data_use.as_str(), "your labels: s_title \u{2026} s_limit", BoxStyle::Used),
            (0x1000_8000, "$gp / .extern", "0 B", "global pointer region", BoxStyle::Unused),
            (0x0040_0000, ".text", text_use.as_str(), "your code: main, fact", BoxStyle::Used),
        ]
    );
    assert_eq!(row(&rows, "stack \u{2193}").fill, BoxFill::Hi);
    assert_eq!(row(&rows, ".text").click, Some(RowClick::Listing(ListingSegment::Text)));
    assert_eq!(row(&rows, ".data").click, Some(RowClick::Listing(ListingSegment::Data)));
    assert_eq!(row(&rows, ".ktext").click, None, "nothing to list");
    assert_eq!(row(&rows, "heap \u{2191}").click, Some(RowClick::Memory(HEAP_BASE)));
    let heights: Vec<f32> = rows.iter().map(|r| r.height).collect();
    assert_eq!(heights, [40.0, 36.0, 40.0, 52.0, 40.0, 56.0, 36.0, 56.0]);
}

#[test]
fn bytes_are_b_or_kb() {
    assert_eq!(bytes(0), "0 B");
    assert_eq!(bytes(208), "208 B");
    assert_eq!(bytes(1023), "1023 B");
    assert_eq!(bytes(32_896), "32.1 KB");
    assert_eq!(bytes(16_448), "16.1 KB");
    assert_eq!(bytes(3 << 20), "3.0 MB");
}

#[test]
fn data_with_space_and_large_data() {
    let src = ".data\ns_title: .asciiz \"hi\"\nbuffer: .space 64\n.text\nmain: li $v0, 10\nsyscall\n";
    let rows = rows(&program(src), &LayoutInputs::default());
    let data = row(&rows, ".data");
    assert_eq!(
        (data.use_text.as_str(), data.note.as_str()),
        ("3 B + .space 64", "your labels: s_title \u{2026} buffer")
    );
    let one = rows_of(".data\nonly: .word 1\n.text\nmain: li $v0, 10\nsyscall\n");
    assert_eq!(row(&one, ".data").note, "your labels: only");
    // Large: the size and the share of the space before the heap.
    let big = rows_of(".data\nscores: .word 0:8000\ntmp: .space 900\n.text\nmain: li $v0, 10\nsyscall\n");
    let data = row(&big, ".data");
    assert_eq!(data.use_text, "32.1 KB");
    assert_eq!(data.note, "32,900 B \u{2014} 17% of the space before the heap");
    // No data at all.
    let none = rows_of(".text\nmain: li $v0, 10\nsyscall\n");
    assert_eq!((row(&none, ".data").style, row(&none, ".data").click), (BoxStyle::Unused, None));
}

fn rows_of(src: &str) -> Vec<LayoutRow> {
    rows(&program(src), &LayoutInputs::default())
}

#[test]
fn the_bitmap_conflict_needs_data_under_a_display_the_code_draws_on() {
    let draws =
        ".data\nscores: .word 1, 2, 3\n.text\nmain: li $t0, 0x10010000\nsw $zero, 0($t0)\nli $v0, 10\nsyscall\n";
    let rows = rows_of(draws);
    let mmio = row(&rows, "MMIO");
    assert_eq!(mmio.style, BoxStyle::Conflict);
    assert_eq!(mmio.use_text, "conflict");
    assert_eq!(mmio.note, "bitmap display base 0x10010000 overlaps your .data!");
    assert_eq!(mmio.height, 48.0);
    // Written as lui of the upper half.
    let lui = ".data\nscores: .word 1\n.text\nmain: lui $t0, 0x1001\nsw $zero, 0($t0)\n";
    assert!(bitmap_conflict(&program(lui), &BitmapSettings::default()));
    // Data under the display that the code never addresses by number: no conflict.
    assert_eq!(row(&rows_of(fact()), "MMIO").style, BoxStyle::Unused);
    // The display over .space only (bitmap_demo): no conflict.
    let space = ".data\nframe: .space 4096\nmsg: .asciiz \"x\"\n.text\nmain: li $t0, 0x10010000\nsw $zero, 0($t0)\n";
    assert!(!bitmap_conflict(&program(space), &BitmapSettings::default()));
    assert!(!bitmap_conflict(&program(example("bitmap_demo.asm")), &BitmapSettings::default()));
    // The display moved to the heap.
    let heap = BitmapSettings { base_address: HEAP_BASE, ..BitmapSettings::default() };
    let p = program(draws);
    assert!(!bitmap_conflict(&p, &heap));
    // No bundled example trips it with the default display.
    for e in EXAMPLES {
        if let Ok(p) = assemble(e.source, &AsmOptions::default()) {
            assert!(!bitmap_conflict(&p, &BitmapSettings::default()), "{}", e.file_name);
        }
    }
}

#[test]
fn kernel_and_mmio_rows() {
    let kernel = rows_of(example("exception_handler.asm"));
    let ktext = row(&kernel, ".ktext");
    assert_eq!((ktext.style, ktext.note.as_str()), (BoxStyle::Used, "exception handler code"));
    assert!(ktext.use_text.ends_with(" B"), "{}", ktext.use_text);
    assert_eq!(ktext.click, Some(RowClick::Listing(ListingSegment::KText)));
    let kdata = row(&kernel, ".kdata");
    assert_eq!((kdata.style, kdata.note.as_str(), kdata.fill), (BoxStyle::Used, "handler save area", BoxFill::Raised));
    let keys = rows_of(example("keyboard_echo.asm"));
    let mmio = row(&keys, "MMIO");
    assert_eq!((mmio.style, mmio.use_text.as_str()), (BoxStyle::Used, "used"));
    // A handler in an included file names it.
    let mut p = program(example("exception_handler.asm"));
    p.files.push(mips_core::program::SourceFile { name: "handlers.asm".into(), path: None });
    for e in p.text.iter_mut().filter(|e| Segment::of(e.addr) == Segment::KText) {
        e.loc.file = 1;
    }
    assert_eq!(row(&rows(&p, &LayoutInputs::default()), ".ktext").note, "your custom handler (handlers.asm)");
}

#[test]
fn the_heap_row_before_and_after_a_run() {
    let p = program(example("heap.asm"));
    let before = rows(&p, &LayoutInputs::default());
    let heap = row(&before, "heap \u{2191}");
    assert_eq!((heap.use_text.as_str(), heap.note.as_str()), ("run time", "sbrk requests are made at run time"));
    let after = LayoutInputs { has_run: true, heap_ptr: HEAP_BASE + 48, ..LayoutInputs::default() };
    let ran = rows(&p, &after);
    let heap = row(&ran, "heap \u{2191}");
    assert_eq!((heap.style, heap.use_text.as_str()), (BoxStyle::Used, "48 B"));
    assert_eq!(heap.note, "sbrk (syscall 9) grows up");
}

/// D28: `deepest recursion seen: {n} frames ({label})` once the program has
/// recursed at least two deep; nothing before a run.
#[test]
fn the_deepest_recursion_note_after_a_run() {
    let p = Arc::new(program(fact()));
    let before = rows(&p, &LayoutInputs::default());
    assert_eq!(row(&before, "stack \u{2193}").note, "grows down from $sp");
    let mut machine = Machine::new(MachineConfig::default());
    machine.load(Arc::clone(&p));
    machine.run(1_000_000);
    assert!(machine.is_halted(), "fact runs to the end");
    let deepest = machine.deepest_call().expect("fact called");
    assert!(deepest.depth >= 2);
    let inputs = LayoutInputs { has_run: true, deepest: Some(deepest), ..LayoutInputs::default() };
    let note = row(&rows(&p, &inputs), "stack \u{2193}").note.clone();
    assert_eq!(note, format!("deepest recursion seen: {} frames (fact)", deepest.depth));
    // One frame is not recursion; an entry without a label shows its address.
    let shallow = LayoutInputs { deepest: Some(DeepestCall { depth: 1, entry: 0x0040_0040 }), ..inputs };
    assert_eq!(row(&rows(&p, &shallow), "stack \u{2193}").note, "grows down from $sp");
    let unnamed = LayoutInputs { deepest: Some(DeepestCall { depth: 3, entry: 0x0040_0044 }), ..inputs };
    assert_eq!(row(&rows(&p, &unnamed), "stack \u{2193}").note, "deepest recursion seen: 3 frames (0x00400044)");

    // Through the panel: absent before the run, there after it.
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx::new();
    assembled(&mut tcx, fact(), "fact.asm");
    let mut panel = LayoutMapPanel::new();
    let out = frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
    assert!(!texts(&out).iter().any(|(t, ..)| t.contains("deepest recursion")));
    tcx.machine.run(1_000_000);
    let out = frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
    find(&texts(&out), "deepest recursion seen: ");
    find(&texts(&out), " frames (fact)");
}

#[test]
fn failed_and_empty_states() {
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx::new();
    let mut panel = LayoutMapPanel::new();
    let out = frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
    find(&texts(&out), NO_BUILD);
    assembled(&mut tcx, &fact_failed(), "fact.asm");
    let out = frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
    let t = texts(&out);
    find(&t, FAILED[0]);
    find(&t, FAILED[1]);
    assert!(!t.iter().any(|(s, ..)| s.contains(INTRO)), "no map after a failed assembly");
}

#[test]
fn clicks_show_the_listing_or_memory() {
    let ctx = themed(ThemeChoice::Light);
    let size = (500.0, 778.0);
    let mut tcx = TestCtx::new();
    assembled(&mut tcx, fact(), "fact.asm");
    let mut panel = LayoutMapPanel::new();
    click_text(&ctx, &mut tcx, size, "your code: main, fact", |ui, cx| panel.ui(ui, cx));
    assert_eq!(tcx.actions, [Action::Focus(Tab::TextSegment)]);
    assert_eq!(tcx.nav.listing_segment, Some(ListingSegment::Text));
    tcx.actions.clear();
    click_text(&ctx, &mut tcx, size, "your labels:", |ui, cx| panel.ui(ui, cx));
    assert_eq!(
        (tcx.actions.as_slice(), tcx.nav.listing_segment),
        (&[Action::Focus(Tab::TextSegment)][..], Some(ListingSegment::Data))
    );
    // The stack shows in Memory once loaded, not while idle.
    tcx.actions.clear();
    click_text(&ctx, &mut tcx, size, "grows down from $sp", |ui, cx| panel.ui(ui, cx));
    assert_eq!(tcx.actions, [Action::ShowInMemory(Segment::Stack.view_base())]);
    tcx.actions.clear();
    tcx.run_view.situation.phase = Phase::Idle;
    click_text(&ctx, &mut tcx, size, "grows down from $sp", |ui, cx| panel.ui(ui, cx));
    assert!(tcx.actions.is_empty(), "{:?}", tcx.actions);
    // Unused rows without a target do nothing.
    click_text(&ctx, &mut tcx, size, "kernel data", |ui, cx| panel.ui(ui, cx));
    assert!(tcx.actions.is_empty());
}

#[test]
fn renders_readably_in_three_themes_and_fits_380() {
    let conflict =
        ".data\nscores: .word 1, 2, 3\n.text\nmain: li $t0, 0x10010000\nsw $zero, 0($t0)\nli $v0, 10\nsyscall\n";
    for theme in THEMES {
        let ctx = themed(theme);
        for (name, src) in [
            ("fact", fact().to_string()),
            ("conflict", conflict.to_string()),
            ("kernel", example("exception_handler.asm").to_string()),
            ("failed", fact_failed()),
        ] {
            for width in [500.0, 380.0] {
                let mut tcx = TestCtx::new();
                assembled(&mut tcx, &src, "fact.asm");
                if name == "fact" {
                    tcx.machine.run(1_000_000);
                    tcx.doc.revision = 2; // stale: the strip on top
                }
                let mut panel = LayoutMapPanel::new();
                frame(&ctx, &mut tcx, (width, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
                let out = frame(&ctx, &mut tcx, (width, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
                audit::assert_readable(&ctx, &out);
                fits(&out, width, name);
                if name != "failed" {
                    let t = texts(&out);
                    find(&t, INTRO);
                    find(&t, "MARS layout");
                    find(&t, "7fffeffc");
                }
            }
        }
    }
}

/// The literal non-ASCII characters of the tab's strings are in the fonts, or painted.
#[test]
fn layout_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let strings = [
        INTRO,
        FOOTER,
        NO_HANDLER,
        "stack \u{2193} heap \u{2191} your labels: s_title \u{2026} buffer",
        "32,896 B \u{2014} 17% of the space before the heap",
    ]
    .concat();
    let missing = crate::wb::text::missing_glyphs(&ctx, &FontFamily::Proportional, &strings);
    let painted: Vec<char> = missing.iter().copied().filter(|&c| crate::wb::icons::glyph_icon(c).is_some()).collect();
    assert_eq!(missing, painted, "glyphs neither in the font nor painted");
    let mono = crate::wb::text::missing_glyphs(&ctx, &FontFamily::Monospace, "152 B \u{b7} 38 instr");
    assert!(mono.is_empty(), "mono glyphs: {mono:?}");
}
