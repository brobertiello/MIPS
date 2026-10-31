//! Small UI building blocks shared by the reference, console and device
//! panels so they look like one app: empty states, copy buttons, framed code
//! blocks and section headings, plus the Reference window's code block on
//! the `screen` token ([`screen_code`]).

use super::highlight::asm_job;
use crate::theme::{DARK, Palette, palette};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{TypeRole, button, metrics};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, CornerRadius, FontId, Layout, Rect, RichText, Sense, TextStyle, TextWrapMode, Ui, UiBuilder, pos2,
    vec2,
};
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

/// A section heading inside a detail page: the H2 role in `ink`, 8 px of
/// room above it.
pub fn section(ui: &mut Ui, title: &str) {
    let s = metrics(ui).s;
    ui.add_space(8.0 * s);
    let laid = text::glyph_text(ui, TypeRole::H2, title, palette(ui).ink, text::ui_wrapping(ui));
    paint_laid(ui, &laid);
    ui.add_space(2.0 * s);
}

// ------------------------------------------------------------------ Reference window kit

/// A font `px` board px high (sans or mono, at the user's text sizes),
/// mono everywhere in Phosphor like every role.
pub fn font_px(ui: &Ui, mono: bool, weight: Weight, px: f32) -> FontId {
    let mono = mono || palette(ui).is_phosphor();
    FontId::new(px * text::scale(ui.style(), mono), text::family(ui.ctx(), mono, weight))
}

/// Allocate laid-out text where the ui's cursor is and paint it.
pub fn paint_laid(ui: &mut Ui, laid: &GlyphText) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(laid.size(), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min - laid.galley.rect.min.to_vec2(), palette(ui).ink);
    }
    response
}

/// The colours of code on the `screen` token: the syntax colours of the dark
/// variant of the theme (Dark's for Light; Dark and Phosphor keep theirs),
/// comments in its `muted`, plain text in `screen_fg` (WA §8, WN §11).
pub fn screen_palette(p: &Palette) -> Palette {
    let mut screen = if p.id == crate::theme::ThemeId::Light { DARK } else { *p };
    screen.syn_comment = screen.muted;
    screen
}

/// Board padding of a screen code block (x, y).
const SCREEN_PAD: [f32; 2] = [16.0, 12.0];

/// The job of a screen code block: Plex Mono 13 on a 20 px line in the
/// screen colours, syntax-highlighted as MIPS assembly when `highlight`.
pub fn screen_job(ui: &Ui, code: &str, highlight: bool) -> LayoutJob {
    let p = palette(ui);
    let font = font_px(ui, true, Weight::Regular, 13.0);
    let line = 20.0 * font.size / 13.0;
    let mut job = if highlight {
        asm_job(code, font.clone(), &screen_palette(&p), p.screen_fg)
    } else {
        let mut job = LayoutJob::default();
        job.append(code, 0.0, TextFormat::simple(font, p.screen_fg));
        job
    };
    for section in &mut job.sections {
        section.format.line_height = Some(line);
    }
    job.wrap = TextWrapping::no_max_width();
    job
}

/// A code block of the Reference page: `screen` fill, `screen_fg` text, Mono
/// 13/20, padding 12 × 16, no border. Long lines scroll sideways. A small
/// Copy button shows in the top-right corner while the pointer is over it.
pub fn screen_code(ui: &mut Ui, code: &str, highlight: bool) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let code = code.trim_end_matches('\n');
    let pad = vec2(SCREEN_PAD[0], SCREEN_PAD[1]) * s;
    let job = screen_job(ui, code, highlight);
    let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
    let width = ui.available_width().max(60.0);
    let height = galley.size().y + 2.0 * pad.y;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.painter().rect_filled(rect, CornerRadius::same(p.btn_radius.min(4)), p.screen);
    let inner = rect.shrink2(pad);
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Min)));
    child.set_clip_rect(inner.intersect(ui.clip_rect()));
    let id = ui.id().with(("screen-code", rect.min.x as i32, rect.min.y as i32));
    egui::ScrollArea::horizontal().id_salt(id).auto_shrink([false, true]).show(&mut child, |ui| {
        let (text_rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
        ui.painter().galley(text_rect.min, galley.clone(), p.screen_fg);
    });
    let key = id.with("copied-at");
    let now = ui.input(|i| i.time);
    let copied = ui.ctx().data(|d| d.get_temp::<f64>(key)).is_some_and(|t| now - t < COPIED_FEEDBACK_SECS);
    let hovered = response.hovered() || ui.rect_contains_pointer(rect);
    if hovered || copied {
        let label = if copied { "Copied" } else { "Copy" };
        let w = button::WbButton::new(label).kind(button::ButtonKind::Secondary).size(button::ButtonSize::Mini);
        let size = vec2(w.measure(ui), 22.0 * s);
        let at = Rect::from_min_size(pos2(rect.right() - size.x - 6.0 * s, rect.top() + 6.0 * s), size);
        let mut corner = ui.new_child(UiBuilder::new().max_rect(at).layout(Layout::left_to_right(Align::Min)));
        let clicked = w.tooltip("Copy this code to the clipboard").show(&mut corner).clicked();
        if clicked {
            ui.ctx().copy_text(code.to_string());
            ui.ctx().data_mut(|d| d.insert_temp(key, now));
            ui.ctx().request_repaint_after(Duration::from_secs_f64(COPIED_FEEDBACK_SECS));
        }
    }
}
