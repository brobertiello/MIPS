//! The toolbar under the menu bar: execution buttons, speed control, the
//! delay-slot toggle and the status chip.

use crate::commands::{Command, SettingToggle, UiState};
use crate::menus::{BREAKPOINTS_LABEL, CLEAR_BREAKPOINTS_LABEL};
use crate::panels::Action;
use crate::run_loop::{SPEED_PRESETS, speed_label};
use crate::status_bar::status_chip;
use eframe::egui::{self, Button, RichText};

/// Glyphs used by the shell (all present in egui's default fonts, which lack
/// most arrows and dingbats; see the test).
pub mod icons {
    pub const ASSEMBLE: &str = "🛠";
    pub const RUN: &str = "⏵";
    pub const PAUSE: &str = "⏸";
    pub const STEP: &str = "⏭";
    /// Curved arrow over and down: past the call, to the next line.
    pub const STEP_OVER: &str = "⮩";
    /// Curved arrow up and back: out to the caller.
    pub const STEP_OUT: &str = "⮪";
    pub const STEP_BACK: &str = "⏮";
    pub const RESET: &str = "⟲";
    pub const SPEED: &str = "⏱";
    pub const SETTINGS: &str = "⛭";
    /// A breakpoint, in lists.
    pub const BREAKPOINT: &str = "⏺";
    /// Remove an item from a list.
    pub const REMOVE: &str = "🗙";
}

/// Hover text of the breakpoint counter.
pub fn breakpoints_tooltip() -> String {
    format!(
        "Breakpoints set. Click to list them (Run › {}); Run › {} removes them all.",
        BREAKPOINTS_LABEL.trim_end_matches('…'),
        CLEAR_BREAKPOINTS_LABEL
    )
}

/// Draw the toolbar. On a narrow window the controls wrap onto a second row
/// instead of being cut off.
pub fn toolbar(ui: &mut egui::Ui, st: &UiState, out: &mut Vec<Command>) {
    ui.horizontal_wrapped(|ui| {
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
            .add_enabled(st.can_step_over(), Button::new(format!("{} Step Over", icons::STEP_OVER)))
            .on_hover_text(
                "Step Over (F10): execute one instruction; a call (jal, jalr, bal) runs until it returns, so \
                 you stay in the current function. Breakpoints inside the call still stop it.",
            )
            .on_disabled_hover_text(st.step_disabled_reason())
            .clicked()
        {
            out.push(Command::Act(Action::StepOver));
        }
        if ui
            .add_enabled(st.can_step_over(), Button::new(format!("{} Step Out", icons::STEP_OUT)))
            .on_hover_text(
                "Step Out (F11): run until the current function returns (jr $ra) and stop in its caller, just \
                 after the call.",
            )
            .on_disabled_hover_text(st.step_disabled_reason())
            .clicked()
        {
            out.push(Command::Act(Action::StepOut));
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
            let text =
                RichText::new(format!("{} breakpoint{}", st.breakpoints, if st.breakpoints == 1 { "" } else { "s" }));
            if ui.add(Button::new(text).frame(false)).on_hover_text(breakpoints_tooltip()).clicked() {
                out.push(Command::Act(Action::ShowBreakpoints));
            }
        }

        // Status chip and settings button: right-aligned when there is room,
        // otherwise simply next in line (never overlapping the controls).
        let settings_button = |ui: &mut egui::Ui, out: &mut Vec<Command>| {
            if ui.add(Button::new(icons::SETTINGS).frame(false)).on_hover_text("Settings").clicked() {
                out.push(Command::OpenWindow(crate::commands::ShellWindow::Settings(None)));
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

    /// Tooltips name menu items exactly as the menus label them.
    #[test]
    fn the_breakpoint_counter_names_real_menu_items() {
        let tip = super::breakpoints_tooltip();
        assert!(tip.contains("Run › Clear All Breakpoints removes them"), "{tip}");
        assert!(tip.contains("Run › Breakpoints"), "{tip}");
    }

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
            icons::STEP_OVER,
            icons::STEP_OUT,
            icons::STEP_BACK,
            icons::RESET,
            icons::SPEED,
            icons::SETTINGS,
            icons::BREAKPOINT,
            icons::REMOVE,
            "•",
            "›",
            "…",
            "«»",
        ];
        for s in used {
            for c in s.chars() {
                let ok = ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::proportional(14.0), c));
                assert!(ok, "glyph {c:?} (U+{:04X}) missing from the default fonts", c as u32);
            }
        }
    }
}
