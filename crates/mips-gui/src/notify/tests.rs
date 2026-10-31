//! The notifier's rules (WN §4.1–4.3, SS §9.3, D3).

use super::*;

fn titled(n: &NoticeBuilder) -> (NoticeKind, &str, &str, Surface) {
    (n.kind, n.title.as_str(), n.detail.as_str(), n.surface)
}

fn card_ids(n: &Notifier) -> Vec<u64> {
    n.toasts().iter().map(|c| c.id).collect()
}

fn undo() -> NoticeAction {
    NoticeAction::Undo(UndoToken::Breakpoints(Box::default()))
}

#[test]
fn notes_show_in_the_status_bar_for_note_seconds() {
    let mut n = Notifier::default();
    assert!(n.status_note(0.0).is_none());
    let first = n.note(1.0, NoticeKind::Info, "Breakpoint set at main");
    let second = n.push(2.0, NoticeBuilder::new(NoticeKind::Error, "Assembly failed").detail("(see Messages)"));
    assert!(second > first);
    let note = n.status_note(2.5).expect("a note");
    assert_eq!((note.text.as_str(), note.kind), ("Assembly failed (see Messages)", NoticeKind::Error));
    assert_eq!(note.until, 2.0 + NOTE_SECONDS);
    // The status note ends after NOTE_SECONDS, even for a sticky error.
    assert_eq!(n.next_deadline(2.5), Some(2.0 + NOTE_SECONDS));
    n.tick(2.0 + NOTE_SECONDS, None);
    assert!(n.status_note(2.0 + NOTE_SECONDS).is_none());
    // A pressed action runs once and closes the notice.
    let sticky =
        n.push(10.0, NoticeBuilder::new(NoticeKind::Warning, "x").ttl(Ttl::Secs(1e9)).action(NoticeAction::Assemble));
    assert!(n.status_note(10.5).is_some());
    n.trigger(sticky);
    assert!(matches!(n.take_triggered().as_slice(), [NoticeAction::Assemble]));
    assert!(n.take_triggered().is_empty());
    assert!(n.status_note(10.5).is_none());
}

#[test]
fn status_note_is_the_newest_notice_of_any_surface() {
    let mut n = Notifier::default();
    n.note(0.0, NoticeKind::Success, "Saved fact.asm");
    n.note(1.0, NoticeKind::Info, "Run speed: 30/s");
    assert_eq!(n.status_note(1.5).map(|s| s.text), Some("Run speed: 30/s".to_string()));
    assert_eq!(n.toasts().len(), 1, "the status-only note made no card");
    let warn = n.note(2.0, NoticeKind::Warning, "Nothing to undo.");
    assert_eq!(n.status_note(2.0).map(|s| (s.text, s.kind)), Some(("Nothing to undo.".into(), NoticeKind::Warning)));
    // Dismissing the newest falls back to the one before (still within its time).
    n.dismiss(warn);
    assert_eq!(n.status_note(2.0).map(|s| s.text), Some("Run speed: 30/s".to_string()));
}

#[test]
fn lifetimes_are_six_ten_or_sticky() {
    let mut n = Notifier::default();
    let info = n.push(0.0, NoticeBuilder::new(NoticeKind::Info, "Reset").toast());
    let ok = n.push(0.0, NoticeBuilder::new(NoticeKind::Success, "Saved").toast());
    let warn = n.push(0.0, NoticeBuilder::new(NoticeKind::Warning, "Careful").toast());
    let ttl = |n: &Notifier, id| n.toasts().iter().find(|c| c.id == id).map(|c| c.ttl);
    assert_eq!([ttl(&n, info), ttl(&n, ok), ttl(&n, warn)], [Some(Some(NOTE_SECONDS)); 3]);
    n.tick(NOTE_SECONDS - 0.01, None);
    assert_eq!(n.toasts().len(), 3);
    n.tick(NOTE_SECONDS, None);
    assert!(n.toasts().is_empty(), "6 s cards are gone at 6 s");

    let err = n.push(10.0, NoticeBuilder::new(NoticeKind::Error, "Export failed").detail("(see Messages)").toast());
    let undo_id = n.push(10.0, NoticeBuilder::new(NoticeKind::Info, "Removed 4 breakpoints").toast().action(undo()));
    let restore = n.push(10.0, NoticeBuilder::new(NoticeKind::Info, "Restored").toast().action(NoticeAction::Dismiss));
    assert_eq!(ttl(&n, err), Some(None), "errors are sticky");
    assert_eq!(ttl(&n, undo_id), Some(Some(UNDO_SECONDS)));
    assert_eq!(ttl(&n, restore), Some(Some(RESTORE_SECONDS)));
    let plain_icon = NoticeBuilder::new(NoticeKind::Warning, "Couldn’t reopen").toast().icon(Icon::Warn);
    assert_eq!(lifetime(&plain_icon), Some(RESTORE_SECONDS), "a session-restore card lives 10 s");
    assert_eq!(n.next_deadline(10.0), Some(10.0 + NOTE_SECONDS), "the status note ends first");
    n.tick(19.9, None);
    assert_eq!(n.toasts().len(), 3);
    n.tick(20.0, None);
    assert_eq!(card_ids(&n), vec![err], "the Undo and restore cards expire at 10 s");
    assert_eq!(n.next_deadline(20.0), None, "a sticky error never expires");
    n.tick(1e6, None);
    assert_eq!(card_ids(&n), vec![err]);
    n.dismiss(err);
    assert!(n.toasts().is_empty());
    // An explicit lifetime wins.
    let short = n.push(0.0, NoticeBuilder::new(NoticeKind::Error, "e").toast().ttl(Ttl::Secs(2.0)));
    assert_eq!(ttl(&n, short), Some(Some(2.0)));
}

#[test]
fn hovering_a_card_pauses_its_timer() {
    let mut n = Notifier::default();
    let a = n.push(0.0, NoticeBuilder::new(NoticeKind::Success, "A").toast());
    let b = n.push(0.0, NoticeBuilder::new(NoticeKind::Success, "B").toast());
    n.tick(0.0, None);
    n.tick(2.0, None);
    // Hovered for 3 s: A's timer stands still, B's runs.
    n.tick(3.0, Some(a));
    n.tick(5.0, Some(a));
    let remaining = |n: &Notifier, id| n.toasts().iter().find(|c| c.id == id).map(|c| c.remaining);
    assert_eq!(remaining(&n, a), Some(NOTE_SECONDS - 2.0));
    assert_eq!(remaining(&n, b), Some(NOTE_SECONDS - 5.0));
    n.tick(6.0, None);
    assert_eq!(card_ids(&n), vec![a], "B expired on time");
    n.tick(8.9, None);
    assert_eq!(card_ids(&n), vec![a]);
    n.tick(9.0, None);
    assert!(n.toasts().is_empty(), "A expired 3 s late");

    // The toast layer's report keeps a card paused through ticks without one.
    let c = n.push(10.0, NoticeBuilder::new(NoticeKind::Warning, "C").toast());
    n.tick(10.0, None);
    n.set_hovered(Some(c));
    assert_eq!(n.hovered(), Some(c));
    n.tick(30.0, None);
    assert_eq!(card_ids(&n), vec![c], "still paused");
    n.set_hovered(None);
    n.tick(35.9, None);
    assert_eq!(card_ids(&n), vec![c]);
    n.tick(36.0, None);
    assert!(n.toasts().is_empty());
}

#[test]
fn at_most_three_cards_and_errors_stay() {
    let mut n = Notifier::default();
    let e1 = n.push(0.0, NoticeBuilder::new(NoticeKind::Error, "E1").toast());
    let s1 = n.push(0.0, NoticeBuilder::new(NoticeKind::Success, "S1").toast());
    let w1 = n.push(0.0, NoticeBuilder::new(NoticeKind::Warning, "W1").toast());
    let i1 = n.push(0.0, NoticeBuilder::new(NoticeKind::Info, "I1").toast());
    assert_eq!(card_ids(&n), vec![e1, w1, i1], "a 4th drops the oldest non-error card");
    let e2 = n.push(0.0, NoticeBuilder::new(NoticeKind::Error, "E2").toast());
    assert_eq!(card_ids(&n), vec![e1, i1, e2]);
    let e3 = n.push(0.0, NoticeBuilder::new(NoticeKind::Error, "E3").toast());
    assert_eq!(card_ids(&n), vec![e1, e2, e3]);
    let i2 = n.push(0.0, NoticeBuilder::new(NoticeKind::Info, "I2").toast());
    assert_eq!(card_ids(&n), vec![e2, e3, i2], "with three errors the oldest error goes, never the new card");
    assert!(n.toasts().iter().all(|c| c.id != s1));
    // Status-only notes never take a card's place.
    n.push(0.0, NoticeBuilder::new(NoticeKind::Info, "quiet"));
    assert_eq!(card_ids(&n), vec![e2, e3, i2]);
}

#[test]
fn an_equal_notice_restarts_the_newest_card() {
    let mut n = Notifier::default();
    let first = n.note(0.0, NoticeKind::Info, "Paused");
    n.tick(0.0, None);
    n.tick(4.0, None);
    let again = n.note(4.0, NoticeKind::Info, "Paused");
    assert_eq!(again, first, "no second card");
    assert_eq!(n.toasts().len(), 1);
    n.tick(9.9, None);
    assert_eq!(card_ids(&n), vec![first], "its timer restarted at 4 s");
    n.tick(10.0, None);
    assert!(n.toasts().is_empty());
    // A different kind or text stacks.
    let a = n.note(20.0, NoticeKind::Info, "Reset");
    let b = n.note(20.0, NoticeKind::Warning, "Reset");
    let c = n.note(20.0, NoticeKind::Warning, "Reset now");
    assert_eq!(card_ids(&n), vec![a, b, c]);
    // Only the newest card counts.
    let d = n.note(20.0, NoticeKind::Info, "Reset");
    assert_ne!(d, a);
}

/// R29: the shell's plain note and its toast for the same event show once,
/// with the toast's action, whichever comes first.
#[test]
fn a_note_and_its_toast_show_once_with_the_action() {
    let show = || NoticeAction::ShowStage(Stage::Run);
    // A breakpoint stop in Write: the note, then the toast with Show.
    let mut n = Notifier::default();
    n.note(1.0, NoticeKind::Info, "Paused at breakpoint");
    n.push(1.0, NoticeBuilder::new(NoticeKind::Info, "Paused at breakpoint").toast().action(show()));
    assert_eq!(n.toasts().len(), 1);
    assert!(matches!(n.toasts()[0].action, Some(NoticeAction::ShowStage(Stage::Run))));
    // A runtime error in Write: the toast with Show, then the note (which would open Messages).
    let mut n = Notifier::default();
    n.push(1.0, NoticeBuilder::new(NoticeKind::Error, "Runtime error").detail("(see Messages)").toast().action(show()));
    n.note(1.0, NoticeKind::Error, "Runtime error - see Messages");
    assert_eq!(n.toasts().len(), 1);
    assert!(matches!(n.toasts()[0].action, Some(NoticeAction::ShowStage(Stage::Run))), "the toast's own action");
    assert_eq!(n.status_note(1.0).map(|s| s.text), Some("Runtime error (see Messages)".to_string()));
    // An automatic assembly failure: the note, then after_assemble's toast.
    let mut n = Notifier::default();
    n.note(1.0, NoticeKind::Error, "Assembly failed: 1 error (see Messages)");
    let toast = NoticeBuilder::new(NoticeKind::Error, "Assembly failed: 1 error")
        .detail("(see Messages)")
        .toast()
        .action(NoticeAction::OpenMessages);
    n.push(1.0, toast);
    assert_eq!(n.toasts().len(), 1);
    // An input wait in Write: the toast with Go to console, then the status-only note.
    let mut n = Notifier::default();
    let text = "Waiting for input: enter an integer in the Console, then press Enter.";
    n.push(1.0, NoticeBuilder::new(NoticeKind::Warning, text).toast().action(NoticeAction::GoToConsole));
    n.note(1.0, NoticeKind::Warning, text);
    assert_eq!(n.toasts().len(), 1);
    assert!(matches!(n.toasts()[0].action, Some(NoticeAction::GoToConsole)));
    assert_eq!(n.status_note(1.0).map(|s| s.text), Some(text.to_string()));
    // A plain status note given earlier the same frame gives way to an equal card.
    let mut n = Notifier::default();
    let quiet = n.push(1.0, NoticeBuilder::new(NoticeKind::Info, "Stop"));
    n.push(1.0, NoticeBuilder::new(NoticeKind::Info, "Stop").toast().action(show()));
    n.trigger(quiet);
    assert!(n.take_triggered().is_empty());
    assert_eq!(n.toasts().len(), 1);
}

#[test]
fn an_undo_card_cannot_be_used_after_it_expires() {
    let mut n = Notifier::default();
    let id = n.push(0.0, NoticeBuilder::new(NoticeKind::Info, "Removed 4 breakpoints").toast().action(undo()));
    assert!(n.toasts()[0].is_undo());
    n.tick(0.0, None);
    n.tick(UNDO_SECONDS, None);
    assert!(n.toasts().is_empty());
    n.trigger(id);
    assert!(n.take_triggered().is_empty(), "nothing to undo any more");
    // Within its time it undoes once.
    let id = n.push(20.0, NoticeBuilder::new(NoticeKind::Info, "Layout reset").toast().action(undo()));
    n.tick(29.0, None);
    n.trigger(id);
    assert!(matches!(n.take_triggered().as_slice(), [NoticeAction::Undo(UndoToken::Breakpoints(_))]));
    assert!(n.toasts().is_empty());
}

/// Two equal Undo notices (Clear breakpoints twice, same count): one card,
/// and its Undo restores what the newest clear removed.
#[test]
fn an_equal_undo_notice_takes_the_newest_undo_data() {
    let book = |line: usize| {
        let mut b = crate::breakpoint_list::BreakpointBook::default();
        b.record_hit(line as u32 * 4);
        NoticeAction::Undo(UndoToken::Breakpoints(Box::new(b)))
    };
    let hits = |a: &NoticeAction| match a {
        NoticeAction::Undo(UndoToken::Breakpoints(b)) => (b.hits(4), b.hits(8)),
        _ => panic!("an Undo"),
    };
    let mut n = Notifier::default();
    let first = n.push(0.0, NoticeBuilder::new(NoticeKind::Info, "Removed 1 breakpoint").toast().action(book(1)));
    let again = n.push(3.0, NoticeBuilder::new(NoticeKind::Info, "Removed 1 breakpoint").toast().action(book(2)));
    assert_eq!(again, first, "one card");
    assert_eq!(hits(n.toasts()[0].action.as_ref().expect("Undo")), (0, 1), "the newest clear's data");
    // A plain duplicate keeps the Undo.
    n.note(4.0, NoticeKind::Info, "Removed 1 breakpoint");
    n.tick(4.0 + UNDO_SECONDS - 0.1, None);
    n.trigger(first);
    assert!(matches!(n.take_triggered().as_slice(), [a] if hits(a) == (0, 1)));
}

#[test]
fn split_note_finds_title_and_detail() {
    let split = |t: &str| split_note(t);
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(split("Assembly failed: 3 errors (see Messages)"), pair("Assembly failed: 3 errors", SEE_MESSAGES));
    assert_eq!(split("Save failed - see Messages"), pair("Save failed", SEE_MESSAGES));
    assert_eq!(split("Export failed - see Messages"), pair("Export failed", SEE_MESSAGES));
    assert_eq!(split("Runtime error - see Messages"), pair("Runtime error", SEE_MESSAGES));
    assert_eq!(
        split("Nothing to export yet: assemble (F3) and run the program first."),
        pair("Nothing to export yet:", "assemble (F3) and run the program first.")
    );
    assert_eq!(split("Reset"), pair("Reset", ""));
    assert_eq!(split("Breakpoint set at fact.asm:12"), pair("Breakpoint set at fact.asm:12", ""));
    assert_eq!(split("Trailing: "), pair("Trailing:", ""));
    // The status text is the original note (except "- see Messages", WN §4.3).
    for text in ["Run speed: 30/s", "Nothing to undo.", "Waiting for input: press a key in the Console."] {
        let (title, detail) = split(text);
        assert_eq!(joined(&title, &detail), text);
    }
}

/// One check per row of the WN §4.3 table.
#[test]
fn every_policy_row() {
    use NoticeKind::{Error, Info, Success, Warning};
    use Surface::{StatusOnly, Toast};
    // Info cards (D3).
    for text in ["New file", "Paused", "Reset", "Reached the cursor line", "Paused at breakpoint", "Layout reset"] {
        assert_eq!(titled(&classify(Info, text)), (Info, text, "", Toast), "{text}");
    }
    let include = "That is line 4 of macros.asm (an .include'd file).";
    assert_eq!(classify(Info, include).surface, Toast);
    // Success: opened, example, saved, exported, assembled, a finished program.
    for text in ["Opened lab2.asm", "Saved fact.asm", "Exported fact_text.hex", "Assembled successfully"] {
        assert_eq!(titled(&classify(Success, text)), (Success, text, "", Toast), "{text}");
    }
    assert_eq!(
        titled(&classify(Success, "Example: Recursive factorial")),
        (Success, "Example:", "Recursive factorial", Toast)
    );
    assert_eq!(classify(Success, "Program finished normally (exit code 0).").surface, Toast);
    // Every Warning, split at the first ": ".
    assert_eq!(
        titled(&classify(Warning, "Nothing to export yet: assemble (F3) and run the program first.")),
        (Warning, "Nothing to export yet:", "assemble (F3) and run the program first.", Toast)
    );
    assert_eq!(titled(&classify(Warning, "Nothing to undo.")), (Warning, "Nothing to undo.", "", Toast));
    assert!(classify(Warning, "Nothing to undo.").action.is_none());
    // Errors: Open Messages where the text says "see Messages".
    for (text, title) in [
        ("Assembly failed: 3 errors (see Messages)", "Assembly failed: 3 errors"),
        ("Save failed - see Messages", "Save failed"),
        ("Export failed - see Messages", "Export failed"),
        ("Runtime error - see Messages", "Runtime error"),
    ] {
        let n = classify(Error, text);
        assert_eq!(titled(&n), (Error, title, SEE_MESSAGES, Toast), "{text}");
        assert!(matches!(n.action, Some(NoticeAction::OpenMessages)), "{text}");
    }
    for text in ["Could not open lab9.asm", "That example does not exist.", "Fix the assembly errors before exporting."]
    {
        let n = classify(Error, text);
        assert_eq!((n.surface, n.action.is_none()), (Toast, true), "{text}");
    }
    // Status only: running to, assembled-next hints, step results, breakpoints, input waits, run speed.
    for (kind, text) in [
        (Info, "Running to main+8"),
        (Info, "Assembled. Next: main (li $v0, 5). Press F7 again to execute it."),
        (Info, "Stepping over the call at main+12…"),
        (Info, "Stepped over the call (9 instructions)"),
        (Info, "Returned to the caller (4 instructions)"),
        (Info, "Breakpoint set at fact.asm line 34"),
        (Info, "Breakpoint removed from fact.asm line 34"),
        (Warning, "Waiting for input: enter an integer in the Console, then press Enter."),
        (Info, "Run speed: 30/s"),
        (Info, "Running again from the start"),
        (Info, "Removed 4 breakpoints"),
    ] {
        assert_eq!(classify(kind, text).surface, StatusOnly, "{text}");
    }
}

#[test]
fn note_applies_the_policy() {
    let mut n = Notifier::default();
    n.note(0.0, NoticeKind::Error, "Save failed - see Messages");
    let card = &n.toasts()[0];
    assert_eq!((card.title.as_str(), card.detail.as_str()), ("Save failed", SEE_MESSAGES));
    assert!(matches!(card.action, Some(NoticeAction::OpenMessages)));
    assert_eq!(card.ttl, None);
    assert_eq!(n.status_note(0.0).map(|s| s.text), Some("Save failed (see Messages)".to_string()));
    n.note(0.0, NoticeKind::Info, "Stepped over the call (3 instructions)");
    assert_eq!(n.toasts().len(), 1);
    assert_eq!(n.status_note(0.0).map(|s| s.text), Some("Stepped over the call (3 instructions)".to_string()));
}

/// While held (a modal covers the toasts), no card's timer runs; afterwards
/// each card lives the rest of its time (R70, R75).
#[test]
fn held_timers_wait_for_the_modal_to_close() {
    let mut n = Notifier::default();
    n.tick(0.0, None);
    let info = n.push(0.0, NoticeBuilder::new(NoticeKind::Info, "Paused").toast());
    let undo =
        n.push(0.0, NoticeBuilder::new(NoticeKind::Info, "Settings restored to defaults").toast().action(undo()));
    n.hold_timers(true);
    for t in 1..=60 {
        n.tick(f64::from(t), None);
    }
    assert_eq!(card_ids(&n), vec![info, undo], "nothing expires under a modal");
    n.hold_timers(false);
    n.tick(65.0, None);
    assert_eq!(card_ids(&n), vec![info, undo], "the 6 s card still shows 5 s after the modal closed");
    n.tick(66.5, None);
    assert_eq!(card_ids(&n), vec![undo], "and is gone after 6 s");
    n.tick(69.0, None);
    assert_eq!(card_ids(&n), vec![undo], "the Undo card keeps its 10 s");
    n.tick(70.5, None);
    assert!(card_ids(&n).is_empty());
}
