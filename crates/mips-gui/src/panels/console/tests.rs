//! Console tests: the tab-bar actions and their notes, wrapped output with
//! control tokens and folding, placeholders, the trimmed strip, the footer
//! texts, the input bar's states, typing, pasting (field + held lines, the
//! same submitted block as before), Load input… and Save…, the drawer
//! summary, three themes through the readability audit, and the glyphs of
//! every string.

use super::*;
use crate::panels::reference::test_support::{Harness, key, text};
use crate::panels::testing::paint::Harness as PaintHarness;
use crate::panels::testing::{TestCtx, audit};
use crate::run_state::ExceptionInfo;
use crate::settings::{Settings, ThemeChoice};
use mips_core::{AsmOptions, ExceptionCause, IoRequest, MachineConfig, RuntimeError};
use std::sync::Arc;

/// Draw the panel only.
fn draw(p: &mut ConsolePanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
    move |ui, cx| p.ui(ui, cx)
}

/// Draw the tab-bar accessory in a 36 px strip at the top, the panel below.
fn draw_all(p: &mut ConsolePanel) -> impl FnMut(&mut Ui, &mut PanelCtx) + '_ {
    move |ui, cx| {
        let (top, rest) = ui.max_rect().split_top_bottom_at_y(36.0);
        let mut bar = ui.new_child(UiBuilder::new().max_rect(top).layout(Layout::right_to_left(Align::Center)));
        p.tab_bar_accessory(&mut bar, cx);
        let mut body = ui.new_child(UiBuilder::new().max_rect(rest));
        p.ui(&mut body, cx);
    }
}

fn paste(s: &str) -> egui::Event {
    egui::Event::Paste(s.to_string())
}

/// Focus the input line, as a click would.
fn focus(h: &mut Harness, p: &mut ConsolePanel) {
    h.frame(Vec::new(), |ui, cx| {
        ui.memory_mut(|m| m.request_focus(ConsolePanel::input_id()));
        p.ui(ui, cx);
    });
}

/// The notes the panel pushed.
fn notes(actions: &[Action]) -> Vec<(NoteKind, String)> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Note(k, t) => Some((*k, t.clone())),
            _ => None,
        })
        .collect()
}

fn loaded(src: &str) -> Machine {
    let program = mips_core::assemble(src, &AsmOptions::default()).expect("assembles");
    let mut machine = Machine::new(MachineConfig::default());
    machine.load(Arc::new(program));
    machine
}

#[test]
fn renders_empty_huge_and_cleared_output() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.frames(2, draw(&mut p));
    for i in 0..20_000 {
        h.machine.console.print(&format!("line {i}\tvalue\n"));
    }
    h.machine.console.print(&"x".repeat(50_000));
    h.frames(2, draw(&mut p));
    assert!(p.lines.row_count() > 20_000);
    h.machine.console.clear();
    h.frames(1, draw(&mut p));
    assert_eq!(p.lines.row_count(), 1);
}

#[test]
fn stepping_back_over_output_does_not_rescan_it() {
    let mut h = Harness::new();
    h.machine.status = Status::Ready;
    let mut p = ConsolePanel::new();
    for i in 0..100_000 {
        h.machine.console.print(&format!("output line {i}\n"));
    }
    h.frames(1, draw(&mut p));
    let (rebuilds, scanned) = (p.lines.rebuilds(), p.lines.scanned());
    // What step-back does to the console: shorten it to an earlier length.
    for _ in 0..50 {
        let len = h.machine.console.len();
        let cut = h.machine.console.text()[..len - 1].rfind('\n').map_or(0, |i| i + 1);
        h.machine.console.truncate(cut);
        h.frames(1, draw(&mut p));
    }
    assert_eq!(p.lines.rebuilds(), rebuilds);
    assert!(p.lines.scanned() - scanned < 5_000, "{} bytes scanned", p.lines.scanned() - scanned);
    assert_eq!(p.lines.row_count(), 100_000 - 50 + 1);
}

#[test]
fn long_lines_wrap_at_the_panel_width() {
    let mut h = Harness::new();
    h.machine.status = Status::Ready;
    let mut p = ConsolePanel::new();
    let fib = (0..60).map(|i| i.to_string()).collect::<Vec<_>>().join(" ");
    h.machine.console.print(&format!("row 4997: {fib} (one print_string with no newline)"));
    h.frames(2, draw(&mut p));
    let cols = p.lines.wrap_columns().expect("the console wraps");
    // 1000 px wide, 12 px padding each side, about 8.5 px per column.
    assert!((80..140).contains(&cols), "{cols} columns");
    assert!(p.lines.row_count() >= 2, "the long line wraps");
    let painted = h.painted();
    assert!(painted.contains("row 4997: 0 1 2"), "{painted}");
    assert!(painted.contains("print_string with no newline)"), "{painted}");
    // A narrower panel wraps into more rows.
    let rows = p.lines.row_count();
    h.screen = egui::vec2(400.0, 700.0);
    h.frames(2, draw(&mut p));
    assert!(p.lines.row_count() > rows);
    assert!(p.lines.wrap_columns().unwrap() < cols);
}

#[test]
fn control_characters_are_painted_as_tokens() {
    let mut h = Harness::new();
    h.machine.status = Status::Ready;
    let mut p = ConsolePanel::new();
    h.machine.console.print("Unprintable bytes are shown as boxes: Name: Ana\0\u{7}é ✓\nesc \u{1b}[0m and \u{2}\n");
    h.frames(2, draw(&mut p));
    let painted = h.painted();
    for t in ["Name: Ana", "NUL", "BEL", "ESC", "0x02", "[0m and "] {
        assert!(h.texts.iter().any(|x| x.contains(t)), "{t} in {painted}");
    }
    assert!(!painted.contains('\0') && !painted.contains('\u{7}'));
}

#[test]
fn identical_rows_fold_and_a_click_expands_them() {
    let mut machine = Machine::new(MachineConfig::default());
    machine.status = Status::Ready;
    machine.console.print(&"Overflow caught!\n".repeat(1_000));
    let mut h = PaintHarness::new(machine).with_screen_size(824.0, 196.0);
    let mut p = ConsolePanel::new();
    let painted = h.frames(2, draw(&mut p));
    assert!(painted.contains("the same line 996 more times"), "{painted}");
    assert_eq!(painted.matches("Overflow caught!").count(), 4, "{painted}");
    h.click_text("the same line 996 more times", false, draw(&mut p));
    let painted = h.frames(2, draw(&mut p));
    assert!(!painted.contains("more times"), "expanded: {painted}");
}

#[test]
fn placeholders_follow_the_program_state() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.frames(2, draw(&mut p));
    assert!(h.painted().contains(EMPTY_IDLE), "{}", h.painted());
    h.machine.status = Status::Ready;
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains(EMPTY_FRESH));
    h.machine.stats.instructions = 12;
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains(EMPTY_RAN));
    // Everything printed was dropped.
    h.machine.console.set_limit(64);
    h.machine.console.print(&"x".repeat(100));
    let end = h.machine.console.len();
    h.machine.console.discard_before(end);
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains(EMPTY_DROPPED), "{}", h.painted());
}

#[test]
fn trimmed_output_shows_the_strip() {
    let mut h = Harness::new();
    h.machine.status = Status::Ready;
    h.machine.console.set_limit(400);
    for i in 0..500 {
        h.machine.console.print(&format!("row {i}\n"));
    }
    assert!(h.machine.console.dropped_lines() > 0);
    let mut p = ConsolePanel::new();
    h.frames(2, draw(&mut p));
    let painted = h.painted();
    let lines = group_thousands(h.machine.console.dropped_lines());
    assert!(painted.contains(&format!("{lines} earlier lines trimmed (keeping the newest 4 MiB) · ")), "{painted}");
    assert!(painted.contains(SAVE_OUTPUT) && painted.contains(" saves the rest"), "{painted}");
    assert!(painted.contains("row 499"));
}

#[test]
fn the_tab_bar_carries_the_actions_and_live() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.frames(2, draw_all(&mut p));
    for t in ["Load input…", "Copy", "Save…", "Clear"] {
        assert!(h.texts.iter().any(|x| x == t), "{t} in {}", h.painted());
    }
    assert!(!h.painted().contains("LIVE"));
    // No in-panel toolbar any more: the size moved into the tooltips.
    assert!(!h.painted().contains("bytes"));
    h.run.running = true;
    h.machine.status = Status::Ready;
    h.frames(2, draw_all(&mut p));
    assert!(h.painted().contains("LIVE"), "{}", h.painted());
    // When the tab bar has no room, the same buttons form a row in the panel.
    h.run.running = false;
    h.chrome.accessory_hidden = true;
    h.frames(2, draw(&mut p));
    for t in ["Load input…", "Copy", "Save…", "Clear"] {
        assert!(h.texts.iter().any(|x| x == t), "{t} in {}", h.painted());
    }
    assert_eq!(size_label(&h.machine.console), "0 lines · 0 bytes of output");
    h.machine.console.print("a\nbc\nd");
    assert_eq!(size_label(&h.machine.console), "3 lines · 6 bytes of output");
}

#[test]
fn invalid_integers_are_rejected_and_valid_ones_submitted() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
    // The input is focused when the read becomes pending.
    h.frames(2, draw(&mut p));
    assert!(h.painted().contains("read_int") && h.painted().contains(input::NOTE_WAITING), "{}", h.painted());
    h.frame(vec![text("12abc")], draw(&mut p));
    h.frame(vec![key(Key::Enter)], draw(&mut p));
    assert!(p.error.as_ref().is_some_and(|e| e.long.contains("not an integer")), "{:?}", p.error);
    assert!(h.actions.is_empty());
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains("Not a whole number — try 42 or -7"), "{}", h.painted());
    // Still focused: fix the typo and submit.
    for _ in 0..3 {
        h.frame(vec![key(Key::Backspace)], draw(&mut p));
    }
    assert!(p.error.is_none(), "editing clears the error");
    h.frame(vec![key(Key::Enter)], draw(&mut p));
    assert_eq!(h.actions, vec![Action::SubmitInput("12".into())]);
    assert!(p.error.is_none());
    assert!(p.input.is_empty());
}

#[test]
fn read_char_sends_each_key_immediately() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::WaitingForInput(IoRequest::ReadChar);
    h.frames(2, draw(&mut p));
    assert!(h.painted().contains(input::HINT_CHAR) && h.painted().contains(input::NOTE_CHAR));
    h.frame(vec![text("ab")], draw(&mut p));
    assert_eq!(h.actions, vec![Action::SubmitInput("a".into())]);
    assert_eq!(p.input, "b");
    // Enter on an empty line sends a newline character.
    p.input.clear();
    h.actions.clear();
    h.frame(vec![key(Key::Enter)], draw(&mut p));
    assert_eq!(h.actions, vec![Action::SubmitInput("\n".into())]);
}

#[test]
fn queued_input_is_noted_and_refreshed() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::Ready;
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains(input::NOTE_NOTHING));
    h.machine.input.push("5\n");
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains("queued · 1 line waiting for the next read"), "{}", h.painted());
    assert_eq!(p.buffered.as_ref().unwrap().1, "5↵");
    // Discarded, then other input of the same length.
    h.machine.input.clear();
    h.frames(1, draw(&mut p));
    h.machine.input.push("7\n");
    h.frames(1, draw(&mut p));
    assert_eq!(p.buffered.as_ref().unwrap().1, "7↵");
    // A long buffer: its start, and every line counted.
    h.machine.input.push(&"x\n".repeat(10_000));
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains("queued · 10,001 lines waiting"), "{}", h.painted());
    assert!(p.buffered.as_ref().unwrap().1.ends_with('…'));
}

#[test]
fn the_queued_note_opens_a_popover_that_discards() {
    let mut machine = Machine::new(MachineConfig::default());
    machine.status = Status::Ready;
    machine.input.push("10\n");
    let mut h = PaintHarness::new(machine).with_screen_size(824.0, 300.0);
    let mut p = ConsolePanel::new();
    h.frames(2, draw(&mut p));
    h.click_text("queued · 1 line", false, draw(&mut p));
    let painted = h.frames(1, draw(&mut p));
    assert!(painted.contains("Typed ahead, not read yet: 1 line"), "{painted}");
    h.click_text("Discard queued input", false, draw(&mut p));
    assert!(h.machine.input.is_empty());
}

#[test]
fn the_bar_tells_how_the_program_waits() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::WaitingForInput(IoRequest::ReadString { max_len: 20 });
    h.frames(2, draw(&mut p));
    assert!(h.painted().contains("Enter sends · up to 19 chars ($a1 = 20 incl. NUL)"), "{}", h.painted());
    h.frame(vec![text("Ana María Gómez-López")], draw(&mut p));
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains("21 chars · only 19 fit ($a1 = 20 incl. NUL) — the rest is cut"), "{}", h.painted());
    // A dialog waits elsewhere.
    h.machine.status = Status::WaitingForInput(IoRequest::Confirm { message: "Go on?".into() });
    h.frames(2, draw(&mut p));
    assert!(h.painted().contains(input::NOTE_DIALOG));
    // Sleeping and stepping over.
    h.machine.status = Status::Ready;
    h.t.run_view.sleep_left = Some(std::time::Duration::from_millis(312));
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains("program is sleeping (syscall 32) · 312 ms left"), "{}", h.painted());
    h.t.run_view.sleep_left = None;
    // Not loaded / finished / stopped: the field says why.
    for (status, hint) in [
        (Status::Idle, input::HINT_NO_PROGRAM),
        (Status::Halted(Halt::Exited { code: 0 }), input::HINT_FINISHED),
        (
            Status::Halted(Halt::Error(RuntimeError { pc: 0, cause: None, bad_addr: None, message: "x".into() })),
            input::HINT_STOPPED,
        ),
    ] {
        h.machine.status = status;
        h.frames(1, draw(&mut p));
        assert!(h.painted().contains(hint), "{hint}: {}", h.painted());
        assert!(h.painted().contains("Input"));
    }
}

#[test]
fn type_ahead_while_running_is_not_validated() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::Ready;
    h.machine.input.push("12\n");
    h.frames(1, draw(&mut p));
    p.input = "hello".into();
    focus(&mut h, &mut p);
    h.frame(vec![key(Key::Enter)], draw(&mut p));
    assert_eq!(h.actions, vec![Action::SubmitInput("hello".into())]);
}

#[test]
fn pasting_several_lines_holds_the_rest_for_later_reads() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
    h.frames(2, draw(&mut p));
    // Windows line ends; the trailing line break adds no empty line. The
    // first line goes into the field, the others wait.
    h.frame(vec![paste("2\r\n3\r\n4\r\n5\r\n")], draw(&mut p));
    assert!(h.actions.is_empty());
    assert_eq!((p.input.as_str(), p.queue.clone()), ("2", vec!["3".to_string(), "4".into(), "5".into()]));
    h.frames(1, draw(&mut p));
    assert!(h.painted().contains("pasted 4 lines · 3, 4, 5 queued for later reads"), "{}", h.painted());
    // Enter sends the same block as before (one submission, every line).
    h.frame(vec![key(Key::Enter)], draw(&mut p));
    assert_eq!(h.actions, vec![Action::SubmitInput("2\n3\n4\n5".into())]);
    assert_eq!(
        h.actions[0],
        Action::SubmitInput(block_submission(InputMode::Int, "2\r\n3\r\n4\r\n5\r\n").unwrap().text)
    );
    assert_eq!(files::input_for_request(Some(&IoRequest::ReadInt), "2\n3\n4\n5"), "2\n3\n4\n5\n");
    assert!(p.queue.is_empty() && p.input.is_empty());

    // What was already typed joins the first pasted line.
    h.actions.clear();
    h.frame(vec![text("1")], draw(&mut p));
    h.frame(vec![paste("2\n7")], draw(&mut p));
    assert_eq!((p.input.as_str(), p.queue.len()), ("12", 1));
    h.frame(vec![key(Key::Enter)], draw(&mut p));
    assert_eq!(h.actions, vec![Action::SubmitInput("12\n7".into())]);

    // An invalid first line shows the error and sends nothing; Esc drops the
    // held lines and keeps the field.
    h.actions.clear();
    h.frame(vec![paste("abc\n4\n")], draw(&mut p));
    assert!(
        p.error.as_ref().is_some_and(|e| e.long.starts_with("The first pasted line") && e.long.contains("integer"))
    );
    h.frame(vec![key(Key::Enter)], draw(&mut p));
    assert!(h.actions.is_empty());
    h.frame(vec![key(Key::Escape)], draw(&mut p));
    assert!(p.queue.is_empty());
    assert_eq!(p.input, "abc");
    // A single-line paste is ordinary typing.
    h.frame(vec![key(Key::Escape)], draw(&mut p));
    focus(&mut h, &mut p);
    p.input.clear();
    h.frame(vec![paste("8")], draw(&mut p));
    assert!(h.actions.is_empty());
    assert_eq!(p.input, "8");
}

#[test]
fn pasting_while_nothing_waits_sends_at_once() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::Ready;
    h.frames(1, draw(&mut p));
    focus(&mut h, &mut p);
    h.frame(vec![paste("5\n3\n")], draw(&mut p));
    assert_eq!(h.actions, vec![Action::SubmitInput("5\n3".into())]);
    assert!(p.queue.is_empty());
}

#[test]
fn pasting_while_read_char_waits_queues_the_characters_and_newlines() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::WaitingForInput(IoRequest::ReadChar);
    h.frames(2, draw(&mut p));
    h.frame(vec![paste("ab\ncd")], draw(&mut p));
    assert_eq!(h.actions, vec![Action::SubmitInput("ab\ncd\n".into())]);
    assert_eq!(files::input_for_request(Some(&IoRequest::ReadChar), "ab\ncd\n"), "ab\ncd\n");
}

#[test]
fn block_submissions() {
    let ok = |mode, s: &str| block_submission(mode, s).unwrap();
    assert_eq!(ok(InputMode::TypeAhead, "a\nb"), BlockSubmission { text: "a\nb".into(), lines: 2 });
    assert_eq!(ok(InputMode::Str { max_len: 10 }, "a\r\n\r\nb\r"), BlockSubmission { text: "a\n\nb".into(), lines: 3 });
    assert_eq!(ok(InputMode::Char, "x\n"), BlockSubmission { text: "x\n".into(), lines: 1 });
    assert_eq!(ok(InputMode::Float, "1.5\nnot checked"), BlockSubmission { text: "1.5\nnot checked".into(), lines: 2 });
    assert!(block_submission(InputMode::Double, "x\n1").unwrap_err().long.contains("not a number"));
    assert_eq!(insert_at_char("aé|b", Some(2), "X"), "aéX|b");
    assert_eq!(insert_at_char("ab", None, "X"), "abX");
    assert_eq!(insert_at_char("ab", Some(9), "X"), "abX");
    assert_eq!(truncate_chars("abcdef", 3), "abc…");
    assert_eq!(truncate_chars("ab", 3), "ab");
}

fn temp_dir(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mips-gui-console-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn loading_an_input_file_queues_its_lines() {
    let dir = temp_dir("load");
    let path = dir.join("input.txt");
    std::fs::write(&path, b"\xEF\xBB\xBF7\r\n35\r\nAda Lovelace\r\n").unwrap();
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
    h.frames(1, draw(&mut p));
    h.frame(Vec::new(), |_, cx| p.load_input(cx, &path));
    assert_eq!(h.actions[0], Action::SubmitInput("7\n35\nAda Lovelace".into()));
    assert_eq!(notes(&h.actions), vec![(NoteKind::Info, "Queued 3 lines of input from input.txt.".to_string())]);
    assert!(h.log.entries.last().unwrap().text.contains("Queued 3 lines of input from input.txt"));
    assert_eq!(p.input_file.as_deref(), Some(path.as_path()));
    // The reload button is offered in the tab bar.
    h.frames(1, draw_all(&mut p));
    assert!(h.texts.iter().any(|t| t == "⟳ input.txt"), "{}", h.painted());

    // A first line that does not answer the waiting read is refused.
    std::fs::write(&path, "seven\n").unwrap();
    h.actions.clear();
    h.frame(Vec::new(), |_, cx| p.load_input(cx, &path));
    assert!(h.actions.is_empty());
    assert!(p.error.as_ref().unwrap().long.contains("first line of input.txt"));

    // Characters a program cannot read as bytes are counted.
    std::fs::write(&path, "€uro\n").unwrap();
    h.machine.status = Status::Ready;
    h.frame(Vec::new(), |_, cx| p.load_input(cx, &path));
    assert!(h.log.entries.last().unwrap().text.contains("1 character outside Latin-1"));

    // Not while a dialog (syscalls 50-59) waits for its answer.
    h.actions.clear();
    h.machine.status = Status::WaitingForInput(IoRequest::InputInt { message: "Age?".into() });
    h.frame(Vec::new(), |_, cx| p.load_input(cx, &path));
    let n = notes(&h.actions);
    assert!(n.len() == 1 && n[0].0 == NoteKind::Error && n[0].1.contains("dialog window"), "{n:?}");
    assert!(!h.actions.iter().any(|a| matches!(a, Action::SubmitInput(_))));
    h.machine.status = Status::Ready;

    // Missing files are reported.
    h.actions.clear();
    h.frame(Vec::new(), |_, cx| p.load_input(cx, &dir.join("missing.txt")));
    assert!(h.log.entries.last().unwrap().text.contains("does not exist"));
    assert_eq!(notes(&h.actions)[0].0, NoteKind::Error);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn saving_writes_the_output() {
    let dir = temp_dir("save");
    let path = dir.join("hello_output.txt");
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.console.print("Hello, world!\nüber 42\n");
    h.frame(Vec::new(), |_, cx| p.save_output(cx, &path));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Hello, world!\nüber 42\n");
    assert_eq!(h.log.entries.last().unwrap().kind, LogKind::Success);
    assert_eq!(notes(&h.actions), vec![(NoteKind::Success, "Console output saved to hello_output.txt.".to_string())]);
    // A folder that does not exist.
    h.actions.clear();
    h.frame(Vec::new(), |_, cx| p.save_output(cx, &dir.join("no").join("x.txt")));
    assert_eq!(h.log.entries.last().unwrap().kind, LogKind::Error);
    assert_eq!(notes(&h.actions)[0].0, NoteKind::Error);
    assert_eq!(output_file_name("hello.asm"), "hello_output.txt");
    assert_eq!(output_file_name(""), "program_output.txt");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn halted_programs_show_the_footer() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.console.print("13! does not fit in 32 bits — bye!\n");
    let error = RuntimeError {
        pc: 0x0040_0044,
        cause: Some(ExceptionCause::AddressStore),
        bad_addr: Some(0x7fff_effa),
        message: "store address not aligned on word boundary 0x7fffeffa".into(),
    };
    for (halt, footer) in [
        (Halt::Exited { code: 0 }, "program finished (exit code 0)"),
        (Halt::Exited { code: 3 }, "program finished (exit code 3)"),
        (Halt::DroppedOff { pc: 0x0040_0010 }, "program finished running (dropped off bottom)"),
        (
            Halt::Error(error.clone()),
            "Runtime exception at 0x00400044: store address not aligned on word boundary 0x7fffeffa [AdES - address error on store]",
        ),
    ] {
        h.machine.status = Status::Halted(halt.clone());
        h.frames(1, draw(&mut p));
        assert!(h.painted().contains(footer), "{footer}: {}", h.painted());
    }
    let mut t = TestCtx::new();
    let p = ConsolePanel::new();
    let cases = [
        (Halt::Exited { code: 0 }, "✔ program finished (exit code 0)", FooterTone::Ok),
        (Halt::Exited { code: 3 }, "⚠ program finished (exit code 3)", FooterTone::Warn),
        (Halt::DroppedOff { pc: 0 }, "✔ program finished running (dropped off bottom)", FooterTone::Ok),
    ];
    for (halt, text, tone) in cases {
        t.machine.status = Status::Halted(halt);
        assert_eq!(p.footer(&t.cx()), Some((text.to_string(), tone)));
    }
    t.machine.status = Status::Halted(Halt::Error(error));
    assert!(
        p.footer(&t.cx()).is_some_and(|(s, tone)| s.starts_with("✖ Runtime exception") && tone == FooterTone::Error)
    );
    // Typing (or pasting) is impossible once halted.
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::Halted(Halt::Exited { code: 0 });
    h.frame(vec![text("x"), key(Key::Enter), paste("1\n2\n")], draw(&mut p));
    assert!(h.actions.is_empty());
}

#[test]
fn a_handler_stuck_printing_gets_the_same_output_footer() {
    let mut h = Harness::new();
    let mut p = ConsolePanel::new();
    h.machine.status = Status::Ready;
    // add $t0, $t1, $t2 at the faulting PC.
    h.machine.mem.poke_u32(0x0040_0048, 0x012A_4020);
    h.machine.console.print(&"Overflow caught!\n".repeat(1_000));
    h.t.run_view.last_exception =
        Some(ExceptionInfo { cause: ExceptionCause::Overflow, pc: 0x0040_0048, repeats: 1_000, handled: true });
    h.frames(2, draw(&mut p));
    let painted = h.painted();
    assert!(painted.contains("Same output 1,000× — the handler keeps returning to the faulting add"), "{painted}");
    // Fewer repeats: no footer.
    h.t.run_view.last_exception =
        Some(ExceptionInfo { cause: ExceptionCause::Overflow, pc: 0x0040_0048, repeats: 3, handled: true });
    h.frames(1, draw(&mut p));
    assert!(!h.painted().contains("Same output"));
}

#[test]
fn a_silent_division_by_zero_read_by_mflo_gets_a_footer() {
    let src =
        "main: li $t0, 24\n li $t1, 4\n div $t0, $t1\n li $t2, 0\n div $t0, $t2\n mflo $t3\n li $v0, 10\n syscall\n";
    let mut m = loaded(src);
    for _ in 0..5 {
        m.step();
    }
    assert!(m.last_div_by_zero().is_some());
    assert_eq!(div_footer(&m), None, "nothing read the unchanged LO yet");
    m.step();
    assert_eq!(
        div_footer(&m).as_deref(),
        Some("⚠ line 5 divided by 0 — no exception, HI/LO unchanged, so mflo returned the old 6")
    );
    let mut t = TestCtx { machine: m, ..TestCtx::new() };
    let p = ConsolePanel::new();
    assert_eq!(p.footer(&t.cx()).map(|f| f.1), Some(FooterTone::Warn));
}

#[test]
fn the_caret_follows_the_output_while_running() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    let mut t = TestCtx::new();
    t.machine.status = Status::Ready;
    t.machine.console.print("Enter n (0-12): 9");
    let mut p = ConsolePanel::new();
    let ink = crate::theme::palette_ctx(&ctx).ink;
    let carets = |running: bool, t: &mut TestCtx, p: &mut ConsolePanel| {
        t.run.running = running;
        let mut found = Vec::new();
        for _ in 0..2 {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| p.ui(ui, &mut t.cx()));
            out.textures_delta.clear();
            found = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Rect(r) if r.fill == ink && r.rect.width() < r.rect.height() => Some(r.rect),
                    _ => None,
                })
                .collect();
        }
        found
    };
    let shown = carets(true, &mut t, &mut p);
    assert_eq!(shown.len(), 1, "one block caret while running");
    let font = console_font_size(&ctx);
    assert!((shown[0].height() - font).abs() < 0.5 && (shown[0].width() - 0.55 * font).abs() < 0.5, "{shown:?}");
    assert!(carets(false, &mut t, &mut p).is_empty(), "no caret while paused");
    // A program sleeping in syscall 32 is not printing (board WbRunSleeping).
    t.run_view.sleep_left = Some(std::time::Duration::from_millis(312));
    assert!(carets(true, &mut t, &mut p).is_empty(), "no caret while sleeping");
}

/// The Console role's font size.
fn console_font_size(ctx: &egui::Context) -> f32 {
    text::font_ctx(ctx, TypeRole::Console).size
}

/// Every state of the bar and the output in each theme, wide and narrow,
/// through the readability audit (PLAN §0 rule 12).
#[test]
fn every_state_reads_in_three_themes() {
    let defaults = Settings::default();
    type Setup = fn(&mut TestCtx, &mut ConsolePanel);
    let states: [(&str, Setup); 11] = [
        ("idle", |_, _| {}),
        ("read_int", |t, _| {
            t.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
            t.machine.console.print("Recursive factorial\nEnter n (0–12): ");
        }),
        ("error", |t, p| {
            t.machine.status = Status::WaitingForInput(IoRequest::ReadFloat);
            p.input = "3,14".into();
            p.error = input::validate(InputMode::Float, "3,14").err();
        }),
        ("too long", |t, p| {
            t.machine.status = Status::WaitingForInput(IoRequest::ReadString { max_len: 20 });
            p.input = "Ana María Gómez-López".into();
        }),
        ("paste", |t, p| {
            t.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
            p.input = "2".into();
            p.queue = vec!["3".into(), "4".into()];
        }),
        ("running", |t, _| {
            t.machine.status = Status::Ready;
            t.run.running = true;
            t.machine.input.push("10\n");
            t.machine.console.print("Name: Ana\0\u{7}é ✓\n9");
        }),
        ("stuck", |t, _| {
            t.machine.status = Status::Ready;
            t.machine.console.print(&"Overflow caught!\n".repeat(200));
        }),
        ("trimmed", |t, _| {
            t.machine.status = Status::Ready;
            t.machine.console.set_limit(400);
            for i in 0..500 {
                t.machine.console.print(&format!("row {i}\n"));
            }
        }),
        ("exited", |t, _| {
            t.machine.console.print("bye\n");
            t.machine.status = Status::Halted(Halt::Exited { code: 3 });
        }),
        ("fresh", |t, _| t.machine.status = Status::Ready),
        ("stopped", |t, _| {
            let error = RuntimeError {
                pc: 0x0040_0044,
                cause: Some(ExceptionCause::AddressStore),
                bad_addr: None,
                message: "x".into(),
            };
            t.machine.status = Status::Halted(Halt::Error(error));
        }),
    ];
    for width in [824.0, 380.0] {
        for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
            for &(name, setup) in &states {
                let ctx = egui::Context::default();
                crate::panels::testing::install(&ctx);
                crate::appearance::apply(
                    &ctx,
                    crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
                );
                let mut t = TestCtx::new();
                let mut p = ConsolePanel::new();
                setup(&mut t, &mut p);
                let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 196.0));
                let mut out = None;
                for _ in 0..3 {
                    let mut o = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                        let mut cx = t.cx();
                        draw_all(&mut p)(ui, &mut cx);
                    });
                    o.textures_delta.clear();
                    out = Some(o);
                }
                let out = out.unwrap();
                let problems = audit::audit(&ctx, &out, &audit::AuditOptions::default());
                assert!(
                    problems.is_empty(),
                    "{name} in {theme:?} at {width}:\n{}",
                    problems.iter().map(audit::describe).collect::<Vec<_>>().join("\n")
                );
                audit::assert_readable(&ctx, &out);
            }
        }
    }
}

#[test]
fn every_string_has_its_glyphs() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    let sans = text::family(&ctx, false, Weight::Regular);
    let sans_bold = text::family(&ctx, false, Weight::SemiBold);
    let mono = text::family(&ctx, true, Weight::Regular);
    let mono_bold = text::family(&ctx, true, Weight::SemiBold);
    let painted = |family: &egui::FontFamily, s: &str| {
        text::missing_glyphs(&ctx, family, s)
            .into_iter()
            .filter(|&c| crate::wb::icons::glyph_icon(c).is_none())
            .collect::<Vec<char>>()
    };
    let fallback = egui::FontFamily::Proportional;
    // Sans: notes, buttons, footers, the strip.
    for s in [
        input::NOTE_WAITING,
        input::NOTE_CHAR,
        input::NOTE_NOTHING,
        input::NOTE_DIALOG,
        "Enter sends · up to 19 chars ($a1 = 20 incl. NUL)",
        "21 chars · only 19 fit ($a1 = 20 incl. NUL) — the rest is cut",
        "✕ Use a dot: 3.14 (a comma isn\u{2019}t a decimal point)",
        "✕ Not a whole number — try 42 or -7",
        "◔ program is sleeping (syscall 32) · 312 ms left",
        "⮩ stepping over jal msort · nothing is waiting",
        "⮪ stepping out of msort · nothing is waiting",
        "queued · 1 line waiting for the next read",
        "Load input…",
        "Save…",
        "⋯ 48,210 earlier lines trimmed (keeping the newest 4 MiB) · ",
        SAVE_OUTPUT,
    ] {
        assert_eq!(painted(&sans, s), Vec::<char>::new(), "{s}");
    }
    for s in [
        "✔ program finished (exit code 0)",
        "⚠ Same output 1,000× — the handler keeps returning to the faulting add",
        "✖ Runtime exception",
        "⚠ line 25 divided by 0 — no exception, HI/LO unchanged, so mflo returned the old 6",
        LIVE,
    ] {
        assert_eq!(painted(&sans_bold, s), Vec::<char>::new(), "{s}");
    }
    // ⟳ (the reload button and the paste note) is drawn from egui's fallback fonts.
    for family in [&sans, &fallback] {
        let missing = text::missing_glyphs(&ctx, family, "⟳");
        assert!(missing.is_empty() || family == &sans, "⟳ in {family:?}");
    }
    assert!(text::missing_glyphs(&ctx, &fallback, "⟳").is_empty(), "⟳ needs a font");
    // Mono: labels, output, placeholders, hints.
    for s in [input::label(InputMode::Int), input::label(InputMode::File), input::label(InputMode::TypeAhead)] {
        assert_eq!(painted(&mono_bold, s), Vec::<char>::new(), "{s}");
    }
    for s in [
        EMPTY_IDLE,
        EMPTY_FRESH,
        EMPTY_RAN,
        EMPTY_DROPPED,
        input::HINT_TYPE_AHEAD,
        input::HINT_CHAR,
        input::HINT_FINISHED,
        input::HINT_STOPPED,
        input::HINT_NO_PROGRAM,
        "⋯ the same line 996 more times",
        "Enter n (0–12): Ana María é ✓ NUL BEL 0x02",
        "12↵ab⇥",
    ] {
        assert_eq!(painted(&mono, s), Vec::<char>::new(), "{s}");
    }
}

/// The drawer summary (RB §9.7).
mod summary {
    use super::*;

    fn summary(t: &mut TestCtx) -> ConsoleSummary {
        ConsolePanel::new().summary(&t.cx())
    }

    #[test]
    fn reports_the_last_line_and_what_input_waits_for() {
        let mut t = TestCtx::new();
        assert_eq!(
            summary(&mut t),
            ConsoleSummary { last_line: String::new(), input_note: "no program loaded".into(), waiting: false }
        );
        t.machine.status = Status::Ready;
        t.machine.console.print("Factorial\nEnter n (0–12): 2\n\n");
        let s = summary(&mut t);
        assert_eq!(
            (s.last_line.as_str(), s.input_note.as_str(), s.waiting),
            ("Enter n (0–12): 2", "nothing waiting", false)
        );
        t.machine.console.print("Enter n (0–12): ");
        t.machine.status = Status::WaitingForInput(IoRequest::ReadInt);
        let s = summary(&mut t);
        assert_eq!(
            (s.last_line.as_str(), s.input_note.as_str(), s.waiting),
            ("Enter n (0–12): ", "read_int waiting", true)
        );
        t.machine.status = Status::WaitingForInput(IoRequest::ReadString { max_len: 8 });
        assert_eq!(summary(&mut t).input_note, "read_string waiting");
        // A dialog is answered in its own window, not in the console.
        t.machine.status = Status::WaitingForInput(IoRequest::Confirm { message: "Go on?".into() });
        let s = summary(&mut t);
        assert_eq!((s.input_note.as_str(), s.waiting), ("answer the dialog window first", false));
        t.machine.status = Status::Ready;
        t.machine.input.push("42\n");
        assert_eq!(summary(&mut t).input_note, "input queued for the next read");
        t.machine.status = Status::Halted(Halt::Exited { code: 0 });
        assert_eq!(summary(&mut t).input_note, "program finished");
        let error = RuntimeError { pc: 0, cause: None, bad_addr: None, message: "x".into() };
        t.machine.status = Status::Halted(Halt::Error(error));
        assert_eq!(summary(&mut t).input_note, "program stopped");
    }

    #[test]
    fn a_long_last_line_keeps_its_end() {
        assert_eq!(last_line("a\tb"), format!("a{}b", " ".repeat(lines::TAB_WIDTH - 1)));
        assert_eq!(last_line("one\r\ntwo\r\n"), "two");
        let long = format!("start{}end", "x".repeat(1_000));
        let shown = last_line(&long);
        assert_eq!(shown.chars().count(), SUMMARY_CHARS);
        assert!(shown.starts_with('…') && shown.ends_with("xxend"), "{shown}");
    }

    #[test]
    fn summary_glyphs_are_drawable() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
        let missing = crate::wb::text::missing_glyphs(&ctx, &egui::FontFamily::Monospace, "…");
        assert!(missing.iter().all(|&ch| crate::wb::icons::glyph_icon(ch).is_some()), "{missing:?}");
    }
}
