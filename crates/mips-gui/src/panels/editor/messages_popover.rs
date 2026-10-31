//! The editor pane's Messages popover (PLAN D25, board 4-more/WbWriteEncoding):
//! "MESSAGES · files opened this session", the newest few entries of the
//! Messages log, anchored at the bottom right of the editor pane.
//!
//! The shell sets `nav.open_messages_popover` when a toast's `Open Messages`
//! is clicked in the Write stage; the editor consumes it. The popover shows
//! up to [`MAX_ROWS`] of the newest entries logged from file operations
//! (`LogSource::File`), or the newest entries of any source when there are
//! none; each row is a painted kind icon, the text and an optional source
//! line. `Open all messages` focuses the Messages tab. Esc, the ✕ or a click
//! outside closes it.

use crate::panels::log::{LogEntry, LogKind, LogSource, MessageLog};
use crate::theme::Palette;
use crate::wb::text;
use crate::wb::{self, Icon, TypeRole, button, icons, metrics, table};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Align, Area, Color32, CursorIcon, Id, Key, Layout, Margin, Modifiers, Order, Rect, Sense, Stroke, Ui,
    UiBuilder, pos2, vec2,
};

/// Most rows shown.
pub const MAX_ROWS: usize = 6;
/// Width of the popover (board px of text width).
pub const WIDTH_PX: f32 = 590.0;
/// Gaps to the pane's right and bottom edges (board px).
pub const RIGHT_PX: f32 = 22.0;
pub const BOTTOM_PX: f32 = 10.0;
/// The header's title and note.
pub const TITLE: &str = "Messages";
pub const NOTE: &str = "files opened this session";
/// The link at the bottom.
pub const OPEN_ALL: &str = "Open all messages";

/// The popover's state.
#[derive(Clone, Debug, Default)]
pub struct MessagesPopover {
    open: bool,
    /// The pass it opened in (a click in that pass opened it, it does not close it).
    opened_pass: u64,
}

/// What the popover asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopoverEvent {
    /// `Open all messages`.
    OpenMessages,
}

/// The entries the popover lists, oldest first: the newest [`MAX_ROWS`]
/// logged from file operations, or the newest of any source when there are none.
pub fn entries(log: &MessageLog) -> Vec<&LogEntry> {
    let files: Vec<&LogEntry> = log.entries.iter().filter(|e| e.source == LogSource::File).collect();
    let pick: Vec<&LogEntry> = if files.is_empty() { log.entries.iter().collect() } else { files };
    let skip = pick.len().saturating_sub(MAX_ROWS);
    pick.into_iter().skip(skip).collect()
}

/// The painted icon and colour of a log entry's kind.
pub fn kind_icon(kind: LogKind, p: &Palette) -> (Icon, Color32) {
    match kind {
        LogKind::Info => (Icon::Info, p.accent),
        LogKind::Success => (Icon::Check, p.ok),
        LogKind::Warning => (Icon::Triangle, p.warn),
        LogKind::Error => (Icon::Cross, p.error),
        LogKind::Runtime => (Icon::Bolt, p.error),
    }
}

/// The source line an entry points at (`3 | # résumé …`), from the document's text.
pub fn code_line(entry: &LogEntry, doc_text: &str) -> Option<String> {
    let loc = entry.loc.filter(|l| l.file == 0 && l.line > 0)?;
    let line = doc_text.lines().nth(loc.line as usize - 1)?.trim_end();
    (!line.trim().is_empty()).then(|| format!("{} | {}", loc.line, line.trim_start()))
}

impl MessagesPopover {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open it (from `nav.open_messages_popover`).
    pub fn open(&mut self, ctx: &egui::Context) {
        self.open = true;
        self.opened_pass = ctx.cumulative_pass_nr();
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    /// The popover's area id.
    pub fn id() -> Id {
        Id::new("mips_editor_messages_popover")
    }

    /// Draw it (while open) at the bottom right of `pane`.
    pub fn show(&mut self, ctx: &egui::Context, pane: Rect, log: &MessageLog, doc_text: &str) -> Option<PopoverEvent> {
        if !self.open {
            return None;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.open = false;
            return None;
        }
        let p = crate::theme::palette_ctx(ctx);
        let s = metrics::metrics_ctx(ctx).s;
        let width = (WIDTH_PX * text_scale(ctx)).min(pane.width() - 2.0 * 8.0 * s).max(200.0 * s);
        // Placed by its size last pass (the first pass measures it).
        let size = ctx.memory(|m| m.area_rect(Self::id())).map_or(vec2(width, 0.0), |r| r.size());
        let pos = pos2(
            (pane.right() - RIGHT_PX * s - width).max(pane.left()),
            (pane.bottom() - BOTTOM_PX * s - size.y).max(pane.top()),
        );
        let rows = entries(log);
        let mut event = None;
        let mut close = false;
        let area = Area::new(Self::id()).order(Order::Foreground).fixed_pos(pos).constrain(false).fade_in(false).show(
            ctx,
            |ui| {
                wb::popover_frame(&p, p.ink).shadow(p.shadow_menu).inner_margin(Margin::ZERO).show(ui, |ui| {
                    ui.set_width(width - 4.0);
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    close |= header(ui, &p, s);
                    if rows.is_empty() {
                        row_box(ui, &p, s, None, |ui, w| {
                            let laid = text::glyph_text(
                                ui,
                                TypeRole::Ui,
                                "No messages yet.",
                                p.muted,
                                TextWrapping::wrap_at_width(w),
                            );
                            paint_at(ui, &laid, p.muted);
                        });
                    }
                    for entry in &rows {
                        let (icon, color) = kind_icon(entry.kind, &p);
                        let bg = (entry.kind == LogKind::Error).then_some(p.error_bg);
                        let code = code_line(entry, doc_text);
                        row_box(ui, &p, s, bg, |ui, w| {
                            let ink = if bg.is_some() { p.error_ink } else { p.ink };
                            let text_w = w - 22.0 * s;
                            let mut msg = entry.text.clone();
                            if entry.repeat > 1 {
                                msg.push_str(&format!("  \u{d7}{}", crate::run_loop::group_thousands(entry.repeat)));
                            }
                            let laid =
                                text::glyph_text(ui, TypeRole::Ui, &msg, ink, TextWrapping::wrap_at_width(text_w));
                            let line_h = laid.size().y;
                            let (rect, _) = ui.allocate_exact_size(vec2(w, line_h), Sense::hover());
                            let icon_rect = Rect::from_center_size(
                                pos2(rect.left() + 6.0 * s, rect.top() + 8.5 * s),
                                vec2(11.0, 11.0) * s,
                            );
                            icons::paint(ui.painter(), icon_rect, icon, color);
                            laid.paint(ui.painter(), pos2(rect.left() + 22.0 * s, rect.top()), ink);
                            if let Some(code) = &code {
                                ui.add_space(3.0 * s);
                                let font = text::font(ui, TypeRole::CodeHint);
                                let format = text::format_with(font, TypeRole::CodeHint, p.ink);
                                let laid = text::layout_glyphs(
                                    ui.ctx(),
                                    &[(code, format)],
                                    TextWrapping::truncate_at_width(text_w - 16.0 * s),
                                );
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(w, laid.size().y + 4.0 * s), Sense::hover());
                                let fill = Rect::from_min_max(pos2(rect.left() + 22.0 * s, rect.top()), rect.max);
                                ui.painter().rect_filled(fill, 0.0, p.raised);
                                laid.paint(ui.painter(), pos2(fill.left() + 8.0 * s, fill.top() + 2.0 * s), p.ink);
                            }
                        });
                    }
                    // Open all messages.
                    let (rect, _) = ui.allocate_exact_size(vec2(width - 4.0, 30.0 * s), Sense::hover());
                    table::dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.cell_border);
                    let mut link_ui = ui.new_child(
                        UiBuilder::new()
                            .max_rect(rect.shrink2(vec2(12.0 * s, 0.0)))
                            .layout(Layout::left_to_right(Align::Center)),
                    );
                    if button::link(&mut link_ui, OPEN_ALL).on_hover_text("Show the Messages tab").clicked() {
                        event = Some(PopoverEvent::OpenMessages);
                    }
                });
            },
        );
        let rect = area.response.rect;
        let outside =
            ctx.input(|i| i.pointer.any_click() && i.pointer.interact_pos().is_some_and(|pos| !rect.contains(pos)));
        if outside && ctx.cumulative_pass_nr() != self.opened_pass {
            close = true;
        }
        if close || event.is_some() {
            self.open = false;
        }
        event
    }
}

/// Points per board px of sans text.
fn text_scale(ctx: &egui::Context) -> f32 {
    text::scale(&ctx.global_style(), false)
}

/// The header: MESSAGES, the note and a painted ✕; returns whether ✕ was clicked.
fn header(ui: &mut Ui, p: &Palette, s: f32) -> bool {
    let w = ui.available_width();
    let pad = vec2(12.0, 7.0) * s;
    let title = text::glyph_text(ui, TypeRole::Section, TITLE, p.ink, TextWrapping::no_max_width());
    let note = text::glyph_text(ui, TypeRole::Ui, NOTE, p.muted, TextWrapping::no_max_width());
    let h = title.size().y.max(note.size().y) + 2.0 * pad.y;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let painter = ui.painter();
    let cy = rect.center().y;
    title.paint(painter, pos2(rect.left() + pad.x, cy - title.size().y / 2.0), p.ink);
    let x = rect.left() + pad.x + title.size().x + 8.0 * s;
    note.paint(painter, pos2(x, cy - note.size().y / 2.0), p.muted);
    painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.ink));
    let close = Rect::from_center_size(pos2(rect.right() - pad.x - 6.0 * s, cy), vec2(18.0, 18.0) * s);
    let response = ui
        .interact(close, ui.id().with("mips_messages_popover_close"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Close (Esc)");
    wb::focus::ring(ui, &response);
    let color = if response.hovered() { p.ink } else { p.muted };
    icons::paint(ui.painter(), Rect::from_center_size(close.center(), vec2(9.0, 9.0) * s), Icon::Cross, color);
    response.clicked()
}

/// One row: padding 5 × 12 on `bg`, a dashed rule above it.
fn row_box(ui: &mut Ui, p: &Palette, s: f32, bg: Option<Color32>, add: impl FnOnce(&mut Ui, f32)) {
    let w = ui.available_width();
    let pad = vec2(12.0, 5.0) * s;
    let bg_idx = ui.painter().add(egui::Shape::Noop);
    let top = ui.cursor().top();
    let inner = Rect::from_min_size(pos2(ui.max_rect().left() + pad.x, top + pad.y), vec2(w - 2.0 * pad.x, 0.0));
    let mut child =
        ui.new_child(UiBuilder::new().max_rect(inner.with_max_y(top + 10_000.0)).layout(Layout::top_down(Align::Min)));
    child.spacing_mut().item_spacing = vec2(0.0, 0.0);
    add(&mut child, inner.width());
    let h = child.min_rect().height() + 2.0 * pad.y;
    let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    if let Some(bg) = bg {
        ui.painter().set(bg_idx, egui::Shape::rect_filled(rect, 0.0, bg));
    }
    table::dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.cell_border);
}

/// Allocate and paint wrapped text.
fn paint_at(ui: &mut Ui, laid: &text::GlyphText, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
    laid.paint(ui.painter(), rect.min, color);
}
