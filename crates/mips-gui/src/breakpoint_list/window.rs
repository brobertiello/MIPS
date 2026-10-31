//! The Breakpoints window (WN §9, board `5-windows/WinBreakpoints`): a 760 px
//! tool window under the header with one 34 px row per breakpoint — the ON
//! dot (click: turn it off or on), address, label+offset, the file : line
//! link, the statement, the hit count and a painted ✕ — plus Disable all /
//! Enable all and Clear all in the title bar. A disabled row is drawn at 60 %
//! opacity except its dot; the row the PC is stopped at is on `hi_bg`.

use super::{BreakpointEvent, BreakpointRow};
use crate::run_state::{LastStop, RunView};
use crate::theme::{Palette, palette};
use crate::wb::button::{ButtonKind, ButtonSize, WbButton};
use crate::wb::table::{self, RowState};
use crate::wb::text::{self, GlyphText};
use crate::wb::window::{self, ToolAnchor, ToolSpec};
use crate::wb::{Icon, TypeRole, focus, icons, metrics};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Color32, CursorIcon, Id, Painter, Rect, Sense, Stroke, Ui, Vec2, Vec2b, WidgetInfo, WidgetType, pos2, vec2,
};

/// The window's id (kept from the old window, so its stored position stays).
pub const WINDOW_ID: &str = "mips-breakpoints";
/// Width of the window (board px).
pub const WIDTH_PX: f32 = 760.0;
/// Title bar height (board px, WN §1.4).
pub const TITLE_H_PX: f32 = 44.0;
/// Row height (board px).
pub const ROW_H_PX: f32 = 34.0;
/// Left and right padding of the header row, the rows and the footer (board px).
pub const PAD_X_PX: f32 = 14.0;
/// The window's first position: this far below the header (board px) ...
pub const TOP_GAP_PX: f32 = 8.0;
/// ... with its right edge this far from the app window's right edge (board px).
pub const RIGHT_GAP_PX: f32 = 80.0;
/// The list takes at most this share of the app window's height (then scrolls).
pub const MAX_LIST_SHARE: f32 = 0.6;

/// Column titles (WN §9).
pub const COLUMNS: [&str; 6] = ["ON", "ADDRESS", "WHERE", "FILE : LINE", "STATEMENT", "HITS"];
/// Footer hint.
pub const FOOTER_HINT: &str = "click a row to jump \u{b7} F9 toggles at the cursor";
/// The empty state.
pub const EMPTY: &str = "No breakpoints yet. Click the gutter next to a line number, or press F9 on a line.";
/// Tooltips (verbatim, WN §9).
pub const TIP_TURN_OFF: &str = "Turn this breakpoint off without removing it.";
pub const TIP_TURN_ON: &str = "Turn this breakpoint back on.";
pub const TIP_REMOVE: &str = "Remove this breakpoint.";
pub const TIP_HITS: &str = "Times execution stopped here since the program was loaded or reset.";
pub const TIP_DISABLE_ALL: &str = "Turn every breakpoint off without removing it.";
pub const TIP_ENABLE_ALL: &str = "Turn every breakpoint back on.";
pub const TIP_CLEAR_ALL: &str = "Remove every breakpoint (you can undo it from the notice).";
/// "No instruction" in the FILE : LINE column.
pub const NO_INSTRUCTION: &str = "(no instruction)";
/// Opacity of a disabled row (all but its ON dot).
pub const DISABLED_OPACITY: f32 = 0.6;

/// What the window shows.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    pub rows: &'a [BreakpointRow],
    /// Every breakpoint, enabled and disabled (the title's count).
    pub total: usize,
    /// Breakpoints remembered by line that come back once the program is
    /// assembled (shown while no program is loaded).
    pub pending: usize,
    /// The breakpoint the PC is stopped at (the hot row).
    pub hot: Option<u32>,
}

/// The window's title: "Breakpoints · {n}".
pub fn title(total: usize) -> String {
    format!("Breakpoints \u{b7} {total}")
}

/// The pending sentence ("2 breakpoints from last time will be set again …").
pub fn pending_text(n: usize) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} breakpoint{s} from last time will be set again when you assemble the program (F3).")
}

/// The label of the Disable all button: "Enable all" when every breakpoint is off.
pub fn toggle_all_label(rows: &[BreakpointRow]) -> (&'static str, bool) {
    if !rows.is_empty() && rows.iter().all(|r| !r.enabled) { ("Enable all", true) } else { ("Disable all", false) }
}

/// The breakpoint the PC is stopped at: the last stop was this breakpoint,
/// nothing runs, and the PC is still there (not rewound or stepped away).
pub fn hot_addr(run_view: &RunView, running: bool, pc: u32) -> Option<u32> {
    match run_view.situation.last {
        LastStop::Breakpoint { addr, .. } if !running && addr == pc => Some(addr),
        _ => None,
    }
}

/// Where the window first opens (R25): below the header, 8 px into the
/// workspace, its right edge 80 px from the app window's right edge (under
/// the header's Breakpoints button).
pub fn anchor(ctx: &egui::Context, workspace: Rect) -> ToolAnchor {
    let m = crate::wb::metrics::metrics_ctx(ctx);
    let area = if workspace.is_positive() {
        workspace
    } else {
        let screen = ctx.content_rect();
        Rect::from_min_max(pos2(screen.left(), screen.top() + m.header_h), screen.max)
    };
    let width = window::clamp_window(ctx, vec2(WIDTH_PX * m.s, 0.0)).x;
    let x = area.right() - RIGHT_GAP_PX * m.s - width;
    ToolAnchor::At(pos2(x.max(area.left()), area.top() + TOP_GAP_PX * m.s))
}

/// The x ranges of the columns inside a row (after the padding).
#[derive(Clone, Copy, Debug)]
struct Columns {
    on: (f32, f32),
    addr: (f32, f32),
    place: (f32, f32),
    file: (f32, f32),
    stmt: (f32, f32),
    hits: (f32, f32),
    remove: (f32, f32),
}

impl Columns {
    /// Board widths 34 · 86 · 104 · 160 · rest · 48 · 30 (text columns through `text_w`),
    /// each at least as wide as its column title (the titles grow with the UI text size,
    /// the mono values with the code font size).
    fn of(ui: &Ui, left: f32, right: f32) -> Self {
        let s = metrics(ui).s;
        let format = header_format(ui);
        let title_w = |i: usize| {
            let g = text::layout_glyphs(ui.ctx(), &[(COLUMNS[i], format.clone())], TextWrapping::no_max_width());
            g.size().x + 8.0 * s
        };
        let on = 34.0 * s;
        let addr = crate::wb::metrics::text_w(ui, 86.0, true).max(title_w(1));
        let place = crate::wb::metrics::text_w(ui, 104.0, true).max(title_w(2));
        let file = crate::wb::metrics::text_w(ui, 160.0, false).max(title_w(3));
        let hits = crate::wb::metrics::text_w(ui, 48.0, true).max(title_w(5));
        let remove = 30.0 * s;
        let fixed = on + addr + place + file + hits + remove;
        let stmt = (right - left - fixed).max(40.0 * s);
        let mut x = left;
        let mut next = |w: f32| {
            let r = (x, x + w);
            x += w;
            r
        };
        Self {
            on: next(on),
            addr: next(addr),
            place: next(place),
            file: next(file),
            stmt: next(stmt),
            hits: next(hits),
            remove: next(remove),
        }
    }
}

/// Lay out one line of text in a role, cut with "…" at `width`.
fn laid(ui: &Ui, role: TypeRole, text: &str, width: f32) -> GlyphText {
    text::glyph_text(ui, role, text, Color32::PLACEHOLDER, TextWrapping::truncate_at_width(width.max(1.0)))
}

/// The baseline of the first row of `g`, from the galley's top.
fn baseline(g: &GlyphText) -> Option<f32> {
    let row = g.galley.rows.first()?;
    let glyph = row.row.glyphs.first()?;
    Some(row.pos.y + glyph.pos.y)
}

/// Paint `g` with its left edge at `x`, centred on `y`.
fn paint_left(painter: &Painter, g: &GlyphText, x: f32, y: f32, color: Color32) -> Rect {
    let pos = pos2(x, y - g.size().y / 2.0);
    g.paint(painter, pos, color);
    Rect::from_min_size(pos, g.size())
}

/// Draw the window while `open`; returns what the user did.
pub fn show(ctx: &egui::Context, open: &mut bool, view: &View, anchor: ToolAnchor) -> Vec<BreakpointEvent> {
    let mut events = Vec::new();
    let title = title(view.total);
    let spec = ToolSpec {
        id: Id::new(WINDOW_ID),
        title: &title,
        subtitle: None,
        width: WIDTH_PX,
        anchor,
        resizable: false,
        title_h: TITLE_H_PX,
    };
    let mut header_events = Vec::new();
    let extras = |ui: &mut Ui| {
        if view.rows.is_empty() {
            return;
        }
        // Right to left: Clear all, then Disable all / Enable all.
        let clear = WbButton::new("Clear all")
            .kind(ButtonKind::DangerOutline)
            .size(ButtonSize::Mini)
            .tooltip(TIP_CLEAR_ALL)
            .show(ui);
        if clear.clicked() {
            header_events.push(BreakpointEvent::ClearAll);
        }
        let (label, enable) = toggle_all_label(view.rows);
        let tip = if enable { TIP_ENABLE_ALL } else { TIP_DISABLE_ALL };
        let all = WbButton::new(label).kind(ButtonKind::Secondary).size(ButtonSize::Mini).tooltip(tip).show(ui);
        if all.clicked() {
            header_events.push(BreakpointEvent::SetAllEnabled(enable));
        }
    };
    // Resizable vertically only (WN §9, R73): a taller window gives the list more rows.
    window::tool_window_resizing(ctx, open, spec, Vec2b::new(false, true), extras, |ui| body(ui, view, &mut events));
    header_events.extend(events);
    header_events
}

/// Everything under the title bar.
fn body(ui: &mut Ui, view: &View, events: &mut Vec<BreakpointEvent>) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    if view.rows.is_empty() {
        empty_state(ui, view.pending);
        return;
    }
    let width = ui.available_width();
    let left = ui.max_rect().left();
    let pad = PAD_X_PX * metrics(ui).s;
    let cols = Columns::of(ui, left + pad, left + width - pad);
    header_row(ui, &cols, width);
    // The list is as tall as its rows, or as the room a taller (resized)
    // window leaves above the footer, and at most MAX_LIST_SHARE of the app
    // window; then it scrolls.
    let max_h = ui.ctx().content_rect().height() * MAX_LIST_SHARE;
    let rows_h = view.rows.len() as f32 * ROW_H_PX * metrics(ui).s;
    let room = ui.available_height() - footer_height(ui);
    let list_h = rows_h.max(room).min(max_h);
    egui::ScrollArea::vertical()
        .id_salt("mips-breakpoint-rows")
        .min_scrolled_height(list_h)
        .max_height(list_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            for row in view.rows {
                row_ui(ui, row, &cols, view.hot == Some(row.addr), events);
            }
        });
    footer_hint(ui);
}

/// The column titles' format: the `MenuGroup` role (Sans 700 11, caps) at +0.06 em, `muted`.
fn header_format(ui: &Ui) -> egui::TextFormat {
    let mut format = text::format(ui, TypeRole::MenuGroup, palette(ui).muted);
    format.extra_letter_spacing = 0.06 * format.font_id.size;
    format
}

/// The column titles: Sans 700 11, caps, +0.06 em, `muted`, over a dashed `dashed` rule.
fn header_row(ui: &mut Ui, cols: &Columns, width: f32) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let format = header_format(ui);
    let one = |t: &str, w: f32| {
        text::layout_glyphs(ui.ctx(), &[(t, format.clone())], TextWrapping::truncate_at_width(w.max(1.0)))
    };
    let cells: Vec<GlyphText> = [cols.on, cols.addr, cols.place, cols.file, cols.stmt, cols.hits]
        .iter()
        .zip(COLUMNS)
        .map(|(&(a, b), t)| one(t, b - a - 6.0 * s))
        .collect();
    let text_h = cells.iter().map(|c| c.size().y).fold(0.0, f32::max);
    let (rect, _) = ui.allocate_exact_size(vec2(width, text_h + 12.0 * s), Sense::hover());
    let painter = ui.painter();
    let y = rect.center().y;
    for (cell, &(left, _)) in cells.iter().zip(&[cols.on, cols.addr, cols.place, cols.file, cols.stmt]) {
        paint_left(painter, cell, left, y, p.muted);
    }
    let hits = &cells[5];
    let hits_rect = paint_left(painter, hits, cols.hits.1 - hits.size().x, y, p.muted);
    table::dashed_rule(painter, rect.bottom() - 0.5, rect.x_range(), p.dashed);
    let id = ui.id().with("hits-header");
    ui.interact(hits_rect, id, Sense::hover()).on_hover_text(TIP_HITS);
}

/// The colours of a row's parts.
struct Inks {
    muted: Color32,
    label: Color32,
    accent: Color32,
    ink: Color32,
}

impl Inks {
    fn of(state: RowState, p: &Palette) -> Self {
        match table::row_ink(state, p) {
            Some(c) => Self { muted: c, label: c, accent: c, ink: c },
            None => Self { muted: p.muted, label: p.label, accent: p.accent, ink: p.ink },
        }
    }
}

/// One breakpoint: 34 px, the whole row → Show, the dot → on/off, the ✕ → Remove.
fn row_ui(ui: &mut Ui, row: &BreakpointRow, cols: &Columns, hot: bool, events: &mut Vec<BreakpointEvent>) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, ROW_H_PX * s), Sense::click());
    let addr_text = format!("{:08x}", row.addr);
    let name = format!("Breakpoint {addr_text} {}", row.file_line);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &name));
    let id = ui.id().with(("mips-bp-row", row.addr));
    let y = rect.center().y;
    let full = |a: f32, b: f32| Rect::from_x_y_ranges(a..=b, rect.y_range());

    // The parts that take clicks of their own (on top of the row).
    let dot_rect = Rect::from_center_size(pos2(cols.on.0 + 6.0 * s, y), Vec2::splat(20.0 * s));
    let dot = ui.interact(dot_rect, id.with("on"), Sense::click());
    dot.widget_info(|| {
        let what = if row.enabled { "Turn breakpoint off" } else { "Turn breakpoint on" };
        WidgetInfo::labeled(WidgetType::Checkbox, true, what)
    });
    let dot = dot.on_hover_text(if row.enabled { TIP_TURN_OFF } else { TIP_TURN_ON });
    let remove_rect = Rect::from_center_size(pos2(cols.remove.1 - 10.0 * s, y), Vec2::splat(20.0 * s));
    let remove = ui.interact(remove_rect, id.with("remove"), Sense::click());
    remove.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, "Remove breakpoint"));
    let remove = remove.on_hover_text(TIP_REMOVE).on_hover_cursor(CursorIcon::PointingHand);
    let hits_hover = ui.interact(full(cols.hits.0, cols.hits.1), id.with("hits"), Sense::hover());
    hits_hover.on_hover_text(TIP_HITS);

    let state = if hot { RowState::Hot } else { RowState::Normal };
    let painter = ui.painter();
    if hot {
        table::row_bg(painter, rect, state, &p);
    } else if response.contains_pointer() {
        painter.rect_filled(rect, 0.0, p.raised);
    }
    table::dashed_rule(painter, rect.bottom() - 0.5, rect.x_range(), p.cell_border);

    // The ON dot: 12 px, 2 px `bp` ring, filled while enabled (always at full opacity).
    let center = pos2(cols.on.0 + 6.0 * s, y);
    let stroke_w = 2.0 * s;
    if dot.hovered() || dot.has_focus() {
        painter.circle_filled(center, 9.0 * s, p.field);
    }
    // 12 px across including the anti-aliased edge; a filled dot is one shape (no seam).
    let outer = 5.5 * s;
    if row.enabled {
        painter.circle_filled(center, outer, p.bp);
    } else {
        painter.circle(center, outer - stroke_w / 2.0, p.panel, Stroke::new(stroke_w, p.bp));
    }
    focus::ring_part(ui, &dot, dot_rect);

    // The rest: at 60 % opacity on a disabled row.
    let mut painter = ui.painter().clone();
    if !row.enabled {
        painter.set_opacity(DISABLED_OPACITY);
    }
    let inks = Inks::of(state, &p);
    let gap = 8.0 * s;
    let cell = |c: (f32, f32)| (c.1 - c.0 - gap).max(1.0);
    let address = laid(ui, TypeRole::Mono, &addr_text, cell(cols.addr));
    paint_left(&painter, &address, cols.addr.0, y, inks.muted);
    let place = laid(ui, TypeRole::Mono, &row.label, cell(cols.place));
    paint_left(&painter, &place, cols.place.0, y, inks.label);
    let mut link_clicked = false;
    if row.file_line.is_empty() {
        let none = laid(ui, TypeRole::Body, NO_INSTRUCTION, cell(cols.file));
        paint_left(&painter, &none, cols.file.0, y, inks.muted);
    } else {
        let link = laid(ui, TypeRole::Body, &row.file_line, cell(cols.file));
        let r = paint_left(&painter, &link, cols.file.0, y, inks.accent);
        // "file : line" links are always underlined (WN §1.4), just under the baseline.
        let under = baseline(&link).map_or(r.bottom() - 2.0 * s, |b| r.top() + b + 2.0 * s);
        painter.hline(r.x_range(), under.round() + 0.5, Stroke::new(1.0, inks.accent));
        let link_resp = ui.interact(r, id.with("link"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        link_resp.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, &row.file_line));
        link_clicked = link_resp.clicked();
    }
    let statement = laid(ui, TypeRole::Mono, &row.source, cell(cols.stmt));
    paint_left(&painter, &statement, cols.stmt.0, y, inks.ink);
    let hits = row.hits.map_or_else(|| "\u{2014}".to_string(), |n| crate::run_loop::group_thousands(u64::from(n)));
    let hits = laid(ui, TypeRole::Mono, &hits, cols.hits.1 - cols.hits.0);
    paint_left(&painter, &hits, cols.hits.1 - hits.size().x, y, inks.ink);
    let cross = if remove.hovered() { p.error } else { table::row_ink(state, &p).unwrap_or(p.muted) };
    icons::paint(&painter, Rect::from_center_size(remove_rect.center(), Vec2::splat(10.0 * s)), Icon::Cross, cross);
    focus::ring(ui, &remove);

    if dot.clicked() {
        events.push(BreakpointEvent::SetEnabled(row.addr, !row.enabled));
    } else if remove.clicked() {
        events.push(BreakpointEvent::Remove(row.addr));
    } else if response.clicked() || link_clicked {
        events.push(BreakpointEvent::Show { addr: row.addr, loc: row.loc });
    }
    if response.contains_pointer() && !dot.hovered() && !remove.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
}

/// The footer hint: padding 10 × 14, `Ui` role, `muted`.
fn footer_hint(ui: &mut Ui) {
    let p = palette(ui);
    let hint = footer_text(ui);
    let width = ui.available_width();
    let pad = footer_pad(ui);
    let (rect, _) = ui.allocate_exact_size(vec2(width, hint.size().y + 2.0 * pad.y), Sense::hover());
    hint.paint(ui.painter(), rect.min + pad, p.muted);
}

fn footer_pad(ui: &Ui) -> Vec2 {
    vec2(PAD_X_PX, 10.0) * metrics(ui).s
}

fn footer_text(ui: &Ui) -> GlyphText {
    let pad = footer_pad(ui);
    let wrap = TextWrapping::wrap_at_width((ui.available_width() - 2.0 * pad.x).max(1.0));
    text::glyph_text(ui, TypeRole::Ui, FOOTER_HINT, Color32::PLACEHOLDER, wrap)
}

/// The footer hint's height, padding included.
fn footer_height(ui: &Ui) -> f32 {
    footer_text(ui).size().y + 2.0 * footer_pad(ui).y
}

/// No breakpoints (WN §9): the pending sentence when some wait for an
/// assembly, then the dashed box with the empty-state sentence.
fn empty_state(ui: &mut Ui, pending: usize) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let margin = PAD_X_PX * s;
    let inner_w = (width - 2.0 * margin).max(1.0);
    if pending > 0 {
        let laid = text::glyph_text(
            ui,
            TypeRole::Body,
            &pending_text(pending),
            Color32::PLACEHOLDER,
            TextWrapping::wrap_at_width(inner_w),
        );
        let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 12.0 * s), Sense::hover());
        laid.paint(ui.painter(), pos2(rect.left() + margin, rect.top() + 10.0 * s), p.ink);
    }
    ui.add_space(margin);
    let pad = vec2(12.0, 10.0) * s;
    let laid = text::glyph_text(
        ui,
        TypeRole::Body,
        EMPTY,
        Color32::PLACEHOLDER,
        TextWrapping::wrap_at_width((inner_w - 2.0 * pad.x).max(1.0)),
    );
    let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * pad.y + margin), Sense::hover());
    let boxed = Rect::from_min_size(pos2(rect.left() + margin, rect.top()), vec2(inner_w, laid.size().y + 2.0 * pad.y));
    table::dashed_rect(ui.painter(), boxed, Stroke::new(1.0, p.border));
    laid.paint(ui.painter(), boxed.min + pad, p.muted);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::appearance::{self, StyleKey};
    use crate::panels::testing;
    use crate::settings::{Settings, ThemeChoice};
    use eframe::egui::{Context, RawInput};

    /// With large UI text the column titles grow while the mono values do
    /// not: every text column stays wide enough for its whole title (no "HI…").
    #[test]
    fn columns_fit_their_titles_at_every_text_size() {
        for body in [Settings::default().font_size, 20.0, 24.0] {
            let ctx = Context::default();
            testing::install(&ctx);
            let mono = Settings::default().code_font_size;
            appearance::apply(&ctx, StyleKey { theme: ThemeChoice::Light, body, mono });
            ctx.run_ui(RawInput::default(), |_| {}).textures_delta.clear();
            let mut out = ctx.run_ui(RawInput::default(), |ui| {
                let cols = Columns::of(ui, 0.0, WIDTH_PX);
                let format = header_format(ui);
                let spans = [cols.addr, cols.place, cols.file, cols.hits];
                for (&(a, b), title) in spans.iter().zip([COLUMNS[1], COLUMNS[2], COLUMNS[3], COLUMNS[5]]) {
                    let g = text::layout_glyphs(ui.ctx(), &[(title, format.clone())], TextWrapping::no_max_width());
                    assert!(b - a - 6.0 >= g.size().x, "{title} at {body} pt: {} < {}", b - a - 6.0, g.size().x);
                }
            });
            out.textures_delta.clear();
        }
    }
}
