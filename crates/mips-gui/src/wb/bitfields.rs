//! The shared field-box widget: an instruction word split into its bit fields (WA §5.4.4, RC §7.4).
//!
//! Boxes sit side by side, as wide as their share of the word's bits, with
//! collapsed `ink` borders (2 px; 1 px when compact). Each box shows its bits
//! (mono), its name (Sans 11 `muted`) and its value (mono 600), centred; a
//! compact box shows the bits over a "name value" line. Tones fill the box:
//! the opcode `field`, the hot and destination fields `hi_bg` (`hi_ink` text
//! in Phosphor), a bad field `error_bg` with a 2 px `error` border. An
//! optional row of bit ranges ("31–26") runs underneath in `faint`.

use super::text::{self, GlyphText, Weight};
use super::{TypeRole, metrics};
use crate::theme::{Palette, palette};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{Color32, Rect, Response, Sense, Stroke, StrokeKind, Ui, pos2, vec2};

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

/// Fill, name colour and value colour of a tone.
pub fn tone_colors(tone: FieldTone, p: &Palette) -> (Color32, Color32, Color32) {
    let on_hi = |fill: Color32| if p.is_phosphor() { (fill, p.hi_ink, p.hi_ink) } else { (fill, p.muted, p.ink) };
    match tone {
        FieldTone::Plain => (p.panel, p.muted, p.ink),
        FieldTone::Op => (p.field, p.muted, p.ink),
        FieldTone::Hot | FieldTone::Dest => on_hi(p.hi_bg),
        FieldTone::Bad => (p.error_bg, p.error_ink, p.error_ink),
    }
}

/// The bit ranges of fields of these widths, from bit 31 down ("31–26", "25").
pub fn bit_ranges(widths: &[u8]) -> Vec<String> {
    let mut hi: i32 = widths.iter().map(|&w| i32::from(w)).sum::<i32>() - 1;
    widths
        .iter()
        .map(|&w| {
            let lo = hi - i32::from(w) + 1;
            let label = if w <= 1 { format!("{hi}") } else { format!("{hi}–{lo}") };
            hi = lo - 1;
            label
        })
        .collect()
}

/// The x edges of `n` boxes over `[left, left + width]`, proportional to `widths`.
pub fn box_edges(left: f32, width: f32, widths: &[u8]) -> Vec<f32> {
    let total = widths.iter().map(|&w| f32::from(w.max(1))).sum::<f32>().max(1.0);
    let mut x = left;
    let mut edges = vec![x];
    for &w in widths {
        x += width * f32::from(w.max(1)) / total;
        edges.push(x.round());
    }
    edges
}

struct BoxText {
    bits: Option<GlyphText>,
    lines: Vec<GlyphText>,
}

fn one_line(ui: &Ui, runs: &[(&str, TextFormat)], room: f32) -> GlyphText {
    text::layout_glyphs(ui.ctx(), runs, TextWrapping::truncate_at_width(room.max(1.0)))
}

/// Draw the field boxes side by side; one response per box.
pub fn bit_fields(ui: &mut Ui, boxes: &[FieldBox<'_>], style: BitFieldsStyle) -> Vec<Response> {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let widths: Vec<u8> = boxes.iter().map(|b| b.width_bits).collect();
    let edges = box_edges(0.0, width, &widths);
    let border = Stroke::new(if style.compact { 1.0 } else { 2.0 }, p.ink);
    let pad = if style.compact { vec2(0.0, 4.0) } else { vec2(2.0, 6.0) } * s;
    let mono_scale = text::scale(ui.style(), true);
    let sans_scale = text::scale(ui.style(), false);
    let bits_font = text::font(ui, TypeRole::CodeHint);
    let bits_font = eframe::egui::FontId::new(if style.compact { 11.0 } else { 12.0 } * mono_scale, bits_font.family);
    let name_font = eframe::egui::FontId::new(11.0 * sans_scale, text::font(ui, TypeRole::Micro).family);
    let value_font =
        eframe::egui::FontId::new(13.0 * mono_scale, text::font_weighted(ui, TypeRole::Mono, Weight::SemiBold).family);
    let fmt = |font: &eframe::egui::FontId, color: Color32, tracking: f32| TextFormat {
        font_id: font.clone(),
        color,
        extra_letter_spacing: tracking * font.size,
        ..Default::default()
    };

    let texts: Vec<BoxText> = boxes
        .iter()
        .enumerate()
        .map(|(i, b)| {
            let (_, name_c, value_c) = tone_colors(b.tone, &p);
            let room = edges[i + 1] - edges[i] - 2.0 * pad.x - 2.0 * border.width;
            let bits = (style.show_bits && !b.bits.is_empty())
                .then(|| one_line(ui, &[(b.bits, fmt(&bits_font, value_c, 0.06))], room));
            let lines = if style.compact {
                let mut runs = vec![(b.name, fmt(&name_font, name_c, 0.0))];
                if !b.value.is_empty() {
                    runs.push((" ", fmt(&name_font, name_c, 0.0)));
                    runs.push((b.value, fmt(&bits_font, value_c, 0.0)));
                }
                vec![one_line(ui, &runs, room)]
            } else {
                let mut lines = vec![one_line(ui, &[(b.name, fmt(&name_font, name_c, 0.0))], room)];
                if !b.value.is_empty() {
                    lines.push(one_line(ui, &[(b.value, fmt(&value_font, value_c, 0.0))], room));
                }
                lines
            };
            BoxText { bits, lines }
        })
        .collect();
    let content_h = texts
        .iter()
        .map(|t| t.bits.as_ref().map_or(0.0, |b| b.size().y) + t.lines.iter().map(|l| l.size().y).sum::<f32>())
        .fold(0.0, f32::max);
    let box_h = content_h + 2.0 * pad.y + 2.0 * border.width;
    let ranges = style.show_ranges.then(|| bit_ranges(&widths));
    let range_font = eframe::egui::FontId::new(10.5 * mono_scale, bits_font.family.clone());
    let range_h = if ranges.is_some() { ui.ctx().fonts_mut(|f| f.row_height(&range_font)) + 2.0 * s } else { 0.0 };

    let (rect, row) = ui.allocate_exact_size(vec2(width, box_h + range_h), Sense::hover());
    let mut responses = Vec::with_capacity(boxes.len());
    let left = rect.left();
    for (i, (b, t)) in boxes.iter().zip(&texts).enumerate() {
        // Neighbours share one border: each box reaches over its right neighbour's left edge.
        let right = if i + 1 == boxes.len() { left + edges[i + 1] } else { left + edges[i + 1] + border.width };
        let box_rect = Rect::from_min_max(pos2(left + edges[i], rect.top()), pos2(right, rect.top() + box_h));
        let response = ui.interact(box_rect, row.id.with(i), Sense::hover());
        if ui.is_rect_visible(box_rect) {
            let (fill, _, _) = tone_colors(b.tone, &p);
            let painter = ui.painter();
            painter.rect_filled(box_rect.shrink(border.width / 2.0), 0.0, fill);
            painter.rect_stroke(box_rect, 0.0, border, StrokeKind::Inside);
            let mut y = box_rect.top() + border.width + pad.y;
            let cx = box_rect.center().x;
            for laid in t.bits.iter().chain(&t.lines) {
                laid.paint(painter, pos2(cx - laid.size().x / 2.0, y), p.ink);
                y += laid.size().y;
            }
            if let Some(ranges) = &ranges {
                // Through the kit layout: the en dash is not in egui's monospace font.
                let format = TextFormat { font_id: range_font.clone(), color: p.faint, ..Default::default() };
                let laid = one_line(ui, &[(&ranges[i], format)], box_rect.width());
                laid.paint(painter, pos2(cx - laid.size().x / 2.0, box_rect.bottom() + 2.0 * s), p.faint);
            }
        }
        responses.push(match b.tooltip {
            Some(tip) => response.on_hover_text(tip),
            None => response,
        });
    }
    // A bad field keeps its 2 px error border over the shared ones.
    for (i, b) in boxes.iter().enumerate() {
        if b.tone == FieldTone::Bad {
            ui.painter().rect_stroke(responses[i].rect, 0.0, Stroke::new(2.0, p.error), StrokeKind::Inside);
        }
    }
    responses
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, PHOSPHOR};
    use eframe::egui;

    #[test]
    fn ranges_count_down_from_bit_31() {
        assert_eq!(bit_ranges(&[6, 5, 5, 16]), vec!["31–26", "25–21", "20–16", "15–0"]);
        assert_eq!(bit_ranges(&[6, 26]), vec!["31–26", "25–0"]);
        assert_eq!(bit_ranges(&[1]), vec!["0"]);
    }

    #[test]
    fn boxes_are_proportional_to_their_bits() {
        let edges = box_edges(0.0, 320.0, &[6, 5, 5, 16]);
        assert_eq!(edges, vec![0.0, 60.0, 110.0, 160.0, 320.0]);
    }

    #[test]
    fn tones_use_their_tokens() {
        for p in [LIGHT, DARK, PHOSPHOR] {
            assert_eq!(tone_colors(FieldTone::Op, &p).0, p.field);
            assert_eq!(tone_colors(FieldTone::Plain, &p).0, p.panel);
            assert_eq!(tone_colors(FieldTone::Hot, &p).0, p.hi_bg);
            assert_eq!(tone_colors(FieldTone::Bad, &p).0, p.error_bg);
        }
    }

    #[test]
    fn one_response_per_box() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let _ = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| {
            ui.set_width(400.0);
            let f =
                |bits, name, value, width_bits, tone| FieldBox { bits, name, value, width_bits, tone, tooltip: None };
            let boxes = [
                f("100011", "op", "lw", 6, FieldTone::Op),
                f("11101", "rs", "$sp", 5, FieldTone::Plain),
                f("00100", "rt", "$a0", 5, FieldTone::Dest),
                f("0000000000000000", "offset", "0", 16, FieldTone::Hot),
            ];
            for compact in [false, true] {
                let style = BitFieldsStyle { show_bits: true, show_ranges: !compact, compact };
                let responses = bit_fields(ui, &boxes, style);
                assert_eq!(responses.len(), 4);
                assert!(responses[3].rect.width() > responses[0].rect.width() * 2.0);
                assert!((responses[3].rect.right() - responses[0].rect.left() - 400.0).abs() < 1.0);
            }
        });
    }
}
