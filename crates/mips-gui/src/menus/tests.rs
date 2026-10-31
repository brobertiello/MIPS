//! Tests of the app menu and the Export menu: the model (every command,
//! shortcut and export once, greyed not hidden), the drawn panel (columns,
//! width, colours, the three themes) and keyboard navigation.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::audit::assert_readable;
use crate::shortcuts::ShellKey;
use crate::status_bar::StatusKind;
use crate::theme::{self, Palette};
use crate::wb::{icons, text};
use eframe::egui::{Color32, Event, FontFamily, FullOutput, Id, Pos2, RawInput, Sense, vec2};
use std::path::PathBuf;

fn ex(category: &'static str) -> Example {
    Example { title: "t", category, description: "d", file_name: "f.asm", source: "" }
}

#[test]
fn categories_keep_first_appearance_order() {
    let list = [ex("Basics"), ex("Functions"), ex("Basics"), ex("Devices")];
    let groups = example_categories(&list);
    assert_eq!(groups, vec![("Basics", vec![0, 2]), ("Functions", vec![1]), ("Devices", vec![3])]);
    assert!(example_categories(&[]).is_empty());
    // The embedded examples are all reachable.
    let total: usize = example_categories(EXAMPLES).iter().map(|g| g.1.len()).sum();
    assert_eq!(total, EXAMPLES.len());
}

#[test]
fn theme_rows_list_every_choice_once_in_menu_order() {
    let labels: Vec<&str> = THEME_ROWS.iter().map(|r| r.1).collect();
    assert_eq!(labels, ["Light", "Dark", "Follow system", "Phosphor"]);
    for (choice, _) in crate::settings_ui::THEMES {
        assert_eq!(THEME_ROWS.iter().filter(|r| r.0 == choice).count(), 1, "{choice:?}");
    }
}

/// D58: Cut and Copy need an editor selection, Paste is always available.
#[test]
fn edit_rows_follow_the_editor() {
    let idle = UiState::default();
    let enabled: Vec<EditorCommand> = edit_rows(&idle).into_iter().filter(|r| r.1).map(|r| r.0).collect();
    assert_eq!(
        enabled,
        [
            EditorCommand::Paste,
            EditorCommand::Find,
            EditorCommand::Replace,
            EditorCommand::GotoLine,
            EditorCommand::ToggleComment
        ]
    );
    let busy = UiState { edit_can_undo: true, edit_can_redo: true, edit_has_selection: true, ..idle };
    assert!(edit_rows(&busy).iter().all(|r| r.1));
    assert_eq!(edit_rows(&busy).len(), EditorCommand::ALL.len(), "Cut, Copy and Paste are in the menu");
}

#[test]
fn run_again_once_finished() {
    let halted = UiState { loaded: true, halted: true, ..UiState::default() };
    assert_eq!(run_action(&halted), Action::RunAgain);
    assert_eq!(run_action(&UiState { halted: false, ..halted }), Action::Run);
}

#[test]
fn every_tab_is_described() {
    for tab in Tab::ALL {
        assert!(tab_description(tab).ends_with('.'));
    }
    // R39: the stack view is the Stack tab now.
    assert!(!tab_description(Tab::Memory).contains("stack"), "{}", tab_description(Tab::Memory));
}

// ---------------------------------------------------------------------------
// Fixtures

/// Everything a `MenuCtx` borrows.
struct Fx {
    state: UiState,
    settings: Settings,
    workbench: Workbench,
    breakpoints: usize,
}

impl Fx {
    /// A program in the editor, nothing assembled.
    fn new() -> Self {
        let state = UiState { has_source: true, doc_empty: false, ..UiState::default() };
        Self { state, settings: Settings::default(), workbench: Workbench::new(), breakpoints: 0 }
    }

    /// Assembled and paused after some steps, with an editor history (the WbWindow board).
    fn paused() -> Self {
        let mut fx = Self::new();
        fx.state = UiState {
            loaded: true,
            can_undo: true,
            status: StatusKind::Paused,
            edit_can_undo: true,
            stage: Stage::Run,
            breakpoints: 1,
            ..fx.state
        };
        fx.breakpoints = 1;
        fx
    }

    fn cx(&self) -> MenuCtx<'_> {
        MenuCtx {
            state: &self.state,
            settings: &self.settings,
            workbench: &self.workbench,
            breakpoints: self.breakpoints,
        }
    }

    fn model(&self) -> [MenuColumn; 5] {
        app_menu_model(&Context::default(), &self.cx())
    }
}

fn rows(model: &[MenuColumn; 5]) -> impl Iterator<Item = &MenuRow> {
    model.iter().flat_map(|c| c.rows.iter())
}

fn row<'a>(model: &'a [MenuColumn; 5], label: &str) -> &'a MenuRow {
    rows(model).find(|r| r.label == label).unwrap_or_else(|| panic!("no row {label:?}"))
}

/// The logo button's box on the boards (x 12, y 8, 40 high).
const LOGO: Rect = Rect { min: Pos2::new(12.0, 8.0), max: Pos2::new(132.0, 48.0) };

fn context(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    crate::fonts::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    ctx.run_ui(screen(1440.0, 900.0, Vec::new()), |_| {}).textures_delta.clear();
    ctx
}

fn screen(w: f32, h: f32, events: Vec<Event>) -> RawInput {
    RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))), events, ..Default::default() }
}

/// What one frame drew.
struct Frame {
    out: Vec<Command>,
    output: FullOutput,
    logo: Response,
}

/// One frame of a `w` × `h` window with the logo and its app menu.
fn frame(ctx: &Context, fx: &Fx, (w, h): (f32, f32), events: Vec<Event>) -> Frame {
    let mut out = Vec::new();
    let mut logo = None;
    let mut output = ctx.run_ui(screen(w, h, events), |ui| {
        let response = ui.interact(LOGO, Id::new("test-logo"), Sense::click());
        app_menu(ui, &response, &fx.cx(), &mut out);
        logo = Some(response);
    });
    output.textures_delta.clear();
    Frame { out, output, logo: logo.expect("drawn") }
}

fn click_at(pos: Pos2) -> Vec<Event> {
    let button = |pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    vec![Event::PointerMoved(pos), button(true), button(false)]
}

fn key(key: Key) -> Vec<Event> {
    vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]
}

/// Open the app menu with a click on the logo; returns the open frame.
fn open(ctx: &Context, fx: &Fx, size: (f32, f32)) -> Frame {
    // egui hit-tests against the last frame's widgets: draw the logo once first.
    let _ = frame(ctx, fx, size, Vec::new());
    let _ = frame(ctx, fx, size, click_at(LOGO.center()));
    let _ = frame(ctx, fx, size, Vec::new());
    let f = frame(ctx, fx, size, Vec::new());
    assert!(is_open(ctx, &f.logo), "the app menu is open");
    f
}

fn is_open(ctx: &Context, logo: &Response) -> bool {
    Popup::is_id_open(ctx, Popup::default_response_id(logo))
}

fn menu_rect(ctx: &Context, logo: &Response) -> Rect {
    ctx.memory(|m| m.area_rect(Popup::default_response_id(logo))).expect("the menu's area")
}

/// Every text run painted: its text, rect and colour.
fn texts(output: &FullOutput) -> Vec<(String, Rect, Color32)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect, Color32)>) {
        match shape {
            egui::Shape::Text(t) => {
                out.push((t.galley.text().to_owned(), t.galley.rect.translate(t.pos.to_vec2()), t.fallback_color));
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, &mut out);
    }
    out
}

fn color_of(output: &FullOutput, label: &str) -> Color32 {
    texts(output).into_iter().find(|t| t.0 == label).unwrap_or_else(|| panic!("{label:?} is painted")).2
}

// ---------------------------------------------------------------------------
// The model

/// Every SHELL shortcut appears once in the menu, except the stage keys,
/// which the header's stage tabs carry with their Ctrl+1/2/3 tooltips; the
/// editor keys (Ctrl+F, Ctrl+H, Ctrl+G, Ctrl+/) are in EDIT.
#[test]
fn every_shell_shortcut_is_in_the_menu() {
    let ctx = Context::default();
    let fx = Fx::paused();
    let model = fx.model();
    let keys: Vec<&str> = rows(&model).filter_map(|r| r.key.as_deref()).collect();
    for (shell_key, sc) in shortcuts::SHELL {
        let text = shortcuts::text(&ctx, &sc);
        let stage = matches!(shell_key, ShellKey::StageWrite | ShellKey::StageAssemble | ShellKey::StageRun);
        let expected = usize::from(!stage);
        assert_eq!(keys.iter().filter(|&&k| k == text).count(), expected, "{shell_key:?} {text}");
    }
    let edit = &model[1];
    for (sc, cmd) in shortcuts::EDITOR_KEYS {
        let r = edit.rows.iter().find(|r| r.command() == Some(&Command::Editor(cmd))).expect("in EDIT");
        assert_eq!(r.key.as_deref(), Some(shortcuts::text(&ctx, &sc).as_str()));
    }
    // The keys sit on the rows that give the same command as the shortcut.
    let on = |label: &str| row(&model, label).key.clone();
    assert_eq!(on("Assemble").as_deref(), Some("F3"));
    assert_eq!(on("Continue").as_deref(), Some("F5"));
    assert_eq!(on(BACK_LABEL).as_deref(), Some("F8"));
    assert_eq!(on(STEP_OVER_LABEL).as_deref(), Some("F10"));
    assert_eq!(on(STEP_OUT_LABEL).as_deref(), Some("F11"));
    assert_eq!(on("Toggle breakpoint").as_deref(), Some("F9"));
    assert_eq!(on("Save As…").as_deref(), Some("Ctrl+\u{21e7}+S"));
    assert_eq!(on("Exit").as_deref(), Some("Alt+F4"));
    // Removed (D9): the Settings quick toggles, Run ▸ Speed and Help ▸ Syscall reference.
    for gone in ["Speed", "Syscall reference", "Pseudo-instructions", "Auto-assemble", "All settings…"] {
        assert!(rows(&model).all(|r| r.label != gone), "{gone}");
    }
    let titles: Vec<&str> = model.iter().map(|c| c.title).collect();
    assert_eq!(titles, COLUMN_TITLES);
}

#[test]
fn app_menu_offers_every_export_once() {
    let model = Fx::paused().model();
    let exports: Vec<&MenuRow> = rows(&model).filter(|r| matches!(r.command(), Some(Command::Export(_)))).collect();
    let kinds: Vec<ExportKind> = exports
        .iter()
        .map(|r| match r.command() {
            Some(Command::Export(k)) => *k,
            _ => unreachable!(),
        })
        .collect();
    assert_eq!(kinds, ExportKind::ALL.to_vec(), "every export once, in MENU_GROUPS order");
    assert!(exports.iter().all(|r| r.sub && r.label == kinds_label(r)));
    // A rule above "Data segment dump…" and above "Listing (address, code, source)…".
    let ruled: Vec<&str> = exports.iter().filter(|r| r.rule_above).map(|r| r.label.as_str()).collect();
    assert_eq!(ruled, ["Data segment dump…", "Listing (address, code, source)…"]);
    // They follow the Export header, in FILE.
    let file = &model[0].rows;
    let header = file.iter().position(|r| r.label == "Export").expect("the Export header");
    assert_eq!(file[header].kind, RowKind::Header);
    assert!(file[header].rule_above && file[header].caret);
    assert_eq!(file[header + 1].label, "Text segment as hex words…");
    // The Export menu offers the same seven rows.
    assert_eq!(export_rows(&Fx::paused().state).len(), 7);
}

fn kinds_label(r: &MenuRow) -> &'static str {
    match r.command() {
        Some(Command::Export(k)) => k.menu_label(),
        _ => "",
    }
}

/// Availability of the exports (WN §14.1): empty editor → all greyed, "Write
/// a program first."; not assembled → state exports greyed; assembled → all.
#[test]
fn exports_follow_what_is_loaded() {
    let empty = UiState::default();
    assert!(
        export_rows(&empty).iter().all(|r| !r.enabled && r.disabled_tooltip.as_deref() == Some(EXPORT_NEEDS_SOURCE))
    );
    let source = Fx::new().state;
    for r in export_rows(&source) {
        let state = matches!(r.command(), Some(Command::Export(k)) if k.uses_machine_state());
        assert_eq!(r.enabled, !state, "{}", r.label);
        if state {
            assert_eq!(r.disabled_tooltip.as_deref(), Some(EXPORT_NEEDS_STATE));
        }
    }
    assert!(export_rows(&Fx::paused().state).iter().all(|r| r.enabled));
}

/// Items that do not apply right now are greyed, not hidden, and say why.
#[test]
fn disabled_items_are_greyed_not_hidden() {
    let blank = Fx { state: UiState::default(), ..Fx::new() };
    let mut busy = Fx::paused();
    busy.state.edit_can_redo = true;
    busy.state.edit_has_selection = true;
    busy.state.cursor_known = true;
    busy.state.running = true;
    let (a, b) = (blank.model(), busy.model());
    for (ca, cb) in a.iter().zip(&b) {
        assert_eq!(ca.rows.len(), cb.rows.len(), "{}: the same rows", ca.title);
        for (ra, rb) in ca.rows.iter().zip(&cb.rows) {
            if ra.label != "Run" {
                assert_eq!(ra.label, rb.label);
            }
        }
    }
    let greyed: Vec<&MenuRow> = rows(&a).filter(|r| !r.enabled).collect();
    for label in ["Undo", "Redo", "Cut", "Copy", "Run", "Pause", "Step", BACK_LABEL, "Reset", "Run to cursor"] {
        assert!(greyed.iter().any(|r| r.label == label), "{label} is greyed with nothing loaded");
    }
    for r in rows(&a).chain(rows(&b)).filter(|r| !r.enabled) {
        assert!(r.disabled_tooltip.as_deref().is_some_and(|t| !t.is_empty()), "{} says why", r.label);
    }
    assert_eq!(row(&a, CLEAR_BREAKPOINTS_LABEL).disabled_tooltip.as_deref(), Some("No breakpoints are set."));
    assert!(row(&b, CLEAR_BREAKPOINTS_LABEL).enabled);
    // Drawn: greyed rows are painted in `disabled`, the others in `ink`.
    let ctx = context(ThemeChoice::Light);
    let f = open(&ctx, &blank, (1440.0, 900.0));
    let p = theme::LIGHT;
    assert_eq!(color_of(&f.output, "Pause"), p.disabled);
    assert_eq!(color_of(&f.output, "Assemble"), p.ink);
}

#[test]
fn pause_is_greyed_when_paused() {
    let paused = Fx::paused();
    let model = paused.model();
    let pause = row(&model, "Pause");
    assert!(!pause.enabled);
    assert_eq!(pause.disabled_tooltip.as_deref(), Some("The program is not running."));
    assert!(row(&model, "Continue").enabled, "Continue (F5) is the run row while paused");
    let mut running = Fx::paused();
    (running.state.running, running.state.status) = (true, StatusKind::Running);
    let model = running.model();
    assert!(row(&model, "Pause").enabled);
    assert!(!row(&model, "Step").enabled);
    let ctx = context(ThemeChoice::Light);
    let f = open(&ctx, &paused, (1440.0, 900.0));
    assert_eq!(color_of(&f.output, "Pause"), theme::LIGHT.disabled);
}

#[test]
fn recent_files_are_inline_up_to_five() {
    let mut fx = Fx::new();
    let model = fx.model();
    let none = row(&model, "No recent files");
    assert!(none.sub && !none.enabled && none.disabled_tooltip.is_some());
    assert!(rows(&model).all(|r| r.label != "Clear recent files" && r.label != "More…"));
    fx.settings.recent_files = (0..7).map(|i| PathBuf::from(format!("/nowhere/f{i}.asm"))).collect();
    let model = fx.model();
    let file = &model[0].rows;
    let at = file.iter().position(|r| r.label == "Open Recent").unwrap();
    let names: Vec<&str> = file[at + 1..at + 8].iter().map(|r| r.label.as_str()).collect();
    assert_eq!(names, ["f0.asm", "f1.asm", "f2.asm", "f3.asm", "f4.asm", "More…", "Clear recent files"]);
    // A missing file is greyed with its path.
    assert!(!file[at + 1].enabled);
    assert!(file[at + 1].disabled_tooltip.as_deref().unwrap().ends_with("(not found)"));
    let more = submenu_rows(Submenu::MoreRecent, &fx.cx());
    assert_eq!(more.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(), ["f5.asm", "f6.asm"]);
}

#[test]
fn view_and_run_checks_follow_the_settings() {
    let mut fx = Fx::new();
    fx.settings.machine.delay_slots = true;
    fx.settings.set_theme_choice(ThemeChoice::Phosphor);
    fx.workbench.toggle_group(crate::workbench::DockGroup::RunTop);
    let model = fx.model();
    assert_eq!(row(&model, "Branch delay slots").check, Some(true));
    assert_eq!(row(&model, "Console").check, Some(true));
    assert_eq!(row(&model, "Machine dock").check, Some(false), "a hidden dock shows ☐");
    let themes: Vec<Option<bool>> = THEME_ROWS.iter().map(|(_, l)| row(&model, l).check).collect();
    assert_eq!(themes, [None, None, None, Some(true)]);
    assert_eq!(
        row(&model, "Program arguments…").command(),
        Some(&Command::OpenWindow(ShellWindow::Settings(Some(SettingsPage::ProgramArguments))))
    );
    assert_eq!(row(&model, "About MIPS/LAB").command(), Some(&Command::OpenWindow(ShellWindow::About)));
    // Text size rows follow the limits.
    fx.settings.font_size = MAX_FONT_SIZE;
    fx.settings.code_font_size = MAX_FONT_SIZE;
    let model = fx.model();
    assert!(!row(&model, "Larger text").enabled && row(&model, "Smaller text").enabled);
    assert!(row(&model, "Reset text size").enabled);
    assert!(!row(&Fx::new().model(), "Reset text size").enabled, "already at the default");
    // Go to panel lists every tab once, under its stage.
    let panels = submenu_rows(Submenu::GoToPanel, &fx.cx());
    for tab in Tab::ALL {
        assert_eq!(panels.iter().filter(|r| r.command() == Some(&Command::Act(Action::Focus(tab)))).count(), 1);
    }
    let titles: Vec<&str> = panels.iter().filter(|r| r.kind == RowKind::Title).map(|r| r.label.as_str()).collect();
    assert_eq!(titles, ["WRITE", "ASSEMBLE", "RUN"]);
}

// ---------------------------------------------------------------------------
// The drawn menu

#[test]
fn columns_share_the_width_without_cutting_rows_while_they_fit() {
    let sum = |w: [f32; 5]| w.iter().sum::<f32>();
    // Room for every row: 1.5 : 1 : 1 : 1 : 1.
    let w = column_widths(1100.0, [200.0; 5]);
    assert_eq!(w, [300.0, 200.0, 200.0, 200.0, 200.0]);
    // A column that needs more than its share keeps its width; the others share the rest.
    let w = column_widths(1100.0, [200.0, 260.0, 150.0, 150.0, 150.0]);
    assert_eq!(w[1], 260.0);
    assert!((sum(w) - 1100.0).abs() < 0.01);
    assert!((w[0] / w[2] - 1.5).abs() < 0.001 && w[2] == w[3] && w[3] == w[4]);
    // Not enough room: the natural widths, scaled alike.
    let w = column_widths(500.0, [300.0, 200.0, 200.0, 150.0, 150.0]);
    assert_eq!(w, [150.0, 100.0, 100.0, 75.0, 75.0]);
}

#[test]
fn the_menu_opens_below_the_logo_in_five_columns() {
    let ctx = context(ThemeChoice::Light);
    let fx = Fx::paused();
    let f = open(&ctx, &fx, (1440.0, 900.0));
    let menu = menu_rect(&ctx, &f.logo);
    assert_eq!(menu.left(), LOGO.left(), "{menu:?}");
    assert_eq!(menu.top(), LOGO.bottom() + MENU_GAP, "4 px below the logo");
    let width = text_w(&egui::Ui::new(ctx.clone(), Id::new("m"), UiBuilder::new()), MENU_W, false);
    assert!((menu.width() - width).abs() < 6.0, "the board's 1180 px, text-scaled: {menu:?} vs {width}");
    // The column titles, left to right, and FILE is 1.5 × as wide as the others.
    let painted = texts(&f.output);
    let xs: Vec<f32> = COLUMN_TITLES
        .iter()
        .map(|t| painted.iter().find(|p| p.0 == *t).unwrap_or_else(|| panic!("{t}")).1.left())
        .collect();
    assert!(xs.windows(2).all(|w| w[0] < w[1]), "{xs:?}");
    let new = row_rect("New").unwrap();
    let undo = row_rect("Undo").unwrap();
    assert!((new.width() / undo.width() - 1.5).abs() < 0.02, "{new:?} {undo:?}");
    assert_eq!(new.height(), 28.0);
    assert_eq!(row_rect("Text segment as hex words…").unwrap().height(), 24.0);
    // Clicking a row gives its command and closes the menu.
    let f = frame(&ctx, &fx, (1440.0, 900.0), click_at(row_rect("Assemble").unwrap().center()));
    assert_eq!(f.out, vec![Command::Act(Action::Assemble)]);
    let f = frame(&ctx, &fx, (1440.0, 900.0), Vec::new());
    assert!(!is_open(&ctx, &f.logo), "closed after the click");
    // A greyed row does nothing and keeps the menu open.
    let f = open(&ctx, &fx, (1440.0, 900.0));
    let f2 = frame(&ctx, &fx, (1440.0, 900.0), click_at(row_rect("Pause").unwrap().center()));
    assert!(f2.out.is_empty());
    let _ = frame(&ctx, &fx, (1440.0, 900.0), Vec::new());
    assert!(is_open(&ctx, &f.logo));
    // Esc closes it.
    let _ = frame(&ctx, &fx, (1440.0, 900.0), key(Key::Escape));
    let f = frame(&ctx, &fx, (1440.0, 900.0), Vec::new());
    assert!(!is_open(&ctx, &f.logo));
    // So does a stage switch (Ctrl+1/2/3 work while it is open), and it opens again in the new stage.
    let _ = open(&ctx, &fx, (1440.0, 900.0));
    let mut write = Fx::paused();
    write.state.stage = Stage::Write;
    let _ = frame(&ctx, &write, (1440.0, 900.0), Vec::new());
    let f = frame(&ctx, &write, (1440.0, 900.0), Vec::new());
    assert!(!is_open(&ctx, &f.logo), "closed by the stage switch");
    let _ = open(&ctx, &write, (1440.0, 900.0));
}

#[test]
fn menu_fits_at_960_wide() {
    let ctx = context(ThemeChoice::Light);
    let mut fx = Fx::paused();
    // Many recent files make FILE the tallest column.
    fx.settings.recent_files = (0..9).map(|i| PathBuf::from(format!("/nowhere/file{i}.asm"))).collect();
    for (w, h) in [(960.0, 600.0), (1024.0, 768.0), (1280.0, 800.0)] {
        let f = open(&ctx, &fx, (w, h));
        let menu = menu_rect(&ctx, &f.logo);
        assert!(menu.left() >= 0.0 && menu.right() <= w - 12.0 + 0.5, "{w}: {menu:?}");
        assert!(menu.bottom() <= h, "{w}×{h}: {menu:?}");
        assert!(menu.top() >= LOGO.bottom(), "below the logo");
        if w == 960.0 {
            assert!((menu.width() - (w - MENU_EDGE)).abs() < 0.5, "{menu:?}");
        }
        // Every row stays inside its column (wrapped into fewer columns, not spilled).
        for (label, _, _) in texts(&f.output) {
            if let Some(r) = row_rect(&label) {
                assert!(r.right() <= menu.right() + 0.5, "{label}: {r:?}");
            }
        }
        let _ = frame(&ctx, &fx, (w, h), key(Key::Escape));
        let _ = frame(&ctx, &fx, (w, h), Vec::new());
    }
}

/// The galleys painted inside `region` that were cut with "…".
fn elided_in(output: &FullOutput, region: Rect) -> Vec<String> {
    fn walk(shape: &egui::Shape, region: Rect, out: &mut Vec<String>) {
        match shape {
            egui::Shape::Text(t) if t.galley.elided && region.contains(t.pos) => {
                out.push(t.galley.text().to_owned());
            }
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, region, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &output.shapes {
        walk(&clipped.shape, region, &mut out);
    }
    out
}

/// R59: in a narrow window the app menu wraps into fewer columns (HELP under
/// EDIT, then also VIEW under EDIT and HELP under FILE) instead of cutting
/// labels with "…"; at 1440 it keeps its five columns.
#[test]
fn the_menu_wraps_into_fewer_columns_instead_of_cutting_labels() {
    // The arrangement: the first whose stacks fit side by side.
    let natural = [300.0, 200.0, 200.0, 180.0, 160.0];
    assert_eq!(arrangement(1100.0, natural), [vec![0], vec![1], vec![2], vec![3], vec![4]]);
    assert_eq!(arrangement(900.0, natural), [vec![0], vec![1, 4], vec![2], vec![3]]);
    assert_eq!(arrangement(700.0, natural), [vec![0, 4], vec![1, 3], vec![2]]);
    assert_eq!(arrangement(300.0, natural), [vec![0, 4], vec![1, 3], vec![2]], "the narrowest, cut");
    assert_eq!(stack_widths(700.0, &[300.0, 200.0, 200.0], &[1.5, 1.0, 1.0]), [300.0, 200.0, 200.0]);
    for body in [14.0, 18.0] {
        let ctx = context(ThemeChoice::Light);
        appearance::apply(&ctx, StyleKey { theme: ThemeChoice::Light, body, mono: body });
        let mut fx = Fx::paused();
        fx.settings.recent_files =
            (0..3).map(|i| PathBuf::from(format!("/nowhere/a_long_file_name_{i}.asm"))).collect();
        for (w, h) in [(1440.0, 900.0), (1280.0, 800.0), (1024.0, 768.0), (960.0, 600.0)] {
            let f = open(&ctx, &fx, (w, h));
            let menu = menu_rect(&ctx, &f.logo);
            let cut = elided_in(&f.output, menu);
            assert!(cut.is_empty(), "{w} px, {body} pt: labels cut with …: {cut:?}");
            // Every column title is drawn once (at 18 pt the 600 px menu scrolls).
            let painted = texts(&f.output);
            for title in COLUMN_TITLES.iter().filter(|_| body == 14.0) {
                assert_eq!(painted.iter().filter(|p| p.0 == *title).count(), 1, "{w} px, {body} pt: {title}");
            }
            if w == 1440.0 && body == 14.0 {
                let ys: Vec<f32> =
                    COLUMN_TITLES.iter().map(|t| painted.iter().find(|p| p.0 == *t).unwrap().1.top()).collect();
                assert!(ys.iter().all(|y| (y - ys[0]).abs() < 0.5), "five columns side by side: {ys:?}");
            }
            let _ = frame(&ctx, &fx, (w, h), key(Key::Escape));
            let _ = frame(&ctx, &fx, (w, h), Vec::new());
        }
    }
}

/// Up/Down within a column, Left/Right between columns, Right into a
/// submenu, Enter activates, Esc closes (SS §7.4).
#[test]
fn keyboard_navigation() {
    let ctx = context(ThemeChoice::Light);
    let fx = Fx::new();
    let size = (1440.0, 900.0);
    let focused_label = |ctx: &Context| {
        let id = ctx.memory(|m| m.focused())?;
        ROW_RECTS.with(|m| {
            m.borrow()
                .iter()
                .find(|(_, r)| ctx.read_response(id).is_some_and(|resp| resp.rect == **r))
                .map(|e| e.0.clone())
        })
    };
    let f = open(&ctx, &fx, size);
    let _ = frame(&ctx, &fx, size, key(Key::ArrowDown));
    assert_eq!(focused_label(&ctx).as_deref(), Some("New"));
    let f2 = frame(&ctx, &fx, size, key(Key::ArrowDown));
    assert_eq!(focused_label(&ctx).as_deref(), Some("Open…"));
    // The hot row is painted on `field`.
    let open_row = row_rect("Open…").unwrap();
    let hot = f2.output.shapes.iter().any(|c| match &c.shape {
        egui::Shape::Rect(r) => r.fill == theme::LIGHT.field && r.rect == open_row,
        _ => false,
    });
    assert!(hot, "the focused row is hot");
    // Right: EDIT, the second row the keyboard reaches (Undo, Redo, Cut and Copy are greyed: Paste, Find).
    let _ = frame(&ctx, &fx, size, key(Key::ArrowRight));
    assert_eq!(focused_label(&ctx).as_deref(), Some("Find"));
    let _ = frame(&ctx, &fx, size, key(Key::ArrowUp));
    assert_eq!(focused_label(&ctx).as_deref(), Some("Paste"));
    let _ = frame(&ctx, &fx, size, key(Key::ArrowLeft));
    assert_eq!(focused_label(&ctx).as_deref(), Some("New"));
    // Enter activates the hot row and closes the menu.
    let _ = frame(&ctx, &fx, size, key(Key::ArrowRight));
    let enter = frame(&ctx, &fx, size, key(Key::Enter));
    assert_eq!(enter.out, vec![Command::Editor(EditorCommand::Paste)]);
    let _ = frame(&ctx, &fx, size, Vec::new());
    assert!(!is_open(&ctx, &f.logo));

    // Right on Examples opens it and goes in; Right again opens a category; Enter opens an example.
    let _ = open(&ctx, &fx, size);
    for _ in 0..3 {
        let _ = frame(&ctx, &fx, size, key(Key::ArrowDown));
    }
    assert_eq!(focused_label(&ctx).as_deref(), Some("Examples"));
    let _ = frame(&ctx, &fx, size, key(Key::ArrowRight));
    let _ = frame(&ctx, &fx, size, Vec::new());
    let _ = frame(&ctx, &fx, size, Vec::new());
    let categories = example_categories(EXAMPLES);
    assert_eq!(focused_label(&ctx).as_deref(), Some(categories[0].0));
    // Examples stays hot while its submenu is open.
    let f = frame(&ctx, &fx, size, Vec::new());
    let examples = row_rect("Examples").unwrap();
    let hot = f.output.shapes.iter().any(|c| match &c.shape {
        egui::Shape::Rect(r) => r.fill == theme::LIGHT.field && r.rect == examples,
        _ => false,
    });
    assert!(hot, "the open submenu's row is hot");
    let _ = frame(&ctx, &fx, size, key(Key::ArrowRight));
    let _ = frame(&ctx, &fx, size, Vec::new());
    let _ = frame(&ctx, &fx, size, Vec::new());
    let first = categories[0].1[0];
    assert_eq!(focused_label(&ctx).as_deref(), Some(EXAMPLES[first].title));
    // Left goes back to the category.
    let _ = frame(&ctx, &fx, size, key(Key::ArrowLeft));
    assert_eq!(focused_label(&ctx).as_deref(), Some(categories[0].0));
    let _ = frame(&ctx, &fx, size, key(Key::ArrowRight));
    let _ = frame(&ctx, &fx, size, Vec::new());
    let enter = frame(&ctx, &fx, size, key(Key::Enter));
    assert_eq!(enter.out, vec![Command::Act(Action::OpenExample(first))]);
    // Activating a submenu row closes the whole menu, not only its submenu.
    let _ = frame(&ctx, &fx, size, Vec::new());
    let f = frame(&ctx, &fx, size, Vec::new());
    assert!(!is_open(&ctx, &f.logo), "closed after an example was opened");
}

/// R59 with the keyboard (SS §7.4): when HELP is stacked under EDIT (960 px),
/// the arrows follow what is drawn: Up/Down runs through EDIT and on into
/// HELP below it, and Right from that column goes to RUN beside it, not to
/// HELP.
#[test]
fn keyboard_navigation_follows_the_stacked_columns() {
    let ctx = context(ThemeChoice::Light);
    let fx = Fx::new();
    let size = (960.0, 600.0);
    let focused_label = |ctx: &Context| {
        let id = ctx.memory(|m| m.focused())?;
        ROW_RECTS.with(|m| {
            m.borrow()
                .iter()
                .find(|(_, r)| ctx.read_response(id).is_some_and(|resp| resp.rect == **r))
                .map(|e| e.0.clone())
        })
    };
    let f = open(&ctx, &fx, size);
    // HELP is drawn under EDIT at this width.
    let painted = texts(&f.output);
    let at = |t: &str| painted.iter().find(|p| p.0 == t).map(|p| p.1).unwrap_or_else(|| panic!("{t} painted"));
    let (edit, help) = (at("EDIT"), at("HELP"));
    assert!((edit.left() - help.left()).abs() < 0.5 && help.top() > edit.bottom(), "{edit:?} {help:?}");
    let _ = frame(&ctx, &fx, size, key(Key::ArrowDown));
    assert_eq!(focused_label(&ctx).as_deref(), Some("New"));
    // Right: EDIT's first reachable row (Undo, Redo, Cut and Copy are greyed).
    let _ = frame(&ctx, &fx, size, key(Key::ArrowRight));
    assert_eq!(focused_label(&ctx).as_deref(), Some("Paste"));
    // Up wraps to the bottom of the drawn column: HELP's last row.
    let _ = frame(&ctx, &fx, size, key(Key::ArrowUp));
    assert_eq!(focused_label(&ctx).as_deref(), Some("About MIPS/LAB"));
    // Down wraps back to the top of EDIT.
    let _ = frame(&ctx, &fx, size, key(Key::ArrowDown));
    assert_eq!(focused_label(&ctx).as_deref(), Some("Paste"));
    // Right goes to RUN, beside it.
    let _ = frame(&ctx, &fx, size, key(Key::ArrowRight));
    let run = focused_label(&ctx).expect("a RUN row is hot");
    let run_rect = row_rect(&run).expect("drawn");
    let run_title = at("RUN");
    assert!((run_rect.left() - run_title.left()).abs() < 40.0, "{run}: {run_rect:?} under {run_title:?}");
}

/// PLAN §0 rule 12: the menu (with a hot row and a greyed one) is readable in
/// Light, Dark and Phosphor.
#[test]
fn app_menu_is_readable_in_three_themes() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let ctx = context(theme);
        let fx = Fx::paused();
        let _ = open(&ctx, &fx, (1440.0, 900.0));
        let _ = frame(&ctx, &fx, (1440.0, 900.0), key(Key::ArrowDown));
        let f = frame(&ctx, &fx, (1440.0, 900.0), Vec::new());
        let p: Palette = theme::palette_ctx(&ctx);
        assert_eq!(color_of(&f.output, "FILE"), p.label, "{theme:?}: column titles in `label`");
        assert_eq!(color_of(&f.output, "Pause"), p.disabled, "{theme:?}");
        assert_readable(&ctx, &f.output);
    }
}

/// The Export menu: the seven export rows under its anchor, with the same rules.
#[test]
fn export_menu_lists_the_exports() {
    let ctx = context(ThemeChoice::Light);
    let anchor = Rect::from_min_size(Pos2::new(300.0, 10.0), vec2(120.0, 36.0));
    let draw = |fx: &Fx, events: Vec<Event>| {
        let mut out = Vec::new();
        let mut resp = None;
        let mut output = ctx.run_ui(screen(1440.0, 900.0, events), |ui| {
            let r = ui.interact(anchor, Id::new("test-export"), Sense::click());
            export_menu(ui, &r, &fx.cx(), &mut out);
            resp = Some(r);
        });
        output.textures_delta.clear();
        (out, output, resp.unwrap())
    };
    let fx = Fx::new();
    let _ = draw(&fx, Vec::new());
    let _ = draw(&fx, click_at(anchor.center()));
    let _ = draw(&fx, Vec::new());
    let (_, output, r) = draw(&fx, Vec::new());
    let menu = menu_rect(&ctx, &r);
    assert!(menu.top() >= anchor.bottom() && menu.left() == anchor.left(), "{menu:?}");
    let painted: Vec<String> = texts(&output).into_iter().map(|t| t.0).collect();
    for kind in ExportKind::ALL {
        assert_eq!(painted.iter().filter(|t| *t == kind.menu_label()).count(), 1, "{kind:?}");
    }
    let p = theme::LIGHT;
    assert_eq!(color_of(&output, "Registers…"), p.disabled, "not assembled: the state exports are greyed");
    assert_eq!(color_of(&output, "Listing (address, code, source)…"), p.ink);
    assert_readable(&ctx, &output);
    let (out, _, _) = draw(&fx, click_at(row_rect("Text segment as raw bytes…").unwrap().center()));
    assert_eq!(out, vec![Command::Export(ExportKind::TextRaw)]);
}

/// PLAN §0 rule 5: every label, title and key renders with the app's fonts;
/// glyphs the fonts lack are ones `wb::icons` paints. Tooltips are plain egui
/// text, so they use none of those.
#[test]
fn menu_strings_have_their_glyphs() {
    let ctx = context(ThemeChoice::Light);
    let mut fx = Fx::paused();
    fx.settings.recent_files = (0..7).map(|i| PathBuf::from(format!("/nowhere/f{i}.asm"))).collect();
    let cx = fx.cx();
    let mut all: Vec<MenuRow> = app_menu_model(&ctx, &cx).into_iter().flat_map(|c| c.rows).collect();
    for kind in [Submenu::Examples, Submenu::MoreRecent, Submenu::GoToPanel] {
        all.extend(submenu_rows(kind, &cx));
    }
    for i in 0..example_categories(EXAMPLES).len() {
        all.extend(submenu_rows(Submenu::Category(i), &cx));
    }
    let sans = FontFamily::Proportional;
    let mono = FontFamily::Monospace;
    let painted_only = |missing: Vec<char>| missing.iter().all(|&c| icons::glyph_icon(c).is_some());
    for t in COLUMN_TITLES {
        assert!(text::missing_glyphs(&ctx, &sans, t).is_empty(), "{t}");
    }
    for r in &all {
        assert!(painted_only(text::missing_glyphs(&ctx, &sans, &r.label)), "{}", r.label);
        if let Some(k) = &r.key {
            assert!(text::missing_glyphs(&ctx, &mono, k).is_empty(), "{k}");
        }
        for tip in [&r.tooltip, &r.disabled_tooltip].into_iter().flatten() {
            assert!(text::missing_glyphs(&ctx, &sans, tip).is_empty(), "{tip}");
        }
    }
}
