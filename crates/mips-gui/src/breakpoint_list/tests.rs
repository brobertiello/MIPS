//! Breakpoint model and window tests.

use super::window::{self, View};
use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::{self, audit};
use crate::settings::{Settings, ThemeChoice};
use eframe::egui::{Context, Event, FullOutput, PointerButton, Pos2, RawInput, Rect, pos2};
use mips_core::AsmOptions;

const SRC: &str = "main:   li $t0, 0x12345678\n        addi $t0, $t0, 1\nloop:   nop\n        j loop\n";

fn program(src: &str) -> Program {
    mips_core::assemble(src, &AsmOptions::default()).expect("assembles")
}

#[test]
fn the_book_counts_hits_and_breakpoints() {
    let mut book = BreakpointBook::default();
    assert_eq!((book.total(), book.hits(0x0040_0000)), (0, 0));
    book.lines.push(SavedBreakpoint { file: None, line: 3, word: 0 });
    book.addrs.insert(0x0040_0008);
    book.disabled.push(SavedBreakpoint { file: None, line: 9, word: 0 });
    book.disabled.push(SavedBreakpoint { file: Some("lib.asm".into()), line: 2, word: 0 });
    book.disabled_addrs.insert(0x0040_0020);
    assert_eq!(book.total(), 3);
    assert_eq!(book.disabled_count(), 2);
    assert!(book.is_disabled(0x0040_0020) && !book.is_disabled(0x0040_0008));
    assert_eq!(book.first_disabled_line(), Some(SourceLoc::new(0, 9)));
    book.record_hit(0x0040_0008);
    book.record_hit(0x0040_0008);
    assert_eq!(book.hits(0x0040_0008), 2);
    book.clear_hits();
    assert_eq!(book.hits(0x0040_0008), 0);
}

#[test]
fn lines_follow_edits_and_words_of_expansions() {
    let old = program(SRC);
    // The second word of the li expansion, and the addi.
    let li2 = old.text[1].addr;
    let addi = old.first_address_for_line(SourceLoc::new(0, 2)).unwrap();
    let lines = to_lines(&old, &[li2, addi, 0x1001_0000].into());
    assert_eq!(
        lines,
        vec![SavedBreakpoint { file: None, line: 1, word: 1 }, SavedBreakpoint { file: None, line: 2, word: 0 }]
    );
    // Two lines inserted at the top: the same statements are found again.
    let new = program(&format!("# header\n# more\n{SRC}"));
    let moved: Vec<SavedBreakpoint> = lines.iter().map(|b| SavedBreakpoint { line: b.line + 2, ..b.clone() }).collect();
    let addrs = to_addresses(&new, &moved);
    assert_eq!(addrs, [li2, addi].into(), "same code, same addresses");
    // A line that lost its code is dropped; a word past the expansion falls back to the first.
    let shrunk = program("main:   li $t0, 5\n        nop\n");
    let addrs = to_addresses(&shrunk, &lines);
    assert_eq!(addrs, [shrunk.text[0].addr, shrunk.text[1].addr].into());
}

#[test]
fn included_files_are_found_by_name() {
    let dir = std::env::temp_dir().join(format!("mips-gui-bp-include-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("lib.asm"), "helper: addi $v0, $zero, 7\n        jr $ra\n").unwrap();
    let opts = AsmOptions { base_dir: Some(dir.clone()), ..Default::default() };
    let p = mips_core::assemble("main: jal helper\n.include \"lib.asm\"\n", &opts).unwrap();
    let jr = p.text.iter().find(|e| e.loc.file == 1 && e.loc.line == 2).unwrap().addr;
    let lines = to_lines(&p, &[jr].into());
    assert_eq!(lines, vec![SavedBreakpoint { file: Some("lib.asm".into()), line: 2, word: 0 }]);
    assert_eq!(to_addresses(&p, &lines), [jr].into());
    let rows = rows(Some(&p), &[jr].into(), &BreakpointBook::default(), "main.asm");
    assert_eq!(rows[0].file_line, "lib.asm : 2", "an included file by its own name");
    assert_eq!(rows[0].label, "helper+4");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_store_remembers_files_most_recent_first() {
    let mut store = BreakpointStore::default();
    let b = |line| vec![SavedBreakpoint { file: None, line, word: 0 }];
    store.set(Path::new("a.asm"), b(1));
    store.set(Path::new("b.asm"), b(2));
    store.set(Path::new("a.asm"), b(3));
    assert_eq!(store.get(Path::new("a.asm")), b(3));
    assert_eq!(store.files[0].0, PathBuf::from("a.asm"));
    store.set(Path::new("a.asm"), Vec::new());
    assert!(store.get(Path::new("a.asm")).is_empty());
    assert_eq!(store.files.len(), 1);
    for i in 0..100 {
        store.set(Path::new(&format!("f{i}.asm")), b(i));
    }
    assert_eq!(store.files.len(), MAX_REMEMBERED_FILES);
    // The disabled ones are remembered apart, by the same rules.
    store.set_disabled(Path::new("a.asm"), b(7));
    assert_eq!(store.get_disabled(Path::new("a.asm")), b(7));
    assert!(store.get(Path::new("a.asm")).is_empty(), "a file with only disabled breakpoints");
    store.set_disabled(Path::new("a.asm"), Vec::new());
    assert!(store.disabled.is_empty());
}

#[test]
fn rows_describe_each_breakpoint() {
    let p = program(SRC);
    let li2 = p.text[1].addr;
    let nop = p.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
    let addi = p.first_address_for_line(SourceLoc::new(0, 2)).unwrap();
    let mut book = BreakpointBook::default();
    book.disabled_addrs.insert(addi);
    book.record_hit(nop);
    book.record_hit(nop);
    let enabled: BTreeSet<u32> = [li2, nop, 0x0040_1000].into();
    let rows = rows(Some(&p), &enabled, &book, "fact.asm");
    assert_eq!(rows.len(), 4, "enabled and disabled, in address order");
    assert_eq!(rows[0].label, "main+4");
    assert_eq!(rows[0].file_line, "fact.asm : 1", "the main file by the document's name");
    assert_eq!(rows[0].source, "li $t0, 0x12345678 (word 2 of 2)");
    assert_eq!((rows[0].enabled, rows[0].hits), (true, Some(0)));
    assert_eq!(rows[1].addr, addi);
    assert_eq!((rows[1].enabled, rows[1].file_line.as_str()), (false, "fact.asm : 2"));
    assert_eq!(rows[2].label, "loop");
    assert_eq!(rows[2].source, "nop");
    assert_eq!(rows[2].hits, Some(2));
    assert_eq!(rows[3].file_line, "", "not an instruction");
    assert_eq!(label_offset(&p, 0x1001_0000), "", "no label in that segment");
    // Without a program: no hit counts ("—").
    let rows = super::rows(None, &[0x0040_0000].into(), &book, "fact.asm");
    assert!(rows.iter().all(|r| r.hits.is_none() && r.file_line.is_empty()));
}

/// Disabling moves a breakpoint out of the machine's set into the disabled
/// set (by line and address); enabling puts it back. F9 on a disabled line
/// removes it.
#[test]
fn disable_enable_round_trip() {
    let p = Arc::new(program(SRC));
    let addi = p.first_address_for_line(SourceLoc::new(0, 2)).unwrap();
    let nop = p.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
    let mut enabled: BTreeSet<u32> = [addi, nop].into();
    let mut book = BreakpointBook::default();
    book.resolve_disabled(&p, &enabled);
    assert!(book.set_enabled(&mut enabled, &p, addi, false));
    assert_eq!(enabled, [nop].into(), "the machine no longer stops there");
    assert_eq!(book.disabled_addrs, [addi].into());
    assert_eq!(book.disabled, vec![SavedBreakpoint { file: None, line: 2, word: 0 }]);
    assert_eq!(book.lines, vec![SavedBreakpoint { file: None, line: 3, word: 0 }]);
    assert_eq!((book.total(), book.disabled_count()), (2, 1));
    assert_eq!(book.first_disabled_line(), Some(SourceLoc::new(0, 2)));
    assert!(!book.set_enabled(&mut enabled, &p, addi, false), "already off");
    assert_eq!(book.disabled_on_line(&p, SourceLoc::new(0, 2)), vec![addi]);
    // Back on.
    assert!(book.set_enabled(&mut enabled, &p, addi, true));
    assert_eq!(enabled, [addi, nop].into());
    assert!(book.disabled.is_empty() && book.disabled_addrs.is_empty());
    assert_eq!(book.total(), 2);
    // Off, then removed (a disabled breakpoint counts as present).
    book.set_enabled(&mut enabled, &p, nop, false);
    assert!(book.remove_disabled(Some(&p), nop));
    assert!(!book.remove_disabled(Some(&p), nop));
    assert_eq!((book.total(), enabled.len()), (1, 1));
    // A breakpoint that is not on an instruction has no line; disabled, it still counts.
    let data = 0x1001_0000;
    enabled.insert(data);
    assert!(book.set_enabled(&mut enabled, &p, data, false));
    assert_eq!((book.total(), book.disabled_count()), (2, 1), "listed and counted by its address");
    assert!(book.remove_disabled(Some(&p), data));
    // Clear all forgets both kinds.
    book.set_enabled(&mut enabled, &p, addi, false);
    book.clear();
    assert_eq!(book.total(), 0);
}

/// After reassembling, the disabled lines are found again in the new
/// program (once per program), never on an enabled breakpoint's address.
#[test]
fn disabled_lines_are_resolved_in_each_new_program() {
    let old = Arc::new(program(SRC));
    let mut book = BreakpointBook::default();
    book.adopt(7, vec![SavedBreakpoint { file: None, line: 3, word: 0 }]);
    assert_eq!(book.document(), Some(7));
    book.resolve_disabled(&old, &BTreeSet::new());
    let nop = old.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
    assert_eq!(book.disabled_addrs, [nop].into());
    // Two lines more at the top: the statement keeps its address, on line 5 now.
    let new = Arc::new(program(&format!("# a\n# b\n{SRC}")));
    book.disabled = vec![SavedBreakpoint { file: None, line: 5, word: 0 }];
    book.resolve_disabled(&old, &BTreeSet::new());
    assert_eq!(book.disabled, vec![SavedBreakpoint { file: None, line: 5, word: 0 }], "same program: untouched");
    book.resolve_disabled(&new, &BTreeSet::new());
    assert_eq!(book.disabled_addrs, [new.first_address_for_line(SourceLoc::new(0, 5)).unwrap()].into());
    // An enabled breakpoint on the same address wins.
    book.unresolve();
    book.resolve_disabled(&new, &book.disabled_addrs.clone());
    assert!(book.disabled.is_empty() && book.disabled_addrs.is_empty());
}

fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    let d = Settings::default();
    appearance::apply(&ctx, StyleKey { theme, body: d.font_size, mono: d.code_font_size });
    let mut out = ctx.run_ui(RawInput::default(), |_| {});
    out.textures_delta.clear();
    ctx
}

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1440.0, 900.0) };
const WORKSPACE: Rect = Rect { min: Pos2::new(0.0, 56.0), max: Pos2::new(1440.0, 836.0) };

/// One frame of the window; returns its events and the frame output.
fn frame(ctx: &Context, view: &View, events: Vec<Event>) -> (Vec<BreakpointEvent>, FullOutput) {
    // A quarter second per frame, so the window's fade-in is over by the second frame.
    let time = Some(ctx.input(|i| i.time) + 0.25);
    let input = RawInput { screen_rect: Some(SCREEN), time, events, ..Default::default() };
    let mut open = true;
    let mut got = Vec::new();
    let mut out = ctx.run_ui(input, |ui| {
        got = window::show(ui.ctx(), &mut open, view, window::anchor(ui.ctx(), WORKSPACE));
    });
    out.textures_delta.clear();
    (got, out)
}

/// The AccessKit bounds of every widget labelled `label`, top to bottom.
fn bounds(out: &FullOutput, label: &str) -> Vec<Rect> {
    let Some(update) = out.platform_output.accesskit_update.as_ref() else { return Vec::new() };
    let mut found: Vec<Rect> = update
        .nodes
        .iter()
        .filter(|(_, n)| n.label() == Some(label))
        .filter_map(|(_, n)| n.bounds())
        .map(|b| Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32)))
        .collect();
    found.sort_by(|a, b| a.top().total_cmp(&b.top()));
    found
}

fn click(at: Pos2) -> Vec<Event> {
    [true, false]
        .into_iter()
        .map(|pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        })
        .collect()
}

/// Click the widget labelled `label` (the `index`th) and return the events of that frame.
fn click_on(ctx: &Context, view: &View, label: &str, index: usize) -> Vec<BreakpointEvent> {
    let (_, out) = frame(ctx, view, vec![]);
    let at = bounds(&out, label).get(index).unwrap_or_else(|| panic!("no {label:?} #{index}")).center();
    let _ = frame(ctx, view, vec![Event::PointerMoved(at)]);
    frame(ctx, view, click(at)).0
}

fn sample_rows() -> (Program, Vec<BreakpointRow>) {
    let p = program(SRC);
    let addi = p.first_address_for_line(SourceLoc::new(0, 2)).unwrap();
    let nop = p.first_address_for_line(SourceLoc::new(0, 3)).unwrap();
    let mut book = BreakpointBook::default();
    book.disabled_addrs.insert(nop);
    book.record_hit(addi);
    let list = rows(Some(&p), &[addi].into(), &book, "fact.asm");
    (p, list)
}

/// The window draws enabled, disabled and hot rows readably in every theme,
/// and opens below the header (R25).
#[test]
fn the_window_renders_with_disabled_rows_in_three_themes() {
    let (_, list) = sample_rows();
    let hot = Some(list[0].addr);
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let ctx = themed(theme);
        let view = View { rows: &list, total: 2, pending: 0, hot };
        let (events, _) = frame(&ctx, &view, vec![]);
        assert!(events.is_empty(), "nothing clicked");
        let (_, out) = frame(&ctx, &view, vec![]);
        audit::assert_readable(&ctx, &out);
        let rect = ctx.memory(|m| m.area_rect(egui::Id::new(window::WINDOW_ID))).expect("shown");
        assert!(rect.top() >= WORKSPACE.top(), "below the header: {rect:?}");
        assert!((rect.right() - (SCREEN.right() - window::RIGHT_GAP_PX)).abs() < 4.0, "under the button: {rect:?}");
        assert!((rect.width() - window::WIDTH_PX).abs() < 4.0, "760 px wide: {rect:?}");
    }
    // Empty and pending states.
    let ctx = themed(ThemeChoice::Light);
    for pending in [0, 2] {
        let view = View { rows: &[], total: pending, pending, hot: None };
        let (_, out) = frame(&ctx, &view, vec![]);
        audit::assert_readable(&ctx, &out);
        assert!(bounds(&out, "Disable all").is_empty() && bounds(&out, "Clear all").is_empty(), "hidden when empty");
    }
    assert_eq!(
        window::pending_text(2),
        "2 breakpoints from last time will be set again when you assemble the program (F3)."
    );
    assert_eq!(window::title(2), "Breakpoints \u{b7} 2");
}

/// R89 (WN §9): the window opens as tall as its rows and resizes vertically
/// only: dragging its corner down and right makes it taller, never wider.
#[test]
fn the_window_resizes_vertically_only() {
    let (_, list) = sample_rows();
    let ctx = themed(ThemeChoice::Light);
    let view = View { rows: &list, total: 2, pending: 0, hot: None };
    for _ in 0..3 {
        let _ = frame(&ctx, &view, vec![]);
    }
    let area = |ctx: &Context| ctx.memory(|m| m.area_rect(egui::Id::new(window::WINDOW_ID))).expect("shown");
    let before = area(&ctx);
    assert!(before.height() < 260.0, "two rows, not egui's 420 px default: {before:?}");
    let corner = before.right_bottom() - egui::vec2(3.0, 3.0);
    let press = |pressed: bool, pos: Pos2| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let _ = frame(&ctx, &view, vec![Event::PointerMoved(corner)]);
    let _ = frame(&ctx, &view, vec![press(true, corner)]);
    let mut at = corner;
    for _ in 0..6 {
        at += egui::vec2(25.0, 30.0);
        let _ = frame(&ctx, &view, vec![Event::PointerMoved(at)]);
    }
    let _ = frame(&ctx, &view, vec![press(false, at)]);
    let _ = frame(&ctx, &view, vec![]);
    let after = area(&ctx);
    assert!((after.width() - before.width()).abs() < 1.0, "never wider: {before:?} → {after:?}");
    assert!(after.height() > before.height() + 120.0, "taller: {before:?} → {after:?}");
}

/// The dot toggles, the ✕ removes, the row shows its line, and the title
/// bar's buttons disable (or enable) and clear everything.
#[test]
fn the_window_reports_clicks_as_events() {
    let ctx = themed(ThemeChoice::Light);
    ctx.enable_accesskit();
    let (_, list) = sample_rows();
    let view = View { rows: &list, total: 2, pending: 0, hot: None };
    let (addi, nop) = (list[0].addr, list[1].addr);
    assert_eq!(click_on(&ctx, &view, "Turn breakpoint off", 0), vec![BreakpointEvent::SetEnabled(addi, false)]);
    assert_eq!(click_on(&ctx, &view, "Turn breakpoint on", 0), vec![BreakpointEvent::SetEnabled(nop, true)]);
    assert_eq!(click_on(&ctx, &view, "Remove breakpoint", 1), vec![BreakpointEvent::Remove(nop)]);
    assert_eq!(
        click_on(&ctx, &view, "fact.asm : 2", 0),
        vec![BreakpointEvent::Show { addr: addi, loc: list[0].loc }],
        "the file : line link"
    );
    assert_eq!(click_on(&ctx, &view, "Disable all", 0), vec![BreakpointEvent::SetAllEnabled(false)]);
    assert_eq!(click_on(&ctx, &view, "Clear all", 0), vec![BreakpointEvent::ClearAll]);
    // The rest of a row: Show.
    let (_, out) = frame(&ctx, &view, vec![]);
    let row = bounds(&out, &format!("Breakpoint {nop:08x} fact.asm : 3"))[0];
    let at = pos2(row.center().x, row.center().y);
    let _ = frame(&ctx, &view, vec![Event::PointerMoved(at)]);
    assert_eq!(frame(&ctx, &view, click(at)).0, vec![BreakpointEvent::Show { addr: nop, loc: list[1].loc }]);
    // Every breakpoint off: the button turns them back on.
    let off: Vec<BreakpointRow> = list.iter().map(|r| BreakpointRow { enabled: false, ..r.clone() }).collect();
    let view = View { rows: &off, total: 2, pending: 0, hot: None };
    assert_eq!(window::toggle_all_label(&off), ("Enable all", true));
    assert_eq!(click_on(&ctx, &view, "Enable all", 0), vec![BreakpointEvent::SetAllEnabled(true)]);
}

/// The boards (PLAN §0 rule 14): `5-windows/WinBreakpoints.png` (the window
/// over Run, stopped at a breakpoint for the 3rd time, with one disabled
/// breakpoint) and `3-states/WbRunBreakpoint.png` (the same state).
mod shots {
    use crate::app::MipsApp;
    use crate::panels::Action;
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};
    use crate::workbench::Stage;
    use eframe::egui;
    use mips_core::SourceLoc;

    /// factorial.asm: the `beqz` of fact (the board's line 34) and its recursive `jal` (disabled,
    /// in view in the code like the board's line 42).
    const BEQZ: u32 = 82;
    const JAL: u32 = 89;

    /// Full-app shots dismiss toasts before capturing (R45).
    fn dismiss_toasts(app: &mut MipsApp) {
        let ids: Vec<u64> = app.shell.notifier.toasts().iter().map(|n| n.id).collect();
        for id in ids {
            app.shell.notifier.dismiss(id);
        }
    }

    /// factorial.asm in Run, stopped at the beqz breakpoint for the 3rd time,
    /// with the jal breakpoint disabled.
    fn stopped(theme: ThemeChoice, width: f32, height: f32) -> Shot {
        let mut shot = Shot::new(width, height);
        shot.app(|app| app.settings.set_theme_choice(theme))
            .example("factorial.asm")
            .key(egui::Key::F3, egui::Modifiers::NONE);
        shot.app(|app| {
            app.settings.run_speed = 0;
            app.actions.push(Action::ToggleBreakpointAtLine(SourceLoc::new(0, BEQZ)));
            app.actions.push(Action::ToggleBreakpointAtLine(SourceLoc::new(0, JAL)));
        });
        shot.app(|app| {
            let program = app.machine.program.clone().expect("assembled");
            let jal = program.first_address_for_line(SourceLoc::new(0, JAL)).expect("jal");
            app.actions.push(Action::SetBreakpointEnabled(jal, false));
        });
        for _ in 0..3 {
            shot.app(|app| app.actions.push(Action::Run));
        }
        shot.app(|app| {
            let program = app.machine.program.clone().expect("assembled");
            let beqz = program.first_address_for_line(SourceLoc::new(0, BEQZ)).expect("beqz");
            assert_eq!((app.machine.cpu.pc, app.shell.breakpoints.hits(beqz)), (beqz, 3), "3rd hit");
            assert_eq!(app.shell.breakpoints.disabled_count(), 1);
            app.workbench.switch(Stage::Run);
        });
        shot.app(dismiss_toasts);
        shot
    }

    fn open_window(shot: &mut Shot) {
        shot.app(|app| app.actions.push(Action::ShowBreakpoints));
        shot.frames(20);
        shot.app(dismiss_toasts);
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_breakpoints_ --test-threads=1`"]
    fn shots_breakpoints_window() {
        for (theme, name) in
            [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
        {
            let mut shot = stopped(theme, 1440.0, 900.0);
            open_window(&mut shot);
            shot.save(out_dir("breakpoints").join(format!("win_breakpoints_{name}.png")));
        }
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_breakpoints_ --test-threads=1`"]
    fn shots_breakpoints_run_state() {
        let mut shot = stopped(ThemeChoice::Light, 1440.0, 900.0);
        shot.save(out_dir("breakpoints").join("wb_run_breakpoint_light.png"));
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_breakpoints_ --test-threads=1`"]
    fn shots_breakpoints_narrow_and_large_text() {
        let mut shot = stopped(ThemeChoice::Light, 1024.0, 768.0);
        open_window(&mut shot);
        shot.save(out_dir("breakpoints").join("win_breakpoints_1024.png"));
        let mut shot = stopped(ThemeChoice::Light, 1440.0, 900.0);
        shot.app(|app| app.settings.font_size = 20.0);
        open_window(&mut shot);
        shot.save(out_dir("breakpoints").join("win_breakpoints_text20.png"));
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_breakpoints_ --test-threads=1`"]
    fn shots_breakpoints_empty_and_undo() {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.example("factorial.asm").key(egui::Key::F3, egui::Modifiers::NONE);
        shot.app(|app| app.workbench.switch(Stage::Run));
        open_window(&mut shot);
        shot.save(out_dir("breakpoints").join("win_breakpoints_empty.png"));
        // Clear all: the Undo card (a shot about toasts, so it stays).
        let mut shot = stopped(ThemeChoice::Light, 1440.0, 900.0);
        open_window(&mut shot);
        shot.app(|app| app.actions.push(Action::ClearBreakpoints));
        shot.frames(20);
        shot.save(out_dir("breakpoints").join("clear_all_undo.png"));
    }
}

/// The window's own strings use only glyphs the fonts have (`·`, `—`, `…`).
#[test]
fn window_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let sans = [window::title(3), window::FOOTER_HINT.to_string(), window::pending_text(1), window::EMPTY.into()];
    for s in &sans {
        assert!(crate::wb::text::missing_glyphs(&ctx, &egui::FontFamily::Proportional, s).is_empty(), "{s}");
    }
    assert!(crate::wb::text::missing_glyphs(&ctx, &egui::FontFamily::Monospace, "\u{2014}").is_empty(), "—");
}
