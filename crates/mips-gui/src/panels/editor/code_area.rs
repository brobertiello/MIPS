//! The editor's code area (WA §3.3.5): a non-wrapping `TextEdit` in a
//! `ScrollArea::both`, with the gutter painted on top at the viewport's left
//! edge, and row tints, search matches and the hovered token painted behind
//! the text through a reserved `Shape::Noop` slot.
//!
//! * Rows are code size × 1.615 tall, padded 4 px above and below the text
//!   and 22 px at the right (the long-line marker column).
//! * Tints, full width: the PC line `cur_bg` with a 4 px `cur_bar` at its
//!   left edge, an error line `bad_bg`, the caret line (editor focused)
//!   `hi_bg`; warnings only get their squiggle. Phosphor inverts `cur_bg` and
//!   `hi_bg`, and syntax colours never sit on an inverted fill, so there the
//!   caret and PC lines use `raised`.
//! * Search matches sit on `hi_bg` (Phosphor: `field`), the current one with
//!   a 1 px `accent` outline; the help token under the pointer on
//!   `token_hover_bg` with a 1 px `accent` outline.
//! * A row whose text runs past the viewport gets a painted → in the right
//!   14 px; a click on it scrolls to the end of the line.
//! * The overview ruler replaces the vertical scroll bar, and the horizontal
//!   bar is drawn here as well (`ruler.rs`).
//! * The error popover opens below an error span under the caret
//!   (`popover.rs`); the context menu uses the kit's menu rows.

use super::gutter::{self, NumberTone};
use super::highlight::{CodeStyle, DocNames};
use super::popover::{PopoverAction, Target};
use super::ruler::{self, BarEvent, ScrollMap, Tick};
use super::start::{self, StartAction};
use super::{
    Action, Bar, ContextInfo, DiagMark, EditorPanel, LOCKED_HINT, Markers, PanelCtx, PendingScroll, Selection,
    editor_selection, edits, find_id, from_range, goto_id, gutter_id, help, hover, ops, replace_id, text_id, to_range,
};
use crate::build_report::QuickFix;
use crate::document::Document;
use crate::panels::Tab;
use crate::theme::{self, Palette, ThemeId};
use crate::wb::menu::{self, MenuItem};
use crate::wb::text::{self, Weight};
use crate::wb::{Icon, icons, metrics, table};
#[cfg(test)]
use eframe::egui::Pos2;
use eframe::egui::text::CharIndex;
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, FontId, Galley, Key, Margin, Modifiers, Rect, RichText, Sense, Shape,
    Stroke, StrokeKind, Vec2, pos2, vec2,
};
use mips_core::{Severity, SourceLoc};
use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

/// Board px above and below the text.
pub const PAD_Y_PX: f32 = 4.0;
/// Board px at the right of the text: the long-line marker column…
pub const PAD_RIGHT_PX: f32 = 22.0;
/// …whose → sits in the last 14 px of the row.
pub const LONG_MARK_PX: f32 = 14.0;

/// `id_salt` of the code area's `ScrollArea`.
pub const CODE_SCROLL_SALT: &str = "editor_code";

/// Where the code was drawn last frame (for tests, and to place things over it).
#[derive(Clone, Copy, Debug)]
pub struct ViewInfo {
    /// Screen position of the galley's origin.
    #[cfg(test)]
    pub galley_pos: Pos2,
    #[cfg(test)]
    pub row_h: f32,
    #[cfg(test)]
    pub char_w: f32,
    /// The gutter, over the viewport's left edge.
    #[cfg(test)]
    pub gutter: Rect,
    /// The visible part of the code (without the ruler and the horizontal bar).
    #[cfg(test)]
    pub viewport: Rect,
    /// The `ScrollArea`'s id (its offset is stored under it).
    pub scroll_id: egui::Id,
}

/// The code area's state from frame to frame.
#[derive(Clone, Debug, Default)]
pub struct CodeAreaState {
    grab_y: ruler::Grab,
    grab_x: ruler::Grab,
    /// The last frame's geometry.
    pub view: Option<ViewInfo>,
}

/// The fill of a row and whether it carries the 4 px PC bar: the PC line >
/// an error line > the caret line (WA §3.3.5).
pub fn row_tint(p: &Palette, pc: bool, error: bool, caret: bool) -> Option<(Color32, bool)> {
    // Phosphor's cur_bg and hi_bg are inverted fills: syntax colours never sit on them.
    let inverted = p.cur_ink.is_some();
    if pc {
        Some((if inverted { p.raised } else { p.cur_bg }, true))
    } else if error {
        Some((p.bad_bg, false))
    } else if caret {
        Some((if inverted { p.raised } else { p.hi_bg }, false))
    } else {
        None
    }
}

/// The fill behind search matches: `hi_bg`, or `field` where `hi_bg` is inverted (Phosphor).
pub fn match_fill(p: &Palette) -> Color32 {
    if p.cur_ink.is_some() { p.field } else { p.hi_bg }
}

/// Corner radius of a search match: 2 in Dark, square in Light and Phosphor.
pub fn match_radius(p: &Palette) -> u8 {
    if p.id == ThemeId::Dark { 2 } else { 0 }
}

impl Markers {
    /// The ruler's ticks: one per line with a problem, in its worst severity.
    pub(super) fn ticks(&self) -> Vec<Tick> {
        let mut ticks: Vec<Tick> =
            self.diags.keys().filter_map(|&line| Some(Tick { line, severity: self.worst(line)? })).collect();
        ticks.sort_by_key(|t| t.line);
        ticks
    }

    /// The first quick fix on a line, an error's first.
    pub(super) fn fix_on(&self, line: u32) -> Option<&QuickFix> {
        let diags = self.diags.get(&line)?;
        let errors = diags.iter().filter(|d| d.severity == Severity::Error);
        errors.chain(diags.iter().filter(|d| d.severity != Severity::Error)).find_map(|d| d.fix.as_ref())
    }
}

/// What one frame of the code area works with.
struct FrameData {
    scroll_id: egui::Id,
    style: CodeStyle,
    markers: Markers,
    tinted: BTreeSet<usize>,
    names: Arc<DocNames>,
    gutter: gutter::Geometry,
    margin: Margin,
    content_w: f32,
    #[cfg(test)]
    row_h: f32,
    char_w: f32,
    /// Points per board px of code (`code size / 13`) and of chrome.
    k: f32,
    s: f32,
    p: Palette,
    editable: bool,
    find_active: bool,
    /// The caret line is tinted (the editor or its find / go-to field has the focus).
    caret_tint: bool,
    blank: bool,
    now: f64,
    typed: bool,
    /// The code area (the hover card stays inside it).
    pane: Rect,
}

/// What the hover card shows: the help, the problems under the pointer and
/// the span it is anchored to (row, columns).
type HoverCard<'a> = (help::Help, Vec<&'a DiagMark>, (usize, Range<usize>));

/// What the scrolled body hands back.
struct BodyOut {
    /// The open popover's span.
    anchor: Option<Rect>,
    /// The caret's row while the editor has the focus.
    caret_row: Option<usize>,
}

impl EditorPanel {
    /// The code area in `area`: the scrolled text with its gutter, the
    /// ruler and horizontal bar, and the error popover. `blank` adds the
    /// start chooser's hint to the empty row.
    pub(super) fn code_view(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, area: Rect, blank: bool) {
        let ctx = ui.ctx().clone();
        let p = theme::palette(ui);
        let style = CodeStyle::editor(ui);
        let k = text::scale(ui.style(), true);
        let s = metrics(ui).s;
        #[cfg(test)]
        let row_h = style.row_height.unwrap_or_else(|| ui.fonts_mut(|f| f.row_height(&style.font)));
        let char_w = ui.fonts_mut(|f| f.glyph_width(&style.font, '0'));
        let editable = !cx.run.running;
        let now = ui.input(|i| i.time);
        let typed = ui.input(|i| {
            i.events.iter().any(|e| {
                matches!(e, egui::Event::Key { pressed: true, .. } | egui::Event::Text(_) | egui::Event::Paste(_))
            })
        });

        // Enter / Tab / Shift+Tab / Ctrl+/ are ours, not the plain TextEdit's.
        if editable && ctx.memory(|m| m.has_focus(text_id())) {
            let cmds = take_edit_commands(ui);
            if !cmds.is_empty() {
                let sel = run_edit_commands(&ctx, cx.doc, cmds, cx.settings.tab_width);
                self.reveal_caret(&cx.doc.text, sel);
            }
        }
        // egui keeps every scroll offset and caret in its memory, and eframe
        // saves that memory between sessions. Without this reset, the code area
        // would open at the previous session's (or previous file's) scroll
        // offset, e.g. with line 1 hidden above the top edge.
        let scroll_id = ui.make_persistent_id(egui::IdSalt::new(CODE_SCROLL_SALT));
        let reset_view = std::mem::take(&mut self.reset_view);
        if reset_view {
            ctx.data_mut(|d| d.remove::<egui::scroll_area::State>(scroll_id));
            let mut state = TextEditState::load(&ctx, text_id()).unwrap_or_default();
            state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(0))));
            state.store(&ctx, text_id());
        }
        if let Some(sel) = self.pending_selection.take() {
            let mut state = TextEditState::load(&ctx, text_id()).unwrap_or_default();
            state.cursor.set_char_range(Some(to_range(sel)));
            state.store(&ctx, text_id());
        }
        if std::mem::take(&mut self.focus_editor) {
            if !ctx.memory(|m| m.has_focus(text_id())) {
                // This frame's keystrokes were meant for the widget that had
                // focus (e.g. the Enter that confirmed "Go to line"): do not
                // let the editor replay them once it takes focus.
                ui.input_mut(|i| {
                    i.events.retain(|e| {
                        !matches!(
                            e,
                            egui::Event::Text(_)
                                | egui::Event::Paste(_)
                                | egui::Event::Key { key: Key::Enter | Key::Tab, .. }
                        )
                    });
                });
            }
            ctx.memory_mut(|m| m.request_focus(text_id()));
        }
        // Esc closes the error popover (an open bar's Esc was handled first).
        if self.popover.open().is_some()
            && self.bar == Bar::Hidden
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            // egui drops the focus on Esc; the editor keeps it.
            self.popover.dismiss();
            ctx.memory_mut(|m| m.request_focus(text_id()));
        }

        let markers = self.collect_markers(cx);
        self.follow_pc_line(&markers, cx);
        // The caret line keeps its tint while the find or go-to field has the
        // focus (R61): the line the search starts from stays visible.
        let bar_focused = self.bar != Bar::Hidden
            && ctx.memory(|m| m.focused()).is_some_and(|id| [find_id(), replace_id(), goto_id()].contains(&id));
        let caret_tint = bar_focused || ctx.memory(|m| m.has_focus(text_id()));
        let caret_line =
            editor_selection(&ctx).filter(|_| caret_tint).map(|sel| ops::line_col(&cx.doc.text, sel.cursor).0);
        let find_active = matches!(self.bar, Bar::Find { .. }) && !self.find.query.is_empty();
        let tinted = self.tinted_lines(&markers, caret_line, find_active);
        // The same (cached) galley the TextEdit's layouter returns; needed up front for the sizes.
        let galley = self.highlighter.layout_styled(ui, &cx.doc.text, &style, &tinted);
        let lines = galley.rows.len();
        let gutter = gutter::Geometry::new(lines, cx.settings.show_line_numbers, k, char_w);
        let pad_y = (PAD_Y_PX * k).round();
        let pad_right = (PAD_RIGHT_PX * k).round();
        let margin = Margin { left: 0, right: pad_right as i8, top: pad_y as i8, bottom: pad_y as i8 };
        let content_w = galley.size().x + pad_right + char_w;
        let content = vec2(gutter.width + content_w, galley.size().y + 2.0 * pad_y);

        // The text viewport, the ruler at the right, the horizontal bar at the
        // bottom. Each bar takes room from the other's axis, so the second
        // pass sees the first one's (a horizontal bar can make the text taller
        // than what is left of the viewport, and the ruler the reverse).
        let (mut ruler_w, mut hbar_h) = (0.0, 0.0);
        for _ in 0..2 {
            ruler_w = if ruler::shows(content.y, area.height() - hbar_h, !markers.diags.is_empty()) {
                (ruler::RULER_PX * s).round()
            } else {
                0.0
            };
            hbar_h = if content.x > area.width() - ruler_w + 0.5 { (ruler::HBAR_PX * s).round() } else { 0.0 };
        }
        let view = Rect::from_min_max(area.min, pos2(area.right() - ruler_w, area.bottom() - hbar_h));
        let offset = egui::scroll_area::State::load(&ctx, scroll_id).map_or(Vec2::ZERO, |st| st.offset);
        let ticks = markers.ticks();
        let min_thumb = ruler::MIN_THUMB_PX * s;
        let vbar = (ruler_w > 0.0).then(|| ruler::Bar {
            id: ui.id().with("mips_editor_ruler"),
            rect: Rect::from_min_max(pos2(view.right(), area.top()), pos2(area.right(), view.bottom())),
            vertical: true,
            map: ScrollMap {
                track: view.y_range(),
                content: content.y,
                view: view.height(),
                offset: offset.y,
                min_thumb,
            },
        });
        let hbar = (hbar_h > 0.0).then(|| ruler::Bar {
            id: ui.id().with("mips_editor_hbar"),
            rect: Rect::from_min_max(pos2(area.left(), view.bottom()), pos2(view.right(), area.bottom())),
            vertical: false,
            map: ScrollMap {
                track: view.x_range(),
                content: content.x,
                view: view.width(),
                offset: offset.x,
                min_thumb,
            },
        });
        let mut set_offset: [Option<f32>; 2] = [None, None];
        if let Some(bar) = &vbar {
            match bar.interact(ui, &mut self.code.grab_y, &ticks, lines, s) {
                Some(BarEvent::Scroll(y)) => set_offset[1] = Some(y),
                Some(BarEvent::GotoLine(line)) => {
                    self.goto_line(&cx.doc.text, (line as usize).saturating_sub(1));
                    ctx.request_repaint();
                }
                None => {}
            }
        }
        if let Some(bar) = &hbar
            && let Some(BarEvent::Scroll(x)) = bar.interact(ui, &mut self.code.grab_x, &[], lines, s)
        {
            set_offset[0] = Some(x);
        }

        let mut scroll_area = egui::ScrollArea::both()
            .id_salt(CODE_SCROLL_SALT)
            .auto_shrink([false, false])
            .max_width(view.width())
            .max_height(view.height())
            .min_scrolled_width(0.0)
            .min_scrolled_height(0.0)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
        if reset_view {
            scroll_area = scroll_area.scroll_offset(Vec2::ZERO);
        } else {
            if let Some(x) = set_offset[0] {
                scroll_area = scroll_area.horizontal_scroll_offset(x);
            }
            if let Some(y) = set_offset[1] {
                scroll_area = scroll_area.vertical_scroll_offset(y);
            }
        }
        let names = self.highlighter.names();
        let frame = FrameData {
            scroll_id,
            style,
            markers,
            tinted,
            names,
            gutter,
            margin,
            content_w,
            #[cfg(test)]
            row_h,
            char_w,
            k,
            s,
            p,
            editable,
            find_active,
            caret_tint,
            blank,
            now,
            typed,
            pane: area,
        };
        let scrolled = scroll_area.show(ui, |ui| self.code_body(ui, cx, &frame));
        debug_assert_eq!(scrolled.id, scroll_id, "the reset above must target the code area's ScrollArea");
        if let Some(bar) = &vbar {
            bar.paint(ui, scrolled.state.offset.y, &ticks, lines, s, &frame.p);
        }
        if let Some(bar) = &hbar {
            bar.paint(ui, scrolled.state.offset.x, &[], lines, s, &frame.p);
        }
        if vbar.is_some() && hbar.is_some() {
            let corner = Rect::from_min_max(pos2(view.right(), view.bottom()), area.max);
            ui.painter().rect_filled(corner, 0.0, frame.p.canvas);
        }
        if let Some(anchor) = scrolled.inner.anchor
            && let Some(action) = self.popover.show(&ctx, anchor, area)
        {
            self.popover_action(&ctx, cx, action);
        }
        // The rows were tinted for the caret line before this frame's keys
        // moved it: lay them out again for where it is now.
        if scrolled.inner.caret_row != caret_line {
            ctx.request_repaint();
        }
    }

    /// The scrolled content: the text, everything painted behind and over
    /// it, the gutter, and the pointer's help, menus and popover target.
    fn code_body(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, f: &FrameData) -> BodyOut {
        let ctx = ui.ctx().clone();
        let p = &f.p;
        let clip = ui.clip_rect();
        let background = ui.painter().add(Shape::Noop);
        let output = ui
            .horizontal_top(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                ui.add_space(f.gutter.width);
                let min_size = vec2(ui.available_width().max(f.content_w), ui.available_height());
                let highlighter = &mut self.highlighter;
                let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap_width: f32| {
                    highlighter.layout_styled(ui, buf.as_str(), &f.style, &f.tinted)
                };
                let mut readonly: &str;
                let buffer: &mut dyn egui::TextBuffer = if f.editable {
                    &mut cx.doc.text
                } else {
                    readonly = cx.doc.text.as_str();
                    &mut readonly
                };
                let mut edit = egui::TextEdit::multiline(buffer)
                    .id(text_id())
                    .code_editor()
                    .frame(egui::Frame::NONE.inner_margin(f.margin))
                    .desired_width(f32::INFINITY)
                    .min_size(min_size)
                    .layouter(&mut layouter);
                if f.blank {
                    // The TextEdit paints its hint in `weak_text_color`, whatever colour the text has.
                    ui.visuals_mut().weak_text_color = Some(p.disabled);
                    edit = edit.hint_text(RichText::new(start::HINT).font(f.style.font.clone()).color(p.disabled));
                }
                edit.show(ui)
            })
            .inner;
        if f.editable && output.response.changed() {
            cx.doc.mark_edited();
        }

        let galley = Arc::clone(&output.galley);
        let gpos = output.galley_pos;
        let rows = &galley.rows;
        let has_focus = output.response.has_focus();
        // Without the focus the TextEdit reports no cursor; while the find or
        // go-to field has it, the stored caret still marks its line (R61).
        let stored = || TextEditState::load(&ctx, text_id()).and_then(|s| s.cursor.char_range()).map(|r| r.primary);
        let cursor = output.cursor_range.map(|r| r.primary).or_else(|| stored().filter(|_| f.caret_tint));
        let caret_lc = cursor.map(|c| galley.layout_from_cursor(c));
        if let Some(lc) = caret_lc {
            self.cursor = Some((lc.row + 1, lc.column.0 + 1));
        }
        let caret_row = caret_lc.map(|lc| lc.row).filter(|_| has_focus || f.caret_tint);
        let first = rows.partition_point(|r| gpos.y + r.max_y() < clip.top());
        let last = rows.partition_point(|r| gpos.y + r.min_y() <= clip.bottom()).max(first);
        let visible = first..last;
        let text_left = clip.left() + f.gutter.width;
        let gutter_rect = Rect::from_min_max(clip.min, pos2(text_left, clip.bottom()));
        let row_y = |i: usize| (gpos.y + rows[i].min_y())..=(gpos.y + rows[i].max_y());
        let col_x = |i: usize, col: usize| gpos.x + rows[i].pos.x + rows[i].x_offset(CharIndex(col));
        let tint_of = |i: usize| {
            let line = i as u32 + 1;
            let error = f.markers.worst(line) == Some(Severity::Error);
            row_tint(p, f.markers.pc_line == Some(line), error, caret_row == Some(i))
        };
        self.code.view = Some(ViewInfo {
            #[cfg(test)]
            galley_pos: gpos,
            #[cfg(test)]
            row_h: f.row_h,
            #[cfg(test)]
            char_w: f.char_w,
            #[cfg(test)]
            gutter: gutter_rect,
            #[cfg(test)]
            viewport: clip,
            scroll_id: f.scroll_id,
        });

        // ---- the pointer: the token under it and its help
        let row_under = |y: f32| row_at(&galley, y - gpos.y);
        let long_w = (LONG_MARK_PX * f.k).round();
        let pointer_row_col =
            output.response.response.hover_pos().filter(|pos| !gutter_rect.contains(*pos)).and_then(|pos| {
                let i = row_under(pos.y)?;
                let x = pos.x - gpos.x - rows[i].pos.x;
                let col = rows[i].glyphs.iter().position(|g| x >= g.pos.x && x < g.max_x());
                Some((i, col))
            });
        let pointer_busy = ctx.input(|inp| inp.pointer.any_down());
        let mut hovered_target = None;
        let mut hovered_span: Option<(usize, Range<usize>)> = None;
        // The hover card: the help (empty for a problem alone), the problems
        // under the pointer, and the span it is anchored to (row, columns).
        let mut tooltip: Option<HoverCard<'_>> = None;
        if let Some((i, Some(col))) = pointer_row_col {
            let line_text = rows[i].text();
            let byte = ops::char_to_byte(&line_text, col);
            let found = help::target_at(&line_text, byte, Some(&f.names));
            let diags: Vec<&DiagMark> = f
                .markers
                .diags
                .get(&(i as u32 + 1))
                .map(|ds| ds.iter().filter(|d| ops::diagnostic_span(&line_text, d.column).contains(&col)).collect())
                .unwrap_or_default();
            if let Some((target, bytes)) = &found
                && !pointer_busy
            {
                let cols = ops::byte_to_char(&line_text, bytes.start)..ops::byte_to_char(&line_text, bytes.end);
                hovered_span = Some((i, cols.clone()));
                self.chrome.hover_token = Some(line_text[bytes.clone()].to_string());
                tooltip = Some((help::help_for_line(target, &line_text), diags, (i, cols)));
            } else if !diags.is_empty() && !pointer_busy {
                let span = ops::diagnostic_span(&line_text, diags[0].column);
                tooltip = Some((help::Help::default(), diags, (i, span)));
            }
            hovered_target = found.map(|(t, _)| t);
        }

        // ---- behind the text: panel, row tints, search matches, the hovered token
        let mut shapes = vec![Shape::rect_filled(clip, 0, p.panel)];
        for i in visible.clone() {
            if let Some((fill, _)) = tint_of(i) {
                shapes.push(Shape::rect_filled(Rect::from_x_y_ranges(clip.x_range(), row_y(i)), 0, fill));
            }
        }
        if f.find_active {
            let ms = &self.find.matches;
            let start = ms.partition_point(|m| m.line < visible.start);
            let radius = match_radius(p);
            for (k, m) in ms.iter().enumerate().skip(start) {
                if m.line >= visible.end || m.line >= rows.len() {
                    break;
                }
                let (x0, x1) = (col_x(m.line, m.cols.start), col_x(m.line, m.cols.end));
                let r = Rect::from_x_y_ranges(x0..=x1.max(x0 + 2.0), row_y(m.line));
                shapes.push(Shape::rect_filled(r, radius, match_fill(p)));
                if self.find.current == Some(k) {
                    shapes.push(Shape::rect_stroke(r, radius, Stroke::new(1.0, p.accent), StrokeKind::Inside));
                }
            }
        }
        if let Some((i, cols)) = &hovered_span {
            let r = Rect::from_x_y_ranges(col_x(*i, cols.start)..=col_x(*i, cols.end), row_y(*i));
            shapes.push(Shape::rect_filled(r, 0, p.token_hover_bg));
            shapes.push(Shape::rect_stroke(r, 0, Stroke::new(1.0, p.accent), StrokeKind::Inside));
        }
        ui.painter().set(background, Shape::Vec(shapes));

        // ---- over the text: squiggles, long-line markers
        let text_painter = ui.painter_at(Rect::from_min_max(pos2(text_left, clip.top()), clip.max));
        for i in visible.clone() {
            let Some(diags) = f.markers.diags.get(&(i as u32 + 1)) else { continue };
            let line_text = rows[i].text();
            for d in diags {
                let span = ops::diagnostic_span(&line_text, d.column);
                let x0 = col_x(i, span.start);
                let x1 = col_x(i, span.end).max(x0 + f.char_w);
                let color = if d.severity == Severity::Error { p.error } else { p.warn };
                paint_squiggle(&text_painter, x0, x1, *row_y(i).end() - 2.0 * f.k, color);
            }
        }
        let long_limit = clip.right() - (PAD_RIGHT_PX * f.k).round();
        for i in visible.clone() {
            if gpos.x + rows[i].pos.x + rows[i].size.x <= long_limit {
                continue;
            }
            let rect = Rect::from_x_y_ranges((clip.right() - long_w)..=clip.right(), row_y(i));
            let fill = tint_of(i).map_or(p.panel, |(fill, _)| fill);
            text_painter.rect_filled(rect, 0.0, fill);
            let arrow = Rect::from_center_size(rect.center(), vec2(9.0, 9.0) * f.k);
            icons::paint(&text_painter, arrow, Icon::ArrowRight, p.disabled);
            let response = ui
                .interact(rect, ui.id().with(("mips_editor_long_line", i)), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("This line goes on to the right. Click to scroll to its end.");
            if response.clicked() {
                let end = rows[i].glyphs.len();
                self.pending_scroll = Some(PendingScroll { line: i, cols: Some(end..end + 1), center: false });
                ctx.request_repaint();
            }
        }

        // ---- the gutter
        let gutter_resp = ui.interact(gutter_rect, gutter_id(), Sense::click());
        let hover_row = gutter_resp.hover_pos().and_then(|pos| row_under(pos.y));
        let clicked_row = if gutter_resp.clicked() {
            gutter_resp.interact_pointer_pos().and_then(|pos| row_under(pos.y))
        } else {
            None
        };
        let painter = ui.painter_at(gutter_rect);
        painter.rect_filled(gutter_rect, 0, p.panel);
        let number_strong = FontId::new(f.style.font.size, text::family(&ctx, true, Weight::SemiBold));
        for i in visible.clone() {
            let line = i as u32 + 1;
            let y = row_y(i);
            let yc = (y.start() + y.end()) / 2.0;
            let tint = tint_of(i);
            if let Some((fill, bar)) = tint {
                painter.rect_filled(Rect::from_x_y_ranges(gutter_rect.x_range(), y.clone()), 0, fill);
                if bar {
                    let w = table::ROW_BAR_W * f.s;
                    painter.rect_filled(
                        Rect::from_x_y_ranges(gutter_rect.left()..=gutter_rect.left() + w, y),
                        0,
                        p.cur_bar,
                    );
                }
            }
            if let Some(mark) = gutter::mark_of(&f.markers, line, hover_row == Some(i)) {
                gutter::paint_mark(&painter, f.gutter.marker_center(gutter_rect.left(), yc), mark, f.k, p);
            }
            if f.gutter.numbers_w > 0.0 {
                let tone = match (caret_row == Some(i), tint.is_some()) {
                    (true, _) => NumberTone::Caret,
                    (false, true) => NumberTone::Tinted,
                    (false, false) => NumberTone::Plain,
                };
                let (color, strong) = gutter::number_color(tone, p);
                let font = if strong { number_strong.clone() } else { f.style.font.clone() };
                let x = f.gutter.number_right(gutter_rect.left());
                painter.text(pos2(x, yc), Align2::RIGHT_CENTER, gutter::number_text(line, rows.len()), font, color);
            }
        }
        if let Some(i) = clicked_row {
            cx.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, i as u32 + 1)));
        }
        if let Some(i) = hover_row {
            let line = i as u32 + 1;
            gutter_resp
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_ui_at_pointer(|ui| gutter::tooltip(ui, line, &f.markers, p));
        }

        // ---- pending scroll (go to line, find, follow PC, long lines)
        if let Some(ps) = self.pending_scroll.take()
            && ps.line < rows.len()
        {
            let (x0, x1) = match &ps.cols {
                Some(c) => (col_x(ps.line, c.start), col_x(ps.line, c.end) + (PAD_RIGHT_PX * f.k).round()),
                None => (gpos.x, gpos.x + 1.0),
            };
            // Include the gutter's width so the target is not hidden under it.
            let target = Rect::from_x_y_ranges((x0 - f.gutter.width)..=x1.max(x0 + 1.0), row_y(ps.line));
            if !clip.contains_rect(target) {
                ui.scroll_to_rect(target, if ps.center { Some(Align::Center) } else { None });
            }
        }

        // ---- the hover card (after the tooltip delay), Ctrl+click to definition, context menu
        let key = tooltip.as_ref().map(|(_, _, key)| key.clone());
        if key != self.chrome.hover_key {
            self.chrome.hover_key = key;
            self.chrome.hover_since = f.now;
        }
        if let Some((help, diags, (i, cols))) = &tooltip {
            let delay = f64::from(ui.style().interaction.tooltip_delay);
            let waited = f.now - self.chrome.hover_since;
            if waited >= delay {
                let x0 = col_x(*i, cols.start).max(text_left);
                let anchor = Rect::from_x_y_ranges(x0..=col_x(*i, cols.end).max(x0 + 1.0), row_y(*i));
                let pairs: Vec<(Severity, &str)> = diags.iter().map(|d| (d.severity, d.message.as_str())).collect();
                hover::card(ui, help, &pairs, anchor, f.pane);
            } else {
                ctx.request_repaint_after_secs((delay - waited) as f32);
            }
        }
        if output.response.clicked()
            && ctx.input(|i| i.modifiers.command)
            && let Some(line) = hovered_target.as_ref().and_then(help::HelpTarget::definition_line)
        {
            self.goto_line(&cx.doc.text, (line as usize).saturating_sub(1));
        }
        if output.response.response.secondary_clicked() {
            self.context = pointer_row_col.map(|(i, _)| ContextInfo {
                line: i as u32 + 1,
                target: hovered_target.clone(),
                selection: editor_selection(&ctx),
            });
        }
        let menu_w = crate::wb::metrics::text_w(ui, 240.0, false);
        menu::context_menu(&output.response.response, menu_w, |ui| self.context_menu(ui, cx, &f.markers, f.editable));

        // ---- the error popover: the error span the caret is in
        let caret = output.cursor_range.map(from_range).filter(|sel| has_focus && sel.is_empty());
        let caret_key = caret.map(|sel| (cx.doc.revision, sel.cursor));
        let target = caret_lc
            .filter(|_| caret.is_some())
            .and_then(|lc| popover_target(&f.markers, &rows[lc.row].text(), lc.row, lc.column.0, &f.names));
        if let Some(wait) = self.popover.update(f.now, caret_key, f.typed, target) {
            ctx.request_repaint_after_secs(wait as f32);
        }
        let anchor = self.popover.open().and_then(|t| {
            let i = (t.loc.line as usize).checked_sub(1).filter(|&i| i < rows.len())?;
            let x0 = col_x(i, t.span.start).max(text_left);
            Some(Rect::from_x_y_ranges(x0..=col_x(i, t.span.end).max(x0), row_y(i)))
        });
        BodyOut { anchor, caret_row }
    }

    /// The 0-based lines whose comments sit on a tint: the PC and error
    /// lines, the caret line, and lines with a search match.
    fn tinted_lines(&self, markers: &Markers, caret_line: Option<usize>, find_active: bool) -> BTreeSet<usize> {
        let mut set: BTreeSet<usize> = markers
            .diags
            .iter()
            .filter(|(_, d)| d.iter().any(|m| m.severity == Severity::Error))
            .map(|(&line, _)| (line as usize).saturating_sub(1))
            .collect();
        set.extend(markers.pc_line.map(|l| (l as usize).saturating_sub(1)));
        set.extend(caret_line);
        if find_active {
            set.extend(self.find.matches.iter().map(|m| m.line));
        }
        set
    }

    /// Apply a popover button.
    pub(super) fn popover_action(&mut self, ctx: &egui::Context, cx: &mut PanelCtx, action: PopoverAction) {
        match action {
            PopoverAction::Change(fix) => self.apply_fix(ctx, cx, &fix),
            PopoverAction::ShowInProblems(loc) => show_in_problems(cx, loc),
        }
    }

    /// Replace a fix's span with its suggestion, as one undo step.
    pub(super) fn apply_fix(&mut self, ctx: &egui::Context, cx: &mut PanelCtx, fix: &QuickFix) {
        if cx.run.running {
            let now = ctx.input(|i| i.time);
            self.set_notice(LOCKED_HINT, now);
            return;
        }
        let op =
            edits::TextEditOp { line: fix.loc.line, chars: fix.chars.clone(), replacement: fix.replacement.clone() };
        if let Some(sel) = edits::apply_edits(ctx, cx.doc, &[op]) {
            self.reveal_caret(&cx.doc.text, sel);
        }
        self.focus_editor = true;
    }

    /// Carry out a choice of the start chooser.
    pub(super) fn start_action(&mut self, ctx: &egui::Context, cx: &mut PanelCtx, action: StartAction) {
        match action {
            StartAction::Blank => {
                let template = crate::files::NEW_FILE_TEMPLATE;
                // The caret goes to the "# Your code goes here." line, after main:.
                let at = template.find("# Your code").map_or(0, |b| ops::byte_to_char(template, b));
                super::edits::replace_text(ctx, cx.doc, template.to_string(), Selection::caret(at));
                self.reveal_caret(&cx.doc.text, Selection::caret(at));
                self.focus_editor = true;
            }
            StartAction::Open => cx.act(Action::OpenFile),
            StartAction::Examples => cx.act(Action::Focus(Tab::Examples)),
            StartAction::OpenRecent(path) => cx.act(Action::OpenPath(path)),
            StartAction::Remove(path) => cx.settings.recent_files.retain(|p| *p != path),
        }
    }

    /// The context menu of the code (WA §3.3.10), in the kit's menu rows.
    pub(super) fn context_menu(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, markers: &Markers, editable: bool) {
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        let info = self.context.clone();
        if let Some(info) = &info {
            let range = ops::line_range(&cx.doc.text, (info.line as usize).saturating_sub(1));
            let code = cx.doc.text.get(range).unwrap_or("").trim();
            menu::title(ui, &format!("line {}  {code}", info.line));
            let toggle = format!("Toggle breakpoint on line {}", info.line);
            let tip = "Pause execution before this line runs (you can also click its line number)";
            if menu::item(ui, MenuItem::new(&toggle).tooltip(tip)).clicked() {
                cx.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, info.line)));
                ui.close();
            }
            if let Some(target) = &info.target {
                if let Some(r) = target.reference() {
                    let label = format!("Look up {} in Reference", target.display_name());
                    if menu::item(ui, MenuItem::new(&label)).clicked() {
                        cx.act(Action::ShowReference(r));
                        ui.close();
                    }
                }
                if let Some(def) = target.definition_line() {
                    let label = format!("Go to definition of {} (line {def})", target.display_name());
                    if menu::item(ui, MenuItem::new(&label)).clicked() {
                        self.goto_line(&cx.doc.text, (def as usize).saturating_sub(1));
                        ui.close();
                    }
                }
            }
            if markers.diags.contains_key(&info.line) {
                if let Some(fix) = markers.fix_on(info.line).cloned() {
                    let label = format!("Quick fix: change to {}", fix.replacement);
                    let item = MenuItem::new(&label).enabled(editable).disabled_tooltip(LOCKED_HINT);
                    if menu::item(ui, item).clicked() {
                        self.apply_fix(&ctx, cx, &fix);
                        ui.close();
                    }
                }
                if menu::item(ui, MenuItem::new("Show in Problems")).clicked() {
                    show_in_problems(cx, SourceLoc::new(0, info.line));
                    ui.close();
                }
            }
            menu::rule(ui);
        }
        let selection = info.as_ref().and_then(|i| i.selection);
        let comment = MenuItem::new("Toggle comment").key("Ctrl+/").enabled(editable).disabled_tooltip(LOCKED_HINT);
        if menu::item(ui, comment).clicked() {
            self.toggle_comment_with(&ctx, cx, selection.unwrap_or_default(), now);
            ui.close();
        }
        if menu::item(ui, MenuItem::new("Find…").key("Ctrl+F")).clicked() {
            self.open_find(&cx.doc.text, selection, false);
            ui.close();
        }
        if menu::item(ui, MenuItem::new("Replace…").key("Ctrl+H")).clicked() {
            self.open_find(&cx.doc.text, selection, true);
            ui.close();
        }
        if menu::item(ui, MenuItem::new("Go to line…").key("Ctrl+G")).clicked() {
            self.request(super::EditorRequest::GotoLine);
            ui.close();
        }
    }
}

/// Focus the Problems tab on a line.
fn show_in_problems(cx: &mut PanelCtx, loc: SourceLoc) {
    cx.nav.problems_focus = Some(loc);
    cx.act(Action::Focus(Tab::Problems));
}

/// The error whose span holds the caret at 0-based `row`, character `col`
/// of `line_text` (the span's end counts: the caret often sits just after
/// the word), with its quick fix and where the suggested label is defined.
pub(super) fn popover_target(
    markers: &Markers,
    line_text: &str,
    row: usize,
    col: usize,
    names: &DocNames,
) -> Option<Target> {
    let line = row as u32 + 1;
    let d = markers.diags.get(&line)?.iter().find(|d| {
        let span = ops::diagnostic_span(line_text, d.column);
        d.severity == Severity::Error && span.start <= col && col <= span.end
    })?;
    let defined_on = d.fix.as_ref().and_then(|f| names.labels.get(&f.replacement).copied());
    Some(Target {
        loc: SourceLoc::new(0, line),
        span: ops::diagnostic_span(line_text, d.column),
        message: d.message.clone(),
        fix: d.fix.clone(),
        defined_on,
    })
}

/// A keyboard command the editor implements itself instead of the plain `TextEdit`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum EditCmd {
    Newline,
    Indent,
    Unindent,
    ToggleComment,
    /// Typed or pasted text that arrived before one of the commands above in
    /// the same frame (applied by us to keep the order of keystrokes).
    Insert(String),
}

/// Classify a key event as one of the editor's own commands.
fn edit_command(event: &egui::Event) -> Option<EditCmd> {
    let egui::Event::Key { key, pressed: true, modifiers, .. } = event else { return None };
    let plain = !modifiers.ctrl && !modifiers.command && !modifiers.alt && !modifiers.mac_cmd;
    match key {
        Key::Enter if plain => Some(EditCmd::Newline),
        Key::Tab if plain && modifiers.shift => Some(EditCmd::Unindent),
        Key::Tab if plain => Some(EditCmd::Indent),
        Key::Slash if modifiers.command && !modifiers.alt => Some(EditCmd::ToggleComment),
        _ => None,
    }
}

/// Remove the events the editor handles itself from this frame's input (plus
/// any typed text before them, so keystrokes stay in order).
fn take_edit_commands(ui: &egui::Ui) -> Vec<EditCmd> {
    ui.input_mut(|input| {
        let Some(last) = input.events.iter().rposition(|e| edit_command(e).is_some()) else {
            return Vec::new();
        };
        let mut cmds = Vec::new();
        for (idx, event) in std::mem::take(&mut input.events).into_iter().enumerate() {
            if idx <= last {
                if let Some(cmd) = edit_command(&event) {
                    cmds.push(cmd);
                    continue;
                }
                match &event {
                    egui::Event::Text(t) | egui::Event::Paste(t) if !t.is_empty() && t != "\n" && t != "\r" => {
                        cmds.push(EditCmd::Insert(t.clone()));
                        continue;
                    }
                    _ => {}
                }
            }
            input.events.push(event);
        }
        cmds
    })
}

/// Apply the editor's own keyboard commands to the document and the cursor;
/// returns the new selection.
fn run_edit_commands(ctx: &egui::Context, doc: &mut Document, cmds: Vec<EditCmd>, tab_width: usize) -> Selection {
    let mut state = TextEditState::load(ctx, text_id()).unwrap_or_default();
    let old_range = state.cursor.char_range().unwrap_or_default();
    let mut sel = from_range(old_range);
    // Block operations get their own undo step; typing-like ones (Enter, Tab at
    // the caret) are grouped by the TextEdit's normal undo timing.
    let block = cmds
        .iter()
        .any(|c| *c == EditCmd::ToggleComment || (matches!(c, EditCmd::Indent | EditCmd::Unindent) && !sel.is_empty()));
    let before = doc.text.clone();
    let mut undoer = block.then(|| state.undoer());
    if let Some(u) = &mut undoer {
        u.add_undo(&(old_range, before.clone()));
    }
    for cmd in cmds {
        sel = match cmd {
            EditCmd::Newline => ops::insert_newline(&mut doc.text, sel, tab_width),
            EditCmd::Indent => ops::indent(&mut doc.text, sel, tab_width),
            EditCmd::Unindent => ops::unindent(&mut doc.text, sel, tab_width),
            EditCmd::ToggleComment => ops::toggle_comment(&mut doc.text, sel),
            EditCmd::Insert(s) => ops::insert_text(&mut doc.text, sel, &s),
        };
    }
    let range = to_range(sel);
    if let Some(mut u) = undoer {
        u.add_undo(&(range, doc.text.clone()));
        state.set_undoer(u);
    }
    state.cursor.set_char_range(Some(range));
    state.store(ctx, text_id());
    if doc.text != before {
        doc.mark_edited();
    }
    sel
}

/// Index of the galley row containing galley-relative `y`.
fn row_at(galley: &Galley, y: f32) -> Option<usize> {
    let i = galley.rows.partition_point(|r| r.max_y() <= y);
    galley.rows.get(i).filter(|r| r.min_y() <= y).map(|_| i)
}

/// A zig-zag underline from `x0` to `x1` around height `y`.
fn paint_squiggle(painter: &egui::Painter, x0: f32, x1: f32, y: f32, color: Color32) {
    const AMPLITUDE: f32 = 1.5;
    const STEP: f32 = 3.0;
    let mut points = Vec::new();
    let mut x = x0;
    let mut up = true;
    while x < x1 {
        points.push(pos2(x, if up { y - AMPLITUDE } else { y + AMPLITUDE }));
        x += STEP;
        up = !up;
    }
    points.push(pos2(x1, if up { y - AMPLITUDE } else { y + AMPLITUDE }));
    if points.len() >= 2 {
        painter.add(Shape::line(points, Stroke::new(1.0, color)));
    }
}
