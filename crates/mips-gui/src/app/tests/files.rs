//! File tests: exports, dropped files, examples and session restore.

use super::*;

#[test]
fn a_data_dump_never_reassembles_and_shows_the_current_memory() {
    const SRC: &str = "        .data\nx:      .word 0\n        .text\nmain:   li $t0, 0x1234abcd\n        sw $t0, x\n  \
                       li $v0, 10\n        syscall\n";
    let mut h = Harness::with_source(SRC);
    h.act(Action::Assemble);
    for _ in 0..4 {
        h.act(Action::Step); // lui, ori, lui $at, sw
    }
    assert_eq!(h.app.machine.mem.peek_u32(0x1001_0000), 0x1234_abcd);
    // Any edit, even a comment, makes the loaded program stale.
    h.app.doc.text.push_str("# a comment\n");
    h.app.doc.mark_edited();
    let executed = h.app.machine.stats.instructions;
    let ctx = h.ctx.clone();
    let dump = h.app.export_data(&ctx, ExportKind::DataDump).expect("a dump");
    assert_eq!(h.app.machine.stats.instructions, executed, "the paused run was not reset");
    assert!(h.app.doc.needs_assemble(), "not reassembled");
    let text = String::from_utf8(dump.into_bytes()).unwrap();
    assert!(text.contains("0x10010000:  cd ab 34 12"), "the value the program stored:\n{text}");
    let warning = h.app.log.entries.last().unwrap();
    assert_eq!(warning.kind, LogKind::Warning);
    assert!(warning.text.contains("the export shows the loaded (previously assembled) program"), "{}", warning.text);
}

/// Exporting is read-only: a listing or machine-code export of a paused,
/// edited program uses the loaded program and keeps the run, its undo
/// history and the Messages log (it used to reassemble and reset them).
#[test]
fn exports_never_reassemble_or_reset_a_paused_run() {
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    for _ in 0..3 {
        h.act(Action::Step);
    }
    let before = (h.app.machine.stats.instructions, h.app.machine.cpu.pc, h.app.machine.history.len());
    h.app.log.push(LogKind::Info, "marker");
    h.app.doc.text.push_str("# a comment\n");
    h.app.doc.mark_edited();
    let ctx = h.ctx.clone();
    for kind in [ExportKind::Listing, ExportKind::TextHex, ExportKind::TextBinary, ExportKind::TextRaw] {
        h.app.export_data(&ctx, kind).expect("exported");
        let after = (h.app.machine.stats.instructions, h.app.machine.cpu.pc, h.app.machine.history.len());
        assert_eq!(after, before, "{kind:?} kept the paused run");
    }
    assert!(h.app.doc.needs_assemble(), "not reassembled");
    assert!(h.app.log.entries.iter().any(|e| e.text == "marker"), "the log was not cleared");
    let warning = h.app.log.entries.last().unwrap();
    assert!(warning.text.contains("the export uses the loaded (previously assembled) program"), "{}", warning.text);
    // The export sheet previews every export without reassembling, resetting or logging.
    let entries = h.app.log.entries.len();
    for kind in [ExportKind::Listing, ExportKind::TextHex, ExportKind::TextRaw, ExportKind::DataDump] {
        h.app.shell.commands.push(Command::Export(kind));
        h.frames(3);
        let sheet = &h.app.shell.windows.export_sheet;
        assert!(sheet.open && sheet.kind == Some(kind), "{kind:?} opens the sheet first");
        assert!(sheet.rects.chip.is_some(), "{kind:?}: the stale banner");
        let after = (h.app.machine.stats.instructions, h.app.machine.cpu.pc, h.app.machine.history.len());
        assert_eq!(after, before, "{kind:?}: the preview kept the paused run");
        h.app.shell.windows.export_sheet.close();
    }
    assert!(h.app.doc.needs_assemble(), "the preview did not reassemble");
    assert_eq!(h.app.log.entries.len(), entries, "the preview logs nothing");
    // With nothing loaded, the program-only exports assemble a copy without loading it.
    let mut h = Harness::with_source(PROGRAM);
    h.app.log.push(LogKind::Info, "marker");
    let ctx = h.ctx.clone();
    let hex = h.app.export_data(&ctx, ExportKind::TextHex).expect("assembled for the export");
    assert_eq!(String::from_utf8(hex.into_bytes()).unwrap().lines().count(), 4);
    assert_eq!(h.app.machine.status, Status::Idle, "nothing loaded");
    assert!(h.app.log.entries.iter().any(|e| e.text == "marker"));
    // ... but the state exports need a program that ran.
    assert!(h.app.export_data(&ctx, ExportKind::Registers).is_none());
    assert!(h.status_note().is_some_and(|n| n.text.contains("assemble (F3) and run")));
    // A source that does not assemble is reported, not loaded.
    let mut h = Harness::with_source("bogus $t0\n");
    let ctx = h.ctx.clone();
    assert!(h.app.export_data(&ctx, ExportKind::Listing).is_none());
    assert!(h.app.log.entries.iter().any(|e| e.text.contains("does not assemble")));
}

/// bitmap_demo draws into a 4 KB `.space` frame: the dump has every row of it.
#[test]
fn the_data_dump_covers_space_buffers() {
    let ex = EXAMPLES.iter().find(|e| e.file_name == "bitmap_demo.asm").expect("the example exists");
    let mut h = Harness::with_source(ex.source);
    h.app.settings.run_speed = 0;
    h.act(Action::Run);
    for _ in 0..200 {
        if h.app.machine.is_halted() {
            break;
        }
        h.frame();
    }
    assert!(h.app.machine.is_halted(), "{:?}", h.app.machine.status);
    let ctx = h.ctx.clone();
    let dump = String::from_utf8(h.app.export_data(&ctx, ExportKind::DataDump).unwrap().into_bytes()).unwrap();
    let frame = h.app.machine.program.as_ref().unwrap().symbol("frame").unwrap().addr;
    assert!(dump.contains(&format!("0x{frame:08x}:")), "the frame's first row:\n{}", &dump[..dump.len().min(800)]);
    assert!(dump.contains(&format!("0x{:08x}:", frame + 4080)), "and its last row");
    // The drawn pixels are there: the first unit is the white border.
    let first = h.app.machine.mem.peek_u32(frame);
    assert_ne!(first, 0, "the program drew into the frame");
    let bytes = first.to_le_bytes();
    let row = format!("0x{frame:08x}:  {:02x} {:02x} {:02x} {:02x}", bytes[0], bytes[1], bytes[2], bytes[3]);
    assert!(dump.contains(&row), "{row}");
    let listing = String::from_utf8(h.app.export_data(&ctx, ExportKind::Listing).unwrap().into_bytes()).unwrap();
    let label = listing.lines().find(|l| l.starts_with("# frame ")).expect("data labels are listed");
    assert!(label.contains(&format!("0x{frame:08x}  (.data)")), "{label}");
}

/// File › Export › Registers and Memory range read the machine as it is now.
#[test]
fn registers_and_memory_ranges_are_exported() {
    let mut h = Harness::with_source(PROGRAM);
    h.act(Action::Assemble);
    h.act(Action::Step);
    let ctx = h.ctx.clone();
    let regs = String::from_utf8(h.app.export_data(&ctx, ExportKind::Registers).unwrap().into_bytes()).unwrap();
    assert!(regs.contains("after 1 instruction (PC = 0x00400004)"), "{regs}");
    assert!(regs.contains("$t0       $8      0x00000005               5"), "{regs}");
    // Memory range opens its window, prefilled.
    let frame = eframe::Frame::_new_kittest();
    h.app.export_as(&ctx, &frame, ExportKind::MemoryRange, None);
    assert!(h.app.shell.windows.range_dialog.open);
    assert!(!h.app.shell.windows.range_dialog.start.is_empty());
    // File ▸ Export opens the preview sheet first, on the chosen export; its
    // preview is the start of the file that is saved.
    h.app.shell.windows.range_dialog.open = false;
    h.app.shell.commands.push(Command::Export(ExportKind::Registers));
    h.frames(3);
    let sheet = &h.app.shell.windows.export_sheet;
    assert!(sheet.open && sheet.kind == Some(ExportKind::Registers));
    assert!(h.app.modal_open(), "the sheet is modal (D61)");
    let shown = sheet.rects.shown.clone();
    assert!(shown.len() > 3, "{shown:?}");
    assert_eq!(shown, regs.lines().take(shown.len()).collect::<Vec<_>>());
    let name = ExportKind::Registers.default_file_name(&crate::files::stem(&h.app.display_name()));
    assert_eq!(sheet.rects.header.0, name, "{:?}", sheet.rects.header);
    // Saving writes the very bytes export_data makes, with the note and the Messages entry.
    let dir = std::env::temp_dir().join(format!("mips-gui-export-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let target = super::export::ExportTarget::for_kind(ExportKind::Registers, "regs".into());
    let data = h.app.export_data(&ctx, ExportKind::Registers).unwrap();
    h.app.write_export(&ctx, dir.join("regs"), &target, data);
    assert_eq!(std::fs::read_to_string(dir.join("regs.txt")).unwrap(), regs, "the extension is appended");
    let entry = h.app.log.entries.last().unwrap();
    assert_eq!(entry.kind, LogKind::Success);
    assert!(entry.text.starts_with("Exported Registers (as it is now) to "), "{}", entry.text);
    assert!(h.status_note().is_some_and(|n| n.text.contains("Exported regs.txt")));
    std::fs::remove_dir_all(&dir).ok();
    // The sheet's Choose range… opens the range window; Assemble assembles; Cancel does nothing.
    use crate::export_sheet::ExportSheetEvent;
    h.app.shell.windows.export_sheet.close();
    h.app.handle_export_event(&ctx, &frame, ExportSheetEvent::ChooseRange);
    assert!(h.app.shell.windows.range_dialog.open);
    h.app.handle_export_event(&ctx, &frame, ExportSheetEvent::Cancel);
    h.app.handle_export_event(&ctx, &frame, ExportSheetEvent::Assemble);
    assert_eq!(h.app.actions.last(), Some(&Action::Assemble));
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn dropping_a_file_opens_it_and_records_it() {
    let dir = std::env::temp_dir().join(format!("mips-gui-app-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("dropped.asm");
    std::fs::write(&path, "# dropped\r\nnop\r\n").unwrap();
    let mut h = Harness::new();
    let p = path.clone();
    h.frame_with(Vec::new(), move |input| input.dropped_files.push(Arc::new(Dropped(p))));
    assert_eq!(h.app.doc.path.as_deref(), Some(path.as_path()));
    assert_eq!(h.app.doc.text, "# dropped\nnop\n");
    assert_eq!(h.app.shell.line_ending, LineEnding::CrLf);
    assert_eq!(h.app.settings.recent_files.first(), Some(&path));
    assert_eq!(h.app.display_name(), "dropped.asm");
    // Saving writes the original line endings back.
    h.app.doc.text.push_str("syscall\n");
    h.app.doc.mark_edited();
    let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
    assert!(h.app.save(&ctx, &frame));
    assert_eq!(std::fs::read(&path).unwrap(), b"# dropped\r\nnop\r\nsyscall\r\n");
    assert!(!h.app.doc.dirty);
    // A missing file is reported and removed from the recent list.
    let missing = dir.join("missing.asm");
    h.app.settings.add_recent(missing.clone());
    h.app.open_path(&ctx, missing.clone());
    assert!(!h.app.settings.recent_files.contains(&missing));
    assert!(h.app.log.entries.iter().any(|e| e.kind == LogKind::Error && e.text.contains("does not exist")));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn examples_open_untitled_with_a_suggested_name() {
    let mut h = Harness::new();
    assert!(!EXAMPLES.is_empty());
    h.app.actions.push(Action::OpenExample(0));
    h.frame();
    assert_eq!(h.app.doc.text, EXAMPLES[0].source);
    assert_eq!(h.app.doc.path, None);
    assert_eq!(h.app.display_name(), EXAMPLES[0].file_name);
    // Out-of-range indices are reported, not a crash.
    h.app.shell.notifier = Notifier::default();
    h.app.actions.push(Action::OpenExample(usize::MAX));
    h.frame();
    assert!(h.status_note().is_some());
}

#[test]
fn session_restore_prefers_the_draft() {
    let mut h = Harness::new();
    let draft = Session { text: Some("# draft\n".into()), dirty: true, file: None, ..Default::default() };
    h.app.restore_session(Some(draft));
    assert_eq!(h.app.doc.text, "# draft\n");
    assert!(h.app.doc.dirty);
    assert!(h.app.log.entries.iter().any(|e| e.text.contains("Restored your unsaved changes")));
    let gone = Session { file: Some(PathBuf::from("Z:/definitely/missing.asm")), ..Default::default() };
    h.app.restore_session(Some(gone));
    assert_eq!(h.app.doc.text, default_program());
    assert!(h.app.log.entries.iter().any(|e| e.kind == LogKind::Warning && e.text.contains("Could not reopen")));
}

/// `text` as UTF-16 (little-endian) with a byte-order mark, as Windows PowerShell 5.1 writes it.
fn utf16le(text: &str) -> Vec<u8> {
    let mut bytes = vec![0xFF, 0xFE];
    bytes.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
    bytes
}

/// WA §2.1, §9, WA-25: how the file was stored, when it was opened and
/// saved, and its saved text (for "{n} unsaved edits").
#[test]
fn opening_and_saving_record_the_file_state() {
    use crate::panels::log::LogSource;
    use mips_core::syscalls::TextEncoding;
    let dir = std::env::temp_dir().join(format!("mips-gui-encoding-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("wide.asm");
    std::fs::write(&path, utf16le("main:   nop\r\n        nop\r\n")).unwrap();
    let mut h = Harness::new();
    h.app.shell.windows.show_welcome = false;
    let (ctx, frame) = (h.ctx.clone(), eframe::Frame::_new_kittest());
    let before = std::time::SystemTime::now();
    h.app.open_path(&ctx, path.clone());
    let doc = &h.app.doc;
    assert_eq!(doc.text, "main:   nop\n        nop\n");
    assert_eq!((doc.encoding, doc.lossy, doc.crlf), (TextEncoding::Utf16Le, false, true));
    assert!(doc.opened_at.is_some_and(|t| t >= before));
    assert_eq!(doc.saved_at, doc.opened_at, "opening counts as the last save");
    assert_eq!(doc.saved_text.as_deref(), Some(doc.text.as_str()));
    assert_eq!((doc.unsaved_edits(), doc.dirty_since()), (Some(0), None));
    // Open and encoding notes come from File (for the Write-stage Messages popover).
    let note = h.app.log.entries.iter().find(|e| e.text.contains("was saved as UTF-16")).expect("the encoding note");
    assert_eq!((note.kind, note.source), (LogKind::Warning, LogSource::File));
    assert!(h.app.log.entries.iter().any(|e| e.text.starts_with("Opened wide.asm") && e.source == LogSource::File));
    // An edit: one unsaved edit, dirty since now.
    h.app.doc.text.push_str("        syscall\n");
    h.app.doc.mark_edited();
    assert_eq!(h.app.doc.unsaved_edits(), Some(1));
    assert!(h.app.doc.dirty_since().is_some());
    // Saving writes UTF-8 with the file's CRLF line endings.
    assert!(h.app.save(&ctx, &frame));
    let doc = &h.app.doc;
    assert_eq!((doc.encoding, doc.crlf, doc.dirty), (TextEncoding::Utf8, true, false));
    assert_eq!(doc.saved_text.as_deref(), Some(doc.text.as_str()));
    assert!(doc.saved_at >= doc.opened_at);
    assert_eq!((doc.unsaved_edits(), doc.dirty_since()), (Some(0), None));
    assert_eq!(std::fs::read(&path).unwrap(), b"main:   nop\r\n        nop\r\n        syscall\r\n");
    assert!(h.app.log.entries.iter().any(|e| e.text == "Saved wide.asm." && e.source == LogSource::File));
    // Reopened from disk by a restored session: the same fields (WA §9).
    std::fs::write(&path, utf16le("main:   nop\r\n")).unwrap();
    let session = Session { file: Some(path.clone()), line_ending: LineEnding::CrLf, ..Default::default() };
    h.app.restore_session(Some(session));
    let doc = &h.app.doc;
    assert_eq!((doc.encoding, doc.crlf, doc.dirty), (TextEncoding::Utf16Le, true, false));
    assert!(doc.opened_at.is_some());
    assert_eq!(doc.saved_text.as_deref(), Some("main:   nop\n"));
    // A restored draft: opened now, its saved text unknown.
    let draft = Session { text: Some("# draft\n".into()), dirty: true, file: Some(path.clone()), ..Default::default() };
    h.app.restore_session(Some(draft));
    let doc = &h.app.doc;
    assert!(doc.opened_at.is_some());
    assert_eq!((doc.saved_text.clone(), doc.unsaved_edits(), doc.dirty_since()), (None, None, None));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// New files are never saved; examples are opened copies.
#[test]
fn new_files_and_examples_are_not_saved_yet() {
    let mut h = Harness::with_source("nop\n");
    h.act(Action::NewFile);
    let doc = &h.app.doc;
    assert_eq!(doc.text, "", "File ▸ New is empty: the editor's start chooser offers the template (WA §3.3.9)");
    assert_eq!((doc.saved_at, doc.opened_at, doc.saved_text.clone()), (None, None, None));
    assert_eq!(doc.crlf, cfg!(windows), "new files use the platform's line endings");
    h.act(Action::OpenExample(0));
    let doc = &h.app.doc;
    assert!(doc.opened_at.is_some());
    assert_eq!((doc.saved_at, doc.saved_text.clone()), (None, None));
}
