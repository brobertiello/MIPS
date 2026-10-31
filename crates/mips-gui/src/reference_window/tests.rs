//! Tests of the Reference window: its size and place (R25), Esc (search
//! first), the backdrop, the example action, three themes with the
//! readability audit, and the "Who saves what" table.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::breakpoint_list::BreakpointBook;
use crate::commands::{Command, UiState};
use crate::document::Document;
use crate::header::HeaderAnchors;
use crate::notify::Notifier;
use crate::panels::MessageLog;
use crate::panels::reference::RefTab;
use crate::panels::reference::index::Page;
use crate::panels::testing::{self, TestCtx, audit};
use crate::run_state::RunView;
use crate::settings::{Settings, ThemeChoice};
use crate::settings_ui::LoadedState;
use crate::workbench::Stage;
use eframe::egui::{Context, Event, FullOutput, PointerButton, Pos2, RawInput};
use mips_core::{Machine, MachineConfig};

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1440.0, 900.0) };
const WORKSPACE: Rect = Rect { min: Pos2::new(0.0, 56.0), max: Pos2::new(1440.0, 866.0) };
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

/// Everything a frame of the window reads, and what it returned.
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
    events: Vec<ReferenceWindowEvent>,
}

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
            commands: Vec::new(),
            screen: SCREEN,
            workspace: WORKSPACE,
            time: 1.0,
            events: Vec::new(),
        }
    }

    /// One frame of the window with `events`.
    fn frame(&mut self, ctx: &Context, window: &mut ReferenceWindow, events: Vec<Event>) -> FullOutput {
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
            stage: Stage::Run,
            workspace: self.workspace,
            now: self.time,
            loaded: &loaded,
            actions: &mut self.actions,
            commands: &mut self.commands,
            file_label: "fact.asm",
            example: None,
            anchors: HeaderAnchors::default(),
        };
        let input = RawInput { screen_rect: Some(self.screen), time: Some(self.time), events, ..Default::default() };
        let mut returned = None;
        let mut out = ctx.run_ui(input, |ui| returned = window.show(ui.ctx(), &mut wcx));
        self.events.extend(returned);
        out.textures_delta.clear();
        out
    }

    /// A few frames without input (the modal measures itself in the first).
    fn settle(&mut self, ctx: &Context, window: &mut ReferenceWindow) -> FullOutput {
        self.frame(ctx, window, vec![]);
        self.frame(ctx, window, vec![]);
        self.frame(ctx, window, vec![])
    }

    /// Click at `at` (move, press, release).
    fn click(&mut self, ctx: &Context, window: &mut ReferenceWindow, at: Pos2) {
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        self.frame(ctx, window, vec![Event::PointerMoved(at)]);
        self.frame(ctx, window, vec![press(true)]);
        self.frame(ctx, window, vec![press(false)]);
    }

    fn key(&mut self, ctx: &Context, window: &mut ReferenceWindow, key: Key) {
        let event = Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        self.frame(ctx, window, vec![event]);
    }
}

/// Every text drawn in `out`, with its rect.
fn texts(out: &FullOutput) -> Vec<(String, Rect)> {
    fn walk(shape: &egui::Shape, out: &mut Vec<(String, Rect)>) {
        match shape {
            egui::Shape::Text(t) => out.push((t.galley.text().to_string(), t.visual_bounding_rect())),
            egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| walk(s, out)),
            _ => {}
        }
    }
    let mut all = Vec::new();
    for clipped in &out.shapes {
        walk(&clipped.shape, &mut all);
    }
    all
}

/// The rect of the first text that contains `needle`.
fn text_rect(out: &FullOutput, needle: &str) -> Rect {
    texts(out).into_iter().find(|(t, _)| t.contains(needle)).map(|(_, r)| r).unwrap_or_else(|| {
        panic!("no text contains {needle:?} in {:?}", texts(out).iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>())
    })
}

/// The window at the board's size: 1160 × 770, below the header (R25); at
/// 960 × 600 it shrinks to stay inside the workspace.
#[test]
fn the_window_has_the_board_size_and_opens_below_the_header() {
    for (screen, workspace, full) in [
        (vec2(1440.0, 900.0), WORKSPACE, true),
        (vec2(960.0, 600.0), Rect::from_min_max(pos2(0.0, 56.0), pos2(960.0, 566.0)), false),
    ] {
        let ctx = themed(ThemeChoice::Light);
        let mut world = World::new();
        world.screen = Rect::from_min_size(Pos2::ZERO, screen);
        world.workspace = workspace;
        let mut window = ReferenceWindow::default();
        window.open(None);
        let out = world.settle(&ctx, &mut window);
        audit::assert_readable(&ctx, &out);
        let body = window.body_rect.expect("the body was drawn");
        let top = body.top() - TITLE_H - 2.0;
        assert!(top >= workspace.top(), "{screen:?}: the window starts below the header ({top})");
        assert!(body.bottom() <= workspace.bottom(), "{screen:?}: and ends above the bottom chrome ({body:?})");
        if full {
            assert!((body.width() - (1160.0 - 4.0)).abs() < 1.0, "{body:?}");
            assert!((body.bottom() - top - 768.0).abs() < 2.0, "{body:?}");
        } else {
            assert!(body.width() <= 960.0 - 48.0, "{body:?}");
        }
        let all = texts(&out);
        let has = |needle: &str| all.iter().any(|(t, _)| t.contains(needle));
        assert!(has("Reference") && has("Topics") && has("Syscalls"), "{all:?}");
        assert!(has(crate::panels::reference::SEARCH_HINT), "the search placeholder: {all:?}");
        // The segments sit in the title bar, after the title.
        let title = text_rect(&out, "Reference");
        let topics = text_rect(&out, "Instructions");
        assert!((topics.center().y - title.center().y).abs() < 4.0 && topics.left() > title.right());
    }
}

/// Esc clears a non-empty search first and closes the window the second time.
#[test]
fn esc_clears_the_search_first_then_closes() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    let mut window = ReferenceWindow::default();
    window.open(Some(RefTarget::Search("print".into())));
    world.settle(&ctx, &mut window);
    assert_eq!(window.browser.search_text(), "print");
    world.key(&ctx, &mut window, Key::Escape);
    assert!(window.open, "the first Esc only clears the search");
    assert_eq!(window.browser.search_text(), "");
    assert!(world.events.is_empty());
    world.key(&ctx, &mut window, Key::Escape);
    assert!(!window.open);
    assert_eq!(world.events, vec![ReferenceWindowEvent::Close]);
}

/// A click on the backdrop closes the window; its ✕ does too.
#[test]
fn the_backdrop_and_the_close_button_close() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    let mut window = ReferenceWindow::default();
    window.open(None);
    world.settle(&ctx, &mut window);
    world.click(&ctx, &mut window, pos2(20.0, 880.0));
    assert!(!window.open, "the backdrop closes");
    assert_eq!(world.events, vec![ReferenceWindowEvent::Close]);

    world.events.clear();
    window.open(None);
    world.settle(&ctx, &mut window);
    let body = window.body_rect.unwrap();
    // The ✕ is the right-most control of the title bar.
    world.click(&ctx, &mut window, pos2(body.right() - 18.0 - 12.0, body.top() - TITLE_H / 2.0));
    assert!(!window.open, "the ✕ closes");
    assert_eq!(world.events, vec![ReferenceWindowEvent::Close]);
}

/// `Open the example: {title}` closes the window and asks for the example;
/// other actions go to the shell.
#[test]
fn open_the_example_closes_and_returns_the_example() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    let mut window = ReferenceWindow::default();
    window.open(Some(RefTarget::Topic("getting-started".into())));
    world.settle(&ctx, &mut window);
    // The action row ends the page.
    window.browser.scroll_page_to(100_000.0);
    let out = world.settle(&ctx, &mut window);
    let at = text_rect(&out, "Open the example: Hello, World").center();
    world.click(&ctx, &mut window, at);
    let hello = crate::examples::EXAMPLES.iter().position(|e| e.file_name == "hello.asm").unwrap();
    assert_eq!(world.events, vec![ReferenceWindowEvent::OpenExample(hello)]);
    assert!(!window.open);
    assert!(world.actions.is_empty(), "the example goes through the event, not the actions");
}

/// A target opens its page and shows its tab; a click on a list row opens it.
#[test]
fn targets_and_list_rows_open_pages() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    let mut window = ReferenceWindow::default();
    window.open(Some(RefTarget::Topic("functions-and-the-stack".into())));
    // Let the list finish scrolling to the selected row.
    for _ in 0..20 {
        world.frame(&ctx, &mut window, vec![]);
    }
    let out = world.settle(&ctx, &mut window);
    assert_eq!(window.browser.page(), &Page::Topic(10));
    assert!(texts(&out).iter().any(|(t, _)| t.contains("11 of 19")));
    let at = text_rect(&out, "Debugging Tips").center();
    world.click(&ctx, &mut window, at);
    assert_eq!(window.browser.page(), &Page::Topic(18));
    assert!(window.open && world.events.is_empty());
    // A segment switches the list.
    let out = world.frame(&ctx, &mut window, vec![]);
    let at = text_rect(&out, "Syscalls").center();
    world.click(&ctx, &mut window, at);
    assert_eq!(window.browser.tab(), RefTab::Syscalls);
    let out = world.frame(&ctx, &mut window, vec![]);
    assert!(texts(&out).iter().any(|(t, _)| t.contains("print_int")), "the syscalls list");
}

/// The board's state (Functions and the Stack) in Light, Dark and Phosphor
/// passes the readability audit.
#[test]
fn the_window_is_readable_in_three_themes() {
    for theme in THREE {
        let ctx = themed(theme);
        let mut world = World::new();
        let mut window = ReferenceWindow::default();
        window.open(Some(RefTarget::Topic("functions-and-the-stack".into())));
        let out = world.settle(&ctx, &mut window);
        audit::assert_readable(&ctx, &out);
        // And while searching (the flat list with its kinds).
        window.browser.focus_search();
        world.frame(&ctx, &mut window, vec![]);
        world.frame(&ctx, &mut window, vec![Event::Text("add".into())]);
        let out = world.settle(&ctx, &mut window);
        assert!(texts(&out).iter().any(|(t, _)| t.contains("matches")), "{theme:?}");
        audit::assert_readable(&ctx, &out);
    }
}

/// The calling-convention topic draws the "Who saves what" table (D53) in
/// three themes: header, rows, code cells in mono, all readable.
#[test]
fn the_who_saves_what_table_renders_in_three_themes() {
    for theme in THREE {
        let ctx = themed(theme);
        let mut tcx = TestCtx::new();
        let mut browser = crate::panels::reference::ReferenceBrowser::new();
        browser.open_target(&RefTarget::Topic("registers-and-conventions".into()));
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1160.0, 4000.0));
        let mut out = None;
        for _ in 0..3 {
            let input = RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut o = ctx.run_ui(input, |ui| browser.ui(ui, &mut tcx.cx()));
            o.textures_delta.clear();
            out = Some(o);
        }
        let out = out.unwrap();
        audit::assert_readable(&ctx, &out);
        let all = texts(&out);
        let find = |needle: &str| {
            all.iter().find(|(t, _)| t == needle).unwrap_or_else(|| panic!("{theme:?}: no {needle:?} in {all:?}"))
        };
        let header = find("Kept across calls?");
        let callee = find("$s0-$s7, $sp, $fp, $gp");
        let caller = find("$t0-$t9");
        find("Who saves what");
        assert!(callee.1.top() > header.1.top() && caller.1.top() > callee.1.top(), "rows in order");
        assert!((callee.1.left() - caller.1.left()).abs() < 1.0, "one column");
        let answer = find("yes");
        assert!(answer.1.left() > callee.1.right(), "the second column is right of the first");
        // The code cells are set in mono.
        let mono = out.shapes.iter().any(|c| match &c.shape {
            egui::Shape::Text(t) => {
                t.galley.text() == "$t0-$t9"
                    && t.galley.job.sections.iter().all(|s| s.format.font_id.family != egui::FontFamily::Proportional)
            }
            _ => false,
        });
        assert!(mono, "{theme:?}: the register cells are mono");
    }
}

/// The window's own strings draw in every family (painted glyphs aside).
#[test]
fn window_strings_have_their_glyphs() {
    let ctx = themed(ThemeChoice::Light);
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        for s in ["Reference", "Open the example: Recursive factorial"] {
            assert!(text::missing_glyphs(&ctx, &family, s).is_empty(), "{s}");
        }
    }
    assert_eq!(TOPIC_EXAMPLES.len(), 15);
    assert!(topic_example("delay-slots").is_some());
}

/// Opened straight at a page, the window offers no "‹ Back" to the first
/// topic it never showed (WinReference); later pages keep their history and
/// the title bar's ‹ walks it.
#[test]
fn a_first_open_at_a_target_has_no_back_history() {
    let ctx = themed(ThemeChoice::Light);
    let mut world = World::new();
    let mut window = ReferenceWindow::default();
    window.open(Some(RefTarget::Topic("functions-and-the-stack".into())));
    let out = world.settle(&ctx, &mut window);
    assert_eq!(window.browser.page(), &Page::Topic(10));
    assert_eq!(window.browser.can_go(), (false, false));
    assert!(!texts(&out).iter().any(|(t, _)| t.contains("Back")), "no Back link on the first page");

    // A second target, while the window is open, is real history.
    window.open(Some(RefTarget::Topic("debugging-tips".into())));
    let out = world.settle(&ctx, &mut window);
    assert_eq!(window.browser.page(), &Page::Topic(18));
    assert_eq!(window.browser.can_go(), (true, false));
    assert!(texts(&out).iter().any(|(t, _)| t.contains("\u{2039} Back")));
    // The title bar's ‹ (left of › and the ✕) goes back.
    let body = window.body_rect.unwrap();
    let y = body.top() - TITLE_H / 2.0;
    world.click(&ctx, &mut window, pos2(body.right() - 18.0 - 24.0 - 8.0 - 24.0 - 8.0 - 12.0, y));
    assert_eq!(window.browser.page(), &Page::Topic(10), "‹ goes back");
    assert_eq!(window.browser.can_go(), (false, true));
}
