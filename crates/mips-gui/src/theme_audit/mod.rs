//! Readability audit: draws every panel in the Light, Dark and Phosphor
//! themes, with the real visuals (`appearance::apply`) and the font hook,
//! and runs `panels::testing::audit` on the painted frame. It catches colours
//! that do not come from `theme::palette` (hard-coded colours, or one theme's
//! colour used in another) and text that breaks the design system's
//! placement rules (SS §1.2).
//!
//! The area child modules (`write_assemble`, `run`, `windows`) belong to the
//! POLISH packages.

pub mod run;
pub mod windows;
pub mod write_assemble;

use crate::appearance::{self, StyleKey};
use crate::panels::testing::audit::{self as readability, AuditOptions, AuditProblem, AuditRule, MIN_CONTRAST};
use crate::panels::testing::paint::{Harness, loaded_machine, sample_program};
use crate::panels::{LogKind, PanelCtx, bitmap, console, editor, inspector, keyboard, memory, messages, pipeline};
use crate::panels::{reference, registers, symbols, text_segment};
use crate::settings::{Settings, ThemeChoice};
use crate::theme::{self, Palette, ThemeId, contrast};
use eframe::egui::{self, Color32};
use mips_core::program::SourceLoc;

/// The size of the panel harness's window (`paint::Harness` default).
const SCREEN: egui::Vec2 = egui::vec2(1000.0, 700.0);

/// `fg` (premultiplied, possibly translucent) painted over the opaque `bg`.
fn over(fg: Color32, bg: Color32) -> Color32 {
    let k = 1.0 - f32::from(fg.a()) / 255.0;
    let mix = |f: u8, b: u8| (f32::from(f) + f32::from(b) * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(mix(fg.r(), bg.r()), mix(fg.g(), bg.g()), mix(fg.b(), bg.b()))
}

/// Switch a harness to a theme the way the app does (`appearance::apply`).
fn use_theme(h: &Harness, theme: ThemeChoice) {
    let defaults = Settings::default();
    appearance::apply(&h.ctx, StyleKey { theme, body: defaults.font_size, mono: defaults.code_font_size });
}

/// The theme a choice shows (System is not audited separately).
fn theme_id(theme: ThemeChoice) -> ThemeId {
    match theme {
        ThemeChoice::Light => ThemeId::Light,
        ThemeChoice::Phosphor => ThemeId::Phosphor,
        ThemeChoice::Dark | ThemeChoice::System => ThemeId::Dark,
    }
}

/// A machine with a program that has run a few steps, plus log entries,
/// console output, breakpoints and changed registers, so that the panels
/// draw their coloured states.
fn busy_harness(theme: ThemeChoice) -> Harness {
    let mut machine = loaded_machine(sample_program());
    machine.cpu.set_reg(4, mips_core::layout::DATA_BASE);
    machine.cpu.set_reg(8, 3);
    for _ in 0..6 {
        machine.step();
    }
    machine.console.print("Hello, world!\nThe answer is 42\n");
    let mut h = Harness::new(machine);
    use_theme(&h, theme);
    h.run.prev_cpu = h.machine.cpu;
    h.run.prev_cpu.set_reg(8, 99);
    h.run.recent_writes.extend([mips_core::layout::DATA_BASE, mips_core::layout::DATA_BASE + 1]);
    for kind in [LogKind::Info, LogKind::Success, LogKind::Warning, LogKind::Error, LogKind::Runtime] {
        h.log.push_at(kind, format!("{kind:?} message"), SourceLoc::new(0, 2));
    }
    h.doc.text = "main:\n    li $v0, 4   # comment\n    la $a0, msg\n    syscall\n.data\nmsg: .asciiz \"hi\"\n".into();
    h
}

/// Draw one more frame of the panel and return everything it painted.
fn painted_frame(h: &mut Harness, draw: &mut impl FnMut(&mut egui::Ui, &mut PanelCtx)) -> egui::FullOutput {
    let ctx = h.ctx.clone();
    let input = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
        // No time passes, so the harness's next frame (1/60 s after its last) is not earlier than this one.
        predicted_dt: 0.0,
        ..Default::default()
    };
    let mut output = ctx.run_ui(input, |ui| {
        let mut cx = h.t.cx();
        draw(ui, &mut cx);
    });
    output.textures_delta.clear();
    output
}

/// Every problem the readability audit finds in the panel's frame, with the panel's name.
fn unreadable(
    h: &mut Harness,
    name: &str,
    mut draw: impl FnMut(&mut egui::Ui, &mut PanelCtx),
) -> Vec<(String, AuditProblem)> {
    h.frames(3, &mut draw);
    assert!(h.colored.len() > 5, "{name} painted almost no text: {:?}", h.colored);
    let output = painted_frame(h, &mut draw);
    readability::audit(&h.ctx, &output, &AuditOptions::default()).into_iter().map(|p| (name.to_string(), p)).collect()
}

fn audit(theme: ThemeChoice) -> Vec<(String, AuditProblem)> {
    let mut problems = Vec::new();
    let mut h = busy_harness(theme);
    h.frames(1, |_, _| {});
    assert_eq!(theme::palette_ctx(&h.ctx).id, theme_id(theme), "the harness shows {theme:?}");
    // Each panel in its first view, then after clicking each of `clicks`
    // (tabs, modes, rows) so that their other views are checked too.
    macro_rules! check {
        ($name:literal, $panel:expr $(, $click:literal)*) => {{
            let mut panel = $panel;
            let mut draw = |ui: &mut egui::Ui, cx: &mut PanelCtx| panel.ui(ui, cx);
            problems.extend(unreadable(&mut h, $name, &mut draw));
            $(
                h.click_text($click, false, &mut draw);
                problems.extend(unreadable(&mut h, concat!($name, " / ", $click), &mut draw));
            )*
        }};
    }
    check!("editor", editor::EditorPanel::new());
    check!("messages", messages::MessagesPanel::new());
    check!("text segment", text_segment::TextSegmentPanel::new(), "00400008", "Hex");
    check!("inspector", inspector::InspectorPanel::new(), "Decoder playground", "Number converter");
    check!("labels", symbols::SymbolsPanel::new());
    check!("registers", registers::RegistersPanel::new(), "Floating point", "Coprocessor 0");
    check!("memory", memory::MemoryPanel::new());
    check!("pipeline", pipeline::PipelinePanel::new());
    check!("reference", reference::ReferenceBrowser::new(), "Getting Started");
    h.chrome.accessory_hidden = true;
    check!("console", console::ConsolePanel::new());
    h.chrome.accessory_hidden = false;
    check!("bitmap", bitmap::BitmapPanel::new());
    check!("keyboard", keyboard::KeyboardPanel::new());
    // A pinned Inspector (after a click in the Text Segment).
    h.nav.inspect_addr = Some(mips_core::layout::TEXT_BASE + 12);
    check!("inspector (pinned)", inspector::InspectorPanel::new());
    // The console waiting for an integer, with an invalid line typed.
    h.machine.status = mips_core::Status::WaitingForInput(mips_core::IoRequest::ReadInt);
    h.chrome.accessory_hidden = true;
    check!("console (waiting)", console::ConsolePanel::new());
    h.chrome.accessory_hidden = false;
    problems
}

/// Which runs of a known problem are tolerated: only text on the surface, or
/// in the colour, that the owner's fix changes, so a new problem of the same
/// rule in the same panel still fails.
#[derive(Clone, Copy)]
enum Where {
    /// Text painted on this surface token.
    On(fn(&Palette) -> Color32),
    /// Text painted in this colour token.
    In(fn(&Palette) -> Color32),
}

/// Problems in panels that later packages restyle, tolerated here until they
/// do (PLAN §0 rule 12: TOKENS reports them, the owners fix them). Each entry
/// is (theme, panel, rule, where, owner and fix); a panel matches its clicked
/// views too ("reference / Getting Started"). Any other problem fails the test.
const KNOWN_ELSEWHERE: [(ThemeChoice, &str, AuditRule, Where, &str); 10] = [
    // Code blocks sit on `code_bg_color` (= field) with syntax colours; WN §1.1 draws them on `screen`.
    (ThemeChoice::Light, "reference", AuditRule::FaintOffPanel, Where::On(|p| p.field), "REFWIN: code on screen"),
    (ThemeChoice::Light, "reference", AuditRule::LightRoleOnField, Where::On(|p| p.field), "REFWIN: code on screen"),
    (ThemeChoice::Dark, "reference", AuditRule::FaintOffPanel, Where::On(|p| p.field), "REFWIN: code on screen"),
    (ThemeChoice::Phosphor, "reference", AuditRule::FaintOffPanel, Where::On(|p| p.field), "REFWIN: code on screen"),
    // Phosphor inverts the current line: text on cur_bg must switch to cur_ink (WA §1.1).
    (ThemeChoice::Phosphor, "editor", AuditRule::Contrast, Where::On(|p| p.cur_bg), "W-EDITOR: raised + cur_bar"),
    (
        ThemeChoice::Phosphor,
        "editor",
        AuditRule::PhosphorHighlight,
        Where::On(|p| p.cur_bg),
        "W-EDITOR: raised + cur_bar",
    ),
    (
        ThemeChoice::Phosphor,
        "text segment",
        AuditRule::Contrast,
        Where::On(|p| p.cur_bg),
        "A-LISTING: hi_ink on the PC row",
    ),
    (
        ThemeChoice::Phosphor,
        "text segment",
        AuditRule::PhosphorHighlight,
        Where::On(|p| p.cur_bg),
        "A-LISTING: hi_ink on the PC row",
    ),
    // `changed` (= hi_ink, #050805 in Phosphor) painted without its `changed_bg` fill.
    (ThemeChoice::Phosphor, "labels", AuditRule::Contrast, Where::In(|p| p.changed), "A-LABELS-ENC: chg_bg behind it"),
    (ThemeChoice::Phosphor, "memory", AuditRule::Contrast, Where::In(|p| p.changed), "B-MEMORY: chg_bg behind it"),
];

fn known_elsewhere(theme: ThemeChoice, panel: &str, problem: &AuditProblem) -> bool {
    let p = theme_id(theme).palette();
    KNOWN_ELSEWHERE.iter().any(|&(t, name, rule, place, _)| {
        let matches = match place {
            Where::On(token) => problem.fill == token(p),
            Where::In(token) => problem.color == token(p),
        };
        t == theme && rule == problem.rule && matches && (panel == name || panel.starts_with(&format!("{name} / ")))
    })
}

/// Audit every panel in a theme; panic with every problem that is not known elsewhere.
fn assert_panels_readable(theme: ThemeChoice) {
    let problems: Vec<String> = audit(theme)
        .iter()
        .filter(|(panel, p)| !known_elsewhere(theme, panel, p))
        .map(|(panel, p)| format!("{panel}: {}", readability::describe(p)))
        .collect();
    assert!(problems.is_empty(), "hard-to-read text in the {theme:?} theme:\n{}", problems.join("\n"));
}

#[test]
fn every_panel_is_readable_in_the_light_theme() {
    assert_panels_readable(ThemeChoice::Light);
}

#[test]
fn every_panel_is_readable_in_the_dark_theme() {
    assert_panels_readable(ThemeChoice::Dark);
}

#[test]
fn every_panel_is_readable_in_the_phosphor_theme() {
    assert_panels_readable(ThemeChoice::Phosphor);
}

/// The audit really runs on these frames: a hard-coded colour of the other
/// theme is reported for the panel that paints it.
#[test]
fn the_panel_audit_reports_foreign_colours() {
    let mut h = busy_harness(ThemeChoice::Light);
    let dark = theme::DARK;
    let problems = unreadable(&mut h, "foreign", |ui, _| {
        for i in 0..8 {
            ui.colored_label(dark.ink, format!("dark ink {i}"));
        }
    });
    assert_eq!(problems.len(), 8, "{problems:?}");
    assert!(problems.iter().all(|(name, p)| name == "foreign" && p.rule == AuditRule::Contrast));
    assert!(!known_elsewhere(ThemeChoice::Light, "foreign", &problems[0].1));
    // A known entry tolerates only its own surface or colour, in its own panel and theme.
    let light = theme::LIGHT;
    let faint_on = |fill: Color32| AuditProblem {
        rule: AuditRule::FaintOffPanel,
        text: "# comment".into(),
        rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(60.0, 16.0)),
        color: light.faint,
        fill,
        contrast: contrast(light.faint, fill),
    };
    assert!(known_elsewhere(ThemeChoice::Light, "reference / Getting Started", &faint_on(light.field)));
    assert!(!known_elsewhere(ThemeChoice::Light, "reference / Getting Started", &faint_on(light.raised)));
    assert!(!known_elsewhere(ThemeChoice::Light, "registers", &faint_on(light.field)));
    let phosphor = theme::PHOSPHOR;
    let dark_text = AuditProblem { rule: AuditRule::Contrast, color: phosphor.changed, ..faint_on(phosphor.panel) };
    assert!(known_elsewhere(ThemeChoice::Phosphor, "memory", &dark_text));
    assert!(!known_elsewhere(
        ThemeChoice::Phosphor,
        "memory",
        &AuditProblem { color: phosphor.disabled, ..dark_text.clone() }
    ));
    assert!(!known_elsewhere(ThemeChoice::Dark, "memory", &dark_text));
}

/// Every palette colour that is used for text, with its name.
fn text_colors(p: &crate::theme::Palette) -> Vec<(String, Color32)> {
    let mut colors = vec![
        ("pc_marker".to_string(), p.pc_marker),
        ("breakpoint".into(), p.breakpoint),
        ("error".into(), p.error),
        ("warning".into(), p.warning),
        ("success".into(), p.success),
        ("info".into(), p.info),
        ("ink".into(), p.ink),
        ("body".into(), p.body),
        ("muted".into(), p.muted),
        ("faint".into(), p.faint),
        ("label".into(), p.label),
        ("syn_instruction".into(), p.syn_instruction),
        ("syn_pseudo".into(), p.syn_pseudo),
        ("syn_directive".into(), p.syn_directive),
        ("syn_register".into(), p.syn_register),
        ("syn_number".into(), p.syn_number),
        ("syn_string".into(), p.syn_string),
        ("syn_comment".into(), p.syn_comment),
        ("syn_label".into(), p.syn_label),
        ("syn_macro".into(), p.syn_macro),
    ];
    // `changed` (= hi_ink) is the ink of the highlight fill; on panels it is only used where it is not inverted.
    if p.cur_ink.is_none() {
        colors.push(("changed".into(), p.changed));
    }
    colors.extend(p.fields.iter().enumerate().map(|(i, &c)| (format!("fields[{i}]"), c)));
    colors
}

/// WCAG AA: body text needs a contrast of at least 4.5:1 on the backgrounds
/// egui paints text on (panel, window, text field), in every theme.
#[test]
fn every_text_colour_meets_wcag_aa_in_every_theme() {
    let mut problems = Vec::new();
    for id in [ThemeId::Light, ThemeId::Dark, ThemeId::Phosphor] {
        let visuals = appearance::visuals(id);
        for bg in [visuals.panel_fill, visuals.window_fill, visuals.extreme_bg_color] {
            for (what, color) in text_colors(id.palette()) {
                let ratio = contrast(color, bg);
                if ratio < 4.5 {
                    problems.push(format!("{id:?}.{what} {color:?} on {bg:?}: {ratio:.2}:1"));
                }
            }
        }
    }
    assert!(problems.is_empty(), "text colours below 4.5:1:\n{}", problems.join("\n"));
}

/// The editor's galley is stacked from separately coloured lines; the audit
/// must still see each token's colour (not just the default text colour).
#[test]
fn the_audit_sees_the_editors_syntax_colours() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let mut h = busy_harness(theme);
        let mut panel = editor::EditorPanel::new();
        h.frames(3, |ui, cx| panel.ui(ui, cx));
        let pal = crate::theme::palette_ctx(&h.ctx);
        assert_eq!(pal.id, theme_id(theme));
        for (token, color) in [
            ("main:", pal.syn_label),
            ("li", pal.syn_pseudo),
            ("$v0", pal.syn_register),
            ("# comment", pal.syn_comment),
            (".data", pal.syn_directive),
            ("\"hi\"", pal.syn_string),
        ] {
            // Neighbouring tokens of the same colour form one run ("$v0, 4" when registers and numbers share the ink).
            let starts_run =
                |t: &str| t.strip_prefix(token).is_some_and(|rest| rest.is_empty() || rest.starts_with([',', ' ']));
            assert!(
                h.colored.iter().any(|(t, c)| starts_run(t) && *c == color),
                "{theme:?}: {token:?} not seen in {color:?}: {:?}",
                h.colored
            );
        }
    }
}

#[test]
fn contrast_measure() {
    assert!(contrast(Color32::BLACK, Color32::WHITE) > 20.0);
    assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 1e-3);
    // The dark theme's PC marker amber would be unreadable on a light background.
    assert!(contrast(crate::theme::DARK.pc_marker, Color32::from_gray(248)) < MIN_CONTRAST);
    assert!(contrast(crate::theme::LIGHT.syn_instruction, Color32::from_gray(248)) > 4.0);
    assert_eq!(over(Color32::TRANSPARENT, Color32::WHITE), Color32::WHITE);
}
