//! Tests of the Listing (WA §10): rows and columns, segments, expansions,
//! banners, footer, selection, menus, the failure view, three themes.

use super::test_support::{Harness, loaded_machine, sample_program};
use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::audit::{self, AuditOptions};
use crate::panels::testing::{TestCtx, install};
use crate::settings::{Settings, ThemeChoice};
use eframe::egui::{FontFamily, Pos2};
use mips_core::MachineConfig;
use mips_core::assembler::{AsmOptions, assemble_report};
use mips_core::layout::{DATA_BASE, EXCEPTION_HANDLER, TEXT_BASE};
use std::time::{Duration, SystemTime};

fn draw(panel: &mut TextSegmentPanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
    move |ui, cx| panel.ui(ui, cx)
}

/// The panel as the Run stage's Code view shows it (the PC from step 0 on).
fn draw_run(panel: &mut TextSegmentPanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
    move |ui, cx| {
        cx.stage = Stage::Run;
        panel.ui(ui, cx)
    }
}

/// A build of `src` as the shell makes one, with the document and machine set
/// up as after F3 (the program loaded when it assembled).
fn assembled(h: &mut TestCtx, src: &str, name: &str) -> Arc<BuildReport> {
    let opts = AsmOptions { file_name: name.into(), ..AsmOptions::default() };
    let report = assemble_report(src, &opts);
    let program = report.program.clone().map(Arc::new);
    let build =
        BuildReport::build(&report, program.clone(), Duration::from_millis(3), 1, name, SystemTime::now(), None)
            .with_source(src);
    let build = Arc::new(build);
    h.doc.text = src.to_string();
    h.doc.revision = 1;
    h.doc.last_build = Some(Arc::clone(&build));
    if let Some(program) = program {
        h.machine = loaded_machine((*program).clone());
        h.machine.breakpoints.clear();
        h.doc.assembled_revision = Some(1);
        h.doc.assembled_text = Some(src.into());
    }
    build
}

#[test]
fn renders_without_a_program() {
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(3, draw(&mut panel));
    assert!(text.contains("Assemble the program (F3)"), "{text}");
    assert!(text.contains("LISTING") && text.contains(".ktext"), "the strip is there: {text}");
    assert!(!text.contains("Follow PC"), "nothing runs: {text}");
    assert!(h.actions.is_empty());
    assert!(panel.cache.is_none());
    assert_eq!(h.nav.listing_selection, None);
}

/// WA §5.3.3: the Label column is merged into SOURCE (bold label prefix);
/// addresses and words are 8 hex digits; continuation words name their part.
#[test]
fn shows_all_columns() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(3, draw(&mut panel));
    for expected in [
        "ADDRESS",
        "CODE",
        "BASIC",
        "LINE",
        "SOURCE",
        "main: li $t0, 5",
        "loop: addi $t0, $t0, -1",
        "00400014",
        "2108ffff",
        "addi $t0, $t0, -1",
        "bne $t0, $zero, loop",
        "jal func",
        "lui $at, 0x1001",
        "la $a0, msg",
        "↳ (la, part 2)",
        ".word 0xffffffff",
        STRIP_HINT,
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    assert!(!text.contains("Label\n") && !text.contains("Bkpt"), "no Label or Bkpt column:\n{text}");
    assert!(!text.contains("eret"), ".ktext is its own segment");
    assert!(!text.contains("0010 0001 0000 1000"), "binary column is off by default");
    panel.show_binary = true;
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains("BINARY"), "{text}");
    assert!(text.contains("0010 0001 0000 1000 1111 1111 1111 1111"), "{text}");
    // Each word's line, right-aligned, once per statement.
    assert_eq!(text.matches("\n6\n").count(), 1, "line 6 shows on the first word of la only:\n{text}");
}

#[test]
fn renders_an_empty_program() {
    let mut h = Harness::new(loaded_machine(Program::default()));
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(2, draw(&mut panel));
    let models = &panel.cache.as_ref().unwrap().2;
    assert!(models.user.rows.is_empty() && models.kernel.rows.is_empty() && models.data.rows.is_empty());
    assert!(text.contains("0 words"), "{text}");
    assert!(text.contains("The program has no instructions yet."), "{text}");
    h.nav.listing_segment = Some(ListingSegment::Data);
    let text = h.frames(1, draw(&mut panel));
    assert!(text.contains("This program declares no data."), "{text}");
}

#[test]
fn renders_every_row_with_the_pc_anywhere() {
    let program = sample_program();
    let addrs: Vec<u32> = program.text.iter().map(|e| e.addr).collect();
    let mut h = Harness::new(loaded_machine(program));
    let mut panel = TextSegmentPanel::new();
    for (k, addr) in addrs.iter().enumerate() {
        h.machine.cpu.set_pc(*addr);
        panel.show_binary = k % 2 == 0;
        h.settings.reg_names = k % 3 != 0;
        h.settings.listing_show_expansions = k % 4 != 0;
        h.frames(2, draw_run(&mut panel));
        assert_eq!(panel.last_pc, Some(*addr));
        assert_eq!(panel.segment, segment_of(Section::of(*addr)), "Follow PC shows the PC's segment");
    }
    // A PC outside the program (e.g. after dropping off the end) is harmless.
    h.machine.cpu.set_pc(TEXT_BASE + 0x1000);
    h.frames(2, draw_run(&mut panel));
    assert!(h.actions.is_empty());
}

/// Before the program runs, the Assemble stage shows a static build: no PC
/// row and no Follow PC / Go to PC / go-to box (board WbAssemble).
#[test]
fn the_pc_and_its_controls_show_once_the_program_runs() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(!text.contains("Follow PC") && !text.contains("Go to PC") && !text.contains("address or label"));
    assert_eq!(panel.last_pc, None);
    h.machine.stats.instructions = 3;
    h.machine.cpu.set_pc(TEXT_BASE + 12);
    let text = h.frames(2, draw(&mut panel));
    for expected in ["Follow PC", "Go to PC", "address or label"] {
        assert!(text.contains(expected), "missing {expected:?}:\n{text}");
    }
    assert_eq!(panel.last_pc, Some(TEXT_BASE + 12));
    // The Run stage's view shows the PC from step 0.
    h.machine.stats.instructions = 0;
    let text = h.frames(2, draw_run(&mut panel));
    assert!(text.contains("Follow PC"), "{text}");
}

#[test]
fn mouse_clicks_select_toggle_and_open_source() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    h.frames(3, draw(&mut panel));

    // A click on a row selects it and tells the Inspector and the Encoding tab.
    h.click_text("00400014", false, draw(&mut panel));
    assert_eq!(panel.selected, Some(TEXT_BASE + 20));
    assert_eq!(h.nav.inspect_addr, Some(TEXT_BASE + 20));
    assert_eq!(h.nav.listing_selection, Some(ListingSelection { addr: TEXT_BASE + 20, kind: ListingKind::Code }));
    assert!(h.actions.is_empty(), "{:?}", h.actions);
    // Written every frame, never consumed; a .ktext view has no .text selection.
    h.frames(2, draw(&mut panel));
    assert_eq!(h.nav.listing_selection.map(|s| s.addr), Some(TEXT_BASE + 20));
    h.nav.listing_segment = Some(ListingSegment::KText);
    h.frames(1, draw(&mut panel));
    assert_eq!((h.nav.listing_selection, panel.selected()), (None, None));
    h.nav.listing_segment = Some(ListingSegment::Text);
    h.frames(1, draw(&mut panel));

    // A double-click opens the source line.
    h.click_text("00400018", true, draw(&mut panel));
    assert!(h.actions.contains(&Action::GotoSource(SourceLoc::new(0, 10))), "{:?}", h.actions);
    assert_eq!(panel.selected, Some(TEXT_BASE + 24));
    h.actions.clear();

    // A click in the gutter toggles a breakpoint without selecting.
    let row = h.text_rect("00400004").unwrap();
    h.click_at(pos2(row.left() - 12.0, row.center().y), false, draw(&mut panel));
    assert_eq!(h.actions, vec![Action::ToggleBreakpoint(TEXT_BASE + 4)]);
    assert_eq!(panel.selected, Some(TEXT_BASE + 24));
    h.actions.clear();

    // Arrow keys move the selection while the pointer is over the table.
    let over_table = h.text_rect("00400000").unwrap().center();
    h.press_key(egui::Key::ArrowDown, over_table, draw(&mut panel));
    assert_eq!(panel.selected, Some(TEXT_BASE + 28));
    assert_eq!(h.nav.inspect_addr, Some(TEXT_BASE + 28));
    h.press_key(egui::Key::ArrowUp, over_table, draw(&mut panel));
    h.press_key(egui::Key::ArrowUp, over_table, draw(&mut panel));
    assert_eq!(panel.selected, Some(TEXT_BASE + 20));
    // Not while typing in the go-to box (shown while the program runs).
    h.frames(1, draw_run(&mut panel));
    h.click_text("address or label", false, draw_run(&mut panel));
    h.press_key(egui::Key::ArrowUp, over_table, draw_run(&mut panel));
    assert_eq!(panel.selected, Some(TEXT_BASE + 20));
}

#[test]
fn navigation_reveals_without_selecting() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    h.nav.text_addr = Some(TEXT_BASE + 20);
    h.frames(2, draw_run(&mut panel));
    // Programmatic navigation scrolls to the row and tints it, but does
    // not select it: that would pin the Inspector.
    assert_eq!(panel.selected, None);
    assert_eq!(h.nav.inspect_addr, None);
    assert_eq!(panel.flash.map(|(a, _)| a), Some(TEXT_BASE + 20));
    assert!(h.nav.text_addr.is_none());
    assert!(panel.note.is_none());

    // Between two words: the next word is shown, with an explanation.
    h.nav.text_addr = Some(TEXT_BASE + 22);
    h.frames(1, draw_run(&mut panel));
    assert_eq!(panel.flash.map(|(a, _)| a), Some(TEXT_BASE + 24));
    assert!(panel.note.as_ref().is_some_and(|n| !n.error));

    // Outside the code and the data: an error and nothing else changes.
    h.nav.text_addr = Some(DATA_BASE + 0x100);
    h.frames(1, draw_run(&mut panel));
    assert!(panel.note.as_ref().is_some_and(|n| n.error));
    assert_eq!(panel.selected, None);

    // The PC row (assemble, reset, pause) is highlighted anyway: no tint.
    h.nav.text_addr = Some(TEXT_BASE);
    h.frames(1, draw_run(&mut panel));
    assert_eq!(panel.flash, None);
    assert_eq!(panel.selected, None);

    // A data address shows the .data view.
    h.nav.text_addr = Some(DATA_BASE + 2);
    h.frames(1, draw_run(&mut panel));
    assert_eq!(panel.segment, ListingSegment::Data);
    assert_eq!(panel.flash.map(|(a, _)| a), Some(DATA_BASE));

    // A kernel address shows .ktext.
    h.nav.text_addr = Some(EXCEPTION_HANDLER + 4);
    h.frames(1, draw_run(&mut panel));
    assert_eq!(panel.segment, ListingSegment::KText);

    // The tint fades out.
    h.nav.text_addr = Some(TEXT_BASE + 8);
    h.frames(1, draw_run(&mut panel));
    assert!(panel.flash.is_some());
    h.frames((FLASH_SECONDS * 60.0) as usize + 5, draw_run(&mut panel));
    assert_eq!(panel.flash, None);
    assert!(h.actions.is_empty());
}

#[test]
fn the_goto_box_selects_and_inspects() {
    let program = sample_program();
    let mut h = Harness::new(loaded_machine(program.clone()));
    let mut panel = TextSegmentPanel::new();
    h.frames(1, draw(&mut panel));
    let models = Models::build(&program, true);
    h.frames(1, |_, cx| panel.go_to(TEXT_BASE + 20, GoTo::Select, Some(TEXT_BASE), 0.0, &program, &models, cx));
    assert_eq!(panel.selected, Some(TEXT_BASE + 20));
    assert_eq!(h.nav.inspect_addr, Some(TEXT_BASE + 20));
    assert_eq!(panel.flash, None);
    // A continuation word hidden with its statement selects the statement's row.
    let folded = Models::build(&program, false);
    h.frames(1, |_, cx| panel.go_to(TEXT_BASE + 8, GoTo::Select, None, 0.0, &program, &folded, cx));
    assert_eq!(panel.selected, Some(TEXT_BASE + 4));
}

/// After Assemble the shell points the Text Segment at the PC, and after
/// each pause at the new PC: the Inspector must keep following the PC.
#[test]
fn assembling_and_stepping_keep_the_inspector_following_the_pc() {
    use crate::panels::inspector::InspectorPanel;
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut text = TextSegmentPanel::new();
    let mut inspector = InspectorPanel::new();
    let mut both = |ui: &mut Ui, cx: &mut PanelCtx| {
        ui.columns(2, |cols| {
            text.ui(&mut cols[0], cx);
            inspector.ui(&mut cols[1], cx);
        });
    };
    h.nav.text_addr = Some(h.machine.cpu.pc);
    let shown = h.frames(3, &mut both);
    let pc = h.machine.cpu.pc;
    assert!(shown.contains(&format!("0x{pc:08x} · ")) && !shown.contains(" · pinned"), "{shown}");
    for k in 1..=4 {
        let pc = TEXT_BASE + 4 * k;
        h.machine.cpu.set_pc(pc);
        h.nav.text_addr = Some(pc);
        let shown = h.frames(2, &mut both);
        assert!(shown.contains(&format!("0x{pc:08x} · ")) && !shown.contains(" · pinned"), "PC {pc:#x}: {shown}");
    }
    assert!(h.nav.inspect_addr.is_none());
    assert!(inspector.follows_pc(), "programmatic navigation must not pin the Inspector");
    assert_eq!(text.selected, None, "nothing is selected until the user clicks");

    // A click still pins it.
    let mut both = |ui: &mut Ui, cx: &mut PanelCtx| {
        ui.columns(2, |cols| {
            text.ui(&mut cols[0], cx);
            inspector.ui(&mut cols[1], cx);
        });
    };
    h.click_text("00400018", false, &mut both);
    assert_eq!(text.selected, Some(TEXT_BASE + 24));
    assert!(!inspector.follows_pc());
}

#[test]
fn row_events_become_actions() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    let loc = SourceLoc::new(0, 9);
    let mut pending = vec![
        RowEvent::ToggleBreakpoint(TEXT_BASE),
        RowEvent::RunTo(TEXT_BASE + 8),
        RowEvent::GotoSource(loc),
        RowEvent::ShowInMemory(TEXT_BASE),
        RowEvent::Reference(Op::Addi),
        RowEvent::ShowInPipeline(TEXT_BASE + 4),
        RowEvent::Inspect(TEXT_BASE + 4),
        RowEvent::Copy("0x00400000".into()),
        RowEvent::SelectData(DATA_BASE),
        RowEvent::Select(TEXT_BASE + 12),
    ];
    h.frames(1, |ui, cx| {
        for event in pending.drain(..) {
            panel.apply(event, ui, cx);
        }
    });
    assert_eq!(
        h.actions,
        vec![
            Action::ToggleBreakpoint(TEXT_BASE),
            Action::RunTo(TEXT_BASE + 8),
            Action::GotoSource(loc),
            Action::ShowInMemory(TEXT_BASE),
            Action::ShowReference(RefTarget::Instruction(Op::Addi)),
            Action::ShowInPipeline(TEXT_BASE + 4),
            Action::Focus(Tab::Inspector),
        ]
    );
    assert_eq!(panel.selected, Some(TEXT_BASE + 12));
    assert_eq!(panel.data_selected, Some(DATA_BASE));
    assert_eq!(h.nav.inspect_addr, Some(TEXT_BASE + 12));
}

#[test]
fn a_new_program_rebuilds_the_rows() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    panel.selected = Some(TEXT_BASE + 40);
    h.frames(1, draw(&mut panel));
    let first = panel.cache.as_ref().map(|(_, _, m)| Arc::clone(m)).unwrap();
    h.frames(1, draw(&mut panel));
    assert!(Arc::ptr_eq(&first, &panel.cache.as_ref().unwrap().2), "models are cached between frames");

    let mut smaller = sample_program();
    smaller.text.truncate(3);
    h.machine.program = Some(Arc::new(smaller));
    h.frames(1, draw(&mut panel));
    let rebuilt = &panel.cache.as_ref().unwrap().2;
    assert!(!Arc::ptr_eq(&first, rebuilt));
    assert_eq!(rebuilt.user.rows.len(), 3);
    assert!(rebuilt.kernel.rows.is_empty());
    // The selected word no longer exists.
    assert_eq!(panel.selected, None);
    // Turning expansions off rebuilds the rows of the same program.
    h.settings.listing_show_expansions = false;
    h.frames(1, draw(&mut panel));
    assert_eq!(panel.cache.as_ref().unwrap().2.user.rows.len(), 2);
}

/// WA §5.3.1: the segment control shows .text, .data and .ktext; .ktext is
/// off without kernel code; nav.listing_segment switches the view.
#[test]
fn segment_switching() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    h.frames(2, draw(&mut panel));
    h.click_text(".ktext", false, draw(&mut panel));
    assert_eq!(panel.segment, ListingSegment::KText);
    let text = h.frames(1, draw(&mut panel));
    assert!(text.contains("mfc0 $k0, $13") && text.contains("eret") && text.contains("handler: mfc0"), "{text}");
    assert!(!text.contains("jal func"), "{text}");
    assert!(text.contains("12 words + 2 kernel words"), "{text}");

    h.click_text(".data", false, draw(&mut panel));
    assert_eq!(panel.segment, ListingSegment::Data);
    let text = h.frames(1, draw(&mut panel));
    for expected in
        ["10010000", ".ascii \"Hi!\\n\"", ".asciiz \"\"", ".data 0x10010000–0x10010005", "5 bytes in 1 declaration"]
    {
        assert!(text.contains(expected), "missing {expected:?}:\n{text}");
    }
    // A data row click selects a data word.
    h.click_text("10010004", false, draw(&mut panel));
    assert_eq!(h.nav.listing_selection, Some(ListingSelection { addr: DATA_BASE + 4, kind: ListingKind::Data }));
    assert_eq!(panel.selected(), None, "F9 has no code row in the .data view");
    let text = h.frames(1, draw(&mut panel));
    // (→ is painted, so the text has a space there.)
    assert!(text.contains("selected: 0x10010004   Encoding tab"), "{text}");

    // Another panel asks for a segment (consumed).
    h.nav.listing_segment = Some(ListingSegment::Text);
    h.frames(1, draw(&mut panel));
    assert_eq!((panel.segment, h.nav.listing_segment), (ListingSegment::Text, None));

    // Without kernel code .ktext cannot be chosen.
    let mut user_only = sample_program();
    user_only.text.retain(|e| e.addr < mips_core::layout::KTEXT_BASE);
    let mut h = Harness::new(loaded_machine(user_only));
    let mut panel = TextSegmentPanel::new();
    h.frames(2, draw(&mut panel));
    h.click_text(".ktext", false, draw(&mut panel));
    assert_eq!(panel.segment, ListingSegment::Text);
    h.nav.listing_segment = Some(ListingSegment::KText);
    h.frames(1, draw(&mut panel));
    assert_eq!(panel.segment, ListingSegment::Text, "no kernel words: back to .text");
}

#[test]
fn follow_pc_follows_into_ktext_and_back() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    h.frames(1, draw_run(&mut panel));
    h.machine.cpu.set_pc(EXCEPTION_HANDLER);
    h.frames(1, draw_run(&mut panel));
    assert_eq!(panel.segment, ListingSegment::KText);
    h.machine.cpu.set_pc(TEXT_BASE + 4);
    h.frames(1, draw_run(&mut panel));
    assert_eq!(panel.segment, ListingSegment::Text);
    // Off: the view stays.
    panel.follow_pc = false;
    h.machine.cpu.set_pc(EXCEPTION_HANDLER);
    h.frames(1, draw_run(&mut panel));
    assert_eq!(panel.segment, ListingSegment::Text);
}

/// WA §5.3.1: Show pseudo expansions off hides the continuation words; the
/// first word's CODE shows +N.
#[test]
fn expansion_toggle() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains("↳ (la, part 2)") && text.contains("34240000"), "{text}");
    assert!(!text.contains("+1"));
    h.click_text("Show pseudo expansions", false, draw(&mut panel));
    assert!(!h.settings.listing_show_expansions);
    let text = h.frames(1, draw(&mut panel));
    assert!(!text.contains("↳ (la, part 2)") && !text.contains("34240000"), "{text}");
    assert!(text.contains("+1"), "{text}");
    // The PC on a hidden word shows on its statement's row.
    h.machine.cpu.set_pc(TEXT_BASE + 8);
    h.frames(2, draw_run(&mut panel));
    h.click_text("Show pseudo expansions", false, draw(&mut panel));
    assert!(h.settings.listing_show_expansions);
}

#[test]
fn the_hex_menu_adds_the_binary_column() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    h.frames(2, draw(&mut panel));
    h.click_text("Hex", false, draw(&mut panel));
    let text = h.frames(1, draw(&mut panel));
    assert!(text.contains("Hex + binary"), "the menu is open: {text}");
    h.click_text("Hex + binary", false, draw(&mut panel));
    assert!(panel.show_binary);
    let text = h.frames(1, draw(&mut panel));
    assert!(text.contains("BINARY"), "{text}");
}

/// WA §5.3.2: out of date — the banner names the edited lines, the table is
/// drawn at 0.45 opacity, Re-assemble F3 assembles.
#[test]
fn stale_banner_and_opacity() {
    let src = "main:   li $t0, 1\n        li $v0, 10\n        syscall\n";
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    assembled(&mut h, src, "fact.asm");
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(!text.contains(STALE_TITLE), "{text}");
    assert_eq!(panel.opacity, 1.0);

    h.doc.text = "main:   li $t0, 2\n        li $v0, 10\n        syscall\n".into();
    h.doc.mark_edited();
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains(STALE_TITLE), "{text}");
    assert!(
        text.contains("You edited fact.asm after assembling (line 1). Addresses below may no longer match your code."),
        "{text}"
    );
    assert_eq!(panel.opacity, STALE_OPACITY);
    assert!(text.contains("out of date") && text.contains("words · from "), "the footer: {text}");
    h.click_text("Re-assemble F3", false, draw(&mut panel));
    assert_eq!(h.actions, vec![Action::Assemble]);
    // Interaction stays on while dimmed.
    h.click_text("00400004", false, draw(&mut panel));
    assert_eq!(panel.selected, Some(TEXT_BASE + 4));
}

#[test]
fn stale_text_patterns() {
    assert_eq!(edited_lines(&[]), "");
    assert_eq!(edited_lines(&[18]), " (line 18)");
    assert_eq!(edited_lines(&[18, 42]), " (lines 18 and 42)");
    assert_eq!(edited_lines(&[18, 42, 50, 60, 70]), " (lines 18, 42 and 3 more)");
    assert_eq!(flex_shrink(100.0, 300.0, 500.0), (100.0, 300.0));
    let (a, b) = flex_shrink(175.0, 760.0, 715.0);
    assert!((a - 133.8).abs() < 0.5 && (b - 581.2).abs() < 0.5, "{a} {b}");
}

/// WA §5.3.2, §5.5: assembled with warnings — the strip, ▲ in the gutter, the
/// first warning's row selected, the footer's warning lines.
#[test]
fn warnings_strip() {
    let src = "        .text\nmain:   li $t0, 1\n        li $v0, 10\n        syscall 10\n";
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    let build = assembled(&mut h, src, "fact.asm");
    assert_eq!(build.warning_count(), 1, "{:?}", build.diagnostics);
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains("Assembled with 1 warning."), "{text}");
    assert!(text.contains("They don’t block Run — but check line 4 first."), "{text}");
    let row = h.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(0, 4)).unwrap();
    assert_eq!(panel.selected, Some(row), "the first warning's row is selected");
    assert!(panel.cache.as_ref().unwrap().2.warn_addrs.contains(&row));
    // (▲ and → are painted, so the text has spaces there.)
    assert!(text.contains("  1 warning · line 4"), "{text}");
    assert!(text.contains(&format!("selected: {}   line 4", hex32(row))), "{text}");
    h.click_text("Review in Report", false, draw(&mut panel));
    assert_eq!(h.actions, vec![Action::Focus(Tab::Report)]);
    h.actions.clear();
    h.click_text("Run anyway F5", false, draw(&mut panel));
    assert_eq!(h.actions, vec![Action::Run]);
}

/// WA §5.3.2: the strip names the first warning whose line produced code (a
/// warning on a directive line comes first here), and that row is selected.
#[test]
fn the_first_warning_with_code_is_named() {
    let src = "        .text\nmain:   .ent main\n        li $t0, 1\n        li $v0, 10\n        syscall 10\n";
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    let build = assembled(&mut h, src, "fact.asm");
    assert_eq!(build.warning_count(), 2, "{:?}", build.diagnostics);
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains("Assembled with 2 warnings."), "{text}");
    assert!(text.contains("check line 5 first."), "{text}");
    let row = h.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(0, 5)).unwrap();
    assert_eq!(panel.selected, Some(row));
    let models = &panel.cache.as_ref().unwrap().2;
    assert_eq!(models.warn_addrs.iter().copied().collect::<Vec<_>>(), vec![row], "no ▲ without code");
    // Only warnings without code: the first warning's line.
    let only = "        .text\nmain:   .ent main\n        li $v0, 10\n        syscall\n";
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    assembled(&mut h, only, "fact.asm");
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains("check line 2 first."), "{text}");
    assert_eq!(panel.selected, None);
}

#[test]
fn footer_texts_per_outcome() {
    let base = FooterInputs {
        kind: FooterKind::Ok,
        segment: ListingSegment::Text,
        text_range: Some((0x0040_0000, 0x0040_0098)),
        user_words: 38,
        kernel_words: 0,
        data_range: Some((0x1001_0000, 0x1001_0090)),
        data_bytes: 144,
        declarations: 5,
        delay_slots: false,
        selected: Some((0x0040_0068, Some(SourceLoc::new(0, 40)))),
    };
    let texts = |f: &FooterInputs| footer_texts(f);
    assert_eq!(
        texts(&base),
        (
            vec![".text 0x00400000–0x00400098".into(), "38 words".into(), "delay slots off · no nops inserted".into()],
            "selected: 0x00400068 → Encoding tab".into()
        )
    );
    let none = FooterInputs { selected: None, delay_slots: true, kernel_words: 2, ..base.clone() };
    assert_eq!(
        texts(&none),
        (
            vec![
                ".text 0x00400000–0x00400098".into(),
                "38 words + 2 kernel words".into(),
                "delay slots on · branches run the next instruction".into()
            ],
            "select a row to see its encoding".into()
        )
    );
    let warn = FooterInputs { kind: FooterKind::Warnings { count: 5, lines: vec![1, 11, 14, 29, 45] }, ..base.clone() };
    assert_eq!(texts(&warn).0[2], "▲ 5 warnings · lines 1, 11, 14, 29, 45");
    assert_eq!(texts(&warn).1, "selected: 0x00400068 → line 40");
    let many = FooterInputs { kind: FooterKind::Warnings { count: 9, lines: (1..=9).collect() }, ..base.clone() };
    assert_eq!(texts(&many).0[2], "▲ 9 warnings · lines 1, 2, 3, 4, 5, 6, …");
    let stale = FooterInputs { kind: FooterKind::Stale { from: "10:42".into() }, ..base.clone() };
    assert_eq!(
        texts(&stale),
        (vec![".text 0x00400000–0x00400098".into(), "38 words · from 10:42".into()], "out of date".into())
    );
    let failed = FooterInputs { kind: FooterKind::Failed { errors: 3, warnings: 1 }, ..base.clone() };
    assert_eq!(
        texts(&failed),
        (vec!["no machine code".into(), "3 errors · 1 warning".into()], "errors are listed in source order".into())
    );
    let missing = FooterInputs { kind: FooterKind::IncludeMissing { errors: 2, follow_on: 1 }, ..base.clone() };
    assert_eq!(
        texts(&missing),
        (vec!["no machine code".into(), "2 errors · 1 follow-on".into()], "include problems are listed first".into())
    );
    let data = FooterInputs { segment: ListingSegment::Data, ..base.clone() };
    assert_eq!(
        texts(&data),
        (
            vec![".data 0x10010000–0x10010090".into(), "144 bytes in 5 declarations".into()],
            "selected: 0x00400068 → Encoding tab".into()
        )
    );
    let big = FooterInputs { user_words: 4112, ..base };
    assert_eq!(texts(&big).0[1], "4,112 words");
}

/// The Run stage's Code view wraps its own Listing: its selection is not the
/// Assemble Listing's, so it leaves `nav.listing_selection` alone.
#[test]
fn the_run_stage_view_leaves_the_listing_selection_alone() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = TextSegmentPanel::new();
    let kept = Some(ListingSelection { addr: DATA_BASE, kind: ListingKind::Data });
    h.nav.listing_selection = kept;
    h.frames(2, draw_run(&mut panel));
    h.click_text("00400014", false, draw_run(&mut panel));
    assert_eq!(panel.selected(), Some(TEXT_BASE + 20));
    assert_eq!(h.nav.listing_selection, kept);
    // The Assemble Listing writes it every frame.
    h.frames(1, draw(&mut panel));
    assert_eq!(h.nav.listing_selection, Some(ListingSelection { addr: TEXT_BASE + 20, kind: ListingKind::Code }));
}

/// PLAN §0 rule 7: in a narrow pane (960 / 1024 px windows) Follow PC, Go to
/// PC and the go-to box move to a second strip row instead of running off
/// the pane; the table starts below it.
#[test]
fn the_live_controls_wrap_in_a_narrow_pane() {
    let mut h = Harness::new(loaded_machine(sample_program())).with_screen_size(1000.0, 700.0);
    let mut panel = TextSegmentPanel::new();
    h.frames(2, draw_run(&mut panel));
    let wide_box = h.text_rect("address or label").expect("the go-to box");
    let wide_header = h.text_rect("ADDRESS").unwrap();
    let hex = h.text_rect("Hex").unwrap();
    assert!((wide_box.center().y - hex.center().y).abs() < 2.0, "one row when it fits");

    let mut h = Harness::new(loaded_machine(sample_program())).with_screen_size(560.0, 600.0);
    let mut panel = TextSegmentPanel::new();
    h.frames(2, draw_run(&mut panel));
    let go_to = h.text_rect("address or label").expect("the go-to box");
    let follow = h.text_rect("Follow PC").unwrap();
    let hex = h.text_rect("Hex").unwrap();
    let header = h.text_rect("ADDRESS").unwrap();
    assert!(go_to.right() <= 560.0 && follow.left() >= 0.0, "inside the pane: {go_to:?}");
    assert!(follow.top() > hex.bottom(), "a second row: {follow:?} below {hex:?}");
    assert!(header.top() > go_to.bottom(), "the table starts below it");
    assert!(header.top() > wide_header.top());
    // Go to PC still works there.
    panel.follow_pc = false;
    h.machine.cpu.set_pc(EXCEPTION_HANDLER);
    h.frames(1, draw_run(&mut panel));
    assert_eq!(panel.segment(), ListingSegment::Text, "Follow PC is off");
    h.click_text("Go to PC", false, draw_run(&mut panel));
    assert_eq!(panel.segment(), ListingSegment::KText);
    assert!(h.actions.is_empty(), "{:?}", h.actions);
}

/// PLAN §0 rule 6: line numbers of 1,000 and more are grouped in the texts.
#[test]
fn line_numbers_are_grouped() {
    assert_eq!(edited_lines(&[1031]), " (line 1,031)");
    assert_eq!(edited_lines(&[18, 1840, 2000, 2001]), " (lines 18, 1,840 and 2 more)");
    let f = FooterInputs {
        kind: FooterKind::Warnings { count: 1071, lines: vec![12, 1840] },
        segment: ListingSegment::Text,
        text_range: None,
        user_words: 4112,
        kernel_words: 0,
        data_range: None,
        data_bytes: 0,
        declarations: 0,
        delay_slots: false,
        selected: Some((0x0040_0068, Some(SourceLoc::new(0, 1031)))),
    };
    let (left, right) = footer_texts(&f);
    assert_eq!(left, vec!["4,112 words".to_string(), "▲ 1,071 warnings · lines 12, 1,840".into()]);
    assert_eq!(right, "selected: 0x00400068 → line 1,031");
}

/// The Run stage's Code view (transitional) never shows the Assemble banners
/// or the failure view.
#[test]
fn the_run_stage_view_has_no_assemble_banners() {
    let src = "        .text\nmain:   li $t0, 1\n        li $v0, 10\n        syscall 10\n";
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    assembled(&mut h, src, "fact.asm");
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(2, draw_run(&mut panel));
    assert!(!text.contains("Assembled with"), "{text}");
    assert_eq!(panel.selected, None, "no warning row is preselected in Run");
    // A failed build keeps the old program in Run (D18).
    let program = h.machine.program.clone();
    let bad = "main: jal fac\n";
    let report = assemble_report(bad, &AsmOptions::default());
    h.doc.last_build =
        Some(Arc::new(BuildReport::build(&report, None, Duration::ZERO, 2, "fact.asm", SystemTime::now(), None)));
    h.machine.program = program;
    let text = h.frames(2, draw_run(&mut panel));
    assert!(!text.contains("didn’t assemble") && text.contains("li $t0, 1"), "{text}");
}

/// WA §5.3.6 and board WbAssembleIncludeMissing: include problems first,
/// follow-on errors last, Locate file… and Go to first error in Write.
#[test]
fn failure_view_lists_include_problems_first() {
    let dir = std::env::temp_dir().join(format!("mips-listing-failure-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = "        .text\nmain:   addi $t0, $t0\n        .include \"lib/print_macros.asm\"\n        mulx $t0, $t1, $t2\n        jal print_int\n";
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    let opts = AsmOptions { file_name: "fact.asm".into(), base_dir: Some(dir.clone()), ..AsmOptions::default() };
    let report = assemble_report(src, &opts);
    let build = BuildReport::build(&report, None, Duration::ZERO, 1, "fact.asm", SystemTime::now(), Some(&dir))
        .with_source(src);
    assert_eq!(build.outcome, Outcome::Failed);
    assert!(!build.include_failures.is_empty(), "{:?}", build.diagnostics);
    h.doc.text = src.into();
    h.doc.revision = 1;
    h.doc.last_build = Some(Arc::new(build));
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains("fact.asm didn’t assemble — an include is missing"), "{text}");
    assert!(text.contains("nothing was loaded into memory"), "{text}");
    assert!(text.contains("Locate file…") && text.contains(".include \"lib/print_macros.asm\""), "{text}");
    assert!(text.contains("include problems are listed first") && text.contains("no machine code"), "{text}");
    assert!(text.contains(GO_TO_FIRST_TEXT), "{text}");
    let model = &panel.failure.as_ref().unwrap().model;
    assert_eq!(model.cards[0].chip, "Locate file…");
    assert_eq!(model.cards[0].loc.line, 3);
    let kinds: Vec<_> = model.cards.iter().map(|c| c.kind).collect();
    let first_follow = kinds.iter().position(|k| *k == crate::build_report::ErrorKind::FollowOn);
    if let Some(i) = first_follow {
        assert!(kinds[i..].iter().all(|k| *k == crate::build_report::ErrorKind::FollowOn), "follow-on last: {kinds:?}");
    }

    h.click_text("Locate file…", false, draw(&mut panel));
    assert_eq!(h.actions, vec![Action::LocateInclude(SourceLoc::new(0, 3))]);
    h.actions.clear();
    h.click_text(GO_TO_FIRST_TEXT, false, draw(&mut panel));
    assert_eq!(h.actions, vec![Action::SwitchStage(Stage::Write), Action::GotoSource(SourceLoc::new(0, 3))]);
    std::fs::remove_dir_all(&dir).ok();
}

const GO_TO_FIRST_TEXT: &str = failure::GO_TO_FIRST;

/// WA §5.3.6: Fix: use {x} edits the document as one step, without
/// assembling; the chip then no longer applies.
#[test]
fn failure_fix_chips_edit_without_assembling() {
    let src = "main:   li $a0, 3\n        jal fac\n        li $v0, 10\n        syscall\nfact:   jr $ra\n";
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    let build = assembled(&mut h, src, "fact.asm");
    assert_eq!(build.outcome, Outcome::Failed);
    let mut panel = TextSegmentPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains("fact.asm didn’t assemble") && text.contains("Error 1"), "{text}");
    assert!(text.contains("Fix: use fact"), "{text}");
    assert!(text.contains("did you mean 'fact'?"), "the hint after the carets: {text}");
    assert!(text.contains("^^^"), "{text}");
    assert!(text.contains("errors are listed in source order"), "{text}");
    h.click_text("Fix: use fact", false, draw(&mut panel));
    assert_eq!(h.doc.text, src.replace("jal fac\n", "jal fact\n"));
    assert_eq!(h.doc.revision, 2, "one edit");
    assert!(h.actions.is_empty(), "no re-assembly: {:?}", h.actions);
    h.frames(1, draw(&mut panel));
    assert_eq!(panel.failure.as_ref().unwrap().fixes[0], None, "the chip no longer applies");
    // The location link goes to the line in Write.
    h.click_text("line 2", false, draw(&mut panel));
    assert_eq!(h.actions, vec![Action::SwitchStage(Stage::Write), Action::GotoSource(SourceLoc::new(0, 2))]);
}

#[test]
fn failure_model_texts() {
    let src = (1..=25).map(|i| format!("        jal nowhere{i}\n")).collect::<String>();
    let report = assemble_report(&src, &AsmOptions::default());
    let build = BuildReport::build(&report, None, Duration::ZERO, 1, "big.asm", SystemTime::now(), None);
    let lines: Vec<&str> = src.lines().collect();
    let mut line = |loc: SourceLoc| lines.get(loc.line as usize - 1).map(|l| l.to_string());
    let model = FailureModel::build(&build, Some("10:42"), &mut line, 4);
    assert_eq!(model.title, "big.asm didn’t assemble");
    assert_eq!(model.sub, "25 errors · your last good build (10:42) is untouched");
    assert_eq!((model.cards.len(), model.more), (failure::MAX_CARDS, 5));
    assert_eq!(model.cards[0].title, "Error 1");
    assert_eq!(model.cards[19].title, "Error 20");
    assert_eq!(model.cards[0].place, "line 1");
    assert_eq!(model.cards[0].chip, "Go to line");
    assert_eq!(model.first, Some(SourceLoc::new(0, 1)));
    let card = &model.cards[0];
    let token: String = card.line.as_deref().unwrap().chars().skip(card.caret.start).take(card.caret.len()).collect();
    assert_eq!(token, "nowhere1", "the carets sit under the label");
    // Tabs are expanded, and the carets follow.
    let tabbed = "\tjal\tfac\nfact: jr $ra\n";
    let report = assemble_report(tabbed, &AsmOptions::default());
    let build =
        BuildReport::build(&report, None, Duration::ZERO, 1, "t.asm", SystemTime::now(), None).with_source(tabbed);
    let mut line = |loc: SourceLoc| tabbed.lines().nth(loc.line as usize - 1).map(str::to_string);
    let model = FailureModel::build(&build, None, &mut line, 4);
    assert_eq!(model.sub, "1 error · nothing was loaded into memory");
    let card = &model.cards[0];
    assert_eq!(card.line.as_deref(), Some("    jal fac"));
    assert_eq!(card.caret, 8..11);
    assert_eq!(card.chip, "Fix: use fact");
    assert_eq!(card.hint.as_deref(), Some("did you mean 'fact'?"));
}

/// The Listing's code row menu (WN §3, WinContextMenus): F9 on the
/// breakpoint item, Run to here, and Show in Pipeline greyed until the
/// instruction ran.
#[test]
fn the_row_menu_has_the_board_items() {
    let ctx = egui::Context::default();
    install(&ctx);
    let mut t = TestCtx { machine: loaded_machine(sample_program()), ..TestCtx::new() };
    let mut panel = TextSegmentPanel::new();
    let mut time = 0.0;
    let mut frame = |events: Vec<egui::Event>, t: &mut TestCtx, panel: &mut TextSegmentPanel| {
        time += 1.0 / 60.0;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 700.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let mut cx = t.cx();
            panel.ui(ui, &mut cx);
        });
        out.textures_delta.clear();
        texts(&out)
    };
    let shown = frame(vec![], &mut t, &mut panel);
    let row = shown.iter().find(|(s, _)| s == "00400014").map(|(_, r)| *r).expect("row shown");
    let pos = row.center();
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    frame(vec![egui::Event::PointerMoved(pos)], &mut t, &mut panel);
    frame(vec![button(true)], &mut t, &mut panel);
    frame(vec![button(false)], &mut t, &mut panel);
    let shown: Vec<String> = frame(vec![], &mut t, &mut panel).into_iter().map(|(s, _)| s).collect();
    for expected in [
        "0x00400014  addi $t0, $t0, -1",
        "Inspect this instruction",
        "Clear breakpoint",
        "F9",
        "Run to here",
        "Go to source line 9",
        "Show in Memory",
        "Reference: addi",
        "Copy address",
        "Copy machine code",
        "Copy basic instruction",
        "Copy source",
        "Show in Pipeline",
    ] {
        assert!(shown.iter().any(|s| s == expected), "missing {expected:?} in {shown:?}");
    }
}

/// Every text run of a frame with its rect (one galley per entry).
fn texts(out: &egui::FullOutput) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut v = Vec::new();
    for c in &out.shapes {
        walk(&c.shape, &mut v);
    }
    v
}

/// One frame of the panel in `theme`, with its output for the audit.
fn themed_frame(
    theme: ThemeChoice,
    t: &mut TestCtx,
    panel: &mut TextSegmentPanel,
    stage: Stage,
) -> (egui::Context, egui::FullOutput) {
    let ctx = egui::Context::default();
    install(&ctx);
    let defaults = Settings::default();
    appearance::apply(&ctx, StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size });
    let mut out = None;
    for i in 0..3 {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1100.0, 800.0))),
            time: Some(f64::from(i) / 60.0),
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| {
            let mut cx = t.cx();
            cx.stage = stage;
            panel.ui(ui, &mut cx);
        });
        output.textures_delta.clear();
        out = Some(output);
    }
    (ctx, out.unwrap())
}

/// PLAN §0 rules 8 and 12: every state is readable in Light, Dark and
/// Phosphor (R19: the Phosphor PC row paints its text in `cur_ink`).
#[test]
fn every_state_is_readable_in_three_themes() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        // Running, with the PC row, a selected row, a modified word, expansions, breakpoints.
        let mut t = TestCtx { machine: loaded_machine(sample_program()), ..TestCtx::new() };
        t.machine.stats.instructions = 5;
        t.machine.cpu.set_pc(TEXT_BASE + 12);
        t.machine.mem.load_image(TEXT_BASE + 16, &0x2008_0063u32.to_le_bytes());
        let mut panel = TextSegmentPanel::new();
        panel.selected = Some(TEXT_BASE + 4);
        let (ctx, out) = themed_frame(theme, &mut t, &mut panel, Stage::Assemble);
        audit::assert_readable(&ctx, &out);
        // Before the run: the static build view with the hi_bg selection, then .data and Hex + binary.
        t.machine.stats.instructions = 0;
        panel.show_binary = true;
        let (ctx, out) = themed_frame(theme, &mut t, &mut panel, Stage::Assemble);
        audit::assert_readable(&ctx, &out);
        panel.segment = ListingSegment::Data;
        panel.data_selected = Some(DATA_BASE);
        let (ctx, out) = themed_frame(theme, &mut t, &mut panel, Stage::Assemble);
        audit::assert_readable(&ctx, &out);

        // Assembled with warnings (the strip).
        let mut t = TestCtx::new();
        assembled(&mut t, "        .text\nmain:   li $t0, 1\n        li $v0, 10\n        syscall 10\n", "fact.asm");
        let mut panel = TextSegmentPanel::new();
        let (ctx, out) = themed_frame(theme, &mut t, &mut panel, Stage::Assemble);
        audit::assert_readable(&ctx, &out);

        // Out of date: the banner is readable; the dimmed table is exempt by design.
        t.doc.text.push_str("# edited\n");
        t.doc.mark_edited();
        let (ctx, out) = themed_frame(theme, &mut t, &mut panel, Stage::Assemble);
        let banner_bottom = texts(&out)
            .iter()
            .find(|(s, _)| s.starts_with("You edited"))
            .map(|(_, r)| r.bottom())
            .expect("the stale banner");
        let dimmed = Rect::from_min_max(pos2(0.0, banner_bottom + 4.0), pos2(1100.0, 800.0 - 40.0));
        let problems = audit::audit(&ctx, &out, &AuditOptions { dimmed: vec![dimmed] });
        assert!(problems.is_empty(), "{theme:?} stale: {:?}", problems.iter().map(audit::describe).collect::<Vec<_>>());

        // Failed: the failure view.
        let mut t = TestCtx::new();
        assembled(&mut t, "main:   jal fac\n        addi $sp, 8\nfact:   jr $ra\n", "fact.asm");
        let mut panel = TextSegmentPanel::new();
        let (ctx, out) = themed_frame(theme, &mut t, &mut panel, Stage::Assemble);
        audit::assert_readable(&ctx, &out);
    }
}

/// R19: in Phosphor the PC row's text is #050805 on the inverted fill.
#[test]
fn the_phosphor_pc_row_uses_cur_ink() {
    let mut t = TestCtx { machine: loaded_machine(sample_program()), ..TestCtx::new() };
    t.machine.stats.instructions = 1;
    t.machine.cpu.set_pc(TEXT_BASE + 12);
    let mut panel = TextSegmentPanel::new();
    let (ctx, out) = themed_frame(ThemeChoice::Phosphor, &mut t, &mut panel, Stage::Assemble);
    let p = crate::theme::palette_ctx(&ctx);
    let ink = p.cur_ink.expect("Phosphor inverts the PC row");
    let galley_colors: Vec<Color32> = out
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == "0040000c" => {
                t.galley.job.sections.first().map(|s| s.format.color)
            }
            _ => None,
        })
        .collect();
    assert_eq!(galley_colors, vec![ink], "the PC row's address is in cur_ink");
}

/// PLAN §0 rule 5: every non-ASCII character the Listing's strings use is in
/// the fonts or painted.
#[test]
fn listing_glyphs_render() {
    let ctx = egui::Context::default();
    install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    let strings = [
        STRIP_HINT,
        NO_KTEXT,
        "↳ (la, part 2)",
        "0x00400000–0x00400094",
        "selected: 0x00400068 → Encoding tab",
        "▲ 5 warnings · lines 1, 11, 14, 29, 45",
        "They don’t block Run — but check line 14 first.",
        "fact.asm didn’t assemble — an include is missing",
        "Locate file…",
        "…and 3 more — see Problems in Write",
        failure::BOTTOM_NOTE,
        ".double 1.79…e308 (low word)",
        "☑ Show pseudo expansions",
        "Hex ▾",
    ];
    for weight in [Weight::Regular, Weight::SemiBold, Weight::Bold] {
        for mono in [false, true] {
            let family = text::family(&ctx, mono, weight);
            for s in strings {
                let painted: String = s.chars().filter(|c| icons::glyph_icon(*c).is_none()).collect();
                // A char the family lacks falls back to egui's proportional fonts (layout_glyphs).
                let missing: Vec<char> = text::missing_glyphs(&ctx, &family, &painted)
                    .into_iter()
                    .filter(|c| !text::missing_glyphs(&ctx, &FontFamily::Proportional, &c.to_string()).is_empty())
                    .collect();
                assert!(missing.is_empty(), "{family:?} lacks {missing:?} of {s:?}");
            }
        }
    }
}

/// R89: in the 1024 px listing (578 px) SOURCE stays readable, also at 24 pt
/// and with BINARY on: BASIC, then ADDRESS and CODE, then BASIC altogether,
/// then BINARY give way first; the columns stay in order.
#[test]
fn source_keeps_its_room_in_a_narrow_listing_with_large_text() {
    for (pt, screen) in [(14.0, 1440.0), (14.0, 1024.0), (24.0, 1440.0), (24.0, 1024.0), (24.0, 960.0)] {
        let ctx = egui::Context::default();
        install(&ctx);
        appearance::apply(&ctx, StyleKey { theme: ThemeChoice::Light, body: pt, mono: pt });
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(screen, 768.0))),
            ..Default::default()
        };
        ctx.run_ui(input.clone(), |_| {}).textures_delta.clear();
        let mut out = ctx.run_ui(input, |ui| {
            let digit = ui.ctx().fonts_mut(|f| f.glyph_width(&text::font(ui, TypeRole::CodeSmall), '0'));
            let width = if screen > 1300.0 { 880.0 } else { 578.0 };
            for binary in [false, true] {
                let c = Columns::new(ui, binary, width);
                let what = format!("{pt} pt, {width} px, binary {binary}: {c:?}");
                assert!(width - c.source >= 12.0 * digit, "SOURCE readable: {what}");
                assert!(c.addr < c.code && c.code < c.basic && c.basic <= c.line && c.line < c.source, "{what}");
                assert!(c.code - c.addr >= 8.0 * digit && c.basic - c.code >= 8.0 * digit, "eight digits: {what}");
                if pt == 14.0 && !binary {
                    assert!(c.basic_shown, "BASIC stays at 14 pt: {what}");
                }
            }
        });
        out.textures_delta.clear();
    }
}
