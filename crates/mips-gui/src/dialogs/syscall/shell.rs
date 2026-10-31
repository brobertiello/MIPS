//! The chrome shared by the syscall dialogs and the unsaved-changes prompt
//! (WN §1.4, §7, §8): an `egui::Modal` on a scrim, an optional caption printed
//! on the scrim above the window, the kit's window frame
//! ([`wb::window::window_frame`]) with a title bar (title + optional
//! right-aligned tag, no ✕), and helpers for the padded body, the footer
//! button row and the legend strip.
//!
//! Unlike [`wb::window::modal`], the height follows the content and the modal
//! lives on [`MODAL_ORDER`], above the toast layer (R43: toasts are
//! `Order::Foreground`).

use crate::theme::{palette, palette_ctx};
use crate::wb::button::{ButtonKind, ButtonSize, WbButton};
use crate::wb::text::{self, Weight};
use crate::wb::window::{Scrim, clamp_window, scrim_color, window_frame};
use crate::wb::{TypeRole, metrics};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Galley, Id, Layout, Order, Rect, Sense, Ui, UiBuilder, Vec2, pos2, vec2,
};

/// The layer order of the dialogs: above the toasts (R43, WN §4.2). Every
/// order allows interaction in egui 0.36; tooltips shown later still appear
/// above (a newly visible area moves to the top of its order).
pub const MODAL_ORDER: Order = Order::Tooltip;

/// Distance from the caption's top to the dialog's top edge (px, WN §8).
pub const CAPTION_GAP: f32 = 30.0;

/// One dialog's chrome.
#[derive(Clone, Copy, Debug)]
pub struct DialogSpec<'a> {
    pub id: Id,
    /// Board width in px; it holds text, so it scales like text (PLAN §0 rule 7).
    pub width: f32,
    pub scrim: Scrim,
    /// Printed on the scrim, 30 px above the dialog.
    pub caption: Option<&'a str>,
    pub title: &'a str,
    /// The title's role (drawn bold).
    pub title_role: TypeRole,
    /// Right-aligned in the title bar (`MonoSmall`, `muted`).
    pub tag: Option<&'a str>,
    /// Title bar padding (x, y), board px.
    pub title_pad: Vec2,
}

/// What [`show`] reports.
#[derive(Clone, Copy, Debug)]
pub struct Shown<R> {
    pub inner: R,
    /// This is the top modal (or no modal was on top last frame) and no popup
    /// is open: Esc belongs to it.
    pub top: bool,
    /// The first frame the dialog is shown (after not being shown last frame).
    pub first: bool,
    /// The dialog's frame on screen.
    pub rect: Rect,
}

/// Draw a dialog; `body(ui, first)` fills the frame below the title bar.
pub fn show<R>(ctx: &egui::Context, spec: DialogSpec<'_>, body: impl FnOnce(&mut Ui, bool) -> R) -> Shown<R> {
    let p = palette_ctx(ctx);
    let pass = ctx.cumulative_pass_nr();
    let pass_id = spec.id.with("shown-pass");
    let last: Option<u64> = ctx.data(|d| d.get_temp(pass_id));
    let first = last.is_none_or(|l| l.saturating_add(1) != pass);
    ctx.data_mut(|d| d.insert_temp(pass_id, pass));
    let top_before = ctx.memory(|m| m.top_modal_layer());
    let area = egui::Modal::default_area(spec.id).order(MODAL_ORDER);
    let layer = area.layer();
    let mut frame_rect = Rect::NOTHING;
    let shown = egui::Modal::new(spec.id)
        .area(area)
        .backdrop_color(scrim_color(spec.scrim, &p))
        .frame(Frame::NONE)
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let s = metrics(ui).s;
            let width = clamp_window(ui.ctx(), vec2(crate::wb::metrics::text_w(ui, spec.width, false), 200.0)).x;
            if let Some(caption) = spec.caption.filter(|c| !c.is_empty()) {
                let laid =
                    text::glyph_text(ui, TypeRole::Button, caption, p.on_scrim, TextWrapping::wrap_at_width(width));
                let height = (CAPTION_GAP * s).max(laid.size().y + 8.0 * s);
                let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
                laid.paint(ui.painter(), rect.left_top(), p.on_scrim);
            }
            let framed = window_frame(&p).show(ui, |ui| {
                let inner = width - 2.0 * p.frame.width;
                ui.set_width(inner);
                title_bar(ui, inner, &spec);
                body(ui, first)
            });
            frame_rect = framed.response.rect;
            framed.inner
        });
    let top = (shown.is_top_modal || top_before.is_none_or(|l| l == layer)) && !shown.any_popup_open;
    Shown { inner: shown.inner, top, first, rect: frame_rect }
}

/// The y of the first row's baseline in a galley.
fn baseline(galley: &Galley) -> f32 {
    galley.rows.first().and_then(|row| row.row.glyphs.first().map(|g| row.pos.y + g.pos.y)).unwrap_or(galley.size().y)
}

/// The title bar: bold title, the tag right-aligned on the same baseline, a
/// 1 px `rule` below.
fn title_bar(ui: &mut Ui, width: f32, spec: &DialogSpec<'_>) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = spec.title_pad * s;
    let tag = spec
        .tag
        .filter(|t| !t.is_empty())
        .map(|t| text::glyph_text(ui, TypeRole::MonoSmall, t, Color32::PLACEHOLDER, TextWrapping::no_max_width()));
    let tag_w = tag.as_ref().map_or(0.0, |t| t.size().x + 12.0 * s);
    let room = (width - 2.0 * pad.x - tag_w).max(24.0);
    let font = text::font_weighted(ui, spec.title_role, Weight::Bold);
    let format =
        egui::TextFormat { line_height: None, ..text::format_with(font, spec.title_role, Color32::PLACEHOLDER) };
    let title = text::layout_glyphs(ui.ctx(), &[(spec.title, format)], TextWrapping::truncate_at_width(room));
    let text_h = title.size().y.max(tag.as_ref().map_or(0.0, |t| t.size().y));
    let (bar, _) = ui.allocate_exact_size(vec2(width, text_h + 2.0 * pad.y + p.rule.width), Sense::hover());
    let title_pos = pos2(bar.left() + pad.x, bar.top() + pad.y);
    title.paint(ui.painter(), title_pos, p.ink);
    if let Some(tag) = tag {
        let y = title_pos.y + baseline(&title.galley) - baseline(&tag.galley);
        tag.paint(ui.painter(), pos2(bar.right() - pad.x - tag.size().x, y), p.muted);
    }
    ui.painter().hline(bar.x_range(), bar.bottom() - p.rule.width / 2.0, p.rule);
}

/// `add` inside `pad` (x, y board px) on every side, over the full width.
pub fn padded<R>(ui: &mut Ui, pad: Vec2, add: impl FnOnce(&mut Ui) -> R) -> R {
    let s = metrics(ui).s;
    let pad = pad * s;
    let width = ui.available_width();
    ui.add_space(pad.y);
    let r = ui
        .horizontal(|ui| {
            ui.add_space(pad.x);
            ui.vertical(|ui| {
                ui.set_width((width - 2.0 * pad.x).max(1.0));
                add(ui)
            })
            .inner
        })
        .inner;
    ui.add_space(pad.y);
    r
}

/// The footer row: a dashed `dashed` rule on top, `pad` (x, y board px)
/// around footer-height buttons, right-aligned 8 px apart. `add` runs right
/// to left: add the primary (rightmost) button first.
pub fn footer(ui: &mut Ui, pad: Vec2, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui);
    let m = metrics(ui);
    let pad = pad * m.s;
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, m.footer_button_h + 2.0 * pad.y), Sense::hover());
    crate::wb::table::dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.dashed);
    let row = rect.shrink2(pad);
    let mut child = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
    child.spacing_mut().item_spacing.x = 8.0 * m.s;
    add(&mut child);
}

/// Side padding of a footer button (board px; WN §8 "padding 7 × 16", and the
/// unsaved prompt's board buttons).
pub const FOOTER_BUTTON_PAD_X: f32 = 16.0;

/// A footer-height button of `kind` whose label is padded
/// [`FOOTER_BUTTON_PAD_X`] on each side (the kit pads Secondary and Emphasis
/// buttons 10 px, so "No" and "Cancel" came out narrower than the boards').
pub fn footer_button<'a>(ui: &Ui, label: &'a str, kind: ButtonKind) -> WbButton<'a> {
    let button = WbButton::new(label).size(ButtonSize::Footer).kind(kind);
    // An unlabelled button of the same kind measures the kit's own padding.
    let kit_pad = WbButton::new("").size(ButtonSize::Footer).kind(kind).measure(ui);
    let label_w = button.measure(ui) - kit_pad;
    button.min_width(label_w + 2.0 * FOOTER_BUTTON_PAD_X * metrics(ui).s)
}

/// The legend strip at the bottom of a syscall dialog: `canvas` fill, padding
/// 8 × 16, `MonoSmall` in `muted`, wrapping.
pub fn legend(ui: &mut Ui, text_: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = vec2(16.0, 8.0) * s;
    let width = ui.available_width();
    let laid = text::glyph_text(
        ui,
        TypeRole::MonoSmall,
        text_,
        Color32::PLACEHOLDER,
        TextWrapping::wrap_at_width(width - 2.0 * pad.x),
    );
    let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * pad.y), Sense::hover());
    // Round the bottom corners like the frame (Dark), inside its stroke.
    let r = p.radius.saturating_sub(p.frame.width.ceil() as u8);
    let corners = CornerRadius { nw: 0, ne: 0, sw: r, se: r };
    ui.painter().rect_filled(rect, corners, p.canvas);
    laid.paint(ui.painter(), rect.min + pad, p.muted);
}
