//! The Assemble header table (WA §5.2, SS §6.3), the build state and the
//! dock-wide stale strip, with hand-built inputs.

use super::*;
use crate::header::fixtures::{self, Fixture};
use crate::panels::testing::TestCtx;
use crate::settings::ThemeChoice;
use eframe::egui;

/// (label, icon, key, enabled) of the three controls.
fn controls(h: &StageHeader) -> Vec<(&str, Option<Icon>, Option<&str>, bool)> {
    h.controls.iter().map(|c| (c.label.as_str(), c.icon, c.key.as_deref(), c.enabled)).collect()
}

/// (label, enabled, action) of the primary.
fn primary(h: &StageHeader) -> (&str, bool, &HeaderAction) {
    (h.primary.label.as_str(), h.primary.enabled, &h.primary.action)
}

fn hint(h: &StageHeader) -> Option<(&str, Tone)> {
    h.hint.as_ref().map(|(t, tone)| (t.as_str(), *tone))
}

const RUN: HeaderAction = HeaderAction::Cmd(Command::Act(Action::Run));

#[test]
fn ok_header() {
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    let h = header(&fx.inputs());
    assert_eq!(
        controls(&h),
        [
            ("Re-assemble", Some(Icon::Refresh), Some("F3"), true),
            ("Export dump…", None, None, true),
            ("Back to edit", None, None, true)
        ]
    );
    assert_eq!(h.controls[0].action, HeaderAction::Cmd(Command::Act(Action::Assemble)));
    assert_eq!(h.controls[1].action, HeaderAction::ExportMenu);
    assert_eq!(h.controls[2].action, HeaderAction::Cmd(Command::Act(Action::SwitchStage(Stage::Write))));
    assert_eq!(primary(&h), ("Start run", true, &RUN));
    assert_eq!((h.primary.key.as_deref(), h.primary.kind), (Some("F5"), ButtonKind::Primary));
    assert_eq!(hint(&h), Some(("or Step F7 to begin one instruction at a time", Tone::Muted)));
    // After the program finished, Start run starts over.
    let mut halted = fx;
    halted.ui.halted = true;
    assert_eq!(header(&halted.inputs()).primary.action, HeaderAction::Cmd(Command::Act(Action::RunAgain)));
}

#[test]
fn warnings_header() {
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 5);
    let h = header(&fx.inputs());
    assert_eq!(primary(&h), ("Start run", true, &RUN));
    assert_eq!(hint(&h), Some(("5 warnings — they don’t block Run", Tone::Warn)));
    let one = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 1);
    assert_eq!(hint(&header(&one.inputs())), Some(("1 warning — it doesn’t block Run", Tone::Warn)));
}

#[test]
fn stale_header() {
    let mut fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).stale(2);
    let h = header(&fx.inputs());
    assert!(controls(&h).iter().all(|c| c.3), "every control on");
    assert_eq!(primary(&h), ("Re-assemble & run", true, &RUN));
    assert_eq!(hint(&h), Some(("running old code is not allowed", Tone::Hi)));
    fx.settings.auto_assemble = false;
    let h = header(&fx.inputs());
    assert_eq!(primary(&h), ("Run old build", true, &RUN));
    assert_eq!(hint(&h), Some(("auto-assemble is off — F3 re-assembles", Tone::Hi)));
}

#[test]
fn failed_header() {
    for missing in [&[][..], &["lib.asm"][..]] {
        let mut fx = Fixture::new(fixtures::FACT).failed(&["fact.asm"], 3, 1, missing);
        let h = header(&fx.inputs());
        assert_eq!(
            controls(&h),
            [
                ("Re-assemble", Some(Icon::Refresh), Some("F3"), true),
                ("Export dump…", None, None, false),
                ("Back to edit", None, None, true)
            ]
        );
        assert_eq!(h.controls[1].disabled_reason.as_deref(), Some(EXPORT_FAILED_REASON));
        assert_eq!(primary(&h), ("Start run", false, &RUN));
        assert!(h.primary.disabled_reason.is_some());
        assert_eq!(hint(&h), Some(("fix 3 errors first", Tone::Error)));
        // D18 + D22: the last good build is still loaded and auto-assemble is off.
        fx.kept_build_at = Some(fixtures::built_at());
        fx.settings.auto_assemble = false;
        let h = header(&fx.inputs());
        assert_eq!(primary(&h), ("Run old build", true, &RUN));
        assert_eq!(hint(&h), Some(("fix 3 errors first", Tone::Error)));
        // With auto-assemble on, F5 would assemble again and fail: off.
        fx.settings.auto_assemble = true;
        assert!(!header(&fx.inputs()).primary.enabled);
    }
    let one = Fixture::new(fixtures::FACT).failed(&["fact.asm"], 1, 0, &[]);
    assert_eq!(hint(&header(&one.inputs())), Some(("fix 1 error first", Tone::Error)));
}

#[test]
fn not_assembled_header() {
    let mut fx = Fixture::new(fixtures::FACT);
    let h = header(&fx.inputs());
    assert_eq!(
        controls(&h),
        [("Assemble", None, Some("F3"), true), ("Export dump…", None, None, false), ("Back to edit", None, None, true)]
    );
    assert_eq!(h.controls[1].disabled_reason.as_deref(), Some(EXPORT_NONE_REASON));
    // F5 assembles first.
    assert_eq!(primary(&h), ("Start run", true, &RUN));
    assert_eq!(hint(&h), Some(("press F3 to see the machine code", Tone::Muted)));
    fx.settings.auto_assemble = false;
    assert!(!header(&fx.inputs()).primary.enabled);
    // A blank document has nothing to assemble.
    let blank = header(&Fixture::empty().inputs());
    assert!(!blank.controls[0].enabled && !blank.primary.enabled);
    assert_eq!(hint(&blank), Some(("nothing to assemble yet", Tone::Muted)));
}

#[test]
fn build_state_follows_the_last_build() {
    let fx = Fixture::new(fixtures::FACT);
    assert_eq!(build_state(&fx.doc, &fx.ui), BuildState::None);
    let fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 2);
    assert_eq!(build_state(&fx.doc, &fx.ui), BuildState::Ok { warnings: 2 });
    let fx = fx.stale(1);
    assert_eq!(build_state(&fx.doc, &fx.ui), BuildState::Stale);
    let mut fx = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0);
    fx.doc.includes_changed = true;
    assert_eq!(build_state(&fx.doc, &fx.ui), BuildState::Stale);
    let fx = Fixture::new(fixtures::FACT).failed(&["fact.asm"], 2, 1, &["a.asm", "b.asm"]);
    assert_eq!(build_state(&fx.doc, &fx.ui), BuildState::Failed { errors: 2, warnings: 1, missing: 2 });
    // Without a build report, the shell's AsmState decides.
    let mut fx = Fixture::new(fixtures::FACT);
    fx.ui.asm = AsmState::Failed { errors: 4, warnings: 0, missing_include: true };
    assert_eq!(build_state(&fx.doc, &fx.ui), BuildState::Failed { errors: 4, warnings: 0, missing: 1 });
    fx.ui.asm = AsmState::Stale { edits: 3 };
    assert_eq!(build_state(&fx.doc, &fx.ui), BuildState::Stale);
}

#[test]
fn run_is_available_unless_blank_or_failed() {
    assert!(!run_available(&Fixture::empty().doc));
    assert!(run_available(&Fixture::new(fixtures::FACT).doc));
    assert!(run_available(&Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).doc));
    assert!(run_available(&Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).stale(1).doc));
    assert!(!run_available(&Fixture::new(fixtures::FACT).failed(&["fact.asm"], 1, 0, &[]).doc));
    // No report yet: the last assembly's errors decide.
    let mut fx = Fixture::new(fixtures::FACT);
    fx.doc.diagnostics = fixtures::errors(1);
    assert!(!run_available(&fx.doc));
}

#[test]
fn files_and_entry_items() {
    assert_eq!(files_item("fact.asm", &[]), "FACT.ASM");
    assert_eq!(files_item("fact.asm", &["macros.asm".into()]), "FACT.ASM + MACROS.ASM");
    assert_eq!(files_item("fact.asm", &["a.asm".into(), "b.asm".into()]), "FACT.ASM + 2 INCLUDES");
    let program = fixtures::fact_program();
    assert_eq!(entry_item(&program, true), "ENTRY main @ 0x00400000");
    let no_label = mips_core::assemble("nop\nnop\n", &mips_core::AsmOptions::default()).unwrap();
    assert_eq!(entry_item(&no_label, true), "ENTRY 0x00400000");
}

#[test]
fn stale_strip_texts() {
    assert_eq!(stale_strip_text(None, Some("10:42"), Some(2)), "source changed since 10:42 (2 edits)");
    assert_eq!(stale_strip_text(None, Some("10:42"), Some(1)), "source changed since 10:42 (1 edit)");
    assert_eq!(stale_strip_text(None, Some("10:42"), Some(0)), "source changed since 10:42");
    assert_eq!(stale_strip_text(None, None, None), "source changed");
    assert_eq!(stale_strip_text(Some("macros.asm"), Some("10:42"), Some(2)), "macros.asm changed on disk");
}

/// Draw the strip once in `tcx` (Light); returns whether it drew and the output.
fn strip_frame(ctx: &egui::Context, tcx: &mut TestCtx, events: Vec<egui::Event>) -> (bool, Rect, egui::FullOutput) {
    let mut drawn = false;
    let mut rect = Rect::NOTHING;
    let output = fixtures::run(ctx, fixtures::screen(500.0, 300.0, events), |ui| {
        let top = ui.cursor().min.y;
        drawn = stale_strip(ui, &mut tcx.cx());
        rect = Rect::from_min_max(pos2(ui.max_rect().left(), top), pos2(ui.max_rect().right(), ui.cursor().min.y));
    });
    (drawn, rect, output)
}

#[test]
fn the_stale_strip_shows_only_for_an_out_of_date_build() {
    for theme in [ThemeChoice::Light, ThemeChoice::Dark, ThemeChoice::Phosphor] {
        let ctx = fixtures::context(theme, 14.0);
        let mut tcx = TestCtx::new();
        // Nothing assembled: no strip.
        tcx.doc = Fixture::new(fixtures::FACT).doc;
        assert!(!strip_frame(&ctx, &mut tcx, Vec::new()).0);
        // Up to date: no strip.
        tcx.doc = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).doc;
        assert!(!strip_frame(&ctx, &mut tcx, Vec::new()).0);
        // Edited since: the strip, readable, and its chip re-assembles.
        tcx.doc = Fixture::new(fixtures::FACT).assembled(&["fact.asm"], 0).stale(2).doc;
        let (drawn, rect, output) = strip_frame(&ctx, &mut tcx, Vec::new());
        assert!(drawn);
        assert!(rect.height() > 20.0 && rect.width() >= 499.0, "{rect:?}");
        crate::panels::testing::audit::assert_readable(&ctx, &output);
        let p = crate::theme::ThemeId::from_visuals(&ctx.global_style().visuals).palette();
        let strip = output
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Rect(r) if r.fill == p.hi_bg => Some(r.rect),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{theme:?}: hi_bg strip"));
        // The chip (WA §5.4: padding 1 × 8, 17 px at the default size, not the
        // kit's 22 px Mini button) sits in 6 px of padding over the 1 px rule.
        let fill = if p.is_phosphor() { p.panel } else { p.primary_bg };
        let chip = output
            .shapes
            .iter()
            .find_map(|c| match &c.shape {
                egui::Shape::Rect(r) if r.fill == fill && r.rect.width() < 200.0 => Some(r.rect),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{theme:?}: the Re-assemble chip"));
        assert!(chip.height() < 20.0, "{theme:?}: {chip:?}");
        assert!((chip.top() - strip.top() - 6.0).abs() < 0.5, "{theme:?}: strip {strip:?}, chip {chip:?}");
        assert!((strip.bottom() - chip.bottom() - 7.0).abs() < 0.5, "{theme:?}: strip {strip:?}, chip {chip:?}");
        assert!((strip.right() - chip.right() - 12.0).abs() < 0.5, "{theme:?}: 12 px right padding");
        let chip = pos2(rect.right() - 30.0, rect.center().y);
        let _ = strip_frame(&ctx, &mut tcx, fixtures::click_at(chip));
        assert_eq!(tcx.actions, vec![Action::Assemble], "{theme:?}");
        tcx.actions.clear();
    }
}
