//! Tests of the Welcome window and the session-restore cards: the texts for
//! an example and for the user's own file, the layout in three themes
//! (audited), the choices (Start, Open an example…, Esc, no backdrop close),
//! Show at startup, the layer above the toasts, the position below the header
//! and the glyphs.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::breakpoint_list::BreakpointBook;
use crate::commands::{Command, UiState};
use crate::dialogs::WindowCtx;
use crate::document::Document;
use crate::header::HeaderAnchors;
use crate::notify::{Notifier, Surface};
use crate::panels::testing::{self, audit};
use crate::panels::{Action, MessageLog};
use crate::run_state::RunView;
use crate::settings::{Settings, ThemeChoice};
use crate::settings_ui::LoadedState;
use crate::workbench::Stage;
use eframe::egui::{Context, Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Vec2};
use mips_core::{Machine, MachineConfig};

const THREE: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    let d = Settings::default();
    appearance::apply(&ctx, StyleKey { theme, body: d.font_size, mono: d.code_font_size });
    ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
    ctx
}

/// What a frame of the window reads.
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
    file_label: String,
    example: Option<String>,
    size: Vec2,
    stage: Stage,
    open: bool,
    choices: Vec<WelcomeChoice>,
}

impl World {
    fn new(file_label: &str, example: Option<&str>) -> Self {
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
            commands: Vec::new(),
            file_label: file_label.to_string(),
            example: example.map(str::to_string),
            size: Vec2::new(1440.0, 900.0),
            stage: Stage::Write,
            open: true,
            choices: Vec::new(),
        }
    }

    fn frame(&mut self, ctx: &Context, events: Vec<Event>) -> FullOutput {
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
            stage: self.stage,
            workspace: Rect::from_min_max(Pos2::new(0.0, 56.0), Pos2::new(self.size.x, self.size.y - 34.0)),
            now: 1.0,
            loaded: &loaded,
            actions: &mut self.actions,
            commands: &mut self.commands,
            file_label: &self.file_label,
            example: self.example.as_deref(),
            anchors: HeaderAnchors::default(),
        };
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(ctx.input(|i| i.time) + 0.2),
            events,
            ..Default::default()
        };
        let open = &mut self.open;
        let mut choice = None;
        let mut out = ctx.run_ui(input, |ui| choice = welcome_window(ui.ctx(), open, &mut wcx));
        out.textures_delta.clear();
        self.choices.extend(choice);
        out
    }

    fn settle(&mut self, ctx: &Context) -> FullOutput {
        self.frame(ctx, vec![]);
        self.frame(ctx, vec![])
    }

    fn click(&mut self, ctx: &Context, at: Pos2) {
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(ctx, vec![Event::PointerMoved(at)]);
        self.frame(ctx, vec![button(true)]);
        self.frame(ctx, vec![button(false)]);
    }
}

fn texts(out: &FullOutput) -> String {
    let mut all = String::new();
    for c in &out.shapes {
        if let egui::Shape::Text(t) = &c.shape {
            all.push_str(t.galley.text());
            all.push('\n');
        }
    }
    all
}

#[test]
fn the_texts_follow_what_is_loaded() {
    assert_eq!(welcome_heading("hello.asm", Some("hello.asm")), "Welcome — a sample program is already loaded");
    assert_eq!(welcome_heading("lab2.asm", None), "Welcome back — lab2.asm is open");
    assert_eq!(
        write_step_text("hello.asm", Some("hello.asm")),
        "hello.asm: Print a string with syscall 4 and exit with syscall 10. Hover any instruction for help."
    );
    assert_eq!(write_step_text("lab2.asm", None), "lab2.asm is open in the editor. Hover any instruction for help.");
    assert_eq!(
        write_step_text("mine.asm", Some("no-such-example.asm")),
        "mine.asm is open in the editor. Hover any instruction for help.",
        "an unknown example name reads as a file"
    );
    assert_eq!(start_label("fact.asm"), "Start with fact.asm");
    let labels: Vec<&str> = WELCOME_STEPS.iter().map(|s| s.label).collect();
    assert_eq!(labels, ["1 · WRITE", "2 · ASSEMBLE", "3 · RUN"]);
    let titles: Vec<&str> = WELCOME_STEPS.iter().map(|s| s.title).collect();
    assert_eq!(titles, ["Read the code", "Press F3", "Step with F7"]);
    assert_eq!(WELCOME_TIPS.len(), 3);
    assert!(WELCOME_TIPS[2].starts_with("Settings ▸ Machine"));
    assert_eq!(reopen_hint(), "You can reopen it any time from Help › Welcome tips.");
}

#[test]
fn the_window_shows_steps_tips_and_footer_in_three_themes() {
    for theme in THREE {
        let ctx = themed(theme);
        let mut w = World::new("factorial.asm", Some("factorial.asm"));
        let out = w.settle(&ctx);
        audit::assert_readable(&ctx, &out);
        let all = texts(&out);
        for want in [
            "MIPS/LAB",
            "Welcome — a sample program is already loaded",
            "Read the code",
            "Press F3",
            "Step with F7",
            SHOW_AT_STARTUP,
            OPEN_EXAMPLE_LABEL,
            "Start with factorial.asm",
            WELCOME_TIPS[0],
        ] {
            assert!(all.contains(want), "{theme:?}: {want} in\n{all}");
        }
        for step in &WELCOME_STEPS {
            assert!(all.contains(step.label), "{}", step.label);
        }
        assert!(all.contains("factorial.asm: "), "the example's description");
        assert!(w.open && w.choices.is_empty());
    }
}

/// 640 wide, centred, below the header, above the toast layer; the step
/// cards share a row and the footer sits at the bottom.
#[test]
fn the_window_follows_the_board() {
    let ctx = themed(ThemeChoice::Light);
    let mut w = World::new("factorial.asm", Some("factorial.asm"));
    w.settle(&ctx);
    let r = welcome_rects(&ctx).expect("drawn");
    let area = ctx.memory(|m| m.area_rect(welcome_id())).expect("the modal area");
    assert!(
        (area.width() - help::text_width(&ctx, WELCOME_W)).abs() < 1.0 && (area.center().x - 720.0).abs() < 1.0,
        "{area:?}"
    );
    assert!(area.top() >= 72.0, "below the header (R25): {area:?}");
    assert!(r.start.right() > r.examples.right() && r.examples.left() > r.checkbox.right(), "{r:?}");
    assert!((r.start.center().y - r.checkbox.center().y).abs() < 1.0, "one footer row");
    assert!(area.bottom() - r.start.bottom() < 20.0, "the footer is last");
    let layer = ctx.memory(|m| m.areas().visible_layer_ids().into_iter().find(|l| l.id == welcome_id()));
    assert_eq!(layer.map(|l| l.order), Some(help::MODAL_ORDER), "above the toasts (R43)");
    // At 960 × 600 it still fits.
    let mut small = World::new("factorial.asm", Some("factorial.asm"));
    small.size = Vec2::new(960.0, 600.0);
    small.settle(&ctx);
    let area = ctx.memory(|m| m.area_rect(welcome_id())).expect("drawn");
    assert!(area.top() >= 72.0 && area.bottom() <= 600.0 && area.right() <= 960.0, "{area:?}");
}

#[test]
fn start_and_open_an_example_choose_and_close() {
    let ctx = themed(ThemeChoice::Light);
    let mut w = World::new("hello.asm", Some("hello.asm"));
    w.settle(&ctx);
    let start = welcome_rects(&ctx).unwrap().start;
    w.click(&ctx, start.center());
    assert_eq!(w.choices, [WelcomeChoice::Start]);
    assert!(!w.open);
    assert!(w.actions.is_empty(), "already in Write");
    let mut w = World::new("hello.asm", Some("hello.asm"));
    w.settle(&ctx);
    let examples = welcome_rects(&ctx).unwrap().examples;
    w.click(&ctx, examples.center());
    assert_eq!(w.choices, [WelcomeChoice::OpenExamples]);
    assert!(!w.open);
    assert!(w.actions.is_empty(), "the shell focuses the Examples tab");
}

/// Reopened from Help in Run, Start closes the window and shows Write (WN §6).
#[test]
fn start_shows_the_write_stage() {
    let ctx = themed(ThemeChoice::Light);
    let mut w = World::new("hello.asm", Some("hello.asm"));
    w.stage = Stage::Run;
    w.settle(&ctx);
    let start = welcome_rects(&ctx).unwrap().start;
    w.click(&ctx, start.center());
    assert_eq!(w.choices, [WelcomeChoice::Start]);
    assert!(matches!(w.actions.as_slice(), [Action::SwitchStage(Stage::Write)]));
}

/// The footer's buttons follow WN §1.4: the primary Start is filled with
/// `accent` (the board's blue), Open an example… is a secondary outline.
#[test]
fn start_is_the_accent_primary() {
    for theme in THREE {
        let ctx = themed(theme);
        let mut w = World::new("hello.asm", Some("hello.asm"));
        let out = w.settle(&ctx);
        let p = crate::theme::palette_ctx(&ctx);
        let r = welcome_rects(&ctx).unwrap();
        let fill_at = |rect: Rect| {
            out.shapes.iter().find_map(|c| match &c.shape {
                egui::Shape::Rect(s) if s.rect.contains(rect.center()) && s.rect.width() <= rect.width() + 1.0 => {
                    Some(s.fill)
                }
                _ => None,
            })
        };
        assert_eq!(fill_at(r.start), Some(p.accent), "{theme:?}");
        assert_ne!(fill_at(r.examples), Some(p.accent), "{theme:?}");
    }
}

#[test]
fn esc_closes_but_the_backdrop_does_not() {
    let ctx = themed(ThemeChoice::Light);
    let mut w = World::new("hello.asm", Some("hello.asm"));
    w.settle(&ctx);
    w.click(&ctx, Pos2::new(10.0, 890.0));
    assert!(w.open, "a backdrop click keeps it open");
    let esc =
        Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
    w.frame(&ctx, vec![esc]);
    assert!(!w.open && w.choices.is_empty(), "Esc closes without a choice");
}

#[test]
fn show_at_startup_toggles_the_setting() {
    let ctx = themed(ThemeChoice::Dark);
    let mut w = World::new("lab2.asm", None);
    let out = w.settle(&ctx);
    assert!(texts(&out).contains("Welcome back — lab2.asm is open"));
    assert!(w.settings.show_welcome);
    let checkbox = welcome_rects(&ctx).unwrap().checkbox;
    w.click(&ctx, checkbox.left_center() + egui::vec2(8.0, 0.0));
    assert!(!w.settings.show_welcome);
    assert!(w.open, "the window stays open");
    w.click(&ctx, checkbox.center());
    assert!(w.settings.show_welcome);
}

#[test]
fn the_restored_draft_card_names_the_file_in_bold() {
    let n = restored_draft_notice("fact.asm", Some("10:41".into()));
    assert_eq!(n.kind, NoticeKind::Info);
    assert!(n.title.is_empty());
    assert_eq!(n.detail, "Restored your unsaved draft of fact.asm from 10:41 (the ● means it isn’t saved yet).");
    assert_eq!(n.bold.len(), 1);
    assert_eq!(&n.detail[n.bold[0].clone()], "fact.asm");
    assert_eq!(n.icon, Some(Icon::UndoRound));
    assert!(matches!(n.action, Some(NoticeAction::Dismiss)));
    assert!(matches!(n.ttl, Ttl::Secs(s) if s == 10.0));
    assert!(n.surface == Surface::Toast);
    let n = restored_draft_notice("lab 2.asm", None);
    assert_eq!(n.detail, "Restored your unsaved draft of lab 2.asm (the ● means it isn’t saved yet).");
    assert_eq!(&n.detail[n.bold[0].clone()], "lab 2.asm");
}

#[test]
fn the_reopen_failed_card_names_the_path_in_bold() {
    let path = "D:\\USB\\old_labs\\lab2.asm";
    let n = reopen_failed_notice(path, None);
    assert_eq!(n.kind, NoticeKind::Warning);
    assert_eq!(n.detail, "Couldn’t reopen D:\\USB\\old_labs\\lab2.asm — it was removed from Recent.");
    assert_eq!(&n.detail[n.bold[0].clone()], path);
    assert!(n.surface == Surface::Toast);
    let n = reopen_failed_notice("C:\\x.asm", Some("access is denied."));
    assert_eq!(n.detail, "Couldn’t reopen C:\\x.asm: access is denied.");
    assert_eq!(&n.detail[n.bold[0].clone()], "C:\\x.asm");
    // Pushed, both become cards.
    let mut notifier = Notifier::default();
    notifier.push(1.0, reopen_failed_notice(path, None));
    notifier.push(1.0, restored_draft_notice("fact.asm", Some("10:41".into())));
    assert_eq!(notifier.toasts().len(), 2);
    assert_eq!(notifier.toasts()[1].ttl, Some(RESTORE_SECONDS));
}

/// The literal non-ASCII characters of the welcome strings render or are
/// painted (PLAN §0 rule 5): · — ’ › ▸ ● …
#[test]
fn welcome_strings_have_their_glyphs() {
    let ctx = themed(ThemeChoice::Light);
    let mut texts: Vec<String> = vec![
        welcome_heading("a", Some("a")),
        welcome_heading("a", None),
        reopen_hint(),
        OPEN_EXAMPLE_LABEL.into(),
        restored_draft_notice("a", None).detail,
        reopen_failed_notice("a", None).detail,
    ];
    texts.extend(WELCOME_TIPS.iter().map(|t| t.to_string()));
    texts.extend(WELCOME_STEPS.iter().flat_map(|s| [s.label, s.title, s.text].map(str::to_string)));
    for family in [egui::FontFamily::Proportional] {
        for t in &texts {
            let missing = text::missing_glyphs(&ctx, &family, t);
            assert!(missing.iter().all(|&c| icons::glyph_icon(c).is_some()), "{t}: {missing:?}");
        }
    }
    // The step labels are mono: their · must render there too.
    let mono = text::family(&ctx, true, Weight::SemiBold);
    for s in &WELCOME_STEPS {
        assert!(text::missing_glyphs(&ctx, &mono, s.label).is_empty(), "{}", s.label);
    }
}
