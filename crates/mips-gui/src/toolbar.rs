//! The toolbar under the menu bar: execution buttons, speed control, the
//! delay-slot toggle and the status chip.

use crate::commands::{Command, SettingToggle, UiState};
use crate::panels::Action;
use crate::run_loop::{SPEED_PRESETS, speed_label};
use crate::status_bar::status_chip;
use eframe::egui::{self, Button, RichText};

/// Toolbar glyphs (all present in egui's default fonts; see the test).
pub mod icons {
    pub const ASSEMBLE: &str = "🛠";
    pub const RUN: &str = "⏵";
    pub const PAUSE: &str = "⏸";
    pub const STEP: &str = "⏭";
    pub const STEP_BACK: &str = "⏮";
    pub const RESET: &str = "⟲";
    pub const SPEED: &str = "⏱";
    pub const SETTINGS: &str = "⛭";
}

/// Draw the toolbar.
pub fn toolbar(ui: &mut egui::Ui, st: &UiState, out: &mut Vec<Command>) {
    ui.horizontal(|ui| {
        if ui
            .add(Button::new(format!("{} Assemble", icons::ASSEMBLE)))
            .on_hover_text("Assemble (F3): translate the editor's code into machine code and load it.")
            .clicked()
        {
            out.push(Command::Act(Action::Assemble));
        }
        ui.separator();

        let run_label = st.run_label();
        let run_tip = if run_label == "Continue" {
            "Continue (F5): keep running from the current instruction until a breakpoint, input or the end."
        } else {
            "Run (F5): execute the program until a breakpoint, input or the end."
        };
        if ui
            .add_enabled(st.can_run(), Button::new(format!("{} {run_label}", icons::RUN)))
            .on_hover_text(run_tip)
            .on_disabled_hover_text(st.run_disabled_reason())
            .clicked()
        {
            out.push(Command::Act(Action::Run));
        }
        if ui
            .add_enabled(st.can_pause(), Button::new(format!("{} Pause", icons::PAUSE)))
            .on_hover_text("Pause (F6): stop after the current instruction so you can inspect the state.")
            .on_disabled_hover_text("Only a running program can be paused.")
            .clicked()
        {
            out.push(Command::Act(Action::Pause));
        }
        if ui
            .add_enabled(st.can_step(), Button::new(format!("{} Step", icons::STEP)))
            .on_hover_text("Step (F7): execute exactly one instruction, then pause.")
            .on_disabled_hover_text(st.step_disabled_reason())
            .clicked()
        {
            out.push(Command::Act(Action::Step));
        }
        if ui
            .add_enabled(st.can_step_back(), Button::new(format!("{} Back", icons::STEP_BACK)))
            .on_hover_text("Step Back (F8): undo the last instruction, restoring registers, memory and output.")
            .on_disabled_hover_text(st.step_back_disabled_reason())
            .clicked()
        {
            out.push(Command::Act(Action::StepBack));
        }
        if ui
            .add_enabled(st.can_reset(), Button::new(format!("{} Reset", icons::RESET)))
            .on_hover_text("Reset (F12): reload the program and start again from the beginning.")
            .on_disabled_hover_text("Nothing to reset: assemble a program first (F3).")
            .clicked()
        {
            out.push(Command::Act(Action::Reset));
        }
        ui.separator();

        ui.label(icons::SPEED).on_hover_text("Run speed");
        let mut speed = st.speed;
        egui::ComboBox::from_id_salt("mips-toolbar-speed")
            .height(400.0)
            .selected_text(speed_label(speed))
            .width(100.0)
            .show_ui(ui, |ui| {
                for preset in SPEED_PRESETS {
                    ui.selectable_value(&mut speed, preset, speed_label(preset));
                }
            })
            .response
            .on_hover_text(
                "How fast Run executes. Slow speeds let you watch each instruction in the Text Segment, \
                 Registers and Memory; Max runs as fast as possible.",
            );
        if speed != st.speed {
            out.push(Command::SetSpeed(speed));
        }
        ui.separator();

        let mut delay = st.delay_slots;
        if ui
            .checkbox(&mut delay, "Delay slots")
            .on_hover_text(
                "Simulate branch delay slots: the instruction after every branch or jump executes before the \
                 branch takes effect, as on real MIPS hardware. Changing this reassembles the program.",
            )
            .changed()
        {
            out.push(Command::Toggle(SettingToggle::DelaySlots));
        }
        if st.breakpoints > 0 {
            ui.separator();
            ui.label(RichText::new(format!(
                "{} breakpoint{}",
                st.breakpoints,
                if st.breakpoints == 1 { "" } else { "s" }
            )))
            .on_hover_text("Breakpoints set. Run › Clear all breakpoints removes them.");
        }

        // Status chip and settings button: right-aligned when there is room,
        // otherwise simply next in line (never overlapping the controls).
        let settings_button = |ui: &mut egui::Ui, out: &mut Vec<Command>| {
            if ui.add(Button::new(icons::SETTINGS).frame(false)).on_hover_text("Settings").clicked() {
                out.push(Command::OpenWindow(crate::commands::ShellWindow::Settings));
            }
        };
        if ui.available_width() >= RIGHT_GROUP_WIDTH {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                settings_button(ui, out);
                status_chip(ui, st.status);
            });
        } else {
            ui.separator();
            status_chip(ui, st.status);
            settings_button(ui, out);
        }
    });
}

/// Room reserved for the right-aligned status chip and settings button.
const RIGHT_GROUP_WIDTH: f32 = 220.0;

#[cfg(test)]
mod tests {
    use super::icons;
    use eframe::egui;

    /// Every special character the shell puts on screen must exist in the
    /// default fonts, or it would render as a box.
    #[test]
    fn ui_glyphs_render() {
        let ctx = egui::Context::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |_| {});
        out.textures_delta.clear();
        let used = [
            icons::ASSEMBLE,
            icons::RUN,
            icons::PAUSE,
            icons::STEP,
            icons::STEP_BACK,
            icons::RESET,
            icons::SPEED,
            icons::SETTINGS,
            "•",
            "›",
            "…",
        ];
        for s in used {
            for c in s.chars() {
                let ok = ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::proportional(14.0), c));
                assert!(ok, "glyph {c:?} (U+{:04X}) missing from the default fonts", c as u32);
            }
        }
    }
}
