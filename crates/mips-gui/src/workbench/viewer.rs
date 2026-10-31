//! The dock's tab viewer and chrome: the egui_dock style built from the
//! tokens, the DockArea flags, leaf frames, the 3 px active-tab bar, badge
//! marks, the keyboard focus ring and the tab-bar accessory slot (SS §3.5,
//! §4.3; PLAN §3 C8, errata §1.1). In the merged Compact Run leaf it also
//! draws More ▾, the Machine strip and the caption (SS §11.4, §11.5).
//!
//! The per-tab Chrome protocol:
//!
//! 1. `on_tab_button`, called for every tab of a leaf before that leaf's
//!    body, records the bar's vertical extent and each tab's rect.
//! 2. `ui`, for the leaf's active tab, computes the free width of the bar
//!    `[last_tab_right + 8, bar_right − 8]`, sets `chrome.accessory_hidden`
//!    (free < 60) and `chrome.bottom_inset` (the drawer over the Code view in
//!    Compact), draws `Panels::tab_bar_accessory` into that slot, calls
//!    `Panels::tab_ui`, and resets both fields.

use super::LayoutMode;
use super::layout::{self, DockKind, bit};
use crate::menus::tab_description;
use crate::panels::{BadgeMark, Chrome, PanelCtx, Panels, Tab, TabBadge};
use crate::theme::{Palette, ThemeId};
use crate::wb;
use crate::wb::icons::{self, Icon};
use crate::wb::menu::{self as wbmenu, MenuItem};
use crate::wb::metrics::{Metrics, TAB_BAR_W};
use crate::wb::text::{self, TypeRole};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontId, Id, Layout, Margin, Painter, Popup, Rangef, Rect, RichText,
    Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, WidgetInfo, WidgetText, WidgetType, pos2, vec2,
};
use egui_dock::tab_viewer::OnCloseResponse;
use egui_dock::{DockArea, DockState, Style, TabBodyStyle, TabInteractionStyle, TabStyle, TabViewer};

/// Below this free width (points) the tab bar has no room for an accessory.
pub const ACCESSORY_MIN_WIDTH: f32 = 60.0;
/// The padding egui_dock puts on each side of a tab title.
const TAB_TEXT_PAD: f32 = 8.0;
/// The boards' tab padding (0 10 px).
const TAB_PAD: f32 = 10.0;
/// The boards' tab-bar padding before the first tab and after the last (0 8 px).
const BAR_PAD: f32 = 8.0;
/// egui_dock's close button on a closeable tab (`Style::TAB_CLOSE_BUTTON_SIZE`, crate-private there).
const TAB_CLOSE_W: f32 = 24.0;
/// A painted badge mark (px at the default text size).
const MARK_SIZE: f32 = 7.0;
/// The ▲ mark is larger: 9 × 8 px on the boards ("Stack ▲", R40).
const TRIANGLE_MARK_SIZE: f32 = 9.0;

/// The painted size of a badge mark's icon (px at the default text size).
pub fn mark_size(icon: Icon) -> f32 {
    if icon == Icon::Triangle { TRIANGLE_MARK_SIZE } else { MARK_SIZE }
}
/// The 1 px rule under a tab bar: egui_dock paints it inside the bar, and the
/// boards put it below their 36 px strip.
const RULE_W: f32 = 1.0;
/// Room kept at the right end of the merged Compact leaf's tab bar for More ▾ (px, SS §11.4).
pub const MORE_RESERVE: f32 = 76.0;
/// The More ▾ menu's width (px).
const MORE_MENU_W: f32 = 180.0;
/// Padding of the merged-dock caption (px, board `SysNarrow1024`: 8 12).
const CAPTION_PAD: Vec2 = vec2(12.0, 8.0);
/// The largest share of the merged leaf's body the caption may take.
pub const CAPTION_MAX_SHARE: f32 = 0.25;
/// The narrowest a tab behind is cut to when its leaf's tabs do not fit
/// even without spacing (px at the default text size, the "…" included).
pub const TITLE_CAP_MIN: f32 = 28.0;

/// The memory key of the tab-title caps measured last frame.
fn caps_id() -> Id {
    Id::new("wb-tab-title-caps")
}

/// The widest each tab behind may be cut to (`None`: shown whole) so that
/// tabs whose whole titles are `full` (text widths) and need `overflow` px
/// fewer fit: the widest titles are cut first, to one common cap.
pub fn title_cap(full: &[f32], overflow: f32, min_cap: f32) -> Option<f32> {
    if overflow <= 0.0 || full.is_empty() {
        return None;
    }
    let cut = |cap: f32| full.iter().map(|w| (w - cap).max(0.0)).sum::<f32>();
    let widest = full.iter().copied().fold(0.0, f32::max);
    if cut(min_cap) < overflow {
        return Some(min_cap);
    }
    let (mut lo, mut hi) = (min_cap, widest);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if cut(mid) >= overflow { lo = mid } else { hi = mid }
    }
    Some(lo.floor())
}

/// `label` cut with "…" to at most `cap` px in `font` (whole when it fits).
pub fn elide_title(ctx: &egui::Context, label: &str, font: &FontId, cap: f32) -> String {
    let width =
        |s: &str| ctx.fonts_mut(|f| f.layout_no_wrap(s.to_owned(), font.clone(), Color32::PLACEHOLDER).size().x);
    if width(label) <= cap {
        return label.to_owned();
    }
    let chars: Vec<char> = label.chars().collect();
    let mut n = chars.len();
    while n > 1 {
        n -= 1;
        let cut: String = chars[..n].iter().collect::<String>().trim_end().to_owned() + "…";
        if width(&cut) <= cap {
            return cut;
        }
    }
    format!("{}…", chars.first().copied().unwrap_or_default())
}
/// The caption's second sentence (board `SysNarrow1024`).
pub const CAPTION_DRAG: &str = "Tabs can still be dragged out into their own window.";

/// The DockArea id of a dock: `("wb-dock", stage, compact)`.
pub fn dock_id(kind: DockKind) -> Id {
    Id::new(("wb-dock", kind.stage, kind.compact))
}

/// The tab bar's padding before the first tab and after the last one (the
/// board's 8 px plus the 2 px of the tabs' 10 px padding that egui_dock does
/// not give), in points.
fn bar_pad(m: &Metrics) -> f32 {
    ((BAR_PAD + TAB_PAD - TAB_TEXT_PAD) * m.s).round()
}

/// The egui_dock style from the tokens (SS §4.3, boards `Dock*`): 36 px tab
/// bars on the panel colour with a rule below, tabs sized to their text
/// (`fill_tab_bar = false`, no minimum width) and padded 0 10, kept clear of
/// both borders, a transparent gap between docks, and bodies inset by the
/// frame width (the shell paints the frame over the leaf). The bar's height
/// adds the frame above the strip and the rule below it, so the body starts
/// where the boards' does.
pub fn dock_style(egui_style: &egui::Style, p: &Palette, m: &Metrics, mode: LayoutMode) -> Style {
    let mut s = Style::from_egui(egui_style);
    let fw = p.frame.width.round().clamp(0.0, 8.0);
    let fwi = fw as i8;
    let r = p.radius;
    s.dock_area_padding = None;
    s.main_surface_border_stroke = Stroke::NONE;
    s.main_surface_border_rounding = CornerRadius::ZERO;

    s.separator.width = mode.gap();
    s.separator.extra = layout::SEPARATOR_EXTRA;
    s.separator.extra_interact_width = 4.0;
    s.separator.color_idle = Color32::TRANSPARENT;
    s.separator.color_hovered = p.accent.gamma_multiply(0.25);
    s.separator.color_dragged = p.accent.gamma_multiply(0.40);

    s.tab_bar.height = m.tab_bar_h + fw + RULE_W;
    s.tab_bar.bg_fill = p.panel;
    s.tab_bar.hline_color = p.rule.color;
    s.tab_bar.corner_radius = CornerRadius { nw: r, ne: r, sw: 0, se: 0 };
    s.tab_bar.fill_tab_bar = false;
    s.tab_bar.show_scroll_bar_on_overflow = false;
    let pad = bar_pad(m).clamp(0.0, 100.0) as i8;
    s.tab_bar.inner_margin = Margin { left: fwi + pad, right: fwi + pad, top: fwi, bottom: 0 };

    let look = |text_color: Color32| TabInteractionStyle {
        outline_color: Color32::TRANSPARENT,
        corner_radius: CornerRadius::ZERO,
        bg_fill: p.panel,
        text_color,
    };
    s.tab.active = look(p.ink);
    s.tab.focused = look(p.ink);
    s.tab.hovered = look(p.ink);
    s.tab.inactive = look(p.muted);
    s.tab.active_with_kb_focus = look(p.ink);
    s.tab.focused_with_kb_focus = look(p.ink);
    s.tab.inactive_with_kb_focus = look(p.muted);
    s.tab.tab_body = TabBodyStyle {
        inner_margin: Margin { left: fwi, right: fwi, top: 0, bottom: fwi },
        stroke: Stroke::NONE,
        corner_radius: CornerRadius { nw: 0, ne: 0, sw: r, se: r },
        bg_fill: p.panel,
        hidden_tab_bar_drag_height: Some(0.0),
    };
    s.tab.hline_below_active_tab_name = true;
    s.tab.minimum_width = None;
    s.tab.spacing = 2.0 * (TAB_PAD - TAB_TEXT_PAD) * m.s;

    s.buttons.show_tab_bar_size = 0.0;
    s.buttons.show_tab_bar_hover_expand = 0.0;
    s.buttons.close_tab_color = p.muted;
    s.buttons.close_tab_active_color = p.ink;
    s.buttons.close_tab_bg_fill = p.btn_hover;

    s.overlay.selection_color = p.accent.gamma_multiply(0.30);
    s.overlay.button_color = p.raised;
    s.overlay.button_border_stroke = Stroke::new(1.0, p.border);
    s.overlay.hovered_leaf_highlight.stroke = Stroke::new(2.0, p.accent);
    s
}

/// The Compact Run dock keeps room at the right end of its tab bars for More ▾ (SS §4.3, §11.4).
pub fn reserve_more(style: &mut Style, m: &Metrics) {
    let more = (MORE_RESERVE * m.s).round().clamp(0.0, 100.0) as i8;
    style.tab_bar.inner_margin.right = style.tab_bar.inner_margin.right.saturating_add(more);
}

/// The DockArea of a dock with the workbench flags (SS §4.3): only closeable
/// tabs get a ×, no add / close-all / collapse buttons, hidable tab bars for
/// the primary leaves, no tab context menus, draggable tabs, and floating
/// windows kept inside `bounds`.
pub fn dock_area(dock: &mut DockState<Tab>, kind: DockKind, style: Style, bounds: Rect) -> DockArea<'_, Tab> {
    DockArea::new(dock)
        .id(dock_id(kind))
        .style(style)
        .show_close_buttons(true)
        .show_add_buttons(false)
        .show_leaf_close_all_buttons(false)
        .show_leaf_collapse_buttons(false)
        .hidable_tab_bars(true)
        .tab_context_menus(false)
        .draggable_tabs(true)
        .window_bounds(bounds)
}

/// The frame of every leaf of the main surface (floating windows take theirs
/// from the visuals), and the rule under each tab bar across the whole leaf.
/// The Code leaf's frame ends `code_inset` above its bottom (the Compact
/// console drawer sits there).
pub fn paint_leaf_frames(painter: &Painter, dock: &DockState<Tab>, p: &Palette, bar_h: f32, code_inset: f32) {
    let px = painter.ctx().pixels_per_point().recip();
    for (path, leaf) in dock.iter_leaves() {
        if !path.surface.is_main() || !leaf.rect.is_positive() {
            continue;
        }
        if !leaf.tab_bar_hidden {
            painter.hline(leaf.rect.x_range(), leaf.rect.top() + bar_h - px, Stroke::new(px, p.rule.color));
        }
        let mut rect = leaf.rect;
        if leaf.tabs.contains(&Tab::Code) {
            rect.max.y = (rect.max.y - code_inset).max(rect.min.y);
        }
        painter.rect_stroke(rect, p.radius, p.frame, StrokeKind::Inside);
    }
}

/// A tab's label: `"{title} · {text}"` when the badge has a text (SS §3.5).
/// A painted mark goes after it, a space apart, in room of its own
/// ([`mark_spaces`], PLAN R46).
pub fn badge_label(tab: Tab, badge: &TabBadge) -> String {
    let mut s = tab.title().to_owned();
    if let Some(text) = &badge.text {
        s.push_str(" · ");
        s.push_str(text);
    }
    s
}

/// A tab's title with the gap a mark needs at its smallest: the label plus
/// two spaces when the badge has a mark. The viewer sizes the gap to the
/// font ([`mark_spaces`]).
pub fn title_text(tab: Tab, badge: &TabBadge) -> String {
    let mut s = badge_label(tab, badge);
    if badge.mark.is_some() {
        s.push_str("  ");
    }
    s
}

/// How many spaces a title ends with to hold a mark `mark_w` wide, a space
/// after the text (`Stack ▲`, `CP0 ●`).
pub fn mark_spaces(mark_w: f32, space_w: f32) -> usize {
    1 + (mark_w / space_w.max(0.5)).ceil() as usize
}

/// The icon and colour of a badge mark.
pub fn mark_icon(mark: BadgeMark, p: &Palette) -> (Icon, Color32) {
    match mark {
        BadgeMark::Error => (Icon::Dot, p.error),
        BadgeMark::Warn => (Icon::Triangle, p.label),
        BadgeMark::Info => (Icon::Dot, p.accent),
        BadgeMark::Partial => (Icon::HalfDot, p.label),
        BadgeMark::ErrorCross => (Icon::Cross, p.error),
        BadgeMark::WarnTriangle => (Icon::Triangle, p.warn),
    }
}

/// The colour of a tab's label and mark (RB §2.2): ink on the front tab, the
/// mark's tone on a tab behind (e.g. Messages turns `error` while the log
/// holds an error), else the inactive `muted`.
pub fn label_color(front: bool, mark: Option<BadgeMark>, p: &Palette) -> Color32 {
    match mark {
        _ if front => p.ink,
        Some(mark) => mark_icon(mark, p).1,
        None => p.muted,
    }
}

/// "A, B and C".
fn joined(names: &[&str]) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The caption under the merged Compact dock (board `SysNarrow1024`): which
/// tabs More ▾ holds, and that tabs can still be dragged out.
pub fn merged_caption(behind: &[Tab]) -> String {
    if behind.is_empty() {
        return CAPTION_DRAG.to_owned();
    }
    let names: Vec<&str> = behind.iter().map(|t| t.title()).collect();
    format!("More ▾ holds {}. {CAPTION_DRAG}", joined(&names))
}

/// Whether tabs of these widths fit `room` points with `spacing` between them.
pub fn fits(widths: &[f32], room: f32, spacing: f32) -> bool {
    let n = widths.len() as f32;
    widths.iter().sum::<f32>() + (n - 1.0).max(0.0) * spacing <= room + 0.5
}

/// The current leaf's tab bar: its vertical extent and every tab's rect, left to right.
#[derive(Clone, Debug)]
struct Bar {
    y: Rangef,
    tabs: Vec<(Tab, Rect)>,
}

impl Bar {
    fn left(&self) -> f32 {
        self.tabs.first().map_or(0.0, |(_, r)| r.left())
    }

    fn right(&self) -> f32 {
        self.tabs.iter().fold(f32::NEG_INFINITY, |x, (_, r)| x.max(r.right()))
    }
}

/// The merged leaf's tab bar as drawn: each tab's offset from the first tab
/// and its width, and the width the bar shows (left of More ▾).
#[derive(Clone, Debug, PartialEq)]
pub struct BarGeometry {
    pub tabs: Vec<(Tab, f32, f32)>,
    pub view: f32,
}

impl BarGeometry {
    /// The scroll that shows whole tabs from the first one, or from the
    /// first one that still leaves the front tab (`active`) in view. `None`
    /// when `tabs` is not the bar this was measured on.
    pub fn scroll_for(&self, tabs: &[Tab], active: usize) -> Option<f32> {
        if tabs.len() != self.tabs.len() || tabs.iter().zip(&self.tabs).any(|(a, (b, _, _))| a != b) {
            return None;
        }
        let &(_, offset, width) = self.tabs.get(active)?;
        let end = offset + width;
        let first = self.tabs[..=active].iter().map(|&(_, o, _)| o).find(|&o| end - o <= self.view + 0.5);
        Some(-first.unwrap_or(offset))
    }
}

/// Draws each dock tab with its panel and runs the per-tab Chrome protocol.
pub struct Viewer<'a, 'b> {
    pub panels: &'a mut Panels,
    pub cx: &'a mut PanelCtx<'b>,
    bar: Option<Bar>,
    /// Tabs in front of their leaf, and tabs in floating windows (one bit per tab).
    active: u32,
    floating: u32,
    /// The tabs of the merged Compact Run leaf (one bit per tab), and that leaf in order.
    merged: u32,
    merged_tabs: Vec<Tab>,
    /// The height the Compact console drawer covers at the bottom of the Code view.
    code_inset: f32,
    /// Each tab's badge mark, noted by `title` for `on_tab_button`.
    marks: [Option<BadgeMark>; Tab::ALL.len()],
    font: Option<FontId>,
    space_w: f32,
    palette: Palette,
    scale: f32,
    bar_h: f32,
    bar_pad: f32,
    closed: Vec<Tab>,
    more_choice: Option<Tab>,
    merged_bar: Option<BarGeometry>,
    /// Tabs whose leaf drops the spacing between tabs this frame (they did
    /// not fit their bar last frame), and the same measured now.
    tight: u32,
    tight_next: u32,
    /// The cap on each tab's title text from last frame (0: whole), and the
    /// whole and shown title text widths of this frame (POLISH-KIT: a leaf
    /// whose tabs do not fit even tight cuts its tabs behind with "…").
    caps: [f32; Tab::ALL.len()],
    full_w: [f32; Tab::ALL.len()],
    shown_w: [f32; Tab::ALL.len()],
    ctx: Option<egui::Context>,
    /// The chrome each tab saw while it was drawn (tests).
    #[cfg(test)]
    pub chrome_seen: Vec<(Tab, Chrome)>,
}

impl<'a, 'b> Viewer<'a, 'b> {
    pub fn new(panels: &'a mut Panels, cx: &'a mut PanelCtx<'b>) -> Self {
        Self {
            panels,
            cx,
            bar: None,
            active: 0,
            floating: 0,
            merged: 0,
            merged_tabs: Vec::new(),
            code_inset: 0.0,
            marks: [None; Tab::ALL.len()],
            font: None,
            space_w: 3.0,
            palette: *ThemeId::Light.palette(),
            scale: 1.0,
            bar_h: 36.0,
            bar_pad: BAR_PAD + TAB_PAD - TAB_TEXT_PAD,
            closed: Vec::new(),
            more_choice: None,
            merged_bar: None,
            tight: 0,
            tight_next: 0,
            caps: [0.0; Tab::ALL.len()],
            full_w: [0.0; Tab::ALL.len()],
            shown_w: [0.0; Tab::ALL.len()],
            ctx: None,
            #[cfg(test)]
            chrome_seen: Vec::new(),
        }
    }

    /// Note the dock's front and floating tabs and the ui's tokens and tab
    /// font, before the dock is drawn.
    pub fn for_dock(mut self, dock: &DockState<Tab>, ui: &Ui) -> Self {
        for (path, leaf) in dock.iter_leaves() {
            if let Some(&tab) = leaf.tabs.get(leaf.active.0) {
                self.active |= bit(tab);
            }
            if !path.surface.is_main() {
                self.floating |= leaf.tabs.iter().fold(0, |bits, &t| bits | bit(t));
            }
        }
        let m = wb::metrics::metrics(ui);
        self.palette = crate::theme::palette(ui);
        let font = text::font(ui, TypeRole::DockTab);
        self.space_w = ui.ctx().fonts_mut(|f| f.glyph_width(&font, ' '));
        self.font = Some(font);
        self.scale = m.s;
        self.bar_h = m.tab_bar_h;
        self.bar_pad = bar_pad(&m);
        self.caps = ui.data(|d| d.get_temp(caps_id())).unwrap_or([0.0; Tab::ALL.len()]);
        self.ctx = Some(ui.ctx().clone());
        self
    }

    /// Note which dock this is: in the Compact Run dock the merged leaf gets
    /// More ▾, the Machine strip and the caption, and the Code view leaves
    /// `code_inset` free at its bottom for the console drawer.
    pub fn for_kind(mut self, kind: DockKind, dock: &DockState<Tab>, code_inset: f32) -> Self {
        self.code_inset = code_inset;
        if kind.compact
            && let Some(node) = layout::home_leaf(dock.main_surface(), kind, super::DockGroup::RunTop)
            && let Ok(leaf) = dock.main_surface().leaf(node)
        {
            self.merged_tabs = leaf.tabs.clone();
            self.merged = leaf.tabs.iter().fold(0, |bits, &t| bits | bit(t));
        }
        self
    }

    /// The tabs whose leaf did not fit its tabs last frame ([`Self::take_tight`]).
    pub fn with_tight(mut self, tabs: u32) -> Self {
        self.tight = tabs;
        self
    }

    /// The tabs of every leaf whose tabs do not fit its bar with the boards'
    /// spacing (measured this frame): next frame they sit closer together, so
    /// the last one keeps its padding from the dock's border (PLAN R58).
    pub fn take_tight(&mut self) -> u32 {
        std::mem::take(&mut self.tight_next)
    }

    /// The tabs closed with their × in a floating window this frame (they dock again).
    pub fn take_closed(&mut self) -> Vec<Tab> {
        std::mem::take(&mut self.closed)
    }

    /// The tab chosen in the More ▾ menu this frame.
    pub fn take_more_choice(&mut self) -> Option<Tab> {
        self.more_choice.take()
    }

    /// The merged leaf's tab bar as drawn this frame.
    pub fn take_merged_bar(&mut self) -> Option<BarGeometry> {
        self.merged_bar.take()
    }

    fn is_front(&self, tab: Tab) -> bool {
        self.active & bit(tab) != 0
    }

    fn is_floating(&self, tab: Tab) -> bool {
        self.floating & bit(tab) != 0
    }

    fn in_merged_leaf(&self, tab: Tab) -> bool {
        self.merged & bit(tab) != 0 && !self.is_floating(tab)
    }

    /// The boards' spacing between two tabs (their 0 10 padding beyond egui_dock's 0 8).
    fn tab_spacing(&self) -> f32 {
        2.0 * (TAB_PAD - TAB_TEXT_PAD) * self.scale
    }

    /// The spaces at the end of a title that hold its mark.
    fn mark_room(&self, mark: BadgeMark) -> usize {
        mark_spaces(mark_size(mark_icon(mark, &self.palette).0) * self.scale, self.space_w)
    }

    /// Measure a leaf's bar with its whole titles: when they do not fit with
    /// the boards' spacing the leaf goes tight next frame (PLAN R58), and
    /// when they do not fit even tight its tabs behind `front` are cut with
    /// "…" to a common cap, so no tab runs past the dock's border. The merged
    /// Compact leaf has More ▾ instead.
    fn fit_titles(&mut self, ui: &Ui, b: &Bar, body: Rect, front: Tab, merged: bool) {
        let mut caps = self.caps;
        let before = caps;
        for &(t, _) in &b.tabs {
            caps[t as usize] = 0.0;
        }
        if !merged {
            // Each tab's width with its whole title.
            let whole: Vec<f32> =
                b.tabs.iter().map(|&(t, r)| r.width() - self.shown_w[t as usize] + self.full_w[t as usize]).collect();
            let room = body.width() - 2.0 * self.bar_pad;
            if !fits(&whole, room, self.tab_spacing()) {
                self.tight_next |= b.tabs.iter().fold(0, |bits, &(t, _)| bits | bit(t));
            }
            let overflow = whole.iter().sum::<f32>() - room;
            let behind: Vec<Tab> = b.tabs.iter().map(|&(t, _)| t).filter(|&t| t != front).collect();
            let full: Vec<f32> = behind.iter().map(|&t| self.full_w[t as usize]).collect();
            if let Some(cap) = title_cap(&full, overflow + 1.0, TITLE_CAP_MIN * self.scale) {
                for (&t, &w) in behind.iter().zip(&full) {
                    if w > cap {
                        caps[t as usize] = cap;
                    }
                }
            }
        }
        if caps != before {
            self.caps = caps;
            ui.data_mut(|d| d.insert_temp(caps_id(), caps));
            ui.ctx().request_repaint();
        }
    }

    /// More ▾ after the merged leaf's whole tabs: it covers the tabs the
    /// bar's end cuts and lists every tab of the leaf (SS §11.4). Returns
    /// the tabs it holds (those not wholly in view).
    fn more_button(&mut self, ui: &mut Ui, bar: &Bar, body: Rect, front: Tab) -> Vec<Tab> {
        let p = self.palette;
        let s = self.scale;
        let (clip_left, clip_right) =
            (body.left() + self.bar_pad, body.right() - self.bar_pad - (MORE_RESERVE * s).round());
        let whole = |r: &Rect| r.left() >= clip_left - 0.5 && r.right() <= clip_right + 0.5;
        let behind: Vec<Tab> = bar.tabs.iter().filter(|(_, r)| !whole(r)).map(|(t, _)| *t).collect();
        let first = bar.left();
        self.merged_bar = Some(BarGeometry {
            tabs: bar.tabs.iter().map(|(t, r)| (*t, r.left() - first, r.width())).collect(),
            view: clip_right - clip_left,
        });
        let strip = Rect::from_x_y_ranges(body.left()..=body.right(), bar.y);
        let painter = ui.ctx().layer_painter(ui.layer_id()).with_clip_rect(strip);
        // Cover the tabs the bar's end cuts (and those scrolled out at its start).
        let view = Rect::from_x_y_ranges(clip_left..=clip_right, bar.y);
        for (_, r) in bar.tabs.iter().filter(|(_, r)| !whole(r)) {
            let cut = r.intersect(view);
            if cut.is_positive() {
                painter.rect_filled(cut.expand2(vec2(TAB_PAD * s, 0.0)).intersect(strip), 0.0, p.panel);
            }
        }
        let last = bar.tabs.iter().filter(|(_, r)| whole(r)).map(|(_, r)| r.right()).reduce(f32::max);
        let x = last.map_or(clip_left, |r| r + 2.0 * (TAB_PAD - TAB_TEXT_PAD) * s);
        let font = self.font.clone().unwrap_or_else(|| text::font(ui, TypeRole::DockTab));
        let label = ui.ctx().fonts_mut(|f| f.layout_no_wrap("More".to_owned(), font, Color32::PLACEHOLDER));
        let (caret, gap) = (8.0 * s, 4.0 * s);
        let width = TAB_TEXT_PAD * s + label.size().x + gap + caret + TAB_TEXT_PAD * s;
        let rect = Rect::from_x_y_ranges(x..=x + width, bar.y);
        let mut more_ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("wb-more"));
        more_ui.set_clip_rect(rect.intersect(strip));
        let response =
            more_ui.interact(rect, Id::new("wb-more-tabs"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "More tabs"));
        let open = Popup::is_id_open(ui.ctx(), Popup::default_response_id(&response));
        let color = if open || response.hovered() || response.has_focus() { p.ink } else { p.muted };
        let text_pos = pos2(rect.left() + TAB_TEXT_PAD * s, rect.center().y - label.size().y / 2.0);
        let caret_rect = Rect::from_center_size(
            pos2(text_pos.x + label.size().x + gap + caret / 2.0, rect.center().y),
            Vec2::splat(caret),
        );
        painter.galley(text_pos, label, color);
        icons::paint(&painter, caret_rect, Icon::CaretDown, color);
        if response.has_focus() && wb::focus::keyboard_nav(ui.ctx()) {
            wb::focus::ring_rect(&painter, rect.shrink(3.0), &p);
        }
        let response = if open { response } else { response.on_hover_text("Every tab of this dock") };
        let tabs = self.merged_tabs.clone();
        let mut chosen = None;
        Popup::menu(&response).frame(wbmenu::menu_frame(&p)).gap(2.0).show(|ui| {
            ui.set_min_width(MORE_MENU_W * s);
            ui.spacing_mut().item_spacing.y = 0.0;
            for tab in tabs {
                let mut item = MenuItem::new(tab.title()).tooltip(tab_description(tab));
                if tab == front {
                    item = item.check(true);
                }
                if wbmenu::item(ui, item).clicked() {
                    chosen = Some(tab);
                }
            }
        });
        if chosen.is_some_and(|t| t != front) {
            self.more_choice = chosen;
        }
        behind
    }

    /// The merged leaf's body: the Machine strip on top (unless Machine is in
    /// front), the tab's panel, and the caption at the bottom (SS §11.4, §11.5).
    fn merged_body(&mut self, ui: &mut Ui, tab: Tab, behind: &[Tab]) {
        if tab != Tab::Machine {
            self.panels.machine_strip(ui, self.cx);
        }
        let rest = ui.available_rect_before_wrap();
        let p = self.palette;
        let pad = CAPTION_PAD * self.scale;
        let caption = text::glyph_text(
            ui,
            TypeRole::Caption,
            &merged_caption(behind),
            p.muted,
            TextWrapping::wrap_at_width((rest.width() - 2.0 * pad.x).max(1.0)),
        );
        // The caption gives way when it would take more than a quarter of
        // the leaf (narrow windows, large text): the panel comes first.
        let caption_h = caption.size().y + 2.0 * pad.y;
        let show_caption = caption_h <= rest.height() * CAPTION_MAX_SHARE;
        let caption_h = if show_caption { caption_h } else { 0.0 };
        let panel = Rect::from_min_max(rest.min, pos2(rest.right(), rest.bottom() - caption_h));
        let mut child =
            ui.new_child(UiBuilder::new().max_rect(panel).layout(*ui.layout()).id_salt(("mips-merged", tab)));
        child.set_clip_rect(panel.intersect(ui.clip_rect()));
        self.panels.tab_ui(tab, &mut child, self.cx);
        if show_caption {
            let at = pos2(rest.left() + pad.x, rest.bottom() - caption_h + pad.y);
            caption.paint(&ui.painter().with_clip_rect(rest.intersect(ui.clip_rect())), at, p.muted);
        }
    }
}

impl TabViewer for Viewer<'_, '_> {
    type Tab = Tab;

    fn id(&mut self, tab: &mut Tab) -> Id {
        Id::new(("mips-tab", *tab))
    }

    fn title(&mut self, tab: &mut Tab) -> WidgetText {
        let badge = self.panels.badge(*tab, self.cx).unwrap_or_default();
        self.marks[*tab as usize] = badge.mark;
        let mut s = badge_label(*tab, &badge);
        if let (Some(ctx), Some(font)) = (&self.ctx, &self.font) {
            let i = *tab as usize;
            let width = |s: &str| {
                ctx.fonts_mut(|f| f.layout_no_wrap(s.to_owned(), font.clone(), Color32::PLACEHOLDER).size().x)
            };
            self.full_w[i] = width(&s);
            // A tab behind in a leaf too narrow for every title is cut with "…".
            if self.caps[i] > 0.0 && !self.is_front(*tab) {
                s = elide_title(ctx, &s, font, self.caps[i]);
            }
            self.shown_w[i] = width(&s);
        }
        if let Some(mark) = badge.mark {
            s.push_str(&" ".repeat(self.mark_room(mark)));
        }
        let mut title = RichText::new(s);
        if let Some(font) = &self.font {
            title = title.font(font.clone());
        }
        // A tab behind with a mark takes the mark's tone (RB §2.2).
        if badge.mark.is_some() && !self.is_front(*tab) {
            title = title.color(label_color(false, badge.mark, &self.palette));
        }
        title.into()
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Tab) {
        let tab = *tab;
        let body = ui.max_rect();
        // The bar noted by on_tab_button belongs to this leaf only when it sits right above the body.
        let bar = self
            .bar
            .take()
            .filter(|b| (b.y.max - body.top()).abs() <= 2.0 && b.right() > body.left() && b.left() < body.right());
        let merged = self.in_merged_leaf(tab);
        if let Some(b) = bar.as_ref() {
            self.fit_titles(ui, b, body, tab, merged);
        }
        let slot = bar.as_ref().filter(|_| !merged).map(|b| {
            let right = b.right();
            Rect::from_x_y_ranges(Rangef::new(right + 8.0, (body.right() - 8.0).max(right + 8.0)), b.y)
        });
        let hidden = slot.is_none_or(|s| s.width() < ACCESSORY_MIN_WIDTH);
        self.cx.chrome.accessory_hidden = hidden;
        self.cx.chrome.bottom_inset = if tab == Tab::Code && !self.is_floating(tab) { self.code_inset } else { 0.0 };
        if let Some(slot) = slot.filter(|_| !hidden) {
            let mut bar_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(slot)
                    .layout(Layout::right_to_left(Align::Center))
                    .id_salt(("mips-tab-bar", tab)),
            );
            bar_ui.set_clip_rect(slot);
            self.panels.tab_bar_accessory(tab, &mut bar_ui, self.cx);
        }
        #[cfg(test)]
        self.chrome_seen.push((tab, self.cx.chrome.clone()));
        if merged {
            let behind = bar.as_ref().map(|b| self.more_button(ui, b, body, tab)).unwrap_or_default();
            self.merged_body(ui, tab, &behind);
        } else {
            self.panels.tab_ui(tab, ui, self.cx);
        }
        let state_edited = self.cx.chrome.state_edited;
        *self.cx.chrome = Chrome { state_edited, ..Chrome::default() };
    }

    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        let rect = response.rect;
        // The tabs of one bar share its height and run left to right; anything
        // else starts the bar of another leaf.
        match &mut self.bar {
            Some(b) if b.y == rect.y_range() && rect.left() >= b.left() => b.tabs.push((*tab, rect)),
            _ => self.bar = Some(Bar { y: rect.y_range(), tabs: vec![(*tab, rect)] }),
        }
        // The boards pad tabs 0 10 where egui_dock pads the title 0 8: the
        // underline spans the board's padding (the 2 px on each side are the
        // tab spacing).
        let ext = (TAB_PAD - TAB_TEXT_PAD) * self.scale;
        let clip = response.interact_rect.expand2(Vec2::new(ext, 0.0));
        let painter = response.ctx.layer_painter(response.layer_id).with_clip_rect(clip);
        let p = &self.palette;
        let px = response.ctx.pixels_per_point().recip();
        let front = self.is_front(*tab);
        if front {
            let bar = Rect::from_min_max(
                pos2(rect.left() - ext, rect.bottom() - px - TAB_BAR_W),
                pos2(rect.right() + ext, rect.bottom() - px),
            );
            painter.rect_filled(bar, 0.0, p.tab_bar);
        }
        if let Some(mark) = self.marks[*tab as usize] {
            // The mark fills the title's trailing spaces after the first one.
            let close = if self.is_closeable(tab) { TAB_CLOSE_W.min(self.bar_h) } else { 0.0 };
            let room = (self.mark_room(mark) - 1) as f32 * self.space_w;
            let center = pos2(rect.right() - close - TAB_TEXT_PAD - room / 2.0, rect.center().y);
            let (icon, _) = mark_icon(mark, p);
            let color = label_color(front, Some(mark), p);
            let side = mark_size(icon) * self.scale;
            icons::paint(&painter, Rect::from_center_size(center, Vec2::splat(side)), icon, color);
        }
        if response.has_focus() && wb::focus::keyboard_nav(&response.ctx) {
            wb::focus::ring_rect(&painter, rect.shrink(3.0), p);
        }
        response.clone().on_hover_text(tab_description(*tab));
    }

    /// Optional tabs, and tabs in a floating window, have a × (D5).
    fn is_closeable(&self, tab: &Tab) -> bool {
        tab.is_optional() || self.is_floating(*tab)
    }

    /// A tab closed in a floating window (a popped-out tab) docks again in
    /// its home group; a docked optional tab just closes.
    fn on_close(&mut self, tab: &mut Tab) -> OnCloseResponse {
        if self.is_floating(*tab) {
            self.closed.push(*tab);
        }
        OnCloseResponse::Close
    }

    /// The main views never float.
    fn allowed_in_windows(&self, tab: &mut Tab) -> bool {
        !tab.is_primary()
    }

    /// A primary leaf has no tab bar: its body is inset by the frame on every
    /// side and rounded at every corner.
    /// A leaf whose tabs do not fit its bar drops the spacing between them.
    fn tab_style_override(&self, tab: &Tab, global: &TabStyle) -> Option<TabStyle> {
        if tab.is_primary() {
            let mut style = global.clone();
            style.tab_body.inner_margin.top = style.tab_body.inner_margin.left;
            style.tab_body.corner_radius = CornerRadius::same(self.palette.radius);
            Some(style)
        } else if self.tight & bit(*tab) != 0 {
            Some(TabStyle { spacing: 0.0, ..global.clone() })
        } else {
            None
        }
    }

    /// Panels manage their own scroll areas.
    fn scroll_bars(&self, _tab: &Tab) -> [bool; 2] {
        [false, false]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workbench::Stage;
    use eframe::egui::RawInput;

    #[test]
    fn titles_carry_the_badge_text_and_reserve_the_mark_gap() {
        let badge = TabBadge { text: Some("5".into()), mark: None };
        assert_eq!(title_text(Tab::Messages, &badge), "Messages · 5");
        let badge = TabBadge { text: Some("3".into()), mark: Some(BadgeMark::ErrorCross) };
        assert_eq!(title_text(Tab::Report, &badge), "Report · 3  ");
        assert_eq!(badge_label(Tab::Report, &badge), "Report · 3");
        assert_eq!(title_text(Tab::Cp0, &TabBadge { text: None, mark: Some(BadgeMark::Error) }), "CP0  ");
        assert_eq!(title_text(Tab::Stack, &TabBadge::default()), "Stack");
        // The mark sits a space after the text, in room of its own (PLAN R46): `Stack ▲`, `CP0 ●`.
        assert_eq!(mark_spaces(7.0, 3.4), 4);
        assert_eq!(mark_spaces(7.0, 7.0), 2);
        let p = ThemeId::Light.palette();
        assert_eq!(mark_icon(BadgeMark::Info, p), (Icon::Dot, p.accent));
        assert_eq!(mark_icon(BadgeMark::WarnTriangle, p), (Icon::Triangle, p.warn));
    }

    /// The label and mark are ink on the front tab and take the mark's tone
    /// behind it (RB §2.2, PLAN R46, R58): Messages turns `error` while the
    /// log holds an error.
    #[test]
    fn marks_are_ink_in_front_and_toned_behind() {
        for id in [ThemeId::Light, ThemeId::Dark, ThemeId::Phosphor] {
            let p = id.palette();
            assert_eq!(label_color(true, Some(BadgeMark::WarnTriangle), p), p.ink);
            assert_eq!(label_color(false, Some(BadgeMark::WarnTriangle), p), p.warn);
            assert_eq!(label_color(false, Some(BadgeMark::Error), p), p.error);
            assert_eq!(label_color(false, None, p), p.muted);
            assert_eq!(label_color(true, None, p), p.ink);
        }
    }

    /// Through the viewer: an inactive Messages tab whose log holds an error is
    /// titled in `error`, with a space and a painted mark after "Messages · n".
    #[test]
    fn messages_title_turns_error_behind() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        let mut panels = Panels::new();
        let mut t = crate::panels::testing::TestCtx::new();
        t.log.push(crate::panels::LogKind::Error, "boom");
        let mut out = ctx.run_ui(RawInput::default(), |ui| {
            let mut cx = t.cx();
            let dock = DockState::new(vec![Tab::Console, Tab::Messages]);
            let mut viewer = Viewer::new(&mut panels, &mut cx).for_dock(&dock, ui);
            let title = viewer.title(&mut Tab::Messages);
            let p = crate::theme::palette(ui);
            let job = title.into_layout_job(ui.style(), egui::FontSelection::Default, Align::LEFT);
            assert!(job.text.starts_with("Messages · 1 "), "{:?}", job.text);
            assert_eq!(job.text.len() - job.text.trim_end().len(), viewer.mark_room(BadgeMark::Error));
            assert!(job.sections.iter().all(|s| s.format.color == p.error), "toned behind");
        });
        out.textures_delta.clear();
    }

    /// The literal non-ASCII characters of the workbench's own strings render.
    /// A leaf too narrow for every title cuts the widest titles behind to
    /// one cap, never below the minimum.
    #[test]
    fn titles_behind_are_cut_to_one_cap() {
        assert_eq!(title_cap(&[50.0, 120.0, 80.0], 0.0, 28.0), None, "they fit");
        let cap = title_cap(&[50.0, 120.0, 80.0], 30.0, 28.0).expect("a cap");
        assert!((90.0..=91.0).contains(&cap), "the widest gives 30 px: {cap}");
        let cap = title_cap(&[50.0, 120.0, 80.0], 80.0, 28.0).expect("a cap");
        assert!((60.0..=61.0).contains(&cap), "the two widest give 80 px together: {cap}");
        assert_eq!(title_cap(&[50.0, 60.0], 500.0, 28.0), Some(28.0), "never below the minimum");
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
        let font = FontId::proportional(14.0);
        assert_eq!(elide_title(&ctx, "Encoding", &font, 500.0), "Encoding");
        let cut = elide_title(&ctx, "Labels & Variables", &font, 60.0);
        assert!(cut.ends_with('…') && cut.len() < "Labels & Variables".len(), "{cut}");
        let w = ctx.fonts_mut(|f| f.layout_no_wrap(cut.clone(), font.clone(), Color32::PLACEHOLDER).size().x);
        assert!(w <= 60.0, "{cut}: {w}");
    }

    #[test]
    fn workbench_glyphs_render() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            assert!(text::missing_glyphs(&ctx, &family, "· – …").is_empty());
        }
    }

    #[test]
    fn style_follows_the_tokens() {
        for id in [ThemeId::Light, ThemeId::Dark, ThemeId::Phosphor] {
            let p = id.palette();
            let m = wb::metrics::metrics_ctx(&egui::Context::default());
            let s = dock_style(&egui::Style::default(), p, &m, LayoutMode::Wide);
            assert!(!s.tab_bar.fill_tab_bar && s.tab.minimum_width.is_none(), "tabs are sized to their text");
            // The frame, the 36 px strip and the 1 px rule below it (boards `Dock*`).
            assert_eq!(s.tab_bar.height, m.tab_bar_h + p.frame.width.round() + 1.0);
            assert_eq!(s.tab_bar.inner_margin.top as f32, p.frame.width.round());
            // Tabs keep the board's padding from both borders (PLAN R58).
            assert_eq!(s.tab_bar.inner_margin.left, s.tab_bar.inner_margin.right);
            assert_eq!(f32::from(s.tab_bar.inner_margin.right), p.frame.width.round() + bar_pad(&m));
            assert_eq!(s.separator.width, 16.0);
            assert_eq!(s.separator.color_idle, Color32::TRANSPARENT);
            assert_eq!((s.tab.active.text_color, s.tab.inactive.text_color), (p.ink, p.muted));
            assert_eq!(
                (s.tab_bar.bg_fill, s.tab.tab_body.bg_fill, s.tab_bar.hline_color),
                (p.panel, p.panel, p.rule.color)
            );
            assert_eq!(s.tab.tab_body.hidden_tab_bar_drag_height, Some(0.0));
            assert_eq!(s.buttons.show_tab_bar_size, 0.0);
        }
        let m = wb::metrics::metrics_ctx(&egui::Context::default());
        let mut s = dock_style(&egui::Style::default(), ThemeId::Light.palette(), &m, LayoutMode::Compact);
        assert_eq!(s.separator.width, 12.0);
        let right = s.tab_bar.inner_margin.right;
        reserve_more(&mut s, &m);
        assert_eq!(f32::from(s.tab_bar.inner_margin.right - right), (MORE_RESERVE * m.s).round(), "room for More ▾");
    }

    #[test]
    fn dock_ids_differ_per_stage_and_layout() {
        let ids = [
            dock_id(DockKind::of(Stage::Write)),
            dock_id(DockKind::of(Stage::Assemble)),
            dock_id(DockKind::of(Stage::Run)),
            dock_id(DockKind::RUN_COMPACT),
        ];
        for (i, a) in ids.iter().enumerate() {
            for b in &ids[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(dock_id(DockKind::RUN_COMPACT), Id::new(("wb-dock", Stage::Run, true)));
    }
}

/// See what the workbench draws (PLAN §0 rule 14): the three stages at
/// 1440 × 900 next to boards `1-wb/Wb*.png`, each dock cropped next to the
/// `1-wb/Dock*.png` boards, and the Run stage in Dark and Phosphor.
#[cfg(test)]
mod shots {
    use crate::app::MipsApp;
    use crate::panels::Tab;
    use crate::settings::ThemeChoice;
    use crate::shots::{Shot, out_dir};
    use crate::workbench::Stage;
    use eframe::egui::{Key, Modifiers, Rect};

    /// The factorial example in a 1440 × 900 window, in `theme`.
    fn factorial(theme: ThemeChoice) -> Shot {
        let mut shot = Shot::new(1440.0, 900.0);
        shot.app(|app| app.settings.set_theme_choice(theme)).example("factorial.asm");
        shot
    }

    /// Save the whole window as `{name}.png` and every leaf of the dock as
    /// `{name}_{first tab}.png`.
    fn save(shot: &mut Shot, name: &str) {
        let dir = out_dir("workbench_base");
        shot.save(dir.join(format!("{name}.png")));
        let mut leaves: Vec<(Tab, Rect)> = Vec::new();
        shot.app(|app: &mut MipsApp| {
            leaves = app.workbench.dock().iter_leaves().map(|(_, l)| (l.tabs[0], l.rect)).collect();
        });
        let image = shot.image();
        for (tab, rect) in leaves {
            let (x, y) = (rect.left().max(0.0) as u32, rect.top().max(0.0) as u32);
            let (w, h) = (rect.width() as u32, rect.height() as u32);
            if w == 0 || h == 0 || x + w > image.width() || y + h > image.height() {
                continue;
            }
            let crop = image::imageops::crop_imm(&image, x, y, w, h).to_image();
            let path = dir.join(format!("{name}_{tab:?}.png"));
            crop.save(&path).unwrap_or_else(|e| panic!("shots: could not write {}: {e}", path.display()));
        }
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_workbench_base_write() {
        let mut shot = factorial(ThemeChoice::Light);
        shot.app(|app| assert_eq!(app.workbench.stage, Stage::Write));
        save(&mut shot, "WbWrite");
        shot.app(|app| app.workbench.focus(Tab::Problems));
        save(&mut shot, "WbWrite_problems");
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_workbench_base_assemble() {
        let mut shot = factorial(ThemeChoice::Light);
        shot.key(Key::F3, Modifiers::NONE);
        shot.app(|app| assert_eq!(app.workbench.stage, Stage::Assemble));
        save(&mut shot, "WbAssemble");
    }

    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_workbench_base_run() {
        for (theme, name) in [
            (ThemeChoice::Light, "WbRun"),
            (ThemeChoice::Dark, "WbRun_dark"),
            (ThemeChoice::Phosphor, "WbRun_phosphor"),
        ] {
            let mut shot = factorial(theme);
            shot.key(Key::F3, Modifiers::NONE);
            for _ in 0..12 {
                shot.key(Key::F7, Modifiers::NONE);
            }
            shot.app(|app| app.workbench.switch(Stage::Run));
            save(&mut shot, name);
        }
    }

    /// The Wide trees at the 1024 × 768 board size (SysNarrow1024 is WORKBENCH's, wave 7).
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_workbench_base_narrow() {
        let mut shot = Shot::new(1024.0, 768.0);
        shot.app(|app| app.settings.set_theme_choice(ThemeChoice::Light)).example("factorial.asm");
        shot.key(Key::F3, Modifiers::NONE);
        shot.app(|app| app.workbench.switch(Stage::Run));
        save(&mut shot, "Narrow1024_run");
    }

    /// A tab popped out into a floating window.
    #[test]
    #[ignore = "renders with wgpu; run with `cargo test -p mips-gui -- --ignored shots_`"]
    fn shots_workbench_base_pop_out() {
        let mut shot = factorial(ThemeChoice::Light);
        shot.key(Key::F3, Modifiers::NONE);
        shot.app(|app| {
            let body = app.shell.workspace;
            app.workbench.pop_out(Tab::Pipeline, body);
        });
        shot.frames(3);
        save(&mut shot, "WbRun_popout");
    }
}
