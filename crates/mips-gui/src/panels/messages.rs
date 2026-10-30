//! The Messages tab (RB §10.2–10.5): assembler diagnostics and runtime
//! messages in a virtualised table `time | kind | location | text | count`.
//!
//! * A filter row of chips (All / Errors n / Warnings n / Run n / Info n;
//!   click selects one, Ctrl/Shift+click several), a text filter and a hint.
//! * While the log is at its cap, a strip pinned above the list shows the
//!   note that says how many messages were dropped.
//! * Rows are one line each; the selected row grows to show its whole text,
//!   wrapped. Error rows are tinted (also when selected). Clicking a row selects it and, when it
//!   has a location, shows that line in the editor.
//! * The tab title counts the messages ("Messages · 5", with a ● when the
//!   log holds an error); the tab bar carries ● LIVE while the program runs,
//!   and Copy all / Clear.

use super::{Action, BadgeMark, LogEntry, LogKind, LogSource, MessageLog, PanelCtx, TabBadge};
use crate::run_loop::group_thousands;
use crate::status_bar::NoteKind;
use crate::theme::{self, Palette};
use crate::wb::button::small_button;
use crate::wb::icons::{self, Icon};
use crate::wb::input::{self, Field, FieldState};
use crate::wb::menu::{self, MenuItem};
use crate::wb::metrics::{metrics, text_w};
use crate::wb::table::dashed_rule;
use crate::wb::text::{self, TypeRole, Weight};
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontId, Galley, Layout, Rect, Response, Sense, Stroke, StrokeKind,
    Ui, UiBuilder, pos2, vec2,
};
use mips_core::program::SourceFile;
use std::sync::Arc;

#[cfg(test)]
mod shots;
#[cfg(test)]
mod tests;

/// The filter chips after "All": the kind each selects and its word (RB §10.4).
/// Success messages have no chip; they show under All.
const CHIPS: [(LogKind, &str); 4] =
    [(LogKind::Error, "Errors"), (LogKind::Warning, "Warnings"), (LogKind::Runtime, "Run"), (LogKind::Info, "Info")];

/// Shown when the log is empty.
pub const EMPTY_LOG: &str = "No messages yet. Assemble the program (F3) to see errors and warnings here.";
/// Shown when the filters hide every message.
pub const NO_MATCH: &str = "No messages match the current filters.";
/// The filter row's right-aligned hint.
pub const HINT: &str = "click a location to jump to the line";
/// Placeholder of the text filter.
pub const FILTER_HINT: &str = "Filter text…";
/// Joins the lines of a multi-line message in its one-line row. RB §10.3
/// draws ⏎, which no bundled font has; ↵ is painted (`wb::icons::Icon::Return`).
pub const LINE_JOIN: &str = " ↵ ";
/// The badge in the tab bar while the program runs.
pub const LIVE: &str = "● LIVE";
/// Shown in the location column of a message without a location.
pub const NO_LOCATION: &str = "—";

/// Position of a kind in the per-kind arrays (Error, Warning, Runtime, Success, Info).
fn kind_index(kind: LogKind) -> usize {
    match kind {
        LogKind::Error => 0,
        LogKind::Warning => 1,
        LogKind::Runtime => 2,
        LogKind::Success => 3,
        LogKind::Info => 4,
    }
}

/// Lower-case name used in copied text, e.g. `[error]`.
pub fn kind_name(kind: LogKind) -> &'static str {
    match kind {
        LogKind::Error => "error",
        LogKind::Warning => "warning",
        LogKind::Runtime => "runtime",
        LogKind::Success => "success",
        LogKind::Info => "info",
    }
}

/// The kind column of an entry (RB §10.3): its label when it has one
/// ("Exception"), else Error / Warning / Run / Info, and for success
/// messages the source that produced them (Assemble, Run, File, Edit, Done).
pub fn kind_label(entry: &LogEntry) -> &'static str {
    if let Some(label) = entry.label {
        return label;
    }
    match entry.kind {
        LogKind::Error => "Error",
        LogKind::Warning => "Warning",
        LogKind::Runtime => "Run",
        LogKind::Info => "Info",
        LogKind::Success => match entry.source {
            LogSource::Assemble => "Assemble",
            LogSource::Run => "Run",
            LogSource::File => "File",
            LogSource::Edit => "Edit",
            LogSource::General => "Done",
        },
    }
}

/// The colour family of an entry's kind word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindTone {
    Error,
    Warn,
    Ok,
    Muted,
}

/// The tone of an entry's kind word: errors red, warnings amber, runtime
/// (and successful runs) green, everything else muted.
pub fn kind_tone(entry: &LogEntry) -> KindTone {
    match entry.kind {
        LogKind::Error => KindTone::Error,
        LogKind::Warning => KindTone::Warn,
        LogKind::Runtime => KindTone::Ok,
        LogKind::Success if entry.source == LogSource::Run => KindTone::Ok,
        LogKind::Success | LogKind::Info => KindTone::Muted,
    }
}

/// The fill under a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowFill {
    /// The panel colour.
    Plain,
    /// `raised` under the pointer.
    Hover,
    /// `error_bg`: an error entry (selected or not).
    Hot,
    /// `field`: the selected entry.
    Selected,
}

impl RowFill {
    /// The fill colour (`None` for the panel itself).
    pub fn color(self, p: &Palette) -> Option<Color32> {
        match self {
            RowFill::Plain => None,
            RowFill::Hover => Some(p.raised),
            RowFill::Hot => Some(p.error_bg),
            RowFill::Selected => Some(p.field),
        }
    }
}

/// The colour of a tone on a fill. On the selected (`field`) row the
/// coloured tones switch to their `_ink` shades: the design system never
/// puts `ok` / `warn` (Light) or `error` (Dark) text on `field`.
pub fn tone_color(tone: KindTone, fill: RowFill, p: &Palette) -> Color32 {
    let selected = fill == RowFill::Selected;
    match tone {
        KindTone::Error if selected => p.error_ink,
        KindTone::Error => p.error,
        KindTone::Warn if selected => p.warn_ink,
        KindTone::Warn => p.warn,
        KindTone::Ok if selected => p.ok_ink,
        KindTone::Ok => p.ok,
        KindTone::Muted => p.muted,
    }
}

/// The repeat badge of an entry, e.g. `×1,234` (empty when it occurred once).
pub fn repeat_label(entry: &LogEntry) -> String {
    if entry.repeat > 1 { format!("×{}", group_thousands(entry.repeat)) } else { String::new() }
}

/// The location column of an entry: `line 1,204` in the main file,
/// `{path}:{line}` in an included file (the entry's own path, else the
/// build's file table, else `file #n`), and `—` without a location.
pub fn location_label(entry: &LogEntry, files: &[SourceFile]) -> String {
    let Some(loc) = entry.loc else { return NO_LOCATION.to_string() };
    if loc.file == 0 {
        return format!("line {}", group_thousands(u64::from(loc.line)));
    }
    let path = match (&entry.file, files.get(usize::from(loc.file))) {
        (Some(file), _) => file.to_string(),
        (None, Some(f)) => f.path.as_ref().map_or_else(|| f.name.clone(), |p| p.display().to_string()),
        (None, None) => format!("file #{}", loc.file),
    };
    format!("{path}:{}", loc.line)
}

/// The text of a row that is not expanded: the lines of the message joined
/// by [`LINE_JOIN`] (without carriage returns).
pub fn one_line(text: &str) -> String {
    if !text.contains('\n') {
        return text.trim_end_matches('\r').to_string();
    }
    text.split('\n').map(|l| l.trim_end_matches('\r')).collect::<Vec<_>>().join(LINE_JOIN)
}

/// Plain-text form of an entry for the clipboard, e.g. `[error] line 3: unknown instruction`.
pub fn entry_text(entry: &LogEntry) -> String {
    let kind = kind_name(entry.kind);
    let repeats = if entry.repeat > 1 { format!(" ({})", repeat_label(entry)) } else { String::new() };
    match entry.loc {
        Some(loc) if loc.file == 0 => format!("[{kind}] line {}: {}{repeats}", loc.line, entry.text),
        Some(loc) => format!("[{kind}] file #{} line {}: {}{repeats}", loc.file, loc.line, entry.text),
        None => format!("[{kind}] {}{repeats}", entry.text),
    }
}

/// Which entries are listed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Filter {
    /// Per kind, indexed by [`kind_index`]. All `true` = the All chip.
    show: [bool; 5],
    /// Case-insensitive text the entry must contain (empty = any).
    text: String,
}

impl Default for Filter {
    fn default() -> Self {
        Self { show: [true; 5], text: String::new() }
    }
}

impl Filter {
    fn accepts(&self, entry: &LogEntry) -> bool {
        self.show[kind_index(entry.kind)]
            && (self.text.is_empty() || entry.text.to_lowercase().contains(&self.text.to_lowercase()))
    }

    fn is_filtering(&self) -> bool {
        !self.all() || !self.text.is_empty()
    }

    /// The All chip is selected.
    fn all(&self) -> bool {
        self.show == [true; 5]
    }

    /// Whether `chip` (`None` = All) is drawn selected.
    fn selected(&self, chip: Option<LogKind>) -> bool {
        match chip {
            None => self.all(),
            Some(kind) => !self.all() && self.show[kind_index(kind)],
        }
    }

    /// A click on `chip` (`None` = All). A plain click selects that chip
    /// alone; with `multi` (Ctrl or Shift) it adds or removes its kind, and
    /// removing the last one goes back to All.
    fn click(&mut self, chip: Option<LogKind>, multi: bool) {
        let Some(kind) = chip else {
            self.show = [true; 5];
            return;
        };
        let i = kind_index(kind);
        if multi && !self.all() {
            self.show[i] = !self.show[i];
            if !self.show.iter().any(|&s| s) {
                self.show = [true; 5];
            }
        } else {
            self.show = [false; 5];
            self.show[i] = true;
        }
    }
}

/// All entries passing `filter`, one per line.
fn copy_text(entries: &[LogEntry], filter: &Filter) -> (String, usize) {
    let lines: Vec<String> = entries.iter().filter(|e| filter.accepts(e)).map(entry_text).collect();
    (lines.join("\n"), lines.len())
}

/// What the row list was built from: when any of it changes the rows are
/// rebuilt; otherwise only newly appended entries are added.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowsKey {
    /// `MessageLog::clears`.
    clears: u64,
    /// `MessageLog::dropped` (dropping old entries shifts every index).
    dropped: u64,
    filter: Filter,
}

/// Where the rows sit: `n` rows `h` high, except the selected row (`sel`:
/// its position and height), which is taller. Positions are relative to the
/// first row.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Geometry {
    n: usize,
    h: f32,
    sel: Option<(usize, f32)>,
}

impl Geometry {
    /// Extra height of the selected row.
    fn extra(&self) -> f32 {
        self.sel.map_or(0.0, |(_, h)| (h - self.h).max(0.0))
    }

    /// Top of row `r` (`r == n` gives the total height).
    fn top(&self, r: usize) -> f32 {
        let r = r.min(self.n);
        let below = self.sel.is_some_and(|(s, _)| r > s);
        r as f32 * self.h + if below { self.extra() } else { 0.0 }
    }

    fn height(&self, r: usize) -> f32 {
        self.top(r + 1) - self.top(r)
    }

    fn total(&self) -> f32 {
        self.top(self.n)
    }

    /// The row containing `y` (clamped to the rows). Rows above the selected
    /// one are uniform; below it, `y` is shifted back by the extra height.
    fn row_at(&self, y: f32) -> usize {
        if self.n == 0 {
            return 0;
        }
        let uniform = |y: f32| (y / self.h).floor().max(0.0) as usize;
        let r = match self.sel {
            Some((s, _)) if y >= self.top(s) => {
                if y < self.top(s + 1) {
                    s
                } else {
                    s + 1 + uniform(y - self.top(s + 1))
                }
            }
            _ => uniform(y),
        };
        r.min(self.n - 1)
    }
}

/// Column offsets (from the row's content left) and widths of the table.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Columns {
    time: (f32, f32),
    kind: (f32, f32),
    loc: (f32, f32),
    text: (f32, f32),
    count: (f32, f32),
}

impl Columns {
    /// `64 | 74 | 150 | 1fr | 48` board px (location 90 when `narrow`) in
    /// `width` points of content.
    fn new(ui: &Ui, width: f32, narrow: bool) -> Self {
        let time = text_w(ui, 64.0, true);
        let kind = text_w(ui, 74.0, false);
        let loc = text_w(ui, if narrow { 90.0 } else { 150.0 }, true);
        let count = text_w(ui, 48.0, true);
        let text = (width - time - kind - loc - count).max(text_w(ui, 40.0, false));
        let mut x = 0.0;
        let mut next = |w: f32| {
            let c = (x, w);
            x += w;
            c
        };
        Self { time: next(time), kind: next(kind), loc: next(loc), text: next(text), count: next(count) }
    }
}

/// Fonts and sizes of one frame of the table.
struct Fonts {
    sans: FontId,
    kind: FontId,
    mono: FontId,
    count: FontId,
    /// A row (21 board px).
    row_h: f32,
    /// A line of the expanded row (17 board px).
    line_h: f32,
}

impl Fonts {
    fn new(ui: &Ui) -> Self {
        let sans = text::font(ui, TypeRole::Ui);
        let k = sans.size / text::spec(TypeRole::Ui).mock_px;
        Self {
            kind: text::font_weighted(ui, TypeRole::Ui, Weight::SemiBold),
            mono: text::font(ui, TypeRole::Values),
            count: text::font_weighted(ui, TypeRole::Values, Weight::SemiBold),
            row_h: (21.0 * k).round(),
            line_h: 17.0 * k,
            sans,
        }
    }
}

/// The Messages panel.
pub struct MessagesPanel {
    filter: Filter,
    /// Indices into `MessageLog::entries` of the listed entries (the pinned
    /// "dropped" note is not listed).
    rows: Vec<usize>,
    rows_key: Option<RowsKey>,
    /// `log.entries[..rows_entries]` have been listed and counted.
    rows_entries: usize,
    /// Entries of each kind in the whole log, indexed by [`kind_index`].
    counts: [usize; 5],
    /// Log generation seen last frame (to scroll to new messages).
    last_generation: Option<u64>,
    /// `MessageLog::clears` and `dropped` seen last frame (to keep the selection
    /// on the same entry when old entries are dropped).
    last_clears: u64,
    last_dropped: u64,
    scroll_to_end: bool,
    /// An entry to scroll into view (a reveal request).
    scroll_to_entry: Option<usize>,
    /// Extra height of the expanded row last frame.
    extra_h: f32,
    /// The selected entry (shown expanded).
    selected: Option<usize>,
    /// Where the tab was drawn last (shots crop to it).
    #[cfg(test)]
    shown: Option<Rect>,
}

impl Default for MessagesPanel {
    fn default() -> Self {
        Self::new()
    }
}

impl MessagesPanel {
    /// A fresh panel showing every kind of message.
    pub fn new() -> Self {
        Self {
            filter: Filter::default(),
            rows: Vec::new(),
            rows_key: None,
            rows_entries: 0,
            counts: [0; 5],
            last_generation: None,
            last_clears: 0,
            last_dropped: 0,
            scroll_to_end: false,
            scroll_to_entry: None,
            extra_h: 0.0,
            selected: None,
            #[cfg(test)]
            shown: None,
        }
    }

    /// Bring the row list up to date. Entries appended since the last call
    /// are added (so a long log costs nothing per frame); the list is rebuilt
    /// only when the filter changed or entries were removed.
    fn refresh_rows(&mut self, log: &MessageLog) {
        let current = self
            .rows_key
            .as_ref()
            .is_some_and(|k| k.clears == log.clears && k.dropped == log.dropped && k.filter == self.filter);
        if !current || log.entries.len() < self.rows_entries {
            self.rows.clear();
            self.rows_entries = 0;
            self.counts = [0; 5];
            self.rows_key = Some(RowsKey { clears: log.clears, dropped: log.dropped, filter: self.filter.clone() });
        }
        let pinned = usize::from(log.dropped > 0);
        for (idx, entry) in log.entries.iter().enumerate().skip(self.rows_entries) {
            self.counts[kind_index(entry.kind)] += 1;
            if idx >= pinned && self.filter.accepts(entry) {
                self.rows.push(idx);
            }
        }
        self.rows_entries = log.entries.len();
    }

    /// Keep the selection on the same entry when the log dropped old entries
    /// (indices shift), and forget it when the log was cleared.
    fn follow_selection(&mut self, log: &MessageLog) {
        if log.clears != self.last_clears {
            self.selected = None;
        } else if log.dropped != self.last_dropped {
            let old_note = usize::from(self.last_dropped > 0);
            self.selected = self.selected.and_then(|s| {
                if s < old_note {
                    return Some(0); // the "dropped" note stays first
                }
                let absolute = self.last_dropped + (s - old_note) as u64;
                let index = absolute.checked_sub(log.dropped)? + 1;
                usize::try_from(index).ok()
            });
        }
        if self.selected.is_some_and(|s| s >= log.entries.len()) {
            self.selected = None;
        }
        self.last_clears = log.clears;
        self.last_dropped = log.dropped;
    }

    /// Select `index`, show it whatever the filters, and scroll to it.
    fn reveal(&mut self, log: &MessageLog, index: usize) {
        let Some(entry) = log.entries.get(index) else { return };
        if !self.filter.accepts(entry) {
            self.filter = Filter::default();
        }
        self.selected = Some(index);
        self.scroll_to_end = false;
        self.scroll_to_entry = Some(index);
    }

    /// Draw the Messages tab: filter row, pinned cap note and the list.
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        #[cfg(test)]
        {
            self.shown = Some(ui.max_rect());
        }
        let p = theme::palette(ui);
        if self.last_generation != Some(cx.log.generation) {
            self.scroll_to_end = !cx.log.entries.is_empty();
            self.follow_selection(cx.log);
            self.last_generation = Some(cx.log.generation);
        }
        if let Some(index) = cx.log.take_reveal() {
            self.reveal(cx.log, index);
        }
        self.refresh_rows(cx.log);
        ui.spacing_mut().item_spacing.y = 0.0;
        self.filter_row(ui, cx, &p);
        if cx.log.dropped > 0
            && let Some(note) = cx.log.entries.first()
        {
            cap_strip(ui, note, cx.log.entries.len(), &p);
        }
        if cx.log.entries.is_empty() {
            empty_state(ui, EMPTY_LOG, &p);
            return;
        }
        if self.rows.is_empty() {
            empty_state(ui, NO_MATCH, &p);
            return;
        }
        self.list(ui, cx, &p);
    }

    /// Chips, the text filter and the hint (or, when the tab bar has no room
    /// for them, Copy all and Clear), over a dashed rule.
    fn filter_row(&mut self, ui: &mut Ui, cx: &mut PanelCtx, p: &Palette) {
        let s = metrics(ui).s;
        let frame = egui::Frame::NONE.inner_margin(egui::Margin::symmetric((12.0 * s) as i8, (5.0 * s) as i8));
        let row = frame.show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0 * s;
                let multi = ui.input(|i| i.modifiers.command || i.modifiers.ctrl || i.modifiers.shift);
                let mut clicked = None;
                if filter_chip(ui, "All", self.filter.selected(None), false)
                    .on_hover_text("List every message")
                    .clicked()
                {
                    clicked = Some(None);
                }
                for (kind, word) in CHIPS {
                    let n = self.counts[kind_index(kind)];
                    if kind == LogKind::Info && n == 0 {
                        continue;
                    }
                    let label = format!("{word} {}", group_thousands(n as u64));
                    let alert = kind == LogKind::Error && n > 0;
                    let tip = format!("List only these ({n} in the log). Ctrl+click or Shift+click picks several.");
                    if filter_chip(ui, &label, self.filter.selected(Some(kind)), alert).on_hover_text(tip).clicked() {
                        clicked = Some(Some(kind));
                    }
                }
                if let Some(chip) = clicked {
                    self.filter.click(chip, multi);
                }
                self.text_filter(ui, s, p);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if cx.chrome.accessory_hidden {
                        self.actions(ui, cx);
                    } else {
                        let font = text::font(ui, TypeRole::SmallButton);
                        let galley = ui.painter().layout_no_wrap(HINT.to_string(), font, p.muted);
                        if galley.size().x <= ui.available_width() {
                            let (rect, _) = ui.allocate_exact_size(galley.size(), Sense::hover());
                            ui.painter().galley(rect.min, galley, p.muted);
                        }
                    }
                });
            });
        });
        let r = row.response.rect;
        dashed_rule(ui.painter(), r.bottom(), r.x_range(), p.dashed);
    }

    /// The 140 × 20 text filter and its ✖ clear button.
    fn text_filter(&mut self, ui: &mut Ui, s: f32, p: &Palette) {
        let field = Field {
            text: &mut self.filter.text,
            id_salt: egui::Id::new("mips_messages_filter"),
            width: Some(text_w(ui, 140.0, false)),
            hint: FILTER_HINT,
            state: FieldState::Normal,
            role: TypeRole::SmallButton,
        };
        input::text_field_h(ui, field, 20.0)
            .on_hover_text("Only list messages containing this text (upper/lower case is ignored)");
        if !self.filter.text.is_empty() {
            let side = 16.0 * s;
            let (rect, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
            let color = if resp.hovered() { p.ink } else { p.muted };
            icons::paint(ui.painter(), rect.shrink(4.0 * s), Icon::Cross, color);
            if resp.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Clear the text filter").clicked() {
                self.filter.text.clear();
            }
        }
    }

    /// Copy all and Clear, right to left (the tab bar or the filter row).
    fn actions(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        ui.spacing_mut().item_spacing.x = 6.0 * metrics(ui).s;
        let has_entries = !cx.log.entries.is_empty();
        if small_button(ui, "Clear", has_entries).on_hover_text("Remove every message from the log").clicked() {
            cx.log.clear();
            self.selected = None;
        }
        let what = if self.filter.is_filtering() { "the messages listed (filters apply)" } else { "every message" };
        if small_button(ui, "Copy all", has_entries)
            .on_hover_text(format!("Copy {what} to the clipboard as text"))
            .clicked()
        {
            let (text, n) = copy_text(&cx.log.entries, &self.filter);
            ui.ctx().copy_text(text);
            let noun = if n == 1 { "message" } else { "messages" };
            cx.note(NoteKind::Info, format!("Copied {} {noun}", group_thousands(n as u64)));
        }
    }

    fn list(&mut self, ui: &mut Ui, cx: &mut PanelCtx, p: &Palette) {
        let s = metrics(ui).s;
        let f = Fonts::new(ui);
        let pad = vec2(12.0 * s, 2.0 * s);
        let narrow = ui.available_width() < text_w(ui, 600.0, false);
        let n = self.rows.len();
        let sel_pos = self.selected.and_then(|e| self.rows.binary_search(&e).ok());
        let files: Vec<SourceFile> = cx.doc.last_build.as_ref().map(|b| b.files.clone()).unwrap_or_default();

        // A reveal scrolls away from the bottom: sticking to it would undo that.
        let revealing = self.scroll_to_entry.is_some();
        let mut area = egui::ScrollArea::vertical()
            .id_salt("messages_list")
            .auto_shrink([false, false])
            .stick_to_bottom(!revealing);
        let avail_h = ui.available_height();
        if std::mem::take(&mut self.scroll_to_end) {
            // Exactly the bottom (scrolling past it would draw a frame of blank rows).
            let total = 2.0 * pad.y + n as f32 * f.row_h + if sel_pos.is_some() { self.extra_h } else { 0.0 };
            area = area.vertical_scroll_offset((total - avail_h).max(0.0));
        }
        if let Some(entry) = self.scroll_to_entry.take()
            && let Ok(pos) = self.rows.binary_search(&entry)
        {
            // Rows above the selected one are uniform, so its top is exact.
            let top = pos as f32 * f.row_h;
            area = area.vertical_scroll_offset((top - (avail_h - f.row_h) / 2.0).max(0.0));
        }

        let mut clicked: Option<usize> = None;
        let mut goto: Option<mips_core::SourceLoc> = None;
        area.show_viewport(ui, |ui, viewport| {
            let origin = ui.max_rect().min;
            let width = ui.max_rect().width();
            let cols = Columns::new(ui, width - 2.0 * pad.x, narrow);
            // The expanded row: its whole text, wrapped to the text column.
            let expanded = sel_pos.and_then(|pos| {
                let entry = cx.log.entries.get(self.rows[pos])?;
                let mut format =
                    TextFormat { font_id: f.sans.clone(), color: Color32::PLACEHOLDER, ..Default::default() };
                format.line_height = Some(f.line_h);
                let text = entry.text.replace('\r', "");
                let laid = text::layout_glyphs(
                    ui.ctx(),
                    &[(&text, format)],
                    TextWrapping::wrap_at_width(cols.text.1 - 8.0 * s),
                );
                let h = (laid.size().y + f.row_h - f.line_h).max(f.row_h).ceil();
                Some((pos, h, laid))
            });
            let geometry = Geometry { n, h: f.row_h, sel: expanded.as_ref().map(|(pos, h, _)| (*pos, *h)) };
            self.extra_h = geometry.extra();
            ui.set_min_height(2.0 * pad.y + geometry.total());
            if n == 0 {
                return;
            }
            let first = geometry.row_at(viewport.min.y - pad.y);
            let last = (geometry.row_at(viewport.max.y - pad.y) + 1).min(n);
            for r in first..last {
                let idx = self.rows[r];
                let Some(entry) = cx.log.entries.get(idx) else { continue };
                let rect = Rect::from_min_size(
                    pos2(origin.x, origin.y + pad.y + geometry.top(r)),
                    vec2(width, geometry.height(r)),
                );
                let resp = ui.interact(rect, row_id(idx), Sense::click());
                // A selected error keeps its tint, as the revealed runtime
                // errors of the WbRun boards do; its expansion shows the selection.
                let fill = if entry.kind == LogKind::Error {
                    RowFill::Hot
                } else if self.selected == Some(idx) {
                    RowFill::Selected
                } else if resp.hovered() {
                    RowFill::Hover
                } else {
                    RowFill::Plain
                };
                let laid = expanded.as_ref().filter(|(pos, ..)| *pos == r).map(|(.., laid)| laid);
                let cut = paint_row(ui, &f, &cols, rect, pad.x, entry, fill, &files, laid, p);
                if resp.clicked() {
                    clicked = Some(idx);
                    goto = entry.loc;
                }
                row_extras(resp, entry, cut, &mut goto);
            }
        });
        if let Some(i) = clicked {
            self.selected = Some(i);
        }
        if let Some(loc) = goto {
            cx.act(Action::GotoSource(loc));
        }
    }
}

/// Tooltip, pointer and context menu of a row.
fn row_extras(resp: Response, entry: &LogEntry, cut: bool, goto: &mut Option<mips_core::SourceLoc>) {
    // Repeat the full text in the tooltip only when it may not be fully
    // visible (cut or multi-line messages).
    let hidden = cut || entry.text.contains('\n');
    let mut full_text = if hidden { format!("{}\n\n", entry.text) } else { String::new() };
    if entry.repeat > 1 {
        full_text.push_str(&format!(
            "This happened {} times in a row (the text is from the first time).\n\n",
            group_thousands(entry.repeat)
        ));
    }
    let hidden = hidden || entry.repeat > 1;
    let resp = if let Some(loc) = entry.loc {
        let place = if loc.file == 0 {
            format!("line {}", loc.line)
        } else {
            format!("line {} of included file #{}", loc.line, loc.file)
        };
        resp.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(format!("{full_text}Click to show {place} in the editor."))
    } else if hidden {
        resp.on_hover_text(full_text.trim_end())
    } else {
        resp
    };
    let s = metrics_ctx_scale(&resp.ctx);
    menu::context_menu(&resp, 200.0 * s, |ui| {
        if menu::item(ui, MenuItem::new("Copy message")).clicked() {
            ui.ctx().copy_text(entry_text(entry));
            ui.close();
        }
        if let Some(loc) = entry.loc {
            let label = format!("Go to line {}", loc.line);
            if menu::item(ui, MenuItem::new(&label)).clicked() {
                *goto = Some(loc);
                ui.close();
            }
        }
    });
}

/// The chrome scale of the context's style.
fn metrics_ctx_scale(ctx: &egui::Context) -> f32 {
    crate::wb::metrics::metrics_ctx(ctx).s
}

/// Paint one row; `laid` is the wrapped text of the expanded row. Returns
/// whether the one-line text was cut.
#[allow(clippy::too_many_arguments)]
fn paint_row(
    ui: &Ui,
    f: &Fonts,
    cols: &Columns,
    rect: Rect,
    pad_x: f32,
    entry: &LogEntry,
    fill: RowFill,
    files: &[SourceFile],
    laid: Option<&text::GlyphText>,
    p: &Palette,
) -> bool {
    if !ui.is_rect_visible(rect) {
        return false;
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if let Some(bg) = fill.color(p) {
        painter.rect_filled(rect, 0.0, bg);
    }
    let tinted = fill != RowFill::Plain;
    let x0 = rect.left() + pad_x;
    let yc = rect.top() + f.row_h / 2.0;
    let cell =
        |c: (f32, f32)| Rect::from_min_max(pos2(x0 + c.0, rect.top()), pos2(x0 + c.0 + c.1, rect.top() + f.row_h));

    // time
    if let Some(t) = entry.time {
        let color = if tinted { p.muted } else { p.faint };
        let g = painter.layout_no_wrap(t.hh_mm_ss(), f.mono.clone(), color);
        painter.galley(pos2(cell(cols.time).left(), yc - g.size().y / 2.0), g, color);
    }
    // kind
    let kind_color = tone_color(kind_tone(entry), fill, p);
    let g = painter.layout_no_wrap(kind_label(entry).to_string(), f.kind.clone(), kind_color);
    painter.galley(pos2(cell(cols.kind).left(), yc - g.size().y / 2.0), g, kind_color);
    // location: accent, underlined, cut from the left
    let loc_cell = cell(cols.loc);
    let loc_w = (loc_cell.width() - 8.0 * metrics(ui).s).max(1.0);
    if entry.loc.is_some() {
        let label = location_label(entry, files);
        let g = elide_left(&painter, &label, &f.mono, p.accent, loc_w);
        let pos = pos2(loc_cell.left(), yc - g.size().y / 2.0);
        let base = pos.y + g.size().y - 2.0;
        painter.hline(pos.x..=pos.x + g.size().x, base, Stroke::new(1.0, p.accent));
        painter.galley(pos, g, p.accent);
    } else {
        let color = if tinted { p.muted } else { p.faint };
        let g = painter.layout_no_wrap(NO_LOCATION.to_string(), f.mono.clone(), color);
        painter.galley(pos2(loc_cell.left(), yc - g.size().y / 2.0), g, color);
    }
    // text
    let text_cell = cell(cols.text);
    let text_w = (text_cell.width() - 8.0 * metrics(ui).s).max(1.0);
    let cut = match laid {
        Some(laid) => {
            let top = rect.top() + (f.row_h - f.line_h) / 2.0;
            laid.paint(&painter, pos2(text_cell.left(), top) - laid.galley.rect.min.to_vec2(), p.ink);
            false
        }
        None => {
            let format = TextFormat { font_id: f.sans.clone(), color: Color32::PLACEHOLDER, ..Default::default() };
            let line = one_line(&entry.text);
            let laid = text::layout_glyphs(ui.ctx(), &[(&line, format)], TextWrapping::truncate_at_width(text_w));
            laid.paint(&painter, pos2(text_cell.left(), yc - laid.size().y / 2.0), p.ink);
            laid.galley.elided
        }
    };
    // count
    let badge = repeat_label(entry);
    if !badge.is_empty() {
        let color = if entry.kind == LogKind::Error { tone_color(KindTone::Error, fill, p) } else { p.muted };
        let g = painter.layout_no_wrap(badge, f.count.clone(), color);
        let c = cell(cols.count);
        painter.galley(pos2(c.right() - g.size().x, yc - g.size().y / 2.0), g, color);
    }
    cut
}

/// `text` in one line no wider than `max_w`, cut from the left with "…"
/// ("…lude\macros.asm:88").
fn elide_left(painter: &egui::Painter, text: &str, font: &FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    let full = painter.layout_no_wrap(text.to_string(), font.clone(), color);
    if full.size().x <= max_w {
        return full;
    }
    let chars: Vec<char> = text.chars().collect();
    let suffix = |k: usize| format!("…{}", chars[chars.len() - k..].iter().collect::<String>());
    // The longest suffix that fits: binary search on its length.
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        if painter.layout_no_wrap(suffix(mid), font.clone(), color).size().x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    painter.layout_no_wrap(suffix(lo), font.clone(), color)
}

/// The note pinned above the list while the log is at its cap (RB §10.2):
/// `raised`, bold muted "Info", the note in `body`, and "entry 1 of N ·
/// pinned" on the right.
fn cap_strip(ui: &mut Ui, note: &LogEntry, entries: usize, p: &Palette) {
    let s = metrics(ui).s;
    let pad = vec2(12.0 * s, 3.0 * s);
    let font = text::font(ui, TypeRole::Ui);
    let bold = text::font_weighted(ui, TypeRole::Ui, Weight::Bold);
    let tail_font = text::font(ui, TypeRole::Micro);
    let row = ui.fonts_mut(|f| f.row_height(&font));
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), row + 2.0 * pad.y), Sense::hover());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 0.0, p.raised);
    let yc = rect.center().y;
    let lead = painter.layout_no_wrap("Info".to_string(), bold, p.muted);
    let mut x = rect.left() + pad.x;
    let lead_w = lead.size().x;
    painter.galley(pos2(x, yc - lead.size().y / 2.0), lead, p.muted);
    x += lead_w + 8.0 * s;
    let tail = format!("entry 1 of {} · pinned", group_thousands(entries as u64));
    let tail = painter.layout_no_wrap(tail, tail_font, p.muted);
    let tail_x = rect.right() - pad.x - tail.size().x;
    let room = tail_x - 8.0 * s - x;
    if room > 0.0 {
        let job = LayoutJob {
            wrap: TextWrapping::truncate_at_width(room),
            ..LayoutJob::simple_singleline(one_line(&note.text), font, p.body)
        };
        let g = painter.layout_job(job);
        painter.galley(pos2(x, yc - g.size().y / 2.0), g, p.body);
    }
    if tail_x > x {
        painter.galley(pos2(tail_x, yc - tail.size().y / 2.0), tail, p.muted);
    }
    dashed_rule(ui.painter(), rect.bottom(), rect.x_range(), p.dashed);
}

/// A filter chip (RB §10.2): padding 1 × 8, a 1 px `ink` border on `panel`;
/// selected = the Selected chip look; `alert` (Errors n > 0) = `error`
/// border and text.
fn filter_chip(ui: &mut Ui, label: &str, selected: bool, alert: bool) -> Response {
    use crate::wb::chip::{ChipKind, chip_look};
    let p = theme::palette(ui);
    let s = metrics(ui).s;
    let look = chip_look(if selected { ChipKind::Selected } else { ChipKind::Outline }, &p, true);
    let (border, fg) = if alert && !selected { (p.error, p.error) } else { (look.border.color, look.fg) };
    let font = text::font_weighted(ui, TypeRole::SmallButton, look.weight);
    let galley = ui.painter().layout_no_wrap(label.to_string(), font, fg);
    let size = galley.size() + vec2(16.0 * s + 2.0, 2.0 * s + 2.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, label));
    if ui.is_rect_visible(rect) {
        let bg = if resp.hovered() && !selected { p.btn_hover } else { look.bg };
        ui.painter().rect(rect, CornerRadius::same(p.btn_radius), bg, Stroke::new(1.0, border), StrokeKind::Inside);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, fg);
        crate::wb::focus::ring(ui, &resp);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// "● LIVE" (RB §2.3): `ok` fill, `on_accent` text, 11 px 600, padding 1 × 8.
fn live_badge(ui: &mut Ui) -> Response {
    let p = theme::palette(ui);
    let s = metrics(ui).s;
    let font = text::font_weighted(ui, TypeRole::Micro, Weight::SemiBold);
    let format = text::format_with(font, TypeRole::Micro, Color32::PLACEHOLDER);
    let laid = text::layout_glyphs(ui.ctx(), &[(LIVE, format)], TextWrapping::no_max_width());
    let size = laid.size() + vec2(16.0, 2.0) * s;
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(rect, 0.0, p.ok);
        laid.paint(ui.painter(), rect.center() - laid.size() / 2.0, p.on_accent);
    }
    resp.on_hover_text("The program is running: new messages appear as they happen.")
}

/// Stable widget id of a row (its entry index).
fn row_id(entry: usize) -> egui::Id {
    egui::Id::new(("mips_messages_row", entry))
}

/// Centred, de-emphasised placeholder text.
fn empty_state(ui: &mut Ui, text: &str, p: &Palette) {
    ui.centered_and_justified(|ui| {
        ui.label(text::rich(ui, TypeRole::Ui, text).color(p.muted));
    });
}

/// Dock hooks (PLAN §3 C18).
impl MessagesPanel {
    /// "Messages · 1,284", with an error mark while the log holds an error
    /// entry (RB §2.2); no badge while the log is empty.
    pub fn badge(&self, cx: &PanelCtx) -> Option<TabBadge> {
        let n = cx.log.entries.len();
        (n > 0).then(|| TabBadge {
            text: Some(group_thousands(n as u64)),
            mark: (cx.log.error_count() > 0).then_some(BadgeMark::Error),
        })
    }

    /// "● LIVE" right after the tabs while the program runs, and Copy all /
    /// Clear at the right end (RB §2.3).
    pub fn tab_bar_accessory(&mut self, ui: &mut Ui, cx: &mut PanelCtx) {
        self.actions(ui, cx);
        if cx.run.running {
            let rest = ui.available_rect_before_wrap();
            if rest.width() > 0.0 {
                ui.scope_builder(UiBuilder::new().max_rect(rest).layout(Layout::left_to_right(Align::Center)), |ui| {
                    live_badge(ui)
                });
            }
        }
    }
}
