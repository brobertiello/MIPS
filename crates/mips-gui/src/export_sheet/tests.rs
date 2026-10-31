//! Tests of the export sheet: the preview of every export (drawn headless in
//! three themes and audited), disabled exports with the menu's reasons, the
//! stale banner per export, the cache, the events (Save with the typed name,
//! Choose range, Assemble, Cancel), errors, raw bytes, the 960 × 600 clamp
//! below the header (R25) and the glyphs.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::breakpoint_list::BreakpointBook;
use crate::commands::Command;
use crate::document::Document;
use crate::header::HeaderAnchors;
use crate::notify::Notifier;
use crate::panels::testing::{self, audit};
use crate::panels::{Action, MessageLog};
use crate::run_state::RunView;
use crate::settings::{Settings, ThemeChoice};
use crate::settings_ui::LoadedState;
use crate::workbench::Stage;
use eframe::egui::{Context, Event, FontFamily, FullOutput, Modifiers, PointerButton, Pos2, RawInput};
use mips_core::{Machine, MachineConfig};

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1440.0, 900.0) };
const WORKSPACE: Rect = Rect { min: Pos2::new(0.0, 56.0), max: Pos2::new(1440.0, 866.0) };
const THREE: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

const FACT: &str = "        .data\nmsg:    .asciiz \"Recursive factorial\"\nvals:   .word 1, 2, 3\n        .text\n\
                    main:   li $a0, 3\n        la $t1, vals\n        lw $t2, 0($t1)\n        addi $t2, $t2, 5\n  \
                    sw $t2, 4($t1)\n        li $v0, 10\n        syscall\n";

/// A context in `theme` at the default text sizes, after one pass.
fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    let d = Settings::default();
    appearance::apply(&ctx, StyleKey { theme, body: d.font_size, mono: d.code_font_size });
    ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
    ctx
}

/// Everything a frame of the sheet reads.
struct World {
    machine: Machine,
    doc: Document,
    settings: Settings,
    log: MessageLog,
    ui: UiState,
    run_view: RunView,
    breakpoints: BreakpointBook,
    notifier: Notifier,
    actions: Vec<Action>,
    commands: Vec<Command>,
    screen: Rect,
    workspace: Rect,
    time: f64,
    events: Vec<ExportSheetEvent>,
}

impl World {
    /// `source` in the editor, nothing loaded.
    fn new(source: &str) -> Self {
        let mut world = Self {
            machine: Machine::new(MachineConfig::default()),
            doc: Document::new(source.to_string(), None),
            settings: Settings::default(),
            log: MessageLog::default(),
            ui: UiState::default(),
            run_view: RunView::default(),
            breakpoints: BreakpointBook::default(),
            notifier: Notifier::default(),
            actions: Vec::new(),
            commands: Vec::new(),
            screen: SCREEN,
            workspace: WORKSPACE,
            time: 1.0,
            events: Vec::new(),
        };
        world.sync_ui();
        world
    }

    /// `source` assembled, loaded and stepped `steps` times.
    fn loaded(source: &str, steps: usize) -> Self {
        let mut world = Self::new(source);
        world.assemble();
        for _ in 0..steps {
            world.machine.step();
        }
        world
    }

    /// Assemble the editor's source and load it, as F3 does.
    fn assemble(&mut self) {
        let program = mips_core::assemble(&self.doc.text, &AsmOptions::default()).expect("assembles");
        self.machine.load(Arc::new(program));
        self.doc.assembled_revision = Some(self.doc.revision);
        self.sync_ui();
    }

    /// An edit after the assembly (the loaded program is stale).
    fn edit(&mut self) {
        self.doc.text.push_str("# a comment\n");
        self.doc.mark_edited();
        self.sync_ui();
    }

    fn sync_ui(&mut self) {
        self.ui.loaded = self.machine.program.is_some();
        self.ui.has_source = !self.doc.text.trim().is_empty();
    }

    /// One frame of the sheet with `events`.
    fn frame(&mut self, ctx: &Context, sheet: &mut ExportSheet, events: Vec<Event>) -> FullOutput {
        self.time += 0.1;
        let loaded = LoadedState { program_args: None, last_reassemble_reason: None };
        let mut wcx = WindowCtx {
            machine: &mut self.machine,
            doc: &mut self.doc,
            settings: &mut self.settings,
            log: &mut self.log,
            ui: &self.ui,
            run_view: &self.run_view,
            breakpoints: &self.breakpoints,
            notifier: &mut self.notifier,
            stage: Stage::Assemble,
            workspace: self.workspace,
            now: self.time,
            loaded: &loaded,
            actions: &mut self.actions,
            commands: &mut self.commands,
            file_label: "fact.asm",
            example: None,
            anchors: HeaderAnchors::default(),
        };
        // Frames 0.1 s apart.
        let input = RawInput {
            screen_rect: Some(self.screen),
            time: Some(self.time),
            predicted_dt: 0.1,
            events,
            ..Default::default()
        };
        let mut ev = None;
        let mut out = ctx.run_ui(input, |ui| ev = sheet.show(ui.ctx(), &mut wcx));
        out.textures_delta.clear();
        self.events.extend(ev);
        out
    }

    /// Four frames (the modal measures itself in the first and fades in).
    fn settle(&mut self, ctx: &Context, sheet: &mut ExportSheet) -> FullOutput {
        for _ in 0..3 {
            self.frame(ctx, sheet, vec![]);
        }
        self.frame(ctx, sheet, vec![])
    }

    /// Click at `at` (move, press, release), then one more frame.
    fn click(&mut self, ctx: &Context, sheet: &mut ExportSheet, at: Pos2) -> FullOutput {
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(ctx, sheet, vec![Event::PointerMoved(at)]);
        self.frame(ctx, sheet, vec![press(true)]);
        self.frame(ctx, sheet, vec![press(false)]);
        self.frame(ctx, sheet, vec![])
    }

    fn key(&mut self, ctx: &Context, sheet: &mut ExportSheet, key: Key) {
        let ev = |pressed| Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        self.frame(ctx, sheet, vec![ev(true), ev(false)]);
        self.frame(ctx, sheet, vec![]);
    }
}

/// Every text drawn in `out`.
fn texts(out: &FullOutput) -> String {
    let mut all = String::new();
    for clipped in &out.shapes {
        if let egui::Shape::Text(t) = &clipped.shape {
            all.push_str(t.galley.text());
            all.push('\n');
        }
    }
    all
}

fn item_rect(sheet: &ExportSheet, kind: ExportKind) -> Rect {
    sheet.rects.items.iter().find(|(k, _)| *k == kind).map(|(_, r)| *r).unwrap_or_else(|| panic!("no row {kind:?}"))
}

fn all_kinds() -> Vec<ExportKind> {
    ExportKind::MENU_GROUPS.iter().flat_map(|g| g.iter().copied()).collect()
}

#[test]
fn every_export_previews_in_three_themes() {
    for theme in THREE {
        let ctx = themed(theme);
        let mut world = World::loaded(FACT, 5);
        for kind in all_kinds() {
            let mut sheet = ExportSheet::default();
            sheet.open(Some(kind));
            let out = world.settle(&ctx, &mut sheet);
            audit::assert_readable(&ctx, &out);
            let all = texts(&out);
            assert!(all.contains("Export"), "{kind:?}: the title");
            assert!(all.contains("PROGRAM IMAGE") && all.contains("LISTING"), "{kind:?}: the groups");
            for k in all_kinds() {
                assert!(all.contains(k.sheet_label()), "{kind:?}: {k:?} listed");
            }
            assert!(!all.contains("Source changed"), "{kind:?}: not stale");
            assert_eq!(sheet.rects.items.len(), 7);
            let file = kind.default_file_name("fact");
            if kind == ExportKind::MemoryRange {
                assert!(all.contains(RANGE_TITLE) && all.contains("then the format."), "{all}");
                assert!(all.contains(CHOOSE_RANGE_LABEL) && all.contains(RANGE_HINT));
                continue;
            }
            assert!(all.contains(SAVE_LABEL) && all.contains(SAVE_HINT), "{kind:?}");
            assert_eq!(sheet.rects.header.0, file, "{kind:?}: the file name");
            assert!(all.contains(&file), "{kind:?}: the header and the field show {file}");
            let meta = &sheet.rects.header.1;
            assert!(meta.starts_with(&format!("{} (*.{}) · ", kind.filter_name(), kind.extension())), "{meta}");
            assert_eq!(meta.contains("after 5 instructions"), kind.uses_machine_state(), "{kind:?}: {meta}");
            assert_eq!(meta.contains(" lines"), !kind.is_binary(), "{kind:?}: {meta}");
            assert!(!sheet.rects.shown.is_empty(), "{kind:?}: lines in the well");
            assert!(sheet.rects.tail == END_OF_FILE || sheet.rects.tail.starts_with('…'), "{}", sheet.rects.tail);
        }
    }
}

/// The well shows the start of the very file that is saved.
#[test]
fn previews_show_the_start_of_the_saved_file() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::loaded(FACT, 5);
    for kind in [ExportKind::TextHex, ExportKind::DataDump, ExportKind::Registers, ExportKind::Listing] {
        let program = world.machine.program.clone().unwrap();
        let data = export::export_machine(kind, &program, &world.machine, ListingOptions::default()).unwrap();
        let ExportData::Text(file) = &data else { panic!("{kind:?} is text") };
        let mut sheet = ExportSheet::default();
        sheet.open(Some(kind));
        world.settle(&ctx, &mut sheet);
        let shown = &sheet.rects.shown;
        let expected: Vec<String> = file.lines().take(shown.len()).map(str::to_owned).collect();
        assert_eq!(shown, &expected, "{kind:?}");
        let total = file.lines().count();
        let lines = if total == 1 { "1 line".to_string() } else { format!("{} lines", group_thousands(total as u64)) };
        assert!(sheet.rects.header.1.contains(&lines), "{kind:?}: {}", sheet.rects.header.1);
        assert!(sheet.rects.header.1.contains(&export::describe_size(data.len())));
        let more = total - shown.len();
        let tail = &sheet.rects.tail;
        match more {
            0 => assert_eq!(tail, END_OF_FILE),
            1 => assert_eq!(tail, "… 1 more line in the file"),
            k => assert_eq!(tail, &format!("… {} more lines in the file", group_thousands(k as u64))),
        }
    }
}

#[test]
fn raw_bytes_are_shown_as_rows_of_bytes() {
    let ctx = themed(ThemeChoice::Dark);
    let mut world = World::loaded(FACT, 0);
    let mut sheet = ExportSheet::default();
    sheet.open(Some(ExportKind::TextRaw));
    let out = world.settle(&ctx, &mut sheet);
    audit::assert_readable(&ctx, &out);
    let shown = &sheet.rects.shown;
    assert!(shown[0].starts_with("(binary file ") && shown[0].ends_with("lowest address first)"), "{shown:?}");
    assert_eq!(shown[1], "");
    // li, la (2), lw, addi, sw, li, syscall: 8 words, 32 bytes, 2 rows.
    let program = world.machine.program.clone().unwrap();
    let ExportData::Bytes(bytes) =
        export::export_machine(ExportKind::TextRaw, &program, &world.machine, ListingOptions::default()).unwrap()
    else {
        panic!("raw bytes")
    };
    assert_eq!(shown[2..].to_vec(), export::byte_rows(&bytes, RAW_ROWS));
    assert!(shown[2].starts_with("0000:  "), "{}", shown[2]);
    assert_eq!(sheet.rects.tail, END_OF_FILE);
    let meta = &sheet.rects.header.1;
    assert_eq!(meta, &format!("Raw binary (*.bin) · {} bytes", bytes.len()), "no line count for a binary file");
}

/// A long raw file: eight rows, then the bytes left.
#[test]
fn long_raw_files_say_how_many_bytes_are_left() {
    let data = ExportData::Bytes((0..=255u8).cycle().take(1000).collect());
    let preview = preview_of(&data, 0);
    let PreviewBody::Bytes { rows, len } = &preview.body else { panic!("bytes") };
    assert_eq!((rows.len(), *len), (RAW_ROWS, 1000));
    assert_eq!(rows[1], "0010:  10 11 12 13 14 15 16 17  18 19 1a 1b 1c 1d 1e 1f");
}

/// Disabled exports carry the menu's reasons; the sheet starts on the first
/// export that is available.
#[test]
fn disabled_exports_are_greyed_with_the_menus_reasons() {
    for theme in THREE {
        let ctx = themed(theme);
        // Not assembled: the state exports need a loaded program.
        let mut world = World::new(FACT);
        let mut sheet = ExportSheet::default();
        sheet.open(None);
        let out = world.settle(&ctx, &mut sheet);
        audit::assert_readable(&ctx, &out);
        assert_eq!(sheet.kind, Some(ExportKind::TextHex), "the first available export");
        assert!(world.machine.program.is_none(), "the preview loaded nothing");
        assert!(sheet.rects.shown.iter().any(|l| l.len() == 8), "the hex words of an assembled copy");
        for (kind, why) in availability(&world.ui) {
            let expected = kind.uses_machine_state().then(|| menus::EXPORT_NEEDS_STATE.to_string());
            assert_eq!(why, expected, "{kind:?}");
        }
        // A greyed row cannot be chosen; its reason is its hover text.
        let regs = item_rect(&sheet, ExportKind::Registers);
        world.click(&ctx, &mut sheet, regs.center());
        assert_eq!(sheet.kind, Some(ExportKind::TextHex), "Registers… is greyed");
        // Opened on a greyed export, the sheet says why and Save is disabled.
        let mut sheet = ExportSheet::default();
        sheet.open(Some(ExportKind::DataDump));
        let out = world.settle(&ctx, &mut sheet);
        audit::assert_readable(&ctx, &out);
        assert!(texts(&out).contains(menus::EXPORT_NEEDS_STATE), "{}", texts(&out));
        let primary = sheet.rects.primary;
        world.click(&ctx, &mut sheet, primary.center());
        assert!(world.events.is_empty() && sheet.open, "Save is disabled: {:?}", world.events);
    }
    // An empty editor greys everything with one reason.
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new("   \n");
    assert!(availability(&world.ui).iter().all(|(_, why)| why.as_deref() == Some(menus::EXPORT_NEEDS_SOURCE)));
    let mut sheet = ExportSheet::default();
    sheet.open(None);
    let out = world.settle(&ctx, &mut sheet);
    assert!(texts(&out).contains(menus::EXPORT_NEEDS_SOURCE));
}

#[test]
fn the_stale_banner_names_what_the_export_shows() {
    assert_eq!(
        stale_text(ExportKind::DataDump),
        "The export shows the loaded (previously assembled) program as it is now. Press F3 to assemble your \
         changes (that resets the program)."
    );
    assert_eq!(
        stale_text(ExportKind::Listing),
        "The export uses the loaded (previously assembled) program. Press F3 first if your changes should be in it."
    );
    assert_eq!(stale_text(ExportKind::Registers), stale_text(ExportKind::MemoryRange));
    assert_eq!(stale_text(ExportKind::TextHex), stale_text(ExportKind::TextRaw));
    for theme in THREE {
        let ctx = themed(theme);
        let mut world = World::loaded(FACT, 3);
        world.edit();
        for (kind, phrase) in [(ExportKind::DataDump, "as it is now"), (ExportKind::TextBinary, "Press F3 first")] {
            let mut sheet = ExportSheet::default();
            sheet.open(Some(kind));
            let out = world.settle(&ctx, &mut sheet);
            audit::assert_readable(&ctx, &out);
            let all = texts(&out);
            assert!(all.contains(STALE_TITLE) && all.contains(phrase), "{kind:?}: {all}");
            assert!(all.contains(ASSEMBLE_CHIP));
            // Assemble F3 asks the shell to assemble; the sheet stays open.
            let chip = sheet.rects.chip.expect("the chip");
            world.click(&ctx, &mut sheet, chip.center());
            assert_eq!(world.events.drain(..).collect::<Vec<_>>(), vec![ExportSheetEvent::Assemble]);
            assert!(sheet.open, "the sheet stays open");
        }
        // Once assembled, the banner goes and the preview is redone.
        let mut sheet = ExportSheet::default();
        sheet.open(Some(ExportKind::Listing));
        world.settle(&ctx, &mut sheet);
        let runs = sheet.cache.runs;
        world.assemble();
        let out = world.settle(&ctx, &mut sheet);
        assert!(!texts(&out).contains(STALE_TITLE));
        assert!(sheet.rects.chip.is_none());
        assert_eq!(sheet.cache.runs, runs + 1, "the new program is previewed");
    }
    // Nothing loaded: no banner (the export is made from the source).
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new(FACT);
    let mut sheet = ExportSheet::default();
    sheet.open(Some(ExportKind::Listing));
    assert!(!texts(&world.settle(&ctx, &mut sheet)).contains(STALE_TITLE));
}

#[test]
fn the_preview_is_cached_per_key() {
    let key =
        PreviewKey { kind: ExportKind::DataDump, program: 1, executed: 10, stale: false, revision: 1, reg_names: true };
    let preview = |n| Preview { body: PreviewBody::ChooseRange, size: n, executed: 0 };
    let mut cache = PreviewCache::default();
    assert_eq!(cache.get(key, 0.0, || preview(1)).size, 1);
    assert_eq!(cache.get(key, 5.0, || preview(2)).size, 1, "same key: cached");
    for other in [
        PreviewKey { kind: ExportKind::Registers, ..key },
        PreviewKey { program: 2, ..key },
        PreviewKey { stale: true, ..key },
        PreviewKey { revision: 2, ..key },
        PreviewKey { reg_names: false, ..key },
    ] {
        let runs = cache.runs;
        cache.get(other, 5.0, || preview(3));
        assert_eq!(cache.runs, runs + 1, "{other:?} is computed");
        cache.get(key, 5.0, || preview(1));
    }
    // A running program: refreshed at most every REFRESH_SECS.
    let runs = cache.runs;
    let ran = PreviewKey { executed: 11, ..key };
    cache.get(ran, 5.0 + REFRESH_SECS / 2.0, || preview(4));
    assert_eq!(cache.runs, runs, "too soon after the last preview");
    cache.get(ran, 5.0 + REFRESH_SECS * 2.0, || preview(4));
    assert_eq!(cache.runs, runs + 1, "refreshed");
    cache.clear();
    cache.get(ran, 6.0, || preview(5));
    assert_eq!(cache.runs, runs + 2);

    // Through the sheet: frames reuse the preview until the machine steps.
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::loaded(FACT, 1);
    let mut sheet = ExportSheet::default();
    sheet.open(Some(ExportKind::Registers));
    world.settle(&ctx, &mut sheet);
    world.settle(&ctx, &mut sheet);
    assert_eq!(sheet.cache.runs, 1, "one preview for eight frames");
    world.machine.step();
    world.time += 1.0;
    world.settle(&ctx, &mut sheet);
    assert_eq!(sheet.cache.runs, 2, "a step makes a new preview");
    assert!(sheet.rects.header.1.contains("after 2 instructions"), "{}", sheet.rects.header.1);
    // Choosing another export previews it.
    let dump = item_rect(&sheet, ExportKind::DataDump);
    world.click(&ctx, &mut sheet, dump.center());
    assert_eq!(sheet.kind, Some(ExportKind::DataDump));
    assert_eq!(sheet.cache.runs, 3);
    assert_eq!(sheet.rects.header.0, "fact_data.txt", "the default name follows the export");
}

#[test]
fn save_sends_the_export_and_the_file_name() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::loaded(FACT, 2);
    let mut sheet = ExportSheet::default();
    sheet.open(Some(ExportKind::DataDump));
    world.settle(&ctx, &mut sheet);
    let primary = sheet.rects.primary;
    world.click(&ctx, &mut sheet, primary.center());
    assert_eq!(
        world.events.drain(..).collect::<Vec<_>>(),
        vec![ExportSheetEvent::Save { kind: ExportKind::DataDump, file_name: "fact_data.txt".into() }]
    );
    assert!(!sheet.open, "the sheet closes before the Save dialog");
    // A typed name keeps its own extension, or gets the export's.
    assert_eq!(final_file_name("dump", ExportKind::DataDump, "fact"), "dump.txt");
    assert_eq!(final_file_name("dump.log", ExportKind::DataDump, "fact"), "dump.log");
    assert_eq!(final_file_name("  ", ExportKind::Listing, "fact"), "fact_listing.lst");
    // Typed in the field; Enter saves; the typed name stays when another export is chosen.
    sheet.open(Some(ExportKind::Listing));
    world.settle(&ctx, &mut sheet);
    let field = sheet.rects.field;
    world.click(&ctx, &mut sheet, field.center());
    world.frame(
        &ctx,
        &mut sheet,
        vec![Event::Key {
            key: Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::COMMAND,
        }],
    );
    world.frame(&ctx, &mut sheet, vec![Event::Text("mine".into())]);
    world.frame(&ctx, &mut sheet, vec![]);
    assert!(sheet.name_edited);
    assert_eq!(sheet.file_name, "mine");
    assert_eq!(sheet.rects.header.0, "mine.lst", "the header shows the name that will be saved");
    world.key(&ctx, &mut sheet, Key::Enter);
    assert_eq!(
        world.events.drain(..).collect::<Vec<_>>(),
        vec![ExportSheetEvent::Save { kind: ExportKind::Listing, file_name: "mine.lst".into() }]
    );
}

#[test]
fn memory_range_cancel_and_esc() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::loaded(FACT, 2);
    let mut sheet = ExportSheet::default();
    sheet.open(Some(ExportKind::MemoryRange));
    world.settle(&ctx, &mut sheet);
    let primary = sheet.rects.primary;
    world.click(&ctx, &mut sheet, primary.center());
    assert_eq!(world.events.drain(..).collect::<Vec<_>>(), vec![ExportSheetEvent::ChooseRange]);
    assert!(!sheet.open);
    sheet.open(None);
    world.settle(&ctx, &mut sheet);
    let cancel = sheet.rects.cancel;
    world.click(&ctx, &mut sheet, cancel.center());
    assert_eq!(world.events.drain(..).collect::<Vec<_>>(), vec![ExportSheetEvent::Cancel]);
    assert!(!sheet.open);
    sheet.open(None);
    world.settle(&ctx, &mut sheet);
    world.key(&ctx, &mut sheet, Key::Escape);
    assert_eq!(world.events.drain(..).collect::<Vec<_>>(), vec![ExportSheetEvent::Cancel]);
    assert!(!sheet.open);
}

#[test]
fn arrow_keys_move_between_available_exports() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new(FACT);
    let mut sheet = ExportSheet::default();
    sheet.open(Some(ExportKind::TextRaw));
    world.settle(&ctx, &mut sheet);
    world.key(&ctx, &mut sheet, Key::ArrowDown);
    assert_eq!(sheet.kind, Some(ExportKind::Listing), "the state exports are greyed and skipped");
    world.key(&ctx, &mut sheet, Key::ArrowUp);
    assert_eq!(sheet.kind, Some(ExportKind::TextRaw));
}

/// An export that fails shows its reason in an error notice; Save is disabled.
#[test]
fn export_errors_disable_save() {
    for theme in THREE {
        let ctx = themed(theme);
        let mut world = World::loaded("        .data\nx:      .word 7\n        .text\n", 0);
        let mut sheet = ExportSheet::default();
        sheet.open(Some(ExportKind::TextHex));
        let out = world.settle(&ctx, &mut sheet);
        audit::assert_readable(&ctx, &out);
        let all = texts(&out);
        assert!(all.contains("no instructions in the .text segment"), "{all}");
        assert!(sheet.rects.shown.is_empty(), "no well");
        let primary = sheet.rects.primary;
        world.click(&ctx, &mut sheet, primary.center());
        assert!(world.events.is_empty() && sheet.open);
    }
    // Nothing loaded and the source does not assemble.
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new("bogus $t0\n");
    let mut sheet = ExportSheet::default();
    sheet.open(Some(ExportKind::Listing));
    let out = world.settle(&ctx, &mut sheet);
    assert!(texts(&out).contains(DOES_NOT_ASSEMBLE));
    assert!(world.machine.program.is_none());
}

/// At 960 × 600 the sheet shrinks to stay inside the workspace, below the
/// header (R25); at 1440 × 900 it is 1040 wide and also below it.
#[test]
fn the_sheet_fits_the_workspace_at_960_by_600() {
    for (screen, workspace, full) in [
        (vec2(960.0, 600.0), Rect::from_min_max(pos2(0.0, 56.0), pos2(960.0, 566.0)), false),
        (vec2(1440.0, 900.0), WORKSPACE, true),
    ] {
        let ctx = themed(ThemeChoice::Light);
        let mut world = World::loaded(FACT, 2);
        world.edit();
        world.screen = Rect::from_min_size(Pos2::ZERO, screen);
        world.workspace = workspace;
        let mut sheet = ExportSheet::default();
        sheet.open(Some(ExportKind::DataDump));
        let out = world.settle(&ctx, &mut sheet);
        audit::assert_readable(&ctx, &out);
        let body = sheet.rects.body;
        let top = body.top() - window::MODAL_TITLE_H - 2.0;
        assert!(top >= workspace.top(), "{screen:?}: the sheet starts below the header ({top})");
        assert!(body.bottom() <= workspace.bottom(), "{screen:?}: and ends above the bottom chrome");
        assert!(sheet.rects.primary.bottom() <= body.bottom() && sheet.rects.primary.right() <= body.right());
        assert!(sheet.rects.field.left() >= body.left());
        assert!(sheet.rects.shown.len() >= 3, "{screen:?}: the well still shows lines");
        if full {
            assert!((body.width() - (1040.0 - 4.0)).abs() < 1.0, "{body:?}");
        } else {
            assert!(body.width() <= 960.0 - 48.0, "{body:?}");
        }
    }
}

#[test]
fn preview_helpers() {
    let preview = |body| Preview { body, size: 2_600, executed: 52 };
    let lines = |total| PreviewBody::Lines { lines: vec![], total, capped: false };
    assert_eq!(
        meta_text(ExportKind::DataDump, &preview(lines(1_204))),
        "Text (*.txt) · about 2.5 KB · 1,204 lines · after 52 instructions"
    );
    assert_eq!(meta_text(ExportKind::Listing, &preview(lines(1))), "Listing (*.lst) · about 2.5 KB · 1 line");
    let capped = PreviewBody::Lines { lines: vec![], total: LINE_COUNT_CAP, capped: true };
    assert!(meta_text(ExportKind::TextHex, &preview(capped)).ends_with("more than 1,000,000 lines"));
    let one = Preview { body: lines(3), size: 3, executed: 1 };
    assert!(meta_text(ExportKind::Registers, &one).ends_with("3 bytes · 3 lines · after 1 instruction"));
    let data = ExportData::Text("a\nb\nc\n".into());
    let p = preview_of(&data, 7);
    assert_eq!(p.body, PreviewBody::Lines { lines: vec!["a".into(), "b".into(), "c".into()], total: 3, capped: false });
    assert_eq!((p.size, p.executed), (6, 7));
}

#[test]
fn the_sheets_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let mut copy = vec![
        STALE_TITLE,
        ASSEMBLE_CHIP,
        SAVE_HINT,
        RANGE_HINT,
        SAVE_LABEL,
        CHOOSE_RANGE_LABEL,
        RANGE_TITLE,
        RANGE_TEXT,
        RAW_HEADER,
        END_OF_FILE,
        DOES_NOT_ASSEMBLE,
        NOTHING_TO_EXPORT,
        RANGE_NAME_TIP,
        FILE_NAME_LABEL,
    ];
    copy.extend(GROUP_TITLES);
    let descriptions: Vec<&str> = all_kinds().iter().map(|k| k.short_description()).collect();
    copy.extend(descriptions);
    let labels: Vec<&str> = all_kinds().iter().map(|k| k.sheet_label()).collect();
    copy.extend(labels);
    let stale = [stale_text(ExportKind::DataDump), stale_text(ExportKind::Listing)];
    copy.extend(stale.iter().map(String::as_str));
    let tails = "… 3 more lines in the file · after 52 instructions";
    copy.push(tails);
    for text in copy {
        let missing = crate::wb::text::missing_glyphs(&ctx, &FontFamily::Proportional, text);
        assert!(missing.is_empty(), "{text:?}: {missing:?}");
    }
    // The raw header is drawn in mono: its dash is checked there too (or replaced).
    let mono = crate::wb::text::glyph_or(&ctx, '—', "-");
    let header = RAW_HEADER.replace('—', &mono);
    assert!(crate::wb::text::missing_glyphs(&ctx, &FontFamily::Monospace, &header).is_empty());
}
