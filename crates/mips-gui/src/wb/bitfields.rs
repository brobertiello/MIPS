//! The shared field-box widget: an instruction word split into its bit fields (WA §5.4.4, RC §7.4).
//!
//! Stub → KIT: framed labels.

use crate::theme::palette;
use eframe::egui::{self, Margin, Response, RichText, Ui};

/// How a field box is highlighted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldTone {
    Plain,
    Op,
    Hot,
    Dest,
    Bad,
}

/// One field: its bits, name, value and width in bits.
#[derive(Clone, Copy, Debug)]
pub struct FieldBox<'a> {
    pub bits: &'a str,
    pub name: &'a str,
    pub value: &'a str,
    pub width_bits: u8,
    pub tone: FieldTone,
    pub tooltip: Option<&'a str>,
}

/// What the field boxes show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitFieldsStyle {
    pub show_bits: bool,
    pub show_ranges: bool,
    pub compact: bool,
}

/// Draw the field boxes side by side; one response per box.
pub fn bit_fields(ui: &mut Ui, boxes: &[FieldBox<'_>], style: BitFieldsStyle) -> Vec<Response> {
    // stub → KIT: widths by bit count, tones, bit ranges.
    let p = palette(ui);
    ui.horizontal(|ui| {
        boxes
            .iter()
            .map(|b| {
                let color = match b.tone {
                    FieldTone::Plain => p.ink,
                    FieldTone::Op => p.accent,
                    FieldTone::Hot => p.hi_ink,
                    FieldTone::Dest => p.label,
                    FieldTone::Bad => p.error,
                };
                let response = egui::Frame::new()
                    .stroke(egui::Stroke::new(1.0, p.border))
                    .inner_margin(Margin::same(3))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            if style.show_bits {
                                ui.label(RichText::new(b.bits).monospace());
                            }
                            ui.label(RichText::new(b.name).small().color(color));
                            ui.label(RichText::new(b.value).monospace().color(color));
                        });
                    })
                    .response;
                match b.tooltip {
                    Some(tip) => response.on_hover_text(tip),
                    None => response,
                }
            })
            .collect()
    })
    .inner
}
