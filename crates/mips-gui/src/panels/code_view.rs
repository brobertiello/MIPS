//! Run stage CODE view (RC §3): the program's source as it runs — the line
//! about to execute, what every line did the last time it ran, the story of
//! the run in a crumb and a banner, breakpoints in the gutter.
//!
//! Top to bottom: a header (CODE, the crumb, `click the gutter for a
//! breakpoint · Edit source`), at most one story banner (plus a warning when
//! a file's text could not be captured), and the rows of one source file,
//! virtualised and painted by hand ([`paint`]). The rows come from the source
//! snapshot taken at assembly ([`lines`]); their kinds and hints from the run
//! story and the hint engine ([`story`], [`hints`], R-STORY).
//!
//! The view follows the focus line ([`story::focus_line`]) after every stop,
//! keeping 3 rows of context, and at snapshot rate while running; the user may
//! scroll freely in between. `ShowInText` (while the Run stage is shown), the
//! banner's `Show line` actions and [`CodeViewPanel::select_loc`] reveal a
//! line: centred and flashed with the accent for 1.5 s.

pub mod hints;
pub mod lines;
pub mod paint;
pub mod story;
#[cfg(test)]
mod tests;
#[cfg(test)]
pub mod ui_tests;

use self::hints::HintEngine;
use self::lines::{CodeLine, FileLines, LineModel};
use self::paint::{Columns, Dot, RowCache, RowLook};
use self::story::{BannerSpec, RowKind, StoryCtx};
use super::text_segment::{NOT_RUN_YET, RUN_TO_OFF, RUN_TO_TIP, empty_state};
use super::{Action, PanelCtx, RefTarget, Tab, TabBadge};
use crate::run_state::{BackRefusal, LastStop, Phase};
use crate::theme::palette;
use crate::wb::menu::{self, MenuItem};
use crate::wb::text::{self, GlyphText};
use crate::wb::{Role, TypeRole, metrics};
use crate::workbench::Stage;
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{self, Color32, CursorIcon, Rect, Sense, Stroke, Ui, UiBuilder, pos2, vec2};
use mips_core::isa::{self, DisasmOptions};
use mips_core::{Machine, Preview, Program, SourceLoc, Status};
use std::mem::Discriminant;
use std::sync::Arc;

/// How long a revealed row flashes (s), as in the Listing.
pub const FLASH_SECONDS: f64 = 1.5;
/// Rows kept in view above and below the focus line when following.
pub const CONTEXT_ROWS: f32 = 3.0;
/// Below this panel width (board px) the header drops `click the gutter for a breakpoint · `.
pub const HEADER_HINT_MIN_PX: f32 = 700.0;
/// The empty state without a program.
pub const NO_PROGRAM: &str = "Assemble the program (F3) to run it here.";
/// The empty state of a program without instructions.
pub const NO_INSTRUCTIONS: &str =
    "The program has no instructions yet. Write some code after a .text directive and assemble (F3).";
/// The header's hint before the `Edit source` link.
pub const GUTTER_HINT: &str = "click the gutter for a breakpoint · ";
pub const EDIT_SOURCE: &str = "Edit source";
/// The warning over rows rebuilt from the assembled statements.
pub const FALLBACK_TEXT: &str = "showing the assembled statements instead";
/// Words listed in a row's tooltip.
const TOOLTIP_WORDS: usize = 12;

/// How a pending scroll places its line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    /// In view with [`CONTEXT_ROWS`] around it; centred when it was out of view.
    Follow,
    /// Centred (reveals).
    Center,
    /// Just in view (keyboard moves).
    Keep,
}

/// What the cached story texts were made for.
#[derive(Clone, Debug, PartialEq)]
struct StoryKey {
    snapshot_gen: u64,
    selected: Option<u32>,
    back_refused: Option<BackRefusal>,
    phase: Discriminant<Phase>,
    last: LastStop,
    program: usize,
}

/// The story texts of one snapshot (R36: the banner scans the history).
struct Story {
    crumb: String,
    banner: Option<BannerSpec>,
    focus: Option<SourceLoc>,
}

/// When the view follows the focus line again.
#[derive(Clone, Debug, PartialEq)]
struct FollowKey {
    step: u64,
    phase: Discriminant<Phase>,
    last: LastStop,
    program: usize,
}

/// What a frame's input asks for.
#[derive(Clone, Debug, PartialEq)]
enum Event {
    /// Select a line (and inspect its first word, if any).
    Select(SourceLoc, Option<u32>),
    /// Inspect a word: select its line, pin the Inspector, focus it.
    Inspect(SourceLoc, u32),
    Act(Action),
    Copy(String),
}

/// The Code view of the Run stage.
#[derive(Default)]
pub struct CodeViewPanel {
    /// The source line of the selected row.
    selected: Option<SourceLoc>,
    /// A line to reveal (centre and flash) once there is a program to show it in.
    reveal: Option<SourceLoc>,
    /// The flashing line and when its flash ends.
    flash: Option<(SourceLoc, f64)>,
    /// The file shown.
    shown_file: u16,
    /// A line of the shown file to scroll to.
    scroll: Option<(u32, Place)>,
    /// The scroll offset of the rows.
    offset: f32,
    /// Apply `offset` to the scroll area this frame.
    scroll_now: bool,
    /// The program last drawn.
    program: Option<Arc<Program>>,
    model: Option<LineModel>,
    hints: HintEngine,
    rows: RowCache,
    story: Option<(StoryKey, Story)>,
    preview: Option<((u64, u32, u64), Option<Preview>)>,
    follow: Option<FollowKey>,
    last_gen: Option<u64>,
}

impl std::fmt::Debug for CodeViewPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeViewPanel")
            .field("selected", &self.selected)
            .field("shown_file", &self.shown_file)
            .finish_non_exhaustive()
    }
}

fn program_id(program: &Arc<Program>) -> usize {
    Arc::as_ptr(program) as usize
}

/// A source location in running text: `34`, or `macros.asm:12` for an included file.
fn loc_label(program: &Program, loc: SourceLoc) -> String {
    let n = lines::line_number(loc.line);
    match program.files.get(usize::from(loc.file)) {
        _ if loc.file == 0 => n,
        Some(f) if !f.name.is_empty() => format!("{}:{n}", f.name),
        _ => format!("file {}:{n}", loc.file),
    }
}

/// The disassembly of the word at `addr`.
fn basic(machine: &Machine, program: &Program, addr: u32, reg_names: bool) -> Option<String> {
    let instr = isa::decode(machine.mem.peek_u32(addr))?;
    let lookup = |a: u32| program.label_at(a).map(str::to_string);
    let opts = DisasmOptions { reg_names, hex_imm: false, symbols: Some(&lookup) };
    Some(isa::disassemble(&instr, addr, &opts))
}

impl CodeViewPanel {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let mut full = ui.available_rect_before_wrap();
        // Leave the bottom inset free (the Compact console drawer covers it).
        full.max.y = (full.max.y - cx.chrome.bottom_inset.max(0.0)).max(full.min.y);
        let program = cx.machine.program.clone();
        self.follow_program(program.clone());
        if cx.stage == Stage::Run
            && let Some(addr) = cx.nav.text_addr.take()
            && let Some(loc) = program.as_deref().and_then(|p| p.text_at(addr)).map(|e| e.loc)
        {
            self.reveal = Some(loc);
        }
        let Some(program) = program else {
            let top = self.header(ui, full, None, "", cx);
            self.empty(ui, full, top, NO_PROGRAM);
            return;
        };
        if program.text.is_empty() {
            let top = self.header(ui, full, None, "", cx);
            self.empty(ui, full, top, NO_INSTRUCTIONS);
            return;
        }
        let sources = cx.run_view.sources.clone();
        if !self.model.as_ref().is_some_and(|m| m.is_for(&program, &sources)) {
            self.model = Some(LineModel::new(program.clone(), sources));
        }
        self.update_preview(cx);
        self.update_story(&program, cx);
        self.update_follow(&program, cx);

        let now = ui.input(|i| i.time);
        if let Some(loc) = self.reveal.take() {
            self.shown_file = loc.file;
            self.scroll = Some((loc.line, Place::Center));
            self.flash = Some((loc, now + FLASH_SECONDS));
        }
        if usize::from(self.shown_file) >= program.files.len().max(1) {
            self.shown_file = 0;
        }
        let model = self.model.as_mut().expect("built above");
        let file = model.file(self.shown_file);
        let file_name = model.file_name(self.shown_file);

        let mut events = Vec::new();
        let crumb = self.story.as_ref().map_or_else(String::new, |(_, s)| s.crumb.clone());
        let focus = self.story.as_ref().and_then(|(_, s)| s.focus);
        let edit_target = self.selected.or(focus);
        let mut top = self.header(ui, full, edit_target, &crumb, cx);

        // The story's banner, then the warning about rows rebuilt from the statements.
        let banner_rect = Rect::from_min_max(pos2(full.left(), top), full.max);
        let mut banner_ui = ui.new_child(UiBuilder::new().max_rect(banner_rect).id_salt("code-banner"));
        banner_ui.spacing_mut().item_spacing.y = 0.0;
        if let Some((_, Story { banner: Some(spec), .. })) = &self.story {
            let labels: Vec<&str> = spec.actions.iter().map(|(l, _)| l.as_str()).collect();
            if let Some(i) = crate::wb::banner::banner(&mut banner_ui, spec.role, &spec.title, &spec.text, &labels) {
                events.push(Event::Act(spec.actions[i].1.clone()));
            }
        }
        if file.fallback {
            crate::wb::banner::banner(
                &mut banner_ui,
                Role::Warn,
                &format!("{file_name} could not be read"),
                FALLBACK_TEXT,
                &[],
            );
        }
        top = banner_ui.min_rect().bottom().max(top);

        let s = metrics(ui).s;
        let pad = 6.0 * s;
        let body = Rect::from_min_max(pos2(full.left(), top), full.max);
        let rows_rect = Rect::from_min_max(pos2(full.left(), top + pad), pos2(full.right(), full.bottom() - pad));
        self.keyboard(ui, body, &program, &file, &mut events);
        self.rows_ui(ui, rows_rect, &program, &file, cx, &mut events);
        ui.advance_cursor_after_rect(full);
        self.apply(ui, events, cx);
    }

    /// Note a newly loaded program: a selected line without code in it is dropped.
    fn follow_program(&mut self, program: Option<Arc<Program>>) {
        let same = match (&self.program, &program) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.program = program;
        self.story = None;
        self.follow = None;
        self.last_gen = None;
        if let (Some(program), Some(loc)) = (&self.program, self.selected)
            && program.first_address_for_line(loc).is_none()
        {
            self.selected = None;
        }
    }

    /// The next instruction's preview, once per snapshot (`preview_next` is not free).
    fn update_preview(&mut self, cx: &mut PanelCtx) {
        if cx.run_view.live {
            self.preview = None;
            return;
        }
        let key = (cx.run_view.snapshot_gen, cx.machine.cpu.pc, cx.machine.stats.instructions);
        if self.preview.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let preview = match cx.machine.status {
            Status::Ready | Status::WaitingForInput(_) => cx.machine.preview_next(),
            _ => None,
        };
        self.preview = Some((key, preview));
    }

    fn story_cx<'a>(cx: &'a PanelCtx) -> StoryCtx<'a> {
        StoryCtx {
            machine: cx.machine,
            situation: &cx.run_view.situation,
            run_view: cx.run_view,
            breakpoints: cx.breakpoints,
            settings: cx.settings,
        }
    }

    /// The crumb, banner and focus line, once per snapshot.
    fn update_story(&mut self, program: &Arc<Program>, cx: &PanelCtx) {
        let selected = self.selected.and_then(|loc| program.first_address_for_line(loc));
        let sit = &cx.run_view.situation;
        let key = StoryKey {
            snapshot_gen: cx.run_view.snapshot_gen,
            selected,
            back_refused: sit.overlays.back_refused,
            phase: std::mem::discriminant(&sit.phase),
            last: sit.last.clone(),
            program: program_id(program),
        };
        if self.story.as_ref().is_some_and(|(k, _)| *k == key) {
            return;
        }
        let scx = Self::story_cx(cx);
        let story = Story {
            crumb: story::crumb(&scx),
            banner: story::banner_with_selection(&scx, selected),
            focus: story::focus_line(&scx),
        };
        self.story = Some((key, story));
    }

    /// Follow the focus line after a stop, and at snapshot rate while running.
    fn update_follow(&mut self, program: &Arc<Program>, cx: &PanelCtx) {
        let snapshot = cx.run_view.snapshot_gen;
        if self.last_gen == Some(snapshot) {
            return;
        }
        self.last_gen = Some(snapshot);
        let sit = &cx.run_view.situation;
        let key = FollowKey {
            step: cx.machine.stats.instructions,
            phase: std::mem::discriminant(&sit.phase),
            last: sit.last.clone(),
            program: program_id(program),
        };
        if self.follow.as_ref() == Some(&key) {
            return;
        }
        self.follow = Some(key);
        if let Some(focus) = self.story.as_ref().and_then(|(_, s)| s.focus) {
            self.shown_file = focus.file;
            self.scroll = Some((focus.line, Place::Follow));
        }
    }

    /// The header strip: CODE, the crumb, the gutter hint and the `Edit source`
    /// link (when `edit` has a line to open). Returns its bottom.
    fn header(&mut self, ui: &mut Ui, full: Rect, edit: Option<SourceLoc>, crumb: &str, cx: &mut PanelCtx) -> f32 {
        let p = palette(ui);
        let s = metrics(ui).s;
        let pad = vec2(14.0, 8.0) * s;
        let gap = 10.0 * s;
        let nowrap = TextWrapping::no_max_width();
        let section = text::glyph_text(ui, TypeRole::Section, "CODE", p.ink, nowrap.clone());
        let ui_font = text::font(ui, TypeRole::Ui);
        let fmt = |c: Color32| TextFormat::simple(ui_font.clone(), c);
        let link = edit.map(|_| text::layout_glyphs(ui.ctx(), &[(EDIT_SOURCE, fmt(p.accent))], nowrap.clone()));
        let wide = full.width() >= HEADER_HINT_MIN_PX * s;
        let mut hint = (wide && link.is_some())
            .then(|| text::layout_glyphs(ui.ctx(), &[(GUTTER_HINT, fmt(p.muted))], nowrap.clone()));
        let link_w = link.as_ref().map_or(0.0, |l| l.size().x);
        let line_h = section.size().y.max(ui.ctx().fonts_mut(|f| f.row_height(&ui_font)));
        let rect = Rect::from_min_size(full.min, vec2(full.width(), (line_h + 2.0 * pad.y).round()));
        let cy = rect.center().y;
        let mut x = rect.left() + pad.x;
        let right = rect.right() - pad.x;
        // The crumb says where the run is; the gutter hint goes first when both do not fit (R51).
        if let Some(h) = &hint {
            let crumb_w = text::layout_glyphs(ui.ctx(), &[(crumb, fmt(p.muted))], nowrap).size().x;
            let room = right - (h.size().x + link_w) - gap - (x + section.size().x + gap);
            if crumb_w > room {
                hint = None;
            }
        }
        let right_w = hint.as_ref().map_or(0.0, |h| h.size().x) + link_w;
        let painter = ui.painter_at(rect);
        let put = |g: &GlyphText, x: f32, color: Color32| g.paint(&painter, pos2(x, cy - g.size().y / 2.0), color);
        put(&section, x, p.ink);
        x += section.size().x + gap;
        let room = right - right_w - (if right_w > 0.0 { gap } else { 0.0 }) - x;
        if !crumb.is_empty() && room > 8.0 {
            let laid = text::layout_glyphs(ui.ctx(), &[(crumb, fmt(p.muted))], TextWrapping::truncate_at_width(room));
            put(&laid, x, p.muted);
        }
        let mut rx = right - right_w;
        if let Some(h) = &hint {
            put(h, rx, p.muted);
            rx += h.size().x;
        }
        if let (Some(l), Some(loc)) = (&link, edit) {
            let link_rect = Rect::from_min_size(pos2(rx, cy - l.size().y / 2.0), l.size());
            let response = ui.interact(link_rect, ui.id().with("code-edit-source"), Sense::click());
            put(l, rx, p.accent);
            // Underlined as on the boards (thicker on hover).
            let width = if response.hovered() { 1.5 } else { 1.0 };
            painter.hline(link_rect.x_range(), link_rect.bottom() - 1.0, Stroke::new(width, p.accent));
            if response.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if response.on_hover_text("Open this line in the editor (Write stage)").clicked() {
                cx.act(Action::GotoSource(loc));
            }
        }
        ui.painter().hline(rect.x_range(), rect.bottom() - p.rule.width / 2.0, p.rule);
        rect.bottom()
    }

    /// A centred empty state under the header.
    fn empty(&mut self, ui: &mut Ui, full: Rect, top: f32, text_: &str) {
        let rect = Rect::from_min_max(pos2(full.left(), top), full.max);
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).id_salt("code-empty"));
        empty_state(&mut child, text_);
        ui.advance_cursor_after_rect(full);
    }

    /// Up/Down move the selection between lines with code, Enter inspects it
    /// (while the pointer is over the view and no text field has focus).
    fn keyboard(&mut self, ui: &Ui, body: Rect, program: &Program, file: &FileLines, events: &mut Vec<Event>) {
        if !ui.rect_contains_pointer(body) || ui.ctx().memory(|m| m.focused().is_some()) {
            return;
        }
        let (up, down, enter) = ui.input(|i| {
            (i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::Enter))
        });
        let current = self.selected.filter(|l| l.file == file.file).and_then(|l| file.row_of(l.line));
        if up || down {
            if let Some(row) = file.next_code_row(current, down) {
                let line = &file.lines[row];
                let addr = first_addr(program, line);
                events.push(Event::Select(line.loc, addr));
                self.scroll = Some((line.loc.line, Place::Keep));
            }
        } else if enter
            && let Some(row) = current
            && let Some(addr) = first_addr(program, &file.lines[row])
        {
            events.push(Event::Inspect(file.lines[row].loc, addr));
        }
    }

    /// The virtualised rows.
    fn rows_ui(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        program: &Arc<Program>,
        file: &FileLines,
        cx: &PanelCtx,
        events: &mut Vec<Event>,
    ) {
        let now = ui.input(|i| i.time);
        let p = palette(ui);
        let s = metrics(ui).s;
        let row_h = paint::row_height(ui);
        let total = file.lines.len();
        let view_h = rect.height().max(row_h);
        if let Some((line, place)) = self.scroll.take()
            && let Some(row) = file.row_of(line)
        {
            self.offset = scroll_target(row as f32 * row_h, row_h, view_h, self.offset, place).unwrap_or(self.offset);
            self.scroll_now = true;
        }
        let flash = match self.flash {
            Some((loc, until)) if until > now => {
                ui.ctx().request_repaint();
                Some((loc, ((until - now) / FLASH_SECONDS) as f32))
            }
            _ => {
                self.flash = None;
                None
            }
        };
        let widest = paint::code_width(ui, &file.widest_number());
        let cols = Columns::new(ui, rect.width(), widest);
        self.rows.begin(paint::CacheKey {
            snapshot_gen: cx.run_view.snapshot_gen,
            theme: p.id,
            font_size: text::font(ui, TypeRole::Code).size,
            width: rect.width(),
            file: (program_id(program), file.file),
        });
        let mut rows_ui = ui.new_child(UiBuilder::new().max_rect(rect).id_salt(("code-rows", file.file)));
        rows_ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        let mut area = egui::ScrollArea::vertical().id_salt(("code-scroll", file.file)).auto_shrink([false, false]);
        if std::mem::take(&mut self.scroll_now) {
            area = area.vertical_scroll_offset(self.offset);
        }
        let scx = Self::story_cx(cx);
        let preview = self.preview.as_ref().and_then(|(_, p)| p.as_ref());
        let selected = self.selected;
        let Self { hints, rows, .. } = self;
        let output = area.show_viewport(&mut rows_ui, |ui, viewport| {
            ui.set_height(row_h * total as f32);
            let content = ui.max_rect();
            let first = ((viewport.min.y / row_h).floor().max(0.0) as usize).min(total);
            let last = ((viewport.max.y / row_h).ceil().max(0.0) as usize).min(total);
            let spans = file.spans(first..last);
            let hints = hints.hints(cx.machine, &scx, preview, &spans);
            for i in first..last {
                let line = &file.lines[i];
                let row = Rect::from_min_size(
                    pos2(content.left(), content.top() + i as f32 * row_h),
                    vec2(content.width(), row_h),
                );
                let hint = hints.get(&line.loc);
                let kind = hint.and_then(|h| h.kind).unwrap_or(RowKind::Normal);
                let addr = first_addr(program, line);
                let dot = match addr {
                    Some(a) if cx.machine.breakpoints.contains(&a) => Dot::On,
                    Some(a) if cx.breakpoints.is_disabled(a) => Dot::Off,
                    _ => Dot::None,
                };
                let id = ui.id().with(("code-row", line.loc.line));
                let response = ui.interact(row, id, Sense::click());
                let gutter = Rect::from_min_size(row.min, vec2(cols.gutter, row_h));
                let gutter_response = ui.interact(gutter, id.with("gutter"), Sense::click());
                let look = RowLook {
                    kind,
                    selected: selected == Some(line.loc),
                    flash: flash.filter(|(l, _)| *l == line.loc).map(|(_, f)| f),
                    dot,
                    gutter_hovered: gutter_response.hovered() && addr.is_some(),
                };
                let laid = rows.get(ui, i, line, &look, hint, &cols);
                if ui.is_rect_visible(row) {
                    let painter = ui.painter();
                    paint::paint_background(painter, row, &cols, &look, &p, s);
                    paint::paint_texts(painter, row, &cols, laid, p.ink);
                }
                let elided = laid.elided.clone();
                if gutter_response.clicked() {
                    events.push(Event::Act(Action::ToggleBreakpointAtLine(line.loc)));
                } else if response.double_clicked() {
                    events.push(Event::Act(Action::GotoSource(line.loc)));
                } else if response.clicked() {
                    events.push(Event::Select(line.loc, addr));
                }
                let response = if gutter_response.hovered() {
                    gutter_response.on_hover_text(if addr.is_some() {
                        "Click to set or clear a breakpoint on this line"
                    } else {
                        "No code on this line"
                    })
                } else {
                    row_tooltip(response, cx.machine, program, line, &elided, cx.settings.reg_names)
                };
                row_menu(&response, cx, program, line, events);
            }
        });
        self.offset = output.state.offset.y;
    }

    fn apply(&mut self, ui: &Ui, events: Vec<Event>, cx: &mut PanelCtx) {
        for event in events {
            match event {
                Event::Select(loc, addr) => {
                    self.selected = Some(loc);
                    if let Some(addr) = addr {
                        cx.nav.inspect_addr = Some(addr);
                    }
                }
                Event::Inspect(loc, addr) => {
                    self.selected = Some(loc);
                    cx.nav.inspect_addr = Some(addr);
                    cx.act(Action::Focus(Tab::Inspector));
                }
                Event::Act(action) => cx.act(action),
                Event::Copy(text_) => ui.ctx().copy_text(text_),
            }
        }
    }

    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs: none (the view draws its own header).
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }

    /// The source line of the selected row, if any.
    pub fn selected_loc(&self) -> Option<SourceLoc> {
        self.selected
    }

    /// Select (and reveal) the row of a source line; `None` clears the selection.
    #[cfg(test)]
    pub fn select_loc(&mut self, loc: Option<SourceLoc>) {
        self.selected = loc;
        self.reveal = loc;
    }
}

/// The first word a line produced.
fn first_addr(program: &Program, line: &CodeLine) -> Option<u32> {
    line.has_code().then(|| program.text.get(line.entries.start).map(|e| e.addr)).flatten()
}

/// The offset that shows the row at `top` as `place` asks, or `None` when it
/// is placed well already.
fn scroll_target(top: f32, row_h: f32, view_h: f32, offset: f32, place: Place) -> Option<f32> {
    let center = (top + row_h / 2.0 - view_h / 2.0).max(0.0);
    let visible = top >= offset && top + row_h <= offset + view_h;
    let context = match place {
        Place::Center => return Some(center),
        Place::Follow => CONTEXT_ROWS * row_h,
        Place::Keep => 0.0,
    };
    if place == Place::Follow && (!visible || view_h < row_h + 2.0 * context) {
        return Some(center);
    }
    if top - context < offset {
        Some((top - context).max(0.0))
    } else if top + row_h + context > offset + view_h {
        Some(top + row_h + context - view_h)
    } else {
        None
    }
}

/// The row's tooltip: every word with its machine code and basic instruction,
/// and the texts cut with "…" in full.
fn row_tooltip(
    response: egui::Response,
    machine: &Machine,
    program: &Program,
    line: &CodeLine,
    elided: &[String],
    reg_names: bool,
) -> egui::Response {
    if !response.hovered() || (!line.has_code() && elided.is_empty()) {
        return response;
    }
    let words: Vec<String> = program.text[line.entries.clone()]
        .iter()
        .take(TOOLTIP_WORDS)
        .map(|e| {
            let word = machine.mem.peek_u32(e.addr);
            let basic = basic(machine, program, e.addr, reg_names).unwrap_or_else(|| "(not an instruction)".to_owned());
            format!("{:#010x}  {word:08x}  {basic}", e.addr)
        })
        .collect();
    let more = line.entries.len().saturating_sub(TOOLTIP_WORDS);
    let elided = elided.to_vec();
    response.on_hover_ui(move |ui| {
        for w in &words {
            ui.label(egui::RichText::new(w).monospace());
        }
        if more > 0 {
            ui.weak(format!("… and {more} more words"));
        }
        for e in &elided {
            ui.label(egui::RichText::new(e).monospace());
        }
    })
}

/// The code row menu (WN §3, WinContextMenus).
fn row_menu(response: &egui::Response, cx: &PanelCtx, program: &Program, line: &CodeLine, events: &mut Vec<Event>) {
    let s = metrics_of(response);
    let loc = line.loc;
    // Only while the menu is open: the texts below cost a disassembly and a trace scan.
    menu::context_menu(response, 310.0 * s, |ui| {
        let addr = first_addr(program, line);
        let basic = addr.and_then(|a| basic(cx.machine, program, a, cx.settings.reg_names));
        let word = addr.map(|a| cx.machine.mem.peek_u32(a));
        let op = word.and_then(isa::decode).map(|i| i.op);
        let source = line.source_text();
        let can_run = matches!(cx.machine.status, Status::Ready | Status::WaitingForInput(_));
        let has_bp = addr.is_some_and(|a| cx.machine.breakpoints.contains(&a));
        // The newest trace record of any of the line's words.
        let words = &program.text[line.entries.clone()];
        let ran_addr = cx.machine.trace.iter().rev().find(|r| words.iter().any(|e| e.addr == r.pc)).map(|r| r.pc);
        let ran = ran_addr.is_some();
        let goto = format!("Go to source line {}", loc_label(program, loc));
        let title = match (addr, &basic) {
            (Some(a), Some(b)) => format!("{a:#010x}  {b}"),
            (Some(a), None) => format!("{a:#010x}  (not an instruction)"),
            (None, _) => format!("line {}  {source}", lines::line_number(loc.line)),
        };
        menu::title(ui, &title);
        let mut item = |ui: &mut Ui, it: MenuItem<'_>, event: Event| {
            if menu::item(ui, it).clicked() {
                events.push(event);
                ui.close();
            }
        };
        if let Some(addr) = addr {
            item(ui, MenuItem::new("Inspect this instruction"), Event::Inspect(loc, addr));
            let bp = if has_bp { "Clear breakpoint" } else { "Set breakpoint" };
            item(ui, MenuItem::new(bp).key("F9"), Event::Act(Action::ToggleBreakpoint(addr)));
            item(
                ui,
                MenuItem::new("Run to here").enabled(can_run).tooltip(RUN_TO_TIP).disabled_tooltip(RUN_TO_OFF),
                Event::Act(Action::RunTo(addr)),
            );
        }
        item(ui, MenuItem::new(&goto), Event::Act(Action::GotoSource(loc)));
        if let Some(addr) = addr {
            item(ui, MenuItem::new("Show in Memory"), Event::Act(Action::ShowInMemory(addr)));
            if let Some(op) = op {
                let reference = format!("Reference: {}", op.mnemonic());
                item(ui, MenuItem::new(&reference), Event::Act(Action::ShowReference(RefTarget::Instruction(op))));
            }
            item(ui, MenuItem::new("Copy address").rule_above(true), Event::Copy(format!("{addr:#010x}")));
            if let Some(w) = word {
                item(ui, MenuItem::new("Copy machine code"), Event::Copy(format!("{w:#010x}")));
            }
            if let Some(b) = &basic {
                item(ui, MenuItem::new("Copy basic instruction"), Event::Copy(b.clone()));
            }
            item(ui, MenuItem::new("Copy source"), Event::Copy(source.clone()));
            item(
                ui,
                MenuItem::new("Show in Pipeline").rule_above(true).enabled(ran).disabled_tooltip(NOT_RUN_YET),
                Event::Act(Action::ShowInPipeline(ran_addr.unwrap_or(addr))),
            );
        } else {
            item(ui, MenuItem::new("Copy source").rule_above(true), Event::Copy(source.clone()));
        }
    });
}

/// The chrome scale of the ui a response belongs to.
fn metrics_of(response: &egui::Response) -> f32 {
    crate::wb::metrics::metrics_ctx(&response.ctx).s
}

#[cfg(test)]
mod scroll_tests {
    use super::*;

    #[test]
    fn follow_keeps_three_rows_of_context_and_centres_lines_out_of_view() {
        let (row, view) = (25.0, 500.0);
        // In view with room: unchanged.
        assert_eq!(scroll_target(10.0 * row, row, view, 0.0, Place::Follow), None);
        // Near the bottom edge: scrolled so three rows follow it.
        let near = 18.0 * row;
        assert_eq!(scroll_target(near, row, view, 0.0, Place::Follow), Some(near + 4.0 * row - view));
        // Near the top edge: three rows above it.
        assert_eq!(scroll_target(21.0 * row, row, view, 20.0 * row, Place::Follow), Some(18.0 * row));
        // Out of view: centred.
        let far = 100.0 * row;
        assert_eq!(scroll_target(far, row, view, 0.0, Place::Follow), Some(far + row / 2.0 - view / 2.0));
        // Reveals always centre; keyboard moves only bring the row into view.
        assert_eq!(scroll_target(10.0 * row, row, view, 0.0, Place::Center), Some(10.5 * row - 250.0));
        assert_eq!(scroll_target(25.0 * row, row, view, 0.0, Place::Keep), Some(26.0 * row - view));
        assert_eq!(scroll_target(0.0, row, view, 0.0, Place::Keep), None);
    }
}
