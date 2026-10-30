//! The dock's tab viewer and chrome: the egui_dock style built from the
//! tokens, the DockArea flags, leaf frames, the 3 px active-tab bar, badge
//! marks, the keyboard focus ring and the tab-bar accessory slot (SS §3.5,
//! §4.3; PLAN §3 C8, errata §1.1).
//!
//! The per-tab Chrome protocol:
//!
//! 1. `on_tab_button`, called for every tab of a leaf before that leaf's
//!    body, records the bar's vertical extent and the right edge of the
//!    leaf's last tab.
//! 2. `ui`, for the leaf's active tab, computes the free width of the bar
//!    `[last_tab_right + 8, bar_right − 8]`, sets `chrome.accessory_hidden`
//!    (free < 60) and `chrome.bottom_inset`, draws `Panels::tab_bar_accessory`
//!    into that slot, calls `Panels::tab_ui`, and resets both fields.

use super::LayoutMode;
use super::layout::{DockKind, bit};
use crate::menus::tab_description;
use crate::panels::{BadgeMark, Chrome, PanelCtx, Panels, Tab, TabBadge};
use crate::theme::{Palette, ThemeId};
use crate::wb;
use crate::wb::icons::{self, Icon};
use crate::wb::metrics::{Metrics, TAB_BAR_W};
use crate::wb::text::{self, TypeRole};
use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Id, Layout, Margin, Painter, Rangef, Rect, RichText, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, WidgetText, pos2,
};
use egui_dock::tab_viewer::OnCloseResponse;
use egui_dock::{DockArea, DockState, Style, TabBodyStyle, TabInteractionStyle, TabStyle, TabViewer};

/// Below this free width (points) the tab bar has no room for an accessory.
pub const ACCESSORY_MIN_WIDTH: f32 = 60.0;
/// The padding egui_dock puts on each side of a tab title.
const TAB_TEXT_PAD: f32 = 8.0;
/// The boards' tab padding (0 10 px).
const TAB_PAD: f32 = 10.0;
/// The boards' tab-bar padding before the first tab (0 8 px).
const BAR_PAD: f32 = 8.0;
/// egui_dock's close button on a closeable tab (`Style::TAB_CLOSE_BUTTON_SIZE`, crate-private there).
const TAB_CLOSE_W: f32 = 24.0;
/// A painted badge mark (px at the default text size).
const MARK_SIZE: f32 = 7.0;
/// The 1 px rule under a tab bar: egui_dock paints it inside the bar, and the
/// boards put it below their 36 px strip.
const RULE_W: f32 = 1.0;

/// The DockArea id of a dock: `("wb-dock", stage, compact)`.
pub fn dock_id(kind: DockKind) -> Id {
    Id::new(("wb-dock", kind.stage, kind.compact))
}

/// The egui_dock style from the tokens (SS §4.3, boards `Dock*`): 36 px tab
/// bars on the panel colour with a rule below, tabs sized to their text
/// (`fill_tab_bar = false`, no minimum width) and padded 0 10, a transparent
/// gap between docks, and bodies inset by the frame width (the shell paints
/// the frame over the leaf). The bar's height adds the frame above the strip
/// and the rule below it, so the body starts where the boards' does.
pub fn dock_style(egui_style: &egui::Style, p: &Palette, m: &Metrics, mode: LayoutMode) -> Style {
    let mut s = Style::from_egui(egui_style);
    let fw = p.frame.width.round().clamp(0.0, 8.0);
    let fwi = fw as i8;
    let pad = |px: f32| (px * m.s).round().clamp(0.0, 100.0) as i8;
    let r = p.radius;
    s.dock_area_padding = None;
    s.main_surface_border_stroke = Stroke::NONE;
    s.main_surface_border_rounding = CornerRadius::ZERO;

    s.separator.width = mode.gap();
    s.separator.extra = 160.0;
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
    s.tab_bar.inner_margin =
        Margin { left: fwi + pad(BAR_PAD + TAB_PAD - TAB_TEXT_PAD), right: fwi, top: fwi, bottom: 0 };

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
pub fn paint_leaf_frames(painter: &Painter, dock: &DockState<Tab>, p: &Palette, bar_h: f32) {
    let px = painter.ctx().pixels_per_point().recip();
    for (path, leaf) in dock.iter_leaves() {
        if !path.surface.is_main() || !leaf.rect.is_positive() {
            continue;
        }
        if !leaf.tab_bar_hidden {
            painter.hline(leaf.rect.x_range(), leaf.rect.top() + bar_h - px, Stroke::new(px, p.rule.color));
        }
        painter.rect_stroke(leaf.rect, p.radius, p.frame, StrokeKind::Inside);
    }
}

/// A tab's title: `"{title} · {text}"` when the badge has a text, plus two
/// spaces that reserve the gap for a painted mark (SS §3.5).
pub fn title_text(tab: Tab, badge: &TabBadge) -> String {
    let mut s = tab.title().to_owned();
    if let Some(text) = &badge.text {
        s.push_str(" · ");
        s.push_str(text);
    }
    if badge.mark.is_some() {
        s.push_str("  ");
    }
    s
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

/// The current leaf's tab bar: its vertical extent and the left edge of its
/// first tab and right edge of its last.
#[derive(Clone, Copy, Debug)]
struct Bar {
    y: Rangef,
    left: f32,
    right: f32,
}

/// Draws each dock tab with its panel and runs the per-tab Chrome protocol.
pub struct Viewer<'a, 'b> {
    pub panels: &'a mut Panels,
    pub cx: &'a mut PanelCtx<'b>,
    bar: Option<Bar>,
    /// Tabs in front of their leaf, and tabs in floating windows (one bit per tab).
    active: u32,
    floating: u32,
    /// Each tab's badge mark, noted by `title` for `on_tab_button`.
    marks: [Option<BadgeMark>; Tab::ALL.len()],
    font: Option<FontId>,
    palette: Palette,
    scale: f32,
    bar_h: f32,
    closed: Vec<Tab>,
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
            marks: [None; Tab::ALL.len()],
            font: None,
            palette: *ThemeId::Light.palette(),
            scale: 1.0,
            bar_h: 36.0,
            closed: Vec::new(),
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
        self.font = Some(text::font(ui, TypeRole::DockTab));
        self.scale = m.s;
        self.bar_h = m.tab_bar_h;
        self
    }

    /// The tabs closed with their × this frame.
    pub fn take_closed(&mut self) -> Vec<Tab> {
        std::mem::take(&mut self.closed)
    }

    fn is_front(&self, tab: Tab) -> bool {
        self.active & bit(tab) != 0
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
        let mut title = RichText::new(title_text(*tab, &badge));
        if let Some(font) = &self.font {
            title = title.font(font.clone());
        }
        // An inactive tab with a mark takes the mark's colour.
        if let Some(mark) = badge.mark
            && !self.is_front(*tab)
        {
            title = title.color(mark_icon(mark, &self.palette).1);
        }
        title.into()
    }

    fn ui(&mut self, ui: &mut Ui, tab: &mut Tab) {
        let body = ui.max_rect();
        // The bar noted by on_tab_button belongs to this leaf only when it sits right above the body.
        let slot =
            self.bar.take().filter(|b| (b.y.max - body.top()).abs() <= 2.0 && body.x_range().contains(b.left)).map(
                |b| Rect::from_x_y_ranges(Rangef::new(b.right + 8.0, (body.right() - 8.0).max(b.right + 8.0)), b.y),
            );
        let hidden = slot.is_none_or(|s| s.width() < ACCESSORY_MIN_WIDTH);
        self.cx.chrome.accessory_hidden = hidden;
        self.cx.chrome.bottom_inset = 0.0;
        if let Some(slot) = slot.filter(|_| !hidden) {
            let mut bar_ui = ui.new_child(
                UiBuilder::new()
                    .max_rect(slot)
                    .layout(Layout::right_to_left(Align::Center))
                    .id_salt(("mips-tab-bar", *tab)),
            );
            bar_ui.set_clip_rect(slot);
            self.panels.tab_bar_accessory(*tab, &mut bar_ui, self.cx);
        }
        #[cfg(test)]
        self.chrome_seen.push((*tab, self.cx.chrome.clone()));
        self.panels.tab_ui(*tab, ui, self.cx);
        let state_edited = self.cx.chrome.state_edited;
        *self.cx.chrome = Chrome { state_edited, ..Chrome::default() };
    }

    fn on_tab_button(&mut self, tab: &mut Tab, response: &egui::Response) {
        let rect = response.rect;
        // The tabs of one bar share its height and run left to right; anything
        // else starts the bar of another leaf.
        self.bar = Some(match self.bar {
            Some(b) if b.y == rect.y_range() && rect.left() >= b.left => Bar { right: b.right.max(rect.right()), ..b },
            _ => Bar { y: rect.y_range(), left: rect.left(), right: rect.right() },
        });
        // The boards pad tabs 0 10 where egui_dock pads the title 0 8: the
        // underline spans the board's padding (the 2 px on each side are the
        // tab spacing).
        let ext = (TAB_PAD - TAB_TEXT_PAD) * self.scale;
        let clip = response.interact_rect.expand2(Vec2::new(ext, 0.0));
        let painter = response.ctx.layer_painter(response.layer_id).with_clip_rect(clip);
        let p = &self.palette;
        let px = response.ctx.pixels_per_point().recip();
        if self.is_front(*tab) {
            let bar = Rect::from_min_max(
                pos2(rect.left() - ext, rect.bottom() - px - TAB_BAR_W),
                pos2(rect.right() + ext, rect.bottom() - px),
            );
            painter.rect_filled(bar, 0.0, p.tab_bar);
        }
        if let Some(mark) = self.marks[*tab as usize]
            && let Some(font) = &self.font
        {
            // The mark sits in the gap of the two trailing spaces at the end of the title.
            let close = if self.is_closeable(tab) { TAB_CLOSE_W.min(self.bar_h) } else { 0.0 };
            let gap = response.ctx.fonts_mut(|f| f.glyph_width(font, ' ')) * 2.0;
            let center = pos2(rect.right() - close - TAB_TEXT_PAD - gap / 2.0, rect.center().y);
            let (icon, color) = mark_icon(mark, p);
            icons::paint(&painter, Rect::from_center_size(center, Vec2::splat(MARK_SIZE * self.scale)), icon, color);
        }
        if response.has_focus() && wb::focus::keyboard_nav(&response.ctx) {
            wb::focus::ring_rect(&painter, rect.shrink(3.0), p);
        }
        response.clone().on_hover_text(tab_description(*tab));
    }

    /// Optional tabs, and tabs in a floating window, have a × (D5).
    fn is_closeable(&self, tab: &Tab) -> bool {
        tab.is_optional() || self.floating & bit(*tab) != 0
    }

    fn on_close(&mut self, tab: &mut Tab) -> OnCloseResponse {
        self.closed.push(*tab);
        OnCloseResponse::Close
    }

    /// The main views never float.
    fn allowed_in_windows(&self, tab: &mut Tab) -> bool {
        !tab.is_primary()
    }

    /// A primary leaf has no tab bar: its body is inset by the frame on every
    /// side and rounded at every corner.
    fn tab_style_override(&self, tab: &Tab, global: &TabStyle) -> Option<TabStyle> {
        tab.is_primary().then(|| {
            let mut style = global.clone();
            style.tab_body.inner_margin.top = style.tab_body.inner_margin.left;
            style.tab_body.corner_radius = CornerRadius::same(self.palette.radius);
            style
        })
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
        assert_eq!(title_text(Tab::Cp0, &TabBadge { text: None, mark: Some(BadgeMark::Error) }), "CP0  ");
        assert_eq!(title_text(Tab::Stack, &TabBadge::default()), "Stack");
        let p = ThemeId::Light.palette();
        assert_eq!(mark_icon(BadgeMark::Info, p), (Icon::Dot, p.accent));
        assert_eq!(mark_icon(BadgeMark::WarnTriangle, p), (Icon::Triangle, p.warn));
    }

    /// The literal non-ASCII characters of the workbench's own strings render.
    #[test]
    fn workbench_glyphs_render() {
        let ctx = egui::Context::default();
        crate::panels::testing::install(&ctx);
        ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
        for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
            assert!(text::missing_glyphs(&ctx, &family, "·").is_empty());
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
        let s = dock_style(&egui::Style::default(), ThemeId::Light.palette(), &m, LayoutMode::Compact);
        assert_eq!(s.separator.width, 12.0);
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
