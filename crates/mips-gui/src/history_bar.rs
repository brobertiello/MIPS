//! The Run stage's 30 px history bar (RC §5): the recorded steps, breakpoint
//! ticks and the rewind knob.
//!
//! Transitional (HOOKS): the bar with its `HISTORY` label and the step label
//! only. R-STORY adds the track, the knob, the hatched recorded future, the
//! breakpoint ticks, rewinding by drag and the full label table (wave 4).

use crate::panels::Action;
use crate::run_loop::group_thousands;
use crate::run_state::{Phase, RunView};
use crate::settings::Settings;
use crate::theme::palette;
use crate::wb::{self, TypeRole};
use eframe::egui::{Align, Layout, Sense, Ui, UiBuilder, vec2};
use mips_core::Machine;

/// What the history bar reads.
pub struct HistoryBarCtx<'a> {
    pub machine: &'a Machine,
    pub run_view: &'a RunView,
    pub settings: &'a Settings,
}

/// Horizontal padding of the bar (design px, scaled).
const PAD_X: f32 = 20.0;

/// Draw the bar; returns `Action::RewindTo(step)` while the knob is dragged.
pub fn show(ui: &mut Ui, cx: &HistoryBarCtx) -> Option<Action> {
    let p = palette(ui);
    let m = wb::metrics(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), m.history_h), Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, p.panel);
    let border = p.frame;
    painter.hline(rect.x_range(), rect.top() + border.width / 2.0, border);

    let inner = rect.shrink2(vec2(PAD_X * m.s, 0.0));
    let mut bar = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
    bar.set_clip_rect(rect);
    bar.label(wb::text::rich(&bar, TypeRole::Section, "HISTORY").strong().color(p.ink));
    bar.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.label(wb::text::rich(ui, TypeRole::Values, step_label(cx)).color(p.ink));
    });
    None
}

/// The label at the right end of the bar: where the run is in its recorded
/// history (the basic rows of the RC §5 table).
pub fn step_label(cx: &HistoryBarCtx) -> String {
    let steps = cx.machine.stats.instructions;
    let n = group_thousands(steps);
    let limit = cx.machine.history.limit();
    if limit == 0 {
        return "not recording · limit 0 steps".to_string();
    }
    match &cx.run_view.situation.phase {
        Phase::Idle => "nothing recorded yet".to_string(),
        Phase::Ready => format!("step 0 · nothing recorded yet · keeps up to {}", group_thousands(limit as u64)),
        Phase::Running { sleeping, .. } => {
            let mut label = format!("recording · {n} steps");
            if sleeping.is_some() {
                label.push_str(" (sleep adds none)");
            }
            if steps > limit as u64 {
                label.push_str(&format!(" (Back keeps the newest {})", group_thousands(limit as u64)));
            }
            label
        }
        Phase::Paused | Phase::Waiting(_) if cx.machine.history.len() >= limit => {
            format!("step {n} · history full, oldest dropped")
        }
        Phase::Paused | Phase::Waiting(_) => format!("step {n}"),
        Phase::Finished { .. } | Phase::DroppedOff | Phase::Stopped(_) => format!("{n} steps recorded"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::testing::reference::Harness;
    use crate::run_state::RunSituation;
    use mips_core::MachineConfig;
    use std::sync::Arc;
    use std::time::Duration;

    fn machine(limit: usize, steps: usize) -> Machine {
        let src = "main: addi $t0, $t0, 1\nj main\n";
        let program = mips_core::assemble(src, &mips_core::AsmOptions::default()).expect("assembles");
        let mut machine = Machine::new(MachineConfig { history_limit: limit, ..MachineConfig::default() });
        machine.load(Arc::new(program));
        for _ in 0..steps {
            machine.step();
        }
        machine
    }

    fn label(machine: &Machine, phase: Phase) -> String {
        let run_view = RunView { situation: RunSituation { phase, ..RunSituation::default() }, ..RunView::default() };
        let settings = Settings::default();
        step_label(&HistoryBarCtx { machine, run_view: &run_view, settings: &settings })
    }

    #[test]
    fn labels_follow_the_phase() {
        assert_eq!(label(&machine(50_000, 0), Phase::Ready), "step 0 · nothing recorded yet · keeps up to 50,000");
        let m = machine(50_000, 52);
        assert_eq!(label(&m, Phase::Paused), "step 52");
        assert_eq!(label(&m, Phase::Running { goal: None, sleeping: None }), "recording · 52 steps");
        let sleeping = Phase::Running { goal: None, sleeping: Some(Duration::from_millis(5)) };
        assert_eq!(label(&m, sleeping), "recording · 52 steps (sleep adds none)");
        assert_eq!(label(&m, Phase::Finished { code: 0, exit2: false }), "52 steps recorded");
        assert_eq!(label(&m, Phase::DroppedOff), "52 steps recorded");
        // Past the limit: the oldest steps are dropped.
        let full = machine(10, 1_204);
        assert_eq!(label(&full, Phase::Paused), "step 1,204 · history full, oldest dropped");
        let run = Phase::Running { goal: None, sleeping: None };
        assert_eq!(label(&full, run), "recording · 1,204 steps (Back keeps the newest 10)");
        // History off.
        assert_eq!(label(&machine(0, 52), Phase::Paused), "not recording · limit 0 steps");
    }

    #[test]
    fn draws_the_history_label_and_the_step_label() {
        let mut h = Harness::new();
        h.machine = machine(50_000, 7);
        h.run_view.situation.phase = Phase::Paused;
        let mut action = None;
        h.frame(Vec::new(), |ui, cx| {
            let bar = HistoryBarCtx { machine: cx.machine, run_view: cx.run_view, settings: cx.settings };
            action = show(ui, &bar);
        });
        assert_eq!(action, None, "rewinding comes with the track (R-STORY)");
        assert!(h.texts.iter().any(|t| t == "HISTORY"), "{:?}", h.texts);
        assert!(h.texts.iter().any(|t| t == "step 7"), "{:?}", h.texts);
    }

    /// The labels' middle dot is in the fonts or painted (PLAN §0 rule 5).
    #[test]
    fn label_glyphs_are_drawable() {
        let ctx = eframe::egui::Context::default();
        crate::panels::testing::install(&ctx);
        ctx.run_ui(eframe::egui::RawInput::default(), |_| {}).textures_delta.clear();
        let missing = wb::text::missing_glyphs(&ctx, &eframe::egui::FontFamily::Monospace, "step 0 · nothing");
        assert!(missing.iter().all(|&ch| wb::icons::glyph_icon(ch).is_some()), "{missing:?}");
    }
}
