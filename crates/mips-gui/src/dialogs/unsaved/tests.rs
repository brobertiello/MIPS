//! Tests of the unsaved-changes prompt: the texts for every command, saved
//! or never saved, with known or unknown edits; the bold file name; the
//! answers, Esc and the first focus; readability in three themes; glyphs.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::{self, audit};
use crate::settings::{Settings, ThemeChoice};
use eframe::egui::{Context, FontFamily, Pos2, RawInput, Rect};
use egui_kittest::kittest::Queryable;
use std::time::Duration;

fn cx(untitled: bool, edits: Option<u64>, saved_at: Option<SystemTime>, now: SystemTime) -> PromptCtx<'static> {
    let file_label = if untitled { "untitled.asm" } else { "fact.asm" };
    PromptCtx { file_label, untitled, edits, saved_at, now }
}

/// Every operation × saved / never saved × edits known / unknown (WN §7
/// table). Replaces `pending_op_verbs` (deliberately: the prompt no longer
/// uses the status-bar verb).
#[test]
fn prompt_texts_cover_every_command() {
    let now = SystemTime::now();
    let time = crate::clock::hh_mm(now).expect("a local clock");
    let lab2 = PendingOp::OpenPath(PathBuf::from("labs").join("lab2.asm"));
    let example = EXAMPLES.iter().position(|e| e.file_name == "factorial.asm").unwrap();
    let title = EXAMPLES[example].title;
    let keep = "If you don’t save, the edits are gone. Cancel (Esc) keeps fact.asm open.";
    let keep_untitled = "If you don’t save, the edits are gone. Cancel (Esc) keeps untitled.asm open. Saving asks \
                         for a file name first; cancelling that cancels the whole command.";
    let quit = "If you don’t save, the edits are gone — the draft isn’t brought back next time. Cancel (Esc) \
                keeps the window open.";
    // (op, sentence with 6 edits saved at `now`, sentence with unknown edits, consequence, primary)
    let rows: [(PendingOp, String, String, &str, &str); 5] = [
        (
            PendingOp::Exit,
            format!("You’re quitting MIPS/LAB. fact.asm has 6 unsaved edits since {time}."),
            "You’re quitting MIPS/LAB. fact.asm has unsaved changes.".into(),
            quit,
            "Save & quit",
        ),
        (
            PendingOp::New,
            "You’re starting a new program from the template. fact.asm has 6 unsaved edits.".into(),
            "You’re starting a new program from the template. fact.asm has unsaved changes.".into(),
            keep,
            "Save & start new",
        ),
        (
            PendingOp::Open,
            format!("You’re opening another file. fact.asm has 6 unsaved edits since {time}."),
            "You’re opening another file. fact.asm has unsaved changes.".into(),
            keep,
            "Save & open",
        ),
        (
            lab2.clone(),
            format!("You’re opening lab2.asm. fact.asm has 6 unsaved edits since {time}."),
            "You’re opening lab2.asm. fact.asm has unsaved changes.".into(),
            keep,
            "Save & open",
        ),
        (
            PendingOp::OpenExample(example),
            format!("You’re opening the example “{title}”. It replaces what’s in the editor."),
            format!("You’re opening the example “{title}”. It replaces what’s in the editor."),
            keep,
            "Save & open example",
        ),
    ];
    for (op, known, unknown, consequence, primary) in rows {
        let t = prompt_texts(&op, &cx(false, Some(6), Some(now), now));
        assert_eq!(t.title, "Save changes to fact.asm?", "{op:?}");
        assert_eq!(t.sentence, known, "{op:?}");
        assert_eq!(t.consequence, consequence, "{op:?}");
        assert_eq!(t.primary, primary, "{op:?}");
        let t = prompt_texts(&op, &cx(false, None, Some(now), now));
        assert_eq!(t.sentence, unknown, "{op:?}: unknown edits drop the count and the time");
        assert_eq!(t.primary, primary, "{op:?}");
        // Never saved: Save As first, and the primary says so.
        let t = prompt_texts(&op, &cx(true, Some(6), None, now));
        assert_eq!(t.title, "Save changes to untitled.asm?", "{op:?}");
        let quitting = op == PendingOp::Exit;
        assert_eq!(
            t.consequence,
            if quitting {
                format!("{quit} Saving asks for a file name first; cancelling that cancels the whole command.")
            } else {
                keep_untitled.to_string()
            },
            "{op:?}"
        );
        let verb = primary.strip_prefix("Save & ").unwrap();
        assert_eq!(t.primary, format!("Save as & {verb}…"), "{op:?}");
        assert!(!t.sentence.contains(" since "), "{op:?}: no save time without a save");
        let t = prompt_texts(&op, &cx(true, None, None, now));
        assert_eq!(t.primary, format!("Save as & {verb}…"), "{op:?}");
    }
    // The status bar still names the command (`app/mod.rs`).
    assert_eq!(PendingOp::Exit.verb(), "quitting");
    assert_eq!(lab2.verb(), "opening another file");
    assert_eq!(PendingOp::OpenExample(0).verb(), "opening the example");
    assert_eq!(PendingOp::New.verb(), "creating a new file");
}

#[test]
fn edit_counts_and_times_read_naturally() {
    let now = SystemTime::now();
    let exit = |edits, saved_at| prompt_texts(&PendingOp::Exit, &cx(false, edits, saved_at, now)).sentence;
    assert!(exit(Some(1), None).ends_with("fact.asm has 1 unsaved edit."));
    assert!(exit(Some(1_234), None).ends_with("fact.asm has 1,234 unsaved edits."));
    assert!(exit(Some(0), Some(now)).ends_with("fact.asm has unsaved changes."), "a zero count is not shown");
    // A save on another day names the day, not a time of day.
    let long_ago = now - Duration::from_secs(40 * 86_400);
    let label = crate::clock::day_label(long_ago, now).unwrap();
    assert!(exit(Some(2), Some(long_ago)).ends_with(&format!("fact.asm has 2 unsaved edits since {label}.")));
    // An unknown example index still reads as a sentence.
    let t = prompt_texts(&PendingOp::OpenExample(usize::MAX), &cx(false, Some(2), None, now));
    assert_eq!(t.sentence, "You’re opening an example. It replaces what’s in the editor.");
}

#[test]
fn the_opened_file_name_is_bold() {
    let now = SystemTime::now();
    let op = PendingOp::OpenPath(PathBuf::from("lab2.asm"));
    let t = prompt_texts(&op, &cx(false, Some(6), Some(now), now));
    let bold = sentence_bold(&op, &t).unwrap();
    assert_eq!(&t.sentence[bold], "lab2.asm");
    assert_eq!(sentence_bold(&PendingOp::Exit, &prompt_texts(&PendingOp::Exit, &cx(false, None, None, now))), None);
}

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1440.0, 900.0) };

/// A harness that shows the prompt for `op` and keeps the choices.
fn harness(op: PendingOp, untitled: bool) -> egui_kittest::Harness<'static, Vec<PromptChoice>> {
    egui_kittest::Harness::builder().with_size(SCREEN.size()).build_ui_state(
        move |ui, choices: &mut Vec<PromptChoice>| {
            let now = SystemTime::now();
            if let Some(c) = unsaved_prompt(ui.ctx(), &op, &cx(untitled, Some(6), Some(now), now)) {
                choices.push(c);
            }
        },
        Vec::new(),
    )
}

#[test]
fn buttons_and_escape_answer_the_prompt() {
    for (label, want) in
        [("Save & quit", PromptChoice::Save), (DONT_SAVE, PromptChoice::Discard), ("Cancel", PromptChoice::Cancel)]
    {
        let mut h = harness(PendingOp::Exit, false);
        h.run();
        h.get_by_label(label).click();
        h.run();
        assert_eq!(h.state(), &vec![want], "{label}");
    }
    let mut h = harness(PendingOp::New, true);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state(), &vec![PromptChoice::Cancel]);
}

/// Focus starts on the primary; Enter activates it.
#[test]
fn focus_starts_on_the_primary() {
    let mut h = harness(PendingOp::OpenPath(PathBuf::from("lab2.asm")), false);
    h.run();
    assert!(h.get_by_label("Save & open").is_focused());
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state(), &vec![PromptChoice::Save]);
}

/// A context in `theme` with the app's fonts, after one pass.
fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    let d = Settings::default();
    appearance::apply(&ctx, StyleKey { theme, body: d.font_size, mono: d.code_font_size });
    let mut out = ctx.run_ui(RawInput::default(), |_| {});
    out.textures_delta.clear();
    ctx
}

/// Every variant passes the readability audit in three themes (PLAN §0 rule 12).
#[test]
fn the_prompt_is_readable_in_three_themes() {
    let now = SystemTime::now();
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let ctx = themed(theme);
        for op in [PendingOp::Exit, PendingOp::New, PendingOp::OpenPath("lab2.asm".into()), PendingOp::OpenExample(0)] {
            for untitled in [false, true] {
                let prompt = cx(untitled, Some(6), Some(now), now);
                let mut out = None;
                for _ in 0..3 {
                    // A quarter second apart, past the modal's fade-in.
                    let time = ctx.input(|i| i.time) + 0.25;
                    let input = RawInput { screen_rect: Some(SCREEN), time: Some(time), ..Default::default() };
                    let mut o = ctx.run_ui(input, |ui| assert_eq!(unsaved_prompt(ui.ctx(), &op, &prompt), None));
                    o.textures_delta.clear();
                    out = Some(o);
                }
                audit::assert_readable(&ctx, &out.unwrap());
            }
        }
    }
}

/// The prompt's strings use glyphs the fonts have (curly quotes and
/// apostrophes, the dash, the ellipsis).
#[test]
fn prompt_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let now = SystemTime::now();
    let mut strings = vec![DONT_SAVE.to_string()];
    for op in [PendingOp::Exit, PendingOp::New, PendingOp::Open, PendingOp::OpenExample(0)] {
        for untitled in [false, true] {
            let t = prompt_texts(&op, &cx(untitled, Some(6), Some(now), now));
            strings.extend([t.title, t.sentence, t.consequence, t.primary]);
        }
    }
    for s in &strings {
        assert!(crate::wb::text::missing_glyphs(&ctx, &FontFamily::Proportional, s).is_empty(), "{s}");
    }
}
