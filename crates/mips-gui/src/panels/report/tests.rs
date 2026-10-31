//! Tests of the Report tab (WA §5.4.1, §10): the model per outcome (stats,
//! mix, messages, CTA), the badge, the kept-build sub-line (D18), and the
//! rendered tab in three themes with the readability audit, at 380 px, with
//! its clicks and glyphs. The render helpers are shared with the Memory
//! layout tests.

use super::*;
use crate::appearance::{self, StyleKey};
use crate::build_report::BuildReport;
use crate::examples::EXAMPLES;
use crate::lints;
use crate::panels::testing::{self, TestCtx, audit};
use crate::settings::ThemeChoice;
use crate::theme::palette_ctx;
use eframe::egui::{Context, Event, FontFamily, Modifiers, PointerButton, Pos2, RawInput, Shape};
use mips_core::assembler::{AsmOptions, assemble_report};
use mips_core::{Diagnostic, Machine, MachineConfig};
use std::sync::Arc;
use std::time::Duration;

pub const THEMES: [ThemeChoice; 3] = [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor];

/// The bundled factorial example.
pub fn fact() -> &'static str {
    EXAMPLES.iter().find(|e| e.file_name == "factorial.asm").expect("factorial example").source
}

/// The factorial example with an unused `buffer` (a lint warning).
pub fn fact_with_buffer() -> String {
    fact().replacen("s_bang:  .asciiz", "buffer:  .space  64\ns_bang:  .asciiz", 1)
}

/// The factorial example with three errors (WbAssembleFailed).
pub fn fact_failed() -> String {
    fact()
        .replacen("jal     fact                # $v0 = n!", "jal     fac", 1)
        .replacen("sw      $ra, 4($sp)         # the recursive", "sw      $ra, 4($sp         # the recursive", 1)
        .replacen("lw      $ra, 4($sp)", "lw      $ra, 4($s9)", 1)
}

/// A build of `src` as the shell makes one, with the document, its lints and
/// the machine set up as after F3 (the program loaded when it assembled).
pub fn assembled(tcx: &mut TestCtx, src: &str, name: &str) -> Arc<BuildReport> {
    let opts = AsmOptions { file_name: name.into(), ..AsmOptions::default() };
    let mut report = assemble_report(src, &opts);
    let program = report.program.take().map(Arc::new);
    let build =
        BuildReport::build(&report, program.clone(), Duration::from_millis(3), 1, name, SystemTime::now(), None)
            .with_source(src);
    let build = Arc::new(build);
    tcx.doc.text = src.to_string();
    tcx.doc.revision = 1;
    tcx.doc.last_build = Some(Arc::clone(&build));
    tcx.doc.live.revision = 1;
    tcx.doc.live.lints = lints::run(src, &lints::doc_names(src), program.as_deref(), false, true);
    if let Some(program) = program {
        let mut machine = Machine::new(MachineConfig::default());
        machine.load(program);
        tcx.machine = machine;
        tcx.doc.assembled_revision = Some(1);
        tcx.doc.assembled_text = Some(src.into());
        tcx.run_view.situation.phase = crate::run_state::Phase::Ready;
    }
    build
}

fn model(tcx: &mut TestCtx) -> ReportModel {
    let build = tcx.doc.last_build.clone().expect("a build");
    let cx = tcx.cx();
    model_for(&cx, &build, SystemTime::now())
}

fn stats(m: &ReportModel) -> Vec<(&str, &str, Tone)> {
    m.stats.iter().map(|s| (s.value.as_str(), s.key.as_str(), s.tone)).collect()
}

fn kinds(m: &ReportModel) -> Vec<MessageKind> {
    m.messages.iter().map(|m| m.kind).collect()
}

/// The line of `needle` in `src` (1-based).
pub fn line_of(src: &str, needle: &str) -> u32 {
    src.lines().position(|l| l.contains(needle)).expect("the line is there") as u32 + 1
}

#[test]
fn ok_report_of_the_factorial_example() {
    let mut tcx = TestCtx::new();
    let build = assembled(&mut tcx, fact(), "fact.asm");
    let m = model(&mut tcx);
    assert_eq!(m.outcome, ReportOutcome::Ok);
    assert_eq!((m.icon, m.title.as_str()), (Icon::Check, "Assembled fact.asm"));
    assert!(m.sub.ends_with(" \u{b7} 0 errors \u{b7} 0 warnings \u{b7} took 3 ms"), "{}", m.sub);
    assert_eq!(m.sub.split(" \u{b7} ").next().map(str::len), Some(8), "hh:mm:ss first: {}", m.sub);
    let st = &build.stats;
    let n = |v: usize| g(v);
    assert_eq!(
        stats(&m),
        [
            (n(st.instructions).as_str(), "instructions", Tone::Normal),
            (n(st.data_bytes).as_str(), "data bytes", Tone::Normal),
            (n(st.labels).as_str(), "labels", Tone::Normal),
            (n(st.pseudo_ops).as_str(), "pseudo-ops", Tone::Normal),
            (n(st.procedures).as_str(), noun(st.procedures, "procedure", "procedures"), Tone::Normal),
            ("0", "includes", Tone::Normal),
        ]
    );
    let mix = m.mix.as_ref().expect("the mix for ok");
    let labels: Vec<&str> = mix.iter().map(|r| r.kind.label()).collect();
    assert_eq!(labels, ["Arithmetic / logic", "Load / store", "Branch / jump", "Syscall", "Floating point"]);
    assert!(mix.iter().any(|r| r.fraction == 1.0), "the biggest bucket fills the track");
    let float = mix.iter().find(|r| r.kind == MixKind::Float).unwrap();
    assert_eq!((float.count, float.fraction), (0, 0.01), "an empty bucket keeps a 1 % sliver");
    assert_eq!(m.head, "MESSAGES");
    assert_eq!(kinds(&m), [MessageKind::Note]);
    let note = &m.messages[0].text;
    assert!(note.contains(" pseudo-instructions (") && note.contains(" real ones."), "{note}");
    assert!(note.ends_with("Toggle \u{201c}Show pseudo expansions\u{201d} in the listing."), "{note}");
    assert_eq!(m.cta, Cta::Run { label: "Run \u{25b8}  (F5)".into(), action: Action::Run });
    assert!(m.export);
    assert_eq!(m.more, 0);
    // A finished program starts over.
    tcx.ui.halted = true;
    assert_eq!(model(&mut tcx).cta, Cta::Run { label: "Run \u{25b8}  (F5)".into(), action: Action::RunAgain });
    // No badge without assembler warnings.
    assert_eq!(ReportPanel::new().badge(&tcx.cx()), None);
}

#[test]
fn an_unused_label_is_a_warning_card_but_not_the_warnings_outcome() {
    let mut tcx = TestCtx::new();
    let src = fact_with_buffer();
    assembled(&mut tcx, &src, "fact.asm");
    let m = model(&mut tcx);
    assert_eq!(m.outcome, ReportOutcome::Ok, "lints do not make the warnings outcome");
    assert!(m.sub.contains(" \u{b7} 0 errors \u{b7} 1 warning \u{b7} took "), "{}", m.sub);
    assert_eq!(kinds(&m), [MessageKind::Warning, MessageKind::Note]);
    let w = &m.messages[0];
    let line = line_of(&src, "buffer:");
    assert_eq!(w.text, "\u{201c}buffer\u{201d} is declared but never used");
    assert_eq!((w.place.clone(), w.loc, w.count), (format!("line {line}"), Some(SourceLoc::new(0, line)), 1));
    assert_eq!(ReportPanel::new().badge(&tcx.cx()), None, "the ▲ badge is for assembler warnings");
}

#[test]
fn warnings_report() {
    let mut tcx = TestCtx::new();
    let src = fact().replacen(".globl  main", ".globl  main\n        .globl  mian", 1);
    let build = assembled(&mut tcx, &src, "fact.asm");
    assert_eq!(build.warning_count(), 1, "{:?}", build.diagnostics);
    let m = model(&mut tcx);
    assert_eq!(m.outcome, ReportOutcome::Warnings);
    assert_eq!((m.icon, m.title.as_str()), (Icon::Triangle, "Assembled fact.asm \u{2014} with 1 warning"));
    assert!(m.sub.ends_with(" \u{b7} 0 errors \u{b7} 1 warning \u{b7} Run is enabled"), "{}", m.sub);
    assert_eq!(stats(&m)[3], ("1", "warning", Tone::Warn));
    assert_eq!(stats(&m)[0].1, "instructions");
    assert!(m.mix.is_none(), "no mix for warnings");
    assert_eq!(m.head, "WARNINGS \u{b7} THE PROGRAM STILL RUNS");
    assert_eq!(kinds(&m), [MessageKind::Warning, MessageKind::Messages]);
    assert_eq!(m.messages[0].text, build.diagnostics[0].message, "assembler warnings verbatim");
    let summary = reports::assemble_success(build.program.as_ref().unwrap(), "fact.asm");
    assert_eq!(m.messages[1].text, format!("\u{201c}{summary}\u{201d}"));
    assert_eq!(m.cta, Cta::Run { label: "Run \u{25b8}  (F5)".into(), action: Action::Run });
    let badge = ReportPanel::new().badge(&tcx.cx());
    assert_eq!(badge, Some(TabBadge { text: Some("1".into()), mark: Some(BadgeMark::WarnTriangle) }));
}

#[test]
fn stale_report() {
    let mut tcx = TestCtx::new();
    assembled(&mut tcx, fact(), "fact.asm");
    tcx.doc.revision = 2;
    let m = model(&mut tcx);
    assert_eq!(m.outcome, ReportOutcome::Stale);
    assert_eq!((m.icon, m.title.as_str()), (Icon::Refresh, "Assembled fact.asm \u{2014} out of date"));
    assert!(m.sub.starts_with("From ") && m.sub.ends_with(" \u{b7} the editor has newer changes"), "{}", m.sub);
    assert!(m.mix.is_some(), "stale keeps the mix");
    assert_eq!(m.head, "MESSAGES");
    assert_eq!(m.cta, Cta::Run { label: "Re-assemble & run \u{25b8}  (F5)".into(), action: Action::Run });
    tcx.settings.auto_assemble = false;
    assert_eq!(model(&mut tcx).cta, Cta::Run { label: "Run old build \u{25b8}  (F5)".into(), action: Action::Run });
    assert_eq!(ReportPanel::new().badge(&tcx.cx()), None);
    // The unused-label card stays once the live check has caught up with the
    // edit (WbAssembleStale), and goes when the lints are older than the build.
    let mut tcx = TestCtx::new();
    let src = fact_with_buffer();
    assembled(&mut tcx, &src, "fact.asm");
    tcx.doc.revision = 2;
    tcx.doc.live.revision = 2;
    let m = model(&mut tcx);
    assert_eq!(m.outcome, ReportOutcome::Stale);
    assert_eq!(kinds(&m), [MessageKind::Warning, MessageKind::Note]);
    assert_eq!(m.messages[0].place, format!("line {}", line_of(&src, "buffer:")));
    tcx.doc.live.revision = 0;
    assert_eq!(kinds(&model(&mut tcx)), [MessageKind::Note]);
    // Only an include changed on disk.
    let build = tcx.doc.last_build.clone().unwrap();
    let inputs = ReportInputs {
        stale: true,
        include_changed: Some("macros.asm"),
        lints: &[],
        kept_at: None,
        now: SystemTime::now(),
        auto_assemble: true,
        halted: false,
    };
    let m = ReportModel::build(&build, inputs);
    assert!(m.sub.ends_with(" \u{b7} macros.asm changed on disk"), "{}", m.sub);
}

#[test]
fn failed_report() {
    let mut tcx = TestCtx::new();
    let src = fact_failed();
    let build = assembled(&mut tcx, &src, "fact.asm");
    assert_eq!(build.outcome, Outcome::Failed);
    assert_eq!(build.error_count(), 3, "{:?}", build.diagnostics);
    let m = model(&mut tcx);
    assert_eq!(m.outcome, ReportOutcome::Failed);
    assert_eq!((m.icon, m.title.as_str()), (Icon::Cross, "Assembly failed"));
    assert!(m.sub.ends_with(" \u{b7} 3 errors \u{b7} 0 warnings \u{b7} nothing was loaded"), "{}", m.sub);
    let first = build.stats.first_error_line.unwrap().line;
    assert_eq!(
        stats(&m),
        [
            ("\u{2014}", "instructions", Tone::Disabled),
            ("\u{2014}", "data bytes", Tone::Disabled),
            ("3", "errors", Tone::Error),
            ("0", "warnings", Tone::Muted),
            (g(first as usize).as_str(), "first error line", Tone::Error),
            ("0", "includes", Tone::Normal),
        ]
    );
    assert!(m.mix.is_none());
    assert_eq!(m.head, "FIX THESE FIRST");
    assert_eq!(kinds(&m), [MessageKind::Error; 3]);
    let places: Vec<&str> = m.messages.iter().map(|m| m.place.as_str()).collect();
    let lines = [line_of(&src, "jal     fac"), line_of(&src, "4($sp  "), line_of(&src, "4($s9)")];
    assert_eq!(places, lines.map(|l| format!("line {l}")));
    for (msg, d) in m.messages.iter().zip(build.errors.iter().map(|e| &build.diagnostics[e.diag_index])) {
        assert_eq!(msg.text, d.message, "the assembler's message verbatim");
    }
    assert_eq!(m.cta, Cta::GoToError(Some(SourceLoc::new(0, lines[0]))));
    assert!(!m.export, "nothing to export");
    let badge = ReportPanel::new().badge(&tcx.cx());
    assert_eq!(badge, Some(TabBadge { text: Some("3".into()), mark: Some(BadgeMark::ErrorCross) }));
    // With the unused buffer, the warning card follows the errors.
    let mut tcx = TestCtx::new();
    let src = fact_failed().replacen("s_bang:  .asciiz", "buffer:  .space  64\ns_bang:  .asciiz", 1);
    assembled(&mut tcx, &src, "fact.asm");
    let m = model(&mut tcx);
    assert!(m.sub.contains(" \u{b7} 3 errors \u{b7} 1 warning \u{b7} "), "{}", m.sub);
    assert_eq!(stats(&m)[3], ("1", "warning", Tone::Warn));
    assert_eq!(kinds(&m), [MessageKind::Error, MessageKind::Error, MessageKind::Error, MessageKind::Warning]);
}

/// D18: a failed assembly that kept the last good build says so.
#[test]
fn the_kept_build_sub_line() {
    let mut tcx = TestCtx::new();
    assembled(&mut tcx, &fact_failed(), "fact.asm");
    let kept = SystemTime::now() - Duration::from_secs(120);
    tcx.doc.kept_build_at = Some(kept);
    let m = model(&mut tcx);
    let at = clock::hh_mm(kept).expect("the local time zone is known");
    assert!(m.sub.ends_with(&format!(" \u{b7} your last good build ({at}) is untouched")), "{}", m.sub);
    assert!(!m.sub.contains("nothing was loaded"));
}

#[test]
fn a_missing_include_has_follow_on_errors() {
    let mut tcx = TestCtx::new();
    let src = fact()
        .replacen("        .data\n", "        .include \"lib/print_macros.asm\"\n        .data\n", 1)
        .replacen("        move    $s1, $v0\n", "        move    $s1, $v0\n        jal     print_int\n", 1);
    let build = assembled(&mut tcx, &src, "fact.asm");
    assert_eq!(build.follow_on_count(), 1, "{:?}", build.diagnostics);
    let m = model(&mut tcx);
    assert!(m.sub.contains(" \u{b7} 1 error + 1 follow-on \u{b7} nothing was loaded"), "{}", m.sub);
    assert_eq!(kinds(&m), [MessageKind::Error, MessageKind::FollowOn]);
    assert!(m.messages[0].text.starts_with("cannot read included file"), "{}", m.messages[0].text);
    assert_eq!(m.messages[1].text, "print_int is undefined only because its include failed");
    assert_eq!(m.messages[1].place, format!("line {}", line_of(&src, "jal     print_int")));
    assert_eq!(stats(&m)[2], ("2", "errors", Tone::Error));
    assert_eq!(stats(&m)[5], ("1", "include", Tone::Normal), "the missing include counts");
    let badge = ReportPanel::new().badge(&tcx.cx());
    assert_eq!(badge.unwrap().text.as_deref(), Some("2"));
}

#[test]
fn many_identical_warnings_share_a_card() {
    let mut tcx = TestCtx::new();
    let build = assembled(&mut tcx, fact(), "big.asm");
    let mut big = (*build).clone();
    for line in 12..=1840 {
        if line % 7 == 0 {
            big.diagnostics.push(Diagnostic::warning(SourceLoc::new(0, line), "Unaligned .word after .byte"));
        }
    }
    big.diagnostics.push(Diagnostic::warning(SourceLoc::new(0, 5), "'.ent' is not supported and was ignored"));
    let cards = warning_messages(&big, &[]);
    assert_eq!(cards.len(), 2);
    let unaligned = cards.iter().find(|c| c.text.starts_with("Unaligned")).unwrap();
    assert_eq!((unaligned.place.as_str(), unaligned.count), ("lines 14\u{2013}1,834", 261));
    assert_eq!(unaligned.loc, Some(SourceLoc::new(0, 14)));
    let ent = cards.iter().find(|c| c.text.starts_with("'.ent'")).unwrap();
    assert_eq!((ent.place.as_str(), ent.count), ("line 5", 1));
    // Up to 20 warnings stay one card each.
    let mut few = (*build).clone();
    for line in 1..=20 {
        few.diagnostics.push(Diagnostic::warning(SourceLoc::new(0, line), "same"));
    }
    assert_eq!(warning_messages(&few, &[]).len(), 20);
    // Included files name their lines.
    let mut inc = (*build).clone();
    inc.files.push(mips_core::program::SourceFile { name: "util.asm".into(), path: None });
    inc.diagnostics.push(Diagnostic::warning(SourceLoc::new(1, 14), "w"));
    assert_eq!(warning_messages(&inc, &[])[0].place, "util.asm:14");
}

#[test]
fn notes_and_follow_on_texts() {
    let mut tcx = TestCtx::new();
    let build = assembled(&mut tcx, fact(), "fact.asm");
    let mut b = (*build).clone();
    b.stats.pseudo_ops = 1;
    b.stats.real_from_pseudo = 1;
    b.stats.pseudo_mnemonics = vec!["li".into()];
    assert_eq!(
        pseudo_note(&b).unwrap(),
        "1 pseudo-instruction (li) became 1 real one. Toggle \u{201c}Show pseudo expansions\u{201d} in the listing."
    );
    b.stats.pseudo_ops = 1388;
    b.stats.real_from_pseudo = 2031;
    assert_eq!(pseudo_note(&b).unwrap(), "1,388 pseudo-instructions expanded to 2,031 real ones.");
    b.stats.pseudo_ops = 0;
    assert_eq!(pseudo_note(&b), None);
    assert_eq!(
        follow_on_text("label 'print_int' is not defined"),
        "print_int is undefined only because its include failed"
    );
    assert_eq!(follow_on_text("unknown instruction 'mulx'"), "mulx is undefined only because its include failed");
    assert_eq!(follow_on_text("something else"), "something else");
}

#[test]
fn badge_texts() {
    let failed = BuildState::Failed { errors: 1204, warnings: 2, missing: 0 };
    assert_eq!(badge_for(failed, 2), Some(TabBadge { text: Some("1,204".into()), mark: Some(BadgeMark::ErrorCross) }));
    let warned = BuildState::Ok { warnings: 5 };
    assert_eq!(badge_for(warned, 5), Some(TabBadge { text: Some("5".into()), mark: Some(BadgeMark::WarnTriangle) }));
    assert_eq!(badge_for(BuildState::Ok { warnings: 0 }, 1), None);
    assert_eq!(badge_for(BuildState::Stale, 3), None);
    assert_eq!(badge_for(BuildState::None, 0), None);
    let tcx = &mut TestCtx::new();
    assert_eq!(ReportPanel::new().badge(&tcx.cx()), None, "nothing assembled");
}

// ---- rendering ---------------------------------------------------------------------------------

/// A context with the app's fonts and appearance in `theme` that has run one pass.
pub fn themed(theme: ThemeChoice) -> Context {
    let ctx = Context::default();
    testing::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme, body: 14.0, mono: 14.0 });
    ctx.all_styles_mut(|s| {
        s.animation_time = 0.0;
        s.scroll_animation = egui::style::ScrollAnimation::none();
    });
    let mut out = ctx.run_ui(RawInput::default(), |_| {});
    out.textures_delta.clear();
    ctx
}

/// One frame of `w` × `h` points on a panel fill, in the Assemble stage.
pub fn frame(
    ctx: &Context,
    tcx: &mut TestCtx,
    (w, h): (f32, f32),
    events: Vec<Event>,
    mut draw: impl FnMut(&mut Ui, &mut PanelCtx),
) -> egui::FullOutput {
    let input =
        RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(w, h))), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| {
        ui.painter().rect_filled(ui.max_rect(), 0.0, palette_ctx(ui.ctx()).panel);
        let mut cx = tcx.cx();
        cx.stage = crate::workbench::Stage::Assemble;
        draw(ui, &mut cx);
    });
    out.textures_delta.clear();
    out
}

/// Every text run painted: (the text it shows, rect, colour of its first section).
pub fn texts(out: &egui::FullOutput) -> Vec<(String, Rect, Color32)> {
    let mut found = Vec::new();
    for c in &out.shapes {
        if let Shape::Text(t) = &c.shape {
            let color = t.galley.job.sections.first().map_or(t.fallback_color, |s| s.format.color);
            let shown: String = t.galley.rows.iter().flat_map(|r| r.row.glyphs.iter().map(|g| g.chr)).collect();
            found.push((shown, t.visual_bounding_rect(), color));
        }
    }
    found
}

/// The run that shows `needle`.
pub fn find<'a>(texts: &'a [(String, Rect, Color32)], needle: &str) -> &'a (String, Rect, Color32) {
    texts.iter().find(|(t, ..)| t.contains(needle)).unwrap_or_else(|| {
        panic!("{needle:?} not painted; painted: {:?}", texts.iter().map(|t| &t.0).collect::<Vec<_>>())
    })
}

/// Nothing painted past the right edge.
pub fn fits(out: &egui::FullOutput, width: f32, what: &str) {
    for (text, rect, _) in texts(out) {
        assert!(rect.right() <= width + 0.5, "{what}: {text:?} ends at {} past {width}", rect.right());
    }
}

/// Press, then release, the primary button at `at` (three frames' events).
pub fn click_events(at: Pos2) -> [Vec<Event>; 3] {
    let button =
        |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    [vec![Event::PointerMoved(at)], vec![button(true)], vec![button(false)]]
}

/// Draw with `draw` and click at the centre of the run showing `needle`.
pub fn click_text(
    ctx: &Context,
    tcx: &mut TestCtx,
    size: (f32, f32),
    needle: &str,
    mut draw: impl FnMut(&mut Ui, &mut PanelCtx),
) {
    let out = frame(ctx, tcx, size, Vec::new(), &mut draw);
    let at = find(&texts(&out), needle).1.center();
    for events in click_events(at) {
        frame(ctx, tcx, size, events, &mut draw);
    }
}

/// The four outcomes as the board states draw them.
fn states() -> Vec<(&'static str, TestCtx)> {
    let mut ok = TestCtx::new();
    assembled(&mut ok, &fact_with_buffer(), "fact.asm");
    let mut warned = TestCtx::new();
    let src = fact().replacen(".globl  main", ".globl  main\n        .globl  mian", 1);
    assembled(&mut warned, &src, "fact.asm");
    let mut stale = TestCtx::new();
    assembled(&mut stale, &fact_with_buffer(), "fact.asm");
    stale.doc.text.push_str("\n# edited\n");
    stale.doc.revision = 2;
    let mut failed = TestCtx::new();
    assembled(&mut failed, &fact_failed(), "fact.asm");
    vec![("ok", ok), ("warnings", warned), ("stale", stale), ("failed", failed)]
}

#[test]
fn renders_every_outcome_readably_in_three_themes() {
    for theme in THEMES {
        let ctx = themed(theme);
        for (name, mut tcx) in states() {
            let mut panel = ReportPanel::new();
            let mut out = frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
            for _ in 0..2 {
                out = frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
            }
            audit::assert_readable(&ctx, &out);
            let t = texts(&out);
            let expect: &[&str] = match name {
                "ok" => &["Assembled fact.asm", "instructions", "INSTRUCTION MIX", "MESSAGES", "Export dump"],
                "warnings" => &["with 1 warning", "WARNINGS \u{b7} THE PROGRAM STILL RUNS", "Run is enabled"],
                "stale" => &["Out of date", "out of date", "Re-assemble & run", "the editor has newer changes"],
                _ => &["Assembly failed", "FIX THESE FIRST", "first error line", GO_TO_FIRST],
            };
            for needle in expect {
                find(&t, needle);
            }
            assert!(tcx.actions.is_empty(), "{theme:?} {name}: no clicks, no actions");
        }
    }
}

#[test]
fn fits_a_380_px_dock() {
    let ctx = themed(ThemeChoice::Light);
    for (name, mut tcx) in states() {
        let mut panel = ReportPanel::new();
        frame(&ctx, &mut tcx, (380.0, 700.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
        let out = frame(&ctx, &mut tcx, (380.0, 700.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
        fits(&out, 380.0, name);
        let t = texts(&out);
        let export = find(&t, "Export dump").1;
        let cta = if name == "failed" { find(&t, GO_TO_FIRST).1 } else { find(&t, "(F5)").1 };
        assert!(cta.right() < export.left(), "{name}: the CTA sits left of Export");
        assert!(export.bottom() <= 700.0, "{name}: the CTA row is on screen");
    }
}

/// R61: a message card's location link is underlined 2 px under its
/// baseline (the board's offset), across the link only, not at the bottom
/// of the Body-high row.
#[test]
fn the_location_link_underline_sits_under_its_baseline() {
    let ctx = themed(ThemeChoice::Light);
    let (_, mut tcx) = states().swap_remove(1);
    let mut panel = ReportPanel::new();
    frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
    let out = frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
    let p = palette_ctx(&ctx);
    let card = out
        .shapes
        .iter()
        .find_map(|c| match &c.shape {
            Shape::Text(t) if t.galley.text().starts_with("Warning line ") => Some(t.clone()),
            _ => None,
        })
        .expect("a warning card with a location link");
    let row = &card.galley.rows[0];
    // The link: "line N" after "Warning ".
    let place_len = card.galley.text()["Warning ".len()..].split(' ').take(2).collect::<Vec<_>>().join(" ").len();
    let link_glyphs: Vec<_> = row.row.glyphs.iter().skip("Warning ".len()).take(place_len).collect();
    let left = card.pos.x + row.pos.x + link_glyphs[0].pos.x;
    let baseline = card.pos.y + row.pos.y + link_glyphs[0].pos.y;
    let lines: Vec<(f32, f32, f32)> = out
        .shapes
        .iter()
        .filter_map(|c| match &c.shape {
            Shape::LineSegment { points, stroke } if stroke.color == p.accent && points[0].y == points[1].y => {
                Some((points[0].x.min(points[1].x), points[0].x.max(points[1].x), points[0].y))
            }
            _ => None,
        })
        .collect();
    let under = lines.iter().find(|(l, _, _)| (l - left).abs() < 1.5).unwrap_or_else(|| panic!("{lines:?} at {left}"));
    let gap = under.2 - baseline;
    assert!((1.0..=3.5).contains(&gap), "the underline sits {gap} px under the baseline");
    let link_w: f32 = link_glyphs.iter().map(|g| g.advance_width).sum();
    assert!(under.1 - under.0 <= link_w + 2.0, "only under the link: {under:?}");
}

/// At 24 pt in a 500 px dock the CTA's label is cut with "…" inside its
/// button, never painted past the dock's left edge.
#[test]
fn the_cta_stays_inside_the_dock_with_large_text() {
    let ctx = Context::default();
    testing::install(&ctx);
    appearance::apply(&ctx, StyleKey { theme: ThemeChoice::Light, body: 24.0, mono: 24.0 });
    for (name, mut tcx) in states() {
        let mut panel = ReportPanel::new();
        frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
        let out = frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
        fits(&out, 500.0, name);
        for (text, rect, _) in texts(&out) {
            assert!(rect.left() >= -0.5, "{name}: {text:?} starts at {}", rect.left());
        }
    }
}

#[test]
fn clicks_go_to_lines_run_and_export() {
    let ctx = themed(ThemeChoice::Light);
    let size = (500.0, 778.0);
    // A warning card goes to its line in Write.
    let mut tcx = TestCtx::new();
    let src = fact_with_buffer();
    assembled(&mut tcx, &src, "fact.asm");
    let mut panel = ReportPanel::new();
    click_text(&ctx, &mut tcx, size, "is declared but never used", |ui, cx| panel.ui(ui, cx));
    assert_eq!(tcx.actions, [Action::GotoSource(SourceLoc::new(0, line_of(&src, "buffer:")))]);
    // Run.
    tcx.actions.clear();
    click_text(&ctx, &mut tcx, size, "(F5)", |ui, cx| panel.ui(ui, cx));
    assert_eq!(tcx.actions, [Action::Run]);
    // Export dump… opens the export sheet.
    tcx.actions.clear();
    click_text(&ctx, &mut tcx, size, "Export dump", |ui, cx| panel.ui(ui, cx));
    assert_eq!(tcx.actions, [Action::OpenExportSheet(None)]);
    // Failed: Go to first error in Write; Export does nothing.
    let mut tcx = TestCtx::new();
    let src = fact_failed();
    assembled(&mut tcx, &src, "fact.asm");
    click_text(&ctx, &mut tcx, size, GO_TO_FIRST, |ui, cx| panel.ui(ui, cx));
    assert_eq!(tcx.actions, [Action::GotoSource(SourceLoc::new(0, line_of(&src, "jal     fac")))]);
    tcx.actions.clear();
    click_text(&ctx, &mut tcx, size, "Export dump", |ui, cx| panel.ui(ui, cx));
    assert!(tcx.actions.is_empty(), "Export is disabled: {:?}", tcx.actions);
    // The stale strip's chip re-assembles.
    let mut tcx = TestCtx::new();
    assembled(&mut tcx, fact(), "fact.asm");
    tcx.doc.revision = 2;
    click_text(&ctx, &mut tcx, size, "Re-assemble F3", |ui, cx| panel.ui(ui, cx));
    assert_eq!(tcx.actions, [Action::Assemble]);
}

#[test]
fn nothing_assembled_yet() {
    let ctx = themed(ThemeChoice::Light);
    let mut tcx = TestCtx::new();
    let mut panel = ReportPanel::new();
    let out = frame(&ctx, &mut tcx, (500.0, 778.0), Vec::new(), |ui, cx| panel.ui(ui, cx));
    find(&texts(&out), NO_BUILD);
}

/// The literal non-ASCII characters of the Report's strings are in the
/// fonts, or painted.
#[test]
fn report_glyphs_render() {
    let ctx = themed(ThemeChoice::Light);
    let strings = [
        "Assembled fact.asm \u{2014} with 5 warnings \u{b7} 0 errors",
        "\u{201c}buffer\u{201d} is declared but never used lines 12\u{2013}1,840 \u{d7}1,071",
        "Run \u{25b8}  (F5) Re-assemble & run \u{25b8}  (F5) Export dump\u{2026}",
        "\u{2026} and 3 more \u{2014} see Problems in Write",
        "Toggle \u{201c}Show pseudo expansions\u{201d} in the listing.",
    ]
    .concat();
    let missing = crate::wb::text::missing_glyphs(&ctx, &FontFamily::Proportional, &strings);
    let painted: Vec<char> = missing.iter().copied().filter(|&c| icons::glyph_icon(c).is_some()).collect();
    assert_eq!(missing, painted, "glyphs neither in the font nor painted");
    let mono = crate::wb::text::missing_glyphs(&ctx, &FontFamily::Monospace, "\u{d7}1,071 lines 12\u{2013}1,840");
    assert!(mono.is_empty(), "mono glyphs: {mono:?}");
}

/// R89: a message list taller than the room above the CTA row folds so its
/// last card shows in full, with room for the "… and N more" line; a list
/// that fits is never folded, and one where not even one card fits is not
/// folded either (the body scrolls).
#[test]
fn the_message_list_folds_to_show_its_last_card_in_full() {
    let cards = [40.0, 40.0, 60.0, 40.0];
    // Cards at 100–140, 152–192, 204–264, 276–316 (gap 12).
    assert_eq!(fitting(&cards, 100.0, 320.0, 12.0, 20.0), 4, "all fit");
    assert_eq!(fitting(&cards, 100.0, 300.0, 12.0, 20.0), 3, "the third ends at 264, the line at 296");
    assert_eq!(fitting(&cards, 100.0, 290.0, 12.0, 20.0), 2, "no room for the line under the third");
    assert_eq!(fitting(&cards, 100.0, 150.0, 12.0, 20.0), 4, "not even one fits: no fold");
    assert_eq!(fitting(&[], 100.0, 0.0, 12.0, 20.0), 0);
}

/// R89: in a dock too short for every card, the last card shown ends above
/// the CTA row and Show all lists the rest (the body then scrolls).
#[test]
fn a_short_dock_folds_the_list_until_show_all() {
    let ctx = themed(ThemeChoice::Light);
    let size = (500.0, 640.0);
    let mut tcx = TestCtx::new();
    // Six unused labels: more cards than fit.
    let labels: String = (1..=6).map(|i| format!("unused{i}:  .word {i}\n")).collect();
    let src = fact().replacen("s_bang:  .asciiz", &format!("{labels}s_bang:  .asciiz"), 1);
    assembled(&mut tcx, &src, "fact.asm");
    let mut panel = ReportPanel::new();
    let mut draw = |ui: &mut Ui, cx: &mut PanelCtx| panel.ui(ui, cx);
    let mut out = frame(&ctx, &mut tcx, size, Vec::new(), &mut draw);
    for _ in 0..2 {
        out = frame(&ctx, &mut tcx, size, Vec::new(), &mut draw);
    }
    let t = texts(&out);
    let more = find(&t, "more messages").1;
    let cta = find(&t, "(F5)").1;
    let last_card = t.iter().filter(|(s, ..)| s.contains("never used")).map(|(_, r, _)| r.bottom()).fold(0.0, f32::max);
    assert!(last_card < more.top() && more.bottom() < cta.top(), "{last_card} < {more:?} < {cta:?}");
    find(&t, SHOW_ALL);
    click_text(&ctx, &mut tcx, size, SHOW_ALL, &mut draw);
    let out = frame(&ctx, &mut tcx, size, Vec::new(), &mut draw);
    let t = texts(&out);
    assert!(!t.iter().any(|(s, ..)| s.contains(SHOW_ALL)), "every card listed");
    assert!(tcx.actions.is_empty(), "Show all is the panel's own: {:?}", tcx.actions);
}
