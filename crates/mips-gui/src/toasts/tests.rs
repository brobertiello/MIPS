//! The toast layer: placement, every kind in three themes (readability
//! audit), clicks, hover pause, glyphs; and the shots of WinToasts and
//! WinWelcome (PLAN §0 rule 14).

use super::*;
use crate::appearance::{self, StyleKey};
use crate::notify::{MAX_CARDS, NoticeBuilder, Ttl, UndoToken};
use crate::panels::testing::{self, audit};
use crate::settings::ThemeChoice;
use crate::workbench::Stage;
use eframe::egui::{Event, FontFamily, PointerButton, Pos2, RawInput};

const SCREEN: Vec2 = vec2(1440.0, 900.0);

/// The Run stage's workspace on a 1440 × 900 window: under the 56 px header,
/// above the 30 px history bar and the 34 px status bar.
fn run_anchor() -> ToastAnchor {
    ToastAnchor { workspace: Rect::from_min_max(pos2(0.0, 56.0), pos2(1440.0, 836.0)), bottom_chrome: 64.0, gap: 12.0 }
}

/// A context in a theme at the default text sizes, after one pass.
fn ctx_in(theme: ThemeChoice) -> egui::Context {
    let ctx = egui::Context::default();
    testing::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
    ctx
}

/// Run one frame at `time` that shows the toasts.
fn frame(
    ctx: &egui::Context,
    n: &mut Notifier,
    anchor: ToastAnchor,
    time: f64,
    events: Vec<Event>,
) -> egui::FullOutput {
    let raw = RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SCREEN)),
        time: Some(time),
        events,
        ..Default::default()
    };
    let mut out = ctx.run_ui(raw, |ui| show(ui.ctx(), n, anchor, time));
    out.textures_delta.clear();
    out
}

fn stack_rect(ctx: &egui::Context) -> Rect {
    ctx.memory(|m| m.area_rect(layer_id())).expect("the toast layer was shown")
}

fn every_kind() -> [Vec<NoticeBuilder>; 2] {
    let undo = NoticeAction::Undo(UndoToken::Breakpoints(Box::default()));
    let detail = "Restored your unsaved draft of fact.asm from 10:41 (the ● means it isn’t saved yet).";
    let name = detail.find("fact.asm").expect("the name");
    [
        vec![
            NoticeBuilder::new(NoticeKind::Info, "Paused at breakpoint").detail("fact.asm line 34 · hit 3 times"),
            NoticeBuilder::new(NoticeKind::Success, "Exported fact_text.hex").detail("342 bytes"),
            NoticeBuilder::new(NoticeKind::Warning, "Nothing to export yet:")
                .detail("assemble (F3) and run the program first."),
        ],
        vec![
            NoticeBuilder::new(NoticeKind::Error, "Assembly failed: 3 errors")
                .detail("(see Messages)")
                .action(NoticeAction::OpenMessages),
            NoticeBuilder::new(NoticeKind::Info, "Removed 4 breakpoints").action(undo),
            NoticeBuilder::new(NoticeKind::Info, "")
                .detail(detail)
                .bold(name..name + "fact.asm".len())
                .icon(Icon::Refresh)
                .action(NoticeAction::Dismiss),
        ],
    ]
}

/// Every kind, in Light, Dark and Phosphor: the cards sit bottom-right over
/// the workspace, newest at the bottom, and every painted text is readable.
#[test]
fn every_kind_renders_readably_in_three_themes() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        for set in every_kind() {
            let ctx = ctx_in(theme);
            let mut n = Notifier::default();
            let ids: Vec<u64> = set.into_iter().map(|b| n.push(0.0, b.toast())).collect();
            frame(&ctx, &mut n, run_anchor(), 1.0, Vec::new());
            let out = frame(&ctx, &mut n, run_anchor(), 1.0, Vec::new());
            audit::assert_readable(&ctx, &out);
            assert_eq!(n.toasts().len(), 3, "{theme:?}");
            let stack = stack_rect(&ctx);
            let anchor = run_anchor();
            assert!((stack.right() - (anchor.workspace.right() - RIGHT)).abs() < 0.5, "{theme:?}: {stack:?}");
            assert!((stack.bottom() - (anchor.workspace.bottom() - anchor.gap)).abs() < 0.5, "{theme:?}: {stack:?}");
            assert!(stack.top() > anchor.workspace.top(), "never over the header");
            let width = CARD_W * 14.0 / text::MOCK_BODY_PX;
            assert!((stack.width() - width.round()).abs() < 0.5, "380 board px of text: {stack:?}");
            // Newest at the bottom.
            let tops: Vec<f32> = ids
                .iter()
                .map(|&id| {
                    let close = ctx.read_response(card_id(id).with("close"));
                    let action = ctx.read_response(card_id(id).with("action"));
                    close.or(action).map_or(f32::NAN, |r| r.rect.top())
                })
                .collect();
            assert!(tops.windows(2).all(|w| w[0] < w[1]), "{theme:?}: {tops:?}");
        }
    }
}

#[test]
fn looks_follow_the_kind_table() {
    for p in [crate::theme::LIGHT, crate::theme::DARK, crate::theme::PHOSPHOR] {
        let info = look(&p, NoticeKind::Info, false);
        assert_eq!(
            (info.fill, info.text, info.disc.0, info.disc.2),
            (p.status_bg, p.status_fg, p.status_info, p.status_bg)
        );
        let ok = look(&p, NoticeKind::Success, false);
        assert_eq!((ok.fill, ok.border, ok.text, ok.disc.1, ok.close), (p.panel, p.ok, p.ink, Icon::Check, p.muted));
        let warn = look(&p, NoticeKind::Warning, false);
        assert_eq!((warn.fill, warn.border, warn.disc.1), (p.panel, p.warn, Icon::Warn));
        let err = look(&p, NoticeKind::Error, false);
        assert_eq!((err.fill, err.border, err.text, err.action), (p.error_bg, p.error, p.error_ink, p.error));
        assert_eq!(err.disc, (p.error, Icon::Cross, p.on_accent));
        let undo = look(&p, NoticeKind::Info, true);
        assert_eq!(
            (undo.fill, undo.disc.1, undo.action, undo.close),
            (p.status_bg, Icon::UndoRound, p.status_info, p.status_info)
        );
    }
}

#[test]
fn width_shrinks_to_leave_room_in_a_narrow_workspace() {
    let ctx = ctx_in(ThemeChoice::Light);
    let mut n = Notifier::default();
    n.push(0.0, NoticeBuilder::new(NoticeKind::Success, "Saved fact.asm").toast());
    let anchor = ToastAnchor { workspace: Rect::from_min_size(pos2(0.0, 56.0), vec2(300.0, 500.0)), ..run_anchor() };
    frame(&ctx, &mut n, anchor, 1.0, Vec::new());
    frame(&ctx, &mut n, anchor, 1.0, Vec::new());
    assert!((stack_rect(&ctx).width() - (300.0 - SIDE_ROOM)).abs() < 0.5, "{:?}", stack_rect(&ctx));
}

fn click(pos: Pos2) -> [Vec<Event>; 2] {
    let button =
        |pressed| Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
    [vec![Event::PointerMoved(pos), button(true)], vec![button(false)]]
}

#[test]
fn the_close_button_dismisses_and_the_action_triggers() {
    let ctx = ctx_in(ThemeChoice::Light);
    let mut n = Notifier::default();
    let keep = n.push(0.0, NoticeBuilder::new(NoticeKind::Success, "Saved fact.asm").toast());
    let err = n.push(
        0.0,
        NoticeBuilder::new(NoticeKind::Error, "Save failed")
            .detail("(see Messages)")
            .toast()
            .action(NoticeAction::OpenMessages),
    );
    frame(&ctx, &mut n, run_anchor(), 1.0, Vec::new());
    frame(&ctx, &mut n, run_anchor(), 1.0, Vec::new());
    let action = ctx.read_response(card_id(err).with("action")).expect("the link").rect.center();
    for (i, events) in click(action).into_iter().enumerate() {
        frame(&ctx, &mut n, run_anchor(), 1.1 + i as f64 * 0.05, events);
    }
    assert!(matches!(n.take_triggered().as_slice(), [NoticeAction::OpenMessages]));
    assert_eq!(n.toasts().iter().map(|c| c.id).collect::<Vec<_>>(), vec![keep], "the action dismisses its card");
    // Responses are read from the pass before the last one: let the stack settle.
    frame(&ctx, &mut n, run_anchor(), 1.2, Vec::new());
    frame(&ctx, &mut n, run_anchor(), 1.2, Vec::new());
    let close = ctx.read_response(card_id(keep).with("close")).expect("the ✕").rect.center();
    for (i, events) in click(close).into_iter().enumerate() {
        frame(&ctx, &mut n, run_anchor(), 1.3 + i as f64 * 0.05, events);
    }
    assert!(n.toasts().is_empty());
    assert!(n.take_triggered().is_empty(), "✕ runs no action");
}

/// The session-restore style: a bare icon, a Dismiss link and no ✕.
#[test]
fn restore_cards_close_with_their_link() {
    let ctx = ctx_in(ThemeChoice::Light);
    let mut n = Notifier::default();
    let id = n.push(
        0.0,
        NoticeBuilder::new(NoticeKind::Info, "")
            .detail("Restored your draft.")
            .icon(Icon::Refresh)
            .toast()
            .action(NoticeAction::Dismiss),
    );
    frame(&ctx, &mut n, run_anchor(), 1.0, Vec::new());
    frame(&ctx, &mut n, run_anchor(), 1.0, Vec::new());
    assert!(ctx.read_response(card_id(id).with("close")).is_none(), "no ✕");
    let link = ctx.read_response(card_id(id).with("action")).expect("Dismiss").rect.center();
    for (i, events) in click(link).into_iter().enumerate() {
        frame(&ctx, &mut n, run_anchor(), 1.1 + i as f64 * 0.05, events);
    }
    assert!(n.toasts().is_empty());
}

#[test]
fn hovering_a_card_pauses_it() {
    let ctx = ctx_in(ThemeChoice::Dark);
    let mut n = Notifier::default();
    let id = n.push(0.0, NoticeBuilder::new(NoticeKind::Info, "Reset").toast());
    frame(&ctx, &mut n, run_anchor(), 0.5, Vec::new());
    frame(&ctx, &mut n, run_anchor(), 1.0, Vec::new());
    let inside = stack_rect(&ctx).center();
    frame(&ctx, &mut n, run_anchor(), 1.0, vec![Event::PointerMoved(inside)]);
    assert_eq!(n.hovered(), Some(id));
    // The shell ticks before drawing, without knowing the pointer: still paused.
    n.tick(20.0, None);
    frame(&ctx, &mut n, run_anchor(), 20.0, Vec::new());
    assert_eq!(n.toasts().len(), 1, "paused while hovered");
    frame(&ctx, &mut n, run_anchor(), 20.0, vec![Event::PointerMoved(pos2(10.0, 10.0))]);
    assert_eq!(n.hovered(), None);
    frame(&ctx, &mut n, run_anchor(), 24.9, Vec::new());
    assert_eq!(n.toasts().len(), 1);
    frame(&ctx, &mut n, run_anchor(), 25.1, Vec::new());
    assert!(n.toasts().is_empty(), "the remaining 5 s ran once the pointer left");
}

#[test]
fn bold_ranges_are_clipped_and_merged() {
    let d = "Couldn’t reopen D:\\lab2.asm now";
    assert_eq!(bold_ranges(d, &[7..9, 100..200, 3..3]), Vec::<Range<usize>>::new(), "inside ’ or out of range");
    let at = d.find("D:").unwrap();
    assert_eq!(bold_ranges(d, &[at + 3..at + 10, at..at + 4]), vec![at..at + 10]);
}

/// Every label the cards paint renders in the sans families (PLAN §0 rule 5);
/// the ● of the restore text is painted as an icon.
#[test]
fn card_texts_render() {
    let ctx = ctx_in(ThemeChoice::Light);
    let labels = ["Open Messages", "Undo", "Dismiss", "Assemble", "Show", "Go to console"];
    let specimen = "fact.asm line 34 · hit 3 times — it isn’t saved yet (see Messages)";
    for family in [FontFamily::Proportional, text::family(&ctx, false, Weight::Bold)] {
        for t in labels.iter().chain([&specimen]) {
            assert!(text::missing_glyphs(&ctx, &family, t).is_empty(), "{t:?} in {family:?}");
        }
    }
    let format = text::format_with(text::font_ctx(&ctx, TypeRole::Body), TypeRole::Body, Color32::BLACK);
    let laid = text::layout_glyphs(&ctx, &[("the ● means", format)], TextWrapping::no_max_width());
    assert_eq!(laid.icons.iter().map(|i| i.1).collect::<Vec<_>>(), vec![Icon::Dot]);
}

// ---------------------------------------------------------------- shots

/// Push notices whose timers started `age` seconds before the app's clock.
fn push_aged(app: &mut crate::app::MipsApp, builders: Vec<NoticeBuilder>, age: f64) {
    let now = app.shell.notifier.last_tick().unwrap_or(0.0);
    for b in builders {
        app.shell.notifier.push(now - age, b.toast());
    }
}

/// Save the window and the bottom-right corner where the cards sit.
fn save(shot: &mut crate::shots::Shot, name: &str) {
    let dir = crate::shots::out_dir("notify");
    shot.save(dir.join(format!("{name}_full.png")));
    let image = shot.image();
    let (w, h) = (image.width(), image.height());
    let crop = image::imageops::crop_imm(&image, w - 520, h - 420, 520, 420).to_image();
    let path = dir.join(format!("{name}.png"));
    crop.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
}

/// The factorial example stepped 52 times, in Run (the WinToasts backdrop).
fn run_backdrop(theme: ThemeChoice) -> crate::shots::Shot {
    let mut shot = crate::shots::Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(theme))
        .example("factorial.asm")
        .key(egui::Key::F3, egui::Modifiers::NONE);
    for _ in 0..52 {
        shot.key(egui::Key::F7, egui::Modifiers::NONE);
    }
    shot.app(|app| {
        app.workbench.switch(Stage::Run);
        app.shell.notifier = Notifier::default();
    });
    shot
}

/// 5-windows/WinToasts.png: the live pair (Exported + an Undo card with its
/// bar about 62 % full) in Run, in Light (the board), Dark and Phosphor.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_notify_ --test-threads=1`"]
fn shots_notify_toasts() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        let mut shot = run_backdrop(theme);
        shot.app(|app| {
            let ok = NoticeBuilder::new(NoticeKind::Success, "Exported fact_text.hex")
                .detail("342 bytes")
                .ttl(Ttl::Secs(1e9));
            push_aged(app, vec![ok], 1.0);
            let undo = NoticeAction::Undo(UndoToken::Breakpoints(Box::default()));
            let removed = NoticeBuilder::new(NoticeKind::Info, "Removed 4 breakpoints").action(undo);
            push_aged(app, vec![removed], 3.3);
        });
        shot.app(|app| assert_eq!(app.shell.notifier.toasts().len(), 2));
        save(&mut shot, &format!("toasts_{name}"));
    }
}

/// Every kind (two stacks of three) in Run, in the three themes.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_notify_ --test-threads=1`"]
fn shots_notify_kinds() {
    for (theme, name) in
        [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark"), (ThemeChoice::Phosphor, "phosphor")]
    {
        for (i, set) in every_kind().into_iter().enumerate() {
            let mut shot = run_backdrop(theme);
            let set: Vec<NoticeBuilder> = set.into_iter().map(|b| b.ttl(Ttl::Secs(1e9))).collect();
            shot.app(|app| push_aged(app, set, 1.0));
            shot.app(|app| assert_eq!(app.shell.notifier.toasts().len(), 3));
            save(&mut shot, &format!("kinds{}_{name}", i + 1));
        }
    }
}

/// 5-windows/WinWelcome.png: the session-restore cards over Write with the
/// Welcome window open.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_notify_ --test-threads=1`"]
fn shots_notify_restore() {
    let mut shot = crate::shots::Shot::new(1440.0, 900.0);
    shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light)).example("factorial.asm");
    shot.app(|app| {
        app.shell.windows.show_welcome = true;
        app.shell.notifier = Notifier::default();
        let path = "D:\\USB\\old_labs\\lab2.asm";
        let reopen = format!("Couldn’t reopen {path} — it was removed from Recent.");
        let at = reopen.find(path).expect("the path");
        let warn = NoticeBuilder::new(NoticeKind::Warning, "")
            .detail(reopen.clone())
            .bold(at..at + path.len())
            .icon(Icon::Warn)
            .ttl(Ttl::Secs(1e9));
        let draft = "Restored your unsaved draft of fact.asm from 10:41 (the ● means it isn’t saved yet).";
        let at = draft.find("fact.asm").expect("the name");
        let restored = NoticeBuilder::new(NoticeKind::Info, "")
            .detail(draft)
            .bold(at..at + "fact.asm".len())
            .icon(Icon::Refresh)
            .action(NoticeAction::Dismiss)
            .ttl(Ttl::Secs(1e9));
        push_aged(app, vec![warn, restored], 1.0);
    });
    save(&mut shot, "restore_light");
}

/// The real flows (acceptance): an automatic assembly failure in Write gives
/// one sticky Error card with Open Messages (its plain note folded in, R29);
/// opening an example dismisses it (R44) and the Run cards stack, at most three.
#[test]
#[ignore = "renders with wgpu; run with `cargo test -p mips-gui --lib -- --ignored shots_notify_ --test-threads=1`"]
fn shots_notify_flow() {
    let mut shot = crate::shots::Shot::new(1440.0, 900.0);
    shot.app(|app| {
        app.settings.set_theme_choice(ThemeChoice::Light);
        app.doc = crate::document::Document::new("main:   addi $t0, $t0\n".to_string(), None);
        app.shell.notifier = Notifier::default();
    });
    shot.key(egui::Key::F7, egui::Modifiers::NONE);
    shot.app(|app| {
        assert_eq!(app.workbench.stage, Stage::Write);
        let cards = app.shell.notifier.toasts();
        assert_eq!(cards.len(), 1, "one card for the failure");
        assert_eq!((cards[0].kind, cards[0].title.as_str()), (NoticeKind::Error, "Assembly failed: 1 error"));
        assert!(matches!(cards[0].action, Some(NoticeAction::OpenMessages)));
    });
    save(&mut shot, "flow_error");
    shot.example("factorial.asm").key(egui::Key::F3, egui::Modifiers::NONE);
    for _ in 0..3 {
        shot.key(egui::Key::F7, egui::Modifiers::NONE);
    }
    shot.key(egui::Key::F12, egui::Modifiers::NONE);
    shot.app(|app| {
        let cards = app.shell.notifier.toasts();
        assert!(cards.len() <= MAX_CARDS);
        assert!(cards.iter().all(|c| c.kind != NoticeKind::Error), "another document dismisses the error (R44)");
        assert_eq!(cards.last().map(|c| c.title.as_str()), Some("Reset"));
    });
    save(&mut shot, "flow_reset");
}
