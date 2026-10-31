//! Stage tabs and segmented controls (SS §3.4).
//!
//! Both are rows of segments that share their borders: one outer border with
//! `btn_radius` corners and a divider between neighbours (no double lines).
//! Each segment is its own click target, so Tab reaches it and the focus ring
//! marks it.

use super::chip::{ChipKind, chip_with};
use super::text::{self, GlyphText, Weight};
use super::{TypeRole, focus, metrics};
use crate::theme::{Palette, palette};
use crate::workbench::Stage;
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Color32, CornerRadius, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType, pos2, vec2,
};

/// The look of a segmented control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SegStyle {
    /// 1 px `ink` borders; the selected segment is filled `primary_bg`.
    Ink,
    /// The stage-tab look: `btn_border`, selected `tab_on_bg`.
    Primary,
    /// Separate chips; the selected one is filled.
    Chip,
}

/// Colours of one segment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SegLook {
    pub bg: Color32,
    pub fg: Color32,
}

/// The fill and text colour of a segment of `style` (stage tabs use `Primary`).
pub fn seg_look(style: SegStyle, p: &Palette, selected: bool, hovered: bool, greyed: bool) -> SegLook {
    let (on_bg, on_fg, off_bg, hover_bg) = match style {
        SegStyle::Primary => (p.tab_on_bg, p.tab_on_fg, p.btn_bg, p.btn_hover),
        SegStyle::Ink | SegStyle::Chip => (p.primary_bg, p.primary_fg, p.panel, p.raised),
    };
    if selected {
        SegLook { bg: on_bg, fg: on_fg }
    } else {
        SegLook { bg: if hovered { hover_bg } else { off_bg }, fg: if greyed { p.disabled } else { p.ink } }
    }
}

/// A segment of a disabled control: `disabled` text, the selected one on
/// `raised` (disabled controls lose their strong fill and border, SS §1.2).
pub fn disabled_seg_look(p: &Palette, selected: bool) -> SegLook {
    SegLook { bg: if selected { p.raised } else { p.panel }, fg: p.disabled }
}

/// The border between and around the segments of `style`.
fn seg_border(style: SegStyle, p: &Palette) -> Stroke {
    match style {
        SegStyle::Primary => Stroke::new(p.btn_border_w, p.btn_border),
        SegStyle::Ink | SegStyle::Chip => Stroke::new(1.0, p.ink),
    }
}

/// One segment to draw.
struct Segment<'a> {
    text: GlyphText,
    label: &'a str,
    selected: bool,
    /// Greyed: disabled text colour, still clickable (stage tabs, SS §6.6).
    greyed: bool,
    /// Disabled: greyed and not clickable, with this reason on hover.
    reason: Option<&'a str>,
    tip: Option<&'a str>,
}

/// Paint a row of joined segments; returns each segment's response.
fn segment_row(ui: &mut Ui, segments: &[Segment<'_>], style: SegStyle, pad: egui::Vec2, height: f32) -> Vec<Response> {
    let p = palette(ui);
    let border = seg_border(style, &p);
    let widths: Vec<f32> = segments.iter().map(|s| s.text.size().x + 2.0 * pad.x).collect();
    let total = widths.iter().sum::<f32>();
    let (rect, row) = ui.allocate_exact_size(vec2(total, height), Sense::hover());
    let r = p.btn_radius;
    let mut x = rect.left();
    let mut responses = Vec::with_capacity(segments.len());
    let last = segments.len().saturating_sub(1);
    for (i, (seg, w)) in segments.iter().zip(&widths).enumerate() {
        let seg_rect = Rect::from_min_max(pos2(x, rect.top()), pos2(x + w, rect.bottom()));
        x += w;
        let enabled = seg.reason.is_none() && ui.is_enabled();
        let id = row.id.with(i);
        let response =
            if enabled { ui.interact(seg_rect, id, Sense::click()) } else { ui.interact(seg_rect, id, Sense::hover()) };
        let selected = seg.selected;
        let label = seg.label.to_owned();
        response.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, enabled, selected, &label));
        if ui.is_rect_visible(seg_rect) {
            let hovered = enabled && response.hovered();
            // In a disabled control even the selected segment is greyed.
            let look = if ui.is_enabled() {
                seg_look(style, &p, seg.selected, hovered, seg.greyed || !enabled)
            } else {
                disabled_seg_look(&p, seg.selected)
            };
            let corners = CornerRadius {
                nw: if i == 0 { r } else { 0 },
                sw: if i == 0 { r } else { 0 },
                ne: if i == last { r } else { 0 },
                se: if i == last { r } else { 0 },
            };
            let painter = super::token_painter(ui);
            painter.rect_filled(seg_rect, corners, look.bg);
            seg.text.paint(&painter, seg_rect.center() - seg.text.size() / 2.0, look.fg);
        }
        let response = match (seg.reason, seg.tip) {
            (Some(reason), _) => response.on_hover_text(reason),
            (None, Some(tip)) => response.on_hover_text(tip),
            (None, None) => response,
        };
        responses.push(response);
    }
    if ui.is_rect_visible(rect) {
        ui.painter().rect_stroke(rect, CornerRadius::same(r), border, StrokeKind::Inside);
        let mut x = rect.left();
        for w in &widths[..widths.len().saturating_sub(1)] {
            x += w;
            let line = Rect::from_center_size(pos2(x, rect.center().y), vec2(border.width, rect.height()));
            ui.painter().rect_filled(line, 0.0, border.color);
        }
        for response in &responses {
            focus::ring_part(ui, response, response.rect);
        }
    }
    responses
}

fn seg_text(ui: &Ui, role: TypeRole, weight: Weight, label: &str) -> GlyphText {
    let font = text::font_weighted(ui, role, weight);
    let format = TextFormat { font_id: font, color: Color32::PLACEHOLDER, ..Default::default() };
    text::layout_glyphs(ui.ctx(), &[(label, format)], TextWrapping::no_max_width())
}

/// The three stage tabs. Returns the stage clicked this frame.
pub fn stage_tabs(ui: &mut Ui, active: Stage, greyed: [bool; 3], tips: [&str; 3]) -> Option<Stage> {
    let m = metrics(ui);
    let labels: Vec<String> = Stage::ALL.iter().map(|s| format!("{} {}", s.number(), s.label())).collect();
    let segments: Vec<Segment<'_>> = Stage::ALL
        .iter()
        .enumerate()
        .map(|(i, &stage)| Segment {
            text: seg_text(ui, TypeRole::StageTab, Weight::SemiBold, &labels[i]),
            label: &labels[i],
            selected: stage == active,
            greyed: greyed[i],
            reason: None,
            tip: Some(tips[i]),
        })
        .collect();
    let responses = segment_row(ui, &segments, SegStyle::Primary, vec2(12.0, 7.0) * m.s, m.button_h);
    responses.iter().position(Response::clicked).map(|i| Stage::ALL[i])
}

/// A segmented control over `options` `(value, label, disabled reason)`; a
/// segment with a reason is disabled and shows it as its tooltip.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, &str, Option<&str>)],
    style: SegStyle,
) -> Response {
    let s = metrics(ui).s;
    if style == SegStyle::Chip {
        let inner = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0 * s;
            let mut changed = false;
            for &(option, label, reason) in options {
                let kind = if *value == option { ChipKind::Selected } else { ChipKind::Neutral };
                let response = chip_with(ui, label, kind, reason.is_none());
                let response = match reason {
                    Some(why) => response.on_disabled_hover_text(why),
                    None => response,
                };
                if response.clicked() && *value != option {
                    *value = option;
                    changed = true;
                }
            }
            changed
        });
        let mut response = inner.response;
        if inner.inner {
            response.mark_changed();
        }
        return response;
    }
    let (role, weight, pad) = match style {
        SegStyle::Primary => (TypeRole::Button, Weight::SemiBold, vec2(12.0, 6.0)),
        _ => (TypeRole::Ui, Weight::Regular, vec2(10.0, 4.0)),
    };
    let segments: Vec<Segment<'_>> = options
        .iter()
        .map(|&(option, label, reason)| Segment {
            text: seg_text(ui, role, weight, label),
            label,
            selected: *value == option,
            greyed: false,
            reason,
            tip: None,
        })
        .collect();
    let height = segments.iter().map(|seg| seg.text.size().y).fold(0.0, f32::max) + 2.0 * pad.y * s;
    let responses = segment_row(ui, &segments, style, pad * s, height);
    let Some(first) = responses.first().cloned() else {
        return ui.allocate_response(egui::Vec2::ZERO, Sense::hover());
    };
    let mut response = responses.iter().skip(1).fold(first, |acc, r| acc.union(r.clone()));
    if let Some(i) = responses.iter().position(Response::clicked)
        && *value != options[i].0
    {
        *value = options[i].0;
        response.mark_changed();
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{DARK, LIGHT, PHOSPHOR};

    #[test]
    fn segment_looks_use_their_tokens() {
        for p in [LIGHT, DARK, PHOSPHOR] {
            assert_eq!(
                seg_look(SegStyle::Primary, &p, true, false, false),
                SegLook { bg: p.tab_on_bg, fg: p.tab_on_fg }
            );
            assert_eq!(seg_look(SegStyle::Primary, &p, false, false, false), SegLook { bg: p.btn_bg, fg: p.ink });
            assert_eq!(seg_look(SegStyle::Primary, &p, false, true, false).bg, p.btn_hover);
            assert_eq!(seg_look(SegStyle::Primary, &p, false, false, true).fg, p.disabled);
            assert_eq!(seg_look(SegStyle::Ink, &p, true, false, false), SegLook { bg: p.primary_bg, fg: p.primary_fg });
            assert_eq!(seg_border(SegStyle::Primary, &p), Stroke::new(p.btn_border_w, p.btn_border));
            assert_eq!(seg_border(SegStyle::Ink, &p), Stroke::new(1.0, p.ink));
        }
    }

    fn run_tabs(ctx: &egui::Context, events: Vec<egui::Event>, active: Stage) -> Option<Stage> {
        let mut clicked = None;
        let input = egui::RawInput { events, ..Default::default() };
        let _ = crate::wb::tests::run(ctx, input, |ui| {
            clicked = stage_tabs(ui, active, [false, true, false], ["w", "a", "r"]);
        });
        clicked
    }

    #[test]
    fn stage_tabs_report_the_clicked_stage() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let _ = run_tabs(&ctx, vec![], Stage::Write);
        // "1 Write | 2 Assemble | 3 Run": the third segment is at the right end.
        let mut last_x = 0.0;
        let _ = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| {
            let before = ui.cursor().min.x;
            stage_tabs(ui, Stage::Write, [false; 3], ["w", "a", "r"]);
            last_x = ui.min_rect().right();
            assert!(last_x > before + 100.0);
        });
        let at = pos2(last_x - 10.0, 10.0);
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let _ = run_tabs(&ctx, vec![egui::Event::PointerMoved(at)], Stage::Write);
        let _ = run_tabs(&ctx, vec![click(true)], Stage::Write);
        let clicked = run_tabs(&ctx, vec![click(false)], Stage::Write);
        assert_eq!(clicked, Some(Stage::Run));
    }

    #[test]
    fn segmented_sets_the_value_and_skips_disabled_segments() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Fmt {
            Single,
            Double,
        }
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let mut value = Fmt::Single;
        let mut rect = Rect::NOTHING;
        let options = [(Fmt::Single, "Single", None), (Fmt::Double, "Double (pairs)", Some("needs an FPU"))];
        for events in [vec![], vec![]] {
            let input = egui::RawInput { events, ..Default::default() };
            let _ = crate::wb::tests::run(&ctx, input, |ui| {
                rect = segmented(ui, &mut value, &options, SegStyle::Ink).rect;
            });
        }
        assert!(rect.width() > 60.0, "{rect:?}");
        let at = pos2(rect.right() - 5.0, rect.center().y);
        for event in [
            egui::Event::PointerMoved(at),
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ] {
            let input = egui::RawInput { events: vec![event], ..Default::default() };
            let _ = crate::wb::tests::run(&ctx, input, |ui| {
                segmented(ui, &mut value, &options, SegStyle::Ink);
            });
        }
        assert_eq!(value, Fmt::Single, "the disabled segment does not take the click");
    }
}
