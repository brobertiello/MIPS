//! Messages tab tests: labels and copy format, chips and the text filter,
//! the incremental row list, selection through drops and clears, the
//! expanded row, the pinned cap note, reveal requests, the badge and the
//! tab-bar actions, three themes with the readability audit, the narrow
//! layout and the glyphs of its strings.

use super::*;
use crate::panels::LogTime;
use crate::panels::editor::test_harness::{Harness, click};
use crate::panels::testing::audit;
use crate::panels::testing::paint::Harness as PaintHarness;
use crate::settings::{Settings, ThemeChoice};
use mips_core::{Machine, MachineConfig, SourceLoc};
use std::path::PathBuf;

/// Kinds in counting order.
const KINDS: [LogKind; 5] = [LogKind::Error, LogKind::Warning, LogKind::Runtime, LogKind::Success, LogKind::Info];

fn fixed_clock() -> Option<LogTime> {
    Some(LogTime { h: 10, m: 42, s: 7 })
}

fn entry(kind: LogKind, text: &str, line: Option<u32>) -> LogEntry {
    LogEntry::new(kind, text, line.map(|l| SourceLoc::new(0, l)))
}

fn sample() -> Vec<LogEntry> {
    vec![
        entry(LogKind::Info, "Assembling untitled.asm", None),
        entry(LogKind::Error, "unknown instruction `ad`", Some(3)),
        entry(LogKind::Warning, "label `x` never used\r\nsecond line", Some(7)),
        entry(LogKind::Success, "Assembled 4 instructions", None).from_source(LogSource::Assemble),
    ]
}

/// A log holding `entries`, stamped by the fixed clock.
fn log_of(entries: Vec<LogEntry>) -> MessageLog {
    let mut log = MessageLog::with_clock(fixed_clock);
    for e in entries {
        log.push_entry(e);
    }
    log
}

/// The rows a fresh panel lists for `log` under `filter`.
fn rows_for(log: &MessageLog, filter: Filter) -> Vec<usize> {
    let mut panel = MessagesPanel::new();
    panel.filter = filter;
    panel.refresh_rows(log);
    panel.rows
}

fn paint_harness(width: f32) -> PaintHarness {
    let mut h = PaintHarness::new(Machine::new(MachineConfig::default())).with_screen_size(width, 400.0);
    h.log.clock = fixed_clock;
    h
}

fn draw(h: &mut PaintHarness, panel: &mut MessagesPanel) -> String {
    h.frames(3, |ui, cx| panel.ui(ui, cx))
}

#[test]
fn kind_words_follow_kind_source_and_label() {
    let e = |kind| LogEntry::new(kind, "x", None);
    assert_eq!(kind_label(&e(LogKind::Error)), "Error");
    assert_eq!(kind_label(&e(LogKind::Error).with_label("Exception")), "Exception");
    assert_eq!(kind_label(&e(LogKind::Warning)), "Warning");
    assert_eq!(kind_label(&e(LogKind::Runtime)), "Run");
    assert_eq!(kind_label(&e(LogKind::Info)), "Info");
    let words: Vec<_> = [LogSource::Assemble, LogSource::Run, LogSource::File, LogSource::Edit, LogSource::General]
        .map(|s| kind_label(&e(LogKind::Success).from_source(s)))
        .into();
    assert_eq!(words, ["Assemble", "Run", "File", "Edit", "Done"]);
    assert_eq!(kind_tone(&e(LogKind::Runtime)), KindTone::Ok);
    assert_eq!(kind_tone(&e(LogKind::Success).from_source(LogSource::Run)), KindTone::Ok);
    assert_eq!(kind_tone(&e(LogKind::Success).from_source(LogSource::File)), KindTone::Muted);
    assert_eq!(kind_tone(&e(LogKind::Error).with_label("Exception")), KindTone::Error);
    // On the selected row (`field`) the coloured tones use their ink shades.
    for p in [theme::LIGHT, theme::DARK, theme::PHOSPHOR] {
        assert_eq!(tone_color(KindTone::Error, RowFill::Hot, &p), p.error);
        assert_eq!(tone_color(KindTone::Error, RowFill::Selected, &p), p.error_ink);
        assert_eq!(tone_color(KindTone::Ok, RowFill::Selected, &p), p.ok_ink);
        assert_eq!(tone_color(KindTone::Warn, RowFill::Selected, &p), p.warn_ink);
        assert_eq!(tone_color(KindTone::Muted, RowFill::Selected, &p), p.muted);
        assert_eq!(RowFill::Hot.color(&p), Some(p.error_bg));
        assert_eq!(RowFill::Selected.color(&p), Some(p.field));
        assert_eq!(RowFill::Hover.color(&p), Some(p.raised));
    }
}

/// Changed deliberately in wave 6: the repeat badge reads "×1,234" (was "x 1,234").
#[test]
fn copied_text() {
    let entries = sample();
    assert_eq!(entry_text(&entries[1]), "[error] line 3: unknown instruction `ad`");
    assert_eq!(entry_text(&entries[0]), "[info] Assembling untitled.asm");
    let included = LogEntry::new(LogKind::Error, "bad", Some(SourceLoc::new(2, 9)));
    assert_eq!(entry_text(&included), "[error] file #2 line 9: bad");
    let repeated = LogEntry { repeat: 1234, ..entry(LogKind::Runtime, "Exception", Some(4)) };
    assert_eq!(entry_text(&repeated), "[runtime] line 4: Exception (×1,234)");
    assert_eq!(repeat_label(&repeated), "×1,234");
    assert_eq!(repeat_label(&included), "");
    let f = Filter { show: [true, true, true, true, false], ..Filter::default() };
    let (all, n) = copy_text(&entries, &f);
    assert_eq!(n, 3);
    assert_eq!(all.lines().next(), Some("[error] line 3: unknown instruction `ad`"));
    assert!(!all.contains("[info]"));
}

/// Changed deliberately in wave 6: "line 12" / "{path}:{line}" / "—" (was "L12" / "#1:L4" / "").
#[test]
fn location_labels() {
    let none: &[SourceFile] = &[];
    assert_eq!(location_label(&entry(LogKind::Error, "x", Some(12)), none), "line 12");
    assert_eq!(location_label(&entry(LogKind::Error, "x", Some(1_204)), none), "line 1,204");
    assert_eq!(location_label(&entry(LogKind::Info, "x", None), none), "—");
    let inc = LogEntry::new(LogKind::Error, "x", Some(SourceLoc::new(1, 88)));
    assert_eq!(location_label(&inc, none), "file #1:88");
    let files = [
        SourceFile { name: "main.asm".into(), path: None },
        SourceFile { name: "macros.asm".into(), path: Some(PathBuf::from("lib").join("macros.asm")) },
    ];
    let path = PathBuf::from("lib").join("macros.asm").display().to_string();
    assert_eq!(location_label(&inc, &files), format!("{path}:88"), "the build's file table");
    let own = inc.clone().with_file("C:\\labs\\include\\macros.asm");
    assert_eq!(location_label(&own, &files), "C:\\labs\\include\\macros.asm:88", "the entry's own path wins");
    assert_eq!(one_line("a\r\nb\nc"), "a ↵ b ↵ c");
    assert_eq!(one_line("plain\r"), "plain");
}

#[test]
fn rows_follow_the_chips_and_the_text_filter() {
    let log = log_of(sample());
    assert_eq!(rows_for(&log, Filter::default()), vec![0, 1, 2, 3], "one row per entry, lines are joined");
    let mut f = Filter::default();
    f.click(Some(LogKind::Error), false);
    assert_eq!(rows_for(&log, f.clone()), vec![1]);
    assert!(f.selected(Some(LogKind::Error)) && !f.selected(None) && !f.selected(Some(LogKind::Warning)));
    // Ctrl/Shift+click adds and removes kinds; removing the last goes back to All.
    f.click(Some(LogKind::Warning), true);
    assert_eq!(rows_for(&log, f.clone()), vec![1, 2]);
    f.click(Some(LogKind::Error), true);
    assert_eq!(rows_for(&log, f.clone()), vec![2]);
    f.click(Some(LogKind::Warning), true);
    assert!(f.all(), "nothing left selected is All");
    // A plain click selects one chip; success messages only show under All.
    f.click(Some(LogKind::Info), false);
    assert_eq!(rows_for(&log, f.clone()), vec![0]);
    f.click(None, false);
    assert!(f.all() && f.selected(None));
    // Ctrl+click from All starts a selection of that kind.
    f.click(Some(LogKind::Warning), true);
    assert_eq!(rows_for(&log, f.clone()), vec![2]);

    let text = Filter { text: "ASSEMBLED".into(), ..Filter::default() };
    assert_eq!(rows_for(&log, text.clone()), vec![3]);
    assert!(text.is_filtering());
    assert!(!Filter::default().is_filtering());
}

#[test]
fn counts_by_kind() {
    let mut panel = MessagesPanel::new();
    panel.refresh_rows(&log_of(sample()));
    assert_eq!(panel.counts[kind_index(LogKind::Error)], 1);
    assert_eq!(panel.counts[kind_index(LogKind::Warning)], 1);
    assert_eq!(panel.counts[kind_index(LogKind::Runtime)], 0);
    assert_eq!(panel.counts[kind_index(LogKind::Info)], 1);
    assert_eq!(panel.counts[kind_index(LogKind::Success)], 1);
    for (i, k) in KINDS.iter().enumerate() {
        assert_eq!(kind_index(*k), i);
    }
}

#[test]
fn the_filter_row_shows_counted_chips() {
    let mut h = paint_harness(1000.0);
    let mut panel = MessagesPanel::new();
    h.log = log_of(sample());
    let text = draw(&mut h, &mut panel);
    for chip in ["All", "Errors 1", "Warnings 1", "Run 0", "Info 1", HINT] {
        assert!(text.lines().any(|l| l == chip), "{chip:?} in {text}");
    }
    assert!(h.colored.iter().any(|(t, c)| t == "Errors 1" && *c == theme::palette_ctx(&h.ctx).error), "red Errors");
    // No Info chip without info messages.
    h.log = log_of(vec![entry(LogKind::Warning, "w", None)]);
    let mut panel = MessagesPanel::new();
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("Errors 0") && !text.contains("Info 0"), "{text}");
    // Clicking a chip lists that kind only.
    h.log = log_of(sample());
    let mut panel = MessagesPanel::new();
    draw(&mut h, &mut panel);
    h.click_text("Errors 1", false, |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.rows, vec![1]);
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("unknown instruction") && !text.contains("Assembling"), "{text}");
}

/// Every location cell, "—" included, is an accent link (RB §10.3, boards).
#[test]
fn locations_are_accent_links() {
    let mut h = paint_harness(1000.0);
    let mut panel = MessagesPanel::new();
    h.log = log_of(sample());
    draw(&mut h, &mut panel);
    let accent = theme::palette_ctx(&h.ctx).accent;
    for label in [NO_LOCATION, "line 3", "line 7"] {
        assert!(h.colored.iter().any(|(t, c)| t == label && *c == accent), "{label:?} in accent: {:?}", h.colored);
    }
}

#[test]
fn clicking_an_entry_jumps_to_its_line() {
    let mut h = Harness::new("");
    let mut panel = MessagesPanel::new();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx)); // empty state
    h.log = log_of(sample());
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    let rect = h.ctx.read_response(row_id(1)).expect("row drawn").rect;
    assert!(rect.top() >= 0.0, "rows are not drawn scrolled out of view after new messages");
    click(&mut h, rect.center(), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.actions, vec![Action::GotoSource(SourceLoc::new(0, 3))]);
    assert_eq!(panel.selected, Some(1));
    // Entries without a location select but do not navigate.
    let rect = h.ctx.read_response(row_id(0)).expect("row drawn").rect;
    click(&mut h, rect.center(), egui::PointerButton::Primary, |ui, cx| panel.ui(ui, cx));
    assert_eq!(h.actions.len(), 1);
    assert_eq!(panel.selected, Some(0));
}

#[test]
fn filters_and_clearing() {
    let mut h = Harness::new("");
    let mut panel = MessagesPanel::new();
    h.log = log_of(sample());
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.rows.len(), 4);
    assert!(!panel.scroll_to_end, "consumed by the list");
    panel.filter.show = [false, false, false, true, false];
    panel.filter.text = "nothing like this".into();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(panel.rows.is_empty(), "everything filtered out shows the empty state");
    panel.filter = Filter::default();
    panel.selected = Some(3);
    h.log.clear();
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(panel.rows.is_empty());
    assert_eq!(panel.selected, None, "selection of removed entries is dropped");
    assert_eq!(panel.counts, [0; 5]);
}

#[test]
fn empty_states_say_why_nothing_is_listed() {
    let mut h = paint_harness(1000.0);
    let mut panel = MessagesPanel::new();
    assert!(draw(&mut h, &mut panel).contains(EMPTY_LOG));
    h.log = log_of(sample());
    panel.filter.text = "zzz".into();
    assert!(draw(&mut h, &mut panel).contains(NO_MATCH));
}

/// Changed deliberately in wave 6: the 10 s wall-clock assertion is gone
/// (PLAN §0 rule 13); the test still draws a full log five times.
#[test]
fn many_messages_render() {
    let mut h = Harness::new("");
    let mut panel = MessagesPanel::new();
    for i in 0..50_000 {
        h.log.push(LogKind::Runtime, format!("exception {i} at 0x{:08x}", 0x0040_0000 + 4 * i));
    }
    for _ in 0..5 {
        h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    }
    // The log keeps the newest entries plus a note saying how many were dropped,
    // which is pinned above the list instead of listed.
    assert_eq!(panel.rows.len(), h.log.entries.len() - 1);
    assert!(h.log.entries.len() <= crate::panels::MAX_LOG_ENTRIES);
    assert!(h.log.entries[0].text.contains("earlier messages were dropped"));
    assert_eq!(panel.rows[0], 1);
}

#[test]
fn new_entries_are_appended_without_rebuilding() {
    let mut h = Harness::new("");
    let mut panel = MessagesPanel::new();
    h.log.push(LogKind::Info, "first");
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    // Mark the existing rows: a rebuild would replace them.
    panel.rows[0] = usize::MAX;
    h.log.push(LogKind::Warning, "two\nlines");
    h.log.push_at(LogKind::Error, "third", SourceLoc::new(0, 120));
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.rows, vec![usize::MAX, 1, 2], "existing rows were kept, not rebuilt");
    assert_eq!(panel.counts[kind_index(LogKind::Error)], 1);
    // A filter change rebuilds.
    panel.filter.show[kind_index(LogKind::Warning)] = false;
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.rows, vec![0, 2]);
}

#[test]
fn repeats_and_dropped_entries_keep_rows_and_selection_right() {
    use crate::panels::RepeatKey;
    let mut h = Harness::new("");
    let mut panel = MessagesPanel::new();
    let exception = |pc: u32| {
        (RepeatKey::Exception(mips_core::ExceptionCause::Overflow, pc), move || {
            LogEntry::new(LogKind::Runtime, format!("overflow at {pc:#x}"), Some(SourceLoc::new(0, 3)))
        })
    };
    let (key, make) = exception(0x0040_0000);
    h.log.push_repeating(key, make);
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    let generation = h.log.generation;
    for _ in 0..500 {
        let (key, make) = exception(0x0040_0000);
        h.log.push_repeating(key, make);
    }
    assert_eq!(h.log.generation, generation, "a repeat is not a new message");
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.rows.len(), 1);
    assert_eq!(h.log.entries[0].repeat, 501);
    assert!(!panel.scroll_to_end);

    // Fill the log until old entries are dropped; the selection stays on its entry.
    for i in 0..5_000 {
        h.log.push(LogKind::Info, format!("note {i}"));
    }
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    panel.selected = Some(4_000); // "note 3999"
    for i in 5_000..12_000 {
        h.log.push(LogKind::Info, format!("note {i}"));
    }
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert!(h.log.dropped > 0);
    assert_eq!(panel.rows, (1..h.log.entries.len()).collect::<Vec<_>>(), "the pinned note is not listed");
    let selected = panel.selected.expect("still selected");
    assert_eq!(h.log.entries[selected].text, "note 3999");
    // Once its entry is dropped, nothing is selected.
    for i in 12_000..20_000 {
        h.log.push(LogKind::Info, format!("note {i}"));
    }
    h.frame(vec![], |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.selected, None);
    assert_eq!(panel.rows, (1..h.log.entries.len()).collect::<Vec<_>>());
}

#[test]
fn empty_entry_text_still_has_a_row() {
    assert_eq!(rows_for(&log_of(vec![entry(LogKind::Info, "", None)]), Filter::default()), vec![0]);
}

#[test]
fn geometry_adds_the_expanded_row_once() {
    let g = Geometry { n: 10, h: 20.0, sel: None };
    assert_eq!((g.top(3), g.total(), g.row_at(59.0), g.row_at(60.0), g.row_at(1e6)), (60.0, 200.0, 2, 3, 9));
    let g = Geometry { n: 10, h: 20.0, sel: Some((4, 70.0)) };
    assert_eq!((g.top(4), g.height(4), g.top(5), g.total()), (80.0, 70.0, 150.0, 250.0));
    assert_eq!(g.row_at(79.0), 3);
    assert_eq!((g.row_at(80.0), g.row_at(149.0)), (4, 4), "inside the expanded row");
    assert_eq!((g.row_at(150.0), g.row_at(171.0), g.row_at(-5.0)), (5, 6, 0));
    assert_eq!(Geometry { n: 0, h: 20.0, sel: None }.row_at(10.0), 0);
}

const LONG: &str = "Runtime exception at 0x0040002c: invalid or unimplemented syscall service 99 (load the \
                    service number into $v0 before syscall, e.g. li $v0, 1 to print an integer) [Sys - syscall]";

#[test]
fn the_selected_row_expands_to_its_whole_text() {
    let mut h = paint_harness(700.0);
    let mut panel = MessagesPanel::new();
    h.log = log_of(vec![
        entry(LogKind::Info, "first\nsecond", Some(2)),
        entry(LogKind::Error, LONG, Some(22)),
        entry(LogKind::Info, "after", None),
    ]);
    let text = draw(&mut h, &mut panel);
    // The ↵ between the lines is painted (an icon in a space slot).
    assert!(
        text.lines().any(|l| l.starts_with("first ") && l.ends_with(" second")),
        "lines are joined in one row: {text}"
    );
    let one_row = h.text_rect("Runtime exception").expect("error row").height();
    let before = h.text_rect("after").expect("third row").top();
    h.click_text("Runtime exception", false, |ui, cx| panel.ui(ui, cx));
    assert_eq!(panel.selected, Some(1));
    draw(&mut h, &mut panel);
    let wrapped = h.text_rect("Runtime exception").expect("error row").height();
    assert!(wrapped > 2.0 * one_row, "the selected row wraps: {one_row} → {wrapped}");
    let after = h.text_rect("after").expect("third row").top();
    assert!(after > before + 10.0, "the rows below move down: {before} → {after}");
    assert!(panel.extra_h > 0.0);
    // A multi-line message shows its lines one under the other.
    h.click_text("first", false, |ui, cx| panel.ui(ui, cx));
    let text = draw(&mut h, &mut panel);
    assert!(
        text.contains(
            "first
second"
        ),
        "{text}"
    );
}

/// A log at its cap: 13,000 messages dropped, 9,412 kept (DockConsoleCapped).
fn capped_log() -> MessageLog {
    let mut log = MessageLog::with_clock(fixed_clock);
    let mut i = 0u32;
    while !(log.dropped == 13_000 && log.entries.len() == 9_412) {
        log.push_at(LogKind::Runtime, format!("Exception {i}"), SourceLoc::new(0, 18 + 3 * (i % 2)));
        i += 1;
        assert!(i < 30_000, "the capped state was not reached");
    }
    log
}

#[test]
fn the_dropped_note_is_pinned_above_the_list() {
    let mut h = paint_harness(1000.0);
    let mut panel = MessagesPanel::new();
    h.log = capped_log();
    let text = draw(&mut h, &mut panel);
    let note = "13,000 earlier messages were dropped: the log keeps at most the newest 10,000.";
    assert_eq!(text.matches(note).count(), 1, "the note shows once, in the strip: {text}");
    assert!(text.contains("entry 1 of 9,412 · pinned"), "{text}");
    assert!(text.lines().any(|l| l == "Run 9,411") && text.lines().any(|l| l == "Info 1"), "{text}");
    assert_eq!(panel.rows.len(), 9_411);
    assert!(text.contains(&format!("Exception {}", 22_410)), "scrolled to the newest: {text}");
    let strip = h.text_rect(note).expect("strip");
    let newest = h.text_rect("Exception 22410").expect("the newest row");
    assert!(strip.bottom() <= newest.top(), "the strip stays above the list");
}

#[test]
fn reveal_selects_scrolls_and_expands() {
    let mut h = paint_harness(1000.0);
    let mut panel = MessagesPanel::new();
    for i in 0..500 {
        h.log.push(LogKind::Info, format!("message {i}"));
    }
    h.log.push_at(LogKind::Error, LONG, SourceLoc::new(0, 22));
    for i in 501..900 {
        h.log.push(LogKind::Info, format!("message {i}"));
    }
    panel.filter.click(Some(LogKind::Warning), false);
    draw(&mut h, &mut panel);
    h.log.reveal(500);
    let text = draw(&mut h, &mut panel);
    assert_eq!(panel.selected, Some(500));
    assert!(panel.filter.all(), "a revealed entry is shown whatever the filters");
    assert!(text.contains("[Sys - syscall]"), "scrolled to and expanded: {text}");
    assert!(!text.contains("message 899"), "not at the bottom any more");
    assert_eq!(h.log.take_reveal(), None, "consumed");
}

#[test]
fn the_badge_counts_messages_and_marks_errors() {
    let mut h = paint_harness(1000.0);
    let panel = MessagesPanel::new();
    assert_eq!(panel.badge(&h.t.cx()), None, "no badge while the log is empty");
    h.log = log_of(vec![entry(LogKind::Info, "a", None), entry(LogKind::Warning, "b", None)]);
    assert_eq!(panel.badge(&h.t.cx()), Some(TabBadge { text: Some("2".into()), mark: None }));
    h.log = capped_log();
    assert_eq!(panel.badge(&h.t.cx()).and_then(|b| b.text), Some("9,412".into()));
    h.log.push(LogKind::Error, "boom");
    assert_eq!(panel.badge(&h.t.cx()).and_then(|b| b.mark), Some(BadgeMark::Error));
}

/// Draw the tab-bar accessory in a 400 × 36 right-to-left slot, as the dock does.
fn draw_accessory(h: &mut PaintHarness, panel: &mut MessagesPanel) -> String {
    h.frames(2, |ui, cx| {
        let slot = Rect::from_min_size(pos2(100.0, 0.0), vec2(400.0, 36.0));
        let mut bar = ui.new_child(UiBuilder::new().max_rect(slot).layout(Layout::right_to_left(Align::Center)));
        panel.tab_bar_accessory(&mut bar, cx);
    })
}

#[test]
fn the_tab_bar_has_live_copy_all_and_clear() {
    let mut h = paint_harness(1000.0);
    let mut panel = MessagesPanel::new();
    h.log = log_of(sample());
    let text = draw_accessory(&mut h, &mut panel);
    assert!(text.contains("Copy all") && text.contains("Clear"), "{text}");
    assert!(!text.contains("LIVE"), "{text}");
    h.run.running = true;
    let text = draw_accessory(&mut h, &mut panel);
    assert!(text.contains("LIVE"), "{text}");
    let live = h.text_rect("LIVE").unwrap();
    let copy = h.text_rect("Copy all").unwrap();
    assert!(live.right() < copy.left(), "LIVE sits left of the buttons");
    assert!(live.left() < 140.0, "right after the tabs: {live:?}");
    h.click_text("Copy all", false, |ui, cx| {
        let slot = Rect::from_min_size(pos2(100.0, 0.0), vec2(400.0, 36.0));
        let mut bar = ui.new_child(UiBuilder::new().max_rect(slot).layout(Layout::right_to_left(Align::Center)));
        panel.tab_bar_accessory(&mut bar, cx);
    });
    assert_eq!(h.actions, vec![Action::Note(NoteKind::Info, "Copied 4 messages".into())]);
    h.click_text("Clear", false, |ui, cx| {
        let slot = Rect::from_min_size(pos2(100.0, 0.0), vec2(400.0, 36.0));
        let mut bar = ui.new_child(UiBuilder::new().max_rect(slot).layout(Layout::right_to_left(Align::Center)));
        panel.tab_bar_accessory(&mut bar, cx);
    });
    assert!(h.log.entries.is_empty());
}

#[test]
fn without_room_in_the_tab_bar_the_actions_move_into_the_filter_row() {
    let mut h = paint_harness(1000.0);
    let mut panel = MessagesPanel::new();
    h.log = log_of(sample());
    let text = draw(&mut h, &mut panel);
    assert!(!text.contains("Copy all") && text.contains(HINT), "{text}");
    h.chrome.accessory_hidden = true;
    let text = draw(&mut h, &mut panel);
    assert!(text.contains("Copy all") && text.contains("Clear") && !text.contains(HINT), "{text}");
}

#[test]
fn narrow_docks_hide_the_hint_and_shrink_the_location_column() {
    let mut h = paint_harness(380.0);
    let mut panel = MessagesPanel::new();
    h.log = log_of(sample());
    let text = draw(&mut h, &mut panel);
    assert!(!text.contains(HINT), "{text}");
    assert!(text.contains("line 3"), "{text}");
    let ctx = h.ctx.clone();
    let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
        let wide = Columns::new(ui, 900.0, false);
        let narrow = Columns::new(ui, 356.0, true);
        assert!((narrow.loc.1 - text_w(ui, 90.0, true)).abs() < 0.01);
        assert!((wide.loc.1 - text_w(ui, 150.0, true)).abs() < 0.01);
        assert!(narrow.text.1 > 0.0 && narrow.count.0 + narrow.count.1 >= 356.0 - 0.01);
    });
    out.textures_delta.clear();
}

/// Every row look (plain, hot, selected, hovered, cap strip, filter chips,
/// text filter, LIVE) in each theme, through the readability audit; wide
/// and narrow.
#[test]
fn every_state_reads_in_three_themes() {
    for width in [1000.0, 380.0] {
        for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
            let mut h = paint_harness(width);
            let defaults = Settings::default();
            crate::appearance::apply(
                &h.ctx,
                crate::appearance::StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size },
            );
            h.log = capped_log();
            h.log.push_entry(entry(LogKind::Error, LONG, Some(22)).with_label("Exception"));
            h.log.push_entry(LogEntry { repeat: 1_000, ..entry(LogKind::Error, "repeated", Some(18)) });
            h.log.push_entry(entry(LogKind::Warning, "a warning", Some(8)));
            h.log.push_entry(entry(LogKind::Success, "Assembled", None).from_source(LogSource::Assemble));
            h.log.push_entry(entry(LogKind::Success, "Ran", None).from_source(LogSource::Run));
            h.log.push_entry(
                LogEntry::new(LogKind::Error, "include", Some(SourceLoc::new(1, 88)))
                    .with_file("C:\\Users\\student\\Documents\\CS-2200\\labs\\lab7\\include\\macros.asm"),
            );
            h.log.push_entry(LogEntry { repeat: 3, ..entry(LogKind::Runtime, "run", Some(4)) });
            h.run.running = true;
            let mut panel = MessagesPanel::new();
            draw(&mut h, &mut panel);
            for selected in [h.log.entries.len() - 7, h.log.entries.len() - 5, h.log.entries.len() - 1] {
                panel.selected = Some(selected);
                draw(&mut h, &mut panel);
                let ctx = h.ctx.clone();
                let mut out = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(width, 400.0))),
                        ..Default::default()
                    },
                    |ui| {
                        let mut cx = h.t.cx();
                        let (top, rest) = ui.max_rect().split_top_bottom_at_y(36.0);
                        let mut bar =
                            ui.new_child(UiBuilder::new().max_rect(top).layout(Layout::right_to_left(Align::Center)));
                        panel.tab_bar_accessory(&mut bar, &mut cx);
                        let mut body = ui.new_child(UiBuilder::new().max_rect(rest));
                        panel.ui(&mut body, &mut cx);
                    },
                );
                out.textures_delta.clear();
                audit::assert_readable(&h.ctx, &out);
            }
        }
    }
}

#[test]
fn hovering_rows_and_chips_does_not_panic() {
    let mut h = paint_harness(700.0);
    let mut panel = MessagesPanel::new();
    h.log = log_of(sample());
    h.log.push_entry(LogEntry { repeat: 7, ..entry(LogKind::Runtime, "x\ny", Some(9)) });
    draw(&mut h, &mut panel);
    for y in (0..400).step_by(9) {
        for x in [20.0, 120.0, 260.0, 500.0, 680.0] {
            h.click_at(pos2(x, y as f32), false, |ui, cx| panel.ui(ui, cx));
        }
    }
}

#[test]
fn every_string_glyph_renders() {
    let ctx = egui::Context::default();
    crate::panels::testing::install(&ctx);
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    let sans = text::family(&ctx, false, Weight::Regular);
    let mono = text::family(&ctx, true, Weight::Regular);
    for s in [EMPTY_LOG, NO_MATCH, HINT, FILTER_HINT, NO_LOCATION, "entry 1 of 9,412 · pinned"] {
        assert_eq!(text::missing_glyphs(&ctx, &sans, s), Vec::<char>::new(), "{s}");
    }
    for s in ["×1,234", NO_LOCATION, "…lude\\macros.asm:88"] {
        assert_eq!(text::missing_glyphs(&ctx, &mono, s), Vec::<char>::new(), "{s}");
    }
    // ● ✖ and the ↵ of LINE_JOIN are painted.
    for c in ['●', '✖', '↵'] {
        assert!(crate::wb::icons::glyph_icon(c).is_some(), "{c}");
    }
}
