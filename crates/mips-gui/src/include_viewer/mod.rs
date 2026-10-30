//! The "Included file" window (WA §7.2, WN §10, board WinInclude): a
//! read-only view of a `.include`d source file (the editor holds only the
//! main file), drawn by the shared include body ([`body::include_body`]):
//! line numbers, syntax colours from the editor's highlighter, the PC line,
//! breakpoints (click the gutter to toggle one) and the assembler's errors and
//! warnings for that file.
//!
//! The window is a kit tool window, 700 px wide and resizable, first opened
//! over the code panel inside the workspace (never over the header, R25). Its
//! 42 px title bar holds the file name (its path is the tooltip), the
//! `included · read-only` chip, a file chooser when the program includes more
//! than one file, the Follow PC checkbox and ✕. A strip under it says when the
//! file changed on disk since the program was assembled, with a
//! `Re-assemble F3` chip; a dashed footer says where the PC is.
//!
//! It opens when a message, a Text Segment row or a label points into an
//! included file, and when execution stops in one. Opening it never touches
//! the loaded program, so the debugging session goes on. The file is read
//! again whenever it changes on disk (checked every second).

pub mod body;

use crate::breakpoint_list::BreakpointBook;
use crate::dialogs::WindowCtx;
use crate::files;
use crate::theme::palette;
use crate::wb::menu::{self, MenuItem};
use crate::wb::table::dashed_rule;
use crate::wb::text::{self, Weight};
use crate::wb::window::{self, ToolAnchor, ToolSpec};
use crate::wb::{Role, TypeRole, banner, button, chip, focus, metrics};
use body::{Geometry, IncludeBodyCtx, IncludeScroll, include_body};
use eframe::egui::text::{TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Id, Layout, Pos2, Rect, Sense, Ui, UiBuilder, Vec2, WidgetInfo,
    WidgetType, pos2, vec2,
};
use mips_core::program::{Diagnostic, SourceFile, SourceLoc};
use mips_core::{Machine, Status};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Board width of the window (px).
pub const WIDTH_PX: f32 = 700.0;
/// Board height of the title bar (px).
pub const TITLE_H_PX: f32 = 42.0;
/// Code rows the window shows when it first opens (fewer for a shorter file).
pub const DEFAULT_ROWS: usize = 14;
/// Code rows the window keeps when it is made smaller.
pub const MIN_ROWS: usize = 4;
/// Where the window first opens, from the workspace's top-left corner
/// (board: over the code panel at 120, 150 of 1440 × 900).
pub const OFFSET_PX: Vec2 = vec2(120.0, 94.0);

/// The chip beside the file name.
pub const READ_ONLY_CHIP: &str = "included · read-only";
/// The chip's tooltip.
pub const READ_ONLY_TIP: &str = "The editor holds the main file only. Edit this file in another editor (the simulator \
                                 notices the change and reassembles on the next Run or Step), or open it with File › \
                                 Open, which closes the program being debugged.";
/// The bold lead of the changed-on-disk strip.
pub const CHANGED_TITLE: &str = "Changed on disk";
/// The strip's chip.
pub const REASSEMBLE: &str = "Re-assemble F3";
/// The Follow PC checkbox and its tooltip.
pub const FOLLOW_PC: &str = "Follow PC";
pub const FOLLOW_PC_TIP: &str = "Scroll to the instruction about to execute whenever it is in an included file.";

/// The text of the changed-on-disk strip after its bold lead.
pub fn changed_text(name: &str) -> String {
    format!("{name} was edited after assembling — the code below may not match what’s running.")
}

/// The footer (WA §7.2, PLAN D57): where the PC is, then how to edit `name`.
/// `pc` is the PC's source line while a program runs or is paused.
pub fn footer_text(name: &str, files: &[SourceFile], file: u16, pc: Option<SourceLoc>) -> String {
    let edit = format!("the gutter sets breakpoints here too · to edit, open {name} in Write");
    match pc {
        Some(loc) if loc.file == file => format!("The PC is on line {} of this file · {edit}", loc.line),
        Some(loc) => {
            let pc_file = files.get(usize::from(loc.file)).map_or("the main file", |f| f.name.as_str());
            format!("The PC is in {pc_file} (line {}), not in this file · {edit}", loc.line)
        }
        None => {
            let mut chars = edit.chars();
            chars.next().map_or_else(String::new, |c| c.to_uppercase().chain(chars).collect())
        }
    }
}

/// A file's text as read from disk.
struct Loaded {
    text: String,
    modified: Option<SystemTime>,
    error: Option<String>,
    /// `egui` time of the last check for changes on disk.
    checked_at: f64,
}

/// How often an open file is checked for changes on disk (seconds).
const RECHECK_SECS: f64 = 1.0;

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

fn load(path: &Path, now: f64) -> Loaded {
    match files::read_source(path) {
        Ok(src) => Loaded { text: src.text, modified: modified(path), error: None, checked_at: now },
        Err(e) => Loaded {
            text: String::new(),
            modified: None,
            error: Some(format!("Could not read {}: {}.", path.display(), files::describe_io_error(&e))),
            checked_at: now,
        },
    }
}

/// What the window needs to know about the program and the machine.
pub struct ViewerCtx<'a> {
    /// The source files of the last assembly (index = `SourceLoc::file`).
    pub files: &'a [SourceFile],
    /// Where the PC is in the source, if it is at an assembled instruction
    /// (`None` while no program runs).
    pub pc_loc: Option<SourceLoc>,
    /// The machine (its program and breakpoints).
    pub machine: &'a Machine,
    /// Every breakpoint, also disabled ones and the lines kept while no program is loaded.
    pub breakpoints: &'a BreakpointBook,
    /// Errors and warnings of the last assembly.
    pub diagnostics: &'a [Diagnostic],
    /// Files changed on disk since the program was assembled.
    pub stale: &'a [PathBuf],
    /// The workspace between the header and the status bar: the window first opens inside it.
    pub workspace: Rect,
}

/// Something the user did in the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewerEvent {
    /// Clicked the gutter of a line.
    ToggleBreakpoint(SourceLoc),
    /// Assemble again (the file changed on disk).
    Assemble,
}

/// The "Included file" window.
pub struct IncludeViewer {
    pub open: bool,
    /// Index of the file shown (into [`ViewerCtx::files`]).
    pub file: u16,
    /// Line to scroll to (1-based) on the next draw.
    scroll_to: Option<u32>,
    /// Scroll to the PC whenever it moves (within this file, or into another included file).
    pub follow_pc: bool,
    last_pc: Option<SourceLoc>,
    loaded: HashMap<PathBuf, Loaded>,
    /// Scroll and caret of each file shown.
    scrolls: HashMap<u16, IncludeScroll>,
}

impl Default for IncludeViewer {
    fn default() -> Self {
        Self {
            open: false,
            file: 1,
            scroll_to: None,
            follow_pc: true,
            last_pc: None,
            loaded: HashMap::new(),
            scrolls: HashMap::new(),
        }
    }
}

/// The window's first position: over the code panel, inside the workspace.
pub fn first_position(workspace: Rect, s: f32) -> Pos2 {
    let pos = workspace.left_top() + OFFSET_PX * s;
    pos2(pos.x.min(workspace.right() - 200.0).max(workspace.left()), pos.y.min(workspace.bottom() - 120.0))
        .max(workspace.left_top())
}

impl IncludeViewer {
    /// Show `loc` (in an included file, `loc.file > 0`).
    pub fn open_at(&mut self, loc: SourceLoc) {
        self.open = true;
        self.file = loc.file.max(1);
        self.scroll_to = Some(loc.line);
    }

    /// Forget the files read so far (a new program was assembled: read them again).
    pub fn reload(&mut self) {
        self.loaded.clear();
    }

    /// The text of the file at `path` as read (for tests).
    #[cfg(test)]
    pub fn text(&self, path: &Path) -> Option<&str> {
        self.loaded.get(path).map(|l| l.text.as_str())
    }

    /// Draw the window while open (PLAN §3 C15); returns what the user did.
    /// The files are those of the last build (`doc.last_build`), so the
    /// window also shows them after a failed assembly.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut WindowCtx) -> Vec<ViewerEvent> {
        if !self.open {
            return Vec::new();
        }
        let machine = &*wcx.machine;
        let stale = wcx.doc.changed_includes();
        let pc_loc = if machine.status == Status::Idle { None } else { machine.source_loc_at_pc() };
        let files = wcx.doc.last_build.as_ref().map_or(&[][..], |b| b.files.as_slice());
        let cx = ViewerCtx {
            files,
            pc_loc,
            machine,
            breakpoints: wcx.breakpoints,
            diagnostics: &wcx.doc.diagnostics,
            stale: &stale,
            workspace: wcx.workspace,
        };
        self.draw(ctx, &cx)
    }

    /// Draw the window (when open) over `cx`; returns what the user did.
    pub fn draw(&mut self, ctx: &egui::Context, cx: &ViewerCtx) -> Vec<ViewerEvent> {
        let mut events = Vec::new();
        if !self.open {
            return events;
        }
        let included: Vec<(u16, &SourceFile)> =
            cx.files.iter().enumerate().skip(1).map(|(i, f)| (i as u16, f)).collect();
        if included.is_empty() {
            self.open = false;
            return events;
        }
        if !included.iter().any(|(i, _)| *i == self.file) {
            self.file = included[0].0;
        }
        // Follow the PC when it moves within included code (a line just asked
        // for with `open_at` is shown first).
        if self.follow_pc && cx.pc_loc != self.last_pc {
            if let Some(loc) = cx.pc_loc.filter(|l| l.file > 0 && (l.file as usize) < cx.files.len())
                && self.scroll_to.is_none()
            {
                self.file = loc.file;
                self.scroll_to = Some(loc.line);
            }
            self.last_pc = cx.pc_loc;
        }
        let file_idx = self.file;
        let file = &cx.files[file_idx as usize];
        let now = ctx.input(|i| i.time);
        if let Some(path) = &file.path {
            let reload = match self.loaded.get(path) {
                None => true,
                Some(l) => now - l.checked_at >= RECHECK_SECS && modified(path) != l.modified,
            };
            if reload {
                self.loaded.insert(path.clone(), load(path, now));
            } else if let Some(l) = self.loaded.get_mut(path)
                && now - l.checked_at >= RECHECK_SECS
            {
                l.checked_at = now;
            }
        }

        let s = metrics::metrics_ctx(ctx).s;
        let mut open = self.open;
        let mut follow = self.follow_pc;
        let mut chosen = file_idx;
        let spec = ToolSpec {
            id: Id::new("mips-include-viewer"),
            title: "",
            subtitle: None,
            width: WIDTH_PX,
            anchor: ToolAnchor::At(first_position(cx.workspace, s)),
            resizable: true,
            title_h: TITLE_H_PX,
        };
        let scroll_to = self.scroll_to.take();
        let loaded = file.path.as_ref().and_then(|path| self.loaded.get(path));
        let scroll = self.scrolls.entry(file_idx).or_default();
        let stale = file.path.as_ref().is_some_and(|path| cx.stale.iter().any(|s| s == path));
        let title = |ui: &mut Ui| {
            button::checkbox16(ui, &mut follow, FOLLOW_PC).on_hover_text(FOLLOW_PC_TIP);
            let rest = ui.available_rect_before_wrap();
            ui.scope_builder(UiBuilder::new().max_rect(rest).layout(Layout::left_to_right(Align::Center)), |ui| {
                title_left(ui, file, &included, &mut chosen);
            });
        };
        window::tool_window(ctx, &mut open, spec, title, |ui| {
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            if stale && changed_strip(ui, &file.name) {
                events.push(ViewerEvent::Assemble);
            }
            let pc = cx.pc_loc;
            let footer = footer_text(&file.name, cx.files, file_idx, pc);
            match loaded {
                None => error_notice(ui, "The file's location is unknown."),
                Some(Loaded { error: Some(e), .. }) => error_notice(ui, e),
                Some(Loaded { text, .. }) => {
                    let g = Geometry::of(ui);
                    let rows = text.split('\n').count();
                    let footer_h = footer_height(ui, &footer);
                    let sized_id = Id::new("mips-include-viewer").with("sized");
                    let sized = ui.data(|d| d.get_temp::<bool>(sized_id)).unwrap_or(false);
                    let code_h = if sized {
                        (ui.available_height() - footer_h).max(g.height(rows.min(MIN_ROWS)))
                    } else {
                        // Fit the workspace, below the title bar, strip and footer.
                        let room = cx.workspace.height() - OFFSET_PX.y * s - 160.0 * s;
                        let fit = (room / g.row_h).floor().max(MIN_ROWS as f32) as usize;
                        g.height(rows.min(DEFAULT_ROWS).min(fit))
                    };
                    ui.data_mut(|d| d.insert_temp(sized_id, true));
                    let width = ui.available_width();
                    let body_cx = IncludeBodyCtx {
                        file: file_idx,
                        name: &file.name,
                        text,
                        diags: cx.diagnostics,
                        breakpoints: cx.breakpoints,
                        machine: cx.machine,
                        pc_line: pc.filter(|l| l.file == file_idx).map(|l| l.line),
                        scroll_to,
                        highlights: &[],
                        current: None,
                        scroll,
                    };
                    let inner = ui.allocate_ui_with_layout(vec2(width, code_h), Layout::top_down(Align::Min), |ui| {
                        ui.set_min_size(vec2(width, code_h));
                        include_body(ui, body_cx)
                    });
                    events.extend(inner.inner);
                }
            }
            footer_row(ui, &footer);
        });
        self.open = open;
        self.follow_pc = follow;
        if chosen != file_idx {
            self.file = chosen;
        }
        events
    }
}

/// The left of the title bar: the file name (its path as the tooltip), the
/// read-only chip and, with more than one included file, the file chooser.
fn title_left(ui: &mut Ui, file: &SourceFile, included: &[(u16, &SourceFile)], chosen: &mut u16) {
    let p = palette(ui);
    let s = metrics(ui).s;
    ui.spacing_mut().item_spacing.x = 10.0 * s;
    let chip_text = TextFormat { font_id: text::font(ui, TypeRole::Ui), color: p.muted, ..Default::default() };
    let chip_laid = text::layout_glyphs(ui.ctx(), &[(READ_ONLY_CHIP, chip_text)], TextWrapping::no_max_width());
    let chip_size = chip_laid.size() + 2.0 * vec2(8.0, 1.0) * s;
    let chooser_w = if included.len() > 1 { 160.0 * s } else { 0.0 };
    let room = (ui.available_width() - chip_size.x - chooser_w - 20.0 * s).max(24.0);
    let name_format = TextFormat {
        font_id: text::font_weighted(ui, TypeRole::DialogTitle, Weight::Bold),
        color: p.ink,
        ..Default::default()
    };
    let name = text::layout_glyphs(ui.ctx(), &[(&file.name, name_format)], TextWrapping::truncate_at_width(room));
    let (rect, response) = ui.allocate_exact_size(name.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &file.name));
    name.paint(ui.painter(), rect.min, p.ink);
    if let Some(path) = &file.path {
        response.on_hover_text(path.display().to_string());
    }
    let (rect, response) = ui.allocate_exact_size(chip_size, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, READ_ONLY_CHIP));
    ui.painter().rect_filled(rect, CornerRadius::same(p.btn_radius), p.raised);
    chip_laid.paint(ui.painter(), rect.center() - chip_laid.size() / 2.0, p.muted);
    response.on_hover_text(READ_ONLY_TIP);
    if included.len() > 1 {
        chip::dropdown_chip(ui, "mips-include-file", &file.name, |ui| {
            for (i, f) in included {
                if menu::item(ui, MenuItem::new(&f.name).check(*i == *chosen)).clicked() {
                    *chosen = *i;
                }
            }
        });
    }
}

/// The Re-assemble chip's fill and text (hovered or not): `primary_bg` /
/// `primary_fg`, inverted to the strip's ink on its fill where `primary_bg`
/// is the strip's own fill (Phosphor), so the chip stays a chip.
pub fn reassemble_chip_colors(p: &crate::theme::Palette, hovered: bool) -> (Color32, Color32) {
    let strip = Role::Hi.colors(p);
    let (fill, text) = if p.primary_bg == strip.bg { (strip.ink, strip.bg) } else { (p.primary_bg, p.primary_fg) };
    (if hovered { fill.gamma_multiply(0.9) } else { fill }, text)
}

/// The changed-on-disk strip: `hi_bg`, a 1 px `label` rule below, padding
/// 8 × 14, Body text in `hi_ink` with a bold lead, and the `Re-assemble F3`
/// chip at the right. Returns whether the chip was clicked.
fn changed_strip(ui: &mut Ui, name: &str) -> bool {
    let p = palette(ui);
    let s = metrics(ui).s;
    let c = Role::Hi.colors(&p);
    let pad = vec2(14.0, 8.0) * s;
    let gap = 10.0 * s;
    let width = ui.available_width();
    let fmt = |weight: Weight, color: Color32| TextFormat {
        font_id: text::font_weighted(ui, TypeRole::Body, weight),
        color,
        ..Default::default()
    };
    let lead =
        text::layout_glyphs(ui.ctx(), &[(CHANGED_TITLE, fmt(Weight::Bold, c.ink))], TextWrapping::no_max_width());
    let chip_fg = reassemble_chip_colors(&p, false).1;
    let chip =
        text::layout_glyphs(ui.ctx(), &[(REASSEMBLE, fmt(Weight::SemiBold, chip_fg))], TextWrapping::no_max_width());
    let chip_size = chip.size() + 2.0 * vec2(8.0, 2.0) * s;
    let room = (width - 2.0 * pad.x - lead.size().x - chip_size.x - 2.0 * gap).max(40.0);
    let body = text::layout_glyphs(
        ui.ctx(),
        &[(&changed_text(name), fmt(Weight::Regular, c.ink))],
        TextWrapping::wrap_at_width(room),
    );
    let inner_h = lead.size().y.max(body.size().y).max(chip_size.y);
    let (rect, _) = ui.allocate_exact_size(vec2(width, inner_h + 2.0 * pad.y), Sense::hover());
    let chip_rect =
        Rect::from_min_size(pos2(rect.right() - pad.x - chip_size.x, rect.center().y - chip_size.y / 2.0), chip_size);
    let response = ui
        .interact(chip_rect, ui.id().with("mips-include-reassemble"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Assemble the program again with the file as it is now.");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, REASSEMBLE));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, c.bg);
        painter.hline(rect.x_range(), rect.bottom() - 0.5, egui::Stroke::new(1.0, c.line));
        let top = rect.top() + pad.y;
        lead.paint(painter, pos2(rect.left() + pad.x, top + (inner_h - lead.size().y) / 2.0), c.ink);
        let x = rect.left() + pad.x + lead.size().x + gap;
        body.paint(painter, pos2(x, top + (inner_h - body.size().y) / 2.0), c.ink);
        let (fill, fg) = reassemble_chip_colors(&p, response.hovered());
        painter.rect_filled(chip_rect, CornerRadius::same(p.btn_radius), fill);
        chip.paint(painter, chip_rect.center() - chip.size() / 2.0, fg);
        focus::ring(ui, &response);
    }
    response.clicked()
}

/// An error inside the body (the file cannot be read, or its path is unknown).
fn error_notice(ui: &mut Ui, message: &str) {
    let s = metrics(ui).s;
    let width = ui.available_width();
    ui.scope_builder(
        UiBuilder::new()
            .max_rect(Rect::from_min_size(ui.cursor().min + vec2(14.0, 10.0) * s, vec2(width - 28.0 * s, 200.0)))
            .layout(Layout::top_down(Align::Min)),
        |ui| {
            banner::notice(ui, Role::Error, None, message);
        },
    );
    ui.add_space(10.0 * s);
}

/// The footer's text, laid out for `ui`'s width.
fn footer_laid(ui: &Ui, footer: &str) -> text::GlyphText {
    let p = palette(ui);
    let s = metrics(ui).s;
    let format = TextFormat { font_id: text::font(ui, TypeRole::Ui), color: p.muted, ..Default::default() };
    let width = (ui.available_width() - 28.0 * s).max(40.0);
    text::layout_glyphs(ui.ctx(), &[(footer, format)], TextWrapping::wrap_at_width(width))
}

fn footer_height(ui: &Ui, footer: &str) -> f32 {
    footer_laid(ui, footer).size().y + 16.0 * metrics(ui).s + 1.0
}

/// The footer: a dashed `dashed` rule, padding 8 × 14, Ui text in `muted`.
fn footer_row(ui: &mut Ui, footer: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let laid = footer_laid(ui, footer);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(width, laid.size().y + 16.0 * s + 1.0), Sense::hover());
    if ui.is_rect_visible(rect) {
        dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.dashed);
        laid.paint(ui.painter(), pos2(rect.left() + 14.0 * s, rect.top() + 1.0 + 8.0 * s), p.muted);
    }
}

#[cfg(test)]
mod tests;
