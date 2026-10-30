//! Run Stack tab (RB §7): the words from `$sp` upward, grouped into call
//! frames.
//!
//! The rows come from `stack/rows.rs` (owner frames from the core's call
//! stack, saved-slot meanings from a prologue scan, the access at PC,
//! folding of repeated frames, a misaligned `$sp`), with the frame naming
//! and code scans in `stack/frames.rs`. The panel draws, top to bottom: the
//! runaway banner (≥ 1,000 frames, ≥ 95 % identical, "Show the base case"),
//! the note with the "free space below $sp" checkbox, the table `70 offset |
//! 92 address | 92 word | 1fr meaning` (no header), the shared edit card
//! (`memory::edit`) and the footer. Words edit like Memory's; a frame's
//! first row goes to its call site; a fold row opens and closes; PageUp /
//! PageDown page. While the program runs live, the rows are a snapshot
//! refreshed with `RunView::snapshot_gen`.

pub mod frames;
pub mod rows;

use super::memory::edit::PAUSE_TO_EDIT;
use super::memory::format_label;
use super::memory::model::{labels_in_range, offset_label, right_aligned, word_cell_chars, word_cell_text};
use super::memory::table::{
    CellState, Cells, FrameData, MenuExtras, Metrics, UniformRows, WordCell, live_badge, paint_cell, paint_cell_text,
    virtual_table_rows, word_cell_interact,
};
use super::memory::view_range;
use super::{Action, BadgeMark, PanelCtx, TabBadge};
use crate::theme::{self, Palette};
use crate::wb::banner::notice_tail;
use crate::wb::button::checkbox16;
use crate::wb::metrics::text_w;
use crate::wb::table::{RowState, dashed_rule, row_ink};
use crate::wb::text::{self, Weight};
use crate::wb::{Role, TypeRole, metrics};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{self, Align, Color32, CursorIcon, Layout, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use frames::last_sp_adjust;
use mips_core::isa::registers::{FP, SP};
use mips_core::layout::{SP_INIT, Segment};
use rows::{Owner, Row, RowKind, Runaway, StackInput, StackModel};

pub use rows::{BELOW_WORDS, MAX_FRAME_BYTES};

/// The note above the table (RB §7.1).
pub const NOTE: &str = "Words from $sp upward, grouped into call frames";
/// The note when some frames fold.
pub const NOTE_FOLDED: &str = "Newest frames first · repeated frames fold";
/// Characters the meaning column keeps before the fixed columns shrink.
pub const MEANING_MIN_CHARS: f32 = 30.0;

/// The tooltip of the shaded `$fp` frame (no call frames).
pub const FP_FRAME_TIP: &str = "Shaded rows are the current frame: from $sp up to (not including) $fp.";

/// Without a program.
pub const EMPTY: &str = "Assemble and run the program to see its stack.";

/// What the cached rows were built from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ModelKey {
    snapshot: u64,
    /// `None` while live: the snapshot alone decides.
    state: Option<(u32, u32, u32, usize, u64, bool)>,
    below: bool,
    /// Hash of the open folds (a fold closed and another opened in the
    /// same frame still rebuilds).
    expanded: u64,
}

/// The Stack tab of the Run dock.
#[derive(Default)]
pub struct StackPanel {
    /// Row to scroll to the top next frame.
    scroll_to_row: Option<usize>,
    /// First visible row last frame.
    top_row: usize,
    /// Fully visible rows last frame.
    visible_rows: usize,
    /// Also list a few free words below `$sp`.
    below: bool,
    /// The pointer was over the table last frame (for PageUp/PageDown keys).
    hovered: bool,
    /// Selection, edit and refused edit.
    cells: Cells,
    /// Height of the edit card last frame.
    card_h: f32,
    /// Folds the user opened: (first folded frame, its entry).
    expanded: Vec<(usize, u32)>,
    /// The rows and what they were built from.
    model: Option<StackModel>,
    key: Option<ModelKey>,
    /// Where the tab was drawn last (the shots crop the dock from the app).
    #[cfg(test)]
    shown: Option<Rect>,
}

impl std::fmt::Debug for StackPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StackPanel").field("below", &self.below).finish_non_exhaustive()
    }
}

/// Column positions (x offset, width) of the Stack table.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StackCols {
    pub offset: (f32, f32),
    pub addr: (f32, f32),
    pub word: (f32, f32),
    pub meaning: (f32, f32),
    pub width: f32,
}

/// `70 offset | 92 address | 92 word | 1fr meaning` in `avail` points (the
/// board px through `px`); the word column widens for long formats. On
/// narrow docks, where the meaning would get fewer than [`MEANING_MIN_CHARS`],
/// the fixed columns shrink to their text; below that the table scrolls
/// sideways.
pub fn stack_cols(px: impl Fn(f32) -> f32, word_chars: usize, cw: f32, avail: f32) -> StackCols {
    let natural_word = (word_chars as f32 + 1.5) * cw;
    let board = [px(70.0), px(92.0), px(92.0).max(natural_word)];
    let fixed = if avail - board.iter().sum::<f32>() >= MEANING_MIN_CHARS * cw {
        board
    } else {
        // The word's outline reaches 0.4 ch past its column: keep a gap.
        [7.5 * cw, 9.5 * cw, natural_word + cw]
    };
    let offset = (0.0, fixed[0]);
    let addr = (offset.1, fixed[1]);
    let word = (addr.0 + addr.1, fixed[2]);
    let x = word.0 + word.1;
    let width = avail.max(x + 12.0 * cw);
    StackCols { offset, addr, word, meaning: (x, width - x), width }
}

fn sub(row: Rect, (x, w): (f32, f32)) -> Rect {
    Rect::from_min_size(pos2(row.left() + x, row.top()), vec2(w, row.height()))
}

/// The offset column's colour: `hi_ink`, 600 (`label` on Phosphor, whose
/// `hi_ink` is the dark ink of its inverted highlight).
fn offset_color(p: &Palette, hot: bool) -> Color32 {
    if p.is_phosphor() && !hot { p.label } else { p.hi_ink }
}

impl StackPanel {
    pub fn new() -> Self {
        Self { scroll_to_row: Some(0), visible_rows: 16, ..Self::default() }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let target = cx.nav.stack_addr.take();
        let s = metrics(ui).s;
        let outer = ui.available_rect_before_wrap();
        #[cfg(test)]
        {
            self.shown = Some(outer);
        }
        let inner = outer.shrink2(vec2(12.0 * s, 8.0 * s));
        ui.scope_builder(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)), |ui| {
            ui.spacing_mut().item_spacing = vec2(6.0 * s, 6.0 * s);
            if cx.machine.program.is_none() {
                let muted = theme::palette(ui).muted;
                text::label_with_glyphs(ui, TypeRole::Ui, EMPTY, muted);
                return;
            }
            ui.push_id("stack", |ui| self.body(ui, cx, target));
        });
        self.keyboard_paging(ui);
    }

    /// The rows for the machine's state, rebuilt when it changed (while
    /// live: once per snapshot).
    fn update_model(&mut self, cx: &PanelCtx) {
        let frames = cx.machine.call_stack();
        self.expanded.retain(|&(i, entry)| frames.get(i).is_some_and(|f| f.entry == entry));
        let cpu = &cx.machine.cpu;
        let state = (!cx.run_view.live).then(|| {
            let halted = matches!(cx.machine.status, mips_core::Status::Halted(_));
            (cpu.reg(SP), cpu.reg(FP), cpu.pc, frames.len(), cx.machine.mem.generation(), halted)
        });
        let expanded = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.expanded.hash(&mut h);
            h.finish()
        };
        let key = ModelKey { snapshot: cx.run_view.snapshot_gen, state, below: self.below, expanded };
        if self.key != Some(key) || self.model.is_none() {
            let input = StackInput::of(cx.machine, self.below, &self.expanded);
            self.model = Some(StackModel::build(&input));
            self.key = Some(key);
        }
    }

    /// Open the fold that hides `addr`; returns whether one did.
    fn unfold(&mut self, addr: u32) -> bool {
        let Some(model) = self.model.as_ref() else { return false };
        let Some(fold) = model.folded_at(addr) else { return false };
        self.expanded.push((fold.first, model.frames()[fold.first].entry));
        true
    }

    fn body(&mut self, ui: &mut Ui, cx: &mut PanelCtx, target: Option<u32>) {
        self.update_model(cx);
        if let Some(addr) = target {
            // "Show in Stack": the word's row (its frames unfolded), two rows of context.
            if self.unfold(addr) {
                self.update_model(cx);
            }
            if let Some(row) = self.model.as_ref().and_then(|m| m.row_of(addr)) {
                self.scroll_to_row = Some(row.saturating_sub(2));
            }
            self.cells.selected = Some(addr);
        }
        let model = self.model.take().expect("built above");
        let p = theme::palette(ui);

        if let Some(r) = &model.runaway
            && runaway_banner(ui, r)
            && let Some(loc) = r.target()
        {
            cx.act(Action::GotoSource(loc));
        }
        self.note_row(ui, &model, &p);
        if self.cells.notice_showing(ui) {
            notice_tail(ui, Role::Error, PAUSE_TO_EDIT, "F6 pauses");
        }

        let had = self.cells.begin_table(cx);
        let fd = FrameData::with_metrics(ui, cx, Metrics::of(ui, TypeRole::Values));
        let gap = ui.spacing().item_spacing.y;
        let footer_h = text::row_height(ui, TypeRole::Caption);
        let card = if self.cells.edit.is_some() { self.card_h + gap } else { 0.0 };
        let table_h = (ui.available_height() - footer_h - gap - card).max(fd.m.row_h * 3.0);
        let width = ui.available_width();
        let cols = stack_cols(|px| text_w(ui, px, true), word_cell_chars(fd.fmt), fd.m.cw, width);
        let scroll = self.scroll_to_row.take();
        let geometry = UniformRows { rows: model.rows.len(), h: fd.m.row_h };
        let mut clicked: Option<RowClick> = None;
        let out = ui
            .allocate_ui_with_layout(vec2(width, table_h), Layout::top_down(Align::Min), |ui| {
                ui.set_min_size(vec2(width, table_h));
                virtual_table_rows(
                    ui,
                    "stack_rows",
                    &geometry,
                    0.0,
                    cols.width,
                    scroll,
                    |ui, r, rect| {
                        if let Some(c) = self.draw_row(ui, cx, &fd, &model, &cols, r, rect) {
                            clicked = Some(c);
                        }
                    },
                    |_, _| {},
                )
            })
            .inner;
        self.cells.end_table(had);
        self.top_row = out.top_row;
        self.visible_rows = out.visible_rows;
        self.hovered = out.hovered;
        let shown = &model.rows[out.top_row.min(model.rows.len().saturating_sub(1))..];
        if let Some(first) = shown.first() {
            let end = shown.get(out.visible_rows.min(shown.len()) - 1).map_or(first.addr, |r| r.addr);
            cx.nav.memory_view = Some(view_range(first.addr & !3, u64::from(end.saturating_sub(first.addr & !3)) + 4));
        }
        if let Some(addr) = self.cells.follow.take() {
            cx.act(Action::ShowInMemory(addr));
        }
        match clicked {
            Some(RowClick::Fold(first, entry)) => {
                match self.expanded.iter().position(|&e| e == (first, entry)) {
                    Some(i) => {
                        self.expanded.remove(i);
                    }
                    None => self.expanded.push((first, entry)),
                }
                ui.ctx().request_repaint();
            }
            Some(RowClick::CallSite(k)) => {
                if let Some(loc) = model.call_site(k) {
                    cx.act(Action::GotoSource(loc));
                }
            }
            None => {}
        }

        let place = self.cells.edit.as_ref().map(|e| {
            let off = offset_label("$sp", e.key.addr(), model.sp & !3);
            format!("{off} · {}", format_label(ui.ctx(), cx.settings.mem_format))
        });
        if let Some(place) = place
            && let Some(h) = self.cells.card(ui, cx, &place)
            && (h - self.card_h).abs() > 0.5
        {
            self.card_h = h;
            ui.ctx().request_repaint();
        }

        let adjust = if model.misaligned {
            last_sp_adjust(cx.machine.program.as_deref(), cx.machine.trace.iter().rev())
        } else {
            None
        };
        footer(ui, &model.footer(cx.run_view.live, adjust), footer_h);
        self.model = Some(model);
    }

    /// The note and the "free space below $sp" checkbox.
    fn note_row(&mut self, ui: &mut Ui, model: &StackModel, p: &Palette) {
        let h = text::row_height(ui, TypeRole::Ui).max(16.0 * metrics(ui).s);
        ui.allocate_ui_with_layout(vec2(ui.available_width(), h), Layout::left_to_right(Align::Center), |ui| {
            let note = if model.folds { NOTE_FOLDED } else { NOTE };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let toggle = checkbox16(ui, &mut self.below, "free space below $sp").on_hover_text(format!(
                    "Also list the {BELOW_WORDS} words just below $sp - where the next push will go."
                ));
                if toggle.changed() {
                    self.scroll_to_row = Some(0);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let room = ui.available_width().max(1.0);
                    let laid = text::glyph_text(ui, TypeRole::Ui, note, p.muted, TextWrapping::truncate_at_width(room));
                    let (rect, _) = ui.allocate_exact_size(laid.size(), Sense::hover());
                    laid.paint(ui.painter(), rect.min, p.muted);
                });
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_row(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelCtx,
        fd: &FrameData,
        model: &StackModel,
        cols: &StackCols,
        r: usize,
        rect: Rect,
    ) -> Option<RowClick> {
        let row = model.rows[r];
        let p = &fd.pal;
        let painter = ui.painter().clone();
        let state = if row.hot { RowState::Hot } else { RowState::Normal };
        let ink = row_ink(state, p);
        if row.hot {
            painter.rect_filled(rect, 0.0, p.hi_bg);
        } else if row.owner == Owner::FpFrame {
            // Without call frames, the `$fp` frame is shaded (RB §7.2).
            painter.rect_filled(rect, 0.0, p.raised);
        }
        if row.is_fold() {
            painter.rect_filled(rect, 0.0, p.canvas);
            dashed_rule(&painter, rect.top() + 0.5, rect.x_range(), p.border);
        }
        if row.frame_top {
            painter.hline(rect.x_range(), rect.top() + 1.0, Stroke::new(2.0, p.ink));
        }

        // Offset and address.
        if let Some(off) = model.offset_text(&row) {
            let color = if row.owner == Owner::Free { p.muted } else { offset_color(p, row.hot) };
            let font = text::font_weighted(ui, TypeRole::Values, Weight::SemiBold);
            paint_cell_text(&painter, sub(rect, cols.offset), &off, &font, ink.unwrap_or(color), false);
        }
        if !row.is_fold() {
            let addr = format!("{:08x}", row.addr);
            paint_cell_text(&painter, sub(rect, cols.addr), &addr, &fd.m.font, ink.unwrap_or(p.muted), false);
        }

        // The word.
        let mut editor = None;
        match row.kind {
            RowKind::Word { value: Some(value), .. } => {
                editor = self.word_cell(ui, cx, fd, model, &row, value, sub(rect, cols.word), ink);
            }
            RowKind::Word { value: None, .. } => {
                let cell = sub(rect, cols.word);
                crate::panels::memory::table::paint_glyph_text(
                    ui,
                    &painter,
                    cell,
                    "—",
                    &fd.m.font,
                    ink.unwrap_or(p.ink),
                );
            }
            RowKind::Fold(_) => {}
        }

        // The meaning (Sans 12, cut with "…").
        let meaning = model.meaning(&row);
        let color = if row.is_fold() {
            p.accent
        } else if row.owner == Owner::Free {
            p.muted
        } else if row.dim {
            if row.hot { p.muted } else { p.faint }
        } else {
            p.ink
        };
        let color = if row.is_fold() { color } else { ink.unwrap_or(color) };
        let area = sub(rect, cols.meaning);
        let laid = text::glyph_text(ui, TypeRole::Ui, &meaning, color, TextWrapping::truncate_at_width(area.width()));
        let cut = laid.galley.elided;
        laid.paint(
            &painter.with_clip_rect(area.intersect(painter.clip_rect())),
            pos2(area.left(), area.center().y - laid.size().y / 2.0),
            color,
        );

        // Clicks and tooltips outside the word cell.
        let mut click = None;
        let frame = match row.owner {
            Owner::Frame(k) => Some(k),
            _ => None,
        };
        let clickable = row.is_fold() || (row.frame_top && frame.is_some() && !row.is_fold());
        let zones = [sub(rect, (cols.offset.0, cols.addr.0 + cols.addr.1)), area];
        for (i, zone) in zones.into_iter().enumerate() {
            let sense = if clickable { Sense::click() } else { Sense::hover() };
            let resp = ui.interact(zone, ui.id().with(("stack_row", r, i)), sense);
            let resp = if clickable { resp.on_hover_cursor(CursorIcon::PointingHand) } else { resp };
            let resp = resp.on_hover_ui(|ui| {
                ui.set_max_width(420.0);
                if cut || i == 1 {
                    ui.label(&meaning);
                }
                ui.label(format!("Offset from $sp: {}.", model.exact_offset(&row)));
                match row.kind {
                    RowKind::Fold(f) => {
                        let what = if f.expanded { "hide them again" } else { "list their words" };
                        ui.label(format!("Click to {what}."));
                    }
                    _ => {
                        if row.owner == Owner::FpFrame {
                            ui.label(FP_FRAME_TIP);
                        }
                        if let Some(k) = frame {
                            for line in model.frame_details(k) {
                                ui.label(line);
                            }
                            if row.frame_top && model.call_site(k).is_some() {
                                ui.label("Click to show the call in the source.");
                            }
                        }
                    }
                }
            });
            if resp.clicked() {
                click = match row.kind {
                    RowKind::Fold(f) => Some(RowClick::Fold(f.first, model.frames()[f.first].entry)),
                    _ => frame.map(RowClick::CallSite),
                };
            }
        }

        if let Some(edit_rect) = editor {
            self.cells.show_field(ui, edit_rect);
        }
        click
    }

    /// A word cell: its states, text and the shared word behaviour (tooltip,
    /// select, edit, menu with "Show in Memory"). Returns where the editor
    /// goes while this word is edited.
    #[allow(clippy::too_many_arguments)]
    fn word_cell(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelCtx,
        fd: &FrameData,
        model: &StackModel,
        row: &Row,
        value: u32,
        cell: Rect,
        ink: Option<Color32>,
    ) -> Option<Rect> {
        let addr = row.addr;
        let key = super::memory::edit::MemEditKey::Word(addr);
        let outline = cell.expand2(vec2(fd.m.cw * 0.4, 0.0));
        if self.cells.edit.as_ref().is_some_and(|e| e.key == key) {
            let width = outline.width().max(fd.m.cw * 10.0);
            return Some(Rect::from_min_size(outline.min, vec2(width, outline.height())));
        }
        let written = (0..4).any(|k| fd.written(addr.wrapping_add(k)));
        // BadVAddr is the row's marker here (RB §7.5), not a cell outline.
        let st = CellState {
            written,
            pc: false,
            selected: self.cells.selected.is_some_and(|s| s & !3 == addr),
            bad: false,
            blocked: self.cells.blocked_key(fd.now) == Some(key),
            label: !labels_in_range(fd.symbols(), addr, u64::from(addr) + 4).is_empty(),
            zero: value == 0,
        };
        let painter = ui.painter().clone();
        let look = paint_cell(&painter, fd, outline, &st);
        let color = if written || st.bad { look.text } else { ink.unwrap_or(look.text) };
        let text = word_cell_text(value, fd.fmt);
        paint_cell_text(&painter, cell, &text, &look.font, color, right_aligned(fd.fmt));

        let mut extra = vec![format!("Offset from $sp: {}.", model.exact_offset(row))];
        let fp = fd.cpu.reg(FP);
        if Segment::of(fp) == Segment::Stack && addr.abs_diff(fp & !3) <= 256 {
            extra.push(format!("Offset from $fp: {}.", offset_label("$fp", addr, fp & !3)));
        }
        if row.owner == Owner::Free {
            extra.push("Below $sp: free space - not part of any frame yet.".to_string());
        }
        if addr == SP_INIT {
            extra.push("The initial stack pointer: the stack grows down from here.".to_string());
        }
        let w = WordCell { addr, value, written, right: right_aligned(fd.fmt) };
        let extras = MenuExtras { show_in_memory: true };
        word_cell_interact(&mut self.cells, ui, cx, fd, &painter, outline, w, &extra, extras);
        None
    }

    /// Move one screen up (`-1`) or down (`1`).
    fn page(&mut self, pages: i64) {
        let rows = self.visible_rows.max(1);
        let target = self.top_row as i64 + pages * rows as i64;
        self.scroll_to_row = Some(target.max(0) as usize);
    }

    fn keyboard_paging(&mut self, ui: &mut Ui) {
        if !self.hovered || ui.ctx().text_edit_focused() {
            return;
        }
        let (up, down) = ui.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::PageUp),
                i.consume_key(egui::Modifiers::NONE, egui::Key::PageDown),
            )
        });
        if up {
            self.page(-1);
        }
        if down {
            self.page(1);
        }
    }

    /// The tab's badge: "Stack ▲" (label colour) while the runaway banner
    /// shows (RB §2.2).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let program = cx.machine.program.as_deref();
        rows::runaway(cx.machine.call_stack(), program, cx.machine.cpu.reg(SP))
            .map(|_| TabBadge { text: None, mark: Some(BadgeMark::WarnTriangle) })
    }

    /// "● live snapshot" in the tab bar while the program runs live (RB §2.3).
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        if cx.run_view.live {
            live_badge(ui);
        }
    }
}

/// A click on a row outside its word cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowClick {
    /// Open or close the fold of these frames.
    Fold(usize, u32),
    /// Show where frame `k` was called.
    CallSite(usize),
}

/// The runaway banner (RB §7.4): `hi_bg`, a 4 px `label` bar, `hi_ink`
/// 12/17 text, a bold lead-in and the underlined "Show the base case" link.
/// Returns whether the link was clicked.
fn runaway_banner(ui: &mut Ui, r: &Runaway) -> bool {
    let p = theme::palette(ui);
    let c = Role::Hi.colors(&p);
    let s = metrics(ui).s;
    let pad = vec2(10.0, 5.0) * s;
    let bar = 4.0 * s;
    let width = ui.available_width();
    let line = 17.0 / 12.0 * text::font(ui, TypeRole::Ui).size;
    let with_line = |mut f: TextFormat| {
        f.line_height = Some(line);
        f
    };
    let bold = with_line(text::format_with(text::font_weighted(ui, TypeRole::Ui, Weight::Bold), TypeRole::Ui, c.ink));
    let body = with_line(text::format(ui, TypeRole::Ui, c.ink));
    let mut link = body.clone();
    link.underline = Stroke::new(1.0, c.ink);
    let text = format!(" {} ", r.text());
    let link_text = r.link();
    let runs = [(Runaway::TITLE, bold), (text.as_str(), body), (link_text.as_str(), link)];
    let laid = text::layout_glyphs(ui.ctx(), &runs, TextWrapping::wrap_at_width((width - bar - 2.0 * pad.x).max(1.0)));
    let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 2.0 * pad.y), Sense::hover());
    let origin = pos2(rect.left() + bar + pad.x, rect.top() + pad.y);
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 0.0, c.bg);
        ui.painter().rect_filled(Rect::from_min_max(rect.min, pos2(rect.left() + bar, rect.bottom())), 0.0, c.line);
        laid.paint(ui.painter(), origin, c.ink);
    }
    // The link's rect: its glyphs at the end of the text.
    let first = Runaway::TITLE.chars().count() + text.chars().count();
    let mut link_rect = Rect::NOTHING;
    let mut index = 0usize;
    for placed in &laid.galley.rows {
        for glyph in &placed.row.glyphs {
            if index >= first {
                let x = placed.pos.x + glyph.pos.x;
                let r = Rect::from_min_max(
                    pos2(x, placed.pos.y),
                    pos2(x + glyph.advance_width, placed.pos.y + placed.row.size.y),
                );
                link_rect = link_rect.union(r);
            }
            index += 1;
        }
        if placed.ends_with_newline {
            index += 1;
        }
    }
    if !link_rect.is_positive() {
        return false;
    }
    let resp = ui.interact(link_rect.translate(origin.to_vec2()), ui.id().with("runaway_link"), Sense::click());
    let tip = match (r.base_case, r.entry_loc) {
        (Some(loc), _) => format!("Line {}: the first test in {}, where the recursion should stop.", loc.line, r.name),
        (None, Some(loc)) => format!("Line {}: where {} starts.", loc.line, r.name),
        (None, None) => "The function's source is not known.".to_string(),
    };
    resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip).clicked()
}

/// The footer: one Caption line at the bottom, `muted`, cut with "…" (the
/// whole text in the tooltip).
fn footer(ui: &mut Ui, text_s: &str, height: f32) {
    let p = theme::palette(ui);
    let area = ui.max_rect();
    let rect = Rect::from_min_max(pos2(area.left(), area.bottom() - height), area.max);
    let laid = text::glyph_text(ui, TypeRole::Caption, text_s, p.muted, TextWrapping::truncate_at_width(rect.width()));
    let cut = laid.galley.elided;
    laid.paint(ui.painter(), pos2(rect.left(), rect.center().y - laid.size().y / 2.0), p.muted);
    let resp = ui.interact(rect, ui.id().with("stack_footer"), Sense::hover());
    if cut {
        resp.on_hover_text(text_s);
    }
}

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;
