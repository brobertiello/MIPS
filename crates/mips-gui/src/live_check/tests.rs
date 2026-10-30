//! `LiveChecker`: debounce on a fake clock, latest wins, the assembly copy,
//! and checks off the UI thread (WA §2.3, §10; PLAN §7).

use super::*;
use crate::build_report::LintKind;

const BROKEN: &str = "main: addd $t0, $t1, $t2\n";

fn opts() -> AsmOptions {
    AsmOptions::default()
}

fn edit(doc: &mut Document, text: &str) {
    doc.text = text.to_string();
    doc.mark_edited();
}

fn held() -> LiveChecker {
    LiveChecker { mode: Mode::Held, ..LiveChecker::default() }
}

#[test]
fn checks_wait_for_a_pause_in_typing() {
    let mut doc = Document::new(BROKEN.into(), None);
    let mut c = LiveChecker::new_inline();
    let again = c.tick(&mut doc, &opts(), true, 0.0);
    assert!(again.is_some_and(|d| (d.as_secs_f64() - DEBOUNCE_SECS).abs() < 1e-6), "{again:?}");
    assert!(doc.live.pending, "a check is due");
    assert_eq!(doc.live_checked_at(), None);
    c.tick(&mut doc, &opts(), true, 0.2);
    assert_eq!(doc.live_checked_at(), None, "still typing");
    assert_eq!(c.tick(&mut doc, &opts(), true, 0.36), None);
    assert!(doc.live_checked_at().is_some());
    assert_eq!(doc.live.revision, doc.revision);
    assert_eq!(doc.live.diagnostics.len(), 1);
    assert!(!doc.live.pending);
    let problems = doc.problems();
    assert!(problems.from_live);
    assert_eq!((problems.errors, problems.warnings), (1, 0));
    // Typing again: the old result stays until the new one lands.
    let checked = doc.revision;
    edit(&mut doc, "main: add $t0, $t1, $t2\n");
    c.tick(&mut doc, &opts(), true, 0.5);
    assert_eq!(doc.live.revision, checked, "the older result is still shown");
    assert_eq!(doc.problems().errors, 1);
    c.tick(&mut doc, &opts(), true, 0.8);
    assert_eq!(doc.live.revision, checked);
    c.tick(&mut doc, &opts(), true, 0.86);
    assert_eq!(doc.live.revision, doc.revision);
    assert_eq!(doc.problems().errors, 0);
    assert_eq!(c.jobs_started(), 2);
    // Nothing changed: no more jobs.
    c.tick(&mut doc, &opts(), true, 5.0);
    assert_eq!(c.jobs_started(), 2);
}

#[test]
fn nothing_is_checked_while_disabled() {
    let mut doc = Document::new(BROKEN.into(), None);
    let mut c = LiveChecker::new_inline();
    for t in [0.0, 1.0, 2.0] {
        assert_eq!(c.tick(&mut doc, &opts(), false, t), None);
    }
    assert_eq!((c.jobs_started(), doc.live.pending), (0, false));
    // Enabled again (the program stopped): the overdue check runs at once.
    c.tick(&mut doc, &opts(), true, 3.0);
    assert_eq!(c.jobs_started(), 1);
}

#[test]
fn the_latest_revision_wins() {
    let mut doc = Document::new(BROKEN.into(), None);
    let mut c = held();
    c.tick(&mut doc, &opts(), true, 0.0);
    c.tick(&mut doc, &opts(), true, 0.4);
    let first = doc.revision;
    assert_eq!(c.jobs_started(), 1, "revision {first} runs");
    edit(&mut doc, "main: nop\n");
    c.tick(&mut doc, &opts(), true, 0.5);
    c.tick(&mut doc, &opts(), true, 0.9);
    assert!(c.busy());
    edit(&mut doc, "main: jal nowhere\n");
    c.tick(&mut doc, &opts(), true, 1.0);
    c.tick(&mut doc, &opts(), true, 1.4);
    assert_eq!(c.jobs_started(), 1, "both newer revisions wait; the second replaced the first");
    assert!(doc.live.pending);
    // The running job finishes: its (older) result is shown, then the latest starts.
    c.finish_running(&mut doc);
    assert_eq!(doc.live.revision, first);
    assert_eq!(c.jobs_started(), 2);
    c.finish_running(&mut doc);
    assert_eq!(doc.live.revision, doc.revision);
    assert!(doc.live.diagnostics[0].message.starts_with("label 'nowhere' is not defined"));
    c.tick(&mut doc, &opts(), true, 2.0);
    assert!(!doc.live.pending);
    assert_eq!(c.jobs_started(), 2, "the middle revision never ran");
}

#[test]
fn results_for_another_document_are_dropped() {
    let mut doc = Document::new(BROKEN.into(), None);
    let mut other = Document::new("main: nop\n".into(), None);
    let mut c = held();
    c.tick(&mut doc, &opts(), true, 0.0);
    c.tick(&mut doc, &opts(), true, 0.4);
    c.finish_running(&mut other);
    assert_eq!(other.live_checked_at(), None);
}

#[test]
fn an_assembly_of_the_revision_counts_as_a_check() {
    let mut doc = Document::new(BROKEN.into(), None);
    let mut c = LiveChecker::new_inline();
    let live = LiveState { revision: doc.revision, ..LiveState::default() };
    doc.set_live(live, LiveKey { revision: doc.revision, opts: opts(), lints: true }, SystemTime::now());
    c.tick(&mut doc, &opts(), true, 0.0);
    c.tick(&mut doc, &opts(), true, 1.0);
    assert_eq!(c.jobs_started(), 0, "no duplicate job");
    assert!(!doc.live.pending);
    // Other options (delay slots on) need a new check of the same text.
    let slots = AsmOptions { delay_slots: true, ..opts() };
    c.tick(&mut doc, &slots, true, 2.0);
    c.tick(&mut doc, &slots, true, 2.4);
    assert_eq!(c.jobs_started(), 1);
    assert_eq!(doc.live_key().map(|k| k.opts.delay_slots), Some(true));
}

#[test]
fn lints_run_on_each_result() {
    let src = ".data\nbuffer: .space 64\n.text\nmain: beq $t0, $zero, main\n      li $v0, 10\n      syscall\n";
    let mut doc = Document::new(src.into(), None);
    let mut c = LiveChecker::new_inline();
    c.tick(&mut doc, &opts(), true, 0.0);
    c.tick(&mut doc, &opts(), true, 0.4);
    let kinds: Vec<LintKind> = doc.live.lints.iter().map(|l| l.kind).collect();
    assert_eq!(kinds, vec![LintKind::UnusedLabel, LintKind::DelaySlot]);
    assert_eq!(doc.problems().warnings, 2, "every lint counts as a warning");
    // Extra checks turned off: checked again, without lints.
    doc.set_problem_options(true, false);
    assert_eq!(doc.problems().warnings, 0, "hidden at once");
    c.tick(&mut doc, &opts(), true, 1.0);
    c.tick(&mut doc, &opts(), true, 1.4);
    assert_eq!(c.jobs_started(), 2);
    assert!(doc.live.lints.is_empty());
}

/// PLAN §7: the check runs off the UI thread (the worker is asserted, no timing).
#[test]
fn a_large_file_is_checked_on_the_worker_thread() {
    let ex = crate::examples::EXAMPLES.iter().map(|e| e.source).collect::<Vec<_>>().join("\n");
    let mut text = String::new();
    while text.lines().count() < 1_856 {
        text.push_str(&ex);
    }
    let text: String = text.lines().take(1_856).map(|l| format!("{l}\n")).collect();
    let mut doc = Document::new(text, None);
    let mut c = LiveChecker::new();
    c.tick(&mut doc, &opts(), true, 0.0);
    let again = c.tick(&mut doc, &opts(), true, 0.4);
    assert_eq!(c.jobs_started(), 1);
    assert!(c.busy(), "handed to the worker");
    assert_eq!(doc.live_checked_at(), None, "tick returned without waiting for the check");
    assert!(again.is_some(), "the shell is asked to look again");
    let mut t = 0.4;
    for _ in 0..6_000 {
        if doc.live_checked_at().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
        t += 0.005;
        c.tick(&mut doc, &opts(), true, t);
    }
    assert!(doc.live_checked_at().is_some(), "the worker finished");
    assert_eq!(doc.live.revision, doc.revision);
    assert!(c.last_job_thread().is_some_and(|id| id != std::thread::current().id()), "ran on another thread");
    assert!(!c.busy());
}
