//! `BuildReport` on real assembler output: statistics, instruction mix,
//! error classes, include failures and quick fixes (WA §2.2, §10).

use super::*;
use mips_core::assembler::{AsmOptions, assemble_report};
use std::path::PathBuf;

const FACT: &str = "        .data
prompt: .asciiz \"n = \"
vals:   .word 1, 2, 3
        .text
main:   la $a0, prompt
        li $v0, 4
        syscall
        li $a0, 5
        jal fact
        move $a0, $v0
        li $v0, 1
        syscall
        li $v0, 10
        syscall
fact:   addi $sp, $sp, -8
        sw $ra, 4($sp)
        sw $a0, 0($sp)
        slti $t0, $a0, 2
        beq $t0, $zero, recurse
        li $v0, 1
        addi $sp, $sp, 8
        jr $ra
recurse: addi $a0, $a0, -1
        jal fact
        lw $a0, 0($sp)
        lw $ra, 4($sp)
        addi $sp, $sp, 8
        mul $v0, $a0, $v0
        jr $ra
";

/// Assemble `src` the way the shell does and build its report.
fn build(src: &str, opts: &AsmOptions, doc_dir: Option<&Path>) -> BuildReport {
    let mut report = assemble_report(src, opts);
    let program = report.program.take().map(Arc::new);
    BuildReport::build(&report, program, Duration::from_millis(3), 7, &opts.file_name, SystemTime::now(), doc_dir)
        .with_source(src)
}

fn count(report: &BuildReport, kind: MixKind) -> usize {
    report.mix.iter().find(|(k, _)| *k == kind).map(|(_, n)| *n).unwrap()
}

#[test]
fn statistics_of_a_successful_build() {
    let r = build(FACT, &AsmOptions::default(), None);
    assert_eq!(r.outcome, Outcome::Ok);
    assert_eq!((r.revision, r.took, r.file_name.as_str()), (7, Duration::from_millis(3), "untitled.asm"));
    let p = r.program.clone().expect("the loaded program");
    let s = &r.stats;
    assert_eq!(s.instructions, p.instruction_count());
    assert_eq!(s.data_bytes, p.data_size());
    assert_eq!(s.labels, 5, "prompt, vals, main, fact, recurse");
    assert_eq!(r.symbols, p.symbols);
    assert_eq!(r.data_items, p.data_items);
    // la (2 words), five li and one move (1 word each).
    assert_eq!((s.pseudo_ops, s.real_from_pseudo), (7, 8));
    assert_eq!(s.pseudo_mnemonics, vec!["li", "la", "move"], "by frequency, then first use");
    assert_eq!(s.procedures, 1, "fact is called (twice)");
    assert_eq!((s.includes, s.ktext_words, s.first_error_line), (0, 0, None));
    assert_eq!(s.text_range, p.user_text_range());
    assert!(r.errors.is_empty() && r.include_failures.is_empty());
}

#[test]
fn instruction_mix_counts_every_word() {
    let r = build(FACT, &AsmOptions::default(), None);
    assert_eq!(count(&r, MixKind::Syscall), 3);
    assert_eq!(count(&r, MixKind::BranchJump), 5, "jal ×2, beq, jr ×2");
    assert_eq!(count(&r, MixKind::LoadStore), 4);
    assert_eq!(count(&r, MixKind::Float), 0);
    assert_eq!(r.mix.iter().map(|(_, n)| n).sum::<usize>(), r.stats.instructions);
    let fp =
        build("main: add.s $f0, $f1, $f2\n      lwc1 $f4, 0($sp)\n      bc1t main\n", &AsmOptions::default(), None);
    assert_eq!(count(&fp, MixKind::Float), 3);
    assert_eq!(MixKind::ArithLogic.label(), "Arithmetic / logic");
}

#[test]
fn kernel_text_and_procedures_called_with_bal() {
    let src = "main: bal sub\n      li $v0, 10\n      syscall\nsub:  jr $ra\n      .ktext 0x80000180\n      eret\n";
    let r = build(src, &AsmOptions::default(), None);
    assert_eq!(r.stats.procedures, 1);
    assert_eq!(r.stats.ktext_words, 1);
}

/// A temporary project: `main.asm` includes an existing `lib.asm` (with an
/// error) and a missing file.
fn project(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("mips-gui-build-report-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.asm"), "# helpers\nhelper: bogus $t0\n        jr $ra\n").unwrap();
    dir
}

const MAIN: &str = "        .include \"lib.asm\"
        .include \"missing.asm\"
        .text
main:   jal helper
        print_it $a0
        jal fac
fact:   addd $t0, $t1, $t2
        jal fac
        li $v0, 10
        syscall
";

#[test]
fn failed_build_classifies_its_errors() {
    let dir = project("failed");
    let opts = AsmOptions { base_dir: Some(dir.clone()), file_name: "main.asm".into(), ..AsmOptions::default() };
    let r = build(MAIN, &opts, Some(&dir));
    assert_eq!(r.outcome, Outcome::Failed);
    assert!(r.program.is_none());
    assert_eq!(r.stats.instructions, 0);
    assert_eq!(r.stats.includes, r.files.len() - 1);
    assert_eq!(r.stats.first_error_line, Some(SourceLoc::new(0, 2)));
    assert!(r.symbols.iter().any(|s| s.name == "main"), "symbols are kept on failure");
    // The missing include, with the folder it was looked for in.
    assert_eq!(r.include_failures.len(), 1, "{:?}", r.include_failures);
    let missing = &r.include_failures[0];
    assert_eq!(missing.loc, SourceLoc::new(0, 2));
    assert!(missing.path.ends_with("missing.asm"), "{}", missing.path);
    assert_eq!(missing.looked_in.as_deref(), Some(dir.as_path()));
    // Include failures first, then errors in source order, then follow-on errors.
    let rows: Vec<(u16, u32, ErrorKind)> = r
        .errors
        .iter()
        .map(|e| {
            let d = &r.diagnostics[e.diag_index];
            (d.loc.file, d.loc.line, e.kind)
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            (0, 2, ErrorKind::Error),
            (0, 6, ErrorKind::Error),
            (0, 7, ErrorKind::Error),
            (0, 8, ErrorKind::Error),
            (1, 2, ErrorKind::Error),
            (0, 5, ErrorKind::FollowOn),
        ]
    );
    assert_eq!(r.follow_on_count(), 1);
    assert_eq!(r.error_count(), 6);
    // Actions: Locate the missing file, fix the typos, open the included file.
    assert_eq!(r.errors[0].action, ErrorAction::Locate);
    let fix = |i: usize| match &r.errors[i].action {
        ErrorAction::Fix(f) => (f.replacement.clone(), f.count),
        other => panic!("{other:?}"),
    };
    assert_eq!(fix(1), ("fact".to_string(), 2), "the same message twice: Fix all 2");
    assert_eq!(fix(2), ("add".to_string(), 1));
    assert_eq!(fix(3), ("fact".to_string(), 2));
    assert_eq!(r.errors[4].action, ErrorAction::OpenFile(dir.join("lib.asm")));
    assert_eq!(r.errors[5].action, ErrorAction::GoToLine);
    assert_eq!(r.errors[5].quick_fix, None, "follow-on errors are fixed by fixing the include");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn quick_fixes_need_the_source() {
    let src = "main: jal fac\nfact: jr $ra\n";
    let mut report = assemble_report(src, &AsmOptions::default());
    let program = report.program.take().map(Arc::new);
    let r = BuildReport::build(&report, program, Duration::ZERO, 0, "a.asm", SystemTime::now(), None);
    assert_eq!(r.errors.len(), 1);
    assert_eq!((r.errors[0].action.clone(), r.errors[0].quick_fix.clone()), (ErrorAction::GoToLine, None));
    let r = r.with_source(src);
    let fix = r.errors[0].quick_fix.clone().expect("a quick fix");
    assert_eq!(
        (fix.loc, fix.chars.clone(), fix.replacement.as_str(), fix.count),
        (SourceLoc::new(0, 1), 10..13, "fact", 1)
    );
    assert_eq!(r.errors[0].action, ErrorAction::Fix(fix));
    // Against other text (the line no longer has the token), the fix goes away.
    let r = r.with_source("main: nop\n");
    assert_eq!((r.errors[0].action.clone(), r.errors[0].quick_fix.clone()), (ErrorAction::GoToLine, None));
}

#[test]
fn untitled_documents_have_no_looked_in_folder() {
    let src = "        .include \"nowhere/macros.asm\"\nmain:   nop\n";
    let r = build(src, &AsmOptions::default(), None);
    let missing = &r.include_failures[0];
    assert_eq!(missing.path, "nowhere/macros.asm");
    assert_eq!(missing.looked_in, None);
    assert_eq!(r.errors[0].action, ErrorAction::Locate);
    // A file that includes itself.
    let dir = project("circular");
    std::fs::write(dir.join("self.asm"), "        .include \"self.asm\"\n").unwrap();
    let opts = AsmOptions { base_dir: Some(dir.clone()), ..AsmOptions::default() };
    let r = build("        .include \"self.asm\"\n", &opts, Some(&dir));
    let circular = r.include_failures.iter().find(|f| f.message.starts_with("circular")).expect("circular include");
    assert_eq!((circular.path.as_str(), circular.looked_in.clone()), ("self.asm", None));
    std::fs::remove_dir_all(&dir).unwrap();
}
