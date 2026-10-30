//! Source code editor: syntax highlighting, a gutter with line numbers,
//! breakpoints, the current-PC marker and assembler diagnostics, plus
//! find/replace, go-to-line, auto-indent, soft tabs, comment toggling and
//! hover help for mnemonics, directives and registers.
//!
//! Layout, top to bottom: a toolbar row, the find/replace or go-to-line bar
//! (when open), banners (stale program, editing locked while running,
//! transient notices) and the code area. The code area is a `ScrollArea`
//! holding a non-wrapping `TextEdit` (so text rows are exactly source lines).
//! The gutter is painted on top of the text at the left edge of the viewport,
//! so it stays put while scrolling sideways; line tints and search highlights
//! are painted *behind* the text through a reserved shape slot.

pub mod chrome;
pub mod code_area;
pub mod edits;
pub mod gutter;
pub mod help;
pub mod highlight;
#[cfg(test)]
mod hooks_tests;
pub mod hover;
pub mod messages_popover;
#[cfg(test)]
mod nav_tests;
pub mod ops;
pub mod popover;
pub mod ruler;
pub mod search;
pub mod start;
#[cfg(test)]
pub mod test_harness;
#[cfg(test)]
pub mod ui_tests;

use super::{Action, EditorSelect, PanelCtx, RefTarget};
use crate::document::Document;
use crate::panels::TabBadge;
use crate::theme::{self, Palette};
use eframe::egui::text::{CCursor, CCursorRange, CharIndex};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{
    self, Align, Align2, Color32, CursorIcon, Galley, Key, Modifiers, Rect, RichText, Sense, Shape, Stroke, StrokeKind,
    pos2, vec2,
};
use help::{Help, HelpLine, HelpTarget};
use mips_core::{Program, Severity, SourceLoc, Status};
use ops::Selection;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

/// Commands the app shell (menus, global shortcuts) can ask of the editor
/// with [`EditorPanel::request`]. They run the next time the editor draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditorRequest {
    /// Open the find bar (prefilled with the selected text).
    Find,
    /// Open the find bar with the replace row.
    Replace,
    /// Open the go-to-line bar.
    GotoLine,
    /// Comment out / uncomment the selected lines.
    ToggleComment,
    /// Undo the last edit.
    Undo,
    /// Redo the last undone edit.
    Redo,
    /// Cut the selection to the clipboard.
    Cut,
    /// Copy the selection to the clipboard.
    Copy,
    /// Paste from the clipboard.
    Paste,
}

/// Which bar is shown above the code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Bar {
    #[default]
    Hidden,
    Find {
        replace: bool,
    },
    GotoLine,
}

/// State of the find / replace bar.
#[derive(Default)]
struct FindState {
    query: String,
    replacement: String,
    opts: search::SearchOptions,
    matches: Vec<search::Match>,
    /// What `matches` were computed from: (text, query, options).
    key: Option<(String, String, search::SearchOptions)>,
    /// Index of the highlighted match.
    current: Option<usize>,
    /// Byte offset the search continues from when results are recomputed.
    origin: usize,
}

impl FindState {
    /// Recompute the matches if the text, query or options changed.
    fn refresh(&mut self, text: &str) {
        if let Some((t, q, o)) = &self.key
            && t == text
            && *q == self.query
            && *o == self.opts
        {
            return;
        }
        self.matches = search::find_all(text, &self.query, self.opts);
        self.current = search::next_match(&self.matches, self.origin);
        self.key = Some((text.to_string(), self.query.clone(), self.opts));
    }
}

/// A line to bring into view once the text has been laid out.
#[derive(Clone, Debug, PartialEq)]
struct PendingScroll {
    /// 0-based line.
    line: usize,
    /// Character columns that must be visible too.
    cols: Option<Range<usize>>,
    /// Centre the line (go-to, find) instead of scrolling minimally (follow PC).
    center: bool,
}

/// One diagnostic shown in the gutter / as an underline.
pub struct DiagMark {
    severity: Severity,
    column: Option<u32>,
    message: String,
}

/// Per-line decorations gathered from the machine and document each frame.
#[derive(Default)]
struct Markers {
    /// 1-based line of the instruction at the PC (when it is in this file).
    pc_line: Option<u32>,
    pc: u32,
    /// Lines with a breakpoint.
    breakpoints: HashSet<u32>,
    /// Lines that produced instructions (`None` when nothing is assembled).
    code_lines: Option<Arc<HashSet<u32>>>,
    /// Diagnostics by line.
    diags: HashMap<u32, Vec<DiagMark>>,
}

impl Markers {
    /// The most severe diagnostic on a line.
    fn worst(&self, line: u32) -> Option<Severity> {
        let d = self.diags.get(&line)?;
        if d.iter().any(|m| m.severity == Severity::Error) {
            Some(Severity::Error)
        } else {
            d.first().map(|m| m.severity)
        }
    }
}

/// Horizontal layout of the gutter: breakpoint column, line numbers, diagnostic icon.
#[derive(Clone, Copy, Debug)]
struct GutterGeometry {
    bp_w: f32,
    num_w: f32,
    diag_w: f32,
    width: f32,
}

impl GutterGeometry {
    fn new(lines: usize, row_height: f32, char_width: f32, show_numbers: bool) -> Self {
        let digits = lines.max(1).to_string().len().max(3);
        let bp_w = row_height.max(12.0);
        let num_w = if show_numbers { digits as f32 * char_width + 6.0 } else { 0.0 };
        let diag_w = row_height.max(12.0);
        Self { bp_w, num_w, diag_w, width: bp_w + num_w + diag_w + 2.0 }
    }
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

/// What the context menu was opened on.
#[derive(Clone, Debug)]
struct ContextInfo {
    /// 1-based line under the pointer.
    line: u32,
    target: Option<HelpTarget>,
    /// The editor selection at the time of the right-click.
    selection: Option<Selection>,
}

/// Seconds a notice stays visible.
const NOTICE_SECONDS: f64 = 6.0;

/// Shown on disabled edit controls.
const LOCKED_HINT: &str = "Editing is locked while the program runs. Pause (F6) first.";

/// `Id` of the code `TextEdit` (its caret and undo state live under it).
/// The find / replace / go-to fields are separate widgets with their own ids.
pub fn text_id() -> egui::Id {
    egui::Id::new("mips_editor_text")
}

fn find_id() -> egui::Id {
    egui::Id::new("mips_editor_find_query")
}

fn replace_id() -> egui::Id {
    egui::Id::new("mips_editor_replace_text")
}

fn goto_id() -> egui::Id {
    egui::Id::new("mips_editor_goto_line")
}

fn gutter_id() -> egui::Id {
    egui::Id::new("mips_editor_gutter")
}

/// `id_salt` of the code area's `ScrollArea`.
const CODE_SCROLL_SALT: &str = "editor_code";

fn to_range(sel: Selection) -> CCursorRange {
    CCursorRange::two(CCursor::new(sel.anchor), CCursor::new(sel.cursor))
}

fn from_range(r: CCursorRange) -> Selection {
    Selection::new(r.secondary.index.0, r.primary.index.0)
}

/// The names (labels, macros, `.eqv`) of the text the editor highlighted last,
/// with the document's id and revision: (id, revision, names).
type PublishedNames = (u64, u64, Arc<highlight::DocNames>);

/// Where the editor publishes [`PublishedNames`] for [`caret_target`].
fn names_id() -> egui::Id {
    egui::Id::new("mips_editor_names")
}

/// The editor's current selection, if it has ever had a cursor.
fn editor_selection(ctx: &egui::Context) -> Option<Selection> {
    TextEditState::load(ctx, text_id())?.cursor.char_range().map(from_range)
}

/// What the caret of `text` is on: the help target (resolving the names the
/// program defines), the word around the caret and the caret's 1-based line.
/// `None` until the editor has had a caret.
fn lookup_at_caret(
    ctx: &egui::Context,
    text: &str,
    names: &highlight::DocNames,
) -> Option<(Option<HelpTarget>, Option<String>, Option<u32>)> {
    let sel = editor_selection(ctx)?;
    let (line, col) = ops::line_col(text, sel.cursor);
    let line_text = &text[ops::line_range(text, line)];
    let at = ops::char_to_byte(line_text, col);
    // The caret usually sits just after the word, so also try one character back.
    let target = help::target_at(line_text, at, Some(names))
        .or_else(|| at.checked_sub(1).and_then(|b| help::target_at(line_text, b, Some(names))))
        .map(|(t, _)| t);
    let word = help::word_at(line_text, at).map(str::to_string);
    Some((target, word, Some(line as u32 + 1)))
}

/// The source code editor panel.
pub struct EditorPanel {
    highlighter: highlight::Highlighter,
    bar: Bar,
    /// Give keyboard focus to the bar's first field on the next frame.
    focus_bar: bool,
    find: FindState,
    goto_text: String,
    goto_error: Option<String>,
    requests: Vec<EditorRequest>,
    /// Selection to put into the editor before it is next drawn.
    pending_selection: Option<Selection>,
    pending_scroll: Option<PendingScroll>,
    /// Show the start of the file (line 1 at the top, caret before its first
    /// character) the next time the code is drawn: set initially and when the
    /// shell swaps in another document.
    reset_view: bool,
    focus_editor: bool,
    /// Scroll to the PC line as the program is stepped.
    follow_pc: bool,
    /// The PC line the view last followed.
    followed_pc_line: Option<u32>,
    /// Caret position as (1-based line, 1-based column), as last seen.
    cursor: Option<(usize, usize)>,
    /// A transient message and the time (`InputState::time`) it disappears.
    notice: Option<(String, f64)>,
    /// Lines of file 0 that produced instructions, for the loaded program.
    code_lines: Option<(Arc<Program>, Arc<HashSet<u32>>)>,
    context: Option<ContextInfo>,
    /// `Document::id` of the document drawn last frame, to notice when the
    /// shell swaps in a different one (Save As keeps the id).
    doc_id: Option<u64>,
    /// Whether the TextEdit's undoer can undo / redo, as of the last frame drawn.
    undo_flags: UndoFlags,
}

/// The undoer's answers for one editor state (document, revision, caret).
/// Reading the undoer clones every text it remembers, so they are worked out
/// only when that state changes, and for a large document at most every
/// [`UNDO_CHECK_SECS`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct UndoFlags {
    key: Option<(u64, u64, CCursorRange)>,
    can_undo: bool,
    can_redo: bool,
    /// When they were worked out (`InputState::time`).
    checked_at: f64,
}

/// Documents larger than this (bytes) update the undo flags at most every [`UNDO_CHECK_SECS`].
const UNDO_CHECK_LARGE: usize = 256 * 1024;

/// Seconds between two undo-flag updates of a large document.
const UNDO_CHECK_SECS: f64 = 0.25;

impl Default for EditorPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl EditorPanel {
    /// A fresh editor panel (no bar open, following the PC).
    pub fn new() -> Self {
        Self {
            highlighter: highlight::Highlighter::default(),
            bar: Bar::Hidden,
            focus_bar: false,
            find: FindState::default(),
            goto_text: String::new(),
            goto_error: None,
            requests: Vec::new(),
            pending_selection: None,
            pending_scroll: None,
            reset_view: true,
            focus_editor: false,
            follow_pc: true,
            followed_pc_line: None,
            cursor: None,
            notice: None,
            code_lines: None,
            context: None,
            doc_id: None,
            undo_flags: UndoFlags::default(),
        }
    }

    /// Queue a command (e.g. from the Edit menu). It is carried out the next
    /// time the editor is drawn, so the shell should also focus the Editor tab.
    pub fn request(&mut self, request: EditorRequest) {
        self.requests.push(request);
    }

    /// The text cursor as (1-based line, 1-based column), once known.
    pub fn cursor_line_col(&self) -> Option<(usize, usize)> {
        self.cursor
    }

    /// Draw the editor tab: toolbar, find / go-to bar, banners and the code.
    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let now = ui.input(|i| i.time);
        self.detect_new_document(ui.ctx(), cx.doc);
        self.consume_nav(cx, now);
        self.consume_edit_nav(ui.ctx(), cx, now);
        self.handle_shortcuts(ui, cx, now);
        self.toolbar(ui, cx);
        match self.bar {
            Bar::Hidden => {}
            Bar::Find { replace } => self.find_bar(ui, cx, replace, now),
            Bar::GotoLine => self.goto_bar(ui, cx),
        }
        // After the toolbar and bars (which may queue requests) but before the
        // text is drawn: the editor's selection is still intact here.
        self.process_requests(ui, cx, now);
        self.banners(ui, cx, now);
        self.code_area(ui, cx);
        self.doc_id = Some(cx.doc.id);
        self.update_undo_flags(ui.ctx(), cx.doc, now);
        let names: PublishedNames = (cx.doc.id, cx.doc.revision, self.highlighter.names());
        ui.ctx().data_mut(|d| d.insert_temp(names_id(), names));
    }

    /// Ask the TextEdit's undoer whether it can undo or redo from the current
    /// state (caret and text), when that state changed since it was last asked.
    fn update_undo_flags(&mut self, ctx: &egui::Context, doc: &Document, now: f64) {
        let state = TextEditState::load(ctx, text_id());
        let range = state.as_ref().and_then(|s| s.cursor.char_range()).unwrap_or_default();
        let key = Some((doc.id, doc.revision, range));
        if self.undo_flags.key == key {
            return;
        }
        let wait = self.undo_flags.checked_at + UNDO_CHECK_SECS - now;
        if doc.text.len() > UNDO_CHECK_LARGE && wait > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        let (can_undo, can_redo) = match state {
            Some(state) => {
                let undoer = state.undoer();
                let current = (range, doc.text.clone());
                (undoer.has_undo(&current), undoer.has_redo(&current))
            }
            None => (false, false),
        };
        self.undo_flags = UndoFlags { key, can_undo, can_redo, checked_at: now };
    }

    /// When the shell replaced the document (New, Open, an example), forget
    /// the previous file's undo history, caret and scroll position, so that
    /// Undo can never bring the old file's text back. Saving under another
    /// name keeps the same document, so nothing is reset then.
    fn detect_new_document(&mut self, ctx: &egui::Context, doc: &Document) {
        if self.doc_id.is_none_or(|id| id == doc.id) {
            return;
        }
        let mut state = TextEditState::load(ctx, text_id()).unwrap_or_default();
        state.clear_undoer();
        state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(0))));
        state.store(ctx, text_id());
        self.find.origin = 0;
        self.find.current = None;
        self.pending_selection = None;
        self.pending_scroll = None;
        self.reset_view = true;
        self.followed_pc_line = None;
        self.cursor = None;
        self.context = None;
    }

    // ------------------------------------------------------------ navigation & commands

    fn set_notice(&mut self, text: impl Into<String>, now: f64) {
        self.notice = Some((text.into(), now + NOTICE_SECONDS));
    }

    /// Put the caret at the start of the code on 0-based `line`, scroll there and focus the editor.
    fn goto_line(&mut self, text: &str, line: usize) {
        let line = line.min(ops::line_count(text) - 1);
        self.pending_selection = Some(Selection::caret(ops::line_first_code_char(text, line)));
        self.pending_scroll = Some(PendingScroll { line, cols: None, center: true });
        self.focus_editor = true;
    }

    /// Handle `nav.editor_line` (from the Messages panel, Labels, Text Segment ...).
    fn consume_nav(&mut self, cx: &mut PanelCtx, now: f64) {
        let Some(loc) = cx.nav.editor_line.take() else { return };
        if loc.file == 0 {
            self.goto_line(&cx.doc.text, (loc.line as usize).saturating_sub(1));
        } else {
            self.include_notice(cx, loc, now);
        }
    }

    /// A location in an `.include`d file cannot be shown here: say where it is.
    fn include_notice(&mut self, cx: &PanelCtx, loc: SourceLoc, now: f64) {
        let file = cx
            .machine
            .program
            .as_ref()
            .and_then(|p| p.files.get(loc.file as usize))
            .map(|f| f.name.clone())
            .unwrap_or_else(|| "an included file".to_string());
        // The shell shows included files in the Included file window.
        self.set_notice(
            format!(
                "That is line {} of {file}, a file pulled in with .include (shown in the Included file window).",
                loc.line
            ),
            now,
        );
    }

    /// Handle `nav.editor_select` (go to a line and select a span, e.g. a
    /// problem's token) and `nav.editor_insert` (Insert template: at the
    /// caret, replacing any selection, as one undo step).
    fn consume_edit_nav(&mut self, ctx: &egui::Context, cx: &mut PanelCtx, now: f64) {
        if let Some(select) = cx.nav.editor_select.take() {
            if select.loc.file == 0 {
                self.select_span(&cx.doc.text, &select);
            } else {
                self.include_notice(cx, select.loc, now);
            }
        }
        let Some(insert) = cx.nav.editor_insert.take() else { return };
        if cx.run.running {
            self.set_notice(LOCKED_HINT, now);
            return;
        }
        let sel = self.pending_selection.take().or_else(|| editor_selection(ctx)).unwrap_or_default();
        let (line, col) = ops::line_col(&cx.doc.text, sel.start());
        let op = edits::TextEditOp {
            line: u32::try_from(line + 1).unwrap_or(u32::MAX),
            chars: col..col + (sel.end() - sel.start()),
            replacement: insert,
        };
        if let Some(sel) = edits::apply_edits(ctx, cx.doc, &[op]) {
            self.reveal_caret(&cx.doc.text, sel);
        }
        self.focus_editor = true;
    }

    /// Go to `select.loc` (main file) and select `len` characters from the
    /// 1-based `column` (from the first code character when the column is 0).
    fn select_span(&mut self, text: &str, select: &EditorSelect) {
        let line = (select.loc.line as usize).saturating_sub(1).min(ops::line_count(text) - 1);
        let range = ops::line_range(text, line);
        let line_start = ops::byte_to_char(text, range.start);
        let line_chars = text[range].chars().count();
        let col = match select.column {
            0 => ops::line_first_code_char(text, line) - line_start,
            c => (c as usize - 1).min(line_chars),
        };
        let end = (col + select.len as usize).min(line_chars);
        self.pending_selection = Some(Selection::new(line_start + col, line_start + end));
        self.pending_scroll = Some(PendingScroll { line, cols: Some(col..end.max(col + 1)), center: true });
        self.focus_editor = true;
    }

    /// Ctrl+F / Ctrl+H / Ctrl+G, Escape (close bar) and F1 (reference).
    fn handle_shortcuts(&mut self, ui: &egui::Ui, cx: &mut PanelCtx, now: f64) {
        let focused = ui.memory(|m| m.focused());
        let ours = [text_id(), find_id(), replace_id(), goto_id()];
        if !focused.is_none_or(|id| ours.contains(&id)) {
            return;
        }
        let (find, replace, goto) = ui.input_mut(|i| {
            (
                i.consume_key(Modifiers::COMMAND, Key::F),
                i.consume_key(Modifiers::COMMAND, Key::H),
                i.consume_key(Modifiers::COMMAND, Key::G),
            )
        });
        if replace {
            self.request(EditorRequest::Replace);
        } else if find {
            self.request(EditorRequest::Find);
        }
        if goto {
            self.request(EditorRequest::GotoLine);
        }
        if self.bar != Bar::Hidden && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.close_bar();
        }
        if focused == Some(text_id()) && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F1)) {
            self.reference_at_caret(ui.ctx(), cx, now);
        }
    }

    /// F1: open the reference for the instruction / directive / register at
    /// the caret. On a name the program defines (a label, a macro, an `.eqv`
    /// constant) jump to its definition instead, which is what that name
    /// means; for any other word (a misspelt mnemonic, a word in a comment)
    /// search the reference for it.
    fn reference_at_caret(&mut self, ctx: &egui::Context, cx: &mut PanelCtx, now: f64) {
        let names = self.highlighter.names();
        let (target, word, caret_line) = lookup_at_caret(ctx, &cx.doc.text, &names).unwrap_or_default();
        if let Some(t) = &target
            && let Some(def) = t.definition_line()
        {
            let what = match t {
                HelpTarget::Macro { .. } => "a macro",
                HelpTarget::Eqv { .. } => "a constant (.eqv)",
                _ => "a label",
            };
            let name = t.display_name();
            let hint = "F1 on an instruction, directive or register opens its Reference page.";
            if caret_line == Some(def) {
                self.set_notice(format!("{name} is {what}, defined on this line. {hint}"), now);
            } else {
                cx.act(Action::GotoSource(SourceLoc::new(0, def)));
                self.set_notice(format!("{name} is {what} defined on line {def}: here is its definition. {hint}"), now);
            }
            return;
        }
        match (target.as_ref().and_then(HelpTarget::reference), word) {
            (Some(r), _) => cx.act(Action::ShowReference(r)),
            (None, Some(word)) => cx.act(Action::ShowReference(RefTarget::Search(word))),
            (None, None) => self.set_notice(
                "Put the text cursor on an instruction, directive, register or any word, then press F1 to look \
                 it up in the Reference.",
                now,
            ),
        }
    }

    fn close_bar(&mut self) {
        if matches!(self.bar, Bar::Find { .. })
            && let Some(m) = self.find.current.and_then(|i| self.find.matches.get(i))
        {
            self.pending_selection = Some(Selection::new(m.chars.start, m.chars.end));
        }
        self.bar = Bar::Hidden;
        self.focus_editor = true;
    }

    fn open_find(&mut self, text: &str, selection: Option<Selection>, replace: bool) {
        if let Some(sel) = selection {
            let a = ops::char_to_byte(text, sel.start());
            let b = ops::char_to_byte(text, sel.end());
            let selected = &text[a..b];
            if !selected.is_empty() && !selected.contains('\n') && selected.len() <= 200 {
                self.find.query = selected.to_string();
            }
            self.find.origin = a;
        }
        self.find.key = None;
        self.bar = Bar::Find { replace };
        self.focus_bar = true;
    }

    fn process_requests(&mut self, ui: &egui::Ui, cx: &mut PanelCtx, now: f64) {
        if self.requests.is_empty() {
            return;
        }
        let ctx = ui.ctx().clone();
        for req in std::mem::take(&mut self.requests) {
            match req {
                EditorRequest::Find | EditorRequest::Replace => {
                    self.open_find(&cx.doc.text, editor_selection(&ctx), req == EditorRequest::Replace);
                }
                EditorRequest::GotoLine => {
                    self.bar = Bar::GotoLine;
                    self.goto_text.clear();
                    self.goto_error = None;
                    self.focus_bar = true;
                }
                EditorRequest::ToggleComment => {
                    let sel = editor_selection(&ctx).unwrap_or_default();
                    self.toggle_comment_with(&ctx, cx, sel, now);
                }
                EditorRequest::Undo | EditorRequest::Redo => {
                    if cx.run.running {
                        self.set_notice(LOCKED_HINT, now);
                    } else {
                        self.undo_redo(&ctx, cx.doc, req == EditorRequest::Undo, now);
                    }
                }
                EditorRequest::Cut | EditorRequest::Paste if cx.run.running => self.set_notice(LOCKED_HINT, now),
                // The TextEdit does the work: it takes the keyboard focus now
                // and receives the platform's cut / copy / paste next frame.
                EditorRequest::Cut | EditorRequest::Copy | EditorRequest::Paste => {
                    self.focus_editor = true;
                    ctx.send_viewport_cmd(match req {
                        EditorRequest::Cut => egui::ViewportCommand::RequestCut,
                        EditorRequest::Copy => egui::ViewportCommand::RequestCopy,
                        _ => egui::ViewportCommand::RequestPaste,
                    });
                }
            }
        }
        ctx.request_repaint();
    }

    fn toggle_comment_with(&mut self, ctx: &egui::Context, cx: &mut PanelCtx, sel: Selection, now: f64) {
        if cx.run.running {
            self.set_notice(LOCKED_HINT, now);
            return;
        }
        let mut text = cx.doc.text.clone();
        let sel = ops::toggle_comment(&mut text, sel);
        // The whole block stays selected, so a second Ctrl+/ toggles it back.
        edits::replace_text(ctx, cx.doc, text, sel);
        self.focus_editor = true;
    }

    fn undo_redo(&mut self, ctx: &egui::Context, doc: &mut Document, undo: bool, now: f64) {
        let mut state = TextEditState::load(ctx, text_id()).unwrap_or_default();
        let current = (state.cursor.char_range().unwrap_or_default(), doc.text.clone());
        let mut undoer = state.undoer();
        let target = if undo { undoer.undo(&current).cloned() } else { undoer.redo(&current).cloned() };
        match target {
            Some((range, text)) => {
                if text != doc.text {
                    doc.text = text;
                    doc.mark_edited();
                }
                state.cursor.set_char_range(Some(range));
                self.reveal_caret(&doc.text, from_range(range));
            }
            None => self.set_notice(if undo { "Nothing to undo." } else { "Nothing to redo." }, now),
        }
        state.set_undoer(undoer);
        state.store(ctx, text_id());
        self.focus_editor = true;
    }

    // ------------------------------------------------------------ toolbar, bars, banners

    fn toolbar(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let pal = theme::palette(ui);
        let editable = !cx.run.running;
        ui.horizontal(|ui| {
            if ui.small_button("🔍 Find").on_hover_text("Find text in the source (Ctrl+F)").clicked() {
                self.request(EditorRequest::Find);
            }
            if ui.small_button("Replace").on_hover_text("Find and replace text (Ctrl+H)").clicked() {
                self.request(EditorRequest::Replace);
            }
            if ui.small_button("Go to line").on_hover_text("Jump to a line number (Ctrl+G)").clicked() {
                self.request(EditorRequest::GotoLine);
            }
            ui.separator();
            let comment = ui
                .add_enabled(editable, egui::Button::new("# Comment").small())
                .on_hover_text("Comment out the selected lines with #, or uncomment them (Ctrl+/)")
                .on_disabled_hover_text(LOCKED_HINT);
            if comment.clicked() {
                self.request(EditorRequest::ToggleComment);
            }
            let undo = ui
                .add_enabled(editable, egui::Button::new("⟲ Undo").small())
                .on_hover_text("Undo the last edit (Ctrl+Z)")
                .on_disabled_hover_text(LOCKED_HINT);
            if undo.clicked() {
                self.request(EditorRequest::Undo);
            }
            let redo = ui
                .add_enabled(editable, egui::Button::new("⟳ Redo").small())
                .on_hover_text("Redo the last undone edit (Ctrl+Y)")
                .on_disabled_hover_text(LOCKED_HINT);
            if redo.clicked() {
                self.request(EditorRequest::Redo);
            }
            ui.separator();
            ui.checkbox(&mut self.follow_pc, "Follow PC").on_hover_text(
                "While stepping, scroll to the line of the next instruction to run \
                 (the highlighted line with the arrow in the margin).",
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let lines = ops::line_count(&cx.doc.text);
                let caret = self.cursor_line_col().map(|(l, c)| format!("Ln {l}, Col {c}   ")).unwrap_or_default();
                ui.label(RichText::new(format!("{caret}{lines} lines")).monospace().color(pal.muted))
                    .on_hover_text("Text cursor position and the number of lines in the file. Hover over an instruction, directive or register in the code for a quick explanation; press F1 to open it in the Reference.");
            });
        });
    }

    fn find_bar(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, replace: bool, now: f64) {
        let pal = theme::palette(ui);
        let ctx = ui.ctx().clone();
        let editable = !cx.run.running;
        self.find.refresh(&cx.doc.text);
        let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
        let shift = ui.input(|i| i.modifiers.shift);
        let mut navigate: Option<bool> = None;
        let mut query_changed = false;
        let (mut do_replace, mut do_replace_all, mut close, mut show_replace) = (false, false, false, false);
        egui::Grid::new("editor_find_grid").num_columns(2).spacing([6.0, 3.0]).show(ui, |ui| {
            ui.label("Find");
            ui.horizontal(|ui| {
                let resp = ui.add(
                    egui::TextEdit::singleline(&mut self.find.query)
                        .id(find_id())
                        .desired_width(200.0)
                        .hint_text("text to find"),
                );
                if std::mem::take(&mut self.focus_bar) {
                    resp.request_focus();
                    let mut state = TextEditState::load(&ctx, find_id()).unwrap_or_default();
                    let len = self.find.query.chars().count();
                    state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(0), CCursor::new(len))));
                    state.store(&ctx, find_id());
                }
                query_changed |= resp.changed();
                if resp.lost_focus() && enter_pressed {
                    navigate = Some(!shift);
                    resp.request_focus();
                }
                if ui.small_button("⏶").on_hover_text("Previous match (Shift+Enter)").clicked() {
                    navigate = Some(false);
                }
                if ui.small_button("⏷").on_hover_text("Next match (Enter)").clicked() {
                    navigate = Some(true);
                }
                query_changed |= ui
                    .toggle_value(&mut self.find.opts.match_case, "Aa")
                    .on_hover_text("Match case: only find text with exactly the same upper/lower case")
                    .changed();
                query_changed |= ui
                    .toggle_value(&mut self.find.opts.whole_word, "W")
                    .on_hover_text("Whole word: skip matches inside longer names (so $t1 does not match $t10)")
                    .changed();
                let counter = search::counter_text(&self.find.query, self.find.matches.len(), self.find.current);
                let color = if self.find.matches.is_empty() { pal.error } else { pal.muted };
                ui.label(RichText::new(counter).color(color));
                if !replace && ui.small_button("Replace…").on_hover_text("Show the replace field (Ctrl+H)").clicked()
                {
                    show_replace = true;
                }
                if ui.small_button("✖").on_hover_text("Close the find bar (Esc)").clicked() {
                    close = true;
                }
            });
            ui.end_row();
            if replace {
                ui.label("Replace");
                ui.horizontal(|ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.find.replacement)
                            .id(replace_id())
                            .desired_width(200.0)
                            .hint_text("replacement text"),
                    );
                    if resp.lost_focus() && enter_pressed {
                        do_replace = true;
                        resp.request_focus();
                    }
                    let can = editable && !self.find.matches.is_empty();
                    let why = if editable { "No matches to replace." } else { LOCKED_HINT };
                    do_replace |= ui
                        .add_enabled(can, egui::Button::new("Replace").small())
                        .on_hover_text("Replace the highlighted match, then move to the next one (Enter in this field)")
                        .on_disabled_hover_text(why)
                        .clicked();
                    do_replace_all |= ui
                        .add_enabled(can, egui::Button::new("Replace all").small())
                        .on_hover_text(format!(
                            "Replace all {} matches at once (a single Undo restores them)",
                            self.find.matches.len()
                        ))
                        .on_disabled_hover_text(why)
                        .clicked();
                });
                ui.end_row();
            }
        });
        if query_changed {
            self.find.refresh(&cx.doc.text);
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
        if show_replace {
            self.bar = Bar::Find { replace: true };
        }
        if close {
            self.close_bar();
        }
    }

    /// Keep the caret of `sel` in view (edits made outside the `TextEdit`
    /// do not trigger its own scroll-to-cursor).
    fn reveal_caret(&mut self, text: &str, sel: Selection) {
        let (line, col) = ops::line_col(text, sel.cursor);
        self.pending_scroll = Some(PendingScroll { line, cols: Some(col..col + 1), center: false });
    }

    /// Select match `i` in the editor and scroll to it.
    fn reveal_match(&mut self, i: usize) {
        if let Some(m) = self.find.matches.get(i) {
            self.pending_selection = Some(Selection::new(m.chars.start, m.chars.end));
            self.pending_scroll = Some(PendingScroll { line: m.line, cols: Some(m.cols.clone()), center: true });
        }
    }

    fn step_match(&mut self, forward: bool) {
        let n = self.find.matches.len();
        if n == 0 {
            return;
        }
        let i = match (self.find.current, forward) {
            (Some(i), true) => (i + 1) % n,
            (Some(i), false) => (i + n - 1) % n,
            (None, true) => search::next_match(&self.find.matches, self.find.origin).unwrap_or(0),
            (None, false) => search::prev_match(&self.find.matches, self.find.origin).unwrap_or(0),
        };
        self.find.current = Some(i);
        self.find.origin = self.find.matches[i].bytes.start;
        self.reveal_match(i);
    }

    fn replace_current(&mut self, ctx: &egui::Context, cx: &mut PanelCtx) {
        if cx.run.running {
            return;
        }
        self.find.refresh(&cx.doc.text);
        let Some(m) = self.find.current.and_then(|i| self.find.matches.get(i)).cloned() else {
            self.step_match(true);
            return;
        };
        let caret_byte = m.bytes.start + self.find.replacement.len();
        edits::apply_edits(ctx, cx.doc, &[match_edit(&m, &self.find.replacement)]);
        self.find.origin = caret_byte;
        self.find.refresh(&cx.doc.text);
        if let Some(i) = self.find.current {
            self.reveal_match(i);
        }
    }

    fn replace_all(&mut self, ctx: &egui::Context, cx: &mut PanelCtx, now: f64) {
        if cx.run.running {
            return;
        }
        self.find.refresh(&cx.doc.text);
        let n = self.find.matches.len();
        if n == 0 {
            return;
        }
        let replacement = &self.find.replacement;
        let all: Vec<edits::TextEditOp> = self.find.matches.iter().map(|m| match_edit(m, replacement)).collect();
        if let Some(sel) = edits::apply_edits(ctx, cx.doc, &all) {
            self.reveal_caret(&cx.doc.text, sel);
        }
        self.find.origin = 0;
        self.find.refresh(&cx.doc.text);
        let what = if n == 1 { "occurrence" } else { "occurrences" };
        self.set_notice(format!("Replaced {n} {what} of \"{}\". Undo (Ctrl+Z) restores them.", self.find.query), now);
    }

    fn goto_bar(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let pal = theme::palette(ui);
        let lines = ops::line_count(&cx.doc.text);
        let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
        let (mut go, mut close) = (false, false);
        ui.horizontal(|ui| {
            ui.label("Go to line");
            let resp = ui.add(
                egui::TextEdit::singleline(&mut self.goto_text)
                    .id(goto_id())
                    .desired_width(70.0)
                    .hint_text(format!("1-{lines}")),
            );
            if std::mem::take(&mut self.focus_bar) {
                resp.request_focus();
            }
            if resp.changed() {
                self.goto_error = None;
            }
            go |= resp.lost_focus() && enter_pressed;
            go |= ui.small_button("Go").on_hover_text("Move the text cursor to that line (Enter)").clicked();
            match &self.goto_error {
                Some(err) => ui.label(RichText::new(err).color(pal.error)),
                None => ui.label(RichText::new(format!("The file has {lines} lines.")).color(pal.muted)),
            };
            close |= ui.small_button("✖").on_hover_text("Close (Esc)").clicked();
        });
        if go {
            match ops::parse_line_number(&self.goto_text, lines) {
                Ok(line) => {
                    self.goto_line(&cx.doc.text, line - 1);
                    self.bar = Bar::Hidden;
                }
                Err(msg) => {
                    self.goto_error = Some(msg);
                    ui.memory_mut(|m| m.request_focus(goto_id()));
                }
            }
        }
        if close {
            self.close_bar();
        }
    }

    fn banners(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, now: f64) {
        let pal = theme::palette(ui);
        if cx.run.running
            && banner(
                ui,
                pal.info,
                "🔒",
                "The program is running, so the source is read-only. Pause (F6) to edit it.",
                Some(("Pause", "Pause the program (F6)")),
            )
        {
            cx.act(Action::Pause);
        }
        if cx.machine.program.is_some()
            && cx.doc.needs_assemble()
            && banner(
                ui,
                pal.warning,
                "⚠",
                "Source changed since last assemble: the simulator is still running the previous version.",
                Some(("Assemble (F3)", "Assemble the edited source and reload the program (F3)")),
            )
        {
            cx.act(Action::Assemble);
        }
        match &self.notice {
            Some((text, until)) if now < *until => {
                let text = text.clone();
                let remaining = *until - now;
                banner(ui, pal.info, "ℹ", &text, None);
                ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(remaining.max(0.05)));
            }
            Some(_) => self.notice = None,
            None => {}
        }
    }

    // ------------------------------------------------------------ code area

    /// Breakpoints, PC line, code lines and diagnostics for this frame.
    fn collect_markers(&mut self, cx: &PanelCtx) -> Markers {
        let mut m = Markers::default();
        if let Some(program) = cx.machine.program.clone() {
            if cx.machine.status != Status::Idle {
                m.pc = cx.machine.cpu.pc;
                m.pc_line = cx.machine.source_loc_at_pc().filter(|l| l.file == 0).map(|l| l.line);
            }
            m.breakpoints = cx
                .machine
                .breakpoints
                .iter()
                .filter_map(|&addr| program.text_at(addr))
                .filter(|e| e.loc.file == 0)
                .map(|e| e.loc.line)
                .collect();
            let lines = match &self.code_lines {
                Some((p, lines)) if Arc::ptr_eq(p, &program) => Arc::clone(lines),
                _ => {
                    let lines: Arc<HashSet<u32>> =
                        Arc::new(program.text.iter().filter(|e| e.loc.file == 0).map(|e| e.loc.line).collect());
                    self.code_lines = Some((Arc::clone(&program), Arc::clone(&lines)));
                    lines
                }
            };
            m.code_lines = Some(lines);
        } else {
            self.code_lines = None;
        }
        for d in cx.doc.diagnostics.iter().filter(|d| d.loc.file == 0) {
            m.diags.entry(d.loc.line).or_default().push(DiagMark {
                severity: d.severity,
                column: d.column,
                message: d.message.clone(),
            });
        }
        m
    }

    /// Scroll to the PC line when it moves (if following and the change is visible to a human).
    fn follow_pc_line(&mut self, markers: &Markers, cx: &PanelCtx) {
        let Some(line) = markers.pc_line else {
            self.followed_pc_line = None;
            return;
        };
        let watchable = !cx.run.running || (1..=100).contains(&cx.settings.run_speed);
        if self.follow_pc && watchable && self.followed_pc_line != Some(line) {
            self.followed_pc_line = Some(line);
            if self.pending_scroll.is_none() {
                self.pending_scroll =
                    Some(PendingScroll { line: (line as usize).saturating_sub(1), cols: None, center: false });
            }
        }
    }

    fn code_area(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let ctx = ui.ctx().clone();
        let pal = theme::palette(ui);
        let font_id = egui::TextStyle::Monospace.resolve(ui.style());
        let (row_height, char_width) = ui.fonts_mut(|f| (f.row_height(&font_id), f.glyph_width(&font_id, '0')));
        let editable = !cx.run.running;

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
            state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(0))));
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

        let markers = self.collect_markers(cx);
        self.follow_pc_line(&markers, cx);
        // Same (cached) galley the TextEdit's layouter returns; needed up front for the width.
        let galley = self.highlighter.layout(ui, &cx.doc.text, &font_id);
        let names = self.highlighter.names();
        let gutter = GutterGeometry::new(galley.rows.len(), row_height, char_width, cx.settings.show_line_numbers);
        let margin = egui::Margin { left: 6, right: 6, top: 2, bottom: 2 };
        let content_width = galley.size().x + f32::from(margin.left + margin.right) + 2.0 * char_width;
        let find_active = matches!(self.bar, Bar::Find { .. }) && !self.find.query.is_empty();

        let mut scroll_area = egui::ScrollArea::both().id_salt(CODE_SCROLL_SALT).auto_shrink([false, false]);
        if reset_view {
            scroll_area = scroll_area.scroll_offset(egui::Vec2::ZERO);
        }
        let scrolled = scroll_area.show(ui, |ui| {
            let clip = ui.clip_rect();
            let background = ui.painter().add(Shape::Noop);
            let output = ui
                .horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                    ui.add_space(gutter.width);
                    let min_size = vec2(ui.available_width().max(content_width), ui.available_height());
                    let highlighter = &mut self.highlighter;
                    let mut layouter = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _wrap_width: f32| {
                        highlighter.layout(ui, buf.as_str(), &font_id)
                    };
                    let mut readonly: &str;
                    let buffer: &mut dyn egui::TextBuffer = if editable {
                        &mut cx.doc.text
                    } else {
                        readonly = cx.doc.text.as_str();
                        &mut readonly
                    };
                    egui::TextEdit::multiline(buffer)
                        .id(text_id())
                        .code_editor()
                        .frame(egui::Frame::NONE.inner_margin(margin))
                        .desired_width(f32::INFINITY)
                        .min_size(min_size)
                        .hint_text("Type MIPS assembly here, or open an example from the File menu.")
                        .layouter(&mut layouter)
                        .show(ui)
                })
                .inner;
            if editable && output.response.changed() {
                cx.doc.mark_edited();
            }

            let galley = Arc::clone(&output.galley);
            let gpos = output.galley_pos;
            let rows = &galley.rows;
            let has_focus = output.response.has_focus();
            let caret_row = output.cursor_range.map(|r| galley.layout_from_cursor(r.primary));
            if let Some(lc) = caret_row {
                self.cursor = Some((lc.row + 1, lc.column.0 + 1));
            }
            let caret_row = caret_row.map(|lc| lc.row).filter(|_| has_focus);
            let first = rows.partition_point(|r| gpos.y + r.max_y() < clip.top());
            let last = rows.partition_point(|r| gpos.y + r.min_y() <= clip.bottom()).max(first);
            let visible = first..last;
            let text_left = clip.left() + gutter.width;
            let row_y = |i: usize| (gpos.y + rows[i].min_y())..=(gpos.y + rows[i].max_y());
            let col_x = |i: usize, col: usize| gpos.x + rows[i].pos.x + rows[i].x_offset(CharIndex(col));

            // ---- behind the text: background, line tints, search matches
            let mut shapes = vec![Shape::rect_filled(
                Rect::from_min_max(pos2(text_left, clip.top()), clip.max),
                0,
                ui.visuals().text_edit_bg_color(),
            )];
            for i in visible.clone() {
                let line = i as u32 + 1;
                let tint = if markers.pc_line == Some(line) {
                    Some(pal.current_line_bg)
                } else if let Some(sev) = markers.worst(line) {
                    Some(match sev {
                        Severity::Error => pal.error.gamma_multiply(0.14),
                        Severity::Warning => pal.warning.gamma_multiply(0.12),
                    })
                } else if caret_row == Some(i) {
                    Some(pal.muted.gamma_multiply(0.12))
                } else {
                    None
                };
                if let Some(color) = tint {
                    shapes.push(Shape::rect_filled(
                        Rect::from_x_y_ranges(text_left..=clip.right(), row_y(i)),
                        0,
                        color,
                    ));
                }
            }
            if find_active {
                let ms = &self.find.matches;
                let start = ms.partition_point(|m| m.line < visible.start);
                for (k, m) in ms.iter().enumerate().skip(start) {
                    if m.line >= visible.end || m.line >= rows.len() {
                        break;
                    }
                    let (x0, x1) = (col_x(m.line, m.cols.start), col_x(m.line, m.cols.end));
                    let r = Rect::from_x_y_ranges(x0..=x1.max(x0 + 2.0), row_y(m.line));
                    if self.find.current == Some(k) {
                        shapes.push(Shape::rect_filled(r, 2, pal.warning.gamma_multiply(0.55)));
                        shapes.push(Shape::rect_stroke(r, 2, Stroke::new(1.0, pal.warning), StrokeKind::Outside));
                    } else {
                        shapes.push(Shape::rect_filled(r, 2, pal.warning.gamma_multiply(0.25)));
                    }
                }
            }
            ui.painter().set(background, Shape::Vec(shapes));

            // ---- on top of the text: squiggles under diagnostics
            let text_painter = ui.painter_at(Rect::from_min_max(pos2(text_left, clip.top()), clip.max));
            for i in visible.clone() {
                let Some(diags) = markers.diags.get(&(i as u32 + 1)) else { continue };
                let line_text = rows[i].text();
                for d in diags {
                    let span = ops::diagnostic_span(&line_text, d.column);
                    let x0 = col_x(i, span.start);
                    let x1 = col_x(i, span.end).max(x0 + char_width);
                    let color = if d.severity == Severity::Error { pal.error } else { pal.warning };
                    paint_squiggle(&text_painter, x0, x1, *row_y(i).end() - 2.0, color);
                }
            }

            // ---- the gutter
            let gutter_rect = Rect::from_min_max(clip.min, pos2(clip.left() + gutter.width, clip.bottom()));
            let gutter_resp = ui.interact(gutter_rect, gutter_id(), Sense::click());
            let row_under = |y: f32| row_at(&galley, y - gpos.y);
            let hover_row = gutter_resp.hover_pos().and_then(|p| row_under(p.y));
            let clicked_row = if gutter_resp.clicked() {
                gutter_resp.interact_pointer_pos().and_then(|p| row_under(p.y))
            } else {
                None
            };
            let painter = ui.painter_at(gutter_rect);
            painter.rect_filled(gutter_rect, 0, ui.visuals().panel_fill);
            painter.vline(
                gutter_rect.right() - 0.5,
                gutter_rect.y_range(),
                ui.visuals().widgets.noninteractive.bg_stroke,
            );
            let icon_font = egui::FontId::new(font_id.size * 0.85, font_id.family.clone());
            for i in visible.clone() {
                let line = i as u32 + 1;
                let y = row_y(i);
                let yc = (y.start() + y.end()) / 2.0;
                let bp_center = pos2(gutter_rect.left() + gutter.bp_w / 2.0 + 1.0, yc);
                let radius = (row_height * 0.3).min(gutter.bp_w * 0.4);
                let can_break = markers.code_lines.as_ref().is_none_or(|l| l.contains(&line));
                if markers.breakpoints.contains(&line) {
                    painter.circle_filled(bp_center, radius, pal.breakpoint);
                } else if hover_row == Some(i) && can_break {
                    painter.circle_filled(bp_center, radius, pal.breakpoint.gamma_multiply(0.35));
                }
                if markers.pc_line == Some(line) {
                    let r = radius * 1.1;
                    let points = vec![
                        pos2(bp_center.x - r * 0.8, yc - r),
                        pos2(bp_center.x + r, yc),
                        pos2(bp_center.x - r * 0.8, yc + r),
                    ];
                    painter.add(Shape::convex_polygon(
                        points,
                        pal.pc_marker,
                        Stroke::new(1.0, ui.visuals().panel_fill),
                    ));
                }
                if gutter.num_w > 0.0 {
                    let color = if markers.pc_line == Some(line) {
                        pal.pc_marker
                    } else if caret_row == Some(i) {
                        ui.visuals().strong_text_color()
                    } else {
                        pal.muted
                    };
                    let x = gutter_rect.left() + gutter.bp_w + gutter.num_w - 2.0;
                    painter.text(pos2(x, yc), Align2::RIGHT_CENTER, line.to_string(), font_id.clone(), color);
                }
                if let Some(sev) = markers.worst(line) {
                    let (icon, color) = match sev {
                        Severity::Error => ("✖", pal.error),
                        Severity::Warning => ("⚠", pal.warning),
                    };
                    let x = gutter_rect.left() + gutter.bp_w + gutter.num_w + gutter.diag_w / 2.0;
                    painter.text(pos2(x, yc), Align2::CENTER_CENTER, icon, icon_font.clone(), color);
                }
            }
            if let Some(i) = clicked_row {
                cx.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, i as u32 + 1)));
            }
            if let Some(i) = hover_row {
                let line = i as u32 + 1;
                gutter_resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_ui_at_pointer(|ui| gutter_tooltip(ui, line, &markers, &pal));
            }

            // ---- pending scroll (go to line, find, follow PC)
            if let Some(ps) = self.pending_scroll.take()
                && ps.line < rows.len()
            {
                let (x0, x1) = match &ps.cols {
                    Some(c) => (col_x(ps.line, c.start), col_x(ps.line, c.end)),
                    None => (gpos.x, gpos.x + 1.0),
                };
                // Include the gutter's width so the target is not hidden under it.
                let target = Rect::from_x_y_ranges((x0 - gutter.width)..=x1.max(x0 + 1.0), row_y(ps.line));
                if !clip.contains_rect(target) {
                    ui.scroll_to_rect(target, if ps.center { Some(Align::Center) } else { None });
                }
            }

            // ---- hover help, Ctrl+click to definition, context menu
            let pointer_row_col = output.response.hover_pos().filter(|p| !gutter_rect.contains(*p)).and_then(|p| {
                let i = row_under(p.y)?;
                let x = p.x - gpos.x - rows[i].pos.x;
                let col = rows[i].glyphs.iter().position(|g| x >= g.pos.x && x < g.max_x());
                Some((i, col))
            });
            let mut hovered_target = None;
            if let Some((i, Some(col))) = pointer_row_col {
                let line_text = rows[i].text();
                let byte = ops::char_to_byte(&line_text, col);
                let target = help::target_at(&line_text, byte, Some(&names)).map(|(t, _)| t);
                let diags: Vec<&DiagMark> = markers
                    .diags
                    .get(&(i as u32 + 1))
                    .map(|ds| ds.iter().filter(|d| ops::diagnostic_span(&line_text, d.column).contains(&col)).collect())
                    .unwrap_or_default();
                let pointer_busy = ctx.input(|inp| inp.pointer.any_down());
                if (target.is_some() || !diags.is_empty()) && !pointer_busy {
                    let help = target.as_ref().map(help::help_for);
                    output
                        .response
                        .response
                        .clone()
                        .on_hover_ui_at_pointer(|ui| help_tooltip(ui, help.as_ref(), &diags, &pal));
                }
                hovered_target = target;
            }
            if output.response.clicked()
                && ctx.input(|i| i.modifiers.command)
                && let Some(line) = hovered_target.as_ref().and_then(HelpTarget::definition_line)
            {
                self.goto_line(&cx.doc.text, (line as usize).saturating_sub(1));
            }
            if output.response.secondary_clicked() {
                self.context = pointer_row_col.map(|(i, _)| ContextInfo {
                    line: i as u32 + 1,
                    target: hovered_target.clone(),
                    selection: editor_selection(&ctx),
                });
            }
            output.response.context_menu(|ui| self.context_menu(ui, cx, editable));
        });
        debug_assert_eq!(scrolled.id, scroll_id, "the reset above must target the code area's ScrollArea");
    }

    fn context_menu(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx, editable: bool) {
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        let info = self.context.clone();
        if let Some(info) = &info {
            if ui
                .button(format!("Toggle breakpoint on line {}", info.line))
                .on_hover_text("Pause execution before this line runs (you can also click its line number)")
                .clicked()
            {
                cx.act(Action::ToggleBreakpointAtLine(SourceLoc::new(0, info.line)));
                ui.close();
            }
            if let Some(target) = &info.target {
                if let Some(r) = target.reference()
                    && ui.button(format!("Look up {} in Reference", target.display_name())).clicked()
                {
                    cx.act(Action::ShowReference(r));
                    ui.close();
                }
                if let Some(def) = target.definition_line()
                    && ui.button(format!("Go to definition of {} (line {def})", target.display_name())).clicked()
                {
                    self.goto_line(&cx.doc.text, (def as usize).saturating_sub(1));
                    ui.close();
                }
            }
            ui.separator();
        }
        let selection = info.as_ref().and_then(|i| i.selection);
        if ui
            .add_enabled(editable, egui::Button::new("Toggle comment").shortcut_text("Ctrl+/"))
            .on_disabled_hover_text(LOCKED_HINT)
            .clicked()
        {
            self.toggle_comment_with(&ctx, cx, selection.unwrap_or_default(), now);
            ui.close();
        }
        if ui.add(egui::Button::new("Find…").shortcut_text("Ctrl+F")).clicked() {
            self.open_find(&cx.doc.text, selection, false);
            ui.close();
        }
        if ui.add(egui::Button::new("Replace…").shortcut_text("Ctrl+H")).clicked() {
            self.open_find(&cx.doc.text, selection, true);
            ui.close();
        }
        if ui.add(egui::Button::new("Go to line…").shortcut_text("Ctrl+G")).clicked() {
            self.request(EditorRequest::GotoLine);
            ui.close();
        }
    }
}

// ---------------------------------------------------------------- helpers

/// The edit that replaces a find match with `replacement`.
fn match_edit(m: &search::Match, replacement: &str) -> edits::TextEditOp {
    let line = u32::try_from(m.line + 1).unwrap_or(u32::MAX);
    edits::TextEditOp { line, chars: m.cols.clone(), replacement: replacement.to_string() }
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

/// A coloured notice strip with an icon, text and an optional button.
/// Returns whether the button was clicked.
fn banner(ui: &mut egui::Ui, color: Color32, icon: &str, text: &str, button: Option<(&str, &str)>) -> bool {
    let mut clicked = false;
    egui::Frame::new()
        .fill(color.gamma_multiply(0.15))
        .stroke(Stroke::new(1.0, color.gamma_multiply(0.6)))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(icon).color(color));
                ui.label(text);
                if let Some((label, tip)) = button {
                    clicked = ui.small_button(label).on_hover_text(tip).clicked();
                }
            });
        });
    clicked
}

fn severity_style(severity: Severity, pal: &Palette) -> (&'static str, &'static str, Color32) {
    match severity {
        Severity::Error => ("✖", "Error", pal.error),
        Severity::Warning => ("⚠", "Warning", pal.warning),
    }
}

/// Tooltip for the margin of one line.
fn gutter_tooltip(ui: &mut egui::Ui, line: u32, markers: &Markers, pal: &Palette) {
    ui.set_max_width(380.0);
    ui.label(RichText::new(format!("Line {line}")).strong());
    if markers.pc_line == Some(line) {
        ui.label(
            RichText::new(format!("Next instruction to run is on this line (PC = 0x{:08x}).", markers.pc))
                .color(pal.pc_marker),
        );
    }
    let has_bp = markers.breakpoints.contains(&line);
    let hint = match &markers.code_lines {
        _ if has_bp => "Breakpoint: execution pauses before this line runs. Click to remove it.".to_string(),
        Some(lines) if !lines.contains(&line) => {
            "No instruction was assembled from this line, so it cannot have a breakpoint.".to_string()
        }
        Some(_) => "Click to set a breakpoint: execution will pause before this line runs.".to_string(),
        None => "Click to toggle a breakpoint (breakpoints need an assembled program: press F3).".to_string(),
    };
    ui.label(RichText::new(hint).color(if has_bp { pal.breakpoint } else { pal.muted }));
    if let Some(diags) = markers.diags.get(&line) {
        ui.separator();
        for d in diags {
            let (icon, kind, color) = severity_style(d.severity, pal);
            ui.label(RichText::new(format!("{icon} {kind}: {}", d.message)).color(color));
        }
    }
}

/// Tooltip for a token in the text: diagnostics under the pointer, then help.
fn help_tooltip(ui: &mut egui::Ui, help: Option<&Help>, diags: &[&DiagMark], pal: &Palette) {
    ui.set_max_width(440.0);
    for d in diags {
        let (icon, kind, color) = severity_style(d.severity, pal);
        ui.label(RichText::new(format!("{icon} {kind}: {}", d.message)).color(color));
    }
    let Some(help) = help else { return };
    if !diags.is_empty() {
        ui.separator();
    }
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&help.title).monospace().strong());
        ui.label(RichText::new(format!("— {}", help.summary)));
    });
    for line in &help.lines {
        match line {
            HelpLine::Text(s) => {
                ui.label(s);
            }
            HelpLine::Code(s) => {
                ui.label(RichText::new(s).monospace());
            }
            HelpLine::Hint(s) => {
                ui.label(RichText::new(s).color(pal.muted).small());
            }
        }
    }
}

/// Editor hooks for the shell (PLAN §3 C18).
impl EditorPanel {
    /// The tab's badge (title suffix and mark).
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let _ = cx;
        None
    }

    /// Items drawn in the tab bar to the right of the tabs.
    pub fn tab_bar_accessory(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let _ = (ui, cx);
    }

    /// Whether the editor has an edit to undo: the TextEdit's undoer has an
    /// undo point other than the current caret and text (as of the last frame
    /// the editor was drawn; `false` before it ever was).
    pub fn can_undo(&self, ctx: &egui::Context) -> bool {
        let _ = ctx; // The answer is kept up to date by `ui` (cloning the undoer is costly).
        self.undo_flags.can_undo
    }

    /// Whether the editor has an undone edit to redo (the TextEdit's undoer, as
    /// of the last frame the editor was drawn).
    pub fn can_redo(&self, ctx: &egui::Context) -> bool {
        let _ = ctx; // As `can_undo`.
        self.undo_flags.can_redo
    }

    /// Whether text is selected in the editor.
    pub fn has_selection(&self, ctx: &egui::Context) -> bool {
        editor_selection(ctx).is_some_and(|sel| !sel.is_empty())
    }

    /// A hint for the Write status bar ("FIND · 3 MATCHES", …). None so far:
    /// the Write status model (SHELL-HEADER, W-CHROME) decides what it shows.
    pub fn status_hint(&self) -> Option<String> {
        None
    }
}

/// What the caret is on (the reference target F1 would open) and its 1-based
/// line: the lookup of F1, without opening anything. Labels, macros and
/// `.eqv` names resolve once the editor has drawn this revision of `doc`.
pub fn caret_target(ctx: &egui::Context, doc: &Document) -> Option<(HelpTarget, u32)> {
    let names = ctx
        .data(|d| d.get_temp::<PublishedNames>(names_id()))
        .filter(|&(id, revision, _)| (id, revision) == (doc.id, doc.revision))
        .map(|(_, _, names)| names)
        .unwrap_or_default();
    match lookup_at_caret(ctx, &doc.text, &names)? {
        (Some(target), _, Some(line)) => Some((target, line)),
        _ => None,
    }
}
