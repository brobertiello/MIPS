//! Readability audit: draws every panel in the light and the dark theme and
//! checks that all painted text contrasts with the panel background, which
//! catches colours that do not come from `theme::palette` (hard-coded
//! colours, or the dark palette used in the light theme).

pub mod run;
pub mod windows;
pub mod write_assemble;

use crate::panels::text_segment::test_support::{Harness, loaded_machine, sample_program};
use crate::panels::{LogKind, PanelCtx, bitmap, console, editor, inspector, keyboard, memory, messages, pipeline};
use crate::panels::{reference, registers, symbols, text_segment};
use eframe::egui::{self, Color32};
use mips_core::program::SourceLoc;

/// Minimum contrast ratio (WCAG definition) between text and background.
/// Real body text is far above it; this only catches colours that are
/// meant for the other theme (e.g. pale yellow on white).
const MIN_CONTRAST: f32 = 2.2;

fn linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.040_45 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

fn luminance(c: Color32) -> f32 {
    0.2126 * linear(c.r()) + 0.7152 * linear(c.g()) + 0.0722 * linear(c.b())
}

/// `fg` (premultiplied, possibly translucent) painted over the opaque `bg`.
fn over(fg: Color32, bg: Color32) -> Color32 {
    let k = 1.0 - f32::from(fg.a()) / 255.0;
    let mix = |f: u8, b: u8| (f32::from(f) + f32::from(b) * k).round().clamp(0.0, 255.0) as u8;
    Color32::from_rgb(mix(fg.r(), bg.r()), mix(fg.g(), bg.g()), mix(fg.b(), bg.b()))
}

fn contrast(a: Color32, b: Color32) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// A machine with a program that has run a few steps, plus log entries,
/// console output, breakpoints and changed registers, so that the panels
/// draw their coloured states.
fn busy_harness(theme: egui::Theme) -> Harness {
    let mut machine = loaded_machine(sample_program());
    machine.cpu.set_reg(4, mips_core::layout::DATA_BASE);
    machine.cpu.set_reg(8, 3);
    for _ in 0..6 {
        machine.step();
    }
    machine.console.print("Hello, world!\nThe answer is 42\n");
    let mut h = Harness::new(machine);
    h.ctx.set_theme(theme);
    h.run.prev_cpu = h.machine.cpu;
    h.run.prev_cpu.set_reg(8, 99);
    h.run.recent_writes.extend([mips_core::layout::DATA_BASE, mips_core::layout::DATA_BASE + 1]);
    for kind in [LogKind::Info, LogKind::Success, LogKind::Warning, LogKind::Error, LogKind::Runtime] {
        h.log.push_at(kind, format!("{kind:?} message"), SourceLoc::new(0, 2));
    }
    h.doc.text = "main:\n    li $v0, 4   # comment\n    la $a0, msg\n    syscall\n.data\nmsg: .asciiz \"hi\"\n".into();
    h
}

/// Every text run that is hard to read on the theme's backgrounds, as
/// "panel: text (colour, contrast)".
fn unreadable(h: &mut Harness, name: &str, draw: impl FnMut(&mut egui::Ui, &mut PanelCtx)) -> Vec<String> {
    h.frames(3, draw);
    assert!(h.colored.len() > 5, "{name} painted almost no text: {:?}", h.colored);
    let visuals = h.ctx.global_style().visuals.clone();
    let backgrounds = [visuals.panel_fill, visuals.extreme_bg_color, visuals.window_fill];
    h.colored
        .iter()
        .filter_map(|(text, color)| {
            let worst = backgrounds.iter().map(|bg| contrast(over(*color, *bg), *bg)).fold(f32::INFINITY, f32::min);
            (worst < MIN_CONTRAST).then(|| format!("{name}: {text:?} ({color:?}, contrast {worst:.2})"))
        })
        .collect()
}

fn audit(theme: egui::Theme) -> Vec<String> {
    let mut problems = Vec::new();
    let mut h = busy_harness(theme);
    h.frames(1, |_, _| {});
    assert_eq!(h.ctx.global_style().visuals.dark_mode, theme == egui::Theme::Dark);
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
    check!("editor", editor::EditorPanel::new(), "Find", "Go to line");
    check!("messages", messages::MessagesPanel::new());
    check!("text segment", text_segment::TextSegmentPanel::new(), "0x00400008", "Binary");
    check!("inspector", inspector::InspectorPanel::new(), "Decoder playground", "Number converter");
    check!("labels", symbols::SymbolsPanel::new());
    check!("registers", registers::RegistersPanel::new(), "Floating point", "Coprocessor 0");
    check!("memory", memory::MemoryPanel::new());
    check!("pipeline", pipeline::PipelinePanel::new());
    check!("reference", reference::ReferenceBrowser::new(), "Getting Started");
    check!("console", console::ConsolePanel::new());
    check!("bitmap", bitmap::BitmapPanel::new());
    check!("keyboard", keyboard::KeyboardPanel::new());
    // A pinned Inspector (after a click in the Text Segment).
    h.nav.inspect_addr = Some(mips_core::layout::TEXT_BASE + 12);
    check!("inspector (pinned)", inspector::InspectorPanel::new());
    // The console waiting for an integer, with an invalid line typed.
    h.machine.status = mips_core::Status::WaitingForInput(mips_core::IoRequest::ReadInt);
    check!("console (waiting)", console::ConsolePanel::new());
    problems
}

#[test]
fn every_panel_is_readable_in_the_light_theme() {
    let problems = audit(egui::Theme::Light);
    assert!(problems.is_empty(), "hard-to-read text in the light theme:\n{}", problems.join("\n"));
}

#[test]
fn every_panel_is_readable_in_the_dark_theme() {
    let problems = audit(egui::Theme::Dark);
    assert!(problems.is_empty(), "hard-to-read text in the dark theme:\n{}", problems.join("\n"));
}

/// Every palette colour that is used for text, with its name.
fn text_colors(p: &crate::theme::Palette) -> Vec<(String, Color32)> {
    let mut colors = vec![
        ("pc_marker".to_string(), p.pc_marker),
        ("changed".into(), p.changed),
        ("breakpoint".into(), p.breakpoint),
        ("error".into(), p.error),
        ("warning".into(), p.warning),
        ("success".into(), p.success),
        ("info".into(), p.info),
        ("muted".into(), p.muted),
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
    colors.extend(p.fields.iter().enumerate().map(|(i, &c)| (format!("fields[{i}]"), c)));
    colors
}

/// WCAG AA: body text needs a contrast of at least 4.5:1.
#[test]
fn every_text_colour_meets_wcag_aa_in_both_themes() {
    let mut problems = Vec::new();
    for (name, palette, visuals) in
        [("LIGHT", crate::theme::LIGHT, egui::Visuals::light()), ("DARK", crate::theme::DARK, egui::Visuals::dark())]
    {
        for bg in [visuals.panel_fill, visuals.window_fill, visuals.extreme_bg_color] {
            for (what, color) in text_colors(&palette) {
                let ratio = contrast(color, bg);
                if ratio < 4.5 {
                    problems.push(format!("{name}.{what} {color:?} on {bg:?}: {ratio:.2}:1"));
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
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let mut h = busy_harness(theme);
        let mut panel = editor::EditorPanel::new();
        h.frames(3, |ui, cx| panel.ui(ui, cx));
        let pal = crate::theme::palette_ctx(&h.ctx);
        for (token, color) in [
            ("main:", pal.syn_label),
            ("li", pal.syn_pseudo),
            ("$v0", pal.syn_register),
            ("# comment", pal.syn_comment),
            (".data", pal.syn_directive),
            ("\"hi\"", pal.syn_string),
        ] {
            assert!(
                h.colored.iter().any(|(t, c)| t == token && *c == color),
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
    // The dark theme's PC marker yellow would be unreadable on a light background.
    assert!(contrast(crate::theme::DARK.pc_marker, Color32::from_gray(248)) < MIN_CONTRAST);
    assert!(contrast(crate::theme::LIGHT.syn_instruction, Color32::from_gray(248)) > 4.0);
    assert_eq!(over(Color32::TRANSPARENT, Color32::WHITE), Color32::WHITE);
}
