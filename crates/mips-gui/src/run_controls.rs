//! The Run stage's controls (RC §4): what each header button shows, whether
//! it is enabled and what it does. The header renders them.
//!
//! The output of [`run_controls`] is frozen from the wave-2 merge on: the
//! header (SHELL-HEADER) and the run model (RUN-MODEL) rely on it. Labels
//! carry the design's glyphs (`◀ Back`, `▶ Run`, `❚❚ Pause`, `↻ Run again`,
//! `Speed 30/s ▾`); the header draws them with `wb::text::label_with_glyphs`,
//! which paints the glyphs egui's fonts lack.

use crate::commands::UiState;
use crate::panels::Action;
use crate::run_loop::speed_short;
use crate::run_state::{Phase, RunSituation};

/// Note under the Back tip when nothing has run yet (RC §4).
pub const BACK_NOTHING_NOTE: &str =
    "Back is disabled until something has run. Pressing F8 anyway shows the warning in the status bar.";
/// Note under the Back tip when step-back history is off (RC §4).
pub const BACK_HISTORY_OFF_NOTE: &str = "0 turns undo off (slightly faster). Each remembered step takes about 0.75 KB.";

/// One control: label, key, enablement, tooltip and action.
#[derive(Clone, Debug, PartialEq)]
pub struct Ctl {
    pub label: &'static str,
    pub key: &'static str,
    pub enabled: bool,
    /// The tooltip of the enabled control.
    pub tip: String,
    /// The tip of a disabled control: (title, note). `None` while enabled; an
    /// empty note means a plain one-line tip, otherwise the dark two-line tip.
    pub disabled_tip: Option<(String, String)>,
    pub action: Action,
}

/// What the primary button does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimaryKind {
    Run,
    Continue,
    Pause,
    RunAgain,
}

/// The primary button's fill: `primary`, `pause` or `ok` (success-primary).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimaryStyle {
    Primary,
    Pause,
    Ok,
}

/// The primary button (Run / Continue / Pause / Run again).
#[derive(Clone, Debug, PartialEq)]
pub struct Primary {
    pub kind: PrimaryKind,
    pub style: PrimaryStyle,
    pub label: &'static str,
    pub key: &'static str,
    pub action: Action,
}

/// Every Run control.
#[derive(Clone, Debug, PartialEq)]
pub struct RunControls {
    pub back: Ctl,
    pub step: Ctl,
    pub over: Ctl,
    pub out: Ctl,
    pub reset: Ctl,
    pub primary: Primary,
    /// The Speed button: `Speed 30/s ▾`, `Speed 1,000/s ▾`, `Speed Max ▾` (the
    /// setting, also while a Step Over / Out runs at maximum speed).
    pub speed: String,
    /// The Breakpoints button: `Breakpoints 3` (enabled + disabled, also when 0).
    pub breakpoints: String,
}

/// A control with its tooltip and, when disabled, its tip.
fn ctl(
    label: &'static str,
    key: &'static str,
    enabled: bool,
    tip: &str,
    disabled_tip: (&str, &str),
    action: Action,
) -> Ctl {
    Ctl {
        label,
        key,
        enabled,
        tip: tip.to_string(),
        disabled_tip: (!enabled).then(|| (disabled_tip.0.to_string(), disabled_tip.1.to_string())),
        action,
    }
}

/// The primary button for the phase (RC §4 "Primary per phase").
fn primary(phase: &Phase) -> Primary {
    let (kind, style, label, key, action) = match phase {
        Phase::Idle | Phase::Ready => (PrimaryKind::Run, PrimaryStyle::Primary, "▶ Run", "F5", Action::Run),
        Phase::Paused | Phase::Waiting(_) => {
            (PrimaryKind::Continue, PrimaryStyle::Primary, "Continue", "F5", Action::Run)
        }
        Phase::Running { .. } => (PrimaryKind::Pause, PrimaryStyle::Pause, "❚❚ Pause", "F6", Action::Pause),
        Phase::Finished { code: 0, .. } => {
            (PrimaryKind::RunAgain, PrimaryStyle::Ok, "↻ Run again", "F5", Action::RunAgain)
        }
        Phase::Finished { .. } | Phase::DroppedOff | Phase::Stopped(_) => {
            (PrimaryKind::RunAgain, PrimaryStyle::Primary, "↻ Run again", "F5", Action::RunAgain)
        }
    };
    Primary { kind, style, label, key, action }
}

/// The Run controls for the situation (RC §4, SS §6.4).
///
/// Enablement follows the `UiState` rules (`can_step_back`, `can_step`,
/// `can_step_over`, `can_reset`). Back is also enabled while the program
/// waits for input with something to undo (board `input`): the shell keeps
/// its run active during the wait, and Back stops it first. For the same
/// reason the disabled tips during a wait give the waiting program's reasons
/// ("waiting for input"), not a running one's ("Pause the program (F6)").
pub fn run_controls(ui: &UiState, sit: &RunSituation, speed: u32, breakpoints: usize) -> RunControls {
    let waiting = matches!(sit.phase, Phase::Waiting(_));
    let back_on = ui.can_step_back() || (waiting && ui.can_undo);
    // While a run waits for input, the controls are off only for the reasons of a waiting program.
    let why = UiState { running: ui.running && !waiting, waiting: ui.waiting || waiting, ..ui.clone() };
    let back_note = if why.running {
        ""
    } else if !ui.history_enabled {
        BACK_HISTORY_OFF_NOTE
    } else {
        BACK_NOTHING_NOTE
    };
    let step_why = why.step_disabled_reason();
    RunControls {
        back: ctl(
            "◀ Back",
            "F8",
            back_on,
            "Step Back (F8): undo the last instruction, restoring registers, memory and output.",
            (why.step_back_disabled_reason(), back_note),
            Action::StepBack,
        ),
        step: ctl(
            "Step",
            "F7",
            ui.can_step(),
            "Step (F7): execute exactly one instruction, then pause.",
            (step_why, ""),
            Action::Step,
        ),
        over: ctl(
            "Over",
            "F10",
            ui.can_step_over(),
            "Step over (F10): execute one instruction; a call (jal, jalr, bal) runs until it returns, so you stay \
             in the current function. Breakpoints inside the call still stop it.",
            (step_why, ""),
            Action::StepOver,
        ),
        out: ctl(
            "Out",
            "F11",
            ui.can_step_over(),
            "Step out (F11): run until the current function returns (jr $ra) and stop in its caller, just after \
             the call.",
            (step_why, ""),
            Action::StepOut,
        ),
        reset: ctl(
            "Reset",
            "F12",
            ui.can_reset(),
            "Reset (F12): reload the program and start again from the beginning.",
            ("Nothing to reset: assemble a program first (F3).", ""),
            Action::Reset,
        ),
        primary: primary(&sit.phase),
        speed: format!("Speed {} ▾", speed_short(speed)),
        breakpoints: format!("Breakpoints {breakpoints}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_state::{GoalKind, Stop};
    use crate::status_bar::StatusKind;
    use mips_core::{ExceptionCause, IoRequest};
    use std::time::Duration;

    /// The `UiState` the app builds for a loaded program.
    fn loaded(status: StatusKind) -> UiState {
        UiState { loaded: true, has_source: true, can_undo: true, status, ..Default::default() }
    }

    fn running(status: StatusKind) -> UiState {
        UiState { running: true, ..loaded(status) }
    }

    fn halted(code: Option<i32>) -> UiState {
        let status = code.map_or(StatusKind::Error, StatusKind::Finished);
        UiState { halted: true, ..loaded(status) }
    }

    fn sit(phase: Phase) -> RunSituation {
        RunSituation { phase, ..RunSituation::default() }
    }

    fn mem_fault(text_store: bool) -> Phase {
        let cause = ExceptionCause::AddressStore;
        Phase::Stopped(Stop::MemFault { cause, pc: 0x0040_0010, addr: 0x7fff_effa, align: 4, text_store })
    }

    /// Which of Back, Step, Over, Out, Reset are disabled.
    fn off(c: &RunControls) -> [bool; 5] {
        [&c.back, &c.step, &c.over, &c.out, &c.reset].map(|ctl| !ctl.enabled)
    }

    const NONE: [bool; 5] = [false; 5];
    const STEPS: [bool; 5] = [false, true, true, true, false];
    const RUNNING: [bool; 5] = [true, true, true, true, false];
    const BACK: [bool; 5] = [true, false, false, false, false];

    /// One design state of RC §2.2 / SS §6.4.
    struct Row {
        state: &'static str,
        ui: UiState,
        phase: Phase,
        /// The speed setting and the breakpoint total.
        speed: u32,
        breakpoints: usize,
        /// Disabled: Back, Step, Over, Out, Reset.
        off: [bool; 5],
        /// Primary label, key and fill.
        primary: (&'static str, &'static str, PrimaryStyle),
        speed_label: &'static str,
    }

    const CONTINUE: (&str, &str, PrimaryStyle) = ("Continue", "F5", PrimaryStyle::Primary);
    const RUN: (&str, &str, PrimaryStyle) = ("▶ Run", "F5", PrimaryStyle::Primary);
    const PAUSE: (&str, &str, PrimaryStyle) = ("❚❚ Pause", "F6", PrimaryStyle::Pause);
    const AGAIN: (&str, &str, PrimaryStyle) = ("↻ Run again", "F5", PrimaryStyle::Primary);
    const AGAIN_OK: (&str, &str, PrimaryStyle) = ("↻ Run again", "F5", PrimaryStyle::Ok);

    /// A row at the boards' usual speed (30/s) with one breakpoint.
    fn row(
        state: &'static str,
        ui: UiState,
        phase: Phase,
        off: [bool; 5],
        primary: (&'static str, &'static str, PrimaryStyle),
    ) -> Row {
        Row { state, ui, phase, speed: 30, breakpoints: 1, off, primary, speed_label: "Speed 30/s ▾" }
    }

    /// Every design state (the boards `WbRun state=…`) plus Idle.
    #[test]
    fn controls_match_every_design_state() {
        let paused = || loaded(StatusKind::Paused);
        let ready_fresh = UiState { can_undo: false, ..loaded(StatusKind::Ready) };
        let history_off = UiState { can_undo: false, history_enabled: false, ..paused() };
        let waiting = UiState { waiting: true, ..running(StatusKind::WaitingForInput) };
        let idle = UiState { has_source: true, ..UiState::default() };
        let run = |goal| Phase::Running { goal, sleeping: None };
        let sleeping = Phase::Running { goal: None, sleeping: Some(Duration::from_millis(312)) };
        let stopped = |stop| Phase::Stopped(stop);
        let pc = 0x0040_0020;
        let rows = vec![
            row("paused", paused(), Phase::Paused, NONE, CONTINUE),
            Row {
                speed: 0,
                breakpoints: 0,
                speed_label: "Speed Max ▾",
                ..row("running", running(StatusKind::Running), run(None), RUNNING, PAUSE)
            },
            Row {
                breakpoints: 2,
                ..row("breakpoint", loaded(StatusKind::PausedAtBreakpoint), Phase::Paused, NONE, CONTINUE)
            },
            row("exception", halted(None), mem_fault(false), STEPS, AGAIN),
            row("exited", halted(Some(0)), Phase::Finished { code: 0, exit2: false }, STEPS, AGAIN_OK),
            row("rewound", paused(), Phase::Paused, NONE, CONTINUE),
            Row { breakpoints: 14, ..row("stress", paused(), Phase::Paused, NONE, CONTINUE) },
            row("input", waiting, Phase::Waiting(IoRequest::ReadInt), STEPS, CONTINUE),
            Row { speed: 0, speed_label: "Speed Max ▾", ..row("paused6", paused(), Phase::Paused, NONE, CONTINUE) },
            row("sleeping", running(StatusKind::Sleeping), sleeping, RUNNING, PAUSE),
            row("handler", paused(), Phase::Paused, NONE, CONTINUE),
            row("interrupt", paused(), Phase::Paused, NONE, CONTINUE),
            row("stuck", paused(), Phase::Paused, NONE, CONTINUE),
            row("exit2", halted(Some(3)), Phase::Finished { code: 3, exit2: true }, STEPS, AGAIN),
            row("badjump", halted(None), stopped(Stop::BadJump { from: None, target: 0 }), STEPS, AGAIN),
            row("syscallerr", halted(None), stopped(Stop::InvalidSyscall { pc, service: 99 }), STEPS, AGAIN),
            row(
                "falloff",
                UiState { halted: true, ..loaded(StatusKind::FinishedDroppedOff) },
                Phase::DroppedOff,
                STEPS,
                AGAIN,
            ),
            row("overflow", halted(None), stopped(Stop::Overflow { pc }), STEPS, AGAIN),
            row("trap", halted(None), stopped(Stop::Trap { pc }), STEPS, AGAIN),
            row("brk", halted(None), stopped(Stop::Break { pc, code: 1, in_div: false }), STEPS, AGAIN),
            row("divzero", halted(None), stopped(Stop::Break { pc, code: 7, in_div: true }), STEPS, AGAIN),
            row("divraw", paused(), Phase::Paused, NONE, CONTINUE),
            row("textstore", halted(None), mem_fault(true), STEPS, AGAIN),
            row("histstart", ready_fresh, Phase::Ready, BACK, RUN),
            row("histoff", history_off, Phase::Paused, BACK, CONTINUE),
            Row {
                breakpoints: 0,
                ..row("stepover", running(StatusKind::Running), run(Some(GoalKind::Over)), RUNNING, PAUSE)
            },
            Row { breakpoints: 0, ..row("stepout", paused(), Phase::Paused, NONE, CONTINUE) },
            Row {
                breakpoints: 0,
                ..row("outmain", running(StatusKind::Running), run(Some(GoalKind::Out)), RUNNING, PAUSE)
            },
            // SS §6.4: nothing assembled; Run and Step assemble first.
            Row { breakpoints: 0, ..row("idle", idle, Phase::Idle, [true, false, false, false, true], RUN) },
        ];
        assert_eq!(rows.len(), 29, "the 28 design states and Idle");
        for r in rows {
            let c = run_controls(&r.ui, &sit(r.phase), r.speed, r.breakpoints);
            let state = r.state;
            assert_eq!(off(&c), r.off, "{state}: disabled Back, Step, Over, Out, Reset");
            assert_eq!((c.primary.label, c.primary.key, c.primary.style), r.primary, "{state}");
            assert_eq!(c.speed, r.speed_label, "{state}");
            assert_eq!(c.breakpoints, format!("Breakpoints {}", r.breakpoints), "{state}");
            for ctl in [&c.back, &c.step, &c.over, &c.out, &c.reset] {
                assert_eq!(ctl.disabled_tip.is_some(), !ctl.enabled, "{state}: {}", ctl.label);
                assert!(!ctl.tip.is_empty(), "{state}: {}", ctl.label);
            }
        }
    }

    #[test]
    fn labels_keys_and_actions() {
        let c = run_controls(&loaded(StatusKind::Paused), &sit(Phase::Paused), 1_000, 3);
        let table: Vec<(&str, &str, Action)> = [&c.back, &c.step, &c.over, &c.out, &c.reset]
            .into_iter()
            .map(|ctl| (ctl.label, ctl.key, ctl.action.clone()))
            .collect();
        assert_eq!(
            table,
            [
                ("◀ Back", "F8", Action::StepBack),
                ("Step", "F7", Action::Step),
                ("Over", "F10", Action::StepOver),
                ("Out", "F11", Action::StepOut),
                ("Reset", "F12", Action::Reset),
            ]
        );
        assert_eq!((c.speed.as_str(), c.breakpoints.as_str()), ("Speed 1,000/s ▾", "Breakpoints 3"));
        // The prose names the commands as the menu labels do (R59, R89).
        assert!(c.over.tip.starts_with("Step over (F10): "), "{}", c.over.tip);
        assert!(c.out.tip.starts_with("Step out (F11): "), "{}", c.out.tip);
    }

    #[test]
    fn primary_kind_and_action_per_phase() {
        let ui = loaded(StatusKind::Paused);
        let primary = |phase: Phase| {
            let p = run_controls(&ui, &sit(phase), 30, 0).primary;
            (p.kind, p.action)
        };
        assert_eq!(primary(Phase::Idle), (PrimaryKind::Run, Action::Run));
        assert_eq!(primary(Phase::Ready), (PrimaryKind::Run, Action::Run));
        assert_eq!(primary(Phase::Paused), (PrimaryKind::Continue, Action::Run));
        assert_eq!(primary(Phase::Waiting(IoRequest::ReadChar)), (PrimaryKind::Continue, Action::Run));
        let running = Phase::Running { goal: Some(GoalKind::RunTo), sleeping: None };
        assert_eq!(primary(running), (PrimaryKind::Pause, Action::Pause));
        let finished = Phase::Finished { code: 0, exit2: false };
        assert_eq!(primary(finished), (PrimaryKind::RunAgain, Action::RunAgain));
        assert_eq!(primary(Phase::DroppedOff), (PrimaryKind::RunAgain, Action::RunAgain));
        let other = Phase::Stopped(Stop::Other { pc: 0, message: "x".into() });
        assert_eq!(primary(other), (PrimaryKind::RunAgain, Action::RunAgain));
    }

    /// RC §4: Back's two-line tips, verbatim.
    #[test]
    fn back_tips_name_the_reason() {
        let fresh = UiState { can_undo: false, ..loaded(StatusKind::Ready) };
        let c = run_controls(&fresh, &sit(Phase::Ready), 30, 0);
        assert_eq!(
            c.back.disabled_tip,
            Some(("Nothing to undo yet: no instruction has been executed.".into(), BACK_NOTHING_NOTE.into()))
        );
        let off = UiState { can_undo: false, history_enabled: false, ..loaded(StatusKind::Paused) };
        let c = run_controls(&off, &sit(Phase::Paused), 30, 0);
        assert_eq!(
            c.back.disabled_tip,
            Some(("Step back is off: set a history limit above 0 in Settings.".into(), BACK_HISTORY_OFF_NOTE.into()))
        );
        // While running the tip is a plain one-liner.
        let run = running(StatusKind::Running);
        let c = run_controls(&run, &sit(Phase::Running { goal: None, sleeping: None }), 30, 0);
        assert_eq!(c.back.disabled_tip, Some(("Pause the program (F6) before stepping back.".into(), String::new())));
        assert_eq!(c.step.disabled_tip, Some(("Pause the program (F6) before stepping.".into(), String::new())));
        // Waiting with nothing to undo keeps Back off, for a paused program's reason.
        let waiting = UiState { waiting: true, can_undo: false, ..running(StatusKind::WaitingForInput) };
        let c = run_controls(&waiting, &sit(Phase::Waiting(IoRequest::ReadInt)), 30, 0);
        assert!(!c.back.enabled);
        assert_eq!(
            c.back.disabled_tip,
            Some(("Nothing to undo yet: no instruction has been executed.".into(), BACK_NOTHING_NOTE.into()))
        );
        // Step, Over and Out name the wait, not a run to pause (pausing would not enable them).
        let input = "The program is waiting for input: type it in the Console (or answer the dialog).";
        for ctl in [&c.step, &c.over, &c.out] {
            assert_eq!(ctl.disabled_tip, Some((input.into(), String::new())), "{}", ctl.label);
        }
        assert!(c.reset.enabled && c.reset.disabled_tip.is_none());
    }

    /// Every non-ASCII character of these labels is either in the fonts or
    /// painted by `wb::text::label_with_glyphs` (PLAN §0 rule 5).
    #[test]
    fn label_glyphs_are_drawable() {
        let ctx = eframe::egui::Context::default();
        crate::panels::testing::install(&ctx);
        ctx.run_ui(eframe::egui::RawInput::default(), |_| {}).textures_delta.clear();
        let family = eframe::egui::FontFamily::Proportional;
        for text in ["◀ Back", "▶ Run", "❚❚ Pause", "↻ Run again", "Speed 30/s ▾"] {
            for ch in crate::wb::text::missing_glyphs(&ctx, &family, text) {
                assert!(crate::wb::icons::glyph_icon(ch).is_some(), "{ch:?} in {text:?} cannot be drawn");
            }
            for ch in text.chars().filter(|c| !c.is_ascii()) {
                assert!(crate::wb::icons::glyph_icon(ch).is_some(), "{ch:?} in {text:?} has no painted icon");
            }
        }
    }
}
