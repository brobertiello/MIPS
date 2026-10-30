//! The Run stage's controls (RC §4): what each header button shows, whether
//! it is enabled and what it does. The header renders them.
//!
//! Transitional (CONTRACTS): today's enablement with plain labels. HOOKS
//! completes the RC §4 table (stub → HOOKS); its output is frozen from wave 2.

use crate::commands::UiState;
use crate::panels::Action;
use crate::run_loop::speed_short;
use crate::run_state::{Phase, RunSituation};

/// One control: label, key, enablement, tooltip and action.
#[derive(Clone, Debug, PartialEq)]
pub struct Ctl {
    pub label: &'static str,
    pub key: &'static str,
    pub enabled: bool,
    pub tip: String,
    /// The two-line tip of a disabled control: (title, note).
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

/// The primary button's fill.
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
    /// "Speed 30/s".
    pub speed: String,
    /// "Breakpoints 3".
    pub breakpoints: String,
}

fn ctl(label: &'static str, key: &'static str, enabled: bool, tip: &str, why: &str, action: Action) -> Ctl {
    Ctl {
        label,
        key,
        enabled,
        tip: tip.to_string(),
        disabled_tip: (!enabled).then(|| (why.to_string(), String::new())),
        action,
    }
}

/// The Run controls for the situation.
pub fn run_controls(ui: &UiState, sit: &RunSituation, speed: u32, breakpoints: usize) -> RunControls {
    // stub → HOOKS: the RC §4 labels, styles and two-line tips.
    let step_why = ui.step_disabled_reason();
    let primary = match &sit.phase {
        Phase::Running { .. } => Primary {
            kind: PrimaryKind::Pause,
            style: PrimaryStyle::Pause,
            label: "Pause",
            key: "F6",
            action: Action::Pause,
        },
        Phase::Paused | Phase::Waiting(_) => Primary {
            kind: PrimaryKind::Continue,
            style: PrimaryStyle::Primary,
            label: "Continue",
            key: "F5",
            action: Action::Run,
        },
        Phase::Finished { .. } | Phase::DroppedOff | Phase::Stopped(_) => Primary {
            kind: PrimaryKind::RunAgain,
            style: PrimaryStyle::Primary,
            label: "Run again",
            key: "F5",
            action: Action::RunAgain,
        },
        Phase::Idle | Phase::Ready => Primary {
            kind: PrimaryKind::Run,
            style: PrimaryStyle::Primary,
            label: "Run",
            key: "F5",
            action: Action::Run,
        },
    };
    RunControls {
        back: ctl(
            "Back",
            "F8",
            ui.can_step_back(),
            "Undo the last instruction (F8).",
            ui.step_back_disabled_reason(),
            Action::StepBack,
        ),
        step: ctl("Step", "F7", ui.can_step(), "Execute one instruction (F7).", step_why, Action::Step),
        over: ctl("Over", "F10", ui.can_step_over(), "Step over a call (F10).", step_why, Action::StepOver),
        out: ctl("Out", "F11", ui.can_step_over(), "Step out of the function (F11).", step_why, Action::StepOut),
        reset: ctl(
            "Reset",
            "F12",
            ui.can_reset(),
            "Reset the program (F12).",
            "Assemble a program first (F3).",
            Action::Reset,
        ),
        primary,
        speed: format!("Speed {}", speed_short(speed)),
        breakpoints: format!("Breakpoints {breakpoints}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status_bar::StatusKind;

    #[test]
    fn controls_follow_the_ui_state() {
        let ui = UiState { loaded: true, has_source: true, status: StatusKind::Ready, ..Default::default() };
        let sit = RunSituation { phase: Phase::Ready, ..Default::default() };
        let c = run_controls(&ui, &sit, 30, 2);
        assert!(c.step.enabled && !c.back.enabled && c.reset.enabled);
        assert_eq!(c.primary.kind, PrimaryKind::Run);
        assert_eq!((c.speed.as_str(), c.breakpoints.as_str()), ("Speed 30/s", "Breakpoints 2"));
        let running = RunSituation { phase: Phase::Running { goal: None, sleeping: None }, ..Default::default() };
        assert_eq!(run_controls(&ui, &running, 0, 0).primary.action, Action::Pause);
    }
}
