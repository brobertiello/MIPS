//! Drawing an instruction's encoding: a coloured bit-field diagram (one box
//! per field, proportional to its width, with every bit shown) and a table
//! listing each field's bits, value and meaning.

use super::analysis::{field_color_indices, field_help};
use crate::theme::Palette;
use eframe::egui::{self, Align2, Color32, Rect, RichText, Sense, Stroke, StrokeKind, TextStyle, pos2, vec2};
use mips_core::isa::{FieldSpan, Instr, field_layout};
use std::fmt::Debug;
use std::hash::Hash;

/// The bit-field diagram followed by the field table for `instr`.
/// `id_salt` must be unique among encoding views shown in the same panel.
pub fn encoding_view(ui: &mut egui::Ui, instr: &Instr, pal: &Palette, id_salt: impl Hash + Debug) {
    let spans = field_layout(instr);
    let colors: Vec<Color32> =
        field_color_indices(&spans).into_iter().map(|i| pal.fields[i % pal.fields.len()]).collect();
    bit_diagram(ui, instr.word, &spans, &colors, pal);
    ui.add_space(6.0);
    field_table(ui, &spans, &colors, id_salt);
}

/// The card's field grid (RC §7.4): boxes as wide as their bits, 1 px `ink`
/// borders, the bits over a Sans `name meaning` line, the opcode on `field`,
/// the immediate / offset / target `hi_bg`, a faulting field `error_bg`;
/// each box explains its field on hover.
pub fn card_fields(ui: &mut egui::Ui, fields: &[super::card::CardField]) -> Vec<egui::Response> {
    use crate::wb::bitfields::{BitFieldsStyle, FieldBox, bit_fields};
    let boxes: Vec<FieldBox<'_>> = fields
        .iter()
        .map(|f| FieldBox {
            bits: &f.bits,
            name: &f.name,
            value: "",
            width_bits: f.width,
            tone: f.tone,
            tooltip: Some(f.help),
        })
        .collect();
    bit_fields(ui, &boxes, BitFieldsStyle { show_bits: true, show_ranges: false, compact: true })
}

/// Bit range text: `bits 25–21` or `bit 17`.
fn bit_range(span: &FieldSpan) -> String {
    if span.hi == span.lo { format!("bit {}", span.hi) } else { format!("bits {}–{}", span.hi, span.lo) }
}

fn bit_diagram(ui: &mut egui::Ui, word: u32, spans: &[FieldSpan], colors: &[Color32], pal: &Palette) {
    let mono = TextStyle::Monospace.resolve(ui.style());
    let small = TextStyle::Small.resolve(ui.style());
    let cw = ui.fonts_mut(|f| f.glyph_width(&mono, '0'));
    let small_h = ui.text_style_height(&TextStyle::Small);
    let mono_h = ui.text_style_height(&TextStyle::Monospace);
    let min_bit = cw + 3.0;
    let bit_w = (ui.available_width() / 32.0).clamp(min_bit, (cw * 2.4).max(min_bit)).floor();
    let gap = 2.0;
    let box_h = mono_h + 10.0;
    let height = small_h + gap + box_h + gap + small_h + gap + small_h;
    let (rect, response) = ui.allocate_exact_size(vec2(bit_w * 32.0, height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }

    let painter = ui.painter_at(rect.expand(2.0));
    let strong = ui.visuals().strong_text_color();
    let hover_x = response.hover_pos().map(|p| p.x);
    let box_top = rect.top() + small_h + gap;
    let name_y = box_top + box_h + gap;
    let value_y = name_y + small_h + gap;
    let mut hovered = None;

    for (k, (span, &color)) in spans.iter().zip(colors).enumerate() {
        let x0 = rect.left() + f32::from(31 - span.hi) * bit_w;
        let x1 = rect.left() + f32::from(32 - span.lo) * bit_w;
        let is_hovered = hover_x.is_some_and(|x| x >= x0 && x < x1);
        if is_hovered {
            hovered = Some(k);
        }

        // Bit numbers above the box: highest on the left, lowest on the right.
        if span.hi == span.lo {
            painter.text(pos2((x0 + x1) * 0.5, rect.top()), Align2::CENTER_TOP, span.hi, small.clone(), pal.muted);
        } else {
            painter.text(pos2(x0 + 2.0, rect.top()), Align2::LEFT_TOP, span.hi, small.clone(), pal.muted);
            painter.text(pos2(x1 - 2.0, rect.top()), Align2::RIGHT_TOP, span.lo, small.clone(), pal.muted);
        }

        // The field box with one digit per bit.
        let box_rect = Rect::from_x_y_ranges(x0..=x1, box_top..=box_top + box_h);
        let fill = color.gamma_multiply(if is_hovered { 0.42 } else { 0.2 });
        painter.rect(box_rect.shrink(1.0), 3.0, fill, Stroke::new(1.5, color), StrokeKind::Inside);
        for b in span.lo..=span.hi {
            let bit = (word >> b) & 1;
            let x = rect.left() + (f32::from(31 - b) + 0.5) * bit_w;
            painter.text(
                pos2(x, box_rect.center().y),
                Align2::CENTER_CENTER,
                if bit == 1 { "1" } else { "0" },
                mono.clone(),
                strong,
            );
        }

        // Field name and meaning (or value) under the box, clipped to the field's width.
        let below = painter.with_clip_rect(Rect::from_x_y_ranges(x0..=x1, name_y..=rect.bottom() + 2.0));
        let mid = (x0 + x1) * 0.5;
        below.text(pos2(mid, name_y), Align2::CENTER_TOP, span.name, small.clone(), color);
        let meaning = if span.meaning.is_empty() { span.value.to_string() } else { span.meaning.clone() };
        below.text(pos2(mid, value_y), Align2::CENTER_TOP, meaning, small.clone(), pal.muted);
    }

    if let Some(k) = hovered {
        let span = &spans[k];
        let color = colors[k];
        response.on_hover_ui(|ui| field_tooltip(ui, span, color));
    }
}

fn field_tooltip(ui: &mut egui::Ui, span: &FieldSpan, color: Color32) {
    ui.label(RichText::new(span.name).strong().color(color));
    let width = span.width();
    ui.label(format!("{} ({width} bit{})", bit_range(span), if width == 1 { "" } else { "s" }));
    ui.label(RichText::new(format!("{} = {} = 0x{:x}", span.bits(), span.value, span.value)).monospace());
    if !span.meaning.is_empty() {
        ui.label(format!("Meaning: {}", span.meaning));
    }
    ui.weak(field_help(span.name));
}

fn field_table(ui: &mut egui::Ui, spans: &[FieldSpan], colors: &[Color32], id_salt: impl Hash + Debug) {
    egui::Grid::new(("encoding_fields", id_salt)).num_columns(5).striped(true).spacing([12.0, 3.0]).show(ui, |ui| {
        for title in ["Field", "Bits", "Binary", "Value", "Meaning"] {
            ui.strong(title);
        }
        ui.end_row();
        for (span, &color) in spans.iter().zip(colors) {
            ui.horizontal(|ui| {
                let (swatch, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                ui.painter().rect_filled(swatch, 2.0, color);
                ui.label(RichText::new(span.name).strong().color(color));
            })
            .response
            .on_hover_text(field_help(span.name));
            ui.label(bit_range(span));
            ui.monospace(span.bits());
            ui.monospace(format!("{} (0x{:x})", span.value, span.value));
            if span.meaning.is_empty() {
                ui.weak("—");
            } else {
                ui.label(&span.meaning);
            }
            ui.end_row();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use mips_core::isa::{Fields, Op, decode, encode};

    #[test]
    fn bit_range_text() {
        let instr = decode(encode(Op::Add, &Fields { rd: 8, rs: 9, rt: 10, ..Default::default() })).unwrap();
        let spans = field_layout(&instr);
        assert_eq!(bit_range(&spans[0]), "bits 31–26");
        let bc1t = decode(encode(Op::Bc1t, &Fields::default())).unwrap();
        let spans = field_layout(&bc1t);
        let tf = spans.iter().find(|s| s.name == "tf").unwrap();
        assert_eq!(bit_range(tf), "bit 16");
    }
}
