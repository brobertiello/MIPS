//! Help ▸ Keyboard shortcuts and Help ▸ About (WN §12, board
//! `5-windows/WinShortcuts.png`), and the modal chrome they share with the
//! Welcome window.
//!
//! * Keyboard shortcuts: a modal 860 px wide on the scrim, a 46 px title bar,
//!   three columns (RUN · FILE & EDIT · HELP, with STAGES under HELP) of
//!   30 px rows with a key chip each ([`shortcuts::keys_text`]), and a footer
//!   "About MIPS/LAB" · description · Licenses (which opens About over it).
//!   Esc, ✕ and a backdrop click close it.
//! * About: a modal 480 px wide: the logo and version, today's paragraphs,
//!   "Written in Rust with egui.", the LICENSES section (the IBM Plex line
//!   only when the fonts are bundled) and a primary Close.
//!
//! These modals (and Welcome) are drawn at [`MODAL_ORDER`], above the toast
//! layer (WN §4.2, R43), and open below the header (R25).

use crate::fonts;
use crate::header::APP_BRAND;
use crate::shortcuts::{self, HelpRow};
use crate::theme::{Palette, palette, palette_ctx};
use crate::wb::button::{self, ButtonKind, ButtonSize, WbButton};
use crate::wb::metrics::{metrics, metrics_ctx};
use crate::wb::table::dashed_rule;
use crate::wb::text::{self, GlyphText, TypeRole, Weight};
use crate::wb::window::{self, Scrim};
use crate::wb::{Tone, focus};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Align, Align2, Color32, Context, CornerRadius, FontId, Id, Key, LayerId, Layout, Modifiers, Order, Pos2,
    Rect, Response, Sense, Stroke, StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};

/// The layer order of the modals of this module: above the toasts, which sit
/// at `Order::Foreground` (R43).
pub const MODAL_ORDER: Order = Order::Tooltip;

/// Title of the shortcuts window.
pub const SHORTCUTS_TITLE: &str = "Keyboard shortcuts";
/// Width of the shortcuts window (board px).
pub const SHORTCUTS_W: f32 = 860.0;
/// Its title bar height (px).
pub const SHORTCUTS_TITLE_H: f32 = 46.0;
/// Height of one shortcut row (px).
pub const SHORTCUT_ROW_H: f32 = 30.0;
/// The chip of a row done from a menu (no keys).
pub const MENU_CHIP: &str = "menu";
/// The footer's description of the app.
pub const SHORTCUTS_ABOUT: &str =
    "A MIPS32 simulator for teaching · integer, FPU, CP0, pipeline view · built with Rust + egui";
/// The footer's link to About.
pub const LICENSES_LINK: &str = "Licenses";

/// Width of the About window (board px).
pub const ABOUT_W: f32 = 480.0;
/// The About paragraphs (today's texts).
pub const ABOUT_PARAGRAPHS: [&str; 2] = [
    "A teaching tool for MIPS32 assembly language: an editor, assembler and simulator with step-by-step \
     execution, step back, breakpoints, register and memory views, a pipeline visualiser, memory-mapped devices \
     and a built-in reference.",
    "Syntax, memory layout and system calls follow MARS, so programs and course material written for MARS work \
     here too.",
];
/// The line under the paragraphs.
pub const ABOUT_WRITTEN_IN: &str = "Written in Rust with egui.";
/// The licence of the bundled IBM Plex fonts.
pub const PLEX_LICENSE: &str = "IBM Plex Sans and IBM Plex Mono — SIL Open Font License 1.1";

/// The title of the About window.
pub fn about_title() -> String {
    format!("About {APP_BRAND}")
}

/// The LICENSES lines of About: the Plex line only when the fonts are bundled.
pub fn about_licenses(plex_bundled: bool) -> Vec<&'static str> {
    let mut lines = Vec::with_capacity(3);
    if plex_bundled {
        lines.push(PLEX_LICENSE);
    }
    lines.push("egui, eframe, egui_extras, egui_dock — MIT or Apache-2.0");
    lines.push("rfd — MIT");
    lines
}

/// The id of the About modal.
pub fn about_id() -> Id {
    Id::new("mips-about")
}

/// The About modal's layer: the shell moves it to the top when the shortcuts
/// window's Licenses link opens it, so it shows over the shortcuts.
pub fn about_layer() -> LayerId {
    LayerId::new(MODAL_ORDER, about_id())
}

/// Help ▸ About, while `open`.
pub fn about_window(ctx: &Context, open: &mut bool) {
    if *open && about_modal(ctx, about_id()) {
        *open = false;
    }
}

/// The id of the shortcuts modal.
fn shortcuts_id() -> Id {
    Id::new("mips-shortcuts")
}

/// What the Keyboard shortcuts window reports.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutsEvent {
    /// Its Licenses link was clicked: the shell opens About over it (R82).
    Licenses,
}

/// Help ▸ Keyboard shortcuts, while `open`. A click on its Licenses link is
/// reported, and the shell opens the one About modal (`show_about`) over it;
/// closing About comes back to the shortcuts.
pub fn shortcuts_window(ctx: &Context, open: &mut bool) -> Option<ShortcutsEvent> {
    if !*open {
        return None;
    }
    let mut licenses = false;
    // Wider than the board's 860 px when the rows need it (Phosphor's monospaced labels).
    let need = ctx.data(|d| d.get_temp::<f32>(shortcuts_need_id())).unwrap_or(0.0);
    let width = SHORTCUTS_W.max(need / text_width(ctx, 1.0));
    let shown = modal_above_toasts(ctx, shortcuts_id(), width, Scrim::Normal, |ui| {
        let closed = title_bar(ui, SHORTCUTS_TITLE, SHORTCUTS_TITLE_H);
        shortcuts_body(ui);
        licenses = shortcuts_footer(ui);
        closed
    });
    if shown.inner || shown.esc || shown.backdrop {
        *open = false;
        return None;
    }
    licenses.then_some(ShortcutsEvent::Licenses)
}

/// The About modal; whether it closed this frame.
fn about_modal(ctx: &Context, id: Id) -> bool {
    let shown = modal_above_toasts(ctx, id, ABOUT_W, Scrim::Normal, |ui| {
        let closed = title_bar(ui, &about_title(), SHORTCUTS_TITLE_H);
        about_body(ui);
        let mut close = false;
        window::footer(ui, |ui| {
            close = WbButton::new("Close").kind(ButtonKind::Accent).size(ButtonSize::Footer).show(ui).clicked();
        });
        closed || close
    });
    shown.inner || shown.esc || shown.backdrop
}

/// A modal of this module this frame: what its body returned, and whether Esc
/// or a backdrop click asked it to close.
pub struct ModalShown<R> {
    pub inner: R,
    pub esc: bool,
    pub backdrop: bool,
}

/// A board width of text-holding window, in points: `px × body size / 12.5`
/// (PLAN §0 rule 7; the boards set text at 12.5–13 px).
pub fn text_width(ctx: &Context, px: f32) -> f32 {
    px * egui::TextStyle::Body.resolve(&ctx.global_style()).size / text::MOCK_BODY_PX
}

/// A modal `width` board px wide (scaled with the text, [`text_width`], and fitted to the window), as
/// tall as its content, on `scrim`, at [`MODAL_ORDER`] (above the toasts):
/// centred horizontally, a quarter of the free height from the top but never
/// over the header (R25). The body draws the title bar itself (Welcome has
/// none). Esc closes the top modal when no popup is open.
pub fn modal_above_toasts<R>(
    ctx: &Context,
    id: Id,
    width: f32,
    scrim: Scrim,
    body: impl FnOnce(&mut Ui) -> R,
) -> ModalShown<R> {
    let p = palette_ctx(ctx);
    let m = metrics_ctx(ctx);
    let width = window::clamp_window(ctx, vec2(text_width(ctx, width), 0.0)).x;
    let screen = ctx.content_rect();
    let height_id = id.with("height");
    let height = ctx.data(|d| d.get_temp::<f32>(height_id)).unwrap_or(screen.height() * 0.5);
    let top = modal_top(screen.height(), height, m.header_h, m.s);
    let area = egui::Modal::default_area(id).order(MODAL_ORDER).anchor(Align2::CENTER_TOP, vec2(0.0, top));
    let shown = egui::Modal::new(id)
        .area(area)
        .backdrop_color(window::scrim_color(scrim, &p))
        .frame(window::window_frame(&p))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let inner = width - 2.0 * p.frame.width;
            ui.set_min_width(inner);
            ui.set_max_width(inner);
            body(ui)
        });
    ctx.data_mut(|d| d.insert_temp(height_id, shown.response.rect.height()));
    let esc =
        shown.is_top_modal && !shown.any_popup_open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
    ModalShown { inner: shown.inner, esc, backdrop: shown.backdrop_response.clicked() }
}

/// The top of a modal `height` tall in a window `screen_h` tall: a quarter of
/// the free height, at least 16 px below the header, and kept on screen
/// where it fits.
pub fn modal_top(screen_h: f32, height: f32, header_h: f32, s: f32) -> f32 {
    let below_header = header_h + 16.0 * s;
    let lowest = screen_h - height - 16.0 * s;
    ((screen_h - height) * 0.25).max(below_header).min(lowest.max(below_header))
}

/// The title bar of a modal: the title (WindowTitle) 18 px in, a ✕ at the
/// right, a 1 px `rule` below. Returns whether the ✕ was clicked.
pub fn title_bar(ui: &mut Ui, title: &str, height_px: f32) -> bool {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let (bar, _) = ui.allocate_exact_size(vec2(width, height_px * s), Sense::hover());
    ui.painter().hline(bar.x_range(), bar.bottom() - p.rule.width / 2.0, p.rule);
    let inner = bar.shrink2(vec2(18.0 * s, 0.0));
    let mut right = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    let closed = window::close_button(&mut right).clicked();
    let room = (right.min_rect().left() - inner.left() - 12.0 * s).max(1.0);
    let laid = text::glyph_text(ui, TypeRole::WindowTitle, title, p.ink, TextWrapping::truncate_at_width(room));
    laid.paint(ui.painter(), pos2(inner.left(), bar.center().y - laid.size().y / 2.0), p.ink);
    closed
}

/// The font of `role` at `px` board px (same family, weight and theme rules).
pub fn px_font(ui: &Ui, role: TypeRole, px: f32) -> FontId {
    let font = text::font(ui, role);
    FontId::new(font.size * px / text::spec(role).mock_px, font.family)
}

/// The three columns of the shortcuts window (padding 14 × 18, gap 22).
/// Where the shortcuts body keeps the window width its rows need uncut.
fn shortcuts_need_id() -> Id {
    shortcuts_id().with("need")
}

/// The width a shortcut row needs to show its label and chip uncut.
fn row_need(ui: &Ui, row: &HelpRow) -> f32 {
    let s = metrics(ui).s;
    let keys = shortcuts::keys_text(ui.ctx(), row.keys);
    let keys = if keys.is_empty() { MENU_CHIP.to_string() } else { keys };
    let chip = chip_size(&key_chip_text(ui, &keys), s).x;
    let label = text::glyph_text(ui, TypeRole::Body13, row.label, Color32::PLACEHOLDER, TextWrapping::no_max_width());
    label.size().x + 8.0 * s + chip
}

fn shortcuts_body(ui: &mut Ui) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = vec2(18.0, 14.0) * s;
    let gap = 22.0 * s;
    let width = ui.available_width();
    // The window width every row needs (read by `shortcuts_window` next frame).
    let widest = shortcuts::HELP.iter().flat_map(|sec| sec.rows).map(|row| row_need(ui, row)).fold(0.0, f32::max);
    let need = 3.0 * widest.ceil() + 2.0 * gap + 2.0 * pad.x + 2.0 * p.frame.width;
    ui.ctx().data_mut(|d| d.insert_temp(shortcuts_need_id(), need));
    let col_w = ((width - 2.0 * pad.x - 2.0 * gap) / 3.0).max(60.0);
    let top = ui.cursor().top() + pad.y;
    let left = ui.min_rect().left() + pad.x;
    let columns: [&[usize]; 3] = [&[0], &[1], &[2, 3]];
    let mut bottom = top;
    for (c, sections) in columns.iter().enumerate() {
        let x = left + c as f32 * (col_w + gap);
        let rect = Rect::from_min_size(pos2(x, top), vec2(col_w, f32::INFINITY));
        let mut col = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
        col.spacing_mut().item_spacing = Vec2::ZERO;
        for (i, &index) in sections.iter().enumerate() {
            if i > 0 {
                col.add_space(18.0 * s);
            }
            let section = &shortcuts::HELP[index];
            window::section_title(&mut col, section.title, Tone::Label);
            for row in section.rows {
                shortcut_row(&mut col, row, col_w);
            }
        }
        bottom = bottom.max(col.min_rect().bottom());
    }
    ui.allocate_exact_size(vec2(width, bottom - ui.cursor().top() + pad.y), Sense::hover());
}

/// One row: the action (13 px) left, the key chip right, a dashed
/// `cell_border` rule below; the long explanation on hover.
fn shortcut_row(ui: &mut Ui, row: &HelpRow, width: f32) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let (rect, response) = ui.allocate_exact_size(vec2(width, SHORTCUT_ROW_H * s), Sense::hover());
    if ui.is_rect_visible(rect) {
        dashed_rule(ui.painter(), rect.bottom() - 0.5, rect.x_range(), p.cell_border);
        let keys = shortcuts::keys_text(ui.ctx(), row.keys);
        let keys = if keys.is_empty() { MENU_CHIP.to_string() } else { keys };
        let chip = key_chip_text(ui, &keys);
        let chip_w = chip_size(&chip, s).x;
        let room = (width - chip_w - 8.0 * s).max(10.0);
        let laid = text::glyph_text(ui, TypeRole::Body13, row.label, p.ink, TextWrapping::truncate_at_width(room));
        laid.paint(ui.painter(), pos2(rect.left(), rect.center().y - laid.size().y / 2.0), p.ink);
        let chip_rect = Rect::from_min_size(
            pos2(rect.right() - chip_w, rect.center().y - chip_size(&chip, s).y / 2.0),
            chip_size(&chip, s),
        );
        paint_key_chip(ui, chip_rect, &chip, &p);
    }
    response.on_hover_text(row.hover)
}

/// The text of a key chip (mono 12).
fn key_chip_text(ui: &Ui, keys: &str) -> GlyphText {
    text::glyph_text(ui, TypeRole::Key, keys, Color32::PLACEHOLDER, TextWrapping::no_max_width())
}

/// A key chip's size: padding 1 × 6 and a 1 px border around the text.
fn chip_size(laid: &GlyphText, s: f32) -> Vec2 {
    laid.size() + 2.0 * vec2(6.0, 1.0) * s + vec2(2.0, 2.0)
}

/// A key chip as the kit draws it (`canvas` fill, 1 px `border`, `ink` text).
fn paint_key_chip(ui: &Ui, rect: Rect, laid: &GlyphText, p: &Palette) {
    let radius = CornerRadius::same(p.btn_radius.min(4));
    ui.painter().rect(rect, radius, p.canvas, Stroke::new(1.0, p.border), StrokeKind::Inside);
    laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, p.ink);
}

/// The shortcuts footer: dashed rule, "About MIPS/LAB" (mono 600 ink), the
/// description (muted, cut to fit) and the Licenses link at the right.
/// Returns whether Licenses was clicked.
fn shortcuts_footer(ui: &mut Ui) -> bool {
    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = vec2(18.0, 12.0) * s;
    let width = ui.available_width();
    let lead = text::layout_glyphs(
        ui.ctx(),
        &[(
            &about_title(),
            text::format_with(text::font_weighted(ui, TypeRole::Mono, Weight::SemiBold), TypeRole::Mono, p.ink),
        )],
        TextWrapping::no_max_width(),
    );
    let row_h = lead.size().y.max(text::row_height(ui, TypeRole::Body));
    let (rect, _) = ui.allocate_exact_size(vec2(width, row_h + 2.0 * pad.y), Sense::hover());
    dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.dashed);
    let row = rect.shrink2(pad);
    let mut right = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
    let clicked = button::link(&mut right, LICENSES_LINK).on_hover_text(about_title()).clicked();
    let link_left = right.min_rect().left();
    lead.paint(ui.painter(), pos2(row.left(), row.center().y - lead.size().y / 2.0), p.ink);
    let x = row.left() + lead.size().x + 14.0 * s;
    let room = (link_left - 14.0 * s - x).max(1.0);
    let desc = text::glyph_text(ui, TypeRole::Body, SHORTCUTS_ABOUT, p.muted, TextWrapping::truncate_at_width(room));
    desc.paint(ui.painter(), pos2(x, row.center().y - desc.size().y / 2.0), p.muted);
    clicked
}

/// The logo (Plex Mono 600 at 20 px) and a muted caption beside it, on one
/// baseline (Welcome and About headers).
pub struct LogoLine {
    logo: GlyphText,
    caption: GlyphText,
    gap: f32,
}

/// The baseline of a laid-out text's first row, from its top.
fn baseline(laid: &GlyphText) -> f32 {
    let rows = &laid.galley.rows;
    rows.first().and_then(|r| r.glyphs.first().map(|g| r.pos.y + g.pos.y)).unwrap_or(laid.size().y)
}

impl LogoLine {
    /// The logo and `caption` (`caption_px` board px, muted) `gap_px` apart,
    /// the caption cut with "…" to fit `width`.
    pub fn new(ui: &Ui, caption: &str, caption_px: f32, gap_px: f32, width: f32) -> Self {
        let p = palette(ui);
        let s = metrics(ui).s;
        let logo_format = text::format_with(px_font(ui, TypeRole::Logo, 20.0), TypeRole::Logo, p.ink);
        let logo = text::layout_glyphs(ui.ctx(), &[(APP_BRAND, logo_format)], TextWrapping::no_max_width());
        let gap = gap_px * s;
        let room = (width - logo.size().x - gap).max(10.0);
        let mut format = text::format_with(px_font(ui, TypeRole::Body13, caption_px), TypeRole::Body13, p.muted);
        format.line_height = None;
        let caption = text::layout_glyphs(ui.ctx(), &[(caption, format)], TextWrapping::truncate_at_width(room));
        Self { logo, caption, gap }
    }

    /// The caption as laid out (for tests).
    pub fn caption_text(&self) -> &str {
        self.caption.galley.text()
    }

    /// Width and height of the line.
    pub fn size(&self) -> Vec2 {
        let (a, b) = (baseline(&self.logo), baseline(&self.caption));
        let above = a.max(b);
        let below = (self.logo.size().y - a).max(self.caption.size().y - b);
        vec2(self.logo.size().x + self.gap + self.caption.size().x, above + below)
    }

    /// Paint the line with its top-left corner at `pos`.
    pub fn paint(&self, ui: &Ui, pos: Pos2) {
        let p = palette(ui);
        let (a, b) = (baseline(&self.logo), baseline(&self.caption));
        let line = pos.y + a.max(b);
        self.logo.paint(ui.painter(), pos2(pos.x, line - a), p.ink);
        self.caption.paint(ui.painter(), pos2(pos.x + self.logo.size().x + self.gap, line - b), p.muted);
    }
}

/// About's body (padding 16 × 18): logo + version, the paragraphs,
/// "Written in Rust with egui." and the LICENSES section.
fn about_body(ui: &mut Ui) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = vec2(18.0, 16.0) * s;
    let width = ui.available_width();
    let inner_w = (width - 2.0 * pad.x).max(40.0);
    let version = format!("Version {}", env!("CARGO_PKG_VERSION"));
    let wrap = || TextWrapping::wrap_at_width(inner_w);
    let header = LogoLine::new(ui, &version, 13.0, 10.0, inner_w);
    let mut blocks: Vec<(GlyphText, f32)> = Vec::new();
    for para in ABOUT_PARAGRAPHS {
        blocks.push((text::glyph_text(ui, TypeRole::Body13, para, p.body, wrap()), 8.0));
    }
    blocks.push((text::glyph_text(ui, TypeRole::Body13, ABOUT_WRITTEN_IN, p.muted, wrap()), 16.0));
    let top = ui.cursor().top();
    let left = ui.min_rect().left() + pad.x;
    let mut y = top + pad.y;
    header.paint(ui, pos2(left, y));
    y += header.size().y + 10.0 * s;
    for (laid, after) in &blocks {
        laid.paint(ui.painter(), pos2(left, y), p.ink);
        y += laid.size().y + after * s;
    }
    ui.allocate_exact_size(vec2(width, y - top), Sense::hover());
    let rect = Rect::from_min_size(pos2(left, ui.cursor().top()), vec2(inner_w, f32::INFINITY));
    let mut section = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
    section.spacing_mut().item_spacing = vec2(0.0, 4.0 * s);
    window::section_title(&mut section, "Licenses", Tone::Label);
    section.add_space(2.0 * s);
    for line in about_licenses(fonts::PLEX_BUNDLED) {
        let laid = text::glyph_text(&section, TypeRole::Body, line, p.body, TextWrapping::wrap_at_width(inner_w));
        let (r, _) = section.allocate_exact_size(laid.size(), Sense::hover());
        laid.paint(section.painter(), r.min, p.body);
    }
    let bottom = section.min_rect().bottom();
    ui.allocate_exact_size(vec2(width, bottom - ui.cursor().top() + pad.y), Sense::hover());
}

/// A focusable 16 px checkbox with a muted label (Welcome's "Show at startup").
pub fn muted_checkbox(ui: &mut Ui, value: &mut bool, label: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let side = 16.0 * s;
    let gap = 6.0 * s;
    let laid = text::glyph_text(ui, TypeRole::Body13, label, p.muted, TextWrapping::no_max_width());
    let (rect, mut response) =
        ui.allocate_exact_size(vec2(side + gap + laid.size().x, laid.size().y.max(side)), Sense::click());
    if response.clicked() {
        *value = !*value;
        response.mark_changed();
    }
    let checked = *value;
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, checked, label));
    if ui.is_rect_visible(rect) {
        let boxed = Rect::from_min_size(pos2(rect.left(), rect.center().y - side / 2.0), vec2(side, side));
        button::paint_checkbox(ui, boxed, checked, true, &p);
        laid.paint(ui.painter(), pos2(boxed.right() + gap, rect.center().y - laid.size().y / 2.0), p.muted);
        focus::ring_part(ui, &response, boxed);
    }
    response
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod shots;
