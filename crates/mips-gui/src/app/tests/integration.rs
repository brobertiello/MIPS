//! Integration tests (wave 9): the toast policy at its real call sites, the
//! stage-yank cards, the sticky "Assembly failed" card, the keys from every
//! stage, the session-restore cards, log sources and reveals, and the shell
//! details of R28, R41, R70 and R76.

use super::*;
use crate::app::export::ExportTarget;
use crate::notify::{Notice, NoticeAction, NoticeKind};
use crate::panels::log::LogSource;
use crate::settings::SettingsFocus;
use crate::toasts::action_label;
use crate::workbench::Stage;

/// `main` calls the recursive `fact(4)`; line 10 is `li $v0, 1` inside `fact`.
const FACT: &str = "        .text\nmain:   li   $a0, 4\n        jal  fact\n        move $s0, $v0\n        li   $v0, 10\n        \
                    syscall\nfact:   addi $sp, $sp, -8\n        sw   $ra, 4($sp)\n        sw   $a0, 0($sp)\n        \
                    li   $v0, 1\n        blez $a0, done\n        addi $a0, $a0, -1\n        jal  fact\n        \
                    lw   $a0, 0($sp)\n        mul  $v0, $v0, $a0\ndone:   lw   $ra, 4($sp)\n        \
                    addi $sp, $sp, 8\n        jr   $ra\n";

const READ: &str = "main:   li $v0, 5\n        syscall\n        li $v0, 10\n        syscall\n";
const CRASH: &str = "main:   lw $t0, 1($zero)\n";
const STUCK: &str = "        .text\nmain:   li $t0, 0x7fffffff\nloop:   addi $t1, $t0, 1\n        j loop\n        \
                     .ktext 0x80000180\n        eret\n";

/// What a card shows: kind, text (title + detail), action label, lifetime.
type Card = (NoticeKind, String, Option<&'static str>, Option<f64>);

fn card(n: &Notice) -> Card {
    (n.kind, n.text(), n.action.as_ref().map(action_label), n.ttl)
}

fn cards(h: &Harness) -> Vec<Card> {
    h.app.shell.notifier.toasts().iter().map(card).collect()
}

fn newest(h: &Harness) -> Option<Card> {
    h.app.shell.notifier.toasts().last().map(card)
}

/// Forget every notice so far.
fn fresh(h: &mut Harness) {
    h.app.shell.notifier = Notifier::default();
}

fn run_until_stopped(h: &mut Harness) {
    for _ in 0..100 {
        if !h.app.run.running {
            return;
        }
        h.frame();
    }
    panic!("still running");
}

/// `actions` given in Run in one frame, then `stage` shown, at full speed:
/// the stop they lead to is seen in `stage` (as in `running_into_a_breakpoint`).
fn stop_seen_in(h: &mut Harness, stage: Stage, actions: Vec<Action>) {
    h.app.settings.run_speed = 0;
    h.act(Action::SwitchStage(Stage::Run));
    h.app.actions.extend(actions);
    h.app.actions.push(Action::SwitchStage(stage));
    h.frames(3);
}

/// WN §4.3 / D3: which notes become cards, with the real call sites.
#[test]
fn toasts_follow_the_surface_policy() {
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    assert_eq!(newest(&h), Some((NoticeKind::Success, "Assembled successfully".into(), None, Some(6.0))));
    // Step results, breakpoints set and the run speed stay in the status bar.
    fresh(&mut h);
    h.act(Action::Step);
    h.act(Action::StepOver);
    run_until_stopped(&mut h);
    assert!(h.status_note().is_some_and(|n| n.text.starts_with("Stepped over the call (")));
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 4)));
    assert!(h.status_note().is_some_and(|n| n.text.starts_with("Breakpoint set at")));
    h.app.shell.commands.push(Command::SetSpeed(30));
    h.frame();
    assert!(h.status_note().is_some_and(|n| n.text.starts_with("Run speed")));
    assert!(cards(&h).is_empty(), "no card: {:?}", cards(&h));
    // The discrete Info events are cards for 6 s.
    h.app.settings.run_speed = 1;
    h.act(Action::Run);
    h.act(Action::Pause);
    assert_eq!(newest(&h), Some((NoticeKind::Info, "Paused".into(), None, Some(6.0))));
    h.act(Action::Reset);
    assert_eq!(newest(&h), Some((NoticeKind::Info, "Reset".into(), None, Some(6.0))));
    // Layout reset: an Undo card for 10 s (no explicit lifetime at the call site, R44).
    h.app.shell.commands.push(Command::ResetLayout);
    h.frame();
    assert_eq!(newest(&h), Some((NoticeKind::Info, "Layout reset".into(), Some("Undo"), Some(10.0))));
    // Warnings split at the first ": ".
    fresh(&mut h);
    let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
    let mut blank = Harness::with_source(FACT);
    let blank_ctx = blank.ctx.clone();
    blank.app.export_as(&blank_ctx, &frame, ExportKind::MemoryRange, None);
    let n = blank.app.shell.notifier.toasts().last().expect("a warning card").clone();
    assert_eq!((n.kind, n.title.as_str()), (NoticeKind::Warning, "Nothing to export yet:"));
    assert_eq!(n.detail, "assemble (F3) and run the program first.");
    // An export: "Exported {file}" + "{n} bytes" (WN §4.3).
    let dir = std::env::temp_dir().join(format!("mips-gui-integration-export-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let data = h.app.export_data(&ctx, ExportKind::TextHex).expect("the text segment");
    let size = data.len();
    let target = ExportTarget::for_kind(ExportKind::TextHex, "fact_text.hex".into());
    h.app.write_export(&ctx, dir.join("fact_text.hex"), &target, data);
    let n = h.app.shell.notifier.toasts().last().expect("a success card").clone();
    assert_eq!((n.kind, n.title.as_str()), (NoticeKind::Success, "Exported fact_text.hex"));
    assert_eq!(n.detail, format!("{size} bytes"));
    let logged = h.app.log.entries.last().unwrap();
    assert_eq!((logged.source, logged.kind), (LogSource::File, LogKind::Success));
    std::fs::remove_dir_all(&dir).unwrap();
    // Errors are sticky and point at Messages.
    h.app.doc.text.push_str("        bogus $t0\n");
    h.app.doc.mark_edited();
    h.act(Action::Assemble);
    let (kind, text, action, ttl) = newest(&h).expect("an error card");
    assert_eq!((kind, action, ttl), (NoticeKind::Error, Some("Open Messages"), None));
    assert_eq!(text, "Assembly failed: 1 error (see Messages)");
    // One card for the failure, not a note and a card (R29).
    let failures = cards(&h).iter().filter(|c| c.1.starts_with("Assembly failed")).count();
    assert_eq!(failures, 1);
}

/// SS §5.7: stops seen in Write give cards with Show (Run) or Go to console;
/// in Run the same stops focus their tab and give the plain policy card.
#[test]
fn stage_yank_toasts() {
    let show = Some("Show");
    // A breakpoint, seen in Write: its place and hit count, and Show.
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    h.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 10)));
    fresh(&mut h);
    stop_seen_in(&mut h, Stage::Write, vec![Action::Run]);
    assert_eq!(h.app.workbench.stage, Stage::Write, "never yanked out of Write");
    let place = format!("{} line 10 · hit 1 time", h.app.file_name_of(0));
    assert_eq!(newest(&h), Some((NoticeKind::Info, format!("Paused at breakpoint {place}"), show, Some(6.0))));
    // The next hit, seen in Run: the Code view in front, a card without Show.
    fresh(&mut h);
    stop_seen_in(&mut h, Stage::Run, vec![Action::Run]);
    assert!(h.app.workbench.is_active(Tab::Code));
    let (_, text, action, _) = newest(&h).expect("a card");
    assert_eq!((text.ends_with("hit 2 times"), action), (true, None), "{text}");
    // Show switches to Run.
    stop_seen_in(&mut h, Stage::Write, vec![Action::Run]);
    let id = h.app.shell.notifier.toasts().last().unwrap().id;
    h.app.shell.notifier.trigger(id);
    h.frame();
    assert_eq!(h.app.workbench.stage, Stage::Run, "Show");

    // Run to cursor, seen in Write.
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    let line5 = h.app.machine.program.as_ref().unwrap().first_address_for_line(SourceLoc::new(0, 5)).unwrap();
    fresh(&mut h);
    stop_seen_in(&mut h, Stage::Write, vec![Action::RunTo(line5)]);
    assert_eq!(newest(&h), Some((NoticeKind::Info, "Reached the cursor line".into(), show, Some(6.0))));
    // The halt, seen in Write.
    fresh(&mut h);
    stop_seen_in(&mut h, Stage::Write, vec![Action::Run]);
    let (kind, text, action, _) = newest(&h).expect("a card");
    assert_eq!((kind, action), (NoticeKind::Success, show));
    assert!(text.starts_with("Program finished normally"), "{text}");

    // A runtime error: Show in Write; in Run, Open Messages, the Messages tab and the entry revealed.
    for (stage, action) in [(Stage::Write, show), (Stage::Run, Some("Open Messages"))] {
        let mut h = Harness::with_source(CRASH);
        h.act(Action::Assemble);
        fresh(&mut h);
        stop_seen_in(&mut h, stage, vec![Action::Run]);
        let cards = cards(&h);
        assert_eq!(cards.len(), 1, "one card, not a note and a card (R29): {cards:?}");
        assert_eq!(cards[0], (NoticeKind::Error, "Runtime error (see Messages)".into(), action, None), "{stage:?}");
        if stage == Stage::Run {
            assert!(h.app.workbench.is_active(Tab::Messages));
        }
    }
    // An input wait: Go to console in Write (once per wait), a status note in Run.
    let mut h = Harness::with_source(READ);
    h.act(Action::Assemble);
    fresh(&mut h);
    stop_seen_in(&mut h, Stage::Write, vec![Action::Run]);
    let (kind, text, action, _) = newest(&h).expect("a card");
    assert_eq!((kind, action), (NoticeKind::Warning, Some("Go to console")));
    assert!(text.starts_with("Waiting for input"), "{text}");
    let mut h = Harness::with_source(READ);
    h.act(Action::Assemble);
    fresh(&mut h);
    stop_seen_in(&mut h, Stage::Run, vec![Action::Run]);
    assert!(cards(&h).is_empty(), "{:?}", cards(&h));
    assert!(h.status_note().is_some_and(|n| n.kind == NoteKind::Warning && n.text.starts_with("Waiting for input")));
    assert!(h.app.workbench.is_active(Tab::Console));
}

/// R44: the sticky "Assembly failed" card goes when a later assembly
/// succeeds or another document becomes current.
#[test]
fn the_assembly_failed_card_goes_on_success_or_another_document() {
    let failed = |h: &Harness| cards(h).iter().any(|c| c.1.starts_with("Assembly failed"));
    let mut h = Harness::with_source("main:   bogus\n");
    h.act(Action::Assemble);
    assert!(failed(&h));
    // A failure with another error count replaces the card: never two of them.
    h.app.doc.text = "main:   bogus\n        bogus\n".to_string();
    h.app.doc.mark_edited();
    h.act(Action::Assemble);
    let shown: Vec<String> = cards(&h).into_iter().map(|c| c.1).filter(|t| t.starts_with("Assembly failed")).collect();
    assert_eq!(shown, ["Assembly failed: 2 errors (see Messages)"]);
    h.app.doc.text = FACT.to_string();
    h.app.doc.mark_edited();
    h.act(Action::Assemble);
    assert!(!failed(&h), "a later success dismisses it");
    h.app.doc.text = "main:   bogus\n".to_string();
    h.app.doc.mark_edited();
    h.act(Action::Step); // an automatic assembly fails
    assert!(failed(&h));
    h.app.doc.dirty = false;
    h.act(Action::NewFile);
    assert!(!failed(&h), "another document dismisses it");
}

/// The shell's keys work from every stage (SS §10): F3, the run keys (which
/// show Run once they did something), F9 (stays) and Ctrl+1/2/3.
#[test]
fn keys_work_from_every_stage() {
    let none = egui::Modifiers::NONE;
    for from in Stage::ALL {
        let mut h = Harness::with_source(FACT);
        h.act(Action::SwitchStage(from));
        h.app.workbench.switch(from);
        h.frame_with(vec![key(egui::Key::F3, none)], |_| {});
        assert!(h.app.machine.program.is_some(), "F3 from {from:?}");
        for k in [egui::Key::F7, egui::Key::F10, egui::Key::F8, egui::Key::F11, egui::Key::F12, egui::Key::F5] {
            h.app.workbench.switch(from);
            h.frame_with(vec![key(k, none)], |_| {});
            run_until_stopped(&mut h);
            assert_eq!(h.app.workbench.stage, Stage::Run, "{k:?} from {from:?}");
        }
        for (k, stage) in
            [(egui::Key::Num1, Stage::Write), (egui::Key::Num2, Stage::Assemble), (egui::Key::Num3, Stage::Run)]
        {
            h.app.workbench.switch(from);
            h.frame_with(vec![key(k, egui::Modifiers::COMMAND)], |_| {});
            assert_eq!(h.app.workbench.stage, stage, "Ctrl+{k:?} from {from:?}");
        }
    }
    // F9 toggles a breakpoint without leaving the stage.
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    h.put_cursor_on_line(4);
    for from in [Stage::Write, Stage::Assemble] {
        h.app.workbench.switch(from);
        let before = h.app.machine.breakpoints.len();
        h.frame_with(vec![key(egui::Key::F9, none)], |_| {});
        assert_ne!(h.app.machine.breakpoints.len(), before, "F9 in {from:?}");
        assert_eq!(h.app.workbench.stage, from);
    }
}

/// WN §4.4, SS §9.5, R75: the session-restore cards, held while Welcome is
/// open; a file that is gone also leaves Recent.
#[test]
fn session_restore_cards() {
    let mut h = Harness::with_welcome();
    fresh(&mut h);
    let draft = Session {
        text: Some("# draft\n".into()),
        dirty: true,
        draft_at: Some(std::time::SystemTime::now()),
        ..Default::default()
    };
    h.app.restore_session(Some(draft));
    let missing = PathBuf::from("Z:/definitely/gone/lab2.asm");
    h.app.settings.recent_files = vec![missing.clone(), PathBuf::from("kept.asm")];
    h.app.restore_session(Some(Session { file: Some(missing.clone()), ..Default::default() }));
    assert_eq!(h.app.settings.recent_files, vec![PathBuf::from("kept.asm")], "the gone file left Recent");
    let shown = h.app.shell.notifier.toasts().to_vec();
    assert_eq!(shown.len(), 2);
    assert!(shown[0].detail.starts_with("Restored your unsaved draft of untitled.asm from "), "{}", shown[0].detail);
    assert!(matches!(shown[0].action, Some(NoticeAction::Dismiss)));
    assert_eq!(shown[1].kind, NoticeKind::Warning);
    assert_eq!(shown[1].detail, format!("Couldn’t reopen {} — it was removed from Recent.", missing.display()));
    // Held while Welcome covers them: a minute later they are still there.
    h.frame();
    h.time += 60.0;
    h.frames(2);
    assert_eq!(h.app.shell.notifier.toasts().len(), 2, "held under Welcome");
    // Their 10 s start when Welcome closes.
    h.app.shell.windows.show_welcome = false;
    h.frame();
    h.time += 9.0;
    h.frame();
    assert_eq!(h.app.shell.notifier.toasts().len(), 2, "9 s after Welcome closed");
    h.time += 2.0;
    h.frame();
    assert!(h.app.shell.notifier.toasts().is_empty(), "gone 10 s after Welcome closed");
}

/// R70: the Settings ▸ Restore defaults Undo card waits under the Settings
/// window, and the window is told why a settings change reassembled.
#[test]
fn settings_cards_and_the_reassemble_reason() {
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    h.act(Action::OpenSettingsAt(SettingsFocus::DelaySlots));
    assert!(h.app.shell.windows.settings_ui.open);
    let undo = crate::notify::NoticeBuilder::new(NoticeKind::Info, crate::settings_ui::RESTORED_TITLE)
        .toast()
        .action(NoticeAction::Undo(crate::notify::UndoToken::Settings(Box::default())));
    h.app.shell.notifier.push(h.time, undo);
    let restored = |h: &Harness| cards(h).iter().any(|c| c.1 == crate::settings_ui::RESTORED_TITLE);
    h.frame();
    h.time += 60.0;
    h.frames(2);
    assert!(restored(&h), "held under Settings");
    // A reassembling change made while the window is open is told there.
    h.app.shell.commands.push(Command::Toggle(SettingToggle::DelaySlots));
    h.frame();
    assert!(h.app.shell.last_reassemble_reason.as_deref().is_some_and(|r| r.starts_with("Delay slots turned")));
    h.app.shell.windows.settings_ui.open = false;
    h.frame();
    assert_eq!(h.app.shell.last_reassemble_reason, None, "only while the window stays open");
    h.time += 9.0;
    h.frame();
    assert!(restored(&h), "9 s after Settings closed");
    h.time += 2.0;
    h.frame();
    assert!(!restored(&h), "gone 10 s after Settings closed");
}

/// RB §10.1: log sources, labels and reveals.
#[test]
fn log_sources_labels_and_reveals() {
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    let summary = h.app.log.entries.iter().find(|e| e.kind == LogKind::Success).expect("the summary");
    assert_eq!(summary.source, LogSource::Assemble);
    // Step Over: the result is logged at the call's line, from Run, and revealed.
    h.act(Action::Step);
    h.act(Action::StepOver);
    run_until_stopped(&mut h);
    let reveal = h.app.log.take_reveal().expect("revealed");
    let entry = &h.app.log.entries[reveal];
    assert!(entry.text.starts_with("Stepped over the call"), "{}", entry.text);
    assert_eq!((entry.source, entry.loc), (LogSource::Run, Some(SourceLoc::new(0, 3))));
    // The halt, from Run.
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    run_until_stopped(&mut h);
    let halt = h.app.log.entries.iter().rev().find(|e| e.text.starts_with("Program finished")).expect("logged");
    assert_eq!(halt.source, LogSource::Run);
    // Saving, from File.
    let path = std::env::temp_dir().join(format!("mips-gui-integration-save-{}.asm", std::process::id()));
    let ctx = h.ctx.clone();
    assert!(h.app.write_document(&ctx, &path));
    assert_eq!(h.app.log.entries.last().map(|e| e.source), Some(LogSource::File));
    std::fs::remove_file(&path).unwrap();
    // A runtime error: from Run, revealed in Messages (seen in Write, so
    // the Messages tab has not taken the reveal yet).
    let mut h = Harness::with_source(CRASH);
    h.act(Action::Assemble);
    stop_seen_in(&mut h, Stage::Write, vec![Action::Run]);
    let index = h.app.log.take_reveal().expect("revealed");
    let entry = &h.app.log.entries[index];
    assert_eq!((entry.kind, entry.source), (LogKind::Error, LogSource::Run));
    // A handler stuck on the same instruction: once paused, one Error labelled "Exception".
    let mut h = Harness::with_source(STUCK);
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    h.frames(3);
    h.act(Action::Pause);
    h.frame();
    let stuck: Vec<&LogEntry> = h.app.log.entries.iter().filter(|e| e.label == Some("Exception")).collect();
    assert_eq!(stuck.len(), 1, "once");
    assert_eq!(stuck[0].kind, LogKind::Error);
    assert_eq!(
        stuck[0].text,
        "Arithmetic overflow in addi \u{2014} your handler returns to the same addi every time (EPC not advanced)"
    );
    assert_eq!(stuck[0].loc, Some(SourceLoc::new(0, 3)));
    let runtime = h.app.log.entries.iter().filter(|e| e.kind == LogKind::Runtime).count();
    assert_eq!(runtime, 1, "the repeated exception is still one entry");
    h.frames(2);
    assert_eq!(h.app.log.entries.iter().filter(|e| e.label == Some("Exception")).count(), 1, "not again");
}

/// R28: the status bar's prompt names the file being opened; a failed build
/// is Failed even while an older build stays loaded.
#[test]
fn prompt_names_and_failed_builds() {
    let mut h = Harness::with_source(FACT);
    h.app.shell.windows.pending = Some(PendingOp::OpenExample(0));
    assert_eq!(h.app.pending_prompt(), Some(format!("opening {}", EXAMPLES[0].file_name)));
    h.app.shell.windows.pending = Some(PendingOp::OpenPath(PathBuf::from("C:/labs/lab2.asm")));
    assert_eq!(h.app.pending_prompt().as_deref(), Some("opening lab2.asm"));
    h.app.shell.windows.pending = Some(PendingOp::Exit);
    assert_eq!(h.app.pending_prompt().as_deref(), Some("quitting"));
    h.app.shell.windows.pending = None;
    // D18: the failed build keeps the old one loaded, and the state says Failed.
    h.act(Action::Assemble);
    h.app.doc.text.push_str("        bogus\n");
    h.app.doc.mark_edited();
    h.act(Action::Assemble);
    assert!(h.app.machine.program.is_some() && h.app.doc.kept_build_at.is_some(), "the old build stays");
    assert_eq!(h.app.asm_state(), crate::commands::AsmState::Failed { errors: 1, warnings: 0, missing_include: false });
}

/// R76: opening a file brings its disabled breakpoints back at once.
#[test]
fn opening_a_file_loads_its_disabled_breakpoints_at_once() {
    let path = std::env::temp_dir().join(format!("mips-gui-integration-open-{}.asm", std::process::id()));
    std::fs::write(&path, FACT).unwrap();
    let mut h = Harness::with_source(FACT);
    let line = crate::breakpoint_list::SavedBreakpoint { file: None, line: 10, word: 0 };
    h.app.shell.bp_store.set_disabled(&path, vec![line.clone()]);
    let ctx = h.ctx.clone();
    h.app.open_path(&ctx, path.clone());
    assert_eq!(h.app.shell.breakpoints.disabled, vec![line], "before any frame");
    std::fs::remove_file(&path).unwrap();
}

/// R41: a Step Over remembers how deep the call stack was, so the crumb
/// shows those frames also when the call recurses through the same site.
#[test]
fn step_over_remembers_the_call_depth() {
    let mut h = Harness::with_source(FACT);
    h.act(Action::Assemble);
    // Onto the recursive `jal fact` (line 13) of fact(3): main → fact(4) → fact(3),
    // whose frame was pushed by that same call site.
    let at_call = |h: &Harness| h.app.machine.source_loc_at_pc() == Some(SourceLoc::new(0, 13));
    for _ in 0..2 {
        h.act(Action::Step);
        while !at_call(&h) {
            h.act(Action::Step);
        }
    }
    let calls =
        |h: &Harness| h.app.machine.call_stack().iter().filter(|f| f.kind == mips_core::FrameKind::Call).count();
    assert_eq!(calls(&h), 2);
    let goal = crate::run_state::goal_info(&h.app.machine, crate::run_state::GoalKind::Over, None);
    assert_eq!(goal.call_depth, 2, "both frames, though fact(3)'s call site is the one stepped over");
    // While the step over runs, the run view keeps it.
    h.app.settings.run_speed = 1;
    let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
    h.app.handle_action(&ctx, &frame, Action::StepOver);
    assert_eq!(h.app.run_view.goal.as_ref().map(|g| g.call_depth), Some(2));
}

// ---- Shots (PLAN §0 rule 14): the integration flows, rendered.

/// The factorial example, assembled and stepped 52 times, in Run.
fn factorial_at_52(theme: crate::settings::ThemeChoice) -> crate::shots::Shot {
    let mut shot = crate::shots::Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm");
    shot.key(egui::Key::F3, egui::Modifiers::NONE);
    for _ in 0..52 {
        shot.key(egui::Key::F7, egui::Modifiers::NONE);
    }
    shot.app(|app| app.shell.notifier = Notifier::default());
    shot
}

/// 5-windows/WinToasts.png (the live pair in Run): a real Clear all
/// breakpoints (Undo card) after an export card, in Light and Dark.
#[test]
#[ignore = "renders with wgpu"]
fn shots_integration_toasts_run() {
    let dir = crate::shots::out_dir("integration");
    for (theme, name) in [(crate::settings::ThemeChoice::Light, "light"), (crate::settings::ThemeChoice::Dark, "dark")]
    {
        let mut shot = factorial_at_52(theme);
        shot.app(|app| {
            for line in [42, 46, 61, 81] {
                app.actions.push(Action::ToggleBreakpointAtLine(SourceLoc::new(0, line)));
            }
        });
        shot.app(|app| {
            let now = app.shell.notifier.last_tick().unwrap_or_default();
            app.shell.notifier = Notifier::default();
            let exported = crate::notify::NoticeBuilder::new(NoticeKind::Success, "Exported fact_text.hex")
                .detail("342 bytes")
                .toast();
            app.shell.notifier.push(now, exported);
            app.actions.push(Action::ClearBreakpoints);
        });
        shot.app(|app| {
            let titles: Vec<String> = app.shell.notifier.toasts().iter().map(|n| n.text()).collect();
            assert_eq!(titles, ["Exported fact_text.hex 342 bytes", "Removed 4 breakpoints"]);
        });
        shot.save(dir.join(format!("toasts_run_{name}.png")));
    }
}

/// Stage-yank cards (SS §5.7) from real stops seen in Write: a breakpoint
/// hit the third time (WinToasts' Info specimen), then the Error card's Open
/// Messages opening the editor's Messages popover (D25).
#[test]
#[ignore = "renders with wgpu"]
fn shots_integration_stage_yank() {
    let dir = crate::shots::out_dir("integration");
    let mut shot = crate::shots::Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(crate::settings::ThemeChoice::Light)).example("factorial.asm");
    shot.app(|app| {
        app.settings.run_speed = 0;
        app.actions.push(Action::Assemble);
        app.actions.push(Action::ToggleBreakpointAtLine(SourceLoc::new(0, 81)));
    });
    for _ in 0..3 {
        shot.app(|app| {
            app.actions.push(Action::SwitchStage(Stage::Run));
            app.actions.push(Action::Run);
            app.actions.push(Action::SwitchStage(Stage::Write));
            app.shell.notifier = Notifier::default();
        });
    }
    shot.app(|app| {
        assert_eq!(app.workbench.stage, Stage::Write);
        let card = app.shell.notifier.toasts().last().expect("the card").text();
        assert_eq!(card, "Paused at breakpoint factorial.asm line 81 · hit 3 times");
    });
    shot.save(dir.join("yank_breakpoint_write.png"));
    // An automatic assembly failure in Write, then its Open Messages.
    shot.app(|app| {
        app.shell.notifier = Notifier::default();
        app.doc.text.push_str("        bogus $t0\n");
        app.doc.mark_edited();
    });
    shot.key(egui::Key::F7, egui::Modifiers::NONE);
    shot.save(dir.join("yank_assembly_failed_write.png"));
    shot.app(|app| {
        let id = app.shell.notifier.toasts().last().expect("the error card").id;
        app.shell.notifier.trigger(id);
    });
    shot.frames(4);
    shot.app(|app| assert_eq!(app.workbench.stage, Stage::Write));
    shot.save(dir.join("open_messages_popover_write.png"));
}

/// 5-windows/WinWelcome.png: the restore cards that `restore_session`
/// pushes, under the Welcome window (which draws above them, R43).
#[test]
#[ignore = "renders with wgpu"]
fn shots_integration_welcome_restore() {
    let dir = crate::shots::out_dir("integration");
    let mut shot = crate::shots::Shot::new(1440.0, 900.0);
    shot.app(|app| {
        app.settings.set_theme_choice(crate::settings::ThemeChoice::Light);
        app.shell.notifier = Notifier::default();
        let gone = PathBuf::from(r"D:\USB\old_labs\lab2.asm");
        app.settings.recent_files = vec![gone.clone()];
        app.restore_session(Some(Session { file: Some(gone), ..Default::default() }));
        let source = EXAMPLES.iter().find(|e| e.file_name == "factorial.asm").unwrap().source;
        let draft = Session {
            file: Some(PathBuf::from(r"C:\labs\fact.asm")),
            text: Some(source.to_string()),
            dirty: true,
            draft_at: Some(std::time::SystemTime::now()),
            ..Default::default()
        };
        app.restore_session(Some(draft));
        app.shell.windows.show_welcome = true;
    });
    shot.frames(3);
    shot.app(|app| assert_eq!(app.shell.notifier.toasts().len(), 2));
    shot.save(dir.join("welcome_restore_light.png"));
    // Closed: the cards on their own, their 10 s starting now.
    shot.app(|app| app.shell.windows.show_welcome = false);
    shot.frames(3);
    shot.save(dir.join("restore_after_welcome_light.png"));
}

/// Modals above the toast layer (R43, R72): Settings ▸ Restore defaults with
/// its Undo card waiting under the window; then the window closed.
#[test]
#[ignore = "renders with wgpu"]
fn shots_integration_settings_over_toasts() {
    let dir = crate::shots::out_dir("integration");
    let mut shot = factorial_at_52(crate::settings::ThemeChoice::Light);
    shot.app(|app| {
        app.shell.windows.settings_ui.open(None, None);
        let now = app.shell.notifier.last_tick().unwrap_or_default();
        let undo = NoticeAction::Undo(crate::notify::UndoToken::Settings(Box::default()));
        let card = crate::notify::NoticeBuilder::new(NoticeKind::Info, crate::settings_ui::RESTORED_TITLE);
        app.shell.notifier.push(now, card.toast().action(undo));
    });
    shot.frames(3);
    shot.save(dir.join("settings_over_toasts_light.png"));
    shot.app(|app| app.shell.windows.settings_ui.open = false);
    shot.frames(3);
    shot.app(|app| assert_eq!(app.shell.notifier.toasts().len(), 1, "it waited under Settings"));
    shot.save(dir.join("settings_closed_toast_light.png"));
}
