//! Banners (code-panel strips) and notices (SS §3.7, WA §3.3.4, RB §1.3).
//!
//! All of them sit on their [`Role`]'s tint and write in its ink:
//!
//! * [`banner`]: full width, padding 8 × 14, a bold one-line title, one line
//!   of text cut with "…" (the whole text is then its tooltip), 1–3 action
//!   buttons on the right, and a 2 px rule in the role's line colour along the
//!   bottom.
//! * [`notice`]: inside docks and dialogs, a 4 px bar in the line colour on
//!   the left, padding 5 × 10, a bold lead-in, wraps.
//! * [`notice_strip`]: full width, padding 7 × 12, an 18 px icon square in the
//!   line colour, wrapping Body text, actions, a 1 px rule along the bottom.
//! * [`notice_tail`]: a 4 px bar, semi-bold text and a muted tail on the right
//!   ("Pause the program to edit …   F6 pauses").

use super::text::{self, GlyphText, Weight};
use super::{Icon, Role, RoleColors, TypeRole, focus, icons, metrics};
use crate::theme::{Palette, palette};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2,
    vec2,
};

/// A laid-out action button of a strip.
struct Action {
    text: GlyphText,
    size: Vec2,
}

fn actions_of(ui: &Ui, actions: &[&str], pad: Vec2) -> Vec<Action> {
    let font = text::font_weighted(ui, TypeRole::Body, Weight::SemiBold);
    actions
        .iter()
        .map(|a| {
            let format = TextFormat { font_id: font.clone(), color: Color32::PLACEHOLDER, ..Default::default() };
            let text = text::layout_glyphs(ui.ctx(), &[(a, format)], TextWrapping::no_max_width());
            let size = text.size() + 2.0 * pad + vec2(2.0, 2.0);
            Action { text, size }
        })
        .collect()
}

fn actions_width(actions: &[Action], gap: f32) -> f32 {
    actions.iter().map(|a| a.size.x).sum::<f32>() + gap * actions.len().saturating_sub(1) as f32
}

/// Gap between a strip's action buttons (px, × chrome scale).
const ACTION_GAP: f32 = 6.0;

/// Paint the actions from `left`, centred on `cy`; returns the one clicked.
fn show_actions(
    ui: &mut Ui,
    base: &Response,
    actions: &[Action],
    labels: &[&str],
    left: f32,
    cy: f32,
    c: &RoleColors,
) -> Option<usize> {
    let p = palette(ui);
    let gap = ACTION_GAP * metrics(ui).s;
    let mut x = left;
    let mut clicked = None;
    for (i, action) in actions.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(x, cy - action.size.y / 2.0), action.size);
        x += action.size.x + gap;
        let response = ui.interact(rect, base.id.with(("wb-action", i)), Sense::click());
        let label = labels[i].to_owned();
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &label));
        if ui.is_rect_visible(rect) {
            let bg = if response.hovered() { p.raised } else { p.panel };
            ui.painter().rect(
                rect,
                CornerRadius::same(p.btn_radius.min(4)),
                bg,
                Stroke::new(1.0, c.line),
                StrokeKind::Inside,
            );
            action.text.paint(ui.painter(), rect.center() - action.text.size() / 2.0, p.ink);
            focus::ring(ui, &response);
        }
        if response.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// A one-line run: `title` in bold, then `text`, each in `color`.
fn lead_runs(ui: &Ui, role: TypeRole, title: Option<&str>, text: &str, color: Color32) -> Vec<(String, TextFormat)> {
    let body = text::format(ui, role, color);
    let bold = text::format_with(text::font_weighted(ui, role, Weight::Bold), role, color);
    let mut runs = Vec::new();
    if let Some(title) = title.filter(|t| !t.is_empty()) {
        runs.push((title.to_owned(), bold));
        if !text.is_empty() {
            runs.push((" ".to_owned(), body.clone()));
        }
    }
    runs.push((text.to_owned(), body));
    runs
}

fn layout_runs(ui: &Ui, runs: &[(String, TextFormat)], wrap: TextWrapping) -> GlyphText {
    let refs: Vec<(&str, TextFormat)> = runs.iter().map(|(t, f)| (t.as_str(), f.clone())).collect();
    text::layout_glyphs(ui.ctx(), &refs, wrap)
}

/// A full-width banner with a bold title, a line of text and action buttons
/// (2 px bottom rule). Returns the index of the action clicked.
pub fn banner(ui: &mut Ui, role: Role, title: &str, text: &str, actions: &[&str]) -> Option<usize> {
    let p = palette(ui);
    let c = role.colors(&p);
    let s = metrics(ui).s;
    let pad = vec2(14.0, 8.0) * s;
    let gap = 10.0 * s;
    let width = ui.available_width();
    let laid_actions = actions_of(ui, actions, vec2(8.0, 2.0) * s);
    let actions_w = actions_width(&laid_actions, ACTION_GAP * s);
    let body = text::format(ui, TypeRole::Body, c.ink);
    let bold = text::format_with(text::font_weighted(ui, TypeRole::Body, Weight::Bold), TypeRole::Body, c.ink);
    let one_line = |t: &str, format: TextFormat, room: f32| {
        text::layout_glyphs(ui.ctx(), &[(t, format)], TextWrapping::truncate_at_width(room.max(1.0)))
    };
    let room = width - 2.0 * pad.x - if actions.is_empty() { 0.0 } else { actions_w + gap };
    let title_laid = one_line(title, bold, room);
    let text_room = room - title_laid.size().x - gap;
    let text_laid = (!text.is_empty() && text_room > 8.0).then(|| one_line(text, body, text_room));
    let row_h = laid_actions.iter().map(|a| a.size.y).fold(title_laid.size().y, f32::max);
    let rule = 2.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, row_h + 2.0 * pad.y + rule), Sense::hover());
    let mut clicked = None;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, c.bg);
        painter.rect_filled(Rect::from_min_max(pos2(rect.left(), rect.bottom() - rule), rect.max), 0.0, c.line);
        let cy = rect.top() + pad.y + row_h / 2.0;
        let x = rect.left() + pad.x;
        title_laid.paint(painter, pos2(x, cy - title_laid.size().y / 2.0), c.ink);
        if let Some(t) = &text_laid {
            t.paint(painter, pos2(x + title_laid.size().x + gap, cy - t.size().y / 2.0), c.ink);
        }
    }
    if !laid_actions.is_empty() {
        let cy = rect.top() + pad.y + row_h / 2.0;
        let left = rect.right() - pad.x - actions_w;
        clicked = show_actions(ui, &response, &laid_actions, actions, left, cy, &c);
    }
    // A title or text cut with "…" (or dropped for room) shows in full on hover (R49).
    let cut = title_laid.galley.elided || text_laid.as_ref().map_or(!text.is_empty(), |t| t.galley.elided);
    if cut {
        response.on_hover_text(banner_tooltip(title, text));
    }
    clicked
}

/// The full title and text of a banner, as its tooltip shows them.
pub fn banner_tooltip(title: &str, text: &str) -> String {
    match (title.is_empty(), text.is_empty()) {
        (false, false) => format!("{title} {text}"),
        (false, true) => title.to_owned(),
        _ => text.to_owned(),
    }
}

/// A notice inside docks and dialogs (4 px left bar, wraps).
pub fn notice(ui: &mut Ui, role: Role, title: Option<&str>, text: &str) -> Response {
    let p = palette(ui);
    let c = role.colors(&p);
    let s = metrics(ui).s;
    let pad = vec2(10.0, 5.0) * s;
    let bar = 4.0 * s;
    let width = ui.available_width();
    // Ui role (12) on a 17 px line, as the board's notices.
    let mut runs = lead_runs(ui, TypeRole::Ui, title, text, c.ink);
    let line = 17.0 / 12.0 * text::font(ui, TypeRole::Ui).size;
    for (_, f) in &mut runs {
        f.line_height = Some(line);
    }
    let laid = layout_runs(ui, &runs, TextWrapping::wrap_at_width((width - bar - 2.0 * pad.x).max(1.0)));
    let (rect, response) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * pad.y), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_barred(ui, rect, bar, &c);
        laid.paint(ui.painter(), pos2(rect.left() + bar + pad.x, rect.top() + pad.y), c.ink);
    }
    response
}

/// Tint and left bar of a notice.
fn paint_barred(ui: &Ui, rect: Rect, bar: f32, c: &RoleColors) {
    ui.painter().rect_filled(rect, 0.0, c.bg);
    ui.painter().rect_filled(Rect::from_min_max(rect.min, pos2(rect.left() + bar, rect.bottom())), 0.0, c.line);
}

/// The text colour on the 18 px icon square of a notice strip.
pub fn strip_icon_ink(p: &Palette) -> Color32 {
    p.on_accent
}

/// A one-line notice with an 18 px icon square and action buttons.
pub fn notice_strip(ui: &mut Ui, role: Role, icon: Option<Icon>, text: &str, actions: &[&str]) -> Option<usize> {
    let p = palette(ui);
    let c = role.colors(&p);
    let s = metrics(ui).s;
    let pad = vec2(12.0, 7.0) * s;
    let gap = 10.0 * s;
    let square = 18.0 * s;
    let width = ui.available_width();
    let laid_actions = actions_of(ui, actions, vec2(10.0, 3.0) * s);
    let actions_w = actions_width(&laid_actions, ACTION_GAP * s);
    let icon_w = if icon.is_some() { square + gap } else { 0.0 };
    let room = width - 2.0 * pad.x - icon_w - if actions.is_empty() { 0.0 } else { actions_w + gap };
    let laid = text::glyph_text(ui, TypeRole::Body, text, c.ink, TextWrapping::wrap_at_width(room.max(1.0)));
    let row_h = laid_actions.iter().map(|a| a.size.y).fold(laid.size().y.max(square), f32::max);
    let (rect, response) = ui.allocate_exact_size(vec2(width, row_h + 2.0 * pad.y + 1.0), Sense::hover());
    let cy = rect.top() + pad.y + row_h / 2.0;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, c.bg);
        painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, c.line));
        let mut x = rect.left() + pad.x;
        if let Some(icon) = icon {
            let r = Rect::from_min_size(pos2(x, cy - square / 2.0), vec2(square, square));
            painter.rect_filled(r, CornerRadius::same(p.btn_radius.min(3)), c.line);
            icons::paint_mark(painter, r.shrink(square * 0.22), icon, strip_icon_ink(&p));
            x += square + gap;
        }
        laid.paint(painter, pos2(x, cy - laid.size().y / 2.0), c.ink);
    }
    if laid_actions.is_empty() {
        return None;
    }
    let left = rect.right() - pad.x - actions_w;
    show_actions(ui, &response, &laid_actions, actions, left, cy, &c)
}

/// The colour of a notice's tail: `muted`, or the role's ink on Phosphor's
/// inverted highlight, where only #050805 reads (SS §1.2).
pub fn tail_ink(p: &Palette, c: &RoleColors) -> Color32 {
    if p.cur_ink.is_some() && c.bg == p.hi_bg { c.ink } else { p.muted }
}

/// A notice with a muted tail ("Pause the program…  F6 pauses").
pub fn notice_tail(ui: &mut Ui, role: Role, text: &str, tail: &str) -> Response {
    let p = palette(ui);
    let c = role.colors(&p);
    let s = metrics(ui).s;
    let pad = vec2(10.0, 5.0) * s;
    let bar = 4.0 * s;
    let gap = 12.0 * s;
    let width = ui.available_width();
    let tail_color = tail_ink(&p, &c);
    let tail_laid = text::glyph_text(ui, TypeRole::Ui, tail, tail_color, TextWrapping::no_max_width());
    let room = width - bar - 2.0 * pad.x - if tail.is_empty() { 0.0 } else { tail_laid.size().x + gap };
    let bold = text::format_with(text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold), TypeRole::Ui, c.ink);
    let laid = text::layout_glyphs(ui.ctx(), &[(text, bold)], TextWrapping::truncate_at_width(room.max(1.0)));
    let row_h = laid.size().y.max(tail_laid.size().y);
    let (rect, response) = ui.allocate_exact_size(vec2(width, row_h + 2.0 * pad.y), Sense::hover());
    if ui.is_rect_visible(rect) {
        paint_barred(ui, rect, bar, &c);
        let cy = rect.center().y;
        laid.paint(ui.painter(), pos2(rect.left() + bar + pad.x, cy - laid.size().y / 2.0), c.ink);
        if !tail.is_empty() {
            let at: Pos2 = pos2(rect.right() - pad.x - tail_laid.size().x, cy - tail_laid.size().y / 2.0);
            tail_laid.paint(ui.painter(), at, tail_color);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui;

    #[test]
    fn a_banner_reports_its_clicked_action() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let run = |ctx: &egui::Context, events: Vec<egui::Event>| {
            let mut clicked = None;
            let mut rect = Rect::NOTHING;
            let input = egui::RawInput { events, ..Default::default() };
            let _ = crate::wb::tests::run(ctx, input, |ui| {
                ui.set_width(600.0);
                clicked =
                    banner(ui, Role::Error, "Address error (store)", "sw needs a multiple of 4", &["Explain", "Back"]);
                rect = ui.min_rect();
            });
            (clicked, rect)
        };
        let (_, rect) = run(&ctx, vec![]);
        assert!(rect.height() >= 8.0 + 18.0 + 8.0 + 2.0, "padding, a line and the rule: {rect:?}");
        // The last action sits at the right edge, inside the 14 px padding.
        let at = pos2(rect.right() - 14.0 - 6.0, rect.top() + 8.0 + 10.0);
        let click = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        run(&ctx, vec![egui::Event::PointerMoved(at)]);
        run(&ctx, vec![click(true)]);
        let (clicked, _) = run(&ctx, vec![click(false)]);
        assert_eq!(clicked, Some(1));
    }

    #[test]
    fn tails_turn_to_ink_on_the_inverted_highlight() {
        use crate::theme::{LIGHT, PHOSPHOR};
        assert_eq!(tail_ink(&PHOSPHOR, &Role::Hi.colors(&PHOSPHOR)), PHOSPHOR.hi_ink);
        assert_eq!(tail_ink(&PHOSPHOR, &Role::Warn.colors(&PHOSPHOR)), PHOSPHOR.muted);
        assert_eq!(tail_ink(&LIGHT, &Role::Hi.colors(&LIGHT)), LIGHT.muted);
    }

    #[test]
    fn notices_wrap_and_strips_paint_their_role() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let p = crate::theme::palette_ctx(&ctx);
        let mut heights = (0.0, 0.0);
        let out = crate::wb::tests::run(&ctx, egui::RawInput::default(), |ui| {
            ui.set_width(220.0);
            let short = notice(ui, Role::Hi, Some("Delay slots turned on."), "Reset.");
            let long = notice(
                ui,
                Role::Hi,
                Some("Delay slots turned on."),
                "The program was re-assembled and reset so it runs under the new rule.",
            );
            heights = (short.rect.height(), long.rect.height());
            notice_strip(ui, Role::Warn, Some(Icon::Warn), "Source changed since last assemble.", &["Assemble (F3)"]);
            notice_tail(ui, Role::Warn, "Pause the program to edit", "F6 pauses");
        });
        assert!(heights.1 > heights.0, "the long notice wraps: {heights:?}");
        let fills: Vec<Color32> = out
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r) => Some(r.fill),
                _ => None,
            })
            .collect();
        let hi = Role::Hi.colors(&p);
        assert!(fills.contains(&hi.bg) && fills.contains(&hi.line));
        assert!(fills.contains(&Role::Warn.colors(&p).bg));
    }
}
