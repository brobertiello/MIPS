//! Window chrome: modals and tool windows (WN §1.4).
//!
//! Both draw the same frame (`panel` fill, `frame` stroke, `radius`, `shadow`)
//! and the same title bar inside it: the title, an optional muted subtitle,
//! right-aligned extras and a ✕ close button, over a 1 px `rule`. Sizes are
//! board px × chrome scale, shrunk to fit the window ([`clamp_window`]).
//!
//! * [`modal`]: an `egui::Modal` on a scrim (soft, normal or strong), with an
//!   optional caption printed on the scrim above the window, at the spec's
//!   layer order ([`MODAL_ORDER`] by default: above the toast layer, R43). It
//!   closes on Esc (when it is the top modal and no popup is open), on its ✕
//!   (unless the spec hides it), and on a backdrop click where the spec allows
//!   it; the caller acts on the reason. It is `size` tall, or as tall as its
//!   content (at most `size`) with `auto_height`.
//! * [`tool_window`]: a movable `egui::Window` without egui's title bar, with
//!   the boards' hard offset shadow in Light ([`tool_shadow`]). The kit's
//!   title bar stays non-interactive except for its buttons, so it is the drag
//!   handle. Esc closes it while it (or a child) has keyboard focus.
//!   [`tool_window_resizing`] limits resizing to one direction.

use super::metrics::metrics_ctx;
use super::table::dashed_rule;
use super::text::{self, GlyphText};
use super::{Icon, Tone, TypeRole, focus, icons, metrics};
use crate::theme::{Palette, ThemeId, palette, palette_ctx};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Align, Color32, Context, CornerRadius, Frame, Key, Layout, Modifiers, Pos2, Rect, Response, Sense, Ui,
    UiBuilder, Vec2, Vec2b, WidgetInfo, WidgetType, pos2, vec2,
};

/// How dark the backdrop behind a modal is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scrim {
    Soft,
    Normal,
    Strong,
}

/// Why a modal closed this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseReason {
    None,
    Esc,
    Backdrop,
    CloseButton,
}

/// A modal window.
#[derive(Clone, Copy, Debug)]
pub struct ModalSpec<'a> {
    pub id: egui::Id,
    pub title: &'a str,
    pub subtitle: Option<&'a str>,
    pub size: Vec2,
    pub scrim: Scrim,
    pub caption_above: Option<&'a str>,
    pub close_on_backdrop: bool,
    pub title_h: f32,
    /// The layer the modal and its scrim draw on: [`MODAL_ORDER`] (above the
    /// toast layer, WN §4.2, R43) unless a caller needs another.
    pub order: egui::Order,
    /// Draw the title bar's ✕ (default true).
    pub close_button: bool,
    /// As tall as the content, at most `size.y` (default false: `size.y`).
    pub auto_height: bool,
}

/// The default layer of a modal: above the toast layer (`toasts::LAYER_ORDER`,
/// `Order::Middle`), so modals cover the cards (WN §4.2, R43, R72). It is
/// also above egui's popups (`Order::Foreground`): a modal that opens popups
/// (dropdowns, menus) sets `Order::Foreground` instead, as Settings does.
pub const MODAL_ORDER: egui::Order = egui::Order::Tooltip;

/// Title bar height of a modal when the spec gives none (px).
pub const MODAL_TITLE_H: f32 = 48.0;
/// Title bar height of a tool window when the spec gives none (px).
pub const TOOL_TITLE_H: f32 = 44.0;
/// Margin kept between a window and the edges of the app window (px).
pub const WINDOW_MARGIN: f32 = 48.0;

/// The scrim colour of a modal.
pub fn scrim_color(scrim: Scrim, p: &Palette) -> Color32 {
    match scrim {
        Scrim::Soft => p.scrim_soft,
        Scrim::Normal => p.scrim,
        Scrim::Strong => p.scrim_strong,
    }
}

/// The frame of every window (WN §1.4).
pub fn window_frame(p: &Palette) -> Frame {
    Frame::new().fill(p.panel).stroke(p.frame).corner_radius(p.radius).shadow(p.shadow)
}

/// The kit's ✕: a 24 px hit area with a painted 10 px cross in `muted`,
/// `raised` on hover, "Close (Esc)" as its tooltip.
pub fn close_button(ui: &mut Ui) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0) * s, Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Close"));
    if ui.is_rect_visible(rect) {
        if response.hovered() || response.has_focus() {
            ui.painter().rect_filled(rect, CornerRadius::same(p.btn_radius.min(4)), p.raised);
        }
        icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(10.0, 10.0) * s), Icon::Cross, p.muted);
        focus::ring(ui, &response);
    }
    response.on_hover_text("Close (Esc)")
}

/// The title bar inside a window frame: title, subtitle, extras and ✕ over a
/// 1 px `rule` (`size`: width × height; `close`: draw the ✕). Returns
/// whether the ✕ was clicked.
fn title_bar(
    ui: &mut Ui,
    size: Vec2,
    pad_x: f32,
    title: (&str, TypeRole),
    subtitle: Option<&str>,
    close: bool,
    title_extras: impl FnOnce(&mut Ui),
) -> bool {
    let p = palette(ui);
    let s = metrics(ui).s;
    let (bar, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().hline(bar.x_range(), bar.bottom() - p.rule.width / 2.0, p.rule);
    let inner = bar.shrink2(vec2(pad_x, 0.0));
    let mut right = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 8.0 * s;
    let closed = close && close_button(&mut right).clicked();
    title_extras(&mut right);
    let extras_left = right.min_rect().left();
    let room = (extras_left - inner.left() - 12.0 * s).max(1.0);
    let painter = ui.painter();
    let title_laid =
        text::glyph_text(ui, title.1, title.0, Color32::PLACEHOLDER, TextWrapping::truncate_at_width(room));
    title_laid.paint(painter, pos2(inner.left(), bar.center().y - title_laid.size().y / 2.0), p.ink);
    let used = title_laid.size().x;
    if let Some(sub) = subtitle.filter(|t| !t.is_empty()) {
        let gap = 12.0 * s;
        let sub_room = room - used - gap;
        if sub_room > 24.0 {
            let laid: GlyphText = text::glyph_text(
                ui,
                TypeRole::Ui,
                sub,
                Color32::PLACEHOLDER,
                TextWrapping::truncate_at_width(sub_room),
            );
            laid.paint(painter, pos2(inner.left() + used + gap, bar.center().y - laid.size().y / 2.0), p.muted);
        }
    }
    closed
}

/// Lay a body out in the rest of a window: a top-down child ui over `rect`,
/// clipped to it.
fn body_in<R>(ui: &mut Ui, rect: Rect, body: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope_builder(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        body(ui)
    })
    .inner
}

/// Draw a modal; returns the body's result and why it closed (if it did).
pub fn modal<R>(
    ctx: &Context,
    spec: ModalSpec<'_>,
    title_extras: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui) -> R,
) -> (Option<R>, CloseReason) {
    let p = palette_ctx(ctx);
    let s = metrics_ctx(ctx).s;
    let size = clamp_window(ctx, spec.size * s);
    let title_h = if spec.title_h > 0.0 { spec.title_h } else { MODAL_TITLE_H } * s;
    let mut close_clicked = false;
    let area = egui::Modal::default_area(spec.id).order(spec.order);
    let shown = egui::Modal::new(spec.id)
        .area(area)
        .backdrop_color(scrim_color(spec.scrim, &p))
        .frame(Frame::NONE)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if let Some(caption) = spec.caption_above.filter(|c| !c.is_empty()) {
                let laid =
                    text::glyph_text(ui, TypeRole::BodyLarge, caption, p.on_scrim, TextWrapping::wrap_at_width(size.x));
                let (rect, _) = ui.allocate_exact_size(vec2(size.x, laid.size().y + 12.0 * s), Sense::hover());
                laid.paint(ui.painter(), pos2(rect.center().x - laid.size().x / 2.0, rect.top()), p.on_scrim);
            }
            window_frame(&p)
                .show(ui, |ui| {
                    let inner = size - Vec2::splat(2.0 * p.frame.width);
                    if spec.auto_height {
                        ui.set_min_width(inner.x);
                        ui.set_max_size(inner);
                    } else {
                        ui.set_min_size(inner);
                        ui.set_max_size(inner);
                    }
                    close_clicked = title_bar(
                        ui,
                        vec2(inner.x, title_h),
                        18.0 * s,
                        (spec.title, TypeRole::WindowTitle),
                        spec.subtitle,
                        spec.close_button,
                        title_extras,
                    );
                    if spec.auto_height {
                        return ui.scope(body).inner;
                    }
                    let top = ui.min_rect().top() + title_h;
                    let rect = Rect::from_min_max(pos2(ui.min_rect().left(), top), ui.min_rect().left_top() + inner);
                    body_in(ui, rect, body)
                })
                .inner
        });
    let reason = if close_clicked {
        CloseReason::CloseButton
    } else if spec.close_on_backdrop && shown.backdrop_response.clicked() {
        CloseReason::Backdrop
    } else if shown.is_top_modal
        && !shown.any_popup_open
        && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
    {
        CloseReason::Esc
    } else {
        CloseReason::None
    };
    (Some(shown.inner), reason)
}

/// Where a tool window first appears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ToolAnchor {
    Center,
    At(Pos2),
    /// Below the right edge of a rect (e.g. its header button), offset by the vector.
    BelowRightOf(Rect, Vec2),
}

/// A non-modal tool window.
#[derive(Clone, Copy, Debug)]
pub struct ToolSpec<'a> {
    pub id: egui::Id,
    pub title: &'a str,
    pub subtitle: Option<&'a str>,
    pub width: f32,
    pub anchor: ToolAnchor,
    pub resizable: bool,
    pub title_h: f32,
}

/// The first position of a tool window of `width` (its top-left corner).
pub fn tool_position(anchor: ToolAnchor, width: f32, screen: Rect) -> Pos2 {
    let pos = match anchor {
        ToolAnchor::Center => pos2(screen.center().x - width / 2.0, screen.top() + screen.height() * 0.18),
        ToolAnchor::At(pos) => pos,
        // The window's right edge lines up with the rect's right edge.
        ToolAnchor::BelowRightOf(rect, offset) => pos2(rect.right() - width, rect.bottom()) + offset,
    };
    let max_x = (screen.right() - width).max(screen.left());
    pos2(pos.x.clamp(screen.left(), max_x), pos.y.clamp(screen.top(), screen.bottom() - 40.0))
}

/// The shadow of a tool window: in Light the boards' hard 8/8 px offset
/// shadow in ink at 22 % (R49); Dark and Phosphor keep their soft `shadow`.
pub fn tool_shadow(p: &Palette) -> egui::Shadow {
    match p.id {
        ThemeId::Light => egui::Shadow { offset: [8, 8], blur: 0, spread: 0, color: p.ink.gamma_multiply(0.22) },
        ThemeId::Dark | ThemeId::Phosphor => p.shadow,
    }
}

/// Draw a tool window while `open`; returns the body's result. It resizes in
/// both directions when `spec.resizable`.
pub fn tool_window<R>(
    ctx: &Context,
    open: &mut bool,
    spec: ToolSpec<'_>,
    title_extras: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    tool_window_resizing(ctx, open, spec, Vec2b::new(spec.resizable, spec.resizable), title_extras, body)
}

/// [`tool_window`] that resizes only in the directions `resize` allows (the
/// Breakpoints window grows downwards only, R73); `spec.resizable` is ignored.
/// A window that does not resize sideways keeps `spec.width`.
pub fn tool_window_resizing<R>(
    ctx: &Context,
    open: &mut bool,
    spec: ToolSpec<'_>,
    resize: Vec2b,
    title_extras: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    if !*open {
        return None;
    }
    let p = palette_ctx(ctx);
    let s = metrics_ctx(ctx).s;
    let width = clamp_window(ctx, vec2(spec.width * s, 0.0)).x;
    let title_h = if spec.title_h > 0.0 { spec.title_h } else { TOOL_TITLE_H } * s;
    let mut close_clicked = false;
    let mut window = egui::Window::new(spec.title);
    if resize.y && !resize.x {
        // Grows down from its content's height (egui's default window is 420
        // tall): the content makes it taller on the first frame.
        window = window.default_height(title_h);
    }
    let shown = window
        .id(spec.id)
        .title_bar(false)
        .frame(window_frame(&p).shadow(tool_shadow(&p)))
        .resizable(resize)
        .collapsible(false)
        .movable(true)
        .constrain(true)
        .default_width(width)
        .default_pos(tool_position(spec.anchor, width, ctx.content_rect()))
        .show(ctx, |ui| {
            let spacing = ui.spacing().item_spacing;
            ui.spacing_mut().item_spacing.y = 0.0;
            let inner_w = if resize.x { ui.available_width() } else { width - 2.0 * p.frame.width };
            ui.set_width(inner_w);
            close_clicked = title_bar(
                ui,
                vec2(inner_w, title_h),
                14.0 * s,
                (spec.title, TypeRole::ToolTitle),
                spec.subtitle,
                true,
                title_extras,
            );
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing = spacing;
                body(ui)
            })
            .inner
        });
    let esc = shown.as_ref().is_some_and(|shown| {
        let layer = shown.response.layer_id;
        let focused_here =
            ctx.memory(|m| m.focused()).and_then(|id| ctx.read_response(id)).is_some_and(|r| r.layer_id == layer);
        focused_here && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
    });
    if close_clicked || esc {
        *open = false;
    }
    shown.and_then(|r| r.inner)
}

/// A section title inside a window: the MenuGroup role (Sans 700 11, caps,
/// +0.1 em) in the tone's colour, 4 px above a `header_rule` underline.
pub fn section_title(ui: &mut Ui, text: &str, tone: Tone) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let color = tone.color(&p);
    let laid = text::glyph_text(ui, TypeRole::MenuGroup, text, color, TextWrapping::no_max_width());
    let rule = p.header_rule.width;
    let width = ui.available_width().max(laid.size().x);
    let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 4.0 * s + rule), Sense::hover());
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, color);
        let line = Rect::from_min_max(pos2(rect.left(), rect.bottom() - rule), rect.max);
        ui.painter().rect_filled(line, 0.0, p.header_rule.color);
    }
}

/// A window's footer row: a dashed `dashed` rule on top, padding 10 × 16, the
/// buttons right-aligned 8 px apart. `add` runs right to left: add the
/// rightmost (primary) button first.
pub fn footer(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui);
    let m = metrics(ui);
    let pad = vec2(16.0, 10.0) * m.s;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, m.footer_button_h + 2.0 * pad.y), Sense::hover());
    dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.dashed);
    let row = rect.shrink2(pad);
    let mut child = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
    child.spacing_mut().item_spacing.x = 8.0 * m.s;
    add(&mut child);
}

/// `size`, shrunk to fit the app window with a 48 px margin (WN §1.4); never
/// below 200 × 150 (or `size`, if smaller).
pub fn clamp_window(ctx: &Context, size: Vec2) -> Vec2 {
    let avail = ctx.content_rect().size() - Vec2::splat(WINDOW_MARGIN);
    size.min(avail.max(vec2(200.0, 150.0)))
}
