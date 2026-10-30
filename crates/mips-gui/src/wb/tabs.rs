//! Stage tabs and segmented controls (SS §3.4).
//!
//! Stub → KIT: plain selectable labels.

use crate::workbench::Stage;
use eframe::egui::{self, Response, Ui};

/// The three stage tabs. Returns the stage clicked this frame.
pub fn stage_tabs(ui: &mut Ui, active: Stage, greyed: [bool; 3], tips: [&str; 3]) -> Option<Stage> {
    // stub → KIT
    let mut clicked = None;
    ui.horizontal(|ui| {
        for (i, stage) in Stage::ALL.into_iter().enumerate() {
            let label = format!("{} {}", stage.number(), stage.label());
            let text = if greyed[i] { egui::RichText::new(label).weak() } else { egui::RichText::new(label) };
            if ui.selectable_label(stage == active, text).on_hover_text(tips[i]).clicked() {
                clicked = Some(stage);
            }
        }
    });
    clicked
}

/// The look of a segmented control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegStyle {
    Ink,
    Primary,
    Chip,
}

/// A segmented control over `options` `(value, label, disabled reason)`; a
/// segment with a reason is disabled and shows it as its tooltip.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, &str, Option<&str>)],
    style: SegStyle,
) -> Response {
    // stub → KIT: the styles.
    let _ = style;
    ui.horizontal(|ui| {
        for &(option, label, reason) in options {
            let response = ui.add_enabled(reason.is_none(), egui::Button::selectable(*value == option, label));
            let response = match reason {
                Some(why) => response.on_disabled_hover_text(why),
                None => response,
            };
            if response.clicked() {
                *value = option;
            }
        }
    })
    .response
}
