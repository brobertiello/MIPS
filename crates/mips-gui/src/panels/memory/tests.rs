//! Tests of the Memory tab: navigation, paging, the views and formats,
//! editing through the edit card, go-to errors, the running notice, BadVAddr
//! and the three themes.

use super::edit::{INSTRUCTION_EDIT_NOTE, MemEdit, MemEditKey};
use super::model::{LEAD_BYTES, WINDOW_BYTES};
use super::*;
use crate::panels::registers::test_support::{Harness, press, type_text};
use crate::panels::testing::audit;
use crate::settings::{Settings, ThemeChoice};
use mips_core::layout::{EXTERN_BASE, SP_INIT};

fn panel_with_page(rows: usize) -> MemoryPanel {
    let mut p = MemoryPanel::new();
    p.visible_rows = rows;
    p
}

/// Pretend the view was drawn with `scroll_to_row` applied.
fn settle(p: &mut MemoryPanel) {
    if let Some(r) = p.scroll_to_row.take() {
        p.grid_top_row = r;
    }
}

#[test]
fn starts_at_data_segment() {
    let mut p = MemoryPanel::new();
    settle(&mut p);
    assert_eq!(p.mode(), ViewMode::Words);
    assert_eq!(p.top_address(), DATA_BASE);
    assert_eq!(p.current_segment(), Some(Segment::Data));
}

#[test]
fn jumps_within_and_across_windows() {
    let mut p = panel_with_page(10);
    settle(&mut p);
    p.jump_to(DATA_BASE + 0x100, 0);
    settle(&mut p);
    assert_eq!(p.window_base, DATA_BASE, "same window reused");
    assert_eq!(p.top_address(), DATA_BASE + 0x100);

    p.jump_to(SP_INIT, TARGET_CONTEXT_ROWS);
    settle(&mut p);
    assert_eq!(p.window_base, window_base_for(SP_INIT));
    assert_eq!(p.top_address(), (SP_INIT & !15) - TARGET_CONTEXT_ROWS as u32 * ROW_BYTES);

    p.jump_to(MMIO_BASE, 0);
    settle(&mut p);
    assert_eq!(p.top_address(), MMIO_BASE);
    assert_eq!(p.current_segment(), Some(Segment::Mmio));
}

/// Replaces `jumping_leaves_the_stack_view`: the Stack view moved to the
/// Stack tab, and the `$sp` chip just jumps (selecting `$sp ✓`).
#[test]
fn the_sp_chip_jumps_to_sp() {
    use crate::panels::testing::paint;
    let mut h = paint::Harness::new(paint::loaded_machine(paint::sample_program()));
    let mut panel = MemoryPanel::new();
    let mut draw = |ui: &mut egui::Ui, cx: &mut PanelCtx| panel.ui(ui, cx);
    let shown = h.frames(2, &mut draw);
    assert!(shown.contains(".data"), "{shown}");
    h.click_text("$sp", false, &mut draw);
    let shown = h.frames(2, &mut draw);
    assert!(shown.lines().any(|t| t.starts_with("$sp") && t.len() > 3), "the chip shows $sp ✓: {shown}");
    let sp = h.machine.cpu.reg(SP);
    assert!(row_in_window(panel.window_base, sp).is_some());
    assert_eq!(panel.top_address(), (sp & !15) - ROW_BYTES, "one row of context above $sp");
    assert_eq!(panel.mode(), ViewMode::Words, "no Stack mode any more");
    assert_eq!(panel.goto_text, "$sp");
    // Paging away unselects the chip.
    panel.page(-2);
    assert_eq!(panel.follow, None);
}

#[test]
fn chips_click_jump_and_fill_the_go_to_field() {
    let mut h = crate::panels::testing::paint::Harness::new(crate::panels::testing::paint::loaded_machine(
        crate::panels::testing::paint::sample_program(),
    ));
    let mut panel = MemoryPanel::new();
    let mut draw = |ui: &mut egui::Ui, cx: &mut PanelCtx| panel.ui(ui, cx);
    let shown = h.frames(2, &mut draw);
    assert!(shown.contains(".extern/$gp") && shown.contains("MMIO"), "{shown}");
    assert!(shown.contains(".ktext"), "the sample program has kernel text: {shown}");
    h.click_text(".text", false, &mut draw);
    let shown = h.frames(1, &mut draw);
    assert!(shown.contains("00400000"), "{shown}");
    assert_eq!(panel.goto_text, ".text");
    assert_eq!(panel.top_address(), TEXT_BASE);
    let mut draw = |ui: &mut egui::Ui, cx: &mut PanelCtx| panel.ui(ui, cx);
    h.click_text("$sp", false, &mut draw);
    h.frames(1, &mut draw);
    assert_eq!(panel.follow, Some(Follow::Sp));
    assert_eq!(panel.cells.selected, Some(h.machine.cpu.reg(SP)));
}

#[test]
fn the_ktext_chip_shows_only_with_kernel_text() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(!h.painted(".ktext"), "no kernel text in the register harness program: {:?}", h.texts);
    assert!(h.painted(".kdata"));
}

#[test]
fn paging_moves_one_screen_and_crosses_window_edges() {
    let mut p = panel_with_page(10);
    settle(&mut p);
    p.page(1);
    settle(&mut p);
    assert_eq!(p.top_address(), DATA_BASE + 160);
    p.page(-1);
    settle(&mut p);
    assert_eq!(p.top_address(), DATA_BASE);
    // Above the start of .data the window moves into .extern.
    p.page(-1);
    settle(&mut p);
    assert_eq!(p.top_address(), DATA_BASE - 160);
    assert_eq!(p.window_base, EXTERN_BASE);
    // Going past the end of a window re-bases it.
    p.jump_to(DATA_BASE, 0);
    settle(&mut p);
    let end = DATA_BASE + WINDOW_BYTES as u32;
    p.jump_to(end - 16, 0);
    settle(&mut p);
    assert_eq!(p.top_address(), end - 16);
    assert!(p.window_base > DATA_BASE);
    assert!(p.window_base >= (end - 16) - LEAD_BYTES);
}

#[test]
fn paging_is_clamped_at_the_ends_of_memory() {
    let mut p = panel_with_page(10);
    p.jump_to(0, 0);
    settle(&mut p);
    p.page(-1);
    settle(&mut p);
    assert_eq!(p.top_address(), 0);
    p.jump_to(0xffff_fff0, 0);
    settle(&mut p);
    assert_eq!(p.top_address(), 0xffff_fff0);
    p.page(1);
    settle(&mut p);
    assert_eq!(p.top_address(), 0xffff_fff0);
}

/// Was `every_mode_and_format_draws_and_hovers_without_panicking`; the
/// Stack mode's cases moved to the Stack tab's tests.
#[test]
fn every_mode_and_format_draws_and_hovers_without_panicking() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    for mode in [ViewMode::Words, ViewMode::Bytes] {
        panel.set_mode(mode);
        for fmt in NumFormat::ALL {
            h.settings.mem_format = fmt;
            h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        }
        h.settings.mem_format = NumFormat::Hex;
        h.hover_sweep(|ui, cx| panel.ui(ui, cx));
    }
    // Every segment, the very top of memory and the PC in .text.
    for addr in [TEXT_BASE, EXTERN_BASE, HEAP_BASE, KTEXT_BASE, KDATA_BASE, MMIO_BASE, 0, 0xffff_fffc] {
        panel.jump_to(addr, TARGET_CONTEXT_ROWS);
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    }
    h.frame(vec![press(egui::Key::PageDown)], |ui, cx| panel.ui(ui, cx));
    h.machine.program = None;
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("Assemble the program (F3) to load it into memory."), "{:?}", h.texts);
}

/// Open the editor on `key`, type `text`, press Enter.
fn edit(h: &mut Harness, panel: &mut MemoryPanel, key: MemEditKey, text: &str) {
    panel.cells.edit = Some(MemEdit::with_format(key, &h.machine, h.settings.mem_format));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![type_text(text), press(egui::Key::Enter)], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
}

#[test]
fn editing_words_and_bytes_writes_memory() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));

    edit(&mut h, &mut panel, MemEditKey::Word(DATA_BASE + 4), "0x12345678");
    assert!(panel.cells.edit.is_none(), "editor closes after a valid Enter");
    assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 4), 0x1234_5678);
    assert!(h.log.entries.last().unwrap().text.contains("0x10010004"));
    assert!(h.chrome.state_edited, "a debugger edit drops the recorded future");

    h.settings.mem_format = NumFormat::Ascii;
    edit(&mut h, &mut panel, MemEditKey::Word(DATA_BASE + 12), "'abcd'");
    assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 12), 0x6463_6261);

    panel.set_mode(ViewMode::Bytes);
    h.settings.mem_format = NumFormat::Signed;
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    edit(&mut h, &mut panel, MemEditKey::Byte(DATA_BASE + 1), "-2");
    assert_eq!(h.machine.mem.peek_u8(DATA_BASE + 1), 0xfe);

    // Invalid input keeps the editor open; Escape cancels.
    edit(&mut h, &mut panel, MemEditKey::Byte(DATA_BASE + 2), "300");
    let error = panel.cells.edit.as_ref().and_then(|e| e.error.clone()).expect("still editing");
    assert!(error.contains("byte"), "{error}");
    assert!(h.painted("does not fit in a byte"), "the card shows the error: {:?}", h.texts);
    h.frame(vec![press(egui::Key::Escape)], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(panel.cells.edit.is_none());
    assert_eq!(h.machine.mem.peek_u8(DATA_BASE + 2), b'l');
}

#[test]
fn the_edit_card_shows_the_preview_and_the_log_line() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    panel.cells.edit = Some(MemEdit::with_format(MemEditKey::Word(DATA_BASE + 8), &h.machine, NumFormat::Hex));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![type_text("2")], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("Editing word 0x10010008"), "{:?}", h.texts);
    assert!(h.painted("arr · Hex"), "where-text: {:?}", h.texts);
    assert!(h.painted("Enter = apply, Esc = cancel."), "{:?}", h.texts);
    assert!(h.painted("signed 2 · unsigned 2"), "preview: {:?}", h.texts);
    assert!(h.painted("On Enter, Messages logs: “Memory word at 0x10010008 set to 0x00000002 (2).”"), "{:?}", h.texts);
    assert!(h.painted(EDITING_FOOTER), "{:?}", h.texts);
    // An invalid word explains itself in the card.
    h.frame(vec![type_text("5000000000")], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("does not fit in 32 bits"), "{:?}", h.texts);
    assert!(h.painted("Enter keeps the editor open until the value fits"), "{:?}", h.texts);
    assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 8), 1, "nothing written yet");
}

#[test]
fn editing_an_instruction_says_what_the_text_segment_shows() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    panel.jump_to(TEXT_BASE, 0);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    edit(&mut h, &mut panel, MemEditKey::Word(TEXT_BASE), "0x20080063"); // addi $t0, $zero, 99
    let msg = h.log.entries.last().unwrap().text.clone();
    assert!(msg.ends_with(INSTRUCTION_EDIT_NOTE), "{msg}");
    assert!(!msg.contains("still lists the assembled instruction"), "{msg}");
    // That is what the Text Segment shows: the new word and its disassembly,
    // next to the statement that was assembled there.
    use crate::panels::text_segment::{TextSegmentPanel, test_support::Harness as PaintHarness};
    let fresh = mips_core::Machine::new(mips_core::MachineConfig::default());
    let mut machine = std::mem::replace(&mut h.machine, fresh);
    machine.status = mips_core::Status::Ready;
    let mut text = PaintHarness::new(machine);
    let mut segment = TextSegmentPanel::new();
    let shown = text.frames(3, |ui, cx| segment.ui(ui, cx));
    assert!(shown.contains("20080063"), "{shown}");
    assert!(shown.contains("addi $t0, $zero, 99"), "{shown}");
    assert!(shown.contains("statement 0"), "{shown}");
    // Data words get no such note.
    h.machine = text.t.machine;
    panel.jump_to(DATA_BASE, 0);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    edit(&mut h, &mut panel, MemEditKey::Word(DATA_BASE), "1");
    let msg = &h.log.entries.last().unwrap().text;
    assert!(msg.contains("0x10010000") && !msg.contains("Text Segment"), "{msg}");
}

#[test]
fn an_edit_is_undone_by_step_back() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    let before = h.machine.mem.peek_u32(DATA_BASE + 8);
    edit(&mut h, &mut panel, MemEditKey::Word(DATA_BASE + 8), "0xdeadbeef");
    assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 8), 0xdead_beef);
    assert!(h.machine.step_back());
    assert_eq!(h.machine.mem.peek_u32(DATA_BASE + 8), before, "Back undoes the edit");
}

#[test]
fn clicking_away_cancels_an_invalid_edit_with_a_note() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    panel.cells.edit = Some(MemEdit::with_format(MemEditKey::Word(DATA_BASE), &h.machine, NumFormat::Hex));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![type_text("zz!")], |ui, cx| panel.ui(ui, cx));
    // A click on empty space takes the focus away.
    let away = egui::pos2(900.0, 700.0);
    let click = |pressed| egui::Event::PointerButton {
        pos: away,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    h.frame(vec![egui::Event::PointerMoved(away), click(true)], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![click(false)], |ui, cx| panel.ui(ui, cx));
    assert!(panel.cells.edit.is_none(), "clicking away ends the edit");
    let cancelled = h.actions.iter().any(
        |a| matches!(a, crate::panels::Action::Note(crate::status_bar::NoteKind::Warning, t) if t.starts_with("Edit cancelled: ")),
    );
    assert!(cancelled, "{:?}", h.actions);
    assert_eq!(h.machine.mem.peek_u8(DATA_BASE), b'H', "nothing was written");
}

#[test]
fn the_format_list_matches_what_the_grid_can_show() {
    // Every register/settings format is offered here too (Binary included), plus Double.
    for f in NumFormat::ALL {
        assert!(MEM_FORMATS.contains(&f), "{f:?} missing from the Memory panel's format list");
    }
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    panel.set_mode(ViewMode::Bytes);
    h.settings.mem_format = NumFormat::Binary;
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("01001000"), "'H' as bits: {:?}", h.texts);
}

#[test]
fn the_rows_shown_are_published_for_the_memory_range_export() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    assert_eq!(h.nav.memory_view, None);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    let (start, end) = h.nav.memory_view.expect("written every frame");
    assert_eq!(start, DATA_BASE);
    assert_eq!(end - start, panel.visible_rows as u32 * ROW_BYTES, "whole rows");
    assert!(panel.visible_rows > 1);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.nav.memory_view, Some((start, end)), "not consumed");
    assert_eq!(view_range(0xffff_fff0, 64), (0xffff_fff0, u32::MAX), "clamped at the top");
}

#[test]
fn the_settings_window_offers_the_same_formats() {
    // The selector's choices are shared (`format_choices`): every format
    // and Double, whose label shows when it is on.
    let mut h = Harness::new();
    h.frame(vec![], |ui, cx| format_choices(ui, &mut cx.settings.mem_format));
    for f in MEM_FORMATS {
        assert!(h.texts.iter().any(|t| t == f.label()), "{f:?}: {:?}", h.texts);
    }
    assert!(h.texts.iter().any(|t| t == DOUBLE_LABEL), "{:?}", h.texts);
    set_double_view(&h.ctx, &mut h.t.settings.mem_format, true);
    assert_eq!(format_label(&h.ctx, h.settings.mem_format), DOUBLE_LABEL);
    h.settings.mem_format = NumFormat::Binary;
    assert_eq!(format_label(&h.ctx, h.settings.mem_format), "Binary");
}

/// The shared choices are kit menu rows (POLISH-RUN consistency): clicking
/// a row picks its format, and Double after Float turns the double view on.
#[test]
fn the_format_choices_are_kit_rows_that_pick_a_format() {
    use crate::panels::testing::paint::Harness as PaintHarness;
    let mut h =
        PaintHarness::new(mips_core::Machine::new(mips_core::MachineConfig::default())).with_screen_size(300.0, 400.0);
    let mut draw = |ui: &mut egui::Ui, cx: &mut PanelCtx| format_choices(ui, &mut cx.settings.mem_format);
    let text = h.frames(2, &mut draw);
    assert!(text.contains("Binary") && text.contains(DOUBLE_LABEL), "{text}");
    // Kit rows span the menu's width: the Binary row answers a click right of its label.
    let label = h.text_rect("Binary").expect("the Binary row");
    h.click_at(egui::pos2(label.right() + 40.0, label.center().y), false, &mut draw);
    assert_eq!(h.t.settings.mem_format, NumFormat::Binary);
    h.click_text(DOUBLE_LABEL, false, &mut draw);
    assert_eq!(format_label(&h.ctx, h.t.settings.mem_format), DOUBLE_LABEL);
}

/// The header of the Double format reads "+8 (double)" now (RB §14).
#[test]
fn double_format_shows_and_edits_doubles() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    // `tenth: .double 0.1` at .data+16 (low word first).
    h.machine.mem.poke_u32(DATA_BASE + 16, 0x9999_999a);
    h.machine.mem.poke_u32(DATA_BASE + 20, 0x3fb9_9999);
    assert!(!double_view(&h.ctx, h.settings.mem_format));
    set_double_view(&h.ctx, &mut h.t.settings.mem_format, true);
    assert_eq!(h.settings.mem_format, NumFormat::Float, "Double is the Float format, 8 bytes wide");
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("Double"), "the selector names it");
    assert!(h.painted("0.1"), "{:?}", h.texts);
    assert!(h.painted("+8"), "two doubles per row: {:?}", h.texts);
    assert!(h.painted("+8 (double)"), "{:?}", h.texts);
    assert!(h.painted("8 bytes per value · low word first"), "the Double note: {:?}", h.texts);
    assert!(h.painted(DOUBLE_FOOTER), "{:?}", h.texts);
    h.hover_sweep(|ui, cx| panel.ui(ui, cx));

    edit(&mut h, &mut panel, MemEditKey::Double(DATA_BASE + 24), "-2.5");
    assert_eq!(model::peek_u64(&h.machine.mem, DATA_BASE + 24), (-2.5f64).to_bits());
    assert!(h.log.entries.last().unwrap().text.contains("doubleword at 0x10010018 set to -2.5"));
    edit(&mut h, &mut panel, MemEditKey::Double(DATA_BASE + 24), "0x3ff0000000000000");
    assert_eq!(model::peek_u64(&h.machine.mem, DATA_BASE + 24), 1.0f64.to_bits());
    // The editor starts with the current value, which round-trips.
    h.frame(vec![], |ui, cx| panel.cells.begin_edit(ui, cx, MemEditKey::Double(DATA_BASE + 16)));
    assert_eq!(panel.cells.edit.as_ref().map(|e| e.text.as_str()), Some("0.1"));
    panel.cells.edit = None;

    // Choosing another format (here or in the Settings window) leaves Double.
    h.settings.mem_format = NumFormat::Hex;
    assert!(!double_view(&h.ctx, h.settings.mem_format));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("9999999a"), "{:?}", h.texts);
    // ...and picking Float again does not bring Double back by itself.
    set_double_view(&h.ctx, &mut h.t.settings.mem_format, false);
    h.settings.mem_format = NumFormat::Float;
    assert!(!double_view(&h.ctx, h.settings.mem_format));
}

#[test]
fn denormals_made_of_two_small_ints_are_explained() {
    assert_eq!(two_small_ints(1 | 1 << 32), Some((1, 1)));
    assert_eq!(two_small_ints(0), None);
    assert_eq!(two_small_ints(2.5f64.to_bits()), None);
    let mut panel = MemoryPanel::new();
    panel.hovered_double = Some((DATA_BASE + 0x58, 1 | 1 << 32));
    let mut h = Harness::new();
    set_double_view(&h.ctx, &mut h.t.settings.mem_format, true);
    h.frame(vec![], |ui, cx| {
        let text = panel.footer_text(ui, cx);
        assert_eq!(text, "10010058 holds two ints (1, 1) — read as one double they make a tiny denormal");
    });
}

#[test]
fn word_tooltips_offer_the_double_reading() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.machine.mem.poke_u32(DATA_BASE + 16, 0x9999_999a);
    h.machine.mem.poke_u32(DATA_BASE + 20, 0x3fb9_9999);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    // The high word of `.double 0.1` reads as 0.1 together with the word before it.
    h.frame(vec![], |ui, cx| {
        let fd = table::FrameData::new(ui, cx);
        let pair = model::double_around(&cx.machine.mem, DATA_BASE + 20);
        table::word_tooltip(ui, &fd, DATA_BASE + 20, 0x3fb9_9999, false, &[], pair);
    });
    assert!(h.painted("Double (with previous word)"), "{:?}", h.texts);
    assert!(h.texts.iter().any(|t| t == "0.1"), "{:?}", h.texts);
    h.frame(vec![], |ui, cx| {
        let fd = table::FrameData::new(ui, cx);
        let pair = model::double_around(&cx.machine.mem, DATA_BASE + 16);
        table::word_tooltip(ui, &fd, DATA_BASE + 16, 0x9999_999a, false, &[], pair);
    });
    assert!(h.painted("Double (with next word)"), "{:?}", h.texts);
}

#[test]
fn editor_scrolled_out_of_view_is_dropped() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    panel.cells.edit = Some(MemEdit::with_format(MemEditKey::Word(DATA_BASE), &h.machine, NumFormat::Hex));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(panel.cells.edit.is_some());
    panel.jump_to(KDATA_BASE, 0);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(panel.cells.edit.is_none());
    assert_eq!(h.machine.mem.peek_u8(DATA_BASE), b'H', "nothing was written");
}

#[test]
fn navigation_requests_and_goto_box() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.nav.memory_addr = Some(SP_INIT - 8);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.nav.memory_addr, None, "request consumed");
    assert_eq!(panel.cells.selected, Some(SP_INIT - 8));
    assert!(row_in_window(panel.window_base, SP_INIT - 8).is_some());

    panel.goto_text = "arr+4".to_string();
    h.frame(vec![], |ui, cx| {
        panel.goto(cx);
        panel.ui(ui, cx);
    });
    assert_eq!(panel.cells.selected, Some(DATA_BASE + 12));
    assert_eq!(panel.goto_error, None);

    panel.goto_text = "nolabel".to_string();
    h.frame(vec![], |ui, cx| {
        panel.goto(cx);
        panel.ui(ui, cx);
    });
    assert!(panel.goto_error.as_ref().unwrap().long.contains("no label"));
}

#[test]
fn go_to_errors_show_their_short_note_and_segment_names_work() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    // Typing into the field and pressing Enter.
    let field = egui::Id::new("memory_goto");
    h.frame(vec![], |ui, cx| {
        ui.memory_mut(|m| m.request_focus(ui.make_persistent_id(field)));
        panel.ui(ui, cx);
    });
    panel.goto_text = "0x1234567890".into();
    h.frame(vec![], |ui, cx| {
        panel.goto(cx);
        panel.ui(ui, cx);
    });
    assert_eq!(panel.goto_error.as_ref().map(|e| e.short.as_str()), Some("needs 8 hex digits or fewer"));
    assert!(h.painted("needs 8 hex digits or fewer"), "the short error is the note: {:?}", h.texts);
    assert!(!h.painted("page"), "the error replaces the page note: {:?}", h.texts);
    panel.goto_text = "mmio".into();
    h.frame(vec![], |ui, cx| {
        panel.goto(cx);
        panel.ui(ui, cx);
    });
    assert_eq!(panel.goto_error, None);
    assert_eq!(panel.cells.selected, Some(MMIO_BASE));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("page"), "{:?}", h.texts);
}

#[test]
fn a_double_click_while_running_shows_the_notice_not_an_editor() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.run.running = true;
    h.frame(vec![], |ui, cx| panel.cells.begin_edit(ui, cx, MemEditKey::Word(DATA_BASE + 4)));
    assert!(panel.cells.edit.is_none(), "no editor while running");
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted(edit::PAUSE_TO_EDIT), "{:?}", h.texts);
    assert!(h.painted("F6 pauses"), "{:?}", h.texts);
    assert!(h.painted(RUNNING_FOOTER), "{:?}", h.texts);
    assert_eq!(panel.cells.blocked_key(0.0), Some(MemEditKey::Word(DATA_BASE + 4)));
    // The notice goes after 6 s.
    for _ in 0..70 {
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    }
    assert!(!h.painted(edit::PAUSE_TO_EDIT), "{:?}", h.texts);
}

#[test]
fn live_rows_are_a_snapshot_until_the_generation_changes() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.run.running = true;
    h.run_view.live = true;
    h.run_view.snapshot_gen = 1;
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("6c6c6548"), "{:?}", h.texts);
    assert!(h.painted("live snapshot"), "{:?}", h.texts);
    h.machine.mem.poke_u32(DATA_BASE, 0x1111_2222);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("6c6c6548") && !h.painted("11112222"), "still the snapshot: {:?}", h.texts);
    h.run_view.snapshot_gen = 2;
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("11112222"), "the next snapshot: {:?}", h.texts);
    // Paused: memory is read every frame.
    h.run.running = false;
    h.run_view.live = false;
    h.machine.mem.poke_u32(DATA_BASE, 0x3333_4444);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("33334444"), "{:?}", h.texts);
}

#[test]
fn the_tab_bar_shows_live_snapshot_while_live() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    h.frame(vec![], |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(!h.painted("live snapshot"));
    h.run_view.live = true;
    h.frame(vec![], |ui, cx| panel.tab_bar_accessory(ui, cx));
    assert!(h.painted("live snapshot"), "{:?}", h.texts);
}

/// A machine halted by `sw $ra, 4($sp)` with `$sp = 0x7fffeff6` (AdES at 0x7fffeffa).
fn halted_on_a_misaligned_store(h: &mut Harness) {
    use mips_core::isa::{Fields, Op, encode};
    use mips_core::{ExceptionCause, Halt, RuntimeError, Status};
    let sw = encode(Op::Sw, &Fields { rt: 31, rs: 29, imm: 4, ..Fields::default() });
    h.machine.mem.poke_u32(TEXT_BASE + 8, sw);
    h.machine.cpu.set_reg(SP, 0x7fff_eff6);
    h.machine.status = Status::Halted(Halt::Error(RuntimeError {
        pc: TEXT_BASE + 8,
        cause: Some(ExceptionCause::AddressStore),
        bad_addr: Some(0x7fff_effa),
        message: "store address not aligned on word boundary 0x7fffeffa".into(),
    }));
}

#[test]
fn bad_vaddr_is_outlined_and_explained() {
    let mut h = Harness::new();
    halted_on_a_misaligned_store(&mut h);
    let mut panel = MemoryPanel::new();
    panel.jump_to(0x7fff_eff0, 1);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(
        h.painted("red = BadVAddr 0x7fffeffa straddles two words · word stores must start at an address ending in"),
        "{:?}",
        h.texts
    );
    // Both words of the straddling store are outlined in `error`.
    let out = painted_frame(&mut h, &mut panel, ThemeChoice::Light);
    let error = theme::palette_ctx(&h.ctx).error;
    let outlines = out
        .shapes
        .iter()
        .filter(|c| matches!(&c.shape, egui::Shape::Rect(r) if r.stroke == egui::Stroke::new(2.0, error)))
        .count();
    assert_eq!(outlines, 2, "the two words BadVAddr's store covers");
    // Elsewhere the default footer.
    panel.jump_to(DATA_BASE, 0);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.painted("outlined = written recently"), "{:?}", h.texts);
}

/// One frame of the panel in `theme`, returning everything it painted.
fn painted_frame(h: &mut Harness, panel: &mut MemoryPanel, theme: ThemeChoice) -> egui::FullOutput {
    painted_at(h, panel, theme, crate::panels::testing::regs::SCREEN)
}

/// [`painted_frame`] on a screen of `size`.
fn painted_at(h: &mut Harness, panel: &mut MemoryPanel, theme: ThemeChoice, size: egui::Vec2) -> egui::FullOutput {
    let defaults = Settings::default();
    crate::appearance::apply(
        &h.ctx,
        crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
    );
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    let ctx = h.ctx.clone();
    let input =
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)), ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| {
        let mut cx = h.t.cx();
        panel.ui(ui, &mut cx);
    });
    out.textures_delta.clear();
    out
}

/// The rects painted with `stroke`.
fn stroked_rects(out: &egui::FullOutput, stroke: egui::Stroke) -> Vec<egui::Rect> {
    out.shapes
        .iter()
        .filter_map(|c| match &c.shape {
            egui::Shape::Rect(r) if r.stroke == stroke => Some(r.rect),
            _ => None,
        })
        .collect()
}

/// Where `text` was painted (the left edge of its first text shape).
fn text_left(out: &egui::FullOutput, text: &str) -> Option<f32> {
    out.shapes.iter().find_map(|c| match &c.shape {
        egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos.x),
        _ => None,
    })
}

/// Board MemDouble: the field over the double being edited stays inside its
/// cell, so the double beside it stays readable.
#[test]
fn a_double_editor_stays_inside_its_cell() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    set_double_view(&h.ctx, &mut h.t.settings.mem_format, true);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    panel.cells.edit = Some(MemEdit::with_format(MemEditKey::Double(DATA_BASE + 16), &h.machine, NumFormat::Float));
    // The board's 560 px dock: 532 px of content.
    let size = egui::vec2(532.0, 402.0);
    painted_at(&mut h, &mut panel, ThemeChoice::Light, size);
    let out = painted_at(&mut h, &mut panel, ThemeChoice::Light, size);
    let accent = theme::palette_ctx(&h.ctx).accent;
    // The field's outline is the shortest 2 px accent rect (the card's border is the other).
    let field = stroked_rects(&out, egui::Stroke::new(2.0, accent))
        .into_iter()
        .min_by(|a, b| a.height().total_cmp(&b.height()))
        .expect("the editor's outline");
    let next = text_left(&out, "+8 (double)").expect("the +8 column's header");
    assert!(field.right() < next, "the field ({field:?}) ends before the +8 column at {next}");
}

/// Board MemRunning: while the values are a live snapshot the Go to field's
/// border is 1 px `cell_border`.
#[test]
fn the_go_to_field_steps_back_while_live() {
    let mut h = Harness::new();
    let mut panel = MemoryPanel::new();
    let field_h = |r: &egui::Rect| (20.0..32.0).contains(&r.height());
    let paused = painted_frame(&mut h, &mut panel, ThemeChoice::Light);
    let border = egui::Stroke::new(1.0, theme::palette_ctx(&h.ctx).cell_border);
    let before = stroked_rects(&paused, border).iter().filter(|r| field_h(r)).count();
    h.run.running = true;
    h.run_view.live = true;
    let live = painted_frame(&mut h, &mut panel, ThemeChoice::Light);
    let after = stroked_rects(&live, border).iter().filter(|r| field_h(r)).count();
    assert_eq!(after, before + 1, "the field's border is cell_border while live");
    // A go-to error still shows in red while live.
    panel.goto_error = Some(model::resolve_target("0x1234567890", None, &h.machine.cpu).unwrap_err());
    let error = painted_frame(&mut h, &mut panel, ThemeChoice::Light);
    assert_eq!(stroked_rects(&error, border).iter().filter(|r| field_h(r)).count(), before);
}

#[test]
fn every_state_is_readable_in_three_themes_and_three_widths() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        for width in [380.0, 560.0, 640.0] {
            let mut h = Harness::new();
            let mut panel = MemoryPanel::new();
            let draw = |h: &mut Harness, panel: &mut MemoryPanel| {
                let ctx = h.ctx.clone();
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 402.0))),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    let mut cx = h.t.cx();
                    panel.ui(ui, &mut cx);
                });
                out.textures_delta.clear();
                audit::assert_readable(&h.ctx, &out);
            };
            let defaults = Settings::default();
            crate::appearance::apply(
                &h.ctx,
                crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
            );
            // Written words and bytes (hi_bg), the PC's word, the $sp row.
            h.frame(vec![], |ui, cx| panel.ui(ui, cx));
            draw(&mut h, &mut panel);
            panel.jump_to(TEXT_BASE, 0);
            draw(&mut h, &mut panel);
            draw(&mut h, &mut panel);
            panel.jump_to(h.machine.cpu.reg(SP), 1);
            draw(&mut h, &mut panel);
            draw(&mut h, &mut panel);
            panel.set_mode(ViewMode::Bytes);
            draw(&mut h, &mut panel);
            panel.set_mode(ViewMode::Words);
            // Editing (valid, then invalid).
            panel.jump_to(DATA_BASE, 0);
            panel.cells.edit = Some(MemEdit::with_format(MemEditKey::Word(DATA_BASE + 8), &h.machine, NumFormat::Hex));
            draw(&mut h, &mut panel);
            draw(&mut h, &mut panel);
            if let Some(e) = panel.cells.edit.as_mut() {
                e.text = "5000000000".into();
            }
            draw(&mut h, &mut panel);
            panel.cells.edit = None;
            // A go-to error.
            panel.goto_error = Some(model::resolve_target("0x1234567890", None, &h.machine.cpu).unwrap_err());
            draw(&mut h, &mut panel);
            panel.goto_error = None;
            // Running live, after a refused edit.
            h.run.running = true;
            h.run_view.live = true;
            h.frame(vec![], |ui, cx| panel.cells.begin_edit(ui, cx, MemEditKey::Word(DATA_BASE + 4)));
            draw(&mut h, &mut panel);
            h.run.running = false;
            h.run_view.live = false;
            // Halted on BadVAddr.
            halted_on_a_misaligned_store(&mut h);
            panel.jump_to(0x7fff_eff0, 1);
            draw(&mut h, &mut panel);
            draw(&mut h, &mut panel);
        }
    }
}

#[test]
fn the_painted_glyphs_are_in_the_fonts() {
    let h = Harness::new();
    let ctx = h.ctx.clone();
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    // Every literal non-ASCII character of the panel's strings that is typed
    // (not painted by the kit as an icon, as ▸ ◀ ▶ ● ✕ ✓ ▾ → are).
    let strings = [
        WORDS_FOOTER,
        BYTES_FOOTER,
        DOUBLE_FOOTER,
        EDITING_FOOTER,
        RUNNING_FOOTER,
        "10010058 holds two ints (1, 1) — read as one double they make a tiny denormal",
        "8 bytes per value · low word first",
        "On Enter, Messages logs: “Memory word at 0x10010060 set to 0x00000002 (2).”",
        "Enter keeps the editor open until the value fits · clicking away cancels with “Edit cancelled: …”",
        "Use a dot for decimals · 0x… (up to 16 hex digits) sets the raw 64-bit pattern",
        "Preview: 2 → 0x00000002 · signed 2 · unsigned 2",
        "red = BadVAddr 0x7fffeffa straddles two words · word stores",
        "results+8 · Hex",
        table::LIVE_TIP,
    ];
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        for s in strings {
            let typed: String = s.chars().filter(|&c| crate::wb::icons::glyph_icon(c).is_none()).collect();
            let missing = crate::wb::text::missing_glyphs(&ctx, &family, &typed);
            assert!(missing.is_empty(), "{family:?} lacks {missing:?} of {s:?}");
        }
    }
}
