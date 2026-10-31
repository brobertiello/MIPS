//! Editor chrome (WA §3.3.1–3.3.4, §3.3.8, §7.1): the 34 px file tab strip
//! with the include tabs and the save note, the one-row find / replace bar
//! (regex via `regex-lite`), the go-to-line bar with its past-the-end hint,
//! the notice strips, the 28 px footer and the read-only view of an
//! included file.
//!
//! Every control the old in-panel toolbar had lives elsewhere now: Find,
//! Undo and Redo in the header, Comment in the Edit menu and Ctrl+/, the
//! caret position and line count in the footer, Follow PC in the footer.

use super::{Action, Bar, EditorPanel, LOCKED_HINT, PanelCtx, Selection, editor_selection, ops, search};
use crate::clock;
use crate::document::{Document, UNTITLED};
use crate::files;
use crate::include_viewer::ViewerEvent;
use crate::include_viewer::body::{IncludeBodyCtx, IncludeScroll, include_body};
use crate::panels::Tab;
use crate::run_loop::group_thousands;
use crate::run_state::Phase;
use crate::theme::{Palette, palette};
use crate::wb::chip::{self, ChipKind};
use crate::wb::input::{FieldState, field_look};
use crate::wb::menu::{self, MenuItem};
use crate::wb::text::{self, GlyphText, Weight};
use crate::wb::{Icon, Role, TypeRole, banner, button, icons, metrics, table};
use eframe::egui::text::TextWrapping;
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, Id, Layout, Margin, Rect, Response, RichText, Sense, Stroke,
    StrokeKind, Ui, UiBuilder, Vec2, pos2, vec2,
};
use mips_core::syscalls::TextEncoding;
use mips_core::{Diagnostic, SourceLoc, Status};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

/// Height of the file tab strip (board px × chrome scale).
pub const TAB_STRIP_PX: f32 = 34.0;
/// Height of the find and go-to bars.
pub const BAR_PX: f32 = 36.0;
/// Height of the footer.
pub const FOOTER_PX: f32 = 28.0;
/// Widest file tab (board px of text width).
pub const TAB_MAX_PX: f32 = 190.0;
/// Width of the find, replace and go-to fields (board px of text width).
pub const FIND_FIELD_PX: f32 = 150.0;
pub const REPLACE_FIELD_PX: f32 = 130.0;
pub const GOTO_FIELD_PX: f32 = 70.0;
/// Height of the bars' fields.
pub const FIELD_H_PX: f32 = 24.0;
/// The find bar's fields shrink to at most this share of their width to make
/// room for the tip (at 1440 px the W toggle and ⏶ ⏷, which the board leaves
/// out, take the room otherwise).
pub const TIP_MIN_FIELD_SCALE: f32 = 0.85;

/// The tip at the right of the find bar.
pub const FIND_TIP: &str = "Esc closes \u{b7} Ctrl+G go to line";
/// The placeholder of the replace field.
pub const REPLACE_HINT: &str = "with\u{2026}";
/// The footer's Latin-1 item and its tooltip.
pub const LATIN1: &str = "Latin-1";
pub const LATIN1_TIP: &str = "Strings are stored one byte per character (Latin-1, as in MARS); characters above \
                              U+00FF can\u{2019}t be stored.";
/// The notice while the program runs.
pub const RUNNING_NOTICE: &str = "The program is running, so the source is read-only. Pause (F6) to edit it.";
/// The notice when the source changed under a paused program.
pub const STALE_NOTICE: &str =
    "Source changed since last assemble: the simulator is still running the previous version.";
/// Why the replace links are off in an included file.
pub const INCLUDE_READ_ONLY: &str = "Included files are read-only here: open the file to edit it.";
/// The tooltip of the main tab of a document that was never saved.
pub const NOT_ON_DISK: &str = "Not saved to disk yet";

/// Which file the code area shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum View {
    /// The document.
    #[default]
    Main,
    /// The included file with this name, read-only.
    Include(String),
}

/// One `.include`d file of the document, as a tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IncludeTab {
    /// Its index in the build's file list.
    pub file: u16,
    pub name: String,
    pub path: Option<PathBuf>,
}

/// An included file as read from disk.
#[derive(Clone, Debug)]
struct Loaded {
    text: Result<String, String>,
    modified: Option<SystemTime>,
    checked_at: f64,
}

/// Seconds between two looks at an included file's modification time.
const RECHECK_SECS: f64 = 1.0;

/// The chrome's state from frame to frame.
#[derive(Default)]
pub struct ChromeState {
    /// The file shown.
    pub view: View,
    /// Scroll and caret of each include tab (by file name).
    pub scrolls: HashMap<String, IncludeScroll>,
    /// Bring this line of the shown include into view next frame.
    pub scroll_to: Option<u32>,
    /// Included files read so far.
    loaded: HashMap<PathBuf, Loaded>,
    /// The main editor's caret and scroll offset when an include tab was opened.
    main_view: Option<(Option<Selection>, Vec2)>,
    /// The help token under the pointer (footer `pointer on {token}`, status hint).
    pub hover_token: Option<String>,
    /// The hovered token or problem span (row, columns) and since when, for the hover card's delay.
    pub hover_key: Option<(usize, std::ops::Range<usize>)>,
    pub hover_since: f64,
    /// The document whose lossy-bytes notice was dismissed.
    lossy_dismissed: Option<u64>,
    /// Whether a string literal holds a non-ASCII character: (doc id, revision, answer).
    latin1: Option<(u64, u64, bool)>,
    /// The line count the go-to bar works with (the file shown).
    pub goto_lines: usize,
    /// Width of the find bar's row without its two fields, as of last frame.
    find_fixed_w: f32,
}

impl ChromeState {
    /// Forget everything that belongs to the previous document.
    pub fn new_document(&mut self) {
        self.view = View::Main;
        self.scrolls.clear();
        self.scroll_to = None;
        self.loaded.clear();
        self.main_view = None;
        self.hover_token = None;
        self.hover_key = None;
    }

    /// The text of an included file (read again when it changed on disk).
    pub fn text_of(&mut self, path: &PathBuf, now: f64) -> &Result<String, String> {
        let stale = match self.loaded.get(path) {
            None => true,
            Some(l) => now - l.checked_at >= RECHECK_SECS && files_modified(path) != l.modified,
        };
        if stale {
            let text = files::read_source(path).map(|s| s.text).map_err(|e| files::describe_io_error(&e));
            self.loaded.insert(path.clone(), Loaded { text, modified: files_modified(path), checked_at: now });
        } else if let Some(l) = self.loaded.get_mut(path)
            && now - l.checked_at >= RECHECK_SECS
        {
            l.checked_at = now;
        }
        &self.loaded[path].text
    }
}

fn files_modified(path: &std::path::Path) -> Option<SystemTime> {
    crate::document::modified_time(path)
}

// ---------------------------------------------------------------- pure models

/// The included files of `doc`: from the as-you-type check, else from the last build.
pub fn include_tabs(doc: &Document) -> Vec<IncludeTab> {
    let files = if doc.live.files.len() > 1 {
        doc.live.files.as_slice()
    } else {
        doc.last_build.as_ref().map_or(&[][..], |b| b.files.as_slice())
    };
    files
        .iter()
        .enumerate()
        .skip(1)
        .map(|(i, f)| IncludeTab { file: i as u16, name: f.name.clone(), path: f.path.clone() })
        .collect()
}

/// The name of the document's tab: its file name, or the name the shell
/// assembled it under (an example), else `untitled.asm`.
pub fn main_name(doc: &Document) -> String {
    if doc.path.is_some() {
        return doc.file_name();
    }
    let checked = doc.live.files.first().or_else(|| doc.last_build.as_ref().and_then(|b| b.files.first()));
    checked.map(|f| f.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| UNTITLED.to_string())
}

/// The label of an include tab: `{name} · included, read-only`, shortened
/// to `{name} · read-only` when the program has more than two includes.
pub fn include_label(name: &str, includes: usize) -> String {
    if includes > 2 { format!("{name} \u{b7} read-only") } else { format!("{name} \u{b7} included, read-only") }
}

/// `hh:mm` of `t`, or "2 min ago" when the local time is unknown.
fn time_of(t: SystemTime, now: SystemTime) -> String {
    clock::hh_mm(t).unwrap_or_else(|| clock::ago(t, now))
}

/// The save note at the right of the tab strip (WA §3.3.1), first match wins.
pub fn save_note(doc: &Document, now: SystemTime) -> String {
    let converted = doc.encoding != TextEncoding::Utf8;
    if doc.path.is_none() {
        return "not saved yet".to_string();
    }
    if converted && !doc.dirty {
        let mut note = doc.opened_at.map(|t| format!("opened {}", time_of(t, now))).unwrap_or_default();
        if doc.crlf {
            note.push_str(" \u{b7} CRLF kept");
        }
        note.push_str(" \u{b7} saves as UTF-8");
        return note.trim_start_matches(" \u{b7} ").to_string();
    }
    if doc.dirty {
        if let Some(t) = doc.draft_saved_at {
            return format!("auto-saved draft {} \u{b7} Ctrl+S to save", time_of(t, now));
        }
        return match doc.unsaved_edits() {
            Some(1) => "1 unsaved edit".to_string(),
            Some(n) if n > 0 => format!("{} unsaved edits", group_thousands(n)),
            _ => "unsaved edits".to_string(),
        };
    }
    match (doc.saved_at, doc.draft_saved_at) {
        (Some(t), _) => format!("saved {}", time_of(t, now)),
        (None, Some(t)) => format!("auto-saved {}", time_of(t, now)),
        (None, None) => String::new(),
    }
}

/// The go-to bar's live hint while the typed number is past the end:
/// `{n} is past the end — Go jumps to line {lines}`.
pub fn goto_hint(input: &str, lines: usize) -> Option<String> {
    let n: u64 = input.trim().parse().ok()?;
    (n > lines as u64).then(|| {
        format!("{} is past the end \u{2014} Go jumps to line {}", group_thousands(n), group_thousands(lines as u64))
    })
}

/// How many lines a file has, as people count them (and as the Messages
/// log's `Opened {name} ({n} lines)` does): the empty line after a final
/// newline does not count; a blank file has one line.
pub fn file_lines(text: &str) -> usize {
    text.lines().count().max(1)
}

/// The line Enter goes to: the typed number clamped to the file, else the last line.
pub fn goto_target(input: &str, lines: usize) -> usize {
    ops::parse_line_number(input, lines).unwrap_or(lines.max(1))
}

/// Whether a string literal of `text` holds a character above U+007F
/// (stored one byte per character, Latin-1).
pub fn has_latin1(text: &str) -> bool {
    if text.is_ascii() {
        return false;
    }
    text.lines().any(|line| {
        if line.is_ascii() {
            return false;
        }
        let (mut quote, mut escaped) = (None::<char>, false);
        for c in line.chars() {
            match quote {
                None if c == '#' => return false,
                None if c == '"' || c == '\'' => quote = Some(c),
                None => {}
                Some(_) if escaped => {
                    escaped = false;
                    if !c.is_ascii() {
                        return true;
                    }
                }
                Some(_) if c == '\\' => escaped = true,
                Some(q) if c == q => quote = None,
                Some(_) if !c.is_ascii() => return true,
                Some(_) => {}
            }
        }
        false
    })
}

/// The 1-based line of `main` that includes `name`, if one names it.
pub fn include_line(main: &str, name: &str) -> Option<u32> {
    main.lines()
        .position(|l| {
            let code = l.split('#').next().unwrap_or("").trim_start();
            code.starts_with(".include") && code.contains(name)
        })
        .map(|i| i as u32 + 1)
}

/// The notice over an included file (WA §3.3.4).
pub fn include_notice(name: &str, main: &str, line: Option<u32>) -> String {
    match line {
        Some(n) => {
            format!("{name} is included by {main} (line {n}). It is read-only here \u{2014} open it to edit it.")
        }
        None => format!("{name} is included by {main}. It is read-only here \u{2014} open it to edit it."),
    }
}

/// The first sentence of the converted-encoding warning (`files::SourceText::open_warning`).
pub fn encoding_notice_text(name: &str, encoding: TextEncoding) -> String {
    format!("{name} was saved as {}; it was converted and will be saved as UTF-8.", encoding.describe())
}

/// The lossy-bytes notice.
pub fn lossy_notice_text(name: &str) -> String {
    format!(
        "{name} contains bytes that are not valid UTF-8 text; they are shown as \u{FFFD}. Saving will write \
         them that way."
    )
}

/// "1 error" / "212 errors".
pub fn count_text(n: usize, one: &str, many: &str) -> String {
    format!("{} {}", group_thousands(n as u64), if n == 1 { one } else { many })
}

// ---------------------------------------------------------------- small widgets

/// A bar field: a frameless `TextEdit` with the absolute `id` in a painted
/// box (1 px `border`; 2 px `accent` when focused, 2 px `error` when invalid).
pub fn bar_field(ui: &mut Ui, text: &mut String, id: Id, width: f32, hint: &str, state: FieldState) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let font = text::font(ui, TypeRole::CodeHint);
    let height = (FIELD_H_PX * s).round();
    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let (fill, _, color) = field_look(state, &p);
    let radius = CornerRadius::same(p.btn_radius.min(3));
    ui.painter().rect_filled(rect, radius, fill);
    let pad = 6.0 * s;
    let row = ui.fonts_mut(|f| f.row_height(&font));
    let inner = Rect::from_center_size(rect.center(), vec2((width - 2.0 * pad).max(1.0), row));
    let edit = egui::TextEdit::singleline(text)
        .id(id)
        .font(font.clone())
        .text_color(color)
        .hint_text(RichText::new(hint).font(font).color(p.faint))
        .frame(egui::Frame::NONE)
        .margin(Margin::ZERO)
        .desired_width(inner.width());
    let response = ui.place(inner, edit.interactive(state != FieldState::Disabled));
    let shown = if state == FieldState::Normal && response.has_focus() { FieldState::Focus } else { state };
    let (_, border, _) = field_look(shown, &p);
    ui.painter().rect_stroke(rect, radius, border, StrokeKind::Inside);
    response
}

/// A text link of a bar (`Replace`, `All`): `accent`, underlined on hover;
/// `disabled` and inert when off, its tooltip saying why.
pub fn bar_link(ui: &mut Ui, text: &str, enabled: bool, tip: &str) -> Response {
    let p = palette(ui);
    let color = if enabled { p.accent } else { p.disabled };
    let laid = ui_text(ui, text, Weight::Regular, color);
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(laid.size(), sense);
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, color);
        if enabled && response.hovered() {
            ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, color));
        }
    }
    crate::wb::focus::ring(ui, &response);
    let response = if enabled { response.on_hover_cursor(CursorIcon::PointingHand) } else { response };
    response.on_hover_text(tip)
}

/// A small painted icon button (prev / next match, close).
pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let side = (16.0 * s).round();
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(rect, CornerRadius::same(p.btn_radius.min(3)), p.field);
        }
        let color = if response.hovered() { p.ink } else { p.muted };
        icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(9.0, 9.0) * s), icon, color);
    }
    crate::wb::focus::ring(ui, &response);
    response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tip)
}

/// A label in the Ui role (12 px) of `weight` and `color`, glyphs painted.
fn ui_text(ui: &Ui, text: &str, weight: Weight, color: Color32) -> GlyphText {
    let format = text::format_with(text::font_weighted(ui, TypeRole::Ui, weight), TypeRole::Ui, color);
    text::layout_glyphs(ui.ctx(), &[(text, format)], TextWrapping::no_max_width())
}

/// A find option toggle (WA §3.3.2): Ui-role text, padding 1 × 6, a 1 px
/// `border` box; on = a 1 px `accent` box on `field`.
pub fn toggle(ui: &mut Ui, on: &mut bool, label: &str) -> Response {
    let p = palette(ui);
    let s = metrics(ui).s;
    let laid = ui_text(ui, label, Weight::Regular, p.ink);
    let size = vec2(laid.size().x + 12.0 * s, (20.0 * s).round());
    let (rect, mut response) = ui.allocate_exact_size(size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let state = *on;
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, state, label));
    if ui.is_rect_visible(rect) {
        let (fill, line) = match (state, response.hovered()) {
            (true, _) => (p.field, p.accent),
            (false, true) => (p.btn_hover, p.border),
            (false, false) => (p.raised, p.border),
        };
        let radius = CornerRadius::same(p.btn_radius.min(3));
        ui.painter().rect(rect, radius, fill, Stroke::new(1.0, line), StrokeKind::Inside);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, p.ink);
        crate::wb::focus::ring(ui, &response);
    }
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// A label in the Ui role of `weight` and `color`, glyphs painted.
fn label(ui: &mut Ui, text: &str, weight: Weight, color: Color32, sense: Sense) -> Response {
    let laid = ui_text(ui, text, weight, color);
    put_text(ui, &laid, color, sense)
}

/// Allocate and paint `laid` in `color`.
fn put_text(ui: &mut Ui, laid: &GlyphText, color: Color32, sense: Sense) -> Response {
    let (rect, response) = ui.allocate_exact_size(laid.size(), sense);
    if ui.is_rect_visible(rect) {
        laid.paint(ui.painter(), rect.min, color);
    }
    response
}

// ---------------------------------------------------------------- the panel's chrome

/// What a click in the tab strip asked for.
enum TabClick {
    Main,
    Include(String),
}

impl EditorPanel {
    /// The name of the include shown, if one is (and still exists).
    pub(super) fn shown_include(&self, tabs: &[IncludeTab]) -> Option<IncludeTab> {
        match &self.chrome.view {
            View::Main => None,
            View::Include(name) => tabs.iter().find(|t| &t.name == name).cloned(),
        }
    }

    /// Open the include tab `name` (at `line`), remembering the main editor's caret and scroll.
    pub(super) fn open_include(&mut self, ctx: &egui::Context, name: &str, line: Option<u32>) {
        if self.chrome.view == View::Main {
            let offset = self
                .code
                .view
                .and_then(|v| egui::scroll_area::State::load(ctx, v.scroll_id))
                .map_or(Vec2::ZERO, |s| s.offset);
            self.chrome.main_view = Some((editor_selection(ctx), offset));
        }
        self.chrome.view = View::Include(name.to_string());
        if let Some(line) = line {
            self.chrome.scroll_to = Some(line);
            self.chrome.scrolls.entry(name.to_string()).or_default().caret_line = Some(line);
        }
        self.find.key = None;
        self.find.current = None;
        self.popover.dismiss();
    }

    /// Back to the document, with its caret and scroll position as they were.
    pub(super) fn show_main(&mut self, ctx: &egui::Context) {
        if self.chrome.view == View::Main {
            return;
        }
        self.chrome.view = View::Main;
        self.find.key = None;
        self.find.current = None;
        if let Some((sel, offset)) = self.chrome.main_view.take() {
            if let Some(sel) = sel {
                self.pending_selection = Some(sel);
            }
            if let Some(v) = self.code.view {
                let mut state = egui::scroll_area::State::load(ctx, v.scroll_id).unwrap_or_default();
                state.offset = offset;
                state.store(ctx, v.scroll_id);
            }
        }
        self.focus_editor = true;
    }

    /// The 34 px file tab strip and the save note.
    pub(super) fn file_tabs(&mut self, ui: &mut Ui, cx: &mut PanelCtx, tabs: &[IncludeTab]) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let width = ui.available_width();
        let height = (TAB_STRIP_PX * s).round();
        let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, p.panel);

        let note = save_note(cx.doc, SystemTime::now());
        let note_laid = ui_text(ui, &note, Weight::Regular, p.muted);
        let note_pad = 14.0 * s;
        let note_w = if note.is_empty() { 0.0 } else { note_laid.size().x + 2.0 * note_pad };

        let main = main_name(cx.doc);
        let viewing = self.shown_include(tabs);
        let pad = 12.0 * s;
        let max_w = crate::wb::metrics::text_w(ui, TAB_MAX_PX, false);
        let font = |active: bool| {
            text::font_weighted(ui, TypeRole::Body, if active { Weight::SemiBold } else { Weight::Regular })
        };
        let dot_w = 6.0 * s + 7.0 * s;
        // Lay out every tab's label, cut to the widest tab.
        let tab_label = |label: &str, active: bool, extra: f32| {
            let color = if active { p.ink } else { p.muted };
            let format = text::format_with(font(active), TypeRole::Body, color);
            let room = (max_w - 2.0 * pad - extra).max(20.0);
            text::layout_glyphs(ui.ctx(), &[(label, format)], TextWrapping::truncate_at_width(room))
        };
        let main_active = viewing.is_none();
        let main_laid = tab_label(&main, main_active, if cx.doc.dirty { dot_w } else { 0.0 });
        let main_w = main_laid.size().x + 2.0 * pad + if cx.doc.dirty { dot_w } else { 0.0 };
        let labels: Vec<(IncludeTab, GlyphText)> = tabs
            .iter()
            .map(|t| {
                let active = viewing.as_ref().is_some_and(|v| v.name == t.name);
                (t.clone(), tab_label(&include_label(&t.name, tabs.len()), active, 0.0))
            })
            .collect();
        // Which includes fit; the shown one always does.
        let more_w = |n: usize| {
            if n == 0 {
                0.0
            } else {
                ui_text(ui, &format!("+{n} more include \u{25be}"), Weight::Regular, p.muted).size().x + 2.0 * pad
            }
        };
        let room = width - note_w - main_w;
        let mut shown: Vec<usize> = Vec::new();
        let mut used = 0.0;
        for (i, (_, laid)) in labels.iter().enumerate() {
            let w = laid.size().x + 2.0 * pad;
            let hidden_after = labels.len() - i - 1;
            if used + w + more_w(hidden_after) <= room {
                shown.push(i);
                used += w;
            } else {
                break;
            }
        }
        if let Some(v) = &viewing
            && let Some(i) = labels.iter().position(|(t, _)| t.name == v.name)
            && !shown.contains(&i)
        {
            shown.pop();
            shown.push(i);
        }
        let hidden: Vec<usize> = (0..labels.len()).filter(|i| !shown.contains(i)).collect();

        let mut click = None;
        let mut x = rect.left();
        let id = ui.id().with("mips_editor_file_tabs");
        let tab_rect = |x: f32, w: f32| Rect::from_min_max(pos2(x, rect.top()), pos2(x + w, rect.bottom()));
        // The main tab.
        {
            let r = tab_rect(x, main_w);
            let response = ui.interact(r, id.with("main"), Sense::click());
            paint_tab(&painter, r, main_active, &p, s);
            crate::wb::focus::ring(ui, &response);
            let color = if main_active { p.ink } else { p.muted };
            let pos = pos2(r.left() + pad, r.center().y - main_laid.size().y / 2.0);
            main_laid.paint(&painter, pos, color);
            if cx.doc.dirty {
                let c = pos2(pos.x + main_laid.size().x + 6.0 * s + 3.5 * s, r.center().y);
                icons::paint(&painter, Rect::from_center_size(c, vec2(7.0, 7.0) * s), Icon::Dot, p.label);
            }
            let tip = cx.doc.path.as_ref().map_or_else(|| NOT_ON_DISK.to_string(), |p| p.display().to_string());
            if response.on_hover_text(tip).clicked() {
                click = Some(TabClick::Main);
            }
            x += main_w;
        }
        for &i in &shown {
            let (tab, laid) = &labels[i];
            let w = laid.size().x + 2.0 * pad;
            let r = tab_rect(x, w);
            let active = viewing.as_ref().is_some_and(|v| v.name == tab.name);
            let response = ui.interact(r, id.with(("include", i)), Sense::click());
            paint_tab(&painter, r, active, &p, s);
            crate::wb::focus::ring(ui, &response);
            let color = if active { p.ink } else { p.muted };
            laid.paint(&painter, pos2(r.left() + pad, r.center().y - laid.size().y / 2.0), color);
            let tip = tab.path.as_ref().map_or_else(|| tab.name.clone(), |p| p.display().to_string());
            if response.on_hover_text(tip).clicked() {
                click = Some(TabClick::Include(tab.name.clone()));
            }
            x += w;
        }
        if !hidden.is_empty() {
            let label = format!("+{} more include \u{25be}", hidden.len());
            let laid = ui_text(ui, &label, Weight::Regular, p.muted);
            let r = tab_rect(x, laid.size().x + 2.0 * pad);
            let response = ui
                .interact(r, id.with("more"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("The other included files");
            if response.hovered() {
                painter.rect_filled(r.shrink2(vec2(0.0, 1.0)), 0.0, p.raised);
            }
            laid.paint(&painter, pos2(r.left() + pad, r.center().y - laid.size().y / 2.0), p.muted);
            crate::wb::focus::ring(ui, &response);
            egui::Popup::menu(&response).frame(menu::menu_frame(&p)).gap(2.0).show(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for &i in &hidden {
                    let tab = &labels[i].0;
                    let tip = tab.path.as_ref().map(|p| p.display().to_string()).unwrap_or_default();
                    if menu::item(ui, MenuItem::new(&tab.name).tooltip(&tip)).clicked() {
                        click = Some(TabClick::Include(tab.name.clone()));
                        ui.close();
                    }
                }
            });
        }
        if !note.is_empty() {
            let pos = pos2(rect.right() - note_pad - note_laid.size().x, rect.center().y - note_laid.size().y / 2.0);
            note_laid.paint(&painter, pos, p.muted);
        }
        painter.hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, p.rule.color));
        match click {
            Some(TabClick::Main) => self.show_main(ui.ctx()),
            Some(TabClick::Include(name)) if viewing.as_ref().is_none_or(|v| v.name != name) => {
                self.open_include(ui.ctx(), &name, None);
            }
            Some(TabClick::Include(_)) | None => {}
        }
    }

    /// The one-row find / replace bar (WA §3.3.2).
    pub(super) fn find_bar(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelCtx,
        focus_replace: bool,
        now: f64,
        include: Option<&str>,
    ) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let ctx = ui.ctx().clone();
        let read_only = self.chrome.view != View::Main;
        let editable = !cx.run.running && !read_only;
        self.find.refresh(include.unwrap_or(&cx.doc.text));
        let rect = bar_rect(ui, &p, s);
        let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let shift = ui.input(|i| i.modifiers.shift);
        let mut navigate: Option<bool> = None;
        let mut query_changed = false;
        let (mut do_replace, mut do_replace_all, mut close) = (false, false, false);
        // The fields get what the rest of the row (as wide as last frame) leaves.
        let full_find = crate::wb::metrics::text_w(ui, FIND_FIELD_PX, true);
        let full_replace = crate::wb::metrics::text_w(ui, REPLACE_FIELD_PX, true);
        let fixed = self.chrome.find_fixed_w;
        let room_for_fields = rect.width() - 12.0 * s - (20.0 + 12.0 + 8.0) * s - fixed;
        let fields_w = full_find + full_replace;
        // The tip (and the 12 px before it) when the fields need shrink only a
        // little for it; else the fields take the room and the tip is left out.
        let tip_w = ui_text(ui, FIND_TIP, Weight::Regular, p.muted).size().x + 12.0 * s;
        let k = if fixed <= 0.0 {
            1.0
        } else if (room_for_fields - tip_w) / fields_w >= TIP_MIN_FIELD_SCALE {
            ((room_for_fields - tip_w) / fields_w).min(1.0)
        } else {
            (room_for_fields / fields_w).clamp(0.45, 1.0)
        };
        let field_w =
            |_: &Ui, px: f32| if px == FIND_FIELD_PX { (full_find * k).round() } else { (full_replace * k).round() };
        let mut row = bar_row(ui, rect, s);
        // The close button and the tip on the right.
        let right = row.allocate_ui_with_layout(row.available_size(), Layout::right_to_left(Align::Center), |ui| {
            if icon_button(ui, Icon::Cross, "Close the find bar (Esc)").clicked() {
                close = true;
            }
            ui.min_rect().width()
        });
        let close_w = right.inner;
        // The row ends 12 px in from the bar's right edge, then the close button and a gap.
        let left_room = rect.width() - 12.0 * s - close_w - 8.0 * s;
        let mut left = row.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(rect.min, vec2(left_room, rect.height())))
                .layout(Layout::left_to_right(Align::Center)),
        );
        left.spacing_mut().item_spacing.x = 8.0 * s;
        left.set_clip_rect(left.max_rect().intersect(ui.clip_rect()));
        left.add_space(12.0 * s);
        label(&mut left, "Find", Weight::SemiBold, p.ink, Sense::hover());
        let error = self.find.error.is_some();
        let state = if error { FieldState::Error } else { FieldState::Normal };
        let resp = bar_field(&mut left, &mut self.find.query, super::find_id(), field_w(ui, FIND_FIELD_PX), "", state);
        if std::mem::take(&mut self.focus_bar) {
            let target = if focus_replace { super::replace_id() } else { super::find_id() };
            ctx.memory_mut(|m| m.request_focus(target));
            let (id, len) = if focus_replace {
                (super::replace_id(), self.find.replacement.chars().count())
            } else {
                (super::find_id(), self.find.query.chars().count())
            };
            let mut st = egui::text_edit::TextEditState::load(&ctx, id).unwrap_or_default();
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(len),
            )));
            st.store(&ctx, id);
        }
        query_changed |= resp.changed();
        if resp.lost_focus() && enter_pressed {
            navigate = Some(!shift);
            resp.request_focus();
        }
        // The counter: "3 of 7", "No results", "✕ regex: unclosed “(”".
        let f = &self.find;
        let counter = search::counter_for(&f.query, f.error.as_deref(), f.matches.len(), f.current);
        let bad = error || (!self.find.query.is_empty() && self.find.matches.is_empty());
        let counter_color = if bad { p.error } else { p.muted };
        if !counter.is_empty() {
            label(&mut left, &counter, Weight::Regular, counter_color, Sense::hover());
        }
        query_changed |= toggle(&mut left, &mut self.find.opts.match_case, "Aa")
            .on_hover_text("Match case: only find text with exactly the same upper/lower case")
            .changed();
        query_changed |= toggle(&mut left, &mut self.find.opts.whole_word, "W")
            .on_hover_text("Whole word: skip matches inside longer names (so $t1 does not match $t10)")
            .changed();
        query_changed |= toggle(&mut left, &mut self.find.opts.regex, ".*")
            .on_hover_text("Regular expression: the text to find is a pattern, e.g. \\$t[0-9] or ^\\s*jal")
            .changed();
        left.spacing_mut().item_spacing.x = 0.0;
        if icon_button(&mut left, Icon::CaretUp, "Previous match (Shift+Enter)").clicked() {
            navigate = Some(false);
        }
        left.spacing_mut().item_spacing.x = 8.0 * s;
        if icon_button(&mut left, Icon::CaretDown, "Next match (Enter)").clicked() {
            navigate = Some(true);
        }
        left.add_space(10.0 * s);
        label(&mut left, "Replace", Weight::SemiBold, p.ink, Sense::hover());
        let rstate = if read_only { FieldState::Disabled } else { FieldState::Normal };
        let width = field_w(&left, REPLACE_FIELD_PX);
        let resp = bar_field(&mut left, &mut self.find.replacement, super::replace_id(), width, REPLACE_HINT, rstate);
        if resp.lost_focus() && enter_pressed {
            do_replace = true;
            resp.request_focus();
        }
        let can = editable && !self.find.matches.is_empty();
        let why = if read_only {
            INCLUDE_READ_ONLY
        } else if !editable {
            LOCKED_HINT
        } else {
            "No matches to replace."
        };
        let n = self.find.matches.len();
        left.spacing_mut().item_spacing.x = 4.0 * s;
        let one = "Replace the highlighted match, then move to the next one (Enter in the Replace field)";
        do_replace |= bar_link(&mut left, "Replace", can, if can { one } else { why }).clicked();
        let dot = if can { p.accent } else { p.disabled };
        label(&mut left, "\u{b7}", Weight::Regular, dot, Sense::hover());
        let all = if can {
            format!("Replace all {n} matches at once (a single Undo restores them)")
        } else {
            why.to_string()
        };
        do_replace_all |= bar_link(&mut left, "All", can, &all).clicked();
        // The tip, when it fits between the links and the close button.
        let fields = field_w(&left, FIND_FIELD_PX) + field_w(&left, REPLACE_FIELD_PX);
        self.chrome.find_fixed_w = (left.min_rect().width() - fields).max(0.0);
        let tip = ui_text(&left, FIND_TIP, Weight::Regular, p.muted);
        let tip_x = rect.left() + left_room - tip.size().x;
        if tip_x > left.min_rect().right() + 12.0 * s {
            tip.paint(left.painter(), pos2(tip_x, rect.center().y - tip.size().y / 2.0), p.muted);
        }

        if query_changed {
            self.find.key = None;
            self.find.refresh(include.unwrap_or(&cx.doc.text));
            if let Some(i) = self.find.current {
                self.reveal_match(i);
            }
        }
        if let Some(forward) = navigate {
            self.step_match(forward);
        }
        if do_replace {
            self.replace_current(&ctx, cx);
        }
        if do_replace_all {
            self.replace_all(&ctx, cx, now);
        }
        if close {
            self.close_bar();
        }
    }

    /// The go-to-line bar (WA §3.3.3).
    pub(super) fn goto_bar(&mut self, ui: &mut Ui, cx: &mut PanelCtx, lines: usize) {
        let p = palette(ui);
        let s = metrics(ui).s;
        self.chrome.goto_lines = lines;
        let rect = bar_rect(ui, &p, s);
        let enter_pressed = ui.input(|i| i.key_pressed(egui::Key::Enter));
        let (mut go, mut close) = (false, false);
        let mut row = bar_row(ui, rect, s);
        let right = row.allocate_ui_with_layout(row.available_size(), Layout::right_to_left(Align::Center), |ui| {
            close |= icon_button(ui, Icon::Cross, "Close (Esc)").clicked();
            ui.min_rect().width()
        });
        let mut left = row.new_child(
            UiBuilder::new()
                .max_rect(Rect::from_min_size(rect.min, vec2(rect.width() - right.inner, rect.height())))
                .layout(Layout::left_to_right(Align::Center)),
        );
        left.spacing_mut().item_spacing.x = 8.0 * s;
        left.set_clip_rect(left.max_rect().intersect(ui.clip_rect()));
        left.add_space(12.0 * s);
        label(&mut left, "Go to line", Weight::SemiBold, p.ink, Sense::hover());
        let hint = format!("1-{lines}");
        let state = if self.goto_error.is_some() { FieldState::Error } else { FieldState::Focus };
        let width = crate::wb::metrics::text_w(ui, GOTO_FIELD_PX, true);
        let resp = bar_field(&mut left, &mut self.goto_text, super::goto_id(), width, &hint, state);
        if std::mem::take(&mut self.focus_bar) {
            resp.request_focus();
        }
        if resp.changed() {
            self.goto_error = None;
        }
        go |= resp.lost_focus() && enter_pressed;
        go |= chip::chip(&mut left, "Go", ChipKind::Outline)
            .on_hover_text("Move the text cursor to that line (Enter)")
            .clicked();
        match &self.goto_error {
            Some(err) => {
                label(&mut left, err, Weight::Regular, p.error, Sense::hover());
            }
            None => {
                let status = format!("The file has {} lines.", group_thousands(lines as u64));
                label(&mut left, &status, Weight::Regular, p.muted, Sense::hover());
                if let Some(hint) = goto_hint(&self.goto_text, lines) {
                    // `hi_ink` (Phosphor's is for its inverted fills: `label` on the bar).
                    let ink = if p.is_phosphor() { p.label } else { p.hi_ink };
                    label(&mut left, &hint, Weight::Regular, ink, Sense::hover());
                }
            }
        }
        if go {
            match ops::parse_line_number(&self.goto_text, lines) {
                Ok(line) => {
                    match self.chrome.view.clone() {
                        View::Main => self.goto_line(&cx.doc.text, line - 1),
                        View::Include(name) => {
                            self.chrome.scroll_to = Some(line as u32);
                            self.chrome.scrolls.entry(name).or_default().caret_line = Some(line as u32);
                        }
                    }
                    self.bar = Bar::Hidden;
                }
                Err(msg) => {
                    self.goto_error = Some(msg);
                    ui.memory_mut(|m| m.request_focus(super::goto_id()));
                }
            }
        }
        if close {
            self.close_bar();
        }
    }

    /// The notice strips (WA §3.3.4), top to bottom.
    pub(super) fn notices(&mut self, ui: &mut Ui, cx: &mut PanelCtx, now: f64, include: Option<&IncludeTab>) {
        let main = main_name(cx.doc);
        // F1 / Ctrl+click notices (6 s).
        match &self.notice {
            Some((text, until)) if now < *until => {
                let text = text.clone();
                let remaining = *until - now;
                banner::notice_strip(ui, Role::Info, Some(Icon::Info), &text, &[]);
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(remaining.max(0.05)));
            }
            Some(_) => self.notice = None,
            None => {}
        }
        if cx.run.running
            && banner::notice_strip(ui, Role::Info, Some(Icon::Info), RUNNING_NOTICE, &["Pause"]).is_some()
        {
            cx.act(Action::Pause);
        }
        let paused = !matches!(cx.run_view.situation.phase, Phase::Idle | Phase::Ready | Phase::Running { .. });
        if cx.machine.program.is_some()
            && cx.machine.status != Status::Idle
            && !cx.run.running
            && paused
            && cx.doc.needs_assemble()
            && banner::notice_strip(ui, Role::Warn, Some(Icon::Warn), STALE_NOTICE, &["Assemble (F3)"]).is_some()
        {
            cx.act(Action::Assemble);
        }
        if crate::write_stage::encoding_notice(cx.doc) {
            let text = encoding_notice_text(&main, cx.doc.encoding);
            match banner::notice_strip(ui, Role::Warn, Some(Icon::Warn), &text, &["Save as UTF-8 now", "\u{2716}"]) {
                Some(0) => cx.act(Action::Save),
                Some(_) => cx.doc.encoding_notice_dismissed = true,
                None => {}
            }
        } else if cx.doc.lossy && self.chrome.lossy_dismissed != Some(cx.doc.id) {
            let text = lossy_notice_text(&main);
            if banner::notice_strip(ui, Role::Warn, Some(Icon::Warn), &text, &["\u{2716}"]).is_some() {
                self.chrome.lossy_dismissed = Some(cx.doc.id);
            }
        }
        if let Some(tab) = include {
            let text = include_notice(&tab.name, &main, include_line(&cx.doc.text, &tab.name));
            let open = format!("Open {}", tab.name);
            let back = format!("Back to {main}");
            let actions: Vec<&str> =
                if tab.path.is_some() { vec![open.as_str(), back.as_str()] } else { vec![back.as_str()] };
            match banner::notice_strip(ui, Role::Info, Some(Icon::Info), &text, &actions) {
                Some(0) if tab.path.is_some() => {
                    if let Some(path) = tab.path.clone() {
                        cx.act(Action::OpenPath(path));
                    }
                }
                Some(_) => self.show_main(ui.ctx()),
                None => {}
            }
        }
    }

    /// The read-only view of an included file, in the code area's place (WA §7.1).
    pub(super) fn include_view(&mut self, ui: &mut Ui, cx: &mut PanelCtx, tab: &IncludeTab, now: f64) {
        let Some(path) = tab.path.clone() else {
            banner::notice(ui, Role::Error, None, "This file's location is unknown.");
            return;
        };
        let text = match self.chrome.text_of(&path, now) {
            Ok(text) => text.clone(),
            Err(e) => {
                let e = e.clone();
                banner::notice(ui, Role::Error, Some("Could not read the file:"), &e);
                return;
            }
        };
        let problems = cx.doc.problems();
        let diags: Vec<Diagnostic> = problems
            .problems
            .iter()
            .filter(|pr| pr.loc.file == tab.file)
            .map(|pr| Diagnostic { severity: pr.severity, loc: pr.loc, column: pr.column, message: pr.text.clone() })
            .collect();
        let pc_line = (cx.machine.status != Status::Idle)
            .then(|| cx.machine.source_loc_at_pc())
            .flatten()
            .filter(|l| l.file == tab.file)
            .filter(|l| {
                let program = cx.machine.program.as_ref();
                program.and_then(|p| p.files.get(usize::from(l.file))).is_some_and(|f| f.name == tab.name)
            })
            .map(|l| l.line);
        // The find bar's matches in this file: (1-based line, byte range in the line).
        let find_active = matches!(self.bar, Bar::Find { .. }) && !self.find.query.is_empty();
        let in_line = |m: &search::Match| {
            let start = ops::line_start_byte(&text, m.line);
            let end = ops::line_range(&text, m.line).end;
            (m.line as u32 + 1, m.bytes.start - start..m.bytes.end.min(end) - start)
        };
        let highlights: Vec<(u32, std::ops::Range<usize>)> =
            if find_active { self.find.matches.iter().map(in_line).collect() } else { Vec::new() };
        let current =
            if find_active { self.find.current.and_then(|i| self.find.matches.get(i)).map(in_line) } else { None };
        let scroll_to = self.chrome.scroll_to.take();
        let scroll = self.chrome.scrolls.entry(tab.name.clone()).or_default();
        let events = include_body(
            ui,
            IncludeBodyCtx {
                file: tab.file,
                name: &tab.name,
                text: &text,
                diags: &diags,
                breakpoints: cx.breakpoints,
                machine: cx.machine,
                pc_line,
                scroll_to,
                highlights: &highlights,
                current,
                scroll,
            },
        );
        for ev in events {
            match ev {
                ViewerEvent::ToggleBreakpoint(loc) => cx.act(Action::ToggleBreakpointAtLine(loc)),
                ViewerEvent::Assemble => cx.act(Action::Assemble),
            }
        }
    }

    /// The 28 px footer (WA §3.3.8).
    pub(super) fn footer(&mut self, ui: &mut Ui, cx: &mut PanelCtx, rect: Rect, include: Option<&IncludeTab>) {
        let p = palette(ui);
        let s = metrics(ui).s;
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, p.panel);
        painter.hline(rect.x_range(), rect.top() + 0.5, Stroke::new(1.0, p.rule.color));
        let pad = 14.0 * s;
        let gap = 18.0 * s;
        let inner = rect.shrink2(vec2(pad, 0.0));
        // Right: error and warning counts, Follow PC.
        let mut right = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .id_salt("mips_editor_footer_right")
                .layout(Layout::right_to_left(Align::Center)),
        );
        right.spacing_mut().item_spacing.x = gap;
        if cx.machine.program.is_some() && cx.machine.status != Status::Idle {
            button::checkbox16(&mut right, &mut self.follow_pc, "Follow PC").on_hover_text(
                "While stepping, scroll to the line of the next instruction to run \
                 (the highlighted line with the arrow in the margin).",
            );
        }
        let problems = cx.doc.problems();
        let mut problems_click = false;
        for (n, one, many, color) in
            [(problems.warnings, "warning", "warnings", p.warn), (problems.errors, "error", "errors", p.error)]
        {
            if n == 0 {
                continue;
            }
            let laid = ui_text(&right, &count_text(n, one, many), Weight::SemiBold, color);
            let response = put_text(&mut right, &laid, color, Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Show the Problems tab");
            crate::wb::focus::ring(&right, &response);
            problems_click |= response.clicked();
        }
        if problems_click {
            cx.act(Action::Focus(Tab::Problems));
        }
        let right_left = if right.min_rect().width() > 0.0 { right.min_rect().left() } else { inner.right() };

        // Left: the caret, the language, the tab width, optional items, the shortcut hint.
        let (line, col) = match include {
            Some(tab) => (self.chrome.scrolls.get(&tab.name).and_then(|s| s.caret_line).unwrap_or(1) as usize, 1),
            None => self.cursor.unwrap_or((1, 1)),
        };
        let mut items: Vec<(String, Option<&str>)> = vec![
            (format!("Ln {}, Col {}", group_thousands(line as u64), group_thousands(col as u64)), None),
            ("MIPS32 assembly".to_string(), None),
            (format!("Tab = {} spaces", cx.settings.tab_width), None),
        ];
        if include.is_none() {
            let lines = file_lines(&cx.doc.text);
            if lines >= 1_000 {
                let kb = (cx.doc.text.len() as u64).div_ceil(1024);
                items
                    .push((format!("{} lines \u{b7} {} KB", group_thousands(lines as u64), group_thousands(kb)), None));
            }
            // The line endings of a file read from disk (new files take the platform's).
            if cx.doc.crlf && cx.doc.path.is_some() {
                items.push(("CRLF line endings".to_string(), None));
            }
            let key = (cx.doc.id, cx.doc.revision);
            let latin1 = match self.chrome.latin1 {
                Some((id, rev, v)) if (id, rev) == key => v,
                _ => {
                    let v = has_latin1(&cx.doc.text);
                    self.chrome.latin1 = Some((key.0, key.1, v));
                    v
                }
            };
            if latin1 {
                items.push((LATIN1.to_string(), Some(LATIN1_TIP)));
            }
        }
        if let Some(token) = &self.chrome.hover_token {
            items.push((format!("pointer on {token}"), None));
        }
        let hint = if self.bar == Bar::GotoLine {
            Some("F1 on a label \u{2192} its definition")
        } else if self.chrome.hover_token.is_some() {
            Some("F1 \u{2192} Reference")
        } else if include.is_none() && cx.doc.text.trim().is_empty() {
            // A blank document has nothing to comment or look up (WbWriteEmpty).
            None
        } else {
            Some("Ctrl+/ comment \u{b7} F1 reference")
        };
        if let Some(hint) = hint {
            items.push((hint.to_string(), None));
        }
        let mut x = inner.left();
        let limit = right_left - gap;
        for (i, (item, tip)) in items.iter().enumerate() {
            let laid = ui_text(ui, item, Weight::Regular, p.muted);
            if x + laid.size().x > limit && i > 0 {
                break;
            }
            let pos = pos2(x, rect.center().y - laid.size().y / 2.0);
            laid.paint(&painter, pos, p.muted);
            if let Some(tip) = tip {
                let r = Rect::from_min_size(pos, laid.size());
                ui.interact(r, ui.id().with(("mips_editor_footer_item", i)), Sense::hover()).on_hover_text(*tip);
            }
            x += laid.size().x + gap;
        }
    }
}

/// Paint one file tab: `panel` with a 3 px `accent` bar when active, else
/// `raised`; a 1 px `border` line at its right.
fn paint_tab(painter: &egui::Painter, r: Rect, active: bool, p: &Palette, s: f32) {
    painter.rect_filled(r, 0.0, if active { p.panel } else { p.raised });
    if active {
        let bar = Rect::from_min_max(pos2(r.left(), r.bottom() - 3.0 * s), r.max);
        painter.rect_filled(bar, 0.0, p.accent);
    }
    painter.vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, p.border));
}

/// Allocate a 36 px bar: `raised` fill and a dashed rule along its bottom.
fn bar_rect(ui: &mut Ui, p: &Palette, s: f32) -> Rect {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), (BAR_PX * s).round()), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, p.raised);
    table::dashed_rule(ui.painter(), rect.bottom() - 0.5, rect.x_range(), p.dashed);
    rect
}

/// A left-to-right row over a bar, 12 px in from its right edge.
fn bar_row(ui: &mut Ui, rect: Rect, s: f32) -> Ui {
    let inner = Rect::from_min_max(rect.min, pos2(rect.right() - 12.0 * s, rect.bottom()));
    let mut row = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
    row.spacing_mut().item_spacing = vec2(8.0 * s, 0.0);
    row
}

/// The location `loc` of a `GotoSource` / editor select in an included file:
/// the include tab that shows it, by name.
pub fn tab_for(
    loc: SourceLoc,
    doc: &Document,
    machine: &mips_core::Machine,
    tabs: &[IncludeTab],
) -> Option<IncludeTab> {
    let i = usize::from(loc.file);
    let name = machine
        .program
        .as_ref()
        .and_then(|p| p.files.get(i))
        .or_else(|| doc.last_build.as_ref().and_then(|b| b.files.get(i)))
        .or_else(|| doc.live.files.get(i))
        .map(|f| f.name.clone())?;
    tabs.iter().find(|t| t.name == name).cloned()
}
