//! Tests of the Settings window: the model (restore, history cost, args
//! field, argv table, pseudo count), every page drawn in three themes and
//! audited, every setting on exactly one page, opening at an option, the
//! nav keys, Restore defaults' Undo card, the theme cards, the key-queue row,
//! the reassembly notice, the 960 × 600 clamp and the glyphs.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::breakpoint_list::BreakpointBook;
use crate::commands::UiState;
use crate::document::Document;
use crate::panels::testing::{self, audit};
use crate::panels::{Action, MessageLog};
use crate::run_state::RunView;
use crate::settings::ThemePref;
use crate::workbench::Stage;
use eframe::egui::{Context, Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput};
use mips_core::{AsmOptions, Machine, MachineConfig};
use std::path::PathBuf;

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1440.0, 900.0) };
const WORKSPACE: Rect = Rect { min: Pos2::new(0.0, 56.0), max: Pos2::new(1440.0, 836.0) };

const THREE: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

/// A context in `theme` at the default text sizes, after one pass.
fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    let d = Settings::default();
    appearance::apply(&ctx, StyleKey { theme, body: d.font_size, mono: d.code_font_size });
    ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
    ctx
}

/// Everything a frame of the window reads.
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
    loaded_args: Option<Vec<String>>,
    reason: Option<String>,
    screen: Rect,
    workspace: Rect,
    time: f64,
}

use crate::notify::Notifier;

impl World {
    fn new() -> Self {
        Self {
            machine: Machine::new(MachineConfig::default()),
            doc: Document::default(),
            settings: Settings::default(),
            log: MessageLog::default(),
            ui: UiState::default(),
            run_view: RunView::default(),
            breakpoints: BreakpointBook::default(),
            notifier: Notifier::default(),
            actions: Vec::new(),
            loaded_args: None,
            reason: None,
            screen: SCREEN,
            workspace: WORKSPACE,
            time: 1.0,
        }
    }

    /// Assemble and load `source`, as the shell does (the loaded program's
    /// arguments are the current ones).
    fn load(&mut self, source: &str) {
        let program = mips_core::assemble(source, &AsmOptions::default()).expect("assembles");
        self.machine.load(Arc::new(program));
        self.loaded_args = Some(self.settings.machine.program_args.clone());
    }

    /// One frame of the window with `events`.
    fn frame(&mut self, ctx: &Context, ui_state: &mut SettingsUi, events: Vec<Event>) -> FullOutput {
        self.time += 0.1;
        let loaded =
            LoadedState { program_args: self.loaded_args.as_deref(), last_reassemble_reason: self.reason.clone() };
        let mut wcx = WindowCtx {
            machine: &mut self.machine,
            doc: &mut self.doc,
            settings: &mut self.settings,
            log: &mut self.log,
            ui: &self.ui,
            run_view: &self.run_view,
            breakpoints: &self.breakpoints,
            notifier: &mut self.notifier,
            stage: Stage::Run,
            workspace: self.workspace,
            now: self.time,
            loaded: &loaded,
            actions: &mut self.actions,
            file_label: "fact.asm",
            example: None,
        };
        let input = RawInput { screen_rect: Some(self.screen), time: Some(self.time), events, ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| ui_state.show(ui.ctx(), &mut wcx));
        out.textures_delta.clear();
        out
    }

    /// Two frames (the modal measures itself in the first).
    fn settle(&mut self, ctx: &Context, ui_state: &mut SettingsUi) -> FullOutput {
        self.frame(ctx, ui_state, vec![]);
        self.frame(ctx, ui_state, vec![])
    }

    /// Click at `at` (move, press, release).
    fn click(&mut self, ctx: &Context, ui_state: &mut SettingsUi, at: Pos2) {
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(ctx, ui_state, vec![Event::PointerMoved(at)]);
        self.frame(ctx, ui_state, vec![press(true)]);
        self.frame(ctx, ui_state, vec![press(false)]);
        self.frame(ctx, ui_state, vec![]);
    }
}

/// The rect of `field`'s row in the last frame.
fn row_rect(state: &SettingsUi, field: SettingsField) -> Rect {
    state.rows.rects.iter().find(|(f, _)| *f == field).map(|(_, r)| *r).unwrap_or_else(|| panic!("no row {field:?}"))
}

/// A point on a row's label area (left of the control column).
fn label_point(state: &SettingsUi, field: SettingsField) -> Pos2 {
    let r = row_rect(state, field);
    pos2(r.left() + 60.0, r.center().y)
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

const FACT: &str = "main: li $a0, 3\n      la $t1, main\n      move $t2, $a0\n      move $t3, $a0\n      \
                    beq $t0, $zero, done\n      addi $t0, $t0, 1\ndone: li $v0, 10\n      syscall\n";

#[test]
fn restore_keeps_recent_files() {
    let mut s = Settings::default();
    s.add_recent(PathBuf::from("a.asm"));
    s.font_size = 20.0;
    s.machine.delay_slots = true;
    s.show_welcome = false;
    restore_defaults(&mut s);
    assert_eq!(s.recent_files, vec![PathBuf::from("a.asm")]);
    assert_eq!(s.font_size, Settings::default().font_size);
    assert!(!s.machine.delay_slots);
    assert!(!s.show_welcome);
}

#[test]
fn history_limit_shows_its_memory_cost() {
    // R17: a step record is about 750 B, so the default 50,000 steps take about 38 MB.
    assert_eq!(history_memory_text(50_000), "about 38 MB");
    assert_eq!(history_memory_text(MAX_HISTORY_LIMIT), "about 750 MB");
    assert_eq!(history_memory_text(5_000), "about 3.8 MB");
    assert_eq!(history_memory_text(100), "about 75 KB");
    assert_eq!(history_memory_text(0), "no memory");
    let hint = history_hint(50_000);
    assert!(hint.contains("about 0.75 KB"), "{hint}");
    assert!(hint.contains("50,000 steps use about 38 MB") && hint.contains("1,000,000"), "{hint}");
    assert_eq!(history_help(50_000), "0 turns Back off. About 0.75 KB per step — ≈ 38 MB at this size.");
    assert_eq!(history_help(0), "0 turns Back off. About 0.75 KB per step.");
    const { assert!(MAX_HISTORY_LIMIT <= 1_000_000, "a larger history could exhaust a student's RAM") };
}

#[test]
fn the_args_field_keeps_the_users_quoting_until_changed_elsewhere() {
    let mut state = SettingsUi::default();
    let args: Vec<String> = vec!["a b".into(), "c".into()];
    state.sync_args(&args);
    assert_eq!(state.args_text, "\"a b\" c");
    // Typed with other quoting: kept while it means the same arguments.
    state.args_text = "'a b' c".into();
    state.args_shown = crate::args::split_args(&state.args_text).unwrap();
    state.sync_args(&args);
    assert_eq!(state.args_text, "'a b' c");
    // Restore defaults cleared them: the field follows.
    state.sync_args(&[]);
    assert_eq!(state.args_text, "");
}

/// The argv table places the strings as `Machine::program_args_layout` does
/// (replaces args.rs `previews_what_the_program_gets`, the old one-liner).
#[test]
fn argv_rows_place_the_strings_like_the_machine() {
    let args: Vec<String> = vec!["input.txt".into(), "-v".into()];
    let rows = preview::argv_rows(&args);
    let layout = Machine::program_args_layout(&args).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!((rows[0].name.as_str(), rows[0].place.as_str(), rows[0].value.as_str()), ("argc", "$a0", "2"));
    assert_eq!(rows[1].name, "argv[0]");
    assert_eq!(rows[1].place, format!("{:08x}", layout.strings));
    assert_eq!(rows[1].value, "\"input.txt\"");
    assert_eq!(rows[2].place, format!("{:08x}", layout.strings + 10));
    assert_eq!(rows[2].value, "\"-v\"");
    // The board's addresses (7fffefef, 7fffeff9) for the same arguments.
    assert_eq!((rows[1].place.as_str(), rows[2].place.as_str()), ("7fffefef", "7fffeff9"));
    let none = preview::argv_rows(&[]);
    assert_eq!(none.len(), 1);
    assert_eq!(none[0].value, "0");
}

#[test]
fn pseudo_use_counts_lines_that_would_break() {
    let program = mips_core::assemble(FACT, &AsmOptions::default()).unwrap();
    let used = preview::pseudo_use(&program);
    // li ×2, move ×2, la ×1; beq with registers and addi are real.
    assert_eq!(used.lines, 5);
    assert_eq!(used.by_mnemonic, vec![("li".to_string(), 2), ("move".to_string(), 2), ("la".to_string(), 1)]);
    let text = preview::pseudo_preview_text(&used, "fact.asm");
    assert_eq!(
        text,
        "5 lines of fact.asm would become errors: li ×2, move ×2, la ×1. Changing the setting re-assembles the \
         program (and resets a run)."
    );
    let real = mips_core::assemble("main: addi $t0, $t0, 1\n", &AsmOptions::default()).unwrap();
    let none = preview::pseudo_use(&real);
    assert_eq!(preview::pseudo_preview_text(&none, "a.asm"), "No line of a.asm uses a pseudo-instruction.");
    // An extended form (a branch against a constant) counts too.
    let extended = mips_core::assemble("main: beq $t0, 5, main\n", &AsmOptions::default()).unwrap();
    assert_eq!(preview::pseudo_use(&extended).lines, 1);
}

/// Every page draws in three themes, readable, with exactly its rows
/// (replaces `the_window_renders_the_program_arguments`).
#[test]
fn every_page_renders_readably_in_three_themes() {
    for theme in THREE {
        let ctx = themed(theme);
        let mut world = World::new();
        world.settings.machine.program_args = vec!["x".into(), "two words".into()];
        world.load(FACT);
        world.loaded_args = Some(Vec::new());
        world.settings.machine.random_seed = Some(42);
        let mut state = SettingsUi::default();
        for (page, _) in PAGES {
            state.open(Some(page), None);
            let out = world.settle(&ctx, &mut state);
            audit::assert_readable(&ctx, &out);
            let drawn: Vec<SettingsField> = state.rows.rects.iter().map(|(f, _)| *f).collect();
            assert_eq!(drawn, page_fields(page), "{theme:?} {page:?}");
            let all = texts(&out);
            assert!(all.contains("Settings") && all.contains(SUBTITLE), "{theme:?}: the title bar");
            assert!(all.contains("Restore defaults"));
            match page {
                SettingsPage::ProgramArguments => {
                    assert!(all.contains("HOW THE PROGRAM WILL SEE THEM"), "{all}");
                    assert!(all.contains("\"two words\""), "{all}");
                    assert!(all.contains("started with different arguments (none)"), "{all}");
                }
                SettingsPage::Editor => assert!(all.contains("14 pt code · two Tabs = 8 spaces"), "{all}"),
                SettingsPage::Display => assert!(all.contains("Blueprint") && all.contains("· selected"), "{all}"),
                _ => {}
            }
        }
        assert_eq!(state.args_text, "x \"two words\"");
        assert_eq!(world.settings.machine.program_args, vec!["x".to_string(), "two words".to_string()]);
    }
}

/// Every user-facing `Settings` / `MachineConfig` field is on exactly one
/// page, except `run_speed` (the header's Speed ▾), `bitmap` (Devices),
/// `pipeline` (Pipeline tab), `recent_files` and `machine.working_dir`.
#[test]
fn every_setting_is_on_a_page() {
    // Exhaustive: a new field fails to compile here until it is placed.
    let Settings {
        theme: _,
        font_size: _,
        code_font_size: _,
        machine,
        allow_pseudo: _,
        auto_assemble: _,
        reg_names: _,
        reg_format: _,
        mem_format: _,
        run_speed: _,
        bitmap: _,
        pipeline: _,
        recent_files: _,
        clear_console_on_reset: _,
        tab_width: _,
        show_line_numbers: _,
        highlight_changes: _,
        show_welcome: _,
        show_text_after_assemble: _,
        clear_log_on_assemble: _,
        phosphor: _,
        live_check: _,
        lint_hints: _,
        listing_show_expansions: _,
    } = Settings::default();
    let MachineConfig {
        delay_slots: _,
        start_at_main: _,
        self_modifying_code: _,
        history_limit: _,
        trace_capacity: _,
        file_io: _,
        echo_input: _,
        random_seed: _,
        program_args: _,
        working_dir: _,
        key_queue_cap: _,
    } = machine;
    let user_facing = [
        "theme",
        "phosphor",
        "font_size",
        "code_font_size",
        "allow_pseudo",
        "auto_assemble",
        "reg_names",
        "reg_format",
        "mem_format",
        "clear_console_on_reset",
        "tab_width",
        "show_line_numbers",
        "highlight_changes",
        "show_welcome",
        "show_text_after_assemble",
        "clear_log_on_assemble",
        "live_check",
        "lint_hints",
        "listing_show_expansions",
        "machine.delay_slots",
        "machine.start_at_main",
        "machine.self_modifying_code",
        "machine.history_limit",
        "machine.trace_capacity",
        "machine.file_io",
        "machine.echo_input",
        "machine.random_seed",
        "machine.program_args",
        "machine.key_queue_cap",
    ];
    let mut placed: Vec<(&str, SettingsPage)> = Vec::new();
    for (page, _) in PAGES {
        for field in page_fields(page) {
            placed.extend(field.keys().iter().map(|k| (*k, page)));
        }
    }
    for key in user_facing {
        let pages: Vec<SettingsPage> = placed.iter().filter(|(k, _)| *k == key).map(|(_, p)| *p).collect();
        assert_eq!(pages.len(), 1, "{key} is on {pages:?}");
    }
    assert_eq!(placed.len(), user_facing.len(), "no row edits a field outside the list");
}

#[test]
fn open_at_focus_selects_page() {
    use SettingsFocus as F;
    let all = [
        F::DelaySlots,
        F::StartAtMain,
        F::SelfModifyingCode,
        F::RandomSeed,
        F::StepBackHistory,
        F::PipelineTrace,
        F::FileIo,
        F::EchoInput,
        F::ProgramArguments,
        F::AllowPseudo,
        F::AutoAssemble,
        F::ShowTextAfterAssemble,
        F::ClearLogOnAssemble,
        F::LiveCheck,
        F::LintHints,
        F::TextSize,
        F::CodeSize,
        F::TabWidth,
        F::LineNumbers,
        F::Theme,
        F::RegNames,
        F::HighlightChanges,
        F::RegisterFormat,
        F::MemoryFormat,
        F::ShowWelcome,
        F::KeyQueueCap,
    ];
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    // A small window, so the rows further down must be scrolled to.
    world.screen = Rect::from_min_size(Pos2::ZERO, vec2(960.0, 600.0));
    world.workspace = Rect::from_min_max(pos2(0.0, 56.0), pos2(960.0, 566.0));
    let mut state = SettingsUi::default();
    for focus in all {
        state.open = false;
        state.open(None, Some(focus));
        assert_eq!(state.page, Some(focus.page()), "{focus:?}");
        world.settle(&ctx, &mut state);
        let field = state.rows.rects.iter().find(|(f, _)| f.focus() == Some(focus));
        let (_, rect) = field.unwrap_or_else(|| panic!("{focus:?}: its row is on {:?}", focus.page()));
        let body = state.body_rect.unwrap();
        assert!(body.contains(rect.center()), "{focus:?}: scrolled into view ({rect:?} in {body:?})");
        assert!(state.rows.flash > 0.0, "{focus:?}: and flashing");
    }
    // Reopening without a page shows the last page of the session.
    state.open = false;
    state.open(None, None);
    assert_eq!(state.page, Some(SettingsFocus::KeyQueueCap.page()));
    assert_eq!(state.focus, None);
}

#[test]
fn nav_clicks_and_arrow_keys_change_the_page() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    let mut state = SettingsUi::default();
    state.open(None, None);
    world.settle(&ctx, &mut state);
    let body = state.body_rect.unwrap();
    let s = 1.0;
    let item = |i: usize| pos2(body.left() + 40.0, body.top() + 10.0 * s + (i as f32 + 0.5) * widgets::NAV_ITEM_H * s);
    world.click(&ctx, &mut state, item(3));
    assert_eq!(state.page, Some(SettingsPage::Editor));
    let key = |k| Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    world.frame(&ctx, &mut state, vec![key(Key::ArrowDown)]);
    world.frame(&ctx, &mut state, vec![]);
    assert_eq!(state.page, Some(SettingsPage::Display));
    world.frame(&ctx, &mut state, vec![key(Key::ArrowUp)]);
    world.frame(&ctx, &mut state, vec![key(Key::ArrowUp)]);
    world.frame(&ctx, &mut state, vec![]);
    assert_eq!(state.page, Some(SettingsPage::Assembler));
    // Esc closes; the backdrop does not.
    world.click(&ctx, &mut state, pos2(10.0, 400.0));
    assert!(state.open, "a backdrop click keeps the window");
    world.frame(&ctx, &mut state, vec![key(Key::Escape)]);
    assert!(!state.open, "Esc closes it");
    state.open(None, None);
    assert_eq!(state.page, Some(SettingsPage::Assembler), "it reopens on the last page");
}

#[test]
fn restore_defaults_pushes_undo() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    world.settings.font_size = 14.0;
    world.settings.tab_width = 8;
    world.settings.machine.delay_slots = true;
    world.settings.add_recent(PathBuf::from("lab.asm"));
    let before = world.settings.clone();
    let mut state = SettingsUi::default();
    state.open(None, None);
    world.settle(&ctx, &mut state);
    let body = state.body_rect.unwrap();
    let link = pos2(body.left() + widgets::NAV_PAD_X + 20.0, body.bottom() - 18.0 - 9.0);
    world.click(&ctx, &mut state, link);
    assert_eq!(world.settings.tab_width, 4, "restored");
    assert!(!world.settings.machine.delay_slots);
    assert_eq!(world.settings.recent_files, before.recent_files, "recent files kept");
    let card = world.notifier.toasts().iter().find(|n| n.title == RESTORED_TITLE).expect("an Undo card");
    match &card.action {
        Some(NoticeAction::Undo(UndoToken::Settings(previous))) => assert_eq!(**previous, before),
        _ => panic!("the card undoes the restore"),
    }
    assert_eq!(card.ttl, Some(crate::notify::UNDO_SECONDS), "10 s");
}

/// The cards cover all four choices; Phosphor is stored as Dark + phosphor.
#[test]
fn theme_cards_cover_every_choice_and_store_phosphor_as_dark() {
    let themes: Vec<ThemeChoice> = THEMES.iter().map(|t| t.0).collect();
    assert_eq!(themes, [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::System, ThemeChoice::Phosphor]);
    let os = egui::os::OperatingSystem::Windows;
    assert_eq!(preview::card_note(ThemeChoice::System, os, false), "as Windows is set");
    assert_eq!(preview::card_note(ThemeChoice::Light, os, true), "Blueprint · selected");
    // Swatches come from the token tables.
    assert_eq!(preview::swatch_colors(&crate::theme::LIGHT)[0], crate::theme::LIGHT.canvas);

    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    let mut state = SettingsUi::default();
    state.open(Some(SettingsPage::Display), None);
    world.settle(&ctx, &mut state);
    let cards = row_rect(&state, SettingsField::Theme);
    let card = |i: usize| pos2(cards.left() + cards.width() * (i as f32 * 2.0 + 1.0) / 8.0, cards.center().y);
    world.click(&ctx, &mut state, card(3));
    assert_eq!(world.settings.theme_choice(), ThemeChoice::Phosphor);
    assert_eq!((world.settings.theme, world.settings.phosphor), (ThemePref::Dark, true));
    world.click(&ctx, &mut state, card(2));
    assert_eq!((world.settings.theme, world.settings.phosphor), (ThemePref::System, false));
    world.click(&ctx, &mut state, card(0));
    assert_eq!(world.settings.theme_choice(), ThemeChoice::Light);
}

#[test]
fn the_key_queue_row_maps_to_key_queue_cap() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    let mut state = SettingsUi::default();
    state.open(Some(SettingsPage::Machine), None);
    world.settle(&ctx, &mut state);
    assert_eq!(world.settings.machine.key_queue_cap, None);
    let at = label_point(&state, SettingsField::KeyQueueCap);
    world.click(&ctx, &mut state, at);
    assert_eq!(world.settings.machine.key_queue_cap, Some(mips_core::mmio::Devices::KEY_QUEUE_CAP));
    assert_eq!(mips_core::mmio::Devices::KEY_QUEUE_CAP, 16);
    world.click(&ctx, &mut state, at);
    assert_eq!(world.settings.machine.key_queue_cap, None);
    // The seed keeps its last value while off, and comes back with it.
    world.settings.machine.random_seed = Some(42);
    world.settle(&ctx, &mut state);
    let at = label_point(&state, SettingsField::RandomSeed);
    world.click(&ctx, &mut state, at);
    assert_eq!(world.settings.machine.random_seed, None);
    world.click(&ctx, &mut state, at);
    assert_eq!(world.settings.machine.random_seed, Some(42));
}

#[test]
fn changing_a_reassembling_setting_shows_the_notice_until_closed() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    world.load(FACT);
    let mut state = SettingsUi::default();
    state.open(Some(SettingsPage::Machine), None);
    world.settle(&ctx, &mut state);
    let at = label_point(&state, SettingsField::DelaySlots);
    world.click(&ctx, &mut state, at);
    assert!(world.settings.machine.delay_slots);
    let out = world.settle(&ctx, &mut state);
    let all = texts(&out);
    assert!(all.contains("Delay slots turned on."), "{all}");
    assert!(all.contains("re-assembled and reset so it runs under the new rule"), "{all}");
    audit::assert_readable(&ctx, &out);
    state.close();
    state.open(None, None);
    let all = texts(&world.settle(&ctx, &mut state));
    assert!(!all.contains("Delay slots turned"), "gone once closed");
    // The shell's reason, when it passes one.
    world.reason = Some("Start at main turned off".into());
    let all = texts(&world.settle(&ctx, &mut state));
    assert!(all.contains("Start at main turned off."), "{all}");
}

#[test]
fn hovering_the_pseudo_row_previews_what_would_break() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    world.load(FACT);
    let mut state = SettingsUi::default();
    state.open(Some(SettingsPage::Assembler), None);
    world.settle(&ctx, &mut state);
    let at = label_point(&state, SettingsField::AllowPseudo);
    world.frame(&ctx, &mut state, vec![Event::PointerMoved(at)]);
    let out = world.frame(&ctx, &mut state, vec![]);
    let all = texts(&out);
    assert!(all.contains("Before you switch pseudo-instructions off"), "{all}");
    assert!(all.contains("5 lines of fact.asm would become errors"), "{all}");
    audit::assert_readable(&ctx, &out);
    // Cached per program.
    assert!(state.pseudo.as_ref().is_some_and(|(w, _)| w.upgrade().is_some()));
    // Away from the row: gone.
    world.frame(&ctx, &mut state, vec![Event::PointerMoved(pos2(5.0, 5.0))]);
    let all = texts(&world.frame(&ctx, &mut state, vec![]));
    assert!(!all.contains("Before you switch"), "{all}");
}

#[test]
fn an_unclosed_quote_keeps_the_last_valid_arguments() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    world.settings.machine.program_args = vec!["input.txt".into(), "-v".into()];
    let mut state = SettingsUi::default();
    state.open(Some(SettingsPage::ProgramArguments), None);
    world.settle(&ctx, &mut state);
    state.args_text = "input.txt -v \"hello world".into();
    let out = world.settle(&ctx, &mut state);
    let all = texts(&out);
    assert!(all.contains("HOW THE PROGRAM WILL SEE THEM (LAST VALID)"), "{all}");
    assert!(all.contains("Unclosed quote"), "{all}");
    assert_eq!(world.settings.machine.program_args, vec!["input.txt".to_string(), "-v".to_string()]);
    audit::assert_readable(&ctx, &out);
}

/// At 960 × 600 the window shrinks to stay inside the workspace, below the
/// header (R25); at 1440 × 900 it is 900 × 700 and also below it.
#[test]
fn the_window_fits_the_workspace_at_960_by_600() {
    for (screen, workspace, full) in [
        (vec2(960.0, 600.0), Rect::from_min_max(pos2(0.0, 56.0), pos2(960.0, 566.0)), false),
        (vec2(1440.0, 900.0), WORKSPACE, true),
    ] {
        let ctx = themed(ThemeChoice::Light);
        let mut world = World::new();
        world.screen = Rect::from_min_size(Pos2::ZERO, screen);
        world.workspace = workspace;
        let mut state = SettingsUi::default();
        state.open(Some(SettingsPage::Display), None);
        let out = world.settle(&ctx, &mut state);
        audit::assert_readable(&ctx, &out);
        let body = state.body_rect.unwrap();
        let top = body.top() - window::MODAL_TITLE_H - 2.0;
        assert!(top >= workspace.top(), "{screen:?}: the window starts below the header ({top})");
        assert!(body.bottom() <= workspace.bottom(), "{screen:?}: and ends above the bottom chrome");
        if full {
            assert!((body.width() - (900.0 - 4.0)).abs() < 1.0, "{body:?}");
            assert!((body.bottom() - top - 698.0).abs() < 2.0, "{body:?}");
        } else {
            assert!(body.width() <= 960.0 - 48.0, "{body:?}");
        }
    }
}

/// No copy of the window carries a run of spaces (a string literal broken
/// over two lines without its `\` continuation shows them in the help).
#[test]
fn no_row_text_has_a_run_of_spaces() {
    for (name, src) in
        [("settings_ui.rs", include_str!("../settings_ui.rs")), ("widgets.rs", include_str!("widgets.rs"))]
    {
        for (i, line) in src.lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            assert!(!code.contains("   "), "{name}:{}: a run of spaces in {code:?}", i + 1);
        }
    }
    // And the help shown on the Assembler page reads as one sentence.
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    let mut state = SettingsUi::default();
    state.open(Some(SettingsPage::Assembler), None);
    let all = texts(&world.settle(&ctx, &mut state));
    assert!(all.contains("practise writing only real MIPS instructions"), "{all}");
}

#[test]
fn settings_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let strings = [
        "Let the program store into .text (otherwise that’s an error).",
        "File syscalls (13–16)",
        "Executed instructions the Pipeline tab keeps (0–100,000).",
        &history_help(50_000),
        "Start each assembly with an empty Messages tab, so old errors don’t linger.",
        "Numbers in the editor’s left margin, next to the breakpoint gutter.",
        "Size of menus, labels and buttons (8–32 pt).",
        "Writes to the exception handler’s registers.",
        "The Registers and Memory tabs keep their own format menus — these set what they start with.",
        "the app’s default",
        "Blueprint · selected",
        &preview::preview_caption(14.0, 4),
        &preview::pseudo_preview_text(&PseudoUse { lines: 2, by_mnemonic: vec![("li".into(), 2)] }, "a.asm"),
        "Machine ›",
        "Display ›",
        "Unclosed quote — add a closing \" after a…. Until then the previous arguments are kept.",
        "The program now loaded started with different arguments (‘none’).",
        "stage 2 · Assemble here",
    ];
    let sans = egui::FontFamily::Proportional;
    for text in strings {
        let drawn: String = text.chars().filter(|&c| crate::wb::icons::glyph_icon(c).is_none()).collect();
        let missing = crate::wb::text::missing_glyphs(&ctx, &sans, &drawn);
        assert!(missing.is_empty(), "{text:?}: {missing:?}");
    }
    // Mono runs (value chips, links, the argv table) set what Plex Mono lacks
    // in the sans font (`layout_glyphs`), so the sans font must have it.
    for text in ["Machine ›", "Display ›", "50,000 steps", "seed 42", "14 pt", "\"two words\"", "7fffefef"] {
        for c in crate::wb::text::missing_glyphs(&ctx, &egui::FontFamily::Monospace, text) {
            assert!(crate::wb::text::missing_glyphs(&ctx, &sans, &c.to_string()).is_empty(), "{text:?}: {c}");
        }
    }
    // The painted ones: ✕ (args error), ▸ (keyboard caption, Welcome tips) and ▾ (dropdowns).
    for c in ['✕', '▸', '▾'] {
        assert!(crate::wb::icons::glyph_icon(c).is_some(), "{c}");
    }
}

#[test]
fn dragging_a_text_size_slider_applies_the_size_on_release() {
    // As the app does at the start of every frame, the style follows the settings;
    // returns the sizes the two chips show ("{n} pt", Text size first).
    fn styled_frame(ctx: &Context, world: &mut World, state: &mut SettingsUi, events: Vec<Event>) -> Vec<String> {
        let (body, mono) = (world.settings.font_size, world.settings.code_font_size);
        appearance::apply(ctx, StyleKey { theme: ThemeChoice::Dark, body, mono });
        let out = world.frame(ctx, state, events);
        texts(&out).lines().filter(|l| l.ends_with(" pt")).map(str::to_owned).collect()
    }
    let ctx = themed(ThemeChoice::Dark);
    let mut world = World::new();
    let mut state = SettingsUi::default();
    state.open(Some(SettingsPage::Editor), None);
    for _ in 0..3 {
        styled_frame(&ctx, &mut world, &mut state, vec![]);
    }
    let (before, code) = (world.settings.font_size, world.settings.code_font_size);
    let row = row_rect(&state, SettingsField::FontSize);
    // On the rail, right of the row's text and left of the "14 pt" value.
    let from = pos2(row.right() - 104.0, row.center().y);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    styled_frame(&ctx, &mut world, &mut state, vec![Event::PointerMoved(from), button(from, true)]);
    let mut at = from;
    let mut shown = Vec::new();
    for _ in 0..8 {
        at.x += 4.0;
        let chips = styled_frame(&ctx, &mut world, &mut state, vec![Event::PointerMoved(at)]);
        assert_eq!(world.settings.font_size, before, "the size waits for the release");
        assert_eq!(row_rect(&state, SettingsField::FontSize), row, "the window holds still under the pointer");
        assert_eq!(chips.get(1).map(String::as_str), Some("14 pt"), "Code size is untouched: {chips:?}");
        let pt: f32 = chips[0].trim_end_matches(" pt").parse().expect("a size");
        shown.push(pt);
    }
    assert!(
        shown.windows(2).all(|w| w[0] <= w[1]) && shown[7] > shown[0],
        "the shown size follows the pointer: {shown:?}"
    );
    styled_frame(&ctx, &mut world, &mut state, vec![button(at, false)]);
    for _ in 0..2 {
        styled_frame(&ctx, &mut world, &mut state, vec![]);
    }
    let after = world.settings.font_size;
    assert!(
        after > before && after < MAX_FONT_SIZE,
        "dragging right from the middle grows the text: {before} → {after}"
    );
    assert!(after >= shown[7], "the release applies the size shown: {shown:?} → {after}");
    assert_eq!(world.settings.code_font_size, code, "Code size is untouched");
}
