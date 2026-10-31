//! Source code editor: syntax highlighting, a gutter with line numbers,
//! breakpoints, the current-PC marker and assembler diagnostics, plus
//! find/replace, go-to-line, auto-indent, soft tabs, comment toggling and
//! hover help for mnemonics, directives and registers.
//!
//! Layout, top to bottom (`chrome.rs`): the 34 px file tab strip (the
//! document, its `.include`d files read-only, the save note), the find /
//! replace or go-to-line bar (when open), notice strips (F1 notices, editing
//! locked while running, stale program, converted encoding, lossy bytes, an
//! included file), the code area (`code_area.rs`: gutter, tints, overview
//! ruler, long-line markers, error popover, hover card) or an included file
//! (`include_viewer::body`), and the 28 px footer. A blank document shows one
//! editable row and the start chooser below it (`start.rs`). The Messages
//! popover (`messages_popover.rs`) opens over the code from
//! `nav.open_messages_popover`.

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
use crate::build_report::{ProblemFix, QuickFix};
use crate::document::Document;
use crate::panels::{Tab, TabBadge};
use chrome::View;
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, Key, Modifiers, Rect, UiBuilder, Vec2, pos2, vec2};
use help::HelpTarget;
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
    /// The find / replace bar; `replace`: Ctrl+H opened it (the Replace
    /// field takes the focus; the field itself is always shown).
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
    /// Why the query is not a valid regular expression (regex on).
    error: Option<String>,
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
        match search::search(text, &self.query, self.opts) {
            Ok(matches) => {
                self.matches = matches;
                self.error = None;
            }
            Err(reason) => {
                self.matches = Vec::new();
                self.error = Some(reason);
            }
        }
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

/// One problem shown in the gutter / as an underline (from `doc.problems()`).
pub struct DiagMark {
    severity: Severity,
    column: Option<u32>,
    message: String,
    /// The quick fix its message suggests.
    fix: Option<QuickFix>,
}

/// Per-line decorations gathered from the machine and document each frame.
#[derive(Default)]
struct Markers {
    /// 1-based line of the instruction at the PC (when it is in this file).
    pc_line: Option<u32>,
    pc: u32,
    /// Lines with a breakpoint.
    breakpoints: HashSet<u32>,
    /// Lines with a disabled breakpoint (`BreakpointBook::disabled_addrs`).
    disabled: HashSet<u32>,
    /// Lines that produced instructions (`None` when nothing is assembled).
    code_lines: Option<Arc<HashSet<u32>>>,
    /// Problems by line (each distinct one once).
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
    /// The code area's ruler grabs and last geometry.
    code: code_area::CodeAreaState,
    /// The error popover under the caret.
    popover: popover::ErrorPopover,
    /// The start chooser of a blank document.
    start: start::StartChooser,
    /// File tabs, the included file shown, the hover state and other chrome state.
    chrome: chrome::ChromeState,
    /// The Messages popover (PLAN D25).
    messages: messages_popover::MessagesPopover,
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
            code: code_area::CodeAreaState::default(),
            popover: popover::ErrorPopover::default(),
            start: start::StartChooser::default(),
            chrome: chrome::ChromeState::default(),
            messages: messages_popover::MessagesPopover::default(),
        }
    }

    /// Where the code was drawn last frame (audits place the pointer on a token).
    #[cfg(test)]
    pub fn drawn_view(&self) -> Option<code_area::ViewInfo> {
        self.code.view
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

    /// Draw the editor tab: file tabs, find / go-to bar, notices, the code
    /// (or an included file), the footer and the Messages popover.
    pub fn ui(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        self.detect_new_document(&ctx, cx.doc);
        let tabs = chrome::include_tabs(cx.doc);
        if self.chrome.view != View::Main && self.shown_include(&tabs).is_none() {
            // The include went away (re-assembled without it).
            self.show_main(&ctx);
        }
        self.consume_nav(&ctx, cx, &tabs, now);
        self.consume_edit_nav(&ctx, cx, &tabs, now);
        if std::mem::take(&mut cx.nav.open_messages_popover) {
            self.messages.open(&ctx);
        }
        self.handle_shortcuts(ui, cx, now);

        let full = ui.available_rect_before_wrap();
        let s = crate::wb::metrics(ui).s;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        self.file_tabs(ui, cx, &tabs);
        let include = self.shown_include(&tabs);
        let include_text: Option<String> = include.as_ref().map(|tab| match &tab.path {
            Some(path) => self.chrome.text_of(path, now).clone().unwrap_or_default(),
            None => String::new(),
        });
        match self.bar {
            Bar::Hidden => {}
            Bar::Find { replace } => self.find_bar(ui, cx, replace, now, include_text.as_deref()),
            Bar::GotoLine => {
                let lines = chrome::file_lines(include_text.as_deref().unwrap_or(&cx.doc.text));
                self.goto_bar(ui, cx, lines);
            }
        }
        // After the bars (which may queue requests) but before the text is
        // drawn: the editor's selection is still intact here.
        self.process_requests(ui, cx, now, include_text.as_deref());
        self.notices(ui, cx, now, include.as_ref());

        let footer_h = (chrome::FOOTER_PX * s).round();
        let rest = ui.available_rect_before_wrap();
        let body = Rect::from_min_max(rest.min, pos2(rest.right(), (full.bottom() - footer_h).max(rest.top())));
        self.chrome.hover_token = None;
        ui.scope_builder(UiBuilder::new().max_rect(body), |ui| match &include {
            Some(tab) => self.include_view(ui, cx, tab, now),
            None => self.code_area(ui, cx),
        });
        let footer = Rect::from_min_max(pos2(full.left(), body.bottom()), full.max);
        self.footer(ui, cx, footer, include.as_ref());
        ui.advance_cursor_after_rect(Rect::from_min_max(rest.min, full.max));
        if self.messages.show(&ctx, body, cx.log, &cx.doc.text).is_some() {
            cx.act(Action::Focus(Tab::Messages));
        }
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
        self.chrome.new_document();
        self.messages.close();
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

    /// Handle `nav.editor_line` (from the Messages panel, Labels, Text
    /// Segment ...): a line of the document, or of an included file, which
    /// opens that file's include tab at the line (WA §7.1).
    fn consume_nav(&mut self, ctx: &egui::Context, cx: &mut PanelCtx, tabs: &[chrome::IncludeTab], now: f64) {
        let Some(loc) = cx.nav.editor_line.take() else { return };
        if loc.file == 0 {
            self.show_main(ctx);
            self.goto_line(&cx.doc.text, (loc.line as usize).saturating_sub(1));
        } else if let Some(tab) = chrome::tab_for(loc, cx.doc, cx.machine, tabs) {
            self.open_include(ctx, &tab.name, Some(loc.line));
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
    fn consume_edit_nav(&mut self, ctx: &egui::Context, cx: &mut PanelCtx, tabs: &[chrome::IncludeTab], now: f64) {
        if let Some(select) = cx.nav.editor_select.take() {
            if select.loc.file == 0 {
                self.show_main(ctx);
                self.select_span(&cx.doc.text, &select);
            } else if let Some(tab) = chrome::tab_for(select.loc, cx.doc, cx.machine, tabs) {
                self.open_include(ctx, &tab.name, Some(select.loc.line));
            } else {
                self.include_notice(cx, select.loc, now);
            }
        }
        let Some(insert) = cx.nav.editor_insert.take() else { return };
        if cx.run.running {
            self.set_notice(LOCKED_HINT, now);
            return;
        }
        // Inserting goes into the document: show it.
        self.show_main(ctx);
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
        if self.messages.is_open() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.messages.close();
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

    /// Carry out the queued requests; `include` is the text of the included
    /// file shown, if one is (find works there, read-only).
    fn process_requests(&mut self, ui: &egui::Ui, cx: &mut PanelCtx, now: f64, include: Option<&str>) {
        if self.requests.is_empty() {
            return;
        }
        let ctx = ui.ctx().clone();
        for req in std::mem::take(&mut self.requests) {
            if !matches!(req, EditorRequest::Find | EditorRequest::Replace | EditorRequest::GotoLine) {
                // Edits act on the document: show it.
                self.show_main(&ctx);
            }
            match req {
                EditorRequest::Find | EditorRequest::Replace => {
                    let replace = req == EditorRequest::Replace;
                    match include {
                        Some(text) => self.open_find(text, None, replace),
                        None => self.open_find(&cx.doc.text, editor_selection(&ctx), replace),
                    }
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

    /// Keep the caret of `sel` in view (edits made outside the `TextEdit`
    /// do not trigger its own scroll-to-cursor).
    fn reveal_caret(&mut self, text: &str, sel: Selection) {
        let (line, col) = ops::line_col(text, sel.cursor);
        self.pending_scroll = Some(PendingScroll { line, cols: Some(col..col + 1), center: false });
    }

    /// Select match `i` in the editor and scroll to it (in an included
    /// file: scroll to its line and put the caret there).
    fn reveal_match(&mut self, i: usize) {
        if let View::Include(name) = &self.chrome.view {
            if let Some(m) = self.find.matches.get(i) {
                let line = m.line as u32 + 1;
                self.chrome.scroll_to = Some(line);
                self.chrome.scrolls.entry(name.clone()).or_default().caret_line = Some(line);
            }
            return;
        }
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
        if cx.run.running || self.chrome.view != View::Main {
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
        if cx.run.running || self.chrome.view != View::Main {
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

    // ------------------------------------------------------------ code area

    /// Breakpoints, PC line, code lines and diagnostics for this frame.
    fn collect_markers(&mut self, cx: &PanelCtx) -> Markers {
        let mut m = Markers::default();
        if let Some(program) = cx.machine.program.clone() {
            if cx.machine.status != Status::Idle {
                m.pc = cx.machine.cpu.pc;
                m.pc_line = cx.machine.source_loc_at_pc().filter(|l| l.file == 0).map(|l| l.line);
            }
            let lines_of = |addrs: &mut dyn Iterator<Item = &u32>| -> HashSet<u32> {
                addrs
                    .filter_map(|&addr| program.text_at(addr))
                    .filter(|e| e.loc.file == 0)
                    .map(|e| e.loc.line)
                    .collect()
            };
            m.breakpoints = lines_of(&mut cx.machine.breakpoints.iter());
            m.disabled = lines_of(&mut cx.breakpoints.disabled_addrs.iter());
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
        // As you type (live checking) or from the last build (R31). A
        // repeated problem (one delay-slot warning per line) is marked once.
        let problems = cx.doc.problems();
        for pr in problems.problems.iter().filter(|pr| pr.loc.file == 0) {
            let marks = m.diags.entry(pr.loc.line).or_default();
            if marks.iter().any(|d| d.severity == pr.severity && d.column == pr.column && d.message == pr.text) {
                continue;
            }
            let fix = match &pr.fix {
                Some(ProblemFix::Quick(f) | ProblemFix::FixAll(f)) => Some(f.clone()),
                _ => None,
            };
            marks.push(DiagMark { severity: pr.severity, column: pr.column, message: pr.text.clone(), fix });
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

    /// The code area fills the rest of the tab. A blank document gets one
    /// editable row and the start chooser below it.
    fn code_area(&mut self, ui: &mut egui::Ui, cx: &mut PanelCtx) {
        let full = ui.available_rect_before_wrap();
        if !start::shows(&cx.doc.text, cx.run.running) {
            self.start.hide();
            self.code_view(ui, cx, full, false);
            return;
        }
        let style = highlight::CodeStyle::editor(ui);
        let row_h = style.row_height.unwrap_or_else(|| ui.fonts_mut(|f| f.row_height(&style.font)));
        let pad = 2.0 * (code_area::PAD_Y_PX * crate::wb::text::scale(ui.style(), true)).round();
        let rows = ops::line_count(&cx.doc.text) as f32;
        let code = Rect::from_min_size(full.min, vec2(full.width(), (rows * row_h + pad).min(full.height())));
        self.code_view(ui, cx, code, true);
        let rest = Rect::from_min_max(pos2(full.left(), code.bottom()), full.max);
        let action = ui
            .scope_builder(UiBuilder::new().max_rect(rest), |ui| {
                self.start.show(ui, rest, cx.settings, std::time::SystemTime::now())
            })
            .inner;
        if let Some(action) = action {
            self.start_action(ui.ctx(), cx, action);
        }
    }
}

// ---------------------------------------------------------------- helpers

/// The edit that replaces a find match with `replacement`.
fn match_edit(m: &search::Match, replacement: &str) -> edits::TextEditOp {
    let line = u32::try_from(m.line + 1).unwrap_or(u32::MAX);
    edits::TextEditOp { line, chars: m.cols.clone(), replacement: replacement.to_string() }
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

    /// The editor's hint for the right of the Write status bar (SS §8.3):
    /// `ENTER GOES TO LINE {n} · ESC CLOSES` while the go-to bar is open (n =
    /// the typed line, clamped, else the last line), `HOVER FOR HELP · F1
    /// OPENS THE REFERENCE` while the pointer is on a token with help.
    pub fn status_hint(&self) -> Option<String> {
        if self.bar == Bar::GotoLine {
            let n = chrome::goto_target(&self.goto_text, self.chrome.goto_lines.max(1));
            return Some(format!(
                "ENTER GOES TO LINE {} \u{b7} ESC CLOSES",
                crate::run_loop::group_thousands(n as u64)
            ));
        }
        self.chrome.hover_token.as_ref().map(|_| "HOVER FOR HELP \u{b7} F1 OPENS THE REFERENCE".to_string())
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
