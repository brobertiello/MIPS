//! Assembling tests.

use super::*;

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
