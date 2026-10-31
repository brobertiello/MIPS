//! UI tests of the CODE view (RC §3.1–§3.2, §3.5, §3.8, §3.9; WN §3): the
//! line model, the rows, follow and reveal, selection, the keyboard, the
//! gutter, the code row menu, three themes and the glyphs; and the shots of
//! the WbRun boards (PLAN §0 rule 14).

use super::lines::{self, FileLines, LineKind, LineModel, MnKind, parse};
use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::audit;
use crate::panels::testing::paint::{Harness, loaded_machine, sample_program};
use crate::run_loop::RunLoop;
use crate::run_state::{SourceSnapshot, classify};
use crate::settings::{Settings, ThemeChoice};
use mips_core::{AsmOptions, MachineConfig};
use std::collections::HashSet;
use std::time::Instant;

/// A recursive factorial (line numbers in the comments).
const FACT: &str = "\
# fact.asm: n! by recursion            # 1
        .text                          # 2
main:   li   $a0, 3                    # 3
        jal  fact                      # 4
        move $s0, $v0                  # 5
        li   $v0, 10                   # 6
        syscall                        # 7
fact:   addi $sp, $sp, -8   # push     # 8
        sw   $ra, 4($sp)               # 9
        sw   $a0, 0($sp)               # 10
        slti $t0, $a0, 2               # 11
        beq  $t0, $zero, recurse       # 12
        li   $v0, 1                    # 13
        addi $sp, $sp, 8               # 14
        jr   $ra                       # 15
recurse:                               # 16
        addi $a0, $a0, -1              # 17
        jal  fact                      # 18
        lw   $a0, 0($sp)               # 19
        lw   $ra, 4($sp)               # 20
        mul  $v0, $a0, $v0             # 21
        addi $sp, $sp, 8               # 22
        jr   $ra                       # 23
";

fn draw(panel: &mut CodeViewPanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
    move |ui, cx| {
        cx.stage = Stage::Run;
        panel.ui(ui, cx);
    }
}

/// A harness with `src` assembled and loaded, its text captured as the source snapshot.
fn assembled(src: &str) -> Harness {
    let opts = AsmOptions { file_name: "fact.asm".to_string(), ..AsmOptions::default() };
    let program = mips_core::assemble(src, &opts).unwrap_or_else(|e| panic!("{e:?}"));
    let mut machine = Machine::new(MachineConfig::default());
    machine.load(Arc::new(program));
    let mut h = Harness::new(machine).with_screen_size(840.0, 640.0);
    h.run_view.sources = Arc::new(SourceSnapshot { files: vec![Some(Arc::from(src))] });
    settle(&mut h);
    h
}

/// Classify the machine's situation and take a new snapshot, as the shell does after a stop.
fn settle(h: &mut Harness) {
    let t = &mut h.t;
    t.run_view.note_step(t.machine.stats.instructions);
    t.run_view.snapshot_gen += 1;
    t.run_view.situation = classify(&t.machine, &t.run_view, &RunLoop::default(), Instant::now());
}

fn step(h: &mut Harness, n: usize) {
    for _ in 0..n {
        h.machine.step();
    }
    h.run_view.last = LastStop::Step;
    settle(h);
}

fn addr_of(h: &Harness, line: u32) -> u32 {
    h.machine.program.as_ref().and_then(|p| p.first_address_for_line(SourceLoc::new(0, line))).expect("code")
}

/// The centre of the row showing source line `line` (its line number's text).
fn row_pos(h: &Harness, line: u32) -> egui::Pos2 {
    let rect = h.exact_text_rect(&line.to_string()).unwrap_or_else(|| panic!("line {line} is not shown"));
    pos2(rect.right() + 120.0, rect.center().y)
}

/// Run one frame of `h` with `events` on our own clock and return its output.
fn frame_with(
    h: &mut Harness,
    panel: &mut CodeViewPanel,
    size: egui::Vec2,
    events: Vec<egui::Event>,
    time: f64,
) -> egui::FullOutput {
    let ctx = h.ctx.clone();
    let input = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
        time: Some(time),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        let mut cx = h.t.cx();
        cx.stage = Stage::Run;
        panel.ui(ui, &mut cx);
    });
    out.textures_delta.clear();
    out
}

/// Every text painted in `out`.
fn texts(out: &egui::FullOutput) -> Vec<String> {
    let mut found = Vec::new();
    fn walk(shape: &egui::Shape, found: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) => found.push(t.galley.text().to_owned()),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, found)),
            _ => {}
        }
    }
    for c in &out.shapes {
        walk(&c.shape, &mut found);
    }
    found
}

// ---- lines.rs

#[test]
fn parse_splits_labels_mnemonic_operands_and_comment() {
    let p = parse("fact:   addi $sp, $sp, -8   # push frame");
    assert_eq!(p.labels, ["fact"]);
    assert_eq!((p.mnemonic.as_str(), p.operands.as_str()), ("addi", "$sp, $sp, -8"));
    assert_eq!(p.comment, "# push frame");
    // Several labels, and a label on its own.
    let p = parse("a: b:c:  nop");
    assert_eq!((p.labels.as_slice(), p.mnemonic.as_str()), (&["a".to_string(), "b".into(), "c".into()][..], "nop"));
    let p = parse("merge_sorted_halves_into_buffer:");
    assert_eq!((p.labels.len(), p.mnemonic.as_str()), (1, ""));
}

#[test]
fn a_hash_inside_a_string_or_char_is_not_a_comment() {
    let p = parse(r#"msg: .asciiz "a # b \" # c"  # real"#);
    assert_eq!(p.mnemonic, ".asciiz");
    assert_eq!(p.operands, r#""a # b \" # c""#);
    assert_eq!(p.comment, "# real");
    let p = parse("li $a0, '#'   # hash");
    assert_eq!((p.operands.as_str(), p.comment.as_str()), ("$a0, '#'", "# hash"));
    let p = parse(r"li $a0, '\''  # quote");
    assert_eq!((p.operands.as_str(), p.comment.as_str()), (r"$a0, '\''", "# quote"));
    assert_eq!(lines::comment_start("# only"), Some(0));
    assert_eq!(lines::comment_start("\"no # end"), None);
}

#[test]
fn crlf_and_tabs_are_tidied() {
    let p = parse("loop:\tadd\t$t0,\t$t1, $t2\t# sum\tit\r");
    assert_eq!(p.labels, ["loop"]);
    assert_eq!((p.mnemonic.as_str(), p.operands.as_str()), ("add", "$t0, $t1, $t2"));
    assert_eq!(p.comment, "# sum   it");
    assert_eq!(lines::expand_tabs("\tx"), "    x");
}

#[test]
fn directives_macro_calls_and_line_kinds() {
    let src = ".macro print_int(%x)\n  li $v0, 1\n  move $a0, %x\n  syscall\n.end_macro\n\
               .data\nmsg: .asciiz \"hi\"\n.text\nmain: print_int($t0)\n  li $t1, 5\n  addu $t2, $t1, $t1\n\n# end\nend:\n";
    let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
    let sources = Arc::new(SourceSnapshot { files: vec![Some(Arc::from(src))] });
    let mut model = LineModel::new(Arc::new(program), sources);
    let file = model.file(0);
    let line = |n: u32| &file.lines[file.row_of(n).expect("line")];
    assert_eq!(line(1).mn_kind, Some(MnKind::Directive));
    assert_eq!(line(7).kind, LineKind::Directive);
    assert_eq!(line(7).labels, "msg:");
    assert_eq!(line(9).mn_kind, Some(MnKind::Macro));
    assert_eq!(line(9).entries.len(), 3, "the macro call produced three words");
    assert_eq!(line(10).mn_kind, Some(MnKind::Pseudo), "li");
    assert_eq!(line(11).mn_kind, Some(MnKind::Real), "addu");
    assert_eq!(line(12).kind, LineKind::Blank);
    assert_eq!(line(13).kind, LineKind::Comment);
    assert_eq!(line(14).kind, LineKind::LabelOnly);
    assert!(!line(2).has_code(), "a macro body line has no code of its own");
    assert_eq!(file.lines.len(), 14, "the trailing newline adds no row");
    assert_eq!(file.next_code_row(None, true), file.row_of(9));
    assert_eq!(file.next_code_row(file.row_of(11), true), None);
    assert_eq!(file.next_code_row(file.row_of(11), false), file.row_of(10));
    let spans = file.spans(file.row_of(9).unwrap()..file.row_of(11).unwrap() + 1);
    assert_eq!(spans.iter().map(|s| s.entries.len()).collect::<Vec<_>>(), [3, 1, 1]);
}

#[test]
fn without_source_text_rows_come_from_the_statements() {
    let program = sample_program();
    let file = FileLines::build(&program, 0, None, &HashSet::new());
    assert!(file.fallback);
    let numbers: Vec<u32> = file.lines.iter().map(|l| l.loc.line).collect();
    assert_eq!(numbers, [5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 16, 20, 21], "one row per statement");
    let la = &file.lines[file.row_of(6).unwrap()];
    assert_eq!((la.mnemonic.as_str(), la.entries.len(), la.mn_kind), ("la", 2, Some(MnKind::Pseudo)));
    assert_eq!(file.lines[0].labels, "main:", "labels come from the symbols");
    assert_eq!(file.widest_number(), "21");
}

#[test]
fn line_numbers_are_grouped() {
    assert_eq!(lines::line_number(1205), "1,205");
    assert_eq!(lines::line_number(42), "42");
}

// ---- rendering

#[test]
fn renders_without_a_program() {
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    let mut panel = CodeViewPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains(NO_PROGRAM), "{text}");
    assert!(text.contains("CODE"), "the header stays: {text}");
    assert!(!text.contains(EDIT_SOURCE), "nothing to edit yet: {text}");
}

#[test]
fn renders_an_empty_program() {
    let mut program = sample_program();
    program.text.clear();
    let mut h = Harness::new(loaded_machine(program));
    let mut panel = CodeViewPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains("The program has no instructions yet."), "{text}");
}

#[test]
fn shows_the_source_with_the_crumb_and_the_next_line() {
    let mut h = assembled(FACT);
    let mut panel = CodeViewPanel::new();
    step(&mut h, 3);
    let text = h.frames(2, draw(&mut panel));
    for want in ["CODE", "fact.asm", "click the gutter for a breakpoint", EDIT_SOURCE, "fact:", "addi", "# push"] {
        assert!(text.contains(want), "{want:?} in {text}");
    }
    assert!(text.contains("next"), "the current row previews the next step: {text}");
}

#[test]
fn renders_at_every_pc_position_and_keeps_the_focus_line_in_view() {
    let mut h = assembled(FACT);
    let mut panel = CodeViewPanel::new();
    h.frames(1, draw(&mut panel));
    for _ in 0..60 {
        if !matches!(h.machine.status, Status::Ready) {
            break;
        }
        step(&mut h, 1);
        h.frames(1, draw(&mut panel));
        let t = &h.t;
        let scx = StoryCtx {
            machine: &t.machine,
            situation: &t.run_view.situation,
            run_view: &t.run_view,
            breakpoints: &t.breakpoints,
            settings: &t.settings,
        };
        let focus = story::focus_line(&scx).expect("a focus line");
        assert!(h.exact_text_rect(&focus.line.to_string()).is_some(), "line {} in view", focus.line);
    }
    assert!(matches!(h.machine.status, Status::Halted(_)), "the program finished");
    let text = h.frames(1, draw(&mut panel));
    assert!(text.contains("×"), "counts mode once finished: {text}");
}

#[test]
fn a_tall_file_draws_only_the_rows_in_view() {
    let mut src = String::from(".text\nmain:\n");
    for i in 0..1_800 {
        src.push_str(&format!("        addi $t0, $t0, {i}   # line {}\n", i + 3));
    }
    let mut h = assembled(&src);
    let mut panel = CodeViewPanel::new();
    h.frames(2, draw(&mut panel));
    assert!(panel.rows.len() < 40, "{} rows laid out", panel.rows.len());
    // Jump to the end: the rows there are shown with grouped numbers.
    panel.select_loc(Some(SourceLoc::new(0, 1_790)));
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains("1,790"), "{text}");
    assert!(panel.rows.len() < 80, "{} rows laid out", panel.rows.len());
}

#[test]
fn a_missing_file_text_shows_the_statements_with_a_warning() {
    let mut h = Harness::new(loaded_machine(sample_program()));
    let mut panel = CodeViewPanel::new();
    let text = h.frames(2, draw(&mut panel));
    assert!(text.contains("sample.asm could not be read"), "{text}");
    assert!(text.contains(FALLBACK_TEXT), "{text}");
    assert!(text.contains("la"), "{text}");
}

#[test]
fn the_bottom_inset_stays_free() {
    let mut h = assembled(FACT);
    let mut panel = CodeViewPanel::new();
    h.chrome.bottom_inset = 300.0;
    h.frames(2, draw(&mut panel));
    // Rows start above the inset (the last one may be cut by the clip).
    let lowest = (1..=23u32).filter_map(|n| h.exact_text_rect(&n.to_string())).map(|r| r.top()).fold(0.0, f32::max);
    assert!(lowest > 200.0 && lowest < 640.0 - 300.0, "rows stop at the inset: {lowest}");
}

// ---- interactions

#[test]
fn clicking_the_gutter_toggles_a_breakpoint_on_the_line() {
    let mut h = assembled(FACT);
    let mut panel = CodeViewPanel::new();
    h.frames(2, draw(&mut panel));
    let number = h.exact_text_rect("11").expect("line 11");
    h.click_at(pos2(number.left() - 20.0, number.center().y), false, draw(&mut panel));
    assert_eq!(h.actions, [Action::ToggleBreakpointAtLine(SourceLoc::new(0, 11))]);
    assert_eq!(panel.selected_loc(), None, "the gutter does not select");
}

#[test]
fn clicking_a_row_selects_its_line_and_pins_the_inspector() {
    let mut h = assembled(FACT);
    let mut panel = CodeViewPanel::new();
    h.frames(2, draw(&mut panel));
    let pos = row_pos(&h, 9);
    h.click_at(pos, false, draw(&mut panel));
    assert_eq!(panel.selected_loc(), Some(SourceLoc::new(0, 9)));
    assert_eq!(h.nav.inspect_addr, Some(addr_of(&h, 9)));
    // A line without code is selected but inspects nothing.
    h.nav.inspect_addr = None;
    let pos = row_pos(&h, 16);
    h.click_at(pos, false, draw(&mut panel));
    assert_eq!(panel.selected_loc(), Some(SourceLoc::new(0, 16)));
    assert_eq!(h.nav.inspect_addr, None);
}

#[test]
fn double_click_and_edit_source_go_to_the_source() {
    let mut h = assembled(FACT);
    let mut panel = CodeViewPanel::new();
    h.frames(2, draw(&mut panel));
    let pos = row_pos(&h, 12);
    h.click_at(pos, true, draw(&mut panel));
    assert!(h.actions.contains(&Action::GotoSource(SourceLoc::new(0, 12))), "{:?}", h.actions);
    h.actions.clear();
    h.click_text(EDIT_SOURCE, false, draw(&mut panel));
    assert_eq!(h.actions, [Action::GotoSource(SourceLoc::new(0, 12))], "the selected line");
}

#[test]
fn up_down_move_between_lines_with_code_and_enter_inspects() {
    let mut h = assembled(FACT);
    let mut panel = CodeViewPanel::new();
    h.frames(2, draw(&mut panel));
    panel.select_loc(Some(SourceLoc::new(0, 15)));
    h.frames(1, draw(&mut panel));
    let pos = row_pos(&h, 10);
    h.press_key(egui::Key::ArrowDown, pos, draw(&mut panel));
    assert_eq!(panel.selected_loc(), Some(SourceLoc::new(0, 17)), "skips the label-only line 16");
    assert_eq!(h.nav.inspect_addr, Some(addr_of(&h, 17)));
    h.press_key(egui::Key::ArrowUp, pos, draw(&mut panel));
    assert_eq!(panel.selected_loc(), Some(SourceLoc::new(0, 15)));
    h.actions.clear();
    h.press_key(egui::Key::Enter, pos, draw(&mut panel));
    assert_eq!(h.actions, [Action::Focus(Tab::Inspector)]);
    assert_eq!(h.nav.inspect_addr, Some(addr_of(&h, 15)));
}

#[test]
fn select_loc_round_trips_and_reveals_the_row() {
    let mut src = String::from(".text\nmain:\n");
    for i in 0..300 {
        src.push_str(&format!("        addi $t0, $t0, {i}\n"));
    }
    let mut h = assembled(&src);
    let mut panel = CodeViewPanel::new();
    assert_eq!(panel.selected_loc(), None);
    h.frames(2, draw(&mut panel));
    let loc = SourceLoc::new(0, 250);
    panel.select_loc(Some(loc));
    assert_eq!(panel.selected_loc(), Some(loc));
    h.frames(2, draw(&mut panel));
    assert_eq!(panel.selected_loc(), Some(loc), "still selected after drawing");
    assert_eq!(panel.reveal, None, "revealed once");
    assert!(h.exact_text_rect("250").is_some(), "scrolled into view");
    assert!(panel.flash.is_some_and(|(l, _)| l == loc), "and flashed");
    panel.select_loc(None);
    assert_eq!(panel.selected_loc(), None);
}

#[test]
fn a_reveal_waits_for_a_program() {
    let mut h = Harness::new(Machine::new(MachineConfig::default()));
    let mut panel = CodeViewPanel::new();
    let loc = SourceLoc::new(0, 9);
    panel.select_loc(Some(loc));
    h.frames(1, draw(&mut panel));
    assert_eq!(panel.reveal, Some(loc), "nothing to reveal it in yet");
    let src = FACT.to_string();
    let program = mips_core::assemble(&src, &AsmOptions::default()).expect("assembles");
    h.machine.load(Arc::new(program));
    h.run_view.sources = Arc::new(SourceSnapshot { files: vec![Some(Arc::from(src.as_str()))] });
    settle(&mut h);
    h.frames(1, draw(&mut panel));
    assert_eq!((panel.reveal, panel.selected_loc()), (None, Some(loc)));
}

#[test]
fn a_new_program_drops_a_line_without_code() {
    let mut h = assembled(FACT);
    let mut panel = CodeViewPanel::new();
    h.frames(1, draw(&mut panel));
    panel.select_loc(Some(SourceLoc::new(0, 9_999)));
    let program = mips_core::assemble(FACT, &AsmOptions::default()).expect("assembles");
    h.machine.load(Arc::new(program));
    h.frames(1, draw(&mut panel));
    assert_eq!(panel.selected_loc(), None);
}

#[test]
fn a_pending_inspection_passes_through_untouched() {
    let mut h = assembled(FACT);
    let addr = addr_of(&h, 9);
    let mut panel = CodeViewPanel::new();
    h.nav.inspect_addr = Some(addr);
    h.frames(1, draw(&mut panel));
    assert_eq!(h.nav.inspect_addr, Some(addr), "left for the Inspector");
    assert_eq!(panel.selected_loc(), None, "not a selection made here");
}

#[test]
fn show_in_text_reveals_the_line_in_the_run_stage_only() {
    let mut h = assembled(FACT);
    let mut panel = CodeViewPanel::new();
    h.frames(1, draw(&mut panel));
    let addr = addr_of(&h, 21);
    h.nav.text_addr = Some(addr);
    h.frames(1, |ui, cx| panel.ui(ui, cx)); // Write stage: left for the Listing
    assert_eq!(h.nav.text_addr, Some(addr));
    h.frames(1, draw(&mut panel));
    assert_eq!(h.nav.text_addr, None, "consumed in Run");
    assert!(panel.flash.is_some_and(|(l, _)| l == SourceLoc::new(0, 21)));
    assert_eq!(panel.selected_loc(), None, "a reveal does not select");
}

#[test]
fn the_view_follows_the_pc_after_a_stop_but_not_while_paused() {
    let mut src = String::from(".text\nmain:   j far\n");
    for i in 0..200 {
        src.push_str(&format!("        addi $t0, $t0, {i}\n"));
    }
    src.push_str("far:    li $t1, 1\n        li $t2, 2\n");
    let mut h = assembled(&src);
    let mut panel = CodeViewPanel::new();
    h.frames(2, draw(&mut panel));
    assert!(h.exact_text_rect("2").is_some(), "starts at the entry");
    step(&mut h, 1);
    h.frames(2, draw(&mut panel));
    assert!(h.exact_text_rect("203").is_some(), "followed the jump to line 203");
    // A breakpoint toggled while paused changes the snapshot but does not re-follow.
    panel.select_loc(Some(SourceLoc::new(0, 10)));
    h.frames(2, draw(&mut panel));
    h.run_view.snapshot_gen += 1;
    h.frames(2, draw(&mut panel));
    assert!(h.exact_text_rect("10").is_some(), "the user's place is kept");
}

/// Right-click a row and click a menu item; returns the actions.
fn menu_item(line: u32, item: &str) -> (Vec<Action>, Vec<String>) {
    let mut h = assembled(FACT);
    let mut panel = CodeViewPanel::new();
    step(&mut h, 2);
    h.frames(2, draw(&mut panel));
    let pos = row_pos(&h, line);
    let size = egui::vec2(840.0, 640.0);
    let mut t = 100.0;
    let mut tick = |h: &mut Harness, panel: &mut CodeViewPanel, events: Vec<egui::Event>| {
        t += 0.1;
        frame_with(h, panel, size, events, t)
    };
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Secondary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    tick(&mut h, &mut panel, vec![egui::Event::PointerMoved(pos)]);
    tick(&mut h, &mut panel, vec![button(pos, true)]);
    tick(&mut h, &mut panel, vec![button(pos, false)]);
    let out = tick(&mut h, &mut panel, vec![]);
    let shown = texts(&out);
    let target = out
        .shapes
        .iter()
        .find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == item => Some(t.visual_bounding_rect().center()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no menu item {item:?} in {shown:?}"));
    let primary = |pressed| egui::Event::PointerButton {
        pos: target,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    tick(&mut h, &mut panel, vec![egui::Event::PointerMoved(target)]);
    tick(&mut h, &mut panel, vec![primary(true)]);
    tick(&mut h, &mut panel, vec![primary(false)]);
    tick(&mut h, &mut panel, vec![]);
    let mut actions = h.actions.clone();
    if item == "Inspect this instruction" {
        assert_eq!(h.nav.inspect_addr, Some(addr_of(&h, line)));
        actions.push(Action::ShowInMemory(u32::MAX)); // marker: the pin was checked
    }
    (actions, shown)
}

#[test]
fn the_code_row_menu_has_the_listing_items_and_show_in_pipeline() {
    let h = assembled(FACT);
    let sw = addr_of(&h, 9);
    let (actions, shown) = menu_item(9, "Show in Memory");
    assert_eq!(actions, [Action::ShowInMemory(sw)]);
    let title = format!("{sw:#010x}  sw $ra, 4($sp)");
    assert!(shown.contains(&title), "{title:?} in {shown:?}");
    for item in [
        "Inspect this instruction",
        "Set breakpoint",
        "F9",
        "Run to here",
        "Go to source line 9",
        "Reference: sw",
        "Copy address",
        "Copy machine code",
        "Copy basic instruction",
        "Copy source",
        "Show in Pipeline",
    ] {
        assert!(shown.iter().any(|s| s == item), "{item:?} in {shown:?}");
    }
    assert_eq!(menu_item(9, "Set breakpoint").0, [Action::ToggleBreakpoint(sw)]);
    assert_eq!(menu_item(9, "Run to here").0, [Action::RunTo(sw)]);
    assert_eq!(menu_item(9, "Go to source line 9").0, [Action::GotoSource(SourceLoc::new(0, 9))]);
    assert_eq!(
        menu_item(9, "Reference: sw").0,
        [Action::ShowReference(RefTarget::Instruction(mips_core::isa::Op::Sw))]
    );
    assert_eq!(
        menu_item(9, "Inspect this instruction").0,
        [Action::Focus(Tab::Inspector), Action::ShowInMemory(u32::MAX)]
    );
    // Line 3 ran (two steps were taken): Show in Pipeline is enabled there.
    let li = addr_of(&h, 3);
    assert_eq!(menu_item(3, "Show in Pipeline").0, [Action::ShowInPipeline(li)]);
    // Line 9 has not run: the item is greyed and does nothing.
    assert_eq!(menu_item(9, "Show in Pipeline").0, []);
}

#[test]
fn a_line_without_code_offers_only_the_source_items() {
    let (actions, shown) = menu_item(16, "Go to source line 16");
    assert_eq!(actions, [Action::GotoSource(SourceLoc::new(0, 16))]);
    assert!(shown.iter().any(|s| s == "Copy source"), "{shown:?}");
    for absent in ["Inspect this instruction", "Run to here", "Show in Memory", "Show in Pipeline"] {
        assert!(!shown.iter().any(|s| s == absent), "{absent:?} not in {shown:?}");
    }
}

// ---- themes and glyphs

#[test]
fn every_state_is_readable_in_three_themes() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = assembled(FACT);
        let defaults = Settings::default();
        appearance::apply(&h.ctx, StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size });
        let mut panel = CodeViewPanel::new();
        let size = egui::vec2(820.0, 520.0);
        // Paused with a breakpoint, a selected line and a disabled breakpoint.
        let (on, off) = (addr_of(&h, 12), addr_of(&h, 13));
        h.machine.breakpoints.insert(on);
        h.breakpoints.disabled_addrs.insert(off);
        step(&mut h, 4);
        panel.select_loc(Some(SourceLoc::new(0, 10)));
        for _ in 0..2 {
            frame_with(&mut h, &mut panel, size, vec![], 1.0);
        }
        let out = frame_with(&mut h, &mut panel, size, vec![], 9.0);
        audit::assert_readable(&h.ctx, &out);
        // Running at the label line `fact:` (the run row in Light is `field`).
        let mut running = assembled(FACT);
        appearance::apply(&running.ctx, StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size });
        step(&mut running, 2);
        running.run_view.live = true;
        running.run_view.situation.phase = Phase::Running { goal: None, sleeping: None };
        let mut panel3 = CodeViewPanel::new();
        frame_with(&mut running, &mut panel3, size, vec![], 1.0);
        let out = frame_with(&mut running, &mut panel3, size, vec![], 2.0);
        assert!(texts(&out).iter().any(|t| t.contains("running")), "{:?}", texts(&out));
        audit::assert_readable(&running.ctx, &out);
        // Finished (counts mode and the ok banner).
        while matches!(h.machine.status, Status::Ready) {
            h.machine.step();
        }
        settle(&mut h);
        let out = frame_with(&mut h, &mut panel, size, vec![], 10.0);
        audit::assert_readable(&h.ctx, &out);
        // Stopped by an exception (bad and warn rows, the error banner).
        let mut h2 = assembled(&FACT.replace("addi $sp, $sp, -8", "addi $sp, $sp, -6"));
        appearance::apply(&h2.ctx, StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size });
        while matches!(h2.machine.status, Status::Ready) {
            h2.machine.step();
        }
        settle(&mut h2);
        let mut panel2 = CodeViewPanel::new();
        frame_with(&mut h2, &mut panel2, size, vec![], 1.0);
        let out = frame_with(&mut h2, &mut panel2, size, vec![], 2.0);
        let shown = texts(&out).join("\n");
        assert!(shown.contains("not a multiple of 4"), "{shown}");
        audit::assert_readable(&h2.ctx, &out);
    }
}

#[test]
fn phosphor_inverts_the_current_row() {
    let p = crate::theme::PHOSPHOR;
    let ink = p.cur_ink.expect("phosphor inverts");
    let i = paint::inks(&p, RowKind::Cur, true, Some(MnKind::Real));
    assert_eq!([i.number, i.label, i.mnemonic, i.operands, i.comment, i.hint], [ink; 6]);
    let l = crate::theme::LIGHT;
    let normal = paint::inks(&l, RowKind::Normal, false, Some(MnKind::Pseudo));
    assert_eq!((normal.number, normal.comment, normal.mnemonic), (l.faint, l.faint, l.syn.pseudo));
    let warn = paint::inks(&l, RowKind::Warn, true, None);
    assert_eq!((warn.number, warn.comment, warn.hint), (l.muted, l.muted, l.warn), "faint turns muted on tints");
}

#[test]
fn every_text_glyph_renders() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    let sans = [GUTTER_HINT, EDIT_SOURCE, NO_PROGRAM, NO_INSTRUCTIONS, FALLBACK_TEXT, "… and 3 more words"];
    let mono = ["0x00400050  beq $t0, $zero, recurse", "1,205", "fact:", "(not an instruction)"];
    let check = |family: &egui::FontFamily, text: &str| {
        let missing: Vec<char> = crate::wb::text::missing_glyphs(&ctx, family, text)
            .into_iter()
            .filter(|c| crate::wb::icons::glyph_icon(*c).is_none())
            .collect();
        assert!(missing.is_empty(), "{text:?} needs {missing:?}");
    };
    for s in sans {
        check(&egui::FontFamily::Proportional, s);
    }
    for s in mono {
        check(&egui::FontFamily::Monospace, s);
    }
}

/// R51: at the 1440 board's 820 px dock the handler crumb is drawn in full;
/// the gutter hint makes way for it. A short crumb keeps the hint.
#[test]
fn a_long_crumb_drops_the_gutter_hint_before_it_is_cut() {
    let long = "traps.asm · ⚡ exception handler (.ktext) ▸ line 70 · from add on line 18 · pass 2";
    for (crumb, tail, hint_shown) in [(long, "pass 2", false), ("fact.asm · main ▸ line 4", "line 4", true)] {
        let mut h = assembled(FACT);
        let mut panel = CodeViewPanel::new();
        let _ = frame_with(&mut h, &mut panel, vec2(820.0, 400.0), Vec::new(), 1.0);
        let ctx = h.ctx.clone();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(820.0, 400.0))),
            time: Some(2.0),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            let mut cx = h.t.cx();
            cx.stage = Stage::Run;
            let full = ui.max_rect();
            panel.header(ui, full, Some(SourceLoc::new(0, 4)), crumb, &mut cx);
        });
        out.textures_delta.clear();
        let painted = texts(&out).join("|");
        assert!(!painted.contains('…'), "{crumb:?} is cut: {painted}");
        assert!(painted.contains(tail), "{painted}");
        assert_eq!(painted.contains(GUTTER_HINT.trim_end_matches(" · ")), hint_shown, "{painted}");
        assert!(painted.contains(EDIT_SOURCE), "the link stays: {painted}");
    }
}

/// R89: in a narrow dock with large text (960 × 600 at 24 pt) the
/// annotations are cut or dropped, never painted over the operands: no two
/// texts of a row overlap.
#[test]
fn annotations_never_overlap_the_operands_in_a_narrow_dock() {
    for (text, width) in [(24.0, 530.0), (24.0, 420.0), (14.0, 380.0), (14.0, 530.0)] {
        let mut h = assembled(FACT);
        appearance::apply(&h.ctx, StyleKey { theme: ThemeChoice::Light, body: text, mono: text });
        step(&mut h, 9);
        let mut panel = CodeViewPanel::new();
        let size = vec2(width, 600.0);
        let mut out = frame_with(&mut h, &mut panel, size, Vec::new(), 1.0);
        for i in 0..2 {
            out = frame_with(&mut h, &mut panel, size, Vec::new(), 2.0 + f64::from(i));
        }
        let mut runs: Vec<(String, Rect)> = Vec::new();
        for c in &out.shapes {
            if let egui::Shape::Text(t) = &c.shape {
                runs.push((t.galley.text().to_owned(), t.visual_bounding_rect()));
            }
        }
        assert!(runs.iter().any(|(t, _)| t.contains("$sp")), "{text} pt, {width}: rows painted");
        for (i, (a, ra)) in runs.iter().enumerate() {
            for (b, rb) in &runs[i + 1..] {
                let same_row = (ra.center().y - rb.center().y).abs() < 2.0;
                let overlap = ra.intersect(*rb);
                assert!(
                    !same_row || overlap.width() <= 0.5,
                    "{text} pt, {width} px: {a:?} {ra:?} overlaps {b:?} {rb:?}"
                );
            }
        }
    }
}

// ---- shots (PLAN §0 rule 14)

/// Shots of the WbRun boards, rendered from the real app to `target/shots/r_code/`:
///
/// * `paused_*`: `1-wb/WbRun.png`, `2-system/SysRunDark.png`, `SysRunPhosphor.png`.
/// * `running`, `breakpoint`, `exception`, `exited`, `rewound`, `input`: `3-states/WbRun*.png`.
/// * `handler`, `histstart`: `4-more/WbRunHandler.png`, `WbRunHistStart.png`.
/// * `exception_dark`, `exception_phosphor`: `3-states/WbRunException.png` in the other themes.
/// * `narrow_1280`, `narrow_1024`: `2-system/SysNarrow1280.png`, `SysNarrow1024.png`.
///
/// Run them one at a time (R24):
/// `cargo test -p mips-gui --lib -- --ignored shots_r_code_ --test-threads=1`.
mod shots {
    use super::*;
    use crate::shots::{Shot, out_dir};
    use eframe::egui::{Key, Modifiers};

    const THEMES: [(ThemeChoice, &str); 3] =
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")];

    /// `example` assembled (F3) and shown in Run, in `theme`, at `width` × `height`.
    fn run_stage(theme: ThemeChoice, example: &str, width: f32, height: f32) -> Shot {
        let mut shot = Shot::new(width, height);
        shot.app(|app| app.settings.set_theme_choice(theme)).example(example).key(Key::F3, Modifiers::NONE);
        shot.app(|app| app.workbench.switch(crate::workbench::Stage::Run));
        shot
    }

    fn steps(shot: &mut Shot, n: usize) {
        for _ in 0..n {
            shot.key(Key::F7, Modifiers::NONE);
        }
    }

    fn line_addr(app: &crate::app::MipsApp, line: u32) -> u32 {
        app.machine.program.as_ref().and_then(|p| p.first_address_for_line(SourceLoc::new(0, line))).expect("code")
    }

    fn save(shot: &mut Shot, name: &str) {
        shot.save(out_dir("r_code").join(format!("{name}.png")));
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_code_ --test-threads=1`"]
    fn shots_r_code_paused() {
        for (theme, name) in THEMES {
            let mut shot = run_stage(theme, "factorial.asm", 1440.0, 900.0);
            // A breakpoint on a line in view (line 50, a `syscall` above the current row), as on the boards.
            shot.app(|app| {
                let bp = line_addr(app, 50);
                app.actions.push(Action::ToggleBreakpoint(bp));
            });
            steps(&mut shot, 52);
            save(&mut shot, &format!("paused_{name}"));
        }
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_code_ --test-threads=1`"]
    fn shots_r_code_states() {
        let theme = ThemeChoice::Light;
        // Running at 30/s.
        let mut shot = run_stage(theme, "factorial.asm", 1440.0, 900.0);
        shot.app(|app| {
            app.settings.run_speed = 30;
            app.actions.push(Action::Run);
        });
        shot.frames(20);
        save(&mut shot, "running");
        // Paused at a breakpoint (third hit).
        let mut shot = run_stage(theme, "factorial.asm", 1440.0, 900.0);
        shot.app(|app| {
            app.settings.run_speed = 0;
            let bp = line_addr(app, 89);
            app.actions.push(Action::ToggleBreakpoint(bp));
        });
        for _ in 0..3 {
            shot.key(Key::F5, Modifiers::NONE);
        }
        save(&mut shot, "breakpoint");
        // Stopped by an exception (misaligned store).
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app| {
            app.doc.text = app.doc.text.replacen("addi    $sp, $sp, -8 ", "addi    $sp, $sp, -6 ", 1);
            app.doc.mark_edited();
            app.settings.run_speed = 0;
        });
        shot.key(Key::F3, Modifiers::NONE).app(|app| app.workbench.switch(crate::workbench::Stage::Run));
        shot.key(Key::F5, Modifiers::NONE);
        save(&mut shot, "exception");
        // Finished: counts mode.
        let mut shot = run_stage(theme, "factorial.asm", 1440.0, 900.0);
        shot.app(|app| app.settings.run_speed = 0).key(Key::F5, Modifiers::NONE);
        save(&mut shot, "exited");
        // Rewound to step 40 of 52.
        let mut shot = run_stage(theme, "factorial.asm", 1440.0, 900.0);
        steps(&mut shot, 52);
        shot.app(|app| app.actions.push(Action::RewindTo(40)));
        save(&mut shot, "rewound");
        // Waiting for input.
        let mut shot = run_stage(theme, "read_input.asm", 1440.0, 900.0);
        shot.app(|app| app.settings.run_speed = 0).key(Key::F5, Modifiers::NONE);
        save(&mut shot, "input");
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_code_ --test-threads=1`"]
    fn shots_r_code_more_states() {
        let theme = ThemeChoice::Light;
        // Just reset, Back pressed: nothing to undo.
        let mut shot = run_stage(theme, "factorial.asm", 1440.0, 900.0);
        shot.key(Key::F8, Modifiers::NONE);
        save(&mut shot, "histstart");
        // An exception handler at work.
        let mut shot = run_stage(theme, "exception_handler.asm", 1440.0, 900.0);
        shot.app(|app| {
            let handler = mips_core::layout::EXCEPTION_HANDLER;
            app.actions.push(Action::ToggleBreakpoint(handler));
            app.settings.run_speed = 0;
        })
        .key(Key::F5, Modifiers::NONE);
        save(&mut shot, "handler");
        // Selected row and the dark/phosphor exception.
        for (theme, name) in [(ThemeChoice::Dark, "exception_dark"), (ThemeChoice::Phosphor, "exception_phosphor")] {
            let mut shot = Shot::new(1440.0, 900.0);
            shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm").app(|app| {
                app.doc.text = app.doc.text.replacen("addi    $sp, $sp, -8 ", "addi    $sp, $sp, -6 ", 1);
                app.doc.mark_edited();
                app.settings.run_speed = 0;
            });
            shot.key(Key::F3, Modifiers::NONE).app(|app| app.workbench.switch(crate::workbench::Stage::Run));
            shot.key(Key::F5, Modifiers::NONE);
            save(&mut shot, name);
        }
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_r_code_ --test-threads=1`"]
    fn shots_r_code_narrow() {
        for (width, height, name) in [(1280.0, 800.0, "narrow_1280"), (1024.0, 768.0, "narrow_1024")] {
            let mut shot = run_stage(ThemeChoice::Light, "factorial.asm", width, height);
            steps(&mut shot, 52);
            shot.app(|app| {
                let line = SourceLoc::new(0, 81);
                app.panels.code_view.select_loc(Some(line));
            });
            save(&mut shot, name);
        }
    }
}
