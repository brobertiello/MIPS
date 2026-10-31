//! The console drawer of the Compact Run layout (SS §11.3, RB §9.7).
//!
//! Closed, it is a 40 px bar framed like a leaf over the bottom of the Code
//! column (the Code view keeps `chrome.bottom_inset` free for it): ▴ Console,
//! the console's last line, a `Messages · n` chip and what the input waits
//! for. Open, it grows upward over the Code view to 60 % of its column
//! (at least 200 px) as an [`egui::Area`] with Console | Messages tabs, the
//! tab's tab-bar accessory and a ▾ close button above the panel. It opens on
//! a click, and by itself when a console read waits
//! ([`super::Workbench::set_input_waiting`]); ▾, Esc or a click on the code
//! closes it. The drawer is internal to the workbench: [`super::Workbench::show`]
//! draws it.

use super::viewer::{ACCESSORY_MIN_WIDTH, badge_label, label_color, mark_icon, mark_spaces};
use crate::panels::{Chrome, PanelCtx, Panels, Tab};
use crate::run_loop::group_thousands;
use crate::theme::palette;
use crate::wb::chip::{ChipKind, chip};
use crate::wb::icons::{self, Icon};
use crate::wb::metrics::{TAB_BAR_W, metrics};
use crate::wb::text::{self, TypeRole, Weight};
use eframe::egui::{
    self, Align, CornerRadius, CursorIcon, Id, Key, Label, Layout, Modifiers, Order, Popup, Rect, RichText, Sense,
    Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};

/// The share of the Code column the open drawer covers.
pub const OPEN_SHARE: f32 = 0.6;
/// The open drawer's smallest height (px).
pub const OPEN_MIN_H: f32 = 200.0;
/// The drawer's two tabs.
pub const TABS: [Tab; 2] = [Tab::Console, Tab::Messages];
/// A painted badge mark in the drawer's tabs (px).
const MARK_SIZE: f32 = 7.0;
/// The tab padding (px, boards `Dock*`: 0 10).
const TAB_PAD: f32 = 10.0;
/// Tooltip of the closed bar.
pub const OPEN_TIP: &str = "Show the console (it opens by itself when the program waits for input)";
/// Tooltip of the open drawer's ▾.
pub const CLOSE_TIP: &str = "Hide the console (Esc)";

/// The narrowest room (px) the closed bar shows the last console line in;
/// with less (narrow windows, large text) it is left out rather than shown as
/// a lone "…".
pub const LAST_LINE_MIN_W: f32 = 80.0;

/// Whether the drawer is open, and on which tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DrawerState {
    pub open: bool,
    pub tab: Tab,
}

/// The rects of the drawer over a Code column: the closed bar (`bar_h` tall
/// at the column's bottom) and the open drawer (60 % of the column, at
/// least 200·s, never above it).
pub fn rects(column: Rect, bar_h: f32, s: f32) -> (Rect, Rect) {
    let bar = Rect::from_min_max(pos2(column.left(), column.bottom() - bar_h), column.max);
    let h = (column.height() * OPEN_SHARE).max(OPEN_MIN_H * s).min(column.height());
    let open = Rect::from_min_max(pos2(column.left(), column.bottom() - h), column.max);
    (bar, open)
}

/// The closed bar's input note: `input: nothing waiting` / `input: read_int waiting`.
pub fn input_note(note: &str) -> String {
    format!("input: {note}")
}

/// The closed bar's Messages chip: `Messages · {n}`.
pub fn messages_chip(n: usize) -> String {
    format!("Messages · {}", group_thousands(n as u64))
}

/// Draw the drawer over the Code column `column` (the Code leaf's rect).
pub fn show(ui: &mut Ui, state: &mut DrawerState, panels: &mut Panels, cx: &mut PanelCtx, column: Rect, bar_h: f32) {
    if !TABS.contains(&state.tab) {
        state.tab = Tab::Console;
    }
    let s = metrics(ui).s;
    let (bar, open) = rects(column, bar_h, s);
    if !state.open {
        closed_bar(ui, state, panels, cx, bar);
    }
    if state.open {
        open_drawer(ui, state, panels, cx, column, open);
    }
}

/// The closed bar: ▴ Console · last line · Messages chip · input note.
fn closed_bar(ui: &mut Ui, state: &mut DrawerState, panels: &mut Panels, cx: &mut PanelCtx, bar: Rect) {
    let p = palette(ui);
    let s = metrics(ui).s;
    ui.painter().rect(bar, CornerRadius::same(p.radius), p.panel, p.frame, StrokeKind::Inside);
    let response = ui
        .interact(bar, Id::new("wb-drawer-bar"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(OPEN_TIP);
    let summary = panels.console.summary(cx);
    let inner = bar.shrink2(vec2(12.0 * s, p.frame.width));
    let mut row = ui.new_child(
        UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)).id_salt("wb-drawer-row"),
    );
    row.set_clip_rect(inner.intersect(ui.clip_rect()));
    row.spacing_mut().item_spacing.x = 10.0 * s;
    let tone = if summary.waiting { p.warn } else { p.faint };
    let note = RichText::new(input_note(&summary.input_note)).font(text::font(ui, TypeRole::Ui)).color(tone);
    row.add(Label::new(note).selectable(false).wrap_mode(egui::TextWrapMode::Extend));
    if chip(&mut row, &messages_chip(cx.log.entries.len()), ChipKind::Neutral)
        .on_hover_text("Show the Messages log")
        .clicked()
    {
        *state = DrawerState { open: true, tab: Tab::Messages };
    }
    // ▴ Console on the left, then the last line in what is left.
    let rest = row.available_rect_before_wrap();
    let mut left = row.new_child(
        UiBuilder::new().max_rect(rest).layout(Layout::left_to_right(Align::Center)).id_salt("wb-drawer-left"),
    );
    // egui puts an item's spacing after it: 4 px after the caret, 10 px after "Console".
    left.spacing_mut().item_spacing.x = 4.0 * s;
    let caret = 8.0 * s;
    let (caret_rect, _) = left.allocate_exact_size(Vec2::splat(caret), Sense::hover());
    icons::paint(left.painter(), caret_rect, Icon::CaretUp, p.ink);
    left.spacing_mut().item_spacing.x = 10.0 * s;
    let title = RichText::new("Console").font(text::font_weighted(ui, TypeRole::Ui, Weight::Bold)).color(p.ink);
    left.add(Label::new(title).selectable(false).wrap_mode(egui::TextWrapMode::Extend));
    // The last line only where it has room for more than its ellipsis.
    if !summary.last_line.is_empty() && left.available_width() >= LAST_LINE_MIN_W * s {
        let line = RichText::new(format!("last line: {}", summary.last_line))
            .font(text::font(ui, TypeRole::CodeHint))
            .color(p.muted);
        left.add(Label::new(line).selectable(false).truncate());
    }
    if response.clicked() {
        *state = DrawerState { open: true, tab: Tab::Console };
    }
}

/// The open drawer: an Area over the Code view with the tab bar and the panel.
fn open_drawer(ui: &mut Ui, state: &mut DrawerState, panels: &mut Panels, cx: &mut PanelCtx, column: Rect, rect: Rect) {
    let ctx = ui.ctx().clone();
    let p = palette(ui);
    let m = metrics(ui);
    let s = m.s;
    let fw = p.frame.width.round();
    let mut close = false;
    egui::Area::new(Id::new("wb-drawer"))
        .order(Order::Middle)
        .fixed_pos(rect.min)
        .constrain(false)
        .movable(false)
        .fade_in(false)
        .show(&ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(rect.size(), Sense::click());
            ui.painter().add(p.shadow_pop.as_shape(rect, p.radius));
            ui.painter().rect(rect, CornerRadius::same(p.radius), p.panel, Stroke::NONE, StrokeKind::Inside);
            let strip = Rect::from_min_max(
                pos2(rect.left() + fw, rect.top() + fw),
                pos2(rect.right() - fw, rect.top() + fw + m.tab_bar_h),
            );
            // Console | Messages · n, as dock tabs.
            let font = text::font(ui, TypeRole::DockTab);
            let space_w = ui.ctx().fonts_mut(|f| f.glyph_width(&font, ' '));
            let mut x = strip.left() + 8.0 * s;
            for tab in TABS {
                let badge = panels.badge(tab, cx).unwrap_or_default();
                let mut label = badge_label(tab, &badge);
                let spaces = badge.mark.map_or(0, |_| mark_spaces(MARK_SIZE * s, space_w));
                label.push_str(&" ".repeat(spaces));
                let front = state.tab == tab;
                let color = if front { p.ink } else { label_color(false, badge.mark, &p) };
                let galley = ui.ctx().fonts_mut(|f| f.layout_no_wrap(label, font.clone(), color));
                let tab_rect = Rect::from_min_size(
                    pos2(x, strip.top()),
                    vec2(galley.size().x + 2.0 * TAB_PAD * s, strip.height()),
                );
                let response = ui
                    .interact(tab_rect, Id::new(("wb-drawer-tab", tab)), Sense::click())
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(crate::menus::tab_description(tab));
                let painter = ui.painter();
                let text_pos = pos2(tab_rect.left() + TAB_PAD * s, tab_rect.center().y - galley.size().y / 2.0);
                let text_right = text_pos.x + galley.size().x;
                painter.galley(text_pos, galley, color);
                if let Some(mark) = badge.mark {
                    let room = (spaces.max(1) - 1) as f32 * space_w;
                    let center = pos2(text_right - room / 2.0, tab_rect.center().y);
                    let (icon, _) = mark_icon(mark, &p);
                    icons::paint(painter, Rect::from_center_size(center, Vec2::splat(MARK_SIZE * s)), icon, color);
                }
                if front {
                    let bar = Rect::from_min_max(pos2(tab_rect.left(), tab_rect.bottom() - TAB_BAR_W), tab_rect.max);
                    painter.rect_filled(bar, 0.0, p.tab_bar);
                }
                if response.clicked() {
                    state.tab = tab;
                }
                x = tab_rect.right();
            }
            // ▾ closes the drawer.
            let size = 24.0 * s;
            let close_rect =
                Rect::from_center_size(pos2(strip.right() - 8.0 * s - size / 2.0, strip.center().y), Vec2::splat(size));
            let response = ui
                .interact(close_rect, Id::new("wb-drawer-close"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(CLOSE_TIP);
            let caret_color = if response.hovered() { p.ink } else { p.muted };
            if response.hovered() {
                ui.painter().rect_filled(close_rect, CornerRadius::same(p.btn_radius), p.btn_hover);
            }
            icons::paint(
                ui.painter(),
                Rect::from_center_size(close_rect.center(), Vec2::splat(9.0 * s)),
                Icon::CaretDown,
                caret_color,
            );
            close |= response.clicked();
            // The tab's accessory between the tabs and ▾ (its actions move into the body when there is no room).
            let slot = Rect::from_x_y_ranges(x + 8.0..=(close_rect.left() - 8.0).max(x + 8.0), strip.y_range());
            let hidden = slot.width() < ACCESSORY_MIN_WIDTH;
            cx.chrome.accessory_hidden = hidden;
            cx.chrome.bottom_inset = 0.0;
            if !hidden {
                let mut bar_ui = ui.new_child(
                    UiBuilder::new()
                        .max_rect(slot)
                        .layout(Layout::right_to_left(Align::Center))
                        .id_salt(("wb-drawer-accessory", state.tab)),
                );
                bar_ui.set_clip_rect(slot);
                panels.tab_bar_accessory(state.tab, &mut bar_ui, cx);
            }
            let px = ui.ctx().pixels_per_point().recip();
            ui.painter().hline(rect.x_range(), strip.bottom() + px / 2.0, Stroke::new(px, p.rule.color));
            let body = Rect::from_min_max(
                pos2(rect.left() + fw, strip.bottom() + px),
                pos2(rect.right() - fw, rect.bottom() - fw),
            );
            let mut body_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(body)
                    .layout(Layout::top_down(Align::Min))
                    .id_salt(("wb-drawer-body", state.tab)),
            );
            body_ui.set_clip_rect(body);
            panels.tab_ui(state.tab, &mut body_ui, cx);
            let state_edited = cx.chrome.state_edited;
            *cx.chrome = Chrome { state_edited, ..Chrome::default() };
            ui.painter().rect_stroke(rect, CornerRadius::same(p.radius), p.frame, StrokeKind::Inside);
        });
    // Esc (when no modal window or menu is open) and a click on the code close it.
    let blocked = ctx.memory(|m| m.top_modal_layer()).is_some() || Popup::is_any_open(&ctx);
    if !blocked && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
        close = true;
    }
    let clicked_code = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::PointerButton { pos, pressed: true, .. } => Some(*pos),
            _ => None,
        })
    });
    if let Some(pos) = clicked_code
        && column.contains(pos)
        && !rect.contains(pos)
        && ctx.layer_id_at(pos).is_none_or(|layer| layer.order == Order::Background)
    {
        close = true;
    }
    if close {
        state.open = false;
    }
}
