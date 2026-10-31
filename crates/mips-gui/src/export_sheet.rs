//! The export preview sheet (WN §14.2, board `5-windows/WinExportSheet.png`):
//! File ▸ Export, the Export menu and the Report's "Export dump…" open it
//! before the system Save dialog.
//!
//! A modal (`scrim`, 1040 × 772 board px, lowered to stay inside the
//! workspace below the header, R25) titled "Export":
//!
//! * a stale banner while a loaded program is older than the source, with
//!   the `reports::stale_export_warning` text for the chosen export and an
//!   "Assemble F3" chip ([`ExportSheetEvent::Assemble`]; the sheet stays open
//!   and its preview refreshes once the new program is loaded);
//! * the list of exports (320 px) in the menu's three groups, each with its
//!   label and [`ExportKind::short_description`], greyed with the menu's
//!   reasons when unavailable;
//! * the preview: the file name, `{filter} (*.{ext}) · {size} · {n} lines`
//!   (`· after {n} instructions` for state exports), and a well with the
//!   first lines that fit, then "… {k} more lines in the file" or "end of
//!   file"; raw binary files as rows of bytes; the Memory range placeholder;
//!   an export error as an error notice (Save is then disabled);
//! * the footer: the file name field (the default name of the export, its
//!   extension appended when missing), a hint, Cancel and Save… / Choose
//!   range….
//!
//! The preview goes through [`export::export_machine`], the path the saved
//! file takes, so what the sheet shows is what is written. It is computed
//! once per [`PreviewKey`] (export, loaded program, instructions executed,
//! stale flag, source revision, register names), never assembles or loads
//! anything into the machine, and while a program runs it refreshes at most
//! four times a second.

use crate::commands::UiState;
use crate::dialogs::WindowCtx;
use crate::export::{self, ExportData, ExportKind, ListingOptions};
use crate::files;
use crate::menus;
use crate::reports;
use crate::run_loop::group_thousands;
use crate::theme::palette;
use crate::wb::banner;
use crate::wb::button::{ButtonKind, ButtonSize, DisabledTip, WbButton};
use crate::wb::input::{self, Field, FieldState};
use crate::wb::metrics::text_w;
use crate::wb::table::{dashed_rect, dashed_rule};
use crate::wb::text::{self, Weight};
use crate::wb::window::{self, CloseReason, ModalSpec, Scrim};
use crate::wb::{Icon, Role, TypeRole, focus, icons, metrics};
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Id, Key, Layout, Rect, Sense, Stroke, TextFormat, Ui, UiBuilder,
    Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use mips_core::AsmOptions;
use mips_core::Program;
use mips_core::assembler::assemble_report;
use std::path::PathBuf;
use std::sync::Arc;

/// The sheet's `egui` id.
pub const SHEET_ID: &str = "mips-export-sheet";
/// The sheet's size at the default text size (board px).
pub const SHEET_SIZE: Vec2 = vec2(1040.0, 772.0);
/// Width of the list of exports (board px).
pub const LIST_W: f32 = 320.0;
/// Height of the footer (board px).
pub const FOOTER_H: f32 = 58.0;
/// Width of the file name field (board px).
pub const FIELD_W: f32 = 240.0;
/// Height of the file name field (board px).
pub const FIELD_H: f32 = 30.0;

/// The list's group titles, one per [`ExportKind::MENU_GROUPS`] group.
pub const GROUP_TITLES: [&str; 3] = ["PROGRAM IMAGE", "MACHINE STATE · AS IT IS NOW", "LISTING"];
/// The stale banner's bold lead.
pub const STALE_TITLE: &str = "Source changed since assembling.";
/// The stale banner's chip.
pub const ASSEMBLE_CHIP: &str = "Assemble F3";
/// The footer's hint.
pub const SAVE_HINT: &str = "Save… opens the system Save dialog · nothing is re-assembled or reset";
/// The footer's hint for Memory range….
pub const RANGE_HINT: &str = "the range window opens next";
/// The footer's label of the file name field.
pub const FILE_NAME_LABEL: &str = "File name";
/// The primary button.
pub const SAVE_LABEL: &str = "Save…";
/// The primary button for Memory range….
pub const CHOOSE_RANGE_LABEL: &str = "Choose range…";
/// The Memory range placeholder's title.
pub const RANGE_TITLE: &str = "Choose the range next";
/// The Memory range placeholder's text.
pub const RANGE_TEXT: &str = "Memory range… opens its own window: start and end as addresses, labels or registers \
                              (0x10010000, results+8, $sp-16), then the format.";
/// The first line of a raw binary preview.
pub const RAW_HEADER: &str = "(binary file — shown as bytes, lowest address first)";
/// The well's last line once the whole file is shown.
pub const END_OF_FILE: &str = "end of file";
/// The preview of an export that does not assemble (nothing loaded).
pub const DOES_NOT_ASSEMBLE: &str = "The program does not assemble. Press F3 to see the errors.";
/// The preview of an empty export.
pub const NOTHING_TO_EXPORT: &str = "There was nothing to export.";
/// The file name field's hover text for Memory range….
pub const RANGE_NAME_TIP: &str = "The range window names the file after the range.";

/// Most rows of 16 bytes a raw binary preview shows.
pub const RAW_ROWS: usize = 8;
/// Most lines kept for the well (the well shows those that fit).
pub const PREVIEW_LINES: usize = 200;
/// Lines counted before the count says "more than".
pub const LINE_COUNT_CAP: usize = 1_000_000;
/// While a program runs, the preview refreshes at most this often (seconds).
pub const REFRESH_SECS: f64 = 0.25;

/// The sheet's state.
#[derive(Clone, Debug, Default)]
pub struct ExportSheet {
    /// The sheet is shown.
    pub open: bool,
    /// The format chosen.
    pub kind: Option<ExportKind>,
    /// The file name field, as typed.
    pub file_name: String,
    /// The user typed in the file name field (choosing another export then keeps the name).
    pub name_edited: bool,
    /// The preview of the chosen export, computed once per key.
    pub cache: PreviewCache,
    /// Where the last frame drew the sheet's parts (tests and shots).
    pub rects: SheetRects,
}

/// What the user did in the sheet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExportSheetEvent {
    Save {
        kind: ExportKind,
        file_name: String,
    },
    /// Pick a memory range first.
    ChooseRange,
    /// Assemble first (the build is stale or missing).
    Assemble,
    Cancel,
}

/// Where the last frame drew the sheet's parts.
#[derive(Clone, Debug)]
pub struct SheetRects {
    /// The window's body (below the title bar).
    pub body: Rect,
    /// Each export's row in the list.
    pub items: Vec<(ExportKind, Rect)>,
    /// The stale banner's Assemble F3 chip.
    pub chip: Option<Rect>,
    /// The preview's well (or placeholder / notice).
    pub well: Option<Rect>,
    pub field: Rect,
    pub cancel: Rect,
    pub primary: Rect,
    /// The well's lines drawn, and its last line ("… k more lines in the file" / "end of file").
    pub shown: Vec<String>,
    pub tail: String,
    /// The preview's header: the file name and its meta line.
    pub header: (String, String),
}

impl Default for SheetRects {
    fn default() -> Self {
        Self {
            body: Rect::NOTHING,
            items: Vec::new(),
            chip: None,
            well: None,
            field: Rect::NOTHING,
            cancel: Rect::NOTHING,
            primary: Rect::NOTHING,
            shown: Vec::new(),
            tail: String::new(),
            header: (String::new(), String::new()),
        }
    }
}

/// What a preview depends on: the export, the loaded program (its `Arc`
/// pointer, 0 when nothing is loaded), the instructions executed, whether the
/// loaded program is older than the source, the source revision (an export
/// assembled from the source when nothing is loaded) and the register names
/// of listings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewKey {
    pub kind: ExportKind,
    pub program: usize,
    pub executed: u64,
    pub stale: bool,
    pub revision: u64,
    pub reg_names: bool,
}

impl PreviewKey {
    /// The key of `kind`'s preview in the machine and document of `wcx`.
    pub fn of(kind: ExportKind, wcx: &WindowCtx) -> Self {
        let program = wcx.machine.program.as_ref().map_or(0, |p| Arc::as_ptr(p) as usize);
        Self {
            kind,
            program,
            executed: wcx.machine.stats.instructions,
            stale: program != 0 && wcx.doc.needs_assemble(),
            revision: wcx.doc.revision,
            reg_names: wcx.settings.reg_names,
        }
    }

    /// Only the instruction count differs (the program ran on).
    fn ran_on_from(&self, other: &PreviewKey) -> bool {
        PreviewKey { executed: other.executed, ..*self } == *other && self.executed != other.executed
    }
}

/// What the well shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewBody {
    /// A text file: its first lines and how many it has (`capped`: at least that many).
    Lines { lines: Vec<String>, total: usize, capped: bool },
    /// A binary file: its first rows of bytes and its length.
    Bytes { rows: Vec<String>, len: usize },
    /// Memory range…: the range window comes next.
    ChooseRange,
    /// The export cannot be made (the reason).
    Error(String),
}

/// A computed preview.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub body: PreviewBody,
    /// File size in bytes.
    pub size: usize,
    /// Instructions executed when it was made (state exports name it).
    pub executed: u64,
}

impl Preview {
    /// Why Save is disabled, if it is.
    pub fn error(&self) -> Option<&str> {
        match &self.body {
            PreviewBody::Error(msg) => Some(msg),
            _ => None,
        }
    }
}

/// The preview of the chosen export, kept until its key changes.
#[derive(Clone, Debug, Default)]
pub struct PreviewCache {
    entry: Option<(PreviewKey, Preview, f64)>,
    /// How many previews were computed (tests).
    pub runs: u64,
}

impl PreviewCache {
    /// The preview for `key` at time `now`: the cached one while the key is
    /// the same (or only the instruction count moved on, for less than
    /// [`REFRESH_SECS`]), else `compute()`'s.
    pub fn get(&mut self, key: PreviewKey, now: f64, compute: impl FnOnce() -> Preview) -> &Preview {
        let fresh = match &self.entry {
            Some((k, _, at)) => *k == key || (key.ran_on_from(k) && now - at < REFRESH_SECS),
            None => false,
        };
        if !fresh {
            self.runs += 1;
            self.entry = Some((key, compute(), now));
        }
        &self.entry.as_ref().expect("filled above").1
    }

    /// Forget the preview.
    pub fn clear(&mut self) {
        self.entry = None;
    }
}

/// Every export with whether it is available and why not, by the menu's
/// rules (WN §14.1): the same rows File ▸ Export draws.
pub fn availability(ui: &UiState) -> Vec<(ExportKind, Option<String>)> {
    let kinds = ExportKind::MENU_GROUPS.iter().flat_map(|g| g.iter().copied());
    kinds
        .zip(menus::export_rows(ui))
        .map(|(kind, row)| (kind, if row.enabled { None } else { Some(row.disabled_tooltip.unwrap_or_default()) }))
        .collect()
}

/// The stale banner's text for `kind`: `reports::stale_export_warning`
/// without its leading clause (the banner's bold lead says it).
pub fn stale_text(kind: ExportKind) -> String {
    let full = reports::stale_export_warning(kind.uses_machine_state());
    let rest = full.split_once(": ").map_or(full, |(_, rest)| rest);
    let mut chars = rest.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The file name to save as: the field's name with the export's extension
/// appended when it has none, or the default name when the field is empty.
pub fn final_file_name(typed: &str, kind: ExportKind, stem: &str) -> String {
    let typed = typed.trim();
    if typed.is_empty() {
        return kind.default_file_name(stem);
    }
    files::with_default_extension(PathBuf::from(typed), kind.extension()).to_string_lossy().into_owned()
}

/// The preview's meta line: `{filter} (*.{ext}) · {size} · {n} lines`, then
/// `· after {n} instructions` for state exports (raw binary files have no lines).
pub fn meta_text(kind: ExportKind, preview: &Preview) -> String {
    let mut meta = format!("{} (*.{}) · {}", kind.filter_name(), kind.extension(), export::describe_size(preview.size));
    if let PreviewBody::Lines { total, capped, .. } = &preview.body {
        let n = group_thousands(*total as u64);
        meta.push_str(&match (*capped, *total) {
            (true, _) => format!(" · more than {n} lines"),
            (false, 1) => " · 1 line".to_string(),
            (false, _) => format!(" · {n} lines"),
        });
    }
    if kind.uses_machine_state() {
        let n = preview.executed;
        let unit = if n == 1 { "instruction" } else { "instructions" };
        meta.push_str(&format!(" · after {} {unit}", group_thousands(n)));
    }
    meta
}

/// The preview of `data` (an export that worked).
pub fn preview_of(data: &ExportData, executed: u64) -> Preview {
    let body = match data {
        ExportData::Text(_) => {
            let (total, capped) = data.line_count(LINE_COUNT_CAP).unwrap_or((0, false));
            let lines = data.first_lines(PREVIEW_LINES).into_iter().map(str::to_owned).collect();
            PreviewBody::Lines { lines, total, capped }
        }
        ExportData::Bytes(bytes) => PreviewBody::Bytes { rows: export::byte_rows(bytes, RAW_ROWS), len: bytes.len() },
    };
    Preview { body, size: data.len(), executed }
}

/// Compute `kind`'s preview from the machine and document in `wcx`. Never
/// assembles into the machine: with nothing loaded, the program-only exports
/// are made from an assembled copy of the source, as saving them does.
pub fn compute_preview(kind: ExportKind, wcx: &WindowCtx) -> Preview {
    let executed = wcx.machine.stats.instructions;
    let error = |msg: String| Preview { body: PreviewBody::Error(msg), size: 0, executed };
    if kind == ExportKind::MemoryRange {
        return Preview { body: PreviewBody::ChooseRange, size: 0, executed };
    }
    let program: Arc<Program> = match &wcx.machine.program {
        Some(program) => program.clone(),
        None if kind.uses_machine_state() => return error(menus::EXPORT_NEEDS_STATE.to_string()),
        None => {
            let opts = AsmOptions {
                allow_pseudo: wcx.settings.allow_pseudo,
                delay_slots: wcx.settings.machine.delay_slots,
                file_name: wcx.file_label.to_string(),
                base_dir: wcx.doc.dir(),
            };
            match assemble_report(&wcx.doc.text, &opts).program {
                Some(program) => Arc::new(program),
                None => return error(DOES_NOT_ASSEMBLE.to_string()),
            }
        }
    };
    let opts = ListingOptions { reg_names: wcx.settings.reg_names };
    match export::export_machine(kind, &program, wcx.machine, opts) {
        Ok(data) if data.is_empty() => error(NOTHING_TO_EXPORT.to_string()),
        Ok(data) => preview_of(&data, executed),
        Err(msg) => error(msg),
    }
}

/// The sheet's size in board px: 1040 × 772, lowered so that, centred on the
/// screen, it stays inside the workspace below the header (R25).
pub fn sheet_size(ctx: &egui::Context, workspace: Rect) -> Vec2 {
    let s = metrics::metrics_ctx(ctx).s;
    let screen = ctx.content_rect();
    let mut height = SHEET_SIZE.y;
    if workspace.is_positive() && screen.is_positive() {
        let margin = 8.0 * s;
        let cy = screen.center().y;
        let room = 2.0 * (cy - workspace.top() - margin).min(workspace.bottom() - margin - cy);
        height = height.min((room / s).max(200.0));
    }
    vec2(SHEET_SIZE.x, height)
}

/// What the body did this frame.
enum Click {
    Select(ExportKind),
    Event(ExportSheetEvent),
}

impl ExportSheet {
    /// Open the sheet, optionally on a format.
    pub fn open(&mut self, kind: Option<ExportKind>) {
        self.open = true;
        self.kind = kind;
        self.file_name.clear();
        self.name_edited = false;
    }

    /// Close the sheet.
    pub fn close(&mut self) {
        self.open = false;
        self.cache.clear();
    }

    /// Draw the sheet while open; returns what the user did.
    pub fn show(&mut self, ctx: &egui::Context, wcx: &mut WindowCtx) -> Option<ExportSheetEvent> {
        if !self.open {
            return None;
        }
        let avail = availability(wcx.ui);
        let reason_of = |kind: ExportKind| avail.iter().find(|(k, _)| *k == kind).and_then(|(_, why)| why.clone());
        let kind = match self.kind {
            Some(kind) => kind,
            None => avail.iter().find(|(_, why)| why.is_none()).map_or(ExportKind::TextHex, |(k, _)| *k),
        };
        self.kind = Some(kind);
        let stem = files::stem(wcx.file_label);
        if !self.name_edited {
            self.file_name = kind.default_file_name(&stem);
        }
        let key = PreviewKey::of(kind, wcx);
        let preview = self.cache.get(key, wcx.now, || compute_preview(kind, wcx)).clone();
        if key.executed != preview.executed {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(REFRESH_SECS));
        }
        let view = View { kind, stale: key.stale, reason: reason_of(kind), preview, avail: &avail, stem };
        let spec = ModalSpec {
            id: Id::new(SHEET_ID),
            title: "Export",
            subtitle: None,
            size: sheet_size(ctx, wcx.workspace),
            scrim: Scrim::Normal,
            caption_above: None,
            close_on_backdrop: false,
            title_h: window::MODAL_TITLE_H,
            order: window::MODAL_ORDER,
            close_button: true,
            auto_height: false,
        };
        let (click, reason) = window::modal(ctx, spec, |_| {}, |ui| self.body(ui, &view));
        if reason != CloseReason::None {
            self.close();
            return Some(ExportSheetEvent::Cancel);
        }
        match click.flatten()? {
            Click::Select(kind) => {
                self.kind = Some(kind);
                ctx.request_repaint();
                None
            }
            Click::Event(ev) => {
                if ev != ExportSheetEvent::Assemble {
                    self.close();
                }
                Some(ev)
            }
        }
    }

    /// The banner, the list, the preview and the footer.
    fn body(&mut self, ui: &mut Ui, view: &View) -> Option<Click> {
        let s = metrics(ui).s;
        self.rects = SheetRects { body: ui.max_rect(), ..Default::default() };
        let full = self.rects.body;
        let mut click = None;
        if view.stale {
            let (clicked, chip) = stale_banner(ui, &stale_text(view.kind));
            self.rects.chip = Some(chip);
            if clicked {
                click = Some(Click::Event(ExportSheetEvent::Assemble));
            }
        }
        let footer_h = FOOTER_H * s;
        let top = ui.cursor().top();
        let middle = Rect::from_min_max(pos2(full.left(), top), pos2(full.right(), full.bottom() - footer_h));
        let footer = Rect::from_min_max(pos2(full.left(), middle.bottom()), full.max);
        let list_w = text_w(ui, LIST_W, false).min(middle.width() * 0.45);
        let list = Rect::from_min_max(middle.min, pos2(middle.left() + list_w, middle.bottom()));
        let right = Rect::from_min_max(pos2(list.right() + 1.0, middle.top()), middle.max);
        let p = palette(ui);
        ui.painter().vline(list.right() + 0.5, list.y_range(), Stroke::new(1.0, p.cell_border));

        if let Some(kind) = self.list(ui, list, view) {
            click = click.or(Some(Click::Select(kind)));
        }
        self.preview(ui, right, view);
        if let Some(ev) = self.footer(ui, footer, view) {
            click = click.or(Some(Click::Event(ev)));
        }
        if click.is_none()
            && let Some(kind) = arrow_selection(ui, view)
        {
            click = Some(Click::Select(kind));
        }
        click
    }

    /// The list of exports in the menu's groups; returns a clicked export.
    fn list(&mut self, ui: &mut Ui, rect: Rect, view: &View) -> Option<ExportKind> {
        let s = metrics(ui).s;
        let mut picked = None;
        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)));
        child.set_clip_rect(rect.intersect(ui.clip_rect()));
        egui::ScrollArea::vertical().id_salt("mips-export-sheet-list").auto_shrink([false, false]).show(
            &mut child,
            |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                ui.add_space(8.0 * s);
                for (g, group) in ExportKind::MENU_GROUPS.iter().enumerate() {
                    group_title(ui, GROUP_TITLES[g]);
                    for &kind in *group {
                        let reason = view.avail.iter().find(|(k, _)| *k == kind).and_then(|(_, why)| why.as_deref());
                        let (response, rect) = list_item(ui, kind, kind == view.kind, reason);
                        self.rects.items.push((kind, rect));
                        if response.clicked() && reason.is_none() {
                            picked = Some(kind);
                        }
                    }
                }
                ui.add_space(8.0 * s);
            },
        );
        picked
    }

    /// The preview column: header row, then the well, the placeholder or an error.
    fn preview(&mut self, ui: &mut Ui, rect: Rect, view: &View) {
        let s = metrics(ui).s;
        let inner = rect.shrink2(vec2(20.0, 14.0) * s);
        let gap = 10.0 * s;
        let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        let ui = &mut child;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        if let Some(reason) = &view.reason {
            let r = banner::notice(ui, Role::Info, Some(view.kind.sheet_label()), reason);
            self.rects.well = Some(r.rect);
            return;
        }
        if view.preview.body == PreviewBody::ChooseRange {
            self.rects.well = Some(range_placeholder(ui, inner));
            return;
        }
        let name = final_file_name(&self.file_name, view.kind, &view.stem);
        let meta = match view.preview.error() {
            Some(_) => format!("{} (*.{})", view.kind.filter_name(), view.kind.extension()),
            None => meta_text(view.kind, &view.preview),
        };
        header_row(ui, &name, &meta);
        self.rects.header = (name, meta);
        ui.add_space(gap);
        let well = Rect::from_min_max(ui.cursor().min, inner.max);
        self.rects.well = Some(well);
        match &view.preview.body {
            PreviewBody::Error(msg) => {
                banner::notice(ui, Role::Error, None, msg);
            }
            PreviewBody::Lines { lines, total, capped } => {
                let tail = |shown: usize| {
                    let k = total.saturating_sub(shown);
                    match (k, *capped) {
                        (_, true) => format!("… more than {} more lines in the file", group_thousands(k as u64)),
                        (0, false) => END_OF_FILE.to_string(),
                        (1, false) => "… 1 more line in the file".to_string(),
                        (k, false) => format!("… {} more lines in the file", group_thousands(k as u64)),
                    }
                };
                self.well(ui, well, lines, 0, &tail);
            }
            PreviewBody::Bytes { rows, len } => {
                let header = RAW_HEADER.replace('—', &text::glyph_or(ui.ctx(), '—', "-"));
                let lines: Vec<String> = [header, String::new()].into_iter().chain(rows.iter().cloned()).collect();
                let tail = |shown: usize| {
                    let k = len.saturating_sub(shown.saturating_sub(2) * 16);
                    match k {
                        0 => END_OF_FILE.to_string(),
                        1 => "… 1 more byte in the file".to_string(),
                        k => format!("… {} more bytes in the file", group_thousands(k as u64)),
                    }
                };
                self.well(ui, well, &lines, 2, &tail);
            }
            PreviewBody::ChooseRange => {}
        }
    }

    /// The well: `canvas` fill, 1 px `border`, padding 10 × 12, the lines
    /// that fit (Mono 11.5 on 18 px rows, no wrap, scrolling sideways) and
    /// the tail line. `keep` lines always show when there are more.
    fn well(&mut self, ui: &mut Ui, rect: Rect, lines: &[String], keep: usize, tail: &dyn Fn(usize) -> String) {
        let p = palette(ui);
        let s = metrics(ui).s;
        ui.painter().rect_filled(rect, 0.0, p.canvas);
        ui.painter().rect_stroke(rect, 0.0, Stroke::new(1.0, p.border), egui::StrokeKind::Inside);
        let inner = rect.shrink2(vec2(12.0, 10.0) * s);
        let row_h = 18.0 * text::scale(ui.style(), true);
        let tail_font = text::font(ui, TypeRole::Ui);
        let tail_h = ui.ctx().fonts_mut(|f| f.row_height(&tail_font)) + 4.0 * s;
        let fit = ((inner.height() - tail_h) / row_h).floor().max(0.0) as usize;
        let mut shown = fit.min(lines.len());
        if shown <= keep && lines.len() > keep {
            shown = (keep + 1).min(lines.len());
        }
        let font = text::font(ui, TypeRole::MonoSmall);
        let mut job = LayoutJob::default();
        for (i, line) in lines[..shown].iter().enumerate() {
            let text = if i + 1 < shown { format!("{line}\n") } else { line.clone() };
            job.append(
                &text,
                0.0,
                TextFormat { font_id: font.clone(), color: p.ink, line_height: Some(row_h), ..Default::default() },
            );
        }
        job.wrap = TextWrapping::no_max_width();
        let galley = ui.ctx().fonts_mut(|f| f.layout_job(job));
        // The galley rounds its rows to whole pixels, so its height (not
        // `shown × row_h`) is where the tail line goes, right under the last row.
        let lines_h = if shown == 0 { 0.0 } else { galley.size().y.min(shown as f32 * row_h) };
        let lines_rect = Rect::from_min_size(inner.min, vec2(inner.width(), lines_h.min(inner.height())));
        let mut child = ui.new_child(UiBuilder::new().max_rect(lines_rect).layout(Layout::top_down(Align::Min)));
        child.set_clip_rect(lines_rect.intersect(ui.clip_rect()));
        egui::ScrollArea::horizontal().id_salt("mips-export-sheet-well").auto_shrink([false, true]).show(
            &mut child,
            |ui| {
                let (r, _) = ui.allocate_exact_size(vec2(galley.size().x, lines_h), Sense::hover());
                ui.painter().galley(r.min, galley, p.ink);
            },
        );
        let tail_text = tail(shown);
        let laid =
            text::glyph_text(ui, TypeRole::Ui, &tail_text, p.faint, TextWrapping::truncate_at_width(inner.width()));
        laid.paint(ui.painter(), pos2(inner.left(), inner.top() + lines_h + 4.0 * s), p.faint);
        self.rects.shown = lines[..shown].to_vec();
        self.rects.tail = tail_text;
    }

    /// The footer: File name, the field, the hint, Cancel and the primary
    /// button over a dashed rule; returns Save / ChooseRange / Cancel.
    fn footer(&mut self, ui: &mut Ui, rect: Rect, view: &View) -> Option<ExportSheetEvent> {
        let p = palette(ui);
        let s = metrics(ui).s;
        dashed_rule(ui.painter(), rect.top() + 0.5, rect.x_range(), p.dashed);
        let row = rect.shrink2(vec2(18.0, 0.0) * s);
        let gap = 10.0 * s;
        let range = view.kind == ExportKind::MemoryRange;
        let blocked = view.reason.as_deref().or(view.preview.error());
        let primary_label = if range { CHOOSE_RANGE_LABEL } else { SAVE_LABEL };
        let mut out = None;

        let mut right = ui.new_child(UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
        right.spacing_mut().item_spacing.x = gap;
        let mut primary = WbButton::new(primary_label)
            .kind(ButtonKind::Accent)
            .size(ButtonSize::Footer)
            .enabled(blocked.is_none())
            .tooltip(view.kind.tooltip());
        if let Some(why) = blocked {
            primary = primary.disabled_tip(DisabledTip::Plain(why));
        }
        let primary = primary.show(&mut right);
        let cancel = WbButton::new("Cancel").kind(ButtonKind::Secondary).size(ButtonSize::Footer).show(&mut right);
        self.rects.primary = primary.rect;
        self.rects.cancel = cancel.rect;
        let right_w = right.min_rect().width();

        let left_rect = Rect::from_min_max(row.min, pos2(row.right() - right_w - gap, row.bottom()));
        let mut left = ui.new_child(UiBuilder::new().max_rect(left_rect).layout(Layout::left_to_right(Align::Center)));
        left.set_clip_rect(left_rect.intersect(ui.clip_rect()));
        left.spacing_mut().item_spacing.x = gap;
        let label = text::layout_glyphs(
            ui.ctx(),
            &[(FILE_NAME_LABEL, text_format(ui, TypeRole::Body13, Weight::SemiBold, p.ink))],
            TextWrapping::no_max_width(),
        );
        let (label_rect, _) = left.allocate_exact_size(label.size(), Sense::hover());
        label.paint(left.painter(), label_rect.min, p.ink);
        let field = input::text_field_h(
            &mut left,
            Field {
                text: &mut self.file_name,
                id_salt: Id::new("mips-export-sheet-file-name"),
                width: Some(text_w(ui, FIELD_W, true)),
                hint: "",
                state: if range { FieldState::Disabled } else { FieldState::Normal },
                role: TypeRole::Input,
            },
            FIELD_H,
        );
        self.rects.field = field.rect;
        if field.changed() {
            self.name_edited = true;
        }
        if range {
            field.on_hover_text(RANGE_NAME_TIP);
        } else if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && blocked.is_none() {
            out = Some(save_event(view.kind, &self.file_name, &view.stem));
        }
        let hint = if range { RANGE_HINT } else { SAVE_HINT };
        let room = (left.available_width()).max(1.0);
        let laid = text::glyph_text(&left, TypeRole::Ui, hint, p.muted, TextWrapping::truncate_at_width(room));
        let (hint_rect, hint_response) = left.allocate_exact_size(laid.size(), Sense::hover());
        laid.paint(left.painter(), hint_rect.min, p.muted);
        if laid.size().x >= room - 1.0 {
            hint_response.on_hover_text(hint);
        }

        if primary.clicked() {
            out = Some(if range {
                ExportSheetEvent::ChooseRange
            } else {
                save_event(view.kind, &self.file_name, &view.stem)
            });
        }
        if cancel.clicked() {
            out = Some(ExportSheetEvent::Cancel);
        }
        out
    }
}

/// What the body draws from.
struct View<'a> {
    kind: ExportKind,
    stale: bool,
    /// Why the chosen export is unavailable.
    reason: Option<String>,
    preview: Preview,
    avail: &'a [(ExportKind, Option<String>)],
    stem: String,
}

fn save_event(kind: ExportKind, typed: &str, stem: &str) -> ExportSheetEvent {
    ExportSheetEvent::Save { kind, file_name: final_file_name(typed, kind, stem) }
}

/// Up / Down move the selection to the previous / next available export
/// (unless a text field has the keyboard).
fn arrow_selection(ui: &Ui, view: &View) -> Option<ExportKind> {
    if ui.ctx().egui_wants_keyboard_input() {
        return None;
    }
    let (up, down) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown)));
    if !(up || down) {
        return None;
    }
    let enabled: Vec<ExportKind> = view.avail.iter().filter(|(_, why)| why.is_none()).map(|(k, _)| *k).collect();
    let at = enabled.iter().position(|k| *k == view.kind);
    let next = match (at, down) {
        (Some(i), true) => enabled.get(i + 1),
        (Some(i), false) => i.checked_sub(1).and_then(|i| enabled.get(i)),
        (None, _) => enabled.first(),
    };
    next.copied()
}

fn text_format(ui: &Ui, role: TypeRole, weight: Weight, color: Color32) -> TextFormat {
    TextFormat { font_id: text::font_weighted(ui, role, weight), color, ..Default::default() }
}

/// The stale banner: `warn_bg`, a 1 px `warn` rule below, padding 9 × 18, an
/// 18 px `warn` disc with a painted "!", the bold lead and the text (Body,
/// `warn_ink`), and the Assemble F3 chip at the right. Returns whether the
/// chip was clicked, and the chip's rect.
fn stale_banner(ui: &mut Ui, text_after: &str) -> (bool, Rect) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let c = Role::Warn.colors(&p);
    let pad = vec2(18.0, 9.0) * s;
    let gap = 10.0 * s;
    let disc = 18.0 * s;
    let width = ui.available_width();
    let line_h = 18.0 * text::scale(ui.style(), false);
    let fmt = |weight: Weight, color: Color32| TextFormat {
        line_height: Some(line_h),
        ..text_format(ui, TypeRole::Body, weight, color)
    };
    let chip = text::layout_glyphs(
        ui.ctx(),
        &[(ASSEMBLE_CHIP, text_format(ui, TypeRole::Body, Weight::SemiBold, p.ink))],
        TextWrapping::no_max_width(),
    );
    let chip_size = chip.size() + 2.0 * vec2(8.0, 2.0) * s + Vec2::splat(2.0);
    let room = (width - 2.0 * pad.x - disc - chip_size.x - 2.0 * gap).max(40.0);
    let lead = format!("{STALE_TITLE} ");
    let body = text::layout_glyphs(
        ui.ctx(),
        &[(&lead, fmt(Weight::Bold, c.ink)), (text_after, fmt(Weight::Regular, c.ink))],
        TextWrapping::wrap_at_width(room),
    );
    let inner_h = body.size().y.max(chip_size.y).max(disc);
    let (rect, _) = ui.allocate_exact_size(vec2(width, inner_h + 2.0 * pad.y), Sense::hover());
    let top = rect.top() + pad.y;
    let chip_rect = Rect::from_min_size(pos2(rect.right() - pad.x - chip_size.x, top), chip_size);
    let response = ui
        .interact(chip_rect, ui.id().with("mips-export-sheet-assemble"), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Assemble the source now (F3); the preview then shows the new program.");
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, ASSEMBLE_CHIP));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, c.bg);
        painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.warn));
        let center = pos2(rect.left() + pad.x + disc / 2.0, top + disc / 2.0);
        icons::disc(painter, center, disc / 2.0, p.warn, Icon::Warn, p.on_accent);
        body.paint(painter, pos2(rect.left() + pad.x + disc + gap, top), c.ink);
        let fill = if response.hovered() { p.raised } else { p.panel };
        painter.rect_filled(chip_rect, CornerRadius::same(p.btn_radius), fill);
        painter.rect_stroke(
            chip_rect,
            CornerRadius::same(p.btn_radius),
            Stroke::new(1.0, p.warn),
            egui::StrokeKind::Inside,
        );
        chip.paint(painter, chip_rect.center() - chip.size() / 2.0, p.ink);
        focus::ring(ui, &response);
    }
    (response.clicked(), chip_rect)
}

/// A group title of the list: padding 8 18 4, MenuGroup role in `label`.
fn group_title(ui: &mut Ui, title: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let laid = text::glyph_text(ui, TypeRole::MenuGroup, title, p.label, TextWrapping::no_max_width());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), laid.size().y + 12.0 * s), Sense::hover());
    laid.paint(ui.painter(), pos2(rect.left() + 18.0 * s, rect.top() + 8.0 * s), p.label);
}

/// One export in the list: padding 7 × 18, its label (13.5, 700 when
/// selected, else 500) over its description (12/16 `muted`, at most two
/// lines); the selected one on `field` with a 4 px `accent` bar. Greyed with
/// the reason as hover text when unavailable.
fn list_item(ui: &mut Ui, kind: ExportKind, selected: bool, reason: Option<&str>) -> (egui::Response, Rect) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let pad = vec2(18.0, 7.0) * s;
    let width = ui.available_width();
    let room = (width - 2.0 * pad.x).max(40.0);
    let enabled = reason.is_none();
    let (ink, muted) = if enabled { (p.ink, p.muted) } else { (p.disabled, p.disabled) };
    let weight = if selected { Weight::Bold } else { Weight::Medium };
    let label = text::layout_glyphs(
        ui.ctx(),
        &[(kind.sheet_label(), text_format(ui, TypeRole::MenuItem, weight, ink))],
        TextWrapping::truncate_at_width(room),
    );
    let desc_font = text::font(ui, TypeRole::Ui);
    let desc_format = TextFormat {
        font_id: desc_font.clone(),
        color: muted,
        line_height: Some(16.0 / 12.0 * desc_font.size),
        ..Default::default()
    };
    let mut wrap = TextWrapping::wrap_at_width(room);
    wrap.max_rows = 2;
    let desc = text::layout_glyphs(ui.ctx(), &[(kind.short_description(), desc_format)], wrap);
    let gap = 2.0 * s;
    let height = label.size().y + gap + desc.size().y + 2.0 * pad.y;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    let response = if enabled {
        response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(kind.tooltip())
    } else {
        response.on_hover_text(reason.unwrap_or_default())
    };
    response.widget_info(|| WidgetInfo::selected(WidgetType::SelectableLabel, enabled, selected, kind.sheet_label()));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, 0.0, p.field);
            painter.rect_filled(Rect::from_min_size(rect.min, vec2(4.0 * s, rect.height())), 0.0, p.accent);
        } else if enabled && response.hovered() {
            painter.rect_filled(rect, 0.0, p.raised);
        }
        label.paint(painter, rect.min + pad, ink);
        desc.paint(painter, pos2(rect.left() + pad.x, rect.top() + pad.y + label.size().y + gap), muted);
        focus::ring(ui, &response);
    }
    (response, rect)
}

/// The preview's header: the file name (Mono 14, bold) and the meta line
/// (Body, `muted`, cut with "…").
fn header_row(ui: &mut Ui, name: &str, meta: &str) {
    let p = palette(ui);
    let s = metrics(ui).s;
    let width = ui.available_width();
    let mut font = text::font_weighted(ui, TypeRole::Mono, Weight::Bold);
    font.size *= 14.0 / text::spec(TypeRole::Mono).mock_px;
    let name_laid = text::layout_glyphs(
        ui.ctx(),
        &[(name, TextFormat { font_id: font, color: p.ink, ..Default::default() })],
        TextWrapping::truncate_at_width(width * 0.6),
    );
    let gap = 10.0 * s;
    let meta_laid = text::glyph_text(
        ui,
        TypeRole::Body,
        meta,
        p.muted,
        TextWrapping::truncate_at_width((width - name_laid.size().x - gap).max(1.0)),
    );
    let h = name_laid.size().y.max(meta_laid.size().y);
    let (rect, _) = ui.allocate_exact_size(vec2(width, h), Sense::hover());
    // Baselines line up (the board's `align-items: baseline`) closely enough at the bottom.
    name_laid.paint(ui.painter(), pos2(rect.left(), rect.bottom() - name_laid.size().y), p.ink);
    meta_laid.paint(
        ui.painter(),
        pos2(rect.left() + name_laid.size().x + gap, rect.bottom() - meta_laid.size().y - 1.0 * s),
        p.muted,
    );
}

/// The Memory range placeholder: a dashed `border` box filling `rect` with
/// "Choose the range next" (15, bold) over the explanation (13.5/20 `body`),
/// centred. Returns the box.
fn range_placeholder(ui: &mut Ui, rect: Rect) -> Rect {
    let p = palette(ui);
    let s = metrics(ui).s;
    let (rect, _) = ui.allocate_exact_size(rect.size(), Sense::hover());
    dashed_rect(ui.painter(), rect.shrink(0.5), Stroke::new(1.0, p.border));
    let room = (rect.width() - 120.0 * s).max(80.0);
    let centered = |runs: &[(&str, TextFormat)]| {
        let mut job = LayoutJob::default();
        for (t, f) in runs {
            job.append(t, 0.0, f.clone());
        }
        job.wrap = TextWrapping::wrap_at_width(room);
        job.halign = Align::Center;
        ui.ctx().fonts_mut(|f| f.layout_job(job))
    };
    let title = centered(&[(RANGE_TITLE, text_format(ui, TypeRole::ReportTitle, Weight::Bold, p.ink))]);
    let body_font = text::font(ui, TypeRole::MenuItem);
    let line = 20.0 / 13.5 * body_font.size;
    let body = centered(&[(
        RANGE_TEXT,
        TextFormat { font_id: body_font, color: p.body, line_height: Some(line), ..Default::default() },
    )]);
    let gap = 8.0 * s;
    let total = title.size().y + gap + body.size().y;
    let top = rect.center().y - total / 2.0;
    ui.painter().galley(pos2(rect.center().x, top), title, p.ink);
    ui.painter().galley(pos2(rect.center().x, top + total - body.size().y), body, p.body);
    rect
}

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;
