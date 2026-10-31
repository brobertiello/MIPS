//! Tests of the syscall dialogs: titles, tags, legends, Escape answers, the
//! input hints and their status prediction, the answers given through the
//! buttons and keys, the layer above the toasts, readability in three themes
//! and glyphs.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::panels::testing::{self, audit};
use crate::settings::{Settings, ThemeChoice};
use eframe::egui::{Context, FontFamily, FullOutput, Pos2, RawInput, Rect};
use egui_kittest::kittest::Queryable;

fn msg(s: &str) -> String {
    s.to_string()
}

/// One request of every kind (the messages in all five kinds).
fn every_request() -> Vec<IoRequest> {
    let mut all = vec![
        IoRequest::Confirm { message: msg("Save your high score?") },
        IoRequest::InputInt { message: msg("n =") },
        IoRequest::InputFloat { message: msg("x =") },
        IoRequest::InputDouble { message: msg("y =") },
        IoRequest::InputString { message: msg("Enter your name:"), max_len: 20 },
        IoRequest::MessageValue { message: msg("Your score: "), value: msg("42") },
    ];
    for kind in
        [MessageKind::Error, MessageKind::Information, MessageKind::Warning, MessageKind::Question, MessageKind::Plain]
    {
        all.push(IoRequest::Message { message: msg("Done."), kind });
    }
    all
}

#[test]
fn titles_and_escape() {
    // Deliberately updated (WN §8): the titles name the kind of request, the tag names the syscall.
    let confirm = IoRequest::Confirm { message: msg("Sure?") };
    assert_eq!(dialog_title(&confirm), "Program question");
    assert_eq!(dialog_tag(&confirm, None), "syscall 50 · ConfirmDialog");
    assert_eq!(escape_response(&confirm), Some(DialogResponse::Confirm(ConfirmChoice::Cancel)));
    let input = IoRequest::InputString { message: msg("Name"), max_len: 10 };
    assert_eq!(dialog_title(&input), "Program input");
    assert_eq!(dialog_tag(&input, Some(54)), "syscall 54 · InputDialogString");
    assert_eq!(escape_response(&input), Some(DialogResponse::Input(None)));
    for (req, tag) in [
        (IoRequest::InputInt { message: msg("n") }, "syscall 51 · InputDialogInt"),
        (IoRequest::InputFloat { message: msg("x") }, "syscall 52 · InputDialogFloat"),
        (IoRequest::InputDouble { message: msg("x") }, "syscall 53 · InputDialogDouble"),
    ] {
        assert_eq!(dialog_title(&req), "Program input");
        assert_eq!(dialog_tag(&req, None), tag);
    }
    let m = IoRequest::Message { message: msg("Hi"), kind: MessageKind::Information };
    assert_eq!(dialog_title(&m), "Program message");
    assert_eq!(dialog_tag(&m, Some(55)), "syscall 55 · MessageDialog");
    assert_eq!(escape_response(&m), Some(DialogResponse::Ack));
    assert_eq!(escape_response(&IoRequest::ReadInt), None);
    assert_eq!(dialog_tag(&IoRequest::ReadInt, Some(5)), "");
    let value = IoRequest::MessageValue { message: msg("x"), value: msg("1") };
    assert_eq!(dialog_title(&value), "Program message");
    assert_eq!(escape_response(&value), Some(DialogResponse::Ack));
}

/// `$v0` names the service when it lies in the request's range; otherwise
/// the request's default (WN §8).
#[test]
fn tags_read_the_service_from_v0() {
    let value = IoRequest::MessageValue { message: msg("x"), value: msg("1") };
    for (n, name) in [(56, "MessageDialogInt"), (57, "MessageDialogFloat"), (58, "MessageDialogDouble")] {
        assert_eq!(dialog_tag(&value, Some(n)), format!("syscall {n} · {name}"));
    }
    assert_eq!(dialog_tag(&value, Some(59)), "syscall 59 · MessageDialogString");
    assert_eq!(dialog_tag(&value, None), "syscalls 56–59 · MessageDialog");
    assert_eq!(dialog_tag(&value, Some(10)), "syscalls 56–59 · MessageDialog");
    let confirm = IoRequest::Confirm { message: msg("?") };
    assert_eq!(dialog_service(&confirm, Some(54)), Some(50), "out of range: the default");
    assert_eq!(dialog_service(&IoRequest::InputInt { message: msg("n") }, Some(51)), Some(51));
    assert_eq!(dialog_service(&IoRequest::ReadString { max_len: 4 }, Some(8)), None);
}

#[test]
fn legends_follow_the_service() {
    let value = IoRequest::MessageValue { message: msg("x"), value: msg("1") };
    assert_eq!(dialog_legend(&value, Some(56)), "message + the integer in $a1");
    assert_eq!(dialog_legend(&value, Some(57)), "message + the float in $f12");
    assert_eq!(dialog_legend(&value, Some(58)), "message + the double in $f12");
    assert_eq!(dialog_legend(&value, Some(59)), "message + the string at $a1");
    assert_eq!(dialog_legend(&IoRequest::Confirm { message: msg("?") }, Some(50)), "$a0 ← 0 Yes · 1 No · 2 Cancel");
    assert!(dialog_legend(&IoRequest::InputInt { message: msg("n") }, Some(51)).starts_with("$a0 ← the number"));
    assert!(dialog_legend(&IoRequest::InputFloat { message: msg("n") }, Some(52)).starts_with("$f0 ← the number"));
    assert_eq!(
        dialog_legend(&IoRequest::InputString { message: msg("s"), max_len: 4 }, Some(54)),
        "$a1 ← 0 OK · -2 Cancel · -3 empty · -4 cut short"
    );
    let m = IoRequest::Message { message: msg("m"), kind: MessageKind::Plain };
    assert!(dialog_legend(&m, Some(55)).starts_with("$a1 picks the icon"));
}

/// The `$a1` status the input-dialog syscall `service` (51-54, with a
/// 4-byte buffer for 54) really returns when the user types `text`.
fn syscall_status(service: u32, text: &str) -> i32 {
    use mips_core::{AsmOptions, Machine, MachineConfig, RunOutcome};
    let src = format!(
        ".data\nbuf: .space 8\nmsg: .asciiz \"?\"\n.text\nmain: la $a0, msg\n la $a1, buf\n li $a2, 4\n \
         li $v0, {service}\n syscall\n li $v0, 10\n syscall\n"
    );
    let program = mips_core::assemble(&src, &AsmOptions::default()).expect("test program assembles");
    let mut m = Machine::new(MachineConfig::default());
    m.load(std::sync::Arc::new(program));
    assert_eq!(m.run(100), RunOutcome::NeedsInput);
    m.respond_dialog(DialogResponse::Input(Some(text.to_string())));
    m.step();
    m.cpu.reg(5) as i32
}

/// The status a hint announces (`None`: not an input dialog, status 0).
fn hinted_status(req: &IoRequest, text: &str) -> i32 {
    input_hint(req, text).map_or(0, |h| h.status)
}

#[test]
fn hints_predict_the_status_the_syscall_returns() {
    let samples = [
        "",
        " ",
        "42",
        " -7 ",
        "+7",
        "0x1F",
        "-0x10",
        "0x+5",
        "0xffffffff",
        "2147483648",
        "12a",
        "1.5",
        "1.5f",
        "2d",
        "-2.5e-3",
        "NaN",
        "Infinity",
        "one",
        "abc",
        "abcd",
        "héllo",
        "€",
    ];
    let requests = [
        (51, IoRequest::InputInt { message: msg("n") }),
        (52, IoRequest::InputFloat { message: msg("x") }),
        (53, IoRequest::InputDouble { message: msg("x") }),
        (54, IoRequest::InputString { message: msg("s"), max_len: 4 }),
    ];
    for (service, req) in &requests {
        for text in samples {
            assert_eq!(hinted_status(req, text), syscall_status(*service, text), "syscall {service}, {text:?}");
            // Typing first changes the sentence, never the status.
            assert_eq!(input_hint_after(req, text, true).map(|h| h.status), input_hint(req, text).map(|h| h.status));
        }
    }
}

#[test]
fn hints_explain_status_codes() {
    // Deliberately updated (WN §8): the hint is a status and a sentence.
    let int = IoRequest::InputInt { message: msg("n") };
    let empty = input_hint(&int, "").unwrap();
    assert_eq!((empty.status, empty.problem), (-3, false), "nothing typed yet is advice");
    assert_eq!(empty.sentence, "Nothing typed yet: the program would get −3 (empty).");
    let emptied = input_hint_after(&int, "", true).unwrap();
    assert_eq!((emptied.status, emptied.problem, emptied.sentence.as_str()), (-3, true, "Empty: the program gets −3."));
    let bad = input_hint(&int, "abc").unwrap();
    assert_eq!((bad.status, bad.problem), (-1, true));
    assert!(bad.sentence.starts_with("Not a whole number in decimal"));
    let ok = input_hint(&int, "12").unwrap();
    assert_eq!((ok.status, ok.problem, ok.sentence.as_str()), (0, false, "Enter or OK sends it to the program."));
    let f = IoRequest::InputFloat { message: msg("x") };
    assert_eq!(input_hint(&f, "1.5").unwrap().status, 0);
    assert_eq!(input_hint(&f, "one").unwrap(), InputHint::new(-1, "Not a valid number.", true));
    let s = IoRequest::InputString { message: msg("name"), max_len: 4 };
    assert_eq!(input_hint(&s, "abc").unwrap().status, 0);
    let long = input_hint(&s, "abcd").unwrap();
    assert_eq!(long.status, -4);
    assert_eq!(long.sentence, "4 characters, but the buffer holds 3 (+ NUL). The end will be cut.");
    // Each character is one Latin-1 byte: "héé" fits in 3 bytes.
    assert_eq!(input_hint(&s, "héé").unwrap().status, 0);
    assert!(input_hint(&s, "héél").unwrap().sentence.contains("holds 3 (+ NUL)"));
    let euro = input_hint(&s, "€€€€").unwrap();
    assert!(euro.sentence.ends_with("The end will be cut. A character beyond Latin-1, such as €, is stored as ?."));
    // The board's example: 21 characters in a 20-byte buffer.
    let board = IoRequest::InputString { message: msg("Enter your name:"), max_len: 20 };
    assert_eq!(
        input_hint(&board, "Ana María Gómez-López").unwrap().sentence,
        "21 characters, but the buffer holds 19 (+ NUL). The end will be cut."
    );
    assert_eq!(input_hint(&s, "").unwrap().status, -3);
    // The dialog takes decimal only, as MARS (Java's Integer.parseInt) does.
    assert_eq!(input_hint(&int, "-0x10").unwrap().status, -1);
    assert!(input_hint(&int, " 42 ").unwrap().sentence.contains("no spaces or 0x"));
    assert_eq!(input_hint(&int, "-7").unwrap().status, 0);
    assert_eq!(input_hint(&int, "0x+5").unwrap().status, -1);
    assert_eq!(input_hint(&f, "1.5f").unwrap().status, 0);
    assert_eq!(input_hint(&IoRequest::Confirm { message: msg("?") }, ""), None);
    assert_eq!(input_hint(&IoRequest::Message { message: msg("?"), kind: MessageKind::Plain }, "x"), None);
}

#[test]
fn message_kinds_have_labels_and_icons() {
    // Deliberately updated: the kinds are icon discs now (WN §8); the Welcome check moved to DIALOGS-B.
    assert_eq!(message_kind_label(MessageKind::Warning), "Warning");
    assert_eq!(message_kind_label(MessageKind::Plain), "Message");
    let icon = |kind| dialog_icon(&IoRequest::Message { message: msg("m"), kind }).map(|(t, i, _)| (t, i));
    assert_eq!(icon(MessageKind::Error), Some((Tone::Error, Icon::Cross)));
    assert_eq!(icon(MessageKind::Information), Some((Tone::Ok, Icon::Info)));
    assert_eq!(icon(MessageKind::Warning), Some((Tone::Warn, Icon::Warn)));
    assert_eq!(icon(MessageKind::Question), Some((Tone::Accent, Icon::Question)));
    assert_eq!(icon(MessageKind::Plain), None);
    let confirm = dialog_icon(&IoRequest::Confirm { message: msg("?") }).map(|(t, i, _)| (t, i));
    assert_eq!(confirm, Some((Tone::Accent, Icon::Question)));
    let input = dialog_icon(&IoRequest::InputInt { message: msg("n") }).map(|(t, i, _)| (t, i));
    assert_eq!(input, Some((Tone::Accent, Icon::Pencil)));
    let value = dialog_icon(&IoRequest::MessageValue { message: msg("m"), value: msg("1") }).map(|(t, i, _)| (t, i));
    assert_eq!(value, Some((Tone::Ok, Icon::Info)));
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

const SCREEN: Rect = Rect { min: Pos2::ZERO, max: Pos2::new(1440.0, 900.0) };

/// One frame of the dialog for `req` with these events.
fn frame(
    ctx: &Context,
    dialog: &mut SyscallDialog,
    req: &IoRequest,
    events: Vec<egui::Event>,
) -> (FullOutput, Option<DialogResponse>) {
    // Each frame a quarter second later, past the modal's fade-in.
    let time = ctx.input(|i| i.time) + 0.25;
    let input = RawInput { screen_rect: Some(SCREEN), time: Some(time), events, ..Default::default() };
    let mut answer = None;
    let mut out = ctx.run_ui(input, |ui| answer = dialog.show_with(ui.ctx(), req, Some(0)));
    out.textures_delta.clear();
    (out, answer)
}

/// Every kind of dialog, with typed text in each input dialog, passes the
/// readability audit in Light, Dark and Phosphor (PLAN §0 rule 12).
#[test]
fn every_dialog_is_readable_in_three_themes() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let ctx = themed(theme);
        for req in every_request() {
            for typed in ["", "Ana María Gómez-López", "12"] {
                if !typed.is_empty() && dialog_service(&req, None).is_none_or(|n| !(51..=54).contains(&n)) {
                    continue;
                }
                let mut dialog = SyscallDialog::default();
                for _ in 0..2 {
                    frame(&ctx, &mut dialog, &req, vec![]);
                }
                if !typed.is_empty() {
                    frame(&ctx, &mut dialog, &req, vec![egui::Event::Text(typed.to_string())]);
                }
                let (out, answer) = frame(&ctx, &mut dialog, &req, vec![]);
                assert_eq!(answer, None);
                audit::assert_readable(&ctx, &out);
            }
        }
    }
}

/// The dialog lives on a layer above the toasts (`Order::Foreground`, R43)
/// and opens inside the workspace, below the header (R25).
#[test]
fn the_dialog_draws_above_the_toasts_below_the_header() {
    let ctx = themed(ThemeChoice::Light);
    let req = IoRequest::InputString { message: msg("Enter your name:"), max_len: 20 };
    let mut rect = Rect::NOTHING;
    for _ in 0..3 {
        let input = RawInput { screen_rect: Some(SCREEN), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            let shown = shell::show(
                ui.ctx(),
                DialogSpec {
                    id: Id::new("mips-syscall-dialog"),
                    width: SYSCALL_DIALOG_W,
                    scrim: Scrim::Strong,
                    caption: Some(CAPTION),
                    title: dialog_title(&req),
                    title_role: TypeRole::DialogTitle,
                    tag: None,
                    title_pad: vec2(16.0, 10.0),
                },
                |_, _| (),
            );
            rect = shown.rect;
        });
        out.textures_delta.clear();
    }
    assert!(shell::MODAL_ORDER > egui::Order::Foreground);
    let layer = egui::LayerId::new(shell::MODAL_ORDER, Id::new("mips-syscall-dialog"));
    assert!(ctx.memory(|m| m.areas().visible_last_frame(&layer)));
    assert!(rect.top() > 56.0 + shell::CAPTION_GAP, "below the header and its caption: {rect:?}");
}

/// A harness that shows `req` and keeps the answers.
fn harness(req: IoRequest) -> egui_kittest::Harness<'static, (SyscallDialog, Vec<DialogResponse>)> {
    egui_kittest::Harness::builder().with_size(egui::vec2(1440.0, 900.0)).build_ui_state(
        move |ui, (dialog, answers): &mut (SyscallDialog, Vec<DialogResponse>)| {
            if let Some(a) = dialog.show_with(ui.ctx(), &req, Some(54)) {
                answers.push(a);
            }
        },
        (SyscallDialog::default(), Vec::new()),
    )
}

#[test]
fn buttons_give_the_answers() {
    for (label, want) in [("Yes", ConfirmChoice::Yes), ("No", ConfirmChoice::No), ("Cancel", ConfirmChoice::Cancel)] {
        let mut h = harness(IoRequest::Confirm { message: msg("Sure?") });
        h.run();
        h.get_by_label(label).click();
        h.run();
        assert_eq!(h.state().1, vec![DialogResponse::Confirm(want)], "{label}");
    }
    let mut h = harness(IoRequest::Message { message: msg("Hi"), kind: MessageKind::Warning });
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert_eq!(h.state().1, vec![DialogResponse::Ack]);
}

#[test]
fn typing_and_enter_send_the_text() {
    let mut h = harness(IoRequest::InputString { message: msg("Enter your name:"), max_len: 20 });
    h.run();
    // The field has the focus from the first frame.
    assert!(h.get_by_label("Your answer").is_focused());
    h.get_by_label("Your answer").type_text("Ana");
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().1, vec![DialogResponse::Input(Some("Ana".to_string()))]);
    // Cancel sends no text (status -2).
    let mut h = harness(IoRequest::InputInt { message: msg("n =") });
    h.run();
    h.get_by_label("Cancel").click();
    h.run();
    assert_eq!(h.state().1, vec![DialogResponse::Input(None)]);
}

#[test]
fn escape_gives_the_escape_answer() {
    for req in every_request() {
        let mut h = harness(req.clone());
        h.run();
        h.key_press(egui::Key::Escape);
        h.run();
        assert_eq!(h.state().1, escape_response(&req).into_iter().collect::<Vec<_>>(), "{req:?}");
    }
}

/// Enter activates the focused primary button of a question or a message.
#[test]
fn enter_answers_with_the_primary_button() {
    let mut h = harness(IoRequest::Confirm { message: msg("Sure?") });
    h.run();
    assert!(h.get_by_label("Yes").is_focused());
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(h.state().1, vec![DialogResponse::Confirm(ConfirmChoice::Yes)]);
}

/// The dialogs' own strings use glyphs the fonts have: `−` only in
/// proportional runs, the mono tags and legends in ASCII minus, and the
/// arrows painted.
#[test]
fn dialog_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let painted = |s: &str| s.chars().filter(|c| crate::wb::icons::glyph_icon(*c).is_none()).collect::<String>();
    let mut proportional: Vec<String> =
        [CAPTION, HINT_NOTHING_TYPED, HINT_SENDS, HINT_EMPTY, HINT_NOT_DECIMAL, HINT_NOT_NUMBER, HINT_BEYOND_LATIN1]
            .iter()
            .map(|s| s.to_string())
            .collect();
    let mut mono = vec![status_chip(&ctx, -4)];
    for req in every_request() {
        proportional.push(dialog_title(&req).to_string());
        for n in [None, Some(56), Some(57), Some(58), Some(59)] {
            mono.push(dialog_tag(&req, n));
            mono.push(dialog_legend(&req, n).to_string());
        }
    }
    for s in &proportional {
        assert!(text::missing_glyphs(&ctx, &FontFamily::Proportional, &painted(s)).is_empty(), "{s}");
    }
    let mono_family = text::family(&ctx, true, Weight::Regular);
    for s in &mono {
        assert!(!s.contains('−'), "mono runs use an ASCII minus: {s}");
        assert!(text::missing_glyphs(&ctx, &mono_family, &painted(s)).is_empty(), "{s}");
    }
}

/// Footer buttons pad their label 16 px on each side (WN §8 "padding 7 × 16"),
/// whatever the kit's own padding for the kind.
#[test]
fn footer_buttons_pad_their_labels_16px() {
    use crate::wb::button::{ButtonSize, WbButton};
    let ctx = themed(ThemeChoice::Light);
    let mut out = ctx.run_ui(RawInput::default(), |ui| {
        let s = metrics(ui).s;
        for kind in [ButtonKind::Secondary, ButtonKind::Emphasis, ButtonKind::Accent] {
            for label in ["No", "Cancel", "Save & quit"] {
                let plain = |l| WbButton::new(l).size(ButtonSize::Footer).kind(kind).measure(ui);
                let label_w = plain(label) - plain("");
                let w = shell::footer_button(ui, label, kind).measure(ui);
                assert!((w - (label_w + 2.0 * shell::FOOTER_BUTTON_PAD_X * s)).abs() < 0.01, "{kind:?} {label}: {w}");
            }
        }
    });
    out.textures_delta.clear();
}
