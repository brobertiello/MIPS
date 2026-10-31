//! Toast cards (WN §4.2, SS §9.2–9.3): the notifier's cards stacked over the
//! workspace, bottom-right, above the status bar (and the history bar in Run).
//!
//! One `egui::Area` (`mips-toasts`) holds the stack: newest at the bottom,
//! 10 px apart, 24 px from the workspace's right edge and `anchor.gap` above
//! its bottom. The layer is `Order::Middle`, kept on top of that order every
//! frame: above the dock, the tool windows, floating tabs and the console
//! drawer, and below everything at `Foreground` and up: menus, popovers and
//! every modal window, whose own popups egui draws at `Foreground` (WN §4.2
//! "modals draw above the toast layer", R43, R72). Cards are `min(380, workspace − 48)`
//! wide (380 board px of text, so it grows with the text size, PLAN §0 rule 7).
//!
//! A card: padding 10 × 12, gap 10, an 18 px icon disc with a painted glyph,
//! the **title** in bold then the detail (with its bold ranges, wrapping),
//! the action link (bold, never wraps), a painted ✕, and for Undo cards a
//! 3 px timer bar along the bottom edge. A card with its own icon
//! (`NoticeBuilder::icon`, the session-restore style of WN §4.4 / SS §9.5)
//! shows that glyph bare instead of a disc, padding 10 × 14, a regular-weight
//! action and no ✕ (its action, or its timer, closes it). Cards fade and
//! slide in over 150 ms. Hovering a card pauses its timer
//! ([`Notifier::set_hovered`], R29); ✕ dismisses, the action runs and
//! dismisses.

use crate::notify::{NoticeAction, NoticeKind, Notifier};
use crate::theme::{Palette, palette_ctx};
use crate::wb::icons::{self, Icon};
use crate::wb::metrics::metrics_ctx;
use crate::wb::text::{self, GlyphText, TypeRole, Weight};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, Id, Order, Rect, Sense, Stroke, StrokeKind, TextStyle, Ui, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
};
use std::ops::Range;

/// Where the toast stack sits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToastAnchor {
    /// The workspace (between the header and the bottom chrome).
    pub workspace: Rect,
    /// Height of the history bar and status bar below the workspace.
    pub bottom_chrome: f32,
    /// Gap between the stack and the bottom chrome.
    pub gap: f32,
}

/// Card width in board px of text (WN §4.2).
const CARD_W: f32 = 380.0;
/// Distance from the workspace's right edge (px × chrome scale).
const RIGHT: f32 = 24.0;
/// Room kept free left of the stack when the workspace is narrow (px).
const SIDE_ROOM: f32 = 48.0;
/// Gap between cards and between the parts of a card (px).
const GAP: f32 = 10.0;
/// Card padding (px): vertical, horizontal, horizontal with a bare icon.
const PAD_Y: f32 = 10.0;
const PAD_X: f32 = 12.0;
const PAD_X_BARE: f32 = 14.0;
/// Icon disc diameter (px).
const DISC: f32 = 18.0;
/// The painted ✕: its size and its hit area (px).
const CLOSE: f32 = 10.0;
const CLOSE_HIT: f32 = 20.0;
/// Undo timer bar height (px).
const BAR_H: f32 = 3.0;
/// Fade and slide-in time (seconds) and distance (px).
const FADE_SECS: f64 = 0.15;
const SLIDE: f32 = 12.0;

/// The order of the toast layer: below menus, popovers and modals.
pub const LAYER_ORDER: Order = Order::Middle;

/// The id of the toast layer.
pub fn layer_id() -> Id {
    Id::new("mips-toasts")
}

/// The id of a card's widgets.
fn card_id(id: u64) -> Id {
    Id::new("mips-toast").with(id)
}

/// The text of an action link.
pub fn action_label(action: &NoticeAction) -> &'static str {
    match action {
        NoticeAction::OpenMessages => "Open Messages",
        NoticeAction::Undo(_) => "Undo",
        NoticeAction::Dismiss => "Dismiss",
        NoticeAction::Assemble => "Assemble",
        NoticeAction::ShowStage(_) => "Show",
        NoticeAction::GoToConsole => "Go to console",
    }
}

/// The colours of a card (WN §4.2 table).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub fill: Color32,
    pub border: Color32,
    pub text: Color32,
    /// Disc fill, its glyph and the glyph's colour.
    pub disc: (Color32, Icon, Color32),
    /// A bare icon's colour (session-restore cards).
    pub bare: Color32,
    pub action: Color32,
    pub close: Color32,
}

/// The look of a card of `kind` (`undo`: it has an Undo action).
pub fn look(p: &Palette, kind: NoticeKind, undo: bool) -> Look {
    let dark = |icon| Look {
        fill: p.status_bg,
        border: p.status_bg,
        text: p.status_fg,
        disc: (p.status_info, icon, p.status_bg),
        bare: p.status_fg,
        action: p.status_info,
        close: p.status_info,
    };
    let light = |border, icon| Look {
        fill: p.panel,
        border,
        text: p.ink,
        disc: (border, icon, p.on_accent),
        bare: border,
        action: p.accent,
        close: p.muted,
    };
    match kind {
        // The boards draw ↺ as an open circle with its head on top: the round
        // counter-clockwise arrow (R49, R88).
        _ if undo => dark(Icon::UndoRound),
        NoticeKind::Info => dark(Icon::Info),
        NoticeKind::Success => light(p.ok, Icon::Check),
        NoticeKind::Warning => light(p.warn, Icon::Warn),
        NoticeKind::Error => Look {
            fill: p.error_bg,
            border: p.error,
            text: p.error_ink,
            disc: (p.error, Icon::Cross, p.on_accent),
            bare: p.error,
            action: p.error,
            close: p.muted,
        },
    }
}

/// What a card shows (copied out of the notifier, without its undo data).
struct CardView {
    id: u64,
    look: Look,
    bare: Option<Icon>,
    title: String,
    detail: String,
    bold: Vec<Range<usize>>,
    action: Option<&'static str>,
    closable: bool,
    /// Fraction of an Undo card's time left (the bar).
    bar: Option<f32>,
    /// Seconds since it appeared.
    age: f64,
}

/// A card laid out at the stack width.
struct CardLayout {
    size: Vec2,
    pad_x: f32,
    /// Width of the icon slot.
    icon_w: f32,
    line_h: f32,
    text: GlyphText,
    action: Option<GlyphText>,
}

/// Sizes in points at the current text size.
#[derive(Clone, Copy)]
struct Scale {
    /// Chrome scale.
    s: f32,
    /// Points per board px of sans text.
    k: f32,
}

impl Scale {
    fn of(ctx: &egui::Context) -> Self {
        let body = TextStyle::Body.resolve(&ctx.global_style()).size;
        Self { s: metrics_ctx(ctx).s, k: body / text::MOCK_BODY_PX }
    }
}

/// The byte ranges of `detail` in bold, clipped to char boundaries, sorted
/// and without overlaps.
fn bold_ranges(detail: &str, bold: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut out: Vec<Range<usize>> = bold
        .iter()
        .map(|r| r.start.min(detail.len())..r.end.min(detail.len()))
        .filter(|r| r.start < r.end && detail.is_char_boundary(r.start) && detail.is_char_boundary(r.end))
        .collect();
    out.sort_by_key(|r| r.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for r in out {
        match merged.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => merged.push(r),
        }
    }
    merged
}

/// The text runs of a card: the bold title, a space, the detail with its bold ranges.
fn runs<'a>(card: &'a CardView, regular: &TextFormat, bold: &TextFormat) -> Vec<(&'a str, TextFormat)> {
    let mut runs = Vec::new();
    if !card.title.is_empty() {
        runs.push((card.title.as_str(), bold.clone()));
        if !card.detail.is_empty() {
            runs.push((" ", regular.clone()));
        }
    }
    let mut at = 0;
    for r in bold_ranges(&card.detail, &card.bold) {
        if r.start > at {
            runs.push((&card.detail[at..r.start], regular.clone()));
        }
        runs.push((&card.detail[r.clone()], bold.clone()));
        at = r.end;
    }
    if at < card.detail.len() {
        runs.push((&card.detail[at..], regular.clone()));
    }
    runs
}

/// Lay out a card `width` points wide.
fn layout(ctx: &egui::Context, p: &Palette, card: &CardView, width: f32, sc: Scale) -> CardLayout {
    let s = sc.s;
    let regular_font = text::font_ctx(ctx, TypeRole::Body);
    let bold_font = egui::FontId::new(regular_font.size, text::family(ctx, p.is_phosphor(), Weight::Bold));
    let regular = text::format_with(regular_font.clone(), TypeRole::Body, card.look.text);
    let bold = text::format_with(bold_font.clone(), TypeRole::Body, card.look.text);
    let line_h = regular.line_height.unwrap_or(regular_font.size * 1.4);
    let pad_x = if card.bare.is_some() { PAD_X_BARE } else { PAD_X } * s;
    let icon_w = if card.bare.is_some() { regular_font.size * 0.8 } else { DISC * s };
    let action = card.action.map(|label| {
        let font = if card.bare.is_some() { regular.clone() } else { bold.clone() };
        let format = TextFormat { color: card.look.action, ..font };
        text::layout_glyphs(ctx, &[(label, format)], TextWrapping::no_max_width())
    });
    let mut right = 0.0;
    if let Some(a) = &action {
        right += a.size().x + GAP * s;
    }
    if card.closable {
        right += CLOSE * s + GAP * s;
    }
    let wrap = (width - 2.0 * (pad_x + p.frame.width.max(1.0)) - icon_w - GAP * s - right).max(40.0 * s);
    let text = text::layout_glyphs(ctx, &runs(card, &regular, &bold), TextWrapping::wrap_at_width(wrap));
    // The border sits outside the padding, as on the boards.
    let border = 2.0 * p.frame.width.max(1.0);
    let height = border + 2.0 * PAD_Y * s + text.size().y.max(line_h).max(DISC * s);
    CardLayout { size: vec2(width, height.round()), pad_x, icon_w, line_h, text, action }
}

/// What the user did to the cards this frame.
#[derive(Default)]
struct Input {
    hovered: Option<u64>,
    triggered: Vec<u64>,
    dismissed: Vec<u64>,
}

/// Paint one card in `rect` and handle its link and ✕.
fn card_ui(ui: &mut Ui, p: &Palette, card: &CardView, lay: &CardLayout, rect: Rect, sc: Scale, input: &mut Input) {
    let s = sc.s;
    let look = card.look;
    let t = (card.age / FADE_SECS).clamp(0.0, 1.0) as f32;
    let rect = rect.translate(vec2(0.0, (1.0 - t) * SLIDE * s));
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(t);
    if ui.rect_contains_pointer(rect) {
        input.hovered = Some(card.id);
    }
    let radius = p.btn_radius;
    painter.add(p.shadow_pop.as_shape(rect, radius));
    let border_w = p.frame.width.max(1.0);
    painter.rect(rect, radius, look.fill, Stroke::new(border_w, look.border), StrokeKind::Inside);
    let top = rect.top() + border_w + PAD_Y * s;
    let line_mid = top + lay.line_h / 2.0;
    let mut x = rect.left() + border_w + lay.pad_x;
    // Icon: a disc, or a session-restore card's bare glyph.
    match card.bare {
        Some(icon) => {
            let side = lay.line_h * 0.62;
            let center = pos2(x + lay.icon_w / 2.0, line_mid);
            icons::paint_mark(&painter, Rect::from_center_size(center, Vec2::splat(side)), icon, look.bare);
        }
        None => {
            let (bg, icon, fg) = look.disc;
            icons::disc(&painter, pos2(x + lay.icon_w / 2.0, line_mid), lay.icon_w / 2.0, bg, icon, fg);
        }
    }
    x += lay.icon_w;
    x += GAP * s;
    // Text.
    let galley_min = lay.text.galley.rect.min.to_vec2();
    lay.text.paint(&painter, pos2(x, top) - galley_min, look.text);
    // ✕ and the action, from the right.
    let mut right = rect.right() - border_w - lay.pad_x;
    let id = card_id(card.id);
    if card.closable {
        let center = pos2(right - CLOSE * s / 2.0, line_mid);
        let hit = Rect::from_center_size(center, Vec2::splat(CLOSE_HIT * s));
        let response = ui.interact(hit, id.with("close"), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Dismiss"));
        if response.hovered() {
            painter.rect_filled(hit, radius, look.close.gamma_multiply(0.16));
        }
        icons::paint(&painter, Rect::from_center_size(center, Vec2::splat(CLOSE * s)), Icon::Cross, look.close);
        if response.clicked() {
            input.dismissed.push(card.id);
        }
        right -= CLOSE * s + GAP * s;
    }
    if let (Some(galley), Some(label)) = (&lay.action, card.action) {
        let size = galley.size();
        let pos = pos2(right - size.x, top);
        let r = Rect::from_min_size(pos, size);
        let response = ui.interact(r.expand(2.0 * s), id.with("action"), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
        galley.paint(&painter, pos - galley.galley.rect.min.to_vec2(), look.action);
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            let y = pos.y + size.y.min(lay.line_h) - 3.0 * s;
            painter.line_segment([pos2(r.left(), y), pos2(r.right(), y)], Stroke::new(1.0, look.action));
        }
        if response.clicked() {
            input.triggered.push(card.id);
        }
    }
    // The Undo timer bar along the bottom edge, inside the border.
    if let Some(frac) = card.bar {
        let inner = rect.shrink(border_w);
        let w = inner.width() * frac.clamp(0.0, 1.0);
        let bar = Rect::from_min_size(pos2(inner.left(), inner.bottom() - BAR_H * s), vec2(w, BAR_H * s));
        painter.rect_filled(bar, 0.0, look.action);
    }
}

/// Draw the toast cards; clicks call `trigger` / `dismiss`, and the hovered
/// card is reported so its timer pauses.
pub fn show(ctx: &egui::Context, notifier: &mut Notifier, anchor: ToastAnchor, now: f64) {
    let p = palette_ctx(ctx);
    let cards: Vec<CardView> = notifier
        .toasts()
        .iter()
        .map(|n| {
            let bare = n.icon;
            let look = look(&p, n.kind, n.is_undo());
            let action = n.action.as_ref().map(action_label);
            let dismiss_link = matches!(n.action, Some(NoticeAction::Dismiss));
            CardView {
                id: n.id,
                look,
                bare,
                title: n.title.clone(),
                detail: n.detail.clone(),
                bold: n.bold.clone(),
                action,
                closable: bare.is_none() && !dismiss_link,
                bar: n.ttl.filter(|_| n.is_undo()).map(|ttl| (n.remaining / ttl) as f32),
                age: now - n.created,
            }
        })
        .collect();
    if cards.is_empty() {
        notifier.set_hovered(None);
        return;
    }
    let sc = Scale::of(ctx);
    let s = sc.s;
    let room = anchor.workspace.width() - SIDE_ROOM * s;
    let width = (CARD_W * sc.k).min(room).max(160.0 * s).round();
    let layouts: Vec<CardLayout> = cards.iter().map(|c| layout(ctx, &p, c, width, sc)).collect();
    let gap = GAP * s;
    let total = layouts.iter().map(|l| l.size.y).sum::<f32>() + gap * (layouts.len() - 1) as f32;
    let corner = pos2(anchor.workspace.right() - RIGHT * s, anchor.workspace.bottom() - anchor.gap);
    let stack = Align2::RIGHT_BOTTOM.anchor_size(corner, vec2(width, total));
    let mut input = Input::default();
    egui::Area::new(layer_id()).order(LAYER_ORDER).fixed_pos(stack.min).constrain(false).fade_in(false).show(
        ctx,
        |ui| {
            ui.set_min_size(stack.size());
            let _ = ui.allocate_rect(stack, Sense::hover());
            let mut y = stack.top();
            for (card, lay) in cards.iter().zip(&layouts) {
                let rect = Rect::from_min_size(pos2(stack.left(), y), lay.size);
                card_ui(ui, &p, card, lay, rect, sc, &mut input);
                y += lay.size.y + gap;
            }
        },
    );
    ctx.move_to_top(egui::LayerId::new(LAYER_ORDER, layer_id()));
    if cards.iter().any(|c| c.age < FADE_SECS) {
        ctx.request_repaint();
    }
    for id in input.triggered {
        notifier.trigger(id);
    }
    for id in input.dismissed {
        notifier.dismiss(id);
    }
    notifier.set_hovered(input.hovered);
    notifier.tick(now, input.hovered);
}

#[cfg(test)]
mod tests;
