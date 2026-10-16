//! Small UI building blocks shared by the reference, console and device
//! panels so they look like one app: empty states, copy buttons, framed code
//! blocks and section headings.

use super::highlight::asm_job;
use crate::theme::palette;
use eframe::egui::{self, Align, Layout, RichText, TextStyle, TextWrapMode, Ui};
use std::time::Duration;

/// How long a Copy button shows its "Copied" confirmation.
const COPIED_FEEDBACK_SECS: f64 = 1.5;

/// Centred, de-emphasised text explaining why a view is empty.
pub fn empty_state(ui: &mut Ui, text: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space((ui.available_height() * 0.3).clamp(8.0, 120.0));
        ui.label(RichText::new(text).weak());
    });
}

/// A small "Copy" button that puts `text` on the clipboard and briefly shows
/// a confirmation. Returns true when clicked.
pub fn copy_button(ui: &mut Ui, text: &str, tooltip: &str) -> bool {
    let key = ui.next_auto_id().with("copied-at");
    let now = ui.input(|i| i.time);
    let copied = ui.ctx().data(|d| d.get_temp::<f64>(key)).is_some_and(|t| now - t < COPIED_FEEDBACK_SECS);
    let label = if copied { "✔ Copied" } else { "Copy" };
    let clicked = ui.small_button(label).on_hover_text(tooltip).clicked();
    if clicked {
        ui.ctx().copy_text(text.to_string());
        ui.ctx().data_mut(|d| d.insert_temp(key, now));
        ui.ctx().request_repaint_after(Duration::from_secs_f64(COPIED_FEEDBACK_SECS));
    }
    clicked
}

/// A framed monospace block of code with a Copy button. `highlight` colours
/// it as MIPS assembly. Long lines scroll horizontally instead of wrapping.
pub fn code_block(ui: &mut Ui, code: &str, highlight: bool) {
    let pal = palette(ui);
    let font = TextStyle::Monospace.resolve(ui.style());
    let text_color = ui.visuals().text_color();
    let code = code.trim_end_matches('\n');
    egui::Frame::new()
        .fill(ui.visuals().code_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .corner_radius(4)
        .inner_margin(egui::Margin::same(6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                copy_button(ui, code, "Copy this code to the clipboard");
                ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                    egui::ScrollArea::horizontal().auto_shrink([false, true]).show(ui, |ui| {
                        let text = if highlight {
                            egui::WidgetText::from(asm_job(code, font.clone(), &pal, text_color))
                        } else {
                            egui::WidgetText::from(RichText::new(code).font(font.clone()))
                        };
                        ui.add(egui::Label::new(text).wrap_mode(TextWrapMode::Extend));
                    });
                });
            });
        });
}

/// One line of syntax-highlighted assembly, unframed (for inline syntax lines).
pub fn asm_line(ui: &mut Ui, code: &str) -> egui::Response {
    let pal = palette(ui);
    let font = TextStyle::Monospace.resolve(ui.style());
    let text_color = ui.visuals().text_color();
    ui.add(egui::Label::new(asm_job(code, font, &pal, text_color)).wrap_mode(TextWrapMode::Extend))
}

/// A section heading inside a detail page.
pub fn section(ui: &mut Ui, title: &str) {
    ui.add_space(8.0);
    let size = TextStyle::Body.resolve(ui.style()).size * 1.1;
    ui.label(RichText::new(title).strong().size(size));
    ui.add_space(2.0);
}
