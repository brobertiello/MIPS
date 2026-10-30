//! Assembling tests: the build report of every assembly, the live check and
//! its assembly copy, stale edits, keeping the last good build (D18) and
//! locating a missing include.

use super::*;
use crate::build_report::{ErrorAction, Outcome};
use crate::commands::EditorCommand;
use crate::panels::log::LogSource;

#[test]
fn assembly_errors_name_included_files() {
    let dir = std::env::temp_dir().join(format!("mips-gui-include-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.asm"), "# helpers\n        bogus $t0\n").unwrap();
    let main = dir.join("main.asm");
    let src = "        .include \"lib.asm\"\n        .text\nmain:   nop\n";
    std::fs::write(&main, src).unwrap();
    let mut h = Harness::new();
    h.app.shell.windows.show_welcome = false;
    h.app.doc = Document::new(src.into(), Some(main));
    h.act(Action::Assemble);
    assert!(h.app.machine.program.is_none());
    let entry = h
        .app
        .log
        .entries
        .iter()
        .find(|e| e.kind == LogKind::Error && e.loc.is_some_and(|l| l.file != 0))
        .expect("an error in the included file");
    assert!(entry.text.starts_with("lib.asm:2"), "{}", entry.text);
    // Jumping to it shows the included file (read-only), at that line.
    let loc = entry.loc.unwrap();
    h.act(Action::GotoSource(loc));
    assert!(h.app.shell.windows.include_viewer.open);
    assert_eq!(h.app.shell.windows.include_viewer.file, loc.file);
    assert_eq!(h.app.shell.source_files[loc.file as usize].name, "lib.asm");
    // The window draws the failed build's files (it reads them through its WindowCtx).
    let build = h.app.doc.last_build.clone().expect("every assembly leaves a build report");
    assert_eq!(build.outcome, crate::build_report::Outcome::Failed);
    assert_eq!(build.files[loc.file as usize].name, "lib.asm");
    h.frame();
    assert!(h.app.shell.windows.include_viewer.open, "still open once drawn");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Lines: 1 `.text`, 2 `main: li`, 3 `addi`, 4 comment, 5 `li $v0, 10`, 6 `syscall` (as `PROGRAM`), with
/// a typo on line 3.
fn with_typo() -> String {
    PROGRAM.replacen("addi $t0, $t0, 1", "addd $t0, $t0, 1", 1)
}

fn edit(h: &mut Harness, text: &str) {
    h.app.doc.text = text.to_string();
    h.app.doc.mark_edited();
}

#[test]
fn every_assembly_leaves_its_build_report() {
    // F3, success.
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    let build = h.app.doc.last_build.clone().expect("a report");
    assert_eq!((build.outcome, build.revision), (Outcome::Ok, h.app.doc.revision));
    assert_eq!(build.stats.instructions, 4, "li, addi, li, syscall");
    assert!(Arc::ptr_eq(build.program.as_ref().unwrap(), h.app.machine.program.as_ref().unwrap()), "the loaded one");
    assert_eq!(h.app.doc.assembled_text.as_deref(), Some(PROGRAM));
    // F3, failure: classified, with its quick fix (from the editor's text).
    edit(&mut h, &with_typo());
    h.act(Action::Assemble);
    let build = h.app.doc.last_build.clone().unwrap();
    assert_eq!((build.outcome, build.revision), (Outcome::Failed, h.app.doc.revision));
    assert_eq!(build.errors.len(), 1);
    let suggested = crate::quickfix::suggestion(&build.diagnostics[build.errors[0].diag_index].message);
    match &build.errors[0].action {
        ErrorAction::Fix(fix) => assert_eq!((fix.loc.line, Some(fix.replacement.as_str())), (3, suggested)),
        other => panic!("{other:?}"),
    }
    // Automatic (Run assembles first).
    let mut h = Harness::with_source(PROGRAM);
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    let build = h.app.doc.last_build.clone().expect("auto-assembled");
    assert_eq!((build.outcome, build.revision), (Outcome::Ok, h.app.doc.revision));
}

#[test]
fn an_assembly_counts_as_the_live_check_of_its_revision() {
    let mut h = Harness::with_source(&with_typo());
    h.act(Action::Assemble);
    assert_eq!(h.app.doc.live.revision, h.app.doc.revision);
    assert_eq!(h.app.doc.live.diagnostics, h.app.doc.diagnostics, "copied from the assembly");
    let problems = h.app.doc.problems();
    assert!(problems.from_live);
    assert_eq!(problems.errors, 1);
    // Long past the debounce: no duplicate job ran.
    h.frames(40);
    assert_eq!(h.app.doc.live_checker().jobs_started(), 0);
    assert!(!h.app.doc.live.pending);
}

/// Live checking off: `problems()` reports the last assembly; nothing runs in the background.
#[test]
fn without_live_checking_problems_come_from_the_last_assembly() {
    let mut h = Harness::with_source(&with_typo());
    h.app.settings.live_check = false;
    h.frames(40);
    assert_eq!(h.app.doc.live_checker().jobs_started(), 0);
    assert_eq!(h.app.doc.problems().errors, 0, "not assembled yet");
    h.act(Action::Assemble);
    let problems = h.app.doc.problems();
    assert!(!problems.from_live);
    assert_eq!(problems.errors, 1);
    assert_eq!(problems.checked_at, h.app.doc.last_build.as_ref().map(|b| b.when));
}

/// Typing (no assembly): the check runs on the worker and its results show up.
#[test]
fn problems_are_checked_as_you_type() {
    let mut h = Harness::with_source(PROGRAM);
    edit(&mut h, &with_typo());
    for _ in 0..2_000 {
        h.frame();
        if h.app.doc.live.revision == h.app.doc.revision && h.app.doc.live_checked_at().is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(h.app.doc.live.revision, h.app.doc.revision, "checked without assembling");
    assert!(h.app.machine.program.is_none());
    let problems = h.app.doc.problems();
    assert!(problems.from_live);
    assert_eq!((problems.errors, problems.problems[0].loc.line), (1, 3));
    assert_eq!(h.app.doc.live_checker().jobs_started(), 1, "one check for the settled text");
}

#[test]
fn stale_edits_are_changed_line_hunks() {
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    assert!(h.app.doc.stale_hunks().is_empty());
    assert_eq!(h.app.stage_inputs(std::time::SystemTime::now()).stale_edits, None);
    // Two edits: line 3 changed, a line added after line 5.
    let text = PROGRAM.replacen("addi $t0, $t0, 1", "addi $t0, $t0, 2", 1).replacen(
        "li $v0, 10\n",
        "li $v0, 10\n        nop\n",
        1,
    );
    edit(&mut h, &text);
    assert_eq!(h.app.doc.stale_hunks(), vec![3..4, 6..7]);
    assert_eq!(h.app.stage_inputs(std::time::SystemTime::now()).stale_edits, Some(2));
}

#[test]
fn failed_assembly_keeps_the_loaded_build() {
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    let built = h.app.doc.last_build.clone().unwrap();
    let program = h.app.machine.program.clone().unwrap();
    h.act(Action::Step);
    let (pc, steps) = (h.app.machine.cpu.pc, h.app.machine.stats.instructions);
    edit(&mut h, &with_typo());
    h.act(Action::Assemble);
    // The program and its run are untouched; only the last step's change highlights go.
    assert!(Arc::ptr_eq(h.app.machine.program.as_ref().unwrap(), &program), "still loaded");
    assert_eq!((h.app.machine.cpu.pc, h.app.machine.stats.instructions), (pc, steps));
    assert_eq!(h.app.run.prev_cpu, h.app.machine.cpu, "no register shows as changed");
    assert_eq!(h.app.doc.kept_build_at, Some(built.when), "since when it is kept");
    assert_eq!(h.app.doc.last_build.as_ref().unwrap().outcome, Outcome::Failed);
    assert_eq!(h.app.doc.assembled_revision, Some(built.revision), "the kept build's revision");
    assert_eq!(h.app.doc.assembled_text.as_deref(), Some(PROGRAM));
    assert!(h.app.doc.needs_assemble());
    assert_eq!(h.app.doc.stale_hunks(), vec![3..4]);
    assert_eq!(h.app.stage_inputs(std::time::SystemTime::now()).kept_build_at, Some(built.when));
    // A second failure keeps the same build, and the same time.
    edit(&mut h, &with_typo().replacen("syscall", "syscal", 1));
    h.act(Action::Assemble);
    assert!(Arc::ptr_eq(h.app.machine.program.as_ref().unwrap(), &program));
    assert_eq!(h.app.doc.kept_build_at, Some(built.when));
    // Fixed: the new build replaces it.
    edit(&mut h, PROGRAM);
    h.act(Action::Assemble);
    assert!(!Arc::ptr_eq(h.app.machine.program.as_ref().unwrap(), &program));
    assert_eq!(h.app.doc.kept_build_at, None);
    // With nothing loaded, a failure keeps nothing.
    let mut h = Harness::with_source(&with_typo());
    h.act(Action::Assemble);
    assert!(h.app.machine.program.is_none());
    assert_eq!((h.app.doc.kept_build_at, h.app.doc.assembled_revision), (None, None));
    assert_eq!(h.app.doc.assembled_text, None);
}

/// D18 with an `.include` edited on disk: after the failed assembly the kept
/// build is still out of date, so Run does not quietly run it as current.
#[test]
fn a_kept_build_stays_out_of_date_when_its_include_changed_on_disk() {
    let dir = std::env::temp_dir().join(format!("mips-gui-kept-include-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let lib = dir.join("lib.asm");
    std::fs::write(&lib, "helper: jr $ra\n").unwrap();
    let main = dir.join("main.asm");
    let src = "        .include \"lib.asm\"\n        .text\nmain:   jal helper\n        li $v0, 10\n        syscall\n";
    std::fs::write(&main, src).unwrap();
    let mut h = Harness::with_source(src);
    h.app.doc.path = Some(main);
    h.act(Action::Assemble);
    let program = h.app.machine.program.clone().expect("assembled");
    assert!(!h.app.doc.needs_assemble());
    // The include gets a typo on disk (with a later modification time).
    let later = h.app.doc.includes[0].modified.unwrap() + std::time::Duration::from_secs(5);
    std::fs::write(&lib, "helper: jrr $ra\n").unwrap();
    std::fs::File::options().write(true).open(&lib).unwrap().set_modified(later).unwrap();
    h.app.check_includes_now();
    assert!(h.app.doc.needs_assemble());
    h.act(Action::Assemble);
    assert_eq!(h.app.doc.last_build.as_ref().unwrap().outcome, Outcome::Failed);
    assert!(Arc::ptr_eq(h.app.machine.program.as_ref().unwrap(), &program), "the good build stays loaded");
    assert!(h.app.doc.kept_build_at.is_some());
    assert!(h.app.doc.needs_assemble(), "and stays out of date");
    assert_eq!(h.app.doc.changed_includes(), vec![lib.clone()]);
    // Fixed on disk: the next assembly loads it and is up to date.
    std::fs::write(&lib, "helper: jr $ra\n").unwrap();
    h.act(Action::Assemble);
    assert_eq!(h.app.doc.kept_build_at, None);
    assert!(!Arc::ptr_eq(h.app.machine.program.as_ref().unwrap(), &program));
    assert!(!h.app.doc.needs_assemble());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// WA §6.1: with assembler warnings, the listing preselects the first warning's row.
#[test]
fn a_build_with_warnings_preselects_the_first_warning_row() {
    let src = "        .text\nmain:   li $t0, 1\n        li $v0, 10\n        syscall 10\n";
    let mut h = Harness::with_source(src);
    let ctx = h.ctx.clone();
    assert!(h.app.assemble(&ctx, true));
    let program = h.app.machine.program.clone().expect("assembled");
    assert_eq!(program.diagnostics.len(), 1, "{:?}", program.diagnostics);
    let row = program.first_address_for_line(SourceLoc::new(0, 4)).unwrap();
    assert_ne!(row, h.app.machine.cpu.pc);
    assert_eq!(h.app.nav.text_addr, Some(row));
    // Without warnings: the PC's row, as before.
    let mut h = Harness::with_source(PROGRAM);
    let ctx = h.ctx.clone();
    assert!(h.app.assemble(&ctx, true));
    assert_eq!(h.app.nav.text_addr, Some(h.app.machine.cpu.pc));
}

#[test]
fn locating_a_missing_include_rewrites_it_as_one_undo_step() {
    let dir = std::env::temp_dir().join(format!("mips-gui-locate-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(dir.join("lib").join("macros.asm"), "helper: jr $ra\n").unwrap();
    let main = dir.join("main.asm");
    let src =
        "        .include \"macros.asm\"\n        .text\nmain:   jal helper\n        li $v0, 10\n        syscall\n";
    std::fs::write(&main, src).unwrap();
    let mut h = Harness::with_source(src);
    h.app.doc.path = Some(main);
    h.act(Action::Assemble);
    let build = h.app.doc.last_build.clone().unwrap();
    assert_eq!(build.include_failures.len(), 1);
    assert_eq!(build.errors[0].action, ErrorAction::Locate);
    let loc = build.include_failures[0].loc;
    let ctx = h.ctx.clone();
    assert!(h.app.relink_include(&ctx, loc, &dir.join("lib").join("macros.asm")));
    assert!(h.app.doc.text.starts_with("        .include \"lib/macros.asm\"\n"), "{}", h.app.doc.text);
    assert!(h.app.machine.program.is_some(), "assembled again");
    let note = h.app.log.entries.iter().find(|e| e.text.starts_with("Updated the .include")).expect("logged");
    assert_eq!(note.text, "Updated the .include on line 1 to \u{201c}lib/macros.asm\u{201d}.");
    assert_eq!((note.kind, note.source, note.loc), (LogKind::Info, LogSource::Edit, Some(loc)));
    // One undo step brings the old path back.
    h.app.shell.commands.push(Command::Editor(EditorCommand::Undo));
    h.frames(3);
    assert_eq!(h.app.doc.text, src);
    // An untitled program gets the absolute path, and a hint.
    let mut h = Harness::with_source(src);
    let ctx = h.ctx.clone();
    let picked = dir.join("lib").join("macros.asm");
    assert!(h.app.relink_include(&ctx, SourceLoc::new(0, 1), &picked));
    assert!(h.app.doc.text.contains(&picked.to_string_lossy().replace('\\', "/")), "{}", h.app.doc.text);
    assert!(h.app.log.entries.iter().any(|e| e.text == "Save the program to use a relative path."));
    // A line without an .include is left alone.
    assert!(!h.app.relink_include(&ctx, SourceLoc::new(0, 3), &picked));
    std::fs::remove_dir_all(&dir).unwrap();
}

// ---------------------------------------------------------------- shots (PLAN §0 rule 14)

mod shots {
    use super::*;
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};
    use eframe::egui::{Key, Modifiers};

    /// The factorial example with the mistakes of the WbAssembleFailed / WbWrite
    /// boards: an unused `.data` label, a misspelt label, a two-operand `addi`
    /// and a bad register.
    fn board_fact() -> String {
        let src = EXAMPLES.iter().find(|e| e.file_name == "factorial.asm").expect("factorial.asm").source;
        src.replacen("s_title: .asciiz", "buffer:  .space 64\ns_title: .asciiz", 1)
            .replacen("jal     fact                # $v0 = n!", "jal     fac                 # $v0 = n!", 1)
            .replacen(
                "addi    $sp, $sp, 8         # pop the frame before",
                "addi    $sp, 8              # pop the frame before",
                1,
            )
            .replacen("lw      $ra, 4($sp)", "lw      $ra, 4($s9)", 1)
    }

    /// What the Write and Assemble surfaces will show, as text (compared with the boards).
    fn summary(app: &MipsApp) -> String {
        let mut out = String::new();
        if let Some(b) = &app.doc.last_build {
            out += &format!(
                "build: {:?}, {} errors ({} follow-on), {} warnings, first error {:?}, {} include(s), kept build: {}\n",
                b.outcome,
                b.error_count(),
                b.follow_on_count(),
                b.warning_count(),
                b.stats.first_error_line.map(|l| l.line),
                b.stats.includes,
                app.doc.kept_build_at.is_some(),
            );
            for e in &b.errors {
                let d = &b.diagnostics[e.diag_index];
                out += &format!("  {:?} line {}: {} -> {:?}\n", e.kind, d.loc.line, d.message, e.action);
            }
        }
        let p = app.doc.problems();
        out += &format!("problems: {} errors, {} warnings, from_live {}\n", p.errors, p.warnings, p.from_live);
        for pr in &p.problems {
            out +=
                &format!("  {:?} line {}: {} | {} | {:?}\n", pr.severity, pr.loc.line, pr.text, pr.source_line, pr.fix);
        }
        out += &format!("stale hunks: {:?}, unsaved edits: {:?}\n", app.doc.stale_hunks(), app.doc.unsaved_edits());
        out
    }

    /// Run frames (0.25 s each) until the live check of the current revision has landed.
    fn wait_for_live_check(shot: &mut Shot) {
        for _ in 0..400 {
            let mut done = false;
            shot.app(|app| done = app.doc.live_checked_at().is_some() && app.doc.live.revision == app.doc.revision);
            if done {
                return;
            }
            shot.frames(1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("the live check did not finish");
    }

    /// WbAssembleFailed: a failed F3 after a good build keeps that build (D18).
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_wa_model_assemble_failed_kept_build() {
        for (theme, name) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
            let mut shot = Shot::new(1440.0, 900.0);
            shot.app(|app| app.settings.set_theme_choice(theme))
                .example("factorial.asm")
                .key(Key::F3, Modifiers::NONE)
                .app(|app| {
                    app.doc.text = board_fact();
                    app.doc.mark_edited();
                })
                .key(Key::F3, Modifiers::NONE);
            let mut text = String::new();
            shot.app(|app| {
                assert!(app.machine.program.is_some() && app.doc.kept_build_at.is_some(), "the good build stays");
                text = summary(app);
            });
            println!("WbAssembleFailed ({name}):\n{text}");
            shot.save(out_dir("wa_model").join(format!("assemble_failed_kept_build_{name}.png")));
        }
    }

    /// WbWrite: the same mistakes found while typing (no assembly).
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_wa_model_write_live_check() {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light)).example("factorial.asm").app(|app| {
            app.doc.text = board_fact();
            app.doc.mark_edited();
        });
        wait_for_live_check(&mut shot);
        let mut text = String::new();
        shot.app(|app| {
            assert!(app.machine.program.is_none(), "checked, not assembled");
            assert!(app.doc.problems().from_live);
            text = summary(app);
        });
        println!("WbWrite (live check):\n{text}");
        shot.save(out_dir("wa_model").join("write_live_check_light.png"));
    }

    /// WbAssembleStale: assembled, then two edits.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_wa_model_assemble_stale() {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light))
            .example("factorial.asm")
            .key(Key::F3, Modifiers::NONE)
            .app(|app| {
                app.doc.text = app.doc.text.replacen("li      $s0, 0 ", "li      $s0, 1 ", 1).replacen(
                    "mul     $v0, $a0, $v0",
                    "mul     $v0, $v0, $a0",
                    1,
                );
                app.doc.mark_edited();
            });
        let mut text = String::new();
        shot.app(|app| {
            assert_eq!(app.doc.stale_hunks().len(), 2);
            text = summary(app);
        });
        println!("WbAssembleStale:\n{text}");
        shot.save(out_dir("wa_model").join("assemble_stale_light.png"));
    }
}
